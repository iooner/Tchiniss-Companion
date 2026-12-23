//! Les écrans : connexion, messages, voisins, module.

pub mod about;
mod add;
mod alert;
mod backup;
mod bulk;
mod channels;
mod detail;
mod find;
mod links;
mod place;
mod prefs;
pub mod quit;
mod retry;
mod settings;
mod sheet;
mod translate;
mod update;
mod whatsnew;

use crate::ble;
use crate::lang::Lang;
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

/// Largeur de la colonne des conversations au départ. La personne peut l'ajuster en tirant sur son bord.
const SIDE: f32 = 300.0;
const SIDE_MIN: f32 = 260.0;

thread_local! {
    static SIDE_NOW: std::cell::Cell<f32> = const { std::cell::Cell::new(SIDE) };
}

fn side() -> f32 {
    SIDE_NOW.with(|s| s.get())
}

fn set_side(width: f32) {
    SIDE_NOW.with(|s| s.set(width));
}

/// Plus étroite, la colonne coupe les noms ; plus large que 480 points ou que la place laissée à la conversation, elle n'apporte plus rien.
fn side_limits(window: f32) -> (f32, f32) {
    (SIDE_MIN, (window - 420.0).clamp(SIDE_MIN, 480.0))
}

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
            None => self.node_of(conv).map(|n| n.contact.name.clone()).unwrap_or_else(|| tf!("Inconnu {}", "Unknown {}", "Onbekend {}", &conv[1..conv.len().min(9)])),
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
    /// Fiches ouvertes l'une depuis l'autre ; la dernière est affichée.
    sheet: Vec<sheet::Who>,

    tiles: crate::map::Tiles,
    map_view: Option<crate::map::View>,
    node_view: Option<(Key, crate::map::View)>,
    /// La personne va montrer sur la carte où est son module.
    placing: bool,
    probe: Option<links::Probe>,
    probe_count: u32,
    place: place::Placing,
    to_test: std::collections::VecDeque<Key>,
    /// Proposer la position de l'ordinateur, une fois par lancement.
    offer_place: bool,
    offered: bool,
    adding: Option<add::Adding>,
    /// Contact confié au module, dont on attend qu'il l'accepte.
    added: Option<Key>,
    joining: Option<channels::Joining>,
    /// Canal, contact ou module dont le QR code est montré.
    sharing: Option<channels::Shared>,
    deleting: Option<channels::Deleting>,
    /// La question « Quitter l'application ? » est posée.
    quitting: bool,
    /// La personne a confirmé : la prochaine fermeture n'est plus retenue.
    may_quit: bool,
    /// Pas de question en démonstration, en capture ou pendant un contrôle.
    ask_quit: bool,
    backup: Option<backup::Step>,
    news: update::News,
    /// Place où s'installent les mises à jour, si c'est possible.
    installer: Result<crate::install::Place, crate::install::Why>,
    settings: bool,
    whats_new: bool,
    /// La personne regarde l'application. Sinon, même la conversation ouverte compte comme non lue.
    watched: bool,
    /// Nombre de messages non lus affiché dans le titre de la fenêtre et sur l'icône du Dock.
    title_unread: u32,
    /// Des messages sont arrivés pendant que la fenêtre n'était pas regardée : un point rouge le signale sur l'icône.
    unseen: bool,
    /// L'icône de la fenêtre porte en ce moment le point rouge.
    dotted: bool,
    /// Dernière notification de chaque conversation, pour ne pas en montrer une par message.
    notified: HashMap<Conv, Instant>,
    #[cfg(any(target_os = "macos", windows))]
    tray: Option<crate::tray::Tray>,
    #[cfg(any(target_os = "macos", windows))]
    tray_tried: bool,
    /// Messages privés qui seront renvoyés seuls s'ils restent sans confirmation.
    retry: HashMap<u64, retry::Retry>,
    /// Texte cherché dans les messages.
    msg_search: String,
    /// Message trouvé à amener sous les yeux, puis à faire ressortir un instant.
    jump: Option<u64>,
    flash: Option<(u64, Instant)>,
    /// Conversations cochées pour être supprimées ensemble.
    selecting: Option<std::collections::BTreeSet<Conv>>,
    bulk: Option<bulk::Bulk>,
    /// Fichier texte d'une conversation, en cours d'enregistrement.
    exporting: Option<mpsc::Receiver<Result<String, ()>>>,
    /// Langue reconnue de chaque message reçu, quand elle est sûre.
    languages: HashMap<u64, Option<&'static str>>,
    translations: HashMap<u64, translate::Translated>,
    /// Message à traduire, en attente de l'accord de la personne.
    consent: Option<u64>,
    /// L'apparence vient d'être reprise d'une sauvegarde.
    new_shade: bool,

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
        crate::mac_about::install(ctx);
        // Une image de contrôle ne doit ni montrer les conversations, ni toucher au Bluetooth.
        let private = options.private();
        let mut store = if private { Store::default() } else { Store::load() };
        crate::lang::set(options.lang.or(store.lang).unwrap_or_else(crate::lang::Lang::of_computer));
        ctx.set_theme(options.theme.map_or(store.shade.preference(), Into::into));
        let (events, rx) = mpsc::channel();
        let repaint = ctx.clone();
        let events = std::sync::Mutex::new(events);
        let tx = ble::spawn(Arc::new(move |event| {
            if let Ok(events) = events.lock() {
                let _ = events.send(event);
            }
            repaint.request_repaint();
        }));
        store.settle();
        set_side(store.side.filter(|w| w.is_finite()).unwrap_or(SIDE));
        let first_time = store.last.is_none() && store.modules.is_empty();
        let whats_new = !private && whatsnew::due(store.seen.as_deref(), first_time);
        let noted = whats_new || store.seen.as_deref() == Some(crate::VERSION);
        let fresh = !private && !noted && store.seen.as_deref().is_some_and(|seen| crate::update::rank(seen) < crate::update::rank(crate::VERSION));
        if !noted {
            store.seen = Some(crate::VERSION.into());
        }
        // Une démonstration ne touche pas à l'application, sauf pour contrôler justement son remplacement.
        let installs = (!private || options.check_install.is_some()) && !cfg!(test);
        let installer = if installs { crate::install::Place::find() } else { Err(crate::install::Why::Homemade) };
        let ours = options.check_install.clone().unwrap_or_else(|| crate::VERSION.into());
        let watch = installs.then(|| crate::update::watch(ctx.clone(), ours, installer.clone()));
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
            unsaved_since: (!noted).then(Instant::now),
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
            sheet: vec![],
            tiles: Default::default(),
            map_view: None,
            node_view: None,
            placing: false,
            probe: None,
            probe_count: 0,
            place: Default::default(),
            to_test: Default::default(),
            offer_place: false,
            offered: false,
            adding: None,
            added: None,
            joining: None,
            sharing: None,
            deleting: None,
            quitting: false,
            may_quit: false,
            ask_quit: !private && options.check_install.is_none(),
            backup: None,
            news: update::News { watch, fresh, ..Default::default() },
            installer,
            settings: false,
            whats_new,
            watched: true,
            title_unread: 0,
            unseen: false,
            dotted: false,
            notified: HashMap::new(),
            #[cfg(any(target_os = "macos", windows))]
            tray: None,
            #[cfg(any(target_os = "macos", windows))]
            tray_tried: false,
            retry: HashMap::new(),
            msg_search: String::new(),
            jump: None,
            flash: None,
            selecting: None,
            bulk: None,
            exporting: None,
            languages: HashMap::new(),
            translations: HashMap::new(),
            consent: None,
            new_shade: false,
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

    fn conv_name(&self, conv: &str) -> String {
        let live = self.live.as_ref();
        let known = live.filter(|l| conv.starts_with('#') || l.node_of(conv).is_some()).map(|l| l.conv_name(conv));
        known.or_else(|| self.history_ref()?.name_of(conv).map(str::to_owned)).or_else(|| Some(live?.conv_name(conv))).unwrap_or_default()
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
            self.say(t!(
                "Les conversations n'ont pas pu être enregistrées sur cet ordinateur.",
                "The conversations could not be saved on this computer.",
                "De gesprekken konden niet op deze computer worden opgeslagen."
            ));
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
                if phase == Phase::Ready && !std::mem::replace(&mut self.offered, true) {
                    let real = self.live.as_ref().is_some_and(|l| !l.demo);
                    self.offer_place = crate::geoloc::AVAILABLE && real && !self.store.no_place_offer;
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
                (self.detail, self.adding, self.added) = (None, None, None);
                (self.joining, self.sharing, self.deleting) = (None, None, None);
                (self.selecting, self.bulk) = (None, None);
                self.sheet.clear();
                self.offer_place = false;
                self.phase = Phase::Idle;
                self.error = why;
                self.save();
            }
            Event::Notice(text) => {
                self.refill_stopped(&text);
                self.bulk_stopped(&text);
                if let Some(deleting) = &mut self.deleting {
                    deleting.waiting = false;
                }
                self.say(text);
            }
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
            Event::Contact { contact, saved } => {
                self.on_module_event(Event::Contact { contact: contact.clone(), saved });
                if saved {
                    self.show_added(&contact);
                    // Pendant la lecture de la liste, on attend qu'elle soit complète.
                    if self.live.as_ref().is_some_and(|l| l.expected == 0) {
                        self.remember_contacts();
                    }
                    self.refill_next(&contact.key);
                    self.bulk_done(|job| matches!(job, bulk::Job::Put(backup::Put::Contact(c)) if c.key == contact.key));
                }
            }
            Event::Me(me) => {
                self.on_module_event(Event::Me(me));
                self.remember_channels();
            }
            Event::Channel { index, name, secret } => {
                self.on_module_event(Event::Channel { index, name: name.clone(), secret });
                self.remember_channels();
                self.channel_added(index, &name);
                self.refill_channel(index);
                self.bulk_done(|job| matches!(job, bulk::Job::Put(backup::Put::Channel { index: i, .. }) if *i == index));
            }
            Event::ChannelRemoved(index) => {
                let gone = self.live.as_mut().and_then(|live| {
                    let at = live.channels.iter().position(|c| c.0 == index)?;
                    let (_, name) = live.channels.remove(at);
                    let secret = live.secrets.remove(&name).unwrap_or_default();
                    Some(channels::Gone::Channel { index, name, secret })
                });
                if let Some(gone) = gone {
                    self.deleted(gone);
                }
                self.bulk_done(|job| matches!(job, bulk::Job::Gone(channels::Gone::Channel { index: i, .. }) if *i == index));
            }
            Event::ChannelRefused(index) => {
                self.channel_refused(index);
                self.bulk_stopped(t!("Le module a refusé ce canal.", "The module refused this channel.", "De module heeft dit kanaal geweigerd."));
            }
            Event::ContactRemoved(key) => {
                let name = self.live.as_ref().and_then(|l| l.node(&key)).map(|n| n.contact.name.clone()).unwrap_or_default();
                self.on_module_event(Event::ContactRemoved(key));
                self.deleted(channels::Gone::Contact { key, name });
                self.bulk_done(|job| matches!(job, bulk::Job::Gone(channels::Gone::Contact { key: k, .. }) if *k == key));
            }
            other => self.on_module_event(other),
        }
    }

    /// Les canaux du module sont retenus avec leur clé, pour être sauvegardés et remis au besoin.
    fn remember_channels(&mut self) {
        let Some(live) = &self.live else { return };
        let seen: Vec<(String, String)> = live.channels.iter().filter_map(|(_, name)| Some((hex(live.secrets.get(name)?), name.clone()))).collect();
        let Some(history) = self.history() else { return };
        let mut changed = false;
        for (secret, name) in seen {
            if history.channels.get(&secret) != Some(&name) {
                history.channels.insert(secret, name);
                changed = true;
            }
        }
        if changed {
            self.touch();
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
                self.remember_contacts();
                self.recall();
            }
            Event::Channel { index, name, secret } => {
                live.secrets.insert(name.clone(), secret);
                match live.channels.iter_mut().find(|c| c.0 == index) {
                    Some(channel) => channel.1 = name,
                    None => live.channels.push((index, name)),
                }
            }
            Event::ContactRemoved(key) => {
                live.nodes.retain(|n| n.contact.key != key);
                self.remember_contacts();
                self.recall();
            }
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
        self.learn(&packet);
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
        let open = self.watched && self.pane == Pane::Chat(conv.clone());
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
            let quiet = open || history.muted.contains(&conv);
            if !quiet {
                *history.unread.entry(conv.clone()).or_default() += 1;
            }
            let last = history.messages.last().map(|m| (m.author.clone(), m.text.clone()));
            self.touch();
            if let (false, Some((author, text))) = (quiet, last) {
                self.alert(&conv, author.as_deref(), &text);
            }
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
                self.say(t!("Ce destinataire n'est plus enregistré sur le module.", "This recipient is no longer saved on the module.", "Deze ontvanger staat niet meer in de module."));
            }
        }
    }

    fn write_message(&mut self, conv: &str, text: &str) {
        let Some(history) = self.history() else { return };
        let id = history.next_id();
        history.messages.push(Message { id, conv: conv.to_owned(), status: Status::Sending, author: None, text: text.to_owned(), at: now(), seen: now() as i64, ..Default::default() });
        self.touch();
        if conv.starts_with('@') {
            self.watch_delivery(id);
        }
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
                        self.headline(
                            ui,
                            &tf!("Connexion à {}", "Connecting to {}", "Verbinden met {}", self.target),
                            t!("Gardez le module allumé et à proximité.", "Keep the module on and close by.", "Laat de module aan en hou hem dichtbij."),
                        );
                        self.cancel_button(ui);
                    }
                    Phase::Pairing => {
                        self.headline(
                            ui,
                            t!("Entrez le code PIN", "Enter the PIN code", "Voer de pincode in"),
                            t!(
                                "Votre ordinateur vous demande le code à 6 chiffres du module. Il est affiché sur son écran. S'il n'a pas d'écran, essayez 123456.",
                                "Your computer is asking for the module's 6-digit code. It is shown on the module's screen. If it has no screen, try 123456.",
                                "Je computer vraagt de 6-cijferige code van de module. Die staat op het scherm van de module. Heeft hij geen scherm, probeer dan 123456."
                            ),
                        );
                        ui.label(
                            RichText::new(t!(
                                "Si ce module est déjà appairé, la connexion se fait toute seule.",
                                "If this module is already paired, it connects on its own.",
                                "Is deze module al gekoppeld, dan verbindt hij vanzelf."
                            ))
                            .color(p.muted)
                            .size(13.0),
                        );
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
        if button(ui, &self.p, t!("Annuler", "Cancel", "Annuleren"), Look::Quiet, true).clicked() {
            self.send(Command::Disconnect);
        }
    }

    fn search_panel(&mut self, ui: &mut Ui) {
        let p = self.p;
        let scanning = self.phase == Phase::Scanning;
        if scanning {
            self.headline(
                ui,
                t!("Recherche en cours", "Searching", "Bezig met zoeken"),
                t!("Allumez votre module MeshCore et gardez-le à proximité.", "Turn on your MeshCore module and keep it close by.", "Zet je MeshCore-module aan en hou hem dichtbij."),
            );
        } else {
            self.headline(
                ui,
                t!("Connectez votre module", "Connect your module", "Verbind je module"),
                t!("Allumez votre module MeshCore et gardez-le à proximité.", "Turn on your MeshCore module and keep it close by.", "Zet je MeshCore-module aan en hou hem dichtbij."),
            );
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
            ui.painter().text(rect.right_center() - vec2(16.0, 0.0), Align2::RIGHT_CENTER, t!("Connecter", "Connect", "Verbinden"), medium(13.5), p.accent);
            if finish(ui, &p, response, rect, &tf!("Connecter {}", "Connect {}", "Verbinden met {}", found.name), true).clicked() {
                chosen = Some((found.id.clone(), found.name.clone()));
            }
        }
        if !self.found.is_empty() {
            ui.add_space(10.0);
        }
        if scanning {
            if button(ui, &p, t!("Arrêter la recherche", "Stop searching", "Stoppen met zoeken"), Look::Quiet, true).clicked() {
                self.send(Command::StopScan);
            }
        } else {
            if self.searched && self.found.is_empty() && self.error.is_none() {
                ui.label(
                    RichText::new(t!(
                        "Aucun module trouvé. Vérifiez qu'il est allumé et qu'aucun téléphone n'y est déjà connecté.",
                        "No module found. Check that it is on and that no phone is already connected to it.",
                        "Geen module gevonden. Controleer of hij aan staat en niet al met een telefoon verbonden is."
                    ))
                    .color(p.warn)
                    .size(13.5),
                );
                ui.add_space(14.0);
            }
            if let Some(last) = self.store.last.clone() {
                if button(ui, &p, &tf!("Reconnecter {}", "Reconnect {}", "Opnieuw verbinden met {}", last.name), Look::Primary, true).clicked() {
                    chosen = Some((last.id, last.name));
                }
                if button(ui, &p, t!("Rechercher un autre module", "Search for another module", "Een andere module zoeken"), Look::Quiet, true).clicked() {
                    self.start_scan();
                }
            } else {
                let label = if self.searched { t!("Rechercher à nouveau", "Search again", "Opnieuw zoeken") } else { t!("Rechercher mon module", "Search for my module", "Mijn module zoeken") };
                if button(ui, &p, label, Look::Primary, true).clicked() {
                    self.start_scan();
                }
            }
            ui.add_space(14.0);
            if button(ui, &p, t!("Essayer sans module", "Try without a module", "Proberen zonder module"), Look::Link, true).clicked() {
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
            let text = ui.painter().layout(
                t!(
                    "Une version plus récente est prête. Fermez puis rouvrez l'application pour en profiter.",
                    "A newer version is ready. Close and reopen the app to use it.",
                    "Er staat een nieuwere versie klaar. Sluit de app en open ze opnieuw om ze te gebruiken."
                )
                .into(),
                medium(12.5),
                p.warn,
                side() - 40.0,
            );
            let (rect, response) = ui.allocate_exact_size(vec2(side(), text.size().y + 6.0), Sense::hover());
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
            Phase::Reconnecting => (t!("Reconnexion…", "Reconnecting…", "Opnieuw verbinden…").to_owned(), p.warn),
            Phase::Syncing if live.expected > 0 => {
                (tf!("Lecture des voisins, {} sur {}", "Reading nodes, {} of {}", "Nodes lezen, {} van {}", live.nodes.iter().filter(|n| n.fresh && n.saved).count(), live.expected), p.muted)
            }
            Phase::Syncing => (t!("Synchronisation…", "Syncing…", "Synchroniseren…").to_owned(), p.muted),
            _ => {
                let state = if live.demo { t!("Démo, module simulé", "Demo, simulated module", "Demo, gesimuleerde module") } else { t!("Connecté", "Connected", "Verbonden") };
                match live.battery.and_then(|b| charge(b.0)) {
                    Some(percent) => (tf!("{state} · {percent} %", "{state} · {percent}%", "{state} · {percent}%"), p.muted),
                    None => (state.to_owned(), p.muted),
                }
            }
        };
        // Raccourci vers « Mon QR code », dès que le module s'est présenté.
        let mine = live.me.as_ref().map(|m| (live.title().to_owned(), m.key));
        let room = if mine.is_some() { 108.0 } else { 76.0 };
        let name = ui.painter().layout(live.title().to_owned(), bold(17.0), p.ink, side() - room);
        let line = ui.painter().layout(line, regular(12.5), color, side() - room);
        let height = name.size().y + line.size().y + 30.0;
        let (rect, response) = ui.allocate_exact_size(vec2(side(), height), Sense::click());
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
        let mut qr = false;
        if let Some((name, key)) = mine {
            let label = t!("Mon QR code", "My QR code", "Mijn QR-code");
            let spot = Rect::from_center_size(rect.right_center() - vec2(60.0, 0.0), vec2(34.0, 34.0));
            let icon = ui.interact(spot, ui.scope_id().with("my-qr"), Sense::click());
            if icon.hovered() {
                ui.painter().rect_filled(spot, 8.0, if selected { p.hover } else { p.tint });
            }
            theme::qr_glyph(ui.painter(), spot.center(), if icon.hovered() { p.accent } else { p.muted });
            if finish(ui, &p, icon, spot, label, true).on_hover_text(label).clicked() {
                self.sharing = Some(channels::Shared::Contact { name, key, kind: NodeKind::Chat, mine: true });
                qr = true;
            }
        }
        if finish(ui, &p, response, rect.shrink2(vec2(8.0, 5.0)), t!("Mon module", "My module", "Mijn module"), true)
            .on_hover_text(t!("Voir mon module", "View my module", "Mijn module bekijken"))
            .clicked()
            && !qr
        {
            self.pane = Pane::Module;
        }
    }

    fn tabs(&mut self, ui: &mut Ui) {
        let p = self.p;
        let (bar, _) = ui.allocate_exact_size(vec2(side(), 36.0), Sense::hover());
        let bar = bar.shrink2(vec2(16.0, 0.0));
        ui.painter().rect_filled(bar, 10.0, p.soft);
        let half = bar.width() / 2.0;
        for (i, (tab, label)) in [(Tab::Messages, t!("Messages", "Messages", "Berichten")), (Tab::Nodes, t!("Voisins", "Nodes", "Nodes"))].into_iter().enumerate() {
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
            self.hint(ui, t!("Les conversations arrivent.", "Conversations are on their way.", "De gesprekken komen eraan."));
            return;
        };
        let convs = self.conv_order(live, history);
        self.message_search(ui);
        if !self.msg_search.trim().is_empty() {
            self.found_messages(ui);
            return;
        }
        let (mut open, mut act, mut join, mut toggle) = (None, None, false, None);
        match self.list_head(ui, t!("Ajouter un canal", "Add a channel", "Een kanaal toevoegen")) {
            Head::Add => join = true,
            Head::Other(head) => self.head_act(head),
            Head::None => {}
        }
        let (Some(live), Some(history)) = (&self.live, self.history_ref()) else { return };
        ScrollArea::vertical().id_salt("convs").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if convs.is_empty() {
                self.hint(ui, t!("Aucun canal sur ce module pour l'instant.", "No channel on this module yet.", "Nog geen kanaal op deze module."));
            }
            for conv in &convs {
                let last = history.last(conv);
                let unread = history.unread.get(conv).copied().unwrap_or(0);
                let name = self.conv_name(conv);
                let glyph = if conv.starts_with('#') { Glyph::Channel } else { Glyph::Node(live.node_of(conv).map_or(NodeKind::Chat, |n| n.contact.kind)) };
                let preview = match last {
                    Some(m) => {
                        let who = if m.mine() { Some(t!("Vous", "You", "Jij")) } else { m.author.as_deref() };
                        who.map_or(m.text.clone(), |w| tf!("{w} : {}", "{w}: {}", "{w}: {}", m.text))
                    }
                    None => t!("Aucun message", "No messages", "Geen berichten").into(),
                };
                let when = last.map(|m| short_time(m.seen.min(shown_at(m)))).unwrap_or_default();
                let selected = self.pane == Pane::Chat(conv.clone());
                let (pinned, muted) = (history.pinned.contains(conv), history.muted.contains(conv));
                let check = self.selecting.as_ref().map(|chosen| self.deletable(conv).then(|| chosen.contains(conv)));
                let faded = check == Some(None);
                let response = row(ui, &p, Row { glyph, name: &name, line: &preview, when: &when, badge: if muted { 0 } else { unread }, selected, faded, pinned, muted, check: check.flatten() });
                match check {
                    Some(Some(_)) if response.clicked() => toggle = Some(conv.clone()),
                    Some(_) => {}
                    None => {
                        if response.clicked() {
                            open = Some(conv.clone());
                        }
                        response.context_menu(|ui| {
                            if let Some(chosen) = self.conv_menu(ui, conv) {
                                act = Some((conv.clone(), chosen));
                            }
                        });
                    }
                }
            }
        });
        if let Some(conv) = toggle {
            self.toggle_selected(conv);
        }
        if let Some(conv) = open {
            self.open_chat(conv);
        }
        if let Some((conv, chosen)) = act {
            self.conv_act(&conv, chosen);
        }
        if join {
            self.joining = Some(channels::Joining::new(channels::Way::Join, String::new()));
        }
    }

    /// Les favoris d'abord, puis les plus récentes.
    fn conv_order(&self, live: &Live, history: &History) -> Vec<Conv> {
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
        convs.sort_by_key(|c| (!history.pinned.contains(c), std::cmp::Reverse(history.last(c).map_or(-1, |m| m.id as i64))));
        convs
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
            let field = TextEdit::singleline(&mut self.search)
                .hint_text(RichText::new(t!("Chercher un nom", "Search for a name", "Zoek een naam")).color(p.muted))
                .margin(vec2(12.0, 8.0))
                .desired_width(side() - 32.0);
            ui.add(field);
        });
        let Some(live) = &self.live else { return };
        let count = |f: Filter| live.nodes.iter().filter(|n| f.keeps(n.contact.kind)).count();
        // Une seconde ligne plutôt qu'un filtre coupé, quand les mots ou les nombres sont longs.
        egui::Frame::new().inner_margin(egui::Margin::symmetric(12, 0)).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
                for (filter, label) in [
                    (Filter::All, t!("Tous", "All", "Alle")),
                    (Filter::People, t!("Contacts", "Contacts", "Contacten")),
                    (Filter::Repeaters, t!("Relais", "Repeaters", "Repeaters")),
                    (Filter::Others, t!("Autres", "Others", "Andere")),
                ] {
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
        });
        let mut add = None;
        match self.list_head(ui, t!("Ajouter un contact", "Add a contact", "Een contact toevoegen")) {
            Head::Add => add = Some(String::new()),
            Head::Other(head) => self.head_act(head),
            Head::None => {}
        }
        let Some(live) = &self.live else { return };

        let mut wanted = self.search.trim().to_lowercase();
        // Un lien collé dans la recherche désigne un contact précis.
        let pasted = crate::card::read(&self.search).ok();
        if let Some(card) = &pasted {
            wanted = hex(&card.key);
        }
        let mut list: Vec<&Node> = live
            .nodes
            .iter()
            .filter(|n| self.filter.keeps(n.contact.kind))
            .filter(|n| wanted.is_empty() || n.contact.name.to_lowercase().contains(&wanted) || hex(&n.contact.key).starts_with(&wanted))
            .collect();
        list.sort_by_key(|n| std::cmp::Reverse(heard_at(&n.contact).unwrap_or(0)));

        let (mut open, mut toggle) = (None, None);
        ScrollArea::vertical().id_salt("nodes").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if list.is_empty() && pasted.is_some() {
                self.hint(
                    ui,
                    t!("Vous avez collé un contact qui n'est pas dans cette liste.", "You pasted a contact that is not in this list.", "Je hebt een contact geplakt dat niet in deze lijst staat."),
                );
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.add_space(16.0);
                    if button(ui, &p, t!("Ajouter ce contact", "Add this contact", "Dit contact toevoegen"), Look::Primary, true).clicked() {
                        add = Some(self.search.clone());
                    }
                });
            } else if list.is_empty() {
                let text = if !wanted.is_empty() {
                    t!("Aucun voisin ne porte ce nom.", "No node has this name.", "Geen enkele node heeft deze naam.")
                } else if self.phase == Phase::Syncing {
                    t!("Lecture des voisins…", "Reading nodes…", "Nodes lezen…")
                } else {
                    t!(
                        "Aucun voisin entendu pour l'instant. Ils apparaissent dès que leur annonce parvient à votre module.",
                        "No node heard yet. They appear as soon as their advert reaches your module.",
                        "Nog geen node gehoord. Ze verschijnen zodra hun aankondiging je module bereikt."
                    )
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
                    let (rect, _) = ui.allocate_exact_size(vec2(side(), 22.0), Sense::hover());
                    ui.painter().text(rect.left_center() + vec2(20.0, 0.0), Align2::LEFT_CENTER, title, medium(12.0), p.muted);
                }
                let c = &node.contact;
                let line = format!("{} · {}", kind_name(c.kind), hops_text(c.hops));
                let when = heard.map(ago_short).unwrap_or_default();
                let selected = self.pane == Pane::Node(c.key);
                let name = if c.name.is_empty() { t!("Sans nom", "No name", "Geen naam") } else { &c.name };
                let conv = direct_conv(&c.key);
                let check = self.selecting.as_ref().map(|chosen| node.saved.then(|| chosen.contains(&conv)));
                let row = row(ui, &p, Row { glyph: Glyph::Node(c.kind), name, line: &line, when: &when, badge: 0, selected, faded: !node.saved, pinned: false, muted: false, check: check.flatten() });
                match check {
                    Some(Some(_)) if row.clicked() => toggle = Some(conv),
                    Some(_) => {}
                    None if row.clicked() => open = Some(c.key),
                    None => {}
                }
            }
            ui.add_space(12.0);
        });
        if let Some(conv) = toggle {
            self.toggle_selected(conv);
        }
        if let Some(key) = open {
            self.pane = Pane::Node(key);
        }
        if let Some(text) = add {
            self.start_adding(text);
        }
    }

    // ---------------------------------------------------------------- panneau principal

    fn content(&mut self, ui: &mut Ui) {
        match self.pane.clone() {
            Pane::Empty => {
                let text = if self.phase == Phase::Syncing {
                    t!("Lecture du module en cours.", "Reading the module.", "De module wordt gelezen.")
                } else {
                    t!("Choisissez une conversation ou un voisin.", "Choose a conversation or a node.", "Kies een gesprek of een node.")
                };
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
        let title = self.conv_name(conv);
        let subtitle = match node {
            _ if channel && title == "Public" => {
                t!("Canal public, lisible par tout le réseau", "Public channel, readable by the whole network", "Openbaar kanaal, leesbaar voor het hele netwerk").to_owned()
            }
            _ if channel => t!("Canal, lisible par ceux qui en ont la clé", "Channel, readable by those who have its key", "Kanaal, leesbaar voor wie de sleutel heeft").to_owned(),
            Some(n) => format!("{} · {}", kind_name(n.contact.kind), hops_text(n.contact.hops)),
            None => t!("Contact inconnu du module", "Contact unknown to the module", "Contact onbekend bij de module").to_owned(),
        };
        let blocked = match node {
            _ if !self.online() => Some(t!(
                "Vous pourrez écrire dès que le module sera reconnecté.",
                "You can write again once the module is reconnected.",
                "Je kunt weer schrijven zodra de module opnieuw verbonden is."
            )),
            _ if channel => None,
            None => Some(t!(
                "Pour répondre, votre module doit d'abord recevoir l'annonce de ce contact.",
                "To reply, your module must first receive this contact's advert.",
                "Om te antwoorden moet je module eerst de aankondiging van dit contact ontvangen."
            )),
            Some(n) if !n.saved => Some(t!(
                "Ajoutez d'abord cette personne à vos contacts, depuis sa fiche.",
                "First add this person to your contacts, from their page.",
                "Voeg deze persoon eerst toe aan je contacten, vanaf de pagina van die persoon."
            )),
            Some(n) if n.contact.kind != NodeKind::Chat => Some(t!(
                "Les salons, relais et capteurs demandent un mot de passe, pas encore pris en charge ici.",
                "Rooms, repeaters and sensors need a password, which is not supported here yet.",
                "Chatrooms, repeaters en sensoren vragen een wachtwoord. Dat wordt hier nog niet ondersteund."
            )),
            _ => None,
        };
        let limit = text_limit(channel, live.title());

        // En-tête
        let head = Rect::from_min_size(area.min, vec2(area.width(), 66.0));
        let contact = node.map(|n| n.contact.key);
        let mut profile = None;
        if let Some(key) = contact {
            let name = ui.painter().layout_no_wrap(title.clone(), bold(17.0), p.ink);
            let spot = Rect::from_min_size(head.left_top() + vec2(20.0, 8.0), vec2((name.size().x + 34.0).clamp(150.0, head.width() - 100.0), 50.0));
            let response = ui.interact(spot, ui.scope_id().with("profile"), Sense::click());
            if response.hovered() {
                ui.painter().rect_filled(spot, 10.0, p.hover);
            }
            theme::chevron(ui.painter(), head.left_top() + vec2(28.0 + name.size().x + 12.0, 24.0), p.muted);
            profile = finish(ui, &p, response, spot, &title, true).on_hover_text(t!("Voir sa fiche", "View their page", "Pagina bekijken")).clicked().then_some(key);
        }
        let written = ui.painter().text(head.left_top() + vec2(28.0, 14.0), Align2::LEFT_TOP, &title, bold(17.0), p.ink);
        let (pinned, muted) = self.history_ref().map_or((false, false), |h| (h.pinned.contains(conv), h.muted.contains(conv)));
        let mut after = written.right() + if contact.is_some() { 30.0 } else { 12.0 };
        if pinned {
            theme::star(ui.painter(), pos2(after, written.center().y), 6.5, p.accent);
            after += 18.0;
        }
        if muted {
            theme::muted(ui.painter(), pos2(after, written.center().y), p.muted);
        }
        ui.painter().text(head.left_top() + vec2(28.0, 38.0), Align2::LEFT_TOP, subtitle, regular(12.5), p.muted);
        ui.painter().hline(head.x_range(), head.bottom(), Stroke::new(1.0, p.line));

        let more = Rect::from_center_size(pos2(head.right() - 36.0, head.center().y), vec2(36.0, 36.0));
        let response = ui.interact(more, ui.scope_id().with("more"), Sense::click());
        if response.hovered() || egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&response)) {
            ui.painter().rect_filled(more, 10.0, p.hover);
        }
        for dx in [-6.0, 0.0, 6.0] {
            ui.painter().circle_filled(more.center() + vec2(dx, 0.0), 2.0, p.muted);
        }
        let response = finish(ui, &p, response, more, t!("Plus d'options", "More options", "Meer opties"), true).on_hover_text(t!("Plus d'options", "More options", "Meer opties"));
        let mut act = None;
        egui::Popup::menu(&response).align(egui::RectAlign::BOTTOM_END).show(|ui| {
            ui.set_min_width(200.0);
            act = self.conv_menu(ui, conv);
        });

        if let Some(key) = profile {
            self.see(sheet::Who::Key(key));
        }
        if let Some(act) = act {
            self.conv_act(conv, act);
        }

        // Saisie, dont la hauteur suit le texte
        let calm = self.detail.is_none() && self.sheet.is_empty() && self.adding.is_none();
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
                .hint_text(RichText::new(t!("Écrire un message", "Write a message", "Schrijf een bericht")).color(p.muted))
                .font(regular(14.5))
                .desired_rows(1)
                .desired_width(field_width)
                .margin(vec2(14.0, 11.0))
                .return_key(egui::KeyboardShortcut::new(Modifiers::SHIFT, Keyboard::Enter));
            let response = ui.scope_builder(UiBuilder::new().max_rect(field), |ui| ScrollArea::vertical().id_salt("draft").max_height(field_height).show(ui, |ui| ui.add(edit)).inner).inner;
            if calm && std::mem::take(&mut self.focus_composer) {
                response.request_focus();
            }
            if calm && response.has_focus() && ui.input(|i| i.key_pressed(Keyboard::Enter) && !i.modifiers.shift) {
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
            send |= finish(ui, &p, click, spot, t!("Envoyer", "Send", "Versturen"), ready).clicked();
            send &= ready;
            if size > 0 {
                let (text, color) = match too_long {
                    0 => (format!("{size} / {limit}"), p.muted),
                    1 => (t!("1 caractère de trop", "1 character too many", "1 teken te veel").to_owned(), p.warn),
                    n => (tf!("Trop long d'environ {n} caractères", "About {n} characters too long", "Ongeveer {n} tekens te lang"), p.warn),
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
        let (mut resend, mut detail, mut person, mut cancel, mut translating) = (None, None, None, None, None);
        self.learn_languages(conv);
        let online = self.online();
        let waits: HashMap<u64, u64> = self.retry.keys().filter_map(|id| Some((*id, self.retry_in(*id)?))).collect();
        let flash = self.flash.filter(|(_, at)| at.elapsed() < Duration::from_secs(3)).map(|(id, _)| id);
        let mut jump = self.jump.take();
        ui.scope_builder(UiBuilder::new().max_rect(middle), |ui| {
            ui.set_clip_rect(middle);
            ScrollArea::vertical().id_salt(("chat", conv)).auto_shrink([false, false]).stick_to_bottom(true).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let mut before: Option<&Message> = None;
                let messages: Vec<&Message> = self.history_ref().map(|h| h.messages.iter().filter(|m| m.conv == conv).collect()).unwrap_or_default();
                if messages.is_empty() {
                    ui.add_space(middle.height() * 0.5 - 12.0);
                    ui.vertical_centered(|ui| ui.label(RichText::new(t!("Aucun message pour l'instant.", "No messages yet.", "Nog geen berichten.")).color(p.muted)));
                }
                for m in messages {
                    let (offer, translation) = self.offer(m.id);
                    let look = Look2 { online, wait: waits.get(&m.id).copied(), flash: flash == Some(m.id), jump: jump == Some(m.id), offer, translation };
                    if look.jump {
                        jump = None;
                    }
                    match bubble(ui, &p, m, before, look) {
                        Some(Act::Resend) => resend = Some(m.id),
                        Some(Act::Detail) => detail = Some(m.id),
                        Some(Act::Person) => person = m.author.clone(),
                        Some(Act::Cancel) => cancel = Some(m.id),
                        Some(Act::Translate) => translating = Some((m.id, true)),
                        Some(Act::Original) => translating = Some((m.id, false)),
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
        if let Some(name) = person {
            self.see(sheet::Who::Name(name));
        }
        if flash.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        if let Some(id) = cancel {
            self.cancel_retry(id);
        }
        match translating {
            Some((id, true)) => self.ask_translation(id, &ui.ctx().clone()),
            Some((id, false)) => self.hide_translation(id),
            None => {}
        }
        if let Some(id) = resend {
            // Renvoyé à la main : les essais automatiques repartent de zéro.
            if conv.starts_with('@') {
                self.watch_delivery(id);
            }
            self.resend(id);
        }
    }

    fn node_page(&mut self, ui: &mut Ui, key: &Key) {
        let p = self.p;
        let Some(live) = &self.live else { return };
        let Some(node) = live.nodes.iter().find(|n| n.contact.key == *key) else {
            ui.label(RichText::new(t!("Ce voisin n'est plus enregistré sur le module.", "This node is no longer saved on the module.", "Deze node staat niet meer in de module.")).color(p.muted));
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
                ui.label(RichText::new(if c.name.is_empty() { t!("Sans nom", "No name", "Geen naam") } else { &c.name }).font(bold(22.0)));
                ui.label(RichText::new(kind_long(c.kind)).color(p.muted));
                if saved {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let (spot, _) = ui.allocate_exact_size(vec2(16.0, 18.0), Sense::hover());
                        theme::mark(ui.painter(), &p, spot.center(), Mark::Passed, 0.0);
                        ui.label(RichText::new(t!("Dans vos contacts", "In your contacts", "In je contacten")).font(medium(13.0)).color(p.accent));
                    });
                }
            });
        });
        ui.add_space(18.0);
        let mut copied = false;
        ui.horizontal_wrapped(|ui| {
            if !saved {
                if button(ui, &p, t!("Ajouter aux contacts", "Add to contacts", "Toevoegen aan contacten"), Look::Primary, online).clicked() {
                    self.start_adding(hex(key));
                }
            } else if c.kind == NodeKind::Chat && button(ui, &p, t!("Écrire un message", "Write a message", "Schrijf een bericht"), Look::Primary, true).clicked() {
                self.open_chat(direct_conv(key));
            }
            if testable {
                let test = button(
                    ui,
                    &p,
                    if testing { t!("Test en cours…", "Testing…", "Bezig met testen…") } else { t!("Tester la liaison", "Test the link", "Verbinding testen") },
                    Look::Primary,
                    online && !running,
                );
                if if running && !testing { test.on_hover_text(links::one_at_a_time()) } else { test }.clicked() {
                    self.test_links(vec![*key]);
                }
            }
            if button(ui, &p, t!("QR code", "QR code", "QR-code"), Look::Quiet, true).clicked() {
                self.sharing = Some(channels::Shared::Contact { name: c.name.clone(), key: *key, kind: c.kind, mine: false });
            }
            if button(ui, &p, t!("Copier la clé publique", "Copy public key", "Publieke sleutel kopiëren"), Look::Quiet, true).clicked() {
                ui.ctx().copy_text(hex(key));
                copied = true;
            }
            if saved && button(ui, &p, t!("Supprimer le contact…", "Delete the contact…", "Contact verwijderen…"), Look::Link, online).clicked() {
                self.ask_delete(&direct_conv(key));
            }
        });
        if copied {
            self.say(t!("Clé publique copiée.", "Public key copied.", "Publieke sleutel gekopieerd."));
        }
        ui.add_space(16.0);
        if let Some(at) = c.position {
            self.node_map(ui, key, c.kind, if c.name.is_empty() { t!("Sans nom", "No name", "Geen naam") } else { &c.name }, at);
            ui.add_space(8.0);
        }

        fact(ui, &p, t!("Dernière annonce", "Last advert", "Laatste aankondiging"), &last_advert(&c));
        fact(ui, &p, t!("Chemin", "Path", "Pad"), &path_text(c.hops));
        if let Some(Heard { snr, rssi, .. }) = signal {
            fact(ui, &p, t!("Réception (RX)", "Reception (RX)", "Ontvangst (RX)"), &detail::signal_text(rssi, snr));
            if testable {
                fact(ui, &p, t!("Émission (TX)", "Transmission (TX)", "Uitzending (TX)"), &links::hears_text(hears));
            }
        }
        if let Some((lat, lon)) = c.position {
            fact(ui, &p, t!("Position", "Position", "Positie"), &format!("{lat:.4}, {lon:.4}"));
            if let Some(km) = distance {
                fact(ui, &p, t!("Distance", "Distance", "Afstand"), &distance_text(km));
            }
        } else {
            fact(ui, &p, t!("Position", "Position", "Positie"), t!("Non partagée", "Not shared", "Niet gedeeld"));
        }
        if c.favourite {
            fact(ui, &p, t!("Favori", "Favourite", "Favoriet"), t!("Oui", "Yes", "Ja"));
        }
        fact(ui, &p, t!("Clé publique", "Public key", "Publieke sleutel"), &grouped(key));
        self.passages_section(ui, &c);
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
                if (button(ui, &p, t!("Enregistrer", "Save", "Opslaan"), Look::Primary, ready).clicked() || enter) && ready {
                    self.send(Command::Rename(name.trim().to_owned()));
                    keep = false;
                }
                keep &= !button(ui, &p, t!("Annuler", "Cancel", "Annuleren"), Look::Quiet, true).clicked();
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
                if button(ui, &p, t!("Renommer", "Rename", "Naam wijzigen"), Look::Link, online).clicked() {
                    self.name_edit = Some(title.clone());
                }
                if button(ui, &p, t!("Mon QR code", "My QR code", "Mijn QR-code"), Look::Link, true).clicked() {
                    self.sharing = Some(channels::Shared::Contact { name: title.clone(), key: me.key, kind: NodeKind::Chat, mine: true });
                }
            });
        }
        self.place_section(ui, &me);
        ui.add_space(22.0);

        if let Some((mv, used, total)) = battery {
            let volts = format!("{} V", decimal(mv as f64 / 1000.0, 2));
            let text = match charge(mv) {
                Some(percent) => tf!("Environ {percent} % ({volts})", "About {percent}% ({volts})", "Ongeveer {percent}% ({volts})"),
                None => t!("Non mesurée", "Not measured", "Niet gemeten").into(),
            };
            fact(ui, &p, t!("Batterie", "Battery", "Batterij"), &text);
            if total > 0 {
                fact(ui, &p, t!("Mémoire", "Memory", "Geheugen"), &tf!("{} % utilisés", "{}% used", "{}% gebruikt", used as u64 * 100 / total as u64));
            }
        }
        if let Some(d) = device.as_ref().filter(|d| !d.version.is_empty()) {
            fact(ui, &p, t!("Micrologiciel", "Firmware", "Firmware"), &d.version);
        }
        if me.freq_khz > 0 {
            let radio = tf!(
                "{} MHz, bande {} kHz, SF{}, CR{}, {} dBm",
                "{} MHz, bandwidth {} kHz, SF{}, CR{}, {} dBm",
                "{} MHz, bandbreedte {} kHz, SF{}, CR{}, {} dBm",
                decimal(me.freq_khz as f64 / 1000.0, 3),
                decimal(me.bandwidth_hz as f64 / 1000.0, 1),
                me.spreading,
                me.coding,
                me.tx_power
            );
            fact(ui, &p, "Radio", &radio);
        }
        if clock_ahead > 120 {
            fact(ui, &p, t!("Horloge", "Clock", "Klok"), &tf!("En avance de {}", "{} ahead", "Loopt {} voor", duration(clock_ahead as i64)));
        }
        if me.key != [0; 32] {
            fact(ui, &p, t!("Clé publique", "Public key", "Publieke sleutel"), &grouped(&me.key));
        }

        self.section(
            ui,
            t!("Se faire connaître", "Let others know you", "Laat je kennen"),
            t!(
                "Les autres doivent recevoir votre annonce avant de pouvoir vous écrire.",
                "Others must receive your advert before they can write to you.",
                "Anderen moeten eerst je aankondiging ontvangen voor ze je kunnen schrijven."
            ),
        );
        ui.horizontal(|ui| {
            if button(ui, &p, t!("Aux voisins directs", "To direct neighbours", "Aan directe buren"), Look::Primary, online).clicked() {
                self.send(Command::Advert { whole_mesh: false });
            }
            if button(ui, &p, t!("À tout le réseau", "To the whole network", "Aan het hele netwerk"), Look::Quiet, online)
                .on_hover_text(t!(
                    "Chaque relais répète l'annonce : à utiliser avec modération.",
                    "Every repeater repeats the advert: use it sparingly.",
                    "Elke repeater herhaalt de aankondiging: gebruik dit met mate."
                ))
                .clicked()
            {
                self.send(Command::Advert { whole_mesh: true });
            }
        });

        self.section(
            ui,
            t!("Horloge du module", "Module clock", "Klok van de module"),
            t!(
                "L'application la règle à chaque connexion. Faites-le vous-même si l'heure des messages semble fausse.",
                "The app sets it at every connection. Do it yourself if message times look wrong.",
                "De app zet ze juist bij elke verbinding. Doe het zelf als de tijd van berichten niet lijkt te kloppen."
            ),
        );
        if button(ui, &p, t!("Mettre à l'heure", "Set the clock", "Klok juist zetten"), Look::Quiet, self.phase == Phase::Ready).clicked() {
            self.send(Command::SetClock);
        }

        if let Some(pin) = device.and_then(|d| d.pin) {
            self.section(
                ui,
                t!("Code PIN Bluetooth", "Bluetooth PIN code", "Bluetooth-pincode"),
                t!(
                    "Il est demandé au premier appairage avec un téléphone ou un ordinateur.",
                    "It is asked for when first pairing with a phone or a computer.",
                    "Die wordt gevraagd bij de eerste koppeling met een telefoon of een computer."
                ),
            );
            ui.horizontal(|ui| {
                ui.set_min_height(26.0);
                let shown = match pin {
                    0 => t!("Choisi au hasard et affiché sur l'écran du module", "Picked at random and shown on the module's screen", "Willekeurig gekozen en getoond op het scherm van de module")
                        .to_owned(),
                    _ if self.pin_shown => format!("{pin:06}"),
                    _ => "••••••".to_owned(),
                };
                ui.label(RichText::new(shown).font(medium(15.0)));
                if pin != 0 && button(ui, &p, if self.pin_shown { t!("Masquer", "Hide", "Verbergen") } else { t!("Afficher", "Show", "Tonen") }, Look::Link, true).clicked() {
                    self.pin_shown = !self.pin_shown;
                }
            });
            ui.horizontal(|ui| {
                ui.add(TextEdit::singleline(&mut self.pin_edit).hint_text(RichText::new(t!("Nouveau code", "New code", "Nieuwe code")).color(p.muted)).margin(vec2(12.0, 10.0)).desired_width(130.0));
                self.pin_edit.retain(|c| c.is_ascii_digit());
                self.pin_edit.truncate(6);
                let wanted = self.pin_edit.parse::<u32>().ok().filter(|n| (100_000..=999_999).contains(n));
                if button(ui, &p, t!("Changer le code", "Change the code", "Code wijzigen"), Look::Quiet, online && wanted.is_some()).clicked() {
                    if let Some(pin) = wanted {
                        self.send(Command::SetPin(pin));
                    }
                }
            });
            if self.pin_edit.len() == 6 && self.pin_edit.starts_with('0') {
                ui.label(RichText::new(t!("Le code ne peut pas commencer par 0.", "The code cannot start with 0.", "De code mag niet met 0 beginnen.")).color(p.warn).size(13.0));
            }
            if pin_changed {
                ui.label(
                    RichText::new(t!(
                        "Nouveau code enregistré. Il s'appliquera après un redémarrage du module.",
                        "New code saved. It will apply after the module restarts.",
                        "Nieuwe code opgeslagen. Ze geldt nadat de module opnieuw is opgestart."
                    ))
                    .color(p.accent)
                    .size(13.5),
                );
                if button(ui, &p, t!("Redémarrer le module", "Restart the module", "Module herstarten"), Look::Quiet, online).clicked() {
                    if let Some(live) = &mut self.live {
                        live.pin_changed = false;
                    }
                    self.send(Command::Reboot);
                }
            }
        }

        self.section(
            ui,
            t!("Sauvegarde", "Backup", "Back-up"),
            t!(
                "Vos conversations sont sur cet ordinateur. Gardez-en une copie, ou reprenez celle d'un autre.",
                "Your conversations are on this computer. Keep a copy, or bring one from another.",
                "Je gesprekken staan op deze computer. Bewaar een kopie of haal er een terug van een andere computer."
            ),
        );
        if button(ui, &p, t!("Sauvegarder ou restaurer", "Back up or restore", "Back-up maken of terugzetten"), Look::Quiet, true).clicked() {
            self.backup = Some(backup::Step::Choice);
        }

        ui.add_space(30.0);
        ui.horizontal(|ui| {
            if button(
                ui,
                &p,
                if self.phase == Phase::Reconnecting {
                    t!("Arrêter la reconnexion", "Stop reconnecting", "Stoppen met verbinden")
                } else {
                    t!("Se déconnecter", "Disconnect", "Verbinding verbreken")
                },
                Look::Quiet,
                true,
            )
            .clicked()
            {
                self.send(Command::Disconnect);
            }
            if button(ui, &p, t!("Actualiser", "Refresh", "Vernieuwen"), Look::Link, self.phase == Phase::Ready).clicked() {
                self.send(Command::Refresh);
            }
        });

        // macOS a sa fenêtre « About » dans le menu ; ailleurs, la signature trouve sa place ici.
        if !cfg!(target_os = "macos") {
            self.section(
                ui,
                t!("À propos", "About", "Over"),
                t!("Messagerie de bureau pour modules MeshCore.", "Desktop messaging for MeshCore modules.", "Berichten op de computer voor MeshCore-modules."),
            );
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
    fn stage(&mut self, ctx: &egui::Context) {
        use crate::install::Why;
        use crate::update::{State, Update};
        let manual = |why| State::Manual(Update { version: "9.0.0".into(), file: String::new(), digest: None }, why);
        let Some(view) = self.options.view.clone() else { return };
        match view.as_str() {
            "pairing" => self.phase = Phase::Pairing,
            "found" => {
                self.phase = Phase::Scanning;
                self.found = vec![Found { id: "1".into(), name: "MeshCore-🇧🇪 Balcon 🌲".into(), rssi: Some(-58) }, Found { id: "2".into(), name: "MeshCore-A41F".into(), rssi: Some(-84) }];
            }
            "error" => {
                self.searched = true;
                self.error = Some(
                    t!(
                        "Le Bluetooth est éteint ou n'est pas autorisé pour cette application. Vérifiez-le dans les réglages du système, puis réessayez.",
                        "Bluetooth is off or not allowed for this app. Check it in the system settings, then try again.",
                        "Bluetooth staat uit of is niet toegestaan voor deze app. Controleer dit in de systeeminstellingen en probeer het opnieuw."
                    )
                    .into(),
                );
            }
            "update" => self.news.hear(State::Ready("9.0.0".into())),
            "update-manual" => self.news.hear(manual(Why::Homemade)),
            "update-moved" => self.news.hear(manual(Why::Moved)),
            "update-failed" => self.news.hear(manual(Why::Failed)),
            "update-asked" => {
                self.news.hear(manual(Why::Homemade));
                self.news.asked = true;
            }
            "update-done" => self.news.fresh = true,
            "settings" => self.settings = true,
            "settings-latest" | "settings-moved" | "settings-soon" | "settings-fetching" | "settings-ready" | "settings-failed" => {
                self.settings = true;
                if view == "settings-moved" {
                    self.installer = Err(Why::Moved);
                }
                self.news.hear(match view.as_str() {
                    "settings-soon" => State::Soon("9.0.0".into()),
                    "settings-missing" => State::Missing("9.0.0".into()),
                    "settings-fetching" => State::Fetching("9.0.0".into()),
                    "settings-ready" => State::Ready("9.0.0".into()),
                    "settings-failed" => manual(Why::Failed),
                    _ => State::Latest,
                });
            }
            // Interroge vraiment GitHub.
            "settings-ask" => {
                self.settings = true;
                self.look_for_update(ctx);
            }
            "whats-new" => self.whats_new = true,
            "backup" => self.backup = Some(backup::Step::Choice),
            // Ouvre la vraie fenêtre de fichier du système.
            "backup-file" => self.backup = Some(backup::Step::Ask(backup::Goal::Save)),
            "backup-confirm" => {
                let mut data = Store::default();
                for at in 0..312 {
                    data.history(&[1; 32]).receive(channel_conv("Public"), None, at.to_string(), at, at as i64, None, None);
                }
                self.backup = Some(backup::Step::Confirm(Box::new(crate::backup::Backup { at: 1_797_771_600, data })));
            }
            "backup-contacts" if self.phase == Phase::Ready => {
                let list = ["Marie", "Jean", "Simon"].map(|name| Contact::by_hand(&crate::sim::key_of(name), NodeKind::Chat, name, None, now()));
                self.backup = Some(backup::Step::End {
                    title: t!("Sauvegarde restaurée", "Backup restored", "Back-up teruggezet"),
                    text: backup::restored(Default::default()),
                    missing: list.into_iter().map(backup::Put::Contact).collect(),
                });
            }
            "backup-done" => {
                let file = std::env::temp_dir().join(format!("companion-view-{}.json", std::process::id()));
                self.backup = Some(self.chosen(backup::Goal::Save, &file));
                let _ = std::fs::remove_file(file);
            }
            _ if self.phase != Phase::Ready => return,
            "public" => self.open_chat(channel_conv("Public")),
            "chat" => {
                let pierre = direct_conv(&crate::sim::key_of("Pierre"));
                self.open_chat(pierre.clone());
                self.write_message(
                    &pierre,
                    t!(
                        "Oui, elle est en place. Viens vers 19 h, je te montrerai le réglage !",
                        "Yes, it's up. Come by around 7 pm, I'll show you how to tune it!",
                        "Ja, ze staat er. Kom rond 19 uur langs, dan toon ik je hoe je ze afstelt!"
                    ),
                );
                let juda = direct_conv(&crate::sim::key_of("Juda"));
                self.write_message(&juda, t!("Il y a quelqu'un ?", "Is anyone there?", "Is er iemand?"));
                self.drafts.insert(pierre, t!("À ce soir", "See you tonight", "Tot vanavond").into());
            }
            "detail" | "detail-mine" | "detail-unknown" => {
                self.open_chat(channel_conv(if view == "detail-unknown" { "#randonnée" } else { "Public" }));
                let wanted = |m: &&Message| if view == "detail-mine" { m.routes.len() > 1 && m.mine() } else { m.author.as_deref() != Some("Luc") };
                if view == "detail-mine" && !self.history_ref().is_some_and(|h| h.messages.iter().any(|m| m.mine())) {
                    self.write_message(&channel_conv("Public"), t!("Bien reçu, je monte demain.", "Got it, I'm going up tomorrow.", "Goed ontvangen, ik ga morgen naar boven."));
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
            "search" | "search-open" => {
                self.msg_search = "citadelle".into();
                if view == "search-open" {
                    let found = self.history_ref().and_then(|h| find::matching(h, "citadelle").first().map(|m| (m.conv.clone(), m.id)));
                    let Some((conv, id)) = found else { return };
                    self.open_chat(conv);
                    // Le temps de la capture, le message reste mis en avant.
                    (self.jump, self.flash) = (Some(id), Some((id, Instant::now() + Duration::from_secs(60))));
                }
            }
            "translate" | "translate-done" | "translate-ask" => {
                let conv = channel_conv("Public");
                let t = now();
                // Message inventé, dans une autre langue que celle de l'application.
                let (author, text) = match crate::lang::get() {
                    crate::lang::Lang::English => ("Hans", "Hallo zusammen, ist heute Abend jemand auf dem Berg unterwegs?"),
                    _ => ("Ellie", "Hello everyone, is anyone heading up the hill tonight with a radio?"),
                };
                let Some(history) = self.history() else { return };
                history.receive(conv.clone(), Some(author.into()), text.into(), t, t as i64, Some(2), None);
                let id = history.messages.last().map(|m| m.id).unwrap_or_default();
                self.open_chat(conv.clone());
                self.learn_languages(&conv);
                match view.as_str() {
                    "translate-done" => {
                        let shown = t!(
                            "Bonjour à tous, quelqu'un monte sur la colline ce soir avec une radio ?",
                            "Hello everyone, is anyone going up the mountain tonight?",
                            "Hallo allemaal, gaat er vanavond iemand met een radio de heuvel op?"
                        );
                        self.translations.insert(id, translate::Translated::Done(shown.into()));
                    }
                    "translate-ask" => self.consent = Some(id),
                    _ => {}
                }
            }
            "select" => {
                let pierre = direct_conv(&crate::sim::key_of("Pierre"));
                let other = self.live.as_ref().and_then(|l| l.channels.iter().find(|c| c.1 != "Public")).map(|c| channel_conv(&c.1));
                self.selecting = Some([Some(pierre), other].into_iter().flatten().collect());
            }
            "bulk-add" => {
                self.tab = Tab::Nodes;
                // Clés et canal inventés pour l'exemple.
                let list = [
                    crate::card::contact_link("Jo", &crate::sim::key_of("Jo"), NodeKind::Chat),
                    crate::card::contact_link("Pierre", &crate::sim::key_of("Pierre"), NodeKind::Chat),
                    crate::card::channel_link(t!("Famille", "Family", "Familie"), &[0x5a; 16]),
                    crate::card::contact_link(t!("Relais du Thier", "Thier repeater", "Repeater Thier"), &crate::sim::key_of("Thier"), NodeKind::Repeater),
                    "meshcore://contact/add?name=Lou&public_key=0123456789".into(),
                ]
                .join("\n");
                self.start_bulk_add(&list);
            }
            "bulk-delete" => {
                let pierre = direct_conv(&crate::sim::key_of("Pierre"));
                let others: Vec<Conv> = self.live.as_ref().map(|l| l.channels.iter().filter(|c| c.1 != "Public").map(|c| channel_conv(&c.1)).collect()).unwrap_or_default();
                let chosen: Vec<Conv> = others.into_iter().chain([pierre]).collect();
                self.selecting = Some(chosen.iter().cloned().collect());
                self.start_bulk_delete(&chosen);
            }
            "status" | "retry" => {
                let conv = direct_conv(&crate::sim::key_of("Pierre"));
                let t = now();
                if let Some(h) = self.history() {
                    h.messages.retain(|m| m.conv != conv);
                    let mine = [
                        (Status::Delivered, t!("Je suis en bas.", "I'm downstairs.", "Ik sta beneden.")),
                        (Status::Unconfirmed, t!("Tu me reçois ?", "Can you hear me?", "Hoor je mij?")),
                        (Status::Failed, t!("Je réessaie.", "Trying again.", "Ik probeer opnieuw.")),
                        (Status::Sending, t!("Et maintenant ?", "And now?", "En nu?")),
                    ];
                    for (status, text) in mine {
                        let id = h.next_id();
                        h.messages.push(Message { id, conv: conv.clone(), status, text: text.into(), at: t, seen: t as i64, ..Default::default() });
                    }
                    h.receive(conv.clone(), None, t!("Je te reçois maintenant.", "I can hear you now.", "Nu hoor ik je.").into(), t, t as i64, Some(1), None);
                }
                if view == "retry" {
                    let doubt = self.history_ref().and_then(|h| h.messages.iter().find(|m| m.conv == conv && m.status == Status::Unconfirmed)).map(|m| m.id);
                    if let Some(id) = doubt {
                        self.retry.insert(id, retry::Retry { due: Some(Instant::now() + Duration::from_secs(52)), done: 1 });
                    }
                }
                self.open_chat(conv);
            }
            "person" | "person-unknown" | "hop" | "hop-unknown" => {
                use sheet::Who;
                self.open_chat(channel_conv("Public"));
                self.see(match view.as_str() {
                    "person" => Who::Name("Luc".into()),
                    "person-unknown" => Who::Name("Marie".into()),
                    "hop" => Who::Hop(hex(&crate::sim::key_of("Relais Citadelle")[..1])),
                    _ => Who::Hop("00".into()),
                });
            }
            "person-page" => {
                self.tab = Tab::Nodes;
                self.pane = Pane::Node(crate::sim::key_of("Luc"));
            }
            "person-paths" => {
                self.tab = Tab::Nodes;
                self.pane = Pane::Node(crate::sim::key_of("Pierre"));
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
            "offer" => {
                self.offer_place = true;
                self.open_chat(channel_conv("Public"));
            }
            "add" | "add-short" | "add-confirm" | "add-known" | "add-search" => {
                self.tab = Tab::Nodes;
                // Clé inventée, sans personne derrière.
                let key = hex(&crate::sim::key_of(if view == "add-known" { "Pierre" } else { "Jo" }));
                let link = format!("meshcore://contact/add?name=%f0%9f%87%a7%f0%9f%87%aaJo.exemple.be&public_key={key}&type=1");
                match view.as_str() {
                    "add" => self.start_adding(String::new()),
                    "add-short" => self.start_adding(link[..link.len() - 20].to_owned()),
                    "add-search" => self.search = link,
                    _ => self.start_adding(link),
                }
            }
            "module-place" => {
                self.pane = Pane::Module;
                self.place.spot = Some((50.6445, 5.5775));
            }
            "channel-add" | "channel-link" | "channel-create" | "channel-hashtag" => {
                use channels::{Joining, Way};
                self.open_chat(channel_conv("Public"));
                // Clé inventée pour l'exemple.
                let link = "meshcore://channel/add?name=Famille&secret=00112233445566778899aabbccddeeff".to_owned();
                let mut joining = match view.as_str() {
                    "channel-link" => Joining::new(Way::Join, link),
                    "channel-create" => Joining::new(Way::Create, String::new()),
                    "channel-hashtag" => Joining::new(Way::Hashtag, String::new()),
                    _ => Joining::new(Way::Join, String::new()),
                };
                match view.as_str() {
                    "channel-create" => joining.name = t!("Famille", "Family", "Familie").into(),
                    "channel-hashtag" => joining.name = "balade-liege".into(),
                    _ => {}
                }
                self.joining = Some(joining);
            }
            "channel-share" | "channel-delete" => {
                let Some((index, name)) = self.live.as_ref().and_then(|l| l.channels.iter().find(|c| c.1 != "Public").cloned()) else { return };
                let secret = self.channel_secret(&name).unwrap_or_default();
                self.open_chat(channel_conv(&name));
                if view == "channel-share" {
                    self.sharing = Some(channels::Shared::Channel { name, secret });
                } else {
                    self.deleting = Some(channels::Deleting { what: channels::Gone::Channel { index, name, secret }, waiting: false });
                }
            }
            "my-qr" => {
                self.pane = Pane::Module;
                let me = self.live.as_ref().and_then(|l| Some((l.title().to_owned(), l.me.as_ref()?.key)));
                if let Some((name, key)) = me {
                    self.sharing = Some(channels::Shared::Contact { name, key, kind: NodeKind::Chat, mine: true });
                }
            }
            "contact-delete" => {
                self.tab = Tab::Nodes;
                let key = crate::sim::key_of("Pierre");
                self.pane = Pane::Node(key);
                self.ask_delete(&direct_conv(&key));
            }
            "pins" | "wide" => {
                let pierre = direct_conv(&crate::sim::key_of("Pierre"));
                let others: Vec<Conv> = self.live.as_ref().map(|l| l.channels.iter().filter(|c| c.1 != "Public").map(|c| channel_conv(&c.1)).collect()).unwrap_or_default();
                if let Some(history) = self.history() {
                    history.pinned.insert(pierre.clone());
                    history.muted.extend(others.into_iter().take(1));
                }
                if view == "wide" {
                    self.store.side = Some(420.0);
                }
                self.open_chat(pierre);
            }
            "quit" | "quit-update" => {
                self.open_chat(channel_conv("Public"));
                if view == "quit-update" {
                    self.news.hear(State::Ready("9.0.0".into()));
                }
                self.quitting = true;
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
            _ if self.detail.is_some() || !self.sheet.is_empty() => true,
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

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        self.draw(ui);
        self.open_file_choice(&ui.ctx().clone(), frame);
    }

    fn on_exit(&mut self) {
        self.fail_pending();
        self.save();
        self.send(Command::Disconnect);
        // Laisse au module le temps de savoir qu'il est libre.
        if self.live.as_ref().is_some_and(|l| !l.demo) {
            std::thread::sleep(Duration::from_millis(300));
        }
        self.install_update();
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

    /// Le nombre de messages non lus se voit aussi quand la fenêtre est derrière une autre.
    fn count_unread(&mut self, ctx: &egui::Context) {
        // Une capture se fait sans prendre la main : on la montre comme si quelqu'un la regardait.
        self.watched = self.options.screenshot.is_some() || ctx.input(|i| i.focused);
        if let (true, Pane::Chat(conv)) = (self.watched, self.pane.clone()) {
            if self.history().is_some_and(|h| h.unread.remove(&conv).is_some()) {
                self.touch();
            }
        }
        let unread = self.history_ref().map_or(0, History::unread_total);
        if unread != self.title_unread {
            self.title_unread = unread;
            let title = if unread > 0 { format!("({unread}) {}", crate::APP_NAME) } else { crate::APP_NAME.to_owned() };
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
            // Une capture ou un contrôle ne passe pas par le Dock.
            #[cfg(all(target_os = "macos", not(test)))]
            if self.options.screenshot.is_none() && self.options.check_about.is_none() {
                crate::mac_about::badge(unread);
            }
        }
    }

    fn tick(&mut self, ctx: &egui::Context) {
        #[cfg(target_os = "macos")]
        self.check_about(ctx);
        self.watch_probe(ctx);
        self.watch_place();
        let before = self.options.check_install.as_ref().map(|_| self.news.state.clone());
        self.news.read();
        if let Some(before) = before {
            if before != self.news.state {
                println!("mise à jour : {:?}", self.news.state);
            }
            if ctx.input(|i| i.viewport().close_requested()) {
                println!("fermeture demandée");
            }
            if matches!(self.news.state, crate::update::State::Ready(_)) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        self.hold_close(ctx);
        self.count_unread(ctx);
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
        self.retry_due(ctx);
        self.show_activity(ctx);
        self.exported();
        self.translations_arrived();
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
        self.stage(&ui.ctx().clone());
        self.p = palette(ui.visuals().dark_mode);
        let p = self.p;
        ui.painter().rect_filled(ui.max_rect(), 0.0, p.bg);
        let full = self.update_band(ui, ui.max_rect());
        if self.live.as_ref().is_some_and(|l| l.me.is_some()) {
            self.side_handle(ui, full);
            let (side, mut main) = full.split_left_right_at_x(full.left() + side());
            ui.painter().rect_filled(side, 0.0, p.side);
            let (side, foot) = side.split_top_bottom_at_y(side.bottom() - prefs::HEIGHT);
            ui.painter().hline(foot.x_range(), foot.top(), Stroke::new(1.0, p.line));
            self.preferences(ui, foot.shrink2(vec2(16.0, 0.0)));
            if self.offer_place && self.online() {
                main = self.place_offer(ui, main);
            }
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
            ui.scope_builder(UiBuilder::new().id_salt("connect").max_rect(full), |ui| self.connect_screen(ui));
            let foot = full.with_min_y(full.bottom() - prefs::HEIGHT);
            self.preferences(ui, Rect::from_center_size(foot.center(), vec2(268.0, prefs::HEIGHT)));
        }
        // Une seule fenêtre à la fois : la fiche prend la place du message, qui revient ensuite.
        if self.sheet.is_empty() {
            self.detail_window(&ui.ctx().clone());
        } else {
            self.sheet_window(&ui.ctx().clone());
        }
        self.add_window(&ui.ctx().clone());
        self.join_window(&ui.ctx().clone());
        self.share_window(&ui.ctx().clone());
        self.delete_window(&ui.ctx().clone());
        self.bulk_window(&ui.ctx().clone());
        self.consent_window(&ui.ctx().clone());
        self.backup_window(&ui.ctx().clone());
        self.settings_window(&ui.ctx().clone());
        self.whats_new_window(&ui.ctx().clone());
        self.quit_window(&ui.ctx().clone());
        if std::mem::take(&mut self.new_shade) {
            ui.ctx().set_theme(self.store.shade.preference());
        }
        self.take_shot(&ui.ctx().clone());
    }
}

impl App {
    /// Le bord de la colonne se tire à la souris. Un double-clic la remet à sa largeur de départ.
    fn side_handle(&mut self, ui: &mut Ui, full: Rect) {
        let (least, most) = side_limits(full.width());
        // Une fenêtre rétrécie resserre aussi la colonne, sans oublier la largeur choisie.
        let wanted = self.store.side.filter(|w| w.is_finite()).unwrap_or(SIDE);
        set_side(wanted.clamp(least, most));
        let edge = Rect::from_x_y_ranges(full.left() + side() - 4.0..=full.left() + side() + 4.0, full.y_range());
        let response = ui.interact(edge, ui.scope_id().with("side-edge"), Sense::click_and_drag());
        if response.hovered() || response.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            ui.painter().vline(full.left() + side(), full.y_range(), Stroke::new(2.0, self.p.accent.gamma_multiply(0.5)));
        }
        if response.dragged() {
            if let Some(x) = response.interact_pointer_pos().map(|p| p.x) {
                set_side((x - full.left()).clamp(least, most));
                self.store.side = Some(side().round());
            }
        }
        if response.drag_stopped() {
            self.touch();
        }
        if response.double_clicked() {
            self.store.side = None;
            set_side(SIDE.clamp(least, most));
            self.touch();
        }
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
    pinned: bool,
    muted: bool,
    /// En sélection : cochée ou non. `None` hors sélection, ou pour une ligne qui ne peut pas être choisie.
    check: Option<bool>,
}

fn row(ui: &mut Ui, p: &Palette, r: Row) -> egui::Response {
    let left = 66.0;
    let when = ui.painter().layout_no_wrap(r.when.to_owned(), regular(12.0), if r.badge > 0 { p.accent } else { p.muted });
    let name_font = if r.badge > 0 { bold(14.0) } else { medium(14.0) };
    let marks = (r.pinned as u8 + r.muted as u8) as f32 * 18.0;
    let name = ui.painter().layout(r.name.to_owned(), name_font, if r.faded { p.muted } else { p.ink }, side() - left - 28.0 - when.size().x - marks);
    let line_width = side() - left - if r.badge > 0 { 54.0 } else { 20.0 };
    let line = whole_sentences(ui, r.line, line_width);
    let line = ui.painter().layout(line, regular(13.0), p.muted, line_width);
    let height = (name.size().y + line.size().y + 22.0).max(58.0);
    let (rect, response) = ui.allocate_exact_size(vec2(side(), height), Sense::click());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let plate = rect.shrink2(vec2(8.0, 1.0));
    if r.selected || response.hovered() {
        ui.painter().rect_filled(plate, 10.0, if r.selected { p.tint } else { p.hover });
    }
    let spot = pos2(rect.left() + 36.0, rect.center().y);
    match r.check {
        Some(on) => theme::check_box(ui.painter(), p, spot, on),
        None => avatar(ui.painter(), p, spot, 18.0, r.glyph, r.selected),
    }
    let top = rect.center().y - (name.size().y + line.size().y + 2.0) / 2.0;
    let name_height = name.size().y;
    ui.painter().galley(pos2(rect.left() + left, top), name, p.ink);
    ui.painter().galley(pos2(rect.left() + left, top + name_height + 2.0), line, p.muted);
    let mut x = rect.right() - 20.0 - when.size().x;
    let middle = top + 1.0 + when.size().y / 2.0;
    ui.painter().galley(pos2(x, top + 1.0), when, p.muted);
    if r.muted {
        x -= 16.0;
        theme::muted(ui.painter(), pos2(x, middle), p.muted);
    }
    if r.pinned {
        x -= 16.0;
        theme::star(ui.painter(), pos2(x + 3.0, middle), 5.5, p.accent);
    }
    if r.badge > 0 {
        let count = ui.painter().layout_no_wrap(r.badge.to_string(), medium(11.5), p.on_accent);
        let size = vec2((count.size().x + 12.0).max(20.0), 20.0);
        let spot = Rect::from_min_size(pos2(rect.right() - 20.0 - size.x, top + name_height + 2.0), size);
        ui.painter().rect_filled(spot, 10.0, p.accent);
        ui.painter().galley(spot.center() - count.size() / 2.0, count, p.on_accent);
    }
    let response = finish(ui, p, response, plate, r.name, true);
    if let Some(on) = r.check {
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, r.name));
    }
    response
}

/// Ce que l'on a choisi en tête de liste.
enum Head {
    None,
    Add,
    Other(HeadAct),
}

enum HeadAct {
    Select,
    Delete,
    Cancel,
}

impl App {
    /// En tête de liste : « + Ajouter » et « Sélectionner », ou, pendant une sélection, ce qu'on peut en faire.
    fn list_head(&self, ui: &mut Ui, label: &str) -> Head {
        let p = self.p;
        let (rect, _) = ui.allocate_exact_size(vec2(side(), 34.0), Sense::hover());
        // Un lien à droite, avec sa couleur.
        let link = |ui: &mut Ui, right: f32, text: &str, color: egui::Color32, enabled: bool| -> (bool, f32) {
            let galley = ui.painter().layout_no_wrap(text.to_owned(), medium(12.5), if enabled { color } else { p.muted.gamma_multiply(0.6) });
            let spot = Rect::from_min_size(pos2(right - galley.size().x - 16.0, rect.top() + 4.0), vec2(galley.size().x + 16.0, 26.0));
            let response = ui.interact(spot, ui.scope_id().with(("head", text)), if enabled { Sense::click() } else { Sense::hover() });
            if response.hovered() && enabled {
                ui.painter().rect_filled(spot, 8.0, p.hover);
            }
            ui.painter().galley(spot.center() - galley.size() / 2.0, galley, color);
            (finish(ui, &p, response, spot, text, enabled).clicked(), spot.left())
        };
        match &self.selecting {
            None => {
                let (select, left) = link(ui, rect.right() - 12.0, t!("Sélectionner", "Select", "Selecteren"), p.muted, true);
                let mut row = ui.new_child(UiBuilder::new().max_rect(rect.with_max_x(left)));
                if add_row(&mut row, &p, label) {
                    return Head::Add;
                }
                if select {
                    return Head::Other(HeadAct::Select);
                }
            }
            Some(chosen) => {
                let (cancel, left) = link(ui, rect.right() - 12.0, t!("Annuler", "Cancel", "Annuleren"), p.accent, true);
                let (delete, left) = link(ui, left - 2.0, t!("Supprimer", "Delete", "Verwijderen"), p.bad, !chosen.is_empty() && self.online());
                let count = match chosen.len() {
                    0 => t!("Cochez", "Tick", "Vink aan").to_owned(),
                    n => tf!("{n} choisis", "{n} chosen", "{n} gekozen"),
                };
                let text = ui.painter().layout(count, medium(13.0), p.ink, left - rect.left() - 28.0);
                ui.painter().galley(pos2(rect.left() + 22.0, rect.center().y - text.size().y / 2.0), text, p.ink);
                if cancel {
                    return Head::Other(HeadAct::Cancel);
                }
                if delete {
                    return Head::Other(HeadAct::Delete);
                }
            }
        }
        Head::None
    }

    fn head_act(&mut self, act: HeadAct) {
        match act {
            HeadAct::Select => self.selecting = Some(Default::default()),
            HeadAct::Cancel => self.selecting = None,
            HeadAct::Delete => {
                let chosen: Vec<Conv> = self.selecting.iter().flatten().cloned().collect();
                self.start_bulk_delete(&chosen);
            }
        }
    }

    /// Un canal du module ou un contact enregistré : on peut le supprimer.
    fn deletable(&self, conv: &str) -> bool {
        match conv.strip_prefix('#') {
            Some(name) => self.channel_secret(name).is_some(),
            None => self.live.as_ref().and_then(|l| l.node_of(conv)).is_some_and(|n| n.saved),
        }
    }

    fn toggle_selected(&mut self, conv: Conv) {
        if let Some(chosen) = &mut self.selecting {
            if !chosen.remove(&conv) {
                chosen.insert(conv);
            }
        }
    }
}

/// Action en tête de liste, avec son « + ».
fn add_row(ui: &mut Ui, p: &Palette, label: &str) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width().min(side()), 34.0), Sense::click());
    let plate = rect.shrink2(vec2(12.0, 1.0));
    if response.hovered() {
        ui.painter().rect_filled(plate, 9.0, p.hover);
    }
    let c = rect.left_center() + vec2(29.0, 0.0);
    ui.painter().circle_filled(c, 9.0, p.accent);
    for d in [vec2(4.0, 0.0), vec2(0.0, 4.0)] {
        ui.painter().line_segment([c - d, c + d], Stroke::new(1.6, p.on_accent));
    }
    ui.painter().text(c + vec2(18.0, 0.0), Align2::LEFT_CENTER, label, medium(13.5), p.accent);
    finish(ui, p, response, plate, label, true).clicked()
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
    /// Voir qui a écrit.
    Person,
    /// Ne plus renvoyer seul ce message.
    Cancel,
    Translate,
    /// Retirer la traduction.
    Original,
}

/// Ce qui change l'allure d'une bulle.
#[derive(Clone, Copy, Default)]
struct Look2<'a> {
    online: bool,
    /// Secondes avant le prochain essai automatique.
    wait: Option<u64>,
    /// Message trouvé par la recherche : il ressort un instant.
    flash: bool,
    /// Le faire venir sous les yeux.
    jump: bool,
    offer: translate::Offer,
    translation: Option<&'a str>,
}

/// Ce que l'on sait vraiment du sort d'un de nos messages.
fn passing(m: &Message, now: i64) -> (Mark, String) {
    let mut relays: Vec<&String> = m.routes.iter().flat_map(|r| &r.relays).collect();
    relays.sort();
    relays.dedup();
    let (mark, text) = match m.status {
        Status::Sending => (Mark::Waiting, t!("Envoi en cours…", "Sending…", "Bezig met versturen…").into()),
        Status::Delivered => (Mark::Passed, t!("Bien reçu", "Received", "Goed ontvangen").into()),
        Status::Unconfirmed => (Mark::Doubt, t!("Pas de confirmation", "No confirmation", "Geen bevestiging").into()),
        Status::Failed => (Mark::Failed, t!("Non envoyé", "Not sent", "Niet verstuurd").into()),
        // Message privé : le destinataire doit confirmer.
        Status::Sent | Status::Received if !m.tags.is_empty() && !relays.is_empty() => {
            (Mark::Waiting, t!("Relayé, en attente de confirmation…", "Relayed, waiting for confirmation…", "Doorgegeven, wacht op bevestiging…").into())
        }
        Status::Sent | Status::Received if !m.tags.is_empty() => (Mark::Waiting, t!("En attente de confirmation…", "Waiting for confirmation…", "Wacht op bevestiging…").into()),
        // Canal : personne ne confirme, mais un relais qui le répète prouve qu'il est passé.
        _ if !relays.is_empty() => (Mark::Passed, tf!("Passé, repris par {}", "Passed, repeated by {}", "Aangekomen, herhaald door {}", count_relays(relays.len()))),
        _ if now - m.seen < 30 => (Mark::Waiting, t!("Envoyé, en attente d'un relais…", "Sent, waiting for a repeater…", "Verstuurd, wacht op een repeater…").into()),
        _ => (Mark::Quiet, t!("Envoyé, aucun relais entendu", "Sent, no repeater heard", "Verstuurd, geen repeater gehoord").into()),
    };
    (mark, text)
}

fn bubble(ui: &mut Ui, p: &Palette, m: &Message, before: Option<&Message>, look: Look2) -> Option<Act> {
    let online = look.online;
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
    let mut person = false;
    if let Some(author) = m.author.as_ref().filter(|_| !follows) {
        ui.horizontal(|ui| {
            ui.add_space(pad + 2.0);
            let name = ui.add(egui::Label::new(RichText::new(author).font(medium(12.5)).color(p.accent)).selectable(false).sense(Sense::click()));
            if name.hovered() {
                ui.painter().hline(name.rect.x_range(), name.rect.bottom(), Stroke::new(1.0, p.accent));
            }
            let rect = name.rect;
            person = finish(ui, p, name, rect, author, true).on_hover_text(t!("Voir sa fiche", "View their page", "Pagina bekijken")).clicked();
        });
        ui.add_space(3.0);
    }
    let text = ui.painter().layout(m.text.clone(), regular(14.5), p.ink, widest);
    // La traduction prend place dans la bulle, sous le texte d'origine.
    let translated = look.translation.map(|t| {
        let label = ui.painter().layout_no_wrap(t!("Traduction automatique", "Automatic translation", "Automatische vertaling").to_owned(), medium(11.5), p.accent);
        (label, ui.painter().layout(t.to_owned(), regular(14.5), p.ink, widest))
    });
    let extra = translated.as_ref().map_or(vec2(0.0, 0.0), |(label, t)| vec2((label.size().x.max(t.size().x) - text.size().x).max(0.0), label.size().y + t.size().y + 14.0));
    let size = text.size() + vec2(26.0, 18.0) + extra;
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
    if look.flash {
        ui.painter().rect_stroke(rect.expand(3.0), 16.0, Stroke::new(2.0, p.accent), egui::StrokeKind::Outside);
    }
    if look.jump {
        ui.scroll_to_rect(rect, Some(Align::Center));
    }
    let below = rect.top() + 9.0 + text.size().y;
    ui.painter().galley(rect.min + vec2(13.0, 9.0), text, p.ink);
    if let Some((label, t)) = translated {
        ui.painter().hline(rect.left() + 13.0..=rect.right() - 13.0, below + 6.0, Stroke::new(1.0, p.line));
        let label_height = label.size().y;
        ui.painter().galley(pos2(rect.left() + 13.0, below + 11.0), label, p.accent);
        ui.painter().galley(pos2(rect.left() + 13.0, below + 13.0 + label_height), t, p.ink);
    }
    let touch = finish(ui, p, touch, rect, &tf!("Détail du message : {}", "Message details: {}", "Details van het bericht: {}", m.text), true).on_hover_text(t!(
        "Voir par où il est passé",
        "See which way it came",
        "Bekijk langs waar het kwam"
    ));
    touch.context_menu(|ui| {
        if ui.button(t!("Copier le message", "Copy message", "Bericht kopiëren")).clicked() {
            ui.ctx().copy_text(m.text.clone());
            ui.close();
        }
    });

    let state = match (&passing, m.hops) {
        (Some((_, text)), _) => text.clone(),
        (None, Some(0)) => t!("reçu en direct", "received directly", "rechtstreeks ontvangen").to_owned(),
        (None, Some(n)) => format!("via {}", count_relays(n as usize)),
        (None, None) => String::new(),
    };
    let clock = local(at).format("%H:%M").to_string();
    let mut meta = if state.is_empty() { clock } else { format!("{clock} · {state}") };
    let waiting = look.wait.filter(|_| trouble);
    if let Some(seconds) = waiting {
        meta.push_str(" · ");
        meta.push_str(&if online {
            tf!("nouvel essai dans {seconds} s", "trying again in {seconds} s", "nieuwe poging over {seconds} s")
        } else {
            t!("nouvel essai dès le retour du module", "trying again once the module is back", "nieuwe poging zodra de module terug is").to_owned()
        });
    }
    let mut act = if person { Some(Act::Person) } else { touch.clicked().then_some(Act::Detail) };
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
        match waiting {
            Some(_) => {
                let hint = t!("Ne plus renvoyer ce message seul", "Stop resending this message by itself", "Dit bericht niet meer vanzelf opnieuw versturen");
                if button(ui, p, t!("Annuler", "Cancel", "Annuleren"), Look::Link, true).on_hover_text(hint).clicked() {
                    act = Some(Act::Cancel);
                }
            }
            _ if trouble && online && button(ui, p, t!("Renvoyer", "Send again", "Opnieuw versturen"), Look::Link, true).clicked() => act = Some(Act::Resend),
            _ => {}
        }
        if !mine {
            ui.label(RichText::new(meta).size(11.5).color(p.muted));
            ui.spacing_mut().item_spacing.x = 8.0;
            match look.offer {
                translate::Offer::Translate => {
                    let hint = t!("Traduire avec un service en ligne", "Translate with an online service", "Vertalen met een onlinedienst");
                    if small_link(ui, p, t!("Traduire", "Translate", "Vertalen")).on_hover_text(hint).clicked() {
                        act = Some(Act::Translate);
                    }
                }
                translate::Offer::Busy => {
                    ui.label(RichText::new(t!("Traduction…", "Translating…", "Bezig met vertalen…")).size(11.5).color(p.muted));
                }
                translate::Offer::None if look.translation.is_some() => {
                    if small_link(ui, p, t!("Voir l'original seul", "Show the original only", "Alleen het origineel tonen")).clicked() {
                        act = Some(Act::Original);
                    }
                }
                translate::Offer::None => {}
            }
        }
    });
    act
}

/// Petit lien dans la ligne sous une bulle, à la taille de l'heure.
fn small_link(ui: &mut Ui, p: &Palette, label: &str) -> egui::Response {
    let response = ui.add(egui::Label::new(RichText::new(label).size(11.5).font(medium(11.5)).color(p.accent)).selectable(false).sense(Sense::click()));
    if response.hovered() {
        ui.painter().hline(response.rect.x_range(), response.rect.bottom(), Stroke::new(1.0, p.accent));
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let rect = response.rect;
    finish(ui, p, response, rect, label, true)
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
        NodeKind::Repeater => t!("Relais", "Repeater", "Repeater"),
        NodeKind::Room => t!("Salon", "Room", "Chatroom"),
        NodeKind::Sensor => t!("Capteur", "Sensor", "Sensor"),
        NodeKind::Unknown => t!("Autre", "Other", "Andere"),
    }
}

fn kind_long(kind: NodeKind) -> &'static str {
    match kind {
        NodeKind::Chat => t!("Contact, joignable par message", "Contact, reachable by message", "Contact, bereikbaar met een bericht"),
        NodeKind::Repeater => t!("Relais, il répète les messages du réseau", "Repeater, it repeats the network's messages", "Repeater, herhaalt de berichten van het netwerk"),
        NodeKind::Room => t!("Salon de discussion", "Chat room", "Chatroom"),
        NodeKind::Sensor => t!("Capteur", "Sensor", "Sensor"),
        NodeKind::Unknown => t!("Type inconnu", "Unknown type", "Onbekend type"),
    }
}

fn count_relays(n: usize) -> String {
    match n {
        1 => t!("1 relais", "1 repeater", "1 repeater").to_owned(),
        _ => tf!("{n} relais", "{n} repeaters", "{n} repeaters"),
    }
}

fn hops_text(hops: Option<u8>) -> String {
    match hops {
        Some(0) => "direct".into(),
        Some(n) => format!("via {}", count_relays(n as usize)),
        None => t!("chemin inconnu", "unknown path", "onbekend pad").into(),
    }
}

fn path_text(hops: Option<u8>) -> String {
    match hops {
        Some(0) => t!("Direct, sans relais", "Direct, no repeater", "Rechtstreeks, geen repeater").to_owned(),
        Some(n) => tf!("Passe par {}", "Goes through {}", "Gaat via {}", count_relays(n as usize)),
        None => t!("Pas encore connu. Le premier message cherchera la route.", "Not known yet. The first message will look for the route.", "Nog niet bekend. Het eerste bericht zoekt de route.")
            .to_owned(),
    }
}

fn ago_text(t: i64) -> String {
    tf!("Il y a {}", "{} ago", "{} geleden", ago_long(t))
}

fn last_advert(c: &Contact) -> String {
    match heard_at(c) {
        Some(t) => ago_text(t),
        None if c.advert_at == 0 => t!("Pas encore reçue", "Not received yet", "Nog niet ontvangen").to_owned(),
        None => t!("Date inconnue", "Date unknown", "Datum onbekend").to_owned(),
    }
}

fn distance_text(km: f64) -> String {
    if km < 1.0 {
        format!("{} m", (km * 100.0).round() * 10.0)
    } else {
        format!("{} km", decimal(km, 1))
    }
}

/// Date d'écoute à l'horloge de notre module, ou `None` si elle est manifestement fausse.
fn heard_at(c: &Contact) -> Option<i64> {
    if c.advert_at == 0 {
        return None;
    }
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
    const FRENCH: [&str; 12] = ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"];
    const ENGLISH: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    const DUTCH: [&str; 12] = ["januari", "februari", "maart", "april", "mei", "juni", "juli", "augustus", "september", "oktober", "november", "december"];
    let day = local(t).date_naive();
    match (Local::now().date_naive() - day).num_days() {
        0 => t!("Aujourd'hui", "Today", "Vandaag").into(),
        1 => t!("Hier", "Yesterday", "Gisteren").into(),
        _ => {
            let months = match crate::lang::get() {
                Lang::French => FRENCH,
                Lang::English => ENGLISH,
                Lang::Dutch => DUTCH,
            };
            format!("{} {}", day.day(), months[day.month0() as usize])
        }
    }
}

fn short_time(t: i64) -> String {
    let when = local(t);
    match (Local::now().date_naive() - when.date_naive()).num_days() {
        0 => when.format("%H:%M").to_string(),
        1 => t!("Hier", "Yesterday", "Gisteren").into(),
        _ => when.format(t!("%d/%m", "%-d %b", "%d/%m")).to_string(),
    }
}

fn age_group(heard: Option<i64>) -> &'static str {
    match heard.map(|t| now() as i64 - t) {
        Some(s) if s < 900 => t!("En ce moment", "Right now", "Op dit moment"),
        Some(s) if s < 86_400 => t!("Dernières 24 heures", "Last 24 hours", "Laatste 24 uur"),
        Some(s) if s < 7 * 86_400 => t!("Cette semaine", "This week", "Deze week"),
        Some(_) => t!("Plus ancien", "Older", "Ouder"),
        None => t!("Date inconnue", "Date unknown", "Datum onbekend"),
    }
}

fn ago_short(t: i64) -> String {
    let s = (now() as i64 - t).max(0);
    match s {
        0..=59 => t!("maintenant", "now", "nu").into(),
        60..=3_599 => format!("{} min", s / 60),
        3_600..=86_399 => format!("{} h", s / 3_600),
        _ => tf!("{} j", "{} d", "{} d", s / 86_400),
    }
}

fn ago_long(t: i64) -> String {
    duration((now() as i64 - t).max(0))
}

fn duration(s: i64) -> String {
    let (n, one, many) = match s {
        0..=59 => return t!("moins d'une minute", "less than a minute", "minder dan een minuut").into(),
        60..=3_599 => (s / 60, t!("minute", "minute", "minuut"), t!("minutes", "minutes", "minuten")),
        3_600..=86_399 => (s / 3_600, t!("heure", "hour", "uur"), t!("heures", "hours", "uur")),
        _ => (s / 86_400, t!("jour", "day", "dag"), t!("jours", "days", "dagen")),
    };
    format!("{n} {}", if n > 1 { many } else { one })
}

fn decimal(value: f64, places: usize) -> String {
    let text = format!("{value:.places$}");
    let text = if places > 0 { text.trim_end_matches('0').trim_end_matches('.') } else { &text };
    text.replace('.', t!(",", ".", ","))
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
                acts.extend(bubble(ui, &palette(false), &m, None, Look2 { online: true, ..Default::default() }));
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

    /// Une conversation ouverte dans une fenêtre que personne ne regarde compte quand même, et le titre le dit.
    #[test]
    fn the_window_title_counts_unread_messages() {
        let ctx = egui::Context::default();
        let mut app = App::new(&ctx, Options { demo: true, ..Default::default() });
        let mut title = String::new();
        let mut show = |app: &mut App, focused: bool| {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(980.0, 680.0))), focused, ..Default::default() };
            let mut output = ctx.run_ui(input, |ui| {
                app.tick(&ui.ctx().clone());
                app.draw(ui);
            });
            output.textures_delta.clear();
            for command in output.viewport_output.values().flat_map(|v| &v.commands) {
                if let egui::ViewportCommand::Title(text) = command {
                    title = text.clone();
                }
            }
            title.clone()
        };
        let limit = Instant::now() + Duration::from_secs(20);
        while app.phase != Phase::Ready {
            assert!(Instant::now() < limit, "le module simulé n'a pas répondu");
            show(&mut app, true);
            std::thread::sleep(Duration::from_millis(10));
        }
        app.demo_history.unread.clear();
        app.open_chat(channel_conv("Public"));
        assert_eq!(show(&mut app, true), "Tchiniss Companion");
        let message = |app: &mut App, text: &str| app.receive(channel_conv("Public"), Some("Jo".into()), text.into(), now(), Some(0), None);
        message(&mut app, "un");
        assert_eq!(show(&mut app, true), "Tchiniss Companion");
        show(&mut app, false);
        message(&mut app, "deux");
        message(&mut app, "trois");
        assert_eq!(show(&mut app, false), "(2) Tchiniss Companion");
        assert_eq!(show(&mut app, true), "Tchiniss Companion");
    }

    /// Une version prête s'installe à la fermeture ; le bouton du bandeau ferme et rouvre l'application.
    #[test]
    fn a_ready_version_is_announced_and_restarts_on_click() {
        use crate::update::State;
        let ctx = egui::Context::default();
        let mut app = App::new(&ctx, Options { demo: true, ..Default::default() });
        frame(&mut app, &ctx, vec![]);
        app.news.hear(State::Fetching("9.0.0".into()));
        frame(&mut app, &ctx, vec![]);
        let empty = Rect::from_min_size(pos2(0.0, 0.0), vec2(980.0, 680.0));
        let band = |app: &mut App| {
            let mut left = empty;
            let input = egui::RawInput { screen_rect: Some(empty), ..Default::default() };
            ctx.run_ui(input, |ui| left = app.update_band(ui, empty)).textures_delta.clear();
            left.top()
        };
        assert_eq!(band(&mut app), 0.0, "un téléchargement se fait sans rien dire");
        app.news.hear(State::Ready("9.0.0".into()));
        assert!(band(&mut app) > 0.0 && !app.news.restart);
        click(&mut app, &ctx, pos2(900.0, 23.0));
        assert!(app.news.restart);

        // « Plus tard » le fait taire pour cette version, pas pour la suivante ni si la personne redemande.
        app.news.later = Some("9.0.0".into());
        assert_eq!(band(&mut app), 0.0);
        app.news.hear(State::Ready("9.0.1".into()));
        assert!(band(&mut app) > 0.0);
        // Une démonstration ne remplace jamais l'application.
        assert!(app.installer.is_err());
    }

    /// Quand elle ne peut pas s'installer seule, le bandeau ouvre le fichier de ce système dans le navigateur.
    #[test]
    fn a_version_that_cannot_install_itself_is_downloaded_on_click() {
        use crate::update::{State, Update};
        let ctx = egui::Context::default();
        let mut app = App::new(&ctx, Options { demo: true, ..Default::default() });
        let update = Update { version: "9.0.0".into(), file: "https://github.com/fichier.zip".into(), digest: None };
        let manual = State::Manual(update.clone(), crate::install::Why::Homemade);
        app.news.hear(manual.clone());
        frame(&mut app, &ctx, vec![]);
        frame(&mut app, &ctx, vec![]);
        let button = |pressed| egui::Event::PointerButton { pos: pos2(910.0, 23.0), button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        let mut opened = vec![];
        for events in [vec![egui::Event::PointerMoved(pos2(910.0, 23.0))], vec![button(true)], vec![button(false)]] {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(980.0, 680.0))), events, ..Default::default() };
            let mut output = ctx.run_ui(input, |ui| app.draw(ui));
            output.textures_delta.clear();
            opened.extend(output.platform_output.commands.into_iter().filter_map(|c| if let egui::OutputCommand::OpenUrl(open) = c { Some(open.url) } else { None }));
        }
        assert_eq!(opened.concat(), update.file);
        // La vérification suivante redit la même chose : le bandeau garde son explication.
        app.news.hear(manual.clone());
        assert!(app.news.asked);
        // « Fermer » est à la même place ; la même version ne revient pas.
        click(&mut app, &ctx, pos2(930.0, 23.0));
        app.news.hear(manual);
        assert_eq!(app.news.later.as_deref(), Some("9.0.0"));
    }

    /// Les contacts de la sauvegarde absents du module n'y sont remis qu'à la demande, l'un après l'autre.
    #[test]
    fn missing_contacts_go_back_to_the_module_on_request() {
        let ctx = egui::Context::default();
        let mut app = App::new(&ctx, Options { demo: true, ..Default::default() });
        let limit = Instant::now() + Duration::from_secs(20);
        let wait = |app: &mut App| {
            assert!(Instant::now() < limit, "trop long");
            frame(app, &ctx, vec![]);
            std::thread::sleep(Duration::from_millis(10));
        };
        while app.phase != Phase::Ready {
            wait(&mut app);
        }
        assert_eq!(app.demo_history.contacts.len(), 9);
        let saved = |name: &str| crate::store::Saved { name: name.into(), kind: 1, favourite: true, position: None, here: true };
        let (one, two, known) = ([0xC1; 32], [0xC2; 32], crate::sim::key_of("Pierre"));
        let mut data = Store::default();
        data.history(&[7; 32]).contacts = [(hex(&one), saved("Jean")), (hex(&two), saved("Marie")), (hex(&known), saved("Pierre"))].into();
        // Un canal nouveau, et un que le module a déjà sous un autre nom.
        data.history(&[7; 32]).channels = [(hex(&[0x5a; 16]), "Famille".to_owned()), (hex(&[0x11; 16]), "Ancien public".to_owned())].into();
        let step = app.restore(crate::backup::Backup { at: 1, data });
        let backup::Step::End { missing, .. } = &step else { panic!("pas de bilan") };
        assert_eq!(missing.len(), 3);
        app.backup = Some(step);
        for _ in 0..30 {
            wait(&mut app);
        }
        assert!(app.live.as_ref().unwrap().node(&one).is_none(), "ajouté sans demander");
        for y in (300..500).step_by(12) {
            click(&mut app, &ctx, pos2(330.0, y as f32));
            if !matches!(app.backup, Some(backup::Step::End { .. })) {
                break;
            }
        }
        assert!(matches!(app.backup, Some(backup::Step::Refill(_))));
        while matches!(app.backup, Some(backup::Step::Refill(_))) {
            wait(&mut app);
        }
        let live = app.live.as_ref().unwrap();
        assert!([one, two].iter().all(|key| live.node(key).is_some_and(|n| n.saved && n.contact.favourite)));
        assert_eq!(live.channels.iter().filter(|c| c.1 == "Famille" || c.1 == "Ancien public").count(), 1);
        assert_eq!(live.secrets.get("Famille"), Some(&[0x5a; 16]));
        assert_eq!(app.demo_history.contacts.len(), 11);
    }

    /// Clic droit sur une conversation : le menu la met en favori, et elle passe en tête de liste.
    #[test]
    fn a_right_click_pins_a_conversation() {
        let ctx = egui::Context::default();
        let mut app = App::new(&ctx, Options { demo: true, ..Default::default() });
        let limit = Instant::now() + Duration::from_secs(20);
        while app.phase != Phase::Ready {
            assert!(Instant::now() < limit, "le module simulé n'a pas répondu");
            frame(&mut app, &ctx, vec![]);
            std::thread::sleep(Duration::from_millis(10));
        }
        frame(&mut app, &ctx, vec![]);
        let at = pos2(150.0, 475.0);
        let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Secondary, pressed, modifiers: Modifiers::NONE };
        for events in [vec![egui::Event::PointerMoved(at)], vec![button(true)], vec![button(false)], vec![]] {
            frame(&mut app, &ctx, events);
        }
        assert!(app.demo_history.pinned.is_empty(), "épinglée sans rien choisir");
        click(&mut app, &ctx, at + vec2(40.0, 16.0));
        assert_eq!(app.demo_history.pinned.len(), 1, "le menu n'a rien fait");
        let pinned = app.demo_history.pinned.first().cloned().unwrap();
        // Elle passe devant les autres, même plus récentes.
        let other = if pinned == channel_conv("Public") { direct_conv(&crate::sim::key_of("Pierre")) } else { channel_conv("Public") };
        app.receive(other, Some("Jo".into()), "plus récent".into(), now(), Some(0), None);
        let order = app.conv_order(app.live.as_ref().unwrap(), &app.demo_history);
        assert_eq!(order.first(), Some(&pinned));
    }

    /// La petite icône de la carte du module ouvre son QR code, sans changer de page.
    #[test]
    fn the_module_card_icon_shows_my_qr_code() {
        let ctx = egui::Context::default();
        let mut app = App::new(&ctx, Options { demo: true, ..Default::default() });
        let limit = Instant::now() + Duration::from_secs(20);
        while app.live.as_ref().is_none_or(|l| l.me.is_none()) {
            assert!(Instant::now() < limit, "le module simulé n'a pas répondu");
            frame(&mut app, &ctx, vec![]);
            std::thread::sleep(Duration::from_millis(10));
        }
        frame(&mut app, &ctx, vec![]);
        let before = app.pane.clone();
        click(&mut app, &ctx, pos2(side() - 60.0, 32.0));
        let me = app.live.as_ref().and_then(|l| l.me.as_ref()).map(|m| m.key);
        assert!(matches!(&app.sharing, Some(channels::Shared::Contact { key, mine: true, .. }) if Some(*key) == me), "le QR code ne s'ouvre pas");
        assert!(app.pane == before, "la page a changé");
    }

    #[test]
    fn the_side_column_stays_within_its_limits() {
        assert_eq!(side_limits(720.0), (260.0, 300.0));
        assert_eq!(side_limits(1600.0), (260.0, 480.0));
        assert_eq!(side_limits(500.0), (260.0, 260.0));
        let ctx = egui::Context::default();
        let mut app = App::new(&ctx, Options { demo: true, ..Default::default() });
        app.store.side = Some(900.0);
        let limit = Instant::now() + Duration::from_secs(20);
        while app.live.as_ref().is_none_or(|l| l.me.is_none()) {
            assert!(Instant::now() < limit, "trop long");
            frame(&mut app, &ctx, vec![]);
        }
        frame(&mut app, &ctx, vec![]);
        assert_eq!(side(), 480.0, "une largeur enregistrée trop grande n'est pas ramenée");
        // Tirer le bord vers la gauche, au-delà de la limite.
        let edge = pos2(480.0, 400.0);
        let press = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        for events in [
            vec![egui::Event::PointerMoved(edge)],
            vec![press(edge, true)],
            vec![egui::Event::PointerMoved(pos2(400.0, 400.0))],
            vec![egui::Event::PointerMoved(pos2(100.0, 400.0))],
            vec![press(pos2(100.0, 400.0), false)],
        ] {
            frame(&mut app, &ctx, events);
        }
        assert_eq!(side(), 260.0);
        assert_eq!(app.store.side, Some(260.0));
    }

    /// La sauvegarde relue n'est ajoutée qu'après accord, et la fenêtre se referme ensuite.
    #[test]
    fn a_backup_is_only_restored_once_confirmed() {
        let ctx = egui::Context::default();
        let mut app = App::new(&ctx, Options { demo: true, ..Default::default() });
        let file = std::env::temp_dir().join(format!("companion-restore-{}.json", std::process::id()));
        let mut saved = Store::default();
        saved.history(&[7; 32]).receive(channel_conv("Public"), None, "Salut".into(), 1, 2, None, None);
        crate::backup::write(&file, &saved, 3).unwrap();
        let (answer, waiting) = mpsc::channel();
        app.backup = Some(backup::Step::Waiting(backup::Goal::Restore, waiting));
        for _ in 0..3 {
            frame(&mut app, &ctx, vec![]);
        }
        assert!(matches!(app.backup, Some(backup::Step::Waiting(..))));
        answer.send(Some(file.clone())).unwrap();
        for _ in 0..3 {
            frame(&mut app, &ctx, vec![]);
        }
        std::fs::remove_file(file).unwrap();
        assert!(matches!(app.backup, Some(backup::Step::Confirm(_))) && app.store.count() == 0);
        for y in (300..500).step_by(12) {
            click(&mut app, &ctx, pos2(330.0, y as f32));
            if !matches!(app.backup, Some(backup::Step::Confirm(_))) {
                break;
            }
        }
        assert!(matches!(app.backup, Some(backup::Step::End { .. })) && app.store.count() == 1);
    }

    /// Le lien collé ne part au module qu'après confirmation, puis sa fiche s'ouvre.
    #[test]
    fn a_pasted_contact_is_only_saved_once_confirmed() {
        let ctx = egui::Context::default();
        let mut app = App::new(&ctx, Options { demo: true, ..Default::default() });
        let limit = Instant::now() + Duration::from_secs(20);
        while app.phase != Phase::Ready {
            assert!(Instant::now() < limit, "le module simulé n'a pas répondu");
            frame(&mut app, &ctx, vec![]);
            std::thread::sleep(Duration::from_millis(10));
        }
        let key = [0xC7; 32];
        app.start_adding(String::new());
        frame(&mut app, &ctx, vec![]);
        frame(&mut app, &ctx, vec![]);
        frame(&mut app, &ctx, vec![egui::Event::Paste(format!("name=Jo&public_key={}", hex(&key)))]);
        frame(&mut app, &ctx, vec![]);
        assert!(app.adding.is_some() && app.added.is_none() && app.live.as_ref().unwrap().node(&key).is_none());
        // Le bouton « Ajouter aux contacts » : on balaie le bas de la fenêtre, là où il se trouve.
        for y in (300..560).step_by(14) {
            click(&mut app, &ctx, pos2(330.0, y as f32));
            if app.added.is_some() || app.adding.is_none() {
                break;
            }
        }
        assert_eq!(app.added, Some(key), "la confirmation n'a rien envoyé");
        while app.pane != Pane::Node(key) {
            assert!(Instant::now() < limit, "la fiche ne s'est pas ouverte");
            frame(&mut app, &ctx, vec![]);
            std::thread::sleep(Duration::from_millis(10));
        }
        let node = app.live.as_ref().unwrap().node(&key).unwrap();
        assert!(node.saved && node.contact.name == "Jo" && heard_at(&node.contact).is_none());
    }

    #[test]
    fn numbers_and_durations_read_in_english_too() {
        crate::lang::set(Lang::English);
        assert_eq!((decimal(869.618, 3), duration(3_600), duration(180_000)), ("869.618".into(), "1 hour".into(), "2 days".into()));
        assert_eq!((hops_text(Some(1)), hops_text(Some(3))), ("via 1 repeater".into(), "via 3 repeaters".into()));
    }

    #[test]
    fn numbers_and_durations_read_in_dutch_too() {
        crate::lang::set(Lang::Dutch);
        assert_eq!((decimal(869.618, 3), duration(60), duration(7_200), duration(180_000)), ("869,618".into(), "1 minuut".into(), "2 uur".into(), "2 dagen".into()));
        assert_eq!((hops_text(Some(1)), ago_text(now() as i64 - 90_000)), ("via 1 repeater".into(), "1 dag geleden".into()));
    }

    /// Du nom dans un canal jusqu'au contact enregistré, en passant par l'annonce entendue.
    #[test]
    fn a_name_in_a_channel_leads_to_a_contact_once_its_advert_was_heard() {
        let ctx = egui::Context::default();
        let mut app = App::new(&ctx, Options { demo: true, ..Default::default() });
        let limit = Instant::now() + Duration::from_secs(20);
        while app.phase != Phase::Ready {
            assert!(Instant::now() < limit, "le module simulé n'a pas répondu");
            frame(&mut app, &ctx, vec![]);
            std::thread::sleep(Duration::from_millis(10));
        }
        let luc = crate::sim::key_of("Luc");
        assert!(app.live.as_ref().unwrap().node(&luc).is_some_and(|n| !n.saved && n.contact.name == "Luc"));
        app.open_chat(channel_conv("Public"));
        frame(&mut app, &ctx, vec![]);
        // On descend le long des noms jusqu'à en toucher un.
        for y in (80..420).step_by(4) {
            click(&mut app, &ctx, pos2(side() + 38.0, y as f32));
            if !app.sheet.is_empty() {
                break;
            }
            app.detail = None;
        }
        assert!(matches!(app.sheet[..], [sheet::Who::Name(_)]), "aucun nom n'est cliquable");
        app.sheet = vec![sheet::Who::Name("Luc".into())];
        frame(&mut app, &ctx, vec![]);
        for y in (300..640).step_by(12) {
            click(&mut app, &ctx, pos2(320.0, y as f32));
            if app.adding.is_some() || app.sheet.is_empty() {
                break;
            }
        }
        assert!(app.adding.is_some() && app.sheet.is_empty(), "la fiche n'a pas proposé d'ajouter ce contact");
        // La fiche complète le propose aussi.
        (app.adding, app.pane) = (None, Pane::Node(luc));
        frame(&mut app, &ctx, vec![]);
        frame(&mut app, &ctx, vec![]);
        for y in (90..180).step_by(10) {
            click(&mut app, &ctx, pos2(400.0, y as f32));
            if app.adding.is_some() {
                break;
            }
        }
        assert!(app.adding.is_some(), "la fiche complète n'a pas proposé d'ajouter ce contact");
        assert!(app.live.as_ref().unwrap().node(&luc).is_some_and(|n| !n.saved), "rien ne part avant la confirmation");
    }

    /// Une étape du parcours ouvre sa fiche, et Échap ramène au message.
    #[test]
    fn a_hop_opens_its_sheet_and_escape_goes_back_to_the_message() {
        let ctx = egui::Context::default();
        let mut app = App::new(&ctx, Options { demo: true, view: Some("detail".into()), ..Default::default() });
        let limit = Instant::now() + Duration::from_secs(20);
        while app.detail.is_none() {
            assert!(Instant::now() < limit, "le module simulé n'a pas répondu");
            frame(&mut app, &ctx, vec![]);
            std::thread::sleep(Duration::from_millis(10));
        }
        frame(&mut app, &ctx, vec![]);
        let mut seen = vec![];
        for y in (150..420).step_by(6) {
            click(&mut app, &ctx, pos2(330.0, y as f32));
            if let Some(who) = app.sheet.last().cloned() {
                if !seen.contains(&who) {
                    seen.push(who);
                }
                frame(&mut app, &ctx, vec![]);
                frame(&mut app, &ctx, vec![egui::Event::Key { key: Keyboard::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
                frame(&mut app, &ctx, vec![]);
            }
            assert!(app.sheet.is_empty() && app.detail.is_some(), "à {y} : Échap n'est pas revenu au message, fiches {:?}, message {:?}", app.sheet, app.detail);
        }
        assert!(seen.iter().any(|w| matches!(w, sheet::Who::Name(_))) && seen.iter().any(|w| matches!(w, sheet::Who::Hop(_))), "{seen:?}");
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
            let pos = pos2(side() + 60.0, y as f32);
            let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
            for events in [vec![egui::Event::PointerMoved(pos)], vec![button(true)], vec![button(false)]] {
                frame(&mut app, &ctx, events);
            }
            // Au passage, un clic sur un nom ouvre une fiche : on la referme.
            app.sheet.clear();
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
