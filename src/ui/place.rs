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
            Err(TryRecvError::Disconnected) => Err("La recherche de position s'est interrompue.".into()),
        };
        self.place.asking = None;
        match answer {
            Ok(place) => (self.place.spot, self.place.within, self.place.view) = (Some(place.at), Some(place.within), None),
            Err(why) => self.say(why),
        }
    }

    pub(super) fn place_section(&mut self, ui: &mut Ui, me: &SelfInfo) {
        let p = self.p;
        let online = self.online();
        let kept = self.history_ref().and_then(|h| h.place);
        let known = me.position.or(kept);
        let text = match (self.place.spot, me.position) {
            (Some(_), _) => "Vérifiez l'emplacement, puis enregistrez-le dans le module.",
            (None, Some(_)) => "Cliquez sur la carte pour la modifier.",
            (None, None) => "Votre module ne connaît pas sa position. Cliquez sur la carte à l'endroit où il se trouve.",
        };
        self.section(ui, "Position du module", text);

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
            let name = if self.place.spot.is_some() { "Nouvelle position" } else { "Votre module" };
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
            let text = format!("Trouvée à {} m près. Cliquez sur la carte pour l'ajuster.", (within / 10.0).ceil() * 10.0);
            ui.label(RichText::new(text).color(p.muted).size(13.0));
        }
        ui.horizontal_wrapped(|ui| {
            if let Some((lat, lon)) = self.place.spot {
                if button(ui, &p, "Enregistrer dans le module", Look::Primary, online).clicked() {
                    self.send(Command::SetPosition { lat, lon });
                }
                if button(ui, &p, "Annuler", Look::Quiet, true).clicked() {
                    (self.place.spot, self.place.within, self.place.view) = (None, None, None);
                }
            }
            if geoloc::AVAILABLE {
                let asking = self.place.asking.is_some();
                let label = if asking { "Recherche de la position…" } else { "Position de cet ordinateur" };
                if button(ui, &p, label, Look::Quiet, !asking).on_hover_text("macOS vous demandera votre accord la première fois.").clicked() {
                    self.place.asking = Some(geoloc::locate(ui.ctx().clone()));
                }
            }
        });

        // Dire franchement qui verra cette position, avant de l'enregistrer.
        let shares = me.sharing.position != 0;
        let text = if shares {
            "Votre module joint cette position à ses annonces : tout le réseau peut la voir."
        } else {
            "Cette position reste dans votre module : elle n'est pas jointe à ses annonces."
        };
        ui.add(egui::Label::new(RichText::new(text).color(if shares { p.warn } else { p.muted }).size(13.0)).wrap());
        if button(ui, &p, if shares { "Ne plus partager ma position" } else { "Partager ma position avec le réseau" }, Look::Link, online).clicked() {
            let mut sharing = me.sharing;
            sharing.position = !shares as u8;
            self.send(Command::SetSharing(sharing));
        }
    }
}
