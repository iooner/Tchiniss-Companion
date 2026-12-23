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
        let s = &self.store;
        let before = Choices { ask: !s.no_quit_question, notify: !s.no_notifications, sound: !s.silent, resend: !s.no_auto_resend, translate: !s.no_translate, agreed: s.translate_agreed };
        let mut chosen = before;
        let mut email = s.translate_email.clone();
        let height = ctx.content_rect().height() - 120.0;
        let modal = egui::Modal::new(egui::Id::unique("settings")).frame(frame).backdrop_color(egui::Color32::from_black_alpha(110)).show(ctx, |ui| {
            ui.set_width(width);
            // Une fenêtre basse fait défiler les réglages plutôt que de les couper.
            ScrollArea::vertical().max_height(height).min_scrolled_height(height).auto_shrink([false, true]).show(ui, |ui| {
                next = body(ui, &p, &self.news.state, obstacle, &mut chosen, &mut email);
            });
        });
        if email != self.store.translate_email {
            self.store.translate_email = email;
            self.touch();
        }
        if chosen != before {
            let s = &mut self.store;
            (s.no_quit_question, s.no_notifications, s.silent, s.no_auto_resend) = (!chosen.ask, !chosen.notify, !chosen.sound, !chosen.resend);
            (s.no_translate, s.translate_agreed) = (!chosen.translate, chosen.agreed);
            if !chosen.resend {
                self.retry.clear();
            }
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

#[derive(Clone, Copy, PartialEq)]
struct Choices {
    ask: bool,
    notify: bool,
    sound: bool,
    resend: bool,
    translate: bool,
    /// Accord donné pour envoyer les messages à traduire.
    agreed: bool,
}

fn body(ui: &mut Ui, p: &Palette, state: &State, obstacle: Option<Why>, chosen: &mut Choices, email: &mut String) -> Next {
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

    heading(ui, t!("Messages privés", "Private messages", "Privéberichten"));
    let text = |label: &str| RichText::new(label.to_owned()).size(13.5);
    ui.checkbox(&mut chosen.notify, text(t!("Me prévenir quand un message arrive", "Notify me when a message arrives", "Mij verwittigen als er een bericht binnenkomt")));
    ui.add_enabled_ui(chosen.notify, |ui| {
        ui.horizontal(|ui| {
            ui.add_space(22.0);
            ui.checkbox(&mut chosen.sound, text(t!("Avec un son", "With a sound", "Met een geluid")));
        });
    });
    say(
        ui,
        t!(
            "Jamais pour une conversation en sourdine, ni pour celle que vous avez sous les yeux.",
            "Never for a muted conversation, nor for the one you are looking at.",
            "Nooit voor een gedempt gesprek, en ook niet voor het gesprek dat je bekijkt."
        ),
        p.muted,
    );
    ui.checkbox(&mut chosen.resend, text(t!("Renvoyer seul un message resté sans confirmation", "Resend a message left unconfirmed by itself", "Een onbevestigd bericht vanzelf opnieuw versturen")));
    say(
        ui,
        t!(
            "Après 15 secondes, puis 1 minute, puis 3 minutes. Chaque message propose aussi d'annuler.",
            "After 15 seconds, then 1 minute, then 3 minutes. Each message also lets you cancel.",
            "Na 15 seconden, dan na 1 minuut, dan na 3 minuten. Bij elk bericht kun je dat ook annuleren."
        ),
        p.muted,
    );

    heading(ui, t!("Traduction", "Translation", "Vertaling"));
    ui.checkbox(
        &mut chosen.translate,
        text(t!("Proposer « Traduire » sous les messages dans une autre langue", "Offer “Translate” under messages in another language", "‘Vertalen’ voorstellen onder berichten in een andere taal")),
    );
    say(ui, &super::translate::warning(), p.muted);
    ui.add_enabled_ui(chosen.translate, |ui| {
        ui.label(RichText::new(t!("Adresse e-mail, facultative", "Email address, optional", "E-mailadres, niet verplicht")).color(p.muted).size(13.0));
        ui.add(TextEdit::singleline(email).hint_text(RichText::new("nom@exemple.be").color(p.muted)).margin(vec2(12.0, 8.0)).desired_width(f32::INFINITY));
        say(
            ui,
            t!(
                "Avec une adresse, MyMemory traduit jusqu'à 50 000 caractères par jour au lieu de 5 000. Elle lui est alors envoyée avec chaque traduction.",
                "With an address, MyMemory translates up to 50,000 characters a day instead of 5,000. It is then sent to it with each translation.",
                "Met een adres vertaalt MyMemory tot 50.000 tekens per dag in plaats van 5.000. Het wordt dan bij elke vertaling meegestuurd."
            ),
            p.muted,
        );
        if chosen.agreed
            && button(ui, p, t!("Redemander avant la prochaine traduction", "Ask again before the next translation", "Opnieuw vragen voor de volgende vertaling"), Look::Link, true).clicked()
        {
            chosen.agreed = false;
        }
    });

    heading(ui, t!("Fermeture", "Quitting", "Afsluiten"));
    ui.checkbox(&mut chosen.ask, text(t!("Demander avant de quitter l'application", "Ask before quitting the app", "Vragen voordat de app afsluit")));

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
        State::Missing(version) => (
            tf!(
                "La version {version} est publiée, mais son fichier pour cet ordinateur manque encore. L'application réessaiera d'elle-même, il n'y a rien à faire de votre côté.",
                "Version {version} is published, but its file for this computer is still missing. The app will try again by itself, there is nothing for you to do.",
                "Versie {version} is gepubliceerd, maar het bestand voor deze computer ontbreekt nog. De app probeert het vanzelf opnieuw, je hoeft niets te doen."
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
