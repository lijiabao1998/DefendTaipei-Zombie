//! The Wanhua outbreak's infected ecology (Wave 3).
//!
//! - A **director** keeps a living population of infected around the player.
//!   It grows every day, rises at night, thins out in reclaimed mutual-aid
//!   zones and never appears in sight or beside the shelter.
//! - The infected ([`ai`]) wander, follow sound, chase, claw and bite, and turn
//!   along walls that block them (no path planning). They are
//!   ordinary [`Enemy`] entities, so every weapon, ally, explosion and vehicle
//!   already in the game can hurt them; they never join militia squads, answer
//!   its radio or count towards the militia roster.
//! - **Noise** is the core rule: gunfire carries farther for them than for the
//!   militia, sprinting is heard through walls, screamers call everything within
//!   75 m, and sustained gunfire pulls a horde onto the shooter.
//! - A shut door buys time, not safety: those that know where the survivor
//!   went beat on it ([`break_in`]; the shelter's own door is [`siege`]'s).
//! - **Infection** ([`OutbreakState`], saved) enters through bites and grows by
//!   the in-game hour. The broad-spectrum antiviral pushes it back and pauses
//!   it; nothing cures it. At 100 % the survivor turns.

pub mod ai;
pub mod break_in;
pub mod nav;
pub mod siege;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::city::Lcg;
use crate::combat::soldier::{PlayerMark, SolState, Soldier};
use crate::combat::{
    Body, Callout, CombatEnv, CombatSet, CombatWorldRes, Enemy, EnemyDied, EnemyKind, GameState,
    Gunshot, HitCause, PlayerHit, PlayerStance,
};
use crate::game_flow::{Campaign, GameFlow, StartGame};
use crate::i18n::{Language, tr};
use crate::map::Obstacles;
use crate::player::Player;
use crate::save::LoadCompleted;
use crate::survival::Shelter;
use crate::worldplay::{ItemConsumed, PlayerNeeds, WorldNotice};

/// Stable ids of streamed infected start here, far above every militia roster id.
pub const FIRST_INFECTED_ID: u32 = 2_000_000;
/// Hard cap on live infected (performance is not the limit on current phones).
pub const MAX_INFECTED: usize = 160;
/// Extra room a horde may use above the director's cap.
const HORDE_HEADROOM: usize = 36;
const SPAWN_MIN: f32 = 42.0;
const SPAWN_MAX: f32 = 100.0;
/// Unseen spawns only: nothing appears within this range in the player's line of sight.
const SPAWN_HIDDEN: f32 = 80.0;
const DESPAWN: f32 = 135.0;
/// Shelters stay quiet: no infected appear this close to home.
const HOME_CLEAR: f32 = 38.0;
const INFECTED_RADIUS: f32 = 0.34;
/// Beyond this range an infected thinks every third frame.
const LOD_NEAR: f32 = 70.0;

// ── Saved state ─────────────────────────────────────────────────────────

/// The survivor's infection and outbreak record. Saved with the campaign.
#[derive(Resource, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OutbreakState {
    /// 0–100. 100 means the survivor has turned.
    pub infection: f32,
    /// Game minute until which the antiviral holds the infection still.
    pub suppressed_until: f32,
    pub bites: u32,
    /// Infected killed by anyone (allies and vehicles included).
    pub infected_down: u32,
    /// Infected killed by the survivor (counted from the survivor's own kills).
    pub player_infected_kills: u32,
    pub hordes: u32,
    pub turned: bool,
    /// Story beats already shown (first sighting, first bite, stage notices…).
    pub seen: Vec<String>,
    /// Wave 4: damage on the shelter door (0 = intact).
    pub door_damage: f32,
    /// Siege waves already handled (their game minute).
    pub siege_waves: Vec<u32>,
    /// Times the infected have broken into the shelter.
    pub breaches: u32,
    /// Companions carrying the infection.
    pub companions: Vec<siege::CompanionInfection>,
    /// The companion asked to keep watch at night (empty: nobody).
    pub watch: String,
    /// The other doors they have battered.
    pub doors: Vec<break_in::DoorDamage>,
    /// Last game minute the infection clock processed (transient between frames).
    #[serde(skip)]
    pub last_min: Option<f32>,
}

/// How far the infection has gone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    Clean,
    Latent,
    Fever,
    Severe,
    Terminal,
}

impl Stage {
    pub fn of(infection: f32) -> Self {
        match infection {
            i if i <= 0.0 => Self::Clean,
            i if i < 35.0 => Self::Latent,
            i if i < 65.0 => Self::Fever,
            i if i < 90.0 => Self::Severe,
            _ => Self::Terminal,
        }
    }

    pub fn label(self, lang: Language) -> &'static str {
        match self {
            Self::Clean => tr(lang, "未感染", "Clean"),
            Self::Latent => tr(lang, "潛伏", "Latent"),
            Self::Fever => tr(lang, "發燒", "Fever"),
            Self::Severe => tr(lang, "惡化", "Worsening"),
            Self::Terminal => tr(lang, "末期", "Terminal"),
        }
    }
}

/// Infection gained per in-game hour, before treatment. It accelerates:
/// a single bite (≈25) turns a survivor in about 19 game hours untreated.
pub fn growth_per_hour(infection: f32) -> f32 {
    if infection <= 0.0 {
        0.0
    } else {
        2.4 + infection * 0.03
    }
}

/// Per game-hour body effects of a stage: (hp, thirst, fatigue).
pub fn stage_effects(stage: Stage) -> (f32, f32, f32) {
    match stage {
        Stage::Clean | Stage::Latent => (0.0, 0.0, 0.0),
        Stage::Fever => (0.0, -4.0, 1.5),
        Stage::Severe => (-2.0, -5.0, 5.0),
        Stage::Terminal => (-6.0, -6.0, 8.0),
    }
}

/// Antiviral: −40 and a 10-hour pause. A first-aid kit cleans a fresh wound (−8, latent only).
pub const ANTIVIRAL_DROP: f32 = 40.0;
pub const ANTIVIRAL_HOLD_MIN: f32 = 10.0 * 60.0;
pub const MEDKIT_DROP: f32 = 8.0;

impl OutbreakState {
    pub fn stage(&self) -> Stage {
        Stage::of(self.infection)
    }

    /// A wound carried `amount` of infection.
    pub fn infect(&mut self, amount: f32) {
        if amount <= 0.0 || self.turned {
            return;
        }
        self.bites += 1;
        self.infection = (self.infection + amount).clamp(0.0, 100.0);
    }

    /// Applies a treatment item. Returns whether it acted on the infection.
    pub fn treat(&mut self, item: &str, now: f32) -> bool {
        if self.infection <= 0.0 || self.turned {
            return false;
        }
        match item {
            "antiviral" => {
                self.infection = (self.infection - ANTIVIRAL_DROP).max(0.0);
                self.suppressed_until = self.suppressed_until.max(now + ANTIVIRAL_HOLD_MIN);
                true
            }
            "medkit" if self.stage() == Stage::Latent => {
                self.infection = (self.infection - MEDKIT_DROP).max(0.0);
                true
            }
            _ => false,
        }
    }

    /// Advances the infection by `minutes` of game time ending at `now`.
    /// Returns the (hp, thirst, fatigue) change for the body.
    pub fn advance(&mut self, minutes: f32, now: f32) -> (f32, f32, f32) {
        self.advance_at(minutes, now, 1.0)
    }

    /// [`advance`](Self::advance) with the difficulty's infection speed.
    pub fn advance_at(&mut self, minutes: f32, now: f32, speed: f32) -> (f32, f32, f32) {
        if minutes <= 0.0 || self.infection <= 0.0 || self.turned {
            return (0.0, 0.0, 0.0);
        }
        let hours = minutes / 60.0;
        let (hp, thirst, fatigue) = stage_effects(self.stage());
        // The antiviral holds the course of the disease and its symptoms.
        let start = now - minutes;
        let free = (now - self.suppressed_until.max(start)).clamp(0.0, minutes) / 60.0;
        self.infection =
            (self.infection + growth_per_hour(self.infection) * speed.max(0.0) * free).min(100.0);
        if self.infection >= 100.0 {
            self.turned = true;
        }
        let symptoms = if free > 0.0 { hours } else { 0.0 };
        (hp * symptoms, thirst * symptoms, fatigue * symptoms)
    }

    fn first(&mut self, key: &str) -> bool {
        if self.seen.iter().any(|k| k == key) {
            false
        } else {
            self.seen.push(key.to_owned());
            true
        }
    }

    pub fn is_valid(&self) -> bool {
        (0.0..=100.0).contains(&self.infection)
            && self.suppressed_until.is_finite()
            && self.suppressed_until >= 0.0
            && self.seen.len() <= 64
            && self.seen.iter().all(|k| k.len() <= 32)
            && self.door_damage.is_finite()
            && (0.0..=1000.0).contains(&self.door_damage)
            && self.siege_waves.len() <= 64
            && self.watch.len() <= 64
            && break_in::are_valid(&self.doors)
            && self.companions.len() <= 8
            && self
                .companions
                .iter()
                .all(siege::CompanionInfection::is_valid)
    }
}

// ── Difficulty ──────────────────────────────────────────────────────────

/// Player-chosen outbreak difficulty (device preference, not saved per run).
#[derive(Resource, Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OutbreakDifficulty {
    /// Multiplies the street population and siege waves.
    pub density: f32,
    /// Multiplies how fast infection grows (survivor and companions).
    pub infection_speed: f32,
}

impl Default for OutbreakDifficulty {
    fn default() -> Self {
        Self {
            density: 1.0,
            infection_speed: 1.0,
        }
    }
}

impl OutbreakDifficulty {
    pub const DENSITIES: [f32; 4] = [0.6, 1.0, 1.4, 1.8];
    pub const SPEEDS: [f32; 3] = [0.6, 1.0, 1.5];

    /// Snaps stored values to the offered choices.
    pub fn sanitize(self) -> Self {
        let snap = |v: f32, options: &[f32]| {
            options
                .iter()
                .copied()
                .min_by(|a, b| (a - v).abs().total_cmp(&(b - v).abs()))
                .unwrap_or(1.0)
        };
        Self {
            density: if self.density.is_finite() {
                snap(self.density, &Self::DENSITIES)
            } else {
                1.0
            },
            infection_speed: if self.infection_speed.is_finite() {
                snap(self.infection_speed, &Self::SPEEDS)
            } else {
                1.0
            },
        }
    }
}

// ── Population ──────────────────────────────────────────────────────────

/// How many infected the director keeps around the player.
pub fn target_population(day: u32, night: bool, reclaimed_here: bool, rain: f32) -> usize {
    const BY_DAY: [f32; 8] = [26.0, 40.0, 54.0, 68.0, 80.0, 92.0, 106.0, 116.0];
    let mut n = BY_DAY[(day.clamp(1, 8) - 1) as usize];
    if night {
        n *= 1.35;
    }
    if reclaimed_here {
        // Watch teams keep reopened streets thinner.
        n *= 0.55;
    }
    n *= 1.0 - rain.clamp(0.0, 1.0) * 0.15;
    (n as usize).min(MAX_INFECTED)
}

/// Which kind a new infected is. Runners come from day 2, screamers from day 2,
/// brutes from day 3; the night brings more runners.
pub fn pick_kind(day: u32, night: bool, roll: f32) -> EnemyKind {
    let d = day.clamp(1, 8) as f32;
    let runner = if day >= 2 { 0.04 + d * 0.025 } else { 0.0 } + if night { 0.08 } else { 0.0 };
    let screamer = if day >= 2 { 0.025 + d * 0.004 } else { 0.0 };
    let brute = if day >= 3 {
        (0.02 + (d - 3.0) * 0.012).min(0.08)
    } else {
        0.0
    };
    if roll < brute {
        EnemyKind::Brute
    } else if roll < brute + screamer {
        EnemyKind::Screamer
    } else if roll < brute + screamer + runner {
        EnemyKind::Runner
    } else {
        EnemyKind::Walker
    }
}

/// A well-mixed, stable 0..1 roll for an id (FNV-1a with a final avalanche),
/// so neighbouring ids such as `c1`, `c2` do not roll alike.
fn unit_hash(text: &str) -> f32 {
    let mut h: u32 = 0x811c_9dc5;
    for b in text.bytes() {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    h ^= h >> 16;
    h = h.wrapping_mul(0x7feb_352d);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846c_a68b);
    h ^= h >> 16;
    (h >> 8) as f32 / (1u32 << 24) as f32
}

/// An unopened container of this kind also holds an antiviral (independent of its Web loot roll).
pub fn antiviral_in_container(id: &str, kind: &str) -> bool {
    let chance = match kind {
        "pharmacy" => 0.4,
        "medshelf" => 0.25,
        "police" => 0.12,
        "home" => 0.03,
        _ => 0.0,
    };
    chance > 0.0 && unit_hash(&format!("antiviral:{id}")) < chance
}

/// Militia carry outbreak kits: about one body in five has an antiviral.
pub fn antiviral_on_militia(id: u32) -> bool {
    unit_hash(&format!("antiviral:body:{id}")) < 0.22
}

/// Marks a streamed infected (the `Enemy` record carries its AI state).
#[derive(Component, Debug, Clone, Copy)]
pub struct Infected;

/// Runtime of the population director (not saved: the crowd re-forms on load).
#[derive(Resource)]
pub struct OutbreakDirector {
    /// Off in the inherited visual/world QA runs so their captures stay comparable.
    pub enabled: bool,
    pub next_id: u32,
    spawn_t: f32,
    /// Player gunfire that has not faded yet; enough of it pulls a horde.
    pub heat: f32,
    /// Seconds until another horde may come (90 s after a start or load, then 150 s).
    pub horde_cd: f32,
    frame: u32,
    pub rng: Lcg,
    /// Last target the director aimed for (diagnostics).
    pub target: usize,
    pub alive: usize,
    groan_t: f32,
}

impl Default for OutbreakDirector {
    fn default() -> Self {
        Self {
            enabled: true,
            next_id: FIRST_INFECTED_ID,
            spawn_t: 0.0,
            heat: 0.0,
            horde_cd: 90.0,
            frame: 0,
            rng: Lcg(0x0b5e_2026),
            target: 0,
            alive: 0,
            groan_t: 1.0,
        }
    }
}

/// Heat each player gunshot adds; it fades by `HEAT_DECAY` per second.
const HEAT_SHOT: f32 = 1.0;
const HEAT_DECAY: f32 = 0.11;
const HORDE_HEAT: f32 = 14.0;
const HORDE_CD: f32 = 150.0;
/// Seconds a horde keeps running at the shooter's last position before it searches.
const HORDE_MEMORY: f32 = 60.0;

/// A fresh infected standing at `pos`, facing `dir`.
pub fn new_infected(id: u32, kind: EnemyKind, pos: Vec2, dir: f32) -> Soldier {
    let mut s = Soldier::new(id, kind, pos, vec![pos]);
    s.dir = dir;
    s
}

/// Spawns one infected (its rig is attached by the human plugin).
pub fn spawn_infected(commands: &mut Commands, s: Soldier) -> Entity {
    let pos = s.pos;
    let scale = match s.kind {
        EnemyKind::Brute => Vec3::splat(1.3),
        EnemyKind::Screamer => Vec3::new(0.92, 0.98, 0.92),
        _ => Vec3::ONE,
    };
    commands
        .spawn((
            Infected,
            Enemy(s),
            Transform::from_xyz(pos.x, 0.0, pos.y).with_scale(scale),
            Visibility::default(),
        ))
        .id()
}

impl OutbreakDirector {
    pub(crate) fn take_id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(FIRST_INFECTED_ID);
        id
    }
}

#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct OutbreakSet;

pub struct OutbreakPlugin;

impl Plugin for OutbreakPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<OutbreakState>()
            .init_resource::<OutbreakDirector>()
            .init_resource::<OutbreakDifficulty>()
            .init_resource::<NavFields>()
            .init_resource::<siege::SiegeRuntime>()
            .init_resource::<break_in::Refuge>()
            .init_resource::<crate::doors::DoorStrain>()
            .add_message::<ItemConsumed>()
            .add_message::<StartGame>()
            .add_message::<LoadCompleted>()
            .add_message::<EnemyDied>()
            .add_message::<Gunshot>()
            .add_message::<PlayerHit>()
            .add_message::<Callout>()
            .configure_sets(Update, OutbreakSet.after(CombatSet))
            .add_systems(
                Update,
                (
                    reset_runs,
                    (
                        siege::siege_schedule,
                        director,
                        break_in::find_refuge,
                        refresh_nav,
                        infected_think,
                        siege::siege_doors,
                        break_in::batter_doors,
                        break_in::listen_below,
                        siege::siege_bites,
                        militia_defend,
                        separate_infected,
                        vehicle_ram,
                        noise_heat,
                    )
                        .chain()
                        .run_if(outbreak_running),
                    infection_clock,
                    siege::companion_clock,
                    break_in::mark_broken,
                    treatments,
                    count_down,
                )
                    .chain()
                    .in_set(OutbreakSet),
            );
    }
}

fn outbreak_running(
    flow: Option<Res<State<GameFlow>>>,
    pause: Option<Res<crate::ui::PauseOpen>>,
) -> bool {
    flow.is_some_and(|flow| *flow.get() == GameFlow::Playing) && pause.is_none_or(|p| !p.0)
}

fn reset_runs(
    mut started: MessageReader<StartGame>,
    mut loaded: MessageReader<LoadCompleted>,
    mut state: ResMut<OutbreakState>,
    mut director: ResMut<OutbreakDirector>,
) {
    let start = started.read().count() > 0;
    let load = loaded.read().count() > 0;
    if start {
        *state = OutbreakState::default();
    }
    if start || load {
        state.last_min = None;
        let enabled = director.enabled;
        let next_id = director.next_id;
        *director = OutbreakDirector {
            enabled,
            next_id,
            ..default()
        };
    }
}

#[derive(SystemParam)]
struct Population<'w> {
    shelter: Res<'w, Shelter>,
    env: Res<'w, CombatEnv>,
    sectors: Option<Res<'w, crate::sectors::SectorStatus>>,
    obstacles: Option<Res<'w, Obstacles>>,
    stance: Res<'w, PlayerStance>,
    difficulty: Res<'w, OutbreakDifficulty>,
}

/// Nothing appears inside a building. The walk-in landmarks stand on open
/// ground (the planned blocks under them are gone at runtime), so their walls
/// are named here: hordes may follow the survivor in through the doors, but
/// none spawns in the temple's halls and courtyard, the Red House or the rooms
/// of 剝皮寮.
fn no_spawn(p: Vec2) -> bool {
    crate::map::temple::inside_walls(p) || crate::map::landmarks::no_spawn(p)
}

fn spawn_spot(
    rng: &mut Lcg,
    here: Vec2,
    home: Option<Vec2>,
    obstacles: &Obstacles,
    min: f32,
    max: f32,
) -> Option<Vec2> {
    for _ in 0..14 {
        let a = rng.next_f32() * std::f32::consts::TAU;
        let r = min + rng.next_f32() * (max - min);
        let p = here + Vec2::from_angle(a) * r;
        if home.is_some_and(|h| h.distance(p) < HOME_CLEAR)
            || obstacles.blocked(p, 0.6)
            || no_spawn(p)
            || (r < SPAWN_HIDDEN && obstacles.los(here, p))
        {
            continue;
        }
        return Some(p);
    }
    None
}

/// Where one horde member appears: out of sight, 46–70 m away, on the horde's
/// side of the survivor if there is open ground there, anywhere around otherwise.
pub fn horde_spot(
    rng: &mut Lcg,
    here: Vec2,
    side: f32,
    home: Option<Vec2>,
    obstacles: &Obstacles,
) -> Option<Vec2> {
    spot_around(rng, here, side, home, obstacles, 46.0, 70.0)
}

/// An unseen open spot `min..max` m from `here`, preferring the `side` arc.
pub fn spot_around(
    rng: &mut Lcg,
    here: Vec2,
    side: f32,
    home: Option<Vec2>,
    obstacles: &Obstacles,
    min: f32,
    max: f32,
) -> Option<Vec2> {
    for attempt in 0..24 {
        let spread = if attempt < 14 {
            1.6
        } else {
            std::f32::consts::TAU
        };
        let a = side + (rng.next_f32() - 0.5) * spread;
        let r = min + rng.next_f32() * (max - min);
        let p = here + Vec2::from_angle(a) * r;
        if home.is_some_and(|h| h.distance(p) < HOME_CLEAR)
            || obstacles.blocked(p, 0.6)
            || no_spawn(p)
            || obstacles.los(here, p)
        {
            continue;
        }
        return Some(p);
    }
    None
}

fn director(
    mut commands: Commands,
    time: Res<Time>,
    mut director: ResMut<OutbreakDirector>,
    world: Population,
    mut outbreak: ResMut<OutbreakState>,
    mut notice: ResMut<WorldNotice>,
    lang: Res<Language>,
    player: Query<&Transform, With<Player>>,
    infected: Query<(Entity, &Enemy), With<Infected>>,
) {
    let Ok(player) = player.single() else { return };
    let here = player.translation.xz();
    let dt = time.delta_secs();
    director.frame = director.frame.wrapping_add(1);
    director.heat = (director.heat - dt * HEAT_DECAY).max(0.0);
    director.horde_cd -= dt;
    let mut alive = 0;
    for (entity, enemy) in &infected {
        let s = &enemy.0;
        if !s.alive() {
            continue;
        }
        let d = s.pos.distance(here);
        // Hunters keep coming, but one left beyond thinking range would stand frozen.
        if d > DESPAWN && (s.state != SolState::Combat || d > ai::DORMANT) {
            commands.entity(entity).despawn();
        } else {
            alive += 1;
        }
    }
    director.alive = alive;
    if !director.enabled {
        director.target = 0;
        return;
    }
    let night = world.env.night;
    let reclaimed_here = world.sectors.as_ref().is_some_and(|s| s.reclaimed_here);
    let target = ((target_population(world.shelter.day, night, reclaimed_here, world.env.rain)
        as f32
        * world.difficulty.density) as usize)
        .min(MAX_INFECTED);
    director.target = target;
    let Some(obstacles) = world.obstacles.as_deref() else {
        return;
    };
    let home = world.shelter.home.map(Vec2::from_array);
    let day = world.shelter.day;
    // Horde: sustained gunfire draws a crowd from beyond the street.
    if director.heat >= HORDE_HEAT && director.horde_cd <= 0.0 && !world.stance.upstairs {
        director.horde_cd = HORDE_CD;
        director.heat = 0.0;
        outbreak.hordes += 1;
        let room = (MAX_INFECTED + HORDE_HEADROOM).saturating_sub(alive);
        let size = (12 + day as usize * 2).min(room);
        let side = director.rng.next_f32() * std::f32::consts::TAU;
        for _ in 0..size {
            let mut rng = Lcg(director.rng.0);
            let spot = horde_spot(&mut rng, here, side, home, obstacles);
            director.rng = rng;
            let Some(p) = spot else { continue };
            let a = (p - here).to_angle();
            let roll = director.rng.next_f32();
            let kind = pick_kind(day.max(2), night, roll);
            let id = director.take_id();
            // A horde runs at the gunfire at full chase speed, not a curious amble.
            let mut s = new_infected(id, kind, p, a + std::f32::consts::PI);
            s.state = SolState::Combat;
            s.last_seen = Some(here);
            s.timer = HORDE_MEMORY;
            s.alert = 1.0;
            spawn_infected(&mut commands, s);
        }
        notice.text = tr(
            *lang,
            "槍聲引來了屍群！離開這條街，或找地方躲上樓。",
            "The gunfire has drawn a horde! Leave this street or get upstairs.",
        )
        .into();
        return;
    }
    director.spawn_t -= dt;
    if director.spawn_t > 0.0 || alive >= target {
        return;
    }
    director.spawn_t = 0.12;
    // Fill fast when far below target (a new game, a load, a new district).
    let batch = if alive + 20 < target { 4 } else { 1 };
    for _ in 0..batch.min(target - alive) {
        let roll = director.rng.next_f32();
        let kind = pick_kind(day, night, roll);
        let mut rng = Lcg(director.rng.0);
        let spot = spawn_spot(&mut rng, here, home, obstacles, SPAWN_MIN, SPAWN_MAX);
        director.rng = rng;
        let Some(p) = spot else { continue };
        let id = director.take_id();
        let dir = director.rng.next_f32() * std::f32::consts::TAU;
        spawn_infected(&mut commands, new_infected(id, kind, p, dir));
    }
}

/// Reach of the survivor's field and of the siege doorstep's (m).
const PLAYER_FIELD: f32 = 40.0;
const SIEGE_FIELD: f32 = 55.0;
/// Work per frame on each navigation field being built.
pub(crate) const NAV_PER_FRAME: nav::Budget = nav::Budget {
    blocks: 12,
    rows: 160,
    settled: 20_000,
};

/// Navigation fields (runtime only): one around the survivor for hunters,
/// one around the shelter doorstep for a live siege. A new field is built a
/// share a frame ([`NAV_PER_FRAME`]) behind the one in use and replaces it
/// when done.
#[derive(Resource, Default)]
pub struct NavFields {
    pub player: Option<nav::FlowField>,
    pub siege: Option<nav::FlowField>,
    next_player: Option<nav::FieldBuild>,
    next_siege: Option<nav::FieldBuild>,
    clock: f32,
    player_built: f32,
}

impl NavFields {
    /// Starts a field round the siege doorstep `outside`.
    pub fn build_siege(&mut self, outside: Vec2) {
        self.next_siege = Some(nav::FieldBuild::new(outside, SIEGE_FIELD));
    }
}

/// Carries on building the next fields, and starts a new one round the
/// survivor (or the way in to them) when someone is hunting them and they
/// have moved.
fn refresh_nav(
    time: Res<Time>,
    mut nav: ResMut<NavFields>,
    obstacles: Option<Res<Obstacles>>,
    refuge: Res<break_in::Refuge>,
    player: Query<&Transform, With<Player>>,
    infected: Query<&Enemy, With<Infected>>,
) {
    let nav = &mut *nav;
    nav.clock += time.delta_secs();
    let Some(obstacles) = obstacles else {
        return;
    };
    if let Some(next) = nav.next_siege.as_mut()
        && let Some(field) = next.step(&obstacles, NAV_PER_FRAME)
    {
        nav.siege = Some(field);
        nav.next_siege = None;
    }
    let Ok(player) = player.single() else {
        return;
    };
    let here = refuge.way_in().unwrap_or(player.translation.xz());
    let hunted = infected.iter().any(|e| {
        e.0.alive()
            && e.0.post.is_none()
            && matches!(e.0.state, SolState::Combat | SolState::Investigate)
            && e.0.pos.distance(here) < 42.0
    });
    let since = nav
        .next_player
        .as_ref()
        .map(|b| b.target())
        .or(nav.player.as_ref().map(|f| f.target));
    if hunted
        && nav.next_player.is_none()
        && since.is_none_or(|at| at.distance(here) > 2.5)
        && nav.clock - nav.player_built > 1.0
    {
        nav.next_player = Some(nav::FieldBuild::new(here, PLAYER_FIELD));
        nav.player_built = nav.clock;
    }
    if let Some(next) = nav.next_player.as_mut()
        && let Some(field) = next.step(&obstacles, NAV_PER_FRAME)
    {
        nav.player = Some(field);
        nav.next_player = None;
    }
}

#[derive(SystemParam)]
struct ThinkWorld<'w> {
    time: Res<'w, Time>,
    env: Res<'w, CombatEnv>,
    stance: Res<'w, PlayerStance>,
    world: Res<'w, CombatWorldRes>,
    obstacles: Option<Res<'w, Obstacles>>,
    refuge: Res<'w, break_in::Refuge>,
    vehicles: Option<Res<'w, crate::vehicles::VehicleFleet>>,
    lang: Res<'w, Language>,
    nav: Res<'w, NavFields>,
    inventory: Option<Res<'w, crate::inventory::Inventory>>,
}

/// Scales an infected strike's physical damage and bite viral load for vehicle cover and worn tactical armor.
pub(crate) fn apply_infected_armor(
    dmg: f32,
    infection: f32,
    shielded: bool,
    armor_reduction: f32,
) -> (f32, f32) {
    let armor_mul = (1.0 - armor_reduction.clamp(0.0, 0.55)).clamp(0.45, 1.0);
    let out_dmg = dmg * if shielded { 0.35 } else { 1.0 } * armor_mul;
    let out_inf = if shielded { 0.0 } else { infection * armor_mul };
    (out_dmg, out_inf)
}

#[derive(SystemParam)]
struct ThinkOut<'w> {
    hits: MessageWriter<'w, PlayerHit>,
    callouts: MessageWriter<'w, Callout>,
    died: MessageWriter<'w, EnemyDied>,
    sound: MessageWriter<'w, crate::audio::SfxEvent>,
    notice: ResMut<'w, WorldNotice>,
    siege: ResMut<'w, siege::SiegeRuntime>,
}

fn infected_think(
    mut commands: Commands,
    w: ThinkWorld,
    mut out: ThinkOut,
    mut state: ResMut<GameState>,
    mut outbreak: ResMut<OutbreakState>,
    mut director: ResMut<OutbreakDirector>,
    mut player: Query<&mut Transform, (With<Player>, Without<Enemy>)>,
    mut enemies: Query<(Entity, &mut Enemy, &mut Transform, Has<Infected>), Without<Player>>,
    civilians: Query<
        (Entity, &Transform, &crate::human::Humanoid),
        (
            With<crate::human::Civilian>,
            Without<Enemy>,
            Without<Player>,
        ),
    >,
    mut last: Local<Option<Vec2>>,
) {
    let dt = w.time.delta_secs().min(0.1);
    if dt <= 0.0 {
        return;
    }
    let Ok(mut ptf) = player.single_mut() else {
        return;
    };
    let pp = ptf.translation.xz();
    let in_vehicle = w.vehicles.as_ref().and_then(|f| f.current());
    let speed = match in_vehicle {
        Some(v) => v.speed.abs(),
        None => last.map_or(0.0, |p| p.distance(pp) / dt),
    };
    *last = Some(pp);
    let st = &*w.stance;
    let sense = ai::Sense {
        dt,
        night: w.env.night,
        rain: w.env.rain,
        player: PlayerMark {
            pos: pp,
            alive: !state.over && state.hp > 0.0 && !st.upstairs,
            sneak: st.sneak,
            cover: st.cover,
            light: st.light,
            inside: st.inside,
            aim_h: if st.sneak { 0.9 } else { 1.25 },
            stealth: 0,
        },
        player_speed: if speed > 12.0 { 0.0 } else { speed },
        hideout: None,
        world: w.world.0.as_ref(),
    };
    let frame = director.frame;
    // Militia within reach of the crowd (they make noise and bleed like anyone).
    let soldiers: Vec<(Entity, Vec2)> = enemies
        .iter()
        .filter(|(_, e, _, inf)| {
            !inf && e.0.alive() && e.0.kind.is_soldier() && e.0.active(w.env.night)
        })
        .map(|(ent, e, _, _)| (ent, e.0.pos))
        .collect();
    let residents: Vec<(Entity, Vec2)> = civilians
        .iter()
        .map(|(e, t, _)| (e, t.translation.xz()))
        .collect();
    let mut bitten_residents: Vec<Entity> = Vec::new();
    let mut screams: Vec<Vec2> = Vec::new();
    let mut soldier_hits: Vec<(Entity, f32, Vec2)> = Vec::new();
    let mut strikes: Vec<(Vec2, ai::Strike)> = Vec::new();
    let mut spotted = false;
    // The nearest audible infected, for the crowd's groans (hunters first).
    let mut voice: Option<(f32, u32)> = None;
    let mut rng = Lcg(director.rng.0 ^ 0x5bd1_e995);
    out.siege.bangers.clear();
    for (_, mut enemy, mut tf, infected) in &mut enemies {
        if !infected {
            continue;
        }
        let s = &mut enemy.0;
        if !s.alive() {
            continue;
        }
        let d = s.pos.distance(pp);
        let mut sense_dt = dt;
        if d > LOD_NEAR {
            if (frame.wrapping_add(s.id)) % 3 != 0 {
                continue;
            }
            sense_dt = (dt * 3.0).min(0.25);
        }
        let c = ai::Sense {
            hideout: w.refuge.seen_by(s.pos),
            dt: sense_dt,
            ..sense
        };
        // Not hunting the player: a militia soldier close by is prey too.
        if s.state != SolState::Combat
            && let Some((target, at)) = soldiers
                .iter()
                .filter(|(_, at)| at.distance(s.pos) < 12.0)
                .min_by(|a, b| a.1.distance(s.pos).total_cmp(&b.1.distance(s.pos)))
                .copied()
            && c.world.shot_ray(s.pos, at, 1.5, 1.5, 0.6) >= 1.0
        {
            s.state = SolState::Investigate;
            s.target = Some(at);
            s.last_seen = None;
            s.timer = s.timer.max(6.0);
            if at.distance(s.pos) < 1.3 && s.m_cd <= 0.0 && s.stun <= 0.0 {
                s.m_cd = ai::spec(s.kind).map_or(1.5, |sp| sp.cooldown);
                soldier_hits.push((target, ai::strike_soldier(s, &mut rng), s.pos));
            }
        }
        // …and so is any resident still out on the street.
        if s.state != SolState::Combat
            && let Some((resident, at)) = residents
                .iter()
                .filter(|(e, at)| at.distance(s.pos) < 9.0 && !bitten_residents.contains(e))
                .min_by(|a, b| a.1.distance(s.pos).total_cmp(&b.1.distance(s.pos)))
                .copied()
            && c.world.shot_ray(s.pos, at, 1.5, 1.5, 0.6) >= 1.0
        {
            s.state = SolState::Investigate;
            s.target = Some(at);
            s.last_seen = None;
            s.timer = s.timer.max(6.0);
            if at.distance(s.pos) < 1.1 && s.m_cd <= 0.0 && s.stun <= 0.0 {
                s.m_cd = 2.5;
                bitten_residents.push(resident);
            }
        }
        let previous = s.pos;
        let result = ai::tick(s, &c, &mut rng);
        if let Some(obstacles) = w.obstacles.as_deref() {
            // No straight line to the goal: follow the navigation field instead.
            if let Some(goal) = result.goal {
                let step = s.pos - previous;
                let field = if s.post.is_some() {
                    w.nav
                        .siege
                        .as_ref()
                        .filter(|f| f.target.distance(goal) < 2.0)
                } else {
                    w.nav
                        .player
                        .as_ref()
                        .filter(|f| f.target.distance(goal) < 6.0)
                };
                if step.length_squared() > 1e-8
                    && let Some(field) = field
                    && !obstacles.los_static(previous, goal)
                    && let Some(dir) = field.direction(previous, obstacles)
                {
                    s.pos = previous + dir * step.length();
                    s.dir = dir.to_angle();
                }
            }
            s.pos = steer_around(obstacles, previous, s.pos, &mut s.slot, &mut s.dir);
        }
        if result.at_door {
            out.siege.bangers.push((s.kind, s.pos));
        }
        tf.translation.x = s.pos.x;
        tf.translation.z = s.pos.y;
        if let Some(strike) = result.strike {
            strikes.push((s.pos, strike));
        }
        if result.missed {
            out.sound.write(crate::audio::SfxEvent::Swish {
                dist: d,
                heavy: s.kind == EnemyKind::Brute,
            });
        }
        if result.scream {
            screams.push(s.pos);
        }
        spotted |= result.spotted;
        let heard = d * if s.state == SolState::Combat {
            0.5
        } else {
            1.0
        };
        if d < 30.0 && voice.is_none_or(|(best, _)| heard < best) {
            voice = Some((heard, s.id));
        }
        if result.spotted && d < 30.0 {
            out.sound.write(crate::audio::SfxEvent::Groan {
                dist: d,
                alt: s.id % 2 == 1,
            });
        }
    }
    director.groan_t -= dt;
    if director.groan_t <= 0.0 {
        director.groan_t = 1.1 + rng.next_f32() * 2.2;
        if let Some((heard, id)) = voice {
            out.sound.write(crate::audio::SfxEvent::Groan {
                dist: heard,
                alt: (id ^ director.frame) % 2 == 1,
            });
        }
    }
    director.rng = Lcg(rng.0 ^ 0x5bd1_e995);
    let lang = *w.lang;
    for at in &screams {
        for (_, mut enemy, _, infected) in &mut enemies {
            if infected {
                ai::answer_scream(&mut enemy.0, *at, &mut director.rng);
            }
        }
        out.callouts.write(Callout {
            pos: Vec3::new(at.x, 1.8, at.y),
            audible: false,
            text: tr(lang, "（刺耳的尖嘯）", "(a piercing scream)"),
        });
        out.sound.write(crate::audio::SfxEvent::Scream {
            dist: at.distance(pp),
        });
        if outbreak.first("scream") {
            out.notice.text = tr(
                lang,
                "尖嘯聲！附近的感染者全都被引過來了。先解決會尖叫的那個。",
                "A scream! Every infected nearby is coming. Silence the screamer first.",
            )
            .into();
        }
    }
    if spotted && outbreak.first("sighting") {
        out.notice.text = tr(
            lang,
            "感染者發現你了。槍聲會引來更多——能躲就躲，必要時用近戰。",
            "The infected have seen you. Gunfire draws more of them. Hide if you can; fight up close if you must.",
        )
        .into();
    }
    // A bitten resident goes down and gets back up as one of them, in the same clothes.
    for resident in bitten_residents {
        let Ok((entity, tf, humanoid)) = civilians.get(resident) else {
            continue;
        };
        let at = tf.translation.xz();
        let id = director.take_id();
        let s = new_infected(
            id,
            EnemyKind::Walker,
            at,
            director.rng.next_f32() * std::f32::consts::TAU,
        );
        let turned = spawn_infected(&mut commands, s);
        commands.entity(turned).insert(crate::human::Humanoid {
            opts: humanoid.opts.clone(),
            driver: crate::human::Driver::Infected,
        });
        commands.entity(entity).despawn();
        out.sound.write(crate::audio::SfxEvent::Hurt {
            dist: at.distance(pp),
        });
        if at.distance(pp) < 40.0 && outbreak.first("resident") {
            out.notice.text = tr(
                lang,
                "一名居民被咬倒，片刻後又搖搖晃晃地站了起來……",
                "A resident is dragged down, and a moment later staggers back to their feet...",
            )
            .into();
        }
    }
    for (target, dmg, from) in soldier_hits {
        if let Ok((entity, mut enemy, tf, _)) = enemies.get_mut(target)
            && crate::combat::soldier::damage(&mut enemy.0, dmg, from)
        {
            commands.entity(entity).insert(Body::new(enemy.0.kind));
            out.died.write(EnemyDied {
                id: enemy.0.id,
                kind: enemy.0.kind,
                pos: tf.translation,
            });
        }
    }
    for (from, strike) in strikes {
        if state.over || state.hp <= 0.0 {
            break;
        }
        // Inside a car the body and doors take it; on two wheels you are exposed.
        let shielded = in_vehicle.is_some_and(|v| !v.spec().two);
        let armor_red = w
            .inventory
            .as_deref()
            .map_or(0.0, crate::inventory::Inventory::armor_reduction);
        let bleed_prot = w
            .inventory
            .as_deref()
            .map_or(0.0, crate::inventory::Inventory::bleed_protection);
        let (dmg, inf_gain) =
            apply_infected_armor(strike.dmg, strike.infection, shielded, armor_red);
        state.hp -= dmg;
        state.stun = state.stun.max(strike.hold);
        let new_bleed = strike.bleed
            && !shielded
            && !state.bleed
            && (bleed_prot <= 0.0 || director.rng.next_f32() >= bleed_prot);
        state.bleed |= new_bleed;
        if in_vehicle.is_none() {
            let away = (pp - from).normalize_or_zero() * strike.knock;
            let kb = w.obstacles.as_deref().map_or(pp + away, |o| {
                crate::player::resolve_collisions(pp, pp + away, crate::player::PLAYER_RADIUS, o)
            });
            ptf.translation.x = kb.x;
            ptf.translation.z = kb.y;
        }
        out.hits.write(PlayerHit {
            dmg,
            cause: HitCause::Infected,
            bleed: new_bleed,
        });
        let bitten = inf_gain > 0.0 && !shielded;
        if bitten {
            outbreak.infect(inf_gain);
        }
        out.callouts.write(Callout {
            pos: ptf.translation + Vec3::Y * 1.8,
            audible: false,
            text: if bitten {
                tr(lang, "你被咬傷了！", "You were bitten!")
            } else {
                tr(lang, "你被抓傷了！", "You were clawed!")
            },
        });
        if bitten && outbreak.first("bite") {
            out.notice.text = tr(
                lang,
                "你被咬了，病毒開始在體內擴散。找到廣效抗病毒劑（藥局、醫療櫃、武裝人員身上）。",
                "You've been bitten and the virus is spreading. Find a broad-spectrum antiviral (pharmacies, medical shelves, militia kits).",
            )
            .into();
        }
    }
}

/// Militia not already fighting the survivor shoot infected that come close.
/// Their gunfire is noise like any other, so a checkpoint firefight draws more.
fn militia_defend(
    mut commands: Commands,
    time: Res<Time>,
    env: Res<CombatEnv>,
    world: Res<CombatWorldRes>,
    mut director: ResMut<OutbreakDirector>,
    mut enemies: Query<(Entity, &mut Enemy, &Transform, Has<Infected>)>,
    mut shots: MessageWriter<Gunshot>,
    mut died: MessageWriter<EnemyDied>,
) {
    const RANGE: f32 = 16.0;
    let dt = time.delta_secs();
    let infected: Vec<(Entity, Vec2)> = enemies
        .iter()
        .filter(|(_, e, _, inf)| *inf && e.0.alive())
        .map(|(entity, e, _, _)| (entity, e.0.pos))
        .collect();
    if infected.is_empty() {
        return;
    }
    let mut volleys: Vec<(Vec2, Entity, f32)> = Vec::new();
    for (_, mut enemy, _, inf) in &mut enemies {
        let s = &mut enemy.0;
        if inf
            || !s.kind.is_soldier()
            || !s.alive()
            || !s.active(env.night)
            || s.state == SolState::Combat
            || s.stun > 0.0
        {
            continue;
        }
        s.cd -= dt;
        if s.cd > 0.0 {
            continue;
        }
        let Some((target, at)) = infected
            .iter()
            .filter(|(_, at)| at.distance(s.pos) < RANGE)
            .min_by(|a, b| a.1.distance(s.pos).total_cmp(&b.1.distance(s.pos)))
            .copied()
        else {
            continue;
        };
        if world.0.shot_ray(s.pos, at, 1.4, 1.3, 1.0) < 1.0 {
            continue;
        }
        let d = at - s.pos;
        s.dir = d.y.atan2(d.x);
        s.cd = 0.9 + director.rng.next_f32() * 0.6;
        let hit = director.rng.next_f32() < (0.75 - d.length() / 40.0).max(0.3);
        let dmg = if hit {
            28.0 + director.rng.next_f32() * 16.0
        } else {
            0.0
        };
        volleys.push((s.pos, target, dmg));
    }
    for (from, target, dmg) in volleys {
        let Ok((entity, mut enemy, tf, _)) = enemies.get_mut(target) else {
            continue;
        };
        let to = enemy.0.pos;
        crate::combat::tracer(
            &mut commands,
            Vec3::new(from.x, 1.2, from.y),
            Vec3::new(to.x, 1.1, to.y),
        );
        shots.write(Gunshot {
            pos: Vec3::new(from.x, 1.4, from.y),
            by_player: false,
            fam: crate::combat::tuning::GunFam::Rifle,
        });
        if dmg > 0.0 && crate::combat::soldier::damage(&mut enemy.0, dmg, from) {
            commands.entity(entity).insert(Body::new(enemy.0.kind));
            died.write(EnemyDied {
                id: enemy.0.id,
                kind: enemy.0.kind,
                pos: tf.translation,
            });
        }
        let mut rng = Lcg(director.rng.0);
        crate::combat::soldier::noise(
            enemies
                .iter_mut()
                .filter(|(_, _, _, inf)| *inf)
                .map(|(_, e, _, _)| &mut e.into_inner().0),
            from,
            crate::combat::tuning::NOISE_SOL_SHOT,
            env.rain,
            env.night,
            &mut rng,
        );
        director.rng = rng;
    }
}

/// Moves with collision, and when a wall or car stops most of the step, tries
/// turning away from it (keeping a preferred side so the infected follows a
/// wall instead of jittering). There is no path planning: a dead-end courtyard
/// can still hold them, which reads as an infected that lost the way.
fn steer_around(
    obstacles: &Obstacles,
    from: Vec2,
    to: Vec2,
    side: &mut usize,
    dir: &mut f32,
) -> Vec2 {
    let moved = obstacles.move_circle(from, to, INFECTED_RADIUS);
    let want = to - from;
    let len = want.length();
    if len < 1e-4 || moved.distance(from) >= len * 0.45 {
        return moved;
    }
    let ahead = want / len;
    let prefer = if side.is_multiple_of(2) { 1.0 } else { -1.0 };
    for angle in [0.55_f32, 1.1, 1.65, 2.2] {
        for sign in [prefer, -prefer] {
            let turned = Vec2::from_angle(angle * sign).rotate(ahead);
            let probe = obstacles.move_circle(from, from + turned * len, INFECTED_RADIUS);
            if probe.distance(from) >= len * 0.6 {
                if sign != prefer {
                    *side += 1;
                }
                *dir = turned.y.atan2(turned.x);
                return probe;
            }
        }
    }
    moved
}

/// Keeps a crowd from collapsing onto one point.
fn separate_infected(
    obstacles: Option<Res<Obstacles>>,
    mut q: Query<(&mut Enemy, &mut Transform), With<Infected>>,
) {
    use std::collections::HashMap;
    const CELL: f32 = 1.5;
    const GAP: f32 = 0.72;
    let cell = |p: Vec2| ((p.x / CELL).floor() as i32, (p.y / CELL).floor() as i32);
    let mut grid: HashMap<(i32, i32), Vec<Vec2>> = HashMap::new();
    for (enemy, _) in &q {
        if enemy.0.alive() {
            grid.entry(cell(enemy.0.pos)).or_default().push(enemy.0.pos);
        }
    }
    for (mut enemy, mut tf) in &mut q {
        let s = &mut enemy.0;
        if !s.alive() {
            continue;
        }
        let p = s.pos;
        let key = cell(p);
        let mut push = Vec2::ZERO;
        for dx in -1..=1 {
            for dz in -1..=1 {
                for o in grid.get(&(key.0 + dx, key.1 + dz)).into_iter().flatten() {
                    let d = p - *o;
                    let l = d.length();
                    if l > 1e-4 && l < GAP {
                        push += d / l * (GAP - l) * 0.5;
                    }
                }
            }
        }
        if push != Vec2::ZERO {
            let to = p + push.clamp_length_max(0.2);
            s.pos = obstacles
                .as_deref()
                .map_or(to, |o| o.move_circle(p, to, INFECTED_RADIUS));
            tf.translation.x = s.pos.x;
            tf.translation.z = s.pos.y;
        }
    }
}

/// A moving vehicle runs the infected down.
fn vehicle_ram(
    mut commands: Commands,
    mut fleet: Option<ResMut<crate::vehicles::VehicleFleet>>,
    mut state: ResMut<GameState>,
    mut q: Query<(Entity, &mut Enemy, &mut Transform), With<Infected>>,
    mut died: MessageWriter<EnemyDied>,
    mut sound: MessageWriter<crate::audio::SfxEvent>,
) {
    let Some(fleet) = fleet.as_deref_mut() else {
        return;
    };
    let Some(v) = fleet.current_mut() else { return };
    let speed = v.speed.abs();
    if speed < 3.0 {
        return;
    }
    let at = v.position();
    let reach = v.spec().length * 0.5 + 0.55;
    let armored = v.spec().armored;
    for (entity, mut enemy, mut tf) in &mut q {
        let s = &mut enemy.0;
        if !s.alive() || s.pos.distance(at) > reach {
            continue;
        }
        let dmg = speed * if armored { 30.0 } else { 15.0 };
        let away = (s.pos - at).normalize_or(Vec2::X);
        if crate::combat::soldier::damage(s, dmg, at) {
            state.kills += 1;
            commands.entity(entity).insert(Body::new(s.kind));
            died.write(EnemyDied {
                id: s.id,
                kind: s.kind,
                pos: tf.translation,
            });
        }
        s.pos += away * 1.2;
        tf.translation.x = s.pos.x;
        tf.translation.z = s.pos.y;
        sound.write(crate::audio::SfxEvent::MeleeHit {
            dist: 0.0,
            blunt: true,
        });
        if !armored {
            v.engine = (v.engine
                - if s.kind == EnemyKind::Brute {
                    0.04
                } else {
                    0.006
                })
            .max(0.05);
            v.speed *= if s.kind == EnemyKind::Brute {
                0.4
            } else {
                0.92
            };
        }
    }
}

/// Player gunfire builds heat; enough of it pulls a horde (see [`director`]).
fn noise_heat(mut shots: MessageReader<Gunshot>, mut director: ResMut<OutbreakDirector>) {
    for shot in shots.read() {
        if shot.by_player {
            director.heat += HEAT_SHOT;
        }
    }
}

#[derive(SystemParam)]
struct Body2<'w> {
    difficulty: Res<'w, OutbreakDifficulty>,
    game: ResMut<'w, GameState>,
    needs: Option<ResMut<'w, PlayerNeeds>>,
    notice: ResMut<'w, WorldNotice>,
    lang: Res<'w, Language>,
}

/// The infection runs on the campaign clock (sleeping and fast time included).
fn infection_clock(
    flow: Option<Res<State<GameFlow>>>,
    campaign: Option<Res<Campaign>>,
    mut outbreak: ResMut<OutbreakState>,
    mut body: Body2,
) {
    let (Some(flow), Some(campaign)) = (flow, campaign) else {
        return;
    };
    if *flow.get() != GameFlow::Playing || body.game.over {
        outbreak.last_min = None;
        return;
    }
    let now = campaign.game_min;
    let Some(before) = outbreak.last_min.replace(now) else {
        return;
    };
    let minutes = now - before;
    if !(0.0..=180.0).contains(&minutes) {
        return;
    }
    let stage = outbreak.stage();
    let speed = body.difficulty.infection_speed;
    let (hp, thirst, fatigue) = outbreak.advance_at(minutes, now, speed);
    if hp != 0.0 {
        body.game.hp = (body.game.hp + hp).max(0.0);
    }
    if let Some(needs) = body.needs.as_deref_mut() {
        needs.thirst = (needs.thirst + thirst).clamp(0.0, 100.0);
        needs.fatigue = (needs.fatigue + fatigue).clamp(0.0, 100.0);
    }
    let lang = *body.lang;
    let next = outbreak.stage();
    if next > stage {
        let (key, zh, en) = match next {
            Stage::Fever => (
                "stage:fever",
                "你開始發燒、口乾舌燥。感染進入發燒期。",
                "You are running a fever and your mouth is dry. The infection has reached the fever stage.",
            ),
            Stage::Severe => (
                "stage:severe",
                "四肢發冷、視線模糊。感染正在惡化——再不用藥就來不及了。",
                "Your limbs are cold and your sight blurs. The infection is worsening; you need the antiviral now.",
            ),
            Stage::Terminal => (
                "stage:terminal",
                "你聽見自己的心跳越來越慢……感染已到末期。",
                "Your heartbeat is slowing... The infection is terminal.",
            ),
            _ => ("", "", ""),
        };
        if !key.is_empty() && outbreak.first(key) {
            body.notice.text = tr(lang, zh, en).into();
        }
    }
    if outbreak.turned && body.game.hp > 0.0 {
        body.game.hp = 0.0;
        body.notice.text = tr(lang, "你屍變了。", "You have turned.").into();
    }
}

fn treatments(
    mut used: MessageReader<ItemConsumed>,
    campaign: Option<Res<Campaign>>,
    mut outbreak: ResMut<OutbreakState>,
    mut notice: ResMut<WorldNotice>,
    lang: Res<Language>,
) {
    let now = campaign.map_or(0.0, |c| c.game_min);
    for ItemConsumed(id) in used.read() {
        if id == "antiviral" && outbreak.infection <= 0.0 {
            notice.text = tr(
                *lang,
                "你沒有被感染，藥劑沒有作用。",
                "You are not infected; the antiviral did nothing.",
            )
            .into();
        } else if outbreak.treat(id, now) {
            notice.text = match id.as_str() {
                "antiviral" => format!(
                    "{} {:.0}%",
                    tr(
                        *lang,
                        "抗病毒劑壓下了病程，接下來十小時不會惡化。感染",
                        "The antiviral pushes the infection back and holds it for ten hours. Infection",
                    ),
                    outbreak.infection
                ),
                _ => format!(
                    "{} {:.0}%",
                    tr(*lang, "清理了傷口。感染", "You clean the wound. Infection"),
                    outbreak.infection
                ),
            };
        }
    }
}

/// Counts infected deaths and attributes the survivor's share of them: the
/// frame's rise in `GameState.kills`, up to the infected deaths seen that frame.
fn count_down(
    mut died: MessageReader<EnemyDied>,
    mut outbreak: ResMut<OutbreakState>,
    state: Res<GameState>,
    mut last: Local<Option<u32>>,
) {
    let fallen = died.read().filter(|d| d.kind.is_infected()).count() as u32;
    outbreak.infected_down = outbreak.infected_down.saturating_add(fallen);
    let rise = last.map_or(0, |k| state.kills.saturating_sub(k));
    *last = Some(state.kills);
    outbreak.player_infected_kills = outbreak
        .player_infected_kills
        .saturating_add(rise.min(fallen))
        .min(state.kills);
}

#[cfg(test)]
mod tests;
