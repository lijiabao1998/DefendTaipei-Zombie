//! Shared palette and cover-crop helper for the loading screen.

use bevy::prelude::*;

/// The darkest surface behind the loading screen and under the pictures.
pub const INK: Color = Color::srgb(0.047, 0.051, 0.059);
/// Body text.
pub const TEXT: Color = Color::srgb(0.93, 0.93, 0.91);
/// Secondary text.
pub const DIM: Color = Color::srgb(0.62, 0.65, 0.67);
/// The one accent for the loading bar.
pub const SIGNAL: Color = Color::srgb(0.80, 0.20, 0.16);

/// The part of a `size` picture that covers a `viewport` without stretching,
/// centred on `focus` (fractions of the picture) as far as the picture allows.
pub fn cover_rect(size: Vec2, viewport: Vec2, focus: Vec2) -> Rect {
    if size.x <= 0.0 || size.y <= 0.0 || viewport.x <= 0.0 || viewport.y <= 0.0 {
        return Rect::from_corners(Vec2::ZERO, size.max(Vec2::ONE));
    }
    let scale = (viewport.x / size.x).max(viewport.y / size.y);
    let crop = viewport / scale;
    let centre = (size * focus).clamp(crop * 0.5, size - crop * 0.5);
    Rect::from_center_size(centre, crop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cover_crop_keeps_the_picture_shape_and_stays_inside_it() {
        let size = Vec2::new(1600.0, 1600.0);
        for viewport in [
            Vec2::new(390.0, 844.0),
            Vec2::new(1280.0, 720.0),
            Vec2::new(800.0, 360.0),
        ] {
            for focus in [Vec2::splat(0.5), Vec2::new(0.0, 1.0), Vec2::new(0.9, 0.1)] {
                let r = cover_rect(size, viewport, focus);
                assert!(r.min.x >= -0.01 && r.min.y >= -0.01, "{r:?}");
                assert!(
                    r.max.x <= size.x + 0.01 && r.max.y <= size.y + 0.01,
                    "{r:?}"
                );
                let ratio = r.width() / r.height();
                assert!((ratio - viewport.x / viewport.y).abs() < 1e-3);
            }
        }
    }
}
