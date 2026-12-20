//! Carte des relais captés en direct, et test des liaisons dans les deux sens.

use super::detail::{candidates, quality, DirectRelay};
use super::*;
use crate::map::{self, View};
use crate::store::LinkTest;

const DAY: i64 = 86_400;

/// Le micrologiciel accepterait plusieurs tests, mais il n'y a qu'une antenne : les réponses se gêneraient.
pub fn one_at_a_time() -> &'static str {
    t!("Un seul test à la fois. Attendez la fin de celui en cours.", "One test at a time. Wait for the current one to finish.", "Eén test tegelijk. Wacht tot de huidige klaar is.")
}

/// Seuls les relais et les salons répondent à un test.
pub fn testable(relay: &DirectRelay) -> bool {
    relay.key.is_some() && matches!(relay.kind, NodeKind::Repeater | NodeKind::Room)
}

/// Est-ce que ce relais nous entend ?
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hears {
    /// Avec la qualité mesurée par le relais, si un test l'a donnée.
    Yes(Option<f32>),
    No,
    Unknown,
}

/// Test en cours vers un relais.
pub struct Probe {
    pub tag: u32,
    key: Key,
    until: Instant,
    again: bool,
}

/// Le module ne donne ici que le rapport signal/bruit.
fn snr_word(snr: f32) -> &'static str {
    match snr {
        s if s >= 5.0 => t!("Excellent", "Excellent", "Uitstekend"),
        s if s >= 0.0 => t!("Bon", "Good", "Goed"),
        s if s >= -6.0 => t!("Moyen", "Fair", "Matig"),
        _ => t!("Faible", "Weak", "Zwak"),
    }
}

pub fn hears_text(hears: Hears) -> String {
    match hears {
        Hears::Yes(Some(snr)) => snr_word(snr).into(),
        Hears::Yes(None) => t!("Oui", "Yes", "Ja").into(),
        Hears::No => t!("Pas de réponse", "No reply", "Geen antwoord").into(),
        Hears::Unknown => t!("À tester", "Not tested", "Niet getest").into(),
    }
}

/// Dernier moment où l'un de nos messages prouve que ce relais nous a entendus.
fn proof(key: &Key, nodes: &[Node], direct: &[DirectRelay], h: &History, now: i64) -> Option<i64> {
    let full = hex(key);
    let is_it = |hash: &String| {
        let mut found = candidates(nodes, hash);
        if found.len() > 1 {
            found.retain(|n| direct.iter().any(|d| d.key == Some(n.contact.key)));
        }
        full.starts_with(hash.as_str()) && found.len() == 1
    };
    h.messages
        .iter()
        .rev()
        .filter(|m| m.mine() && now - m.seen < DAY)
        .find(|m| {
            // Le premier relais d'une répétition a forcément reçu notre propre émission.
            m.routes.iter().filter(|r| r.flood).filter_map(|r| r.relays.first()).any(is_it)
                || (m.status == Status::Delivered && matches!(&m.via, Some(Via::Path(path)) if path.first().map_or(m.conv == direct_conv(key), is_it)))
        })
        .map(|m| m.seen)
}

pub fn hears_us(key: &Key, nodes: &[Node], direct: &[DirectRelay], h: &History, now: i64) -> Hears {
    let test = h.tests.get(&hex(key)).filter(|t| now - t.at < DAY);
    let proof = proof(key, nodes, direct, h, now);
    match (test, proof) {
        (Some(LinkTest { snr: Some(snr), .. }), _) => Hears::Yes(Some(*snr)),
        (Some(test), Some(at)) if at > test.at => Hears::Yes(None),
        (Some(_), _) => Hears::No,
        (None, Some(_)) => Hears::Yes(None),
        (None, None) => Hears::Unknown,
    }
}

/// Une flèche d'un point à l'autre, décalée pour laisser place à l'autre sens.
fn arrow(painter: &egui::Painter, from: egui::Pos2, to: egui::Pos2, color: egui::Color32, width: f32, dashed: bool) {
    let length = from.distance(to);
    if length < 52.0 {
        return;
    }
    let d = (to - from) / length;
    let side = vec2(-d.y, d.x) * 5.0;
    let (a, b) = (from + d * 22.0 + side, to - d * 22.0 + side);
    let pen = Stroke::new(width, color);
    if dashed {
        painter.extend(egui::Shape::dashed_line(&[a, b], pen, 7.0, 6.0));
    } else {
        painter.line_segment([a, b], pen);
    }
    let n = vec2(-d.y, d.x);
    painter.add(egui::Shape::convex_polygon(vec![b + d * 7.0, b - d * 5.0 + n * 5.5, b - d * 5.0 - n * 5.5], color, Stroke::NONE));
}

/// Nom au-dessus ou au-dessous du repère, du côté où ne passent pas les flèches.
fn tag_name(painter: &egui::Painter, p: &Palette, at: egui::Pos2, name: &str, above: bool) {
    let text = painter.layout(name.to_owned(), medium(12.0), p.ink, 170.0);
    let top = if above { at.y - 21.0 - text.size().y } else { at.y + 21.0 };
    let rect = Rect::from_min_size(pos2(at.x - text.size().x / 2.0, top), text.size()).expand2(vec2(6.0, 2.0));
    painter.rect_filled(rect, 6.0, p.bg.gamma_multiply(0.92));
    painter.galley(rect.min + vec2(6.0, 2.0), text, p.ink);
}

fn marker(painter: &egui::Painter, p: &Palette, at: egui::Pos2, kind: NodeKind, name: &str, above: bool) {
    painter.circle(at, 15.0, p.bg, Stroke::new(2.0, p.accent));
    avatar(painter, p, at, 12.5, Glyph::Node(kind), true);
    tag_name(painter, p, at, name, above);
}

pub fn us(painter: &egui::Painter, p: &Palette, at: egui::Pos2, name: &str, above: bool) {
    painter.circle_filled(at, 17.0, p.accent.gamma_multiply(0.25));
    painter.circle(at, 8.5, p.accent, Stroke::new(2.5, p.bg));
    tag_name(painter, p, at, name, above);
}

impl App {
    /// Position choisie sur la carte, sinon celle que le module annonce.
    pub(super) fn my_position(&self) -> Option<(f64, f64)> {
        self.history_ref().and_then(|h| h.place).or_else(|| self.live.as_ref()?.me.as_ref()?.position)
    }

    pub(super) fn hears(&self, key: &Key, direct: &[DirectRelay]) -> Hears {
        match (&self.live, self.history_ref()) {
            (Some(live), Some(h)) => hears_us(key, &live.nodes, direct, h, now() as i64),
            _ => Hears::Unknown,
        }
    }

    // ---------------------------------------------------------------- test des liaisons

    pub(super) fn testing(&self, key: &Key) -> bool {
        self.probe.as_ref().is_some_and(|t| t.key == *key) || self.to_test.contains(key)
    }

    pub(super) fn test_running(&self) -> bool {
        self.probe.is_some() || !self.to_test.is_empty()
    }

    pub(super) fn test_links(&mut self, keys: Vec<Key>) {
        for key in keys {
            if !self.testing(&key) {
                self.to_test.push_back(key);
            }
        }
        self.next_test();
    }

    pub(super) fn stop_tests(&mut self) {
        self.to_test.clear();
        self.probe = None;
    }

    fn next_test(&mut self) {
        if self.probe.is_none() {
            if let Some(key) = self.to_test.pop_front() {
                self.probe_link(key, true);
            }
        }
    }

    fn probe_link(&mut self, key: Key, again: bool) {
        let Some(live) = &self.live else { return };
        // Un octet suffit à désigner le relais, sauf si un autre commence pareil.
        let twins = live.nodes.iter().filter(|n| matches!(n.contact.kind, NodeKind::Repeater | NodeKind::Room) && n.contact.key[0] == key[0]).count();
        let hash = key[..if twins > 1 { 2 } else { 1 }].to_vec();
        self.probe_count = self.probe_count.wrapping_add(1);
        let tag = now().rotate_left(12) ^ self.probe_count ^ u32::from_le_bytes([key[4], key[5], key[6], key[7]]);
        self.probe = Some(Probe { tag, key, until: Instant::now() + Duration::from_secs(12), again });
        self.send(Command::TestLink { tag, hash });
    }

    pub(super) fn probe_sent(&mut self, tag: u32, timeout_ms: u32) {
        if let Some(probe) = self.probe.as_mut().filter(|t| t.tag == tag) {
            probe.until = Instant::now() + Duration::from_millis((timeout_ms as u64 * 3 / 2 + 1500).clamp(4_000, 30_000));
        }
    }

    pub(super) fn probe_answered(&mut self, tag: u32, snr: f32) {
        if let Some(probe) = self.probe.take_if(|t| t.tag == tag) {
            self.record_test(&probe.key, Some(snr));
            self.next_test();
        }
    }

    /// Appelé régulièrement : un relais muet a droit à un second essai avant de conclure.
    pub(super) fn watch_probe(&mut self, ctx: &egui::Context) {
        let Some(until) = self.probe.as_ref().map(|t| t.until) else { return };
        let left = until.saturating_duration_since(Instant::now());
        if !left.is_zero() {
            ctx.request_repaint_after(left);
            return;
        }
        if let Some(probe) = self.probe.take() {
            if probe.again {
                self.probe_link(probe.key, false);
            } else {
                self.record_test(&probe.key, None);
                self.next_test();
            }
        }
    }

    fn record_test(&mut self, key: &Key, snr: Option<f32>) {
        if let Some(history) = self.history() {
            history.tests.insert(hex(key), LinkTest { at: now() as i64, snr });
            self.touch();
        }
    }

    /// Le retour de notre test donne aussi la force du relais, telle que nous l'entendons.
    pub(super) fn probe_heard(&self, packet: &Packet) -> Option<String> {
        let probe = self.probe.as_ref()?;
        (packet.payload.get(..4)? == probe.tag.to_le_bytes()).then(|| hex(&probe.key))
    }

    // ---------------------------------------------------------------- écrans

    fn position_of(&self, key: &Key) -> Option<(f64, f64)> {
        self.live.as_ref()?.nodes.iter().find(|n| n.contact.key == *key)?.contact.position
    }

    /// Trace les deux sens entre nous et un relais.
    fn link(&self, painter: &egui::Painter, me: egui::Pos2, at: egui::Pos2, relay: &DirectRelay, hears: Hears) {
        let p = self.p;
        let level = theme::radio_level(relay.signal.rssi, relay.signal.snr) as f32;
        arrow(painter, at, me, p.accent, 1.5 + level * 0.6, false);
        match hears {
            Hears::Yes(_) => arrow(painter, me, at, p.sent, 3.3, false),
            Hears::No => arrow(painter, me, at, p.bad, 2.2, true),
            Hears::Unknown => arrow(painter, me, at, p.muted, 2.2, true),
        }
    }

    /// Petite carte dans la fiche d'un voisin.
    pub(super) fn node_map(&mut self, ui: &mut Ui, key: &Key, kind: NodeKind, name: &str, at: (f64, f64)) {
        let p = self.p;
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 270.0), Sense::hover());
        let me = self.my_position();
        let direct = self.direct_relays();
        let relay = direct.iter().find(|r| r.key == Some(*key));
        let hears = self.hears(key, &direct);
        let mut view = match self.node_view {
            Some((shown, view)) if shown == *key => view,
            _ => View::fit(&[Some(at), me].into_iter().flatten().collect::<Vec<_>>(), rect.size()),
        };
        map::navigate(ui, rect, &mut view, false);
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        self.tiles.draw(&painter, rect, &view, &p, ui.visuals().dark_mode);
        let spot = view.project(rect, at);
        let me = me.map(|me| view.project(rect, me));
        if let Some(me) = me {
            if let Some(relay) = relay {
                self.link(&painter, me, spot, relay, hears);
            }
            us(&painter, &p, me, t!("Vous", "You", "Jij"), spot.y > me.y);
        }
        marker(&painter, &p, spot, kind, name, me.is_some_and(|me| me.y > spot.y));
        let again = map::controls(ui, &p, rect, &mut view, self.tiles.offline());
        ui.painter().rect_stroke(rect, 0.0, Stroke::new(1.0, p.line), egui::StrokeKind::Inside);
        self.node_view = (!again).then_some((*key, view));
    }

    /// Grande carte des stations captées en direct.
    pub(super) fn map_page(&mut self, ui: &mut Ui) {
        let p = self.p;
        let area = ui.max_rect();
        let direct = self.direct_relays();
        let me = self.my_position();
        let online = self.online();
        let states: Vec<Hears> = direct.iter().map(|r| r.key.map_or(Hears::Unknown, |k| self.hears(&k, &direct))).collect();
        let relays: Vec<Key> = direct.iter().filter(|r| testable(r)).filter_map(|r| r.key).take(12).collect();
        let running = self.test_running();

        // En-tête
        let head = Rect::from_min_size(area.min, vec2(area.width(), 66.0));
        ui.painter().text(head.left_top() + vec2(28.0, 14.0), Align2::LEFT_TOP, t!("Captés en direct", "Heard directly", "Rechtstreeks gehoord"), bold(17.0), p.ink);
        let count = match direct.len() {
            0 => t!("Aucune station pour l'instant", "No station yet", "Nog geen station").to_owned(),
            1 => t!("1 station à portée", "1 station in range", "1 station binnen bereik").to_owned(),
            n => tf!("{n} stations à portée", "{n} stations in range", "{n} stations binnen bereik"),
        };
        ui.painter().text(head.left_top() + vec2(28.0, 38.0), Align2::LEFT_TOP, count, regular(12.5), p.muted);
        let corner = Rect::from_min_max(pos2(head.center().x - 40.0, head.top() + 14.0), head.max - vec2(28.0, 14.0));
        ui.scope_builder(UiBuilder::new().id_salt("test").max_rect(corner).layout(Layout::right_to_left(Align::Center)), |ui| {
            let label = if running { t!("Test en cours…", "Testing…", "Bezig met testen…") } else { t!("Tester les liaisons", "Test the links", "Verbindingen testen") };
            let tip = t!(
                "Envoie un petit signal à chaque relais, qui répond en disant comment il vous a reçu.",
                "Sends a small signal to each repeater, which replies with how well it heard you.",
                "Stuurt een klein signaal naar elke repeater, die antwoordt hoe goed hij je hoorde."
            );
            if button(ui, &p, label, Look::Primary, online && !running && !relays.is_empty()).on_hover_text(tip).clicked() {
                self.test_links(relays.clone());
            }
        });

        // Liste sous la carte
        let rows = direct.len().max(1) as f32 * 56.0 + 8.0;
        let list = Rect::from_min_max(pos2(area.left(), area.bottom() - rows.min(area.height() * 0.36)), area.max);
        let rect = Rect::from_min_max(pos2(area.left(), head.bottom()), pos2(area.right(), list.top()));

        // Carte
        let spots: Vec<(usize, (f64, f64))> = direct.iter().enumerate().filter_map(|(i, r)| Some((i, self.position_of(&r.key?)?))).collect();
        let nodes = || self.live.iter().flat_map(|l| &l.nodes);
        let others: Vec<(Key, String, (f64, f64))> = nodes()
            .filter(|n| n.contact.kind == NodeKind::Repeater && !direct.iter().any(|r| r.key == Some(n.contact.key)))
            .filter_map(|n| Some((n.contact.key, n.contact.name.clone(), n.contact.position?)))
            .collect();
        let mut points: Vec<(f64, f64)> = spots.iter().map(|s| s.1).chain(me).collect();
        if points.is_empty() {
            points = others.iter().map(|o| o.2).collect();
        }
        let mut view = self.map_view.unwrap_or_else(|| View::fit(&points, rect.size()));
        let placing = self.placing || me.is_none();
        let ground = map::navigate(ui, rect, &mut view, true);
        let painter = ui.painter().with_clip_rect(rect);
        self.tiles.draw(&painter, rect, &view, &p, ui.visuals().dark_mode);

        let (mut open, mut test) = (None, None);
        for (key, name, at) in &others {
            let at = view.project(rect, *at);
            if !rect.contains(at) {
                continue;
            }
            painter.circle(at, 5.0, p.muted, Stroke::new(1.5, p.bg));
            let response = ui.interact(Rect::from_center_size(at, vec2(18.0, 18.0)), ui.scope_id().with(("other", key)), Sense::click());
            if !placing
                && finish(ui, &p, response, Rect::from_center_size(at, vec2(18.0, 18.0)), name, true)
                    .on_hover_text(tf!("{name}\nJoignable en passant par d'autres relais", "{name}\nReachable through other repeaters", "{name}\nBereikbaar via andere repeaters"))
                    .clicked()
            {
                open = Some(*key);
            }
        }
        let here = me.map(|me| view.project(rect, me));
        if let Some(me) = here {
            let mut lower = 0;
            for (i, at) in &spots {
                let at = view.project(rect, *at);
                lower += if at.y > me.y { 1 } else { -1 };
                self.link(&painter, me, at, &direct[*i], states[*i]);
            }
            us(&painter, &p, me, t!("Vous", "You", "Jij"), lower > 0);
        }
        for (i, at) in &spots {
            let at = view.project(rect, *at);
            if !rect.contains(at) {
                continue;
            }
            let relay = &direct[*i];
            marker(&painter, &p, at, relay.kind, &relay.name, here.is_some_and(|me| me.y > at.y));
            let spot = Rect::from_center_size(at, vec2(34.0, 34.0));
            let response = ui.interact(spot, ui.scope_id().with(("relay", i)), Sense::click());
            if !placing && finish(ui, &p, response, spot, &relay.name, true).on_hover_text(t!("Ouvrir sa fiche", "Open its page", "Pagina openen")).clicked() {
                open = relay.key;
            }
        }
        if placing {
            let text = t!(
                "Cliquez à l'endroit où se trouve votre module pour voir vos liaisons. Cette position reste sur cet ordinateur.",
                "Click where your module is to see your links. This position stays on this computer.",
                "Klik waar je module staat om je verbindingen te zien. Deze positie blijft op deze computer."
            );
            let text = ui.painter().layout(text.into(), medium(13.0), p.on_accent, rect.width() - 110.0);
            let card = Rect::from_min_size(rect.min + vec2(12.0, 12.0), text.size() + vec2(24.0, 18.0));
            ui.painter().rect_filled(card, 10.0, p.accent);
            ui.painter().galley(card.min + vec2(12.0, 9.0), text, p.on_accent);
            if ground.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
            }
        }
        let again = map::controls(ui, &p, rect, &mut view, self.tiles.offline());
        self.map_view = (!again).then_some(view);
        if placing {
            if let Some(at) = ground.interact_pointer_pos().filter(|_| ground.clicked()) {
                let place = view.unproject(rect, at);
                if let Some(history) = self.history() {
                    history.place = Some(place);
                }
                (self.placing, self.map_view) = (false, None);
                self.touch();
            }
        } else if !self.tiles.offline() {
            let spot = Rect::from_min_size(rect.left_bottom() + vec2(12.0, -42.0), vec2(170.0, 30.0));
            let response = ui.interact(spot, ui.scope_id().with("place"), Sense::click());
            ui.painter().rect(spot, 9.0, if response.hovered() { p.hover } else { p.bg }, Stroke::new(1.0, p.line), egui::StrokeKind::Inside);
            ui.painter().text(spot.center(), Align2::CENTER_CENTER, t!("Déplacer mon module", "Move my module", "Mijn module verplaatsen"), medium(12.5), p.ink);
            if finish(ui, &p, response, spot, t!("Déplacer mon module", "Move my module", "Mijn module verplaatsen"), true).clicked() {
                self.placing = true;
            }
        }

        // Liaisons, une par ligne
        ui.painter().rect_filled(list, 0.0, p.bg);
        ui.painter().hline(list.x_range(), list.top(), Stroke::new(1.0, p.line));
        ui.scope_builder(UiBuilder::new().id_salt("links").max_rect(list), |ui| {
            ui.set_clip_rect(list);
            ScrollArea::vertical().id_salt("links-list").auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.add_space(4.0);
                if direct.is_empty() {
                    ui.horizontal(|ui| {
                        ui.add_space(28.0);
                        ui.label(
                            RichText::new(t!(
                                "Les relais apparaissent ici dès que votre module les capte.",
                                "Repeaters appear here as soon as your module hears them.",
                                "Repeaters verschijnen hier zodra je module ze hoort."
                            ))
                            .color(p.muted),
                        );
                    });
                }
                for (relay, hears) in direct.iter().zip(&states) {
                    let wide = list.width();
                    // Place de droite à gauche : le bouton, les deux sens, puis le nom.
                    let tags = wide >= 520.0;
                    let action = Rect::from_min_size(pos2(list.right() - 28.0 - 88.0, 0.0), vec2(88.0, 32.0));
                    let half = (wide * 0.46).min(340.0).min(wide - 28.0 - 88.0 - if tags { 204.0 } else { 176.0 });
                    let name = ui.painter().layout(relay.name.clone(), medium(14.0), p.ink, half - 36.0);
                    let hidden = relay.key.and_then(|k| self.position_of(&k)).is_none();
                    let height = (name.size().y + if hidden { 17.0 } else { 0.0 }).max(38.0) + 16.0;
                    let (spot, _) = ui.allocate_exact_size(vec2(wide, height), Sense::hover());
                    let response = ui.interact(spot, ui.scope_id().with(("link", &relay.name)), if relay.key.is_some() { Sense::click() } else { Sense::hover() });
                    if relay.key.is_some() && response.hovered() {
                        ui.painter().rect_filled(spot.shrink2(vec2(12.0, 2.0)), 9.0, p.hover);
                    }
                    let top = spot.center().y - (name.size().y + if hidden { 17.0 } else { 0.0 }) / 2.0;
                    let below = top + name.size().y + 2.0;
                    ui.painter().galley(pos2(spot.left() + 28.0, top), name, p.ink);
                    if hidden {
                        ui.painter().text(pos2(spot.left() + 28.0, below), Align2::LEFT_TOP, t!("Position non partagée", "Position not shared", "Positie niet gedeeld"), regular(12.0), p.muted);
                    }
                    let busy = relay.key.is_some_and(|k| self.testing(&k));
                    let there = if busy { t!("en cours…", "testing…", "bezig…").into() } else { hears_text(*hears).to_lowercase() };
                    let blue = match hears {
                        _ if busy => p.muted,
                        Hears::Yes(_) => p.sent,
                        Hears::No => p.bad,
                        Hears::Unknown => p.muted,
                    };
                    let here = quality(relay.signal.rssi, relay.signal.snr).to_lowercase();
                    for (dy, label, text, color) in [
                        (-9.0, "RX", tf!("Réception : {here}", "Reception: {here}", "Ontvangst: {here}"), p.accent),
                        (10.0, "TX", tf!("Émission : {there}", "Transmission: {there}", "Uitzending: {there}"), blue),
                    ] {
                        let at = pos2(spot.left() + half, spot.center().y + dy);
                        if tags {
                            ui.painter().text(at, Align2::LEFT_CENTER, label, bold(12.0), color);
                        }
                        ui.painter().text(at + vec2(if tags { 26.0 } else { 0.0 }, 0.0), Align2::LEFT_CENTER, text, regular(13.0), p.ink);
                    }
                    let label = tf!("{}, réception : {here}, émission : {there}", "{}, reception: {here}, transmission: {there}", "{}, ontvangst: {here}, uitzending: {there}", relay.name);
                    if finish(ui, &p, response, spot.shrink2(vec2(12.0, 2.0)), &label, relay.key.is_some()).clicked() {
                        open = relay.key;
                    }
                    if !testable(relay) {
                        continue;
                    }
                    // Après la ligne, pour que le clic sur le bouton n'ouvre pas la fiche.
                    let action = action.translate(vec2(0.0, spot.center().y - action.height() / 2.0));
                    let now_testing = self.probe.as_ref().is_some_and(|t| Some(t.key) == relay.key);
                    if now_testing {
                        let time = ui.input(|i| i.time) as f32;
                        theme::mark(ui.painter(), &p, action.center(), theme::Mark::Waiting, time);
                        ui.ctx().request_repaint_after(Duration::from_millis(33));
                        let wait = ui.interact(action, ui.scope_id().with(("testing", &relay.name)), Sense::click());
                        wait.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, t!("Test en cours", "Testing", "Test bezig")));
                        continue;
                    }
                    let id = ui.scope_id().with(("test", &relay.name));
                    let ready = online && !running;
                    let response = theme::small_button(
                        ui,
                        &p,
                        action,
                        id,
                        if busy { t!("En attente", "Waiting", "Wacht") } else { t!("Tester", "Test", "Testen") },
                        &tf!("Tester {}", "Test {}", "{} testen", relay.name),
                        ready,
                    );
                    let tip = if running {
                        one_at_a_time()
                    } else {
                        t!(
                            "Envoie un petit signal à ce relais, qui répond en disant comment il vous a reçu.",
                            "Sends a small signal to this repeater, which replies with how well it heard you.",
                            "Stuurt een klein signaal naar deze repeater, die antwoordt hoe goed hij je hoorde."
                        )
                    };
                    if response.on_hover_text(tip).clicked() && ready {
                        test = relay.key;
                    }
                }
            });
        });
        if let Some(key) = test {
            self.test_links(vec![key]);
        }
        if let Some(key) = open {
            self.pane = Pane::Node(key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Route;

    fn repeater(first: u8, second: u8) -> Node {
        let mut key = [0; 32];
        (key[0], key[1]) = (first, second);
        Node {
            contact: Contact { key, name: format!("R{second}"), kind: NodeKind::Repeater, hops: Some(0), updated_at: now(), favourite: false, advert_at: 0, position: None, body: vec![] },
            saved: true,
            fresh: true,
        }
    }

    fn sent_through(relays: &[&str]) -> History {
        let route = Route { relays: relays.iter().map(|r| r.to_string()).collect(), flood: true, snr: 3.0, rssi: -90 };
        let m = Message { id: 1, conv: "#Public".into(), status: Status::Sent, seen: now() as i64 - 60, routes: vec![route], ..Default::default() };
        History { messages: vec![m], ..Default::default() }
    }

    #[test]
    fn only_the_first_relay_of_an_echo_is_proven_to_hear_us() {
        let nodes = [repeater(0xaa, 1), repeater(0xbb, 2)];
        let h = sent_through(&["aa", "bb"]);
        let state = |i: usize| hears_us(&nodes[i].contact.key, &nodes, &[], &h, now() as i64);
        assert_eq!((state(0), state(1)), (Hears::Yes(None), Hears::Unknown));
    }

    #[test]
    fn relays_that_look_alike_prove_nothing() {
        let nodes = [repeater(0xaa, 1), repeater(0xaa, 2)];
        assert_eq!(hears_us(&nodes[0].contact.key, &nodes, &[], &sent_through(&["aa"]), now() as i64), Hears::Unknown);
    }

    #[test]
    fn the_latest_evidence_wins() {
        let nodes = [repeater(0xaa, 1)];
        let key = nodes[0].contact.key;
        let mut h = sent_through(&["aa"]);
        let t = now() as i64;
        h.tests.insert(hex(&key), LinkTest { at: t, snr: None });
        assert_eq!(hears_us(&key, &nodes, &[], &h, t), Hears::No);
        h.tests.insert(hex(&key), LinkTest { at: t - 600, snr: None });
        assert_eq!(hears_us(&key, &nodes, &[], &h, t), Hears::Yes(None));
        h.tests.insert(hex(&key), LinkTest { at: t, snr: Some(6.0) });
        assert_eq!(hears_us(&key, &nodes, &[], &h, t), Hears::Yes(Some(6.0)));
    }
}
