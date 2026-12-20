//! Bluetooth réel : recherche, connexion, appairage et reconnexion.
//! Le Bluetooth n'est touché qu'à la première demande de la personne.

use crate::protocol::{NOTIFY_CHAR, SERVICE, WRITE_CHAR};
use crate::session::{Command, End, Event, Link, Phase, Session, WriteAck, PAIRING};
use crate::sim;
use btleplug::api::{Central, CentralEvent, CentralState, Manager as _, Peripheral as _, RetrievePeripheralsOptions, ScanFilter, WriteType};
use btleplug::platform::{Adapter, Manager, Peripheral};
use futures::StreamExt;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
use tokio::time::{sleep, timeout, Instant};
use uuid::Uuid;

type Emit = Arc<dyn Fn(Event) + Send + Sync>;

const SCAN_FOR: Duration = Duration::from_secs(40);
const RETRIES: [u64; 5] = [1, 2, 4, 8, 15];

fn uuid(text: &str) -> Uuid {
    Uuid::parse_str(text).expect("UUID constant")
}

/// Démarre le fil de travail. L'interface parle par `Command`, il répond par `Event`.
pub fn spawn(emit: Emit) -> UnboundedSender<Command> {
    let (tx, rx) = mpsc::unbounded_channel();
    std::thread::Builder::new()
        .name("bluetooth".into())
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().expect("runtime");
            runtime.block_on(Worker { emit, adapter: None }.run(rx));
        })
        .expect("thread");
    tx
}

/// Contrôle de bout en bout avec le premier module visible : appairage et lecture seule.
pub fn check() -> Result<String, String> {
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().map_err(|e| e.to_string())?;
    runtime.block_on(async {
        let mut worker = Worker { emit: Arc::new(|e| println!("{e:?}")), adapter: None };
        let adapter = worker.adapter().await?;
        adapter.start_scan(ScanFilter { services: vec![uuid(SERVICE)] }).await.map_err(explain)?;
        let until = Instant::now() + SCAN_FOR;
        let id = loop {
            if let Some(p) = worker.visible(&adapter).await.first() {
                break p.id().to_string();
            }
            if Instant::now() >= until {
                return Err("Aucun module visible.".into());
            }
            sleep(Duration::from_millis(300)).await;
        };
        let (peripheral, link) = worker.open(&id, false).await?;
        let report = Session::new(link, |_| {}).inspect().await;
        let _ = timeout(Duration::from_secs(3), peripheral.disconnect()).await;
        report
    })
}

struct Worker {
    emit: Emit,
    adapter: Option<Adapter>,
}

impl Worker {
    fn phase(&self, phase: Phase) {
        (self.emit)(Event::Phase(phase));
    }

    async fn run(mut self, mut commands: UnboundedReceiver<Command>) {
        let mut pending = None;
        loop {
            let command = match pending.take() {
                Some(command) => command,
                None => match commands.recv().await {
                    Some(command) => command,
                    None => return,
                },
            };
            match command {
                Command::Scan => match self.scan(&mut commands).await {
                    Ok(next) => {
                        pending = next;
                        self.phase(Phase::Idle);
                    }
                    Err(why) => (self.emit)(Event::Closed(Some(why))),
                },
                Command::Connect { id, name } => {
                    let why = self.stay_connected(&id, &name, &mut commands).await;
                    (self.emit)(Event::Closed(why));
                }
                Command::Demo => {
                    (self.emit)(Event::Connected { id: "demo".into(), name: t!("Démo", "Demo", "Demo").into(), demo: true });
                    let emit = self.emit.clone();
                    let end = Session::new(sim::start(), move |e| emit(e)).run(&mut commands).await;
                    (self.emit)(Event::Closed(match end {
                        End::User => None,
                        _ => Some(t!("Le module simulé s'est arrêté.", "The simulated module has stopped.", "De gesimuleerde module is gestopt.").into()),
                    }));
                }
                _ => {}
            }
        }
    }

    async fn adapter(&mut self) -> Result<Adapter, String> {
        if self.adapter.is_none() {
            let manager = Manager::new().await.map_err(explain)?;
            let found = manager.adapters().await.map_err(explain)?.into_iter().next();
            self.adapter =
                Some(found.ok_or(t!("Aucun Bluetooth n'a été trouvé sur cet ordinateur.", "No Bluetooth was found on this computer.", "Er is geen bluetooth gevonden op deze computer."))?);
        }
        let adapter = self.adapter.clone().expect("adapter set above");
        // Juste après l'allumage, l'état peut mettre un instant à suivre.
        for _ in 0..6 {
            if adapter.adapter_state().await.map_err(explain)? == CentralState::PoweredOn {
                return Ok(adapter);
            }
            sleep(Duration::from_millis(250)).await;
        }
        self.adapter = None;
        Err(t!(
            "Le Bluetooth est éteint ou n'est pas autorisé pour cette application. Vérifiez-le dans les réglages du système, puis réessayez.",
            "Bluetooth is off or not allowed for this app. Check it in the system settings, then try again.",
            "Bluetooth staat uit of is niet toegestaan voor deze app. Controleer dit in de systeeminstellingen en probeer het opnieuw."
        )
        .into())
    }

    /// Modules visibles, y compris ceux déjà reliés au système (ils ne s'annoncent plus).
    async fn visible(&self, adapter: &Adapter) -> Vec<Peripheral> {
        let mut seen = adapter.peripherals().await.unwrap_or_default();
        let options = RetrievePeripheralsOptions { services: Some(vec![uuid(SERVICE)]), ..Default::default() };
        for linked in adapter.retrieve_peripherals(options).await.unwrap_or_default() {
            if !seen.iter().any(|p| p.id() == linked.id()) {
                seen.push(linked);
            }
        }
        seen
    }

    async fn scan(&mut self, commands: &mut UnboundedReceiver<Command>) -> Result<Option<Command>, String> {
        self.phase(Phase::Scanning);
        let adapter = self.adapter().await?;
        let _ = adapter.clear_peripherals().await;
        adapter.start_scan(ScanFilter { services: vec![uuid(SERVICE)] }).await.map_err(explain)?;
        let until = Instant::now() + SCAN_FOR;
        let next = loop {
            for p in self.visible(&adapter).await {
                let Ok(Some(info)) = p.properties().await else { continue };
                let name = info.local_name.unwrap_or_else(|| t!("Module sans nom", "Unnamed module", "Module zonder naam").into());
                (self.emit)(Event::Found { id: p.id().to_string(), name, rssi: info.rssi });
            }
            if Instant::now() >= until {
                break None;
            }
            if let Ok(command) = timeout(Duration::from_millis(600), commands.recv()).await {
                break command;
            }
        };
        let _ = adapter.stop_scan().await;
        Ok(next)
    }

    /// Connecte, puis reconnecte tant que la personne n'a pas choisi d'arrêter.
    async fn stay_connected(&mut self, id: &str, name: &str, commands: &mut UnboundedReceiver<Command>) -> Option<String> {
        let mut attempt = 0;
        let mut was_connected = false;
        loop {
            self.phase(if was_connected { Phase::Reconnecting } else { Phase::Connecting });
            let opened = tokio::select! {
                opened = self.open(id, was_connected) => opened,
                _ = cancelled(commands) => {
                    self.drop_link(id).await;
                    return None;
                }
            };
            let why = match opened {
                Ok((peripheral, link)) => {
                    (self.emit)(Event::Connected { id: id.into(), name: name.into(), demo: false });
                    let ready = Arc::new(std::sync::atomic::AtomicBool::new(false));
                    let (emit, flag) = (self.emit.clone(), ready.clone());
                    let session = Session::new(link, move |e| {
                        if matches!(e, Event::Me(_)) {
                            flag.store(true, std::sync::atomic::Ordering::Relaxed);
                        }
                        emit(e)
                    });
                    let end = session.run(commands).await;
                    let _ = timeout(Duration::from_secs(3), peripheral.disconnect()).await;
                    if ready.load(std::sync::atomic::Ordering::Relaxed) {
                        was_connected = true;
                        attempt = 0;
                    }
                    match end {
                        End::User => return None,
                        End::Lost if was_connected => t!("La liaison avec le module est perdue.", "The link with the module was lost.", "De verbinding met de module is verbroken.").to_owned(),
                        End::Lost => pin_refused(),
                        End::Silent(why) => why,
                    }
                }
                Err(why) => {
                    self.drop_link(id).await;
                    why
                }
            };
            if !was_connected || attempt >= RETRIES.len() {
                return Some(why);
            }
            self.phase(Phase::Reconnecting);
            tokio::select! {
                _ = sleep(Duration::from_secs(RETRIES[attempt])) => {}
                _ = cancelled(commands) => return None,
            }
            attempt += 1;
        }
    }

    async fn drop_link(&self, id: &str) {
        let Some(adapter) = &self.adapter else { return };
        let _ = adapter.stop_scan().await;
        for p in adapter.peripherals().await.unwrap_or_default() {
            if p.id().to_string() == id {
                let _ = timeout(Duration::from_secs(3), p.disconnect()).await;
            }
        }
    }

    async fn open(&mut self, id: &str, quiet: bool) -> Result<(Peripheral, Link), String> {
        let adapter = self.adapter().await?;
        let peripheral = self.find(&adapter, id).await?;
        timeout(Duration::from_secs(20), peripheral.connect())
            .await
            .map_err(|_| {
                t!(
                    "Le module ne répond pas. Rapprochez-le et vérifiez qu'aucun téléphone n'y est déjà connecté.",
                    "The module is not responding. Bring it closer and check that no phone is already connected to it.",
                    "De module antwoordt niet. Breng hem dichterbij en controleer of er geen telefoon mee verbonden is."
                )
            })?
            .map_err(explain)?;
        timeout(Duration::from_secs(20), peripheral.discover_services())
            .await
            .map_err(|_| t!("Le module s'est connecté mais ne répond pas.", "The module connected but is not responding.", "De module is verbonden maar antwoordt niet."))?
            .map_err(explain)?;

        let characteristics = peripheral.characteristics();
        let pick = |id: &str| characteristics.iter().find(|c| c.uuid == uuid(id)).cloned();
        let (Some(write), Some(notify)) = (pick(WRITE_CHAR), pick(NOTIFY_CHAR)) else {
            return Err(t!("Cet appareil n'est pas un module MeshCore Companion.", "This device is not a MeshCore Companion module.", "Dit apparaat is geen MeshCore Companion-module.").into());
        };

        let mut notifications = peripheral.notifications().await.map_err(explain)?;
        let mut events = adapter.events().await.map_err(explain)?;
        if !quiet {
            self.phase(Phase::Pairing);
        }
        timeout(PAIRING, peripheral.subscribe(&notify))
            .await
            .map_err(|_| t!("Le code PIN n'a pas été saisi à temps.", "The PIN code was not entered in time.", "De pincode is niet op tijd ingevoerd."))?
            .map_err(explain)?;

        let (frames, rx) = mpsc::unbounded_channel();
        let this = peripheral.id();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    note = notifications.next() => match note {
                        Some(note) => if note.uuid == uuid(NOTIFY_CHAR) && frames.send(note.value).is_err() { return },
                        None => return,
                    },
                    event = events.next() => match event {
                        Some(CentralEvent::DeviceDisconnected(gone)) if gone == this => return,
                        Some(CentralEvent::StateUpdate(state)) if state != CentralState::PoweredOn => return,
                        Some(_) => {}
                        None => return,
                    },
                }
            }
        });

        let (tx, mut writes) = mpsc::unbounded_channel::<(Vec<u8>, WriteAck)>();
        let writer = peripheral.clone();
        tokio::spawn(async move {
            while let Some((frame, ack)) = writes.recv().await {
                let _ = ack.send(writer.write(&write, &frame, WriteType::WithResponse).await.map_err(explain));
            }
        });
        Ok((peripheral, Link { tx, rx }))
    }

    async fn find(&self, adapter: &Adapter, id: &str) -> Result<Peripheral, String> {
        let mut scanning = false;
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            if let Some(p) = self.visible(adapter).await.into_iter().find(|p| p.id().to_string() == id) {
                if scanning {
                    let _ = adapter.stop_scan().await;
                }
                return Ok(p);
            }
            if !scanning {
                adapter.start_scan(ScanFilter { services: vec![uuid(SERVICE)] }).await.map_err(explain)?;
                scanning = true;
            }
            if Instant::now() >= until {
                let _ = adapter.stop_scan().await;
                return Err(t!(
                    "Module introuvable. Vérifiez qu'il est allumé, proche, et qu'aucun téléphone n'y est déjà connecté.",
                    "Module not found. Check that it is on, close by, and that no phone is already connected to it.",
                    "Module niet gevonden. Controleer of hij aan staat, dichtbij is en niet al met een telefoon verbonden is."
                )
                .into());
            }
            sleep(Duration::from_millis(400)).await;
        }
    }
}

/// Attend un « Annuler » ou un « Se déconnecter » ; les autres demandes n'ont pas de sens hors connexion.
async fn cancelled(commands: &mut UnboundedReceiver<Command>) {
    while let Some(command) = commands.recv().await {
        if matches!(command, Command::Disconnect) {
            return;
        }
    }
}

fn pin_refused() -> String {
    t!(
        "L'appairage n'a pas abouti. Vérifiez le code PIN. S'il a changé, oubliez d'abord le module dans les réglages Bluetooth du système, puis réessayez.",
        "Pairing did not work. Check the PIN code. If it has changed, first forget the module in the system's Bluetooth settings, then try again.",
        "Het koppelen is niet gelukt. Controleer de pincode. Is die gewijzigd, vergeet dan eerst de module in de bluetoothinstellingen van het systeem en probeer het opnieuw."
    )
    .to_owned()
}

fn explain(error: btleplug::Error) -> String {
    let raw = error.to_string();
    let low = raw.to_lowercase();
    if matches!(error, btleplug::Error::PermissionDenied) {
        return t!(
            "L'accès au Bluetooth est refusé. Autorisez cette application dans Réglages Système, Confidentialité et sécurité, Bluetooth.",
            "Bluetooth access is denied. Allow this app in System Settings, Privacy & Security, Bluetooth.",
            "De toegang tot bluetooth is geweigerd. Sta deze app toe in Systeeminstellingen, Privacy en beveiliging, Bluetooth."
        )
        .into();
    }
    if ["authenti", "encrypt", "pairing", "chiffrement", "jumelage"].iter().any(|word| low.contains(word)) {
        return pin_refused();
    }
    tf!("Le Bluetooth a signalé un problème : {raw}", "Bluetooth reported a problem: {raw}", "Bluetooth meldde een probleem: {raw}")
}
