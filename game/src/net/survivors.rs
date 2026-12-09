//! Remote survivor ECS rendering (`RemotePlayer`) and the unified
//! [`ActiveSurvivors`] target registry used across single-player and co-op.

use std::collections::{HashMap, HashSet};
use std::time::Instant;

use bevy::prelude::*;

use crate::combat::{GameState, PlayerStance};
use crate::human::{Driver, Humanoid, RigAnim, anim::AnimState, survivor_opts};
use crate::outbreak::OutbreakState;
use crate::player::Player;

use super::NetRuntime;
use super::protocol::{AnimCode, PeerId};

/// Component marking an online peer's rendered 3D survivor (`Driver::Ally`).
/// Deliberately never carries [`Player`] so all local camera/HUD/cutaway `.single()` queries hold.
#[derive(Component, Clone, Copy, Debug)]
pub struct RemotePlayer {
    pub peer: PeerId,
    pub last_shot_at: Option<f64>,
}

/// Read-only survivor snapshot for multi-player AI sensing, siege checks, and rescue proximity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurvivorSnapshot {
    pub peer: PeerId,
    pub is_local: bool,
    pub pos: Vec2,
    pub yaw: f32,
    pub hp: f32,
    pub sneaking: bool,
    pub dead: bool,
}

#[derive(Resource, Default, Clone, Debug)]
pub struct ActiveSurvivors {
    pub list: Vec<SurvivorSnapshot>,
}

impl ActiveSurvivors {
    pub fn count(&self) -> usize {
        self.list.len()
    }

    pub fn alive(&self) -> impl Iterator<Item = &SurvivorSnapshot> {
        self.list.iter().filter(|s| !s.dead)
    }

    pub fn nearest_alive(&self, to: Vec2) -> Option<SurvivorSnapshot> {
        self.alive()
            .min_by(|a, b| {
                a.pos
                    .distance_squared(to)
                    .total_cmp(&b.pos.distance_squared(to))
            })
            .copied()
    }

    pub fn any_within(&self, center: Vec2, radius: f32) -> bool {
        let r2 = radius * radius;
        self.alive().any(|s| s.pos.distance_squared(center) <= r2)
    }
}

/// Keeps `ActiveSurvivors` synchronized with local + remote survivors on every frame.
pub(crate) fn refresh_active_survivors(
    runtime: Res<NetRuntime>,
    local: Query<(&Transform, Option<&PlayerStance>), With<Player>>,
    game: Option<Res<GameState>>,
    outbreak: Option<Res<OutbreakState>>,
    mut active: ResMut<ActiveSurvivors>,
) {
    active.list.clear();
    let local_peer = runtime.local_peer().unwrap_or(PeerId::HOST);
    let (hp, dead) = game
        .as_deref()
        .map_or((100.0, false), |g| (g.hp, g.hp <= 0.0 || g.over));
    let _infection = outbreak.as_deref().map_or(0.0, |o| o.infection);
    if let Ok((tf, stance)) = local.single() {
        let f = tf.forward();
        active.list.push(SurvivorSnapshot {
            peer: local_peer,
            is_local: true,
            pos: tf.translation.xz(),
            yaw: f.x.atan2(f.z),
            hp,
            sneaking: stance.is_some_and(|s| s.sneak || s.low_cover),
            dead,
        });
    }
    let now = Instant::now();
    for (peer, appearance, pose, _) in runtime.remote_snapshots(now) {
        let _ = appearance;
        active.list.push(SurvivorSnapshot {
            peer,
            is_local: false,
            pos: Vec2::new(pose.pos[0], pose.pos[1]),
            yaw: pose.yaw,
            hp: pose.hp,
            sneaking: pose.sneaking,
            dead: pose.hp <= 0.0 || matches!(pose.anim, AnimCode::Death),
        });
    }
}

/// Spawns, interpolates, animates, and despawns 3D `RemotePlayer` rigs.
pub(crate) fn sync_remote_players(
    mut commands: Commands,
    runtime: Res<NetRuntime>,
    mut existing: Query<(
        Entity,
        &mut RemotePlayer,
        &mut Transform,
        &mut Humanoid,
        Option<&mut RigAnim>,
    )>,
) {
    let now = Instant::now();
    let remote = runtime.remote_snapshots(now);
    let wanted: HashMap<PeerId, _> = remote
        .into_iter()
        .map(|(peer, app, pose, shot)| (peer, (app, pose, shot)))
        .collect();
    let mut seen = HashSet::new();

    for (entity, mut marker, mut tf, mut humanoid, rig_anim) in &mut existing {
        let Some((app, pose, shot_at)) = wanted.get(&marker.peer) else {
            commands.entity(entity).despawn();
            continue;
        };
        seen.insert(marker.peer);
        tf.translation.x = pose.pos[0];
        tf.translation.z = pose.pos[1];
        let next_opts = survivor_opts(&app.role_id, app.female, &app.gun, &app.helmet, &app.vest);
        if humanoid.opts != next_opts {
            humanoid.opts = next_opts;
        }
        if let Some(mut anim) = rig_anim {
            // `human::animate_rigs` rotates `RigParts.root` by `RigAnim.yaw` for `Driver::Ally`.
            anim.yaw = pose.yaw;
            anim.speed = pose.speed;
            anim.state = AnimState::from(pose.anim);
            if let Some(shot_ts) = *shot_at
                && marker
                    .last_shot_at
                    .is_none_or(|prev| shot_ts > prev + f64::EPSILON)
            {
                anim.anim.fire();
                marker.last_shot_at = Some(shot_ts);
            }
        }
    }

    for (&peer, (app, pose, shot_at)) in &wanted {
        if seen.contains(&peer) {
            continue;
        }
        commands.spawn((
            RemotePlayer {
                peer,
                last_shot_at: *shot_at,
            },
            Humanoid {
                opts: survivor_opts(&app.role_id, app.female, &app.gun, &app.helmet, &app.vest),
                driver: Driver::Ally,
            },
            Transform::from_xyz(pose.pos[0], 0.0, pose.pos[1]),
            Visibility::default(),
        ));
    }
}
