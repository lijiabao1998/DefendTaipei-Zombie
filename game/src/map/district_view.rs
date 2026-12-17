//! Stream the eight surrounding tiles and the player's tile; at most one new
//! tile is uploaded per frame. Static collision and campaign ownership outlive meshes.
use super::{
    MapMaterials, MapStreaming, Mat, Parts,
    data::pip,
    districts::{self, Key, TILE},
    occlusion::CutawayMaterials,
    spawn_parts_cutaway,
};
use crate::{
    geom::{self, MeshBuf},
    player::Player,
    sectors::{CORE_MAX, CORE_MIN},
    survival::TRADE_SPOTS,
};
use bevy::{
    prelude::*,
    tasks::{AsyncComputeTaskPool, Task, futures::check_ready},
};
use std::{collections::BTreeMap, f32::consts::FRAC_PI_2};

#[derive(Resource, Default)]
pub(super) struct Resident {
    live: BTreeMap<Key, Entity>,
    pending: Option<(Key, Task<Parts>)>,
}
fn origin(k: Key) -> Vec2 {
    Vec2::new(k.0 as f32, k.1 as f32) * TILE
}
fn wanted(p: Vec2) -> Vec<Key> {
    let (cx, cz) = districts::key(p, TILE);
    let mut wanted = Vec::with_capacity(9);
    for x in cx - 1..=cx + 1 {
        for z in cz - 1..=cz + 1 {
            let lo = origin((x, z));
            let hi = lo + TILE;
            if lo.cmpge(districts::MIN).all()
                && hi.cmple(districts::MAX).all()
                && !(lo.cmpge(CORE_MIN).all() && hi.cmple(CORE_MAX).all())
            {
                wanted.push((x, z));
            }
        }
    }
    wanted.sort_by(|&a, &b| {
        (origin(a) + TILE * 0.5)
            .distance_squared(p)
            .total_cmp(&(origin(b) + TILE * 0.5).distance_squared(p))
    });
    wanted
}
/// The outer tiles within `radius` of `p` that are on screen, and how many
/// there are. Past the hand-built map there are no chunks: these are the
/// streets a loading screen waits for there.
pub(super) fn near_counts(resident: &Resident, p: Vec2, radius: f32) -> (usize, usize) {
    let mut counts = (0, 0);
    for k in wanted(p) {
        let lo = origin(k);
        let gap = (lo - p).max(p - (lo + TILE)).max(Vec2::ZERO);
        if gap.length() < radius {
            counts.1 += 1;
            counts.0 += usize::from(resident.live.contains_key(&k));
        }
    }
    counts
}
pub(super) fn stream(
    mut commands: Commands,
    cfg: Res<MapStreaming>,
    mut resident: ResMut<Resident>,
    mut meshes: ResMut<Assets<Mesh>>,
    mats: Option<Res<MapMaterials>>,
    cutaway_mats: Option<Res<CutawayMaterials>>,
    player: Option<Single<&Transform, With<Player>>>,
) {
    let (Some(mats), Some(player)) = (mats, player) else {
        return;
    };
    if !cfg.enabled {
        return;
    }
    let wanted = wanted(player.translation.xz());
    resident.live.retain(|k, e| {
        if wanted.contains(k) {
            true
        } else {
            commands.entity(*e).despawn();
            false
        }
    });
    if resident
        .pending
        .as_ref()
        .is_some_and(|(k, _)| !wanted.contains(k))
    {
        resident.pending = None;
    }
    if let Some((k, task)) = resident.pending.as_mut()
        && let Some(parts) = check_ready(task)
    {
        let k = *k;
        let root = commands
            .spawn((Transform::default(), Visibility::default()))
            .with_children(|c| {
                spawn_parts_cutaway(c, &mut meshes, &mats, cutaway_mats.as_deref(), parts, ())
            })
            .id();
        resident.live.insert(k, root);
        resident.pending = None;
    }
    if resident.pending.is_none()
        && let Some(&k) = wanted.iter().find(|k| !resident.live.contains_key(k))
    {
        resident.pending = Some((
            k,
            AsyncComputeTaskPool::get().spawn(async move { build(k) }),
        ));
    }
}
fn cap(p: &[Vec2], y: f32) -> MeshBuf {
    let xy: Vec<_> = p.iter().map(|v| Vec2::new(v.x, -v.y)).collect();
    geom::shape(&xy).transformed(geom::at(0., y, 0.) * Mat4::from_rotation_x(-FRAC_PI_2))
}
fn box_at(out: &mut Parts, p: Vec2, y: f32, size: Vec3, color: u32) {
    out.add(
        Mat::VCol,
        &geom::cuboid(size.x, size.y, size.z),
        geom::at(p.x, y, p.y),
        geom::hex(color),
    );
}
fn stall(out: &mut Parts, p: Vec2, bright: bool) {
    for x in [-1.5, 1.5] {
        for z in [-0.9, 0.9] {
            box_at(
                out,
                p + Vec2::new(x, z),
                1.2,
                Vec3::new(0.07, 2.4, 0.07),
                0x4a5557,
            );
        }
    }
    for i in 0..7 {
        let color = if i % 2 == 0 {
            if bright { 0xae452f } else { 0x326960 }
        } else {
            0xe3cfa6
        };
        box_at(
            out,
            p + Vec2::new(i as f32 * 0.5 - 1.5, 0.),
            2.43,
            Vec3::new(0.51, 0.13, 2.25),
            color,
        );
    }
    box_at(
        out,
        p + Vec2::new(0., 0.65),
        0.78,
        Vec3::new(3.0, 0.14, 0.54),
        0x8a5d3e,
    );
}
fn build(k: Key) -> Parts {
    let city = districts::atlas();
    let mut out = Parts::default();
    let lo = origin(k);
    let ground = geom::plane(TILE, TILE)
        .transformed(
            geom::at(lo.x + TILE / 2., -0.04, lo.y + TILE / 2.) * Mat4::from_rotation_x(-FRAC_PI_2),
        )
        .map_uv(|_, p| [p[0] / 8., p[2] / 8.]);
    out.get(Mat::Ground).append(ground);
    if let Some(t) = city.tiles.get(&k) {
        for park in &t.parks {
            out.get(Mat::VCol)
                .append(cap(park, 0.008).tinted(geom::hex(0x718663)));
            // Small planted clusters follow the actual park footprint, including Youth Park.
            for x in 0..8 {
                for z in 0..8 {
                    let p = lo + Vec2::new(x as f32 * 25. + 13., z as f32 * 25. + 8.);
                    if pip(p, park)
                        && !city.inside_building(p)
                        && t.roads
                            .iter()
                            .all(|r| super::data::seg_dist(p, r.a, r.b) > r.width * 0.5 + 2.)
                    {
                        box_at(&mut out, p, 1.8, Vec3::new(0.35, 3.6, 0.35), 0x685644);
                        out.add(
                            Mat::VCol,
                            &geom::sphere(2.1, 6, 4),
                            geom::at(p.x, 3.8, p.y),
                            geom::hex(0x456843),
                        );
                    }
                }
            }
        }
        for r in &t.roads {
            let dir = (r.b - r.a).normalize_or_zero();
            let n = Vec2::new(-dir.y, dir.x);
            let strip =
                |w: f32, y: f32| cap(&[r.a - n * w, r.a + n * w, r.b + n * w, r.b - n * w], y);
            // Shared materials and a thin sidewalk lip distinguish alleys from broad streets.
            out.get(Mat::Walk).append(strip(r.width * 0.5 + 0.7, 0.018));
            out.get(Mat::Road)
                .append(strip(r.width * 0.5, 0.035).map_uv(|_, p| [p[0] / 6., p[2] / 6.]));
        }
        for (i, (floors, p)) in t.buildings.iter().enumerate() {
            let h = *floors as f32 * 3.1;
            let tint = [0xbab2a6, 0xcfbda9, 0xa5aaa4, 0xb39786][i % 4];
            let winding = geom::signed_area(p).signum();
            for (&a, &b) in p.iter().zip(p.iter().cycle().skip(1)) {
                let d = b - a;
                if d.length_squared() < 0.01 {
                    continue;
                }
                let n = Vec2::new(d.y, -d.x).normalize() * winding;
                let start = out.get(Mat::Wall((i % 3) as u8));
                let base = start.vcount() as u32;
                for (at, y, u) in [
                    (a, 0., 0.),
                    (b, 0., d.length()),
                    (b, h, d.length()),
                    (a, h, 0.),
                ] {
                    start.pos.push([at.x, y, at.y]);
                    start.nrm.push([n.x, 0., n.y]);
                    start.uv.push([u / 4., y / 3.1]);
                    start.col.push(geom::hex(tint));
                }
                let indices = if winding > 0. {
                    [0, 2, 1, 0, 3, 2]
                } else {
                    [0, 1, 2, 0, 2, 3]
                };
                start.idx.extend(indices.map(|j| base + j));
            }
            out.get(Mat::Roof((i % 3) as u8))
                .append(cap(p, h).map_uv(|_, p| [p[0] / 6., p[2] / 6.]));
        }
    }
    let market = Vec2::from_array(TRADE_SPOTS[1].pos);
    if districts::key(market, TILE) == k {
        for x in [-3.4, 0., 3.4] {
            stall(&mut out, market + Vec2::new(x, 2.2), true);
        }
    }
    for &(id, p) in &city.caches {
        if districts::key(p, TILE) == k {
            if [6, 8, 9, 10, 12].contains(&id) {
                stall(&mut out, p, false);
            } else {
                box_at(
                    &mut out,
                    p + Vec2::new(0., 0.8),
                    0.4,
                    Vec3::new(2.2, 0.8, 0.6),
                    0x70664c,
                );
            }
        }
    }
    out
}
