//! Plusieurs canaux ou contacts d'un coup : en ajouter en collant une liste de liens, ou en supprimer après une seule confirmation.
//! Le module les traite l'un après l'autre ; un refus arrête la suite.

use super::backup::Put;
use super::channels::Gone;
use super::*;
use crate::card::{self, Link, NAME_LIMIT};

/// Une demande faite au module.
#[derive(Clone)]
pub enum Job {
    Put(Put),
    Gone(Gone),
}

impl Job {
    fn command(&self) -> Command {
        match self {
            Job::Put(put) => put.command(),
            Job::Gone(Gone::Channel { index, .. }) => Command::SetChannel { index: *index, name: String::new(), secret: [0; 16] },
            Job::Gone(Gone::Contact { key, .. }) => Command::RemoveContact(*key),
        }
    }
}

/// Une ligne de la liste montrée avant de confirmer.
pub struct Line {
    name: String,
    glyph: Glyph,
    /// Pourquoi cette ligne est laissée de côté.
    note: Option<&'static str>,
    job: Option<Job>,
}

pub enum Stage {
    Confirm,
    /// Le dernier est celui que le module est en train de traiter.
    Running {
        left: Vec<Job>,
        total: usize,
    },
    Done {
        text: String,
    },
}

pub struct Bulk {
    pub adding: bool,
    lines: Vec<Line>,
    /// Liens collés qui n'ont pas pu être lus.
    unreadable: usize,
    pub stage: Stage,
}

/// « 2 canaux et 1 contact », selon ce qu'il y a.
fn things(channels: usize, contacts: usize) -> String {
    let channels_text = match channels {
        1 => t!("1 canal", "1 channel", "1 kanaal").to_owned(),
        n => tf!("{n} canaux", "{n} channels", "{n} kanalen"),
    };
    let contacts_text = match contacts {
        1 => t!("1 contact", "1 contact", "1 contact").to_owned(),
        n => tf!("{n} contacts", "{n} contacts", "{n} contacten"),
    };
    match (channels, contacts) {
        (_, 0) => channels_text,
        (0, _) => contacts_text,
        _ => tf!("{channels_text} et {contacts_text}", "{channels_text} and {contacts_text}", "{channels_text} en {contacts_text}"),
    }
}

impl Bulk {
    fn jobs(&self) -> Vec<Job> {
        self.lines.iter().filter_map(|l| l.job.clone()).collect()
    }

    fn counted(&self) -> String {
        let jobs = self.jobs();
        let channels = jobs.iter().filter(|j| matches!(j, Job::Put(Put::Channel { .. }) | Job::Gone(Gone::Channel { .. }))).count();
        things(channels, jobs.len() - channels)
    }
}

impl App {
    /// Liste des liens collés, avec ce qui sera fait de chacun.
    pub(super) fn start_bulk_add(&mut self, text: &str) {
        let Some(live) = &self.live else { return };
        let links = card::read_links(text);
        let unreadable = links.iter().filter(|l| l.is_err()).count();
        let me = live.me.as_ref().map(|m| m.key);
        let mut names: Vec<String> = live.channels.iter().map(|c| c.1.clone()).collect();
        let mut slots = self.free_slots().into_iter();
        let (mut keys, mut secrets) = (vec![], vec![]);
        let mut lines = vec![];
        for link in links.into_iter().flatten() {
            match link {
                Link::Contact(found) => {
                    if keys.contains(&found.key) {
                        continue;
                    }
                    keys.push(found.key);
                    let known = live.node(&found.key);
                    let name = if !found.name.is_empty() {
                        found.name.clone()
                    } else {
                        known.map(|n| n.contact.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| tf!("Contact {}", "Contact {}", "Contact {}", &hex(&found.key)[..8]))
                    };
                    let name = card::shortened(name.trim(), NAME_LIMIT).trim().to_owned();
                    let kind = found.kind.or(known.map(|n| n.contact.kind)).filter(|k| *k != NodeKind::Unknown).unwrap_or(NodeKind::Chat);
                    let (note, job) = if Some(found.key) == me {
                        (Some(t!("C'est votre propre module", "This is your own module", "Dit is je eigen module")), None)
                    } else if known.is_some_and(|n| n.saved) {
                        (Some(t!("Déjà dans vos contacts", "Already in your contacts", "Al in je contacten")), None)
                    } else {
                        // Déjà entendu : sa fiche connaît aussi sa position et son chemin.
                        let contact = match known {
                            Some(node) => node.contact.clone().relabelled(&name, kind),
                            None => found.contact(&name, kind, now()),
                        };
                        (None, Some(Job::Put(Put::Contact(contact))))
                    };
                    lines.push(Line { name, glyph: Glyph::Node(kind), note, job });
                }
                Link::Channel(found) => {
                    if secrets.contains(&found.secret) {
                        continue;
                    }
                    secrets.push(found.secret);
                    let mut name = if found.name.trim().is_empty() { tf!("Canal {}", "Channel {}", "Kanaal {}", &hex(&found.secret)[..4]) } else { found.name.trim().to_owned() };
                    name = card::shortened(&name, 31).trim().to_owned();
                    let known = live.secrets.iter().find(|(_, s)| **s == found.secret).map(|(n, _)| n.clone());
                    let (note, job) = if let Some(known) = known {
                        name = known;
                        (Some(t!("Déjà sur votre module", "Already on your module", "Al op je module")), None)
                    } else if found.secret == [0; 16] {
                        (Some(t!("Clé vide", "Empty key", "Lege sleutel")), None)
                    } else {
                        // Deux canaux ne peuvent pas porter le même nom : le second reçoit un numéro.
                        let base = card::shortened(&name, 27).trim().to_owned();
                        let mut n = 2;
                        while names.contains(&name) {
                            name = format!("{base} ({n})");
                            n += 1;
                        }
                        match slots.next() {
                            Some(index) => {
                                names.push(name.clone());
                                (None, Some(Job::Put(Put::Channel { index, name: name.clone(), secret: found.secret })))
                            }
                            None => (Some(t!("Plus de place sur le module", "No room left on the module", "Geen plaats meer op de module")), None),
                        }
                    };
                    lines.push(Line { name, glyph: Glyph::Channel, note, job });
                }
            }
        }
        (self.adding, self.joining) = (None, None);
        self.bulk = Some(Bulk { adding: true, lines, unreadable, stage: Stage::Confirm });
    }

    /// Les conversations choisies dans la liste, à confirmer en une fois.
    pub(super) fn start_bulk_delete(&mut self, convs: &[Conv]) {
        let Some(live) = &self.live else { return };
        let mut lines = vec![];
        for conv in convs {
            let line = match conv.strip_prefix('#') {
                Some(name) => self.channel_index(name).zip(self.channel_secret(name)).map(|(index, secret)| Line {
                    name: name.to_owned(),
                    glyph: Glyph::Channel,
                    note: None,
                    job: Some(Job::Gone(Gone::Channel { index, name: name.to_owned(), secret })),
                }),
                None => live.node_of(conv).filter(|n| n.saved).map(|n| Line {
                    name: if n.contact.name.is_empty() { t!("Sans nom", "No name", "Geen naam").to_owned() } else { n.contact.name.clone() },
                    glyph: Glyph::Node(n.contact.kind),
                    note: None,
                    job: Some(Job::Gone(Gone::Contact { key: n.contact.key, name: n.contact.name.clone() })),
                }),
            };
            lines.extend(line);
        }
        if !lines.is_empty() {
            self.bulk = Some(Bulk { adding: false, lines, unreadable: 0, stage: Stage::Confirm });
        }
    }

    /// Le module a fait ce qui lui était demandé : au suivant.
    pub(super) fn bulk_done(&mut self, done: impl Fn(&Job) -> bool) {
        let Some(Bulk { stage: Stage::Running { left, total }, adding, .. }) = &mut self.bulk else { return };
        if left.last().is_none_or(|job| !done(job)) {
            return;
        }
        let (total, adding) = (*total, *adding);
        let finished = left.pop();
        let next = left.last().map(Job::command);
        if let Some(Job::Gone(gone)) = &finished {
            self.forget_gone(gone);
        }
        match next {
            Some(command) => self.send(command),
            None => {
                let text = if adding {
                    tf!("Ajoutés à votre module : {total}.", "Added to your module: {total}.", "Toegevoegd aan je module: {total}.")
                } else {
                    tf!("Retirés de votre module : {total}.", "Removed from your module: {total}.", "Verwijderd uit je module: {total}.")
                };
                if let Some(bulk) = &mut self.bulk {
                    bulk.stage = Stage::Done { text };
                }
                self.selecting = None;
            }
        }
    }

    /// Le module a refusé, ou la liaison est coupée : inutile d'insister.
    pub(super) fn bulk_stopped(&mut self, why: &str) {
        let Some(bulk) = &mut self.bulk else { return };
        let Stage::Running { left, total } = &bulk.stage else { return };
        let done = total - left.len();
        let text = if bulk.adding {
            tf!("Ajoutés à votre module : {done} sur {total}. {why}", "Added to your module: {done} of {total}. {why}", "Toegevoegd aan je module: {done} van {total}. {why}")
        } else {
            tf!("Retirés de votre module : {done} sur {total}. {why}", "Removed from your module: {done} of {total}. {why}", "Verwijderd uit je module: {done} van {total}. {why}")
        };
        bulk.stage = Stage::Done { text };
    }

    pub(super) fn bulk_window(&mut self, ctx: &egui::Context) {
        if matches!(self.bulk, Some(Bulk { stage: Stage::Running { .. }, .. })) && self.phase != Phase::Ready {
            self.bulk_stopped(t!("La liaison avec le module est coupée.", "The link with the module is down.", "De verbinding met de module is weg."));
        }
        let Some(bulk) = &self.bulk else { return };
        let p = self.p;
        let online = self.online();
        let width = 440.0_f32.min(ctx.content_rect().width() - 96.0);
        let list_height = (ctx.content_rect().height() - 330.0).clamp(90.0, 260.0);
        let frame = egui::Frame::new().fill(p.bg).corner_radius(16.0).stroke(Stroke::new(1.0, p.line)).inner_margin(24.0);
        let (mut go, mut close) = (false, false);
        let running = matches!(bulk.stage, Stage::Running { .. });
        let modal = egui::Modal::new(egui::Id::unique("bulk")).frame(frame).backdrop_color(egui::Color32::from_black_alpha(110)).show(ctx, |ui| {
            ui.set_width(width);
            let say = |ui: &mut Ui, text: &str, color| {
                ui.add(egui::Label::new(RichText::new(text).color(color).size(13.5)).wrap());
            };
            let title = |ui: &mut Ui, text: &str| {
                ui.add(egui::Label::new(RichText::new(text).font(bold(18.0))).wrap());
                ui.add_space(4.0);
            };
            match &bulk.stage {
                Stage::Confirm => {
                    let count = bulk.jobs().len();
                    if bulk.adding {
                        title(ui, t!("Ajouter ces liens ?", "Add these links?", "Deze links toevoegen?"));
                        let text = if count == 0 {
                            t!("Rien de nouveau dans cette liste.", "Nothing new in this list.", "Niets nieuws in deze lijst.").to_owned()
                        } else {
                            tf!(
                                "À enregistrer dans votre module : {}. Ils seront ajoutés l'un après l'autre.",
                                "To save on your module: {}. They will be added one after the other.",
                                "Op te slaan in je module: {}. Ze worden een voor een toegevoegd.",
                                bulk.counted()
                            )
                        };
                        say(ui, &text, p.muted);
                    } else {
                        title(ui, &tf!("Supprimer {} ?", "Delete {}?", "{} verwijderen?", bulk.counted()));
                        say(
                            ui,
                            t!(
                                "Ils seront retirés de votre module, et leurs messages effacés de cet ordinateur. Pour retrouver un canal, il faudra à nouveau son lien ou sa clé.",
                                "They will be removed from your module, and their messages erased from this computer. To get a channel back, you will need its link or key again.",
                                "Ze worden van je module verwijderd en hun berichten worden van deze computer gewist. Om een kanaal terug te krijgen, heb je opnieuw de link of sleutel nodig."
                            ),
                            p.muted,
                        );
                    }
                    if bulk.unreadable > 0 {
                        let text = match bulk.unreadable {
                            1 => t!(
                                "1 lien n'a pas pu être lu : il est sans doute incomplet.",
                                "1 link could not be read: it is probably incomplete.",
                                "1 link kon niet worden gelezen: hij is waarschijnlijk onvolledig."
                            )
                            .to_owned(),
                            n => tf!(
                                "{n} liens n'ont pas pu être lus : ils sont sans doute incomplets.",
                                "{n} links could not be read: they are probably incomplete.",
                                "{n} links konden niet worden gelezen: ze zijn waarschijnlijk onvolledig."
                            ),
                        };
                        ui.add_space(2.0);
                        say(ui, &text, p.warn);
                    }
                    ui.add_space(8.0);
                    ScrollArea::vertical().max_height(list_height).auto_shrink([false, true]).show(ui, |ui| {
                        for line in &bulk.lines {
                            list_line(ui, &p, line);
                        }
                    });
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        let label = match (bulk.adding, count) {
                            (true, 1) => t!("Ajouter", "Add", "Toevoegen").to_owned(),
                            (true, n) => tf!("Ajouter les {n}", "Add all {n}", "Alle {n} toevoegen"),
                            (false, 1) => t!("Supprimer", "Delete", "Verwijderen").to_owned(),
                            (false, n) => tf!("Supprimer les {n}", "Delete all {n}", "Alle {n} verwijderen"),
                        };
                        go = count > 0 && button(ui, &p, &label, Look::Primary, online && count > 0).clicked();
                        close = button(ui, &p, t!("Annuler", "Cancel", "Annuleren"), Look::Quiet, true).clicked();
                    });
                }
                Stage::Running { left, total } => {
                    title(ui, if bulk.adding { t!("Ajout en cours…", "Adding…", "Bezig met toevoegen…") } else { t!("Suppression en cours…", "Deleting…", "Bezig met verwijderen…") });
                    let done = total - left.len();
                    say(
                        ui,
                        &tf!("Gardez le module à proximité. Fait : {done} sur {total}.", "Keep the module close by. Done: {done} of {total}.", "Hou de module dichtbij. Klaar: {done} van {total}."),
                        p.muted,
                    );
                    ui.add_space(8.0);
                    let width = ui.available_width();
                    let (bar, _) = ui.allocate_exact_size(vec2(width, 6.0), Sense::hover());
                    ui.painter().rect_filled(bar, 3.0, p.soft);
                    ui.painter().rect_filled(bar.with_max_x(bar.left() + width * done as f32 / (*total).max(1) as f32), 3.0, p.accent);
                    ui.add_space(12.0);
                    close = button(ui, &p, t!("Arrêter", "Stop", "Stoppen"), Look::Quiet, true).clicked();
                }
                Stage::Done { text } => {
                    title(ui, t!("Terminé", "Done", "Klaar"));
                    say(ui, text, p.muted);
                    ui.add_space(12.0);
                    close = button(ui, &p, t!("Fermer", "Close", "Sluiten"), Look::Primary, true).clicked();
                }
            }
        });
        if go {
            let mut left = bulk.jobs();
            left.reverse();
            if let Some(first) = left.last() {
                self.send(first.command());
            }
            let total = left.len();
            if let Some(bulk) = &mut self.bulk {
                bulk.stage = Stage::Running { left, total };
            }
        } else if close || (modal.should_close() && !running) {
            // « Arrêter » laisse le module finir ce qu'il a commencé, sans rien lui demander de plus.
            self.bulk = None;
        }
    }
}

fn list_line(ui: &mut Ui, p: &Palette, line: &Line) {
    let width = ui.available_width();
    let note = line.note.map(|n| ui.painter().layout_no_wrap(n.to_owned(), regular(12.0), p.muted));
    let room = width - 40.0 - note.as_ref().map_or(0.0, |n| n.size().x + 12.0);
    let name = ui.painter().layout(line.name.clone(), medium(13.5), if line.job.is_some() { p.ink } else { p.muted }, room.max(80.0));
    let (rect, response) = ui.allocate_exact_size(vec2(width, name.size().y.max(18.0) + 14.0), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &line.name));
    avatar(ui.painter(), p, pos2(rect.left() + 13.0, rect.center().y), 12.0, line.glyph, false);
    ui.painter().galley(pos2(rect.left() + 34.0, rect.center().y - name.size().y / 2.0), name, p.ink);
    if let Some(note) = note {
        ui.painter().galley(pos2(rect.right() - note.size().x, rect.center().y - note.size().y / 2.0), note, p.muted);
    }
    ui.painter().hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, p.line));
}

#[cfg(test)]
mod tests {
    use super::super::channels::tests::wait;
    use super::*;

    /// Une liste collée ajoute ce qui manque ; une sélection supprime tout après une seule confirmation.
    #[test]
    fn several_links_come_and_go_at_once() {
        let ctx = egui::Context::default();
        let mut app = App::new(&ctx, Options { demo: true, ..Default::default() });
        wait(&mut app, &ctx, |app| app.phase == Phase::Ready);
        let pierre = crate::sim::key_of("Pierre");
        let (jo, lou) = ([0x21; 32], [0x22; 32]);
        let list = [
            card::contact_link("Jo", &jo, NodeKind::Chat),
            card::contact_link("Pierre", &pierre, NodeKind::Chat),
            card::channel_link("Famille", &[0x5a; 16]),
            card::contact_link("Lou", &lou, NodeKind::Repeater),
            card::channel_link("Famille", &[0x5b; 16]),
            "meshcore://contact/add?name=Coupé&public_key=01".into(),
        ]
        .join("\n");
        app.start_bulk_add(&list);
        let bulk = app.bulk.as_ref().unwrap();
        assert_eq!(bulk.unreadable, 1);
        let notes: Vec<(&str, bool)> = bulk.lines.iter().map(|l| (l.name.as_str(), l.job.is_some())).collect();
        assert_eq!(notes, [("Jo", true), ("Pierre", false), ("Famille", true), ("Lou", true), ("Famille (2)", true)], "Pierre est déjà un contact");
        assert_eq!(bulk.counted(), "2 canaux et 2 contacts");

        let mut left = bulk.jobs();
        left.reverse();
        app.send(left.last().unwrap().command());
        app.bulk.as_mut().unwrap().stage = Stage::Running { total: left.len(), left };
        wait(&mut app, &ctx, |app| matches!(app.bulk, Some(Bulk { stage: Stage::Done { .. }, .. })));
        let live = app.live.as_ref().unwrap();
        assert!(live.node(&jo).is_some_and(|n| n.saved) && live.node(&lou).is_some_and(|n| n.saved));
        assert!(live.channels.iter().any(|c| c.1 == "Famille (2)"));

        // Puis tout repart d'un coup.
        let convs = vec![direct_conv(&jo), direct_conv(&lou), channel_conv("Famille"), channel_conv("Famille (2)")];
        app.start_bulk_delete(&convs);
        let bulk = app.bulk.as_ref().unwrap();
        assert_eq!(bulk.counted(), "2 canaux et 2 contacts");
        let mut left = bulk.jobs();
        left.reverse();
        app.send(left.last().unwrap().command());
        app.bulk.as_mut().unwrap().stage = Stage::Running { total: left.len(), left };
        wait(&mut app, &ctx, |app| matches!(app.bulk, Some(Bulk { stage: Stage::Done { .. }, .. })));
        let live = app.live.as_ref().unwrap();
        assert!(live.node(&jo).is_none_or(|n| !n.saved) && !live.channels.iter().any(|c| c.1.starts_with("Famille")));
        assert!(!app.demo_history.channels.values().any(|n| n.starts_with("Famille")));
    }
}
