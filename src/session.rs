//! Dialogue avec un module connecté : une commande à la fois, et les notifications au fil de l'eau.
//! La session ignore d'où viennent les trames (Bluetooth ou module simulé).

use crate::protocol::{cmd, parse, Contact, DeviceInfo, Frame, Key, Packet, SelfInfo, Sharing};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};
use tokio::time::{interval_at, timeout, Instant};

pub type WriteAck = oneshot::Sender<Result<(), String>>;

/// Les deux sens d'une liaison. `rx` se ferme quand la liaison tombe.
pub struct Link {
    pub tx: mpsc::UnboundedSender<(Vec<u8>, WriteAck)>,
    pub rx: mpsc::UnboundedReceiver<Vec<u8>>,
}

#[derive(Debug)]
pub enum Command {
    Scan,
    StopScan,
    Connect {
        id: String,
        name: String,
    },
    Demo,
    Disconnect,
    SendDirect {
        msg: u64,
        key: Key,
        text: String,
        at: u32,
        attempt: u8,
    },
    SendChannel {
        msg: u64,
        index: u8,
        text: String,
        at: u32,
    },
    Advert {
        whole_mesh: bool,
    },
    Refresh,
    Rename(String),
    SetPin(u32),
    Reboot,
    SaveContact(Contact),
    ForgetPath(Key),
    SetClock,
    /// Un nom vide et une clé nulle libèrent la place.
    SetChannel {
        index: u8,
        name: String,
        secret: [u8; 16],
    },
    RemoveContact(Key),
    TestLink {
        tag: u32,
        hash: Vec<u8>,
    },
    SetPosition {
        lat: f64,
        lon: f64,
    },
    SetSharing(Sharing),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    Idle,
    Scanning,
    Connecting,
    /// Le système demande le code PIN, ou vérifie un appairage existant.
    Pairing,
    Syncing,
    Ready,
    Reconnecting,
}

#[derive(Clone, Debug)]
pub enum Event {
    Phase(Phase),
    Found {
        id: String,
        name: String,
        rssi: Option<i16>,
    },
    Connected {
        id: String,
        name: String,
        demo: bool,
    },
    /// Retour à l'accueil, avec la raison si ce n'est pas un choix de la personne.
    Closed(Option<String>),
    Me(SelfInfo),
    Device(DeviceInfo),
    Battery {
        mv: u16,
        used_kb: u32,
        total_kb: u32,
    },
    /// Avance de l'horloge du module en secondes (il refuse de reculer).
    ClockAhead(u32),
    ContactsTotal(u32),
    Contact {
        contact: Contact,
        saved: bool,
    },
    ContactsDone,
    Channel {
        index: u8,
        name: String,
        secret: [u8; 16],
    },
    ChannelRemoved(u8),
    /// Le module n'a pas pris ce canal.
    ChannelRefused(u8),
    Direct {
        from: [u8; 6],
        hops: Option<u8>,
        signer: Option<[u8; 4]>,
        at: u32,
        text: String,
        snr: Option<f32>,
    },
    ChannelText {
        index: u8,
        hops: Option<u8>,
        at: u32,
        text: String,
        snr: Option<f32>,
    },
    /// `flood` : diffusé à tout le réseau, faute de chemin connu ou parce que c'est un canal.
    Sent {
        msg: u64,
        tag: Option<u32>,
        timeout_ms: u32,
        flood: bool,
    },
    SendFailed {
        msg: u64,
        why: String,
    },
    Delivered {
        tag: u32,
        trip_ms: u32,
    },
    /// Paquet radio capté par le module.
    Heard(Packet),
    /// Le test est parti ; la réponse devrait arriver dans ce délai.
    TestSent {
        tag: u32,
        timeout_ms: u32,
    },
    /// Le relais a répondu : `snr` est la qualité à laquelle il nous a entendus.
    LinkTested {
        tag: u32,
        snr: f32,
    },
    TestRefused,
    ContactRemoved(Key),
    PinChanged(u32),
    Notice(String),
}

pub enum End {
    User,
    Lost,
    /// La liaison est établie mais le module n'a jamais répondu.
    Silent(String),
}

enum Fail {
    Lost,
    Timeout,
    Write(String),
    Refused(u8),
}

impl Fail {
    fn explain(&self) -> String {
        match self {
            Fail::Lost => t!("La liaison avec le module est coupée.", "The link with the module is down.", "De verbinding met de module is weg.").into(),
            Fail::Timeout => t!("Le module n'a pas répondu.", "The module did not respond.", "De module heeft niet geantwoord.").into(),
            Fail::Write(why) => why.clone(),
            Fail::Refused(1) => t!("Ce module ne prend pas en charge cette action.", "This module does not support this action.", "Deze module ondersteunt deze actie niet.").into(),
            Fail::Refused(2) => t!("Le module ne connaît pas ce destinataire.", "The module does not know this recipient.", "De module kent deze ontvanger niet.").into(),
            Fail::Refused(3) => t!(
                "La file d'envoi du module est pleine. Réessayez dans un instant.",
                "The module's sending queue is full. Try again in a moment.",
                "De verzendwachtrij van de module is vol. Probeer het zo meteen opnieuw."
            )
            .into(),
            Fail::Refused(code) => tf!("Le module a refusé la demande (code {code}).", "The module refused the request (code {code}).", "De module heeft het verzoek geweigerd (code {code})."),
        }
    }
}

const REPLY: Duration = Duration::from_secs(8);
/// Laisse le temps de lire le code sur le module et de le saisir.
pub const PAIRING: Duration = Duration::from_secs(90);

pub struct Session<F: Fn(Event)> {
    link: Link,
    emit: F,
    must_sync: bool,
    to_refresh: Vec<Key>,
}

pub fn now() -> u32 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as u32)
}

impl<F: Fn(Event)> Session<F> {
    pub fn new(link: Link, emit: F) -> Self {
        Self { link, emit, must_sync: false, to_refresh: Vec::new() }
    }

    pub async fn run(mut self, commands: &mut mpsc::UnboundedReceiver<Command>) -> End {
        match self.start(commands).await {
            Ok(Some(end)) => return end,
            Ok(None) => {}
            Err(Fail::Lost) => return End::Lost,
            Err(fail) => return End::Silent(fail.explain()),
        }
        let minute = Duration::from_secs(60);
        let mut tick = interval_at(Instant::now() + minute, minute);
        loop {
            if let Err(Fail::Lost) = self.catch_up().await {
                return End::Lost;
            }
            tokio::select! {
                raw = self.link.rx.recv() => match raw {
                    Some(raw) => if let Some(frame) = parse(&raw) { self.on_push(frame) },
                    None => return End::Lost,
                },
                command = commands.recv() => match command {
                    None | Some(Command::Disconnect) => return End::User,
                    Some(command) => if let Err(Fail::Lost) = self.execute(command).await { return End::Lost },
                },
                _ = tick.tick() => {
                    self.must_sync = true;
                    if let Err(Fail::Lost) = self.battery().await { return End::Lost }
                }
            }
        }
    }

    /// Première synchronisation. Reste annulable pendant la saisie du code PIN.
    async fn start(&mut self, commands: &mut mpsc::UnboundedReceiver<Command>) -> Result<Option<End>, Fail> {
        let me = {
            let hello = self.request(cmd::app_start(), PAIRING, |f| matches!(f, Frame::SelfInfo(_)));
            tokio::pin!(hello);
            loop {
                tokio::select! {
                    reply = &mut hello => break reply?,
                    command = commands.recv() => if matches!(command, None | Some(Command::Disconnect)) { return Ok(Some(End::User)) },
                }
            }
        };
        if let Frame::SelfInfo(me) = me {
            (self.emit)(Event::Me(me));
        }
        (self.emit)(Event::Phase(Phase::Syncing));

        let mut channels = 8;
        match self.request(cmd::device_query(), REPLY, |f| matches!(f, Frame::DeviceInfo(_))).await {
            Ok(Frame::DeviceInfo(info)) => {
                channels = info.max_channels;
                (self.emit)(Event::Device(info));
            }
            Err(Fail::Lost) => return Err(Fail::Lost),
            _ => {}
        }
        keep_going(self.set_clock().await.map(|_| ()))?;
        keep_going(self.battery().await)?;
        for index in 0..channels {
            match self.request(cmd::channel(index), REPLY, |f| matches!(f, Frame::ChannelInfo { .. })).await {
                Ok(Frame::ChannelInfo { index, name, secret }) if !name.is_empty() => (self.emit)(Event::Channel { index, name, secret }),
                Err(Fail::Lost) => return Err(Fail::Lost),
                Err(_) => break,
                _ => {}
            }
        }
        keep_going(self.contacts().await)?;
        self.must_sync = true;
        keep_going(self.catch_up().await)?;
        (self.emit)(Event::Phase(Phase::Ready));
        Ok(None)
    }

    /// Vérifie la liaison sans rien modifier sur le module ni relever ses messages en attente.
    pub async fn inspect(mut self) -> Result<String, String> {
        let hello = self.request(cmd::app_start(), PAIRING, |f| matches!(f, Frame::SelfInfo(_))).await.map_err(|e| e.explain())?;
        let mut report = vec![match hello {
            Frame::SelfInfo(me) => format!("identité reçue, radio {} kHz SF{}", me.freq_khz, me.spreading),
            _ => String::new(),
        }];
        let device = self.request(cmd::device_query(), REPLY, |f| matches!(f, Frame::DeviceInfo(_))).await.map_err(|e| e.explain())?;
        let mut channels = 0;
        if let Frame::DeviceInfo(d) = device {
            report.push(format!("micrologiciel {} sur {}, {} canaux possibles", d.version, d.model, d.max_channels));
            for index in 0..d.max_channels {
                match self.request(cmd::channel(index), REPLY, |f| matches!(f, Frame::ChannelInfo { .. })).await {
                    Ok(Frame::ChannelInfo { name, .. }) if !name.is_empty() => channels += 1,
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
        }
        report.push(format!("{channels} canaux utilisés"));
        if let Frame::Battery { mv, .. } = self.request(cmd::battery(), REPLY, |f| matches!(f, Frame::Battery { .. })).await.map_err(|e| e.explain())? {
            report.push(format!("batterie {mv} mV"));
        }
        self.write(cmd::contacts()).await.map_err(|e| e.explain())?;
        let (mut announced, mut received, mut direct) = (0, 0, 0);
        loop {
            match self.next_reply(REPLY).await.map_err(|e| e.explain())? {
                Frame::ContactsStart(n) => announced = n,
                Frame::Contact(c) => {
                    received += 1;
                    direct += (c.hops == Some(0)) as u32;
                }
                Frame::ContactsEnd => break,
                _ => {}
            }
        }
        report.push(format!("{received} voisins lus sur {announced}, dont {direct} en direct"));
        Ok(report.join("\n"))
    }

    /// Met le module à l'heure. Renvoie son avance en secondes s'il a refusé de reculer, zéro sinon.
    async fn set_clock(&mut self) -> Result<u32, Fail> {
        let ahead = match self.request(cmd::set_time(now()), REPLY, |f| matches!(f, Frame::Ok)).await {
            Ok(_) => 0,
            Err(Fail::Refused(6)) => match self.request(cmd::get_time(), REPLY, |f| matches!(f, Frame::Time(_))).await? {
                Frame::Time(theirs) => theirs.saturating_sub(now()),
                _ => 0,
            },
            Err(fail) => return Err(fail),
        };
        (self.emit)(Event::ClockAhead(ahead));
        Ok(ahead)
    }

    async fn battery(&mut self) -> Result<(), Fail> {
        if let Frame::Battery { mv, used_kb, total_kb } = self.request(cmd::battery(), REPLY, |f| matches!(f, Frame::Battery { .. })).await? {
            (self.emit)(Event::Battery { mv, used_kb, total_kb });
        }
        Ok(())
    }

    async fn contacts(&mut self) -> Result<(), Fail> {
        self.write(cmd::contacts()).await?;
        loop {
            match self.next_reply(REPLY).await? {
                Frame::ContactsStart(total) => (self.emit)(Event::ContactsTotal(total)),
                Frame::Contact(contact) => (self.emit)(Event::Contact { contact, saved: true }),
                Frame::ContactsEnd => break,
                Frame::Error(code) => return Err(Fail::Refused(code)),
                _ => {}
            }
        }
        (self.emit)(Event::ContactsDone);
        Ok(())
    }

    /// Relève les messages en attente et les fiches signalées par le module.
    async fn catch_up(&mut self) -> Result<(), Fail> {
        while self.must_sync {
            self.must_sync = false;
            loop {
                let reply = self.request(cmd::next_message(), REPLY, |f| matches!(f, Frame::Direct { .. } | Frame::Channel { .. } | Frame::ChannelData | Frame::NoMoreMessages)).await?;
                match reply {
                    Frame::Direct { from, hops, kind, signer, at, text, snr } => {
                        // Les types 1 et 3 sont des réponses de console, pas des messages.
                        if matches!(kind, 0 | 2) {
                            (self.emit)(Event::Direct { from, hops, signer, at, text, snr });
                        }
                    }
                    Frame::Channel { index, hops, at, text, snr } => (self.emit)(Event::ChannelText { index, hops, at, text, snr }),
                    Frame::ChannelData => {}
                    _ => break,
                }
            }
        }
        while let Some(key) = self.to_refresh.pop() {
            if let Frame::Contact(contact) = self.request(cmd::contact_by_key(&key), REPLY, |f| matches!(f, Frame::Contact(_))).await? {
                (self.emit)(Event::Contact { contact, saved: true });
            }
        }
        Ok(())
    }

    async fn execute(&mut self, command: Command) -> Result<(), Fail> {
        let is_ok = |f: &Frame| matches!(f, Frame::Ok);
        let saving = matches!(command, Command::SaveContact(_));
        let result = match command {
            Command::SendDirect { msg, key, text, at, attempt } => {
                let reply = self.request(cmd::send_direct(&key, &text, at, attempt), REPLY, |f| matches!(f, Frame::Sent { .. })).await;
                return self.report_send(msg, reply);
            }
            Command::SendChannel { msg, index, text, at } => {
                let reply = self.request(cmd::send_channel(index, &text, at), REPLY, |f| matches!(f, Frame::Ok | Frame::Sent { .. })).await;
                return self.report_send(msg, reply);
            }
            Command::Advert { whole_mesh } => self.request(cmd::advert(whole_mesh), REPLY, is_ok).await.map(|_| {
                let who = if whole_mesh {
                    t!("Annonce envoyée à tout le réseau.", "Advert sent to the whole network.", "Aankondiging naar het hele netwerk verstuurd.")
                } else {
                    t!("Annonce envoyée aux voisins directs.", "Advert sent to direct neighbours.", "Aankondiging naar de directe buren verstuurd.")
                };
                (self.emit)(Event::Notice(who.into()));
            }),
            Command::Refresh => {
                self.must_sync = true;
                match self.contacts().await {
                    Ok(()) => self.battery().await,
                    failed => failed,
                }
            }
            Command::Rename(name) => match self.request(cmd::set_name(&name), REPLY, is_ok).await {
                Ok(_) => self.identity().await,
                Err(fail) => Err(fail),
            },
            Command::SetPosition { lat, lon } => match self.request(cmd::set_position(lat, lon), REPLY, is_ok).await {
                Ok(_) => {
                    self.identity().await.map(|_| (self.emit)(Event::Notice(t!("Position enregistrée dans le module.", "Position saved to the module.", "Positie opgeslagen in de module.").into())))
                }
                Err(fail) => Err(fail),
            },
            Command::SetSharing(sharing) => match self.request(cmd::set_sharing(sharing), REPLY, is_ok).await {
                Ok(_) => self.identity().await,
                Err(fail) => Err(fail),
            },
            Command::SetPin(pin) => self.request(cmd::set_pin(pin), REPLY, is_ok).await.map(|_| (self.emit)(Event::PinChanged(pin))),
            // Le module redémarre sans répondre : la coupure qui suit est normale.
            Command::Reboot => self.write(cmd::reboot()).await,
            Command::SaveContact(contact) => self.request(cmd::save_contact(&contact.body), REPLY, is_ok).await.map(|_| {
                (self.emit)(Event::Contact { contact, saved: true });
            }),
            Command::SetChannel { index, name, secret } => match self.request(cmd::set_channel(index, &name, &secret), REPLY, is_ok).await {
                Ok(_) => {
                    let name = crate::card::shortened(&name, 31).to_owned();
                    (self.emit)(if name.is_empty() { Event::ChannelRemoved(index) } else { Event::Channel { index, name, secret } });
                    Ok(())
                }
                Err(fail) => {
                    (self.emit)(Event::ChannelRefused(index));
                    Err(fail)
                }
            },
            Command::RemoveContact(key) => self.request(cmd::remove_contact(&key), REPLY, is_ok).await.map(|_| (self.emit)(Event::ContactRemoved(key))),
            Command::SetClock => self.set_clock().await.map(|ahead| {
                let text = match ahead {
                    // Le temps de l'échange, ou une horloge à la seconde près.
                    0..=5 => t!("Le module est à l'heure.", "The module's clock is right.", "De klok van de module staat juist.").to_owned(),
                    _ => tf!(
                        "L'horloge du module avance de {ahead} secondes, et il refuse de revenir en arrière. Le redémarrer suffit parfois.",
                        "The module's clock is {ahead} seconds ahead, and it refuses to go back. Restarting it sometimes helps.",
                        "De klok van de module loopt {ahead} seconden voor en hij weigert terug te gaan. Herstarten helpt soms."
                    ),
                };
                (self.emit)(Event::Notice(text));
            }),
            // Un refus n'empêche pas d'envoyer : le message suivra alors l'ancien chemin.
            Command::ForgetPath(key) => keep_going(self.request(cmd::forget_path(&key), REPLY, is_ok).await.map(|_| ())),
            Command::TestLink { tag, hash } => {
                let reply = self.request(cmd::test_link(tag, &hash), REPLY, |f| matches!(f, Frame::Sent { tag: t, .. } if *t == tag)).await;
                if reply.is_err() {
                    (self.emit)(Event::TestRefused);
                }
                reply.map(|frame| {
                    if let Frame::Sent { timeout_ms, .. } = frame {
                        (self.emit)(Event::TestSent { tag, timeout_ms });
                    }
                })
            }
            Command::Scan | Command::StopScan | Command::Connect { .. } | Command::Demo | Command::Disconnect => Ok(()),
        };
        if let Err(fail) = &result {
            let why = match fail {
                Fail::Refused(3) if saving => full(),
                _ => fail.explain(),
            };
            (self.emit)(Event::Notice(why));
        }
        result
    }

    /// Relit la fiche du module, pour n'afficher que ce qu'il a vraiment retenu.
    async fn identity(&mut self) -> Result<(), Fail> {
        if let Frame::SelfInfo(me) = self.request(cmd::app_start(), REPLY, |f| matches!(f, Frame::SelfInfo(_))).await? {
            (self.emit)(Event::Me(me));
        }
        Ok(())
    }

    fn report_send(&self, msg: u64, reply: Result<Frame, Fail>) -> Result<(), Fail> {
        match reply {
            Ok(Frame::Sent { flood, tag, timeout_ms }) => (self.emit)(Event::Sent { msg, tag: Some(tag), timeout_ms, flood }),
            Ok(_) => (self.emit)(Event::Sent { msg, tag: None, timeout_ms: 0, flood: true }),
            Err(fail) => {
                (self.emit)(Event::SendFailed { msg, why: fail.explain() });
                return Err(fail);
            }
        }
        Ok(())
    }

    async fn write(&mut self, frame: Vec<u8>) -> Result<(), Fail> {
        let (ack, done) = oneshot::channel();
        self.link.tx.send((frame, ack)).map_err(|_| Fail::Lost)?;
        match timeout(PAIRING, done).await {
            Ok(Ok(Ok(()))) => Ok(()),
            Ok(Ok(Err(why))) => Err(Fail::Write(why)),
            Ok(Err(_)) => Err(Fail::Lost),
            Err(_) => Err(Fail::Timeout),
        }
    }

    /// Prochaine trame qui n'est pas une notification.
    async fn next_reply(&mut self, wait: Duration) -> Result<Frame, Fail> {
        let deadline = Instant::now() + wait;
        loop {
            let raw = tokio::time::timeout_at(deadline, self.link.rx.recv()).await.map_err(|_| Fail::Timeout)?.ok_or(Fail::Lost)?;
            match parse(&raw) {
                Some(frame) if frame.is_push() => self.on_push(frame),
                Some(frame) => return Ok(frame),
                None => {}
            }
        }
    }

    async fn request(&mut self, frame: Vec<u8>, wait: Duration, expected: impl Fn(&Frame) -> bool) -> Result<Frame, Fail> {
        self.write(frame).await?;
        let deadline = Instant::now() + wait;
        loop {
            match self.next_reply(deadline.saturating_duration_since(Instant::now())).await? {
                Frame::Error(code) => return Err(Fail::Refused(code)),
                reply if expected(&reply) => return Ok(reply),
                _ => {} // réponse tardive d'une commande précédente
            }
        }
    }

    fn on_push(&mut self, frame: Frame) {
        match frame {
            Frame::MessageWaiting => self.must_sync = true,
            Frame::Advert(key) | Frame::PathUpdated(key) => {
                if !self.to_refresh.contains(&key) {
                    self.to_refresh.push(key);
                }
            }
            Frame::Confirmed { tag, trip_ms } => (self.emit)(Event::Delivered { tag, trip_ms }),
            Frame::Heard(packet) => (self.emit)(Event::Heard(packet)),
            Frame::Trace { tag, snrs } if snrs.len() > 1 => (self.emit)(Event::LinkTested { tag, snr: snrs[0] }),
            Frame::NewAdvert(contact) => (self.emit)(Event::Contact { contact, saved: false }),
            Frame::ContactDeleted(key) => (self.emit)(Event::ContactRemoved(key)),
            Frame::ContactsFull => (self.emit)(Event::Notice(full())),
            _ => {}
        }
    }
}

fn full() -> String {
    t!("La mémoire des contacts du module est pleine.", "The module's contact memory is full.", "Het contactgeheugen van de module is vol.").into()
}

/// Une information manquante n'empêche pas d'utiliser le module ; une coupure, si.
fn keep_going(result: Result<(), Fail>) -> Result<(), Fail> {
    match result {
        Err(Fail::Lost) => Err(Fail::Lost),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim;
    use std::sync::{Arc, Mutex};

    /// Déroule une vraie session contre le module simulé et renvoie ce que l'interface recevrait.
    async fn play(commands: Vec<Command>, wait: Duration) -> Vec<Event> {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = seen.clone();
        let (tx, mut rx) = mpsc::unbounded_channel();
        for command in commands {
            tx.send(command).unwrap();
        }
        let session = Session::new(sim::start(), move |e| sink.lock().unwrap().push(e));
        let _ = timeout(wait, session.run(&mut rx)).await;
        drop(tx);
        let events = seen.lock().unwrap().clone();
        events
    }

    #[tokio::test(start_paused = true)]
    async fn first_sync_brings_everything() {
        let events = play(vec![], Duration::from_secs(5)).await;
        let has = |f: &dyn Fn(&Event) -> bool| events.iter().any(f);
        assert!(has(&|e| matches!(e, Event::Me(me) if me.name == "Balcon" && me.freq_khz == 869_618)));
        assert!(has(&|e| matches!(e, Event::Device(d) if d.pin == Some(123_456))));
        assert!(has(&|e| matches!(e, Event::Battery { mv: 3960, .. })));
        assert!(has(&|e| matches!(e, Event::Channel { name, .. } if name == "Public")));
        assert!(has(&|e| matches!(e, Event::Contact { contact, saved: true } if contact.hops == Some(0) && contact.position.is_some())));
        assert!(has(&|e| matches!(e, Event::Direct { .. })));
        assert!(has(&|e| matches!(e, Event::ChannelText { .. })));
        assert!(has(&|e| matches!(e, Event::Phase(Phase::Ready))));
    }

    async fn with_ready_session(script: Vec<(u64, Command)>, total: u64) -> Vec<Event> {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = seen.clone();
        let (tx, mut rx) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            for (after, command) in script {
                tokio::time::sleep(Duration::from_secs(after)).await;
                tx.send(command).unwrap();
            }
            std::future::pending::<()>().await;
        });
        let session = Session::new(sim::start(), move |e| sink.lock().unwrap().push(e));
        let _ = timeout(Duration::from_secs(total), session.run(&mut rx)).await;
        let events = seen.lock().unwrap().clone();
        events
    }

    #[tokio::test(start_paused = true)]
    async fn direct_message_is_sent_then_confirmed_then_answered() {
        let key = sim::key_of("Pierre");
        let send = Command::SendDirect { msg: 7, key, text: "Bonjour".into(), at: now(), attempt: 0 };
        let events = with_ready_session(vec![(10, send)], 25).await;
        let tag = events.iter().find_map(|e| match e {
            Event::Sent { msg: 7, tag, .. } => *tag,
            _ => None,
        });
        assert!(tag.is_some());
        assert!(events.iter().any(|e| matches!(e, Event::Delivered { tag: t, .. } if Some(*t) == tag)));
        assert!(events.iter().any(|e| matches!(e, Event::Direct { text, .. } if text.contains("Bonjour"))));
    }

    /// Un contact ajouté à la main : gardé, relu à la synchronisation suivante, et joignable.
    #[tokio::test(start_paused = true)]
    async fn a_contact_added_by_hand_stays_in_the_module() {
        let key = [0xC7; 32];
        let contact = Contact::by_hand(&key, crate::protocol::NodeKind::Chat, "🇧🇪 Jo", None, now());
        let send = Command::SendDirect { msg: 8, key, text: "?".into(), at: now(), attempt: 0 };
        let events = with_ready_session(vec![(10, Command::SaveContact(contact.clone())), (1, Command::Refresh), (2, send)], 20).await;
        let seen: Vec<&Contact> = events.iter().filter_map(|e| if let Event::Contact { contact, saved: true } = e { Some(contact) } else { None }).filter(|c| c.key == key).collect();
        assert_eq!(seen, [&contact, &contact]);
        assert!(events.iter().any(|e| matches!(e, Event::Sent { msg: 8, flood: true, .. })));
    }

    #[tokio::test(start_paused = true)]
    async fn the_clock_is_set_on_request() {
        let events = with_ready_session(vec![(10, Command::SetClock)], 15).await;
        assert_eq!(events.iter().filter(|e| matches!(e, Event::ClockAhead(0))).count(), 2);
        assert!(events.iter().any(|e| matches!(e, Event::Notice(text) if text == "Le module est à l'heure.")));
    }

    #[tokio::test(start_paused = true)]
    async fn channels_and_contacts_come_and_go() {
        let secret = [5; 16];
        let script = vec![
            (10, Command::SetChannel { index: 4, name: "Vélo".into(), secret }),
            (1, Command::SetChannel { index: 1, name: String::new(), secret: [0; 16] }),
            (1, Command::RemoveContact(sim::key_of("Pierre"))),
            (1, Command::RemoveContact(sim::key_of("Pierre"))),
            (1, Command::SetChannel { index: 200, name: "Trop loin".into(), secret }),
            (1, Command::Refresh),
        ];
        let events = with_ready_session(script, 25).await;
        assert!(events.iter().any(|e| matches!(e, Event::Channel { index: 4, name, secret: s } if name == "Vélo" && *s == secret)));
        assert!(events.iter().any(|e| matches!(e, Event::ChannelRemoved(1))));
        assert!(events.iter().any(|e| matches!(e, Event::ChannelRefused(200))));
        let removed = events.iter().filter(|e| matches!(e, Event::ContactRemoved(k) if *k == sim::key_of("Pierre"))).count();
        assert_eq!(removed, 1, "la seconde fois, le module ne le connaît plus");
        // Relu ensuite : il n'est plus dans la liste du module.
        let last = events.iter().rposition(|e| matches!(e, Event::ContactsTotal(_))).unwrap();
        assert!(!events[last..].iter().any(|e| matches!(e, Event::Contact { contact, .. } if contact.key == sim::key_of("Pierre"))));
    }

    #[tokio::test(start_paused = true)]
    async fn unknown_recipient_is_reported() {
        let send = Command::SendDirect { msg: 8, key: [0xEE; 32], text: "?".into(), at: now(), attempt: 0 };
        let events = with_ready_session(vec![(10, send)], 15).await;
        assert!(events.iter().any(|e| matches!(e, Event::SendFailed { msg: 8, .. })));
    }

    #[tokio::test(start_paused = true)]
    async fn rename_pin_and_channel_work() {
        let events = with_ready_session(
            vec![(10, Command::Rename("Terrasse".into())), (1, Command::SetPin(654_321)), (1, Command::SetPin(42)), (1, Command::SendChannel { msg: 9, index: 0, text: "Coucou".into(), at: now() })],
            20,
        )
        .await;
        assert!(events.iter().any(|e| matches!(e, Event::Me(me) if me.name == "Terrasse")));
        assert!(events.iter().any(|e| matches!(e, Event::PinChanged(654_321))));
        assert!(!events.iter().any(|e| matches!(e, Event::PinChanged(42))));
        assert!(events.iter().any(|e| matches!(e, Event::Sent { msg: 9, tag: None, .. })));
    }

    #[tokio::test(start_paused = true)]
    async fn position_and_sharing_are_read_back_from_the_module() {
        let sharing = Sharing { manual_add: 1, telemetry: 0x15, position: 0, multi_acks: 2 };
        let events = with_ready_session(vec![(10, Command::SetPosition { lat: 50.633333, lon: -5.566667 }), (1, Command::SetSharing(sharing))], 15).await;
        let last = events.iter().rev().find_map(|e| if let Event::Me(me) = e { Some(me.clone()) } else { None }).unwrap();
        assert_eq!((last.position, last.sharing), (Some((50.633333, -5.566667)), sharing));
        assert_eq!((last.freq_khz, last.name.as_str()), (869_618, "Balcon"));
    }

    #[tokio::test(start_paused = true)]
    async fn cut_link_ends_the_session() {
        let (tx, mut writes) = mpsc::unbounded_channel::<(Vec<u8>, WriteAck)>();
        let (frames, rx) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            let (_, ack) = writes.recv().await.unwrap();
            let _ = ack.send(Ok(()));
            drop(frames);
        });
        let (_keep, mut commands) = mpsc::unbounded_channel();
        assert!(matches!(Session::new(Link { tx, rx }, |_| {}).run(&mut commands).await, End::Lost));
    }
}
