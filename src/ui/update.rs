//! Bandeau en haut de la fenêtre quand une nouvelle version est prête, à télécharger, ou vient d'être installée.

use super::*;
use crate::install::Why;
use crate::update::{State, Watch};

#[derive(Default)]
pub struct News {
    /// Absent en démonstration et pendant les contrôles, qui ne demandent rien à GitHub.
    pub watch: Option<Watch>,
    pub state: State,
    /// Le téléchargement a été confié au navigateur.
    pub asked: bool,
    /// Version que la personne ne veut plus voir jusqu'au prochain lancement.
    pub later: Option<String>,
    /// Rouvrir l'application après l'avoir quittée.
    pub restart: bool,
    /// Une mise à jour sans nouveauté à montrer vient d'être installée.
    pub fresh: bool,
}

enum Act {
    Restart,
    Download,
    Dismiss,
}

impl News {
    pub fn read(&mut self) {
        while let Some(state) = self.watch.as_ref().and_then(|w| w.states.try_recv().ok()) {
            self.hear(state);
        }
    }

    pub fn hear(&mut self, state: State) {
        if self.state != state {
            (self.state, self.asked) = (state, false);
        }
    }

    /// Version dont parle le bandeau.
    fn version(&self) -> Option<&String> {
        match &self.state {
            State::Ready(version) => Some(version),
            State::Manual(update, _) => Some(&update.version),
            _ => None,
        }
    }

    fn text(&self) -> Option<String> {
        if self.version().is_none() || self.version() == self.later.as_ref() {
            let ours = crate::VERSION;
            return self.fresh.then(|| {
                tf!("L'application est à jour : vous avez maintenant la version {ours}.", "The app is up to date: you now have version {ours}.", "De app is bijgewerkt: je hebt nu versie {ours}.")
            });
        }
        Some(match &self.state {
            State::Ready(version) => tf!(
                "La version {version} est prête. Elle s'installera quand vous quitterez l'application.",
                "Version {version} is ready. It will be installed when you quit the app.",
                "Versie {version} staat klaar. Ze wordt geïnstalleerd wanneer je de app afsluit."
            ),
            _ if self.asked => t!(
                "Le téléchargement s'ouvre dans votre navigateur. Ensuite, fermez l'application et remplacez-la par la nouvelle.",
                "The download opens in your browser. Then close the app and replace it with the new one.",
                "De download opent in je browser. Sluit daarna de app en vervang ze door de nieuwe."
            )
            .to_owned(),
            State::Manual(update, why) => {
                let found = tf!("La version {} est disponible.", "Version {} is available.", "Versie {} is beschikbaar.", update.version);
                match obstacle(*why) {
                    Some(why) => format!("{found} {why}"),
                    None => found,
                }
            }
            _ => return None,
        })
    }
}

/// Ce qui empêche les mises à jour de s'installer seules, et comment y remédier.
pub fn obstacle(why: Why) -> Option<&'static str> {
    match why {
        Why::Moved => Some(t!(
            "Pour que les mises à jour s'installent seules, quittez l'application et glissez-la dans le dossier Applications.",
            "For updates to install by themselves, quit the app and drag it into the Applications folder.",
            "Sluit de app en sleep ze naar de map Apps, zodat updates vanzelf worden geïnstalleerd."
        )),
        Why::Protected => Some(t!(
            "Elle ne peut pas s'installer seule, car l'application se trouve dans un dossier protégé.",
            "It cannot install by itself, because the app is in a protected folder.",
            "Ze kan niet vanzelf worden geïnstalleerd, omdat de app in een beveiligde map staat."
        )),
        Why::Failed => Some(t!("L'installation automatique n'a pas abouti.", "The automatic installation did not work.", "De automatische installatie is niet gelukt.")),
        Why::Homemade => None,
    }
}

impl App {
    /// Dessine le bandeau s'il y a lieu et renvoie la place qui reste dessous.
    pub(super) fn update_band(&mut self, ui: &mut Ui, area: Rect) -> Rect {
        let Some(text) = self.news.text() else { return area };
        let p = self.p;
        let close = (t!("Fermer", "Close", "Sluiten"), false, Act::Dismiss);
        let later = (t!("Plus tard", "Later", "Later"), false, Act::Dismiss);
        let current = self.news.version().is_some() && self.news.version() != self.news.later.as_ref();
        let buttons = match &self.news.state {
            State::Ready(_) if current => vec![(t!("Redémarrer maintenant", "Restart now", "Nu opnieuw starten"), true, Act::Restart), later],
            State::Manual(..) if current && !self.news.asked => vec![(t!("Télécharger", "Download", "Downloaden"), true, Act::Download), later],
            _ => vec![close],
        };
        // Les boutons à droite, le texte dans la place qui reste.
        let buttons: Vec<_> = buttons
            .into_iter()
            .map(|(label, full, act)| {
                let ink = if full { p.accent } else { p.on_accent };
                let text = ui.painter().layout_no_wrap(label.to_owned(), medium(13.5), ink);
                let size = vec2(text.size().x + if full { 28.0 } else { 16.0 }, 30.0);
                (label, full, act, ink, text, size)
            })
            .collect();
        let room: f32 = buttons.iter().map(|b| b.5.x + 8.0).sum();
        let text = ui.painter().layout(text, medium(13.5), p.on_accent, area.width() - 52.0 - room);
        let band = Rect::from_min_size(area.min, vec2(area.width(), (text.size().y + 22.0).max(46.0)));
        ui.painter().rect_filled(band, 0.0, p.accent);
        ui.painter().galley(pos2(band.left() + 20.0, band.center().y - text.size().y / 2.0), text, p.on_accent);

        let mut right = band.right() - 16.0;
        let mut pressed = None;
        for (label, full, act, ink, text, size) in buttons {
            let spot = Rect::from_min_size(pos2(right - size.x, band.center().y - size.y / 2.0), size);
            right = spot.left() - 8.0;
            let response = ui.interact(spot, ui.scope_id().with(("update", full)), Sense::click());
            let strength = match (full, response.hovered()) {
                (true, false) => 1.0,
                (true, true) => 0.88,
                (false, true) => 0.16,
                (false, false) => 0.0,
            };
            ui.painter().rect_filled(spot, 9.0, p.on_accent.gamma_multiply(strength));
            ui.painter().galley(spot.center() - text.size() / 2.0, text, ink);
            if finish(ui, &p, response, spot, label, true).clicked() {
                pressed = Some(act);
            }
        }
        match pressed {
            Some(Act::Restart) => self.restart(ui.ctx()),
            Some(Act::Download) => self.download_update(ui.ctx()),
            Some(Act::Dismiss) if current => self.news.later = self.news.version().cloned(),
            Some(Act::Dismiss) => self.news.fresh = false,
            None => {}
        }
        area.with_min_y(band.bottom())
    }

    /// Confie le fichier au navigateur ; le bandeau dit ensuite quoi en faire.
    pub(super) fn download_update(&mut self, ctx: &egui::Context) {
        if let State::Manual(update, _) = &self.news.state {
            ctx.open_url(egui::OpenUrl::new_tab(&update.file));
            (self.news.asked, self.news.later) = (true, None);
        }
    }

    /// La version prête se met en place à la fermeture.
    pub(super) fn restart(&mut self, ctx: &egui::Context) {
        self.news.restart = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    pub(super) fn look_for_update(&mut self, ctx: &egui::Context) {
        self.news.hear(State::Asking);
        self.news.later = None;
        match &self.news.watch {
            Some(watch) => watch.ask(),
            // En démonstration, on ne le demande à GitHub que si la personne le veut, et rien ne s'installe.
            None => self.news.watch = Some(crate::update::watch(ctx.clone(), crate::VERSION.into(), Err(Why::Homemade))),
        }
    }

    /// Dernière chose faite avant de se fermer, une fois tout enregistré.
    pub(super) fn install_update(&self) {
        let Ok(place) = &self.installer else { return };
        // Remplacée à la main entre-temps : on n'y touche pas. Un échec est retenu et signalé au lancement suivant.
        if !self.outdated {
            let _ = place.apply(self.options.check_install.as_deref().unwrap_or(crate::VERSION));
        }
        if self.news.restart {
            let _ = place.relaunch();
        }
    }
}
