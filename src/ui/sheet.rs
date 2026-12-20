//! Fiche ouverte en cliquant sur un nom ou sur une étape d'un message.

use super::detail::{candidates, signal_text};
use super::*;
use crate::card;
use crate::store::{History, Saved, Station};

/// De qui parle-t-on ? Un message n'en dit jamais plus que cela.
#[derive(Clone, Debug, PartialEq)]
pub enum Who {
    /// Un canal ne transmet que le nom de l'expéditeur.
    Name(String),
    /// Un message ne porte que le début de la clé de ses relais.
    Hop(String),
    Key(Key),
}

/// Au-delà, une annonce entendue ne dit plus grand-chose.
const KEEP_FOR: i64 = 30 * 86_400;
const KEEP: usize = 1_000;

enum Next {
    Stay,
    Back,
    Close,
    See(Who),
    Write(Key),
    Add(String),
    Open(Key),
}

impl Saved {
    /// Sans chemin ni date d'annonce : le module les apprendra de nouveau.
    pub fn contact(&self, key: &Key) -> Contact {
        Contact::by_hand(key, NodeKind::from_byte(self.kind), &self.name, self.position, now()).favoured(self.favourite)
    }
}

impl Station {
    fn contact(&self, key: &Key) -> Contact {
        Contact::by_hand(key, NodeKind::from_byte(self.kind), &self.name, self.position, self.seen as u32).announced(self.advert_at)
    }
}

/// Ceux qui portent ce nom. Une personne passe avant un relais homonyme.
fn namesakes<'a>(nodes: &'a [Node], name: &str) -> Vec<&'a Node> {
    let all: Vec<&Node> = nodes.iter().filter(|n| !name.is_empty() && n.contact.name.trim() == name.trim()).collect();
    let people: Vec<&Node> = all.iter().copied().filter(|n| n.contact.kind == NodeKind::Chat).collect();
    if people.is_empty() {
        all
    } else {
        people
    }
}

impl App {
    /// Une annonce entendue donne la clé complète de son auteur, même si le module ne l'a pas gardé.
    pub(super) fn learn(&mut self, packet: &Packet) {
        let Some((card, at)) = card::announced(packet) else { return };
        let Some(me) = self.live.as_ref().and_then(|l| Some(l.me.as_ref()?.key)) else { return };
        let id = hex(&card.key);
        let Some(history) = self.history() else { return };
        // Chaque annonce arrive en plusieurs copies : une seule vérification suffit.
        let relays = (packet.flood || packet.relays.is_empty()).then(|| packet.relays.clone());
        let known = history.stations.get(&id).is_some_and(|s| s.advert_at >= at && s.name == card.name && (s.relays.is_some() || relays.is_none()));
        if card.key == me || card.name.is_empty() || known || !card::authentic(packet) {
            return;
        }
        let seen = now() as i64;
        let station = Station { name: card.name, kind: card.kind.unwrap_or(NodeKind::Unknown).byte(), position: card.position, advert_at: at, seen, relays };
        history.stations.insert(id, station);
        if history.stations.len() > KEEP {
            let oldest = history.stations.iter().min_by_key(|(_, s)| s.seen).map(|(id, _)| id.clone());
            oldest.and_then(|id| history.stations.remove(&id));
        }
        self.recall();
        self.touch();
    }

    /// Complète les voisins du module avec les stations dont nous avons retenu l'annonce.
    pub(super) fn recall(&mut self) {
        let Some(history) = self.history() else { return };
        history.stations.retain(|_, s| now() as i64 - s.seen < KEEP_FOR);
        let heard: Vec<Contact> = history.stations.iter().filter_map(|(id, s)| Some(s.contact(&card::key_from(id)?))).collect();
        let Some(live) = &mut self.live else { return };
        for contact in heard {
            match live.nodes.iter_mut().find(|n| n.contact.key == contact.key) {
                Some(node) if !node.saved && node.contact.advert_at < contact.advert_at => node.contact = contact,
                Some(_) => {}
                None => live.nodes.push(Node { contact, saved: false, fresh: false }),
            }
        }
    }

    /// Garde une copie des contacts du module, pour la sauvegarde et le nom des conversations.
    pub(super) fn remember_contacts(&mut self) {
        let Some(live) = &self.live else { return };
        let list = live
            .nodes
            .iter()
            .filter(|n| n.saved)
            .map(|Node { contact: c, .. }| (hex(&c.key), Saved { name: c.name.clone(), kind: c.kind.byte(), favourite: c.favourite, position: c.position, here: true }));
        let list = list.collect();
        if self.history().is_some_and(|h| h.remember(list)) {
            self.touch();
        }
    }

    pub(super) fn see(&mut self, who: Who) {
        self.sheet.push(who);
    }

    pub(super) fn sheet_window(&mut self, ctx: &egui::Context) {
        let Some(who) = self.sheet.last().cloned() else { return };
        let p = self.p;
        let screen = ctx.content_rect();
        let width = 460.0_f32.min(screen.width() - 96.0);
        let frame = egui::Frame::new().fill(p.bg).corner_radius(16.0).stroke(Stroke::new(1.0, p.line)).inner_margin(24.0);
        let mut next = Next::Stay;
        let modal = egui::Modal::new(egui::Id::unique("sheet")).frame(frame).backdrop_color(egui::Color32::from_black_alpha(110)).show(ctx, |ui| {
            ui.set_width(width);
            next = self.sheet_body(ui, &who, screen.height() - 190.0);
        });
        if modal.should_close() {
            next = Next::Back;
        }
        match next {
            Next::Stay => return,
            Next::See(who) => return self.see(who),
            // Le message d'où l'on vient réapparaît dessous.
            Next::Back => {
                self.sheet.pop();
                return;
            }
            Next::Close => {}
            Next::Write(key) => self.open_chat(direct_conv(&key)),
            Next::Add(text) => self.start_adding(text),
            Next::Open(key) => (self.tab, self.pane) = (Tab::Nodes, Pane::Node(key)),
        }
        self.sheet.clear();
        self.detail = None;
    }

    fn sheet_body(&self, ui: &mut Ui, who: &Who, height: f32) -> Next {
        let p = self.p;
        let (Some(live), Some(history)) = (&self.live, self.history_ref()) else { return Next::Close };
        let found = match who {
            Who::Name(name) => namesakes(&live.nodes, name),
            Who::Hop(hash) => candidates(&live.nodes, hash),
            Who::Key(key) => live.node(key).into_iter().collect(),
        };
        let one = if let [only] = found[..] { Some(only) } else { None };
        let mut next = Next::Stay;

        let (title, line, kind) = match (one, who) {
            (Some(n), _) => (n.contact.name.clone(), kind_long(n.contact.kind), n.contact.kind),
            (None, Who::Name(name)) if found.is_empty() => (name.clone(), t!("Clé publique pas encore connue", "Public key not known yet", "Publieke sleutel nog niet bekend"), NodeKind::Chat),
            (None, Who::Name(name)) => (name.clone(), t!("Plusieurs contacts portent ce nom", "Several contacts have this name", "Meerdere contacten hebben deze naam"), NodeKind::Chat),
            (None, _) if found.is_empty() => {
                (t!("Relais inconnu", "Unknown repeater", "Onbekende repeater").into(), t!("Il n'a pas encore de nom ici", "It has no name here yet", "Heeft hier nog geen naam"), NodeKind::Repeater)
            }
            (None, _) => (
                t!("Relais à confirmer", "Uncertain repeater", "Onzekere repeater").into(),
                t!("Plusieurs relais correspondent", "Several repeaters match", "Meerdere repeaters passen"),
                NodeKind::Repeater,
            ),
        };
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(48.0, 48.0), Sense::hover());
            avatar(ui.painter(), &p, rect.center(), 24.0, Glyph::Node(kind), false);
            ui.add_space(4.0);
            ui.vertical(|ui| {
                ui.add_space(3.0);
                ui.spacing_mut().item_spacing.y = 2.0;
                let title = if title.is_empty() { t!("Sans nom", "No name", "Geen naam") } else { title.as_str() };
                ui.add(egui::Label::new(RichText::new(title).font(bold(18.0))).wrap());
                ui.label(RichText::new(line).color(p.muted).size(13.5));
            });
        });
        ui.add_space(10.0);

        ScrollArea::vertical().id_salt("sheet-body").max_height(height).show(ui, |ui| {
            ui.set_width(ui.available_width() - 12.0);
            match one {
                Some(node) => self.station_facts(ui, node),
                None => {
                    for node in &found {
                        if choice(ui, &p, node) {
                            next = Next::See(Who::Key(node.contact.key));
                        }
                    }
                    if let (true, Who::Hop(hash)) = (found.is_empty(), who) {
                        fact(ui, &p, t!("Début de sa clé", "Start of its key", "Begin van de sleutel"), hash);
                        if let Some(heard) = history.direct.get(hash) {
                            fact(ui, &p, t!("Réception (RX)", "Reception (RX)", "Ontvangst (RX)"), &signal_text(heard.rssi, heard.snr));
                        }
                    }
                }
            }
            match who {
                Who::Name(name) => activity(ui, &p, history, name),
                Who::Hop(hash) => {
                    let count = history.messages.iter().filter(|m| m.routes.iter().any(|r| r.relays.contains(hash))).count();
                    fact(ui, &p, t!("Messages passés par lui", "Messages through it", "Berichten via deze repeater"), &count.to_string());
                }
                Who::Key(_) => {}
            }
            if let Some(text) = caution(who, found.len()) {
                ui.add_space(10.0);
                ui.add(egui::Label::new(RichText::new(text).color(p.muted).size(13.0)).wrap());
            }
        });
        ui.add_space(14.0);

        ui.horizontal_wrapped(|ui| {
            let online = self.online();
            match one {
                Some(n) if !n.saved => {
                    if button(ui, &p, t!("Ajouter aux contacts", "Add to contacts", "Toevoegen aan contacten"), Look::Primary, online).clicked() {
                        // La confirmation reprend le nom et le type de son annonce.
                        next = Next::Add(hex(&n.contact.key));
                    }
                }
                Some(n) if n.contact.kind == NodeKind::Chat && button(ui, &p, t!("Écrire un message", "Write a message", "Schrijf een bericht"), Look::Primary, true).clicked() => {
                    next = Next::Write(n.contact.key);
                }
                None if found.is_empty()
                    && matches!(who, Who::Name(_))
                    && button(ui, &p, t!("Ajouter avec son lien", "Add with their link", "Toevoegen met een link"), Look::Primary, online).clicked() =>
                {
                    next = Next::Add(String::new());
                }
                _ => {}
            }
            if let Some(n) = one {
                if button(ui, &p, t!("Fiche complète", "Full page", "Volledige pagina"), Look::Quiet, true).clicked() {
                    next = Next::Open(n.contact.key);
                }
            }
            let nested = self.sheet.len() > 1 || self.detail.is_some();
            if button(ui, &p, if nested { t!("Retour", "Back", "Terug") } else { t!("Fermer", "Close", "Sluiten") }, Look::Quiet, true).clicked() {
                next = Next::Back;
            }
        });
        next
    }

    fn station_facts(&self, ui: &mut Ui, node: &Node) {
        let p = self.p;
        let c = &node.contact;
        fact(ui, &p, t!("Dans vos contacts", "In your contacts", "In je contacten"), if node.saved { t!("Oui", "Yes", "Ja") } else { t!("Non", "No", "Nee") });
        fact(ui, &p, t!("Dernière annonce", "Last advert", "Laatste aankondiging"), &last_advert(c));
        if let Some(n) = c.hops {
            fact(ui, &p, t!("Chemin", "Path", "Pad"), &path_text(Some(n)));
        }
        let direct = self.direct_relays();
        if let Some(relay) = direct.iter().find(|r| r.key == Some(c.key)) {
            fact(ui, &p, t!("Réception (RX)", "Reception (RX)", "Ontvangst (RX)"), &signal_text(relay.signal.rssi, relay.signal.snr));
            if links::testable(relay) {
                fact(ui, &p, t!("Émission (TX)", "Transmission (TX)", "Uitzending (TX)"), &links::hears_text(self.hears(&c.key, &direct)));
            }
        }
        if let Some(km) = self.my_position().zip(c.position).map(|(a, b)| distance_km(a, b)) {
            fact(ui, &p, "Distance", &distance_text(km));
        }
        fact(ui, &p, t!("Clé publique", "Public key", "Publieke sleutel"), &grouped(&c.key));
    }
}

/// Ce que cette personne a écrit dans les canaux, d'après son nom.
fn activity(ui: &mut Ui, p: &Palette, history: &History, name: &str) {
    let theirs: Vec<&Message> = history.messages.iter().filter(|m| m.author.as_deref() == Some(name)).collect();
    let Some(last) = theirs.last() else { return };
    fact(ui, p, t!("Messages reçus", "Messages received", "Ontvangen berichten"), &theirs.len().to_string());
    let seen = last.seen.min(shown_at(last));
    fact(ui, p, t!("Dernier message", "Last message", "Laatste bericht"), &ago_text(seen));
}

/// Dire franchement ce que le nom ou le début de clé ne prouve pas.
fn caution(who: &Who, found: usize) -> Option<&'static str> {
    match (who, found) {
        (Who::Name(_), 0) => Some(t!(
            "Un message de canal ne contient que le nom. La clé arrive avec l'annonce de cette personne : dès que votre module l'entendra, vous pourrez l'ajouter d'ici.",
            "A channel message only contains the name. The key comes with this person's advert: as soon as your module hears it, you can add them from here.",
            "Een kanaalbericht bevat alleen de naam. De sleutel komt met de aankondiging van deze persoon: zodra je module die hoort, kun je de persoon hier toevoegen."
        )),
        (Who::Name(_), _) => Some(t!(
            "Un message de canal ne contient que le nom. Cette clé vient d'une annonce qui porte le même nom, mais rien ne prouve que c'est la même personne.",
            "A channel message only contains the name. This key comes from an advert with the same name, but nothing proves it is the same person.",
            "Een kanaalbericht bevat alleen de naam. Deze sleutel komt uit een aankondiging met dezelfde naam, maar niets bewijst dat het dezelfde persoon is."
        )),
        (Who::Hop(_), 0) => Some(t!(
            "Un message ne porte que le début de la clé des relais. Celui-ci aura un nom dès que votre module aura entendu son annonce.",
            "A message only carries the start of each repeater's key. This one will have a name as soon as your module has heard its advert.",
            "Een bericht bevat alleen het begin van de sleutel van elke repeater. Deze krijgt een naam zodra je module zijn aankondiging heeft gehoord."
        )),
        (Who::Hop(_), 1) => None,
        (Who::Hop(_), _) => Some(t!(
            "Un message ne porte que le début de la clé des relais. Ceux-ci commencent de la même façon : le message est passé par l'un d'eux.",
            "A message only carries the start of each repeater's key. These start the same way: the message went through one of them.",
            "Een bericht bevat alleen het begin van de sleutel van elke repeater. Deze beginnen hetzelfde: het bericht ging via een ervan."
        )),
        (Who::Key(_), _) => None,
    }
}

fn choice(ui: &mut Ui, p: &Palette, node: &Node) -> bool {
    let c = &node.contact;
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::click());
    ui.painter().rect_filled(rect, 10.0, if response.hovered() { p.tint } else { p.soft });
    avatar(ui.painter(), p, rect.left_center() + vec2(28.0, 0.0), 15.0, Glyph::Node(c.kind), false);
    let name = if c.name.is_empty() { t!("Sans nom", "No name", "Geen naam") } else { &c.name };
    ui.painter().text(rect.left_center() + vec2(54.0, -9.0), Align2::LEFT_CENTER, name, medium(14.0), p.ink);
    ui.painter().text(rect.left_center() + vec2(54.0, 10.0), Align2::LEFT_CENTER, format!("{} · {}", hops_text(c.hops), grouped(&c.key)[..17].to_owned()), regular(12.0), p.muted);
    theme::chevron(ui.painter(), rect.right_center() - vec2(18.0, 0.0), p.muted);
    finish(ui, p, response, rect, name, true).clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(first: u8, name: &str, kind: NodeKind) -> Node {
        Node { contact: Contact::by_hand(&[first; 32], kind, name, None, now()), saved: true, fresh: true }
    }

    #[test]
    fn a_name_points_to_people_before_repeaters_and_never_guesses() {
        let nodes = [named(1, "Luc", NodeKind::Repeater), named(2, "Luc", NodeKind::Chat), named(3, "Lucas", NodeKind::Chat), named(4, "", NodeKind::Chat), named(5, "Cointe", NodeKind::Repeater)];
        let keys = |name: &str| namesakes(&nodes, name).iter().map(|n| n.contact.key[0]).collect::<Vec<_>>();
        assert_eq!((keys("Luc"), keys("Lu"), keys(""), keys("Cointe")), (vec![2], vec![], vec![], vec![5]));
    }
}
