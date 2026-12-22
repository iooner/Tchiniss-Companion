//! Le logo, dessiné à la taille voulue : le module et ses ondes.
//! Une variante porte un point rouge, signe que des messages sont arrivés pendant que la fenêtre était réduite.

/// Pixels RGBA d'un logo carré de `size` pixels de côté.
pub fn pixels(size: u32, dot: bool) -> Vec<u8> {
    let n = size as usize;
    let scale = 256.0 / size as f32;
    let mut rgba = vec![0u8; n * n * 4];
    for (i, px) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        // Mêmes mesures qu'à 256 pixels, quelle que soit la taille.
        let (x, y) = (((i % n) as f32 + 0.5) * scale - 128.0, ((i / n) as f32 + 0.5) * scale - 128.0);
        let edge = 1.0 / scale;
        let d = x.hypot(y);
        let corner = (x.abs() - 70.0).max(0.0).hypot((y.abs() - 70.0).max(0.0));
        let inside = ((51.0 - corner) * edge).clamp(0.0, 1.0);
        let ring = |r: f32| ((7.0 - (d - r).abs()) * edge).clamp(0.0, 1.0);
        let mark = ((22.0 - d) * edge).clamp(0.0, 1.0).max(ring(48.0) * 0.8).max(ring(80.0) * 0.45);
        let mut color = [13.0, 107.0, 78.0].map(|back: f32| back + (255.0 - back) * mark);
        let mut alpha = inside;
        if dot {
            // En haut à droite, cerclé de blanc pour se détacher de toute barre des tâches.
            let spot = (x - 84.0).hypot(y + 84.0);
            let ring = ((42.0 - spot) * edge).clamp(0.0, 1.0);
            let red = ((34.0 - spot) * edge).clamp(0.0, 1.0);
            for (c, value) in color.iter_mut().enumerate() {
                let white = *value + (255.0 - *value) * ring;
                *value = white + ([225.0, 38.0, 38.0][c] - white) * red;
            }
            alpha = alpha.max(ring);
        }
        for (c, value) in color.into_iter().enumerate() {
            px[c] = value as u8;
        }
        px[3] = (255.0 * alpha) as u8;
    }
    rgba
}

/// Version d'une seule couleur, pour la barre des menus de macOS : le système la teinte lui-même, en clair ou en sombre.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn template(size: u32) -> Vec<u8> {
    let n = size as usize;
    let scale = 256.0 / size as f32;
    let mut rgba = vec![0u8; n * n * 4];
    for (i, px) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = (((i % n) as f32 + 0.5) * scale - 128.0, ((i / n) as f32 + 0.5) * scale - 128.0);
        let edge = 1.0 / scale;
        let d = x.hypot(y);
        // Traits épaissis : à 18 points, les ondes fines disparaîtraient.
        let ring = |r: f32| ((14.0 - (d - r).abs()) * edge).clamp(0.0, 1.0);
        let mark = ((30.0 - d) * edge).clamp(0.0, 1.0).max(ring(66.0)).max(ring(112.0) * 0.75);
        px[3] = (255.0 * mark) as u8;
    }
    rgba
}

pub fn icon(dot: bool) -> eframe::egui::IconData {
    eframe::egui::IconData { rgba: pixels(256, dot), width: 256, height: 256 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dot_only_changes_the_corner() {
        let (plain, dotted) = (pixels(64, false), pixels(64, true));
        let at = |rgba: &[u8], x: usize, y: usize| rgba[(y * 64 + x) * 4..][..4].to_vec();
        // Le centre reste blanc, le coin haut droit devient rouge.
        assert_eq!(at(&plain, 32, 32), at(&dotted, 32, 32));
        assert_eq!(at(&plain, 32, 32)[..3], [255, 255, 255]);
        let corner = at(&dotted, 52, 10);
        assert!(corner[0] > 200 && corner[1] < 80 && corner[3] == 255, "{corner:?}");
        assert_ne!(at(&plain, 52, 10), corner);
        // Les bords restent transparents.
        assert_eq!(at(&plain, 0, 63)[3], 0);
        assert_eq!(template(36).len(), 36 * 36 * 4);
    }
}
