//! Ajout d'un contact à partir d'un lien ou d'une clé : on colle, on vérifie, on confirme.

use super::*;
use crate::card::{self, Card, Problem, NAME_LIMIT};

pub struct Adding {
    text: String,
    /// Ce qui a été compris, en attente de confirmation.
    found: Option<Card>,
    name: String,
    kind: NodeKind,
    focus: bool,
}

fn explain(problem: Problem) -> String {
    match problem {
        Problem::NoKey => t!(
            "Il n'y a pas de clé publique dans ce texte. C'est une suite de 64 lettres et chiffres.",
            "There is no public key in this text. It is a run of 64 letters and digits.",
            "Er staat geen publieke sleutel in deze tekst. Dat is een reeks van 64 letters en cijfers."
        )
        .into(),
        Problem::Short(1) => t!(
            "La clé publique est incomplète : il manque 1 caractère sur 64.",
            "The public key is incomplete: 1 of its 64 characters is missing.",
            "De publieke sleutel is onvolledig: er ontbreekt 1 van de 64 tekens."
        )
        .into(),
        Problem::Short(n) => tf!(
            "La clé publique est incomplète : il manque {n} caractères sur 64.",
            "The public key is incomplete: {n} of its 64 characters are missing.",
            "De publieke sleutel is onvolledig: er ontbreken {n} van de 64 tekens."
        ),
        Problem::Long => t!(
            "La clé publique est trop longue. Elle doit faire 64 caractères.",
            "The public key is too long. It should be 64 characters.",
            "De publieke sleutel is te lang. Hij moet 64 tekens tellen."
        )
        .into(),
        Problem::Channel => t!("Ce lien est celui d'un canal, pas d'un contact.", "This link is for a channel, not a contact.", "Deze link is van een kanaal, niet van een contact.").into(),
        // Seule la lecture d'un canal le signale ; on le dit tout de même simplement.
        Problem::Contact => t!("Ce lien est celui d'un contact.", "This link is for a contact.", "Deze link is van een contact.").into(),
    }
}

impl App {
    pub(super) fn start_adding(&mut self, text: String) {
        let mut adding = Adding { text, found: None, name: String::new(), kind: NodeKind::Chat, focus: true };
        adding.understand(self.live.as_ref());
        self.adding = Some(adding);
    }

    /// Le module a bien pris le contact : on montre sa fiche.
    pub(super) fn show_added(&mut self, contact: &Contact) {
        if self.added.take_if(|key| *key == contact.key).is_some() {
            self.say(tf!("{} est enregistré dans votre module.", "{} is saved on your module.", "{} is opgeslagen in je module.", contact.name));
            self.search.clear();
            (self.tab, self.filter, self.pane) = (Tab::Nodes, Filter::All, Pane::Node(contact.key));
        }
    }

    pub(super) fn add_window(&mut self, ctx: &egui::Context) {
        let Some(mut adding) = self.adding.take() else { return };
        let p = self.p;
        let width = 440.0_f32.min(ctx.content_rect().width() - 96.0);
        let frame = egui::Frame::new().fill(p.bg).corner_radius(16.0).stroke(Stroke::new(1.0, p.line)).inner_margin(24.0);
        let mut next = Next::Stay;
        let modal = egui::Modal::new(egui::Id::unique("add-contact")).frame(frame).backdrop_color(egui::Color32::from_black_alpha(110)).show(ctx, |ui| {
            ui.set_width(width);
            next = match adding.found.clone() {
                Some(found) => self.confirm(ui, &mut adding, &found),
                None => self.paste(ui, &mut adding),
            };
        });
        if modal.should_close() {
            return;
        }
        match next {
            Next::Stay => self.adding = Some(adding),
            Next::Close => {}
            Next::Open(key) => (self.tab, self.pane) = (Tab::Nodes, Pane::Node(key)),
            Next::Channel(text) => self.joining = Some(super::channels::Joining::new(super::channels::Way::Join, text)),
            Next::Several(text) => self.start_bulk_add(&text),
            Next::Save(contact) => {
                self.added = Some(contact.key);
                self.send(Command::SaveContact(contact));
            }
        }
    }

    fn paste(&self, ui: &mut Ui, adding: &mut Adding) -> Next {
        let p = self.p;
        ui.label(RichText::new(t!("Ajouter un contact", "Add a contact", "Een contact toevoegen")).font(bold(18.0)));
        let help = t!(
            "Collez le lien MeshCore ou la clé publique que l'on vous a donnés. Un morceau du lien suffit s'il contient toute la clé. Plusieurs liens collés d'un coup s'ajoutent ensemble.",
            "Paste the MeshCore link or public key you were given. Part of the link is enough if it contains the whole key. Several links pasted at once are added together.",
            "Plak de MeshCore-link of de publieke sleutel die je gekregen hebt. Een stuk van de link volstaat als de hele sleutel erin staat. Meerdere links tegelijk geplakt worden samen toegevoegd."
        );
        ui.add(egui::Label::new(RichText::new(help).color(p.muted).size(13.5)).wrap());
        ui.add_space(8.0);
        let edit = TextEdit::multiline(&mut adding.text)
            .hint_text(RichText::new("meshcore://contact/add?name=…&public_key=…").color(p.muted))
            .desired_rows(4)
            .desired_width(f32::INFINITY)
            .margin(vec2(12.0, 10.0));
        let field = ui.add(edit);
        if std::mem::take(&mut adding.focus) {
            field.request_focus();
        }
        let mut next = Next::Stay;
        if field.changed() {
            if card::read_links(&adding.text).len() > 1 {
                next = Next::Several(adding.text.clone());
            } else {
                adding.understand(self.live.as_ref());
            }
        }
        let mut channel = false;
        if !adding.text.trim().is_empty() {
            if let Err(problem) = card::read(&adding.text) {
                ui.add(egui::Label::new(RichText::new(explain(problem)).color(p.warn).size(13.5)).wrap());
                channel = problem == Problem::Channel && card::read_channel(&adding.text).is_ok();
            }
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if channel && button(ui, &p, t!("Ajouter ce canal", "Add this channel", "Dit kanaal toevoegen"), Look::Primary, true).clicked() {
                next = Next::Channel(adding.text.clone());
            }
            if button(ui, &p, t!("Coller", "Paste", "Plakken"), if channel { Look::Quiet } else { Look::Primary }, true).clicked() {
                // Remplace ce qui s'y trouvait, au lieu de s'y ajouter.
                adding.text.clear();
                field.request_focus();
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestPaste);
            }
            if button(ui, &p, t!("Annuler", "Cancel", "Annuleren"), Look::Quiet, true).clicked() {
                next = Next::Close;
            }
        });
        next
    }

    fn confirm(&self, ui: &mut Ui, adding: &mut Adding, found: &Card) -> Next {
        let p = self.p;
        let Some(live) = &self.live else { return Next::Close };
        let known = live.node(&found.key);
        let mine = live.me.as_ref().is_some_and(|me| me.key == found.key);
        let saved = known.filter(|n| n.saved);
        let title = match saved {
            _ if mine => t!("C'est votre propre module", "This is your own module", "Dit is je eigen module"),
            Some(_) => t!("Déjà dans vos contacts", "Already in your contacts", "Al in je contacten"),
            None => t!("Ajouter ce contact ?", "Add this contact?", "Dit contact toevoegen?"),
        };
        ui.label(RichText::new(title).font(bold(18.0)));
        ui.add_space(8.0);

        let kind = saved.map_or(adding.kind, |n| n.contact.kind);
        let too_long = adding.name.trim().len().saturating_sub(NAME_LIMIT);
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::hover());
            avatar(ui.painter(), &p, rect.center(), 22.0, Glyph::Node(kind), false);
            match saved {
                _ if mine => ui.label(RichText::new(live.title()).font(medium(16.0))),
                Some(node) => ui.label(RichText::new(if node.contact.name.is_empty() { t!("Sans nom", "No name", "Geen naam") } else { &node.contact.name }).font(medium(16.0))),
                None => {
                    let edit = TextEdit::singleline(&mut adding.name).hint_text(RichText::new(t!("Donnez-lui un nom", "Give it a name", "Geef een naam")).color(p.muted));
                    let field = ui.add(edit.font(medium(16.0)).margin(vec2(12.0, 9.0)).desired_width(f32::INFINITY));
                    if adding.name.is_empty() && std::mem::take(&mut adding.focus) {
                        field.request_focus();
                    }
                    field
                }
            }
        });
        let asking = !mine && saved.is_none();
        if asking && too_long > 0 {
            let text = t!(
                "Ce nom est trop long pour le module. Raccourcissez-le un peu.",
                "This name is too long for the module. Shorten it a little.",
                "Deze naam is te lang voor de module. Maak hem wat korter."
            );
            ui.label(RichText::new(text).color(p.warn).size(13.0));
        }
        if asking {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                for choice in [NodeKind::Chat, NodeKind::Repeater, NodeKind::Room, NodeKind::Sensor] {
                    if chip(ui, &p, kind_name(choice), adding.kind == choice) {
                        adding.kind = choice;
                    }
                }
            });
        }
        ui.add_space(6.0);
        ui.label(RichText::new(t!("Clé publique", "Public key", "Publieke sleutel")).color(p.muted).size(13.0));
        ui.add_space(-4.0);
        ui.add(egui::Label::new(RichText::new(grouped(&found.key)).size(13.0)).wrap());
        if asking && adding.kind == NodeKind::Chat {
            ui.add_space(4.0);
            let text = t!(
                "Pour recevoir vos messages, cette personne doit aussi avoir votre module dans ses contacts.",
                "To receive your messages, this person must also have your module in their contacts.",
                "Om je berichten te ontvangen moet deze persoon ook jouw module in de contacten hebben."
            );
            ui.add(egui::Label::new(RichText::new(text).color(p.muted).size(13.0)).wrap());
        }
        ui.add_space(10.0);

        let mut next = Next::Stay;
        ui.horizontal(|ui| {
            if asking {
                let ready = self.online() && too_long == 0 && !adding.name.trim().is_empty();
                if button(ui, &p, t!("Ajouter aux contacts", "Add to contacts", "Toevoegen aan contacten"), Look::Primary, ready).clicked() {
                    // Déjà entendu : sa fiche connaît aussi sa position et son chemin.
                    next = Next::Save(match known {
                        Some(node) => node.contact.clone().relabelled(adding.name.trim(), adding.kind),
                        None => found.contact(adding.name.trim(), adding.kind, now()),
                    });
                }
            } else if saved.is_some() && button(ui, &p, t!("Ouvrir sa fiche", "Open its page", "Pagina openen"), Look::Primary, true).clicked() {
                next = Next::Open(found.key);
            }
            if button(ui, &p, t!("Retour", "Back", "Terug"), Look::Quiet, true).clicked() {
                (adding.found, adding.focus) = (None, true);
                adding.text.clear();
            }
            if button(ui, &p, t!("Annuler", "Cancel", "Annuleren"), Look::Link, true).clicked() {
                next = Next::Close;
            }
        });
        next
    }
}

enum Next {
    Stay,
    Close,
    Open(Key),
    /// Un lien de canal collé ici : on passe à l'ajout d'un canal.
    Channel(String),
    /// Plusieurs liens collés d'un coup : on passe à l'ajout groupé.
    Several(String),
    Save(Contact),
}

impl Adding {
    /// Dès que le texte donne une clé complète, on passe à la confirmation.
    fn understand(&mut self, live: Option<&Live>) {
        let Ok(card) = card::read(&self.text) else { return };
        let known = live.and_then(|l| l.node(&card.key));
        self.name = if card.name.is_empty() { known.map(|n| n.contact.name.clone()).unwrap_or_default() } else { card.name.clone() };
        self.kind = card.kind.or(known.map(|n| n.contact.kind)).filter(|k| *k != NodeKind::Unknown).unwrap_or(NodeKind::Chat);
        self.focus = true;
        self.found = Some(card);
    }
}

pub(super) fn chip(ui: &mut Ui, p: &Palette, label: &str, on: bool) -> bool {
    let color = if on { p.accent } else { p.muted };
    let text = ui.painter().layout_no_wrap(label.to_owned(), medium(13.0), color);
    let (rect, response) = ui.allocate_exact_size(text.size() + vec2(22.0, 12.0), Sense::click());
    ui.painter().rect_filled(rect, 8.0, if on || response.hovered() { p.tint } else { p.soft });
    ui.painter().galley(rect.center() - text.size() / 2.0, text, color);
    finish(ui, p, response, rect, label, true).clicked()
}
