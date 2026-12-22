//! Icône près de l'horloge, sur macOS et Windows : elle ramène la fenêtre et montre les messages non lus.

use eframe::egui;
use std::sync::{mpsc, Mutex};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

pub enum Wish {
    Show,
    Quit,
}

pub struct Tray {
    icon: TrayIcon,
    wishes: mpsc::Receiver<Wish>,
    shown: Option<(u32, bool)>,
}

fn picture(dot: bool) -> Option<Icon> {
    // La barre des menus de macOS veut une image d'une couleur, qu'elle teinte elle-même ; Windows montre le logo en couleurs.
    let (rgba, size) = if cfg!(target_os = "macos") { (crate::logo::template(36), 36) } else { (crate::logo::pixels(32, dot), 32) };
    Icon::from_rgba(rgba, size, size).ok()
}

impl Tray {
    /// À créer une fois la fenêtre ouverte, sur le fil principal.
    pub fn new(ctx: &egui::Context) -> Option<Tray> {
        let open = MenuItem::with_id("open", t!("Ouvrir Tchiniss Companion", "Open Tchiniss Companion", "Tchiniss Companion openen"), true, None);
        let quit = MenuItem::with_id("quit", t!("Quitter", "Quit", "Afsluiten"), true, None);
        let menu = Menu::new();
        menu.append_items(&[&open, &PredefinedMenuItem::separator(), &quit]).ok()?;
        let builder = TrayIconBuilder::new().with_menu(Box::new(menu)).with_tooltip(crate::APP_NAME);
        // Sous Windows, un clic ramène la fenêtre et le clic droit ouvre le menu ; sur macOS, le clic ouvre le menu, comme partout dans cette barre.
        #[cfg(target_os = "macos")]
        let builder = builder.with_icon_templated(picture(false)?);
        #[cfg(not(target_os = "macos"))]
        let builder = builder.with_icon(picture(false)?).with_menu_on_left_click(false);
        let icon = builder.build().ok()?;
        let (send, wishes) = mpsc::channel();
        let send = Mutex::new(send);
        let wake = ctx.clone();
        let tell = move |wish| {
            if let Ok(send) = send.lock() {
                let _ = send.send(wish);
            }
            wake.request_repaint();
        };
        let tell = std::sync::Arc::new(tell);
        let from_menu = tell.clone();
        MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |event: MenuEvent| match event.id().as_ref() {
            "open" => from_menu(Wish::Show),
            "quit" => from_menu(Wish::Quit),
            _ => {}
        })));
        TrayIconEvent::set_event_handler(Some(move |event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                if !cfg!(target_os = "macos") {
                    tell(Wish::Show);
                }
            }
        }));
        Some(Tray { icon, wishes, shown: None })
    }

    pub fn wish(&self) -> Option<Wish> {
        self.wishes.try_recv().ok()
    }

    /// Nombre de messages non lus, et point rouge s'il en est arrivé pendant que la fenêtre était réduite.
    pub fn show(&mut self, unread: u32, dot: bool) {
        if self.shown == Some((unread, dot)) {
            return;
        }
        let tip = match unread {
            0 => crate::APP_NAME.to_owned(),
            1 => tf!("{} · 1 message non lu", "{} · 1 unread message", "{} · 1 ongelezen bericht", crate::APP_NAME),
            n => tf!("{} · {n} messages non lus", "{} · {n} unread messages", "{} · {n} ongelezen berichten", crate::APP_NAME),
        };
        let _ = self.icon.set_tooltip(Some(tip));
        if cfg!(target_os = "macos") {
            // Le nombre s'écrit à côté de l'icône, comme le font les autres applications de messagerie.
            self.icon.set_title((unread > 0).then(|| unread.to_string()));
        } else if self.shown.is_none_or(|(_, before)| before != dot) {
            let _ = self.icon.set_icon(picture(dot));
        }
        self.shown = Some((unread, dot));
    }
}
