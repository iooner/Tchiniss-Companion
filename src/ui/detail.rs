//! Le parcours d'un message, et les relais que notre module capte lui-même.

use super::sheet::Who;
use super::*;
use crate::store::{Heard, Route, Via};

/// Au-delà, une station captée n'est plus présentée comme directe.
const RECENT: i64 = 86_400;

pub struct DirectRelay {
    pub name: String,
    pub key: Option<Key>,
    pub kind: NodeKind,
    pub signal: Heard,
}

fn name_of(n: &Node) -> String {
    if n.contact.name.is_empty() {
        t!("Sans nom", "No name", "Geen naam").into()
    } else {
        n.contact.name.clone()
    }
}

/// Les voisins dont la clé commence ainsi, en préférant ceux dont le rôle est de répéter.
pub fn candidates<'a>(nodes: &'a [Node], hash: &str) -> Vec<&'a Node> {
    let all: Vec<&Node> = nodes.iter().filter(|n| hex(&n.contact.key).starts_with(hash)).collect();
    let relays: Vec<&Node> = all.iter().copied().filter(|n| matches!(n.contact.kind, NodeKind::Repeater | NodeKind::Room)).collect();
    if relays.is_empty() {
        all
    } else {
        relays
    }
}

fn describe(found: &[&Node], hash: &str) -> String {
    let names: Vec<String> = found.iter().map(|n| name_of(n)).collect();
    match names.split_last() {
        None => tf!("Relais inconnu ({hash})", "Unknown repeater ({hash})", "Onbekende repeater ({hash})"),
        Some((only, [])) => only.clone(),
        Some((last, others)) => tf!("{} ou {last}", "{} or {last}", "{} of {last}", others.join(", ")),
    }
}

/// Relais et contacts dont nous avons réellement mesuré le signal, les plus récents et les plus forts d'abord.
pub fn direct_relays(nodes: &[Node], heard: &HashMap<String, Heard>, now: i64) -> Vec<DirectRelay> {
    let mut list: Vec<DirectRelay> = vec![];
    let sure = |n: &Node| n.contact.hops == Some(0) || heard.contains_key(&hex(&n.contact.key));
    for (short, &signal) in heard {
        let mut hash = short;
        let mut found = candidates(nodes, hash);
        // Un même relais se présente avec 1, 2 ou 3 octets de sa clé selon les messages : le plus long, s'il est seul possible, le nomme mieux.
        if found.len() != 1 {
            let longer: Vec<&String> = heard.keys().filter(|k| k.len() > short.len() && k.starts_with(short.as_str()) && (k.len() <= 6 || !candidates(nodes, k).is_empty())).collect();
            if let Some(longest) = longer.iter().max_by_key(|k| k.len()).filter(|longest| longer.iter().all(|k| longest.starts_with(k.as_str()))) {
                hash = longest;
                found = candidates(nodes, hash);
            }
        }
        // Une clé longue vient de la station elle-même ; absente des voisins, on ne saurait la nommer.
        if now - signal.at >= RECENT || (hash.len() > 6 && found.is_empty()) {
            continue;
        }
        if found.len() > 1 && found.iter().filter(|n| sure(n)).count() == 1 {
            found.retain(|n| sure(n));
        }
        let (key, kind) = if let [only] = found[..] { (Some(only.contact.key), only.contact.kind) } else { (None, NodeKind::Repeater) };
        let name = describe(&found, hash);
        match list.iter_mut().find(|r| if key.is_some() { r.key == key } else { r.key.is_none() && r.name == name }) {
            Some(r) if r.signal.at < signal.at => r.signal = signal,
            Some(_) => {}
            None => list.push(DirectRelay { name, key, kind, signal }),
        }
    }
    list.sort_by(|a, b| {
        let rank = |r: &DirectRelay| (now - r.signal.at > 3_600, std::cmp::Reverse(r.signal.rssi));
        rank(a).cmp(&rank(b)).then_with(|| a.name.cmp(&b.name))
    });
    list
}

/// Un mot que tout le monde comprend, d'après la force du signal radio.
pub fn quality(rssi: i16, snr: f32) -> &'static str {
    [t!("Faible", "Weak", "Zwak"), t!("Moyen", "Fair", "Matig"), t!("Bon", "Good", "Goed"), t!("Excellent", "Excellent", "Uitstekend")][theme::radio_level(rssi, snr) - 1]
}

pub fn signal_text(rssi: i16, snr: f32) -> String {
    tf!("{} ({rssi} dBm, rapport signal/bruit {} dB)", "{} ({rssi} dBm, signal-to-noise ratio {} dB)", "{} ({rssi} dBm, signaal-ruisverhouding {} dB)", quality(rssi, snr), decimal(snr as f64, 1))
}

/// Un parcours par lequel une station nous est parvenue.
#[derive(Debug, PartialEq)]
pub struct Passage {
    at: i64,
    relays: Vec<String>,
    advert: bool,
}

/// Les parcours différents, du plus récent au plus ancien.
pub fn passages(h: &History, c: &Contact) -> Vec<Passage> {
    const SHOWN: usize = 5;
    let private = direct_conv(&c.key);
    // Dans un canal, une personne ne se reconnaît qu'à son nom. Un relais n'y écrit pas.
    let theirs = |m: &&Message| !m.mine() && (m.conv == private || (c.kind == NodeKind::Chat && !c.name.is_empty() && m.conv.starts_with('#') && m.author.as_deref() == Some(c.name.as_str())));
    let written = h.messages.iter().filter(theirs).flat_map(|m| m.routes.iter().filter(|r| r.flood).map(|r| Passage { at: m.seen.min(shown_at(m)), relays: r.relays.clone(), advert: false }));
    let advert = h.stations.get(&hex(&c.key)).and_then(|s| Some(Passage { at: s.seen, relays: s.relays.clone()?, advert: true }));
    let mut all: Vec<Passage> = written.chain(advert).collect();
    all.sort_by_key(|p| std::cmp::Reverse(p.at));
    let mut kept: Vec<Passage> = vec![];
    for passage in all {
        if kept.len() < SHOWN && !kept.iter().any(|k| k.relays == passage.relays) {
            kept.push(passage);
        }
    }
    kept
}

fn moment(t: i64) -> String {
    tf!("{} à {}", "{} at {}", "{} om {}", day_name(t), local(t).format("%H:%M:%S"))
}

impl App {
    /// Sur la fiche complète : par quels relais cette station nous est arrivée dernièrement.
    pub(super) fn passages_section(&mut self, ui: &mut Ui, c: &Contact) {
        let p = self.p;
        let list = self.history_ref().map(|h| passages(h, c)).unwrap_or_default();
        let help = if list.is_empty() {
            t!(
                "Rien pour l'instant. Ils s'affichent dès que l'app entend passer une annonce ou un message.",
                "Nothing yet. They appear as soon as the app hears an advert or a message go by.",
                "Nog niets. Ze verschijnen zodra de app een aankondiging of een bericht hoort voorbijkomen."
            )
        } else if c.kind == NodeKind::Chat {
            t!(
                "D'après ses annonces, ses messages privés et les messages de canal signés de ce nom.",
                "Based on their adverts, private messages, and channel messages signed with this name.",
                "Op basis van aankondigingen, privéberichten en kanaalberichten die met deze naam ondertekend zijn."
            )
        } else {
            t!(
                "Le trajet de ses annonces jusqu'à vous. Cliquez sur un relais pour voir sa fiche.",
                "The way its adverts reached you. Click a repeater to see its page.",
                "De weg die de aankondigingen naar jou volgden. Klik op een repeater om zijn pagina te zien."
            )
        };
        self.section(ui, t!("Derniers relais empruntés", "Latest repeaters used", "Laatst gebruikte repeaters"), help);
        let mut see = None;
        if let Some(live) = &self.live {
            for passage in &list {
                if passage.relays.is_empty() {
                    ui.label(RichText::new(t!("En direct, sans relais", "Directly, no repeater", "Rechtstreeks, geen repeater")).font(medium(14.0)));
                } else {
                    see = hops(ui, &p, &live.nodes, &passage.relays).or(see);
                }
                ui.add_space(-4.0);
                let what = if passage.advert { t!("Annonce", "Advert", "Aankondiging") } else { "Message" };
                ui.label(RichText::new(format!("{what} · {}", ago_text(passage.at).to_lowercase())).size(12.5).color(p.muted));
                ui.add_space(6.0);
            }
        }
        if let Some(who) = see {
            self.see(who);
        }
    }

    pub(super) fn direct_relays(&self) -> Vec<DirectRelay> {
        match (&self.live, self.history_ref()) {
            (Some(live), Some(history)) => direct_relays(&live.nodes, &history.direct, now() as i64),
            _ => vec![],
        }
    }

    /// Encadré toujours visible en haut de la colonne : qui notre module capte lui-même.
    pub(super) fn direct_block(&mut self, ui: &mut Ui) {
        let p = self.p;
        let list = self.direct_relays();
        let width = side() - 24.0;
        let lines: Vec<_> = list
            .iter()
            .map(|r| {
                let when = match now() as i64 - r.signal.at {
                    s if s < 60 => t!("à l'instant", "just now", "zonet").into(),
                    _ => tf!("il y a {}", "{} ago", "{} geleden", ago_short(r.signal.at)),
                };
                let name = ui.painter().layout(r.name.clone(), medium(14.0), p.ink, width - 58.0);
                (name, ui.painter().layout_no_wrap(format!("{} · {when}", kind_name(r.kind)), regular(12.0), p.muted))
            })
            .collect();
        let heights: Vec<f32> = lines.iter().map(|(name, line)| name.size().y + line.size().y + 12.0).collect();
        let empty = ui.painter().layout(
            t!(
                "Personne pour l'instant. Un relais ou un contact apparaît ici dès que votre module le capte lui-même.",
                "Nobody yet. A repeater or a contact appears here as soon as your module hears it itself.",
                "Nog niemand. Een repeater of een contact verschijnt hier zodra je module die zelf hoort."
            )
            .into(),
            regular(12.5),
            p.muted,
            width - 28.0,
        );
        let body = if list.is_empty() { empty.size().y + 6.0 } else { heights.iter().sum() };
        let body = body.min((ui.clip_rect().height() * 0.33).clamp(130.0, 260.0));

        let (area, _) = ui.allocate_exact_size(vec2(side(), body + 42.0), Sense::hover());
        let card = area.shrink2(vec2(12.0, 0.0));
        ui.painter().rect(card, 12.0, p.bg, Stroke::new(1.5, p.accent), egui::StrokeKind::Inside);
        let title = pos2(card.left() + 14.0, card.top() + 19.0);
        let top = Rect::from_min_size(card.min, vec2(width, 36.0)).shrink(3.0);
        let response = ui.interact(top, ui.scope_id().with("open-map"), Sense::click());
        if response.hovered() || self.pane == Pane::Map {
            ui.painter().rect_filled(top, 9.0, if self.pane == Pane::Map { p.tint } else { p.hover });
        }
        ui.painter().text(title, Align2::LEFT_CENTER, tf!("Captés en direct · {}", "Heard directly · {}", "Rechtstreeks gehoord · {}", list.len()), bold(13.5), p.accent);
        ui.painter().text(pos2(card.right() - 26.0, title.y), Align2::RIGHT_CENTER, t!("Carte", "Map", "Kaart"), medium(13.0), p.accent);
        theme::chevron(ui.painter(), pos2(card.right() - 16.0, title.y), p.accent);
        if finish(ui, &p, response, top, t!("Voir sur la carte", "View on the map", "Op de kaart bekijken"), true)
            .on_hover_text(t!("Voir sur la carte", "View on the map", "Op de kaart bekijken"))
            .clicked()
        {
            self.pane = Pane::Map;
            (self.map_view, self.placing) = (None, false);
        }
        let inside = Rect::from_min_size(card.min + vec2(0.0, 35.0), vec2(width, body));
        if list.is_empty() {
            ui.painter().galley(inside.min + vec2(14.0, 0.0), empty, p.muted);
            return;
        }
        let mut open = None;
        ui.scope_builder(UiBuilder::new().id_salt("direct").max_rect(inside), |ui| {
            ScrollArea::vertical().id_salt("direct-list").auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for (i, ((relay, (name, line)), height)) in list.iter().zip(lines).zip(heights).enumerate() {
                    let sense = if relay.key.is_some() { Sense::click() } else { Sense::hover() };
                    let (spot, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
                    let response = ui.interact(spot, ui.scope_id().with(("direct", i)), sense);
                    let plate = spot.shrink2(vec2(5.0, 1.0));
                    if relay.key.is_some_and(|k| self.pane == Pane::Node(k)) {
                        ui.painter().rect_filled(plate, 8.0, p.tint);
                    } else if relay.key.is_some() && response.hovered() {
                        ui.painter().rect_filled(plate, 8.0, p.hover);
                    }
                    theme::signal_bars(ui.painter(), &p, pos2(spot.left() + 14.0, spot.center().y + 6.0), theme::radio_level(relay.signal.rssi, relay.signal.snr));
                    let below = spot.top() + 5.0 + name.size().y + 1.0;
                    ui.painter().galley(pos2(spot.left() + 44.0, spot.top() + 5.0), name, p.ink);
                    ui.painter().galley(pos2(spot.left() + 44.0, below), line, p.muted);
                    let Heard { rssi, snr, .. } = relay.signal;
                    ui.painter().text(pos2(spot.right() - 14.0, below), Align2::RIGHT_TOP, quality(rssi, snr), medium(12.0), p.ink);
                    let signal = tf!("Signal : {}", "Signal: {}", "Signaal: {}", signal_text(rssi, snr));
                    let label = format!("{}, {signal}", relay.name);
                    if finish(ui, &p, response, plate, &label, relay.key.is_some()).on_hover_text(signal).clicked() {
                        open = relay.key;
                    }
                }
            });
        });
        if let Some(key) = open {
            self.pane = Pane::Node(key);
        }
    }

    /// Fenêtre ouverte en cliquant sur un message.
    pub(super) fn detail_window(&mut self, ctx: &egui::Context) {
        let Some(id) = self.detail else { return };
        let Some(m) = self.history_ref().and_then(|h| h.messages.iter().find(|m| m.id == id)).cloned() else {
            self.detail = None;
            return;
        };
        let p = self.p;
        let screen = ctx.content_rect();
        let width = 460.0_f32.min(screen.width() - 96.0);
        let frame = egui::Frame::new().fill(p.bg).corner_radius(16.0).stroke(Stroke::new(1.0, p.line)).inner_margin(24.0);
        let (mut close, mut see) = (false, None);
        let modal = egui::Modal::new(egui::Id::unique("detail")).frame(frame).backdrop_color(egui::Color32::from_black_alpha(110)).show(ctx, |ui| {
            ui.set_width(width);
            let Some(live) = &self.live else { return };
            let who = if m.mine() { t!("Vous", "You", "Jij").to_owned() } else { m.author.clone().unwrap_or_else(|| self.conv_name(&m.conv)) };
            let title = if m.mine() { t!("Votre message", "Your message", "Jouw bericht").to_owned() } else { tf!("Message de {who}", "Message from {who}", "Bericht van {who}") };
            ui.label(RichText::new(title).font(bold(18.0)));
            ui.add_space(6.0);
            ScrollArea::vertical().max_height(screen.height() - 190.0).show(ui, |ui| {
                ui.set_width(width - 12.0);
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.add(egui::Label::new(RichText::new(&m.text).size(14.5).color(p.muted)).wrap());
                ui.add_space(20.0);
                see = if m.mine() {
                    sent(ui, &p, &live.nodes, &m)
                } else {
                    // Dans un canal, seul le nom est connu ; dans une conversation privée, la clé.
                    let author = match &m.author {
                        Some(name) => Some(Who::Name(name.clone())),
                        None => live.node_of(&m.conv).map(|n| Who::Key(n.contact.key)),
                    };
                    received(ui, &p, &live.nodes, &m, (who.clone(), author))
                };
            });
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                close = button(ui, &p, t!("Fermer", "Close", "Sluiten"), Look::Primary, true).clicked();
                if button(ui, &p, t!("Copier le message", "Copy message", "Bericht kopiëren"), Look::Quiet, true).clicked() {
                    ui.ctx().copy_text(m.text.clone());
                    close = true;
                }
            });
        });
        if close || modal.should_close() {
            self.detail = None;
        } else if let Some(who) = see {
            self.see(who);
        }
    }
}

fn received(ui: &mut Ui, p: &Palette, nodes: &[Node], m: &Message, author: (String, Option<Who>)) -> Option<Who> {
    section(ui, p, t!("Chemin parcouru", "Path taken", "Gevolgd pad"));
    let main = m.routes.first();
    let known = main.filter(|r| r.flood);
    let hop = |h: &String| (describe(&candidates(nodes, h), h), true, Some(Who::Hop(h.clone())));
    let mut stops = vec![(author.0, true, author.1)];
    match (known, m.hops) {
        (Some(r), _) => stops.extend(r.relays.iter().map(hop)),
        (None, Some(0)) => {}
        (None, Some(1)) => stops.push((t!("1 relais, non identifié", "1 repeater, not identified", "1 repeater, niet herkend").into(), false, None)),
        (None, Some(n)) => stops.push((tf!("{n} relais, non identifiés", "{n} repeaters, not identified", "{n} repeaters, niet herkend"), false, None)),
        (None, None) => stops.push((t!("Relais non communiqués", "Repeaters not reported", "Repeaters niet meegedeeld").into(), false, None)),
    }
    stops.push((t!("Vous", "You", "Jij").into(), true, None));
    let mut see = timeline(ui, p, &stops);
    if known.is_none() {
        match m.hops {
            Some(0) => {}
            Some(_) => note(
                ui,
                p,
                t!(
                    "Seul le nombre de relais est connu, car l'application n'a pas entendu passer ce message. C'est le cas quand elle n'était pas encore connectée au module.",
                    "Only the number of repeaters is known, because the app did not hear this message go by. This happens when it was not connected to the module yet.",
                    "Alleen het aantal repeaters is bekend, want de app heeft dit bericht niet horen voorbijkomen. Dat gebeurt wanneer ze nog niet met de module verbonden was."
                ),
            ),
            None => note(
                ui,
                p,
                t!(
                    "Ce message a suivi une route déjà établie. Dans ce cas, le module ne dit pas par quels relais il est passé.",
                    "This message followed an already known route. In that case, the module does not say which repeaters it went through.",
                    "Dit bericht volgde een al bekende route. In dat geval zegt de module niet via welke repeaters het ging."
                ),
            ),
        }
    } else if known.is_some_and(|r| ambiguous(nodes, r)) {
        note(ui, p, twins());
    }
    ui.add_space(14.0);

    fact(ui, p, t!("Écrit", "Written", "Geschreven"), &moment(shown_at(m)));
    fact(ui, p, t!("Reçu ici", "Received here", "Hier ontvangen"), &moment(m.seen));
    match (main, m.snr) {
        (Some(r), _) => fact(ui, p, t!("Signal à l'arrivée", "Signal on arrival", "Signaal bij aankomst"), &signal_text(r.rssi, r.snr)),
        (None, Some(snr)) => fact(
            ui,
            p,
            t!("Signal à l'arrivée", "Signal on arrival", "Signaal bij aankomst"),
            &tf!("Rapport signal/bruit {} dB", "Signal-to-noise ratio {} dB", "Signaal-ruisverhouding {} dB", decimal(snr as f64, 1)),
        ),
        _ => {}
    }
    if m.routes.len() > 1 {
        ui.add_space(20.0);
        section(ui, p, t!("Aussi entendu par un autre chemin", "Also heard by another path", "Ook gehoord via een ander pad"));
        for r in &m.routes[1..] {
            see = copy(ui, p, nodes, r).or(see);
        }
    }
    see
}

fn sent(ui: &mut Ui, p: &Palette, nodes: &[Node], m: &Message) -> Option<Who> {
    let mut see = None;
    let channel = m.conv.starts_with('#');
    let state = match (m.status, m.trip_ms) {
        (Status::Delivered, Some(ms)) if ms > 0 => tf!("Remis, confirmé en {} s", "Delivered, confirmed in {} s", "Afgeleverd, bevestigd in {} s", decimal(ms as f64 / 1000.0, 1)),
        (Status::Delivered, _) => t!("Remis, réception confirmée", "Delivered, receipt confirmed", "Afgeleverd, ontvangst bevestigd").into(),
        (Status::Sending, _) => t!("Envoi en cours", "Sending", "Bezig met versturen").into(),
        (Status::Unconfirmed, _) => t!("Envoyé, sans confirmation de réception", "Sent, without confirmation of receipt", "Verstuurd, zonder ontvangstbevestiging").into(),
        (Status::Failed, _) => t!("Non envoyé", "Not sent", "Niet verstuurd").into(),
        _ if channel => t!("Envoyé. Un canal ne confirme pas la réception.", "Sent. A channel does not confirm receipt.", "Verstuurd. Een kanaal bevestigt de ontvangst niet.").into(),
        _ => t!("Envoyé, en attente de confirmation", "Sent, waiting for confirmation", "Verstuurd, wacht op bevestiging").into(),
    };
    fact(ui, p, t!("État", "Status", "Status"), &state);
    fact(ui, p, t!("Écrit", "Written", "Geschreven"), &moment(shown_at(m)));
    if m.attempt > 0 {
        fact(ui, p, t!("Essais", "Attempts", "Pogingen"), &(m.attempt as u32 + 1).to_string());
    }
    match &m.via {
        Some(Via::Flood) => {
            fact(ui, p, t!("Trajet demandé", "Requested route", "Gevraagde route"), t!("Diffusé à tout le réseau", "Broadcast to the whole network", "Uitgezonden naar het hele netwerk"))
        }
        Some(Via::Path(relays)) if relays.is_empty() => {
            fact(ui, p, t!("Trajet demandé", "Requested route", "Gevraagde route"), t!("En direct, sans relais", "Directly, no repeater", "Rechtstreeks, geen repeater"))
        }
        Some(Via::Path(relays)) => {
            ui.add_space(20.0);
            section(ui, p, t!("Trajet demandé", "Requested route", "Gevraagde route"));
            see = hops(ui, p, nodes, relays);
        }
        None => {}
    }
    // Sur un chemin déjà connu, les répétitions ne sont pas reconnaissables : mieux vaut ne rien affirmer.
    if m.via == Some(Via::Flood) || !m.routes.is_empty() {
        ui.add_space(20.0);
        section(ui, p, t!("Entendu répété par", "Heard repeated by", "Herhaling gehoord van"));
        if m.routes.is_empty() {
            note(ui, p, t!("Aucun relais entendu en train de répéter ce message.", "No repeater was heard repeating this message.", "Er is geen repeater gehoord die dit bericht herhaalt."));
        }
        for r in &m.routes {
            see = copy(ui, p, nodes, r).or(see);
        }
        if m.routes.iter().any(|r| ambiguous(nodes, r)) {
            note(ui, p, twins());
        }
    }
    see
}

fn twins() -> &'static str {
    t!(
        "Un message ne porte que le début de la clé de chaque relais. Quand plusieurs voisins correspondent, ils sont tous indiqués.",
        "A message only carries the beginning of each repeater's key. When several nodes match, they are all listed.",
        "Een bericht bevat alleen het begin van de sleutel van elke repeater. Als er meerdere nodes passen, worden ze allemaal vermeld."
    )
}

fn ambiguous(nodes: &[Node], r: &Route) -> bool {
    r.relays.iter().any(|h| candidates(nodes, h).len() > 1)
}

fn section(ui: &mut Ui, p: &Palette, title: &str) {
    ui.label(RichText::new(title).font(medium(13.0)).color(p.accent));
    ui.add_space(8.0);
}

fn note(ui: &mut Ui, p: &Palette, text: &str) {
    ui.add_space(4.0);
    ui.add(egui::Label::new(RichText::new(text).size(13.0).color(p.muted)).wrap());
}

/// Une copie entendue : ses relais dans l'ordre, puis son signal.
fn copy(ui: &mut Ui, p: &Palette, nodes: &[Node], r: &Route) -> Option<Who> {
    let plain = |ui: &mut Ui, text: &str| {
        ui.add(egui::Label::new(RichText::new(text).font(medium(14.0))).wrap());
        None
    };
    let see = match (r.flood, r.relays.is_empty()) {
        (false, _) => plain(ui, t!("Route déjà établie, relais non communiqués", "Already known route, repeaters not reported", "Al bekende route, repeaters niet meegedeeld")),
        (true, true) => plain(ui, t!("En direct, sans relais", "Directly, no repeater", "Rechtstreeks, geen repeater")),
        _ => hops(ui, p, nodes, &r.relays),
    };
    ui.add_space(2.0);
    ui.label(RichText::new(signal_text(r.rssi, r.snr)).size(12.5).color(p.muted));
    ui.add_space(10.0);
    see
}

/// Relais à la suite, séparés par des flèches. Chacun ouvre sa fiche.
fn hops(ui: &mut Ui, p: &Palette, nodes: &[Node], relays: &[String]) -> Option<Who> {
    let mut see = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 3.0);
        for (i, hash) in relays.iter().enumerate() {
            let name = describe(&candidates(nodes, hash), hash);
            let label = RichText::new(if i > 0 { format!("→ {name}") } else { name.clone() }).font(medium(14.0));
            let response = ui.add(egui::Label::new(label).extend().selectable(false).sense(Sense::click()));
            if response.hovered() {
                ui.painter().hline(response.rect.x_range(), response.rect.bottom(), Stroke::new(1.0, p.accent));
            }
            let rect = response.rect;
            if finish(ui, p, response, rect, &name, true).on_hover_text(t!("Voir sa fiche", "View its page", "Pagina bekijken")).clicked() {
                see = Some(Who::Hop(hash.clone()));
            }
        }
    });
    see
}

/// Étapes de haut en bas ; `false` marque une étape que l'on ne peut pas nommer. Renvoie celle où l'on a cliqué.
fn timeline(ui: &mut Ui, p: &Palette, stops: &[(String, bool, Option<Who>)]) -> Option<Who> {
    let mut see = None;
    let width = ui.available_width();
    let mut above: Option<egui::Pos2> = None;
    for (i, (name, sure, who)) in stops.iter().enumerate() {
        let end = i == 0 || i + 1 == stops.len();
        let font = if end { medium(14.5) } else { regular(14.5) };
        let text = ui.painter().layout(name.clone(), font, if *sure { p.ink } else { p.muted }, width - 30.0);
        let (rect, response) = ui.allocate_exact_size(vec2(width, text.size().y + 14.0), if who.is_some() { Sense::click() } else { Sense::hover() });
        if who.is_some() {
            if response.hovered() {
                ui.painter().rect_filled(rect.with_min_x(rect.left() + 20.0), 8.0, p.hover);
            }
            theme::chevron(ui.painter(), rect.right_center() - vec2(14.0, 0.0), p.muted);
            if finish(ui, p, response, rect, name, true).on_hover_text(t!("Voir sa fiche", "View its page", "Pagina bekijken")).clicked() {
                see = who.clone();
            }
        } else {
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, name));
        }
        let dot = pos2(rect.left() + 8.0, rect.center().y);
        if let Some(from) = above {
            ui.painter().line_segment([from + vec2(0.0, 8.0), dot - vec2(0.0, 8.0)], Stroke::new(2.0, p.line));
        }
        if end {
            ui.painter().circle_filled(dot, 5.5, p.accent);
        } else {
            ui.painter().circle_stroke(dot, 4.5, Stroke::new(2.0, if *sure { p.accent } else { p.muted }));
        }
        ui.painter().galley(pos2(rect.left() + 30.0, rect.top() + 7.0), text, p.ink);
        above = Some(dot);
    }
    see
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(first: u8, second: u8, name: &str, kind: NodeKind, hops: Option<u8>) -> Node {
        let mut key = [0; 32];
        (key[0], key[1]) = (first, second);
        Node { contact: Contact { key, name: name.into(), kind, hops, updated_at: now(), favourite: false, advert_at: 0, position: None, body: vec![] }, saved: true, fresh: true }
    }

    fn heard(list: &[(&str, i64, i16)]) -> HashMap<String, Heard> {
        list.iter().map(|(k, ago, rssi)| (k.to_string(), Heard { at: now() as i64 - ago, snr: 5.0, rssi: *rssi })).collect()
    }

    fn names(nodes: &[Node], h: &HashMap<String, Heard>) -> Vec<String> {
        direct_relays(nodes, h, now() as i64).into_iter().map(|r| r.name).collect()
    }

    #[test]
    fn an_unknown_relay_heard_with_short_and_long_hashes_is_listed_once() {
        assert_eq!(names(&[], &heard(&[("6a", 10, -120), ("6a0d", 50, -125)])), ["Relais inconnu (6a0d)"]);
        // Deux relais différents commencent pareil : rien ne dit lequel était entendu.
        assert_eq!(names(&[], &heard(&[("6a", 10, -120), ("6a0d", 50, -121), ("6a22", 50, -122)])).len(), 3);
        let nodes = [node(0xcf, 0x26, "B8", NodeKind::Repeater, None), node(0xcf, 0x30, "Loin", NodeKind::Repeater, None)];
        assert_eq!(names(&nodes, &heard(&[("cf", 10, -120), ("cf26", 50, -121)])), ["B8"]);
    }

    #[test]
    fn one_relay_heard_several_ways_is_listed_once_with_its_latest_signal() {
        let nodes = [node(0xaa, 1, "Butte", NodeKind::Repeater, Some(0))];
        let full = hex(&nodes[0].contact.key);
        let list = direct_relays(&nodes, &heard(&[("aa", 10, -70), (&full, 500, -90)]), now() as i64);
        assert_eq!((list.len(), list[0].signal.rssi), (1, -70));
    }

    #[test]
    fn people_count_as_direct_but_distant_relays_and_old_signals_do_not() {
        let nodes = [node(0xaa, 1, "Loin", NodeKind::Repeater, Some(3)), node(0xbb, 1, "Léa", NodeKind::Chat, Some(0)), node(0xcc, 1, "Ancien", NodeKind::Repeater, Some(2))];
        let lea = hex(&nodes[1].contact.key);
        assert_eq!(names(&nodes, &heard(&[(&lea, 5, -40), ("cc", 90_000, -60)])), ["Léa"]);
    }

    /// Le module garde en mémoire des chemins directs dont rien ne prouve qu'ils marchent encore.
    #[test]
    fn neighbours_without_a_measured_signal_are_ignored() {
        let nodes = [node(0xaa, 1, "Mesuré", NodeKind::Repeater, Some(0)), node(0xbb, 1, "Sans signal", NodeKind::Repeater, Some(0))];
        assert_eq!(names(&nodes, &heard(&[("aa", 5, -112)])), ["Mesuré"]);
        assert_eq!((quality(-112, 2.0), quality(-70, 9.0), quality(-70, -9.0)), ("Moyen", "Excellent", "Faible"));
    }

    /// Seuls les messages de la personne comptent, et un même parcours n'apparaît qu'une fois.
    #[test]
    fn latest_paths_are_distinct_recent_and_truly_theirs() {
        let t = now() as i64;
        let lea = Contact::by_hand(&[7; 32], NodeKind::Chat, "Léa", None, now());
        let route = |relays: &[&str], flood| Route { relays: relays.iter().map(|r| r.to_string()).collect(), flood, snr: 1.0, rssi: -90 };
        let message =
            |conv: &str, author: Option<&str>, ago: i64, routes| Message { conv: conv.into(), author: author.map(Into::into), at: (t - ago) as u32, seen: t - ago, routes, ..Default::default() };
        let private = direct_conv(&lea.key);
        let mut h = History {
            messages: vec![
                message("#Public", Some("Léa"), 500, vec![route(&["aa"], true)]),
                message("#Public", Some("Luc"), 400, vec![route(&["cc"], true)]),
                message(&private, None, 300, vec![route(&["bb", "aa"], true), route(&["dd"], false)]),
                message("#Public", Some("Léa"), 200, vec![route(&["aa"], true)]),
                Message { status: Status::Sent, ..message(&private, None, 100, vec![route(&["ee"], true)]) },
            ],
            ..Default::default()
        };
        let found = |h: &History, c: &Contact| passages(h, c).into_iter().map(|p| (t - p.at, p.relays.join(">"), p.advert)).collect::<Vec<_>>();
        assert_eq!(found(&h, &lea), [(200, "aa".into(), false), (300, "bb>aa".into(), false)]);
        // Un relais du même nom ne reprend pas les messages de la personne ; seule son annonce compte.
        let relay = Contact::by_hand(&[8; 32], NodeKind::Repeater, "Léa", None, now());
        assert!(found(&h, &relay).is_empty());
        let station = crate::store::Station { name: "Léa".into(), kind: 2, position: None, advert_at: 1, seen: t - 50, relays: Some(vec![]) };
        h.stations.insert(hex(&relay.key), station);
        assert_eq!(found(&h, &relay), [(50, String::new(), true)]);
    }

    #[test]
    fn twins_are_both_named_unless_one_is_known_to_be_direct() {
        let mut nodes = vec![node(0xaa, 1, "Nord", NodeKind::Repeater, Some(2)), node(0xaa, 2, "Sud", NodeKind::Repeater, Some(3)), node(0xaa, 3, "Léa", NodeKind::Chat, None)];
        assert_eq!(names(&nodes, &heard(&[("aa", 5, -70), ("dd", 5, -80)])), ["Nord ou Sud", "Relais inconnu (dd)"]);
        nodes[1].contact.hops = Some(0);
        assert_eq!(names(&nodes, &heard(&[("aa", 5, -70)])), ["Sud"]);
    }
}
