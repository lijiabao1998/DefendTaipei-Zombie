//! Wave 4: the shelter under siege.
//!
//! Every night three waves of infected come for the shelter (22:30, 01:30,
//! 04:00). They gather at the home door and batter it. The door's integrity
//! comes from the door itself, the "board up the windows" upgrade and the
//! hammer-and-plank barricade; planks repair it. When it breaks, the infected
//! pour in and the companions inside can be bitten.
//!
//! - With the survivor nearby a wave is **live**: real infected walk to the
//!   door (by the navigation field), bang on it and break in.
//! - With the survivor away a wave is **resolved at once**: the door takes the
//!   wave's damage and, if it breaks, the companions take their chances.
//!
//! A bitten companion carries the same infection as the survivor. The
//! antiviral pushes it back and holds it; isolation stops a turning companion
//! from taking anyone with them. Nothing cures it.

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::city::Lcg;
use crate::combat::EnemyKind;
use crate::i18n::{Language, tr};
use crate::inventory::Inventory;
use crate::map::{Obstacles, data::Door};
use crate::survival::{Shelter, Stash, Survivor, Upgrade};

pub const DOOR_BASE: f32 = 60.0;
/// "Board up the windows" (the existing shelter upgrade) also braces the door.
pub const DOOR_BOARDS: f32 = 60.0;
/// The hammer-and-plank barricade across the doorway.
pub const DOOR_BARRICADE: f32 = 50.0;
pub const REPAIR_PER_PLANK: f32 = 30.0;
/// The survivor counts as "home" for a live wave within this range of the door.
pub const LIVE_RANGE: f32 = 75.0;
/// A wave older than this when first noticed (e.g. after fast sleep) is resolved off-screen.
const WAVE_GRACE_MIN: f32 = 90.0;

/// One companion's infection, kept beside (not inside) the shelter record so
/// the verified shelter day simulation is untouched.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CompanionInfection {
    pub id: String,
    pub infection: f32,
    /// Game minute until which an antiviral holds it.
    pub held_until: f32,
    pub isolated: bool,
}

impl CompanionInfection {
    pub fn is_valid(&self) -> bool {
        !self.id.is_empty()
            && self.id.len() <= 16
            && (0.0..=100.0).contains(&self.infection)
            && self.held_until.is_finite()
            && self.held_until >= 0.0
    }
}

/// The home door's integrity cap.
pub fn door_max(boards: bool, barricaded: bool) -> f32 {
    DOOR_BASE
        + if boards { DOOR_BOARDS } else { 0.0 }
        + if barricaded { DOOR_BARRICADE } else { 0.0 }
}

/// The night that starts on `day` (1-based) brings waves at these game minutes.
pub fn wave_minutes(day: u32) -> [f32; 3] {
    let base = (day.max(1) - 1) as f32 * 1440.0;
    [
        base + 22.5 * 60.0,
        base + 1440.0 + 1.5 * 60.0,
        base + 1440.0 + 4.0 * 60.0,
    ]
}

/// Next strictly future wave, including the early-morning waves of the prior night.
pub(crate) fn next_wave_minute(now: f32) -> Option<u32> {
    if !now.is_finite() || now < 0.0 {
        return None;
    }
    let day = ((now / 1440.0).floor() as u32).saturating_add(1);
    (day.saturating_sub(1).max(1)..=day.saturating_add(1))
        .flat_map(wave_minutes)
        .find(|minute| *minute > now)
        .map(|minute| minute as u32)
}

/// The wave that has come due at `now` and has not been handled, as
/// (id, minute, stale). A stale wave was missed by more than the grace time
/// (fast sleep, loading) and is resolved off-screen.
pub fn due_wave(now: f32, done: &[u32]) -> Option<(u32, f32, bool)> {
    if !now.is_finite() || now < 0.0 {
        return None;
    }
    let day = (now / 1440.0).floor() as u32 + 1;
    let mut due = None;
    for d in day.saturating_sub(1).max(1)..=day {
        for minute in wave_minutes(d) {
            let id = minute as u32;
            if minute <= now && !done.contains(&id) {
                due = Some((id, minute, now - minute > WAVE_GRACE_MIN));
            }
        }
    }
    due
}

/// Infected in one wave: a handful on the first night, a crowd by the last.
pub fn wave_size(day: u32, lights: bool, density: f32) -> usize {
    let base = 3.0 + 3.0 * (day.clamp(1, 8) - 1) as f32;
    let n = base * if lights { 1.25 } else { 1.0 } * density.clamp(0.25, 3.0);
    (n.round() as usize).max(2)
}

/// Door damage per second from one infected battering it.
pub fn bang_dps(kind: EnemyKind) -> f32 {
    match kind {
        EnemyKind::Brute => 7.0,
        EnemyKind::Runner => 1.0,
        EnemyKind::Screamer => 0.6,
        _ => 1.6,
    }
}

/// Damage a wave does to the door when the survivor is not there to see it.
pub fn offscreen_damage(size: usize, barricaded: bool) -> f32 {
    size as f32 * 7.0 * if barricaded { 0.6 } else { 1.0 }
}

/// Chance that a breach reaches a given companion.
pub fn breach_bite_chance(size: usize) -> f32 {
    (0.3 + size as f32 * 0.02).min(0.8)
}

/// Repairs the door with one plank from the pack.
pub fn repair_door(damage: &mut f32, inventory: &mut Inventory) -> Result<f32, RepairError> {
    if *damage <= 0.0 {
        return Err(RepairError::Intact);
    }
    if !inventory.take("plank", 1) {
        return Err(RepairError::NoPlank);
    }
    let fixed = damage.min(REPAIR_PER_PLANK);
    *damage -= fixed;
    Ok(fixed)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RepairError {
    Intact,
    NoPlank,
}

impl RepairError {
    pub fn message(self, lang: Language) -> &'static str {
        match self {
            Self::Intact => tr(lang, "門完好，不需要修。", "The door is sound."),
            Self::NoPlank => tr(
                lang,
                "背包裡沒有木板可以修門。",
                "You have no plank to repair the door.",
            ),
        }
    }
}

/// A bite reached companion `id`.
pub fn bite_companion(list: &mut Vec<CompanionInfection>, id: &str, amount: f32) {
    if let Some(c) = list.iter_mut().find(|c| c.id == id) {
        c.infection = (c.infection + amount).min(100.0);
    } else {
        list.push(CompanionInfection {
            id: id.to_owned(),
            infection: amount.min(100.0),
            ..default()
        });
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TreatError {
    NotInfected,
    NoAntiviral,
}

impl TreatError {
    pub fn message(self, lang: Language) -> &'static str {
        match self {
            Self::NotInfected => tr(lang, "這個人沒有被感染。", "They are not infected."),
            Self::NoAntiviral => tr(
                lang,
                "背包和存糧裡都沒有廣效抗病毒劑。",
                "There is no broad-spectrum antiviral in your pack or the stockpile.",
            ),
        }
    }
}

/// Gives companion `id` an antiviral from the pack, or else the stockpile.
pub fn treat_companion(
    list: &mut [CompanionInfection],
    id: &str,
    inventory: &mut Inventory,
    stash: &mut Stash,
    now: f32,
) -> Result<f32, TreatError> {
    let Some(c) = list.iter_mut().find(|c| c.id == id && c.infection > 0.0) else {
        return Err(TreatError::NotInfected);
    };
    if !inventory.take("antiviral", 1) && !stash.take("antiviral", 1) {
        return Err(TreatError::NoAntiviral);
    }
    c.infection = (c.infection - super::ANTIVIRAL_DROP).max(0.0);
    c.held_until = c.held_until.max(now + super::ANTIVIRAL_HOLD_MIN);
    Ok(c.infection)
}

/// Flips isolation for companion `id`; returns the new state.
pub fn toggle_isolation(list: &mut [CompanionInfection], id: &str) -> Option<bool> {
    let c = list.iter_mut().find(|c| c.id == id && c.infection > 0.0)?;
    c.isolated = !c.isolated;
    Some(c.isolated)
}

/// What happened to one companion's infection over some game minutes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompanionTurn {
    None,
    Turned { isolated: bool },
}

/// Advances a companion's infection like the survivor's; returns whether they turned.
pub fn advance_companion(
    c: &mut CompanionInfection,
    minutes: f32,
    now: f32,
    speed: f32,
) -> CompanionTurn {
    if minutes <= 0.0 || c.infection <= 0.0 || c.infection >= 100.0 {
        return CompanionTurn::None;
    }
    let start = now - minutes;
    let free = (now - c.held_until.max(start)).clamp(0.0, minutes) / 60.0;
    c.infection =
        (c.infection + super::growth_per_hour(c.infection) * speed.max(0.0) * free).min(100.0);
    if c.infection >= 100.0 {
        CompanionTurn::Turned {
            isolated: c.isolated,
        }
    } else {
        CompanionTurn::None
    }
}

/// Companions who can be bitten right now (present, alive, not isolated).
pub fn exposed(group: &[Survivor], list: &[CompanionInfection]) -> Vec<String> {
    group
        .iter()
        .filter(|g| g.here && !g.dead)
        .filter(|g| !list.iter().any(|c| c.id == g.id && c.isolated))
        .map(|g| g.id.clone())
        .collect()
}

/// The default residential shelter building's door: exact entrance of
/// [`crate::worldplay::start_home_bld`].
pub fn home_door() -> Option<(u32, Door)> {
    static HOME: std::sync::OnceLock<Option<(u32, Door)>> = std::sync::OnceLock::new();
    *HOME.get_or_init(|| {
        let world = crate::map::world();
        let b = crate::worldplay::start_home_bld(world);
        b.door.map(|d| (b.id, d))
    })
}

/// Resolves the door protecting `shelter.home` (e.g. Nurse hospital dorm vs Office home).
pub fn home_door_for(home: Option<[f32; 2]>) -> Option<(u32, Door)> {
    if let Some(pos) = home {
        let p = Vec2::from_array(pos);
        let world = crate::map::world();
        if let Some((id, d)) = world.live_bld_at(p).and_then(|b| b.door.map(|d| (b.id, d))) {
            return Some((id, d));
        }
    }
    home_door()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ShelterCover {
    Outside,
    DoorOpen,
    DoorClosed,
}

pub(crate) fn shelter_cover(
    obstacles: &Obstacles,
    home: Option<[f32; 2]>,
    pos: Vec2,
) -> Option<ShelterCover> {
    let (id, _) = home_door_for(home)?;
    Some(
        if !obstacles
            .world()
            .indoor_bld_at(pos)
            .is_some_and(|b| b.id == id)
        {
            ShelterCover::Outside
        } else if obstacles.doors().is_open(id) {
            ShelterCover::DoorOpen
        } else {
            ShelterCover::DoorClosed
        },
    )
}

impl ShelterCover {
    pub(crate) fn unsafe_night_notice(self, lang: Language) -> Option<&'static str> {
        match self {
            Self::Outside => Some(tr(
                lang,
                "你還在避難所外，先進屋關門。",
                "Still outside. Go in and close the shelter door.",
            )),
            Self::DoorOpen => Some(tr(
                lang,
                "避難所的門還開著，先關門。",
                "The shelter door is open. Close it first.",
            )),
            Self::DoorClosed => None,
        }
    }
}

/// Being within reach of the shelter's supplies is not the same as taking cover.
pub(crate) fn shelter_night_warning(
    shelter: &Shelter,
    obstacles: &Obstacles,
    pos: Vec2,
    night: bool,
    lang: Language,
) -> Option<&'static str> {
    if night && shelter.at_home(pos.to_array()) {
        shelter_cover(obstacles, shelter.home, pos)?.unsafe_night_notice(lang)
    } else {
        None
    }
}

/// Where a besieging infected stands to batter the door.
pub fn door_outside(door: Door) -> Vec2 {
    door.p + door.n * 1.3
}

/// The door's current cap for this shelter.
pub fn shelter_door_max(shelter: &Shelter, barricaded: bool) -> f32 {
    door_max(shelter.has(Upgrade::Boards), barricaded)
}

/// Resolves a wave the survivor was not there for. Returns the log lines.
pub fn resolve_offscreen(
    damage: &mut f32,
    max: f32,
    size: usize,
    barricaded: bool,
    group: &[Survivor],
    list: &mut Vec<CompanionInfection>,
    rng: &mut Lcg,
    lang: Language,
) -> (bool, Vec<String>) {
    let mut log = Vec::new();
    let before = *damage;
    *damage = (*damage + offscreen_damage(size, barricaded)).min(max);
    let breached = before < max && *damage >= max;
    if !breached {
        log.push(
            tr(
                lang,
                "夜裡感染者撞了避難所的門，門撐住了。",
                "Infected battered the shelter door in the night. It held.",
            )
            .to_owned(),
        );
        return (false, log);
    }
    log.push(
        tr(
            lang,
            "感染者撞破了避難所的門！",
            "The infected broke down the shelter door!",
        )
        .to_owned(),
    );
    let chance = breach_bite_chance(size);
    for id in exposed(group, list) {
        if rng.next_f32() < chance {
            bite_companion(list, &id, 20.0 + rng.next_f32() * 15.0);
            let name = group
                .iter()
                .find(|g| g.id == id)
                .map_or(id.as_str(), |g| g.name(lang))
                .to_owned();
            log.push(match lang {
                Language::ZhTw => format!("{name}被咬傷了。"),
                Language::En => format!("{name} was bitten."),
            });
        }
    }
    (true, log)
}

// ── Systems ─────────────────────────────────────────────────────────────

/// Siege runtime (not saved): who is battering the door this frame.
#[derive(Resource, Default)]
pub struct SiegeRuntime {
    pub bangers: Vec<(EnemyKind, Vec2)>,
    bang_sound: f32,
    bite_t: f32,
    warned_wave: Option<u32>,
    current_wave: Option<u32>,
}

/// Breaks the shelter door open (barricade and all) and records it.
fn break_door(
    obstacles: &crate::map::Obstacles,
    progress: &mut crate::worldplay::ScavengeState,
    id: u32,
) {
    obstacles.doors().set_barricaded(id, false);
    obstacles.doors().set_open(id, true);
    progress.closed_doors = obstacles.doors().closed_ids();
    progress.barricaded_doors = obstacles.doors().barricaded_ids();
}

#[derive(bevy::ecs::system::SystemParam)]
pub(super) struct SiegeWorld<'w> {
    campaign: Option<ResMut<'w, crate::game_flow::Campaign>>,
    env: Res<'w, crate::survival::ShelterEnvironment>,
    shelter: ResMut<'w, Shelter>,
    outbreak: ResMut<'w, super::OutbreakState>,
    director: ResMut<'w, super::OutbreakDirector>,
    difficulty: Res<'w, super::OutbreakDifficulty>,
    obstacles: Option<Res<'w, crate::map::Obstacles>>,
    progress: ResMut<'w, crate::worldplay::ScavengeState>,
    nav: ResMut<'w, super::NavFields>,
    notice: ResMut<'w, crate::worldplay::WorldNotice>,
    lang: Res<'w, Language>,
    runtime: ResMut<'w, SiegeRuntime>,
}

/// Starts each night's waves: live around a survivor who is home, resolved
/// at once otherwise.
pub(super) fn siege_schedule(
    mut commands: Commands,
    mut w: SiegeWorld,
    player: Query<&Transform, With<crate::player::Player>>,
) {
    if !w.director.enabled {
        return;
    }
    let (Some(campaign), Some(obstacles)) = (w.campaign.as_deref(), w.obstacles.as_deref()) else {
        return;
    };
    let now = campaign.game_min;
    let Some((wave, _, stale)) = due_wave(now, &w.outbreak.siege_waves) else {
        return;
    };
    w.outbreak.siege_waves.push(wave);
    let excess = w.outbreak.siege_waves.len().saturating_sub(24);
    w.outbreak.siege_waves.drain(..excess);
    let Some((door_id, door)) = home_door_for(w.shelter.home) else {
        return;
    };
    let lang = *w.lang;
    let barricaded = obstacles.doors().is_barricaded(door_id);
    let max = shelter_door_max(&w.shelter, barricaded);
    let size = wave_size(w.shelter.day, w.env.power, w.difficulty.density);
    let here = player.single().map(|t| t.translation.xz()).ok();
    let live = !stale && here.is_some_and(|p| p.distance(door.p) < LIVE_RANGE);
    if live {
        let outside = door_outside(door);
        let mut rng = Lcg(w.director.rng.0 ^ u64::from(wave));
        let side = rng.next_f32() * std::f32::consts::TAU;
        for _ in 0..size {
            let Some(p) = super::spot_around(&mut rng, outside, side, None, obstacles, 28.0, 48.0)
            else {
                continue;
            };
            let kind = super::pick_kind(w.shelter.day, true, rng.next_f32());
            let id = w.director.take_id();
            let mut s = super::new_infected(id, kind, p, (outside - p).to_angle());
            s.post = Some(outside);
            s.state = crate::combat::soldier::SolState::Investigate;
            s.target = Some(outside);
            s.timer = 600.0;
            super::spawn_infected(&mut commands, s);
        }
        w.director.rng = Lcg(rng.0);
        w.nav
            .set_siege(super::nav::FlowField::build(obstacles, outside, 55.0, 1.5));
        w.runtime.current_wave = Some(wave);
        w.notice.text = tr(
            lang,
            "門外傳來拖行的腳步聲……感染者朝避難所聚過來了。關好門，準備木板。",
            "Dragging footsteps outside... The infected are converging on the shelter. Shut the door and ready your planks.",
        )
        .into();
        return;
    }
    let mut rng = Lcg(w.director.rng.0 ^ 0x51e6e ^ u64::from(wave));
    let group = w.shelter.group.clone();
    let mut damage = w.outbreak.door_damage;
    let mut list = std::mem::take(&mut w.outbreak.companions);
    let (breached, log) = resolve_offscreen(
        &mut damage,
        max,
        size,
        barricaded,
        &group,
        &mut list,
        &mut rng,
        lang,
    );
    w.outbreak.companions = list;
    w.outbreak.door_damage = damage;
    if breached {
        w.outbreak.breaches += 1;
        break_door(obstacles, &mut w.progress, door_id);
    }
    for line in log.iter().rev() {
        w.shelter.log.insert(0, line.clone());
    }
    w.shelter.log.truncate(30);
    if !log.is_empty() {
        w.notice.text = match lang {
            Language::ZhTw => format!("（避難所）{}", log.join("")),
            Language::En => format!("(Shelter) {}", log.join(" ")),
        };
    }
}

/// Applies the battering, breaks the door, lets the attackers in, keeps a
/// broken door from closing and sends the crowd away at dawn.
pub(super) fn siege_doors(
    time: Res<Time>,
    mut w: SiegeWorld,
    player: Query<&Transform, With<crate::player::Player>>,
    mut infected: Query<&mut crate::combat::Enemy, With<super::Infected>>,
    mut sound: MessageWriter<crate::audio::SfxEvent>,
) {
    let Some(obstacles) = w.obstacles.as_deref() else {
        return;
    };
    let Some((door_id, door)) = home_door_for(w.shelter.home) else {
        return;
    };
    let lang = *w.lang;
    let dt = time.delta_secs();
    let open = obstacles.doors().is_open(door_id);
    let barricaded = obstacles.doors().is_barricaded(door_id);
    let max = shelter_door_max(&w.shelter, barricaded);
    let here = player
        .single()
        .map(|t| t.translation.xz())
        .unwrap_or(door.p);
    let inside = door.p - door.n * 3.0;
    let release = |infected: &mut Query<&mut crate::combat::Enemy, With<super::Infected>>,
                   into: Option<Vec2>| {
        for mut e in infected.iter_mut() {
            let s = &mut e.0;
            if s.post.take().is_some()
                && s.alive()
                && let Some(p) = into
            {
                s.state = crate::combat::soldier::SolState::Investigate;
                s.target = Some(p);
                s.timer = 40.0;
                s.alert = s.alert.max(0.8);
            }
        }
    };
    // Dawn: the siege lifts.
    if let Some(campaign) = w.campaign.as_deref()
        && !crate::survival::is_night(f64::from(campaign.game_min))
    {
        release(&mut infected, None);
        w.runtime.current_wave = None;
        return;
    }
    if open {
        // An open (or broken) doorway: nothing to batter, so they come in.
        if infected.iter().any(|e| e.0.post.is_some()) {
            release(&mut infected, Some(inside));
        }
        return;
    }
    // A broken door cannot be closed until it is repaired.
    if w.outbreak.door_damage >= max {
        obstacles.doors().set_barricaded(door_id, false);
        obstacles.doors().set_open(door_id, true);
        w.progress.closed_doors = obstacles.doors().closed_ids();
        w.progress.barricaded_doors = obstacles.doors().barricaded_ids();
        w.notice.text = tr(
            lang,
            "門被撞壞了，關不上。用木板修好才能再關。",
            "The door is broken and will not close. Repair it with planks first.",
        )
        .into();
        return;
    }
    if w.runtime.bangers.is_empty() {
        return;
    }
    let dps: f32 = w.runtime.bangers.iter().map(|(k, _)| bang_dps(*k)).sum();
    w.outbreak.door_damage = (w.outbreak.door_damage + dps * dt).min(max);
    w.runtime.bang_sound -= dt;
    if w.runtime.bang_sound <= 0.0 {
        w.runtime.bang_sound = 0.45;
        sound.write(crate::audio::SfxEvent::MeleeHit {
            dist: here.distance(door.p),
            blunt: true,
        });
    }
    if w.runtime.warned_wave != w.runtime.current_wave.or(Some(0)) {
        w.runtime.warned_wave = w.runtime.current_wave.or(Some(0));
        w.notice.text = format!(
            "{} {:.0}/{:.0}",
            tr(
                lang,
                "牠們在撞避難所的門！門的耐久",
                "They are battering the shelter door! Door",
            ),
            (max - w.outbreak.door_damage).max(0.0),
            max
        );
        // Nobody sleeps through this.
        if let Some(campaign) = w.campaign.as_deref_mut() {
            campaign.sleeping = false;
            campaign.speed = 1;
        }
    }
    if w.outbreak.door_damage >= max {
        w.outbreak.breaches += 1;
        break_door(obstacles, &mut w.progress, door_id);
        release(&mut infected, Some(inside));
        w.notice.text = tr(
            lang,
            "門被撞開了！牠們要進來了！",
            "The door gives way! They are coming in!",
        )
        .into();
        sound.write(crate::audio::SfxEvent::Barricade {
            remove: true,
            dist: here.distance(door.p),
        });
    }
}

/// Infected inside the shelter bite the companions they reach.
pub(super) fn siege_bites(
    time: Res<Time>,
    mut w: SiegeWorld,
    infected: Query<&crate::combat::Enemy, With<super::Infected>>,
) {
    let Some((door_id, _)) = home_door_for(w.shelter.home) else {
        return;
    };
    let world = crate::map::world();
    let inside = infected
        .iter()
        .filter(|e| e.0.alive() && world.bld_at(e.0.pos).is_some_and(|b| b.id == door_id))
        .count();
    if inside == 0 {
        w.runtime.bite_t = 0.0;
        return;
    }
    w.runtime.bite_t += time.delta_secs();
    if w.runtime.bite_t < 2.5 {
        return;
    }
    w.runtime.bite_t = 0.0;
    let mut rng = Lcg(w.director.rng.0 ^ 0xb17e);
    w.director.rng = Lcg(w
        .director
        .rng
        .0
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1));
    if rng.next_f32() > (0.12 * inside as f32).min(0.6) {
        return;
    }
    let lang = *w.lang;
    let group = w.shelter.group.clone();
    let exposed = exposed(&group, &w.outbreak.companions);
    if exposed.is_empty() {
        return;
    }
    let id = exposed[(rng.next_f32() * exposed.len() as f32) as usize % exposed.len()].clone();
    bite_companion(
        &mut w.outbreak.companions,
        &id,
        20.0 + rng.next_f32() * 15.0,
    );
    let name = group
        .iter()
        .find(|g| g.id == id)
        .map_or(id.clone(), |g| g.name(lang).to_owned());
    let line = match lang {
        Language::ZhTw => format!("{name}被咬了！"),
        Language::En => format!("{name} has been bitten!"),
    };
    w.shelter.log.insert(0, line.clone());
    w.shelter.log.truncate(30);
    w.notice.text = line;
}

/// Companion infection runs on the campaign clock, like the survivor's.
pub(super) fn companion_clock(
    mut commands: Commands,
    flow: Option<Res<State<crate::game_flow::GameFlow>>>,
    mut w: SiegeWorld,
    player: Query<&Transform, With<crate::player::Player>>,
    mut last: Local<Option<f32>>,
) {
    let (Some(flow), Some(campaign)) = (flow, w.campaign.as_deref()) else {
        return;
    };
    if *flow.get() != crate::game_flow::GameFlow::Playing {
        *last = None;
        return;
    }
    let now = campaign.game_min;
    let Some(before) = last.replace(now) else {
        return;
    };
    let minutes = now - before;
    if !(0.0..=180.0).contains(&minutes) || w.outbreak.companions.is_empty() {
        return;
    }
    let lang = *w.lang;
    let speed = w.difficulty.infection_speed;
    let mut turned: Vec<(String, bool)> = Vec::new();
    let present: Vec<String> = w
        .shelter
        .group
        .iter()
        .filter(|g| g.here && !g.dead)
        .map(|g| g.id.clone())
        .collect();
    for c in &mut w.outbreak.companions {
        if !present.contains(&c.id) {
            continue;
        }
        if let CompanionTurn::Turned { isolated } = advance_companion(c, minutes, now, speed) {
            turned.push((c.id.clone(), isolated));
        }
    }
    if turned.is_empty() {
        return;
    }
    let home = home_door_for(w.shelter.home).map(|(_, d)| d.p - d.n * 3.0);
    let here = player.single().map(|t| t.translation.xz()).ok();
    for (id, isolated) in turned {
        w.outbreak.companions.retain(|c| c.id != id);
        let Some(index) = w.shelter.group.iter().position(|g| g.id == id) else {
            continue;
        };
        w.shelter.group[index].dead = true;
        let name = w.shelter.group[index].name(lang).to_owned();
        for g in &mut w.shelter.group {
            g.mood = (g.mood - 15.0).max(0.0);
        }
        let line = if isolated {
            match lang {
                Language::ZhTw => format!("隔離室裡傳來撞擊聲……{name}已經不在了。"),
                Language::En => {
                    format!("Pounding from the isolation room... {name} is gone.")
                }
            }
        } else {
            // Turned among the others: one of them may be bitten, and if the
            // survivor is home the thing that was a friend stands up inside.
            let mut rng = Lcg(w.director.rng.0 ^ 0x7e57);
            let group = w.shelter.group.clone();
            let others = exposed(&group, &w.outbreak.companions);
            if !others.is_empty() && rng.next_f32() < 0.5 {
                let victim =
                    others[(rng.next_f32() * others.len() as f32) as usize % others.len()].clone();
                bite_companion(&mut w.outbreak.companions, &victim, 25.0);
            }
            if let (Some(home), Some(here)) = (home, here)
                && here.distance(home) < LIVE_RANGE
            {
                let id = w.director.take_id();
                super::spawn_infected(
                    &mut commands,
                    super::new_infected(id, EnemyKind::Walker, home, 0.0),
                );
            }
            match lang {
                Language::ZhTw => format!("{name}屍變了，在避難所裡站了起來！"),
                Language::En => {
                    format!("{name} has turned and is on their feet inside the shelter!")
                }
            }
        };
        w.shelter.log.insert(0, line.clone());
        w.notice.text = line;
    }
    w.shelter.log.truncate(30);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group() -> Vec<Survivor> {
        Shelter::default().group
    }

    #[test]
    fn shelter_cover_uses_the_actual_building_and_live_door() {
        let world = crate::map::world();
        let obstacles = Obstacles::new(world.clone());
        let (id, door) = home_door().unwrap();
        let outside = door.p + door.n * 1.5;
        let inside = door.p - door.n * 1.5;
        assert_eq!(
            shelter_cover(&obstacles, None, outside),
            Some(ShelterCover::Outside)
        );
        assert_eq!(
            shelter_cover(&obstacles, None, inside),
            Some(ShelterCover::DoorOpen)
        );
        obstacles.doors().set_open(id, false);
        assert_eq!(
            shelter_cover(&obstacles, None, inside),
            Some(ShelterCover::DoorClosed)
        );
        let shelter = Shelter {
            home: Some(outside.to_array()),
            ..default()
        };
        assert!(
            shelter_night_warning(&shelter, &obstacles, outside, false, Language::En).is_none()
        );
        assert!(shelter_night_warning(&shelter, &obstacles, outside, true, Language::En).is_some());
        assert!(shelter_night_warning(&shelter, &obstacles, inside, true, Language::En).is_none());

        if let Some(arcade_b) = world
            .blds
            .iter()
            .find(|b| !world.is_replaced(b.id) && b.arcade.is_some() && b.door.is_some())
        {
            let d = arcade_b.door.unwrap();
            let arcade_walkway = d.p + d.n * 0.6;
            if world.live_bld_at(arcade_walkway).is_some() && !arcade_b.is_indoors(arcade_walkway) {
                assert_eq!(
                    shelter_cover(&obstacles, Some(arcade_b.c.to_array()), arcade_walkway),
                    Some(ShelterCover::Outside),
                    "open 騎樓 walkway must never count as indoor shelter cover"
                );
            }
        }
    }

    #[test]
    fn next_wave_preview_keeps_the_same_schedule_across_midnight() {
        assert_eq!(next_wave_minute(7.0 * 60.0 + 20.0), Some(1350));
        assert_eq!(next_wave_minute(1349.9), Some(1350));
        assert_eq!(next_wave_minute(1350.0), Some(1530));
        assert_eq!(next_wave_minute(1440.0), Some(1530));
        assert_eq!(next_wave_minute(1530.0), Some(1680));
        assert_eq!(next_wave_minute(1680.0), Some(2790));
        assert_eq!(next_wave_minute(f32::NAN), None);
        assert_eq!(next_wave_minute(-1.0), None);
    }

    #[test]
    fn three_waves_a_night_and_each_comes_due_once() {
        let [a, b, c] = wave_minutes(2);
        assert_eq!(a, 1440.0 + 22.5 * 60.0);
        assert_eq!(b, 2880.0 + 90.0);
        assert_eq!(c, 2880.0 + 240.0);
        // The first night's waves are handled; nothing is due on day 2 before 22:30.
        let mut done: Vec<u32> = wave_minutes(1).iter().map(|m| *m as u32).collect();
        assert!(due_wave(1440.0 + 20.0 * 60.0, &done).is_none());
        assert!(due_wave(a - 1.0, &done).is_none());
        let (id, minute, stale) = due_wave(a + 5.0, &done).unwrap();
        assert_eq!(minute, a);
        assert!(!stale);
        done.push(id);
        assert!(due_wave(a + 6.0, &done).is_none());
        // Slept straight through the second (the third, at b + 150, is not due yet):
        // it is stale and resolved off-screen.
        let (_, minute, stale) = due_wave(b + 100.0, &done).unwrap();
        assert_eq!(minute, b);
        assert!(stale);
        assert!(due_wave(-5.0, &[]).is_none());
    }

    #[test]
    fn waves_grow_with_the_days_and_the_lights() {
        assert!(wave_size(1, false, 1.0) >= 2);
        assert!(wave_size(7, false, 1.0) > wave_size(2, false, 1.0) * 2);
        assert!(wave_size(4, true, 1.0) > wave_size(4, false, 1.0));
        assert!(wave_size(4, false, 0.5) < wave_size(4, false, 1.0));
    }

    #[test]
    fn upgrades_and_the_barricade_raise_the_door_and_planks_repair_it() {
        assert_eq!(door_max(false, false), DOOR_BASE);
        assert!(door_max(true, true) > door_max(true, false));
        assert!(door_max(true, false) > door_max(false, false));
        let mut bag = Inventory::default();
        let mut damage = 0.0;
        assert_eq!(repair_door(&mut damage, &mut bag), Err(RepairError::Intact));
        damage = 45.0;
        assert_eq!(
            repair_door(&mut damage, &mut bag),
            Err(RepairError::NoPlank)
        );
        bag.add("plank", 2);
        assert_eq!(repair_door(&mut damage, &mut bag), Ok(REPAIR_PER_PLANK));
        assert_eq!(repair_door(&mut damage, &mut bag), Ok(15.0));
        assert_eq!(damage, 0.0);
        assert_eq!(bag.count("plank"), 0);
    }

    #[test]
    fn a_held_door_protects_everyone_and_a_breach_endangers_the_exposed() {
        let g = group();
        let mut list = Vec::new();
        let mut rng = Lcg(3);
        let mut damage = 0.0;
        let max = door_max(true, true);
        let (breached, log) = resolve_offscreen(
            &mut damage,
            max,
            3,
            true,
            &g,
            &mut list,
            &mut rng,
            Language::En,
        );
        assert!(!breached && list.is_empty() && damage > 0.0);
        assert!(log[0].contains("held"));
        let mut bitten = 0;
        for seed in 0..40 {
            let mut list = Vec::new();
            let mut damage = 0.0;
            let mut rng = Lcg(seed);
            let (breached, _) = resolve_offscreen(
                &mut damage,
                40.0,
                20,
                false,
                &g,
                &mut list,
                &mut rng,
                Language::ZhTw,
            );
            assert!(breached);
            assert!(list.iter().all(|c| c.infection >= 20.0 && c.is_valid()));
            // Only companions who are here can be bitten (Grandma and Xiaomei at the start).
            assert!(list.iter().all(|c| c.id == "ama" || c.id == "mei"));
            bitten += list.len();
        }
        assert!(bitten > 20, "{bitten}");
    }

    #[test]
    fn isolated_companions_are_safe_from_breaches_and_turn_alone() {
        let g = group();
        let mut list = vec![CompanionInfection {
            id: "ama".into(),
            infection: 10.0,
            isolated: true,
            ..default()
        }];
        assert_eq!(exposed(&g, &list), vec!["mei".to_owned()]);
        assert_eq!(toggle_isolation(&mut list, "ama"), Some(false));
        assert_eq!(toggle_isolation(&mut list, "mei"), None, "not infected");
        list[0].isolated = true;
        let mut turned = None;
        let mut now = 0.0;
        for _ in 0..60 {
            now += 60.0;
            if let CompanionTurn::Turned { isolated } =
                advance_companion(&mut list[0], 60.0, now, 1.0)
            {
                turned = Some(isolated);
                break;
            }
        }
        assert_eq!(turned, Some(true));
    }

    #[test]
    fn the_antiviral_from_pack_or_stockpile_holds_a_companion() {
        let mut list = Vec::new();
        bite_companion(&mut list, "mei", 60.0);
        bite_companion(&mut list, "mei", 10.0);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].infection, 70.0);
        let mut bag = Inventory::default();
        let mut stash = Stash::default();
        assert_eq!(
            treat_companion(&mut list, "mei", &mut bag, &mut stash, 100.0),
            Err(TreatError::NoAntiviral)
        );
        stash.add("antiviral", 1);
        assert_eq!(
            treat_companion(&mut list, "mei", &mut bag, &mut stash, 100.0),
            Ok(30.0)
        );
        assert_eq!(stash.count("antiviral"), 0);
        assert_eq!(
            advance_companion(&mut list[0], 300.0, 400.0, 1.0),
            CompanionTurn::None
        );
        assert_eq!(list[0].infection, 30.0, "held");
        assert_eq!(
            treat_companion(&mut list, "ama", &mut bag, &mut stash, 100.0),
            Err(TreatError::NotInfected)
        );
    }

    #[test]
    fn the_home_door_is_the_new_run_shelter_entrance() {
        let (id, door) = home_door().expect("map has doors");
        let world = crate::map::world();
        let b = world.blds.iter().find(|b| b.id == id).unwrap();
        assert_eq!(b.door.unwrap().p, door.p);
        let outside = door_outside(door);
        assert!(
            !crate::map::data::pip(outside, &b.pts),
            "stands outside the building"
        );
    }
}
