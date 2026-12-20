//! Les écrans : connexion, messages, voisins, module.

pub mod about;
mod detail;
mod links;
mod place;

use crate::ble;
use crate::protocol::{hex, text_limit, Contact, DeviceInfo, Key, NodeKind, Packet, SelfInfo};
use crate::session::{now, Command, Event, Phase};
use crate::store::{channel_conv, direct_conv, Conv, Heard, History, KnownModule, Message, Status, Store, Via};
use crate::theme::{self, avatar, bold, button, finish, medium, palette, regular, Glyph, Look, Mark, Palette};
use crate::trace::{Secrets, Trace};
use crate::Options;
use chrono::{Datelike, Local, TimeZone};
use eframe::egui::{self, pos2, vec2, Align, Align2, Key as Keyboard, Layout, Modifiers, Rect, RichText, ScrollArea, Sense, Stroke, TextEdit, Ui, UiBuilder};
use std::collections::HashMap;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedSender;

const SIDE: f32 = 300.0;

fn built_at(exe: &std::path::Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(exe).ok()?.modified().ok()
}

struct Found {
    id: String,
    name: String,
    rssi: Option<i16>,
}

struct Node {
    contact: Contact,
    saved: bool,
    /// Revu pendant la synchronisation en cours.
    fresh: bool,
}

/// Tout ce que l'on sait du module connecté.
struct Live {
    id: String,
    name: String,
    demo: bool,
    me: Option<SelfInfo>,
    device: Option<DeviceInfo>,
    battery: Option<(u16, u32, u32)>,
    clock_ahead: u32,
    nodes: Vec<Node>,
    expected: u32,
    channels: Vec<(u8, String)>,
    secrets: Secrets,
    /// Paquets captés avant que le module ne se soit présenté.
    early: Vec<Packet>,
    pin_changed: bool,
}

impl Live {
    fn title(&self) -> &str {
        self.me.as_ref().map(|m| m.name.as_str()).filter(|n| !n.is_empty()).unwrap_or(&self.name)
    }
    fn node(&self, prefix: &[u8]) -> Option<&Node> {
        self.nodes.iter().find(|n| n.contact.key.starts_with(prefix))
    }
    fn node_of(&self, conv: &str) -> Option<&Node> {
        self.nodes.iter().find(|n| conv == direct_conv(&n.contact.key))
    }
    fn conv_name(&self, conv: &str) -> String {
        match conv.strip_prefix('#') {
            Some(channel) => channel.to_owned(),
            None => self.node_of(conv).map(|n| n.contact.name.clone()).unwrap_or_else(|| format!("Inconnu {}", &conv[1..conv.len().min(9)])),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Messages,
    Nodes,
}

#[derive(Clone, PartialEq)]
enum Pane {
    Empty,
    Chat(Conv),
    Node(Key),
    Module,
    /// Stations captées en direct.
    Map,
}

#[derive(Clone, Copy, PartialEq)]
enum Filter {
    All,
    People,
    Repeaters,
    Others,
}

impl Filter {
    fn keeps(self, kind: NodeKind) -> bool {
        match self {
            Filter::All => true,
            Filter::People => kind == NodeKind::Chat,
            Filter::Repeaters => kind == NodeKind::Repeater,
            Filter::Others => !matches!(kind, NodeKind::Chat | NodeKind::Repeater),
        }
    }
}

pub struct App {
    tx: UnboundedSender<Command>,
    rx: mpsc::Receiver<Event>,
    options: Options,
    p: Palette,
    store: Store,
    demo_history: History,
    unsaved_since: Option<Instant>,

    phase: Phase,
    target: String,
    found: Vec<Found>,
    searched: bool,
    error: Option<String>,
    live: Option<Live>,

    tab: Tab,
    pane: Pane,
    filter: Filter,
    search: String,
    drafts: HashMap<Conv, String>,
    focus_composer: bool,
    name_edit: Option<String>,
    pin_edit: String,
    pin_shown: bool,
    /// Messages envoyés dont l'accusé de réception est attendu.
    awaiting: Vec<(u64, Instant)>,
    toast: Option<(String, Instant)>,
    trace: Trace,
    /// Message dont le détail est affiché.
    detail: Option<u64>,

    tiles: crate::map::Tiles,
    map_view: Option<crate::map::View>,
    node_view: Option<(Key, crate::map::View)>,
    /// La personne va montrer sur la carte où est son module.
    placing: bool,
    probe: Option<links::Probe>,
    probe_count: u32,
    place: place::Placing,
    to_test: std::collections::VecDeque<Key>,

    /// Le programme et sa date au lancement, pour signaler qu'il a été remplacé depuis.
    program: Option<(std::path::PathBuf, std::time::SystemTime)>,
    outdated: bool,

    frames: u32,
    /// Images dessinées depuis que l'écran à capturer est en place.
    still: u32,
    shot_asked: bool,
}

impl App {
    pub fn new(ctx: &egui::Context, options: Options) -> Self {
        theme::install(ctx);
        #[cfg(all(target_os = "macos", not(test)))]
        crate::mac_about::install();
        if let Some(theme) = options.theme {
            ctx.set_theme(theme);
        }
        let (events, rx) = mpsc::channel();
        let repaint = ctx.clone();
        let events = std::sync::Mutex::new(events);
        let tx = ble::spawn(Arc::new(move |event| {
            if let Ok(events) = events.lock() {
                let _ = events.send(event);
            }
            repaint.request_repaint();
        }));
        // Une image de contrôle ne doit ni montrer les conversations, ni toucher au Bluetooth.
        let private = options.private();
        let mut store = if private { Store::default() } else { Store::load() };
        for message in store.modules.values_mut().flat_map(|h| &mut h.messages) {
            match message.status {
                Status::Sending => message.status = Status::Failed,
                Status::Sent if !message.tags.is_empty() => message.status = Status::Unconfirmed,
                _ => {}
            }
        }
        if options.screenshot.is_some() {
            // Une fenêtre jamais dessinée (écran verrouillé, par exemple) n'appelle plus rien : ce fil le signale à sa place.
            let _ = std::thread::Builder::new().name("garde".into()).spawn(|| {
                std::thread::sleep(Duration::from_secs(60));
                eprintln!("screenshot: aucune image obtenue");
                std::process::exit(1);
            });
        }
        let mut app = Self {
            tx,
            rx,
            p: palette(false),
            store,
            demo_history: History::default(),
            unsaved_since: None,
            phase: Phase::Idle,
            target: String::new(),
            found: vec![],
            searched: false,
            error: None,
            live: None,
            tab: Tab::Messages,
            pane: Pane::Empty,
            filter: Filter::All,
            search: String::new(),
            drafts: HashMap::new(),
            focus_composer: false,
            name_edit: None,
            pin_edit: String::new(),
            pin_shown: false,
            awaiting: vec![],
            toast: None,
            trace: Trace::default(),
            detail: None,
            tiles: Default::default(),
            map_view: None,
            node_view: None,
            placing: false,
            probe: None,
            probe_count: 0,
            place: Default::default(),
            to_test: Default::default(),
            program: crate::origin().and_then(|exe| built_at(&exe).map(|t| (exe, t))).filter(|_| !private),
            outdated: false,
            frames: 0,
            still: 0,
            shot_asked: false,
            options,
        };
        if app.options.demo {
            app.send(Command::Demo);
        } else if !private {
            if let Some(last) = app.store.last.clone() {
                app.connect(last.id, last.name);
            }
        }
        app
    }

    fn send(&self, command: Command) {
        let _ = self.tx.send(command);
    }

    fn connect(&mut self, id: String, name: String) {
        self.error = None;
        self.target = name.clone();
        self.phase = Phase::Connecting;
        self.send(Command::Connect { id, name });
    }

    fn online(&self) -> bool {
        matches!(self.phase, Phase::Syncing | Phase::Ready)
    }

    fn history(&mut self) -> Option<&mut History> {
        let live = self.live.as_ref()?;
        if live.demo {
            return Some(&mut self.demo_history);
        }
        let key = live.me.as_ref()?.key;
        Some(self.store.history(&key))
    }

    fn history_ref(&self) -> Option<&History> {
        let live = self.live.as_ref()?;
        if live.demo {
            return Some(&self.demo_history);
        }
        self.store.modules.get(&hex(&live.me.as_ref()?.key))
    }

    fn touch(&mut self) {
        self.unsaved_since.get_or_insert_with(Instant::now);
    }

    fn save(&mut self) {
        self.unsaved_since = None;
        if self.options.private() {
            return;
        }
        if self.store.save().is_err() {
            self.say("Les conversations n'ont pas pu être enregistrées sur cet ordinateur.");
        }
    }

    fn say(&mut self, text: impl Into<String>) {
        self.toast = Some((text.into(), Instant::now()));
    }

    // ---------------------------------------------------------------- événements

    fn on_event(&mut self, event: Event) {
        match event {
            Event::Phase(phase) => {
                if matches!(phase, Phase::Reconnecting) {
                    self.fail_pending();
                }
                if phase == Phase::Idle && self.phase == Phase::Scanning {
                    self.searched = true;
                }
                self.phase = phase;
            }
            Event::Found { id, name, rssi } => match self.found.iter_mut().find(|f| f.id == id) {
                Some(found) => {
                    found.name = name;
                    found.rssi = rssi.or(found.rssi);
                }
                None => self.found.push(Found { id, name, rssi }),
            },
            Event::Connected { id, name, demo } => {
                if self.live.as_ref().is_none_or(|l| l.id != id) {
                    self.demo_history = History::default();
                    self.pane = Pane::Empty;
                    self.trace = Trace::default();
                    self.stop_tests();
                    self.place = Default::default();
                    (self.map_view, self.node_view, self.placing) = (None, None, false);
                    self.detail = None;
                    self.live = Some(Live {
                        id,
                        name,
                        demo,
                        me: None,
                        device: None,
                        battery: None,
                        clock_ahead: 0,
                        nodes: vec![],
                        expected: 0,
                        channels: vec![],
                        secrets: Secrets::new(),
                        early: vec![],
                        pin_changed: false,
                    });
                }
            }
            Event::Closed(why) => {
                self.fail_pending();
                self.live = None;
                self.detail = None;
                self.phase = Phase::Idle;
                self.error = why;
                self.save();
            }
            Event::Notice(text) => self.say(text),
            Event::Sent { msg, tag, timeout_ms, flood } => {
                if tag.is_some() {
                    let wait = Duration::from_millis(timeout_ms as u64 * 3 / 2 + 2000);
                    self.awaiting.retain(|(id, _)| *id != msg);
                    self.awaiting.push((msg, Instant::now() + wait));
                }
                let conv = self.history_ref().and_then(|h| h.messages.iter().find(|m| m.id == msg)).map(|m| m.conv.clone());
                let path = conv.filter(|_| !flood).and_then(|c| self.live.as_ref()?.node_of(&c)?.contact.route());
                self.update_message(msg, |m| {
                    m.status = Status::Sent;
                    m.via = if flood { Some(Via::Flood) } else { path.map(Via::Path) };
                    m.tags.extend(tag);
                });
            }
            Event::SendFailed { msg, why } => {
                self.update_message(msg, |m| m.status = Status::Failed);
                self.say(why);
            }
            Event::Delivered { tag, trip_ms } => {
                let done = self.history().and_then(|h| h.messages.iter_mut().rev().find(|m| m.mine() && m.tags.contains(&tag))).map(|m| {
                    m.status = Status::Delivered;
                    m.trip_ms = Some(trip_ms);
                    m.id
                });
                if let Some(id) = done {
                    self.awaiting.retain(|(waiting, _)| *waiting != id);
                    self.touch();
                }
            }
            Event::Direct { from, hops, signer, at, text, snr } => {
                let author = signer.map(|s| {
                    let known = self.live.as_ref().and_then(|l| l.node(&s)).map(|n| n.contact.name.clone());
                    known.unwrap_or_else(|| hex(&s))
                });
                self.receive(direct_conv(&from), author, text, at, hops, snr);
            }
            Event::ChannelText { index, hops, at, text, snr } => {
                let Some(live) = &self.live else { return };
                let name = live.channels.iter().find(|c| c.0 == index).map(|c| c.1.clone()).unwrap_or_else(|| format!("Canal {index}"));
                // Le nom de l'expéditeur voyage dans le texte : « nom: message ».
                let (author, text) = match text.split_once(": ") {
                    Some((author, text)) if !author.is_empty() && author.len() <= 32 => (Some(author.to_owned()), text.to_owned()),
                    _ => (None, text),
                };
                self.receive(channel_conv(&name), author, text, at, hops, snr);
            }
            Event::Heard(packet) => self.heard(packet),
            Event::TestSent { tag, timeout_ms } => self.probe_sent(tag, timeout_ms),
            Event::LinkTested { tag, snr } => self.probe_answered(tag, snr),
            Event::TestRefused => self.stop_tests(),
            other => self.on_module_event(other),
        }
    }

    fn on_module_event(&mut self, event: Event) {
        let Some(live) = &mut self.live else { return };
        match event {
            Event::Me(me) => {
                let last = (!live.demo).then(|| KnownModule { id: live.id.clone(), name: if me.name.is_empty() { live.name.clone() } else { me.name.clone() } });
                live.me = Some(me);
                let early = std::mem::take(&mut live.early);
                if last.is_some() {
                    self.store.last = last;
                    self.touch();
                }
                for packet in early {
                    self.heard(packet);
                }
                self.place_confirmed();
            }
            Event::Device(device) => live.device = Some(device),
            Event::Battery { mv, used_kb, total_kb } => live.battery = Some((mv, used_kb, total_kb)),
            Event::ClockAhead(seconds) => live.clock_ahead = seconds,
            Event::ContactsTotal(total) => {
                live.expected = total;
                live.nodes.iter_mut().for_each(|n| n.fresh = false);
            }
            Event::Contact { contact, saved } => match live.nodes.iter_mut().find(|n| n.contact.key == contact.key) {
                Some(node) => {
                    node.contact = contact;
                    node.saved = saved;
                    node.fresh = true;
                }
                None => live.nodes.push(Node { contact, saved, fresh: true }),
            },
            Event::ContactsDone => {
                live.expected = 0;
                live.nodes.retain(|n| n.fresh || !n.saved);
            }
            Event::Channel { index, name, secret } => {
                live.secrets.insert(name.clone(), secret);
                match live.channels.iter_mut().find(|c| c.0 == index) {
                    Some(channel) => channel.1 = name,
                    None => live.channels.push((index, name)),
                }
            }
            Event::ContactRemoved(key) => live.nodes.retain(|n| n.contact.key != key),
            Event::PinChanged(pin) => {
                if let Some(device) = &mut live.device {
                    device.pin = Some(pin);
                }
                live.pin_changed = true;
                self.pin_edit.clear();
            }
            _ => {}
        }
    }

    /// Ce qu'il faut pour rattacher un paquet radio à un message.
    fn radio_context(&self) -> Option<(Secrets, Key)> {
        let live = self.live.as_ref()?;
        Some((live.secrets.clone(), live.me.as_ref()?.key))
    }

    /// Le module vient de capter un paquet, qu'il nous soit destiné ou non.
    fn heard(&mut self, packet: Packet) {
        let Some((secrets, me)) = self.radio_context() else {
            if let Some(live) = self.live.as_mut().filter(|l| l.early.len() < 100) {
                live.early.push(packet);
            }
            return;
        };
        let mut trace = std::mem::take(&mut self.trace);
        let source = self.probe_heard(&packet).or_else(|| packet.direct_source());
        let completed = self.history().is_some_and(|history| {
            if let Some(source) = source {
                history.direct.insert(source, Heard { at: now() as i64, snr: packet.snr, rssi: packet.rssi });
            }
            trace.hear(packet, history, &secrets, &me)
        });
        self.trace = trace;
        if completed {
            self.touch();
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn receive(&mut self, conv: Conv, author: Option<String>, text: String, at: u32, hops: Option<u8>, snr: Option<f32>) {
        let open = self.pane == Pane::Chat(conv.clone());
        let context = self.radio_context();
        let mut trace = std::mem::take(&mut self.trace);
        let mut added = false;
        if let Some(history) = self.history() {
            added = history.receive(conv.clone(), author, text, at, now() as i64, hops, snr);
            if let (true, Some((secrets, me)), Some(m)) = (added, &context, history.messages.last_mut()) {
                trace.claim(m, secrets, me);
                // Reçu d'une personne sans aucun relais : c'est elle que nous avons captée.
                if let (Some(0), Some(from), Some(r)) = (hops, conv.strip_prefix('@'), m.routes.first().filter(|r| r.flood)) {
                    let heard = Heard { at: now() as i64, snr: r.snr, rssi: r.rssi };
                    history.direct.insert(from.to_owned(), heard);
                }
            }
        }
        self.trace = trace;
        let Some(history) = self.history() else { return };
        if added {
            if !open {
                *history.unread.entry(conv).or_default() += 1;
            }
            self.touch();
        }
    }

    fn update_message(&mut self, id: u64, change: impl FnOnce(&mut Message)) {
        if let Some(message) = self.history().and_then(|h| h.messages.iter_mut().find(|m| m.id == id)) {
            change(message);
            self.touch();
        }
    }

    fn fail_pending(&mut self) {
        self.stop_tests();
        self.awaiting.clear();
        if let Some(history) = self.history() {
            for m in &mut history.messages {
                match m.status {
                    Status::Sending => m.status = Status::Failed,
                    Status::Sent if !m.tags.is_empty() => m.status = Status::Unconfirmed,
                    _ => {}
                }
            }
        }
    }

    fn open_chat(&mut self, conv: Conv) {
        if let Some(history) = self.history() {
            if history.unread.remove(&conv).is_some() {
                self.touch();
            }
        }
        self.tab = Tab::Messages;
        self.focus_composer = self.pane != Pane::Chat(conv.clone());
        self.pane = Pane::Chat(conv);
    }

    /// Envoie un message déjà inscrit dans la conversation.
    fn transmit(&mut self, id: u64) {
        let Some(m) = self.history_ref().and_then(|h| h.messages.iter().find(|m| m.id == id)).cloned() else { return };
        let Some(live) = &self.live else { return };
        let command = match m.conv.strip_prefix('#') {
            Some(name) => live.channels.iter().find(|c| c.1 == name).map(|c| Command::SendChannel { msg: id, index: c.0, text: m.text, at: m.at }),
            None => live.node_of(&m.conv).map(|n| Command::SendDirect { msg: id, key: n.contact.key, text: m.text, at: m.at, attempt: m.attempt }),
        };
        match command {
            Some(command) => {
                self.trace.sending(id);
                self.send(command);
            }
            None => {
                self.update_message(id, |m| m.status = Status::Failed);
                self.say("Ce destinataire n'est plus enregistré sur le module.");
            }
        }
    }

    fn write_message(&mut self, conv: &str, text: &str) {
        let Some(history) = self.history() else { return };
        let id = history.next_id();
        history.messages.push(Message { id, conv: conv.to_owned(), status: Status::Sending, author: None, text: text.to_owned(), at: now(), seen: now() as i64, ..Default::default() });
        self.touch();
        self.transmit(id);
    }

    // ---------------------------------------------------------------- connexion

    fn connect_screen(&mut self, ui: &mut Ui) {
        let p = self.p;
        let full = ui.max_rect();
        ui.painter().rect_filled(full, 0.0, p.bg);
        let width = 400.0;
        let column = Rect::from_min_size(pos2(full.center().x - width / 2.0, full.top()), vec2(width, full.height()));
        ui.scope_builder(UiBuilder::new().max_rect(column).layout(Layout::top_down(Align::Center)), |ui| {
            ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.set_width(width);
                ui.add_space((full.height() * 0.5 - 210.0).max(24.0));
                let (rect, _) = ui.allocate_exact_size(vec2(width, 116.0), Sense::hover());
                let busy = matches!(self.phase, Phase::Scanning | Phase::Connecting | Phase::Pairing);
                theme::beacon(ui.painter(), &p, rect.center(), busy.then(|| ui.input(|i| i.time) as f32));
                if busy {
                    ui.ctx().request_repaint_after(Duration::from_millis(33));
                }
                ui.add_space(12.0);
                match self.phase {
                    Phase::Connecting => {
                        self.headline(ui, &format!("Connexion à {}", self.target), "Gardez le module allumé et à proximité.");
                        self.cancel_button(ui);
                    }
                    Phase::Pairing => {
                        self.headline(ui, "Entrez le code PIN", "Votre ordinateur vous demande le code à 6 chiffres du module. Il est affiché sur son écran. S'il n'a pas d'écran, essayez 123456.");
                        ui.label(RichText::new("Si ce module est déjà appairé, la connexion se fait toute seule.").color(p.muted).size(13.0));
                        ui.add_space(8.0);
                        self.cancel_button(ui);
                    }
                    _ => self.search_panel(ui),
                }
                ui.add_space(24.0);
            });
        });
    }

    fn headline(&self, ui: &mut Ui, title: &str, text: &str) {
        ui.label(RichText::new(title).font(bold(24.0)));
        ui.add_space(2.0);
        ui.label(RichText::new(text).color(self.p.muted).size(14.5));
        ui.add_space(18.0);
    }

    fn cancel_button(&mut self, ui: &mut Ui) {
        if button(ui, &self.p, "Annuler", Look::Quiet, true).clicked() {
            self.send(Command::Disconnect);
        }
    }

    fn search_panel(&mut self, ui: &mut Ui) {
        let p = self.p;
        let scanning = self.phase == Phase::Scanning;
        if scanning {
            self.headline(ui, "Recherche en cours", "Allumez votre module MeshCore et gardez-le à proximité.");
        } else {
            self.headline(ui, "Connectez votre module", "Allumez votre module MeshCore et gardez-le à proximité.");
        }
        if let Some(error) = &self.error {
            ui.label(RichText::new(error).color(p.warn).size(13.5));
            ui.add_space(14.0);
        }

        let mut chosen = None;
        for found in &self.found {
            let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 56.0), Sense::click());
            ui.painter().rect_filled(rect, 12.0, if response.hovered() { p.tint } else { p.soft });
            avatar(ui.painter(), &p, rect.left_center() + vec2(32.0, 0.0), 16.0, Glyph::Node(NodeKind::Repeater), false);
            let name = ui.painter().layout(found.name.clone(), medium(14.5), p.ink, rect.width() - 190.0);
            ui.painter().galley(pos2(rect.left() + 60.0, rect.center().y - name.size().y / 2.0), name, p.ink);
            theme::signal_bars(ui.painter(), &p, pos2(rect.right() - 112.0, rect.center().y + 6.0), theme::bluetooth_level(found.rssi));
            ui.painter().text(rect.right_center() - vec2(16.0, 0.0), Align2::RIGHT_CENTER, "Connecter", medium(13.5), p.accent);
            if finish(ui, &p, response, rect, &format!("Connecter {}", found.name), true).clicked() {
                chosen = Some((found.id.clone(), found.name.clone()));
            }
        }
        if !self.found.is_empty() {
            ui.add_space(10.0);
        }
        if scanning {
            if button(ui, &p, "Arrêter la recherche", Look::Quiet, true).clicked() {
                self.send(Command::StopScan);
            }
        } else {
            if self.searched && self.found.is_empty() && self.error.is_none() {
                ui.label(RichText::new("Aucun module trouvé. Vérifiez qu'il est allumé et qu'aucun téléphone n'y est déjà connecté.").color(p.warn).size(13.5));
                ui.add_space(14.0);
            }
            if let Some(last) = self.store.last.clone() {
                if button(ui, &p, &format!("Reconnecter {}", last.name), Look::Primary, true).clicked() {
                    chosen = Some((last.id, last.name));
                }
                if button(ui, &p, "Rechercher un autre module", Look::Quiet, true).clicked() {
                    self.start_scan();
                }
            } else {
                let label = if self.searched { "Rechercher à nouveau" } else { "Rechercher mon module" };
                if button(ui, &p, label, Look::Primary, true).clicked() {
                    self.start_scan();
                }
            }
            ui.add_space(14.0);
            if button(ui, &p, "Essayer sans module", Look::Link, true).clicked() {
                self.error = None;
                self.send(Command::Demo);
            }
        }
        if let Some((id, name)) = chosen {
            self.connect(id, name);
        }
    }

    fn start_scan(&mut self) {
        self.error = None;
        self.searched = false;
        self.found.clear();
        self.phase = Phase::Scanning;
        self.send(Command::Scan);
    }

    // ---------------------------------------------------------------- colonne de gauche

    fn sidebar(&mut self, ui: &mut Ui) {
        let p = self.p;
        self.module_card(ui);
        if self.outdated {
            let text = ui.painter().layout("Une version plus récente est prête. Fermez puis rouvrez l'application pour en profiter.".into(), medium(12.5), p.warn, SIDE - 40.0);
            let (rect, response) = ui.allocate_exact_size(vec2(SIDE, text.size().y + 6.0), Sense::hover());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text.text()));
            ui.painter().galley(rect.min + vec2(20.0, 0.0), text.clone(), p.warn);
        }
        self.direct_block(ui);
        ui.add_space(12.0);
        self.tabs(ui);
        ui.add_space(4.0);
        match self.tab {
            Tab::Messages => self.conversations(ui),
            Tab::Nodes => self.nodes(ui),
        }
    }

    fn module_card(&mut self, ui: &mut Ui) {
        let p = self.p;
        let Some(live) = &self.live else { return };
        let (line, color) = match self.phase {
            Phase::Reconnecting => ("Reconnexion…".to_owned(), p.warn),
            Phase::Syncing if live.expected > 0 => (format!("Lecture des voisins, {} sur {}", live.nodes.iter().filter(|n| n.fresh).count(), live.expected), p.muted),
            Phase::Syncing => ("Synchronisation…".to_owned(), p.muted),
            _ => {
                let state = if live.demo { "Démo, module simulé" } else { "Connecté" };
                match live.battery.and_then(|b| charge(b.0)) {
                    Some(percent) => (format!("{state} · {percent} %"), p.muted),
                    None => (state.to_owned(), p.muted),
                }
            }
        };
        let name = ui.painter().layout(live.title().to_owned(), bold(17.0), p.ink, SIDE - 76.0);
        let line = ui.painter().layout(line, regular(12.5), color, SIDE - 76.0);
        let height = name.size().y + line.size().y + 30.0;
        let (rect, response) = ui.allocate_exact_size(vec2(SIDE, height), Sense::click());
        let selected = self.pane == Pane::Module;
        if selected || response.hovered() {
            ui.painter().rect_filled(rect.shrink2(vec2(8.0, 5.0)), 10.0, if selected { p.tint } else { p.hover });
        }
        let dot = if self.online() { p.accent } else { p.warn };
        ui.painter().circle_filled(pos2(rect.left() + 26.0, rect.top() + 14.0 + name.size().y / 2.0), 4.5, dot);
        let below = rect.top() + 15.0 + name.size().y;
        ui.painter().galley(pos2(rect.left() + 42.0, rect.top() + 13.0), name, p.ink);
        ui.painter().galley(pos2(rect.left() + 42.0, below), line, color);
        theme::chevron(ui.painter(), rect.right_center() - vec2(26.0, 0.0), p.muted);
        if finish(ui, &p, response, rect.shrink2(vec2(8.0, 5.0)), "Mon module", true).on_hover_text("Voir mon module").clicked() {
            self.pane = Pane::Module;
        }
    }

    fn tabs(&mut self, ui: &mut Ui) {
        let p = self.p;
        let (bar, _) = ui.allocate_exact_size(vec2(SIDE, 36.0), Sense::hover());
        let bar = bar.shrink2(vec2(16.0, 0.0));
        ui.painter().rect_filled(bar, 10.0, p.soft);
        let half = bar.width() / 2.0;
        for (i, (tab, label)) in [(Tab::Messages, "Messages"), (Tab::Nodes, "Voisins")].into_iter().enumerate() {
            let rect = Rect::from_min_size(bar.min + vec2(half * i as f32, 0.0), vec2(half, bar.height()));
            let response = ui.interact(rect, ui.scope_id().with(label), Sense::click());
            let on = self.tab == tab;
            if on {
                ui.painter().rect_filled(rect.shrink(3.0), 8.0, p.bg);
            }
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, medium(13.5), if on { p.ink } else { p.muted });
            if finish(ui, &p, response, rect, label, true).clicked() {
                self.tab = tab;
            }
        }
    }

    fn conversations(&mut self, ui: &mut Ui) {
        let p = self.p;
        let (Some(live), Some(history)) = (&self.live, self.history_ref()) else {
            self.hint(ui, "Les conversations arrivent.");
            return;
        };
        let mut convs: Vec<Conv> = live.channels.iter().map(|c| channel_conv(&c.1)).collect();
        for m in &history.messages {
            if !convs.contains(&m.conv) {
                convs.push(m.conv.clone());
            }
        }
        if let Pane::Chat(conv) = &self.pane {
            if !convs.contains(conv) {
                convs.push(conv.clone());
            }
        }
        convs.sort_by_key(|c| std::cmp::Reverse(history.last(c).map_or(-1, |m| m.id as i64)));

        let mut open = None;
        ScrollArea::vertical().id_salt("convs").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if convs.is_empty() {
                self.hint(ui, "Aucun canal sur ce module pour l'instant.");
            }
            for conv in &convs {
                let last = history.last(conv);
                let unread = history.unread.get(conv).copied().unwrap_or(0);
                let name = live.conv_name(conv);
                let glyph = if conv.starts_with('#') { Glyph::Channel } else { Glyph::Node(live.node_of(conv).map_or(NodeKind::Chat, |n| n.contact.kind)) };
                let preview = match last {
                    Some(m) => {
                        let who = if m.mine() { Some("Vous") } else { m.author.as_deref() };
                        who.map_or(m.text.clone(), |w| format!("{w} : {}", m.text))
                    }
                    None => "Aucun message".into(),
                };
                let when = last.map(|m| short_time(m.seen.min(shown_at(m)))).unwrap_or_default();
                let selected = self.pane == Pane::Chat(conv.clone());
                if row(ui, &p, Row { glyph, name: &name, line: &preview, when: &when, badge: unread, selected, faded: false }) {
                    open = Some(conv.clone());
                }
            }
        });
        if let Some(conv) = open {
            self.open_chat(conv);
        }
    }

    fn hint(&self, ui: &mut Ui, text: &str) {
        ui.add_space(18.0);
        ui.horizontal(|ui| {
            ui.add_space(20.0);
            ui.add(egui::Label::new(RichText::new(text).color(self.p.muted).size(13.5)).wrap());
        });
    }

    fn nodes(&mut self, ui: &mut Ui) {
        let p = self.p;
        ui.horizontal(|ui| {
            ui.add_space(16.0);
            let field = TextEdit::singleline(&mut self.search).hint_text(RichText::new("Chercher un nom").color(p.muted)).margin(vec2(12.0, 8.0)).desired_width(SIDE - 32.0);
            ui.add(field);
        });
        let Some(live) = &self.live else { return };
        let count = |f: Filter| live.nodes.iter().filter(|n| f.keeps(n.contact.kind)).count();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_space(12.0);
            for (filter, label) in [(Filter::All, "Tous"), (Filter::People, "Contacts"), (Filter::Repeaters, "Relais"), (Filter::Others, "Autres")] {
                let on = self.filter == filter;
                let color = if on { p.accent } else { p.muted };
                let text = ui.painter().layout_no_wrap(format!("{label} {}", count(filter)), medium(12.5), color);
                let (rect, response) = ui.allocate_exact_size(vec2(text.size().x + 13.0, 28.0), Sense::click());
                if on {
                    ui.painter().rect_filled(rect, 8.0, p.tint);
                }
                ui.painter().galley(rect.center() - text.size() / 2.0, text, color);
                if finish(ui, &p, response, rect, label, true).clicked() {
                    self.filter = filter;
                }
            }
        });

        let wanted = self.search.trim().to_lowercase();
        let mut list: Vec<&Node> = live
            .nodes
            .iter()
            .filter(|n| self.filter.keeps(n.contact.kind))
            .filter(|n| wanted.is_empty() || n.contact.name.to_lowercase().contains(&wanted) || hex(&n.contact.key).starts_with(&wanted))
            .collect();
        list.sort_by_key(|n| std::cmp::Reverse(heard_at(&n.contact).unwrap_or(0)));

        let mut open = None;
        ScrollArea::vertical().id_salt("nodes").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if list.is_empty() {
                let text = if !wanted.is_empty() {
                    "Aucun voisin ne porte ce nom."
                } else if self.phase == Phase::Syncing {
                    "Lecture des voisins…"
                } else {
                    "Aucun voisin entendu pour l'instant. Ils apparaissent dès que leur annonce parvient à votre module."
                };
                self.hint(ui, text);
            }
            let mut group = "";
            for node in list {
                let heard = heard_at(&node.contact);
                let title = age_group(heard);
                if title != group {
                    group = title;
                    ui.add_space(10.0);
                    let (rect, _) = ui.allocate_exact_size(vec2(SIDE, 22.0), Sense::hover());
                    ui.painter().text(rect.left_center() + vec2(20.0, 0.0), Align2::LEFT_CENTER, title, medium(12.0), p.muted);
                }
                let c = &node.contact;
                let line = format!("{} · {}", kind_name(c.kind), hops_text(c.hops));
                let when = heard.map(ago_short).unwrap_or_default();
                let selected = self.pane == Pane::Node(c.key);
                let name = if c.name.is_empty() { "Sans nom" } else { &c.name };
                if row(ui, &p, Row { glyph: Glyph::Node(c.kind), name, line: &line, when: &when, badge: 0, selected, faded: !node.saved }) {
                    open = Some(c.key);
                }
            }
            ui.add_space(12.0);
        });
        if let Some(key) = open {
            self.pane = Pane::Node(key);
        }
    }

    // ---------------------------------------------------------------- panneau principal

    fn content(&mut self, ui: &mut Ui) {
        match self.pane.clone() {
            Pane::Empty => {
                let text = if self.phase == Phase::Syncing { "Lecture du module en cours." } else { "Choisissez une conversation ou un voisin." };
                ui.painter().text(ui.max_rect().center(), Align2::CENTER_CENTER, text, regular(15.0), self.p.muted);
            }
            Pane::Chat(conv) => self.chat(ui, &conv),
            Pane::Node(key) => self.page(ui, |app, ui| app.node_page(ui, &key)),
            Pane::Module => self.page(ui, |app, ui| app.module_page(ui)),
            Pane::Map => self.map_page(ui),
        }
    }

    fn page(&mut self, ui: &mut Ui, body: impl FnOnce(&mut Self, &mut Ui)) {
        ScrollArea::vertical().id_salt("page").auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(34.0);
            ui.horizontal(|ui| {
                ui.add_space(40.0);
                ui.vertical(|ui| {
                    ui.set_width((ui.available_width() - 40.0).min(560.0));
                    body(self, ui);
                    ui.add_space(40.0);
                });
            });
        });
    }

    fn chat(&mut self, ui: &mut Ui, conv: &str) {
        let p = self.p;
        let area = ui.max_rect();
        let Some(live) = &self.live else { return };
        let channel = conv.starts_with('#');
        let node = live.node_of(conv);
        let title = live.conv_name(conv);
        let subtitle = match node {
            _ if channel && title == "Public" => "Canal public, lisible par tout le réseau".to_owned(),
            _ if channel => "Canal, lisible par ceux qui en ont la clé".to_owned(),
            Some(n) => format!("{} · {}", kind_name(n.contact.kind), hops_text(n.contact.hops)),
            None => "Contact inconnu du module".to_owned(),
        };
        let blocked = match node {
            _ if !self.online() => Some("Vous pourrez écrire dès que le module sera reconnecté."),
            _ if channel => None,
            None => Some("Pour répondre, votre module doit d'abord recevoir l'annonce de ce contact."),
            Some(n) if !n.saved => Some("Ajoutez d'abord ce contact au module, depuis l'onglet Voisins."),
            Some(n) if n.contact.kind != NodeKind::Chat => Some("Les salons, relais et capteurs demandent un mot de passe, pas encore pris en charge ici."),
            _ => None,
        };
        let limit = text_limit(channel, live.title());

        // En-tête
        let head = Rect::from_min_size(area.min, vec2(area.width(), 66.0));
        ui.painter().text(head.left_top() + vec2(28.0, 14.0), Align2::LEFT_TOP, &title, bold(17.0), p.ink);
        ui.painter().text(head.left_top() + vec2(28.0, 38.0), Align2::LEFT_TOP, subtitle, regular(12.5), p.muted);
        ui.painter().hline(head.x_range(), head.bottom(), Stroke::new(1.0, p.line));

        // Saisie, dont la hauteur suit le texte
        let draft = self.drafts.entry(conv.to_owned()).or_default();
        let field_width = area.width() - 28.0 * 2.0 - 52.0;
        let text_height = ui.painter().layout(draft.clone(), regular(14.5), p.ink, field_width - 28.0).size().y;
        let field_height = text_height.clamp(18.0, 110.0) + 22.0;
        let foot_height = field_height + 38.0;
        let foot = Rect::from_min_max(pos2(area.left(), area.bottom() - foot_height), area.max);

        let size = draft.trim().len();
        let too_long = size.saturating_sub(limit);
        let mut send = false;
        if let Some(why) = blocked {
            ui.painter().text(foot.center(), Align2::CENTER_CENTER, why, regular(13.5), p.muted);
        } else {
            let field = Rect::from_min_size(foot.min + vec2(28.0, 10.0), vec2(field_width, field_height));
            let edit = TextEdit::multiline(draft)
                .id_salt(("composer", conv))
                .hint_text(RichText::new("Écrire un message").color(p.muted))
                .font(regular(14.5))
                .desired_rows(1)
                .desired_width(field_width)
                .margin(vec2(14.0, 11.0))
                .return_key(egui::KeyboardShortcut::new(Modifiers::SHIFT, Keyboard::Enter));
            let response = ui.scope_builder(UiBuilder::new().max_rect(field), |ui| ScrollArea::vertical().id_salt("draft").max_height(field_height).show(ui, |ui| ui.add(edit)).inner).inner;
            if self.detail.is_none() && std::mem::take(&mut self.focus_composer) {
                response.request_focus();
            }
            if self.detail.is_none() && response.has_focus() && ui.input(|i| i.key_pressed(Keyboard::Enter) && !i.modifiers.shift) {
                send = true;
            }
            if too_long > 0 {
                ui.painter().rect_stroke(field, 10.0, Stroke::new(1.5, p.warn), egui::StrokeKind::Inside);
            }
            let ready = size > 0 && too_long == 0;
            let spot = Rect::from_center_size(pos2(field.right() + 32.0, field.bottom() - 20.0), vec2(40.0, 40.0));
            let click = ui.interact(spot, ui.scope_id().with("send"), if ready { Sense::click() } else { Sense::hover() });
            ui.painter().circle_filled(spot.center(), 19.0, if ready { p.accent } else { p.soft });
            theme::send_arrow(ui.painter(), spot.center(), if ready { p.on_accent } else { p.muted });
            send |= finish(ui, &p, click, spot, "Envoyer", ready).clicked();
            send &= ready;
            if size > 0 {
                let (text, color) = match too_long {
                    0 => (format!("{size} / {limit}"), p.muted),
                    1 => ("1 caractère de trop".to_owned(), p.warn),
                    n => (format!("Trop long d'environ {n} caractères"), p.warn),
                };
                ui.painter().text(pos2(field.right() - 4.0, field.bottom() + 5.0), Align2::RIGHT_TOP, text, regular(11.5), color);
            }
        }
        if send {
            let text = std::mem::take(self.drafts.get_mut(conv).expect("draft")).trim().to_owned();
            self.write_message(conv, &text);
            self.focus_composer = true;
        }

        // Messages
        let middle = Rect::from_min_max(pos2(area.left(), head.bottom() + 1.0), pos2(area.right(), foot.top()));
        let (mut resend, mut detail) = (None, None);
        let online = self.online();
        ui.scope_builder(UiBuilder::new().max_rect(middle), |ui| {
            ui.set_clip_rect(middle);
            ScrollArea::vertical().id_salt(("chat", conv)).auto_shrink([false, false]).stick_to_bottom(true).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let mut before: Option<&Message> = None;
                let messages: Vec<&Message> = self.history_ref().map(|h| h.messages.iter().filter(|m| m.conv == conv).collect()).unwrap_or_default();
                if messages.is_empty() {
                    ui.add_space(middle.height() * 0.5 - 12.0);
                    ui.vertical_centered(|ui| ui.label(RichText::new("Aucun message pour l'instant.").color(p.muted)));
                }
                for m in messages {
                    match bubble(ui, &p, m, before, online) {
                        Some(Act::Resend) => resend = Some(m.id),
                        Some(Act::Detail) => detail = Some(m.id),
                        None => {}
                    }
                    before = Some(m);
                }
                ui.add_space(14.0);
            });
        });
        if detail.is_some() {
            self.detail = detail;
        }
        if let Some(id) = resend {
            // Même horodatage, essai suivant : le destinataire ne verra pas de doublon.
            self.update_message(id, |m| {
                m.status = Status::Sending;
                m.attempt = m.attempt.wrapping_add(1);
                m.packet = None;
            });
            self.transmit(id);
        }
    }

    fn node_page(&mut self, ui: &mut Ui, key: &Key) {
        let p = self.p;
        let Some(live) = &self.live else { return };
        let Some(node) = live.nodes.iter().find(|n| n.contact.key == *key) else {
            ui.label(RichText::new("Ce voisin n'est plus enregistré sur le module.").color(p.muted));
            return;
        };
        let c = node.contact.clone();
        let (saved, signal) = (node.saved, self.direct_relays().into_iter().find(|r| r.key == Some(*key)).map(|r| r.signal).or_else(|| self.history_ref()?.direct.get(&hex(key)).copied()));
        let distance = self.my_position().zip(c.position).map(|(a, b)| distance_km(a, b));
        let online = self.online();
        let testable = signal.is_some() && matches!(c.kind, NodeKind::Repeater | NodeKind::Room);
        let hears = self.hears(key, &self.direct_relays());
        let (testing, running) = (self.testing(key), self.test_running());

        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(56.0, 56.0), Sense::hover());
            avatar(ui.painter(), &p, rect.center(), 28.0, Glyph::Node(c.kind), false);
            ui.add_space(6.0);
            ui.vertical(|ui| {
                ui.add_space(5.0);
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(RichText::new(if c.name.is_empty() { "Sans nom" } else { &c.name }).font(bold(22.0)));
                ui.label(RichText::new(kind_long(c.kind)).color(p.muted));
            });
        });
        ui.add_space(18.0);
        let mut copied = false;
        ui.horizontal(|ui| {
            if !saved {
                if button(ui, &p, "Ajouter au module", Look::Primary, online).clicked() {
                    self.send(Command::SaveContact(c.clone()));
                }
            } else if c.kind == NodeKind::Chat && button(ui, &p, "Écrire un message", Look::Primary, true).clicked() {
                self.open_chat(direct_conv(key));
            }
            if testable {
                let test = button(ui, &p, if testing { "Test en cours…" } else { "Tester la liaison" }, Look::Primary, online && !running);
                if if running && !testing { test.on_hover_text(links::ONE_AT_A_TIME) } else { test }.clicked() {
                    self.test_links(vec![*key]);
                }
            }
            if button(ui, &p, "Copier la clé publique", Look::Quiet, true).clicked() {
                ui.ctx().copy_text(hex(key));
                copied = true;
            }
        });
        if copied {
            self.say("Clé publique copiée.");
        }
        ui.add_space(16.0);
        if let Some(at) = c.position {
            self.node_map(ui, key, c.kind, if c.name.is_empty() { "Sans nom" } else { &c.name }, at);
            ui.add_space(8.0);
        }

        let heard = heard_at(&c).map(|t| format!("Il y a {}", ago_long(t))).unwrap_or_else(|| "Date inconnue".into());
        fact(ui, &p, "Dernière annonce", &heard);
        let path = match c.hops {
            Some(0) => "Direct, sans relais".to_owned(),
            Some(n) => format!("Passe par {n} relais"),
            None => "Pas encore connu. Le premier message cherchera la route.".to_owned(),
        };
        fact(ui, &p, "Chemin", &path);
        if let Some(Heard { snr, rssi, .. }) = signal {
            fact(ui, &p, "Réception (RX)", &detail::signal_text(rssi, snr));
            if testable {
                fact(ui, &p, "Émission (TX)", &links::hears_text(hears));
            }
        }
        if let Some((lat, lon)) = c.position {
            fact(ui, &p, "Position", &format!("{lat:.4}, {lon:.4}"));
            if let Some(km) = distance {
                let text = if km < 1.0 { format!("{} m", (km * 100.0).round() * 10.0) } else { format!("{} km", decimal(km, 1)) };
                fact(ui, &p, "Distance", &text);
            }
        } else {
            fact(ui, &p, "Position", "Non partagée");
        }
        if c.favourite {
            fact(ui, &p, "Favori", "Oui");
        }
        fact(ui, &p, "Clé publique", &grouped(key));
    }

    fn module_page(&mut self, ui: &mut Ui) {
        let p = self.p;
        let online = self.online();
        let Some(live) = &self.live else { return };
        let me = live.me.clone().unwrap_or_default();
        let device = live.device.clone();
        let (battery, clock_ahead, pin_changed) = (live.battery, live.clock_ahead, live.pin_changed);
        let title = live.title().to_owned();

        // Nom
        if let Some(mut name) = self.name_edit.take() {
            let mut keep = true;
            ui.horizontal(|ui| {
                let field = ui.add(TextEdit::singleline(&mut name).font(medium(16.0)).margin(vec2(12.0, 9.0)).desired_width(260.0));
                // Le module garde 31 octets au plus.
                while name.len() > 31 {
                    name.pop();
                }
                let ready = online && !name.trim().is_empty();
                let enter = field.lost_focus() && ui.input(|i| i.key_pressed(Keyboard::Enter));
                if (button(ui, &p, "Enregistrer", Look::Primary, ready).clicked() || enter) && ready {
                    self.send(Command::Rename(name.trim().to_owned()));
                    keep = false;
                }
                keep &= !button(ui, &p, "Annuler", Look::Quiet, true).clicked();
            });
            if keep {
                self.name_edit = Some(name);
            }
        } else {
            ui.label(RichText::new(&title).font(bold(24.0)));
            ui.horizontal(|ui| {
                ui.set_min_height(26.0);
                ui.spacing_mut().item_spacing.x = 10.0;
                if let Some(d) = device.as_ref().filter(|d| !d.model.is_empty()) {
                    ui.label(RichText::new(&d.model).color(p.muted));
                }
                if button(ui, &p, "Renommer", Look::Link, online).clicked() {
                    self.name_edit = Some(title.clone());
                }
            });
        }
        self.place_section(ui, &me);
        ui.add_space(22.0);

        if let Some((mv, used, total)) = battery {
            let volts = format!("{} V", decimal(mv as f64 / 1000.0, 2));
            let text = match charge(mv) {
                Some(percent) => format!("Environ {percent} % ({volts})"),
                None => "Non mesurée".into(),
            };
            fact(ui, &p, "Batterie", &text);
            if total > 0 {
                fact(ui, &p, "Mémoire", &format!("{} % utilisés", used as u64 * 100 / total as u64));
            }
        }
        if let Some(d) = device.as_ref().filter(|d| !d.version.is_empty()) {
            fact(ui, &p, "Micrologiciel", &d.version);
        }
        if me.freq_khz > 0 {
            let radio = format!("{} MHz, bande {} kHz, SF{}, CR{}, {} dBm", decimal(me.freq_khz as f64 / 1000.0, 3), decimal(me.bandwidth_hz as f64 / 1000.0, 1), me.spreading, me.coding, me.tx_power);
            fact(ui, &p, "Radio", &radio);
        }
        if clock_ahead > 120 {
            fact(ui, &p, "Horloge", &format!("En avance de {}", duration(clock_ahead as i64)));
        }
        if me.key != [0; 32] {
            fact(ui, &p, "Clé publique", &grouped(&me.key));
        }

        self.section(ui, "Se faire connaître", "Les autres doivent recevoir votre annonce avant de pouvoir vous écrire.");
        ui.horizontal(|ui| {
            if button(ui, &p, "Aux voisins directs", Look::Primary, online).clicked() {
                self.send(Command::Advert { whole_mesh: false });
            }
            if button(ui, &p, "À tout le réseau", Look::Quiet, online).on_hover_text("Chaque relais répète l'annonce : à utiliser avec modération.").clicked() {
                self.send(Command::Advert { whole_mesh: true });
            }
        });

        if let Some(pin) = device.and_then(|d| d.pin) {
            self.section(ui, "Code PIN Bluetooth", "Il est demandé au premier appairage avec un téléphone ou un ordinateur.");
            ui.horizontal(|ui| {
                ui.set_min_height(26.0);
                let shown = match pin {
                    0 => "Choisi au hasard et affiché sur l'écran du module".to_owned(),
                    _ if self.pin_shown => format!("{pin:06}"),
                    _ => "••••••".to_owned(),
                };
                ui.label(RichText::new(shown).font(medium(15.0)));
                if pin != 0 && button(ui, &p, if self.pin_shown { "Masquer" } else { "Afficher" }, Look::Link, true).clicked() {
                    self.pin_shown = !self.pin_shown;
                }
            });
            ui.horizontal(|ui| {
                ui.add(TextEdit::singleline(&mut self.pin_edit).hint_text(RichText::new("Nouveau code").color(p.muted)).margin(vec2(12.0, 10.0)).desired_width(130.0));
                self.pin_edit.retain(|c| c.is_ascii_digit());
                self.pin_edit.truncate(6);
                let wanted = self.pin_edit.parse::<u32>().ok().filter(|n| (100_000..=999_999).contains(n));
                if button(ui, &p, "Changer le code", Look::Quiet, online && wanted.is_some()).clicked() {
                    if let Some(pin) = wanted {
                        self.send(Command::SetPin(pin));
                    }
                }
            });
            if self.pin_edit.len() == 6 && self.pin_edit.starts_with('0') {
                ui.label(RichText::new("Le code ne peut pas commencer par 0.").color(p.warn).size(13.0));
            }
            if pin_changed {
                ui.label(RichText::new("Nouveau code enregistré. Il s'appliquera après un redémarrage du module.").color(p.accent).size(13.5));
                if button(ui, &p, "Redémarrer le module", Look::Quiet, online).clicked() {
                    if let Some(live) = &mut self.live {
                        live.pin_changed = false;
                    }
                    self.send(Command::Reboot);
                }
            }
        }

        ui.add_space(30.0);
        ui.horizontal(|ui| {
            if button(ui, &p, if self.phase == Phase::Reconnecting { "Arrêter la reconnexion" } else { "Se déconnecter" }, Look::Quiet, true).clicked() {
                self.send(Command::Disconnect);
            }
            if button(ui, &p, "Actualiser", Look::Link, self.phase == Phase::Ready).clicked() {
                self.send(Command::Refresh);
            }
        });

        // macOS a sa fenêtre « About » dans le menu ; ailleurs, la signature trouve sa place ici.
        if !cfg!(target_os = "macos") {
            self.section(ui, "À propos", "Messagerie de bureau pour modules MeshCore.");
            about::about(ui, &p);
        }
    }

    fn section(&self, ui: &mut Ui, title: &str, text: &str) {
        ui.add_space(28.0);
        ui.label(RichText::new(title).font(bold(16.0)));
        ui.add_space(-4.0);
        ui.label(RichText::new(text).color(self.p.muted).size(13.5));
        ui.add_space(4.0);
    }

    fn show_toast(&mut self, ui: &mut Ui) {
        let Some((text, since)) = &self.toast else { return };
        let left = Duration::from_secs(5).saturating_sub(since.elapsed());
        if left.is_zero() {
            self.toast = None;
            return;
        }
        ui.ctx().request_repaint_after(left);
        let p = self.p;
        let area = ui.max_rect();
        let text = ui.painter().layout(text.clone(), medium(13.5), p.bg, (area.width() - 120.0).max(200.0));
        let size = text.size() + vec2(32.0, 20.0);
        let rect = Rect::from_min_size(pos2(area.center().x - size.x / 2.0, area.top() + 78.0), size);
        ui.painter().rect_filled(rect, 10.0, p.ink);
        ui.painter().galley(rect.min + vec2(16.0, 10.0), text, p.bg);
    }

    // ---------------------------------------------------------------- contrôle par image

    /// Place l'application sur un écran donné, pour vérifier son apparence.
    fn stage(&mut self) {
        let Some(view) = self.options.view.clone() else { return };
        match view.as_str() {
            "pairing" => self.phase = Phase::Pairing,
            "found" => {
                self.phase = Phase::Scanning;
                self.found = vec![Found { id: "1".into(), name: "MeshCore-🇧🇪 Balcon 🌲".into(), rssi: Some(-58) }, Found { id: "2".into(), name: "MeshCore-A41F".into(), rssi: Some(-84) }];
            }
            "error" => {
                self.searched = true;
                self.error = Some("Le Bluetooth est éteint ou n'est pas autorisé pour cette application. Vérifiez-le dans les réglages du système, puis réessayez.".into());
            }
            _ if self.phase != Phase::Ready => return,
            "public" => self.open_chat(channel_conv("Public")),
            "chat" => {
                let pierre = direct_conv(&crate::sim::key_of("Pierre"));
                self.open_chat(pierre.clone());
                self.write_message(&pierre, "Oui, elle est en place. Viens vers 19 h, je te montrerai le réglage !");
                let juda = direct_conv(&crate::sim::key_of("Juda"));
                self.write_message(&juda, "Il y a quelqu'un ?");
                self.drafts.insert(pierre, "À ce soir".into());
            }
            "detail" | "detail-mine" | "detail-unknown" => {
                self.open_chat(channel_conv(if view == "detail-unknown" { "#randonnée" } else { "Public" }));
                let wanted = |m: &&Message| if view == "detail-mine" { m.routes.len() > 1 && m.mine() } else { m.author.as_deref() != Some("Luc") };
                if view == "detail-mine" && !self.history_ref().is_some_and(|h| h.messages.iter().any(|m| m.mine())) {
                    self.write_message(&channel_conv("Public"), "Bien reçu, je monte demain.");
                }
                let Pane::Chat(conv) = &self.pane else { return };
                self.detail = self.history_ref().and_then(|h| h.messages.iter().rev().filter(|m| m.conv == *conv).find(wanted)).map(|m| m.id);
                if self.detail.is_none() {
                    return;
                }
            }
            "map" => {
                self.pane = Pane::Map;
                let keys = ["Relais Citadelle", "Relais Cointe"].map(crate::sim::key_of).to_vec();
                self.test_links(keys);
            }
            "place" => {
                self.pane = Pane::Map;
                self.placing = true;
            }
            "status" => {
                let conv = direct_conv(&crate::sim::key_of("Pierre"));
                let t = now();
                if let Some(h) = self.history() {
                    h.messages.retain(|m| m.conv != conv);
                    let mine = [(Status::Delivered, "Je suis en bas."), (Status::Unconfirmed, "Tu me reçois ?"), (Status::Failed, "Je réessaie."), (Status::Sending, "Et maintenant ?")];
                    for (status, text) in mine {
                        let id = h.next_id();
                        h.messages.push(Message { id, conv: conv.clone(), status, text: text.into(), at: t, seen: t as i64, ..Default::default() });
                    }
                    h.receive(conv.clone(), None, "Je te reçois maintenant.".into(), t, t as i64, Some(1), None);
                }
                self.open_chat(conv);
            }
            "lost" => {
                self.open_chat(channel_conv("Public"));
                self.phase = Phase::Reconnecting;
            }
            "nodes" => {
                self.tab = Tab::Nodes;
                self.pane = Pane::Node(crate::sim::key_of("Relais Citadelle"));
            }
            "module" => self.pane = Pane::Module,
            "module-place" => {
                self.pane = Pane::Module;
                self.place.spot = Some((50.6445, 5.5775));
            }
            _ => {}
        }
        self.options.view = None;
    }

    fn take_shot(&mut self, ctx: &egui::Context) {
        let Some(path) = self.options.screenshot.clone() else { return };
        ctx.request_repaint();
        self.frames += 1;
        // En démo, on attend que l'écran voulu soit en place et que le module simulé ait répondu.
        let answered = match &self.pane {
            _ if self.detail.is_some() => true,
            Pane::Chat(conv) => self.history_ref().and_then(|h| h.last(conv)).is_none_or(|m| !m.mine()),
            _ => self.probe.is_none() && self.to_test.is_empty() && !self.tiles.pending(),
        };
        let settled = !self.options.demo || (self.options.view.is_none() && self.live.is_some() && self.phase != Phase::Syncing && answered);
        self.still = if settled { self.still + 1 } else { 0 };
        // Le temps que les ouvertures en fondu se terminent.
        if self.frames >= 120 && self.still >= 40 && !self.shot_asked {
            self.shot_asked = true;
            ctx.request_screenshot(move |image| {
                let code = match write_png(&path, &image) {
                    Ok(()) => 0,
                    Err(error) => {
                        eprintln!("screenshot: {error}");
                        1
                    }
                };
                std::process::exit(code);
            });
        }
    }
}

fn write_png(path: &std::path::Path, image: &egui::ColorImage) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(folder) = path.parent().filter(|f| !f.as_os_str().is_empty()) {
        std::fs::create_dir_all(folder)?;
    }
    let bytes: Vec<u8> = image.pixels().iter().flat_map(|c| c.to_array()).collect();
    image::save_buffer_with_format(path, &bytes, image.resolution()[0] as u32, image.resolution()[1] as u32, image::ColorType::Rgba8, image::ImageFormat::Png)?;
    Ok(())
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.tick(ctx);
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.draw(ui);
    }

    fn on_exit(&mut self) {
        self.fail_pending();
        self.save();
        self.send(Command::Disconnect);
        // Laisse au module le temps de savoir qu'il est libre.
        if self.live.as_ref().is_some_and(|l| !l.demo) {
            std::thread::sleep(Duration::from_millis(300));
        }
    }
}

impl App {
    #[cfg(target_os = "macos")]
    fn check_about(&mut self, ctx: &egui::Context) {
        let Some(file) = self.options.check_about.clone() else { return };
        ctx.request_repaint();
        self.frames += 1;
        match self.frames {
            30 => crate::mac_about::choose(),
            90 => std::process::exit(if crate::mac_about::inspect(&file).is_some() { 0 } else { 1 }),
            _ => {}
        }
    }

    fn tick(&mut self, ctx: &egui::Context) {
        #[cfg(target_os = "macos")]
        self.check_about(ctx);
        self.watch_probe(ctx);
        self.watch_place();
        if let Some((exe, launched)) = self.program.as_ref().filter(|_| !self.outdated) {
            self.outdated = built_at(exe).is_some_and(|t| t != *launched);
        }
        while let Ok(event) = self.rx.try_recv() {
            self.on_event(event);
        }
        let due = Instant::now();
        let late: Vec<u64> = self.awaiting.iter().filter(|(_, at)| *at <= due).map(|(id, _)| *id).collect();
        self.awaiting.retain(|(_, at)| *at > due);
        for id in late {
            self.update_message(id, |m| {
                if m.status == Status::Sent {
                    m.status = Status::Unconfirmed;
                }
            });
        }
        if let Some(next) = self.awaiting.iter().map(|(_, at)| *at).min() {
            ctx.request_repaint_after(next.saturating_duration_since(due));
        }
        if let Some(since) = self.unsaved_since {
            if since.elapsed() > Duration::from_secs(1) {
                self.save();
            } else {
                ctx.request_repaint_after(Duration::from_millis(1100));
            }
        }
        // Les « il y a 3 min » restent justes même sans activité.
        ctx.request_repaint_after(Duration::from_secs(30));
    }

    fn draw(&mut self, ui: &mut Ui) {
        self.stage();
        self.p = palette(ui.visuals().dark_mode);
        let p = self.p;
        let full = ui.max_rect();
        ui.painter().rect_filled(full, 0.0, p.bg);
        if self.live.as_ref().is_some_and(|l| l.me.is_some()) {
            let (side, main) = full.split_left_right_at_x(full.left() + SIDE);
            ui.painter().rect_filled(side, 0.0, p.side);
            ui.scope_builder(UiBuilder::new().id_salt("side").max_rect(side), |ui| {
                ui.set_clip_rect(side);
                ui.spacing_mut().item_spacing = vec2(0.0, 6.0);
                self.sidebar(ui);
            });
            ui.scope_builder(UiBuilder::new().id_salt("main").max_rect(main), |ui| {
                ui.set_clip_rect(main);
                self.content(ui);
                self.show_toast(ui);
            });
        } else {
            self.connect_screen(ui);
        }
        self.detail_window(&ui.ctx().clone());
        self.take_shot(&ui.ctx().clone());
    }
}

// -------------------------------------------------------------------- éléments dessinés

struct Row<'a> {
    glyph: Glyph,
    name: &'a str,
    line: &'a str,
    when: &'a str,
    badge: u32,
    selected: bool,
    faded: bool,
}

fn row(ui: &mut Ui, p: &Palette, r: Row) -> bool {
    let left = 66.0;
    let when = ui.painter().layout_no_wrap(r.when.to_owned(), regular(12.0), if r.badge > 0 { p.accent } else { p.muted });
    let name_font = if r.badge > 0 { bold(14.0) } else { medium(14.0) };
    let name = ui.painter().layout(r.name.to_owned(), name_font, if r.faded { p.muted } else { p.ink }, SIDE - left - 28.0 - when.size().x);
    let line_width = SIDE - left - if r.badge > 0 { 54.0 } else { 20.0 };
    let line = whole_sentences(ui, r.line, line_width);
    let line = ui.painter().layout(line, regular(13.0), p.muted, line_width);
    let height = (name.size().y + line.size().y + 22.0).max(58.0);
    let (rect, response) = ui.allocate_exact_size(vec2(SIDE, height), Sense::click());
    if !ui.is_rect_visible(rect) {
        return false;
    }
    let plate = rect.shrink2(vec2(8.0, 1.0));
    if r.selected || response.hovered() {
        ui.painter().rect_filled(plate, 10.0, if r.selected { p.tint } else { p.hover });
    }
    avatar(ui.painter(), p, pos2(rect.left() + 36.0, rect.center().y), 18.0, r.glyph, r.selected);
    let top = rect.center().y - (name.size().y + line.size().y + 2.0) / 2.0;
    let name_height = name.size().y;
    ui.painter().galley(pos2(rect.left() + left, top), name, p.ink);
    ui.painter().galley(pos2(rect.left() + left, top + name_height + 2.0), line, p.muted);
    ui.painter().galley(pos2(rect.right() - 20.0 - when.size().x, top + 1.0), when, p.muted);
    if r.badge > 0 {
        let count = ui.painter().layout_no_wrap(r.badge.to_string(), medium(11.5), p.on_accent);
        let size = vec2((count.size().x + 12.0).max(20.0), 20.0);
        let spot = Rect::from_min_size(pos2(rect.right() - 20.0 - size.x, top + name_height + 2.0), size);
        ui.painter().rect_filled(spot, 10.0, p.accent);
        ui.painter().galley(spot.center() - count.size() / 2.0, count, p.on_accent);
    }
    finish(ui, p, response, plate, r.name, true).clicked()
}

/// Aperçu d'un message : autant de phrases entières que possible sur une ligne, et toujours au moins
/// la première, quitte à passer à la ligne. On ne coupe jamais au milieu d'une phrase.
fn whole_sentences(ui: &Ui, text: &str, width: f32) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut kept = 0;
    for (i, c) in flat.char_indices() {
        let end = i + c.len_utf8();
        let boundary = end == flat.len() || (matches!(c, '.' | '!' | '?' | '…') && flat[end..].starts_with(' '));
        if boundary && (kept == 0 || ui.painter().layout_no_wrap(flat[..end].to_owned(), regular(13.0), egui::Color32::BLACK).size().x <= width) {
            kept = end;
        }
    }
    flat[..kept].to_owned()
}

#[derive(Clone, Copy)]
enum Act {
    Resend,
    Detail,
}

/// Ce que l'on sait vraiment du sort d'un de nos messages.
fn passing(m: &Message, now: i64) -> (Mark, String) {
    let mut relays: Vec<&String> = m.routes.iter().flat_map(|r| &r.relays).collect();
    relays.sort();
    relays.dedup();
    let (mark, text) = match m.status {
        Status::Sending => (Mark::Waiting, "Envoi en cours…".into()),
        Status::Delivered => (Mark::Passed, "Bien reçu".into()),
        Status::Unconfirmed => (Mark::Doubt, "Pas de confirmation".into()),
        Status::Failed => (Mark::Failed, "Non envoyé".into()),
        // Message privé : le destinataire doit confirmer.
        Status::Sent | Status::Received if !m.tags.is_empty() && !relays.is_empty() => (Mark::Waiting, "Relayé, en attente de confirmation…".into()),
        Status::Sent | Status::Received if !m.tags.is_empty() => (Mark::Waiting, "En attente de confirmation…".into()),
        // Canal : personne ne confirme, mais un relais qui le répète prouve qu'il est passé.
        _ if !relays.is_empty() => (Mark::Passed, format!("Passé, repris par {} relais", relays.len())),
        _ if now - m.seen < 30 => (Mark::Waiting, "Envoyé, en attente d'un relais…".into()),
        _ => (Mark::Quiet, "Envoyé, aucun relais entendu".into()),
    };
    (mark, text)
}

fn bubble(ui: &mut Ui, p: &Palette, m: &Message, before: Option<&Message>, online: bool) -> Option<Act> {
    let at = shown_at(m);
    let day = |t: i64| local(t).date_naive();
    if before.is_none_or(|b| day(shown_at(b)) != day(at)) {
        ui.add_space(18.0);
        ui.vertical_centered(|ui| ui.label(RichText::new(day_name(at)).font(medium(12.0)).color(p.muted)));
        ui.add_space(2.0);
    }
    let mine = m.mine();
    let follows = before.is_some_and(|b| b.mine() == mine && b.author == m.author && (at - shown_at(b)).abs() < 600);
    ui.add_space(if follows { 5.0 } else { 14.0 });

    let width = ui.available_width();
    let widest = (width * 0.68).min(520.0);
    let pad = 28.0;
    if let Some(author) = m.author.as_ref().filter(|_| !follows) {
        ui.horizontal(|ui| {
            ui.add_space(pad + 2.0);
            ui.label(RichText::new(author).font(medium(12.5)).color(p.accent));
        });
        ui.add_space(3.0);
    }
    let text = ui.painter().layout(m.text.clone(), regular(14.5), p.ink, widest);
    let size = text.size() + vec2(26.0, 18.0);
    let (area, _) = ui.allocate_exact_size(vec2(width, size.y), Sense::hover());
    let x = if mine { area.right() - pad - size.x } else { area.left() + pad };
    let rect = Rect::from_min_size(pos2(x, area.top()), size);
    // La ligne « heure · relais » sous la bulle ouvre aussi le détail.
    let trouble = matches!(m.status, Status::Unconfirmed | Status::Failed);
    let zone = if trouble { rect } else { rect.with_max_y(rect.bottom() + 22.0) };
    let passing = mine.then(|| passing(m, now() as i64));
    let time = ui.input(|i| i.time) as f32;
    let touch = ui.interact(zone, ui.scope_id().with(("bubble", m.id)), Sense::click());
    ui.painter().rect_filled(rect, 14.0, if mine { p.tint } else { p.soft });
    let edge = match &passing {
        // Le contour respire tant que le message n'est pas passé.
        Some((Mark::Waiting, _)) => Some(p.accent.gamma_multiply(0.35 + 0.35 * (time * 4.0).sin().abs())),
        Some((state @ (Mark::Doubt | Mark::Failed), _)) => Some(state.color(p)),
        _ => None,
    };
    if let Some(color) = edge {
        ui.painter().rect_stroke(rect, 14.0, Stroke::new(1.5, color), egui::StrokeKind::Inside);
    }
    if passing.as_ref().is_some_and(|s| s.0 == Mark::Waiting) && ui.is_rect_visible(rect) {
        ui.ctx().request_repaint_after(Duration::from_millis(33));
    }
    if touch.hovered() {
        ui.painter().rect_stroke(rect, 14.0, Stroke::new(1.0, p.accent), egui::StrokeKind::Inside);
    }
    ui.painter().galley(rect.min + vec2(13.0, 9.0), text, p.ink);
    let touch = finish(ui, p, touch, rect, &format!("Détail du message : {}", m.text), true).on_hover_text("Voir par où il est passé");
    touch.context_menu(|ui| {
        if ui.button("Copier le message").clicked() {
            ui.ctx().copy_text(m.text.clone());
            ui.close();
        }
    });

    let state = match (&passing, m.hops) {
        (Some((_, text)), _) => text.clone(),
        (None, Some(0)) => "reçu en direct".to_owned(),
        (None, Some(n)) => format!("via {n} relais"),
        (None, None) => String::new(),
    };
    let clock = local(at).format("%H:%M").to_string();
    let meta = if state.is_empty() { clock } else { format!("{clock} · {state}") };
    let mut act = touch.clicked().then_some(Act::Detail);
    ui.add_space(3.0);
    let layout = if mine { Layout::right_to_left(Align::Center) } else { Layout::left_to_right(Align::Center) };
    ui.allocate_ui_with_layout(vec2(width, if mine { 24.0 } else { 16.0 }), layout, |ui| {
        ui.add_space(pad + 2.0);
        if let Some((state, _)) = &passing {
            ui.spacing_mut().item_spacing.x = 7.0;
            let (spot, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
            theme::mark(ui.painter(), p, spot.center(), *state, time);
            ui.label(RichText::new(&meta).font(medium(12.0)).color(state.color(p)));
        }
        if trouble && online && button(ui, p, "Renvoyer", Look::Link, true).clicked() {
            act = Some(Act::Resend);
        }
        if !mine {
            ui.label(RichText::new(meta).size(11.5).color(p.muted));
        }
    });
    act
}

fn fact(ui: &mut Ui, p: &Palette, label: &str, value: &str) {
    let width = ui.available_width();
    let label_width = 170.0;
    let label = ui.painter().layout(label.to_owned(), regular(13.5), p.muted, label_width - 12.0);
    let value_text = ui.painter().layout(value.to_owned(), regular(14.0), p.ink, width - label_width);
    let height = label.size().y.max(value_text.size().y) + 20.0;
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    ui.painter().galley(rect.min + vec2(0.0, 10.0), label, p.muted);
    ui.painter().galley(rect.min + vec2(label_width, 10.0), value_text, p.ink);
    ui.painter().hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, p.line));
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, value));
    ui.add_space(-ui.spacing().item_spacing.y);
}

// -------------------------------------------------------------------- textes

fn kind_name(kind: NodeKind) -> &'static str {
    match kind {
        NodeKind::Chat => "Contact",
        NodeKind::Repeater => "Relais",
        NodeKind::Room => "Salon",
        NodeKind::Sensor => "Capteur",
        NodeKind::Unknown => "Autre",
    }
}

fn kind_long(kind: NodeKind) -> &'static str {
    match kind {
        NodeKind::Chat => "Contact, joignable par message",
        NodeKind::Repeater => "Relais, il répète les messages du réseau",
        NodeKind::Room => "Salon de discussion",
        NodeKind::Sensor => "Capteur",
        NodeKind::Unknown => "Type inconnu",
    }
}

fn hops_text(hops: Option<u8>) -> String {
    match hops {
        Some(0) => "direct".into(),
        Some(n) => format!("via {n} relais"),
        None => "chemin inconnu".into(),
    }
}

/// Date d'écoute à l'horloge de notre module, ou `None` si elle est manifestement fausse.
fn heard_at(c: &Contact) -> Option<i64> {
    let limit = now() as i64 + 300;
    [c.updated_at, c.advert_at].into_iter().map(i64::from).find(|t| (1_600_000_000..=limit).contains(t))
}

/// Heure annoncée par l'expéditeur si elle est plausible, sinon heure de réception.
fn shown_at(m: &Message) -> i64 {
    let at = m.at as i64;
    if (m.seen - 14 * 86_400..=m.seen + 300).contains(&at) {
        at
    } else {
        m.seen
    }
}

fn local(t: i64) -> chrono::DateTime<Local> {
    Local.timestamp_opt(t, 0).single().unwrap_or_else(Local::now)
}

fn day_name(t: i64) -> String {
    const MONTHS: [&str; 12] = ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"];
    let day = local(t).date_naive();
    match (Local::now().date_naive() - day).num_days() {
        0 => "Aujourd'hui".into(),
        1 => "Hier".into(),
        _ => format!("{} {}", day.day(), MONTHS[day.month0() as usize]),
    }
}

fn short_time(t: i64) -> String {
    let when = local(t);
    match (Local::now().date_naive() - when.date_naive()).num_days() {
        0 => when.format("%H:%M").to_string(),
        1 => "Hier".into(),
        _ => when.format("%d/%m").to_string(),
    }
}

fn age_group(heard: Option<i64>) -> &'static str {
    match heard.map(|t| now() as i64 - t) {
        Some(s) if s < 900 => "En ce moment",
        Some(s) if s < 86_400 => "Dernières 24 heures",
        Some(s) if s < 7 * 86_400 => "Cette semaine",
        Some(_) => "Plus ancien",
        None => "Date inconnue",
    }
}

fn ago_short(t: i64) -> String {
    let s = (now() as i64 - t).max(0);
    match s {
        0..=59 => "maintenant".into(),
        60..=3_599 => format!("{} min", s / 60),
        3_600..=86_399 => format!("{} h", s / 3_600),
        _ => format!("{} j", s / 86_400),
    }
}

fn ago_long(t: i64) -> String {
    duration((now() as i64 - t).max(0))
}

fn duration(s: i64) -> String {
    let (n, unit) = match s {
        0..=59 => return "moins d'une minute".into(),
        60..=3_599 => (s / 60, "minute"),
        3_600..=86_399 => (s / 3_600, "heure"),
        _ => (s / 86_400, "jour"),
    };
    format!("{n} {unit}{}", if n > 1 { "s" } else { "" })
}

fn decimal(value: f64, places: usize) -> String {
    let text = format!("{value:.places$}");
    let text = if places > 0 { text.trim_end_matches('0').trim_end_matches('.') } else { &text };
    text.replace('.', ",")
}

fn grouped(key: &Key) -> String {
    key.chunks(4).map(hex).collect::<Vec<_>>().join(" ")
}

/// Estimation pour une batterie lithium au repos ; le module ne transmet que la tension.
fn charge(mv: u16) -> Option<u32> {
    const CURVE: [(u16, u32); 12] = [(3300, 0), (3450, 5), (3680, 10), (3740, 20), (3770, 30), (3790, 40), (3820, 50), (3870, 60), (3920, 70), (3980, 80), (4060, 90), (4180, 100)];
    if mv < 2500 {
        return None;
    }
    let after = CURVE.iter().position(|(v, _)| *v >= mv);
    Some(match after {
        None => 100,
        Some(0) => 0,
        Some(i) => {
            let ((v0, p0), (v1, p1)) = (CURVE[i - 1], CURVE[i]);
            p0 + (p1 - p0) * (mv - v0) as u32 / (v1 - v0) as u32
        }
    })
}

fn distance_km(a: (f64, f64), b: (f64, f64)) -> f64 {
    let (la, lb) = (a.0.to_radians(), b.0.to_radians());
    let (dlat, dlon) = (lb - la, (b.1 - a.1).to_radians());
    let h = (dlat / 2.0).sin().powi(2) + la.cos() * lb.cos() * (dlon / 2.0).sin().powi(2);
    12_742.0 * h.sqrt().asin()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn battery_estimate_is_bounded_and_monotonic() {
        assert_eq!(charge(0), None);
        assert_eq!(charge(4300), Some(100));
        let levels: Vec<u32> = (3000..4300).filter_map(charge).collect();
        assert!(levels.windows(2).all(|w| w[0] <= w[1]));
    }

    #[test]
    fn numbers_and_durations_read_in_french() {
        assert_eq!(decimal(869.618, 3), "869,618");
        assert_eq!(decimal(250.0, 1), "250");
        assert_eq!(duration(3_600), "1 heure");
        assert_eq!(duration(180_000), "2 jours");
    }

    #[test]
    fn distance_matches_a_known_pair() {
        // Paris – Lyon, environ 392 km à vol d'oiseau.
        assert!((distance_km((48.8566, 2.3522), (45.7640, 4.8357)) - 392.0).abs() < 3.0);
    }

    #[test]
    fn a_message_only_counts_as_passed_with_proof() {
        let sent = |status, tags: Vec<u32>, ago: i64| Message { status, tags, seen: 1_000 - ago, ..Default::default() };
        let mark = |m: &Message| passing(m, 1_000).0;
        assert_eq!(mark(&sent(Status::Sent, vec![7], 100)), Mark::Waiting);
        assert_eq!(mark(&sent(Status::Delivered, vec![7], 100)), Mark::Passed);
        let mut channel = sent(Status::Sent, vec![], 5);
        assert_eq!(mark(&channel), Mark::Waiting);
        channel.seen = 900;
        assert_eq!(mark(&channel), Mark::Quiet);
        channel.routes.push(crate::store::Route { relays: vec!["aa".into()], flood: true, snr: 1.0, rssi: -90 });
        assert_eq!(passing(&channel, 1_000), (Mark::Passed, "Passé, repris par 1 relais".into()));
    }

    /// Bout en bout : le relais simulé qui répond et celui qui se tait.
    #[test]
    fn testing_links_tells_who_hears_us() {
        let ctx = egui::Context::default();
        let mut app = App::new(&ctx, Options { demo: true, ..Default::default() });
        let limit = Instant::now() + Duration::from_secs(40);
        let mut asked = false;
        let (near, far) = (crate::sim::key_of("Relais Citadelle"), crate::sim::key_of("Relais Cointe"));
        loop {
            assert!(Instant::now() < limit, "le test n'a pas abouti");
            app.tick(&ctx);
            if app.phase == Phase::Ready && !asked {
                asked = true;
                app.test_links(vec![near, far]);
            } else if asked && app.probe.is_none() && app.to_test.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let direct = app.direct_relays();
        assert_eq!((app.hears(&near, &direct), app.hears(&far, &direct)), (links::Hears::Yes(Some(6.5)), links::Hears::No));
    }

    #[test]
    fn clicking_a_message_asks_for_its_detail() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let m = Message { id: 1, conv: "#Public".into(), author: Some("Léa".into()), text: "Un message assez long pour être visé".into(), at: now(), seen: now() as i64, ..Default::default() };
        let spot = pos2(80.0, 88.0);
        let button = |pressed| egui::Event::PointerButton { pos: spot, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        let mut acts = vec![];
        for events in [vec![], vec![egui::Event::PointerMoved(spot)], vec![button(true)], vec![button(false)]] {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 400.0))), events, ..Default::default() };
            let mut output = ctx.run_ui(input, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                acts.extend(bubble(ui, &palette(false), &m, None, true));
            });
            output.textures_delta.clear();
        }
        assert!(matches!(acts[..], [Act::Detail]), "{} action(s)", acts.len());
    }

    fn frame(app: &mut App, ctx: &egui::Context, events: Vec<egui::Event>) {
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(980.0, 680.0))), events, ..Default::default() };
        let mut output = ctx.run_ui(input, |ui| {
            app.tick(&ui.ctx().clone());
            app.draw(ui);
        });
        output.textures_delta.clear();
    }

    fn click(app: &mut App, ctx: &egui::Context, pos: egui::Pos2) {
        let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        for events in [vec![egui::Event::PointerMoved(pos)], vec![button(true)], vec![button(false)]] {
            frame(app, ctx, events);
        }
    }

    #[test]
    fn the_direct_card_opens_the_map_where_our_place_can_be_set() {
        let ctx = egui::Context::default();
        let mut app = App::new(&ctx, Options { demo: true, ..Default::default() });
        let limit = Instant::now() + Duration::from_secs(20);
        while app.phase != Phase::Ready {
            assert!(Instant::now() < limit, "le module simulé n'a pas répondu");
            frame(&mut app, &ctx, vec![]);
            std::thread::sleep(Duration::from_millis(10));
        }
        click(&mut app, &ctx, pos2(70.0, 91.0));
        assert!(app.pane == Pane::Map);
        let before = app.my_position();
        app.placing = true;
        click(&mut app, &ctx, pos2(640.0, 420.0));
        assert!(!app.placing && app.my_position() != before);
        assert!(distance_km(app.my_position().unwrap(), before.unwrap()) < 20.0);
    }

    /// Le bouton de chaque ligne lance son test, et les autres restent sans effet jusqu'à la réponse.
    #[test]
    fn only_one_quick_test_runs_at_a_time() {
        let ctx = egui::Context::default();
        let mut app = App::new(&ctx, Options { demo: true, ..Default::default() });
        let limit = Instant::now() + Duration::from_secs(20);
        while app.phase != Phase::Ready || app.direct_relays().iter().filter(|r| links::testable(r)).count() < 2 {
            assert!(Instant::now() < limit, "le module simulé n'a pas répondu");
            frame(&mut app, &ctx, vec![]);
            std::thread::sleep(Duration::from_millis(10));
        }
        app.pane = Pane::Map;
        frame(&mut app, &ctx, vec![]);
        // Les boutons des deux lignes : en bas le relais qui se tait, au-dessus celui qui répond.
        let (near, far) = (pos2(908.0, 591.0), pos2(908.0, 645.0));
        click(&mut app, &ctx, far);
        let first = app.probe.as_ref().map(|t| t.tag);
        assert!(first.is_some(), "le bouton n'a pas lancé de test");
        click(&mut app, &ctx, near);
        click(&mut app, &ctx, far);
        assert!(app.pane == Pane::Map, "un bouton bloqué a ouvert la fiche");
        assert!(app.to_test.is_empty() && app.probe.as_ref().map(|t| t.tag) == first, "un second test est parti");
        let limit = Instant::now() + Duration::from_secs(30);
        while app.test_running() {
            assert!(Instant::now() < limit, "le test n'a pas abouti");
            frame(&mut app, &ctx, vec![]);
            std::thread::sleep(Duration::from_millis(10));
        }
        click(&mut app, &ctx, near);
        assert!(app.probe.is_some() && app.pane == Pane::Map, "le bouton n'est pas redevenu utilisable");
    }

    /// Un clic sur la carte du module, puis « Enregistrer » : le module simulé doit retenir l'endroit.
    #[test]
    fn a_click_on_the_module_map_updates_the_module() {
        let ctx = egui::Context::default();
        let mut app = App::new(&ctx, Options { demo: true, ..Default::default() });
        let limit = Instant::now() + Duration::from_secs(20);
        let wait = |app: &mut App, done: &dyn Fn(&App) -> bool| {
            while !done(app) {
                assert!(Instant::now() < limit, "le module simulé n'a pas répondu");
                frame(app, &ctx, vec![]);
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        wait(&mut app, &|a| a.phase == Phase::Ready);
        // Le nom du module, en haut à gauche, ouvre sa page.
        click(&mut app, &ctx, pos2(80.0, 25.0));
        assert!(app.pane == Pane::Module);
        frame(&mut app, &ctx, vec![]);
        click(&mut app, &ctx, pos2(500.0, 300.0));
        let wanted = app.place.spot.expect("le clic n'a pas choisi d'endroit");
        app.send(Command::SetPosition { lat: wanted.0, lon: wanted.1 });
        wait(&mut app, &|a| a.place.spot.is_none());
        let kept = app.my_position().unwrap();
        assert!(distance_km(kept, wanted) < 0.01 && distance_km(kept, (50.6415, 5.5715)) > 0.01);
    }

    /// De bout en bout : module simulé, fenêtre complète, vrai clic puis touche Échap.
    #[test]
    fn a_click_in_the_whole_window_opens_and_escape_closes_the_detail() {
        let ctx = egui::Context::default();
        let mut app = App::new(&ctx, Options { demo: true, ..Default::default() });
        let public = channel_conv("Public");
        let limit = Instant::now() + Duration::from_secs(20);
        while app.phase != Phase::Ready || app.history_ref().is_none_or(|h| h.last(&public).is_none()) {
            assert!(Instant::now() < limit, "le module simulé n'a pas répondu");
            frame(&mut app, &ctx, vec![]);
            std::thread::sleep(Duration::from_millis(10));
        }
        app.open_chat(public);
        frame(&mut app, &ctx, vec![]);
        for y in (80..560).step_by(12) {
            let pos = pos2(SIDE + 60.0, y as f32);
            let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
            for events in [vec![egui::Event::PointerMoved(pos)], vec![button(true)], vec![button(false)]] {
                frame(&mut app, &ctx, events);
            }
            if app.detail.is_some() {
                break;
            }
        }
        assert!(app.detail.is_some(), "aucun clic n'a ouvert le détail");
        frame(&mut app, &ctx, vec![]);
        frame(&mut app, &ctx, vec![egui::Event::Key { key: Keyboard::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
        assert!(app.detail.is_none());
    }

    #[test]
    fn previews_keep_whole_sentences() {
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            assert_eq!(whole_sentences(ui, "Oui. Je passe ce soir après le travail.", 60.0), "Oui.");
            assert_eq!(whole_sentences(ui, "Une longue phrase sans fin", 10.0), "Une longue phrase sans fin");
        });
        output.textures_delta.clear();
    }
}
