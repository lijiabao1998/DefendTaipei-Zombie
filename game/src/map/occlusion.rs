//! Web `map/occlusion.ts` camera-to-player circular sightline cutaway shader.
//!
//! Uses a Bevy [`MaterialExtension`] over [`StandardMaterial`] to open a smooth
//! dither-rimmed cylinder around the camera-to-player ray on building walls,
//! roofs, arcades, signs, columns, shutters and foliage above `y = 0.35 m`,
//! keeping ground planes and emissive street signals untouched.

use bevy::{
    asset::uuid_handle,
    pbr::{ExtendedMaterial, MaterialExtension},
    prelude::*,
    render::render_resource::{AsBindGroup, ShaderType},
    shader::{Shader, ShaderRef},
};

use crate::game_flow::GameFlow;
use crate::player::Player;

use super::{build::Mat, textures::MapMaterials, world};

pub const OCCLUSION_SHADER_HANDLE: Handle<Shader> =
    uuid_handle!("9f4e2b17-7a1d-4c88-b310-6e824c1a9f02");

#[derive(ShaderType, Clone, Copy, Debug, Default, Reflect, PartialEq)]
pub struct OcclusionCutawayUniform {
    /// `xyz` = player sightline focus (`translation + (0, 1.1, 0)`), `w` = radius (`0.0` disables).
    pub player_radius: Vec4,
    /// `xyz` = normalized camera offset direction, `w` = minimum world `Y` to cut (`0.35`).
    pub cam_dir_miny: Vec4,
    /// `x` = how bright the painted wall windows that are lit glow (0 = none);
    /// only the solid wall materials set it. See `atmosphere::Glow::wall_windows`.
    pub lit_windows: Vec4,
}

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone, Default)]
pub struct OcclusionCutaway {
    #[uniform(100)]
    pub data: OcclusionCutawayUniform,
}

impl MaterialExtension for OcclusionCutaway {
    fn fragment_shader() -> ShaderRef {
        OCCLUSION_SHADER_HANDLE.into()
    }
}

pub type CutawayMaterial = ExtendedMaterial<StandardMaterial, OcclusionCutaway>;

#[derive(Resource, Clone)]
pub struct CutawayMaterials {
    pub walls: Vec<Handle<CutawayMaterial>>,
    pub walls_faded: Vec<Handle<CutawayMaterial>>,
    pub roofs: Vec<Handle<CutawayMaterial>>,
    pub tin: Handle<CutawayMaterial>,
    pub facade_tile: Handle<CutawayMaterial>,
    pub column: Handle<CutawayMaterial>,
    pub shutter: Handle<CutawayMaterial>,
    pub ceiling: Handle<CutawayMaterial>,
    pub lamp: Handle<CutawayMaterial>,
    pub window_glow: Handle<CutawayMaterial>,
    pub candle_glow: Handle<CutawayMaterial>,
    pub arcade_glow: Handle<CutawayMaterial>,
    pub vcol: Handle<CutawayMaterial>,
    pub metal: Handle<CutawayMaterial>,
    pub glass: Handle<CutawayMaterial>,
    pub signs: Handle<CutawayMaterial>,
    pub vsigns: Handle<CutawayMaterial>,
    pub brick: Handle<CutawayMaterial>,
    pub foliage: Handle<CutawayMaterial>,
}

/// Ground planes and cycling traffic-signal lights keep standard materials.
pub fn is_occludable(k: Mat) -> bool {
    !matches!(
        k,
        Mat::Road
            | Mat::Ground
            | Mat::Walk
            | Mat::Curb
            | Mat::Floor
            | Mat::ArcadeFloor(_)
            | Mat::Marking
            | Mat::Signal(_)
    )
}

pub fn target_cutaway_radius(flow: &GameFlow, inside: bool, under_arcade: bool) -> f32 {
    if !matches!(flow, GameFlow::Playing | GameFlow::Prologue) {
        return 0.0;
    }
    if inside {
        3.0
    } else if under_arcade {
        5.5
    } else {
        6.0
    }
}

pub fn effective_cutaway_radius(
    mode: crate::settings::CutawayMode,
    flow: &GameFlow,
    inside: bool,
    under_arcade: bool,
) -> f32 {
    if mode == crate::settings::CutawayMode::SmartCircle {
        target_cutaway_radius(flow, inside, under_arcade)
    } else {
        0.0
    }
}

impl CutawayMaterials {
    pub fn from_map_materials(
        map_mats: &MapMaterials,
        std_mats: &Assets<StandardMaterial>,
        cutaway_mats: &mut Assets<CutawayMaterial>,
    ) -> Self {
        let mut wrap = |handle: &Handle<StandardMaterial>| -> Handle<CutawayMaterial> {
            let base = std_mats.get(handle).cloned().unwrap_or_default();
            cutaway_mats.add(ExtendedMaterial {
                base,
                extension: OcclusionCutaway::default(),
            })
        };
        Self {
            walls: map_mats.walls.iter().map(&mut wrap).collect(),
            walls_faded: map_mats.walls_faded.iter().map(&mut wrap).collect(),
            roofs: map_mats.roofs.iter().map(&mut wrap).collect(),
            tin: wrap(&map_mats.tin),
            facade_tile: wrap(&map_mats.facade_tile),
            column: wrap(&map_mats.column),
            shutter: wrap(&map_mats.shutter),
            ceiling: wrap(&map_mats.ceiling),
            lamp: wrap(&map_mats.lamp),
            window_glow: wrap(&map_mats.window_glow),
            candle_glow: wrap(&map_mats.candle_glow),
            arcade_glow: wrap(&map_mats.arcade_glow),
            vcol: wrap(&map_mats.vcol),
            metal: wrap(&map_mats.metal),
            glass: wrap(&map_mats.glass),
            signs: wrap(&map_mats.signs),
            vsigns: wrap(&map_mats.vsigns),
            brick: wrap(&map_mats.brick),
            foliage: wrap(&map_mats.foliage),
        }
    }

    pub fn material(&self, k: Mat) -> Option<Handle<CutawayMaterial>> {
        if !is_occludable(k) {
            return None;
        }
        Some(match k {
            Mat::Wall(i) => self.walls[i as usize % self.walls.len()].clone(),
            Mat::Roof(i) => self.roofs[i as usize % self.roofs.len()].clone(),
            Mat::Tin => self.tin.clone(),
            Mat::FacadeTile => self.facade_tile.clone(),
            Mat::Column => self.column.clone(),
            Mat::Shutter => self.shutter.clone(),
            Mat::Ceiling => self.ceiling.clone(),
            Mat::Lamp => self.lamp.clone(),
            Mat::WindowGlow => self.window_glow.clone(),
            Mat::CandleGlow => self.candle_glow.clone(),
            Mat::ArcadeGlow => self.arcade_glow.clone(),
            Mat::VCol => self.vcol.clone(),
            Mat::Metal => self.metal.clone(),
            Mat::Glass => self.glass.clone(),
            Mat::Sign => self.signs.clone(),
            Mat::VSign => self.vsigns.clone(),
            Mat::Brick => self.brick.clone(),
            Mat::Foliage => self.foliage.clone(),
            Mat::Floor
            | Mat::ArcadeFloor(_)
            | Mat::Signal(_)
            | Mat::Road
            | Mat::Ground
            | Mat::Marking
            | Mat::Walk
            | Mat::Curb => return None,
        })
    }

    pub fn all_handles(&self) -> impl Iterator<Item = &Handle<CutawayMaterial>> {
        self.walls
            .iter()
            .chain(self.walls_faded.iter())
            .chain(self.roofs.iter())
            .chain([
                &self.tin,
                &self.facade_tile,
                &self.column,
                &self.shutter,
                &self.ceiling,
                &self.lamp,
                &self.window_glow,
                &self.candle_glow,
                &self.arcade_glow,
                &self.vcol,
                &self.metal,
                &self.glass,
                &self.signs,
                &self.vsigns,
                &self.brick,
                &self.foliage,
            ])
    }
}

pub fn install(app: &mut App) {
    if !app.world().contains_resource::<Assets<Shader>>() {
        return;
    }
    let shader = Shader::from_wesl(
        include_str!("../../../assets/shaders/occlusion_cutaway.wesl"),
        "shaders/occlusion_cutaway.wesl",
    );
    app.world_mut()
        .resource_mut::<Assets<Shader>>()
        .insert(OCCLUSION_SHADER_HANDLE.id(), shader)
        .expect("insert synchronous occlusion cutaway shader");
    app.add_plugins(MaterialPlugin::<CutawayMaterial>::default());
}

pub fn update_occlusion_uniforms(
    flow: Option<Res<State<GameFlow>>>,
    prefs: Option<Res<crate::settings::GamePreferences>>,
    player: Option<Single<&Transform, With<Player>>>,
    mats: Option<Res<CutawayMaterials>>,
    mut assets: Option<ResMut<Assets<CutawayMaterial>>>,
    mut last: Local<Option<OcclusionCutawayUniform>>,
) {
    let (Some(mats), Some(assets)) = (mats, assets.as_deref_mut()) else {
        return;
    };
    let current_flow = flow.as_deref().map(State::get).unwrap_or(&GameFlow::Title);
    let mode = prefs
        .as_deref()
        .map_or(crate::settings::CutawayMode::SmartCircle, |p| {
            p.cutaway_mode
        });
    let pos = player
        .map(|tf| tf.translation)
        .unwrap_or_else(crate::player::spawn_point);
    let p2 = pos.xz();
    let w = world();
    let inside = w.indoor_bld_at(p2).is_some();
    let under_arcade = !inside && w.live_bld_at(p2).is_some_and(|b| b.arcade.is_some());
    let radius = effective_cutaway_radius(mode, current_flow, inside, under_arcade);
    let cam_dir = crate::camera::CAM_OFFSET.normalize();
    let next = OcclusionCutawayUniform {
        player_radius: Vec4::new(pos.x, pos.y + 1.1, pos.z, radius),
        cam_dir_miny: Vec4::new(cam_dir.x, cam_dir.y, cam_dir.z, 0.35),
        lit_windows: Vec4::ZERO,
    };
    if last.as_ref().is_some_and(|prev| {
        (prev.player_radius - next.player_radius).length_squared() <= 0.0004
            && (prev.cam_dir_miny - next.cam_dir_miny).length_squared() <= 0.0004
    }) {
        return;
    }
    for handle in mats.all_handles() {
        if let Some(mut mat) = assets.get_mut(handle) {
            // the lit wall windows belong to the hour; keep each material's own
            mat.extension.data.player_radius = next.player_radius;
            mat.extension.data.cam_dir_miny = next.cam_dir_miny;
        }
    }
    *last = Some(next);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ground_and_signal_materials_bypass_cutaway() {
        for mat in [
            Mat::Road,
            Mat::Ground,
            Mat::Walk,
            Mat::Curb,
            Mat::Floor,
            Mat::ArcadeFloor(0),
            Mat::Marking,
            Mat::Signal(0),
        ] {
            assert!(!is_occludable(mat));
        }
        for mat in [
            Mat::Wall(0),
            Mat::Roof(0),
            Mat::Tin,
            Mat::FacadeTile,
            Mat::Column,
            Mat::Shutter,
            Mat::Ceiling,
            Mat::VCol,
            Mat::Metal,
            Mat::Glass,
            Mat::Sign,
            Mat::VSign,
            Mat::Brick,
            Mat::Foliage,
            Mat::Lamp,
            Mat::WindowGlow,
            Mat::CandleGlow,
            Mat::ArcadeGlow,
        ] {
            assert!(is_occludable(mat));
        }
    }

    #[test]
    fn cutaway_radius_follows_game_flow_and_shelter_context() {
        assert_eq!(target_cutaway_radius(&GameFlow::Title, false, false), 0.0);
        assert_eq!(target_cutaway_radius(&GameFlow::Playing, false, false), 6.0);
        assert_eq!(target_cutaway_radius(&GameFlow::Playing, false, true), 5.5);
        assert_eq!(target_cutaway_radius(&GameFlow::Playing, true, false), 3.0);
        assert_eq!(
            target_cutaway_radius(&GameFlow::Prologue, false, false),
            6.0
        );
        assert_eq!(
            effective_cutaway_radius(
                crate::settings::CutawayMode::SmartCircle,
                &GameFlow::Playing,
                false,
                false
            ),
            6.0
        );
        assert_eq!(
            effective_cutaway_radius(
                crate::settings::CutawayMode::Translucent,
                &GameFlow::Playing,
                false,
                false
            ),
            0.0
        );
        assert_eq!(
            effective_cutaway_radius(
                crate::settings::CutawayMode::IndoorOnly,
                &GameFlow::Playing,
                true,
                false
            ),
            0.0
        );
    }

    #[test]
    fn cutaway_materials_mirror_every_occludable_slot() {
        let mut images = Assets::<Image>::default();
        let mut std_mats = Assets::<StandardMaterial>::default();
        let mut cutaway_mats = Assets::<CutawayMaterial>::default();
        let map_mats = crate::map::textures::build_materials(&mut images, &mut std_mats);
        let cutaway = CutawayMaterials::from_map_materials(&map_mats, &std_mats, &mut cutaway_mats);
        assert_eq!(cutaway.walls.len(), map_mats.walls.len());
        assert_eq!(cutaway.walls_faded.len(), map_mats.walls_faded.len());
        assert_eq!(cutaway.roofs.len(), map_mats.roofs.len());
        assert!(cutaway.material(Mat::Wall(0)).is_some());
        assert!(cutaway.material(Mat::Sign).is_some());
        assert!(cutaway.material(Mat::Road).is_none());
        assert!(cutaway.material(Mat::Signal(0)).is_none());
    }
}
