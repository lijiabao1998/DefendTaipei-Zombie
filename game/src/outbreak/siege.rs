//! Wave 4: the shelter under siege.
//!
//! Every night three waves of infected come for the shelter (22:30, 01:30,
//! 04:00). They gather at the home door and batter it. What it stands
//! ([`DoorBuild`]) comes from the door itself, the "board up the windows" and
//! steel-plate upgrades and the hammer-and-plank barricade; planks repair it.
//! When it breaks, the infected pour in and the companions inside can be
//! bitten. A broken door stays open: until it is repaired every wave after it
//! walks straight in.
//!
//! - With the survivor nearby a wave is **live**: real infected walk to the
//!   door (by the navigation field), bang on it and break in.
//! - With the survivor away a wave is **resolved at once**
//!   ([`resolve_offscreen`]): the door takes the wave's damage and, once they
//!   are in, the companions take their chances and stores are trampled.
//! - A companion **on watch** ([`on_watch`]) nails planks from the stores over
//!   the damage in either case, and is the first they reach if they get in.
//!
//! A bitten companion carries the same infection as the survivor. The
//! antiviral pushes it back and holds it; isolation stops a turning companion
//! from taking anyone with them, and weighs on everyone's mood. Nothing cures it.

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use super::break_in;
use crate::city::Lcg;
use crate::combat::EnemyKind;
use crate::i18n::{Language, tr};
use crate::inventory::Inventory;
use crate::map::{Obstacles, data::Door};
use crate::survival::{Shelter, Skill, Stash, Survivor, Upgrade};

/// The shelter's own steel gate, kept in repair by the people behind it. Shut
/// and left at that, it lasts the first night and not the second.
pub const DOOR_BASE: f32 = 90.0;
/// "Board up the windows" (the existing shelter upgrade) also braces the door.
pub const DOOR_BOARDS: f32 = 60.0;
/// Steel plates over the door.
pub const DOOR_STEEL: f32 = 80.0;
/// The hammer-and-plank barricade across the doorway.
pub const DOOR_BARRICADE: f32 = 50.0;
/// The share of each blow that still reaches the door behind a barricade…
pub const BARRICADE_SOAK: f32 = 0.6;
/// …and behind steel plates.
pub const STEEL_SOAK: f32 = 0.65;
pub const REPAIR_PER_PLANK: f32 = 30.0;
/// Planks someone on watch can nail up in one wave; a builder manages one more.
pub const WATCH_PLANKS: u32 = 2;
/// What a wave on watch costs a companion's mood.
pub const WATCH_MOOD: f64 = 2.0;
/// Chance that whoever is on watch is bitten when they get in, and what is
/// left of everyone else's chance: the watch holds them up.
const WATCH_BITE: f32 = 0.9;
const WATCH_COVER: f32 = 0.5;
/// Being shut away alone: the mood it costs at once, what it costs the others
/// to do it, and what every hour of it costs.
pub const ISOLATE_MOOD: f64 = 12.0;
pub const ISOLATE_OTHERS_MOOD: f64 = 3.0;
pub const ISOLATED_MOOD_PER_HOUR: f64 = 1.5;
/// Below this mood a companion's infection grows faster.
pub const LOW_MOOD: f64 = 30.0;
pub const LOW_MOOD_GROWTH: f32 = 1.25;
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

/// What stands between the infected and the household.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DoorBuild {
    /// The "board up the windows" upgrade.
    pub boards: bool,
    /// The steel-plate upgrade.
    pub steel: bool,
    /// The hammer-and-plank barricade.
    pub barricaded: bool,
}

impl DoorBuild {
    pub fn of(shelter: &Shelter, barricaded: bool) -> Self {
        Self {
            boards: shelter.has(Upgrade::Boards),
            steel: shelter.has(Upgrade::Steel),
            barricaded,
        }
    }

    /// The damage it takes to break it.
    pub fn max(self) -> f32 {
        DOOR_BASE
            + if self.boards { DOOR_BOARDS } else { 0.0 }
            + if self.steel { DOOR_STEEL } else { 0.0 }
            + if self.barricaded { DOOR_BARRICADE } else { 0.0 }
    }

    /// The share of a blow that reaches the door.
    pub fn soak(self) -> f32 {
        (if self.barricaded { BARRICADE_SOAK } else { 1.0 })
            * if self.steel { STEEL_SOAK } else { 1.0 }
    }

    /// The same door once its barricade has been torn off.
    pub fn stripped(self) -> Self {
        Self {
            barricaded: false,
            ..self
        }
    }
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
pub fn offscreen_damage(size: usize, build: DoorBuild) -> f32 {
    size as f32 * 7.0 * build.soak()
}

/// Chance that a breach reaches a given companion.
pub fn breach_bite_chance(size: usize) -> f32 {
    (0.3 + size as f32 * 0.02).min(0.8)
}

/// Repairs a door that stands `max` with one plank from the pack, or else
/// from the stores. What a barricade since taken down had borne beyond `max`
/// is gone with it, so the first plank always shows.
pub fn repair_door(
    damage: &mut f32,
    max: f32,
    inventory: &mut Inventory,
    stash: &mut Stash,
) -> Result<f32, RepairError> {
    if *damage <= 0.0 {
        return Err(RepairError::Intact);
    }
    if !inventory.take("plank", 1) && !stash.take("plank", 1) {
        return Err(RepairError::NoPlank);
    }
    *damage = damage.min(max);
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
                "背包和家裡都沒有木板可以修門。",
                "There is no plank in your pack or at home to repair the door.",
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
/// Cured outright, they are let out of isolation.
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
    // Rid of it, there is nothing left to be shut away for.
    c.isolated &= c.infection > 0.0;
    Ok(c.infection)
}

/// Shuts companion `id` away, or lets them out; returns the new state. Being
/// shut away hurts at once and goes on hurting ([`companion_clock`]); letting
/// someone out gives none of that back.
pub fn toggle_isolation(
    list: &mut [CompanionInfection],
    group: &mut [Survivor],
    id: &str,
) -> Option<bool> {
    let c = list.iter_mut().find(|c| c.id == id && c.infection > 0.0)?;
    c.isolated = !c.isolated;
    if c.isolated {
        for g in group.iter_mut().filter(|g| g.here && !g.dead) {
            let cost = if g.id == id {
                ISOLATE_MOOD
            } else {
                ISOLATE_OTHERS_MOOD
            };
            g.mood = (g.mood - cost).max(0.0);
        }
    }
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
    if minutes <= 0.0 || c.infection <= 0.0 {
        return CompanionTurn::None;
    }
    // Bites alone can take someone all the way; nothing holds them then.
    if c.infection < 100.0 {
        let start = now - minutes;
        let free = (now - c.held_until.max(start)).clamp(0.0, minutes) / 60.0;
        c.infection =
            (c.infection + super::growth_per_hour(c.infection) * speed.max(0.0) * free).min(100.0);
    }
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

/// What keeps someone at home from staying up and minding the door.
pub fn watch_hurdle(
    g: &Survivor,
    list: &[CompanionInfection],
    lang: Language,
) -> Option<&'static str> {
    let infection = list.iter().find(|c| c.id == g.id);
    if infection.is_some_and(|c| c.isolated) {
        Some(tr(lang, "隔離中", "isolated"))
    } else if infection.is_some_and(|c| c.infection >= 60.0) {
        Some(tr(lang, "感染太重", "too far gone"))
    } else if g.sick >= 60.0 {
        Some(tr(lang, "病得太重", "too ill"))
    } else if g.hurt >= 60.0 {
        Some(tr(lang, "傷得太重", "too badly hurt"))
    } else if g.mood < 15.0 {
        Some(tr(lang, "心情太差", "in despair"))
    } else {
        None
    }
}

/// Whether someone can mind the door tonight: at home, and nothing in the way.
pub fn can_watch(g: &Survivor, list: &[CompanionInfection]) -> bool {
    g.here && !g.dead && watch_hurdle(g, list, Language::En).is_none()
}

/// Whoever was asked to keep watch tonight, if they still can.
pub fn on_watch<'a>(
    watch: &str,
    group: &'a [Survivor],
    list: &[CompanionInfection],
) -> Option<&'a Survivor> {
    group
        .iter()
        .find(|g| g.id == watch)
        .filter(|g| can_watch(g, list))
}

/// The next one who can keep watch after `watch`, then nobody, then round again.
pub fn next_watch(watch: &str, group: &[Survivor], list: &[CompanionInfection]) -> String {
    let from = group
        .iter()
        .position(|g| g.id == watch)
        .map_or(0, |i| i + 1);
    group[from..]
        .iter()
        .find(|g| can_watch(g, list))
        .map_or_else(String::new, |g| g.id.clone())
}

/// Planks this companion can nail up in one wave.
pub fn watch_planks(g: &Survivor) -> u32 {
    WATCH_PLANKS + u32::from(g.skill == Skill::Build)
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

/// How near that spot a blow counts as one on this door (m).
pub const AT_DOOR: f32 = 1.6;

/// The door's current cap for this shelter.
pub fn shelter_door_max(shelter: &Shelter, barricaded: bool) -> f32 {
    DoorBuild::of(shelter, barricaded).max()
}

/// A wave that comes while the survivor is away.
#[derive(Clone, Copy, Debug)]
pub struct Raid<'a> {
    pub size: usize,
    pub build: DoorBuild,
    /// The door stands open and nobody is at home to shut it.
    pub open: bool,
    /// Who was asked to keep watch (empty: nobody).
    pub watch: &'a str,
}

/// How such a wave ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RaidEnd {
    /// The door held, or whoever was on watch had it standing again in time.
    Held,
    /// The door gave way.
    Broke,
    /// There was no door to break: it was broken already, or stood open.
    WalkedIn,
}

/// Resolves a wave the survivor was not there for: the door, the planks of
/// whoever is on watch, and once they are in, bites and trampled stores.
/// Returns how it ended and the log lines.
pub fn resolve_offscreen(
    raid: Raid,
    damage: &mut f32,
    shelter: &mut Shelter,
    list: &mut Vec<CompanionInfection>,
    rng: &mut Lcg,
    lang: Language,
) -> (RaidEnd, Vec<String>) {
    let mut log = Vec::new();
    let max = raid.build.max();
    let watch = on_watch(raid.watch, &shelter.group, list)
        .map(|g| (g.id.clone(), g.name(lang).to_owned(), watch_planks(g)));
    if let Some((id, ..)) = &watch {
        tire_watch(&mut shelter.group, id);
    }
    // Planks it takes to have the door still standing after this wave.
    let after = *damage + offscreen_damage(raid.size, raid.build);
    let needed = if after >= max {
        ((after - max) / REPAIR_PER_PLANK) as u32 + 1
    } else {
        0
    };
    let hands = watch.as_ref().map_or(0, |(.., planks)| {
        (*planks).min(shelter.stash.count("plank"))
    });
    if !raid.open && needed <= hands {
        // What is left of their planks goes on the damage, none of it wasted.
        let left = after - needed as f32 * REPAIR_PER_PLANK;
        let mended = ((left / REPAIR_PER_PLANK) as u32).min(hands - needed);
        let used = needed + mended;
        shelter.stash.take("plank", used);
        *damage = left - mended as f32 * REPAIR_PER_PLANK;
        let standing = format!("{:.0}/{max:.0}", (max - *damage).max(1.0));
        log.push(match (lang, &watch) {
            (Language::ZhTw, Some((_, name, _))) if used > 0 => {
                format!("夜裡感染者來撞門，{name}守夜補了 {used} 塊木板，門撐住了（{standing}）。")
            }
            (Language::En, Some((_, name, _))) if used > 0 => format!(
                "Infected battered the shelter door in the night. {name} nailed up {used} on watch and it held ({standing})."
            ),
            (Language::ZhTw, _) => {
                format!("夜裡感染者撞了避難所的門，門撐住了（{standing}）。")
            }
            (Language::En, _) => {
                format!("Infected battered the shelter door in the night. It held ({standing}).")
            }
        });
        return (RaidEnd::Held, log);
    }
    let end = if raid.open {
        log.push(
            tr(
                lang,
                "避難所的門沒關，感染者直接走了進來。",
                "The shelter door stood open. The infected walked straight in.",
            )
            .to_owned(),
        );
        RaidEnd::WalkedIn
    } else if *damage >= max {
        log.push(
            tr(
                lang,
                "避難所的門還是壞的，感染者直接走了進來。",
                "The shelter door is still broken. The infected walked straight in.",
            )
            .to_owned(),
        );
        RaidEnd::WalkedIn
    } else {
        log.push(
            tr(
                lang,
                "感染者撞破了避難所的門！",
                "The infected broke down the shelter door!",
            )
            .to_owned(),
        );
        *damage = raid.build.stripped().max();
        RaidEnd::Broke
    };
    let chance = breach_bite_chance(raid.size);
    for id in exposed(&shelter.group, list) {
        let chance = match &watch {
            Some((on_watch, ..)) if *on_watch == id => WATCH_BITE,
            Some(_) => chance * WATCH_COVER,
            None => chance,
        };
        if rng.next_f32() < chance {
            bite_companion(list, &id, 20.0 + rng.next_f32() * 15.0);
            let name = shelter
                .group
                .iter()
                .find(|g| g.id == id)
                .map_or(id.as_str(), |g| g.name(lang));
            log.push(match lang {
                Language::ZhTw => format!("{name}被咬傷了。"),
                Language::En => format!("{name} was bitten."),
            });
        }
    }
    let spilt = shelter.stash.trample((1 + raid.size as u32 / 8).min(4));
    if spilt > 0 {
        log.push(match lang {
            Language::ZhTw => format!("存糧被打翻了 {spilt} 份。"),
            Language::En => format!("They trampled {spilt} of the stores."),
        });
    }
    (end, log)
}

/// A wave spent on watch takes it out of whoever keeps it.
fn tire_watch(group: &mut [Survivor], id: &str) {
    if let Some(g) = group.iter_mut().find(|g| g.id == id) {
        g.mood = (g.mood - WATCH_MOOD).max(0.0);
    }
}

// ── Systems ─────────────────────────────────────────────────────────────

/// Seconds between the planks nailed up by whoever is on watch.
const NAIL_SECS: f32 = 6.0;
/// A bitten companion keeps out of reach this long (s).
const HIDE_SECS: f32 = 60.0;
/// Blows after a lull this long are news again (s).
pub(super) const LULL_SECS: f32 = 20.0;

/// Siege runtime (not saved).
#[derive(Resource, Default)]
pub struct SiegeRuntime {
    /// Every infected battering a door this frame, and where it stands: the
    /// shelter's, or the one the survivor has shut behind them.
    pub bangers: Vec<(EnemyKind, Vec2)>,
    bang_sound: f32,
    /// Seconds since the last blow on the shelter door, once there was one.
    lull: Option<f32>,
    /// It has been said that the door is about to go.
    going: bool,
    bite_t: f32,
    /// Bitten companions out of reach, and for how long yet.
    hidden: Vec<(String, f32)>,
    current_wave: Option<u32>,
    /// Planks whoever is on watch can still nail up in this wave, and the
    /// seconds to the next one.
    nails: u32,
    nail_t: f32,
}

/// Breaks a door open (barricade and all) and records it.
pub(super) fn break_door(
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
    let build = DoorBuild::of(&w.shelter, obstacles.doors().is_barricaded(door_id));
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
            s.route = vec![door.p];
            s.state = crate::combat::soldier::SolState::Investigate;
            s.target = Some(outside);
            s.timer = 600.0;
            super::spawn_infected(&mut commands, s);
        }
        w.director.rng = Lcg(rng.0);
        w.nav.build_siege(outside);
        w.runtime.current_wave = Some(wave);
        w.runtime.lull = None;
        let on_watch = on_watch(&w.outbreak.watch, &w.shelter.group, &w.outbreak.companions)
            .map(|g| (g.id.clone(), watch_planks(g)));
        w.runtime.nails = on_watch.as_ref().map_or(0, |(_, planks)| *planks);
        w.runtime.nail_t = NAIL_SECS;
        if let Some((id, _)) = on_watch {
            tire_watch(&mut w.shelter.group, &id);
        }
        w.notice.text = tr(
            lang,
            "門外傳來拖行的腳步聲……感染者朝避難所聚過來了。關好門，準備木板。",
            "Dragging footsteps outside... The infected are converging on the shelter. Shut the door and ready your planks.",
        )
        .into();
        return;
    }
    let mut rng = Lcg(w.director.rng.0 ^ 0x51e6e ^ u64::from(wave));
    let outbreak = &mut *w.outbreak;
    let manned = w.shelter.group.iter().any(|g| g.here && !g.dead);
    let (end, log) = resolve_offscreen(
        Raid {
            size,
            build,
            open: !manned && obstacles.doors().is_open(door_id),
            watch: &outbreak.watch,
        },
        &mut outbreak.door_damage,
        &mut w.shelter,
        &mut outbreak.companions,
        &mut rng,
        lang,
    );
    match end {
        // Whoever is at home had it shut, and has nailed it up if it was broken.
        RaidEnd::Held if manned => {
            obstacles.doors().set_open(door_id, false);
            w.progress.closed_doors = obstacles.doors().closed_ids();
        }
        RaidEnd::Held => {}
        RaidEnd::Broke => {
            outbreak.breaches += 1;
            break_door(obstacles, &mut w.progress, door_id);
        }
        RaidEnd::WalkedIn => outbreak.breaches += 1,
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
    mut strain: ResMut<crate::doors::DoorStrain>,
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
    let build = DoorBuild::of(&w.shelter, obstacles.doors().is_barricaded(door_id));
    let max = build.max();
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
    // Dawn: the siege lifts. Anyone still at the door has followed somebody home.
    if let Some(campaign) = w.campaign.as_deref()
        && !crate::survival::is_night(f64::from(campaign.game_min))
    {
        release(&mut infected, None);
        w.runtime.current_wave = None;
        w.runtime.nails = 0;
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
    // Whoever is on watch nails planks from the stores over the worst of it.
    w.runtime.nail_t -= dt;
    if w.runtime.nails > 0
        && w.runtime.nail_t <= 0.0
        && w.outbreak.door_damage >= REPAIR_PER_PLANK
        && let Some(name) = on_watch(&w.outbreak.watch, &w.shelter.group, &w.outbreak.companions)
            .map(|g| g.name(lang).to_owned())
        && w.shelter.stash.take("plank", 1)
    {
        w.runtime.nails -= 1;
        w.runtime.nail_t = NAIL_SECS;
        w.outbreak.door_damage -= REPAIR_PER_PLANK;
        let left = max - w.outbreak.door_damage;
        w.notice.text = match lang {
            Language::ZhTw => format!("{name}在門後補了一塊木板。門的耐久 {left:.0}/{max:.0}"),
            Language::En => format!("{name} nails a plank over the door. Door {left:.0}/{max:.0}"),
        };
        sound.write(crate::audio::SfxEvent::Barricade {
            remove: false,
            dist: here.distance(door.p),
        });
    }
    let outside = door_outside(door);
    let dps: f32 = w
        .runtime
        .bangers
        .iter()
        .filter(|(_, at)| at.distance(outside) < AT_DOOR)
        .map(|(kind, _)| bang_dps(*kind))
        .sum();
    if dps <= 0.0 {
        if let Some(lull) = &mut w.runtime.lull {
            *lull += dt;
        }
        return;
    }
    w.outbreak.door_damage = (w.outbreak.door_damage + dps * build.soak() * dt).min(max);
    w.runtime.bang_sound -= dt;
    if w.runtime.bang_sound <= 0.0 {
        w.runtime.bang_sound = break_in::BLOW_SECS;
        strain.struck = Some((door_id, time.elapsed_secs()));
        sound.write(crate::audio::SfxEvent::MeleeHit {
            dist: here.distance(door.p),
            blunt: true,
        });
    }
    let left = max - w.outbreak.door_damage;
    if w.runtime.lull.replace(0.0).is_none_or(|t| t > LULL_SECS) {
        w.runtime.going = false;
        w.notice.text = format!(
            "{} {:.0}/{:.0}",
            tr(
                lang,
                "牠們在撞避難所的門！門的耐久",
                "They are battering the shelter door! Door",
            ),
            left.max(0.0),
            max
        );
        // Nobody sleeps through this.
        if let Some(campaign) = w.campaign.as_deref_mut() {
            campaign.sleeping = false;
            campaign.speed = 1;
        }
    } else if left > 0.0 && left < max * break_in::GOING && !w.runtime.going {
        w.runtime.going = true;
        w.notice.text = tr(
            lang,
            "避難所的門快撐不住了！",
            "The shelter door is about to give!",
        )
        .into();
    } else if left > max * 0.5 {
        // Mended since: it is news again when it gets that far.
        w.runtime.going = false;
    }
    if left <= 0.0 {
        // The barricade is gone with it; the door itself is what is left to mend.
        w.outbreak.door_damage = build.stripped().max();
        w.outbreak.breaches += 1;
        w.runtime.going = false;
        break_door(obstacles, &mut w.progress, door_id);
        release(&mut infected, Some(inside));
        break_in::surge(&mut infected, door);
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
    let dt = time.delta_secs();
    w.runtime.hidden.retain_mut(|(_, left)| {
        *left -= dt;
        *left > 0.0
    });
    let world = crate::map::world();
    let inside = infected
        .iter()
        .filter(|e| e.0.alive() && world.bld_at(e.0.pos).is_some_and(|b| b.id == door_id))
        .count();
    if inside == 0 {
        w.runtime.bite_t = 0.0;
        return;
    }
    w.runtime.bite_t += dt;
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
    // Someone just bitten has got away from them for now; whoever is on watch
    // stands in their way and is reached first.
    let mut exposed = exposed(&w.shelter.group, &w.outbreak.companions);
    exposed.retain(|id| !w.runtime.hidden.iter().any(|(hidden, _)| hidden == id));
    if exposed.is_empty() {
        return;
    }
    let first = on_watch(&w.outbreak.watch, &w.shelter.group, &w.outbreak.companions)
        .map(|g| g.id.clone())
        .filter(|id| exposed.contains(id));
    let id = first.unwrap_or_else(|| {
        exposed[(rng.next_f32() * exposed.len() as f32) as usize % exposed.len()].clone()
    });
    bite_companion(
        &mut w.outbreak.companions,
        &id,
        20.0 + rng.next_f32() * 15.0,
    );
    w.runtime.hidden.push((id.clone(), HIDE_SECS));
    let name = w
        .shelter
        .group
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
    for c in &mut w.outbreak.companions {
        let Some(g) = w
            .shelter
            .group
            .iter_mut()
            .find(|g| g.id == c.id && g.here && !g.dead)
        else {
            continue;
        };
        // Saves from before a cure let people out may hold one still shut away.
        c.isolated &= c.infection > 0.0;
        if c.isolated {
            g.mood = (g.mood - ISOLATED_MOOD_PER_HOUR * f64::from(minutes) / 60.0).max(0.0);
        }
        let speed = speed
            * if g.mood < LOW_MOOD {
                LOW_MOOD_GROWTH
            } else {
                1.0
            };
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

    const PLAIN: DoorBuild = DoorBuild {
        boards: false,
        steel: false,
        barricaded: false,
    };

    fn raid(size: usize, build: DoorBuild) -> Raid<'static> {
        Raid {
            size,
            build,
            open: false,
            watch: "",
        }
    }

    #[test]
    fn upgrades_and_the_barricade_raise_the_door_and_planks_repair_it() {
        let boarded = DoorBuild {
            boards: true,
            ..PLAIN
        };
        let barricaded = DoorBuild {
            barricaded: true,
            ..boarded
        };
        let steel = DoorBuild {
            steel: true,
            ..barricaded
        };
        assert_eq!(PLAIN.max(), DOOR_BASE);
        assert_eq!(PLAIN.soak(), 1.0);
        assert!(PLAIN.max() < boarded.max());
        assert!(boarded.max() < barricaded.max() && boarded.soak() > barricaded.soak());
        assert!(barricaded.max() < steel.max() && barricaded.soak() > steel.soak());
        assert_eq!(barricaded.stripped(), boarded);
        let mut shelter = Shelter::default();
        shelter.upgrades.push(Upgrade::Steel);
        assert_eq!(
            DoorBuild::of(&shelter, true),
            DoorBuild {
                boards: false,
                ..steel
            }
        );

        let mut bag = Inventory::default();
        let mut stash = Stash::default();
        let mut damage = 0.0;
        assert_eq!(
            repair_door(&mut damage, 90.0, &mut bag, &mut stash),
            Err(RepairError::Intact)
        );
        damage = 45.0;
        assert_eq!(
            repair_door(&mut damage, 90.0, &mut bag, &mut stash),
            Err(RepairError::NoPlank)
        );
        // The pack's planks go first, then the ones at home.
        bag.add("plank", 1);
        stash.add("plank", 2);
        assert_eq!(
            repair_door(&mut damage, 90.0, &mut bag, &mut stash),
            Ok(REPAIR_PER_PLANK)
        );
        assert_eq!((bag.count("plank"), stash.count("plank")), (0, 2));
        assert_eq!(
            repair_door(&mut damage, 90.0, &mut bag, &mut stash),
            Ok(15.0)
        );
        assert_eq!((damage, stash.count("plank")), (0.0, 1));
        // A barricade bore this much; without it the first plank still counts.
        damage = 130.0;
        assert_eq!(
            repair_door(&mut damage, 90.0, &mut bag, &mut stash),
            Ok(REPAIR_PER_PLANK)
        );
        assert_eq!(damage, 60.0);
    }

    #[test]
    fn a_held_door_protects_everyone_and_a_breach_endangers_the_exposed() {
        let build = DoorBuild {
            boards: true,
            barricaded: true,
            ..PLAIN
        };
        let mut shelter = Shelter::default();
        let stores = shelter.stash.clone();
        let mut list = Vec::new();
        let mut damage = 0.0;
        let (end, log) = resolve_offscreen(
            raid(3, build),
            &mut damage,
            &mut shelter,
            &mut list,
            &mut Lcg(3),
            Language::En,
        );
        assert_eq!(end, RaidEnd::Held);
        assert!(list.is_empty() && damage > 0.0);
        assert_eq!(shelter.stash, stores, "nobody got in");
        assert!(log[0].contains("held (187/200)"), "{log:?}");
        let mut bitten = 0;
        for seed in 0..40 {
            let mut shelter = Shelter::default();
            let mut list = Vec::new();
            let mut damage = 0.0;
            let (end, log) = resolve_offscreen(
                raid(50, build),
                &mut damage,
                &mut shelter,
                &mut list,
                &mut Lcg(seed),
                Language::ZhTw,
            );
            assert_eq!(end, RaidEnd::Broke);
            assert!(log[0].contains("撞破"));
            assert_eq!(
                damage,
                build.stripped().max(),
                "the barricade is gone with the door, so a plank on what is left counts"
            );
            assert!(list.iter().all(|c| c.infection >= 20.0 && c.is_valid()));
            // Only companions who are here can be bitten (Grandma and Xiaomei at the start).
            assert!(list.iter().all(|c| c.id == "ama" || c.id == "mei"));
            bitten += list.len();
        }
        assert!(bitten > 20, "{bitten}");
    }

    #[test]
    fn a_broken_or_open_door_lets_every_wave_walk_in() {
        for open in [false, true] {
            let mut bitten = 0;
            let mut spilt = 0;
            for seed in 0..40 {
                let mut shelter = Shelter::default();
                let before: u32 = shelter.stash.stacks().iter().map(|(_, n)| n).sum();
                let mut list = Vec::new();
                let mut damage = if open { 0.0 } else { PLAIN.max() };
                let standing = damage;
                let mut rng = Lcg(seed);
                // Night after night, until somebody mends it.
                for _ in 0..3 {
                    let (end, log) = resolve_offscreen(
                        Raid {
                            open,
                            ..raid(10, PLAIN)
                        },
                        &mut damage,
                        &mut shelter,
                        &mut list,
                        &mut rng,
                        Language::ZhTw,
                    );
                    assert_eq!(end, RaidEnd::WalkedIn);
                    assert!(log[0].contains("直接走了進來"), "{log:?}");
                }
                assert_eq!(damage, standing);
                bitten += list.len();
                spilt += before - shelter.stash.stacks().iter().map(|(_, n)| n).sum::<u32>();
            }
            assert!(bitten > 60, "two are home, three waves: {bitten}");
            assert!(spilt > 80, "{spilt}");
        }
    }

    #[test]
    fn whoever_keeps_watch_nails_planks_up_and_is_reached_first() {
        let mut shelter = Shelter::default();
        for g in &mut shelter.group {
            g.here = true;
        }
        shelter.stash.add("plank", 4);
        let mut list = Vec::new();
        let watched = |size, watch| Raid {
            watch,
            ..raid(size, PLAIN)
        };
        // 14 of them do 98: without a plank the door is gone.
        let mut damage = 0.0;
        let (end, log) = resolve_offscreen(
            watched(14, "adi"),
            &mut damage,
            &mut shelter,
            &mut list,
            &mut Lcg(1),
            Language::En,
        );
        assert_eq!(end, RaidEnd::Held, "{log:?}");
        // One to keep it standing, two more on what was left (Adi manages three).
        assert_eq!(damage, 8.0);
        assert_eq!(shelter.stash.count("plank"), 1);
        assert!(log[0].contains("Adi nailed up 3 on watch"), "{log:?}");
        let adi = shelter.group.iter().find(|g| g.id == "adi").unwrap();
        assert_eq!(adi.mood, 70.0 - WATCH_MOOD);

        // Too many for the one plank left: it breaks, and the watch is there.
        let (mut first, mut others, mut unwatched) = (0, 0, 0);
        for seed in 0..60 {
            for watch in ["adi", ""] {
                let mut shelter = shelter.clone();
                let mut list = Vec::new();
                let mut damage = 0.0;
                let (end, _) = resolve_offscreen(
                    watched(30, watch),
                    &mut damage,
                    &mut shelter,
                    &mut list,
                    &mut Lcg(seed),
                    Language::En,
                );
                assert_eq!(end, RaidEnd::Broke);
                assert_eq!(shelter.stash.count("plank"), 1, "no plank is wasted on it");
                let adi = list.iter().filter(|c| c.id == "adi").count();
                if watch.is_empty() {
                    unwatched += list.len() - adi;
                } else {
                    first += adi;
                    others += list.len() - adi;
                }
            }
        }
        assert!(first > 45, "{first} of 60");
        assert!(others * 3 < unwatched * 2, "{others} / {unwatched}");
    }

    #[test]
    fn only_somebody_fit_for_it_keeps_watch() {
        let mut group = group();
        let mut list = Vec::new();
        // Grandma and Xiaomei are home at the start: they take turns, then nobody.
        assert_eq!(next_watch("", &group, &list), "ama");
        assert_eq!(next_watch("ama", &group, &list), "mei");
        assert_eq!(next_watch("mei", &group, &list), "");
        assert!(on_watch("ama", &group, &list).is_some());
        assert!(on_watch("adi", &group, &list).is_none(), "not here yet");
        assert!(on_watch("", &group, &list).is_none());
        group[0].mood = 10.0;
        assert!(watch_hurdle(&group[0], &list, Language::ZhTw).is_some());
        assert_eq!(next_watch("", &group, &list), "mei");
        bite_companion(&mut list, "mei", 20.0);
        assert!(on_watch("mei", &group, &list).is_some(), "a fresh bite");
        bite_companion(&mut list, "mei", 45.0);
        assert!(on_watch("mei", &group, &list).is_none());
        assert_eq!(next_watch("", &group, &list), "");
    }

    /// What a door can take over the eight nights when the survivor is away for
    /// all of them: the table in `docs/SHELTER-WAVE4.md` (`--nocapture` prints it).
    #[test]
    fn work_on_the_door_holds_the_week_and_neglect_does_not() {
        // The first night it fails, or 9 if it never does.
        let falls = |build: DoorBuild, watch: &str, density: f32, lights: bool| {
            let mut shelter = Shelter::default();
            for g in &mut shelter.group {
                g.here = true;
            }
            shelter.stash.add("plank", 999);
            let mut list = Vec::new();
            for night in 1..=8 {
                // Every evening it is whole again; by dawn the planks are spent.
                let mut damage = 0.0;
                for g in &mut shelter.group {
                    g.mood = 70.0;
                }
                for _ in 0..3 {
                    let (end, _) = resolve_offscreen(
                        Raid {
                            watch,
                            ..raid(wave_size(night, lights, density), build)
                        },
                        &mut damage,
                        &mut shelter,
                        &mut list,
                        &mut Lcg(7),
                        Language::En,
                    );
                    if end != RaidEnd::Held {
                        return night;
                    }
                }
            }
            9
        };
        let shut = PLAIN;
        let barricade = DoorBuild {
            barricaded: true,
            ..shut
        };
        let boards = DoorBuild {
            boards: true,
            ..barricade
        };
        let steel = DoorBuild {
            steel: true,
            ..boards
        };
        println!("night the door gives way (9 = never), lights on / off");
        for density in super::super::OutbreakDifficulty::DENSITIES {
            for (name, build, watch) in [
                ("shut", shut, ""),
                ("barricade", barricade, ""),
                ("boards + barricade", boards, ""),
                ("boards + barricade + watch", boards, "mei"),
                ("steel + boards + barricade", steel, ""),
                ("steel + boards + barricade + watch", steel, "mei"),
                ("steel + boards + barricade + Adi", steel, "adi"),
            ] {
                println!(
                    "x{density} {name}: {} / {}",
                    falls(build, watch, density, true),
                    falls(build, watch, density, false)
                );
            }
        }
        // As it comes (x1, lights on): the bare door sees the first night through
        // and no more; every step of work buys nights; all of it holds the week.
        assert_eq!(falls(shut, "", 1.0, true), 2);
        assert!(falls(barricade, "", 1.0, true) > 3);
        assert!(falls(boards, "", 1.0, true) > 4);
        assert!(falls(boards, "mei", 1.0, true) > falls(boards, "", 1.0, true) + 2);
        assert_eq!(falls(steel, "", 1.0, true), 9);
        // Lights out buys time.
        assert!(falls(boards, "", 1.0, false) > falls(boards, "", 1.0, true));
        // Crowded streets ask for the watch too.
        assert!(falls(steel, "", 1.8, true) < 8);
        assert_eq!(falls(steel, "adi", 1.8, true), 9);
    }

    #[test]
    fn isolated_companions_are_safe_from_breaches_and_turn_alone() {
        let mut g = group();
        let mut list = vec![CompanionInfection {
            id: "ama".into(),
            infection: 10.0,
            ..default()
        }];
        // Shutting someone away costs them and everyone else at home.
        assert_eq!(toggle_isolation(&mut list, &mut g, "ama"), Some(true));
        assert_eq!(g[0].mood, 70.0 - ISOLATE_MOOD);
        let mei = g.iter().find(|g| g.id == "mei").unwrap();
        assert_eq!(mei.mood, 70.0 - ISOLATE_OTHERS_MOOD);
        let adi = g.iter().find(|g| g.id == "adi").unwrap();
        assert_eq!(adi.mood, 70.0, "not here yet");
        assert_eq!(exposed(&g, &list), vec!["mei".to_owned()]);
        // Letting them out gives nothing back, and shutting them in again costs again.
        assert_eq!(toggle_isolation(&mut list, &mut g, "ama"), Some(false));
        assert_eq!(g[0].mood, 70.0 - ISOLATE_MOOD);
        assert_eq!(
            toggle_isolation(&mut list, &mut g, "mei"),
            None,
            "not infected"
        );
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
        // Bites alone can take someone all the way; the next tick finds them turned.
        let mut bitten = CompanionInfection {
            infection: 100.0,
            held_until: now + 600.0,
            ..default()
        };
        assert_eq!(
            advance_companion(&mut bitten, 1.0, now + 1.0, 1.0),
            CompanionTurn::Turned { isolated: false }
        );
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

    /// The siege systems on the real map at `game_min`, a tenth of a second a
    /// frame, with the survivor `back` metres inside their own door (outside it
    /// if negative).
    fn siege_app(game_min: f32, back: f32) -> App {
        let (id, door) = home_door().unwrap();
        let at = door.p - door.n * back;
        let obstacles = Obstacles::new(crate::map::world().clone());
        obstacles.doors().set_open(id, false);
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
                std::time::Duration::from_millis(100),
            ))
            .insert_resource(crate::game_flow::Campaign {
                game_min,
                ..default()
            })
            .insert_resource(obstacles)
            .init_resource::<crate::survival::ShelterEnvironment>()
            .init_resource::<Shelter>()
            .init_resource::<super::super::OutbreakState>()
            .init_resource::<super::super::OutbreakDirector>()
            .init_resource::<super::super::OutbreakDifficulty>()
            .init_resource::<super::super::NavFields>()
            .init_resource::<crate::worldplay::ScavengeState>()
            .init_resource::<crate::worldplay::WorldNotice>()
            .init_resource::<Language>()
            .init_resource::<SiegeRuntime>()
            .init_resource::<crate::doors::DoorStrain>()
            .add_message::<crate::audio::SfxEvent>()
            .add_systems(Update, (siege_schedule, siege_doors, siege_bites).chain());
        app.world_mut()
            .spawn((crate::player::Player, Transform::from_xyz(at.x, 0.0, at.y)));
        app.update();
        app
    }

    fn doors(app: &App) -> crate::doors::DoorRuntime {
        app.world().resource::<Obstacles>().doors().clone()
    }

    fn notice(app: &App) -> &str {
        &app.world().resource::<crate::worldplay::WorldNotice>().text
    }

    #[test]
    fn a_cure_lets_a_companion_out_of_isolation() {
        let mut group = Shelter::default().group;
        for g in &mut group {
            g.here = true;
        }
        let id = group[0].id.clone();
        let mut list = Vec::new();
        bite_companion(&mut list, &id, 60.0);
        assert_eq!(toggle_isolation(&mut list, &mut group, &id), Some(true));
        let mut bag = Inventory::default();
        bag.add("antiviral", 2);
        let mut treat = |list: &mut Vec<CompanionInfection>| {
            treat_companion(list, &id, &mut bag, &mut Stash::default(), 0.0).unwrap()
        };
        assert!(treat(&mut list) > 0.0);
        assert!(list[0].isolated, "better, but not rid of it");
        assert_eq!(treat(&mut list), 0.0);
        assert!(!list[0].isolated);
        assert!(exposed(&group, &list).contains(&id));

        // One an older save left shut away for nothing is let out by the clock,
        // and it costs them no more; one still infected stays and pays.
        for (infection, held) in [(0.0, false), (10.0, true)] {
            let mut app = siege_app(12.0 * 60.0, 2.0);
            app.insert_resource(State::new(crate::game_flow::GameFlow::Playing));
            let world = app.world_mut();
            world
                .resource_mut::<super::super::OutbreakState>()
                .companions = vec![CompanionInfection {
                id: id.clone(),
                infection,
                isolated: true,
                ..default()
            }];
            let mut shelter = world.resource_mut::<Shelter>();
            shelter.group[0].here = true;
            let mood = shelter.group[0].mood;
            let clock = world.register_system(companion_clock);
            world.run_system(clock).unwrap();
            world.resource_mut::<crate::game_flow::Campaign>().game_min += 60.0;
            world.run_system(clock).unwrap();
            let outbreak = world.resource::<super::super::OutbreakState>();
            assert_eq!(outbreak.companions[0].isolated, held);
            let lost = mood - world.resource::<Shelter>().group[0].mood;
            let cost = if held { ISOLATED_MOOD_PER_HOUR } else { 0.0 };
            assert!((lost - cost).abs() < 1e-6, "{lost}");
        }
    }

    #[test]
    fn a_broken_door_will_not_shut_by_day_either_until_it_is_mended() {
        let (id, _) = home_door().unwrap();
        // Noon: no siege on, and the door was broken in the night.
        let mut app = siege_app(36.0 * 60.0, 2.0);
        for wave in wave_minutes(1) {
            let mut outbreak = app
                .world_mut()
                .resource_mut::<super::super::OutbreakState>();
            outbreak.siege_waves.push(wave as u32);
            outbreak.door_damage = DOOR_BASE;
        }
        doors(&app).set_open(id, false);
        app.update();
        assert!(doors(&app).is_open(id), "it swings open again");
        assert!(notice(&app).contains("關不上"), "{}", notice(&app));
        // Boards across it hold what they can, whatever the door is worth.
        doors(&app).set_barricaded(id, true);
        app.update();
        assert!(!doors(&app).is_open(id));
        doors(&app).set_barricaded(id, false);
        app.update();
        assert!(
            doors(&app).is_open(id),
            "without them it is broken as before"
        );
        // One plank and it shuts.
        let mut bag = Inventory::default();
        bag.add("plank", 1);
        let mut outbreak = app
            .world_mut()
            .resource_mut::<super::super::OutbreakState>();
        repair_door(
            &mut outbreak.door_damage,
            DOOR_BASE,
            &mut bag,
            &mut Stash::default(),
        )
        .unwrap();
        doors(&app).set_open(id, false);
        app.update();
        assert!(!doors(&app).is_open(id));
    }

    #[test]
    fn a_live_wave_batters_the_door_and_the_watch_nails_planks_over_it() {
        let (id, door) = home_door().unwrap();
        let mut app = siege_app(21.0 * 60.0, 2.0);
        doors(&app).set_barricaded(id, true);
        app.world_mut()
            .resource_mut::<Shelter>()
            .stash
            .add("plank", 9);
        app.world_mut()
            .resource_mut::<super::super::OutbreakState>()
            .watch = "mei".into();
        app.world_mut()
            .resource_mut::<crate::game_flow::Campaign>()
            .game_min = wave_minutes(1)[0] + 1.0;
        app.update();
        let (wave, power) = {
            let world = app.world_mut();
            let wave = world
                .query_filtered::<&crate::combat::Enemy, With<super::super::Infected>>()
                .iter(world)
                .filter(|e| e.0.post.is_some())
                .count();
            (
                wave,
                world
                    .resource::<crate::survival::ShelterEnvironment>()
                    .power,
            )
        };
        assert!(wave >= 2 && wave <= wave_size(1, power, 1.0), "{wave}");
        let mei = |app: &App| {
            let shelter = app.world().resource::<Shelter>();
            shelter.group.iter().find(|g| g.id == "mei").unwrap().mood
        };
        assert_eq!(mei(&app), 70.0 - WATCH_MOOD);
        // Four walkers at the door, one more battering somebody else's down the
        // street: the barricade lets through its share of four.
        let mut runtime = app.world_mut().resource_mut::<SiegeRuntime>();
        for n in 0..4 {
            let at = door_outside(door) + door.tangent() * (n as f32 * 0.3 - 0.45);
            runtime.bangers.push((EnemyKind::Walker, at));
        }
        runtime
            .bangers
            .push((EnemyKind::Brute, door.p + door.n * 20.0));
        app.world_mut()
            .resource_mut::<crate::game_flow::Campaign>()
            .speed = 3;
        for _ in 0..50 {
            app.update();
        }
        let damage = |app: &App| {
            app.world()
                .resource::<super::super::OutbreakState>()
                .door_damage
        };
        let rate = 4.0 * bang_dps(EnemyKind::Walker) * BARRICADE_SOAK;
        assert!((damage(&app) - 5.0 * rate).abs() < 0.5, "{}", damage(&app));
        assert!(notice(&app).contains("撞避難所的門"));
        assert_eq!(
            app.world().resource::<crate::game_flow::Campaign>().speed,
            1,
            "nobody sleeps through it"
        );
        // Once a plank's worth is broken the watch nails one over it, twice a wave.
        for _ in 0..400 {
            app.update();
        }
        let stash = |app: &App| app.world().resource::<Shelter>().stash.count("plank");
        assert_eq!(stash(&app), 9 - WATCH_PLANKS);
        let taken = 45.0 * rate - WATCH_PLANKS as f32 * REPAIR_PER_PLANK;
        assert!((damage(&app) - taken).abs() < 1.0, "{}", damage(&app));
        assert!(!doors(&app).is_open(id), "and it stands");
    }

    #[test]
    fn a_live_break_takes_the_barricade_and_lets_them_at_the_household() {
        let (id, door) = home_door().unwrap();
        let mut app = siege_app(21.0 * 60.0, 2.0);
        doors(&app).set_barricaded(id, true);
        app.world_mut()
            .resource_mut::<crate::game_flow::Campaign>()
            .game_min = wave_minutes(1)[0] + 1.0;
        app.world_mut()
            .resource_mut::<SiegeRuntime>()
            .bangers
            .extend([(EnemyKind::Brute, door_outside(door)); 6]);
        for _ in 0..80 {
            app.update();
        }
        let outbreak = app.world().resource::<super::super::OutbreakState>();
        assert_eq!(outbreak.breaches, 1);
        assert_eq!(outbreak.door_damage, DOOR_BASE, "the barricade is gone");
        assert!(doors(&app).is_open(id) && !doors(&app).is_barricaded(id));
        let world = app.world_mut();
        let released = world
            .query_filtered::<&crate::combat::Enemy, With<super::super::Infected>>()
            .iter(world)
            .all(|e| e.0.post.is_none());
        assert!(released, "they come in instead of standing at an open door");
        // One of them among the household: somebody is bitten, then the other;
        // a bitten companion is out of reach for a while.
        let mut s = super::super::new_infected(1, EnemyKind::Walker, door.p - door.n * 2.0, 0.0);
        s.state = crate::combat::soldier::SolState::Investigate;
        for id in 0..4 {
            world.spawn((
                super::super::Infected,
                crate::combat::Enemy(crate::combat::soldier::Soldier { id, ..s.clone() }),
            ));
        }
        let mut seen = Vec::new();
        for _ in 0..500 {
            app.update();
            for c in &app
                .world()
                .resource::<super::super::OutbreakState>()
                .companions
            {
                if !seen.contains(&c.id) {
                    seen.push(c.id.clone());
                }
                assert!(c.infection <= 35.0, "reached once in 50 s: {c:?}");
            }
        }
        assert_eq!(seen.len(), 2, "both who are home: {seen:?}");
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
