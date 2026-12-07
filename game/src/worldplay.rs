//! Playable links between the native map, carried items, shelter, clock and saves.
//!
//! Rules and item weights come from web v24.42.0. The native core has its own
//! deterministic placement stream; it does not reproduce the web renderer's
//! interleaved random calls or the districts outside the Wanhua core.

use std::collections::HashSet;

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::audio::{Ambience, SfxEvent};
use crate::combat::{
    self, CombatEnv, Enemy, EnemyDied, EnemyKind, GameState, PlayerDied, SolState,
};
use crate::doors::{DoorPrompt, DoorTarget};
use crate::game_flow::{Campaign, FlowSet, GameFlow};
use crate::i18n::{Language, tr};
use crate::inventory::{Inventory, LOOT, UseResult, Vitals, item};
use crate::map::{EvacSites, Obstacles, world};
use crate::player::Player;
use crate::roles::SelectedRole;
use crate::save::LoadCompleted;
use crate::story::{EvacComplete, EvacRoute, POWER_OFF, WATER_OFF, evac_open};
use crate::survival::{
    MoralChoice, Shelter, ShelterEnvironment, ShelterSet, Stash, is_night, trade_at,
};
use crate::ui::{OpenPanel, PanelKind, PauseOpen, UiModal};

mod aging;
pub use aging::ContainerAging;

#[derive(Resource, Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct PlayerNeeds {
    pub hunger: f32,
    pub thirst: f32,
    pub fatigue: f32,
}

impl Default for PlayerNeeds {
    fn default() -> Self {
        Self {
            hunger: 85.0,
            thirst: 85.0,
            fatigue: 10.0,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct WeatherState {
    pub next: f32,
    pub until: f32,
    pub amount: f32,
    pub intensity: f32,
    pub wet: f32,
    pub seed: u32,
}

impl Default for WeatherState {
    fn default() -> Self {
        Self {
            next: 15.0 * 60.0,
            until: 0.0,
            amount: 0.0,
            intensity: 1.0,
            wet: 0.0,
            seed: 20_261_024,
        }
    }
}

/// Saved world deltas. An empty recorded stack stays empty across a reload.
#[derive(Resource, Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ScavengeState {
    pub searched: Vec<String>,
    pub asked: Vec<String>,
    pub night_seen: Vec<String>,
    pub loot: Vec<(String, Stash)>,
    pub dead: Vec<u32>,
    pub drops: Vec<(String, [f32; 2])>,
    /// Per-fixture next refill minute, persisted so Continue cannot bypass it.
    pub taps: Vec<(String, f32)>,
    /// Building IDs with closed entrances. Missing in older native saves means
    /// their previously open passages stay open; new games set their own defaults.
    pub closed_doors: Vec<u32>,
    pub barricaded_doors: Vec<u32>,
    /// Zero denotes a save from before individual indoor fixtures existed.
    pub fixtures_version: u8,
    /// Opened cold-storage/counter stock has a saved blackout-aging clock and
    /// random stream, independent of weather and the daily carried-food rule.
    pub container_aging: ContainerAging,
    pub weather: WeatherState,
}

/// A carried supply was used up (after its ordinary effects were applied).
/// The outbreak reads this for treatments that act on the infection.
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ItemConsumed(pub String);

#[derive(Resource, Default)]
pub struct WorldNotice {
    pub text: String,
}

/// Both the HUD and Interact use the same reachable target and priority.
#[derive(Resource, Default, Debug, Clone, PartialEq, Eq)]
pub struct InteractionHint {
    pub label: String,
    pub detail: String,
}

/// Tracks the Day-1 opening front-door guide arrow until the survivor steps outside.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct ExitGuide {
    pub home_bld: Option<u32>,
    pub door_pos: Option<Vec2>,
    pub active: bool,
}

#[derive(Resource, Default)]
pub struct MoralPrompt(pub Option<String>);

/// A panel keeps one real container selected; every transfer is revalidated
/// against the world, so a stale panel cannot take supplies through a wall.
#[derive(Resource, Clone, Debug, Default)]
pub struct ScavengeSession {
    pub target: Option<LootTarget>,
    pub reachable: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LootTarget {
    pub id: String,
    pub label_zh: String,
    pub label_en: String,
}

impl LootTarget {
    pub fn name(&self, lang: Language) -> &str {
        match lang {
            Language::ZhTw => &self.label_zh,
            Language::En => &self.label_en,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LootTake {
    One(String),
    Stack(String),
    All,
}

/// The Web player's bag has a fixed 15 kg pickup ceiling. Role carry skill
/// separately changes the movement slowdown threshold, not this ceiling.
pub const LOOT_CAPACITY_KG: f32 = 15.0;

#[derive(Message, Clone, Debug)]
pub enum WorldAction {
    Interact,
    Barricade,
    TakeLoot { container: String, take: LootTake },
    FillWater,
    Use(String),
    Sleep,
    Speed(u8),
    Moral(MoralChoice),
}

#[derive(Clone, Debug)]
struct Container {
    id: String,
    pos: Vec2,
    kind: &'static str,
    cabinet: bool,
    furnished: bool,
    label_zh: &'static str,
    label_en: &'static str,
}

impl Container {
    fn target(&self) -> LootTarget {
        LootTarget {
            id: self.id.clone(),
            label_zh: self.label_zh.into(),
            label_en: self.label_en.into(),
        }
    }
}

fn cabinet_owner(id: &str) -> String {
    id.strip_prefix('x')
        .and_then(|key| key.split_once('_'))
        .filter(|(building, _)| building.parse::<u32>().is_ok())
        .map_or_else(|| id.into(), |(building, _)| format!("c{building}"))
}

#[derive(Clone)]
struct Patrol {
    id: u32,
    route: Vec<Vec2>,
    /// Sentry at a checkpoint: holds `route[0]` instead of walking it.
    post: bool,
}

#[derive(Resource)]
struct WorldCatalog {
    containers: Vec<Container>,
    patrols: Vec<Patrol>,
    home: Vec2,
}

#[derive(Resource, Default)]
struct FrameProgress {
    minute: Option<f32>,
    day: u32,
}

#[derive(Resource)]
struct LootArt {
    mesh: Handle<Mesh>,
    full: Handle<StandardMaterial>,
    empty: Handle<StandardMaterial>,
    water: Handle<StandardMaterial>,
}

const HOME_TAP_ID: &str = "tap_home";

#[derive(Component)]
struct LootMarker(String);

#[derive(SystemSet, Clone, Debug, PartialEq, Eq, Hash)]
pub struct WorldSet;

/// Intent producers run before pause, the game clock and simulation.
#[derive(SystemSet, Clone, Debug, PartialEq, Eq, Hash)]
pub struct WorldInputSet;

/// Role-aware spawn setup on entering a fresh run (runs after [`crate::vehicles::reset_fleet`]).
#[derive(SystemSet, Clone, Debug, PartialEq, Eq, Hash)]
pub struct NewRunSet;

pub struct WorldPlayPlugin;

impl Plugin for WorldPlayPlugin {
    fn build(&self, app: &mut App) {
        let stage = crate::boot::stage(app, crate::boot::BootStage::World);
        app.init_resource::<Inventory>()
            .init_resource::<PlayerNeeds>()
            .init_resource::<ScavengeState>()
            .init_resource::<WorldNotice>()
            .init_resource::<MoralPrompt>()
            .init_resource::<InteractionHint>()
            .init_resource::<ExitGuide>()
            .init_resource::<ScavengeSession>()
            .init_resource::<DoorPrompt>()
            .init_resource::<FrameProgress>()
            .init_resource::<crate::dialogue::NpcSpots>()
            .add_message::<crate::dialogue::TalkTo>()
            .add_message::<crate::war::ThrowGrenade>()
            .add_message::<WorldAction>()
            .configure_sets(Update, WorldSet.after(ShelterSet).after(combat::CombatSet))
            .add_systems(stage, (plan_world, setup_loot_art))
            // Continue is serviced in Last. Restore the world before the next
            // clock/dawn update, including when loading just before 06:00.
            .add_systems(
                PreUpdate,
                (restore_world, pause_on_background).run_if(crate::boot::done),
            )
            .add_systems(
                Update,
                weather_before_dawn.after(FlowSet).before(ShelterSet),
            )
            .add_systems(
                OnEnter(GameFlow::Prologue),
                reset_new_run
                    .in_set(NewRunSet)
                    .after(crate::survival::reset),
            )
            .add_systems(
                Update,
                (keyboard_actions, danger_speed)
                    .chain()
                    .in_set(WorldInputSet)
                    .before(FlowSet)
                    .after(crate::input::InputSet),
            )
            .add_systems(
                Update,
                (
                    aging::tick_container_aging,
                    apply_actions,
                    tick_needs_weather,
                    remember_deaths,
                    stream_district_guards,
                    update_environment,
                    update_evac,
                    stream_loot,
                    update_exit_guide,
                    update_interaction_hint,
                    update_scavenge_reach,
                )
                    .chain()
                    .in_set(WorldSet),
            );
    }
}

/// JS's signed 32-bit string hash (`(h << 5) - h + charCodeAt`).
pub fn id_hash(id: &str) -> u32 {
    id.encode_utf16()
        .fold(0_i32, |h, c| h.wrapping_mul(31).wrapping_add(i32::from(c)))
        .unsigned_abs()
}

fn next(seed: &mut u32) -> f64 {
    *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    f64::from(*seed) / 4_294_967_296.0
}

/// Exact starting home building matching Web `pickSpawn` (non-fill `"home"`).
pub(crate) fn start_home_bld(map: &crate::map::data::WorldData) -> &crate::map::data::Bld {
    map.blds
        .iter()
        .find(|b| {
            !b.fill
                && !map.is_replaced(b.id)
                && b.kind == "home"
                && b.door.is_some_and(|d| {
                    let out = if b.arcade.is_some() {
                        crate::map::data::ARC + 2.0
                    } else {
                        2.0
                    };
                    (d.p + d.n * out).distance_squared(map.spawn) < 0.04
                })
        })
        .or_else(|| {
            map.blds
                .iter()
                .filter(|b| {
                    !b.fill && !map.is_replaced(b.id) && b.kind == "home" && b.door.is_some()
                })
                .min_by(|a, b| {
                    a.door
                        .unwrap()
                        .p
                        .distance_squared(map.spawn)
                        .total_cmp(&b.door.unwrap().p.distance_squared(map.spawn))
                })
        })
        .expect("Wanhua core contains a starting home building")
}

fn clear_indoor_spot(
    map: &crate::map::data::WorldData,
    obstacles: &Obstacles,
    b: &crate::map::data::Bld,
    avoid: &[Vec2],
) -> Vec2 {
    let mut candidates = Vec::new();
    for f in &map.interiors {
        if f.building == b.id && f.kind == crate::map::interiors::FixtureKind::Bed {
            candidates.push(f.approach);
        }
    }
    if let Some(d) = b.door {
        candidates.push(d.p - d.n * 1.5);
        candidates.push(d.p - d.n * 2.3);
    }
    candidates.push(b.c);
    for gx in 1..=7 {
        for gz in 1..=7 {
            let fx = gx as f32 / 8.0;
            let fz = gz as f32 / 8.0;
            candidates.push(b.min + (b.max - b.min) * Vec2::new(fx, fz));
        }
    }
    let valid = |p: Vec2| b.is_indoors(p) && !obstacles.blocked(p, crate::player::PLAYER_RADIUS);
    candidates
        .iter()
        .copied()
        .find(|&p| valid(p) && avoid.iter().all(|&q| q.distance(p) >= 0.7))
        .or_else(|| candidates.iter().copied().find(|&p| valid(p)))
        .unwrap_or_else(|| b.door.map_or(b.c, |d| d.p - d.n * 1.4))
}

pub(crate) fn plan_world(mut commands: Commands) {
    let map = world();
    let obs_plan = Obstacles::new(map.clone());
    let home_bld = start_home_bld(map);
    let home = home_bld
        .door
        .and_then(|door| {
            let p = door.p - door.n * 1.5;
            (home_bld.is_indoors(p) && !obs_plan.blocked(p, 0.35)).then_some(p)
        })
        .unwrap_or_else(|| clear_indoor_spot(map, &obs_plan, home_bld, &[]));
    let start_bag_pos = clear_indoor_spot(map, &obs_plan, home_bld, &[home]);
    let mut containers: Vec<_> = map
        .blds
        .iter()
        // v24.15 nothing is left in the buildings under the walk-in temple
        .filter(|b| !map.is_replaced(b.id))
        .filter_map(|b| {
            let door = b.door?;
            let mut pos = door.p - door.n * 2.7;
            if !crate::map::data::pip(pos, &b.pts) {
                pos = b.c;
            }
            let kind = match b.kind {
                "pharmacy" | "hospital" | "clinic" => "pharmacy",
                "store" | "convenience" | "market" | "food" | "restaurant" => "store",
                "police" => "armory",
                _ => "home",
            };
            Some(Container {
                id: format!("c{}", b.id),
                pos,
                kind,
                cabinet: kind == "home",
                furnished: false,
                label_zh: "室內置物箱",
                label_en: "Indoor supply box",
            })
        })
        .collect();
    // A furnished building's old c{id} stock belongs to its first fixture;
    // additional fixtures have stable IDs independent of streaming order.
    for fixture in &map.interiors {
        let Some(kind) = fixture.loot else { continue };
        if map.is_replaced(fixture.building) {
            continue;
        }
        containers.retain(|c| c.id != fixture.id);
        containers.push(Container {
            id: fixture.id.clone(),
            pos: fixture.approach,
            kind,
            cabinet: map.blds[fixture.building as usize].kind == "home",
            furnished: true,
            label_zh: fixture.label_zh,
            label_en: fixture.label_en,
        });
    }
    // v24.15 the temple's altars and donation boxes (fixed offerings)
    for c in &crate::map::temple::CONTS {
        containers.push(Container {
            id: c.id.into(),
            pos: crate::map::temple::ORIGIN + c.p,
            kind: "altar",
            cabinet: false,
            furnished: true,
            label_zh: c.label_zh,
            label_en: c.label_en,
        });
    }
    // v24.17 the stalls of 西門紅樓 and the shops of 剝皮寮 (fixed stock)
    for c in crate::map::landmarks::containers() {
        containers.push(Container {
            id: c.id,
            pos: c.p,
            kind: "shop",
            cabinet: false,
            furnished: true,
            label_zh: c.label_zh,
            label_en: c.label_en,
        });
    }
    // v24.16 the food stalls of 華西街 (fixed food)
    for c in crate::map::huaxi::containers() {
        containers.push(Container {
            id: c.id,
            pos: c.p,
            kind: "food",
            cabinet: false,
            furnished: true,
            label_zh: c.label_zh,
            label_en: c.label_en,
        });
    }
    // A visible water fixture retains the original refill rule: one bottle
    // every 90 game minutes while the water supply is running.
    containers.push(Container {
        id: HOME_TAP_ID.into(),
        pos: home,
        kind: "tap",
        cabinet: false,
        furnished: false,
        label_zh: "避難所飲水設備",
        label_en: "Shelter water fixture",
    });
    // Web starter emergency bag inside the player's home + 3 outdoor rain buckets.
    containers.push(Container {
        id: "start".into(),
        pos: start_bag_pos,
        kind: "start",
        cabinet: false,
        furnished: false,
        label_zh: "家中應急背包",
        label_en: "Home emergency bag",
    });
    if let Some(door) = home_bld.door {
        let out = if home_bld.arcade.is_some() {
            crate::map::data::ARC + 1.15
        } else {
            1.15
        };
        let t = door.tangent();
        let mut bucket_spots = Vec::new();
        for (along, depth) in [
            (-1.45, out),
            (1.45, out),
            (-2.35, out + 0.35),
            (2.35, out + 0.35),
            (0.0, out + 0.8),
        ] {
            if bucket_spots.len() >= 3 {
                break;
            }
            let p = door.p + door.n * depth + t * along;
            if map.indoor_bld_at(p).is_none()
                && !obs_plan.blocked(p, 0.35)
                && p.distance(map.spawn) >= 0.85
            {
                bucket_spots.push(p);
            }
        }
        for (idx, pos) in bucket_spots.into_iter().enumerate() {
            containers.push(Container {
                id: format!("rb{idx}"),
                pos,
                kind: "rainbucket",
                cabinet: false,
                furnished: false,
                label_zh: "門口接水桶",
                label_en: "Outdoor rain bucket",
            });
        }
    }
    let roads: Vec<_> = map
        .roads
        .iter()
        .filter(|r| r.p.len() >= 3 && r.t != "footway")
        .collect();
    let mut seed = 20_261_024_u32;
    let mut patrols: Vec<Patrol> = (0..64)
        .filter_map(|id| {
            if roads.is_empty() {
                return None;
            }
            let road = roads[(next(&mut seed) * roads.len() as f64) as usize];
            let start = (next(&mut seed) * (road.p.len() - 1) as f64) as usize;
            let route: Vec<_> =
                road.p[start.saturating_sub(3)..(start + 4).min(road.p.len())].to_vec();
            // v24.17 a road can run under a walk-in landmark: stop before it
            let route = crate::map::landmarks::clear_route(route);
            Some(Patrol {
                id,
                route,
                post: false,
            })
        })
        .collect();
    // main.ts boot: the first soldiers man the two checkpoints, two at each.
    for (k, patrol) in patrols.iter_mut().take(4).enumerate() {
        if let Some(cp) = map.checkpoints.get(k / 2) {
            patrol.route = vec![cp.post(k % 2)];
            patrol.post = true;
        }
    }
    let outer = crate::map::districts::atlas();
    for site in &outer.street_supplies {
        containers.push(Container {
            id: site.id.clone(),
            pos: site.at,
            kind: site.kind,
            cabinet: false,
            furnished: false,
            label_zh: site.zh,
            label_en: site.en,
        });
    }
    for &(sector, pos) in &outer.caches {
        containers.push(Container {
            id: format!("district:{sector}:supply"),
            pos,
            kind: "store",
            cabinet: false,
            furnished: false,
            label_zh: "街坊物資箱",
            label_en: "Neighbourhood supplies",
        });
    }
    commands.insert_resource(crate::sectors::PatrolRoster(
        patrols
            .iter()
            .map(|p| (p.id, p.route[0]))
            .chain(outer.posts.iter().map(|p| (p.id, p.at)))
            .collect(),
    ));
    commands.insert_resource(WorldCatalog {
        containers,
        patrols,
        home,
    });
}

fn setup_loot_art(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    commands.insert_resource(LootArt {
        mesh: meshes.add(Cuboid::new(0.85, 0.65, 0.55)),
        full: materials.add(StandardMaterial {
            base_color: Color::srgb(0.59, 0.40, 0.18),
            emissive: LinearRgba::rgb(0.06, 0.035, 0.005),
            ..default()
        }),
        empty: materials.add(Color::srgb(0.22, 0.23, 0.22)),
        water: materials.add(Color::srgb(0.12, 0.48, 0.66)),
    });
}

fn spawn_patrols(
    commands: &mut Commands,
    catalog: &WorldCatalog,
    dead: &[u32],
    safe_origin: Option<(Vec2, &Obstacles)>,
) {
    for patrol in &catalog.patrols {
        if dead.contains(&patrol.id) {
            continue;
        }
        let kind = if patrol.post {
            EnemyKind::Garrison
        } else if patrol.id >= 48 {
            EnemyKind::NightPatrol
        } else {
            EnemyKind::Patrol
        };
        let mut route = patrol.route.clone();
        if !patrol.post
            && let Some((origin, obstacles)) = safe_origin
            && route[0].distance(origin) < 25.0
        {
            if let Some(far_i) = route
                .iter()
                .position(|p| p.distance(origin) >= 26.0 && !obstacles.blocked(*p, 0.4))
            {
                route.rotate_left(far_i);
            } else {
                let dir = (route[0] - origin).normalize_or(Vec2::X);
                let pushed = origin + dir * 35.0;
                if !obstacles.blocked(pushed, 0.4) {
                    route[0] = pushed;
                }
            }
        }
        combat::spawn_enemy_with_route(commands, patrol.id, route[0], kind, route);
    }
}

#[derive(bevy::ecs::system::SystemParam)]
struct NewRunEnv<'w> {
    catalog: Res<'w, WorldCatalog>,
    selected: Res<'w, SelectedRole>,
    lang: Option<Res<'w, Language>>,
    vehicles: Option<Res<'w, crate::vehicles::VehicleFleet>>,
    campaign: Res<'w, Campaign>,
    obstacles: Res<'w, Obstacles>,
}

#[allow(clippy::too_many_arguments)]
fn reset_new_run(
    mut commands: Commands,
    env: NewRunEnv,
    mut inventory: ResMut<Inventory>,
    mut needs: ResMut<PlayerNeeds>,
    mut progress: ResMut<ScavengeState>,
    mut shelter: ResMut<Shelter>,
    mut frame: ResMut<FrameProgress>,
    mut prompt: ResMut<MoralPrompt>,
    mut notice: ResMut<WorldNotice>,
    mut exit_guide: Option<ResMut<ExitGuide>>,
    mut player: Query<&mut Transform, With<Player>>,
    old: Query<Entity, With<Enemy>>,
    markers: Query<Entity, With<LootMarker>>,
) {
    let NewRunEnv {
        catalog,
        selected,
        lang,
        vehicles,
        campaign,
        obstacles,
    } = env;
    *inventory = Inventory::from_role(selected.role());
    *needs = PlayerNeeds::default();
    *progress = ScavengeState::default();
    progress.fixtures_version = 1;
    obstacles
        .doors()
        .replace_state(&obstacles.doors().all_ids(), &[]);
    let map = world();
    let home_bld = start_home_bld(map);
    prompt.0 = None;
    notice.text.clear();
    if let Some(guide) = exit_guide.as_deref_mut() {
        *guide = ExitGuide::default();
    }
    let lang = lang.as_deref().copied().unwrap_or_default();

    let (spawn_pos, shelter_home) = match selected.role().spawn {
        crate::roles::Spawn::Home => {
            let pos = clear_indoor_spot(map, &obstacles, home_bld, &[]);
            if let Some(door) = home_bld.door {
                if let Some(guide) = exit_guide.as_deref_mut() {
                    *guide = ExitGuide {
                        home_bld: Some(home_bld.id),
                        door_pos: Some(door.p),
                        active: true,
                    };
                }
                notice.text = tr(
                    lang,
                    "家門目前是關的 — 靠近紅鐵門點「開門」外出探索，或先搜家中應急背包。",
                    "Your front door is closed — walk to the red door and tap Open, or search your emergency bag.",
                )
                .into();
            }
            (pos, catalog.home)
        }
        crate::roles::Spawn::Hospital => {
            let hospital = map
                .blds
                .iter()
                .filter(|b| {
                    !map.is_replaced(b.id) && (b.name.contains("醫院") || b.kind == "hospital")
                })
                .min_by(|a, b| {
                    a.c.distance_squared(map.spawn)
                        .total_cmp(&b.c.distance_squared(map.spawn))
                });
            let dorm = hospital
                .and_then(|hosp| {
                    map.blds
                        .iter()
                        .filter(|b| {
                            !b.fill
                                && !map.is_replaced(b.id)
                                && b.kind == "home"
                                && b.door.is_some()
                                && (25.0..=180.0).contains(&b.c.distance(hosp.c))
                        })
                        .min_by(|a, b| {
                            a.c.distance_squared(hosp.c)
                                .total_cmp(&b.c.distance_squared(hosp.c))
                        })
                })
                .unwrap_or(home_bld);
            let pos = clear_indoor_spot(map, &obstacles, dorm, &[]);
            if let Some(door) = dorm.door {
                if let Some(guide) = exit_guide.as_deref_mut() {
                    *guide = ExitGuide {
                        home_bld: Some(dorm.id),
                        door_pos: Some(door.p),
                        active: true,
                    };
                }
                notice.text = tr(
                    lang,
                    "宿舍門目前是關的 — 靠近紅鐵門點「開門」外出探索，或先搜屋內物資。",
                    "Your dorm door is closed — walk to the red door and tap Open, or check indoor supplies.",
                )
                .into();
            }
            (pos, pos)
        }
        crate::roles::Spawn::Scooter => {
            let bike = vehicles.as_deref().and_then(|fleet| {
                fleet
                    .vehicles
                    .iter()
                    .find(|v| {
                        v.kind == crate::vehicles::VehicleKind::Delivery
                            && v.position().distance(map.spawn) < 25.0
                    })
                    .map(|v| v.position())
            });
            let pos = bike
                .and_then(|bp| {
                    (0..16).find_map(|i| {
                        let a = i as f32 * std::f32::consts::TAU / 16.0;
                        let cand = bp + Vec2::from_angle(a) * 1.6;
                        (!obstacles.blocked(cand, crate::player::PLAYER_RADIUS)
                            && obstacles.los(cand, bp))
                        .then_some(cand)
                    })
                })
                .unwrap_or(map.spawn);
            notice.text = tr(
                lang,
                "你的外送機車就停在門口，鑰匙在身上。",
                "Your delivery scooter is parked outside. You have the key.",
            )
            .into();
            (pos, catalog.home)
        }
    };
    crate::doors::protect_position(&obstacles, spawn_pos);
    progress.closed_doors = obstacles.doors().closed_ids();
    shelter.home = Some(shelter_home.to_array());
    *frame = FrameProgress {
        minute: Some(campaign.game_min),
        day: shelter.day,
    };
    for mut transform in &mut player {
        transform.translation = Vec3::new(spawn_pos.x, 0.0, spawn_pos.y);
    }
    for entity in &old {
        commands.entity(entity).despawn();
    }
    for entity in &markers {
        commands.entity(entity).despawn();
    }
    spawn_patrols(&mut commands, &catalog, &[], Some((spawn_pos, &obstacles)));
}

fn restore_world(
    mut commands: Commands,
    mut loaded: MessageReader<LoadCompleted>,
    catalog: Res<WorldCatalog>,
    mut progress: ResMut<ScavengeState>,
    shelter: Res<Shelter>,
    mut frame: ResMut<FrameProgress>,
    mut campaign: ResMut<Campaign>,
    mut prompt: ResMut<MoralPrompt>,
    mut exit_guide: Option<ResMut<ExitGuide>>,
    old: Query<Entity, With<Enemy>>,
    markers: Query<Entity, With<LootMarker>>,
) {
    if loaded.read().count() == 0 {
        return;
    }
    migrate_fixture_loot(&mut progress);
    for entity in &old {
        commands.entity(entity).despawn();
    }
    for entity in &markers {
        commands.entity(entity).despawn();
    }
    campaign.sleeping = false;
    campaign.speed = 1;
    prompt.0 = None;
    if let Some(guide) = exit_guide.as_deref_mut() {
        *guide = ExitGuide::default();
    }
    *frame = FrameProgress {
        minute: Some(campaign.game_min),
        day: shelter.day,
    };
    spawn_patrols(&mut commands, &catalog, &progress.dead, None);
}

fn pause_on_background(
    flow: Res<State<GameFlow>>,
    mut pause: ResMut<PauseOpen>,
    mut focus: MessageReader<bevy::window::WindowFocused>,
    mut lifecycle: MessageReader<bevy::window::AppLifecycle>,
) {
    let unfocused = focus.read().any(|event| !event.focused);
    let suspending = lifecycle.read().any(|event| {
        matches!(
            event,
            bevy::window::AppLifecycle::WillSuspend | bevy::window::AppLifecycle::Suspended
        )
    });
    if flow.get() == &GameFlow::Playing && (unfocused || suspending) {
        pause.0 = true;
    }
}

fn keyboard_actions(
    keys: Res<ButtonInput<KeyCode>>,
    flow: Res<State<GameFlow>>,
    modal: Res<UiModal>,
    pause: Res<PauseOpen>,
    mut actions: MessageWriter<WorldAction>,
    mut pauses: MessageWriter<crate::ui::TogglePause>,
    controls: Option<Res<crate::input::ControlPreferences>>,
    mut vehicles: Option<ResMut<Messages<crate::vehicles::VehicleAction>>>,
) {
    if flow.get() != &GameFlow::Playing || modal.blocks_input() {
        return;
    }
    if keys.just_pressed(KeyCode::Escape) {
        pauses.write(crate::ui::TogglePause);
    }
    if pause.0 {
        return;
    }
    let defaults = crate::input::ControlPreferences::default();
    let controls = controls.as_deref().unwrap_or(&defaults);
    use crate::input::ControlAction;
    if controls.just_pressed(&keys, ControlAction::Interact) {
        actions.write(WorldAction::Interact);
    }
    if controls.just_pressed(&keys, ControlAction::Barricade) {
        actions.write(WorldAction::Barricade);
    }
    if controls.just_pressed(&keys, ControlAction::Sleep) {
        actions.write(WorldAction::Sleep);
    }
    for (key, speed) in [
        (ControlAction::Speed1, 1),
        (ControlAction::Speed3, 3),
        (ControlAction::Speed20, 20),
    ] {
        if controls.just_pressed(&keys, key) {
            actions.write(WorldAction::Speed(speed));
        }
    }
    if let Some(vehicles) = vehicles.as_deref_mut() {
        if controls.just_pressed(&keys, ControlAction::VehicleReload) {
            vehicles.write(crate::vehicles::VehicleAction::ReloadGun);
        }
        if controls.just_pressed(&keys, ControlAction::VehicleSwitch) {
            vehicles.write(crate::vehicles::VehicleAction::SwitchGun);
        }
    }
}

fn danger_near(pos: Vec2, enemies: &Query<&Enemy>, night: bool) -> bool {
    enemies.iter().any(|enemy| {
        let s = &enemy.0;
        if s.kind.is_infected() {
            // A shambling crowd is always somewhere; only one that hunts you,
            // or stands within a few steps, stops sleep and fast time.
            return s.alive()
                && s.pos.distance(pos)
                    < match s.state {
                        SolState::Combat => 45.0,
                        SolState::Investigate => 14.0,
                        _ => 7.0,
                    };
        }
        s.alive()
            && s.active(night)
            && (s.state == SolState::Combat
                || s.pos.distance(pos)
                    < if s.state == SolState::Investigate {
                        40.0
                    } else {
                        18.0
                    })
    })
}

fn danger_speed(
    flow: Res<State<GameFlow>>,
    mut campaign: ResMut<Campaign>,
    game: Res<GameState>,
    player: Query<&Transform, With<Player>>,
    enemies: Query<&Enemy>,
    input: Res<crate::input::PlayerInput>,
    mut notice: ResMut<WorldNotice>,
    lang: Res<Language>,
    shelter: Option<Res<Shelter>>,
    obstacles: Option<Res<Obstacles>>,
) {
    if flow.get() != &GameFlow::Playing {
        return;
    }
    let Ok(transform) = player.single() else {
        return;
    };
    let pos = transform.translation.xz();
    let night = is_night(f64::from(campaign.game_min));
    let exposed = shelter
        .as_deref()
        .zip(obstacles.as_deref())
        .and_then(|(s, o)| crate::outbreak::siege::shelter_night_warning(s, o, pos, night, *lang));
    let danger = danger_near(pos, &enemies, night);
    if (campaign.speed > 1 || campaign.sleeping) && (danger || game.stun > 0.0 || exposed.is_some())
    {
        campaign.speed = 1;
        campaign.sleeping = false;
        notice.text = if let Some(exposed) = exposed {
            exposed.into()
        } else {
            tr(
                *lang,
                "附近有危險，恢復正常速度。",
                "Danger nearby. Normal speed restored.",
            )
            .into()
        };
    }
    if campaign.sleeping && (input.r#move.length_squared() > 0.0 || input.fire) {
        campaign.sleeping = false;
    }
}

/// The upper floor the player is on, if any (`None` on the street).
type Floor<'a> = Option<&'a crate::upstairs::Upstairs>;

fn floor_active(up: Floor) -> bool {
    up.is_some_and(|u| u.active())
}

fn floor_container(f: &crate::map::interiors::Fixture) -> Option<Container> {
    Some(Container {
        id: f.id.clone(),
        pos: f.approach,
        kind: f.loot?,
        // (the occupied-home choice belongs to street-level homes)
        cabinet: false,
        furnished: true,
        label_zh: f.label_zh,
        label_en: f.label_en,
    })
}

fn nearest_container(
    pos: Vec2,
    catalog: &WorldCatalog,
    progress: &ScavengeState,
    obstacles: Option<&Obstacles>,
    up: Floor,
) -> Option<Container> {
    if let Some(up) = up.filter(|u| u.active()) {
        return up
            .fixtures()
            .iter()
            .filter(|f| f.loot.is_some() && up.reaches(pos, f))
            .min_by(|a, b| {
                a.approach
                    .distance_squared(pos)
                    .total_cmp(&b.approach.distance_squared(pos))
            })
            .and_then(floor_container);
    }
    let building = world().live_bld_at(pos).map(|b| b.id);
    let mut best = catalog
        .containers
        .iter()
        .filter(|c| {
            c.pos.distance(pos) < 2.2
                && world().live_bld_at(c.pos).map(|b| b.id) == building
                && obstacles.is_none_or(|obs| obs.los(pos, c.pos))
        })
        .min_by(|a, b| {
            a.pos
                .distance_squared(pos)
                .total_cmp(&b.pos.distance_squared(pos))
        })
        .cloned();
    for (id, p) in &progress.drops {
        let q = Vec2::from_array(*p);
        if q.distance(pos) < 2.2
            && world().live_bld_at(q).map(|b| b.id) == building
            && obstacles.is_none_or(|obs| obs.los(pos, q))
            && best
                .as_ref()
                .is_none_or(|b| q.distance_squared(pos) < b.pos.distance_squared(pos))
        {
            let (label_zh, label_en) = drop_label(id);
            best = Some(Container {
                id: id.clone(),
                pos: q,
                kind: "crate",
                cabinet: false,
                furnished: false,
                label_zh,
                label_en,
            });
        }
    }
    best
}

/// Names of the crates left in the street, by the id scheme of their owner.
fn drop_label(id: &str) -> (&'static str, &'static str) {
    if id.starts_with("remgear") {
        ("守望隊遺留裝備", "Watch team gear")
    } else if id.starts_with("jpdrop") {
        ("沿岸救援物資箱", "River Relief supply crate")
    } else if id.starts_with("helidrop") {
        ("墜機空投物資", "Wrecked chopper supplies")
    } else {
        ("遺留物資", "Dropped supplies")
    }
}

fn container_by_id(
    id: &str,
    catalog: &WorldCatalog,
    progress: &ScavengeState,
    up: Floor,
) -> Option<Container> {
    if id.starts_with('u') {
        return up?
            .fixtures()
            .iter()
            .find(|f| f.id == id)
            .and_then(floor_container);
    }
    catalog
        .containers
        .iter()
        .find(|c| c.id == id)
        .cloned()
        .or_else(|| {
            progress
                .drops
                .iter()
                .find(|(key, _)| key == id)
                .map(|(_, pos)| {
                    let (label_zh, label_en) = drop_label(id);
                    Container {
                        id: id.into(),
                        pos: Vec2::from_array(*pos),
                        kind: "crate",
                        cabinet: false,
                        furnished: false,
                        label_zh,
                        label_en,
                    }
                })
        })
}

fn container_reachable(pos: Vec2, container: &Container, obstacles: &Obstacles, up: Floor) -> bool {
    if floor_active(up) || container.id.starts_with('u') {
        // upper-floor furniture: only on its own floor, within reach
        return floor_active(up)
            && container.id.starts_with('u')
            && up.is_some_and(|u| {
                u.fixtures()
                    .iter()
                    .any(|f| f.id == container.id && u.reaches(pos, f))
            });
    }
    pos.distance(container.pos) < 2.2
        && world().live_bld_at(pos).map(|b| b.id)
            == world().live_bld_at(container.pos).map(|b| b.id)
        && obstacles.los(pos, container.pos)
}

fn update_scavenge_reach(
    flow: Res<State<GameFlow>>,
    player: Query<&Transform, With<Player>>,
    catalog: Res<WorldCatalog>,
    progress: Res<ScavengeState>,
    obstacles: Res<Obstacles>,
    mut session: ResMut<ScavengeSession>,
    upstairs: Option<Res<crate::upstairs::Upstairs>>,
) {
    if flow.get() != &GameFlow::Playing {
        *session = ScavengeSession::default();
        return;
    }
    let up = upstairs.as_deref();
    session.reachable = session.target.as_ref().is_some_and(|target| {
        container_by_id(&target.id, &catalog, &progress, up).is_some_and(|container| {
            player
                .single()
                .is_ok_and(|p| container_reachable(p.translation.xz(), &container, &obstacles, up))
        })
    });
}

/// Already-opened legacy buildings must not gain a fresh second stockpile when
/// upgrading to the per-fixture map. The original c{id} record stays untouched.
fn migrate_fixture_loot(progress: &mut ScavengeState) {
    if progress.fixtures_version >= 1 {
        return;
    }
    for fixture in &world().interiors {
        if fixture.loot.is_none() || !fixture.id.starts_with('x') {
            continue;
        }
        let old = format!("c{}", fixture.building);
        let was_opened = progress.searched.contains(&old)
            || progress.asked.contains(&old)
            || progress.loot.iter().any(|(id, _)| id == &old);
        if was_opened && !progress.loot.iter().any(|(id, _)| id == &fixture.id) {
            progress.loot.push((fixture.id.clone(), Stash::default()));
            if !progress.searched.contains(&fixture.id) {
                progress.searched.push(fixture.id.clone());
            }
            if !progress.night_seen.contains(&fixture.id) {
                progress.night_seen.push(fixture.id.clone());
            }
        }
    }
    progress.fixtures_version = 1;
}

#[derive(Clone)]
enum InteractionTarget {
    /// Someone to talk to (ROC remnants, the JSDF liaison, a family upstairs).
    Npc(crate::dialogue::NpcSpot),
    Door(DoorTarget),
    Container(Container),
    Trade(usize),
    Shelter,
    None,
}

fn interaction_target(
    pos: Vec2,
    catalog: &WorldCatalog,
    progress: &ScavengeState,
    shelter: &Shelter,
    obstacles: &Obstacles,
    npcs: &crate::dialogue::NpcSpots,
    up: Floor,
) -> InteractionTarget {
    if floor_active(up) {
        // upstairs: only this floor's people, stairs and furniture
        if let Some(npc) = npcs.nearest(pos, |_| false) {
            return InteractionTarget::Npc(npc.clone());
        }
        return nearest_container(pos, catalog, progress, None, up)
            .map_or(InteractionTarget::None, InteractionTarget::Container);
    }
    if let Some(spot) = trade_at(pos.to_array()) {
        return InteractionTarget::Trade(spot);
    }
    let door = crate::doors::nearest_door(pos, obstacles);
    let container = nearest_container(pos, catalog, progress, Some(obstacles), None);
    // A person within reach answers before the door or a crate beside them,
    // unless that crate is right under the player's hand.
    if let Some(npc) = npcs.nearest(pos, |p| obstacles.los(pos, p))
        && container.as_ref().is_none_or(|c| c.pos.distance(pos) > 1.2)
    {
        return InteractionTarget::Npc(npc.clone());
    }
    if let Some(door) = door
        && (container
            .as_ref()
            .is_none_or(|c| c.pos.distance(pos) + 0.12 >= door.distance)
            || (!door.open
                && door.distance <= 2.6
                && container
                    .as_ref()
                    .is_none_or(|c| c.pos.distance(pos) > 1.25)))
    {
        return InteractionTarget::Door(door);
    }
    if let Some(container) = container {
        InteractionTarget::Container(container)
    } else if shelter.at_home(pos.to_array()) {
        InteractionTarget::Shelter
    } else {
        InteractionTarget::None
    }
}

fn update_exit_guide(
    flow: Option<Res<State<GameFlow>>>,
    player: Query<&Transform, With<Player>>,
    lang: Res<Language>,
    mut exit_guide: ResMut<ExitGuide>,
    mut notice: ResMut<WorldNotice>,
) {
    if flow.is_some_and(|f| f.get() != &GameFlow::Playing) || !exit_guide.active {
        return;
    }
    let (Some(door_pos), Ok(player)) = (exit_guide.door_pos, player.single()) else {
        return;
    };
    let pos = player.translation.xz();
    let still_inside = world().indoor_bld_at(pos).map(|b| b.id) == exit_guide.home_bld;
    if !still_inside && pos.distance(door_pos) > 4.0 {
        exit_guide.active = false;
        notice.text = tr(*lang, "你走出了家門。", "You stepped outside.").into();
    }
}

#[allow(clippy::too_many_arguments)]
fn update_interaction_hint(
    flow: Res<State<GameFlow>>,
    pause: Res<PauseOpen>,
    modal: Res<UiModal>,
    player: Query<&Transform, With<Player>>,
    obstacles: Res<Obstacles>,
    catalog: Res<WorldCatalog>,
    progress: Res<ScavengeState>,
    shelter: Res<Shelter>,
    lang: Res<Language>,
    mut hint: ResMut<InteractionHint>,
    mut door_prompt: ResMut<DoorPrompt>,
    vehicles: Option<Res<crate::vehicles::VehicleFleet>>,
    controls: Option<Res<crate::input::ControlPreferences>>,
    npcs: Res<crate::dialogue::NpcSpots>,
    upstairs: Option<Res<crate::upstairs::Upstairs>>,
) {
    door_prompt.0 = None;
    let mut next = InteractionHint::default();
    if flow.get() == &GameFlow::Playing
        && !pause.0
        && !modal.blocks_input()
        && let Ok(player) = player.single()
    {
        let target = interaction_target(
            player.translation.xz(),
            &catalog,
            &progress,
            &shelter,
            &obstacles,
            &npcs,
            upstairs.as_deref(),
        );
        if let Some(fleet) = vehicles.as_deref()
            && (fleet.current.is_some()
                || matches!(target, InteractionTarget::None | InteractionTarget::Shelter))
            && (fleet.current.is_some()
                || fleet
                    .nearest(player.translation.xz(), 2.6)
                    .is_some_and(|vehicle| {
                        fleet.reachable(vehicle.id, player.translation.xz(), &obstacles)
                    }))
            && let Some((label, detail)) = fleet.hint(player.translation.xz(), *lang)
        {
            next.label = label;
            next.detail = detail;
            hint.set_if_neq(next);
            return;
        }
        let (label, detail) =
            match target {
                InteractionTarget::Npc(npc) => {
                    next.label = npc.label;
                    next.detail = npc.detail;
                    hint.set_if_neq(next);
                    return;
                }
                InteractionTarget::Door(door) => {
                    door_prompt.0 = Some(door);
                    if obstacles.doors().is_barricaded(door.id) {
                        (
                            tr(*lang, "已封門", "Barricaded"),
                            tr(*lang, "背包可拆除封門 · B", "Remove barricade in Bag · B"),
                        )
                    } else {
                        (
                            tr(
                                *lang,
                                if door.open { "關門" } else { "開門" },
                                if door.open { "Close door" } else { "Open door" },
                            ),
                            tr(*lang, "建築入口 · E 互動", "Entrance · E to interact"),
                        )
                    }
                }
                InteractionTarget::Container(c) if c.id == HOME_TAP_ID => (
                    tr(*lang, "裝水", "Fill water"),
                    tr(*lang, "避難所飲水設備", "Shelter water fixture"),
                ),
                InteractionTarget::Container(c) => (
                    if progress.loot.iter().any(|(id, stash)| {
                        id == &c.id && stash.stacks().iter().all(|(_, n)| *n == 0)
                    }) {
                        tr(*lang, "已搜空", "Empty")
                    } else if progress.searched.contains(&c.id) {
                        tr(*lang, "查看", "Inspect")
                    } else {
                        tr(*lang, "搜尋", "Search")
                    },
                    tr(*lang, c.label_zh, c.label_en),
                ),
                InteractionTarget::Trade(spot) => (
                    tr(*lang, "交易", "Barter"),
                    crate::survival::TRADE_SPOTS[spot].name(*lang),
                ),
                InteractionTarget::Shelter => (
                    tr(*lang, "避難所", "Shelter"),
                    tr(*lang, "你已回到家中", "You are back at home"),
                ),
                InteractionTarget::None => (
                    tr(*lang, "互動", "Interact"),
                    tr(*lang, "走近門口或物資", "Approach an entrance or supplies"),
                ),
            };
        next.label = label.into();
        next.detail = detail.into();
        if let Some(controls) = controls.as_deref() {
            next.detail = next
                .detail
                .replace(
                    " · E",
                    &format!(
                        " · {}",
                        controls.key_label(crate::input::ControlAction::Interact)
                    ),
                )
                .replace(
                    " · B",
                    &format!(
                        " · {}",
                        controls.key_label(crate::input::ControlAction::Barricade)
                    ),
                );
        }
    }
    hint.set_if_neq(next);
}

fn roll_loot(id: &str, kind: &str, minute: f32) -> Stash {
    // the offerings and stock of the walk-in landmarks are set, not rolled
    if let Some(items) = crate::map::temple::fixed_loot(id)
        .or_else(|| crate::map::landmarks::fixed_loot(id))
        .or_else(|| crate::map::huaxi::fixed_loot(id))
    {
        let mut stock = Stash::default();
        for (key, n) in items {
            stock.add(key, *n);
        }
        return stock;
    }
    if id == "start" {
        let mut stock = Stash::default();
        for (key, n) in [
            ("knife", 1),
            ("water", 1),
            ("plank", 2),
            ("hammer", 1),
            ("bandage", 1),
            ("rice", 1),
        ] {
            stock.add(key, n);
        }
        return stock;
    }
    if id.starts_with("rb") {
        return Stash::default();
    }
    let mut seed = id_hash(id).wrapping_add(20_261_024);
    let mut stock = roll_loot_with(kind, minute, &mut seed);
    // The outbreak's antiviral is an independent roll, so the Web table
    // streams (and their verified fixtures) stay exactly as they were.
    if crate::outbreak::antiviral_in_container(id, kind) {
        stock.add("antiviral", 1);
    }
    stock
}

/// `main.ts` rollLoot + spoilRolled, using the native container's stable stream.
fn roll_loot_with(kind: &str, minute: f32, seed: &mut u32) -> Stash {
    let table = LOOT
        .iter()
        .find(|table| table.kind == kind)
        .or_else(|| LOOT.iter().find(|table| table.kind == "home"))
        .expect("the original catalog contains home loot");
    let mut stack = Stash::default();
    let count = 1 + (next(seed) * 3.0) as usize;
    let total: f64 = table
        .entries
        .iter()
        .map(|entry| f64::from(entry.weight))
        .sum();
    for _ in 0..count {
        let mut choice = next(seed) * total;
        for entry in table.entries {
            choice -= f64::from(entry.weight);
            if choice <= 0.0 {
                stack.add(entry.item, 1 + (next(seed) * f64::from(entry.max)) as u32);
                break;
            }
        }
    }
    if kind == "armory" {
        if ["t75p", "t65k2", "t93", "huntsg"]
            .iter()
            .all(|id| stack.count(id) == 0)
        {
            stack.add("t75p", 1);
        }
        for (gun, ammo, count) in [
            ("t75p", "a9", 12),
            ("t65k2", "a556n", 30),
            ("t93", "a762n", 10),
            ("huntsg", "a12", 4),
        ] {
            if stack.count(gun) > 0 && stack.count(ammo) == 0 {
                stack.add(ammo, count);
            }
        }
    }
    if minute >= (POWER_OFF + 1440) as f32 {
        let fresh: Vec<_> = stack
            .stacks()
            .iter()
            .filter(|(id, _)| item(id).is_some_and(|definition| definition.perish))
            .cloned()
            .collect();
        for (id, count) in fresh {
            stack.take(&id, count);
            if next(seed) < 0.75 {
                stack.add("rotten", count.min(2));
            }
        }
        stack.remove_empty();
    }
    stack
}

#[derive(Debug, PartialEq, Eq)]
enum TapError {
    TooFar,
    WaterOff,
    Cooldown,
    BagFull,
}

impl TapError {
    fn message(&self, lang: Language) -> &'static str {
        match self {
            Self::BagFull => tr(
                lang,
                "背包太重，先騰出一瓶水的空間。",
                "Your bag is full. Make room for one bottle of water.",
            ),
            Self::TooFar => tr(
                lang,
                "請走近避難所的藍色飲水設備。",
                "Move closer to the blue water fixture in your shelter.",
            ),
            Self::WaterOff => tr(
                lang,
                "水龍頭只滴了幾滴，已經停水。",
                "The tap only drips. The water supply is off.",
            ),
            Self::Cooldown => tr(
                lang,
                "這裡剛裝過水，過一陣子再來。",
                "You just filled water here. Come back later.",
            ),
        }
    }
}

fn fill_water(
    pos: Vec2,
    catalog: &WorldCatalog,
    progress: &mut ScavengeState,
    inventory: &mut Inventory,
    minute: f32,
    water: bool,
    obstacles: Option<&Obstacles>,
) -> Result<(), TapError> {
    let fixture = nearest_container(pos, catalog, progress, obstacles, None)
        .filter(|container| container.id == HOME_TAP_ID)
        .ok_or(TapError::TooFar)?;
    if !water {
        return Err(TapError::WaterOff);
    }
    if pickable_count(inventory, "water", 1) == 0 {
        return Err(TapError::BagFull);
    }
    if let Some((_, next)) = progress.taps.iter_mut().find(|(id, _)| id == &fixture.id) {
        // The web comparison is strictly >, not >=.
        if minute <= *next {
            return Err(TapError::Cooldown);
        }
        *next = minute + 90.0;
    } else {
        progress.taps.push((fixture.id.clone(), minute + 90.0));
    }
    let index = progress
        .loot
        .iter()
        .position(|(id, _)| id == &fixture.id)
        .unwrap_or_else(|| {
            progress.loot.push((fixture.id.clone(), Stash::default()));
            progress.loot.len() - 1
        });
    progress.loot[index].1.add("water", 1);
    loot_container(&fixture, progress, inventory, false, minute);
    Ok(())
}

/// Stock preview and first search share one deterministic rule. Once a record
/// exists, even an empty record is authoritative and can never be rolled again.
pub(crate) fn preview_container_loot(
    id: &str,
    kind: &str,
    minute: f32,
    progress: &ScavengeState,
) -> Stash {
    preview_loot_at(id, kind, minute, progress, is_night(f64::from(minute)))
}

fn preview_loot_at(
    id: &str,
    kind: &str,
    minute: f32,
    progress: &ScavengeState,
    night: bool,
) -> Stash {
    if let Some((_, stock)) = progress.loot.iter().find(|(key, _)| key == id) {
        return stock.clone();
    }
    if progress.searched.iter().any(|key| key == id) {
        return Stash::default();
    }
    let mut stock = if id == HOME_TAP_ID {
        Stash::default()
    } else {
        roll_loot(id, kind, minute)
    };
    let hash = id_hash(id);
    if id != HOME_TAP_ID
        && night
        && !progress.night_seen.iter().any(|key| key == id)
        && hash.is_multiple_of(3)
    {
        stock.add(
            ["cig", "battery", "can", "rice", "pill"][(hash % 5) as usize],
            1,
        );
    }
    stock
}

fn apply_scavenge_bonus(id: &str, stock: &mut Stash, scavenge: u8) {
    if scavenge == 0 || id == HOME_TAP_ID {
        return;
    }
    const BONUS: [&str; 7] = ["bandage", "water", "can", "battery", "pill", "snack", "cig"];
    let hash = id_hash(id);
    if (scavenge == 1 && hash.is_multiple_of(2)) || scavenge >= 2 {
        stock.add(BONUS[(hash % BONUS.len() as u32) as usize], 1);
    }
    if scavenge >= 2 && hash.is_multiple_of(3) {
        stock.add(BONUS[((hash / 3) % BONUS.len() as u32) as usize], 1);
    }
}

fn apply_tactical_gear_bonus(id: &str, kind: &str, stock: &mut Stash) {
    if id == HOME_TAP_ID
        || id == "start"
        || id.starts_with("rb")
        || crate::map::temple::fixed_loot(id).is_some()
        || crate::map::landmarks::fixed_loot(id).is_some()
        || crate::map::huaxi::fixed_loot(id).is_some()
    {
        return;
    }
    let hash = id_hash(id);
    match kind {
        "armory" => {
            let pick = [
                ("xt112", "a556n", 30),
                ("t77", "a9", 24),
                ("mp5", "a9", 24),
                ("m870", "a12", 6),
                ("t108", "a762n", 8),
                ("rochelm", "", 0),
                ("rocvest", "", 0),
            ][(hash as usize) % 7];
            if stock.count(pick.0) == 0 {
                stock.add(pick.0, 1);
            }
            if !pick.1.is_empty() && stock.count(pick.1) < pick.2 {
                stock.add(pick.1, pick.2 - stock.count(pick.1));
            }
        }
        "police" => {
            let pick = [
                ("glock19", "a9", 15),
                ("m870", "a12", 6),
                ("mp5", "a9", 20),
                ("pvest", "", 0),
                ("baton", "", 0),
            ][(hash as usize) % 5];
            if stock.count(pick.0) == 0 {
                stock.add(pick.0, 1);
            }
            if !pick.1.is_empty() && stock.count(pick.1) < pick.2 {
                stock.add(pick.1, pick.2 - stock.count(pick.1));
            }
        }
        "hardware" if hash.is_multiple_of(3) => {
            let gear = ["fireaxe", "crowbar", "wrench", "machete"][(hash as usize / 3) % 4];
            if stock.count(gear) == 0 {
                stock.add(gear, 1);
            }
        }
        "wardrobe" if hash.is_multiple_of(4) => {
            let gear = ["mhelmet", "tknife", "pvest"][(hash as usize / 4) % 3];
            if stock.count(gear) == 0 {
                stock.add(gear, 1);
            }
        }
        _ => {}
    }
}

fn search_container(
    c: &Container,
    progress: &mut ScavengeState,
    night: bool,
    minute: f32,
) -> usize {
    search_container_with_skill(c, progress, night, minute, 0)
}

fn search_container_with_skill(
    c: &Container,
    progress: &mut ScavengeState,
    night: bool,
    minute: f32,
    scavenge: u8,
) -> usize {
    let first_time = !progress.searched.iter().any(|key| key == &c.id);
    let index = progress
        .loot
        .iter()
        .position(|(id, _)| id == &c.id)
        .unwrap_or_else(|| {
            let mut stock = preview_loot_at(&c.id, c.kind, minute, progress, night);
            if first_time {
                apply_tactical_gear_bonus(&c.id, c.kind, &mut stock);
                apply_scavenge_bonus(&c.id, &mut stock, scavenge);
            }
            progress.loot.push((c.id.clone(), stock));
            progress.loot.len() - 1
        });
    if !progress.night_seen.contains(&c.id) {
        progress.night_seen.push(c.id.clone());
    }
    if first_time {
        progress.searched.push(c.id.clone());
    }
    index
}

/// Whole units only; a nearly-full bag can take part of a stack. Accumulating
/// weights as f64 prevents rounding from offering a button that then takes zero.
pub fn pickable_count(inventory: &Inventory, id: &str, available: u32) -> u32 {
    let Some(definition) = item(id) else { return 0 };
    let carried: f64 = inventory
        .stacks()
        .iter()
        .map(|(key, n)| item(key).map_or(0.0, |def| f64::from(def.weight) * f64::from(*n)))
        .sum();
    let remaining = (f64::from(LOOT_CAPACITY_KG) - carried + 0.000_01).max(0.0);
    if definition.weight <= 0.0 {
        available
    } else {
        available.min((remaining / f64::from(definition.weight)).floor() as u32)
    }
}

pub(crate) fn transfer_loot(stock: &mut Stash, inventory: &mut Inventory, take: &LootTake) -> u32 {
    let requested: Vec<(String, u32)> = match take {
        LootTake::One(id) => vec![(id.clone(), 1.min(stock.count(id)))],
        LootTake::Stack(id) => vec![(id.clone(), stock.count(id))],
        LootTake::All => stock.stacks().to_vec(),
    };
    let mut moved: u32 = 0;
    for (id, count) in requested {
        let count = pickable_count(inventory, &id, count);
        if count > 0 && stock.take(&id, count) {
            inventory.add(&id, count);
            moved = moved.saturating_add(count);
        }
    }
    stock.remove_empty();
    moved
}

fn loot_container(
    c: &Container,
    progress: &mut ScavengeState,
    inventory: &mut Inventory,
    night: bool,
    minute: f32,
) -> u32 {
    let index = search_container(c, progress, night, minute);
    transfer_loot(&mut progress.loot[index].1, inventory, &LootTake::All)
}

fn apply_actions(
    mut actions: MessageReader<WorldAction>,
    flow: Res<State<GameFlow>>,
    pause: Res<PauseOpen>,
    catalog: Res<WorldCatalog>,
    player: Query<&Transform, With<Player>>,
    enemies: Query<&Enemy>,
    states: (
        ResMut<Campaign>,
        ResMut<ScavengeState>,
        ResMut<Inventory>,
        ResMut<Shelter>,
        ResMut<PlayerNeeds>,
        ResMut<GameState>,
        ResMut<ScavengeSession>,
    ),
    mut prompt: ResMut<MoralPrompt>,
    mut notice: ResMut<WorldNotice>,
    mut panels: MessageWriter<OpenPanel>,
    mut sound: MessageWriter<SfxEvent>,
    lang: Res<Language>,
    selected: Res<SelectedRole>,
    env: Res<ShelterEnvironment>,
    obstacles: Res<Obstacles>,
    nearby: (
        Query<&Transform, With<crate::human::Civilian>>,
        Option<Res<crate::vehicles::VehicleFleet>>,
        Option<ResMut<Messages<crate::vehicles::VehicleAction>>>,
        Res<crate::dialogue::NpcSpots>,
        MessageWriter<crate::dialogue::TalkTo>,
        Option<Res<crate::upstairs::Upstairs>>,
        MessageWriter<crate::war::ThrowGrenade>,
        Option<ResMut<Messages<ItemConsumed>>>,
    ),
) {
    let (
        civilians,
        vehicle_state,
        mut vehicle_actions,
        npc_spots,
        mut talk_to,
        upstairs,
        mut grenades,
        mut consumed,
    ) = nearby;
    let (mut campaign, mut progress, mut inventory, mut shelter, mut needs, mut game, mut session) =
        states;
    if flow.get() != &GameFlow::Playing || pause.0 || game.hp <= 0.0 || game.over {
        actions.clear();
        return;
    }
    let Ok(transform) = player.single() else {
        actions.clear();
        return;
    };
    let pos = transform.translation.xz();
    let night = is_night(f64::from(campaign.game_min));
    for action in actions.read() {
        match action {
            WorldAction::Barricade => {}
            WorldAction::TakeLoot { container, take } => {
                if prompt.0.is_some()
                    || session
                        .target
                        .as_ref()
                        .is_none_or(|target| target.id != *container)
                {
                    continue;
                }
                let up = upstairs.as_deref();
                let Some(c) = container_by_id(container, &catalog, &progress, up) else {
                    continue;
                };
                if c.id == HOME_TAP_ID || !container_reachable(pos, &c, &obstacles, up) {
                    session.reachable = false;
                    notice.text = tr(
                        *lang,
                        "物資已不在伸手可及的地方，請靠近並保持通道暢通。",
                        "Supplies are out of reach. Move closer and keep the path clear.",
                    )
                    .into();
                    continue;
                }
                let Some((_, stock)) = progress.loot.iter_mut().find(|(id, _)| id == container)
                else {
                    continue;
                };
                let moved = transfer_loot(stock, &mut inventory, take);
                let left: u32 = stock.stacks().iter().map(|(_, n)| *n).sum();
                notice.text = if moved > 0 {
                    sound.write(SfxEvent::Pickup);
                    format!(
                        "{} {moved} · {} {left}",
                        tr(*lang, "已拿取", "Taken"),
                        tr(*lang, "留下", "Left")
                    )
                } else if left == 0 {
                    tr(*lang, "這裡已經搜刮一空。", "This container is empty.").into()
                } else {
                    tr(
                        *lang,
                        "背包已達 15 kg 上限，物資留在原處。",
                        "The bag cannot carry more (15 kg limit). Supplies stay here.",
                    )
                    .into()
                };
                println!(
                    "DTLOOT take id={container} moved={moved} left={left} weight={:.3}",
                    inventory.weight()
                );
            }
            WorldAction::FillWater => {
                notice.text = match fill_water(
                    pos,
                    &catalog,
                    &mut progress,
                    &mut inventory,
                    campaign.game_min,
                    env.water,
                    Some(&obstacles),
                ) {
                    Ok(()) => {
                        sound.write(SfxEvent::Water);
                        tr(
                            *lang,
                            "裝滿了一瓶飲用水。",
                            "Filled a bottle of drinking water.",
                        )
                        .into()
                    }
                    Err(error) => error.message(*lang).into(),
                };
            }
            WorldAction::Interact => {
                if prompt.0.is_some() {
                    continue;
                }
                let driving = vehicle_state
                    .as_deref()
                    .is_some_and(|fleet| fleet.current.is_some());
                let target = if driving {
                    InteractionTarget::None
                } else {
                    interaction_target(
                        pos,
                        &catalog,
                        &progress,
                        &shelter,
                        &obstacles,
                        &npc_spots,
                        upstairs.as_deref(),
                    )
                };
                if let Some(fleet) = vehicle_state.as_deref()
                    && (driving
                        || (matches!(target, InteractionTarget::None | InteractionTarget::Shelter)
                            && fleet.nearest(pos, 2.6).is_some_and(|vehicle| {
                                fleet.reachable(vehicle.id, pos, &obstacles)
                            })))
                    && let Some(actions) = vehicle_actions.as_deref_mut()
                {
                    actions.write(crate::vehicles::VehicleAction::Interact);
                    continue;
                }
                if let InteractionTarget::Npc(spot) = &target {
                    talk_to.write(crate::dialogue::TalkTo(spot.key));
                    continue;
                }
                if let InteractionTarget::Trade(_) = target {
                    panels.write(OpenPanel(PanelKind::Trade));
                    continue;
                }
                if let InteractionTarget::Door(target) = target {
                    if obstacles.doors().is_barricaded(target.id) {
                        notice.text = tr(*lang, "入口已用木板封住。打開背包選擇拆除封門，或按 B。", "The entrance is barricaded. Open Bag and remove the barricade, or press B.").into();
                        continue;
                    }
                    let door = world().blds[target.id as usize].door.unwrap();
                    let occupants = std::iter::once((pos, crate::player::PLAYER_RADIUS))
                        .chain(
                            enemies
                                .iter()
                                .filter(|e| e.0.alive())
                                .map(|e| (e.0.pos, 0.4)),
                        )
                        .chain(civilians.iter().map(|c| (c.translation.xz(), 0.35)));
                    if target.open && !crate::doors::can_close(door, occupants) {
                        notice.text = tr(
                            *lang,
                            "門口有人，先退開再關門。",
                            "The doorway is occupied. Step away before closing it.",
                        )
                        .into();
                    } else {
                        obstacles.doors().set_open(target.id, !target.open);
                        progress.closed_doors = obstacles.doors().closed_ids();
                        notice.text = tr(
                            *lang,
                            if target.open {
                                "關上了門。"
                            } else {
                                "打開了門。"
                            },
                            if target.open {
                                "Door closed."
                            } else {
                                "Door opened."
                            },
                        )
                        .into();
                        sound.write(SfxEvent::Door {
                            open: !target.open,
                            dist: target.distance,
                        });
                    }
                    continue;
                }
                if let InteractionTarget::Container(c) = target {
                    if c.id == HOME_TAP_ID {
                        notice.text = match fill_water(
                            pos,
                            &catalog,
                            &mut progress,
                            &mut inventory,
                            campaign.game_min,
                            env.water,
                            Some(&obstacles),
                        ) {
                            Ok(()) => {
                                sound.write(SfxEvent::Water);
                                tr(
                                    *lang,
                                    "裝滿了一瓶飲用水。",
                                    "Filled a bottle of drinking water.",
                                )
                                .into()
                            }
                            Err(error) => error.message(*lang).into(),
                        };
                        continue;
                    }
                    if c.cabinet
                        && id_hash(&cabinet_owner(&c.id)).is_multiple_of(5)
                        && !progress.asked.contains(&cabinet_owner(&c.id))
                    {
                        prompt.0 = Some(c.id);
                        continue;
                    }
                    let index = search_container_with_skill(
                        &c,
                        &mut progress,
                        night,
                        campaign.game_min,
                        selected.role().skills.scavenge,
                    );
                    println!(
                        "DTLOOT open id={} stacks={}",
                        c.id,
                        progress.loot[index].1.stacks().len()
                    );
                    session.target = Some(c.target());
                    session.reachable = true;
                    notice.text.clear();
                    panels.write(OpenPanel(PanelKind::Scavenge));
                    sound.write(SfxEvent::Rummage);
                } else if matches!(target, InteractionTarget::Shelter) {
                    panels.write(OpenPanel(PanelKind::Shelter));
                } else {
                    notice.text = tr(
                        *lang,
                        "走近門口、屋內櫥櫃、遺留物或交易點再互動。",
                        "Move closer to an entrance, cabinet, dropped supplies or trader.",
                    )
                    .into();
                }
            }
            WorldAction::Moral(choice) => {
                let Some(id) = prompt.0.as_ref() else {
                    continue;
                };
                let Some(c) = catalog.containers.iter().find(|c| &c.id == id) else {
                    prompt.0 = None;
                    continue;
                };
                if !container_reachable(pos, c, &obstacles, None) {
                    prompt.0 = None;
                    continue;
                }
                match shelter.moral(*choice, &mut inventory, *lang) {
                    Ok(message) => {
                        let owner = cabinet_owner(&c.id);
                        if !progress.asked.contains(&owner) {
                            progress.asked.push(owner);
                        }
                        notice.text = message;
                        if *choice == MoralChoice::Take {
                            let index = search_container_with_skill(
                                c,
                                &mut progress,
                                night,
                                campaign.game_min,
                                selected.role().skills.scavenge,
                            );
                            println!(
                                "DTLOOT open id={} stacks={}",
                                c.id,
                                progress.loot[index].1.stacks().len()
                            );
                            session.target = Some(c.target());
                            session.reachable = true;
                            panels.write(OpenPanel(PanelKind::Scavenge));
                            sound.write(SfxEvent::Rummage);
                        } else {
                            sound.write(SfxEvent::Ui { confirm: true });
                        }
                        prompt.0 = None;
                    }
                    Err(error) => notice.text = error.message(*lang).into(),
                }
            }
            WorldAction::Use(id) if id == "grenade" || id == "oldgrenade" => {
                if vehicle_state
                    .as_deref()
                    .is_some_and(|fleet| fleet.current.is_some())
                {
                    notice.text = tr(
                        *lang,
                        "駕駛載具中無法投擲手榴彈。",
                        "Cannot throw grenades while driving.",
                    )
                    .into();
                    continue;
                }
                // v24.20 thrown the way the player faces
                grenades.write(crate::war::ThrowGrenade(id.clone()));
            }
            WorldAction::Use(id) if id == "jpradio" => {
                // v24.4 the field radio opens its own card (three kinds of support)
                if inventory.count("jpradio") > 0 {
                    talk_to.write(crate::dialogue::TalkTo(crate::dialogue::NpcKey::Radio));
                }
            }
            WorldAction::Use(id) => {
                if matches!(id.as_str(), "gas" | "patch" | "carbat" | "hose") {
                    if let Some(fleet) = vehicle_state.as_deref()
                        && let Some(vehicle) = fleet.current().or_else(|| fleet.nearest(pos, 2.6))
                        && let Some(actions) = vehicle_actions.as_deref_mut()
                    {
                        actions.write(crate::vehicles::VehicleAction::UseItem {
                            vehicle: vehicle.id,
                            item: id.clone(),
                        });
                    } else {
                        notice.text = tr(
                            *lang,
                            "走近載具後使用這項物資。",
                            "Approach a vehicle to use this supply.",
                        )
                        .into();
                    }
                    continue;
                }
                let mut vitals = Vitals {
                    hp: game.hp,
                    hunger: needs.hunger,
                    thirst: needs.thirst,
                    fatigue: needs.fatigue,
                    bleeding: game.bleed,
                };
                let risk = next(&mut progress.weather.seed) as f32;
                let medic = 1.0 + 0.5 * f32::from(selected.role().skills.medic);
                match inventory.use_item(id, &mut vitals, medic, risk) {
                    Ok(result) => {
                        if matches!(result, UseResult::Consumed { .. })
                            && let Some(consumed) = consumed.as_deref_mut()
                        {
                            consumed.write(ItemConsumed(id.clone()));
                        }
                        sound.write(use_sound(id, &result));
                        game.hp = vitals.hp;
                        game.bleed = vitals.bleeding;
                        needs.hunger = vitals.hunger;
                        needs.thirst = vitals.thirst;
                        needs.fatigue = vitals.fatigue;
                        notice.text = match result {
                            UseResult::Cooked(out) => format!(
                                "{} {}",
                                tr(*lang, "煮好了：", "Cooked:"),
                                item(out).unwrap().name(*lang)
                            ),
                            UseResult::Equipped(on) => tr(
                                *lang,
                                if on { "已裝備。" } else { "已收起。" },
                                if on { "Equipped." } else { "Unequipped." },
                            )
                            .into(),
                            UseResult::Unloaded { count, .. } => {
                                format!("{} {count}", tr(*lang, "已卸出子彈：", "Rounds unloaded:"))
                            }
                            UseResult::Consumed { upset: true } => tr(
                                *lang,
                                "吃壞肚子，失去體力和水分。",
                                "An upset stomach costs health and water.",
                            )
                            .into(),
                            UseResult::Consumed { upset: false } => {
                                tr(*lang, "已使用。", "Used.").into()
                            }
                        };
                    }
                    Err(error) => notice.text = error.message(*lang).into(),
                }
            }
            WorldAction::Sleep => {
                if campaign.sleeping {
                    campaign.sleeping = false;
                    notice.text = tr(*lang, "你醒了。", "You wake up.").into();
                } else if world().live_bld_at(pos).is_none() {
                    notice.text =
                        tr(*lang, "只能在室內睡覺。", "You can only sleep indoors.").into();
                } else if danger_near(pos, &enemies, night) {
                    notice.text = tr(
                        *lang,
                        "附近有封鎖武裝或感染者，現在睡太危險。",
                        "Militia or infected nearby. Too dangerous to sleep.",
                    )
                    .into();
                } else if needs.fatigue < 20.0 {
                    notice.text = tr(*lang, "你還不累。", "You are not tired yet.").into();
                } else {
                    campaign.sleeping = true;
                    notice.text = tr(
                        *lang,
                        "你閉上眼睛，時間快轉 20 倍。",
                        "You close your eyes. Time advances at 20x.",
                    )
                    .into();
                }
            }
            WorldAction::Speed(speed) => {
                if [1, 3, 20].contains(speed) {
                    campaign.sleeping = false;
                    if *speed > 1
                        && let Some(message) = crate::outbreak::siege::shelter_night_warning(
                            &shelter, &obstacles, pos, night, *lang,
                        )
                    {
                        campaign.speed = 1;
                        notice.text = message.into();
                        continue;
                    }
                    campaign.speed = if danger_near(pos, &enemies, night) {
                        1
                    } else {
                        *speed
                    };
                }
            }
        }
    }
}

/// Called only after inventory mutation succeeds. Empty/invalid uses remain
/// silent, and ammunition handling does not pretend the game has magazines.
fn use_sound(id: &str, result: &UseResult) -> SfxEvent {
    match result {
        UseResult::Cooked(_) => SfxEvent::Cook,
        UseResult::Equipped(_) => SfxEvent::Equip,
        UseResult::Unloaded { .. } => SfxEvent::Reload,
        UseResult::Consumed { .. } => match item(id).map(|d| d.kind) {
            Some(crate::inventory::ItemKind::Med) => SfxEvent::Heal,
            kind => SfxEvent::Consume {
                drink: kind == Some(crate::inventory::ItemKind::Drink),
            },
        },
    }
}

fn regen_rate(needs: &PlayerNeeds, bleeding: bool) -> f32 {
    if bleeding || needs.hunger <= 50.0 || needs.thirst <= 50.0 {
        0.0
    } else if needs.hunger >= 80.0 && needs.thirst >= 80.0 {
        18.0
    } else {
        6.0
    }
}

fn weather_before_dawn(
    time: Res<Time>,
    flow: Res<State<GameFlow>>,
    pause: Res<PauseOpen>,
    frame: Res<FrameProgress>,
    campaign: Res<Campaign>,
    mut progress: ResMut<ScavengeState>,
    mut env: ResMut<ShelterEnvironment>,
    mut notice: ResMut<WorldNotice>,
    lang: Res<Language>,
) {
    if flow.get() != &GameFlow::Playing || pause.0 {
        return;
    }
    let minute = campaign.game_min;
    let gm = ((minute - frame.minute.unwrap_or(minute)) / 60.0).max(0.0);
    let ScavengeState { weather, loot, .. } = &mut *progress;
    if minute >= weather.next && minute >= weather.until {
        let storm = (13.0..19.0).contains(&(minute / 60.0 % 24.0));
        weather.intensity = if storm {
            0.82 + next(&mut weather.seed) as f32 * 0.18
        } else {
            0.3 + next(&mut weather.seed) as f32 * 0.25
        };
        weather.until = minute
            + 60.0
                * if storm {
                    1.0 + next(&mut weather.seed) as f32 * 1.5
                } else {
                    2.0 + next(&mut weather.seed) as f32 * 4.0
                };
        weather.next = weather.until + 60.0 * (8.0 + next(&mut weather.seed) as f32 * 28.0);
        notice.text = tr(
            *lang,
            "台北下起雨，集雨設施會收集雨水。",
            "Rain begins in Taipei. Rain collectors will gather water.",
        )
        .into();
        for bucket_id in ["rb0", "rb1", "rb2"] {
            if let Some((_, stock)) = loot.iter_mut().find(|(id, _)| id == bucket_id) {
                if stock.count("water") < 2 {
                    stock.add("water", 1);
                }
            } else {
                let mut stock = Stash::default();
                stock.add("water", 1);
                loot.push((bucket_id.into(), stock));
            }
        }
    }
    let raining = minute < weather.until;
    weather.amount += ((if raining { weather.intensity } else { 0.0 }) - weather.amount)
        * (time.delta_secs() * 0.5).min(1.0);
    weather.wet = (weather.wet
        + if raining {
            gm * 1.5 * (0.4 + 0.6 * weather.intensity)
        } else {
            -gm * 0.25
        })
    .clamp(0.0, 1.0);
    env.raining = weather.amount > 0.2;
    if minute >= POWER_OFF as f32 {
        env.power = false;
    }
    if minute >= WATER_OFF as f32 {
        env.water = false;
    }
}

fn tick_needs_weather(
    flow: Res<State<GameFlow>>,
    pause: Res<PauseOpen>,
    mut frame: ResMut<FrameProgress>,
    mut campaign: ResMut<Campaign>,
    mut needs: ResMut<PlayerNeeds>,
    selected: Res<SelectedRole>,
    mut game: ResMut<GameState>,
    mut shelter: ResMut<Shelter>,
    mut inventory: ResMut<Inventory>,
    mut notice: ResMut<WorldNotice>,
    mut died: MessageWriter<PlayerDied>,
    lang: Res<Language>,
) {
    if flow.get() != &GameFlow::Playing || pause.0 || game.over {
        return;
    }
    let minute = campaign.game_min;
    let previous = frame.minute.replace(minute).unwrap_or(minute);
    let gm = ((minute - previous) / 60.0).max(0.0);
    let iron_mul = (1.0 - 0.12 * f32::from(selected.role().skills.iron_will)).clamp(0.7, 1.0);
    needs.hunger = (needs.hunger - gm * 2.2 * iron_mul).clamp(0.0, 100.0);
    needs.thirst = (needs.thirst - gm * 3.2 * iron_mul).clamp(0.0, 100.0);
    needs.fatigue = (needs.fatigue
        + if campaign.sleeping {
            -gm * 14.0 * selected.role().skills.rest
        } else {
            gm * 2.6 * iron_mul
        })
    .clamp(0.0, 100.0);
    if campaign.sleeping && needs.fatigue <= 0.0 {
        campaign.sleeping = false;
        notice.text = tr(*lang, "你醒了。", "You wake up.").into();
    }
    if needs.hunger <= 0.0 || needs.thirst <= 0.0 {
        game.hp -= gm * 8.0;
    }
    game.hp = (game.hp + gm * regen_rate(&needs, game.bleed)).min(100.0);
    if game.hp <= 0.0 {
        game.hp = 0.0;
        game.over = true;
        died.write(PlayerDied);
    }
    if shelter.day != frame.day {
        frame.day = shelter.day;
        if minute >= (POWER_OFF + 1440) as f32 {
            let spoiled = inventory.spoil() + shelter.stash.spoil();
            if spoiled > 0 {
                notice.text = format!(
                    "{} {spoiled}",
                    tr(
                        *lang,
                        "停電後新鮮食物腐壞：",
                        "Fresh food spoiled after the blackout:"
                    )
                );
            }
        }
    }
}

#[derive(Component)]
pub(crate) struct DistrictGuard;

pub(crate) fn stream_district_guards(
    mut commands: Commands,
    flow: Res<State<GameFlow>>,
    player: Query<&Transform, With<Player>>,
    progress: Res<ScavengeState>,
    guards: Query<(Entity, &Enemy), With<DistrictGuard>>,
    mut health: Local<std::collections::HashMap<u32, f32>>,
    mut loaded: MessageReader<LoadCompleted>,
    mut started: MessageReader<crate::game_flow::StartGame>,
) {
    let reset = loaded.read().count() + started.read().count() > 0;
    if reset {
        health.clear();
    }
    if *flow.get() != GameFlow::Playing {
        return;
    }
    let Ok(player) = player.single() else { return };
    let here = player.translation.xz();
    let posts = &crate::map::districts::atlas().posts;
    let mut live = HashSet::new();
    for (entity, enemy) in &guards {
        let id = enemy.0.id;
        let home = posts[(id - crate::map::districts::FIRST_ID) as usize].at;
        if here.distance_squared(home) > 220.0_f32.powi(2)
            && here.distance_squared(enemy.0.pos) > 220.0_f32.powi(2)
        {
            if enemy.0.hp > 0.0 {
                health.insert(id, enemy.0.hp);
            }
            commands.entity(entity).despawn();
        } else {
            live.insert(id);
        }
    }
    for post in posts {
        if !live.contains(&post.id)
            && !progress.dead.contains(&post.id)
            && here.distance_squared(post.at) < 170.0_f32.powi(2)
        {
            let mut soldier =
                combat::soldier::Soldier::new(post.id, EnemyKind::Garrison, post.at, vec![post.at]);
            if let Some(hp) = health.remove(&post.id) {
                soldier.hp = hp;
            }
            commands.spawn((
                DistrictGuard,
                Enemy(soldier),
                Transform::from_xyz(post.at.x, 0., post.at.y),
                Visibility::default(),
            ));
        }
    }
}

pub(crate) fn remember_deaths(
    mut died: MessageReader<EnemyDied>,
    mut progress: ResMut<ScavengeState>,
) {
    for death in died.read() {
        // The infected are a streamed population, not saved militia roster entries.
        if death.kind.is_infected() || progress.dead.contains(&death.id) {
            continue;
        }
        progress.dead.push(death.id);
        let id = format!("body:{}", death.id);
        let mut seed = id_hash(&id).wrapping_add(20_261_024);
        let mut items = crate::inventory::soldier_drop(death.id, &mut || next(&mut seed));
        if crate::outbreak::antiviral_on_militia(death.id) {
            items.add("antiviral", 1);
        }
        progress.loot.push((id.clone(), items));
        progress.drops.push((id.clone(), death.pos.xz().to_array()));
        progress.night_seen.push(id);
    }
}

fn update_environment(
    campaign: Res<Campaign>,
    shelter: Res<Shelter>,
    progress: Res<ScavengeState>,
    player: Query<&Transform, With<Player>>,
    mut combat: ResMut<CombatEnv>,
    mut ambience: ResMut<Ambience>,
) {
    let night = is_night(f64::from(campaign.game_min));
    combat.night = night;
    combat.rain = progress.weather.amount;
    ambience.rain = progress.weather.amount;
    ambience.night = night;
    if let Ok(p) = player.single() {
        ambience.indoor = world().live_bld_at(p.translation.xz()).is_some();
        ambience.home = shelter.at_home(p.translation.xz().to_array());
    }
}

fn update_evac(
    flow: Res<State<GameFlow>>,
    pause: Res<PauseOpen>,
    game: Res<GameState>,
    mut campaign: ResMut<Campaign>,
    mut sites: ResMut<EvacSites>,
    player: Query<&Transform, With<Player>>,
    mut completed: MessageWriter<EvacComplete>,
) {
    sites.heli_open =
        flow.get() == &GameFlow::Playing && evac_open(campaign.game_min, campaign.evac_taken);
    // Boat contact/informant progression is not yet native; its marker must not promise an available extraction.
    sites.boat_visible = false;
    if !sites.heli_open || pause.0 || game.over || game.hp <= 0.0 {
        return;
    }
    if let Ok(p) = player.single()
        && p.translation.xz().distance(sites.heli) < EvacSites::HELI_RADIUS
    {
        campaign.evac_taken = true;
        completed.write(EvacComplete {
            route: EvacRoute::Helicopter,
        });
    }
}

fn stream_loot(
    mut commands: Commands,
    catalog: Res<WorldCatalog>,
    progress: Res<ScavengeState>,
    art: Res<LootArt>,
    player: Query<&Transform, With<Player>>,
    markers: Query<(Entity, &LootMarker, &Transform)>,
) {
    let Ok(p) = player.single() else {
        return;
    };
    let pos = p.translation.xz();
    let mut visible: HashSet<String> = HashSet::new();
    for (entity, marker, tf) in &markers {
        if tf.translation.xz().distance(pos) > 75.0 {
            commands.entity(entity).despawn();
        } else {
            visible.insert(marker.0.clone());
            let empty = progress
                .loot
                .iter()
                .find(|(id, _)| id == &marker.0)
                .is_some_and(|(_, stock)| stock.stacks().iter().all(|(_, n)| *n == 0));
            commands.entity(entity).insert(MeshMaterial3d(
                if marker.0 == HOME_TAP_ID || marker.0.starts_with("rb") {
                    art.water.clone()
                } else if empty {
                    art.empty.clone()
                } else {
                    art.full.clone()
                },
            ));
        }
    }
    let mut spawn = |id: &str, q: Vec2| {
        if q.distance(pos) < 65.0 && !visible.contains(id) {
            commands.spawn((
                LootMarker(id.to_string()),
                Mesh3d(art.mesh.clone()),
                MeshMaterial3d(if id == HOME_TAP_ID || id.starts_with("rb") {
                    art.water.clone()
                } else if progress
                    .loot
                    .iter()
                    .find(|(key, _)| key == id)
                    .is_some_and(|(_, stock)| stock.stacks().iter().all(|(_, n)| *n == 0))
                {
                    art.empty.clone()
                } else {
                    art.full.clone()
                }),
                Transform::from_xyz(q.x, 0.325, q.y),
                Visibility::default(),
            ));
        }
    };
    for c in &catalog.containers {
        if !c.furnished {
            spawn(&c.id, c.pos);
        }
    }
    for (id, p) in &progress.drops {
        spawn(id, Vec2::from_array(*p));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closed_arcade_door_blocks_water_and_nearest_target_tracks_the_real_action() {
        let map = world();
        let obstacles = Obstacles::new(map.clone());
        let (id, door) = map
            .blds
            .iter()
            .filter(|b| b.arcade.is_some())
            .filter_map(|b| b.door.map(|d| (b.id, d)))
            .find(|(id, d)| {
                let outside = d.p + d.n * 0.6;
                let inside = d.p - d.n * 1.4;
                map.bld_at(outside).is_some_and(|b| b.id == *id)
                    && map.bld_at(inside).is_some_and(|b| b.id == *id)
                    && obstacles.los(outside, inside)
            })
            .expect("a recessed arcade entrance with a clear water-fixture ray");
        let fixture = door.p - door.n * 1.4;
        let pos = door.p + door.n * 0.6;
        let catalog = WorldCatalog {
            containers: vec![Container {
                id: HOME_TAP_ID.into(),
                pos: fixture,
                kind: "tap",
                cabinet: false,
                furnished: false,
                label_zh: "飲水設備",
                label_en: "Water fixture",
            }],
            patrols: vec![],
            home: fixture,
        };
        let mut progress = ScavengeState::default();
        let mut inventory = Inventory::default();
        let shelter = Shelter::default();
        obstacles.doors().set_open(id, false);
        assert!(
            matches!(interaction_target(pos, &catalog, &progress, &shelter, &obstacles, &crate::dialogue::NpcSpots::default(), None), InteractionTarget::Door(d) if d.id == id && !d.open)
        );
        assert_eq!(
            fill_water(
                pos,
                &catalog,
                &mut progress,
                &mut inventory,
                500.0,
                true,
                Some(&obstacles)
            ),
            Err(TapError::TooFar)
        );
        assert_eq!(inventory.count("water"), 0);
        obstacles.doors().set_open(id, true);
        let inside = door.p - door.n * 1.1;
        assert!(
            matches!(interaction_target(inside, &catalog, &progress, &shelter, &obstacles, &crate::dialogue::NpcSpots::default(), None), InteractionTarget::Container(c) if c.id == HOME_TAP_ID)
        );
        fill_water(
            inside,
            &catalog,
            &mut progress,
            &mut inventory,
            500.0,
            true,
            Some(&obstacles),
        )
        .unwrap();
        assert_eq!(inventory.count("water"), 1);
    }

    #[test]
    fn loading_before_dawn_restores_baseline_before_daily_spoilage() {
        use crate::game_flow::GameFlowPlugin;
        use crate::survival::{DawnTracker, ShelterPlugin};
        use bevy::{state::app::StatesPlugin, time::TimeUpdateStrategy};
        use std::time::Duration;

        // Use the actual plugin schedules without a window or renderer. The
        // resources/messages below stand in for presentation and input plugins.
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, StatesPlugin))
            .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs(1)))
            .init_resource::<Language>()
            .init_resource::<SelectedRole>()
            .init_resource::<GameState>()
            .init_resource::<CombatEnv>()
            .init_resource::<Ambience>()
            .init_resource::<GlobalAmbientLight>()
            .insert_resource(Obstacles::new(world().clone()))
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<StandardMaterial>>()
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<crate::input::PlayerInput>()
            .init_resource::<PauseOpen>()
            .init_resource::<UiModal>()
            .insert_resource(world().plan_evac())
            .add_message::<combat::ResetCombat>()
            .add_message::<PlayerDied>()
            .add_message::<EnemyDied>()
            .add_message::<ItemConsumed>()
            .add_message::<LoadCompleted>()
            .add_message::<OpenPanel>()
            .add_message::<crate::ui::TogglePause>()
            .add_message::<SfxEvent>()
            .add_message::<bevy::window::WindowFocused>()
            .add_message::<bevy::window::AppLifecycle>()
            .add_plugins((GameFlowPlugin, ShelterPlugin, WorldPlayPlugin));
        app.world_mut()
            .resource_mut::<Time<Virtual>>()
            .set_max_delta(Duration::from_secs(1));
        app.world_mut().spawn((Player, Transform::default()));
        app.update();

        // SavePlugin::restore finishes in Last. These are the restored values
        // and notification observed by the following frame's real schedules.
        let saved_minute = 4.0 * 1440.0 + 360.0 - 0.01;
        app.insert_resource(Campaign {
            game_min: saved_minute,
            ..default()
        });
        app.insert_resource(DawnTracker::from_minutes(saved_minute));
        app.world_mut().resource_mut::<Shelter>().day = 4;
        app.world_mut().resource_mut::<Inventory>().add("bento", 3);
        app.world_mut().resource_mut::<GameState>().over = false;
        app.world_mut()
            .resource_mut::<NextState<GameFlow>>()
            .set(GameFlow::Playing);
        app.world_mut().write_message(LoadCompleted);
        app.update();

        assert_eq!(app.world().resource::<Shelter>().day, 5);
        let inventory = app.world().resource::<Inventory>();
        assert_eq!(inventory.count("bento"), 1);
        assert_eq!(inventory.count("rotten"), 2);
        app.update();
        assert_eq!(app.world().resource::<Shelter>().day, 5);
        let inventory = app.world().resource::<Inventory>();
        assert_eq!(inventory.count("bento"), 1);
        assert_eq!(inventory.count("rotten"), 2);
    }

    #[test]
    fn tap_requires_nearby_fixture_running_water_and_saved_strict_cooldown() {
        let fixture = Container {
            id: HOME_TAP_ID.into(),
            pos: Vec2::ZERO,
            kind: "tap",
            cabinet: false,
            furnished: false,
            label_zh: "飲水設備",
            label_en: "Water fixture",
        };
        let catalog = WorldCatalog {
            containers: vec![fixture],
            patrols: Vec::new(),
            home: Vec2::ZERO,
        };
        let mut progress = ScavengeState::default();
        let mut inventory = Inventory::default();
        assert_eq!(
            fill_water(
                Vec2::new(3.0, 0.0),
                &catalog,
                &mut progress,
                &mut inventory,
                440.0,
                true,
                None,
            ),
            Err(TapError::TooFar)
        );
        assert_eq!(
            fill_water(
                Vec2::ZERO,
                &catalog,
                &mut progress,
                &mut inventory,
                440.0,
                false,
                None,
            ),
            Err(TapError::WaterOff)
        );
        fill_water(
            Vec2::ZERO,
            &catalog,
            &mut progress,
            &mut inventory,
            440.0,
            true,
            None,
        )
        .unwrap();
        assert_eq!(inventory.count("water"), 1);
        let bytes = serde_json::to_vec(&progress).unwrap();
        let mut loaded: ScavengeState = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            fill_water(
                Vec2::ZERO,
                &catalog,
                &mut loaded,
                &mut inventory,
                530.0,
                true,
                None,
            ),
            Err(TapError::Cooldown)
        );
        fill_water(
            Vec2::ZERO,
            &catalog,
            &mut loaded,
            &mut inventory,
            530.1,
            true,
            None,
        )
        .unwrap();
        assert_eq!(inventory.count("water"), 2);
        assert_eq!(
            fill_water(
                Vec2::ZERO,
                &catalog,
                &mut loaded,
                &mut inventory,
                WATER_OFF as f32,
                false,
                None,
            ),
            Err(TapError::WaterOff)
        );
        assert_eq!(inventory.count("water"), 2);
    }

    #[test]
    fn original_loot_and_late_spoilage_match_source_fixtures() {
        #[derive(Deserialize)]
        struct Fixture {
            cases: Vec<Case>,
        }
        #[derive(Deserialize)]
        struct Case {
            kind: String,
            minute: f32,
            initial_seed: u32,
            items: Stash,
            final_seed: u32,
        }
        let fixture: Fixture =
            serde_json::from_str(include_str!("../tests/fixtures/world-loot-reference.json"))
                .unwrap();
        assert_eq!(fixture.cases.len(), 456);
        for case in fixture.cases {
            let mut seed = case.initial_seed;
            let actual = roll_loot_with(&case.kind, case.minute, &mut seed);
            assert_eq!(
                actual, case.items,
                "{} at {} with seed {}",
                case.kind, case.minute, case.initial_seed
            );
            assert_eq!(
                seed, case.final_seed,
                "RNG call order: {} at {} with seed {}",
                case.kind, case.minute, case.initial_seed
            );
        }
    }

    #[test]
    fn original_initial_needs_and_healing_thresholds() {
        let mut needs = PlayerNeeds::default();
        assert_eq!(
            (needs.hunger, needs.thirst, needs.fatigue),
            (85.0, 85.0, 10.0)
        );
        assert_eq!(regen_rate(&needs, false), 18.0);
        needs.hunger = 79.0;
        assert_eq!(regen_rate(&needs, false), 6.0);
        needs.thirst = 50.0;
        assert_eq!(regen_rate(&needs, false), 0.0);
        needs.thirst = 100.0;
        assert_eq!(regen_rate(&needs, true), 0.0);
    }

    #[test]
    fn looted_container_cannot_refill_after_serialization() {
        let c = Container {
            id: "cabinet-12".into(),
            pos: Vec2::ZERO,
            kind: "home",
            cabinet: true,
            furnished: false,
            label_zh: "櫥櫃",
            label_en: "Cabinet",
        };
        let mut state = ScavengeState::default();
        let mut bag = Inventory::default();
        loot_container(&c, &mut state, &mut bag, true, 440.0);
        let encoded = serde_json::to_vec(&state).unwrap();
        let mut loaded: ScavengeState = serde_json::from_slice(&encoded).unwrap();
        let before = bag.clone();
        assert_eq!(loot_container(&c, &mut loaded, &mut bag, true, 440.0), 0);
        assert_eq!(bag, before);
    }

    #[test]
    fn loot_is_deterministic_and_catalogued() {
        for kind in ["home", "store", "pharmacy", "armory"] {
            for id in 0..64 {
                let key = format!("c{id}");
                let a = roll_loot(&key, kind, 440.0);
                assert_eq!(a, roll_loot(&key, kind, 440.0));
                assert!(
                    a.stacks()
                        .iter()
                        .all(|(id, count)| item(id).is_some() && *count > 0)
                );
            }
        }
    }

    #[test]
    fn selective_pickup_conserves_each_stack_at_capacity_and_after_reload() {
        let mut stock = Stash::default();
        stock.add("water", 8);
        stock.add("bandage", 5);
        let original = stock.clone();
        let mut bag = Inventory::default();
        bag.add("plank", 13);
        assert_eq!(
            transfer_loot(&mut stock, &mut bag, &LootTake::One("water".into())),
            1
        );
        assert_eq!(stock.count("water"), 7);
        assert_eq!(
            transfer_loot(&mut stock, &mut bag, &LootTake::Stack("water".into())),
            2
        );
        assert_eq!(stock.count("water"), 5);
        assert_eq!(bag.count("water"), 3);
        assert!(bag.weight() <= LOOT_CAPACITY_KG + 0.000_01);
        // A take-all continues past an overweight stack to lighter useful items.
        assert!(transfer_loot(&mut stock, &mut bag, &LootTake::All) > 0);
        for (id, count) in original.stacks() {
            assert_eq!(stock.count(id) + bag.count(id), *count);
        }
        let encoded = serde_json::to_vec(&(stock.clone(), bag.clone())).unwrap();
        let (mut restored, mut restored_bag): (Stash, Inventory) =
            serde_json::from_slice(&encoded).unwrap();
        assert_eq!(
            transfer_loot(&mut restored, &mut restored_bag, &LootTake::All),
            0
        );
        restored_bag.take("plank", 13);
        transfer_loot(&mut restored, &mut restored_bag, &LootTake::All);
        assert!(restored.stacks().is_empty());
        for (id, count) in original.stacks() {
            assert_eq!(restored_bag.count(id), *count);
        }
        assert_eq!(
            transfer_loot(
                &mut restored,
                &mut restored_bag,
                &LootTake::One("water".into())
            ),
            0
        );
    }

    #[test]
    fn repeated_search_keeps_partial_stock_and_never_reapplies_night_bonus() {
        let c = Container {
            id: "c97".into(),
            pos: Vec2::ZERO,
            kind: "store",
            cabinet: false,
            furnished: false,
            label_zh: "貨架",
            label_en: "Shelf",
        };
        let mut progress = ScavengeState::default();
        let mut stock = Stash::default();
        stock.add("water", 8);
        progress.loot.push((c.id.clone(), stock));
        let mut bag = Inventory::default();
        bag.add("plank", 14);
        let index = search_container(&c, &mut progress, true, 1320.0);
        assert_eq!(
            transfer_loot(&mut progress.loot[index].1, &mut bag, &LootTake::All),
            1
        );
        let partial = progress.loot[index].1.clone();
        for minute in [1321.0, 2900.0, (POWER_OFF + 1800) as f32] {
            let index = search_container(&c, &mut progress, true, minute);
            assert_eq!(progress.loot[index].1, partial);
            assert_eq!(
                preview_container_loot(&c.id, c.kind, minute, &progress),
                partial
            );
        }
        assert_eq!(
            progress.searched.iter().filter(|id| *id == &c.id).count(),
            1
        );
        assert_eq!(
            progress.night_seen.iter().filter(|id| *id == &c.id).count(),
            1
        );
    }

    #[test]
    fn legacy_furniture_migration_preserves_leftovers_and_does_not_restock_opened_homes() {
        let map = world();
        let fixture = map
            .interiors
            .iter()
            .find(|f| f.loot.is_some() && f.id.starts_with('x'))
            .expect("a room with more than one loot fixture");
        let legacy_id = format!("c{}", fixture.building);
        let mut stock = Stash::default();
        stock.add("rice", 3);
        let mut progress = ScavengeState::default();
        progress.loot.push((legacy_id.clone(), stock.clone()));
        progress.searched.push(legacy_id.clone());
        migrate_fixture_loot(&mut progress);
        assert_eq!(progress.fixtures_version, 1);
        assert_eq!(
            progress
                .loot
                .iter()
                .find(|(id, _)| id == &legacy_id)
                .unwrap()
                .1,
            stock
        );
        let extra: Vec<_> = map
            .interiors
            .iter()
            .filter(|f| f.building == fixture.building && f.id.starts_with('x') && f.loot.is_some())
            .collect();
        assert!(!extra.is_empty());
        for added in extra {
            assert!(
                progress
                    .loot
                    .iter()
                    .find(|(id, _)| id == &added.id)
                    .unwrap()
                    .1
                    .stacks()
                    .is_empty()
            );
            assert!(
                preview_container_loot(&added.id, added.loot.unwrap(), 1320.0, &progress)
                    .stacks()
                    .is_empty()
            );
        }
        let before = serde_json::to_vec(&progress).unwrap();
        migrate_fixture_loot(&mut progress);
        assert_eq!(serde_json::to_vec(&progress).unwrap(), before);
        assert_eq!(cabinet_owner(&fixture.id), legacy_id);
    }

    #[test]
    fn water_capacity_rejection_does_not_spend_refill_cooldown() {
        let fixture = Container {
            id: HOME_TAP_ID.into(),
            pos: Vec2::ZERO,
            kind: "tap",
            cabinet: false,
            furnished: false,
            label_zh: "飲水設備",
            label_en: "Water fixture",
        };
        let catalog = WorldCatalog {
            containers: vec![fixture],
            patrols: Vec::new(),
            home: Vec2::ZERO,
        };
        let mut progress = ScavengeState::default();
        let mut inventory = Inventory::default();
        inventory.add("plank", 15);
        assert_eq!(
            fill_water(
                Vec2::ZERO,
                &catalog,
                &mut progress,
                &mut inventory,
                440.0,
                true,
                None
            ),
            Err(TapError::BagFull)
        );
        assert!(progress.taps.is_empty());
        inventory.take("plank", 1);
        assert_eq!(
            fill_water(
                Vec2::ZERO,
                &catalog,
                &mut progress,
                &mut inventory,
                440.0,
                true,
                None
            ),
            Ok(())
        );
        assert_eq!(inventory.count("water"), 1);
    }

    #[test]
    fn loot_transfer_requires_the_selected_reachable_container_and_open_path() {
        use bevy::ecs::message::{MessageCursor, Messages};
        use bevy::state::app::StatesPlugin;
        let map = world();
        let obstacles = Obstacles::new(map.clone());
        let (door_id, door) = map
            .blds
            .iter()
            .filter(|b| b.arcade.is_some())
            .filter_map(|b| b.door.map(|d| (b.id, d)))
            .find(|(id, d)| {
                let outside = d.p + d.n * 0.6;
                let inside = d.p - d.n * 1.4;
                map.bld_at(outside).is_some_and(|b| b.id == *id)
                    && map.bld_at(inside).is_some_and(|b| b.id == *id)
                    && obstacles.los(outside, inside)
            })
            .unwrap();
        let c = Container {
            id: "test-supplies".into(),
            pos: door.p - door.n * 1.4,
            kind: "store",
            cabinet: false,
            furnished: false,
            label_zh: "貨架",
            label_en: "Shelf",
        };
        let outside = door.p + door.n * 0.6;
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, StatesPlugin))
            .insert_state(GameFlow::Playing)
            .init_resource::<PauseOpen>()
            .init_resource::<Campaign>()
            .init_resource::<ScavengeState>()
            .init_resource::<Inventory>()
            .init_resource::<Shelter>()
            .init_resource::<PlayerNeeds>()
            .init_resource::<GameState>()
            .init_resource::<MoralPrompt>()
            .init_resource::<WorldNotice>()
            .init_resource::<Language>()
            .init_resource::<SelectedRole>()
            .init_resource::<ShelterEnvironment>()
            .init_resource::<ScavengeSession>()
            .insert_resource(WorldCatalog {
                containers: vec![c.clone()],
                patrols: Vec::new(),
                home: c.pos,
            })
            .insert_resource(obstacles.clone())
            .add_message::<WorldAction>()
            .add_message::<OpenPanel>()
            .add_message::<SfxEvent>()
            .init_resource::<crate::dialogue::NpcSpots>()
            .add_message::<crate::dialogue::TalkTo>()
            .add_message::<crate::war::ThrowGrenade>()
            .add_systems(Update, apply_actions);
        let player = app
            .world_mut()
            .spawn((Player, Transform::from_xyz(c.pos.x, 0.0, c.pos.y)))
            .id();
        let mut stock = Stash::default();
        stock.add("water", 3);
        app.world_mut()
            .resource_mut::<ScavengeState>()
            .loot
            .push((c.id.clone(), stock));
        let mut sounds = MessageCursor::<SfxEvent>::default();
        app.world_mut().write_message(WorldAction::Interact);
        app.update();
        let emitted: Vec<_> = sounds
            .read(app.world().resource::<Messages<SfxEvent>>())
            .copied()
            .collect();
        assert!(matches!(emitted.as_slice(), [SfxEvent::Rummage]));
        assert_eq!(
            app.world().resource::<Inventory>().count("water"),
            0,
            "opening a shelf must not automatically empty it"
        );
        assert_eq!(
            app.world()
                .resource::<ScavengeSession>()
                .target
                .as_ref()
                .unwrap()
                .id,
            c.id
        );
        app.world_mut()
            .get_mut::<Transform>(player)
            .unwrap()
            .translation = Vec3::new(outside.x, 0.0, outside.y);
        let take = WorldAction::TakeLoot {
            container: c.id.clone(),
            take: LootTake::One("water".into()),
        };
        obstacles.doors().set_open(door_id, false);
        app.world_mut().write_message(take.clone());
        app.update();
        assert_eq!(
            sounds
                .read(app.world().resource::<Messages<SfxEvent>>())
                .count(),
            0,
            "blocked transfer must be silent"
        );
        assert_eq!(app.world().resource::<Inventory>().count("water"), 0);
        obstacles.doors().set_open(door_id, true);
        app.world_mut().write_message(take.clone());
        app.update();
        let emitted: Vec<_> = sounds
            .read(app.world().resource::<Messages<SfxEvent>>())
            .copied()
            .collect();
        assert!(matches!(emitted.as_slice(), [SfxEvent::Pickup]));
        assert_eq!(app.world().resource::<Inventory>().count("water"), 1);
        app.world_mut()
            .get_mut::<Transform>(player)
            .unwrap()
            .translation
            .x += 10.0;
        app.world_mut().write_message(take.clone());
        app.update();
        assert_eq!(
            sounds
                .read(app.world().resource::<Messages<SfxEvent>>())
                .count(),
            0
        );
        assert_eq!(app.world().resource::<Inventory>().count("water"), 1);
        app.world_mut()
            .get_mut::<Transform>(player)
            .unwrap()
            .translation = Vec3::new(outside.x, 0.0, outside.y);
        app.world_mut().resource_mut::<ScavengeSession>().target = None;
        app.world_mut().write_message(take);
        app.update();
        assert_eq!(
            sounds
                .read(app.world().resource::<Messages<SfxEvent>>())
                .count(),
            0
        );
        assert_eq!(app.world().resource::<Inventory>().count("water"), 1);
        assert_eq!(
            app.world().resource::<ScavengeState>().loot[0]
                .1
                .count("water"),
            2
        );
    }

    #[test]
    fn item_audio_follows_actual_successful_mutations_only() {
        use bevy::ecs::message::{MessageCursor, Messages};
        use bevy::state::app::StatesPlugin;
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, StatesPlugin))
            .insert_state(GameFlow::Playing)
            .init_resource::<PauseOpen>()
            .init_resource::<Campaign>()
            .init_resource::<ScavengeState>()
            .init_resource::<Inventory>()
            .init_resource::<Shelter>()
            .init_resource::<PlayerNeeds>()
            .init_resource::<GameState>()
            .init_resource::<MoralPrompt>()
            .init_resource::<WorldNotice>()
            .init_resource::<Language>()
            .init_resource::<SelectedRole>()
            .init_resource::<ShelterEnvironment>()
            .init_resource::<ScavengeSession>()
            .insert_resource(WorldCatalog {
                containers: vec![],
                patrols: vec![],
                home: world().spawn,
            })
            .insert_resource(Obstacles::new(world().clone()))
            .add_message::<WorldAction>()
            .add_message::<OpenPanel>()
            .add_message::<SfxEvent>()
            .init_resource::<crate::dialogue::NpcSpots>()
            .add_message::<crate::dialogue::TalkTo>()
            .add_message::<crate::war::ThrowGrenade>()
            .add_systems(Update, apply_actions);
        app.world_mut().spawn((Player, Transform::default()));
        {
            let mut bag = app.world_mut().resource_mut::<Inventory>();
            for id in [
                "water", "can", "bandage", "knife", "mag191", "rawrice", "cstove", "butane",
            ] {
                bag.add(id, 1);
            }
        }
        for id in ["water", "can", "bandage", "knife", "mag191", "rawrice"] {
            app.world_mut().write_message(WorldAction::Use(id.into()));
        }
        let mut sounds = MessageCursor::<SfxEvent>::default();
        app.update();
        let emitted: Vec<_> = sounds
            .read(app.world().resource::<Messages<SfxEvent>>())
            .copied()
            .collect();
        assert!(matches!(
            emitted.as_slice(),
            [
                SfxEvent::Consume { drink: true },
                SfxEvent::Consume { drink: false },
                SfxEvent::Heal,
                SfxEvent::Equip,
                SfxEvent::Reload,
                SfxEvent::Cook,
            ]
        ));
        let bag = app.world().resource::<Inventory>();
        assert_eq!(bag.equipped, "knife");
        assert_eq!(bag.count("water"), 0);
        assert_eq!(bag.count("rawrice"), 0);
        assert_eq!(bag.count("cookedrice"), 1);
        for id in [
            "water", "can", "bandage", "mag191", "rawrice", "cstove", "unknown",
        ] {
            app.world_mut().write_message(WorldAction::Use(id.into()));
        }
        app.update();
        assert_eq!(
            sounds
                .read(app.world().resource::<Messages<SfxEvent>>())
                .count(),
            0,
            "missing items and failed cooking cannot play success cues"
        );
        app.world_mut().resource_mut::<PauseOpen>().0 = true;
        app.world_mut()
            .write_message(WorldAction::Use("knife".into()));
        app.update();
        assert_eq!(
            sounds
                .read(app.world().resource::<Messages<SfxEvent>>())
                .count(),
            0
        );
        assert_eq!(app.world().resource::<Inventory>().equipped, "knife");
    }

    #[test]
    fn role_spawns_place_office_nurse_and_courier_cleanly() {
        for (role_id, expect_indoors, expect_scooter) in [
            ("office", true, false),
            ("nurse", true, false),
            ("courier", false, true),
        ] {
            let mut app = App::new();
            app.add_plugins(MinimalPlugins)
                .init_resource::<Language>()
                .insert_resource(SelectedRole {
                    id: role_id,
                    gender: crate::roles::Gender::Male,
                })
                .init_resource::<Inventory>()
                .init_resource::<PlayerNeeds>()
                .init_resource::<ScavengeState>()
                .init_resource::<Shelter>()
                .init_resource::<ShelterEnvironment>()
                .init_resource::<crate::survival::DawnTracker>()
                .init_resource::<FrameProgress>()
                .init_resource::<Campaign>()
                .init_resource::<MoralPrompt>()
                .init_resource::<WorldNotice>()
                .init_resource::<crate::vehicles::VehicleFleet>()
                .init_resource::<crate::vehicles::VehicleRuntime>()
                .insert_resource(Obstacles::new(world().clone()))
                .insert_resource(world().plan_evac())
                .add_systems(
                    Startup,
                    (
                        plan_world,
                        crate::survival::reset,
                        crate::vehicles::reset_fleet,
                        reset_new_run,
                    )
                        .chain(),
                );
            app.world_mut().spawn((Player, Transform::default()));
            app.update();

            let pos = app
                .world_mut()
                .query_filtered::<&Transform, With<Player>>()
                .single(app.world())
                .unwrap()
                .translation
                .xz();
            let inside = world().indoor_bld_at(pos).is_some();
            assert_eq!(
                inside, expect_indoors,
                "role {role_id} indoor check at {pos:?}"
            );
            assert!(
                app.world().resource::<Shelter>().at_home(pos.to_array()),
                "role {role_id} spawn should satisfy at_home"
            );
            let catalog = app.world().resource::<WorldCatalog>();
            assert!(catalog.containers.iter().any(|c| c.id == "start"));
            assert!(catalog.containers.iter().any(|c| c.id == "rb0"));
            if role_id == "office" {
                let home_bld = start_home_bld(world());
                assert!(
                    !app.world()
                        .resource::<Obstacles>()
                        .doors()
                        .is_open(home_bld.id),
                    "starting residential home door should begin closed"
                );
            }
            if expect_scooter {
                let fleet = app.world().resource::<crate::vehicles::VehicleFleet>();
                assert!(
                    fleet
                        .nearest(pos, 2.5)
                        .is_some_and(|v| v.kind == crate::vehicles::VehicleKind::Delivery && v.key),
                    "courier should spawn next to unlocked Delivery scooter"
                );
                assert!(!app.world().resource::<WorldNotice>().text.is_empty());
            }
        }
    }

    #[test]
    fn reset_new_run_keeps_home_door_closed_and_clears_exit_guide_outside() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<Language>()
            .insert_resource(SelectedRole {
                id: "office",
                gender: crate::roles::Gender::Male,
            })
            .init_resource::<Inventory>()
            .init_resource::<PlayerNeeds>()
            .init_resource::<ScavengeState>()
            .init_resource::<Shelter>()
            .init_resource::<ShelterEnvironment>()
            .init_resource::<crate::survival::DawnTracker>()
            .init_resource::<FrameProgress>()
            .init_resource::<Campaign>()
            .init_resource::<MoralPrompt>()
            .init_resource::<WorldNotice>()
            .init_resource::<ExitGuide>()
            .init_resource::<crate::vehicles::VehicleFleet>()
            .init_resource::<crate::vehicles::VehicleRuntime>()
            .insert_resource(Obstacles::new(world().clone()))
            .insert_resource(world().plan_evac())
            .add_systems(
                Startup,
                (
                    plan_world,
                    crate::survival::reset,
                    crate::vehicles::reset_fleet,
                    reset_new_run,
                )
                    .chain(),
            )
            .add_systems(Update, update_exit_guide);
        let player = app.world_mut().spawn((Player, Transform::default())).id();
        app.update();

        let home_bld = start_home_bld(world());
        assert!(
            !app.world()
                .resource::<Obstacles>()
                .doors()
                .is_open(home_bld.id),
            "starting residential home door should begin closed"
        );
        let guide = app.world().resource::<ExitGuide>().clone();
        assert!(guide.active);
        assert_eq!(guide.home_bld, Some(home_bld.id));
        assert!(!app.world().resource::<WorldNotice>().text.is_empty());

        let door = home_bld.door.unwrap();
        let outside = door.p + door.n * 5.0;
        app.world_mut()
            .get_mut::<Transform>(player)
            .unwrap()
            .translation = Vec3::new(outside.x, 0.0, outside.y);
        app.update();
        assert!(!app.world().resource::<ExitGuide>().active);
        assert_eq!(app.world().resource::<WorldNotice>().text, "你走出了家門。");
    }

    #[test]
    fn scavenge_skill_adds_bonus_loot_only_on_first_search() {
        let mut p0 = ScavengeState::default();
        let mut p2 = ScavengeState::default();
        let c = Container {
            id: "x9".into(),
            pos: Vec2::ZERO,
            kind: "shop",
            cabinet: false,
            furnished: false,
            label_zh: "貨架",
            label_en: "Shelf",
        };
        let i0 = search_container_with_skill(&c, &mut p0, false, 480.0, 0);
        let i2 = search_container_with_skill(&c, &mut p2, false, 480.0, 2);
        let base_total: u32 = p0.loot[i0].1.stacks().iter().map(|(_, n)| *n).sum();
        let bonus_total: u32 = p2.loot[i2].1.stacks().iter().map(|(_, n)| *n).sum();
        assert!(bonus_total > base_total);
        // Searching the same opened container a second time must never roll bonus loot again.
        let i2_again = search_container_with_skill(&c, &mut p2, false, 520.0, 2);
        assert_eq!(i2_again, i2);
        let second_total: u32 = p2.loot[i2].1.stacks().iter().map(|(_, n)| *n).sum();
        assert_eq!(second_total, bonus_total);
    }

    #[test]
    fn armory_and_police_containers_yield_phase3_tactical_gear() {
        let armory = Container {
            id: "armory_test_0".into(),
            pos: Vec2::ZERO,
            kind: "armory",
            cabinet: false,
            furnished: false,
            label_zh: "軍械庫",
            label_en: "Armory",
        };
        let police = Container {
            id: "police_test_0".into(),
            pos: Vec2::ZERO,
            kind: "police",
            cabinet: false,
            furnished: false,
            label_zh: "警用槍櫃",
            label_en: "Police locker",
        };
        let mut p1 = ScavengeState::default();
        let ia = search_container(&armory, &mut p1, false, 480.0);
        let has_roc_gear = ["xt112", "t77", "mp5", "m870", "t108", "rochelm", "rocvest"]
            .iter()
            .any(|id| p1.loot[ia].1.count(id) > 0);
        assert!(has_roc_gear);

        let mut p2 = ScavengeState::default();
        let ip = search_container(&police, &mut p2, false, 480.0);
        let has_police_gear = ["glock19", "m870", "mp5", "pvest", "baton"]
            .iter()
            .any(|id| p2.loot[ip].1.count(id) > 0);
        assert!(has_police_gear);
    }
}
