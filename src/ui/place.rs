//! Position du module : sur la carte, ou celle de l'ordinateur.

use super::links::us;
use super::*;
use crate::geoloc;
use crate::map::{self, View};
use std::sync::mpsc::TryRecvError;

/// Réglage en cours, tant qu'il n'est pas enregistré dans le module.
#[derive(Default)]
pub struct Placing {
    pub spot: Option<(f64, f64)>,
    within: Option<f64>,
    view: Option<View>,
    asking: Option<std::sync::mpsc::Receiver<geoloc::Answer>>,
    /// Demandé au lancement : inutile d'aller plus loin si le module n'a pas bougé.
    from_offer: bool,
}

impl App {
    /// Le module vient de se décrire : s'il a pris la nouvelle position, le réglage est terminé.
    pub(super) fn place_confirmed(&mut self) {
        let theirs = self.live.as_ref().and_then(|l| l.me.as_ref()?.position);
        let same = |(a, b): ((f64, f64), (f64, f64))| (a.0 - b.0).abs() < 1e-5 && (a.1 - b.1).abs() < 1e-5;
        if self.place.spot.zip(theirs).is_some_and(same) {
            (self.place.spot, self.place.within) = (None, None);
            // Le module fait foi : la position gardée seulement ici n'a plus lieu d'être.
            if let Some(history) = self.history() {
                history.place = None;
            }
            (self.map_view, self.node_view) = (None, None);
            self.touch();
        }
    }

    pub(super) fn watch_place(&mut self) {
        let Some(asking) = &self.place.asking else { return };
        let answer = match asking.try_recv() {
            Ok(answer) => answer,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(t!("La recherche de position s'est interrompue.", "The position search was interrupted.", "Het zoeken naar de positie is onderbroken.").into()),
        };
        self.place.asking = None;
        let module = self.live.as_ref().and_then(|l| l.me.as_ref()?.position);
        let from_offer = std::mem::take(&mut self.place.from_offer);
        match answer {
            Ok(place) if from_offer && module.is_some_and(|at| unmoved(at, &place)) => {
                self.say(t!("Votre module a déjà la bonne position.", "Your module already has the right position.", "Je module heeft al de juiste positie."))
            }
            Ok(place) => (self.place.spot, self.place.within, self.place.view) = (Some(place.at), Some(place.within), None),
            Err(why) => self.say(why),
        }
    }

    /// Proposition faite au lancement, en haut de la fenêtre. Renvoie la place qui reste en dessous.
    pub(super) fn place_offer(&mut self, ui: &mut Ui, area: Rect) -> Rect {
        let p = self.p;
        let known = self.live.as_ref().and_then(|l| l.me.as_ref()?.position).is_some();
        let text = if known {
            t!(
                "Votre module a changé de place ? Mettez sa position à jour avec celle de cet ordinateur.",
                "Has your module moved? Update its position with this computer's.",
                "Is je module verplaatst? Werk de positie bij met die van deze computer."
            )
        } else {
            t!(
                "Votre module ne connaît pas sa position. Donnez-lui celle de cet ordinateur.",
                "Your module does not know its position. Give it this computer's.",
                "Je module kent zijn positie niet. Geef hem die van deze computer."
            )
        };
        let text = ui.painter().layout(text.to_owned(), medium(13.5), p.ink, area.width() - 56.0);
        let band = Rect::from_min_size(area.min, vec2(area.width(), text.size().y + 64.0));
        ui.painter().rect_filled(band, 0.0, p.tint);
        ui.painter().galley(band.min + vec2(28.0, 12.0), text.clone(), p.ink);
        let buttons = Rect::from_min_max(pos2(band.left() + 28.0, band.bottom() - 44.0), band.max);
        ui.scope_builder(UiBuilder::new().id_salt("place-offer").max_rect(buttons).layout(Layout::left_to_right(Align::Min)), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let spot = ui.allocate_exact_size(vec2(118.0, 32.0), Sense::hover()).0;
            let update = t!("Mettre à jour", "Update", "Bijwerken");
            let id = ui.scope_id().with("update");
            let response = ui.interact(spot, id, Sense::click());
            ui.painter().rect_filled(spot, 9.0, p.accent.gamma_multiply(if response.hovered() { 0.88 } else { 1.0 }));
            ui.painter().text(spot.center(), Align2::CENTER_CENTER, update, medium(13.5), p.on_accent);
            if finish(ui, &p, response, spot, update, true).clicked() {
                (self.offer_place, self.pane) = (false, Pane::Module);
                self.place.from_offer = true;
                self.place.asking = Some(geoloc::locate(ui.ctx().clone()));
            }
            ui.vertical(|ui| {
                ui.add_space(3.0);
                ui.horizontal(|ui| {
                    if button(ui, &p, t!("Pas maintenant", "Not now", "Niet nu"), Look::Link, true).clicked() {
                        self.offer_place = false;
                    }
                    if button(ui, &p, t!("Ne plus demander", "Don't ask again", "Niet meer vragen"), Look::Link, true).clicked() {
                        (self.offer_place, self.store.no_place_offer) = (false, true);
                        self.touch();
                    }
                });
            });
        });
        area.with_min_y(band.bottom())
    }

    pub(super) fn place_section(&mut self, ui: &mut Ui, me: &SelfInfo) {
        let p = self.p;
        let online = self.online();
        let kept = self.history_ref().and_then(|h| h.place);
        let known = me.position.or(kept);
        let text = match (self.place.spot, me.position) {
            (Some(_), _) => t!("Vérifiez l'emplacement, puis enregistrez-le dans le module.", "Check the spot, then save it to the module.", "Controleer de plek en sla ze daarna op in de module."),
            (None, Some(_)) => t!("Cliquez sur la carte pour la modifier.", "Click on the map to change it.", "Klik op de kaart om ze te wijzigen."),
            (None, None) => t!(
                "Votre module ne connaît pas sa position. Cliquez sur la carte à l'endroit où il se trouve.",
                "Your module does not know its position. Click on the map where it is.",
                "Je module kent zijn positie niet. Klik op de kaart waar hij staat."
            ),
        };
        self.section(ui, t!("Position du module", "Module position", "Positie van de module"), text);

        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 270.0), Sense::hover());
        let shown = self.place.spot.or(known);
        let points: Vec<(f64, f64)> = match (shown, &self.live) {
            (Some(at), _) => vec![at],
            (None, Some(live)) => live.nodes.iter().filter_map(|n| n.contact.position).collect(),
            _ => vec![],
        };
        let mut view = self.place.view.unwrap_or_else(|| View::fit(&points, rect.size()));
        let ground = map::navigate(ui, rect, &mut view, false);
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        self.tiles.draw(&painter, rect, &view, &p, ui.visuals().dark_mode);
        if let Some(at) = shown {
            let name = if self.place.spot.is_some() { t!("Nouvelle position", "New position", "Nieuwe positie") } else { t!("Votre module", "Your module", "Je module") };
            us(&painter, &p, view.project(rect, at), name, false);
        }
        if ground.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        }
        let again = map::controls(ui, &p, rect, &mut view, self.tiles.offline());
        ui.painter().rect_stroke(rect, 0.0, Stroke::new(1.0, p.line), egui::StrokeKind::Inside);
        if let Some(at) = ground.interact_pointer_pos().filter(|_| ground.clicked()) {
            (self.place.spot, self.place.within) = (Some(view.unproject(rect, at)), None);
        }
        self.place.view = (!again).then_some(view);

        ui.add_space(4.0);
        if let Some(within) = self.place.within {
            let text = tf!(
                "Trouvée à {} m près. Cliquez sur la carte pour l'ajuster.",
                "Found to within {} m. Click on the map to adjust it.",
                "Gevonden tot op {} m. Klik op de kaart om bij te stellen.",
                (within / 10.0).ceil() * 10.0
            );
            ui.label(RichText::new(text).color(p.muted).size(13.0));
        }
        ui.horizontal_wrapped(|ui| {
            if let Some((lat, lon)) = self.place.spot {
                if button(ui, &p, t!("Enregistrer dans le module", "Save to the module", "Opslaan in de module"), Look::Primary, online).clicked() {
                    self.send(Command::SetPosition { lat, lon });
                }
                if button(ui, &p, t!("Annuler", "Cancel", "Annuleren"), Look::Quiet, true).clicked() {
                    (self.place.spot, self.place.within, self.place.view) = (None, None, None);
                }
            }
            if geoloc::AVAILABLE {
                let asking = self.place.asking.is_some();
                let label = if asking {
                    t!("Recherche de la position…", "Finding the position…", "Positie zoeken…")
                } else {
                    t!("Position de cet ordinateur", "This computer's position", "Positie van deze computer")
                };
                if button(ui, &p, label, Look::Quiet, !asking)
                    .on_hover_text(t!("macOS vous demandera votre accord la première fois.", "macOS will ask for your permission the first time.", "macOS vraagt de eerste keer je toestemming."))
                    .clicked()
                {
                    self.place.asking = Some(geoloc::locate(ui.ctx().clone()));
                }
            }
        });

        if geoloc::AVAILABLE
            && self.store.no_place_offer
            && button(ui, &p, t!("Me le proposer à chaque lancement", "Offer it every time the app starts", "Dit bij elke start voorstellen"), Look::Link, true).clicked()
        {
            self.store.no_place_offer = false;
            self.touch();
        }

        // Dire franchement qui verra cette position, avant de l'enregistrer.
        let shares = me.sharing.position != 0;
        let text = if shares {
            t!(
                "Votre module joint cette position à ses annonces : tout le réseau peut la voir.",
                "Your module includes this position in its adverts: the whole network can see it.",
                "Je module zet deze positie in zijn aankondigingen: het hele netwerk kan ze zien."
            )
        } else {
            t!(
                "Cette position reste dans votre module : elle n'est pas jointe à ses annonces.",
                "This position stays in your module: it is not included in its adverts.",
                "Deze positie blijft in je module: ze staat niet in de aankondigingen."
            )
        };
        ui.add(egui::Label::new(RichText::new(text).color(if shares { p.warn } else { p.muted }).size(13.0)).wrap());
        if button(
            ui,
            &p,
            if shares {
                t!("Ne plus partager ma position", "Stop sharing my position", "Mijn positie niet meer delen")
            } else {
                t!("Partager ma position avec le réseau", "Share my position with the network", "Mijn positie delen met het netwerk")
            },
            Look::Link,
            online,
        )
        .clicked()
        {
            let mut sharing = me.sharing;
            sharing.position = !shares as u8;
            self.send(Command::SetSharing(sharing));
        }
    }
}

/// La mesure de l'ordinateur n'est jamais exacte : en deçà de son incertitude, rien n'a bougé.
fn unmoved(module: (f64, f64), place: &geoloc::Place) -> bool {
    distance_km(module, place.at) * 1000.0 <= place.within.clamp(50.0, 500.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_difference_is_not_a_move() {
        let place = |at, within| geoloc::Place { at, within };
        assert!(unmoved((50.6415, 5.5715), &place((50.6417, 5.5715), 35.0)));
        assert!(!unmoved((50.6415, 5.5715), &place((50.6440, 5.5715), 35.0)));
        // Une mesure très vague ne suffit pas à conclure que rien n'a changé.
        assert!(!unmoved((50.6415, 5.5715), &place((50.6500, 5.5715), 5_000.0)));
    }
}
