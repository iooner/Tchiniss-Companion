//! « Traduire » sous un message écrit dans une autre langue que celle de l'application.
//! Rien ne part sur internet avant le clic, et le premier clic dit d'abord où va le texte.

use super::*;
use crate::translate::{self, Problem};

/// Une traduction demandée, puis reçue.
pub enum Translated {
    Busy(mpsc::Receiver<Result<String, Problem>>),
    Done(String),
}

/// Ce que le lien sous un message propose.
#[derive(Clone, Copy, Default, PartialEq)]
pub enum Offer {
    #[default]
    None,
    Translate,
    Busy,
}

/// Ce qui part, et chez qui : dit avant la première traduction et dans les réglages.
pub fn warning() -> String {
    tf!(
        "Rien ne part avant votre clic sur « Traduire ». Le texte du message est alors envoyé sur internet au service {}, avec l'adresse IP de cet ordinateur. Ni l'auteur, ni vos contacts, ni votre position ne sont envoyés.",
        "Nothing is sent before you click “Translate”. The message text is then sent over the internet to the {} service, with this computer's IP address. Neither the author, nor your contacts, nor your position are sent.",
        "Er vertrekt niets voor je op ‘Vertalen’ klikt. De tekst van het bericht wordt dan via internet naar de dienst {} gestuurd, samen met het IP-adres van deze computer. De auteur, je contacten en je positie worden niet verstuurd.",
        translate::SERVICE
    )
}

/// Code à deux lettres de la langue de l'application.
fn ours() -> &'static str {
    match crate::lang::get() {
        crate::lang::Lang::French => "fr",
        crate::lang::Lang::English => "en",
        crate::lang::Lang::Dutch => "nl",
    }
}

impl App {
    /// Reconnaît, une fois pour toutes, la langue des messages reçus dans cette conversation.
    pub(super) fn learn_languages(&mut self, conv: &str) {
        let Some(history) = self.history_ref() else { return };
        let unknown: Vec<(u64, String)> = history.messages.iter().filter(|m| m.conv == conv && !m.mine() && !self.languages.contains_key(&m.id)).map(|m| (m.id, m.text.clone())).collect();
        for (id, text) in unknown {
            self.languages.insert(id, translate::language_of(&text));
        }
    }

    /// Le lien à montrer sous un message, et sa traduction si elle est là.
    pub(super) fn offer(&self, id: u64) -> (Offer, Option<&str>) {
        match self.translations.get(&id) {
            Some(Translated::Done(text)) => (Offer::None, Some(text.as_str())),
            Some(Translated::Busy(_)) => (Offer::Busy, None),
            None if self.store.no_translate => (Offer::None, None),
            None => match self.languages.get(&id).copied().flatten() {
                Some(language) if language != ours() => (Offer::Translate, None),
                _ => (Offer::None, None),
            },
        }
    }

    /// Clic sur « Traduire » : d'abord l'accord, la première fois.
    pub(super) fn ask_translation(&mut self, id: u64, ctx: &egui::Context) {
        if self.store.translate_agreed {
            self.start_translation(id, ctx);
        } else {
            self.consent = Some(id);
        }
    }

    fn start_translation(&mut self, id: u64, ctx: &egui::Context) {
        let Some(text) = self.history_ref().and_then(|h| h.messages.iter().find(|m| m.id == id)).map(|m| m.text.clone()) else { return };
        let Some(from) = self.languages.get(&id).copied().flatten() else { return };
        let to = ours();
        let email = Some(self.store.translate_email.trim().to_owned()).filter(|e| e.contains('@'));
        let (answer, waiting) = mpsc::channel();
        let ctx = ctx.clone();
        let started = std::thread::Builder::new().name("traduction".into()).spawn(move || {
            let _ = answer.send(translate::fetch(&text, from, to, email.as_deref()));
            ctx.request_repaint();
        });
        if started.is_ok() {
            self.translations.insert(id, Translated::Busy(waiting));
        }
    }

    pub(super) fn hide_translation(&mut self, id: u64) {
        self.translations.remove(&id);
    }

    /// Les traductions arrivées, ou ce qui les a empêchées.
    pub(super) fn translations_arrived(&mut self) {
        let mut problem = None;
        self.translations.retain(|_, t| {
            let Translated::Busy(waiting) = t else { return true };
            match waiting.try_recv() {
                Ok(Ok(text)) => {
                    *t = Translated::Done(text);
                    true
                }
                Ok(Err(why)) => {
                    problem = Some(why);
                    false
                }
                Err(mpsc::TryRecvError::Empty) => true,
                Err(mpsc::TryRecvError::Disconnected) => false,
            }
        });
        if let Some(why) = problem {
            self.say(match why {
                Problem::Unreachable => t!(
                    "Le service de traduction ne répond pas. Vérifiez votre connexion à internet, puis réessayez.",
                    "The translation service is not answering. Check your internet connection, then try again.",
                    "De vertaaldienst antwoordt niet. Controleer je internetverbinding en probeer het opnieuw."
                ),
                Problem::Quota => t!(
                    "La limite de traductions du jour est atteinte. Réessayez demain, ou indiquez une adresse e-mail dans les réglages.",
                    "Today's translation limit is reached. Try again tomorrow, or give an email address in the settings.",
                    "De vertaallimiet van vandaag is bereikt. Probeer het morgen opnieuw, of geef een e-mailadres op in de instellingen."
                ),
                Problem::Refused => t!("Ce message n'a pas pu être traduit.", "This message could not be translated.", "Dit bericht kon niet worden vertaald."),
            });
        }
    }

    /// Avant la première traduction : où part le texte.
    pub(super) fn consent_window(&mut self, ctx: &egui::Context) {
        let Some(id) = self.consent else { return };
        let p = self.p;
        let width = 420.0_f32.min(ctx.content_rect().width() - 96.0);
        let frame = egui::Frame::new().fill(p.bg).corner_radius(16.0).stroke(Stroke::new(1.0, p.line)).inner_margin(24.0);
        let (mut go, mut close) = (false, false);
        let email = !self.store.translate_email.trim().is_empty();
        let modal = egui::Modal::new(egui::Id::unique("translate-consent")).frame(frame).backdrop_color(egui::Color32::from_black_alpha(110)).show(ctx, |ui| {
            ui.set_width(width);
            ui.add(egui::Label::new(RichText::new(t!("Traduire avec un service en ligne ?", "Translate with an online service?", "Vertalen met een onlinedienst?")).font(bold(18.0))).wrap());
            ui.add_space(4.0);
            let mut text = tf!(
                "Pour être traduit, le texte de ce message va quitter l'application : il sera envoyé sur internet au service {}, avec l'adresse IP de cet ordinateur. Ni l'auteur, ni vos contacts, ni votre position ne sont envoyés.",
                "To be translated, this message's text will leave the app: it will be sent over the internet to the {} service, with this computer's IP address. Neither the author, nor your contacts, nor your position are sent.",
                "Om vertaald te worden, verlaat de tekst van dit bericht de app: hij wordt via internet naar de dienst {} gestuurd, samen met het IP-adres van deze computer. De auteur, je contacten en je positie worden niet verstuurd.",
                translate::SERVICE
            );
            text.push(' ');
            text.push_str(if email {
                t!(
                    "L'adresse e-mail indiquée dans les réglages est envoyée aussi.",
                    "The email address given in the settings is sent too.",
                    "Het e-mailadres uit de instellingen wordt ook verstuurd."
                )
            } else {
                t!(
                    "Le service traduit gratuitement environ 5 000 caractères par jour.",
                    "The service translates about 5,000 characters a day for free.",
                    "De dienst vertaalt gratis ongeveer 5.000 tekens per dag."
                )
            });
            ui.add(egui::Label::new(RichText::new(text).color(p.muted).size(13.5)).wrap());
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(
                    RichText::new(t!(
                        "Cette question n'est posée qu'une fois. Les réglages permettent de ne plus proposer la traduction.",
                        "You are only asked once. The settings let you stop offering translation.",
                        "Dit wordt maar één keer gevraagd. In de instellingen kun je vertalen niet meer laten voorstellen."
                    ))
                    .color(p.muted)
                    .size(13.0),
                )
                .wrap(),
            );
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                go = button(ui, &p, t!("Traduire", "Translate", "Vertalen"), Look::Primary, true).clicked();
                close = button(ui, &p, t!("Annuler", "Cancel", "Annuleren"), Look::Quiet, true).clicked();
            });
        });
        if go {
            self.consent = None;
            self.store.translate_agreed = true;
            self.touch();
            self.start_translation(id, ctx);
        } else if close || modal.should_close() {
            self.consent = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Le lien n'apparaît que pour une autre langue, et le premier clic ne fait que poser la question.
    #[test]
    fn translate_is_offered_for_another_language_and_asks_first() {
        let ctx = egui::Context::default();
        let mut app = App::new(&ctx, Options { demo: true, ..Default::default() });
        super::super::channels::tests::wait(&mut app, &ctx, |app| app.phase == Phase::Ready);
        let conv = channel_conv("Public");
        let t = now();
        let history = app.history().unwrap();
        history.receive(conv.clone(), Some("Hans".into()), "Hallo zusammen, ist jemand heute Abend auf dem Berg unterwegs?".into(), t, t as i64, Some(1), None);
        history.receive(conv.clone(), Some("Luc".into()), "Bonjour à tous, je monte ce soir avec mon antenne.".into(), t, t as i64, Some(1), None);
        let ids: Vec<u64> = history.messages.iter().rev().take(2).map(|m| m.id).collect();
        let (french, german) = (ids[0], ids[1]);
        app.learn_languages(&conv);
        assert!(app.offer(german).0 == Offer::Translate);
        assert!(app.offer(french).0 == Offer::None, "déjà dans la langue de l'application");

        app.ask_translation(german, &ctx);
        assert_eq!(app.consent, Some(german), "la première fois, on demande");
        assert!(app.translations.is_empty(), "rien ne part avant l'accord");

        app.translations.insert(german, Translated::Done("Hello everyone".into()));
        assert!(app.offer(german) == (Offer::None, Some("Hello everyone")));
        app.store.no_translate = true;
        app.hide_translation(german);
        assert!(app.offer(german).0 == Offer::None, "plus proposé quand c'est coupé");
    }
}
