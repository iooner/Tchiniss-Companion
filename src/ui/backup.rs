//! Sauvegarder les données dans un fichier, ou reprendre celles d'une sauvegarde.

use super::*;
use crate::backup::{self, Backup, Problem};
use crate::store::Added;
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq)]
pub enum Goal {
    Save,
    Restore,
}

pub enum Step {
    Choice,
    /// À ouvrir dès que la fenêtre de l'application est à portée.
    Ask(Goal),
    /// La fenêtre de choix de fichier du système est ouverte.
    Waiting(Goal, mpsc::Receiver<Option<PathBuf>>),
    /// Sauvegarde relue, en attente d'un accord.
    Confirm(Box<Backup>),
    End {
        title: &'static str,
        text: String,
        /// Contacts de la sauvegarde que le module connecté n'a pas.
        missing: Vec<Contact>,
    },
    /// Les contacts retournent dans le module, l'un après l'autre.
    Refill(Refill),
}

pub struct Refill {
    /// Le dernier est celui que le module est en train d'enregistrer.
    left: Vec<Contact>,
    total: usize,
}

fn end(title: &'static str, text: impl Into<String>) -> Step {
    Step::End { title, text: text.into(), missing: vec![] }
}

enum Next {
    Stay,
    Close,
    Go(Step),
    Restore,
    Refill,
}

fn explain(problem: Problem) -> &'static str {
    match problem {
        Problem::Unreadable => t!(
            "Ce fichier ne s'ouvre pas. Rien n'a été changé dans l'application.",
            "This file cannot be opened. Nothing was changed in the app.",
            "Dit bestand kan niet worden geopend. Er is niets gewijzigd in de app."
        ),
        Problem::Foreign => {
            t!(
                "Ce fichier n'est pas une sauvegarde de Tchiniss Companion, ou il est abîmé. Rien n'a été changé.",
                "This file is not a Tchiniss Companion backup, or it is damaged. Nothing was changed.",
                "Dit bestand is geen back-up van Tchiniss Companion, of het is beschadigd. Er is niets gewijzigd."
            )
        }
        Problem::Newer => {
            t!(
                "Cette sauvegarde vient d'une version plus récente. Mettez l'application à jour, puis réessayez.",
                "This backup comes from a newer version. Update the app, then try again.",
                "Deze back-up komt uit een nieuwere versie. Werk de app bij en probeer het opnieuw."
            )
        }
    }
}

pub fn restored(added: Added) -> String {
    let mut text = match added.messages {
        0 => t!(
            "Aucun nouveau message : tout ce qui pouvait être repris est déjà là.",
            "No new messages: everything that could be restored is already here.",
            "Geen nieuwe berichten: alles wat teruggezet kon worden, staat hier al."
        )
        .to_owned(),
        1 => t!("1 message a été ajouté.", "1 message was added.", "1 bericht is toegevoegd.").to_owned(),
        n => tf!("{n} messages ont été ajoutés.", "{n} messages were added.", "{n} berichten zijn toegevoegd."),
    };
    if added.left_out > 0 {
        text.push(' ');
        text.push_str(t!(
            "Les plus anciens n'ont pas été repris, car l'application garde 3000 messages par module.",
            "The oldest ones were not restored, because the app keeps 3000 messages per module.",
            "De oudste zijn niet teruggezet, want de app bewaart 3000 berichten per module."
        ));
    }
    text
}

impl App {
    pub(super) fn backup_window(&mut self, ctx: &egui::Context) {
        let Some(mut step) = self.backup.take() else { return };
        if let Step::Waiting(goal, answer) = &step {
            match answer.try_recv() {
                Ok(Some(path)) => step = self.chosen(*goal, &path),
                // Rien choisi : on revient au point de départ.
                Ok(None) | Err(mpsc::TryRecvError::Disconnected) => step = Step::Choice,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        let p = self.p;
        let width = 440.0_f32.min(ctx.content_rect().width() - 96.0);
        let frame = egui::Frame::new().fill(p.bg).corner_radius(16.0).stroke(Stroke::new(1.0, p.line)).inner_margin(24.0);
        let mut next = Next::Stay;
        let modal = egui::Modal::new(egui::Id::unique("backup")).frame(frame).backdrop_color(egui::Color32::from_black_alpha(110)).show(ctx, |ui| {
            ui.set_width(width);
            next = backup_body(ui, &p, &step);
        });
        // Tant que le système demande un fichier, on garde de quoi recevoir sa réponse.
        let busy = matches!(step, Step::Ask(_) | Step::Waiting(..) | Step::Refill(_));
        self.backup = match (next, step) {
            (Next::Close, _) => None,
            (Next::Stay, _) if modal.should_close() && !busy => None,
            (Next::Go(step), _) => Some(step),
            (Next::Restore, Step::Confirm(backup)) => Some(self.restore(*backup)),
            (Next::Refill, Step::End { missing, .. }) => {
                if let Some(first) = missing.last() {
                    self.send(Command::SaveContact(first.clone()));
                }
                Some(Step::Refill(Refill { total: missing.len(), left: missing }))
            }
            (_, Step::Refill(refill)) if self.phase != Phase::Ready => {
                Some(refill.stopped(t!("La liaison avec le module est coupée.", "The link with the module is down.", "De verbinding met de module is weg.")))
            }
            (_, step) => Some(step),
        };
    }

    /// Le module a pris un contact : au suivant.
    pub(super) fn refill_next(&mut self, key: &Key) {
        let Some(Step::Refill(refill)) = &mut self.backup else { return };
        if refill.left.last().is_none_or(|c| c.key != *key) {
            return;
        }
        refill.left.pop();
        match refill.left.last().cloned() {
            Some(next) => self.send(Command::SaveContact(next)),
            None => {
                let text = tf!("Contacts remis dans votre module : {}.", "Contacts put back on your module: {}.", "Contacten teruggezet in je module: {}.", refill.total);
                self.backup = Some(end(t!("Contacts restaurés", "Contacts restored", "Contacten teruggezet"), text));
            }
        }
    }

    /// Le module a refusé, par exemple parce que sa mémoire est pleine : inutile d'insister.
    pub(super) fn refill_stopped(&mut self, why: &str) {
        if let Some(Step::Refill(refill)) = &self.backup {
            self.backup = Some(refill.stopped(why));
        }
    }

    /// Ceux de la sauvegarde que le module connecté n'a pas dans ses contacts.
    fn missing_contacts(&self, data: &Store) -> Vec<Contact> {
        let Some(live) = self.live.as_ref().filter(|_| self.phase == Phase::Ready) else { return vec![] };
        let me = live.me.as_ref().map(|me| me.key);
        let list = data.contacts().into_iter().filter_map(|(id, saved)| Some(saved.contact(&crate::card::key_from(id)?)));
        let mut list: Vec<Contact> = list.filter(|c| Some(c.key) != me && !live.node(&c.key).is_some_and(|n| n.saved)).collect();
        // Les favoris et les personnes d'abord, au cas où la mémoire du module ne suffirait pas.
        list.sort_by_key(|c| (c.favourite, c.kind == NodeKind::Chat));
        list
    }

    /// Ouvre la fenêtre de choix de fichier du système, sans figer l'application.
    pub(super) fn open_file_choice(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        let Some(Step::Ask(goal)) = self.backup else { return };
        let dialog = rfd::AsyncFileDialog::new().set_parent(frame).add_filter(t!("Sauvegarde", "Backup", "Back-up"), &["json"]);
        let choice: std::pin::Pin<Box<dyn std::future::Future<Output = Option<rfd::FileHandle>> + Send>> = match goal {
            Goal::Save => {
                let name = format!("{} {} {}.json", crate::APP_NAME, t!("sauvegarde", "backup", "back-up"), Local::now().format("%Y-%m-%d"));
                Box::pin(dialog.set_title(t!("Enregistrer une sauvegarde", "Save a backup", "Een back-up opslaan")).set_file_name(name).save_file())
            }
            Goal::Restore => Box::pin(dialog.set_title(t!("Choisir une sauvegarde", "Choose a backup", "Een back-up kiezen")).pick_file()),
        };
        let (answer, waiting) = mpsc::channel();
        let ctx = ctx.clone();
        let started = std::thread::Builder::new().name("fichier".into()).spawn(move || {
            let chosen = futures::executor::block_on(choice).map(|file| file.path().to_owned());
            let _ = answer.send(chosen);
            ctx.request_repaint();
        });
        self.backup = Some(if started.is_ok() { Step::Waiting(goal, waiting) } else { Step::Choice });
    }

    pub(super) fn chosen(&mut self, goal: Goal, path: &std::path::Path) -> Step {
        match goal {
            Goal::Save => match backup::write(path, &self.store, now() as i64) {
                Ok(()) => end(
                    t!("Sauvegarde enregistrée", "Backup saved", "Back-up opgeslagen"),
                    tf!(
                        "Messages : {}. Contacts : {}. Gardez une copie de ce fichier ailleurs que sur cet ordinateur, par exemple sur une clé USB. Il n'est pas protégé par un mot de passe : qui le possède peut lire vos messages.",
                        "Messages: {}. Contacts: {}. Keep a copy of this file somewhere other than this computer, on a USB stick for example. It is not protected by a password: anyone who has it can read your messages.", "Berichten: {}. Contacten: {}. Bewaar een kopie van dit bestand ergens anders dan op deze computer, bijvoorbeeld op een USB-stick. Het is niet beveiligd met een wachtwoord: wie het heeft, kan je berichten lezen.",
                        self.store.count(),
                        self.store.contacts().len()
                    ),
                ),
                Err(_) => end(
                    t!("Sauvegarde impossible", "Backup failed", "Back-up mislukt"),
                    t!(
                        "Le fichier n'a pas pu être écrit à cet endroit. Essayez un autre dossier et vérifiez qu'il reste de la place.",
                        "The file could not be written there. Try another folder and check that there is space left.", "Het bestand kon daar niet worden geschreven. Probeer een andere map en controleer of er nog plaats is."
                    ),
                ),
            },
            Goal::Restore => match backup::read(path) {
                Ok(backup) => Step::Confirm(Box::new(backup)),
                Err(problem) => end(t!("Sauvegarde illisible", "Unreadable backup", "Onleesbare back-up"), explain(problem)),
            },
        }
    }

    pub(super) fn restore(&mut self, backup: Backup) -> Step {
        let before = (self.store.lang, self.store.shade);
        let (missing, listed) = (self.missing_contacts(&backup.data), !backup.data.contacts().is_empty());
        let added = self.store.absorb(backup.data);
        // Seuls les réglages restés par défaut ont pu changer.
        if let Some(lang) = self.store.lang.filter(|_| before.0.is_none()) {
            crate::lang::set(lang);
        }
        self.new_shade = self.store.shade != before.1;
        self.recall();
        self.unsaved_since = None;
        if !self.options.private() && self.store.save().is_err() {
            self.touch();
            return end(
                t!("Restauration non enregistrée", "Restored data not saved", "Teruggezette gegevens niet opgeslagen"),
                t!(
                    "Les données sont affichées, mais elles n'ont pas pu être enregistrées sur cet ordinateur. Vérifiez qu'il reste de la place.",
                    "The data is shown, but it could not be saved on this computer. Check that there is space left.",
                    "De gegevens worden getoond, maar konden niet op deze computer worden opgeslagen. Controleer of er nog plaats is."
                ),
            );
        }
        let mut text = restored(added);
        if listed && self.phase != Phase::Ready {
            text.push(' ');
            text.push_str(t!(
                "Pour remettre aussi les contacts, connectez votre module, puis restaurez à nouveau ce fichier.",
                "To put the contacts back too, connect your module, then restore this file again.",
                "Om ook de contacten terug te zetten, verbind je module en zet dit bestand opnieuw terug."
            ));
        }
        Step::End { title: t!("Sauvegarde restaurée", "Backup restored", "Back-up teruggezet"), text, missing }
    }
}

impl Refill {
    fn stopped(&self, why: &str) -> Step {
        let done = self.total - self.left.len();
        end(
            t!("Contacts en partie restaurés", "Contacts partly restored", "Contacten gedeeltelijk teruggezet"),
            tf!(
                "Contacts remis dans votre module : {done} sur {}. {why}",
                "Contacts put back on your module: {done} of {}. {why}",
                "Contacten teruggezet in je module: {done} van {}. {why}",
                self.total
            ),
        )
    }
}

fn backup_body(ui: &mut Ui, p: &Palette, step: &Step) -> Next {
    let title = |ui: &mut Ui, text: &str| {
        ui.label(RichText::new(text).font(bold(18.0)));
        ui.add_space(2.0);
    };
    let say = |ui: &mut Ui, text: &str| {
        ui.add(egui::Label::new(RichText::new(text).color(p.muted).size(13.5)).wrap());
        ui.add_space(6.0);
    };
    let mut next = Next::Stay;
    match step {
        Step::Choice | Step::Ask(_) | Step::Waiting(..) => {
            let free = matches!(step, Step::Choice);
            title(ui, t!("Sauvegarde", "Backup", "Back-up"));
            say(
                ui,
                t!(
                    "Gardez vos conversations, vos contacts et vos réglages dans un fichier, pour les retrouver sur un autre ordinateur ou en cas de problème.",
                    "Keep your conversations, contacts and settings in a file, to get them back on another computer or if something goes wrong.",
                    "Bewaar je gesprekken, contacten en instellingen in een bestand, om ze terug te vinden op een andere computer of als er iets misgaat."
                ),
            );
            say(ui, t!("Vos canaux n'y sont pas : c'est votre module qui les garde.", "Your channels are not in it: your module keeps them.", "Je kanalen zitten er niet in: je module bewaart die."));
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                if button(ui, p, t!("Sauvegarder", "Back up", "Back-up maken"), Look::Primary, free).clicked() {
                    next = Next::Go(Step::Ask(Goal::Save));
                }
                if button(ui, p, t!("Restaurer", "Restore", "Terugzetten"), Look::Quiet, free).clicked() {
                    next = Next::Go(Step::Ask(Goal::Restore));
                }
                if button(ui, p, t!("Fermer", "Close", "Sluiten"), Look::Link, free).clicked() {
                    next = Next::Close;
                }
            });
        }
        Step::Confirm(backup) => {
            title(ui, t!("Restaurer cette sauvegarde ?", "Restore this backup?", "Deze back-up terugzetten?"));
            let when = local(backup.at);
            let found = tf!(
                "Sauvegarde du {}. Messages : {}. Contacts : {}.",
                "Backup made on {}. Messages: {}. Contacts: {}.",
                "Back-up van {}. Berichten: {}. Contacten: {}.",
                when.format(t!("%d/%m/%Y à %H:%M", "%-d %b %Y at %H:%M", "%d/%m/%Y om %H:%M")),
                backup.data.count(),
                backup.data.contacts().len()
            );
            ui.add(egui::Label::new(RichText::new(found).font(medium(14.0))).wrap());
            ui.add_space(2.0);
            say(
                ui,
                t!(
                    "Ce qui manque dans l'application sera ajouté. Rien de ce qui s'y trouve déjà ne sera effacé.",
                    "Whatever is missing from the app will be added. Nothing already in it will be erased.",
                    "Wat in de app ontbreekt, wordt toegevoegd. Wat er al in staat, wordt niet gewist."
                ),
            );
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if button(ui, p, t!("Restaurer", "Restore", "Terugzetten"), Look::Primary, true).clicked() {
                    next = Next::Restore;
                }
                if button(ui, p, t!("Annuler", "Cancel", "Annuleren"), Look::Quiet, true).clicked() {
                    next = Next::Go(Step::Choice);
                }
            });
        }
        Step::End { title: heading, text, missing } => {
            title(ui, heading);
            say(ui, text);
            if !missing.is_empty() {
                let count = tf!(
                    "Contacts de la sauvegarde absents de votre module : {}.",
                    "Contacts in the backup that your module does not have: {}.",
                    "Contacten uit de back-up die niet in je module staan: {}.",
                    missing.len()
                );
                ui.add(egui::Label::new(RichText::new(count).font(medium(14.0))).wrap());
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if !missing.is_empty() && button(ui, p, t!("Les remettre dans le module", "Put them back on the module", "Terugzetten in de module"), Look::Primary, true).clicked() {
                    next = Next::Refill;
                }
                if button(ui, p, t!("Fermer", "Close", "Sluiten"), if missing.is_empty() { Look::Primary } else { Look::Quiet }, true).clicked() {
                    next = Next::Close;
                }
            });
        }
        Step::Refill(refill) => {
            title(ui, t!("Contacts en cours de restauration", "Restoring contacts", "Contacten worden teruggezet"));
            say(
                ui,
                &tf!(
                    "Gardez le module à proximité. Contacts remis : {} sur {}.",
                    "Keep the module close by. Contacts put back: {} of {}.",
                    "Hou de module dichtbij. Teruggezette contacten: {} van {}.",
                    refill.total - refill.left.len(),
                    refill.total
                ),
            );
            ui.add_space(4.0);
            if button(ui, p, t!("Arrêter", "Stop", "Stoppen"), Look::Quiet, true).clicked() {
                next = Next::Close;
            }
        }
    }
    next
}
