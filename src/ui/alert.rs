//! Prévenir qu'un message est arrivé quand la fenêtre n'est pas regardée : notification, point rouge sur l'icône
//! de la barre des tâches, et icône près de l'horloge.

use super::*;

impl App {
    /// Un message vient d'arriver dans `conv`, qui n'est ni ouverte sous les yeux de la personne, ni en sourdine.
    pub(super) fn alert(&mut self, conv: &str, author: Option<&str>, text: &str) {
        if !self.watched {
            self.unseen = true;
        }
        // Seuls les messages privés font une notification : les canaux publics en feraient trop.
        if !conv.starts_with('@') || self.store.no_notifications || self.options.private() || cfg!(test) {
            return;
        }
        // Plusieurs messages d'affilée de la même personne : une seule notification.
        let now = Instant::now();
        if self.notified.get(conv).is_some_and(|at| now.duration_since(*at) < Duration::from_secs(10)) {
            return;
        }
        self.notified.insert(conv.to_owned(), now);
        let name = author.map(str::to_owned).unwrap_or_else(|| self.conv_name(conv));
        crate::notify::show(&name, &crate::notify::short(text), !self.store.silent);
    }

    /// Point rouge sur l'icône, et icône près de l'horloge à jour.
    pub(super) fn show_activity(&mut self, ctx: &egui::Context) {
        if self.watched {
            self.unseen = false;
        }
        // Une capture ou un contrôle ne touche pas à l'icône.
        let quiet = self.options.screenshot.is_some() || self.options.check_about.is_some() || cfg!(test);
        if quiet {
            return;
        }
        // La barre des tâches de Windows et de Linux montre l'icône de la fenêtre ; macOS a le badge du Dock.
        if !cfg!(target_os = "macos") && self.unseen != self.dotted {
            self.dotted = self.unseen;
            ctx.send_viewport_cmd(egui::ViewportCommand::Icon(Some(Arc::new(crate::logo::icon(self.unseen)))));
        }
        #[cfg(any(target_os = "macos", windows))]
        self.tray(ctx);
    }

    #[cfg(any(target_os = "macos", windows))]
    fn tray(&mut self, ctx: &egui::Context) {
        if !std::mem::replace(&mut self.tray_tried, true) {
            self.tray = crate::tray::Tray::new(ctx);
        }
        let Some(tray) = &mut self.tray else { return };
        tray.show(self.title_unread, self.unseen);
        while let Some(wish) = tray.wish() {
            match wish {
                crate::tray::Wish::Show => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                crate::tray::Wish::Quit => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    quit::MENU_QUIT.store(true, std::sync::atomic::Ordering::Relaxed);
                    ctx.request_repaint();
                }
            }
        }
    }
}
