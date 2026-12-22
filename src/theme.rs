//! Couleurs, polices et petits dessins de l'application.

use crate::protocol::NodeKind;
use eframe::egui::epaint::text::{FontData, FontDefinitions, FontTweak, VariationCoords};
use eframe::egui::{self, pos2, vec2, Align2, Color32, CornerRadius, FontFamily, FontId, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Theme, Ui};

#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: Color32,
    pub side: Color32,
    pub soft: Color32,
    pub hover: Color32,
    pub ink: Color32,
    pub muted: Color32,
    pub line: Color32,
    pub accent: Color32,
    pub on_accent: Color32,
    pub tint: Color32,
    pub warn: Color32,
    pub bad: Color32,
    /// Ce que nous émettons, sur la carte.
    pub sent: Color32,
}

const LIGHT: Palette = Palette {
    bg: Color32::from_rgb(255, 255, 255),
    side: Color32::from_rgb(244, 247, 245),
    soft: Color32::from_rgb(237, 241, 239),
    hover: Color32::from_rgb(232, 238, 235),
    ink: Color32::from_rgb(20, 31, 26),
    muted: Color32::from_rgb(88, 102, 95),
    line: Color32::from_rgb(222, 229, 225),
    accent: Color32::from_rgb(13, 107, 78),
    on_accent: Color32::from_rgb(255, 255, 255),
    tint: Color32::from_rgb(215, 236, 226),
    warn: Color32::from_rgb(168, 72, 12),
    bad: Color32::from_rgb(186, 36, 36),
    sent: Color32::from_rgb(32, 94, 196),
};

const DARK: Palette = Palette {
    bg: Color32::from_rgb(16, 20, 18),
    side: Color32::from_rgb(22, 27, 25),
    soft: Color32::from_rgb(33, 40, 37),
    hover: Color32::from_rgb(31, 38, 35),
    ink: Color32::from_rgb(231, 238, 234),
    muted: Color32::from_rgb(149, 163, 156),
    line: Color32::from_rgb(41, 49, 45),
    accent: Color32::from_rgb(92, 201, 152),
    on_accent: Color32::from_rgb(8, 32, 22),
    tint: Color32::from_rgb(25, 61, 47),
    warn: Color32::from_rgb(240, 163, 104),
    bad: Color32::from_rgb(246, 122, 114),
    sent: Color32::from_rgb(112, 170, 255),
};

pub fn palette(dark: bool) -> Palette {
    if dark {
        DARK
    } else {
        LIGHT
    }
}

pub fn regular(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}
pub fn medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("medium".into()))
}
pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let inter = include_bytes!("../assets/Inter.ttf");
    let fallback = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    for (family, name, weight, optical) in
        [(FontFamily::Proportional, "inter", 430.0, 14.0), (FontFamily::Name("medium".into()), "inter-medium", 560.0, 14.0), (FontFamily::Name("bold".into()), "inter-bold", 660.0, 24.0)]
    {
        let tweak = FontTweak { coords: VariationCoords::new([(b"wght", weight), (b"opsz", optical)]), ..Default::default() };
        fonts.font_data.insert(name.into(), FontData::from_static(inter).tweak(tweak).into());
        let mut chain = vec![name.to_owned()];
        chain.extend(fallback.iter().cloned());
        fonts.families.insert(family, chain);
    }
    ctx.set_fonts(fonts);

    for (theme, p) in [(Theme::Light, LIGHT), (Theme::Dark, DARK)] {
        ctx.style_mut_of(theme, |style| {
            style.text_styles.insert(egui::TextStyle::Body, regular(14.0));
            style.text_styles.insert(egui::TextStyle::Button, medium(14.0));
            style.text_styles.insert(egui::TextStyle::Small, regular(12.0));
            style.spacing.item_spacing = vec2(8.0, 8.0);
            style.spacing.scroll = egui::style::ScrollStyle::floating();
            let v = &mut style.visuals;
            v.panel_fill = p.bg;
            v.window_fill = p.bg;
            v.extreme_bg_color = p.soft;
            v.override_text_color = Some(p.ink);
            v.weak_text_color = Some(p.muted);
            v.selection.bg_fill = p.tint;
            v.selection.stroke = Stroke::new(1.5, p.accent);
            v.hyperlink_color = p.accent;
            v.window_stroke = Stroke::new(1.0, p.line);
            for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open, &mut v.widgets.noninteractive] {
                w.corner_radius = CornerRadius::same(10);
                w.expansion = 0.0;
                w.bg_stroke = Stroke::NONE;
            }
            v.widgets.hovered.weak_bg_fill = p.hover;
            v.widgets.active.weak_bg_fill = p.soft;
            v.widgets.inactive.weak_bg_fill = p.soft;
            v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.line);
        });
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Look {
    Primary,
    Quiet,
    Link,
}

pub fn button(ui: &mut Ui, p: &Palette, label: &str, look: Look, enabled: bool) -> Response {
    let (fill, ink) = match look {
        Look::Primary => (p.accent, p.on_accent),
        Look::Quiet => (p.soft, p.ink),
        Look::Link => (Color32::TRANSPARENT, p.accent),
    };
    let pad = if look == Look::Link { 4.0 } else { 18.0 };
    let galley = ui.painter().layout_no_wrap(label.to_owned(), medium(14.0), ink);
    let height = if look == Look::Link { 26.0 } else { 38.0 };
    let wanted = vec2(galley.size().x + pad * 2.0, height);
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(wanted, sense);
    let fade = if !enabled {
        0.45
    } else if response.is_pointer_button_down_on() {
        0.75
    } else if response.hovered() {
        0.88
    } else {
        1.0
    };
    if look != Look::Link {
        ui.painter().rect_filled(rect, 10.0, fill.gamma_multiply(fade));
    }
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, ink.gamma_multiply(if look == Look::Link { fade } else { fade.max(0.6) }));
    if look == Look::Link && response.hovered() {
        ui.painter().hline(rect.x_range().shrink(pad), rect.bottom() - 4.0, Stroke::new(1.0, p.accent));
    }
    finish(ui, p, response, rect, label, enabled)
}

/// Bouton discret à un endroit précis, dans une ligne déjà dessinée. `spoken` le distingue de ses voisins.
pub fn small_button(ui: &Ui, p: &Palette, rect: Rect, id: egui::Id, label: &str, spoken: &str, enabled: bool) -> Response {
    // Même inactif, il retient le clic : sinon c'est la ligne dessous qui le recevrait.
    let response = ui.interact(rect, id, Sense::click());
    let (fill, ink) = match (enabled, response.hovered()) {
        (true, true) => (p.accent, p.on_accent),
        (true, false) => (p.tint, p.accent),
        (false, _) => (p.soft.gamma_multiply(0.6), p.muted.gamma_multiply(0.7)),
    };
    ui.painter().rect_filled(rect, 9.0, fill);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, medium(13.0), ink);
    finish(ui, p, response, rect, spoken, enabled)
}

/// Curseur, anneau de focus clavier et nom pour les lecteurs d'écran.
pub fn finish(ui: &Ui, p: &Palette, response: Response, rect: Rect, label: &str, enabled: bool) -> Response {
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    if response.has_focus() {
        ui.painter().rect_stroke(rect.shrink(1.0), 10.0, Stroke::new(2.0, p.accent), StrokeKind::Inside);
    }
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

fn arc(painter: &Painter, center: Pos2, radius: f32, from: f32, to: f32, stroke: Stroke) {
    let points = (0..=18).map(|i| center + radius * egui::Vec2::angled(from + (to - from) * i as f32 / 18.0)).collect();
    painter.add(Shape::line(points, stroke));
}

#[derive(Clone, Copy)]
pub enum Glyph {
    Channel,
    Node(NodeKind),
}

pub fn avatar(painter: &Painter, p: &Palette, center: Pos2, r: f32, glyph: Glyph, on_tint: bool) {
    let color = match glyph {
        Glyph::Channel | Glyph::Node(NodeKind::Chat) => p.accent,
        _ => p.muted,
    };
    let fill = match (on_tint, color == p.accent) {
        (true, _) => p.bg,
        (_, true) => p.tint,
        _ => p.soft,
    };
    painter.circle_filled(center, r, fill);
    let s = r / 18.0;
    let pen = Stroke::new(1.6 * s, color);
    match glyph {
        Glyph::Channel => {
            painter.text(center, Align2::CENTER_CENTER, "#", medium(17.0 * s), color);
        }
        Glyph::Node(NodeKind::Chat) => {
            painter.circle_stroke(center - vec2(0.0, 4.0 * s), 3.6 * s, pen);
            arc(painter, center + vec2(0.0, 8.5 * s), 6.8 * s, std::f32::consts::PI * 1.06, std::f32::consts::PI * 1.94, pen);
        }
        Glyph::Node(NodeKind::Repeater) => {
            let tip = center - vec2(0.0, 2.5 * s);
            painter.circle_filled(tip, 2.0 * s, color);
            painter.line_segment([tip, center + vec2(0.0, 8.0 * s)], pen);
            for radius in [4.8 * s, 8.2 * s] {
                arc(painter, tip, radius, -0.75, 0.75, pen);
                arc(painter, tip, radius, std::f32::consts::PI - 0.75, std::f32::consts::PI + 0.75, pen);
            }
        }
        Glyph::Node(NodeKind::Room) => {
            painter.rect_stroke(Rect::from_center_size(center, vec2(15.0, 12.0) * s), 3.0 * s, pen, StrokeKind::Middle);
            for dy in [-2.0, 2.0] {
                painter.line_segment([center + vec2(-4.0, dy) * s, center + vec2(4.0, dy) * s], pen);
            }
        }
        Glyph::Node(_) => {
            let points = [-8.0, -4.0, -1.5, 2.0, 4.5, 8.0].iter().zip([1.0, 1.0, -6.0, 6.0, 1.0, 1.0]).map(|(x, y)| center + vec2(*x, y) * s).collect();
            painter.add(Shape::line(points, pen));
        }
    }
}

/// Le module et ses ondes. `wave` avance pendant une recherche.
pub fn beacon(painter: &Painter, p: &Palette, center: Pos2, wave: Option<f32>) {
    painter.circle_filled(center, 9.0, p.accent);
    for i in 0..3 {
        let (radius, strength) = match wave {
            Some(t) => {
                let k = (t * 0.45 + i as f32 / 3.0).fract();
                (12.0 + 44.0 * k, 1.0 - k)
            }
            None => (22.0 + 14.0 * i as f32, 0.55 - 0.17 * i as f32),
        };
        painter.circle_stroke(center, radius, Stroke::new(2.0, p.accent.gamma_multiply(strength)));
    }
}

/// Force du signal Bluetooth du module, de 0 à 4.
pub fn bluetooth_level(rssi: Option<i16>) -> usize {
    match rssi {
        Some(r) if r >= -60 => 4,
        Some(r) if r >= -75 => 3,
        Some(r) if r >= -88 => 2,
        Some(_) => 1,
        None => 0,
    }
}

/// Force d'un signal radio LoRa, de 1 à 4 : cette radio reste lisible bien plus bas que le Bluetooth.
pub fn radio_level(rssi: i16, snr: f32) -> usize {
    match rssi {
        _ if snr < -5.0 => 1,
        r if r >= -85 => 4,
        r if r >= -100 => 3,
        r if r >= -113 => 2,
        _ => 1,
    }
}

pub fn signal_bars(painter: &Painter, p: &Palette, left_bottom: Pos2, lit: usize) {
    for i in 0..4 {
        let h = 4.0 + 3.0 * i as f32;
        let x = left_bottom.x + 5.0 * i as f32;
        let bar = Rect::from_min_max(pos2(x, left_bottom.y - h), pos2(x + 3.0, left_bottom.y));
        painter.rect_filled(bar, 1.0, if i < lit { p.accent } else { p.muted.gamma_multiply(0.35) });
    }
}

/// Où en est un message envoyé.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mark {
    Waiting,
    Passed,
    /// Parti, sans que rien ne dise s'il a été entendu.
    Quiet,
    Doubt,
    Failed,
}

impl Mark {
    pub fn color(self, p: &Palette) -> Color32 {
        match self {
            Mark::Waiting | Mark::Passed => p.accent,
            Mark::Quiet => p.muted,
            Mark::Doubt => p.warn,
            Mark::Failed => p.bad,
        }
    }
}

/// Case ronde d'une ligne que l'on peut cocher.
pub fn check_box(painter: &Painter, p: &Palette, c: Pos2, on: bool) {
    if on {
        painter.circle_filled(c, 11.0, p.accent);
        let pen = Stroke::new(2.0, p.on_accent);
        painter.add(Shape::line(vec![c + vec2(-5.0, 0.3), c + vec2(-1.4, 3.9), c + vec2(5.2, -3.6)], pen));
    } else {
        painter.circle_stroke(c, 10.0, Stroke::new(1.6, p.muted));
    }
}

/// Pastille d'état : elle tourne tant qu'on attend, puis montre le résultat.
pub fn mark(painter: &Painter, p: &Palette, c: Pos2, mark: Mark, time: f32) {
    let color = mark.color(p);
    let pen = Stroke::new(1.8, if mark == Mark::Quiet { color } else { p.bg });
    let check = || Shape::line(vec![c + vec2(-3.4, 0.2), c + vec2(-0.9, 2.8), c + vec2(3.6, -2.6)], pen);
    match mark {
        Mark::Waiting => {
            painter.circle_stroke(c, 6.2, Stroke::new(2.0, p.line));
            arc(painter, c, 6.2, time * 5.0, time * 5.0 + 1.9, Stroke::new(2.0, color));
        }
        Mark::Passed => {
            painter.circle_filled(c, 7.5, color);
            painter.add(check());
        }
        Mark::Quiet => {
            painter.circle_stroke(c, 6.7, Stroke::new(1.5, color));
            painter.add(check());
        }
        Mark::Doubt => {
            painter.circle_filled(c, 7.5, color);
            painter.line_segment([c - vec2(0.0, 3.8), c + vec2(0.0, 0.8)], pen);
            painter.circle_filled(c + vec2(0.0, 3.6), 1.1, p.bg);
        }
        Mark::Failed => {
            painter.circle_filled(c, 7.5, color);
            painter.line_segment([c - vec2(2.6, 2.6), c + vec2(2.6, 2.6)], pen);
            painter.line_segment([c + vec2(-2.6, 2.6), c + vec2(2.6, -2.6)], pen);
        }
    }
}

pub fn send_arrow(painter: &Painter, center: Pos2, color: Color32) {
    let pen = Stroke::new(2.0, color);
    painter.line_segment([center + vec2(0.0, 6.5), center - vec2(0.0, 6.5)], pen);
    painter.add(Shape::line(vec![center + vec2(-5.5, -1.0), center - vec2(0.0, 6.5), center + vec2(5.5, -1.0)], pen));
}

pub fn chevron(painter: &Painter, center: Pos2, color: Color32) {
    painter.add(Shape::line(vec![center + vec2(-2.5, -4.5), center + vec2(2.0, 0.0), center + vec2(-2.5, 4.5)], Stroke::new(1.6, color)));
}

/// Petit QR code : trois carrés de repérage et quelques points.
pub fn qr_glyph(painter: &Painter, center: Pos2, color: Color32) {
    let corner = center - vec2(8.0, 8.0);
    for (x, y) in [(0.0, 0.0), (10.0, 0.0), (0.0, 10.0)] {
        let square = Rect::from_min_size(corner + vec2(x, y), vec2(6.0, 6.0));
        painter.rect_stroke(square, 1.0, Stroke::new(1.4, color), StrokeKind::Inside);
        painter.rect_filled(Rect::from_center_size(square.center(), vec2(2.0, 2.0)), 0.0, color);
    }
    for (x, y) in [(10.0, 10.0), (14.0, 10.0), (12.0, 12.0), (10.0, 14.0), (14.0, 14.0), (7.0, 12.0), (12.0, 7.0)] {
        painter.rect_filled(Rect::from_min_size(corner + vec2(x, y), vec2(2.0, 2.0)), 0.0, color);
    }
}

/// Étoile pleine des favoris.
pub fn star(painter: &Painter, center: Pos2, r: f32, color: Color32) {
    let point = |i: usize| {
        let angle = std::f32::consts::PI * (i as f32 / 5.0 - 0.5);
        center + vec2(angle.cos(), angle.sin()) * if i.is_multiple_of(2) { r } else { r * 0.45 }
    };
    // Cinq triangles depuis le centre : une forme creuse ne se remplit pas bien d'un seul tenant.
    for i in (0..10).step_by(2) {
        painter.add(Shape::convex_polygon(vec![center, point((i + 9) % 10), point(i), point(i + 1)], color, Stroke::NONE));
    }
}

/// Haut-parleur barré de la sourdine.
pub fn muted(painter: &Painter, center: Pos2, color: Color32) {
    let c = center - vec2(1.5, 0.0);
    painter.add(Shape::convex_polygon(vec![c + vec2(-4.5, -2.0), c + vec2(-1.5, -2.0), c + vec2(2.0, -5.0), c + vec2(2.0, 5.0), c + vec2(-1.5, 2.0), c + vec2(-4.5, 2.0)], color, Stroke::NONE));
    let pen = Stroke::new(1.4, color);
    painter.line_segment([center + vec2(2.5, -2.5), center + vec2(7.0, 2.5)], pen);
    painter.line_segment([center + vec2(2.5, 2.5), center + vec2(7.0, -2.5)], pen);
}
