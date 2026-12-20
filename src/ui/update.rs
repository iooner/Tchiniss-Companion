//! Bandeau en haut de la fenêtre quand une nouvelle version est publiée.

use super::*;
use crate::update::Update;

#[derive(Default)]
pub struct News {
    /// Absent en démonstration et pendant les contrôles, qui ne demandent rien à GitHub.
    pub watch: Option<mpsc::Receiver<Update>>,
    pub found: Option<Update>,
    /// Le téléchargement a été confié au navigateur.
    pub asked: bool,
    /// Version que la personne ne veut plus voir jusqu'au prochain lancement.
    pub later: Option<String>,
}

impl News {
    pub fn read(&mut self) {
        while let Some(update) = self.watch.as_ref().and_then(|w| w.try_recv().ok()) {
            if self.later.as_ref() != Some(&update.version) && self.found.as_ref() != Some(&update) {
                (self.found, self.asked) = (Some(update), false);
            }
        }
    }

    /// Demandée par la personne : elle revient même si elle avait été remise à plus tard.
    pub fn offer(&mut self, update: Update) {
        (self.found, self.asked, self.later) = (Some(update), false, None);
    }
}

impl App {
    /// Dessine le bandeau s'il y a lieu et renvoie la place qui reste dessous.
    pub(super) fn update_band(&mut self, ui: &mut Ui, area: Rect) -> Rect {
        let Some(update) = self.news.found.clone() else { return area };
        let p = self.p;
        let text = if self.news.asked {
            t!(
                "Le téléchargement s'ouvre dans votre navigateur. Ensuite, fermez l'application et remplacez-la par la nouvelle.",
                "The download opens in your browser. Then close the app and replace it with the new one.",
                "De download opent in je browser. Sluit daarna de app en vervang ze door de nieuwe."
            )
            .to_owned()
        } else {
            tf!("La version {} est disponible.", "Version {} is available.", "Versie {} is beschikbaar.", update.version)
        };
        // Les boutons à droite, le texte dans la place qui reste.
        let room = if self.news.asked { 110.0 } else { 250.0 };
        let text = ui.painter().layout(text, medium(13.5), p.on_accent, area.width() - 40.0 - room);
        let band = Rect::from_min_size(area.min, vec2(area.width(), (text.size().y + 22.0).max(46.0)));
        ui.painter().rect_filled(band, 0.0, p.accent);
        ui.painter().galley(pos2(band.left() + 20.0, band.center().y - text.size().y / 2.0), text, p.on_accent);

        let mut right = band.right() - 16.0;
        let mut press = |ui: &mut Ui, label: &str, full: bool| {
            let ink = if full { p.accent } else { p.on_accent };
            let text = ui.painter().layout_no_wrap(label.to_owned(), medium(13.5), ink);
            let size = vec2(text.size().x + if full { 28.0 } else { 16.0 }, 30.0);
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
            finish(ui, &p, response, spot, label, true).clicked()
        };
        if self.news.asked {
            if press(ui, t!("Fermer", "Close", "Sluiten"), false) {
                self.dismiss_update();
            }
        } else {
            if press(ui, t!("Télécharger", "Download", "Downloaden"), true) {
                self.download_update(&ui.ctx().clone());
            }
            if press(ui, t!("Plus tard", "Later", "Later"), false) {
                self.dismiss_update();
            }
        }
        area.with_min_y(band.bottom())
    }

    /// Confie le fichier au navigateur ; le bandeau dit ensuite quoi en faire.
    pub(super) fn download_update(&mut self, ctx: &egui::Context) {
        if let Some(update) = &self.news.found {
            ctx.open_url(egui::OpenUrl::new_tab(&update.file));
            self.news.asked = true;
        }
    }

    fn dismiss_update(&mut self) {
        self.news.later = self.news.found.take().map(|u| u.version);
    }
}
