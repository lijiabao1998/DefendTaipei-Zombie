//! Bounded native version of the Web alley / lit-window / rain presentation.
//!
//! Street lamps, arcade fixtures and occupied windows use separate shared emission.
//! Six shadowless spot lights follow original world sources, with indexed selection and
//! dark handoffs. Rain has one reusable mesh, capped at 240 streaks, and does not fall
//! through roofs or arcades. Gameplay still owns weather, power and the clock.

pub mod lighting;
pub use lighting::{
    CITY_LIGHT_COUNT, FRONTAGE_LIGHT_COUNT, LIGHT_ENTER_RADIUS, LIGHT_EXIT_RADIUS, LIGHT_GRID_CELL,
    LIGHT_RETAIN_ADVANTAGE, LightKind, LightSelection, LightSite, LightSiteIndex, LightSource,
    STREET_LIGHT_COUNT, arcade_lamp_count, arcade_lamp_position, plan_city_lights,
};

use bevy::{
    asset::RenderAssetUsages,
    camera::visibility::NoFrustumCulling,
    mesh::{Indices, PrimitiveTopology},
    prelude::*,
};

use super::{textures::MapMaterials, world};
use crate::{
    game_flow::{Campaign, GameFlow},
    player::Player,
    survival::ShelterEnvironment,
    ui::PauseOpen,
    worldplay::{ScavengeState, WorldSet},
};

const LIGHT_REFRESH_SECONDS: f32 = 0.5;
const LIGHT_FADE_SECONDS: f32 = 0.18;
pub const MAX_RAIN_STREAKS: usize = 240;
const RAIN_RADIUS: f32 = 28.0;

/// Render-state evidence used by native QA. These are actual submitted scene counts.
#[derive(Resource, Default, Debug)]
pub struct AtmosphereState {
    pub night: f32,
    pub power: bool,
    pub wetness: f32,
    pub active_lights: usize,
    pub rain_streaks: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightingProfile {
    pub daylight: f32,
    pub night: f32,
    pub lamp_strength: f32,
    /// `GlobalAmbientLight::brightness`: the brightest channel of `ambient_rgb`.
    pub ambient: f32,
    /// The ambient light as linear colour times brightness.
    pub ambient_rgb: Vec3,
    /// The [`SkyFill`] light from straight above, linear colour times lux.
    pub sky_rgb: Vec3,
    pub sun: f32,
    pub wetness: f32,
    /// v24.0 golden hour / blue dawn warmth (`taipeiLight` warm).
    pub warm: f32,
}

/// Night sky light with and without the city's power. Darker than the first
/// port (260 / 95), which washed the lamp pools and lit windows into a flat
/// blue; still well above the Web's, which sinks the street on a phone.
pub const NIGHT_SKY: f32 = 150.0;
pub const BLACKOUT_SKY: f32 = 60.0;
/// The native moonlight, the sun's floor at night (the Web's is 0.15 × [`WEB_LUX`]).
pub const MOONLIGHT: f32 = 220.0;

/// Lux for one unit of a three.js light. Bevy shades `albedo × E / π × exposure`
/// and three.js `albedo × I / π / 0.6`; at the day exposure, 1 / (1.2 × 2^8.96),
/// the two meet when E = I × 2 × 2^8.96.
pub const WEB_LUX: f32 = 996.0;
/// Bevy's ambient term is `albedo × 0.4524` (EnvBRDFApprox at roughness 1,
/// without the DFG table) times the light, where three.js divides by π.
pub const AMBIENT_DIFFUSE: f32 = 0.4524;
/// The Web hemisphere light's ground colour.
const WEB_GROUND: Color = Color::srgb(
    0x4a as f32 / 255.0,
    0x40 as f32 / 255.0,
    0x30 as f32 / 255.0,
);

/// The sky half of the Web's hemisphere light, from straight above and
/// shadowless like it. The uniform ambient carries what a wall gets, the
/// mean of sky and ground; this adds the rest of the sky to the ground and roofs.
#[derive(Component)]
pub struct SkyFill;

/// The one shadow-casting sun.
#[derive(Component)]
pub struct Sun;

/// The Web's `nightAdapt`: a soft light that follows the survivor at night
/// (0xb8c8df, 2.6 m up, 6 m reach), so the dark around them still reads.
#[derive(Component)]
pub struct NightAdapt;
const NIGHT_ADAPT_LUMENS: f32 = 21_000.0;

/// three.js' ACES scales its input by `toneMappingExposure / 0.6` and Bevy's
/// does not. Camera exposure covers lit surfaces; the Web's emitters and unlit
/// panes need the factor themselves to land at the same place on the curve.
pub const ACES_INPUT: f32 = 1.0 / 0.6;

/// How bright the city's own lights are for this hour and supply, in the
/// Web's numbers times [`ACES_INPUT`]. Emissive colours are linear.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glow {
    /// `lampHeadMat`: emissive 0xffc070 at `night × 2.5`.
    pub lamp: [f32; 3],
    /// `litMat`, an unlit level that each pane's vertex colour tints.
    pub window: f32,
    /// `arcade.ts` `LAMP_M`: 0xfff4e0 at 1.2, here only while there is power.
    pub arcade: [f32; 3],
    /// Shop and fascia signs, `emissiveIntensity` 0.4 at night. The Web keeps
    /// a daytime floor too; here the sun already makes them read, and the
    /// temple's plaques share this atlas and must not glow in its colours.
    pub sign: f32,
    /// The projecting signs, `0.12 + 0.85 night`, at night only (as above).
    pub vsign: f32,
    /// `litwin.ts`: the painted windows in the walls, `0.9 night` with power.
    pub wall_windows: f32,
}

pub fn glow(p: &LightingProfile, power: bool) -> Glow {
    let rgb = |hex: Color, k: f32| {
        let c = hex.to_linear();
        [c.red * k, c.green * k, c.blue * k]
    };
    let lit = p.lamp_strength;
    Glow {
        lamp: rgb(Color::srgb_u8(0xff, 0xc0, 0x70), 2.5 * lit * ACES_INPUT),
        window: window_level(p.night, power) * ACES_INPUT,
        arcade: rgb(Color::srgb_u8(0xff, 0xf4, 0xe0), 1.2 * lit * ACES_INPUT),
        sign: 0.4 * lit * ACES_INPUT,
        vsign: 0.97 * lit * ACES_INPUT,
        wall_windows: 0.9 * lit * ACES_INPUT,
    }
}

/// `facade.ts`: occupied rooms behind the glass, `0.42 + 0.58 min(1, 1.3 night)`
/// with power and `0.18 (1 − night) + 0.04` without.
pub fn window_level(night: f32, power: bool) -> f32 {
    if power {
        0.42 + 0.58 * (night * 1.3).min(1.0)
    } else {
        0.18 * (1.0 - night) + 0.04
    }
}

/// The candle or camping lamp in the rooms people still live in (v24.10):
/// lit like the rest while there is power, and after the blackout the only
/// light left in the street, unsteady. `seconds` drives the flicker.
pub fn candle_level(night: f32, power: bool, seconds: f32) -> f32 {
    if power {
        return window_level(night, power) * ACES_INPUT;
    }
    let flicker = 0.82 + 0.1 * (seconds * 7.3).sin() + 0.08 * (seconds * 13.1 + 1.7).sin();
    (0.12 * (1.0 - night) + (night * 1.3).min(1.0) * 0.78 * flicker) * ACES_INPUT
}

fn smooth(x: f32) -> f32 {
    let k = x.clamp(0.0, 1.0);
    k * k * (3.0 - 2.0 * k)
}

/// three.js `smoothstep(a, b, x)` (the Web's `sstep`).
fn sstep(a: f32, b: f32, x: f32) -> f32 {
    smooth((x - a) / (b - a))
}

/// v24.0 Taipei daylight (`taipeiLight`): a quick dawn 05:12–06:42, a flat
/// humid-grey day, golden hour from 16:18 and blue hour until full dark at
/// 19:42, just before the curfew. Gameplay night is unchanged.
pub fn taipei_light(hour: f32) -> (f32, f32) {
    let day = sstep(5.2, 6.7, hour) * (1.0 - sstep(17.4, 19.7, hour));
    let warm = (sstep(5.2, 6.0, hour) * (1.0 - sstep(6.0, 7.2, hour)) * 0.6)
        .max(sstep(16.3, 17.8, hour) * (1.0 - sstep(18.4, 19.7, hour)));
    (day, warm)
}

/// 18:33, the middle of the Taipei dusk (`taipei_light` day = 0.5).
pub const HALF_DUSK_MINUTE: f32 = 1113.0;

/// The Web's fog and clear colour for the time of day and rain.
pub fn fog_color(day: f32, warm: f32, rain: f32) -> Color {
    let lerp = |a: Vec3, b: Vec3, t: f32| a + (b - a) * t.clamp(0.0, 1.0);
    let c = |h: u32| {
        let s = Srgba::hex(format!("{h:06x}")).unwrap();
        Vec3::new(s.red, s.green, s.blue)
    };
    let mut f = lerp(c(0x0c1220), c(0xb3bcc0), day);
    f = lerp(f, c(0xd99a6c), warm * 0.45);
    f = lerp(f, c(0x5a6068) * (0.3 + day * 0.7), rain * 0.5);
    Color::srgb(f.x, f.y, f.z)
}

/// The street fog for the time of day: colour, start and end in metres.
///
/// three.js mixes its fog into the finished, tone-mapped pixel with
/// `smoothstep(60, 160, depth)`; Bevy mixes it into the light before the tone
/// map, where the Web's colour and distances wash the whole street grey by
/// day. So by day the fog colour is the one that tone-maps to the Web's
/// on-screen fog, and the ramp runs 70–260 m: the best fit of the Web's
/// pixels over the 52–102 m the camera sees at every zoom. The night keeps
/// the fog PR #22 matched against the Web; dusk is in between.
pub fn street_fog(day: f32, warm: f32, rain: f32) -> (Color, f32, f32) {
    let web = fog_color(day, warm, rain).to_linear();
    let web = Vec3::new(web.red, web.green, web.blue);
    let day = day.clamp(0.0, 1.0);
    let c = web.lerp(untonemap(web), day);
    (
        Color::linear_rgb(c.x, c.y, c.z),
        60.0 + 10.0 * day,
        160.0 + 100.0 * day,
    )
}

/// The light that Bevy's ACES (fitted) tone map turns into `shown`, the
/// linear colour on screen. Inverts the input matrix, the RRT/ODT curve and
/// the output matrix of `ACESFitted` in Bevy's `tonemapping.wesl`.
pub fn untonemap(shown: Vec3) -> Vec3 {
    let rows = |a: [f32; 3], b: [f32; 3], c: [f32; 3]| {
        Mat3::from_cols(Vec3::from(a), Vec3::from(b), Vec3::from(c)).transpose()
    };
    let rgb_to_rrt = rows(
        [0.59719, 0.35458, 0.04823],
        [0.07600, 0.90834, 0.01566],
        [0.02840, 0.13383, 0.83777],
    );
    let odt_to_rgb = rows(
        [1.60475, -0.53108, -0.07367],
        [-0.10208, 1.10813, -0.00605],
        [-0.00327, -0.07276, 1.07602],
    );
    // RRTAndODTFit: y = (v (v + 0.0245786) − 0.000090537) / (v (0.983729 v + 0.432951) + 0.238081)
    let curve = |y: f32| {
        let y = y.clamp(0.0, 1.0);
        let a = 1.0 - 0.983729 * y;
        let b = 0.0245786 - 0.432951 * y;
        let c = -0.000090537 - 0.238081 * y;
        ((-b + (b * b - 4.0 * a * c).max(0.0).sqrt()) / (2.0 * a)).max(0.0)
    };
    let fitted = odt_to_rgb.inverse() * shown.clamp(Vec3::ZERO, Vec3::splat(0.98));
    let v = Vec3::new(curve(fitted.x), curve(fitted.y), curve(fitted.z));
    (rgb_to_rrt.inverse() * v).max(Vec3::ZERO)
}

/// three.js `Color.setHSL`.
pub fn hsl(h: f32, s: f32, l: f32) -> Color {
    Color::hsl(
        h.rem_euclid(1.0) * 360.0,
        s.clamp(0.0, 1.0),
        l.clamp(0.0, 1.0),
    )
}

/// The ambient light's colour, `ambient_rgb` without its brightness.
pub fn ambient_color(p: &LightingProfile) -> Color {
    let c = p.ambient_rgb / p.ambient.max(1e-6);
    Color::linear_rgb(c.x, c.y, c.z)
}

/// The night's sky light: cool blue and well above the Web's. Its darker
/// HSL(0.6, 0.5, 0.35) at 0.25 crushes the street under ACES on a phone
/// screen and hides the lamp pools.
fn night_ambient(power: bool) -> Vec3 {
    let k = if power { NIGHT_SKY } else { BLACKOUT_SKY };
    linear(Color::srgb(0.55, 0.65, 0.84)) * k
}

fn linear(c: Color) -> Vec3 {
    let c = c.to_linear();
    Vec3::new(c.red, c.green, c.blue)
}

/// The Web's hemisphere light for the daylight fraction: sky
/// `HSL(0.6, 0.5, 0.35 + 0.45 day)`, ground 0x4a4030, intensity `0.25 + 0.75 day`.
/// Returns what a wall gets (the uniform ambient) and the extra the sky adds
/// to an upward face (the [`SkyFill`]), both in Bevy's units.
fn web_hemisphere(day: f32) -> (Vec3, Vec3) {
    let sky = linear(hsl(0.6, 0.5, 0.35 + 0.45 * day));
    let ground = linear(WEB_GROUND);
    let k = (0.25 + 0.75 * day) * WEB_LUX;
    let wall = (sky + ground) * 0.5 * k / (std::f32::consts::PI * AMBIENT_DIFFUSE);
    let up = ((sky - ground) * 0.5).max(Vec3::ZERO) * k;
    (wall, up)
}

/// `sun.color.setHSL(0.09 − 0.04 warm, 0.6 + 0.3 warm, 0.55 + 0.3 day − 0.08 warm)`.
pub fn sun_color(p: &LightingProfile) -> Color {
    hsl(
        0.09 - p.warm * 0.04,
        0.6 + p.warm * 0.3,
        0.55 + p.daylight * 0.3 - p.warm * 0.08,
    )
}

/// Camera exposure for the night fraction: three.js' ACES input scale by day
/// (Blender's EV100 9.7 minus log2(1 / 0.6)), opening 1.3 EV towards full night.
pub fn night_ev100(night: f32) -> f32 {
    8.96 - 1.3 * night.clamp(0.0, 1.0)
}

/// Game minutes between steps of the sun: about 15 real seconds at the
/// default day length, a turn of about 1° that [`SunGlide`] eases into.
pub const SUN_STEP_MINUTES: f32 = 6.0;

/// The sun's rotation at `hour`, stepped every [`SUN_STEP_MINUTES`]. A sun that
/// turns a little every frame defeats the cascade texel snapping and every
/// shadow edge crawls, which reads as flicker on a phone.
pub fn sun_rotation(hour: f32, day: f32) -> Quat {
    let steps = 60.0 / SUN_STEP_MINUTES;
    let stepped = (hour * steps).floor() / steps;
    let toward_ground = -sun_offset(stepped, day).normalize();
    Transform::IDENTITY
        .looking_to(toward_ground, Vec3::Y)
        .rotation
}

/// Real seconds the sun takes to turn to its next step. The step used to land in
/// one frame and every shadow jumped (the tip of a 15 m building's by up to a
/// metre); now it glides there and then holds still, so the cascades are only
/// unsnapped for this long out of each step.
pub const SUN_GLIDE_SECS: f32 = 1.5;

/// A turn larger than this is not the clock ticking (one step is at most about
/// 1.05°) but a jump in time or the switch to the night direction: take it at once.
const SUN_GLIDE_MAX_TURN: f32 = 3.0_f32.to_radians();

/// The sun's actual rotation, easing from its previous step to the current one.
#[derive(Debug, Clone, Copy, Default)]
pub struct SunGlide {
    from: Quat,
    to: Quat,
    progress: f32,
    started: bool,
}

impl SunGlide {
    /// Rotation after `dt` real seconds when the stepped sun points at `target`.
    /// Between glides it returns `target` exactly, so the cascades stay snapped.
    pub fn advance(&mut self, target: Quat, dt: f32) -> Quat {
        if !self.started || self.to.angle_between(target) > SUN_GLIDE_MAX_TURN {
            *self = Self {
                from: target,
                to: target,
                progress: 1.0,
                started: true,
            };
            return target;
        }
        if self.to != target {
            self.from = self.current();
            self.to = target;
            self.progress = 0.0;
        }
        if self.progress < 1.0 {
            self.progress = (self.progress + dt.max(0.0) / SUN_GLIDE_SECS).min(1.0);
        }
        self.current()
    }

    fn current(&self) -> Quat {
        if self.progress >= 1.0 {
            return self.to;
        }
        let t = self.progress;
        self.from.slerp(self.to, t * t * (3.0 - 2.0 * t))
    }
}

/// Where the sun shines from at `hour` (`sun.position` relative to the player).
pub fn sun_offset(hour: f32, day: f32) -> Vec3 {
    if day <= 0.0 {
        return Vec3::new(-30.0, 70.0, 20.0);
    }
    let ang = ((hour - 5.6) / 14.0).clamp(0.0, 1.0) * std::f32::consts::PI;
    Vec3::new(ang.cos() * 60.0, 20.0 + ang.max(0.3).sin() * 60.0, 30.0)
}

/// Taipei daylight; the simulation still owns its own night rules. By day the
/// sun and sky are the Web's (`sun.intensity = 0.15 + 2.2 day`, the hemisphere
/// above) in [`WEB_LUX`]; towards night they hand over to the native night sky
/// and moonlight, which stay brighter than the Web's.
pub fn lighting_profile(minute: f32, power: bool, rain: f32, wet: f32) -> LightingProfile {
    let minute = minute.rem_euclid(1440.0);
    let (daylight, warm) = taipei_light(minute / 60.0);
    let night = 1.0 - daylight;
    let rain = rain.clamp(0.0, 1.0);
    let damp = 1.0 - rain * 0.24;
    let (wall, up) = web_hemisphere(daylight);
    let ambient_rgb = night_ambient(power).lerp(wall, daylight) * damp;
    LightingProfile {
        daylight,
        night,
        lamp_strength: if power { night } else { 0.0 },
        ambient: ambient_rgb.max_element(),
        ambient_rgb,
        sky_rgb: up * daylight * damp,
        sun: ((0.15 + 2.2 * daylight) * WEB_LUX + (MOONLIGHT - 0.15 * WEB_LUX) * night)
            * (1.0 - rain * 0.55),
        wetness: wet.clamp(0.0, 1.0),
        warm,
    }
}

#[derive(Resource)]
pub(crate) struct CityLightSites {
    pub sites: Vec<LightSite>,
    index: LightSiteIndex,
}

#[derive(Component, Clone, Copy, Debug)]
pub(crate) struct CitySpill {
    pub slot: usize,
    pub site: Option<u64>,
    /// Handoff gain only. Actual intensity also includes the night/power profile.
    pub gain: f32,
    target: Option<u64>,
}

impl CitySpill {
    fn new(slot: usize) -> Self {
        Self {
            slot,
            site: None,
            gain: 0.0,
            target: None,
        }
    }

    fn advance(&mut self, delta: f32) {
        let step = delta.max(0.0) / LIGHT_FADE_SECONDS;
        if self.site != self.target {
            self.gain = (self.gain - step).max(0.0);
            if self.gain == 0.0 {
                // Reposition only while dark, including one zero-intensity
                // submitted frame before the new source begins to fade in.
                self.site = self.target;
            }
        } else if self.site.is_some() {
            self.gain = (self.gain + step).min(1.0);
        } else {
            self.gain = 0.0;
        }
    }

    fn extinguish(&mut self, keep_identity: bool) {
        self.gain = 0.0;
        if !keep_identity {
            self.site = None;
        }
        self.target = self.site;
    }

    fn retire_distant(&mut self, sites: &CityLightSites, player: Vec2) -> bool {
        let nearby = |id| {
            sites.index.index_of(id).is_some_and(|index| {
                sites.sites[index].position.xz().distance(player) <= LIGHT_EXIT_RADIUS
            })
        };
        if self.site.is_some_and(|id| !nearby(id)) {
            self.extinguish(false);
            return true;
        }
        if self.target != self.site && self.target.is_some_and(|id| !nearby(id)) {
            self.target = self.site;
            return true;
        }
        false
    }
}

#[derive(Component)]
struct RainField;

#[derive(Resource)]
struct RainArt {
    mesh: Handle<Mesh>,
    material: Handle<StandardMaterial>,
}

#[derive(Resource, Default)]
struct AtmosphereTimers {
    lights: f32,
    rain: f32,
    elapsed: f32,
}

pub struct AtmospherePlugin;

impl Plugin for AtmospherePlugin {
    fn build(&self, app: &mut App) {
        let stage = crate::boot::stage(app, crate::boot::BootStage::Streets);
        app.init_resource::<AtmosphereState>()
            .init_resource::<AtmosphereTimers>()
            .init_resource::<super::street::furnishings::SignalPhase>()
            .add_systems(stage, setup)
            .add_systems(
                Update,
                (
                    update_materials,
                    flicker_candles,
                    update_sky,
                    follow_night_adapt,
                    apply_shadow_policy,
                    update_lights,
                    update_rain,
                    super::street::furnishings::update_signals,
                )
                    .chain()
                    .after(WorldSet),
            );
    }
}

fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let sites = plan_city_lights(world());
    let index = LightSiteIndex::new(&sites);
    commands.insert_resource(CityLightSites { sites, index });
    commands.spawn((
        SkyFill,
        DirectionalLight {
            illuminance: 0.0,
            shadow_maps_enabled: false,
            ..default()
        },
        Transform::from_xyz(0.0, 1.0, 0.0).looking_at(Vec3::ZERO, Vec3::Z),
    ));
    commands.spawn((
        NightAdapt,
        PointLight {
            color: Color::srgb_u8(0xb8, 0xc8, 0xdf),
            intensity: 0.0,
            range: 6.0,
            radius: 0.2,
            shadow_maps_enabled: false,
            contact_shadows_enabled: false,
            ..default()
        },
        Transform::default(),
    ));
    for slot in 0..CITY_LIGHT_COUNT {
        commands.spawn((
            CitySpill::new(slot),
            SpotLight {
                intensity: 0.0,
                range: 10.0,
                radius: 0.12,
                shadow_maps_enabled: false,
                contact_shadows_enabled: false,
                ..default()
            },
            Transform::default(),
        ));
    }
    let mesh = meshes.add(rain_mesh(Vec::new()));
    let material = materials.add(StandardMaterial {
        base_color: Color::srgba(0.72, 0.79, 0.82, 0.38),
        unlit: true,
        alpha_mode: AlphaMode::Blend,
        double_sided: true,
        cull_mode: None,
        ..default()
    });
    commands.spawn((
        RainField,
        Mesh3d(mesh.clone()),
        MeshMaterial3d(material.clone()),
        NoFrustumCulling,
        Transform::default(),
        Visibility::Hidden,
    ));
    commands.insert_resource(RainArt { mesh, material });
}

fn session(flow: &GameFlow) -> bool {
    matches!(flow, GameFlow::Prologue | GameFlow::Playing)
}

#[allow(clippy::too_many_arguments)]
fn update_materials(
    flow: Res<State<GameFlow>>,
    campaign: Res<Campaign>,
    env: Res<ShelterEnvironment>,
    progress: Res<ScavengeState>,
    city: Res<MapMaterials>,
    cutaway_city: Option<Res<super::occlusion::CutawayMaterials>>,
    rain: Res<RainArt>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut cutaway_materials: Option<ResMut<Assets<super::occlusion::CutawayMaterial>>>,
    mut ambient: ResMut<GlobalAmbientLight>,
    mut sun: Query<&mut DirectionalLight, (With<Sun>, Without<SkyFill>)>,
    mut sky: Query<&mut DirectionalLight, (With<SkyFill>, Without<Sun>)>,
    mut evidence: ResMut<AtmosphereState>,
    mut previous: Local<Option<(LightingProfile, bool, bool)>>,
) {
    let live = session(flow.get());
    let p = if live {
        lighting_profile(
            campaign.game_min,
            env.power,
            progress.weather.amount,
            progress.weather.wet,
        )
    } else {
        lighting_profile(480.0, true, 0.0, 0.0)
    };
    let power = !live || env.power;
    let key = (p, power, cutaway_city.is_some());
    if *previous == Some(key) {
        return;
    }
    *previous = Some(key);
    evidence.night = p.night;
    evidence.power = power;
    evidence.wetness = p.wetness;
    ambient.brightness = p.ambient;
    ambient.color = ambient_color(&p);
    for mut light in &mut sun {
        light.illuminance = p.sun;
        light.color = sun_color(&p);
    }
    let lux = p.sky_rgb.max_element();
    for mut light in &mut sky {
        light.illuminance = lux;
        if lux > 0.0 {
            let c = p.sky_rgb / lux;
            light.color = Color::linear_rgb(c.x, c.y, c.z);
        }
    }
    let g = glow(&p, power);
    if let (Some(cut), Some(cut_mats)) = (cutaway_city.as_deref(), cutaway_materials.as_deref_mut())
    {
        for handle in &cut.walls {
            if let Some(mut m) = cut_mats.get_mut(handle) {
                m.extension.data.lit_windows.x = g.wall_windows;
            }
        }
    }
    let pane = Color::linear_rgb(g.window, g.window, g.window);
    let grey = |k: f32| [k, k, k];
    for (handle, cut_handle, base, emissive) in [
        (
            &city.lamp,
            cutaway_city.as_deref().map(|c| &c.lamp),
            Color::srgb_u8(0xdd, 0xdd, 0xdd),
            g.lamp,
        ),
        (
            &city.window_glow,
            cutaway_city.as_deref().map(|c| &c.window_glow),
            pane,
            [0.0; 3],
        ),
        (
            &city.arcade_glow,
            cutaway_city.as_deref().map(|c| &c.arcade_glow),
            Color::WHITE,
            g.arcade,
        ),
        (
            &city.signs,
            cutaway_city.as_deref().map(|c| &c.signs),
            Color::WHITE,
            grey(g.sign),
        ),
        (
            &city.vsigns,
            cutaway_city.as_deref().map(|c| &c.vsigns),
            Color::WHITE,
            grey(g.vsign),
        ),
    ] {
        let emissive = LinearRgba::rgb(emissive[0], emissive[1], emissive[2]);
        if let Some(mut m) = materials.get_mut(handle) {
            m.base_color = base;
            m.emissive = emissive;
        }
        if let (Some(cut_handle), Some(cut_mats)) = (cut_handle, cutaway_materials.as_deref_mut())
            && let Some(mut m) = cut_mats.get_mut(cut_handle)
        {
            m.base.base_color = base;
            m.base.emissive = emissive;
        }
    }
    for (handle, dry, change, darken) in [
        (&city.road, 0.95, 0.42, 0.16),
        (&city.walk, 0.9, 0.27, 0.12),
        (&city.curb, 0.85, 0.24, 0.1),
        (&city.ground, 1.0, 0.22, 0.11),
        (&city.marking, 0.8, 0.27, 0.0),
    ] {
        if let Some(mut m) = materials.get_mut(handle) {
            m.perceptual_roughness = dry - change * p.wetness;
            let k = 1.0 - darken * p.wetness;
            m.base_color = Color::srgb(k, k, k);
        }
    }
    if let Some(mut m) = materials.get_mut(&rain.material) {
        let k = 0.35 + 0.65 * p.daylight;
        m.base_color = Color::srgba(0.72 * k, 0.79 * k, 0.82 * k, 0.38);
    }
}

/// The candle panes flicker after the blackout; with power they match the
/// other occupied windows. One shared material, so one small upload a frame.
#[allow(clippy::too_many_arguments)]
fn flicker_candles(
    time: Res<Time>,
    flow: Res<State<GameFlow>>,
    campaign: Res<Campaign>,
    env: Res<ShelterEnvironment>,
    city: Res<MapMaterials>,
    cutaway_city: Option<Res<super::occlusion::CutawayMaterials>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut cutaway_materials: Option<ResMut<Assets<super::occlusion::CutawayMaterial>>>,
    mut previous: Local<f32>,
) {
    let live = session(flow.get());
    let power = !live || env.power;
    let minute = if live { campaign.game_min } else { 480.0 };
    let p = lighting_profile(minute, power, 0.0, 0.0);
    let level = candle_level(p.night, power, time.elapsed_secs());
    if (level - *previous).abs() < 0.004 {
        return;
    }
    *previous = level;
    let base = Color::linear_rgb(level, level, level);
    if let Some(mut m) = materials.get_mut(&city.candle_glow) {
        m.base_color = base;
    }
    if let (Some(cut), Some(cut_mats)) = (cutaway_city.as_deref(), cutaway_materials.as_deref_mut())
        && let Some(mut m) = cut_mats.get_mut(&cut.candle_glow)
    {
        m.base.base_color = base;
    }
}

fn follow_night_adapt(
    flow: Res<State<GameFlow>>,
    campaign: Res<Campaign>,
    player: Query<&Transform, (With<Player>, Without<NightAdapt>)>,
    mut adapt: Query<(&mut PointLight, &mut Transform), With<NightAdapt>>,
) {
    let live = session(flow.get());
    let at = player
        .single()
        .ok()
        .map(|t| t.translation)
        .filter(|p| p.is_finite());
    let night = if live && at.is_some() {
        lighting_profile(campaign.game_min, true, 0.0, 0.0).night
    } else {
        0.0
    };
    for (mut light, mut transform) in &mut adapt {
        let intensity = NIGHT_ADAPT_LUMENS * night;
        if light.intensity != intensity {
            light.intensity = intensity;
        }
        if let Some(at) = at {
            transform.translation = at + Vec3::Y * 2.6;
        }
    }
}

/// Sun shadows on a phone follow the resolution ladder: kept while the scene
/// renders at 85% or more, dropped with it on the constrained tier (low RAM,
/// Battery, battery saver, heat or sustained slow frames). Desktop always casts.
pub fn sun_shadows(effective: &crate::performance::EffectivePerformance, android: bool) -> bool {
    !android || effective.render_scale >= 85
}

/// Once sustained slow frames have taken a phone to the constrained tier, its
/// shadows stay off until the player changes the performance settings. Without
/// this a borderline phone pops its shadows in and out every time the policy
/// recovers a step and slows down again, which reads as flicker.
#[derive(Default)]
pub(crate) struct ShadowLatch {
    off: bool,
    preferences: Option<crate::performance::PerformancePreferences>,
}

pub(crate) fn shadow_state(
    latch: &mut ShadowLatch,
    effective: &crate::performance::EffectivePerformance,
    preferences: &crate::performance::PerformancePreferences,
    android: bool,
) -> bool {
    if latch.preferences != Some(*preferences) {
        latch.preferences = Some(*preferences);
        latch.off = false;
    }
    let tier = sun_shadows(effective, android);
    if !tier && effective.reason == "sustained slow frames" {
        latch.off = true;
    }
    tier && !latch.off
}

fn apply_shadow_policy(
    effective: Option<Res<crate::performance::EffectivePerformance>>,
    preferences: Option<Res<crate::performance::PerformancePreferences>>,
    mut latch: Local<ShadowLatch>,
    mut sun: Query<&mut DirectionalLight, With<Sun>>,
) {
    let Some(effective) = effective else {
        return;
    };
    let preferences = preferences.map_or_else(Default::default, |p| *p);
    let on = shadow_state(
        &mut latch,
        &effective,
        &preferences,
        cfg!(target_os = "android"),
    );
    for mut light in &mut sun {
        if light.shadow_maps_enabled != on {
            light.shadow_maps_enabled = on;
        }
    }
}

/// A planned light source that is still there (the temple replaced some buildings).
fn source_stands(w: &super::WorldData, source: LightSource) -> bool {
    match source {
        LightSource::Sign { building_id } | LightSource::Arcade { building_id, .. } => {
            !w.is_replaced(building_id)
        }
        LightSource::Street { prop_index } => w
            .props
            .get(prop_index)
            .is_none_or(|p| !super::landmarks::hides(p.p)),
    }
}

/// Fog and clear colour follow the time of day and rain; the sun moves across
/// the sky with the hour and its shadows follow the player (`dayLight` in main.ts).
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn update_sky(
    time: Res<Time>,
    mut glide: Local<SunGlide>,
    flow: Res<State<GameFlow>>,
    campaign: Res<Campaign>,
    env: Res<ShelterEnvironment>,
    progress: Res<ScavengeState>,
    mut clear: ResMut<ClearColor>,
    mut fog: Query<&mut DistanceFog>,
    player: Query<&Transform, (With<Player>, Without<DirectionalLight>)>,
    mut sun: Query<&mut Transform, (With<Sun>, Without<Player>)>,
    mut exposure: Query<&mut bevy::camera::Exposure, With<crate::camera::GameCamera>>,
) {
    let live = session(flow.get());
    let minute = if live { campaign.game_min } else { 480.0 };
    let rain = if live { progress.weather.amount } else { 0.0 };
    let p = lighting_profile(minute, !live || env.power, rain, 0.0);
    let hour = minute.rem_euclid(1440.0) / 60.0;
    let (color, start, end) = street_fog(p.daylight, p.warm, rain);
    if clear.0 != color {
        clear.0 = color;
    }
    for mut f in &mut fog {
        f.color = color;
        f.falloff = FogFalloff::Linear { start, end };
    }
    // Only the rotation matters to a directional light. Bevy keeps its shadow
    // cascades texel-stable only while that rotation is constant, so it comes
    // from the stepped sun direction alone, never from positions near the player,
    // and only moves during the short glide to each new step.
    let rotation = glide.advance(sun_rotation(hour, p.daylight), time.delta_secs());
    let target = player.single().map_or(Vec3::ZERO, |t| t.translation);
    for mut t in &mut sun {
        if t.rotation != rotation {
            t.rotation = rotation;
        }
        t.translation = target + sun_offset(hour, p.daylight);
    }
    // the eye adapts to the dark: up to 1.3 EV more at night, so the lamp pools
    // and lit windows read on a phone instead of sinking into the ACES toe
    let ev100 = night_ev100(p.night);
    for mut e in &mut exposure {
        if e.ev100 != ev100 {
            e.ev100 = ev100;
        }
    }
}

/// A stable up vector also handles the straight-down arcade cones. Using Y as
/// both direction and up would make that rotation undefined.
fn source_transform(site: &LightSite) -> Transform {
    let up = if site.direction.dot(Vec3::Y).abs() > 0.95 {
        Vec3::Z
    } else {
        Vec3::Y
    };
    Transform::from_translation(site.position).looking_to(site.direction, up)
}

#[allow(clippy::too_many_arguments)]
fn update_lights(
    time: Res<Time>,
    flow: Res<State<GameFlow>>,
    campaign: Res<Campaign>,
    env: Res<ShelterEnvironment>,
    sites: Res<CityLightSites>,
    player: Query<&Transform, (With<Player>, Without<CitySpill>)>,
    mut lights: Query<(&mut CitySpill, &mut SpotLight, &mut Transform), Without<Player>>,
    mut timers: ResMut<AtmosphereTimers>,
    mut evidence: ResMut<AtmosphereState>,
) {
    let live = session(flow.get());
    let strength = if live {
        lighting_profile(campaign.game_min, env.power, 0.0, 0.0).lamp_strength
    } else {
        0.0
    };
    let player = player
        .single()
        .ok()
        .map(|transform| transform.translation.xz())
        .filter(|position| position.is_finite());
    // Supply loss is immediate, independently of both the spatial timer and
    // handoff fade. Existing source identities can restore after a blackout.
    if strength <= 0.001 || player.is_none() {
        for (mut slot, mut light, _) in &mut lights {
            slot.extinguish(live && player.is_some());
            light.intensity = 0.0;
        }
        evidence.active_lights = 0;
        timers.lights = 0.0;
        return;
    }
    let player = player.expect("active lighting has a player");
    // Fixed-pool ID lookups also enforce locality between index refreshes. A
    // teleport must not leave the previous neighborhood lit for another tick.
    for (mut slot, mut light, _) in &mut lights {
        if slot.retire_distant(&sites, player) {
            light.intensity = 0.0;
            timers.lights = 0.0;
        }
    }
    timers.lights -= time.delta_secs();
    if timers.lights <= 0.0 {
        timers.lights = LIGHT_REFRESH_SECONDS;
        let mut current = [None; CITY_LIGHT_COUNT];
        for (slot, _, _) in &lights {
            current[slot.slot] = slot.site;
        }
        // v24.15 the signs and arcades of the buildings under the temple are gone
        let w = world();
        let desired = sites
            .index
            .select(&sites.sites, player, &current)
            .map(|id| {
                id.filter(|id| {
                    sites
                        .index
                        .index_of(*id)
                        .is_none_or(|i| source_stands(w, sites.sites[i].source))
                })
            });
        for (mut slot, _, _) in &mut lights {
            slot.target = desired[slot.slot];
        }
    }
    evidence.active_lights = 0;
    for (mut slot, mut light, mut transform) in &mut lights {
        slot.advance(time.delta_secs());
        let source = slot.site.and_then(|id| sites.index.index_of(id));
        if let Some(index) = source {
            let site = &sites.sites[index];
            // The assignment only changes at gain zero. In normal operation
            // these values are stable; only six bounded intensities ramp.
            *transform = source_transform(site);
            light.color = site.color;
            light.range = site.range;
            light.inner_angle = site.inner_angle;
            light.outer_angle = site.outer_angle;
            light.intensity = strength * site.intensity * slot.gain;
            if light.intensity > 0.0 {
                evidence.active_lights += 1;
            }
        } else {
            light.intensity = 0.0;
        }
    }
}

fn hash(index: usize, salt: u32) -> f32 {
    let mut n = (index as u32).wrapping_mul(747_796_405).wrapping_add(salt);
    n = ((n >> ((n >> 28) + 4)) ^ n).wrapping_mul(277_803_737);
    ((n >> 22) ^ n) as f32 / u32::MAX as f32
}

/// Stable local rain, no particles under roof/arcade footprints. Vertices carry real
/// world coordinates so the single draw does not need one entity per drop.
fn rain_positions(center: Vec2, elapsed: f32, amount: f32) -> Vec<[f32; 3]> {
    let count = (MAX_RAIN_STREAKS as f32 * amount.clamp(0.0, 1.0)).round() as usize;
    let mut vertices = Vec::with_capacity(count * 4);
    let w = world();
    let right = Vec3::new(0.707, 0.0, -0.707) * 0.018;
    for i in 0..count {
        let x = (hash(i, 517) * 2.0 - 1.0) * RAIN_RADIUS;
        let z = (hash(i, 931) * 2.0 - 1.0) * RAIN_RADIUS;
        let y =
            (hash(i, 227) * 13.0 - elapsed * (9.0 + hash(i, 761) * 3.0)).rem_euclid(13.0) + 0.35;
        let p = Vec3::new(center.x + x + y * 0.08, y, center.y + z - y * 0.04);
        if w.live_bld_at(p.xz()).is_some()
            || super::temple::under_roof(p.xz())
            || super::landmarks::under_roof(p.xz())
            || super::huaxi::on_walkway(p.xz())
        {
            continue;
        }
        let tail = p + Vec3::new(0.055, 0.68 + hash(i, 349) * 0.34, -0.025);
        vertices.extend([
            (p - right).to_array(),
            (p + right).to_array(),
            (tail - right).to_array(),
            (tail + right).to_array(),
        ]);
    }
    vertices
}

fn rain_mesh(positions: Vec<[f32; 3]>) -> Mesh {
    let count = positions.len();
    let mut indices = Vec::with_capacity(count / 4 * 6);
    for b in (0..count as u32).step_by(4) {
        indices.extend([b, b + 1, b + 2, b + 1, b + 3, b + 2]);
    }
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.707, 0.0, 0.707]; count])
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, vec![[0.0, 0.0]; count])
    .with_inserted_indices(Indices::U32(indices))
}

#[allow(clippy::too_many_arguments)]
fn update_rain(
    time: Res<Time>,
    flow: Res<State<GameFlow>>,
    pause: Res<PauseOpen>,
    progress: Res<ScavengeState>,
    art: Res<RainArt>,
    player: Query<&Transform, With<Player>>,
    mut rain: Query<&mut Visibility, With<RainField>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut timers: ResMut<AtmosphereTimers>,
    mut evidence: ResMut<AtmosphereState>,
) {
    let amount = if session(flow.get()) {
        progress.weather.amount
    } else {
        0.0
    };
    if amount <= 0.01 {
        for mut visibility in &mut rain {
            *visibility = Visibility::Hidden;
        }
        evidence.rain_streaks = 0;
        timers.rain = 0.0;
        return;
    }
    if !pause.0 {
        timers.elapsed += time.delta_secs();
    }
    timers.rain -= time.delta_secs();
    if timers.rain > 0.0 {
        return;
    }
    timers.rain = 1.0 / 30.0;
    let Ok(player) = player.single() else { return };
    let positions = rain_positions(player.translation.xz(), timers.elapsed, amount);
    evidence.rain_streaks = positions.len() / 4;
    if let Some(mut mesh) = meshes.get_mut(&art.mesh) {
        *mesh = rain_mesh(positions);
    }
    for mut visibility in &mut rain {
        *visibility = Visibility::Visible;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn city_glow_follows_the_web_and_the_power() {
        let at = |hour: f32, power: bool| {
            let p = lighting_profile(hour * 60.0, power, 0.0, 0.0);
            (glow(&p, power), p)
        };
        let (night, _) = at(22.0, true);
        let (blackout, b) = at(22.0, false);
        let (day, _) = at(12.0, true);
        // the blackout leaves no emitter on (CI checks the same in the report)
        for g in [blackout, day] {
            assert_eq!(g.lamp, [0.0; 3]);
            assert_eq!(g.arcade, [0.0; 3]);
            assert_eq!((g.sign, g.vsign, g.wall_windows), (0.0, 0.0, 0.0));
        }
        // the Web's lamp head: 0xffc070 at 2.5, through its ACES input scale
        assert!((night.lamp[0] - 2.5 * ACES_INPUT).abs() < 1e-4);
        assert!(night.lamp[0] > night.lamp[1] && night.lamp[1] > night.lamp[2]);
        // occupied panes: full at night, dim without power, between by day
        assert!((night.window - ACES_INPUT).abs() < 1e-4);
        assert!((blackout.window - 0.04 * ACES_INPUT).abs() < 1e-4);
        assert!((day.window - 0.42 * ACES_INPUT).abs() < 1e-4);
        // candles match the other panes with power and keep burning without
        assert_eq!(candle_level(1.0, true, 3.0), night.window);
        for t in 0..200 {
            let c = candle_level(b.night, false, t as f32 * 0.05);
            assert!(c > 0.45 * ACES_INPUT && c < 0.8 * ACES_INPUT, "{c}");
            assert!(c > 10.0 * blackout.window);
        }
    }

    #[test]
    fn day_night_power_and_wetness_follow_game_state() {
        let day = lighting_profile(12.0 * 60.0, true, 0.0, 0.0);
        let dusk = lighting_profile(18.5 * 60.0, true, 0.0, 0.0);
        let night = lighting_profile(22.0 * 60.0, true, 0.0, 0.0);
        let blackout = lighting_profile(22.0 * 60.0, false, 0.0, 0.0);
        let wet = lighting_profile(12.0 * 60.0, true, 0.8, 1.0);
        assert_eq!(day.lamp_strength, 0.0);
        assert_eq!(night.lamp_strength, 1.0);
        assert_eq!(blackout.lamp_strength, 0.0);
        assert!(day.ambient > dusk.ambient && dusk.ambient > night.ambient);
        assert!(night.ambient > blackout.ambient);
        assert!(wet.sun < day.sun && wet.ambient < day.ambient);
        assert_eq!(wet.wetness, 1.0);
        assert_eq!(
            lighting_profile(3.0 * 1440.0 + 720.0, true, 0.0, 0.0).sun,
            day.sun
        );
        for minute in 1..1440 {
            let a = lighting_profile(minute as f32 - 0.01, true, 0.0, 0.0);
            let b = lighting_profile(minute as f32 + 0.01, true, 0.0, 0.0);
            assert!(
                (a.ambient - b.ambient).abs() < 0.2,
                "abrupt lighting at {minute}"
            );
        }
    }

    #[test]
    fn daylight_is_the_webs_sun_and_sky_and_the_night_stays_native() {
        use std::f32::consts::PI;
        let close =
            |a: Vec3, b: Vec3| (a - b).abs().max_element() < 1e-3 * b.max_element().max(1.0);
        let noon = lighting_profile(720.0, true, 0.0, 0.0);
        // the Web's sun.intensity 2.35 at noon
        assert!((noon.sun - 2.35 * WEB_LUX).abs() < 1.0);
        // a roof or the street gets the whole sky, a wall half sky, half ground
        let sky = linear(hsl(0.6, 0.5, 0.8));
        let ground = linear(WEB_GROUND);
        let upward = noon.ambient_rgb * AMBIENT_DIFFUSE + noon.sky_rgb / PI;
        assert!(close(upward, sky * WEB_LUX / PI));
        assert!(close(
            noon.ambient_rgb * AMBIENT_DIFFUSE,
            (sky + ground) * 0.5 * WEB_LUX / PI
        ));
        assert!(close(
            linear(ambient_color(&noon)) * noon.ambient,
            noon.ambient_rgb
        ));
        // the night is the one PR #22 matched against the Web: unchanged
        for (power, k) in [(true, NIGHT_SKY), (false, BLACKOUT_SKY)] {
            let night = lighting_profile(22.0 * 60.0, power, 0.0, 0.0);
            assert!(close(
                night.ambient_rgb,
                linear(Color::srgb(0.55, 0.65, 0.84)) * k
            ));
            assert_eq!(night.sky_rgb, Vec3::ZERO);
            assert!((night.sun - MOONLIGHT).abs() < 1e-3);
        }
        // the old port's sun was five times the Web's
        assert!(noon.sun < 2_500.0);
    }

    #[test]
    fn day_fog_tone_maps_to_the_webs_on_screen_fog_and_the_night_fog_stays() {
        // Bevy's ACESFitted, forwards
        let aces = |c: Vec3| {
            let m = |r: [[f32; 3]; 3], v: Vec3| {
                Vec3::new(
                    Vec3::from(r[0]).dot(v),
                    Vec3::from(r[1]).dot(v),
                    Vec3::from(r[2]).dot(v),
                )
            };
            let v = m(
                [
                    [0.59719, 0.35458, 0.04823],
                    [0.07600, 0.90834, 0.01566],
                    [0.02840, 0.13383, 0.83777],
                ],
                c,
            );
            let fit =
                (v * (v + 0.0245786) - 0.000090537) / (v * (0.983729 * v + 0.432951) + 0.238081);
            m(
                [
                    [1.60475, -0.53108, -0.07367],
                    [-0.10208, 1.10813, -0.00605],
                    [-0.00327, -0.07276, 1.07602],
                ],
                fit,
            )
            .clamp(Vec3::ZERO, Vec3::ONE)
        };
        for (day, warm, rain) in [
            (1.0, 0.0, 0.0),
            (1.0, 0.9, 0.0),
            (0.49, 0.95, 0.0),
            (1.0, 0.0, 1.0),
        ] {
            let web = linear(fog_color(day, warm, rain));
            let back = aces(untonemap(web));
            assert!(
                (back - web).abs().max_element() < 2e-3,
                "{day} {warm}: {back} vs {web}"
            );
        }
        let (noon, start, end) = street_fog(1.0, 0.0, 0.0);
        assert!(
            (aces(linear(noon)) - linear(fog_color(1.0, 0.0, 0.0)))
                .abs()
                .max_element()
                < 2e-3
        );
        assert_eq!((start, end), (70.0, 260.0));
        let (night, start, end) = street_fog(0.0, 0.0, 0.0);
        assert!(
            (linear(night) - linear(fog_color(0.0, 0.0, 0.0)))
                .abs()
                .max_element()
                < 1e-6
        );
        assert_eq!((start, end), (60.0, 160.0));
    }

    #[test]
    fn the_sun_turns_in_steps_and_never_with_the_player() {
        // within a step the rotation is bit-identical, so cascades stay snapped
        let a = sun_rotation(9.0, 1.0);
        assert_eq!(a, sun_rotation(9.0 + 0.09, 1.0));
        assert_ne!(a, sun_rotation(9.0 + 0.1, 1.0));
        // it shines down, from the side of the sun
        let forward = a * Vec3::NEG_Z;
        assert!(forward.y < -0.3);
        assert!(forward.dot(-sun_offset(9.0, 1.0).normalize()) > 0.9999);
        // night keeps one fixed moon direction
        assert_eq!(sun_rotation(1.0, 0.0), sun_rotation(3.5, 0.0));
    }

    #[test]
    fn each_sun_step_glides_then_holds_exactly() {
        let mut glide = SunGlide::default();
        let a = sun_rotation(9.0, 1.0);
        let b = sun_rotation(9.1, 1.0);
        // the first frame starts where the sun is, with no glide
        assert_eq!(glide.advance(a, 0.016), a);
        assert_eq!(glide.advance(a, 0.016), a);
        // a new step starts at the old rotation and eases toward the new one
        let first = glide.advance(b, 0.0);
        assert!(first.angle_between(a) < 1e-5);
        let mid = glide.advance(b, SUN_GLIDE_SECS * 0.5);
        let half = a.angle_between(b) * 0.5;
        assert!((a.angle_between(mid) - half).abs() < 1e-4);
        // and then lands on the step bit-identically and stays there
        assert_eq!(glide.advance(b, SUN_GLIDE_SECS), b);
        assert_eq!(glide.advance(b, 0.016), b);
        // no frame moves the sun further than a whole step
        let mut glide = SunGlide::default();
        glide.advance(a, 0.0);
        let mut last = a;
        for _ in 0..200 {
            let now = glide.advance(b, 1.0 / 60.0);
            assert!(last.angle_between(now) <= a.angle_between(b) * 0.1);
            last = now;
        }
        assert_eq!(last, b);
    }

    #[test]
    fn jumps_in_time_and_nightfall_turn_the_sun_at_once() {
        let mut glide = SunGlide::default();
        glide.advance(sun_rotation(9.0, 1.0), 0.016);
        // a load or a skip across the day lands on the new direction this frame
        let evening = sun_rotation(17.0, 1.0);
        assert_eq!(glide.advance(evening, 0.016), evening);
        let night = sun_rotation(23.0, 0.0);
        assert_eq!(glide.advance(night, 0.016), night);
        // every real step of the day is small enough to glide
        for tenth in 56..196 {
            let (h0, h1) = (tenth as f32 / 10.0, (tenth + 1) as f32 / 10.0);
            assert!(
                sun_rotation(h0, 1.0).angle_between(sun_rotation(h1, 1.0)) < SUN_GLIDE_MAX_TURN
            );
        }
    }

    #[test]
    fn the_sun_keeps_up_with_a_clock_twenty_times_as_fast() {
        // asleep or at the top speed (`advance_story`) a step comes every 0.75 s,
        // so each glide is cut short by the next one
        let minutes_per_frame = crate::story::GAME_MINUTES_PER_REAL_SECOND * 20.0 / 60.0;
        let mut glide = SunGlide::default();
        let mut worst = 0.0_f32;
        let mut hour = 5.6;
        while hour < 19.6 {
            let target = sun_rotation(hour, 1.0);
            let shown = glide.advance(target, 1.0 / 60.0);
            let behind = (shown * Vec3::NEG_Z).angle_between(target * Vec3::NEG_Z);
            worst = worst.max(behind.to_degrees());
            hour += minutes_per_frame / 60.0;
        }
        // two steps at most, twelve minutes on the clock
        assert!(worst < 2.2, "the sun fell {worst} degrees behind the clock");
    }

    #[test]
    fn phones_drop_sun_shadows_with_the_constrained_resolution_tier() {
        use crate::performance::EffectivePerformance;
        let at = |render_scale| EffectivePerformance {
            render_scale,
            ..Default::default()
        };
        assert!(sun_shadows(&at(100), true));
        assert!(sun_shadows(&at(85), true));
        assert!(!sun_shadows(&at(70), true));
        assert!(!sun_shadows(&at(60), true));
        assert!(sun_shadows(&at(60), false), "desktop always casts");

        // a recovered step does not bring the shadows back while slow frames
        // were the reason; changing the settings does
        let prefs = crate::performance::PerformancePreferences::default();
        let mut latch = ShadowLatch::default();
        assert!(shadow_state(&mut latch, &at(100), &prefs, true));
        let slow = EffectivePerformance {
            render_scale: 70,
            reason: "sustained slow frames".into(),
            ..Default::default()
        };
        assert!(!shadow_state(&mut latch, &slow, &prefs, true));
        assert!(!shadow_state(&mut latch, &at(85), &prefs, true));
        let quality = crate::performance::PerformancePreferences {
            render_scale: 100,
            ..prefs
        };
        assert!(shadow_state(&mut latch, &at(100), &quality, true));
        // battery or heat (not slow frames) release with the tier
        let mut latch = ShadowLatch::default();
        let hot = EffectivePerformance {
            render_scale: 70,
            reason: "thermal protection".into(),
            ..Default::default()
        };
        assert!(!shadow_state(&mut latch, &hot, &prefs, true));
        assert!(shadow_state(&mut latch, &at(100), &prefs, true));
        // desktop never latches
        let mut latch = ShadowLatch::default();
        assert!(shadow_state(&mut latch, &slow, &prefs, false));
    }

    #[test]
    fn taipei_light_has_a_quick_dawn_a_flat_day_and_a_golden_hour() {
        assert_eq!(taipei_light(3.0), (0.0, 0.0));
        assert_eq!(taipei_light(12.0).0, 1.0);
        assert_eq!(taipei_light(12.0).1, 0.0);
        assert!(taipei_light(7.5).0 > 0.99, "bright by 07:30");
        assert!(taipei_light(17.5).1 > 0.4, "golden hour");
        assert_eq!(taipei_light(21.0).0, 0.0);
        let day = fog_color(1.0, 0.0, 0.0).to_srgba();
        let night = fog_color(0.0, 0.0, 0.0).to_srgba();
        assert!(day.red > 0.6 && night.red < 0.1);
        assert!(sun_offset(8.0, 1.0).y > 20.0 && sun_offset(16.0, 1.0).x < 0.0);
        assert!((night_ev100(0.0) - 8.96).abs() < 1e-6 && night_ev100(1.0) < 7.7);
        // the dusk lighting capture sits at half night
        let dusk = lighting_profile(HALF_DUSK_MINUTE, true, 0.0, 0.0).night;
        assert!((0.495..=0.505).contains(&dusk), "{dusk}");
    }

    #[test]
    fn light_handoffs_reposition_only_while_dark_and_power_loss_is_immediate() {
        let mut slot = CitySpill::new(0);
        slot.target = Some(11);
        slot.advance(1.0 / 60.0);
        assert_eq!(slot.site, Some(11));
        assert_eq!(slot.gain, 0.0);
        slot.advance(LIGHT_FADE_SECONDS);
        assert_eq!(slot.gain, 1.0);
        slot.target = Some(12);
        slot.advance(LIGHT_FADE_SECONDS * 0.5);
        assert_eq!(slot.site, Some(11));
        assert!((slot.gain - 0.5).abs() < 0.00001);
        slot.advance(LIGHT_FADE_SECONDS);
        assert_eq!(slot.site, Some(12));
        assert_eq!(slot.gain, 0.0);
        slot.advance(LIGHT_FADE_SECONDS);
        assert_eq!(slot.gain, 1.0);
        slot.extinguish(true);
        assert_eq!(slot.gain, 0.0);
        assert_eq!(slot.site, Some(12));
        slot.advance(LIGHT_FADE_SECONDS);
        assert_eq!(slot.gain, 1.0);
        slot.extinguish(false);
        assert_eq!(slot.gain, 0.0);
        assert_eq!(slot.site, None);
        assert_eq!(slot.target, None);
    }

    #[test]
    fn every_spot_rotation_points_to_its_receiver_including_vertical_arcade_lights() {
        for site in plan_city_lights(world()) {
            let transform = source_transform(&site);
            assert!(transform.rotation.is_finite());
            assert!((transform.rotation * Vec3::NEG_Z).distance(site.direction) < 0.00001);
            assert_eq!(transform.translation, site.position);
        }
    }

    #[test]
    fn crossing_the_exit_radius_retires_active_and_pending_sources_immediately() {
        let planned = plan_city_lights(world());
        let first = planned[0];
        let sites = CityLightSites {
            index: LightSiteIndex::new(&planned),
            sites: planned,
        };
        let mut slot = CitySpill::new(0);
        slot.site = Some(first.id);
        slot.target = slot.site;
        slot.gain = 1.0;
        let inside = first.position.xz() + Vec2::X * (LIGHT_EXIT_RADIUS - 0.1);
        assert!(!slot.retire_distant(&sites, inside));
        assert_eq!(slot.gain, 1.0);
        let outside = first.position.xz() + Vec2::X * (LIGHT_EXIT_RADIUS + 0.1);
        assert!(slot.retire_distant(&sites, outside));
        assert_eq!(slot.gain, 0.0);
        assert_eq!(slot.site, None);
        assert_eq!(slot.target, None);
        slot.target = Some(first.id);
        assert!(slot.retire_distant(&sites, outside));
        assert_eq!(slot.target, None);
    }

    #[test]
    fn rain_is_deterministic_bounded_and_excludes_roofs() {
        let center = world().spawn;
        assert!(rain_positions(center, 0.0, 0.0).is_empty());
        let a = rain_positions(center, 0.0, 1.0);
        let b = rain_positions(center, 0.0, 1.0);
        let c = rain_positions(center, 0.2, 1.0);
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert!(a.len() >= 40 && a.len() <= MAX_RAIN_STREAKS * 4);
        for drop in a.as_chunks::<4>().0 {
            let p = (Vec3::from(drop[0]) + Vec3::from(drop[1])) / 2.0;
            assert!(p.is_finite());
            assert!(world().bld_at(p.xz()).is_none());
            assert!(p.xz().distance(center) < RAIN_RADIUS * 1.5);
        }
    }
}
