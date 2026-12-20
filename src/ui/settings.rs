//! Réglages ouverts par la roue dentée : sauvegarde, version et nouveautés. Accessibles même sans module.

use super::*;
use crate::update::{self, Answer, Update};

/// Où en est la recherche d'une mise à jour demandée par la personne.
#[derive(Default)]
pub enum Lookup {
    #[default]
    Idle,
    Asking(mpsc::Receiver<Option<Answer>>),
    Said(Answer),
    Failed,
}

enum Next {
    Stay,
    Close,
    Backup,
    Look,
    Download(Update),
    WhatsNew,
}

impl App {
    pub(super) fn settings_window(&mut self, ctx: &egui::Context) {
        let Some(mut lookup) = self.settings.take() else { return };
        if let Lookup::Asking(answer) = &lookup {
            match answer.try_recv() {
                Ok(Some(answer)) => {
                    if let Answer::Ready(update) = &answer {
                        self.news.offer(update.clone());
                    }
                    lookup = Lookup::Said(answer);
                }
                Ok(None) | Err(mpsc::TryRecvError::Disconnected) => lookup = Lookup::Failed,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        // Déjà trouvée par la vérification automatique : inutile de redemander.
        if let (Lookup::Idle, Some(update)) = (&lookup, &self.news.found) {
            lookup = Lookup::Said(Answer::Ready(update.clone()));
        }
        let p = self.p;
        let width = 440.0_f32.min(ctx.content_rect().width() - 96.0);
        let frame = egui::Frame::new().fill(p.bg).corner_radius(16.0).stroke(Stroke::new(1.0, p.line)).inner_margin(24.0);
        let mut next = Next::Stay;
        let modal = egui::Modal::new(egui::Id::unique("settings")).frame(frame).backdrop_color(egui::Color32::from_black_alpha(110)).show(ctx, |ui| {
            ui.set_width(width);
            next = body(ui, &p, &lookup);
        });
        match next {
            Next::Stay if modal.should_close() => {}
            Next::Stay => self.settings = Some(lookup),
            Next::Close => {}
            Next::Backup => self.backup = Some(super::backup::Step::Choice),
            Next::Look => self.settings = Some(Lookup::Asking(update::ask(ctx.clone()))),
            Next::Download(update) => {
                self.news.offer(update);
                self.download_update(ctx);
            }
            Next::WhatsNew => self.whats_new = true,
        }
    }
}

fn body(ui: &mut Ui, p: &Palette, lookup: &Lookup) -> Next {
    let mut next = Next::Stay;
    let heading = |ui: &mut Ui, text: &str| {
        ui.add_space(12.0);
        ui.separator();
        ui.add_space(8.0);
        ui.label(RichText::new(text).font(bold(15.0)));
    };
    let say = |ui: &mut Ui, text: &str, color: egui::Color32| {
        ui.add(egui::Label::new(RichText::new(text).color(color).size(13.5)).wrap());
        ui.add_space(4.0);
    };
    ui.label(RichText::new(t!("Réglages", "Settings", "Instellingen")).font(bold(18.0)));

    heading(ui, t!("Sauvegarde", "Backup", "Back-up"));
    say(
        ui,
        t!(
            "Gardez une copie de vos conversations et de vos contacts, ou reprenez-en une.",
            "Keep a copy of your conversations and contacts, or bring one back.",
            "Bewaar een kopie van je gesprekken en contacten, of zet er een terug."
        ),
        p.muted,
    );
    if button(ui, p, t!("Sauvegarder ou restaurer", "Back up or restore", "Back-up maken of terugzetten"), Look::Quiet, true).clicked() {
        next = Next::Backup;
    }

    heading(ui, &format!("Version {}", env!("CARGO_PKG_VERSION")));
    let (text, color) = match lookup {
        Lookup::Idle => (
            t!(
                "L'application vérifie elle-même au lancement, puis toutes les 12 heures.",
                "The app checks by itself at startup, then every 12 hours.",
                "De app controleert zelf bij het opstarten en daarna om de 12 uur."
            )
            .to_owned(),
            p.muted,
        ),
        Lookup::Asking(_) => (t!("Recherche en cours…", "Checking…", "Bezig met zoeken…").to_owned(), p.muted),
        Lookup::Said(Answer::Latest) => (t!("Vous avez la dernière version.", "You have the latest version.", "Je hebt de nieuwste versie.").to_owned(), p.accent),
        Lookup::Said(Answer::Soon(version)) => (
            tf!(
                "La version {version} est publiée, mais son fichier pour cet ordinateur n'est pas encore prêt. Réessayez dans quelques minutes.",
                "Version {version} is published, but its file for this computer is not ready yet. Try again in a few minutes.",
                "Versie {version} is gepubliceerd, maar het bestand voor deze computer is nog niet klaar. Probeer het over enkele minuten opnieuw."
            ),
            p.muted,
        ),
        Lookup::Said(Answer::Ready(update)) => (tf!("La version {} est disponible.", "Version {} is available.", "Versie {} is beschikbaar.", update.version), p.accent),
        Lookup::Failed => (
            t!(
                "La vérification n'a pas abouti. Vérifiez votre connexion à internet, puis réessayez.",
                "The check did not work. Check your internet connection, then try again.",
                "De controle is niet gelukt. Controleer je internetverbinding en probeer het opnieuw."
            )
            .to_owned(),
            p.warn,
        ),
    };
    say(ui, &text, color);
    ui.horizontal_wrapped(|ui| {
        if let Lookup::Said(Answer::Ready(update)) = lookup {
            if button(ui, p, t!("Télécharger", "Download", "Downloaden"), Look::Primary, true).clicked() {
                next = Next::Download(update.clone());
            }
        } else if button(ui, p, t!("Vérifier les mises à jour", "Check for updates", "Controleren op updates"), Look::Quiet, !matches!(lookup, Lookup::Asking(_))).clicked() {
            next = Next::Look;
        }
        if button(ui, p, t!("Voir les nouveautés", "See what's new", "Bekijk wat er nieuw is"), Look::Link, true).clicked() {
            next = Next::WhatsNew;
        }
    });

    ui.add_space(12.0);
    ui.separator();
    ui.add_space(8.0);
    // Un seul bouton mis en avant à la fois.
    let look = if matches!(lookup, Lookup::Said(Answer::Ready(_))) { Look::Quiet } else { Look::Primary };
    if button(ui, p, t!("Fermer", "Close", "Sluiten"), look, true).clicked() {
        next = Next::Close;
    }
    next
}
