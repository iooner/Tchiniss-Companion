//! Nom de l'application et signature. Sur macOS, la fenêtre « About » en reprend le texte.

use super::*;
use eframe::egui::{Color32, Pos2};

pub enum Piece {
    Text(&'static str),
    Heart,
    Flag,
    Link(&'static str, &'static str),
}

pub const CREDIT: [Piece; 8] = [
    Piece::Text("Crafted with"),
    Piece::Heart,
    Piece::Text("in"),
    Piece::Flag,
    Piece::Text("by"),
    Piece::Link("iooner", "https://iooner.io"),
    Piece::Text("@"),
    Piece::Link("Liège Hackerspace", "https://lghs.be"),
];

/// Les polices embarquées n'ont pas ces emojis en couleur : on les dessine.
fn heart(painter: &egui::Painter, c: Pos2) {
    let points = (0..40)
        .map(|i| {
            let t = i as f32 / 40.0 * std::f32::consts::TAU;
            let y = 13.0 * t.cos() - 5.0 * (2.0 * t).cos() - 2.0 * (3.0 * t).cos() - (4.0 * t).cos();
            c + vec2(16.0 * t.sin().powi(3), -y - 1.5) * 0.42
        })
        .collect::<Vec<_>>();
    // Deux moitiés, chacune remplie depuis l'axe : la forme entière est creuse en haut.
    let red = Color32::from_rgb(226, 45, 62);
    let axis = c + vec2(0.0, 1.0);
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(axis, red);
    points.iter().for_each(|p| mesh.colored_vertex(*p, red));
    (0..40u32).for_each(|i| mesh.add_triangle(0, i + 1, (i + 1) % 40 + 1));
    painter.add(mesh);
    painter.add(egui::Shape::closed_line(points, Stroke::new(0.8, red)));
}

fn flag(painter: &egui::Painter, p: &Palette, c: Pos2) {
    let rect = Rect::from_center_size(c, vec2(18.0, 12.0));
    for (i, color) in [Color32::from_rgb(20, 20, 20), Color32::from_rgb(253, 218, 36), Color32::from_rgb(239, 51, 64)].into_iter().enumerate() {
        painter.rect_filled(Rect::from_min_size(rect.min + vec2(6.0 * i as f32, 0.0), vec2(6.0, 12.0)), 0.0, color);
    }
    painter.rect_stroke(rect, 0.0, Stroke::new(1.0, p.muted.gamma_multiply(0.6)), egui::StrokeKind::Outside);
}

/// Nom, version et signature, sur la largeur disponible.
pub fn about(ui: &mut Ui, p: &Palette) {
    let width = ui.available_width();
    let gap = 5.0;
    let pieces: Vec<_> = CREDIT
        .iter()
        .map(|piece| {
            let galley = match piece {
                Piece::Text(text) => Some(ui.painter().layout_no_wrap(text.to_string(), regular(13.0), p.muted)),
                Piece::Link(text, _) => Some(ui.painter().layout_no_wrap(text.to_string(), medium(13.0), p.accent)),
                _ => None,
            };
            let size = galley.as_ref().map_or(if matches!(piece, Piece::Heart) { 15.0 } else { 20.0 }, |g| g.size().x);
            (piece, galley, size)
        })
        .collect();
    // Passe à la ligne entre deux morceaux, jamais au milieu d'un nom.
    let mut lines: Vec<(f32, Vec<_>)> = vec![(0.0, vec![])];
    for piece in pieces {
        let line = lines.last_mut().expect("une ligne au moins");
        let wanted = if line.1.is_empty() { piece.2 } else { line.0 + gap + piece.2 };
        if wanted > width && !line.1.is_empty() {
            lines.push((piece.2, vec![piece]));
        } else {
            line.0 = wanted;
            line.1.push(piece);
        }
    }

    let name = ui.painter().layout_no_wrap(format!("{} {}", crate::APP_NAME, env!("CARGO_PKG_VERSION")), medium(13.5), p.ink);
    let (area, response) = ui.allocate_exact_size(vec2(width, 22.0 * (lines.len() + 1) as f32), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, "Crafted with love in Belgium by iooner @ Liège Hackerspace"));
    ui.painter().galley(pos2(area.left(), area.top() + 11.0 - name.size().y / 2.0), name, p.ink);
    for (row, (_, line)) in lines.into_iter().enumerate() {
        let mut x = area.left();
        let y = area.top() + 33.0 + 22.0 * row as f32;
        for (piece, galley, size) in line {
            let spot = Rect::from_center_size(pos2(x + size / 2.0, y), vec2(size, 20.0));
            match piece {
                Piece::Heart => heart(ui.painter(), spot.center()),
                Piece::Flag => flag(ui.painter(), p, spot.center()),
                Piece::Text(_) => {}
                Piece::Link(text, address) => {
                    let response = ui.interact(spot, ui.scope_id().with(*address), Sense::click());
                    if response.hovered() {
                        ui.painter().hline(spot.x_range(), y + 8.0, Stroke::new(1.0, p.accent));
                    }
                    if finish(ui, p, response, spot, text, true).on_hover_text(*address).clicked() {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(*address));
                    }
                }
            }
            if let Some(galley) = galley {
                let at = pos2(x, y - galley.size().y / 2.0);
                ui.painter().galley(at, galley, p.muted);
            }
            x += size + gap;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Clique tout le long de la signature et relève les adresses ouvertes.
    fn opened(width: f32) -> Vec<String> {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut seen: Vec<String> = vec![];
        for y in [33.0, 55.0] {
            for x in (5..width as i32).step_by(12) {
                let pos = pos2(x as f32, y);
                let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
                for events in [vec![egui::Event::PointerMoved(pos)], vec![button(true)], vec![button(false)]] {
                    let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 200.0))), events, ..Default::default() };
                    let mut output = ctx.run_ui(input, |ui| about(ui, &palette(false)));
                    for command in &output.platform_output.commands {
                        if let egui::OutputCommand::OpenUrl(open) = command {
                            if !seen.contains(&open.url) {
                                seen.push(open.url.clone());
                            }
                        }
                    }
                    output.textures_delta.clear();
                }
            }
        }
        seen
    }

    #[test]
    fn both_names_open_their_site_on_wide_and_narrow_windows() {
        for width in [560.0, 260.0] {
            assert_eq!(opened(width), ["https://iooner.io", "https://lghs.be"], "largeur {width}");
        }
    }
}
