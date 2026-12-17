//! 萬華 — the city map, a port of the web game's `buildMap` world: the OSM footprints and ways
//! of Wanhua (© OpenStreetMap contributors, ODbL — see `ATTRIBUTION` / NOTICE), the infill
//! frontages, the procedural facades (arcades, iron window cages, shop signs, rooftop tin
//! shacks and water tanks), streets, trees and parked scooters.
//!
//! The world is cut into 256 m chunks. [`build_chunk`] turns one chunk into CPU-side meshes at a
//! [`Lod`]; [`spawn_chunk`] uploads them. The default streaming system keeps the chunks around the
//! player at the right LOD (built on the async compute pool, so nothing blocks a frame); a chunk
//! loader can switch it off with [`MapStreaming`] and call the two functions itself.

pub mod atmosphere;
pub mod blocks;
pub mod build;
pub mod canvas;
pub mod collide;
pub mod commercial;
pub mod data;
pub mod detail;
#[cfg(test)]
mod district_tests;
mod district_view;
pub mod districts;
pub mod evac;
pub mod exterior;
pub mod fortify;
pub mod huaxi;
pub mod interiors;
pub mod landmarks;
pub mod occlusion;
pub mod roofs;
pub mod street;
pub mod taipei_paving;
pub mod taipei_streetscape;
pub mod temple;
pub mod textures;
pub mod upstairs;
pub mod walkin;
pub mod wreckage;

use bevy::camera::visibility::{RenderLayers, VisibilitySystems};
use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use bevy::tasks::{AsyncComputeTaskPool, Task, futures::check_ready};
use serde::Serialize;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, OnceLock};

pub use build::Lod;
use build::{BuildingMeshes, Mat, Parts};
pub use collide::{Obstacles, SegmentHit};
pub use data::{ATTRIBUTION, WorldData};
use detail::WindowKit;
pub use evac::{BoatSpot, EvacMarker, EvacSites};
use textures::MapMaterials;

use crate::player::Player;

/// Chunk edge, metres.
pub const CHUNK: f32 = 256.0;
/// Near detail (window units and rooftop fittings) is built for buildings this close…
/// Public so the reproducible geometry audit uses the exact streaming admission rule.
pub const DETAIL_IN: f32 = 70.0;
/// …and dropped again beyond this.
const DETAIL_OUT: f32 = 95.0;
/// A chunk whose rect is this close to the player is Near (per-building, fadeable)…
const NEAR_R: f32 = 60.0;
/// …this close Mid, else Far.
const MID_R: f32 = 260.0;
/// Reuse spatial work while standing still without changing any LOD boundary.
const CHUNK_ORDER_REFRESH_METRES: f32 = 4.0;
const DETAIL_QUERY_REFRESH_METRES: f32 = 1.0;

static WORLD: OnceLock<Arc<WorldData>> = OnceLock::new();

/// The planned Wanhua world (loaded once, shared by the map, collision and spawn code).
///
/// The game plans it on its own thread ([`begin_world_build`]) while the loading
/// screen is up. A caller that gets here first waits for that build, and the
/// boot log names it ([`crate::boot::early_world`]).
#[track_caller]
pub fn world() -> &'static Arc<WorldData> {
    if let Some(world) = WORLD.get() {
        return world;
    }
    crate::boot::early_world(std::panic::Location::caller());
    WORLD.get_or_init(build_world)
}

fn build_world() -> Arc<WorldData> {
    let mut w = WorldData::load();
    crate::boot::world_phase(crate::boot::WorldPhase::Districts);
    w.districts = Some(districts::atlas());
    crate::boot::world_phase(crate::boot::WorldPhase::Done);
    Arc::new(w)
}

/// The world has been planned; [`world`] returns without waiting.
pub fn world_ready() -> bool {
    WORLD.get().is_some()
}

/// Plan the world on its own thread so the first frame can show the loading screen.
pub fn begin_world_build() {
    let spawned = std::thread::Builder::new()
        .name("dt-world".into())
        .spawn(|| {
            world();
        });
    if spawned.is_err() {
        // No thread: the first caller builds it, as before.
        println!("DTBOOT world_thread=unavailable");
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ChunkKey(pub i32, pub i32);

impl ChunkKey {
    pub fn of(p: Vec2) -> Self {
        Self((p.x / CHUNK).floor() as i32, (p.y / CHUNK).floor() as i32)
    }
    pub fn rect(self) -> (Vec2, Vec2) {
        let min = Vec2::new(self.0 as f32, self.1 as f32) * CHUNK;
        (min, min + CHUNK)
    }
    pub fn dist(self, p: Vec2) -> f32 {
        let (a, b) = self.rect();
        (p - p.clamp(a, b)).length()
    }
    /// Every chunk that holds part of the map.
    pub fn all(w: &WorldData) -> Vec<ChunkKey> {
        let (a, b) = (Self::of(w.min - 40.0), Self::of(w.max + 40.0));
        (a.0..=b.0)
            .flat_map(|x| (a.1..=b.1).map(move |z| ChunkKey(x, z)))
            .collect()
    }
}

/// CPU-side geometry of one chunk.
pub struct ChunkMeshes {
    pub key: ChunkKey,
    pub lod: Lod,
    /// Ground, roads, props — and, at Mid / Far, every building merged in.
    pub merged: Parts,
    /// Near only: buildings kept separate so they can fade / lose their roof.
    pub buildings: Vec<(u32, BuildingMeshes)>,
}

/// Build one chunk. Buildings belong to the chunk holding their centroid; roads to the chunk
/// holding each segment's midpoint.
pub fn build_chunk(w: &WorldData, key: ChunkKey, lod: Lod) -> ChunkMeshes {
    let (min, max) = key.rect();
    let mut merged = Parts::default();
    street::ground(min, max, &mut merged);
    let junc = street::junctions(&w.roads);
    street::roads(w, &junc, min, max, lod == Lod::Far, &mut merged);
    street::props(&w.props, min, max, lod == Lod::Far, &mut merged);
    let mut buildings = Vec::new();
    for b in &w.blds {
        // v24.15 the walk-in temple stands where these were
        if w.is_replaced(b.id) || b.c.x < min.x || b.c.y < min.y || b.c.x >= max.x || b.c.y >= max.y
        {
            continue;
        }
        let mut m = build::building(b, lod);
        m.structure = exterior::structure(b, w, lod);
        if lod == Lod::Near {
            // Roofs and facade projections share the same cutaway lifetime.
            // Batch their identical materials before upload, so one building
            // does not submit separate metal / vertex-colour shell meshes.
            m.merge_structure_into_roof();
            buildings.push((b.id, m));
        } else {
            merged.merge(m.walls);
            merged.merge(m.roof);
            merged.merge(m.base);
            merged.merge(m.structure);
        }
    }
    ChunkMeshes {
        key,
        lod,
        merged,
        buildings,
    }
}

/// Tags the root entity of a spawned chunk.
#[derive(Component)]
pub struct Chunk {
    pub key: ChunkKey,
    pub lod: Lod,
}

/// Walls of one near building: fade to see-through when they hide the player (wallMatsT).
#[derive(Component, Clone)]
pub struct BldWalls {
    pub id: u32,
    pub mat: usize,
    pub faded: bool,
}

/// Roof / rooftop parts of a near building: cut away when it hides the player or holds them.
/// The cutaway moves it to [`SHADOW_ONLY_LAYER`], so it keeps its sun shadow.
#[derive(Component, Clone)]
#[require(RenderLayers)]
pub struct BldRoof(pub u32);

/// Persistent roof and facade shell, batched per material and hidden together.
/// These entities also carry `BldRoof`; close roof fittings do not carry this tag.
#[derive(Component, Clone)]
pub struct BldStructure(pub u32);

/// Ground-floor/base meshes keep their existing visibility during building cutaway.
/// Ownership is retained for renderer QA without splitting shared material batches.
#[derive(Component, Clone)]
pub struct BldBase(pub u32);

/// Window units and wall clutter in the close-detail layer of a near building.
/// Cut away with the roof, onto [`SHADOW_ONLY_LAYER`].
#[derive(Component, Clone)]
#[require(RenderLayers)]
pub struct BldDetail(pub u32);

/// Casts the shadow of a wall or ground-floor mesh while the cutaway lowers that
/// part (the player is inside the building, or upstairs): the same mesh at full
/// height on [`SHADOW_ONLY_LAYER`], made when the part goes down and gone when it
/// stands again. The lowered part casts nothing meanwhile, because a wall that
/// starts above an arcade or a door would hang low in the opening and take the
/// light away there. So a building's shadow stays the same when the player walks in.
#[derive(Component)]
pub struct BldWallShadow(pub u32);

/// Render layer that the game camera never draws but the sun renders into its
/// shadow map. The cutaway moves roofs and facade detail here instead of hiding
/// them: hidden meshes cast no shadow, so the shade around a walking player
/// would appear and vanish with every building the cutaway opens. The walk-in
/// temple and landmarks put their whole meshes here while they are cut. Layer
/// 31 is the presentation camera's.
pub const SHADOW_ONLY_LAYER: usize = 30;

/// Render layers of a roof or detail mesh that the cutaway does or does not cut away.
pub fn cutaway_layers(cut: bool) -> RenderLayers {
    if cut {
        RenderLayers::layer(SHADOW_ONLY_LAYER)
    } else {
        RenderLayers::default()
    }
}

/// True when the cutaway has taken this mesh out of the game camera's view.
/// It still casts the sun's shadow.
pub fn is_cut_away(layers: &RenderLayers) -> bool {
    !layers.intersects(&RenderLayers::default())
}

/// Root of a building's near-detail entities.
#[derive(Component)]
pub struct DetailRoot(pub u32);

/// Exact CPU mesh metadata retained at upload. Mesh vertex arrays are released
/// after GPU extraction; QA must not call `Mesh::count_vertices()` on them later.
#[derive(Component, Clone, Copy)]
pub(crate) struct MapMeshGeometry {
    pub vertices: usize,
    pub min: Vec3,
    pub max: Vec3,
    /// Exact constant texture coordinates retained for the desktop temple
    /// plaque audit; ordinary lettered signs have varying coordinates.
    #[cfg(not(target_os = "android"))]
    pub flat_uv: Option<Vec2>,
}

/// The shared material slot used for this uploaded city batch. Unlike a handle,
/// this remains stable across runs and lets QA identify the actual sign surface.
#[derive(Component, Clone, Copy)]
pub(crate) struct MapMeshMaterial(pub Mat);

pub(crate) fn material(m: &MapMaterials, k: Mat) -> Handle<StandardMaterial> {
    match k {
        Mat::Wall(i) => m.walls[i as usize % m.walls.len()].clone(),
        Mat::Roof(i) => m.roofs[i as usize % m.roofs.len()].clone(),
        Mat::Tin => m.tin.clone(),
        Mat::Floor => m.floor.clone(),
        Mat::FacadeTile => m.facade_tile.clone(),
        Mat::ArcadeFloor(i) => m.arcade_floor[i as usize % m.arcade_floor.len()].clone(),
        Mat::Column => m.column.clone(),
        Mat::Shutter => m.shutter.clone(),
        Mat::Ceiling => m.ceiling.clone(),
        Mat::Lamp => m.lamp.clone(),
        Mat::WindowGlow => m.window_glow.clone(),
        Mat::CandleGlow => m.candle_glow.clone(),
        Mat::ArcadeGlow => m.arcade_glow.clone(),
        Mat::Signal(index) => m.signals[index as usize].clone(),
        Mat::VCol => m.vcol.clone(),
        Mat::Metal => m.metal.clone(),
        Mat::Glass => m.glass.clone(),
        Mat::Sign => m.signs.clone(),
        Mat::VSign => m.vsigns.clone(),
        Mat::Brick => m.brick.clone(),
        Mat::Road => m.road.clone(),
        Mat::Ground => m.ground.clone(),
        Mat::Foliage => m.foliage.clone(),
        Mat::Marking => m.marking.clone(),
        Mat::Walk => m.walk.clone(),
        Mat::Curb => m.curb.clone(),
    }
}

/// Spawn one entity per material of `parts` under `parent`, each with `extra`.
pub(super) fn spawn_parts_cutaway<B: Bundle + Clone>(
    c: &mut ChildSpawnerCommands,
    meshes: &mut Assets<Mesh>,
    mats: &MapMaterials,
    cutaway_mats: Option<&occlusion::CutawayMaterials>,
    parts: Parts,
    extra: B,
) {
    let mut v: Vec<_> = parts.0.into_iter().filter(|(_, m)| !m.is_empty()).collect();
    v.sort_by_key(|(k, _)| *k);
    for (k, m) in v {
        let (min, max) = m.aabb();
        let geometry = MapMeshGeometry {
            vertices: m.vcount(),
            min,
            max,
            #[cfg(not(target_os = "android"))]
            flat_uv: m
                .uv
                .first()
                .filter(|first| m.uv.iter().all(|uv| uv == *first))
                .copied()
                .map(Vec2::from_array),
        };
        let mesh = meshes.add(m.into_mesh());
        if let Some(cut_handle) = cutaway_mats.and_then(|cm| cm.material(k)) {
            c.spawn((
                Mesh3d(mesh),
                MeshMaterial3d(cut_handle),
                geometry,
                MapMeshMaterial(k),
                extra.clone(),
            ));
        } else {
            c.spawn((
                Mesh3d(mesh),
                MeshMaterial3d(material(mats, k)),
                geometry,
                MapMeshMaterial(k),
                extra.clone(),
            ));
        }
    }
}

/// Upload a built chunk. Returns the chunk's root entity.
pub fn spawn_chunk(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    mats: &MapMaterials,
    c: ChunkMeshes,
) -> Entity {
    spawn_chunk_cutaway(commands, meshes, mats, None, c)
}

fn spawn_chunk_cutaway(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    mats: &MapMaterials,
    cutaway_mats: Option<&occlusion::CutawayMaterials>,
    c: ChunkMeshes,
) -> Entity {
    commands
        .spawn((
            Chunk {
                key: c.key,
                lod: c.lod,
            },
            Transform::default(),
            Visibility::default(),
        ))
        .with_children(|root| {
            spawn_parts_cutaway(root, meshes, mats, cutaway_mats, c.merged, ());
            for (id, mut b) in c.buildings {
                // Also support callers that supply an unbatched BuildingMeshes.
                b.merge_structure_into_roof();
                root.spawn((Transform::default(), Visibility::default()))
                    .with_children(|bp| {
                        let wall_mat = b.walls.0.keys().find_map(|k| match k {
                            Mat::Wall(i) => Some(*i as usize),
                            _ => None,
                        });
                        spawn_parts_cutaway(
                            bp,
                            meshes,
                            mats,
                            cutaway_mats,
                            b.walls,
                            (
                                BldWalls {
                                    id,
                                    mat: wall_mat.unwrap_or(0),
                                    faded: false,
                                },
                                Transform::default(),
                            ),
                        );
                        spawn_parts_cutaway(
                            bp,
                            meshes,
                            mats,
                            cutaway_mats,
                            b.roof,
                            (BldRoof(id), BldStructure(id), Visibility::default()),
                        );
                        spawn_parts_cutaway(
                            bp,
                            meshes,
                            mats,
                            cutaway_mats,
                            b.base,
                            (BldBase(id), Transform::default(), Visibility::default()),
                        );
                    });
            }
        })
        .id()
}

/// Turn the built-in streaming on / off (a dedicated chunk loader switches it off).
#[derive(Resource)]
pub struct MapStreaming {
    pub enabled: bool,
}

impl Default for MapStreaming {
    fn default() -> Self {
        Self { enabled: true }
    }
}

/// The map has its first chunk on screen (the loading cover can go).
#[derive(Resource, Default)]
pub struct MapReady {
    pub ready: bool,
    frames: u32,
    /// Chunks wanted at Near LOD around the survivor that are on screen, and how many are wanted.
    pub near: (usize, usize),
}

#[derive(Resource, Default)]
struct Streamer {
    loaded: HashMap<ChunkKey, (Lod, Entity)>,
    pending: HashMap<ChunkKey, Task<ChunkMeshes>>,
    /// Map extent is immutable. Reuse this allocation and near-first ordering.
    /// Filled on the first streaming pass, once the world exists.
    keys: Vec<ChunkKey>,
    order_anchor: Option<Vec2>,
}

#[derive(Resource, Default)]
struct DetailState {
    kit: Option<Arc<WindowKit>>,
    live: HashMap<u32, Entity>,
    candidates: VecDeque<u32>,
    query_anchor: Option<Vec2>,
    last_position: Option<Vec2>,
}

/// Local renderer workload counts, not GPU time or memory estimates.
#[derive(Resource, Clone, Debug, Default, Serialize)]
pub struct MapRenderStats {
    pub resident_chunks: usize,
    pub pending_chunks: usize,
    pub detail_buildings: usize,
    pub chunk_uploads: usize,
    pub detail_uploads: usize,
    pub chunk_order_rebuilds: u64,
    pub detail_candidate_queries: u64,
}

pub struct MapPlugin;

impl Plugin for MapPlugin {
    fn build(&self, app: &mut App) {
        let materials = crate::boot::stage(app, crate::boot::BootStage::Materials);
        let streets = crate::boot::stage(app, crate::boot::BootStage::Streets);
        if app.world().contains_resource::<crate::boot::BootEnabled>() {
            // Collision needs the planned world; the game inserts it once the world thread is done.
            app.add_systems(
                materials,
                (insert_obstacles, install_combat_world, setup_map).chain(),
            );
        } else {
            app.insert_resource(Obstacles::new(world().clone()))
                .add_systems(materials, (setup_map, install_combat_world));
        }
        occlusion::install(app);
        app.add_plugins(interiors::InteriorPlugin)
            .init_resource::<MapStreaming>()
            .init_resource::<MapReady>()
            .init_resource::<Streamer>()
            .init_resource::<district_view::Resident>()
            .init_resource::<DetailState>()
            .init_resource::<MapRenderStats>()
            .add_systems(streets, evac::spawn_evac)
            .add_systems(
                Update,
                (
                    stream_chunks,
                    district_view::stream,
                    near_detail,
                    ready_check,
                    evac::update_evac,
                    occlusion::update_occlusion_uniforms
                        .after(crate::player::move_system_set())
                        .run_if(crate::boot::done),
                ),
            )
            .add_systems(
                PostUpdate,
                // ahead of both, so that a lowered wall and the shadow standing in
                // for it change places within one frame
                cutaway
                    .before(TransformSystems::Propagate)
                    .before(VisibilitySystems::VisibilityPropagate)
                    .run_if(crate::boot::done),
            );
    }
}

fn insert_obstacles(mut commands: Commands) {
    commands.insert_resource(Obstacles::new(world().clone()));
}

fn install_combat_world(
    obstacles: Res<Obstacles>,
    mut cw: ResMut<crate::combat::world::CombatWorldRes>,
) {
    cw.set(obstacles.clone());
}

fn setup_map(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    mut cutaway_assets: Option<ResMut<Assets<occlusion::CutawayMaterial>>>,
) {
    let map_mats = textures::build_materials(&mut images, &mut mats);
    if let Some(ref mut cm_assets) = cutaway_assets {
        let cm = occlusion::CutawayMaterials::from_map_materials(&map_mats, &mats, cm_assets);
        commands.insert_resource(cm);
    }
    commands.insert_resource(map_mats);
    // Sun with shadows: the Web casts them on phones too, and the long hard
    // shadows down the lanes are much of its look. Two cascades cover the ±45 m
    // the iso camera shows, like the Web's 2048 px shadow camera. Phones drop
    // them on the constrained 70%/60% tier (`atmosphere::sun_shadows`).
    commands.insert_resource(bevy::light::DirectionalLightShadowMap { size: 2048 });
    commands.spawn((
        atmosphere::Sun,
        DirectionalLight {
            color: Color::srgb(1.0, 0.93, 0.8),
            illuminance: 8_000.0,
            shadow_maps_enabled: true,
            ..default()
        },
        bevy::light::CascadeShadowConfigBuilder {
            num_cascades: 2,
            minimum_distance: 1.0,
            first_cascade_far_bound: 95.0,
            maximum_distance: 190.0,
            overlap_proportion: 0.15,
        }
        .build(),
        // The sun also draws the cutaway's shadow-only layer into its shadow map.
        RenderLayers::from_layers(&[0, SHADOW_ONLY_LAYER]),
        Transform::from_xyz(-40.0, 80.0, 25.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
}

/// Desired chunk LOD for both the live streamer and the planned-resident audit.
pub fn want_lod(k: ChunkKey, p: Vec2) -> Lod {
    let d = k.dist(p);
    if d < NEAR_R {
        Lod::Near
    } else if d < MID_R {
        Lod::Mid
    } else {
        Lod::Far
    }
}

fn spatial_refresh_due(anchor: Option<Vec2>, position: Vec2, distance: f32) -> bool {
    anchor.is_none_or(|old| old.distance_squared(position) >= distance * distance)
}

/// The extra metre discovers candidates that can cross the original 70 m
/// boundary before the next spatial query. Admission still checks exactly
/// DETAIL_IN; pending candidates outside it remain available for small moves.
fn detail_candidates(w: &WorldData, p: Vec2, live: &HashMap<u32, Entity>) -> VecDeque<u32> {
    let discovery_radius = DETAIL_IN + DETAIL_QUERY_REFRESH_METRES;
    let mut candidates: Vec<_> = w
        .live_blds_in(p - discovery_radius, p + discovery_radius)
        .into_iter()
        .filter(|id| {
            !live.contains_key(id)
                && w.blds[*id as usize].c.distance_squared(p) <= discovery_radius * discovery_radius
        })
        .collect();
    candidates.sort_by(|a, b| {
        w.blds[*a as usize]
            .c
            .distance_squared(p)
            .total_cmp(&w.blds[*b as usize].c.distance_squared(p))
            .then_with(|| a.cmp(b))
    });
    candidates.into()
}

fn next_detail_candidate(candidates: &mut VecDeque<u32>, w: &WorldData, p: Vec2) -> Option<u32> {
    // A fixed traversal bound prevents an outside-only backlog from spinning.
    for _ in 0..candidates.len() {
        let id = candidates.pop_front()?;
        if w.blds[id as usize].c.distance_squared(p) < DETAIL_IN * DETAIL_IN {
            return Some(id);
        }
        candidates.push_back(id);
    }
    None
}

/// Keep every chunk at the LOD its distance asks for; build off-thread, swap in when done.
fn stream_chunks(
    mut commands: Commands,
    cfg: Res<MapStreaming>,
    mut st: ResMut<Streamer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mats: Option<Res<MapMaterials>>,
    cutaway_mats: Option<Res<occlusion::CutawayMaterials>>,
    player: Option<Single<&Transform, With<Player>>>,
    mut stats: ResMut<MapRenderStats>,
) {
    stats.chunk_uploads = 0;
    stats.resident_chunks = st.loaded.len();
    stats.pending_chunks = st.pending.len();
    let Some(mats) = mats else { return };
    if !cfg.enabled {
        return;
    }
    if st.keys.is_empty() {
        st.keys = ChunkKey::all(world());
    }
    let p = player.map_or(world().spawn, |t| t.translation.xz());
    // finished builds
    let mut done: Vec<ChunkKey> = st.pending.keys().copied().collect();
    done.sort_by(|a, b| a.dist(p).total_cmp(&b.dist(p)).then_with(|| a.cmp(b)));
    let upload_budget = if cfg!(target_os = "android") { 1 } else { 2 };
    for k in done {
        if stats.chunk_uploads >= upload_budget {
            break;
        }
        let task = st.pending.get_mut(&k).unwrap();
        if let Some(c) = check_ready(task) {
            st.pending.remove(&k);
            let lod = c.lod;
            let e = spawn_chunk_cutaway(
                &mut commands,
                &mut meshes,
                &mats,
                cutaway_mats.as_deref(),
                c,
            );
            if let Some((_, old)) = st.loaded.insert(k, (lod, e)) {
                commands.entity(old).despawn();
            }
            stats.chunk_uploads += 1;
        }
    }
    // nearest first, a couple of builds in flight at a time
    if spatial_refresh_due(st.order_anchor, p, CHUNK_ORDER_REFRESH_METRES) {
        st.keys
            .sort_by(|a, b| a.dist(p).total_cmp(&b.dist(p)).then_with(|| a.cmp(b)));
        st.order_anchor = Some(p);
        stats.chunk_order_rebuilds += 1;
    }
    for index in 0..st.keys.len() {
        if st.pending.len() >= 2 {
            break;
        }
        let k = st.keys[index];
        // Cached priority does not cache LOD: crossing a boundary still starts
        // the right build immediately, including a movement smaller than 4 m.
        let lod = want_lod(k, p);
        if st.loaded.get(&k).is_some_and(|(l, _)| *l == lod) || st.pending.contains_key(&k) {
            continue;
        }
        let w = world().clone();
        let task = AsyncComputeTaskPool::get().spawn(async move { build_chunk(&w, k, lod) });
        st.pending.insert(k, task);
    }
    stats.resident_chunks = st.loaded.len();
    stats.pending_chunks = st.pending.len();
}

/// Lazy near layer: window units, wall clutter and rooftop shacks for buildings within ~70 m.
#[allow(clippy::too_many_arguments)]
fn near_detail(
    mut commands: Commands,
    mut ds: ResMut<DetailState>,
    mut meshes: ResMut<Assets<Mesh>>,
    mats: Option<Res<MapMaterials>>,
    cutaway_mats: Option<Res<occlusion::CutawayMaterials>>,
    player: Option<Single<&Transform, With<Player>>>,
    mut stats: ResMut<MapRenderStats>,
    performance: Option<Res<crate::performance::EffectivePerformance>>,
) {
    stats.detail_uploads = 0;
    stats.detail_buildings = ds.live.len();
    let (Some(mats), Some(player)) = (mats, player) else {
        return;
    };
    let p = player.translation.xz();
    let w = world();
    let kit = ds
        .kit
        .get_or_insert_with(|| Arc::new(WindowKit::new()))
        .clone();
    if ds.last_position != Some(p) {
        let drop: Vec<u32> = ds
            .live
            .keys()
            .copied()
            .filter(|&id| w.blds[id as usize].c.distance_squared(p) > DETAIL_OUT * DETAIL_OUT)
            .collect();
        for id in drop {
            if let Some(e) = ds.live.remove(&id) {
                commands.entity(e).despawn();
            }
        }
        ds.last_position = Some(p);
    }
    if spatial_refresh_due(ds.query_anchor, p, DETAIL_QUERY_REFRESH_METRES) {
        ds.candidates = detail_candidates(w, p, &ds.live);
        ds.query_anchor = Some(p);
        stats.detail_candidate_queries += 1;
    }
    // Use the controller's effective app cadence. Keep
    // uploads bounded while still draining the queue when the player stands
    // still; the final street/facade detail is identical at either budget.
    let target_fps = performance.as_deref().map_or(60, |value| value.target_fps);
    let budget = if (1..=30).contains(&target_fps) { 1 } else { 2 };
    for _ in 0..budget {
        let Some(id) = next_detail_candidate(&mut ds.candidates, w, p) else {
            break;
        };
        let b = &w.blds[id as usize];
        let det = detail::near_detail(b, &kit);
        let roof = detail::near_roof(b);
        let e = commands
            .spawn((DetailRoot(id), Transform::default(), Visibility::default()))
            .with_children(|c| {
                spawn_parts_cutaway(
                    c,
                    &mut meshes,
                    &mats,
                    cutaway_mats.as_deref(),
                    det,
                    (BldDetail(id), Visibility::default()),
                );
                spawn_parts_cutaway(
                    c,
                    &mut meshes,
                    &mats,
                    cutaway_mats.as_deref(),
                    roof,
                    (BldRoof(id), Visibility::default()),
                );
            })
            .id();
        ds.live.insert(id, e);
        stats.detail_uploads += 1;
    }
    stats.detail_buildings = ds.live.len();
}

/// Existing fixed-camera obstruction rule, shared with exterior QA selection.
/// Being inside a building is a separate cutaway condition.
pub(crate) fn exterior_blocks_camera(b: &data::Bld, p: Vec2) -> bool {
    let d = b.c - p;
    d.x.abs() < 40.0
        && d.y.abs() < 40.0
        && d.x + d.y > -4.0
        && d.x + d.y < 30.0
        && (d.x - d.y).abs() < 22.0
        && b.h > 4.0
}

/// The building cutaway of main.ts: a building between the camera and the player (the camera
/// sits at +x +z) turns its walls see-through and drops its roof; the building the player is
/// in does too, and its walls shrink to a low ring.
#[allow(clippy::too_many_arguments)]
fn cutaway(
    mut commands: Commands,
    player: Option<Single<&Transform, With<Player>>>,
    prefs: Option<Res<crate::settings::GamePreferences>>,
    mats: Option<Res<MapMaterials>>,
    cutaway_mats: Option<Res<occlusion::CutawayMaterials>>,
    mut walls: Query<
        (
            Entity,
            &mut BldWalls,
            Option<&mut MeshMaterial3d<StandardMaterial>>,
            Option<&mut MeshMaterial3d<occlusion::CutawayMaterial>>,
            &mut Transform,
        ),
        (Without<Player>, Without<BldBase>),
    >,
    mut bases: Query<
        (Entity, &BldBase, &MapMeshMaterial, &mut Transform),
        (Without<Player>, Without<BldWalls>),
    >,
    parts: Query<(&Mesh3d, &MapMeshMaterial, &ChildOf)>,
    wall_shadows: Query<(Entity, &BldWallShadow)>,
    mut roofs: Query<(&BldRoof, &mut RenderLayers), Without<BldDetail>>,
    mut details: Query<(&BldDetail, &mut RenderLayers), Without<BldRoof>>,
    upstairs: Option<Res<crate::upstairs::Upstairs>>,
) {
    let (Some(player), Some(mats)) = (player, mats) else {
        return;
    };
    let p = player.translation.xz();
    let w = world();
    let inside = w.indoor_bld_at(p).map(|b| b.id);
    // Walking under a 騎樓 overhang clears the upper facade/roof so the player remains
    // visible without collapsing the building's recessed front wall or columns.
    let under_arcade = w
        .live_bld_at(p)
        .filter(|b| b.arcade.is_some() && inside != Some(b.id))
        .map(|b| b.id);
    let cutaway_mode = prefs
        .as_deref()
        .map_or(crate::settings::CutawayMode::SmartCircle, |p| {
            p.cutaway_mode
        });
    let mut front: HashSet<u32> = HashSet::new();
    if cutaway_mode != crate::settings::CutawayMode::IndoorOnly {
        for id in w.live_blds_in(p - 40.0, p + 40.0) {
            let b = &w.blds[id as usize];
            if exterior_blocks_camera(b, p) {
                front.insert(id);
            }
        }
    }
    let up = upstairs
        .as_deref()
        .and_then(|u| u.floor().map(|(b, _)| (b, u.height())));
    let height_scale = |id: u32| -> f32 {
        match up {
            Some((b, h)) if b == id => {
                let full = w.blds[id as usize].h.max(1.0);
                ((h + 1.1) / full).min(1.0)
            }
            _ if inside == Some(id) => 0.12,
            _ => 1.0,
        }
    };
    // Lowers or raises one part, and swaps its shadow with the full-height one.
    let mut set_height = |part: Entity, id: u32, mut tf: Mut<Transform>| {
        let (was, now) = (tf.scale.y, height_scale(id));
        if was == now {
            return;
        }
        tf.scale.y = now;
        if now >= 1.0 {
            commands.entity(part).try_remove::<NotShadowCaster>();
        } else if was >= 1.0
            && let Ok((mesh, mat, building)) = parts.get(part)
        {
            commands.entity(part).try_insert(NotShadowCaster);
            let mut shadow = commands.spawn((
                BldWallShadow(id),
                mesh.clone(),
                RenderLayers::layer(SHADOW_ONLY_LAYER),
                ChildOf(building.parent()),
            ));
            // the part's own material, whose shadow pipeline is already in use
            match cutaway_mats.as_deref().and_then(|cm| cm.material(mat.0)) {
                Some(cut) => shadow.insert(MeshMaterial3d(cut)),
                None => shadow.insert(MeshMaterial3d(material(&mats, mat.0))),
            };
        }
    };
    for (part, mut bw, std_mat, cut_mat, tf) in &mut walls {
        let f = front.contains(&bw.id) || inside == Some(bw.id) || under_arcade == Some(bw.id);
        if f != bw.faded {
            bw.faded = f;
            if let Some(mut mat) = std_mat {
                mat.0 = if f {
                    mats.walls_faded[bw.mat].clone()
                } else {
                    mats.walls[bw.mat].clone()
                };
            }
            if let (Some(mut mat), Some(cm)) = (cut_mat, cutaway_mats.as_deref()) {
                mat.0 = if f {
                    cm.walls_faded[bw.mat].clone()
                } else {
                    cm.walls[bw.mat].clone()
                };
            }
        }
        // v23.4 upstairs: the walls rise to the floor and stop in a low ring
        set_height(part, bw.id, tf);
    }
    for (part, base, mat, tf) in &mut bases {
        if matches!(mat.0, Mat::Floor | Mat::ArcadeFloor(_)) {
            continue;
        }
        set_height(part, base.0, tf);
    }
    for (shadow, of) in &wall_shadows {
        if height_scale(of.0) >= 1.0 {
            commands.entity(shadow).try_despawn();
        }
    }
    // Cut roofs and detail move to the shadow-only layer rather than being hidden,
    // so the camera sees through them while the sun's shadow stays where it was.
    for (r, mut layers) in &mut roofs {
        let cut = front.contains(&r.0) || inside == Some(r.0) || under_arcade == Some(r.0);
        layers.set_if_neq(cutaway_layers(cut));
    }
    for (d, mut layers) in &mut details {
        let cut = front.contains(&d.0) || inside == Some(d.0) || under_arcade == Some(d.0);
        layers.set_if_neq(cutaway_layers(cut));
    }
}

fn ready_check(
    mut ready: ResMut<MapReady>,
    st: Res<Streamer>,
    tiles: Res<district_view::Resident>,
    player: Option<Single<&Transform, With<Player>>>,
) {
    let p = player.map_or(world().spawn, |t| t.translation.xz());
    let (shown, wanted) = near_counts(&st, p);
    // out past the hand-built map (南機場、青年公園、馬場町 and the other outer
    // areas) there are no chunks: the outer tiles round the survivor are what
    // must be on screen
    let (tiles_shown, tiles_wanted) = district_view::near_counts(&tiles, p, NEAR_R);
    let (shown, wanted) = (shown + tiles_shown, wanted + tiles_wanted);
    ready.near = (shown, wanted);
    if ready.ready {
        return;
    }
    if wanted > 0 && shown == wanted {
        ready.frames += 1;
        // a few frames for the first pipelines to compile behind the loading screen
        if ready.frames > 8 {
            ready.ready = true;
        }
    }
}

/// The chunks the survivor can see (wanted at Near LOD around them) that are
/// already on screen at that LOD, and how many are wanted.
fn near_counts(st: &Streamer, p: Vec2) -> (usize, usize) {
    let all;
    let keys: &[ChunkKey] = if st.keys.is_empty() {
        all = ChunkKey::all(world());
        &all
    } else {
        &st.keys
    };
    let mut shown = 0;
    let mut wanted = 0;
    for &k in keys {
        if want_lod(k, p) == Lod::Near {
            wanted += 1;
            shown += usize::from(st.loaded.get(&k).is_some_and(|(l, _)| *l == Lod::Near));
        }
    }
    (shown, wanted)
}

#[cfg(test)]
mod streaming_work_tests {
    use super::*;

    #[test]
    fn architectural_and_commercial_materials_follow_cutaway_without_wall_swaps() {
        let data = world();
        let b = data
            .blds
            .iter()
            .find(|b| {
                // a building the player can meet (not one under the walk-in temple)
                !data.is_replaced(b.id)
                    && exterior::classify(b) == exterior::Typology::Walkup
                    && !exterior::plan(b, data).balconies.is_empty()
                    && commercial::plan(b, data).is_some_and(|plan| !plan.panels.is_empty())
                    && data.bld_at(b.c).is_some_and(|inside| inside.id == b.id)
            })
            .expect("real commercial walkup with a clear centre and balconies");
        let mut building = build::building(b, Lod::Near);
        building.structure = exterior::structure(b, data, Lod::Near);
        let shop = commercial::geometry(b, &commercial::plan(b, data).unwrap(), Lod::Near);
        assert!(shop.base.vcount() > 0);
        assert!(
            shop.base
                .0
                .values()
                .flat_map(|mesh| &mesh.pos)
                .all(|point| point[1] <= 0.341),
            "permanent shop trim must not recreate an opaque wall during interior cutaway"
        );
        assert!(building.structure.0.contains_key(&Mat::FacadeTile));
        assert!(building.structure.0.contains_key(&Mat::Metal));
        assert!(
            building.roof.0.contains_key(&Mat::Sign),
            "raised commercial signs must follow the building cutaway"
        );
        let expected_vertices = building.structure.vcount() + building.roof.vcount();
        let expected_materials: HashSet<_> = building
            .structure
            .0
            .keys()
            .chain(building.roof.0.keys())
            .copied()
            .collect();
        let separate_mesh_count = building.structure.0.len() + building.roof.0.len();
        assert!(expected_materials.len() < separate_mesh_count);

        let mut images = Assets::<Image>::default();
        let mut materials = Assets::<StandardMaterial>::default();
        let mats = textures::build_materials(&mut images, &mut materials);
        let mut meshes = Assets::<Mesh>::default();
        let mut app = App::new();
        app.insert_resource(mats.clone())
            .add_systems(Update, cutaway);
        spawn_chunk(
            &mut app.world_mut().commands(),
            &mut meshes,
            &mats,
            ChunkMeshes {
                key: ChunkKey::of(b.c),
                lod: Lod::Near,
                merged: Parts::default(),
                buildings: vec![(b.id, building)],
            },
        );
        app.world_mut().flush();
        let outside = data.max + Vec2::splat(100.0);
        let player = app
            .world_mut()
            .spawn((Player, Transform::from_xyz(outside.x, 0.0, outside.y)))
            .id();
        let architecture: HashMap<_, _> = app
            .world_mut()
            .query_filtered::<(Entity, &MeshMaterial3d<StandardMaterial>), With<BldStructure>>()
            .iter(app.world())
            .map(|(entity, material)| (entity, material.0.clone()))
            .collect();
        assert_eq!(architecture.len(), expected_materials.len());
        for expected in &expected_materials {
            assert!(
                architecture
                    .values()
                    .any(|handle| *handle == material(&mats, *expected))
            );
        }
        let base_entities: Vec<_> = app
            .world_mut()
            .query::<(Entity, &BldBase, &MapMeshMaterial)>()
            .iter(app.world())
            .map(|(entity, owner, slot)| {
                assert_eq!(owner.0, b.id);
                assert_eq!(
                    app.world()
                        .get::<MeshMaterial3d<StandardMaterial>>(entity)
                        .unwrap()
                        .0,
                    material(&mats, slot.0),
                    "retained material metadata must identify the actual uploaded surface"
                );
                entity
            })
            .collect();
        assert!(!base_entities.is_empty());
        let uploaded_vertices: usize = app
            .world_mut()
            .query_filtered::<&MapMeshGeometry, With<BldStructure>>()
            .iter(app.world())
            .map(|geometry| geometry.vertices)
            .sum();
        assert_eq!(uploaded_vertices, expected_vertices);

        for (position, hidden) in [(outside, false), (b.c, true), (outside, false)] {
            app.world_mut()
                .get_mut::<Transform>(player)
                .unwrap()
                .translation = Vec3::new(position.x, 0.0, position.y);
            app.update();
            for (&entity, material) in &architecture {
                let world = app.world();
                assert_eq!(
                    &world
                        .get::<MeshMaterial3d<StandardMaterial>>(entity)
                        .unwrap()
                        .0,
                    material,
                    "ceramic and metal must not become the faded wall texture"
                );
                assert_eq!(
                    is_cut_away(world.get::<RenderLayers>(entity).unwrap()),
                    hidden,
                    "balconies and stairs must disappear and return with the cutaway"
                );
                assert_ne!(
                    *world.get::<Visibility>(entity).unwrap(),
                    Visibility::Hidden,
                    "a cut-away shell stays visible to the sun's shadow"
                );
            }
            for &entity in &base_entities {
                assert_ne!(
                    *app.world().get::<Visibility>(entity).unwrap(),
                    Visibility::Hidden,
                    "low shop trim and floors retain their base visibility"
                );
            }
            for (roof, layers, visibility) in app
                .world_mut()
                .query::<(&BldRoof, &RenderLayers, &Visibility)>()
                .iter(app.world())
            {
                assert_eq!(roof.0, b.id);
                assert_eq!(is_cut_away(layers), hidden);
                assert!(
                    layers.intersects(&RenderLayers::layer(SHADOW_ONLY_LAYER)) || !hidden,
                    "a cut-away roof still reaches the sun's shadow map"
                );
                assert_ne!(*visibility, Visibility::Hidden);
            }
            for (wall, transform) in app
                .world_mut()
                .query::<(&BldWalls, &Transform)>()
                .iter(app.world())
            {
                assert_eq!(wall.faded, hidden);
                assert_eq!(transform.scale.y, if hidden { 0.12 } else { 1.0 });
            }
        }
    }

    #[test]
    fn priority_cache_does_not_delay_a_lod_boundary_crossing() {
        let key = ChunkKey(0, 0);
        let before = Vec2::new(CHUNK + NEAR_R + 0.4, CHUNK * 0.5);
        let after = before - Vec2::X;
        assert!(!spatial_refresh_due(
            Some(before),
            after,
            CHUNK_ORDER_REFRESH_METRES,
        ));
        assert_eq!(want_lod(key, before), Lod::Mid);
        assert_eq!(want_lod(key, after), Lod::Near);
        assert!(spatial_refresh_due(
            Some(before),
            before + Vec2::X * 4.0,
            CHUNK_ORDER_REFRESH_METRES,
        ));
    }

    #[test]
    fn sub_metre_move_keeps_boundary_buildings_available_without_requery() {
        let w = world();
        let building = &w.blds[0];
        let before = building.c + Vec2::X * (DETAIL_IN + 0.6);
        let after = before - Vec2::X * 0.7;
        let candidates = detail_candidates(w, before, &HashMap::new());
        assert!(candidates.contains(&building.id));
        assert!(!spatial_refresh_due(
            Some(before),
            after,
            DETAIL_QUERY_REFRESH_METRES,
        ));
        let mut pending = VecDeque::from([building.id]);
        assert_eq!(next_detail_candidate(&mut pending, w, before), None);
        assert_eq!(pending.len(), 1);
        assert_eq!(
            next_detail_candidate(&mut pending, w, after),
            Some(building.id)
        );
        assert!(pending.is_empty());
    }

    #[test]
    fn stationary_backlog_drains_once_without_recreating_live_details() {
        let w = world();
        let p = w.spawn;
        let mut pending = detail_candidates(w, p, &HashMap::new());
        let expected: HashSet<_> = pending
            .iter()
            .copied()
            .filter(|id| w.blds[*id as usize].c.distance(p) < DETAIL_IN)
            .collect();
        assert!(!expected.is_empty());
        let mut admitted = HashSet::new();
        while let Some(id) = next_detail_candidate(&mut pending, w, p) {
            assert!(admitted.insert(id), "a detail was uploaded twice");
        }
        assert_eq!(admitted, expected);
        assert!(!spatial_refresh_due(
            Some(p),
            p,
            DETAIL_QUERY_REFRESH_METRES
        ));
        assert_eq!(next_detail_candidate(&mut pending, w, p), None);
    }

    #[test]
    fn arcade_walkway_does_not_collapse_walls_while_indoor_scales_vertical_base_elements() {
        let data = world();
        let b = data
            .blds
            .iter()
            .find(|b| {
                !data.is_replaced(b.id)
                    && b.arcade.is_some()
                    && b.door.is_some()
                    && b.is_indoors(b.c)
                    && data
                        .live_bld_at(b.door.unwrap().p + b.door.unwrap().n * 0.6)
                        .is_some_and(|at| {
                            at.id == b.id
                                && !at.is_indoors(b.door.unwrap().p + b.door.unwrap().n * 0.6)
                        })
            })
            .expect("arcade building with exterior 騎樓 in front of door");
        let door = b.door.unwrap();
        let under_arcade = door.p + door.n * 0.6;
        let indoors = b.c;

        let building = build::building(b, Lod::Near);
        let mut images = Assets::<Image>::default();
        let mut materials = Assets::<StandardMaterial>::default();
        let mats = textures::build_materials(&mut images, &mut materials);
        let mut meshes = Assets::<Mesh>::default();
        let mut app = App::new();
        app.insert_resource(mats.clone())
            .add_systems(Update, cutaway);
        spawn_chunk(
            &mut app.world_mut().commands(),
            &mut meshes,
            &mats,
            ChunkMeshes {
                key: ChunkKey::of(b.c),
                lod: Lod::Near,
                merged: Parts::default(),
                buildings: vec![(b.id, building)],
            },
        );
        app.world_mut().flush();
        let player = app
            .world_mut()
            .spawn((
                Player,
                Transform::from_xyz(under_arcade.x, 0.0, under_arcade.y),
            ))
            .id();

        app.update();
        for (walls, tf) in app
            .world_mut()
            .query::<(&BldWalls, &Transform)>()
            .iter(app.world())
        {
            assert!(walls.faded, "upper facade still fades under 騎樓");
            assert_eq!(tf.scale.y, 1.0, "騎樓 must not shrink walls to 0.12");
        }
        for (_, tf) in app
            .world_mut()
            .query::<(&BldBase, &Transform)>()
            .iter(app.world())
        {
            assert_eq!(tf.scale.y, 1.0);
        }

        app.world_mut()
            .get_mut::<Transform>(player)
            .unwrap()
            .translation = Vec3::new(indoors.x, 0.0, indoors.y);
        app.update();
        for (_, tf) in app
            .world_mut()
            .query::<(&BldWalls, &Transform)>()
            .iter(app.world())
        {
            assert_eq!(tf.scale.y, 0.12);
        }
        for (mat, tf) in app
            .world_mut()
            .query_filtered::<(&MapMeshMaterial, &Transform), With<BldBase>>()
            .iter(app.world())
        {
            let expected = if matches!(mat.0, Mat::Floor | Mat::ArcadeFloor(_)) {
                1.0
            } else {
                0.12
            };
            assert_eq!(tf.scale.y, expected);
        }
    }

    #[test]
    fn a_lowered_part_leaves_its_shadow_to_a_full_height_copy() {
        use crate::upstairs::Upstairs;

        let data = world();
        let (b, stair) = data
            .blds
            .iter()
            .filter(|b| !data.is_replaced(b.id) && b.arcade.is_some() && b.is_indoors(b.c))
            .filter(|b| data.live_bld_at(b.c).is_some_and(|at| at.id == b.id))
            .find_map(|b| {
                let stair = *upstairs::stair_of(data, b.id)?;
                (stair.floors >= 3).then_some((b, stair))
            })
            .expect("an arcade house of three storeys with a stairwell");
        let door = b.door.unwrap();

        let mut images = Assets::<Image>::default();
        let mut materials = Assets::<StandardMaterial>::default();
        let mats = textures::build_materials(&mut images, &mut materials);
        let mut meshes = Assets::<Mesh>::default();
        let mut app = App::new();
        app.insert_resource(mats.clone())
            .init_resource::<Upstairs>()
            .add_systems(Update, cutaway);
        spawn_chunk(
            &mut app.world_mut().commands(),
            &mut meshes,
            &mats,
            ChunkMeshes {
                key: ChunkKey::of(b.c),
                lod: Lod::Near,
                merged: Parts::default(),
                buildings: vec![(b.id, build::building(b, Lod::Near))],
            },
        );
        app.world_mut().flush();
        let player = app.world_mut().spawn((Player, Transform::default())).id();

        // where the survivor stands, the floor, and whether that lowers the house
        let far = data.max + Vec2::splat(100.0);
        let steps = [
            (far, 1, false),
            (door.p + door.n * 0.6, 1, false),
            (b.c, 1, true),
            (b.c, 2, true),
            (b.c, 3, true),
            (b.c, 1, true),
            (far, 1, false),
            (b.c, 1, true),
            (far, 1, false),
        ];
        let mut kept: Option<HashSet<Entity>> = None;
        for (i, (at, floor, lowered)) in steps.into_iter().enumerate() {
            app.world_mut()
                .get_mut::<Transform>(player)
                .unwrap()
                .translation = Vec3::new(at.x, 0.0, at.y);
            let mut up = Upstairs::default();
            if floor > 1 {
                up.enter(stair, floor);
            }
            app.insert_resource(up);
            app.update();

            let mut down = HashSet::new();
            let mut building = None;
            for (mesh, mat, tf, silent, parent) in app
                .world_mut()
                .query_filtered::<(
                    &Mesh3d,
                    &MapMeshMaterial,
                    &Transform,
                    Has<NotShadowCaster>,
                    &ChildOf,
                ), Or<(With<BldWalls>, With<BldBase>)>>()
                .iter(app.world())
            {
                let floor = matches!(mat.0, Mat::Floor | Mat::ArcadeFloor(_));
                assert_eq!(tf.scale.y < 1.0, lowered && !floor, "step {i}, {:?}", mat.0);
                assert_eq!(silent, tf.scale.y < 1.0, "step {i}, {:?}", mat.0);
                if silent {
                    assert!(down.insert(mesh.0.id()));
                    building = Some(parent.parent());
                }
            }
            let mut copies = HashSet::new();
            let mut entities = HashSet::new();
            for (entity, shadow, mesh, layers, tf, parent) in app
                .world_mut()
                .query::<(
                    Entity,
                    &BldWallShadow,
                    &Mesh3d,
                    &RenderLayers,
                    &Transform,
                    &ChildOf,
                )>()
                .iter(app.world())
            {
                assert_eq!(shadow.0, b.id);
                assert!(is_cut_away(layers), "the camera never draws the copy");
                assert!(layers.intersects(&RenderLayers::layer(SHADOW_ONLY_LAYER)));
                assert_eq!(*tf, Transform::default(), "the copy keeps the full height");
                assert_eq!(Some(parent.parent()), building, "it leaves with its house");
                assert!(copies.insert(mesh.0.id()), "one copy for each part");
                entities.insert(entity);
            }
            assert_eq!(copies, down, "step {i}");
            assert_eq!(copies.len() > 1, lowered, "walls and ground floor alike");
            // going from floor to floor keeps the copies that are there
            if lowered {
                assert_eq!(*kept.get_or_insert(entities.clone()), entities);
            } else {
                kept = None;
            }
        }
    }
}
