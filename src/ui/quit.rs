//! Confirmation avant de quitter : fermer l'application coupe aussi le module, et donc l'arrivée des messages.

use super::*;
use std::sync::atomic::{AtomicBool, Ordering};

/// « Quitter » choisi dans le menu de macOS, qui ne passe pas par la fenêtre.
pub static MENU_QUIT: AtomicBool = AtomicBool::new(false);

impl App {
    /// Faut-il demander ? Jamais pour « Redémarrer maintenant », ni pendant une démonstration ou un contrôle.
    fn asks_before_quit(&self) -> bool {
        self.ask_quit && !self.store.no_quit_question && !self.news.restart
    }

    /// Retient une fermeture demandée, le temps que la personne la confirme.
    pub(super) fn hold_close(&mut self, ctx: &egui::Context) {
        let menu = MENU_QUIT.swap(false, Ordering::Relaxed);
        let window = ctx.input(|i| i.viewport().close_requested());
        if !menu && !window {
            return;
        }
        if self.may_quit || !self.asks_before_quit() {
            if menu {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            return;
        }
        if window {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        self.quitting = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    }

    pub(super) fn quit_window(&mut self, ctx: &egui::Context) {
        if !self.quitting {
            return;
        }
        let p = self.p;
        let width = 400.0_f32.min(ctx.content_rect().width() - 96.0);
        let frame = egui::Frame::new().fill(p.bg).corner_radius(16.0).stroke(Stroke::new(1.0, p.line)).inner_margin(24.0);
        let (mut quit, mut stay) = (false, false);
        let mut never = self.store.no_quit_question;
        // Une version n'est « prête » que là où elle peut s'installer seule.
        let ready = matches!(self.news.state, crate::update::State::Ready(_));
        let modal = egui::Modal::new(egui::Id::unique("quit")).frame(frame).backdrop_color(egui::Color32::from_black_alpha(110)).show(ctx, |ui| {
            ui.set_width(width);
            ui.label(RichText::new(t!("Quitter l'application ?", "Quit the app?", "De app afsluiten?")).font(bold(18.0)));
            ui.add_space(4.0);
            let text = if self.live.is_some() {
                t!(
                    "Votre module sera déconnecté. Les messages qui arrivent ensuite resteront dans le module jusqu'à la prochaine connexion.",
                    "Your module will be disconnected. Messages that arrive afterwards will wait in the module until the next connection.",
                    "Je module wordt losgekoppeld. Berichten die daarna binnenkomen, wachten in de module tot de volgende verbinding."
                )
            } else {
                t!("L'application va se fermer.", "The app will close.", "De app wordt gesloten.")
            };
            ui.add(egui::Label::new(RichText::new(text).color(p.muted).size(13.5)).wrap());
            if ready {
                ui.add_space(4.0);
                let text = t!(
                    "La nouvelle version prête s'installera en quittant.",
                    "The new version that is ready will be installed as you quit.",
                    "De nieuwe versie die klaarstaat, wordt bij het afsluiten geïnstalleerd."
                );
                ui.add(egui::Label::new(RichText::new(text).color(p.accent).size(13.5)).wrap());
            }
            ui.add_space(10.0);
            ui.checkbox(&mut never, RichText::new(t!("Ne plus demander", "Don't ask again", "Niet meer vragen")).size(13.5));
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                quit = button(ui, &p, t!("Quitter", "Quit", "Afsluiten"), Look::Primary, true).clicked();
                stay = button(ui, &p, t!("Annuler", "Cancel", "Annuleren"), Look::Quiet, true).clicked();
            });
            // Entrée confirme, comme dans les fenêtres du système.
            quit |= ui.input(|i| i.key_pressed(Keyboard::Enter));
        });
        if never != self.store.no_quit_question {
            self.store.no_quit_question = never;
            self.touch();
        }
        if quit {
            (self.quitting, self.may_quit) = (false, true);
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else if stay || modal.should_close() {
            self.quitting = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(app: &mut App, ctx: &egui::Context) -> Vec<egui::ViewportCommand> {
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(980.0, 680.0))), ..Default::default() };
        let mut output = ctx.run_ui(input, |ui| app.hold_close_for_test(ui.ctx()));
        output.textures_delta.clear();
        output.viewport_output.values().flat_map(|v| v.commands.clone()).collect()
    }

    impl App {
        fn hold_close_for_test(&mut self, ctx: &egui::Context) {
            MENU_QUIT.store(true, Ordering::Relaxed);
            self.hold_close(ctx);
        }
    }

    #[test]
    fn quitting_is_confirmed_unless_restarting_or_declined() {
        let ctx = egui::Context::default();
        let mut app = App::new(&ctx, Options { demo: true, ..Default::default() });
        app.ask_quit = true;
        let commands = close(&mut app, &ctx);
        assert!(app.quitting && !commands.contains(&egui::ViewportCommand::Close), "la question n'est pas posée");
        (app.quitting, app.may_quit) = (false, true);
        assert!(close(&mut app, &ctx).contains(&egui::ViewportCommand::Close), "« Quitter » ne ferme pas");
        app.may_quit = false;
        app.news.restart = true;
        assert!(close(&mut app, &ctx).contains(&egui::ViewportCommand::Close) && !app.quitting, "« Redémarrer maintenant » est retenu");
        app.news.restart = false;
        app.store.no_quit_question = true;
        assert!(close(&mut app, &ctx).contains(&egui::ViewportCommand::Close) && !app.quitting, "« Ne plus demander » n'est pas respecté");
    }
}
