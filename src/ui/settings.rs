//! Réglages ouverts par la roue dentée : sauvegarde, fermeture, version et nouveautés. Accessibles même sans module.

use super::*;
use crate::install::Why;
use crate::update::State;

enum Next {
    Stay,
    Close,
    Backup,
    Look,
    Download,
    Restart,
    WhatsNew,
}

impl App {
    pub(super) fn settings_window(&mut self, ctx: &egui::Context) {
        if !self.settings {
            return;
        }
        let p = self.p;
        let width = 440.0_f32.min(ctx.content_rect().width() - 96.0);
        let frame = egui::Frame::new().fill(p.bg).corner_radius(16.0).stroke(Stroke::new(1.0, p.line)).inner_margin(24.0);
        let obstacle = self.installer.as_ref().err().copied();
        let mut next = Next::Stay;
        let mut ask = !self.store.no_quit_question;
        let modal = egui::Modal::new(egui::Id::unique("settings")).frame(frame).backdrop_color(egui::Color32::from_black_alpha(110)).show(ctx, |ui| {
            ui.set_width(width);
            next = body(ui, &p, &self.news.state, obstacle, &mut ask);
        });
        if ask == self.store.no_quit_question {
            self.store.no_quit_question = !ask;
            self.touch();
        }
        self.settings = matches!(next, Next::Stay | Next::Look) && !modal.should_close();
        match next {
            Next::Stay | Next::Close => {}
            Next::Backup => self.backup = Some(super::backup::Step::Choice),
            Next::Look => self.look_for_update(ctx),
            Next::Download => self.download_update(ctx),
            Next::Restart => self.restart(ctx),
            Next::WhatsNew => self.whats_new = true,
        }
    }
}

fn body(ui: &mut Ui, p: &Palette, state: &State, obstacle: Option<Why>, ask: &mut bool) -> Next {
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
            "Gardez une copie de vos conversations, de vos contacts et de vos canaux, ou reprenez-en une.",
            "Keep a copy of your conversations, contacts and channels, or bring one back.",
            "Bewaar een kopie van je gesprekken, contacten en kanalen, of zet er een terug."
        ),
        p.muted,
    );
    if button(ui, p, t!("Sauvegarder ou restaurer", "Back up or restore", "Back-up maken of terugzetten"), Look::Quiet, true).clicked() {
        next = Next::Backup;
    }

    heading(ui, t!("Fermeture", "Quitting", "Afsluiten"));
    ui.checkbox(ask, RichText::new(t!("Demander avant de quitter l'application", "Ask before quitting the app", "Vragen voordat de app afsluit")).size(13.5));

    heading(ui, &format!("Version {}", crate::VERSION));
    let (text, color) = match state {
        State::Idle => (
            t!(
                "Les nouvelles versions s'installent seules, quand vous quittez l'application.",
                "New versions install by themselves, when you quit the app.",
                "Nieuwe versies worden vanzelf geïnstalleerd wanneer je de app afsluit."
            )
            .to_owned(),
            p.muted,
        ),
        State::Asking => (t!("Recherche en cours…", "Checking…", "Bezig met zoeken…").to_owned(), p.muted),
        State::Latest => (t!("Vous avez la dernière version.", "You have the latest version.", "Je hebt de nieuwste versie.").to_owned(), p.accent),
        State::Soon(version) => (
            tf!(
                "La version {version} est publiée, mais son fichier pour cet ordinateur n'est pas encore prêt. Réessayez dans quelques minutes.",
                "Version {version} is published, but its file for this computer is not ready yet. Try again in a few minutes.",
                "Versie {version} is gepubliceerd, maar het bestand voor deze computer is nog niet klaar. Probeer het over enkele minuten opnieuw."
            ),
            p.muted,
        ),
        State::Fetching(version) => (tf!("La version {version} se télécharge…", "Version {version} is downloading…", "Versie {version} wordt gedownload…"), p.muted),
        State::Ready(version) => (
            tf!(
                "La version {version} est prête. Elle s'installera quand vous quitterez l'application.",
                "Version {version} is ready. It will be installed when you quit the app.",
                "Versie {version} staat klaar. Ze wordt geïnstalleerd wanneer je de app afsluit."
            ),
            p.accent,
        ),
        State::Manual(update, _) => (tf!("La version {} est disponible.", "Version {} is available.", "Versie {} is beschikbaar.", update.version), p.accent),
        State::Failed => (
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
    // À savoir avant même qu'une nouvelle version n'arrive.
    let obstacle = match state {
        State::Manual(_, why) => Some(*why),
        _ => obstacle,
    };
    match obstacle {
        Some(Why::Protected) if !matches!(state, State::Manual(..)) => say(
            ui,
            t!(
                "Les nouvelles versions ne pourront pas s'installer seules, car l'application se trouve dans un dossier protégé.",
                "New versions cannot install by themselves, because the app is in a protected folder.",
                "Nieuwe versies kunnen niet vanzelf worden geïnstalleerd, omdat de app in een beveiligde map staat."
            ),
            p.warn,
        ),
        Some(why) => {
            if let Some(text) = super::update::obstacle(why) {
                say(ui, text, p.warn);
            }
        }
        None => {}
    }
    ui.horizontal_wrapped(|ui| {
        match state {
            State::Ready(_) => {
                if button(ui, p, t!("Redémarrer maintenant", "Restart now", "Nu opnieuw starten"), Look::Primary, true).clicked() {
                    next = Next::Restart;
                }
            }
            State::Manual(..) => {
                if button(ui, p, t!("Télécharger", "Download", "Downloaden"), Look::Primary, true).clicked() {
                    next = Next::Download;
                }
            }
            _ => {
                let free = !matches!(state, State::Asking | State::Fetching(_));
                if button(ui, p, t!("Vérifier les mises à jour", "Check for updates", "Controleren op updates"), Look::Quiet, free).clicked() {
                    next = Next::Look;
                }
            }
        }
        if button(ui, p, t!("Voir les nouveautés", "See what's new", "Bekijk wat er nieuw is"), Look::Link, true).clicked() {
            next = Next::WhatsNew;
        }
    });

    ui.add_space(12.0);
    ui.separator();
    ui.add_space(8.0);
    // Un seul bouton mis en avant à la fois.
    let look = if matches!(state, State::Ready(_) | State::Manual(..)) { Look::Quiet } else { Look::Primary };
    if button(ui, p, t!("Fermer", "Close", "Sluiten"), look, true).clicked() {
        next = Next::Close;
    }
    next
}
