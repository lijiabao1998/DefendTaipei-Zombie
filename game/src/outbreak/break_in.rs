//! Breaking in after the survivor.
//!
//! The shelter's is not the only door the infected will beat on (that one has
//! rules of its own, [`siege`]). Whatever building the survivor goes to ground
//! in is their [`Refuge`], and one that saw or heard them in there beats on its
//! street door for as long as it would have searched anywhere else
//! ([`ai::Hideout`](super::ai::Hideout)).
//!
//! - A shop's glass door holds off one walker until it loses interest, but not
//!   two; a flat's steel gate holds two. Boards ([`crate::doors`]) hold off
//!   about four, and a horde gets in whatever is in the way.
//! - A door that has given way never shuts again. Boards hold the doorway until
//!   they are broken too.
//! - They cannot climb. They wait at the foot of the stairs for a while, longer
//!   if they hear steps, and then go back out.

use std::collections::BTreeSet;

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use super::ai::Hideout;
use super::siege::{
    self, AT_DOOR, BARRICADE_SOAK, DOOR_BARRICADE, LULL_SECS, SiegeRuntime, bang_dps, door_outside,
};
use super::{Infected, OutbreakState};
use crate::audio::SfxEvent;
use crate::combat::soldier::SolState;
use crate::combat::{Enemy, GameState};
use crate::doors::DoorStrain;
use crate::game_flow::Campaign;
use crate::i18n::{Language, tr};
use crate::map::Obstacles;
use crate::map::data::{Bld, Door};
use crate::player::Player;
use crate::survival::Shelter;
use crate::worldplay::{ScavengeState, WorldNotice};

/// What a door other than the shelter's takes before it gives way: an old
/// flat's steel gate, a shop's glass door. Boards add [`DOOR_BARRICADE`].
pub const STEEL_GATE: f32 = 70.0;
pub const GLASS_DOOR: f32 = 45.0;
/// How many battered doors a run remembers.
const REMEMBERED: usize = 64;

// ── Doors ───────────────────────────────────────────────────────────────

/// The damage on the door of building `id`. Saved with the run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DoorDamage {
    pub id: u32,
    pub damage: f32,
}

impl DoorDamage {
    pub fn is_valid(&self) -> bool {
        (0.0..=1000.0).contains(&self.damage)
    }

    /// The door itself has given way (boards may still hold the doorway).
    pub fn broken(&self) -> bool {
        self.damage >= door_strength(self.id, false)
    }
}

/// The whole list as a save holds it.
pub fn are_valid(doors: &[DoorDamage]) -> bool {
    doors.len() <= REMEMBERED && doors.iter().all(DoorDamage::is_valid)
}

/// What the door of building `id` takes in all.
pub fn door_strength(id: u32, barricaded: bool) -> f32 {
    let world = crate::map::world();
    let steel = world
        .blds
        .get(id as usize)
        .is_some_and(|b| b.kind == "home");
    (if steel { STEEL_GATE } else { GLASS_DOOR }) + if barricaded { DOOR_BARRICADE } else { 0.0 }
}

/// What is left of it.
pub fn door_left(doors: &[DoorDamage], id: u32, barricaded: bool) -> f32 {
    let damage = doors.iter().find(|d| d.id == id).map_or(0.0, |d| d.damage);
    (door_strength(id, barricaded) - damage).max(0.0)
}

/// `blows` of damage to the door of building `id`. Returns whether it has just
/// given way: the boards are gone then, and the door with them.
pub fn batter(doors: &mut Vec<DoorDamage>, id: u32, barricaded: bool, blows: f32) -> bool {
    if !doors.iter().any(|d| d.id == id) {
        if doors.len() >= REMEMBERED {
            // A dent is forgotten before a door that hangs open.
            let i = doors.iter().position(|d| !d.broken()).unwrap_or(0);
            doors.remove(i);
        }
        doors.push(DoorDamage { id, damage: 0.0 });
    }
    let soak = if barricaded { BARRICADE_SOAK } else { 1.0 };
    let max = door_strength(id, barricaded);
    let Some(door) = doors.iter_mut().find(|d| d.id == id) else {
        return false;
    };
    door.damage += blows * soak;
    let gone = door.damage >= max;
    if gone {
        door.damage = door_strength(id, false);
    }
    gone
}

// ── Where the survivor is ───────────────────────────────────────────────

/// The building the survivor has gone to ground in, worked out every frame.
#[derive(Resource, Clone, Copy, Debug, Default)]
pub struct Refuge(Option<Place>);

#[derive(Clone, Copy, Debug)]
struct Place {
    id: u32,
    door: Door,
    /// Where to stand to get at it.
    outside: Vec2,
    shut: bool,
    /// The foot of the stairs, while the survivor is up them.
    stairs: Option<Vec2>,
}

fn within(b: &Bld, p: Vec2) -> bool {
    p.cmpgt(b.min).all() && p.cmplt(b.max).all() && b.is_indoors(p)
}

impl Place {
    fn building(&self) -> &'static Bld {
        &crate::map::world().blds[self.id as usize]
    }
}

impl Refuge {
    /// As an infected at `from` finds it.
    pub fn seen_by(&self, from: Vec2) -> Option<Hideout> {
        let place = self.0?;
        let b = place.building();
        Some(Hideout {
            pts: &b.pts,
            door: place.door,
            outside: place.outside,
            shut: place.shut,
            within: within(b, from),
            stairs: place.stairs,
        })
    }

    /// Where the way in for those after the survivor ends, if not at the
    /// survivor: at a shut door, or at the foot of the stairs.
    pub fn way_in(&self) -> Option<Vec2> {
        let place = self.0?;
        if place.shut {
            Some(place.outside)
        } else {
            place.stairs
        }
    }
}

/// Where to stand to beat on `door`: in front of it, or nearer or to one side
/// where something else stands there (a lane an arm's length wide).
fn stand(obstacles: &Obstacles, door: Door) -> Vec2 {
    [(1.0, 0.0), (0.7, 0.0), (0.45, 0.0), (0.7, 0.7), (0.7, -0.7)]
        .map(|(out, aside)| door.p + door.n * out + door.tangent() * aside)
        .into_iter()
        .fold(door_outside(door), |at, next| {
            if obstacles.static_clear(at, super::nav::BODY) {
                at
            } else {
                next
            }
        })
}

pub(super) fn find_refuge(
    mut refuge: ResMut<Refuge>,
    obstacles: Option<Res<Obstacles>>,
    upstairs: Option<Res<crate::upstairs::Upstairs>>,
    vehicles: Option<Res<crate::vehicles::VehicleFleet>>,
    game: Res<GameState>,
    player: Query<&Transform, With<Player>>,
    mut known: Local<Option<(u32, Vec2)>>,
) {
    refuge.0 = None;
    let (Some(obstacles), Ok(player)) = (obstacles, player.single()) else {
        return;
    };
    let driving = vehicles.is_some_and(|f| f.current().is_some());
    if driving || game.over || game.hp <= 0.0 {
        return;
    }
    let world = crate::map::world();
    let upstairs = upstairs.as_deref();
    let id = match upstairs.and_then(|u| u.floor()) {
        Some((id, _)) => Some(id),
        None => world.indoor_bld_at(player.translation.xz()).map(|b| b.id),
    };
    refuge.0 = id.and_then(|id| {
        let door = world.blds.get(id as usize)?.door?;
        let outside = match *known {
            Some((was, at)) if was == id => at,
            _ => stand(&obstacles, door),
        };
        *known = Some((id, outside));
        Some(Place {
            id,
            door,
            outside,
            shut: !obstacles.doors().is_open(id),
            stairs: upstairs.and_then(|u| u.landing()),
        })
    });
}

// ── At the door ─────────────────────────────────────────────────────────

/// Seconds between the sounds of blows, and between shudders of the leaf.
pub(super) const BLOW_SECS: f32 = 0.45;
/// A door down to this share of its strength is about to go.
pub(super) const GOING: f32 = 0.34;
/// The crowd this near a door goes through it when it gives way (m).
const CROWD: f32 = 4.0;

/// The door is down: whoever was after the survivor at it pours in.
pub(super) fn surge(infected: &mut Query<&mut Enemy, With<Infected>>, door: Door) {
    let outside = door_outside(door);
    for mut enemy in infected {
        let s = &mut enemy.0;
        if s.alive() && s.post.is_none() && s.last_seen.is_some() && s.pos.distance(outside) < CROWD
        {
            s.state = SolState::Investigate;
            s.target = Some(door.p - door.n * 3.0);
            s.timer = s.timer.max(20.0);
            s.alert = s.alert.max(0.8);
        }
    }
}

/// The door being battered, from the first blow to a good while after the last.
#[derive(Default)]
pub(super) struct Blows {
    door: Option<u32>,
    lull: f32,
    sound: f32,
    going: bool,
}

/// What to say at the first blow.
fn alarm(lang: Language, place: Place, barricaded: bool, left: f32) -> String {
    let max = door_strength(place.id, barricaded);
    let up = place.stairs.is_some();
    let climb = !up && crate::map::upstairs::stair_of(crate::map::world(), place.id).is_some();
    match lang {
        Language::ZhTw => format!(
            "牠們在撞{}門！門的耐久 {left:.0}/{max:.0}。蹲低別出聲{}{}。",
            if up { "樓下的" } else { "" },
            if up || barricaded {
                ""
            } else {
                "，或用木板封門"
            },
            if climb { "，或上樓躲" } else { "" },
        ),
        Language::En => format!(
            "They are beating on the door{}! Door {left:.0}/{max:.0}. Stay low and quiet{}{}.",
            if up { " downstairs" } else { "" },
            if up || barricaded {
                ""
            } else {
                ", board it up"
            },
            if climb { ", or hide upstairs" } else { "" },
        ),
    }
}

/// Blows on the door the survivor has shut behind them, anywhere but at home.
#[allow(clippy::too_many_arguments)]
pub(super) fn batter_doors(
    time: Res<Time>,
    lang: Res<Language>,
    refuge: Res<Refuge>,
    runtime: Res<SiegeRuntime>,
    shelter: Res<Shelter>,
    obstacles: Option<Res<Obstacles>>,
    player: Query<&Transform, With<Player>>,
    mut campaign: Option<ResMut<Campaign>>,
    mut outbreak: ResMut<OutbreakState>,
    mut progress: ResMut<ScavengeState>,
    mut notice: ResMut<WorldNotice>,
    mut strain: ResMut<DoorStrain>,
    mut sound: MessageWriter<SfxEvent>,
    mut infected: Query<&mut Enemy, With<Infected>>,
    mut blows: Local<Blows>,
) {
    let Some(obstacles) = obstacles else { return };
    let lang = *lang;
    let doors = obstacles.doors();
    // Shutting a door that has given way does nothing.
    let hangs = |d: &&DoorDamage| d.broken() && !doors.is_open(d.id) && !doors.is_barricaded(d.id);
    let hanging: Vec<u32> = outbreak.doors.iter().filter(hangs).map(|d| d.id).collect();
    if !hanging.is_empty() {
        for id in hanging {
            doors.set_open(id, true);
        }
        progress.closed_doors = doors.closed_ids();
        notice.text = tr(
            lang,
            "門被撞壞了，關不上。用木板封起來才擋得住。",
            "The door is broken and will not close. Only boards will hold it.",
        )
        .into();
    }
    let dt = time.delta_secs();
    blows.lull += dt;
    let home = siege::home_door_for(shelter.home).map(|(id, _)| id);
    let Some(place) = refuge
        .0
        .filter(|p| Some(p.id) != home && !doors.is_open(p.id))
    else {
        return;
    };
    let dps: f32 = runtime
        .bangers
        .iter()
        .filter(|(_, at)| at.distance(place.outside) < AT_DOOR)
        .map(|(kind, _)| bang_dps(*kind))
        .sum();
    if dps <= 0.0 {
        return;
    }
    let dist = player
        .single()
        .map_or(0.0, |t| t.translation.xz().distance(place.door.p));
    let barricaded = doors.is_barricaded(place.id);
    let left = door_left(&outbreak.doors, place.id, barricaded);
    if blows.door != Some(place.id) || blows.lull > LULL_SECS {
        *blows = Blows {
            door: Some(place.id),
            ..default()
        };
        notice.text = alarm(lang, place, barricaded, left);
        // Nobody sleeps through this.
        if let Some(campaign) = campaign.as_deref_mut() {
            campaign.sleeping = false;
            campaign.speed = 1;
        }
    }
    blows.lull = 0.0;
    blows.sound -= dt;
    if blows.sound <= 0.0 {
        blows.sound = BLOW_SECS;
        strain.struck = Some((place.id, time.elapsed_secs()));
        sound.write(SfxEvent::MeleeHit { dist, blunt: true });
    }
    if !batter(&mut outbreak.doors, place.id, barricaded, dps * dt) {
        if !blows.going && left < door_strength(place.id, barricaded) * GOING {
            blows.going = true;
            notice.text = tr(lang, "門快撐不住了！", "The door is about to give!").into();
        }
        return;
    }
    blows.going = false;
    siege::break_door(&obstacles, &mut progress, place.id);
    surge(&mut infected, place.door);
    notice.text = tr(
        lang,
        "門被撞開了！牠們進來了！",
        "The door gives way! They are in!",
    )
    .into();
    sound.write(SfxEvent::Barricade { remove: true, dist });
}

/// From upstairs, word of who is moving about below.
pub(super) fn listen_below(
    time: Res<Time>,
    lang: Res<Language>,
    refuge: Res<Refuge>,
    infected: Query<&Enemy, With<Infected>>,
    mut notice: ResMut<WorldNotice>,
    mut below: Local<bool>,
    mut quiet: Local<f32>,
) {
    let Some(place) = refuge.0.filter(|p| p.stairs.is_some()) else {
        *below = false;
        return;
    };
    let b = place.building();
    let someone = infected.iter().any(|e| e.0.alive() && within(b, e.0.pos));
    // One on the doorstep is in and out; they have gone once all is quiet.
    *quiet = if someone {
        0.0
    } else {
        *quiet + time.delta_secs()
    };
    if someone == *below || (!someone && *quiet < 3.0) {
        return;
    }
    *below = someone;
    notice.text = if someone {
        tr(
            *lang,
            "牠們在樓下守著。蹲低別出聲，等牠們散去。",
            "They are waiting downstairs. Stay low and quiet until they drift off.",
        )
    } else {
        tr(*lang, "樓下安靜下來了。", "It has gone quiet downstairs.")
    }
    .into();
}

/// Which leaves the door art shows lying on the floor.
pub(super) fn mark_broken(
    outbreak: Res<OutbreakState>,
    shelter: Option<Res<Shelter>>,
    mut strain: ResMut<DoorStrain>,
) {
    let mut broken: BTreeSet<u32> = outbreak
        .doors
        .iter()
        .filter(|d| d.broken())
        .map(|d| d.id)
        .collect();
    if let Some(shelter) = shelter
        && outbreak.door_damage >= siege::shelter_door_max(&shelter, false)
        && let Some((id, _)) = siege::home_door_for(shelter.home)
    {
        broken.insert(id);
    }
    if strain.broken != broken {
        strain.broken = broken;
    }
}

#[cfg(test)]
mod tests {
    use super::super::{ai, infected_think, new_infected, refresh_nav, separate_infected};
    use super::*;
    use crate::combat::{CombatEnv, CombatWorldRes, EnemyDied, EnemyKind, PlayerHit, PlayerStance};
    use crate::map::upstairs::{Stair, stair_of};
    use crate::upstairs::Upstairs;

    /// Nearby buildings with stairs and a way in, the shelter left out,
    /// nearest to the first street first.
    fn houses(kind: impl Fn(&str) -> bool) -> Vec<(&'static Bld, Door, Stair)> {
        let world = crate::map::world();
        let obstacles = Obstacles::new(world.clone());
        let home = siege::home_door().unwrap().0;
        let mut all: Vec<_> = world
            .blds
            .iter()
            .filter(|b| b.id != home && kind(b.kind) && !world.is_replaced(b.id))
            .filter_map(|b| Some((b, b.door?, *stair_of(world, b.id)?)))
            .filter(|(b, door, _)| {
                obstacles.static_clear(door_outside(*door), 0.4) && b.is_indoors(hiding(*door))
            })
            .collect();
        all.sort_by(|a, b| {
            let from = |d: Door| d.p.distance_squared(world.spawn);
            from(a.1).total_cmp(&from(b.1))
        });
        all
    }

    fn hiding(door: Door) -> Vec2 {
        door.p - door.n * 1.6
    }

    /// The survivor, quiet, behind the shut door of `house` (or `up` its
    /// stairs, the door left open); `walkers` in the street who saw them go.
    /// A tenth of a second a frame.
    fn chased_in(house: (&Bld, Door, Stair), walkers: u32, up: bool) -> App {
        let (b, door, stair) = house;
        let obstacles = Obstacles::new(crate::map::world().clone());
        obstacles.doors().set_open(b.id, up);
        let mut upstairs = Upstairs::default();
        let mut at = hiding(door);
        if up {
            upstairs.enter(stair, 2);
            at = stair.landing;
        }
        let mut world = CombatWorldRes::default();
        world.set(obstacles.clone());
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
                std::time::Duration::from_millis(100),
            ))
            .insert_resource(world)
            .insert_resource(PlayerStance {
                sneak: true,
                inside: true,
                upstairs: up,
                ..default()
            })
            .insert_resource(upstairs)
            .init_resource::<Campaign>()
            .init_resource::<CombatEnv>()
            .init_resource::<GameState>()
            .init_resource::<Shelter>()
            .init_resource::<OutbreakState>()
            .init_resource::<super::super::OutbreakDirector>()
            .init_resource::<super::super::NavFields>()
            .init_resource::<SiegeRuntime>()
            .init_resource::<Refuge>()
            .init_resource::<DoorStrain>()
            .init_resource::<ScavengeState>()
            .init_resource::<WorldNotice>()
            .init_resource::<Language>()
            .add_message::<SfxEvent>()
            .add_message::<PlayerHit>()
            .add_message::<EnemyDied>()
            .add_message::<crate::combat::Callout>()
            .add_systems(
                Update,
                (
                    find_refuge,
                    refresh_nav,
                    infected_think,
                    batter_doors,
                    listen_below,
                    separate_infected,
                    mark_broken,
                )
                    .chain(),
            );
        app.world_mut()
            .spawn((Player, Transform::from_xyz(at.x, 0.0, at.y)));
        for i in 0..walkers {
            let p = (0..200)
                .map(|k| {
                    let a = door.n.to_angle() + (k as f32 * 0.7).sin() * 1.3;
                    door.p + Vec2::from_angle(a) * (4.0 + (i + k / 20) as f32 * 0.8)
                })
                .find(|&p| obstacles.static_clear(p, 0.4) && obstacles.los_static(p, door.p))
                .unwrap_or(door_outside(door));
            let mut s = new_infected(2_000_000 + i, EnemyKind::Walker, p, 0.0);
            s.state = SolState::Combat;
            s.alert = 1.0;
            s.last_seen = Some(if up { at } else { door.p });
            s.timer = ai::CHASE_MEMORY;
            app.world_mut()
                .spawn((Infected, Enemy(s), Transform::from_xyz(p.x, 0.0, p.y)));
        }
        app.insert_resource(obstacles);
        app.update();
        app
    }

    fn open(app: &App, id: u32) -> bool {
        app.world().resource::<Obstacles>().doors().is_open(id)
    }

    fn notice(app: &App) -> &str {
        &app.world().resource::<WorldNotice>().text
    }

    fn count(app: &mut App, pick: impl Fn(&crate::combat::soldier::Soldier) -> bool) -> usize {
        let mut q = app.world_mut().query_filtered::<&Enemy, With<Infected>>();
        q.iter(app.world()).filter(|e| pick(&e.0)).count()
    }

    /// Runs `secs`, or until the door of `id` gives way: when that was, and
    /// everything that was said on the way.
    fn battered(app: &mut App, id: u32, secs: f32) -> (Option<f32>, Vec<String>) {
        let mut said = Vec::new();
        for i in 0..(secs * 10.0) as u32 {
            app.update();
            if said.last().is_none_or(|l| l != notice(app)) {
                said.push(notice(app).to_string());
            }
            if open(app, id) {
                return (Some(i as f32 * 0.1), said);
            }
        }
        (None, said)
    }

    /// A door with no room for them in front of it could not be battered down.
    #[test]
    fn every_door_anyone_can_use_can_be_got_at() {
        let world = crate::map::world();
        let obstacles = Obstacles::new(world.clone());
        let walk = crate::player::PLAYER_RADIUS;
        let (mut doors, mut cramped, mut shut_off) = (0, 0, Vec::new());
        for (b, door) in world.blds.iter().filter_map(|b| Some((b, b.door?))) {
            // A few doorways are walled up by the building next door.
            let usable = [-0.5, 0.0, 0.3]
                .iter()
                .all(|d| obstacles.static_clear(door.p + door.n * *d, walk));
            if world.is_replaced(b.id) || !usable {
                continue;
            }
            doors += 1;
            let at = stand(&obstacles, door);
            cramped += usize::from(at != door_outside(door));
            if !obstacles.static_clear(at, super::super::nav::BODY) {
                shut_off.push(b.id);
            }
        }
        eprintln!("{doors} doors, {cramped} cramped, cannot be got at: {shut_off:?}");
        assert!(doors > 2000 && cramped > 0);
        assert!(shut_off.is_empty(), "{shut_off:?}");
    }

    #[test]
    fn a_door_holds_off_a_few_for_as_long_as_they_keep_looking() {
        let world = crate::map::world();
        let id = |home: bool| {
            let b = world
                .blds
                .iter()
                .find(|b| (b.kind == "home") == home && b.door.is_some());
            b.unwrap().id
        };
        let (steel, glass) = (id(true), id(false));
        // How long a hunter that hears nothing more stays at it.
        let patience = ai::CHASE_MEMORY + 12.0;
        let holds = |id: u32, barricaded: bool, walkers: u32| {
            let mut doors = Vec::new();
            let blows = bang_dps(EnemyKind::Walker) * walkers as f32 * 0.1;
            !(0..(patience * 10.0) as u32).any(|_| batter(&mut doors, id, barricaded, blows))
        };
        assert!(holds(glass, false, 1) && !holds(glass, false, 2));
        assert!(holds(steel, false, 2) && !holds(steel, false, 3));
        assert!(holds(glass, true, 4) && !holds(glass, true, 6));
        assert!(holds(steel, true, 5) && !holds(steel, true, 8));

        // The glass goes first and the boards hold the doorway; once they go
        // too it stands open, and fresh boards hold as long as any boards do.
        let mut doors = Vec::new();
        assert!(!batter(&mut doors, glass, true, 100.0));
        assert!(doors[0].broken() && door_left(&doors, glass, true) > 0.0);
        assert!(batter(&mut doors, glass, true, 100.0));
        assert!(doors[0].broken());
        assert_eq!(door_left(&doors, glass, false), 0.0);
        assert_eq!(door_left(&doors, glass, true), DOOR_BARRICADE);
        assert_eq!(door_left(&doors, steel, false), STEEL_GATE);
    }

    #[test]
    fn battered_doors_are_saved_and_the_worst_are_remembered() {
        let ids: Vec<u32> = crate::map::world()
            .blds
            .iter()
            .filter(|b| b.door.is_some())
            .map(|b| b.id)
            .take(REMEMBERED + 8)
            .collect();
        let mut doors = Vec::new();
        assert!(batter(&mut doors, ids[0], false, 500.0));
        for id in &ids[1..] {
            batter(&mut doors, *id, false, 1.0);
        }
        assert_eq!(doors.len(), REMEMBERED);
        assert!(doors.iter().any(|d| d.id == ids[0] && d.broken()));
        let state = OutbreakState { doors, ..default() };
        assert!(state.is_valid());
        let text = serde_json::to_string(&state).unwrap();
        let back: OutbreakState = serde_json::from_str(&text).unwrap();
        assert_eq!(back.doors, state.doors);
        let old: OutbreakState = serde_json::from_str(r#"{"infection":12.0}"#).unwrap();
        assert!(old.doors.is_empty());
        for damage in [-1.0, f32::NAN, 1.0e9] {
            let bad = OutbreakState {
                doors: vec![DoorDamage { id: 1, damage }],
                ..default()
            };
            assert!(!bad.is_valid(), "{damage}");
        }
        let many = OutbreakState {
            doors: vec![DoorDamage::default(); REMEMBERED + 1],
            ..default()
        };
        assert!(!many.is_valid());
    }

    #[test]
    fn one_walker_gives_up_on_a_shop_door_and_three_come_through_it() {
        let shop = houses(|kind| kind != "home")[0];
        let id = shop.0.id;
        let mut app = chased_in(shop, 1, false);
        let (broke, said) = battered(&mut app, id, 60.0);
        assert_eq!(broke, None, "{said:?}");
        assert!(
            said.iter()
                .any(|l| l.contains("在撞門") && l.contains("或用木板封門，或上樓躲")),
            "{said:?}"
        );
        let left = door_left(&app.world().resource::<OutbreakState>().doors, id, false);
        assert!((5.0..30.0).contains(&left), "{left}");
        assert_eq!(count(&mut app, |s| s.state == SolState::Patrol), 1);
        assert_eq!(app.world().resource::<GameState>().hp, 100.0);

        let mut app = chased_in(shop, 3, false);
        app.world_mut().resource_mut::<Campaign>().sleeping = true;
        let (broke, said) = battered(&mut app, id, 30.0);
        let broke = broke.expect("three get in");
        assert!((7.0..20.0).contains(&broke), "{broke} s");
        assert!(said.iter().any(|l| l.contains("快撐不住了")), "{said:?}");
        assert!(notice(&app).contains("門被撞開了"), "{}", notice(&app));
        assert!(!app.world().resource::<Campaign>().sleeping);
        let strain = app.world().resource::<DoorStrain>();
        assert!(strain.broken.contains(&id) && strain.struck.is_some_and(|(d, _)| d == id));
        let saved = app.world().resource::<ScavengeState>();
        assert!(!saved.closed_doors.contains(&id));
        for _ in 0..200 {
            app.update();
        }
        assert!(app.world().resource::<GameState>().hp < 100.0, "bitten");

        // Nobody can shut it again; boards go up over the doorway.
        let runtime = app.world().resource::<Obstacles>().doors().clone();
        runtime.set_open(id, false);
        app.update();
        assert!(runtime.is_open(id));
        assert!(notice(&app).contains("關不上"), "{}", notice(&app));
        runtime.set_barricaded(id, true);
        app.update();
        assert!(!runtime.is_open(id) && runtime.is_barricaded(id));
    }

    /// The crowd that chased someone in and up the stairs finds its way to the
    /// foot of them and, hearing nothing, out of the door again.
    #[test]
    fn upstairs_the_crowd_waits_below_and_then_leaves() {
        for house in houses(|_| true).into_iter().step_by(29).take(3) {
            let (b, _, stair) = house;
            let mut app = chased_in(house, 3, true);
            let mut most = 0;
            for _ in 0..400 {
                app.update();
                most = most.max(count(&mut app, |s| {
                    within(b, s.pos) && s.pos.distance(stair.landing) < 2.6
                }));
            }
            assert!(most >= 2, "{most} at the stairs of {}", b.id);
            assert!(notice(&app).contains("在樓下守著"), "{}", notice(&app));
            let mut inside = most;
            for _ in 0..1400 {
                app.update();
                inside = count(&mut app, |s| within(b, s.pos));
                if inside == 0 {
                    break;
                }
            }
            assert_eq!(inside, 0, "still in {}", b.id);
            for _ in 0..40 {
                app.update();
            }
            assert!(notice(&app).contains("安靜下來"), "{}", notice(&app));
            assert_eq!(app.world().resource::<GameState>().hp, 100.0);
        }
    }
}
