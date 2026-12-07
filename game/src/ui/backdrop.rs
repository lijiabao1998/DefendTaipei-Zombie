//! Pictures of the game itself, shown behind the loading screen.
//!
//! Every picture is a frame of this build, captured without the HUD by
//! `--qa` with `DEFEND_TAIPEI_ZOMBIE_QA_BACKDROPS` (see `qa_backdrops.rs`),
//! so what the player sees while waiting is the place they are about to walk into.
//! They are decoded on first use and kept.

use bevy::asset::RenderAssetUsages;
use bevy::image::{CompressedImageFormats, ImageSampler, ImageType};
use bevy::prelude::*;

use crate::i18n::Language;

pub struct Backdrop {
    pub png: &'static [u8],
    pub zh: &'static str,
    pub en: &'static str,
    /// The subject, in fractions of the picture, kept in view when it is cropped.
    pub focus: Vec2,
}

impl Backdrop {
    pub fn caption(&self, lang: Language) -> &'static str {
        crate::i18n::tr(lang, self.zh, self.en)
    }
}

/// The captured pictures, in the order the loading screen shows them. The
/// survivor stands at the centre of every picture; `focus` keeps them a little
/// above the middle, clear of the text at the bottom.
pub const BACKDROPS: &[Backdrop] = &[
    Backdrop {
        png: include_bytes!("../../../assets/backdrops/longshan.png"),
        zh: "龍山寺廟埕，傍晚",
        en: "Longshan Temple square, dusk",
        focus: Vec2::new(0.5, 0.56),
    },
    Backdrop {
        png: include_bytes!("../../../assets/backdrops/redhouse.png"),
        zh: "西門紅樓，午後",
        en: "The Red House, afternoon",
        focus: Vec2::new(0.5, 0.56),
    },
    Backdrop {
        png: include_bytes!("../../../assets/backdrops/bopiliao.png"),
        zh: "剝皮寮老街，上午",
        en: "Bopiliao, morning",
        focus: Vec2::new(0.5, 0.56),
    },
    Backdrop {
        png: include_bytes!("../../../assets/backdrops/huaxi.png"),
        zh: "華西街夜市，封鎖夜",
        en: "Huaxi Street night market, lockdown night",
        focus: Vec2::new(0.5, 0.56),
    },
    Backdrop {
        png: include_bytes!("../../../assets/backdrops/street-morning.png"),
        zh: "萬華的大街，清晨",
        en: "A Wanhua main road, dawn",
        focus: Vec2::new(0.5, 0.56),
    },
    Backdrop {
        png: include_bytes!("../../../assets/backdrops/street-night.png"),
        zh: "萬華的大街，深夜",
        en: "A Wanhua main road, late night",
        focus: Vec2::new(0.5, 0.56),
    },
];

/// First backdrop index reserved as the signature landmark shot.
#[allow(dead_code)]
pub const TITLE: usize = 0;

#[derive(Resource, Default)]
pub struct BackdropImages(Vec<Option<(Handle<Image>, Vec2)>>);

/// The decoded picture and its size in pixels.
pub fn image(
    images: &mut Assets<Image>,
    cache: &mut BackdropImages,
    index: usize,
) -> Option<(Handle<Image>, Vec2)> {
    let backdrop = BACKDROPS.get(index)?;
    if cache.0.len() < BACKDROPS.len() {
        cache.0.resize(BACKDROPS.len(), None);
    }
    if let Some(found) = &cache.0[index] {
        return Some(found.clone());
    }
    let image = Image::from_buffer(
        backdrop.png,
        ImageType::Extension("png"),
        CompressedImageFormats::NONE,
        true,
        ImageSampler::linear(),
        RenderAssetUsages::RENDER_WORLD,
    )
    .ok()?;
    let size = Vec2::new(image.width() as f32, image.height() as f32);
    let found = (images.add(image), size);
    cache.0[index] = Some(found.clone());
    Some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_picture_decodes_square_with_a_caption() {
        assert!(TITLE < BACKDROPS.len());
        for backdrop in BACKDROPS {
            let image = Image::from_buffer(
                backdrop.png,
                ImageType::Extension("png"),
                CompressedImageFormats::NONE,
                true,
                ImageSampler::linear(),
                RenderAssetUsages::RENDER_WORLD,
            )
            .expect("embedded backdrop decodes");
            assert_eq!(image.width(), image.height(), "{}", backdrop.en);
            assert!(image.width() >= 512, "{}", backdrop.en);
            assert!(!backdrop.zh.is_empty() && !backdrop.en.is_empty());
            assert!(
                (0.0..=1.0).contains(&backdrop.focus.x) && (0.0..=1.0).contains(&backdrop.focus.y)
            );
        }
    }
}
