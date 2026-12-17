//! Isometric orthographic follow camera, matching the web build's feel:
//! fixed offset (40, 56, 40) from the player, ~44 m of street visible vertically
//! in landscape, a tighter framing in portrait, wheel / pinch zoom 0.5×–3.2×.

use bevy::{
    camera::ScalingMode,
    input::mouse::{AccumulatedMouseScroll, MouseScrollUnit},
    prelude::*,
    render::{renderer::RenderAdapterInfo, view::NoIndirectDrawing},
    window::PrimaryWindow,
};

use crate::player::Player;

pub const CAM_OFFSET: Vec3 = Vec3::new(40.0, 56.0, 40.0);
/// Shared desktop / phone range, including a closer view of indoor fixtures.
pub const ZOOM_RANGE: std::ops::RangeInclusive<f32> = 0.5..=3.2;

/// Current zoom factor (1 = default). Touch pinch writes to it from `touch.rs`.
#[derive(Resource)]
pub struct CameraZoom(pub f32);

impl Default for CameraZoom {
    fn default() -> Self {
        Self(1.0)
    }
}

#[derive(Component)]
pub struct GameCamera;

pub struct CameraPlugin;

impl Plugin for CameraPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CameraZoom>()
            .add_systems(Startup, spawn_camera)
            .add_systems(
                PostUpdate,
                (
                    sync_camera_preset,
                    wheel_zoom,
                    fit_projection,
                    follow_player,
                )
                    .chain()
                    .before(TransformSystems::Propagate)
                    .run_if(crate::boot::started),
            );
    }
}

fn spawn_camera(mut commands: Commands, adapter: Option<Res<RenderAdapterInfo>>) {
    let target = crate::player::spawn_point();
    let mut camera = commands.spawn((
        GameCamera,
        Camera3d::default(),
        Projection::from(OrthographicProjection {
            scaling_mode: ScalingMode::FixedVertical {
                viewport_height: 44.0,
            },
            near: -200.0,
            far: 400.0,
            ..OrthographicProjection::default_3d()
        }),
        Transform::from_translation(target + CAM_OFFSET).looking_at(target, Vec3::Y),
        // the Web renderer: ACES filmic tone mapping, antialiasing, and a linear
        // fog whose colour and distances follow the time of day
        // (`atmosphere::street_fog`).
        // MSAA can panic on some Android GPUs (bevyengine/bevy#8229), so phones
        // smooth edges with FXAA, a post pass with no multisampled targets.
        bevy::core_pipeline::tonemapping::Tonemapping::AcesFitted,
        // three.js scales the input of its ACES curve by 1 / 0.6 (atmosphere.rs
        // opens it further at night)
        bevy::camera::Exposure {
            ev100: crate::map::atmosphere::night_ev100(0.0),
        },
        #[cfg(not(target_os = "android"))]
        Msaa::Sample4,
        #[cfg(target_os = "android")]
        Msaa::Off,
        #[cfg(target_os = "android")]
        bevy::anti_alias::fxaa::Fxaa::default(),
        DistanceFog {
            color: Color::srgb_u8(0x9a, 0xa4, 0xac),
            falloff: FogFalloff::Linear {
                start: 60.0,
                end: 160.0,
            },
            ..default()
        },
    ));
    let adapter_name = adapter.as_deref().map(|info| info.name.as_str());
    if indirect_draws_unreliable(cfg!(target_os = "android"), adapter_name) {
        // only takes effect when added with the camera; its sun shadow cascades inherit it
        camera.insert(NoIndirectDrawing);
    }
}

/// Whether this camera must draw with plain instanced draws instead of
/// GPU-culled indirect draws. Those read each batch's draw count from a buffer
/// that a compute pass fills earlier in the same frame, and Adreno drivers can
/// start the draw before that write lands (bevyengine/bevy#26928,
/// gfx-rs/wgpu#11387). Whole batches, such as one building's walls, then drop
/// out of the sun's shadow map for a frame, so building shadows flicker while
/// the player walks. An Android adapter not known yet is treated as Adreno,
/// since the camera only takes this setting when it is spawned.
fn indirect_draws_unreliable(android: bool, adapter_name: Option<&str>) -> bool {
    android && adapter_name.is_none_or(|name| name.contains("Adreno"))
}

fn sync_camera_preset(
    prefs: Option<Res<crate::settings::GamePreferences>>,
    flow: Option<Res<State<crate::game_flow::GameFlow>>>,
    mut zoom: ResMut<CameraZoom>,
    mut last: Local<Option<crate::settings::CameraPreset>>,
    mut was_playing: Local<bool>,
) {
    let Some(prefs) = prefs.as_deref() else {
        return;
    };
    let in_run = flow.as_deref().is_some_and(|f| {
        matches!(
            f.get(),
            crate::game_flow::GameFlow::Prologue | crate::game_flow::GameFlow::Playing
        )
    });
    let entered_run = in_run && !*was_playing;
    *was_playing = in_run;
    if *last != Some(prefs.camera_preset) || entered_run {
        zoom.0 = prefs.camera_preset.zoom();
        *last = Some(prefs.camera_preset);
    }
}

fn wheel_zoom(
    scroll: Res<AccumulatedMouseScroll>,
    modal: Option<Res<crate::ui::UiModal>>,
    pause: Option<Res<crate::ui::PauseOpen>>,
    mut zoom: ResMut<CameraZoom>,
) {
    if modal.is_some_and(|m| m.blocks_input()) || pause.is_some_and(|p| p.0) {
        return;
    }
    let dy = match scroll.unit {
        MouseScrollUnit::Line => scroll.delta.y,
        MouseScrollUnit::Pixel => scroll.delta.y / 40.0,
    };
    if dy != 0.0 {
        zoom.0 = (zoom.0 * 1.1f32.powf(dy)).clamp(*ZOOM_RANGE.start(), *ZOOM_RANGE.end());
    }
}

/// Visible half-height in world units for a given aspect ratio (web build formula).
pub fn half_height(aspect: f32, zoom: f32) -> f32 {
    let s = if aspect < 1.0 {
        (16.0 / aspect).max(22.0) * 0.62
    } else {
        22.0
    };
    s / zoom
}

/// Re-fits the projection whenever the window is resized or rotated.
fn fit_projection(
    window: Single<&Window, With<PrimaryWindow>>,
    zoom: Res<CameraZoom>,
    mut projection: Single<&mut Projection, With<GameCamera>>,
) {
    let size = window.size();
    if size.y <= 0.0 {
        return;
    }
    let want = half_height(size.x / size.y, zoom.0) * 2.0;
    if let Projection::Orthographic(ortho) = projection.as_mut()
        && !matches!(ortho.scaling_mode, ScalingMode::FixedVertical { viewport_height } if (viewport_height - want).abs() < 1e-3)
    {
        ortho.scaling_mode = ScalingMode::FixedVertical {
            viewport_height: want,
        };
    }
}

fn follow_player(
    player: Single<&Transform, (With<Player>, Without<GameCamera>)>,
    mut cam: Single<&mut Transform, With<GameCamera>>,
) {
    let target = player.translation;
    cam.translation = target + CAM_OFFSET;
    cam.look_at(target, Vec3::Y);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adreno_phones_draw_without_indirect_counts() {
        // Snapdragon 8 Gen 2 / 8 Gen 3 / 8 Elite report these names through Vulkan
        for name in ["Adreno (TM) 740", "Adreno (TM) 750", "Adreno (TM) 830"] {
            assert!(indirect_draws_unreliable(true, Some(name)), "{name}");
        }
        // the adapter can be unknown when the camera spawns; the setting cannot be added later
        assert!(indirect_draws_unreliable(true, None));
    }

    #[test]
    fn other_gpus_keep_gpu_culling() {
        assert!(!indirect_draws_unreliable(true, Some("Mali-G715")));
        assert!(!indirect_draws_unreliable(
            true,
            Some("PowerVR D-Series DXT-48-1536")
        ));
        // desktop and the desktop QA runs never take the workaround, whatever the adapter
        assert!(!indirect_draws_unreliable(false, Some("Adreno (TM) 740")));
        assert!(!indirect_draws_unreliable(
            false,
            Some("llvmpipe (LLVM 19.1.7, 256 bits)")
        ));
        assert!(!indirect_draws_unreliable(false, None));
    }

    #[test]
    fn spawned_camera_matches_the_platform_rule() {
        let mut app = App::new();
        app.add_systems(Startup, spawn_camera);
        app.update();
        let world = app.world_mut();
        let mut cameras = world.query_filtered::<Has<NoIndirectDrawing>, With<GameCamera>>();
        let flags: Vec<bool> = cameras.iter(world).collect();
        assert_eq!(
            flags,
            vec![indirect_draws_unreliable(cfg!(target_os = "android"), None)]
        );
    }
}
