//! The infected's brain. Pure data + functions over the shared [`Soldier`]
//! record, so the AI is unit-testable without an ECS world.
//!
//! The infected reuse the soldier record's fields with their own meaning:
//!
//! | field | infected meaning |
//! | --- | --- |
//! | `state` | `Patrol` wanders, `Investigate` walks to a sound, `Combat` chases the player |
//! | `route[0]` | the spot it drifts around while wandering (moves with every sound it follows) |
//! | `target` | where it is walking now |
//! | `timer` | seconds of interest left in a sound, or of memory of a lost player |
//! | `m_hit` / `m_cd` | claw or bite wind-up and its cooldown |
//! | `retreat_t` | a runner's lunge burst |
//! | `cd` | a screamer's scream cooldown |
//! | `aiming` | screaming now (drives the pose) |
//! | `peek_t` | wander pause |
//!
//! Infected hunt mostly by sound. Sight is short and wide, a sprinting player
//! is heard through walls, and every gunshot travels much farther for them
//! than for the militia (see [`hear`]).

use bevy::math::Vec2;

use crate::city::Lcg;
use crate::combat::EnemyKind;
use crate::combat::soldier::{PlayerMark, SolState, Soldier};
use crate::combat::world::CombatWorld;

/// How long a chasing infected keeps coming after losing sight of the player (s).
pub const CHASE_MEMORY: f32 = 9.0;
/// Infected farther than this from the player do not think at all.
pub const DORMANT: f32 = 150.0;

/// Per-type numbers. All distances in metres, speeds in m/s.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spec {
    pub hp: f32,
    pub wander: f32,
    pub chase_day: f32,
    pub chase_night: f32,
    pub sight_day: f32,
    pub sight_night: f32,
    /// Attack starts inside this range…
    pub reach: f32,
    pub windup: f32,
    pub cooldown: f32,
    pub dmg_min: f32,
    pub dmg_rand: f32,
    /// Chance a landed attack breaks skin and passes the infection.
    pub infect_chance: f32,
    pub infect_min: f32,
    pub infect_rand: f32,
    /// Flinch when shot or struck (s).
    pub stagger: f32,
    /// Multiplies every noise radius.
    pub hearing: f32,
    /// Push on the player when an attack lands (m).
    pub knock: f32,
    /// Player stun when an attack lands (s).
    pub hold: f32,
    pub turn: f32,
}

pub const WALKER: Spec = Spec {
    hp: 80.0,
    wander: 0.75,
    chase_day: 1.7,
    chase_night: 2.3,
    sight_day: 17.0,
    sight_night: 13.0,
    reach: 1.35,
    windup: 0.55,
    cooldown: 1.3,
    dmg_min: 8.0,
    dmg_rand: 6.0,
    infect_chance: 0.25,
    infect_min: 16.0,
    infect_rand: 12.0,
    stagger: 0.55,
    hearing: 1.35,
    knock: 0.35,
    hold: 0.4,
    turn: 4.0,
};

pub const RUNNER: Spec = Spec {
    hp: 60.0,
    wander: 1.0,
    chase_day: 4.9,
    chase_night: 5.6,
    sight_day: 21.0,
    sight_night: 16.0,
    reach: 1.4,
    windup: 0.32,
    cooldown: 0.95,
    dmg_min: 6.0,
    dmg_rand: 5.0,
    infect_chance: 0.22,
    infect_min: 14.0,
    infect_rand: 10.0,
    stagger: 0.4,
    hearing: 1.5,
    knock: 0.5,
    hold: 0.3,
    turn: 8.0,
};

pub const BRUTE: Spec = Spec {
    hp: 420.0,
    wander: 0.6,
    chase_day: 2.1,
    chase_night: 2.7,
    sight_day: 15.0,
    sight_night: 12.0,
    reach: 1.85,
    windup: 0.85,
    cooldown: 2.0,
    dmg_min: 22.0,
    dmg_rand: 10.0,
    infect_chance: 0.15,
    infect_min: 12.0,
    infect_rand: 8.0,
    stagger: 0.12,
    hearing: 1.2,
    knock: 1.8,
    hold: 0.7,
    turn: 3.0,
};

pub const SCREAMER: Spec = Spec {
    hp: 50.0,
    wander: 0.85,
    chase_day: 2.8,
    chase_night: 3.3,
    sight_day: 24.0,
    sight_night: 18.0,
    reach: 1.3,
    windup: 0.5,
    cooldown: 1.4,
    dmg_min: 5.0,
    dmg_rand: 4.0,
    infect_chance: 0.2,
    infect_min: 12.0,
    infect_rand: 8.0,
    stagger: 0.6,
    hearing: 1.8,
    knock: 0.3,
    hold: 0.3,
    turn: 5.0,
};

/// Every infected within this radius answers a scream.
pub const SCREAM_RADIUS: f32 = 75.0;
const SCREAM_CD: f32 = 18.0;
const SCREAM_HOLD: f32 = 1.3;
/// Footsteps the infected hear through walls: running / walking.
pub const HEAR_RUN: f32 = 13.0;
pub const HEAR_WALK: f32 = 5.0;

pub fn spec(kind: EnemyKind) -> Option<&'static Spec> {
    match kind {
        EnemyKind::Walker => Some(&WALKER),
        EnemyKind::Runner => Some(&RUNNER),
        EnemyKind::Brute => Some(&BRUTE),
        EnemyKind::Screamer => Some(&SCREAMER),
        _ => None,
    }
}

pub fn max_hp(kind: EnemyKind) -> Option<f32> {
    spec(kind).map(|s| s.hp)
}

pub fn stagger(kind: EnemyKind) -> Option<f32> {
    spec(kind).map(|s| s.stagger)
}

/// What the infected know about the player this frame.
#[derive(Clone, Copy)]
pub struct Sense<'a> {
    pub dt: f32,
    pub night: bool,
    pub rain: f32,
    pub player: PlayerMark,
    /// Measured ground speed of the player (m/s), for footsteps.
    pub player_speed: f32,
    pub world: &'a dyn CombatWorld,
}

/// An attack that reached the player.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strike {
    pub dmg: f32,
    /// Infection passed into the wound (0 when the skin held).
    pub infection: f32,
    pub knock: f32,
    pub hold: f32,
    /// Claws opened a bleeding wound.
    pub bleed: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Out {
    pub strike: Option<Strike>,
    pub missed: bool,
    /// Just started chasing.
    pub spotted: bool,
    /// A screamer called the horde this tick.
    pub scream: bool,
    /// Where it was heading this tick (for the navigation field).
    pub goal: Option<Vec2>,
    /// Standing at its siege door (`Soldier::post`) and battering it.
    pub at_door: bool,
}

fn rnd(rng: &mut Lcg) -> f32 {
    rng.next_f32()
}

fn ang_diff(a: f32, b: f32) -> f32 {
    (a - b).sin().atan2((a - b).cos())
}

/// Does `s` see the player, and at what range would it?
pub fn look(s: &Soldier, spec: &Spec, c: &Sense, dist: f32) -> (bool, f32) {
    let m = &c.player;
    let mut range = if c.night {
        spec.sight_night
    } else {
        spec.sight_day
    } * if m.sneak { 0.5 } else { 1.0 }
        * if m.light && c.night { 1.7 } else { 1.0 };
    if m.inside {
        range *= 0.6;
    } else {
        range *= 1.0 - c.rain * 0.25;
    }
    let d = m.pos - s.pos;
    // Wide, unfocused attention: 140° ahead, and anything within 3 m.
    let facing = ang_diff(d.y.atan2(d.x), s.dir).abs() < 1.22;
    let sees = m.alive
        && dist < range
        && (facing || dist < 3.0)
        && c.world.shot_ray(s.pos, m.pos, 1.55, m.aim_h + 0.1, 0.6) >= 1.0;
    (sees, range)
}

/// A sound at `at` with base radius `r` (the militia's hearing radius).
pub fn hear(s: &mut Soldier, at: Vec2, r: f32, rng: &mut Lcg) {
    let Some(spec) = spec(s.kind) else { return };
    if !s.alive() {
        return;
    }
    let d = s.pos.distance(at);
    if d > r * spec.hearing {
        return;
    }
    if s.state == SolState::Combat {
        // Already hunting: a sound only refreshes where to look.
        if s.last_seen.is_none() {
            s.last_seen = Some(at);
        }
        s.timer = s.timer.max(CHASE_MEMORY * 0.5);
        return;
    }
    let jitter = (2.0 + d * 0.08).min(8.0);
    s.state = SolState::Investigate;
    s.target = Some(at + Vec2::new(rnd(rng) - 0.5, rnd(rng) - 0.5) * jitter);
    s.timer = 24.0 + rnd(rng) * 10.0;
    s.alert = s.alert.max(0.45);
}

/// A scream: every infected that can hear it comes running to `at`.
pub fn answer_scream(s: &mut Soldier, at: Vec2, rng: &mut Lcg) {
    if !s.alive() || !s.kind.is_infected() || s.state == SolState::Combat {
        return;
    }
    if s.pos.distance(at) > SCREAM_RADIUS {
        return;
    }
    s.state = SolState::Investigate;
    s.target = Some(at + Vec2::new(rnd(rng) - 0.5, rnd(rng) - 0.5) * 4.0);
    s.timer = 30.0;
    s.alert = s.alert.max(0.8);
}

fn new_wander_target(s: &mut Soldier, rng: &mut Lcg) {
    let home = s.route.first().copied().unwrap_or(s.pos);
    let a = rnd(rng) * std::f32::consts::TAU;
    let r = 2.0 + rnd(rng) * 9.0;
    s.target = Some(home + Vec2::from_angle(a) * r);
    s.peek_t = rnd(rng) * 4.0;
}

/// One AI tick for a live infected. Movement is left to the caller only for
/// collision; this writes the desired `pos`.
pub fn tick(s: &mut Soldier, c: &Sense, rng: &mut Lcg) -> Out {
    let mut out = Out::default();
    let Some(spec) = spec(s.kind) else {
        return out;
    };
    if !s.alive() {
        return out;
    }
    let dt = c.dt;
    s.hurt_t = (s.hurt_t - dt).max(0.0);
    s.m_cd -= dt;
    s.cd -= dt;
    let pp = c.player.pos;
    let dist = pp.distance(s.pos);
    if dist > DORMANT {
        s.moved = 0.0;
        return out;
    }
    let (sees, range) = look(s, spec, c, dist);
    // Footsteps carry through walls; sneaking is silent.
    if c.player.alive && !c.player.sneak && s.state != SolState::Combat {
        let heard = if c.player_speed > 4.2 {
            HEAR_RUN
        } else if c.player_speed > 0.6 {
            HEAR_WALK
        } else {
            0.0
        };
        if dist < heard * spec.hearing {
            s.state = SolState::Investigate;
            s.target = Some(pp);
            s.timer = s.timer.max(10.0);
            s.alert = s.alert.max(0.6);
        }
    }
    if sees {
        let gain = if dist < 2.5 {
            10.0
        } else {
            (2.2 - dist / range) * 1.8
        };
        s.alert += dt * gain;
    } else {
        s.alert = (s.alert - dt * 0.1).max(0.0);
    }
    if s.alert >= 1.0 && s.state != SolState::Combat && c.player.alive {
        s.state = SolState::Combat;
        s.timer = CHASE_MEMORY;
        out.spotted = true;
        if s.kind == EnemyKind::Screamer && s.cd <= 0.0 {
            s.cd = SCREAM_CD;
            s.stun = s.stun.max(SCREAM_HOLD);
            s.aiming = true;
            out.scream = true;
        }
    }
    if s.stun <= 0.0 {
        s.aiming = false;
    }
    let chase = if c.night {
        spec.chase_night
    } else {
        spec.chase_day
    };
    let mut goal: Option<Vec2> = None;
    let mut sp = spec.wander;
    // A besieging infected (`post` = the shelter doorstep) goes back to the
    // door whenever it is not chasing someone.
    if s.post.is_some() && s.state == SolState::Patrol {
        s.state = SolState::Investigate;
        s.timer = s.timer.max(30.0);
    }
    match s.state {
        SolState::Investigate if s.post.is_some() => {
            let door = s.post.unwrap_or(s.pos);
            sp = chase * 0.7;
            s.timer = s.timer.max(30.0);
            if door.distance(s.pos) < 1.1 {
                out.at_door = true;
                let d = door - s.pos;
                if d.length_squared() > 1e-4 {
                    s.dir = d.y.atan2(d.x);
                }
            } else {
                goal = Some(door);
            }
        }
        SolState::Patrol => {
            if s.peek_t > 0.0 {
                s.peek_t -= dt;
                s.dir += (s.id as f32).sin() * dt * 0.4;
            } else {
                let t = match s.target {
                    Some(t) if t.distance(s.pos) > 0.8 => t,
                    _ => {
                        new_wander_target(s, rng);
                        s.target.unwrap_or(s.pos)
                    }
                };
                goal = Some(t);
            }
        }
        SolState::Investigate => {
            let t = s.target.unwrap_or(s.pos);
            sp = chase * 0.7;
            s.timer -= dt;
            if t.distance(s.pos) < 1.0 {
                // Mill about where the sound was; the crowd settles there.
                s.route = vec![s.pos];
                let a = rnd(rng) * std::f32::consts::TAU;
                s.target = Some(s.pos + Vec2::from_angle(a) * (1.0 + rnd(rng) * 3.0));
                sp = spec.wander;
            }
            goal = Some(t);
            if s.timer <= 0.0 {
                s.state = SolState::Patrol;
                s.route = vec![s.pos];
                s.alert = s.alert.min(0.3);
                s.target = None;
            }
        }
        SolState::Combat => {
            sp = chase;
            if sees {
                s.last_seen = Some(pp);
                s.timer = CHASE_MEMORY;
            } else {
                s.timer -= dt;
            }
            if !c.player.alive {
                s.timer = s.timer.min(1.0);
            }
            let hunting = s.last_seen.unwrap_or(pp);
            goal = Some(if sees { pp } else { hunting });
            if (!sees && hunting.distance(s.pos) < 1.2) || s.timer <= 0.0 {
                s.state = SolState::Investigate;
                s.target = Some(hunting);
                s.route = vec![hunting];
                s.timer = 12.0;
                s.alert = 0.4;
                s.last_seen = None;
            }
            // A runner covers the last few metres in a leap.
            if s.kind == EnemyKind::Runner
                && sees
                && (2.5..6.5).contains(&dist)
                && s.retreat_t <= -1.5
            {
                s.retreat_t = 0.55;
            }
            if s.retreat_t > 0.0 {
                sp *= 1.4;
            }
            // Claws / bite: a readable wind-up, then a check that the player is still in reach.
            if let Some(w) = s.m_hit {
                let w = w - dt;
                sp *= 0.35;
                if w <= 0.0 {
                    s.m_hit = None;
                    let d = pp - s.pos;
                    let ahead = s.dir.cos() * d.x + s.dir.sin() * d.y;
                    if c.player.alive && dist < spec.reach * 1.2 && ahead > 0.0 {
                        let infection = if rnd(rng) < spec.infect_chance {
                            spec.infect_min + rnd(rng) * spec.infect_rand
                        } else {
                            0.0
                        };
                        out.strike = Some(Strike {
                            dmg: spec.dmg_min + rnd(rng) * spec.dmg_rand,
                            infection,
                            knock: spec.knock,
                            hold: spec.hold,
                            bleed: rnd(rng) < 0.22,
                        });
                    } else {
                        out.missed = true;
                    }
                } else {
                    s.m_hit = Some(w);
                }
            } else if sees && dist < spec.reach && s.m_cd <= 0.0 && s.stun <= 0.0 {
                s.m_hit = Some(spec.windup);
                s.m_cd = spec.cooldown + rnd(rng) * 0.3;
            }
        }
        SolState::Dead => return out,
    }
    s.retreat_t -= dt;
    if s.stun > 0.0 {
        s.stun -= dt;
        goal = None;
    }
    s.moved = 0.0;
    out.goal = goal;
    if let Some(g) = goal {
        let gd = g - s.pos;
        let gl = gd.length();
        // Close enough to strike: stop instead of standing inside the player.
        let stop = if s.state == SolState::Combat && g == pp {
            0.85
        } else {
            0.3
        };
        let td = gd.y.atan2(gd.x);
        s.dir += ang_diff(td, s.dir).clamp(-dt * spec.turn, dt * spec.turn);
        if gl > stop {
            s.vs += (sp - s.vs) * (dt * 3.0).min(1.0);
            let step = gd / gl * (s.vs * dt).min(gl - stop);
            s.pos += step;
            s.moved = step.length() / dt.max(1e-6);
        }
    }
    if s.moved == 0.0 {
        s.vs *= (1.0 - dt * 6.0).max(0.0);
    }
    out
}

/// A swipe at a militia soldier (the infected do not tell friend from foe).
pub fn strike_soldier(s: &Soldier, rng: &mut Lcg) -> f32 {
    spec(s.kind).map_or(0.0, |spec| spec.dmg_min + rnd(rng) * spec.dmg_rand)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::combat::world::OpenGround;

    struct Wall;
    impl CombatWorld for Wall {
        fn shot_ray(&self, _: Vec2, _: Vec2, _: f32, _: f32, _: f32) -> f32 {
            0.3
        }
    }

    fn sense<'a>(player: Vec2, world: &'a dyn CombatWorld) -> Sense<'a> {
        Sense {
            dt: 0.05,
            night: false,
            rain: 0.0,
            player: PlayerMark::at(player),
            player_speed: 0.0,
            world,
        }
    }

    fn infected(kind: EnemyKind) -> Soldier {
        let mut s = Soldier::new(2_000_000, kind, Vec2::ZERO, vec![Vec2::ZERO]);
        s.dir = 0.0;
        s
    }

    #[test]
    fn infected_have_their_own_health_and_no_rifle() {
        for (kind, spec) in [
            (EnemyKind::Walker, WALKER),
            (EnemyKind::Runner, RUNNER),
            (EnemyKind::Brute, BRUTE),
            (EnemyKind::Screamer, SCREAMER),
        ] {
            let s = infected(kind);
            assert_eq!(s.hp, spec.hp);
            assert_eq!(s.weapon, "");
            assert!(s.post.is_none());
        }
        assert_eq!(max_hp(EnemyKind::Patrol), None);
    }

    #[test]
    fn a_seen_player_is_chased_and_struck_with_infection_sometimes() {
        let w = OpenGround;
        let mut s = infected(EnemyKind::Walker);
        let c = sense(Vec2::new(8.0, 0.0), &w);
        let mut rng = Lcg(3);
        let mut spotted = 0;
        let mut strikes = Vec::new();
        for _ in 0..2400 {
            let out = tick(&mut s, &c, &mut rng);
            spotted += out.spotted as u32;
            strikes.extend(out.strike);
        }
        assert_eq!(spotted, 1, "one transition into the chase");
        assert_eq!(s.state, SolState::Combat);
        assert!(s.pos.distance(c.player.pos) < WALKER.reach, "closed in");
        assert!(strikes.len() > 20, "strikes {}", strikes.len());
        let infected = strikes.iter().filter(|s| s.infection > 0.0).count();
        assert!(infected > 0 && infected < strikes.len(), "{infected}");
        for strike in &strikes {
            assert!((WALKER.dmg_min..WALKER.dmg_min + WALKER.dmg_rand).contains(&strike.dmg));
        }
    }

    #[test]
    fn walls_hide_the_player_but_running_is_heard() {
        let mut s = infected(EnemyKind::Walker);
        let mut c = sense(Vec2::new(10.0, 0.0), &Wall);
        let mut rng = Lcg(9);
        for _ in 0..200 {
            tick(&mut s, &c, &mut rng);
        }
        assert_eq!(s.state, SolState::Patrol, "unseen and quiet");
        c.player_speed = 6.0;
        tick(&mut s, &c, &mut rng);
        assert_eq!(s.state, SolState::Investigate);
        assert_eq!(s.target, Some(c.player.pos));
        let mut quiet = infected(EnemyKind::Walker);
        c.player.sneak = true;
        tick(&mut quiet, &c, &mut rng);
        assert_eq!(quiet.state, SolState::Patrol, "sneaking is silent");
    }

    #[test]
    fn gunshots_carry_farther_for_the_infected_and_move_the_crowd() {
        let mut rng = Lcg(5);
        let mut s = infected(EnemyKind::Walker);
        s.pos = Vec2::new(65.0, 0.0);
        hear(&mut s, Vec2::ZERO, 55.0, &mut rng);
        assert_eq!(s.state, SolState::Investigate, "rifle 55 m × hearing");
        let mut far = infected(EnemyKind::Walker);
        far.pos = Vec2::new(90.0, 0.0);
        hear(&mut far, Vec2::ZERO, 55.0, &mut rng);
        assert_eq!(far.state, SolState::Patrol);
        // Arriving, it settles where the sound was.
        let w = OpenGround;
        let c = sense(Vec2::new(400.0, 400.0), &w);
        for _ in 0..2000 {
            tick(&mut s, &c, &mut rng);
        }
        assert!(s.route[0].length() < 10.0, "new home {:?}", s.route[0]);
    }

    #[test]
    fn a_screamer_screams_once_and_the_crowd_answers() {
        let w = OpenGround;
        let mut s = infected(EnemyKind::Screamer);
        let c = sense(Vec2::new(6.0, 0.0), &w);
        let mut rng = Lcg(11);
        let screams: u32 = (0..400)
            .map(|_| tick(&mut s, &c, &mut rng).scream as u32)
            .sum();
        assert_eq!(screams, 1);
        let mut near = infected(EnemyKind::Walker);
        near.pos = Vec2::new(50.0, 0.0);
        answer_scream(&mut near, Vec2::ZERO, &mut rng);
        assert_eq!(near.state, SolState::Investigate);
        let mut far = infected(EnemyKind::Walker);
        far.pos = Vec2::new(SCREAM_RADIUS + 5.0, 0.0);
        answer_scream(&mut far, Vec2::ZERO, &mut rng);
        assert_eq!(far.state, SolState::Patrol);
    }

    #[test]
    fn a_lost_player_is_searched_for_then_forgotten() {
        let w = OpenGround;
        let mut s = infected(EnemyKind::Walker);
        s.state = SolState::Combat;
        s.alert = 1.0;
        s.last_seen = Some(Vec2::new(5.0, 0.0));
        s.timer = CHASE_MEMORY;
        let c = sense(Vec2::new(5.0, 0.0), &Wall);
        let mut rng = Lcg(2);
        for _ in 0..2000 {
            tick(&mut s, &c, &mut rng);
        }
        assert_ne!(s.state, SolState::Combat);
        assert!(s.pos.distance(Vec2::new(5.0, 0.0)) < 6.0);
        let _ = w;
    }

    #[test]
    fn a_besieging_infected_holds_the_doorstep_until_it_sees_someone() {
        let w = OpenGround;
        let mut s = infected(EnemyKind::Walker);
        let door = Vec2::new(12.0, 0.0);
        s.post = Some(door);
        // The survivor is hidden (within thinking range): it walks to the door and stays.
        let c = sense(Vec2::new(-60.0, 0.0), &Wall);
        let mut rng = Lcg(8);
        let mut at_door = 0;
        for _ in 0..600 {
            at_door += tick(&mut s, &c, &mut rng).at_door as u32;
        }
        assert!(s.pos.distance(door) < 1.2, "{:?}", s.pos);
        assert!(at_door > 300, "battered for {at_door} ticks");
        assert_eq!(s.state, SolState::Investigate);
        // Seen up close, it turns on the survivor; then returns to the door.
        let c = sense(door + Vec2::new(0.0, 2.0), &w);
        for _ in 0..20 {
            tick(&mut s, &c, &mut rng);
        }
        assert_eq!(s.state, SolState::Combat);
    }

    #[test]
    fn runners_outpace_walking_and_brutes_shrug_off_hits() {
        let w = OpenGround;
        let mut runner = infected(EnemyKind::Runner);
        let mut walker = infected(EnemyKind::Walker);
        for s in [&mut runner, &mut walker] {
            s.state = SolState::Combat;
            s.alert = 1.0;
            s.timer = CHASE_MEMORY;
        }
        let c = sense(Vec2::new(18.0, 0.0), &w);
        let mut rng = Lcg(4);
        for _ in 0..40 {
            tick(&mut runner, &c, &mut rng);
            tick(&mut walker, &c, &mut rng);
        }
        assert!(runner.pos.x > walker.pos.x * 2.0);
        let mut brute = infected(EnemyKind::Brute);
        assert!(!crate::combat::soldier::damage(&mut brute, 100.0, Vec2::X));
        assert!(brute.stun <= BRUTE.stagger + 1e-4);
        assert_eq!(
            brute.state,
            SolState::Combat,
            "a hit turns it on the shooter"
        );
        let mut walker = infected(EnemyKind::Walker);
        assert!(crate::combat::soldier::damage(&mut walker, 200.0, Vec2::X));
    }
}
