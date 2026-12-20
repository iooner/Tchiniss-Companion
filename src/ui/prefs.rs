//! Petite barre toujours visible : jour, nuit ou comme l'ordinateur, la sauvegarde et la langue.

use super::*;
use crate::lang::{self, Lang};
use crate::store::Shade;

pub const HEIGHT: f32 = 46.0;

impl Shade {
    pub fn preference(self) -> egui::ThemePreference {
        match self {
            Shade::Computer => egui::ThemePreference::System,
            Shade::Day => egui::ThemePreference::Light,
            Shade::Night => egui::ThemePreference::Dark,
        }
    }
}

fn icon(painter: &egui::Painter, shade: Shade, c: egui::Pos2, color: egui::Color32, back: egui::Color32) {
    let pen = Stroke::new(1.5, color);
    match shade {
        Shade::Day => {
            painter.circle_filled(c, 3.4, color);
            for i in 0..8 {
                let d = egui::Vec2::angled(i as f32 * std::f32::consts::FRAC_PI_4);
                painter.line_segment([c + d * 5.2, c + d * 7.2], pen);
            }
        }
        Shade::Night => {
            painter.circle_filled(c, 6.2, color);
            painter.circle_filled(c + vec2(3.2, -2.4), 5.2, back);
        }
        // Un écran sur son pied.
        Shade::Computer => {
            painter.rect_stroke(Rect::from_center_size(c - vec2(0.0, 1.5), vec2(13.0, 9.0)), 2.0, pen, egui::StrokeKind::Middle);
            painter.line_segment([c + vec2(-3.5, 6.0), c + vec2(3.5, 6.0)], pen);
        }
    }
}

/// Une flèche qui se pose dans un bac.
fn disk(painter: &egui::Painter, c: egui::Pos2, color: egui::Color32) {
    let pen = Stroke::new(1.5, color);
    painter.line_segment([c + vec2(0.0, -7.0), c + vec2(0.0, 2.0)], pen);
    painter.line(vec![c + vec2(-3.5, -1.5), c + vec2(0.0, 2.0), c + vec2(3.5, -1.5)], pen);
    painter.line(vec![c + vec2(-6.5, 2.0), c + vec2(-6.5, 6.5), c + vec2(6.5, 6.5), c + vec2(6.5, 2.0)], pen);
}

impl App {
    /// Dessine les deux réglages aux extrémités de `bar`, et la sauvegarde entre eux.
    pub(super) fn preferences(&mut self, ui: &mut Ui, bar: Rect) {
        let p = self.p;
        let size = vec2(34.0, 26.0);
        let plate = |ui: &Ui, left: f32, count: usize| {
            let rect = Rect::from_min_size(pos2(left, bar.center().y - size.y / 2.0), vec2(size.x * count as f32, size.y));
            ui.painter().rect_filled(rect, 8.0, p.soft);
            rect.min
        };
        let segment = |ui: &mut Ui, at: egui::Pos2, i: usize, label: &str, on: bool| {
            let rect = Rect::from_min_size(at + vec2(size.x * i as f32, 0.0), size);
            let response = ui.interact(rect, ui.scope_id().with(("pref", label)), Sense::click());
            if on {
                ui.painter().rect_filled(rect.shrink(2.0), 7.0, p.bg);
            }
            let color = if on || response.hovered() { p.accent } else { p.muted };
            (rect, color, finish(ui, &p, response, rect, label, true))
        };

        let at = plate(ui, bar.left(), 3);
        for (i, (shade, label)) in
            [(Shade::Day, t!("Jour", "Day", "Dag")), (Shade::Night, t!("Nuit", "Night", "Nacht")), (Shade::Computer, t!("Comme l'ordinateur", "Same as the computer", "Zoals de computer"))]
                .into_iter()
                .enumerate()
        {
            let on = self.store.shade == shade;
            let (rect, color, response) = segment(ui, at, i, label, on);
            icon(ui.painter(), shade, rect.center(), color, if on { p.bg } else { p.soft });
            if response.on_hover_text(label).clicked() {
                self.store.shade = shade;
                ui.ctx().set_theme(shade.preference());
                self.touch();
            }
        }

        let middle = (bar.left() + size.x * 3.0 + bar.right() - size.x * Lang::ALL.len() as f32) / 2.0;
        let label = t!("Sauvegarder ou restaurer", "Back up or restore", "Back-up maken of terugzetten");
        let (rect, color, response) = segment(ui, plate(ui, middle - size.x / 2.0, 1), 0, label, false);
        disk(ui.painter(), rect.center(), color);
        if response.on_hover_text(label).clicked() {
            self.backup = Some(super::backup::Step::Choice);
        }

        let at = plate(ui, bar.right() - size.x * Lang::ALL.len() as f32, Lang::ALL.len());
        for (i, (choice, name, code)) in Lang::ALL.into_iter().enumerate() {
            let (rect, color, response) = segment(ui, at, i, name, lang::get() == choice);
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, code, medium(12.0), color);
            if response.on_hover_text(name).clicked() {
                lang::set(choice);
                self.store.lang = Some(choice);
                self.error = None;
                self.touch();
            }
        }
    }
}
