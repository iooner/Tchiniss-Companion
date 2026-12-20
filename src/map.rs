//! Fond de carte OpenStreetMap : déplacement, zoom, et images gardées sur l'ordinateur.

use crate::theme::{medium, regular, Palette};
use eframe::egui::{self, pos2, vec2, Align2, Color32, ColorImage, Painter, Pos2, Rect, Response, Sense, Stroke, TextureHandle, Ui, Vec2};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime};

const TILE: f64 = 256.0;
const ZOOMS: std::ops::RangeInclusive<f64> = 3.0..=18.0;
/// Les règles d'OpenStreetMap demandent de garder les images au moins sept jours.
const FRESH: Duration = Duration::from_secs(30 * 86_400);
const RETRY: Duration = Duration::from_secs(30);

/// Latitude et longitude vers le carré unité de la projection Mercator.
fn world((lat, lon): (f64, f64)) -> (f64, f64) {
    let lat = lat.clamp(-85.0, 85.0).to_radians();
    ((lon + 180.0) / 360.0, (1.0 - lat.tan().asinh() / std::f64::consts::PI) / 2.0)
}

fn place((x, y): (f64, f64)) -> (f64, f64) {
    ((std::f64::consts::PI * (1.0 - 2.0 * y)).sinh().atan().to_degrees(), x * 360.0 - 180.0)
}

#[derive(Clone, Copy, Debug)]
pub struct View {
    center: (f64, f64),
    zoom: f64,
}

impl View {
    /// Cadre qui contient tous les points, avec de la marge pour leurs noms.
    pub fn fit(points: &[(f64, f64)], size: Vec2) -> Self {
        let points: Vec<_> = points.iter().map(|p| world(*p)).collect();
        let Some(first) = points.first() else { return Self { center: world((48.5, 6.0)), zoom: 4.0 } };
        let (mut low, mut high) = (*first, *first);
        for p in &points {
            low = (low.0.min(p.0), low.1.min(p.1));
            high = (high.0.max(p.0), high.1.max(p.1));
        }
        let room = |pixels: f32, span: f64| ((pixels as f64 - 150.0).max(60.0) / TILE / span.max(1e-9)).log2();
        let zoom = room(size.x, high.0 - low.0).min(room(size.y - 20.0, high.1 - low.1)).clamp(*ZOOMS.start(), 14.0);
        Self { center: ((low.0 + high.0) / 2.0, (low.1 + high.1) / 2.0), zoom }
    }

    fn scale(&self) -> f64 {
        TILE * self.zoom.exp2()
    }

    pub fn project(&self, rect: Rect, at: (f64, f64)) -> Pos2 {
        let (x, y) = world(at);
        let s = self.scale();
        rect.center() + vec2(((x - self.center.0) * s) as f32, ((y - self.center.1) * s) as f32)
    }

    pub fn unproject(&self, rect: Rect, at: Pos2) -> (f64, f64) {
        let (d, s) = (at - rect.center(), self.scale());
        place((self.center.0 + d.x as f64 / s, (self.center.1 + d.y as f64 / s).clamp(0.0, 1.0)))
    }

    fn shift(&mut self, by: Vec2) {
        let s = self.scale();
        self.center = ((self.center.0 - by.x as f64 / s).clamp(0.0, 1.0), (self.center.1 - by.y as f64 / s).clamp(0.0, 1.0));
    }

    /// Zoome en gardant immobile le point sous le curseur.
    fn zoom_by(&mut self, steps: f64, rect: Rect, around: Pos2) {
        let d = around - rect.center();
        self.shift(-d);
        self.zoom = (self.zoom + steps).clamp(*ZOOMS.start(), *ZOOMS.end());
        self.shift(d);
    }
}

/// Déplacement et zoom. `wheel` : la molette zoome, ce qu'on évite dans une page qui défile.
pub fn navigate(ui: &mut Ui, rect: Rect, view: &mut View, wheel: bool) -> Response {
    let response = ui.interact(rect, ui.scope_id().with("map"), Sense::click_and_drag());
    if response.dragged() {
        view.shift(response.drag_delta());
    }
    if let Some(pointer) = ui.input(|i| i.pointer.hover_pos()).filter(|_| response.contains_pointer()) {
        let pinch = ui.input(|i| i.zoom_delta()) as f64;
        let scroll = if wheel { ui.input(|i| i.smooth_scroll_delta().y) as f64 / 120.0 } else { 0.0 };
        let steps = pinch.log2() + scroll;
        if steps != 0.0 {
            view.zoom_by(steps, rect, pointer);
        }
    }
    response
}

/// Boutons de zoom et mention obligatoire. Renvoie `true` s'il faut recadrer.
pub fn controls(ui: &mut Ui, p: &Palette, rect: Rect, view: &mut View, offline: bool) -> bool {
    let mut again = false;
    for (i, (sign, label)) in
        [("+", t!("Agrandir", "Zoom in", "Inzoomen")), ("–", t!("Réduire", "Zoom out", "Uitzoomen")), ("", t!("Tout voir", "Show everything", "Alles tonen"))].into_iter().enumerate()
    {
        let spot = Rect::from_min_size(rect.right_top() + vec2(-44.0, 12.0 + 36.0 * i as f32), vec2(32.0, 32.0));
        let response = ui.interact(spot, ui.scope_id().with(label), Sense::click());
        ui.painter().rect(spot, 9.0, if response.hovered() { p.hover } else { p.bg }, Stroke::new(1.0, p.line), egui::StrokeKind::Inside);
        if sign.is_empty() {
            let (a, r) = (spot.center(), 6.0);
            for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                let corner = a + vec2(x, y) * r;
                ui.painter().line_segment([corner, corner - vec2(x * 4.0, 0.0)], Stroke::new(1.6, p.ink));
                ui.painter().line_segment([corner, corner - vec2(0.0, y * 4.0)], Stroke::new(1.6, p.ink));
            }
        } else {
            ui.painter().text(spot.center(), Align2::CENTER_CENTER, sign, medium(18.0), p.ink);
        }
        if crate::theme::finish(ui, p, response, spot, label, true).on_hover_text(label).clicked() {
            match i {
                0 => view.zoom_by(1.0, rect, rect.center()),
                1 => view.zoom_by(-1.0, rect, rect.center()),
                _ => again = true,
            }
        }
    }
    let credit = ui.painter().layout_no_wrap(t!("© Contributeurs OpenStreetMap", "© OpenStreetMap contributors", "© OpenStreetMap-bijdragers").into(), regular(10.5), p.muted);
    let spot = Rect::from_min_size(rect.right_bottom() - credit.size() - vec2(14.0, 8.0), credit.size() + vec2(10.0, 4.0));
    ui.painter().rect_filled(spot, 4.0, p.bg.gamma_multiply(0.85));
    ui.painter().galley(spot.min + vec2(5.0, 2.0), credit, p.muted);
    let response = ui.interact(spot, ui.scope_id().with("credit"), Sense::click());
    if crate::theme::finish(ui, p, response, spot, t!("Contributeurs OpenStreetMap", "OpenStreetMap contributors", "OpenStreetMap-bijdragers"), true).clicked() {
        ui.ctx().open_url(egui::OpenUrl::new_tab("https://www.openstreetmap.org/copyright"));
    }
    if offline {
        ui.painter().text(
            pos2(rect.left() + 12.0, rect.bottom() - 10.0),
            Align2::LEFT_BOTTOM,
            t!("Fond de carte indisponible sans internet", "Map background unavailable without internet", "Kaartachtergrond niet beschikbaar zonder internet"),
            medium(12.0),
            p.warn,
        );
    }
    again
}

/// Thème, zoom, colonne, ligne.
type Id = (bool, u8, u32, u32);

enum Slot {
    Ready(TextureHandle, u64),
    Failed(Instant),
}

#[derive(Default)]
struct Work {
    queue: Vec<Id>,
    busy: HashSet<Id>,
}

#[derive(Default)]
pub struct Tiles {
    slots: HashMap<Id, Slot>,
    work: Arc<(Mutex<Work>, Condvar)>,
    done: Option<mpsc::Receiver<(Id, Option<ColorImage>)>>,
    frame: u64,
    offline: bool,
}

impl Tiles {
    /// Des images sont encore attendues.
    pub fn pending(&self) -> bool {
        self.work.0.lock().is_ok_and(|w| !w.queue.is_empty() || !w.busy.is_empty())
    }

    pub fn offline(&self) -> bool {
        self.offline
    }

    pub fn draw(&mut self, painter: &Painter, rect: Rect, view: &View, p: &Palette, dark: bool) {
        let ctx = painter.ctx().clone();
        self.collect(&ctx);
        self.frame += 1;
        painter.rect_filled(rect, 0.0, p.soft);

        let z = view.zoom.round().clamp(0.0, 19.0) as u8;
        let count = 1i64 << z;
        let side = TILE * (view.zoom - z as f64).exp2();
        let corner = |x: i64, y: i64| {
            let d = ((x as f64 - view.center.0 * count as f64) * side, (y as f64 - view.center.1 * count as f64) * side);
            rect.center() + vec2(d.0 as f32, d.1 as f32)
        };
        let half = ((rect.width() as f64 / 2.0 / side), (rect.height() as f64 / 2.0 / side));
        let middle = (view.center.0 * count as f64, view.center.1 * count as f64);
        let mut missing = vec![];
        for y in ((middle.1 - half.1).floor() as i64).max(0)..=((middle.1 + half.1).floor() as i64).min(count - 1) {
            for x in (middle.0 - half.0).floor() as i64..=(middle.0 + half.0).floor() as i64 {
                let id = (dark, z, x.rem_euclid(count) as u32, y as u32);
                let spot = Rect::from_min_max(corner(x, y), corner(x + 1, y + 1));
                if !self.paint(painter, spot, id) {
                    let retry = !matches!(self.slots.get(&id), Some(Slot::Failed(at)) if at.elapsed() < RETRY);
                    if retry {
                        missing.push((spot.center().distance(rect.center()), id));
                    }
                }
            }
        }
        // Le centre d'abord : les images sont prises par la fin de la file.
        missing.sort_by(|a, b| b.0.total_cmp(&a.0));
        let (work, bell) = &*self.work;
        if let Ok(mut work) = work.lock() {
            work.queue = missing.into_iter().map(|m| m.1).filter(|id| !work.busy.contains(id)).collect();
            if !work.queue.is_empty() {
                bell.notify_all();
            }
        }
        if self.slots.len() > 400 {
            let frame = self.frame;
            self.slots.retain(|_, s| matches!(s, Slot::Ready(_, used) if *used == frame));
        }
    }

    /// Dessine l'image, ou à défaut un morceau agrandi d'une image plus large déjà reçue.
    fn paint(&mut self, painter: &Painter, spot: Rect, id: Id) -> bool {
        for up in 0..=4u8.min(id.1) {
            let parent = (id.0, id.1 - up, id.2 >> up, id.3 >> up);
            if let Some(Slot::Ready(texture, used)) = self.slots.get_mut(&parent) {
                *used = self.frame;
                let part = 1.0 / (1u32 << up) as f32;
                let from = pos2((id.2 - (parent.2 << up)) as f32 * part, (id.3 - (parent.3 << up)) as f32 * part);
                painter.image(texture.id(), spot, Rect::from_min_size(from, vec2(part, part)), Color32::WHITE);
                return up == 0;
            }
        }
        false
    }

    fn collect(&mut self, ctx: &egui::Context) {
        if self.done.is_none() {
            let (tx, rx) = mpsc::channel();
            self.done = Some(rx);
            // Deux téléchargements à la fois, la limite fixée par OpenStreetMap.
            let workers = if cfg!(test) { 0 } else { 2 };
            for _ in 0..workers {
                let (work, tx, ctx) = (self.work.clone(), tx.clone(), ctx.clone());
                let _ = std::thread::Builder::new().name("carte".into()).spawn(move || download(&work, &tx, &ctx));
            }
        }
        while let Some((id, image)) = self.done.as_ref().and_then(|rx| rx.try_recv().ok()) {
            if let Ok(mut work) = self.work.0.lock() {
                work.busy.remove(&id);
            }
            self.offline = image.is_none();
            let slot = match image {
                Some(image) => Slot::Ready(ctx.load_texture(format!("carte {id:?}"), image, egui::TextureOptions::LINEAR), self.frame),
                None => Slot::Failed(Instant::now()),
            };
            self.slots.insert(id, slot);
        }
    }
}

fn download(work: &(Mutex<Work>, Condvar), done: &mpsc::Sender<(Id, Option<ColorImage>)>, ctx: &egui::Context) {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(15))).user_agent(crate::USER_AGENT).build().into();
    loop {
        let id = {
            let Ok(mut held) = work.0.lock() else { return };
            loop {
                if let Some(id) = held.queue.pop() {
                    held.busy.insert(id);
                    break id;
                }
                held = match work.1.wait(held) {
                    Ok(held) => held,
                    Err(_) => return,
                };
            }
        };
        let image = tile(&agent, id).and_then(|png| image::load_from_memory_with_format(&png, image::ImageFormat::Png).ok()).map(|i| restyle(i.to_rgba8(), id.0));
        if done.send((id, image)).is_err() {
            return;
        }
        ctx.request_repaint();
    }
}

fn tile(agent: &ureq::Agent, (_, z, x, y): Id) -> Option<Vec<u8>> {
    let file = cache().map(|c| c.join(format!("{z}/{x}/{y}.png")));
    let age = file.as_ref().and_then(|f| std::fs::metadata(f).ok()?.modified().ok()).and_then(|t| SystemTime::now().duration_since(t).ok());
    let saved = || std::fs::read(file.as_ref()?).ok();
    if age.is_some_and(|a| a < FRESH) {
        if let Some(png) = saved() {
            return Some(png);
        }
    }
    let fetched = agent.get(format!("https://tile.openstreetmap.org/{z}/{x}/{y}.png")).call().ok().and_then(|mut answer| answer.body_mut().with_config().limit(2_000_000).read_to_vec().ok());
    let Some(png) = fetched else { return saved() };
    if let Some(file) = &file {
        // Écrit à côté puis renommé : une coupure ne laisse pas d'image abîmée.
        let part = file.with_extension(format!("{:?}.part", std::thread::current().id()));
        let _ = file.parent().map(std::fs::create_dir_all);
        if std::fs::write(&part, &png).is_ok() {
            let _ = std::fs::rename(&part, file);
        }
    }
    Some(png)
}

fn cache() -> Option<PathBuf> {
    crate::store::folder().map(|f| f.join("cartes"))
}

/// Couleurs adoucies pour que les liaisons ressortent, et inversées la nuit.
fn restyle(image: image::RgbaImage, dark: bool) -> ColorImage {
    let size = [image.width() as usize, image.height() as usize];
    let mut bytes = image.into_raw();
    for px in bytes.as_chunks_mut::<4>().0 {
        let grey = 0.3 * px[0] as f32 + 0.59 * px[1] as f32 + 0.11 * px[2] as f32;
        for (c, (low, high)) in px.iter_mut().take(3).zip([(20.0, 176.0), (26.0, 188.0), (24.0, 182.0)]) {
            *c = if dark {
                let night = (255.0 - grey) / 255.0;
                low + (high - low) * night
            } else {
                (*c as f32 * 0.5 + grey * 0.5) * 0.88 + 30.0
            }
            .clamp(0.0, 255.0) as u8;
        }
    }
    ColorImage::from_rgba_unmultiplied(size, &bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect::from_min_max(pos2(100.0, 50.0), pos2(700.0, 450.0));

    #[test]
    fn projection_matches_the_published_tile_numbers() {
        // Exemple du wiki OpenStreetMap : 35,6590 N 139,7006 E au zoom 18 est l'image 232798/103246.
        let (x, y) = world((35.6590699, 139.7006793));
        let n = 2f64.powi(18);
        assert_eq!(((x * n) as u32, (y * n) as u32), (232_798, 103_246));
    }

    #[test]
    fn a_point_goes_to_the_screen_and_back() {
        let view = View::fit(&[(48.86, 2.35), (48.90, 2.40)], AREA.size());
        let (lat, lon) = view.unproject(AREA, view.project(AREA, (48.87, 2.36)));
        assert!((lat - 48.87).abs() < 1e-4 && (lon - 2.36).abs() < 1e-4);
    }

    #[test]
    fn fitting_keeps_every_point_inside() {
        let points = [(50.63, 5.57), (49.2, 4.0), (51.2, 6.1)];
        let view = View::fit(&points, AREA.size());
        assert!(points.iter().all(|p| AREA.contains(view.project(AREA, *p))));
    }

    #[test]
    fn zooming_keeps_the_place_under_the_pointer() {
        let mut view = View::fit(&[(48.86, 2.35)], AREA.size());
        let spot = pos2(620.0, 90.0);
        let before = view.unproject(AREA, spot);
        view.zoom_by(2.0, AREA, spot);
        let after = view.unproject(AREA, spot);
        assert!((before.0 - after.0).abs() < 1e-4 && (before.1 - after.1).abs() < 1e-4);
    }
}
