//! Le parcours d'un message, et les relais que notre module capte lui-même.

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
        "Sans nom".into()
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
        None => format!("Relais inconnu ({hash})"),
        Some((only, [])) => only.clone(),
        Some((last, others)) => format!("{} ou {last}", others.join(", ")),
    }
}

/// Relais et contacts dont nous avons réellement mesuré le signal, les plus récents et les plus forts d'abord.
pub fn direct_relays(nodes: &[Node], heard: &HashMap<String, Heard>, now: i64) -> Vec<DirectRelay> {
    let mut list: Vec<DirectRelay> = vec![];
    let sure = |n: &Node| n.contact.hops == Some(0) || heard.contains_key(&hex(&n.contact.key));
    for (hash, &signal) in heard {
        let mut found = candidates(nodes, hash);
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
    ["Faible", "Moyen", "Bon", "Excellent"][theme::radio_level(rssi, snr) - 1]
}

pub fn signal_text(rssi: i16, snr: f32) -> String {
    format!("{} ({rssi} dBm, rapport signal/bruit {} dB)", quality(rssi, snr), decimal(snr as f64, 1))
}

fn moment(t: i64) -> String {
    format!("{} à {}", day_name(t), local(t).format("%H:%M:%S"))
}

impl App {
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
        let width = SIDE - 24.0;
        let lines: Vec<_> = list
            .iter()
            .map(|r| {
                let when = match now() as i64 - r.signal.at {
                    s if s < 60 => "à l'instant".into(),
                    _ => format!("il y a {}", ago_short(r.signal.at)),
                };
                let name = ui.painter().layout(r.name.clone(), medium(14.0), p.ink, width - 58.0);
                (name, ui.painter().layout_no_wrap(format!("{} · {when}", kind_name(r.kind)), regular(12.0), p.muted))
            })
            .collect();
        let heights: Vec<f32> = lines.iter().map(|(name, line)| name.size().y + line.size().y + 12.0).collect();
        let empty = ui.painter().layout("Personne pour l'instant. Un relais ou un contact apparaît ici dès que votre module le capte lui-même.".into(), regular(12.5), p.muted, width - 28.0);
        let body = if list.is_empty() { empty.size().y + 6.0 } else { heights.iter().sum() };
        let body = body.min((ui.clip_rect().height() * 0.33).clamp(130.0, 260.0));

        let (area, _) = ui.allocate_exact_size(vec2(SIDE, body + 42.0), Sense::hover());
        let card = area.shrink2(vec2(12.0, 0.0));
        ui.painter().rect(card, 12.0, p.bg, Stroke::new(1.5, p.accent), egui::StrokeKind::Inside);
        let title = pos2(card.left() + 14.0, card.top() + 19.0);
        let top = Rect::from_min_size(card.min, vec2(width, 36.0)).shrink(3.0);
        let response = ui.interact(top, ui.scope_id().with("open-map"), Sense::click());
        if response.hovered() || self.pane == Pane::Map {
            ui.painter().rect_filled(top, 9.0, if self.pane == Pane::Map { p.tint } else { p.hover });
        }
        ui.painter().text(title, Align2::LEFT_CENTER, format!("Captés en direct · {}", list.len()), bold(13.5), p.accent);
        ui.painter().text(pos2(card.right() - 26.0, title.y), Align2::RIGHT_CENTER, "Carte", medium(13.0), p.accent);
        theme::chevron(ui.painter(), pos2(card.right() - 16.0, title.y), p.accent);
        if finish(ui, &p, response, top, "Voir sur la carte", true).on_hover_text("Voir sur la carte").clicked() {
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
                    let signal = format!("Signal : {}", signal_text(rssi, snr));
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
        let mut close = false;
        let modal = egui::Modal::new(egui::Id::unique("detail")).frame(frame).backdrop_color(egui::Color32::from_black_alpha(110)).show(ctx, |ui| {
            ui.set_width(width);
            let Some(live) = &self.live else { return };
            let who = if m.mine() { "Vous".to_owned() } else { m.author.clone().unwrap_or_else(|| live.conv_name(&m.conv)) };
            let title = if m.mine() { "Votre message".to_owned() } else { format!("Message de {who}") };
            ui.label(RichText::new(title).font(bold(18.0)));
            ui.add_space(6.0);
            ScrollArea::vertical().max_height(screen.height() - 190.0).show(ui, |ui| {
                ui.set_width(width - 12.0);
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.add(egui::Label::new(RichText::new(&m.text).size(14.5).color(p.muted)).wrap());
                ui.add_space(20.0);
                if m.mine() {
                    sent(ui, &p, &live.nodes, &m);
                } else {
                    received(ui, &p, &live.nodes, &m, &who);
                }
            });
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                close = button(ui, &p, "Fermer", Look::Primary, true).clicked();
                if button(ui, &p, "Copier le message", Look::Quiet, true).clicked() {
                    ui.ctx().copy_text(m.text.clone());
                    close = true;
                }
            });
        });
        if close || modal.should_close() {
            self.detail = None;
        }
    }
}

fn received(ui: &mut Ui, p: &Palette, nodes: &[Node], m: &Message, who: &str) {
    section(ui, p, "Chemin parcouru");
    let main = m.routes.first();
    let known = main.filter(|r| r.flood);
    let mut stops = vec![(who.to_owned(), true)];
    match (known, m.hops) {
        (Some(r), _) => stops.extend(r.relays.iter().map(|h| (describe(&candidates(nodes, h), h), true))),
        (None, Some(0)) => {}
        (None, Some(1)) => stops.push(("1 relais, non identifié".into(), false)),
        (None, Some(n)) => stops.push((format!("{n} relais, non identifiés"), false)),
        (None, None) => stops.push(("Relais non communiqués".into(), false)),
    }
    stops.push(("Vous".into(), true));
    timeline(ui, p, &stops);
    if known.is_none() {
        match m.hops {
            Some(0) => {}
            Some(_) => note(ui, p, "Seul le nombre de relais est connu, car l'application n'a pas entendu passer ce message. C'est le cas quand elle n'était pas encore connectée au module."),
            None => note(ui, p, "Ce message a suivi une route déjà établie. Dans ce cas, le module ne dit pas par quels relais il est passé."),
        }
    } else if known.is_some_and(|r| ambiguous(nodes, r)) {
        note(ui, p, TWINS);
    }
    ui.add_space(14.0);

    fact(ui, p, "Écrit", &moment(shown_at(m)));
    fact(ui, p, "Reçu ici", &moment(m.seen));
    match (main, m.snr) {
        (Some(r), _) => fact(ui, p, "Signal à l'arrivée", &signal_text(r.rssi, r.snr)),
        (None, Some(snr)) => fact(ui, p, "Signal à l'arrivée", &format!("Rapport signal/bruit {} dB", decimal(snr as f64, 1))),
        _ => {}
    }
    if m.routes.len() > 1 {
        ui.add_space(20.0);
        section(ui, p, "Aussi entendu par un autre chemin");
        for r in &m.routes[1..] {
            copy(ui, p, nodes, r);
        }
    }
}

fn sent(ui: &mut Ui, p: &Palette, nodes: &[Node], m: &Message) {
    let channel = m.conv.starts_with('#');
    let state = match (m.status, m.trip_ms) {
        (Status::Delivered, Some(ms)) if ms > 0 => format!("Remis, confirmé en {} s", decimal(ms as f64 / 1000.0, 1)),
        (Status::Delivered, _) => "Remis, réception confirmée".into(),
        (Status::Sending, _) => "Envoi en cours".into(),
        (Status::Unconfirmed, _) => "Envoyé, sans confirmation de réception".into(),
        (Status::Failed, _) => "Non envoyé".into(),
        _ if channel => "Envoyé. Un canal ne confirme pas la réception.".into(),
        _ => "Envoyé, en attente de confirmation".into(),
    };
    fact(ui, p, "État", &state);
    fact(ui, p, "Écrit", &moment(shown_at(m)));
    if m.attempt > 0 {
        fact(ui, p, "Essais", &(m.attempt as u32 + 1).to_string());
    }
    match &m.via {
        Some(Via::Flood) => fact(ui, p, "Trajet demandé", "Diffusé à tout le réseau"),
        Some(Via::Path(relays)) if relays.is_empty() => fact(ui, p, "Trajet demandé", "En direct, sans relais"),
        Some(Via::Path(relays)) => fact(ui, p, "Trajet demandé", &format!("Par {}", relays.iter().map(|h| describe(&candidates(nodes, h), h)).collect::<Vec<_>>().join(", puis "))),
        None => {}
    }
    // Sur un chemin déjà connu, les répétitions ne sont pas reconnaissables : mieux vaut ne rien affirmer.
    if m.via == Some(Via::Flood) || !m.routes.is_empty() {
        ui.add_space(20.0);
        section(ui, p, "Entendu répété par");
        if m.routes.is_empty() {
            note(ui, p, "Aucun relais entendu en train de répéter ce message.");
        }
        for r in &m.routes {
            copy(ui, p, nodes, r);
        }
        if m.routes.iter().any(|r| ambiguous(nodes, r)) {
            note(ui, p, TWINS);
        }
    }
}

const TWINS: &str = "Un message ne porte que le début de la clé de chaque relais. Quand plusieurs voisins correspondent, ils sont tous indiqués.";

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
fn copy(ui: &mut Ui, p: &Palette, nodes: &[Node], r: &Route) {
    let path = match (r.flood, r.relays.is_empty()) {
        (false, _) => "Route déjà établie, relais non communiqués".to_owned(),
        (true, true) => "En direct, sans relais".to_owned(),
        _ => r.relays.iter().map(|h| describe(&candidates(nodes, h), h)).collect::<Vec<_>>().join(" → "),
    };
    ui.add(egui::Label::new(RichText::new(path).font(medium(14.0))).wrap());
    ui.add_space(2.0);
    ui.label(RichText::new(signal_text(r.rssi, r.snr)).size(12.5).color(p.muted));
    ui.add_space(10.0);
}

/// Étapes de haut en bas ; `false` marque une étape que l'on ne peut pas nommer.
fn timeline(ui: &mut Ui, p: &Palette, stops: &[(String, bool)]) {
    let width = ui.available_width();
    let mut above: Option<egui::Pos2> = None;
    for (i, (name, sure)) in stops.iter().enumerate() {
        let end = i == 0 || i + 1 == stops.len();
        let font = if end { medium(14.5) } else { regular(14.5) };
        let text = ui.painter().layout(name.clone(), font, if *sure { p.ink } else { p.muted }, width - 30.0);
        let (rect, response) = ui.allocate_exact_size(vec2(width, text.size().y + 14.0), Sense::hover());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, name));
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

    #[test]
    fn twins_are_both_named_unless_one_is_known_to_be_direct() {
        let mut nodes = vec![node(0xaa, 1, "Nord", NodeKind::Repeater, Some(2)), node(0xaa, 2, "Sud", NodeKind::Repeater, Some(3)), node(0xaa, 3, "Léa", NodeKind::Chat, None)];
        assert_eq!(names(&nodes, &heard(&[("aa", 5, -70), ("dd", 5, -80)])), ["Nord ou Sud", "Relais inconnu (dd)"]);
        nodes[1].contact.hops = Some(0);
        assert_eq!(names(&nodes, &heard(&[("aa", 5, -70)])), ["Sud"]);
    }
}
