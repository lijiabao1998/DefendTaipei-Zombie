//! Deterministic, walkable ground-floor furnishings inspired by Web v24.42.0
//! `map/interiors.ts`. Furniture, collision and scavenging share one catalogue.
//! A bounded near layer batches each room into one body and one stock draw.

use std::collections::{HashMap, HashSet};
use std::f32::consts::FRAC_PI_2;
use std::hash::{Hash, Hasher};

use bevy::prelude::*;

use super::data::{Bld, CELL, Seg, WorldData, pip, seg_dist};
use crate::game_flow::Campaign;
use crate::geom::{self, MeshBuf, hex};
use crate::player::{PLAYER_RADIUS, Player};
use crate::survival::Stash;
use crate::worldplay::ScavengeState;

const MAX_ROOM_FIXTURES: usize = 7;
const MAX_LIVE_ROOMS: usize = 10;
const LIVE_RANGE: f32 = 44.0;
const MAX_PRODUCTS: usize = 18;
const FRONT_CLEARANCE: f32 = 0.64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FixtureKind {
    Shelf,
    Fridge,
    Counter,
    Medicine,
    Locker,
    Wardrobe,
    Kitchen,
    Altar,
    Bed,
    Sofa,
    Table,
}

impl FixtureKind {
    /// Width, height, depth in metres; local +Z is the accessible front.
    pub fn size(self) -> Vec3 {
        match self {
            Self::Shelf => Vec3::new(1.8, 1.8, 0.55),
            Self::Fridge => Vec3::new(1.5, 2.05, 0.72),
            Self::Counter => Vec3::new(1.6, 1.15, 0.7),
            Self::Medicine => Vec3::new(1.4, 1.85, 0.48),
            Self::Locker => Vec3::new(1.35, 1.9, 0.6),
            Self::Wardrobe => Vec3::new(1.35, 1.95, 0.6),
            Self::Kitchen => Vec3::new(1.7, 1.0, 0.65),
            Self::Altar => Vec3::new(1.3, 1.9, 0.85),
            Self::Bed => Vec3::new(1.45, 0.72, 2.0),
            Self::Sofa => Vec3::new(1.9, 0.95, 0.72),
            Self::Table => Vec3::new(1.25, 0.85, 1.1),
        }
    }

    pub(crate) fn loot(self) -> Option<&'static str> {
        Some(match self {
            Self::Shelf => "shelf",
            Self::Fridge => "fridge",
            Self::Counter => "counter",
            Self::Medicine => "medshelf",
            Self::Locker => "armory",
            Self::Wardrobe => "wardrobe",
            Self::Kitchen => "kitchen",
            Self::Altar => "altar",
            Self::Bed | Self::Sofa | Self::Table => return None,
        })
    }

    pub(crate) fn labels(self) -> (&'static str, &'static str) {
        match self {
            Self::Shelf => ("泡麵零食貨架", "Noodles and snacks shelf"),
            Self::Fridge => ("飲料冷藏櫃", "Drinks refrigerator"),
            Self::Counter => ("結帳櫃台", "Checkout counter"),
            Self::Medicine => ("藥品保健櫃", "Medicine cabinet"),
            Self::Locker => ("警用裝備櫃", "Police equipment locker"),
            Self::Wardrobe => ("木製衣櫃", "Wooden wardrobe"),
            Self::Kitchen => ("流理臺與廚櫃", "Kitchen cupboards"),
            Self::Altar => ("神明桌與公媽龕", "Family shrine"),
            Self::Bed => ("床鋪", "Bed"),
            Self::Sofa => ("木沙發", "Wooden sofa"),
            Self::Table => ("餐桌與紅板凳", "Dining table and stools"),
        }
    }
}

/// The ID and approach are shared with the loot panel. First loot fixture keeps
/// native legacy `c{id}`; later IDs use a fixed layout slot, never a live entity.
#[derive(Clone, Debug)]
pub struct Fixture {
    pub id: String,
    pub building: u32,
    pub pos: Vec2,
    pub approach: Vec2,
    pub front: Vec2,
    pub kind: FixtureKind,
    pub loot: Option<&'static str>,
    pub label_zh: &'static str,
    pub label_en: &'static str,
}

impl Fixture {
    pub fn tangent(&self) -> Vec2 {
        Vec2::new(self.front.y, -self.front.x)
    }

    pub fn corners(&self) -> [Vec2; 4] {
        let s = self.kind.size();
        let u = self.tangent() * (s.x * 0.5);
        let n = self.front * (s.z * 0.5);
        [
            self.pos - u - n,
            self.pos + u - n,
            self.pos + u + n,
            self.pos - u + n,
        ]
    }

    pub(crate) fn contains(&self, p: Vec2, margin: f32) -> bool {
        let d = p - self.pos;
        let size = self.kind.size();
        d.dot(self.tangent()).abs() < size.x * 0.5 + margin
            && d.dot(self.front).abs() < size.z * 0.5 + margin
    }

    pub fn segments(&self) -> impl Iterator<Item = Seg> + '_ {
        let cs = self.corners();
        (0..4).map(move |i| Seg {
            a: cs[i],
            b: cs[(i + 1) % 4],
            h: Some(self.kind.size().y),
            // Furniture is cover, not an exterior wall / window aperture.
            bld: None,
        })
    }

    fn transform(&self) -> Mat4 {
        geom::place(
            self.pos.x,
            0.04,
            self.pos.y,
            self.front.x.atan2(self.front.y),
        )
    }
}

fn circle_inside(b: &Bld, p: Vec2, r: f32) -> bool {
    pip(p, &b.pts)
        && b.pts
            .iter()
            .enumerate()
            .all(|(i, a)| seg_dist(p, *a, b.pts[(i + 1) % b.pts.len()]) >= r)
}

// Full indexed building/arcade/prop geometry, excluding furniture itself when
// re-planning an already built world in tests. Ownership also prevents nested
// or overlapping OSM footprints from furnishing the same strip of floor twice.
pub(crate) fn usable_floor(world: &WorldData, b: &Bld, p: Vec2, radius: f32) -> bool {
    if !circle_inside(b, p, radius)
        || world.bld_at(p).is_none_or(|owner| owner.id != b.id)
        || p.x < world.min.x + radius
        || p.y < world.min.y + radius
        || p.x > world.max.x - radius
        || p.y > world.max.y - radius
    {
        return false;
    }
    let cell = (p / CELL).floor().as_ivec2();
    for x in cell.x - 1..=cell.x + 1 {
        for y in cell.y - 1..=cell.y + 1 {
            for &id in world.segs_in_cell((x, y)) {
                if id as usize >= world.interior_seg_start {
                    continue;
                }
                let seg = &world.segs[id as usize];
                if seg_dist(p, seg.a, seg.b) < radius {
                    return false;
                }
            }
        }
    }
    true
}

pub(crate) fn route_hits(fixture: &Fixture, from: Vec2, to: Vec2, radius: f32) -> bool {
    let delta = to - from;
    let size = fixture.kind.size();
    let mut entry = 0.0_f32;
    let mut exit = 1.0_f32;
    for (axis, half) in [
        (fixture.tangent(), size.x * 0.5 + radius),
        (fixture.front, size.z * 0.5 + radius),
    ] {
        let start = (from - fixture.pos).dot(axis);
        let step = delta.dot(axis);
        if step.abs() < 1e-6 {
            if start.abs() >= half {
                return false;
            }
        } else {
            let a = (-half - start) / step;
            let b = (half - start) / step;
            entry = entry.max(a.min(b));
            exit = exit.min(a.max(b));
            if entry >= exit {
                return false;
            }
        }
    }
    entry < exit && exit > 0.0 && entry < 1.0
}

fn clear_route(
    world: &WorldData,
    b: &Bld,
    from: Vec2,
    to: Vec2,
    fixtures: &[Fixture],
    candidate: &Fixture,
) -> bool {
    let radius = PLAYER_RADIUS + 0.1;
    if route_hits(candidate, from, to, radius)
        || fixtures.iter().any(|f| route_hits(f, from, to, radius))
    {
        return false;
    }
    // 10 cm samples + 10 cm padding retain at least 5 cm between the
    // player's capsule and even a narrow real wall corner between samples.
    let steps = (from.distance(to) / 0.1).ceil().max(1.0) as usize;
    (0..=steps).all(|i| usable_floor(world, b, from.lerp(to, i as f32 / steps as f32), radius))
}

pub(crate) fn overlaps(a: &Fixture, b: &Fixture, gap: f32) -> bool {
    let ac = a.corners();
    let bc = b.corners();
    for axis in [a.front, a.tangent(), b.front, b.tangent()] {
        let range = |cs: &[Vec2; 4]| {
            cs.iter()
                .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), p| {
                    let d = p.dot(axis);
                    (lo.min(d), hi.max(d))
                })
        };
        let (alo, ahi) = range(&ac);
        let (blo, bhi) = range(&bc);
        if ahi + gap <= blo || bhi + gap <= alo {
            return false;
        }
    }
    true
}

fn fits(world: &WorldData, b: &Bld, f: &Fixture, existing: &[Fixture]) -> bool {
    let cs = f.corners();
    // Check complete edges, not just corners: OSM footprints may be concave.
    let contained = (0..4).all(|edge| {
        let a = cs[edge];
        let z = cs[(edge + 1) % 4];
        let n = (a.distance(z) / 0.2).ceil().max(1.0) as usize;
        (0..=n).all(|i| usable_floor(world, b, a.lerp(z, i as f32 / n as f32), 0.16))
    });
    if !contained || existing.iter().any(|e| overlaps(f, e, 0.24)) {
        return false;
    }
    let door = b.door.unwrap();
    let anchor = door.p - door.n * 1.4;
    // Every approach retains a direct capsule-wide route to the entrance.
    // This also protects the home tap and both swinging door leaves.
    clear_route(world, b, anchor, f.approach, existing, f)
        && existing
            .iter()
            .all(|e| clear_route(world, b, anchor, e.approach, existing, f))
        && !f.contains(door.p, 1.1)
}

/// A fixed layout seed does not depend on render order, stream distance or loot.
/// Narrow/irregular buildings that cannot fit safe furniture retain the legacy
/// fallback crate through worldplay instead of adding unreachable containers.
pub fn plan_room(world: &WorldData, b: &Bld) -> Vec<Fixture> {
    let Some(door) = b.door else {
        return Vec::new();
    };
    let anchor = door.p - door.n * 1.4;
    if !usable_floor(world, b, anchor, PLAYER_RADIUS + 0.06) {
        return Vec::new();
    }
    let u = door.tangent();
    let inward = -door.n;
    let (mut left, mut right, mut depth) = (0.0_f32, 0.0_f32, 0.0_f32);
    for p in &b.pts {
        let d = *p - door.p;
        left = left.min(d.dot(u));
        right = right.max(d.dot(u));
        depth = depth.max(d.dot(inward));
    }
    let kinds: &[FixtureKind] = match b.kind {
        "store" | "convenience" | "market" => &[
            FixtureKind::Shelf,
            FixtureKind::Fridge,
            FixtureKind::Counter,
            FixtureKind::Shelf,
            FixtureKind::Fridge,
            FixtureKind::Shelf,
        ],
        "pharmacy" | "hospital" | "clinic" => &[
            FixtureKind::Medicine,
            FixtureKind::Medicine,
            FixtureKind::Counter,
            FixtureKind::Medicine,
            FixtureKind::Fridge,
        ],
        "police" => &[
            FixtureKind::Locker,
            FixtureKind::Counter,
            FixtureKind::Locker,
            FixtureKind::Medicine,
            FixtureKind::Table,
        ],
        "food" | "restaurant" | "breakfast" => &[
            FixtureKind::Kitchen,
            FixtureKind::Fridge,
            FixtureKind::Counter,
            FixtureKind::Table,
            FixtureKind::Table,
        ],
        _ => &[
            FixtureKind::Wardrobe,
            FixtureKind::Kitchen,
            FixtureKind::Altar,
            FixtureKind::Sofa,
            FixtureKind::Bed,
            FixtureKind::Table,
        ],
    };
    let mut out = Vec::new();
    let mut has_legacy = false;
    for (slot, &kind) in kinds.iter().enumerate().take(MAX_ROOM_FIXTURES) {
        let size = kind.size();
        // Every spot is scored first; a fixture (with its id and labels) is
        // only made for the spots tried, best first, until one fits.
        let mut candidates: Vec<(f32, Vec2, Vec2)> = Vec::new();
        for side in [-1.0_f32, 1.0] {
            let bound = if side < 0.0 { -left } else { right };
            let min_x = 1.02 + size.z * 0.5;
            let max_x = (bound - size.z * 0.5 - 0.22).min(9.0);
            if max_x < min_x {
                continue;
            }
            for xi in 0..=4 {
                let x = side * (max_x - (max_x - min_x) * xi as f32 / 4.0);
                let first_v = (size.x * 0.5 + 1.0).max(2.2);
                let last_v = (depth - size.x * 0.5 - 0.25).min(15.0);
                let mut v = first_v;
                while v <= last_v {
                    let pos = door.p + u * x + inward * v;
                    let front = u * -side;
                    let preferred_side = if slot % 2 == 0 { -1.0 } else { 1.0 };
                    let preferred_depth = 2.4 + (slot / 2) as f32 * 2.5;
                    let score = (v - preferred_depth).abs()
                        + if side == preferred_side { 0.0 } else { 1.4 }
                        + xi as f32 * 0.28;
                    candidates.push((score, pos, front));
                    v += 0.65;
                }
            }
        }
        // stable: equal scores keep the order they were found in
        candidates.sort_by(|a, z| a.0.total_cmp(&z.0));
        let (label_zh, label_en) = kind.labels();
        let loot = kind.loot();
        let id = if loot.is_some() && !has_legacy {
            format!("c{}", b.id)
        } else {
            format!("x{}_{}", b.id, slot)
        };
        let mut fixture = Fixture {
            id,
            building: b.id,
            pos: Vec2::ZERO,
            approach: Vec2::ZERO,
            front: Vec2::ZERO,
            kind,
            loot,
            label_zh,
            label_en,
        };
        let found = candidates.into_iter().any(|(_, pos, front)| {
            fixture.pos = pos;
            fixture.approach = pos + front * (size.z * 0.5 + FRONT_CLEARANCE);
            fixture.front = front;
            fits(world, b, &fixture, &out)
        });
        if found {
            has_legacy |= fixture.loot.is_some();
            out.push(fixture);
        }
    }
    out
}

/// Add static solid furniture to exactly the collision index used by players,
/// civilians, soldiers, melee and height-aware firearm rays.
pub fn install(w: &mut WorldData) {
    let total = w.blds.len();
    let fixtures: Vec<_> = w
        .blds
        .iter()
        .enumerate()
        .flat_map(|(i, b)| {
            if i % 64 == 0 {
                crate::boot::world_part(i, total);
            }
            plan_room(w, b)
        })
        .collect();
    w.interior_seg_start = w.segs.len();
    for fixture in &fixtures {
        for segment in fixture.segments() {
            w.add_seg(segment);
        }
    }
    w.interiors = fixtures;
}

/// Preserve a valid save coordinate exactly. Only an overlap with newly added
/// furniture is relocated, to the nearest clear point of the same room. This
/// runs before door threshold protection during Continue.
pub fn restore_position(world: &WorldData, position: Vec2) -> Vec2 {
    let radius = PLAYER_RADIUS + 0.025;
    let intersecting: Vec<_> = world
        .interiors
        .iter()
        .filter(|f| f.contains(position, radius))
        .collect();
    if intersecting.is_empty() {
        return position;
    }
    let mut candidates = Vec::new();
    for fixture in &intersecting {
        let Some(building) = world.blds.iter().find(|b| b.id == fixture.building) else {
            continue;
        };
        let size = fixture.kind.size();
        let tangent = fixture.tangent();
        // Front is guaranteed connected to the entrance by the placement rule.
        candidates.push((fixture.approach, building));
        for axis in [fixture.front, -fixture.front, tangent, -tangent] {
            let half = if axis.dot(fixture.front).abs() > 0.5 {
                size.z * 0.5
            } else {
                size.x * 0.5
            };
            candidates.push((fixture.pos + axis * (half + FRONT_CLEARANCE), building));
        }
    }
    candidates.sort_by(|(a, _), (b, _)| {
        a.distance_squared(position)
            .total_cmp(&b.distance_squared(position))
    });
    candidates
        .into_iter()
        .find_map(|(candidate, building)| {
            (circle_inside(building, candidate, radius)
                && world.free(candidate, radius)
                && world
                    .interiors
                    .iter()
                    .all(|f| !f.contains(candidate, radius)))
            .then_some(candidate)
        })
        .unwrap_or(position)
}

fn rot_box(out: &mut MeshBuf, size: Vec3, p: Vec3, r: [f32; 3], color: u32) {
    out.add(
        &geom::cuboid(size.x, size.y, size.z),
        geom::trs(p.into(), r, [1.0; 3]),
        hex(color),
    );
}

fn box_part(out: &mut MeshBuf, size: Vec3, p: Vec3, color: u32) {
    out.add(
        &geom::cuboid(size.x, size.y, size.z),
        Mat4::from_translation(p),
        hex(color),
    );
}

fn cylinder_part(out: &mut MeshBuf, r: f32, height: f32, p: Vec3, color: u32) {
    out.add(
        &geom::cylinder(r, r, height, 8),
        Mat4::from_translation(p),
        hex(color),
    );
}

fn tapered_cyl(
    out: &mut MeshBuf,
    rt: f32,
    rb: f32,
    height: f32,
    seg: usize,
    p: Vec3,
    r: [f32; 3],
    color: u32,
) {
    out.add(
        &geom::cylinder(rt, rb, height, seg),
        geom::trs(p.into(), r, [1.0; 3]),
        hex(color),
    );
}

fn sphere_part(out: &mut MeshBuf, r: f32, p: Vec3, scale: Vec3, color: u32) {
    out.add(
        &geom::sphere(r, 8, 5),
        geom::trs(p.into(), [0.0; 3], scale.into()),
        hex(color),
    );
}

pub(crate) fn body_mesh(kind: FixtureKind) -> MeshBuf {
    let mut m = MeshBuf::default();
    let s = kind.size();
    let (w, d, h) = (s.x, s.z, s.y);
    let wood = 0x805837;
    let dark = 0x452f22;
    let steel = 0xa3aca6;
    match kind {
        FixtureKind::Shelf | FixtureKind::Medicine | FixtureKind::Fridge => {
            let fridge = kind == FixtureKind::Fridge;
            let pharmacy = kind == FixtureKind::Medicine;
            let frame = if fridge {
                0x2e3b36
            } else if pharmacy {
                0xe4e8e2
            } else {
                0xc8cfc6
            };
            // Backplate & dark base kick plinth
            box_part(
                &mut m,
                Vec3::new(w, h - 0.10, 0.05),
                Vec3::new(0.0, h * 0.5 + 0.05, -d * 0.5 + 0.025),
                if fridge { 0xd8dfd4 } else { 0xd8d2be },
            );
            box_part(
                &mut m,
                Vec3::new(w - 0.02, 0.10, d - 0.03),
                Vec3::new(0.0, 0.05, 0.0),
                0x232829,
            );
            // Tapered side cheek uprights
            for x in [-w * 0.5 + 0.03, w * 0.5 - 0.03] {
                box_part(
                    &mut m,
                    Vec3::new(0.06, h, d),
                    Vec3::new(x, h * 0.5, 0.0),
                    frame,
                );
                if !fridge {
                    box_part(
                        &mut m,
                        Vec3::new(0.018, h * 0.85, 0.04),
                        Vec3::new(x * 0.96, h * 0.48, d * 0.5 - 0.015),
                        if pharmacy { 0x267e66 } else { 0x3b4448 },
                    );
                }
            }
            // Shelves with front wire rail + price strip + promotional cards
            for (row, y) in [0.14_f32, 0.57, 1.0, 1.43].into_iter().enumerate() {
                box_part(
                    &mut m,
                    Vec3::new(w - 0.06, 0.04, d - 0.04),
                    Vec3::new(0.0, y, -0.01),
                    frame,
                );
                box_part(
                    &mut m,
                    Vec3::new(w - 0.09, 0.055, 0.022),
                    Vec3::new(0.0, y - 0.008, d * 0.5 - 0.012),
                    if pharmacy {
                        0x267e66
                    } else if fridge {
                        0x2c6d92
                    } else {
                        0xae3c2a
                    },
                );
                box_part(
                    &mut m,
                    Vec3::new(w - 0.12, 0.012, 0.012),
                    Vec3::new(0.0, y + 0.038, d * 0.5 - 0.025),
                    steel,
                );
                if row > 0 {
                    for i in 0..4 {
                        box_part(
                            &mut m,
                            Vec3::new(0.13, 0.045, 0.008),
                            Vec3::new(-w * 0.35 + i as f32 * w * 0.23, y - 0.006, d * 0.5 + 0.004),
                            if i % 2 == 0 { 0xf4dd72 } else { 0xeee8d2 },
                        );
                    }
                }
            }
            // Header fascia & signature top detailing
            box_part(
                &mut m,
                Vec3::new(w, 0.18, d),
                Vec3::new(0.0, h - 0.09, 0.0),
                if pharmacy {
                    0x267e66
                } else if fridge {
                    0x232d2b
                } else {
                    0x475156
                },
            );
            if fridge {
                // Taiwanese convenience store backlit brand header & twin glass-frame doors
                for (dy, col) in [(0.05, 0xeb6a2b), (0.01, 0x2a8d56), (-0.03, 0xd83226)] {
                    box_part(
                        &mut m,
                        Vec3::new(w - 0.14, 0.034, 0.016),
                        Vec3::new(0.0, h - 0.09 + dy, d * 0.5 + 0.004),
                        col,
                    );
                }
                // Brushed aluminum vertical mullions + rails
                for x in [-w * 0.44, 0.0, w * 0.44] {
                    box_part(
                        &mut m,
                        Vec3::new(0.04, h - 0.38, 0.038),
                        Vec3::new(x, 0.99, d * 0.5 - 0.004),
                        0xc4cbd0,
                    );
                }
                for y in [0.19, 1.81] {
                    box_part(
                        &mut m,
                        Vec3::new(w - 0.08, 0.04, 0.038),
                        Vec3::new(0.0, y, d * 0.5 - 0.004),
                        0xc4cbd0,
                    );
                }
                // Ergonomic vertical curved chrome handles with standoffs
                for x in [-0.075_f32, 0.075] {
                    box_part(
                        &mut m,
                        Vec3::new(0.024, 0.42, 0.024),
                        Vec3::new(x, 1.06, d * 0.5 + 0.038),
                        0xe3e7ea,
                    );
                    for dy in [-0.17, 0.17] {
                        box_part(
                            &mut m,
                            Vec3::new(0.022, 0.024, 0.034),
                            Vec3::new(x, 1.06 + dy, d * 0.5 + 0.02),
                            0x8a9298,
                        );
                    }
                }
                // Compressor louver slats
                for i in 0..5 {
                    box_part(
                        &mut m,
                        Vec3::new(w - 0.24, 0.016, 0.012),
                        Vec3::new(0.0, 0.03 + i as f32 * 0.024, d * 0.5 - 0.005),
                        0x141a18,
                    );
                }
            } else if pharmacy {
                // Illuminated white signboard plaque & 3D emerald cross badge
                box_part(
                    &mut m,
                    Vec3::new(w * 0.72, 0.13, 0.022),
                    Vec3::new(0.0, h - 0.09, d * 0.5 - 0.002),
                    0xf6f8f5,
                );
                box_part(
                    &mut m,
                    Vec3::new(0.038, 0.10, 0.018),
                    Vec3::new(-w * 0.24, h - 0.09, d * 0.5 + 0.012),
                    0x228b5b,
                );
                box_part(
                    &mut m,
                    Vec3::new(0.10, 0.038, 0.018),
                    Vec3::new(-w * 0.24, h - 0.09, d * 0.5 + 0.012),
                    0x228b5b,
                );
                // Apothecary lower door handles
                for x in [-0.14, 0.14] {
                    box_part(
                        &mut m,
                        Vec3::new(0.022, 0.12, 0.024),
                        Vec3::new(x, 0.34, d * 0.5 - 0.005),
                        steel,
                    );
                }
            } else {
                // Taiwanese supermarket top promo valence
                box_part(
                    &mut m,
                    Vec3::new(w - 0.12, 0.10, 0.024),
                    Vec3::new(0.0, h - 0.09, d * 0.5 + 0.004),
                    0xc9422b,
                );
                box_part(
                    &mut m,
                    Vec3::new(w * 0.65, 0.055, 0.016),
                    Vec3::new(0.0, h - 0.09, d * 0.5 + 0.016),
                    0xf4de78,
                );
            }
        }
        FixtureKind::Wardrobe | FixtureKind::Locker => {
            let locker = kind == FixtureKind::Locker;
            let paint = if locker { 0x4b5c55 } else { 0x7e5435 };
            let accent = if locker { 0x62736a } else { 0x996b45 };
            // Main body & kick base / bun feet
            box_part(
                &mut m,
                Vec3::new(w, h - 0.14, d - 0.04),
                Vec3::new(0.0, h * 0.5 + 0.02, -0.01),
                paint,
            );
            if locker {
                box_part(
                    &mut m,
                    Vec3::new(w - 0.02, 0.09, d - 0.04),
                    Vec3::new(0.0, 0.045, -0.01),
                    0x2a332f,
                );
                // Sloped dust-hood top
                rot_box(
                    &mut m,
                    Vec3::new(w + 0.02, 0.10, d),
                    Vec3::new(0.0, h - 0.05, 0.0),
                    [0.12, 0.0, 0.0],
                    0x3e4d47,
                );
            } else {
                // Crown cornice molding + four tapered bun feet
                box_part(
                    &mut m,
                    Vec3::new(w + 0.04, 0.09, d + 0.02),
                    Vec3::new(0.0, h - 0.045, 0.0),
                    0x5c3b24,
                );
                for x in [-w * 0.42, w * 0.42] {
                    for z in [-d * 0.36, d * 0.32] {
                        tapered_cyl(
                            &mut m,
                            0.045,
                            0.028,
                            0.09,
                            6,
                            Vec3::new(x, 0.045, z),
                            [0.0; 3],
                            0x422918,
                        );
                    }
                }
            }
            // Twin paneled doors & central astragal bar
            let door_h = if locker { h - 0.24 } else { h - 0.60 };
            let door_y = if locker { 0.95 } else { 1.15 };
            box_part(
                &mut m,
                Vec3::new(0.032, door_h, 0.032),
                Vec3::new(0.0, door_y, d * 0.5 - 0.01),
                dark,
            );
            for x in [-w * 0.25, w * 0.25] {
                box_part(
                    &mut m,
                    Vec3::new(w * 0.44, door_h, 0.028),
                    Vec3::new(x, door_y, d * 0.5 - 0.015),
                    accent,
                );
                box_part(
                    &mut m,
                    Vec3::new(w * 0.34, door_h - 0.14, 0.012),
                    Vec3::new(x, door_y, d * 0.5 + 0.002),
                    paint,
                );
                if locker {
                    for y in [1.46, 1.54, 1.62, 0.26, 0.34] {
                        box_part(
                            &mut m,
                            Vec3::new(w * 0.28, 0.022, 0.010),
                            Vec3::new(x, y, d * 0.5 + 0.01),
                            0x232d29,
                        );
                    }
                    // Nameplate frame & padlock hasp
                    box_part(
                        &mut m,
                        Vec3::new(0.14, 0.055, 0.010),
                        Vec3::new(x, 1.32, d * 0.5 + 0.01),
                        0xd8dccf,
                    );
                    box_part(
                        &mut m,
                        Vec3::new(0.038, 0.075, 0.032),
                        Vec3::new(x * 0.28, 0.98, d * 0.5 + 0.02),
                        steel,
                    );
                    box_part(
                        &mut m,
                        Vec3::new(0.034, 0.042, 0.022),
                        Vec3::new(x * 0.28, 0.94, d * 0.5 + 0.032),
                        0xc49f46,
                    );
                } else {
                    tapered_cyl(
                        &mut m,
                        0.022,
                        0.016,
                        0.036,
                        8,
                        Vec3::new(x * 0.30, 1.05, d * 0.5 + 0.018),
                        [FRAC_PI_2, 0.0, 0.0],
                        0xc8a654,
                    );
                }
            }
            if !locker {
                // Two lower drawers with brass bail handles
                for y in [0.22, 0.44] {
                    box_part(
                        &mut m,
                        Vec3::new(w - 0.14, 0.18, 0.024),
                        Vec3::new(0.0, y, d * 0.5 - 0.01),
                        accent,
                    );
                    box_part(
                        &mut m,
                        Vec3::new(0.16, 0.022, 0.024),
                        Vec3::new(0.0, y, d * 0.5 + 0.012),
                        0xc8a654,
                    );
                }
            }
        }
        FixtureKind::Counter => {
            // Base cabinet, kick plinth & wrap convenience fascia
            box_part(
                &mut m,
                Vec3::new(w - 0.04, 0.09, d - 0.04),
                Vec3::new(0.0, 0.045, 0.0),
                0x242a2d,
            );
            box_part(
                &mut m,
                Vec3::new(w, 0.75, d - 0.04),
                Vec3::new(0.0, 0.46, -0.01),
                0xc4c3b2,
            );
            // Countertop slab + raised edge trim
            box_part(
                &mut m,
                Vec3::new(w + 0.02, 0.055, d),
                Vec3::new(0.0, 0.85, 0.0),
                0x2e4238,
            );
            // Convenience-store color stripes
            box_part(
                &mut m,
                Vec3::new(w, 0.15, 0.022),
                Vec3::new(0.0, 0.58, d * 0.5 - 0.012),
                0xeb6a2b,
            );
            box_part(
                &mut m,
                Vec3::new(w, 0.09, 0.022),
                Vec3::new(0.0, 0.44, d * 0.5 - 0.012),
                0x227c4e,
            );
            box_part(
                &mut m,
                Vec3::new(w, 0.08, 0.022),
                Vec3::new(0.0, 0.34, d * 0.5 - 0.012),
                0xd4332a,
            );
            // Dual-screen touchscreen POS terminal & receipt printer
            box_part(
                &mut m,
                Vec3::new(0.32, 0.045, 0.24),
                Vec3::new(w * 0.25, 0.90, 0.02),
                0x24282b,
            );
            box_part(
                &mut m,
                Vec3::new(0.07, 0.16, 0.07),
                Vec3::new(w * 0.25, 0.98, -0.04),
                0x353b40,
            );
            rot_box(
                &mut m,
                Vec3::new(0.28, 0.19, 0.026),
                Vec3::new(w * 0.25, 1.07, -0.02),
                [-0.35, 0.0, 0.0],
                0x22262a,
            );
            rot_box(
                &mut m,
                Vec3::new(0.24, 0.15, 0.014),
                Vec3::new(w * 0.25, 1.07, -0.005),
                [-0.35, 0.0, 0.0],
                0x3d7aa8,
            );
            // Receipt printer & paper ticket
            box_part(
                &mut m,
                Vec3::new(0.14, 0.10, 0.16),
                Vec3::new(w * 0.04, 0.93, 0.04),
                0x34383b,
            );
            box_part(
                &mut m,
                Vec3::new(0.06, 0.06, 0.008),
                Vec3::new(w * 0.04, 1.00, 0.06),
                0xf5f5ee,
            );
            // Iconic Taiwanese tea-egg pot (茶葉蛋電鍋) + 4 oval tea eggs
            cylinder_part(&mut m, 0.14, 0.16, Vec3::new(-0.56, 0.96, 0.02), 0x8e3326);
            cylinder_part(&mut m, 0.146, 0.022, Vec3::new(-0.56, 1.035, 0.02), steel);
            cylinder_part(
                &mut m,
                0.125,
                0.015,
                Vec3::new(-0.56, 1.028, 0.02),
                0x2c1b12,
            );
            for (ex, ez) in [(-0.04, -0.03), (0.04, -0.02), (-0.02, 0.04), (0.05, 0.04)] {
                sphere_part(
                    &mut m,
                    0.026,
                    Vec3::new(-0.56 + ex, 1.04, 0.02 + ez),
                    Vec3::new(1.0, 0.82, 1.25),
                    0x7c4f2e,
                );
            }
            // Stainless oden tray (關東煮格槽)
            box_part(
                &mut m,
                Vec3::new(0.30, 0.075, 0.26),
                Vec3::new(-0.22, 0.915, 0.02),
                steel,
            );
            box_part(
                &mut m,
                Vec3::new(0.26, 0.015, 0.22),
                Vec3::new(-0.22, 0.95, 0.02),
                0x7d582e,
            );
            for x in [-0.28, -0.16] {
                box_part(
                    &mut m,
                    Vec3::new(0.012, 0.025, 0.22),
                    Vec3::new(x, 0.955, 0.02),
                    steel,
                );
            }
            // Invoice donation box (發票捐贈箱)
            box_part(
                &mut m,
                Vec3::new(0.16, 0.18, 0.14),
                Vec3::new(w * 0.42, 0.97, 0.14),
                0xe6ecea,
            );
            box_part(
                &mut m,
                Vec3::new(0.17, 0.03, 0.15),
                Vec3::new(w * 0.42, 1.07, 0.14),
                0xd23a2c,
            );
        }
        FixtureKind::Kitchen => {
            // Mint-sage Taiwanese base cabinetry + dark kick plinth
            box_part(
                &mut m,
                Vec3::new(w - 0.04, 0.09, d - 0.04),
                Vec3::new(0.0, 0.045, 0.0),
                0x2a332e,
            );
            box_part(
                &mut m,
                Vec3::new(w, 0.74, d - 0.03),
                Vec3::new(0.0, 0.46, -0.01),
                0x9cb4a6,
            );
            // Stainless countertop + rear splash lip + cream ceramic tile backsplash
            box_part(
                &mut m,
                Vec3::new(w, 0.045, d),
                Vec3::new(0.0, 0.855, 0.0),
                steel,
            );
            box_part(
                &mut m,
                Vec3::new(w, 0.56, 0.035),
                Vec3::new(0.0, 1.15, -d * 0.5 + 0.02),
                0xe4dfd0,
            );
            // Three recessed lower cabinet doors + chrome bar pulls
            for x in [-w * 0.33, 0.0, w * 0.33] {
                box_part(
                    &mut m,
                    Vec3::new(w * 0.29, 0.64, 0.022),
                    Vec3::new(x, 0.46, d * 0.5 - 0.01),
                    0x5d7d6e,
                );
                box_part(
                    &mut m,
                    Vec3::new(0.11, 0.024, 0.028),
                    Vec3::new(x, 0.69, d * 0.5 + 0.014),
                    0xdadcd6,
                );
            }
            // Recessed stainless sink + drain + curved swan-neck chrome faucet
            box_part(
                &mut m,
                Vec3::new(0.54, 0.026, 0.42),
                Vec3::new(-0.46, 0.882, 0.02),
                0x4f5c57,
            );
            box_part(
                &mut m,
                Vec3::new(0.42, 0.028, 0.31),
                Vec3::new(-0.46, 0.892, 0.02),
                0x7e8d84,
            );
            cylinder_part(&mut m, 0.035, 0.22, Vec3::new(-0.46, 0.99, -0.19), steel);
            tapered_cyl(
                &mut m,
                0.018,
                0.018,
                0.15,
                6,
                Vec3::new(-0.46, 1.11, -0.13),
                [1.15, 0.0, 0.0],
                steel,
            );
            // Iconic Red Tatung Electric Rice Cooker (大同電鍋) centered on counter
            cylinder_part(&mut m, 0.135, 0.16, Vec3::new(0.02, 0.96, 0.04), 0xc72b23);
            cylinder_part(&mut m, 0.140, 0.022, Vec3::new(0.02, 1.03, 0.04), 0xd8ddda);
            sphere_part(
                &mut m,
                0.125,
                Vec3::new(0.02, 1.045, 0.04),
                Vec3::new(1.0, 0.46, 1.0),
                0xc8cfd2,
            );
            cylinder_part(&mut m, 0.024, 0.032, Vec3::new(0.02, 1.115, 0.04), 0x1a1c1e);
            for sx in [-0.145_f32, 0.145] {
                box_part(
                    &mut m,
                    Vec3::new(0.036, 0.024, 0.065),
                    Vec3::new(0.02 + sx, 0.98, 0.04),
                    0x1a1c1e,
                );
            }
            box_part(
                &mut m,
                Vec3::new(0.042, 0.036, 0.018),
                Vec3::new(0.02, 0.94, 0.175),
                0xeb7828,
            );
            // Dual gas stove grates & overhead angled stainless range hood (抽油煙機)
            box_part(
                &mut m,
                Vec3::new(0.58, 0.036, 0.44),
                Vec3::new(0.47, 0.892, 0.02),
                0x262c29,
            );
            for x in [0.33, 0.61] {
                cylinder_part(&mut m, 0.095, 0.022, Vec3::new(x, 0.916, 0.02), 0x171a18);
                box_part(
                    &mut m,
                    Vec3::new(0.18, 0.016, 0.018),
                    Vec3::new(x, 0.924, 0.02),
                    0x4c5450,
                );
                box_part(
                    &mut m,
                    Vec3::new(0.018, 0.016, 0.18),
                    Vec3::new(x, 0.924, 0.02),
                    0x4c5450,
                );
            }
            box_part(
                &mut m,
                Vec3::new(0.68, 0.08, 0.46),
                Vec3::new(0.47, 1.56, -0.05),
                0xb4bcb7,
            );
            rot_box(
                &mut m,
                Vec3::new(0.62, 0.18, 0.34),
                Vec3::new(0.47, 1.66, -0.10),
                [-0.18, 0.0, 0.0],
                0x8e9892,
            );
            box_part(
                &mut m,
                Vec3::new(0.28, 0.24, 0.22),
                Vec3::new(0.47, 1.82, -0.18),
                0x9ea7a2,
            );
        }
        FixtureKind::Altar => {
            // Rosewood upper altar table (上桌) with upturned scrolled ends (翹頭案)
            box_part(
                &mut m,
                Vec3::new(w - 0.06, 0.96, d * 0.46),
                Vec3::new(0.0, 0.48, -d * 0.22),
                dark,
            );
            box_part(
                &mut m,
                Vec3::new(w + 0.02, 0.055, d * 0.54),
                Vec3::new(0.0, 1.00, -d * 0.20),
                0x6e281f,
            );
            for sx in [-1.0_f32, 1.0] {
                rot_box(
                    &mut m,
                    Vec3::new(0.09, 0.065, d * 0.54),
                    Vec3::new(sx * (w * 0.5 + 0.02), 1.03, -d * 0.20),
                    [0.0, 0.0, sx * 0.32],
                    0x5d1f18,
                );
            }
            // Backlit crimson deity backdrop panel (佛祖彩) + gilded frame & side couplets
            box_part(
                &mut m,
                Vec3::new(w * 0.88, 0.76, 0.055),
                Vec3::new(0.0, 1.44, -d * 0.44),
                0x741c19,
            );
            box_part(
                &mut m,
                Vec3::new(w * 0.66, 0.62, 0.02),
                Vec3::new(0.0, 1.44, -d * 0.405),
                0xb92b21,
            );
            for x in [-w * 0.38, w * 0.38] {
                box_part(
                    &mut m,
                    Vec3::new(0.06, 0.62, 0.02),
                    Vec3::new(x, 1.44, -d * 0.40),
                    0xc9a44c,
                );
            }
            // Lower offering table (下桌) + crimson embroidered front valance (桌裙)
            box_part(
                &mut m,
                Vec3::new(w * 0.76, 0.58, d * 0.44),
                Vec3::new(0.0, 0.29, d * 0.22),
                0x8f5d3b,
            );
            box_part(
                &mut m,
                Vec3::new(w * 0.82, 0.045, d * 0.48),
                Vec3::new(0.0, 0.60, d * 0.22),
                dark,
            );
            box_part(
                &mut m,
                Vec3::new(w * 0.66, 0.36, 0.025),
                Vec3::new(0.0, 0.40, d * 0.45),
                0x9c201b,
            );
            box_part(
                &mut m,
                Vec3::new(w * 0.56, 0.04, 0.015),
                Vec3::new(0.0, 0.24, d * 0.465),
                0xd2ad4c,
            );
            // Brass twin-ear incense burner (雙耳銅香爐) + pale ash + 3 glowing incense sticks
            cylinder_part(&mut m, 0.095, 0.11, Vec3::new(-0.10, 1.09, -0.14), 0xb89445);
            cylinder_part(
                &mut m,
                0.105,
                0.024,
                Vec3::new(-0.10, 1.14, -0.14),
                0xd4b25c,
            );
            cylinder_part(
                &mut m,
                0.082,
                0.015,
                Vec3::new(-0.10, 1.146, -0.14),
                0xd6d2c5,
            );
            for sx in [-0.105_f32, 0.105] {
                box_part(
                    &mut m,
                    Vec3::new(0.028, 0.045, 0.024),
                    Vec3::new(-0.10 + sx, 1.11, -0.14),
                    0xc29e4c,
                );
            }
            for x in [-0.125, -0.10, -0.075] {
                box_part(
                    &mut m,
                    Vec3::new(0.008, 0.20, 0.008),
                    Vec3::new(x, 1.24, -0.14),
                    0xae763a,
                );
                box_part(
                    &mut m,
                    Vec3::new(0.011, 0.014, 0.011),
                    Vec3::new(x, 1.34, -0.14),
                    0xee3822,
                );
            }
            // Ancestral shrine (公媽龕) with miniature stepped eaves
            box_part(
                &mut m,
                Vec3::new(0.22, 0.40, 0.16),
                Vec3::new(w * 0.26, 1.23, -0.22),
                0x3a2015,
            );
            box_part(
                &mut m,
                Vec3::new(0.26, 0.04, 0.19),
                Vec3::new(w * 0.26, 1.44, -0.22),
                0x5b281c,
            );
            box_part(
                &mut m,
                Vec3::new(0.14, 0.28, 0.016),
                Vec3::new(w * 0.26, 1.24, -0.135),
                0xc6a34f,
            );
            // Pair of lotus-bud electric altar lamps (光明燈)
            for x in [-w * 0.36, w * 0.36] {
                cylinder_part(&mut m, 0.052, 0.05, Vec3::new(x, 1.06, -0.12), 0xb89445);
                tapered_cyl(
                    &mut m,
                    0.024,
                    0.050,
                    0.15,
                    8,
                    Vec3::new(x, 1.16, -0.12),
                    [0.0; 3],
                    0xb8241c,
                );
            }
            // Lower offering plate & 3 orange tangerines (敬果)
            cylinder_part(
                &mut m,
                0.13,
                0.024,
                Vec3::new(0.0, 0.64, d * 0.24),
                0xe6e0cf,
            );
            for (fx, fz) in [(-0.04, 0.02), (0.04, 0.02), (0.0, -0.04)] {
                sphere_part(
                    &mut m,
                    0.032,
                    Vec3::new(fx, 0.675, d * 0.24 + fz),
                    Vec3::new(1.05, 0.85, 1.05),
                    0xe87b22,
                );
            }
        }
        FixtureKind::Bed => {
            // Wood frame & corner legs
            box_part(
                &mut m,
                Vec3::new(w, 0.26, d - 0.02),
                Vec3::new(0.0, 0.20, 0.0),
                wood,
            );
            for x in [-w * 0.44, w * 0.44] {
                for z in [-d * 0.46, d * 0.46] {
                    box_part(
                        &mut m,
                        Vec3::new(0.09, 0.12, 0.09),
                        Vec3::new(x, 0.06, z),
                        dark,
                    );
                }
            }
            // Slatted wooden headboard with top cap rail
            for x in [-w * 0.47, w * 0.47] {
                box_part(
                    &mut m,
                    Vec3::new(0.075, 0.72, 0.075),
                    Vec3::new(x, 0.36, -d * 0.5 + 0.04),
                    dark,
                );
            }
            box_part(
                &mut m,
                Vec3::new(w, 0.07, 0.08),
                Vec3::new(0.0, 0.70, -d * 0.5 + 0.04),
                dark,
            );
            for i in -2..=2 {
                box_part(
                    &mut m,
                    Vec3::new(0.14, 0.42, 0.03),
                    Vec3::new(i as f32 * 0.24, 0.48, -d * 0.5 + 0.04),
                    wood,
                );
            }
            // Stitched mattress + Taiwanese woven bamboo cooling mat (涼蓆) band at head
            box_part(
                &mut m,
                Vec3::new(w - 0.04, 0.16, d - 0.10),
                Vec3::new(0.0, 0.40, 0.02),
                0xd2d0be,
            );
            box_part(
                &mut m,
                Vec3::new(w - 0.08, 0.024, d * 0.28),
                Vec3::new(0.0, 0.49, -d * 0.28),
                0xc5a66c,
            );
            // Quilted duvet & lighter turn-down cuff + rounded pillows
            box_part(
                &mut m,
                Vec3::new(w - 0.06, 0.065, d * 0.62),
                Vec3::new(0.0, 0.515, d * 0.14),
                0x4f7686,
            );
            box_part(
                &mut m,
                Vec3::new(w - 0.05, 0.072, 0.18),
                Vec3::new(0.0, 0.525, -d * 0.14),
                0xdbe2df,
            );
            for x in [-w * 0.23, w * 0.23] {
                sphere_part(
                    &mut m,
                    0.18,
                    Vec3::new(x, 0.54, -d * 0.34),
                    Vec3::new(1.35, 0.42, 0.92),
                    0xede7d5,
                );
            }
        }
        FixtureKind::Sofa => {
            // Traditional Taiwanese carved teak frame & splayed legs
            box_part(
                &mut m,
                Vec3::new(w, 0.28, d - 0.04),
                Vec3::new(0.0, 0.26, 0.0),
                dark,
            );
            for x in [-w * 0.45, w * 0.45] {
                for z in [-d * 0.40, d * 0.38] {
                    box_part(
                        &mut m,
                        Vec3::new(0.08, 0.16, 0.08),
                        Vec3::new(x, 0.08, z),
                        dark,
                    );
                }
            }
            // Slatted wood backrest + top rail + vertical spindles
            box_part(
                &mut m,
                Vec3::new(w, 0.08, 0.075),
                Vec3::new(0.0, 0.91, -d * 0.44),
                dark,
            );
            for i in -4..=4 {
                box_part(
                    &mut m,
                    Vec3::new(0.055, 0.54, 0.036),
                    Vec3::new(i as f32 * 0.20, 0.62, -d * 0.44),
                    wood,
                );
            }
            // Slatted side armrests
            for x in [-w * 0.46, w * 0.46] {
                box_part(
                    &mut m,
                    Vec3::new(0.11, 0.06, d - 0.02),
                    Vec3::new(x, 0.65, 0.0),
                    dark,
                );
                for z in [-d * 0.35, 0.0, d * 0.35] {
                    box_part(
                        &mut m,
                        Vec3::new(0.07, 0.28, 0.07),
                        Vec3::new(x, 0.50, z),
                        wood,
                    );
                }
            }
            // Three tailored seat cushions, angled backrest cushions + accent throw pillows
            for (idx, x) in [-0.56_f32, 0.0, 0.56].into_iter().enumerate() {
                box_part(
                    &mut m,
                    Vec3::new(0.54, 0.11, d * 0.78),
                    Vec3::new(x, 0.44, 0.04),
                    0xbca47b,
                );
                rot_box(
                    &mut m,
                    Vec3::new(0.50, 0.36, 0.075),
                    Vec3::new(x, 0.67, -d * 0.32),
                    [-0.14, 0.0, 0.0],
                    0xa98c5f,
                );
                if idx != 1 {
                    let sign = if idx == 0 { -1.0 } else { 1.0 };
                    rot_box(
                        &mut m,
                        Vec3::new(0.16, 0.24, 0.10),
                        Vec3::new(x + sign * 0.14, 0.58, 0.02),
                        [0.0, sign * 0.35, sign * -0.25],
                        0xc46b3b,
                    );
                }
            }
        }
        FixtureKind::Table => {
            // Folding Taiwanese dining table with laminated woodgrain top + edge rim
            box_part(
                &mut m,
                Vec3::new(0.92, 0.042, 0.68),
                Vec3::new(0.0, 0.76, 0.0),
                0xc8b989,
            );
            box_part(
                &mut m,
                Vec3::new(0.94, 0.022, 0.70),
                Vec3::new(0.0, 0.75, 0.0),
                0x3e4842,
            );
            // Stainless tubular legs + X cross stretchers
            for x in [-0.36, 0.36] {
                for z in [-0.24, 0.24] {
                    box_part(
                        &mut m,
                        Vec3::new(0.042, 0.73, 0.042),
                        Vec3::new(x, 0.365, z),
                        0x8b9590,
                    );
                }
                rot_box(
                    &mut m,
                    Vec3::new(0.026, 0.66, 0.026),
                    Vec3::new(x, 0.37, 0.0),
                    [0.62, 0.0, 0.0],
                    0x6a736e,
                );
            }
            // Iconic Taiwanese red plastic round stools (紅色塑膠圓凳) with center finger hole
            for x in [-0.46, 0.46] {
                let sz = 0.32;
                tapered_cyl(
                    &mut m,
                    0.148,
                    0.132,
                    0.042,
                    10,
                    Vec3::new(x, 0.40, sz),
                    [0.0; 3],
                    0xc03223,
                );
                cylinder_part(&mut m, 0.018, 0.045, Vec3::new(x, 0.40, sz), 0x261210);
                for a in 0..4 {
                    let ang = a as f32 * FRAC_PI_2 + 0.785;
                    let (sa, ca) = ang.sin_cos();
                    rot_box(
                        &mut m,
                        Vec3::new(0.036, 0.38, 0.036),
                        Vec3::new(x + sa * 0.105, 0.19, sz + ca * 0.105),
                        [ca * 0.10, 0.0, -sa * 0.10],
                        0xad2a1e,
                    );
                }
            }
            // Rice bowls, soy-sauce bottle & chopstick tube on the tabletop
            for (bx, bz) in [(0.14, 0.04), (-0.18, -0.06)] {
                tapered_cyl(
                    &mut m,
                    0.072,
                    0.044,
                    0.052,
                    8,
                    Vec3::new(bx, 0.808, bz),
                    [0.0; 3],
                    0xebe6d2,
                );
            }
            cylinder_part(&mut m, 0.038, 0.11, Vec3::new(-0.04, 0.84, 0.10), steel);
            cylinder_part(&mut m, 0.032, 0.12, Vec3::new(0.24, 0.84, -0.10), 0x261914);
            cylinder_part(&mut m, 0.014, 0.025, Vec3::new(0.24, 0.91, -0.10), 0xc03223);
        }
    }
    m.jitter()
}

/// A render treatment of the existing, collision-backed kitchen fixture. A
/// signed food shop may have native legacy `home` loot classification; this
/// never changes that classification, the fixture ID, stock or interaction.
pub fn market_cart_fixture(b: &Bld, kind: FixtureKind) -> bool {
    kind == FixtureKind::Kitchen
        && b.sign
            .is_some_and(|sign| matches!(sign.idx, 0 | 2 | 6 | 14))
}

pub fn market_cart_mesh() -> MeshBuf {
    let mut m = MeshBuf::default();
    let (w, d) = (1.7, 0.65);
    // Stainless pushcart silhouette, strictly inside 1.7 x 1.0 x 0.65 collision bounds.
    for x in [-0.66, 0.66] {
        for z in [-0.215, 0.215] {
            m.add(
                &geom::cylinder(0.105, 0.105, 0.055, 8),
                geom::at(x, 0.115, z) * Mat4::from_rotation_z(std::f32::consts::FRAC_PI_2),
                hex(0x262d2a),
            );
            box_part(
                &mut m,
                Vec3::new(0.045, 0.61, 0.045),
                Vec3::new(x, 0.475, z),
                0x949d96,
            );
        }
    }
    // Side stainless push-handle rails strictly inside |x| <= 0.84
    for sx in [-0.79_f32, 0.79] {
        box_part(
            &mut m,
            Vec3::new(0.03, 0.03, d - 0.14),
            Vec3::new(sx, 0.83, 0.0),
            0xc8d0ca,
        );
        for z in [-0.215, 0.215] {
            box_part(
                &mut m,
                Vec3::new(0.12, 0.028, 0.028),
                Vec3::new(sx * 0.90, 0.83, z),
                0x96a09a,
            );
        }
    }
    // Stainless countertop & lower utility shelf
    box_part(
        &mut m,
        Vec3::new(w - 0.06, 0.045, d - 0.04),
        Vec3::new(0.0, 0.78, 0.0),
        0xb8c0b8,
    );
    box_part(
        &mut m,
        Vec3::new(w - 0.08, 0.04, d - 0.08),
        Vec3::new(0.0, 0.24, 0.0),
        0x657b6b,
    );
    // Side fascia strips & guard rails
    for z in [-0.285, 0.285] {
        box_part(
            &mut m,
            Vec3::new(w - 0.12, 0.10, 0.022),
            Vec3::new(0.0, 0.68, z),
            0x5d7a6e,
        );
        box_part(
            &mut m,
            Vec3::new(w - 0.06, 0.032, 0.032),
            Vec3::new(0.0, 0.818, z),
            0xc4c8b6,
        );
    }
    // Twin open slatted produce crates under counter (empty interiors, stock from ledger)
    for (x, paint) in [(-0.43, 0x8d653f), (0.07, 0x496c60)] {
        for y in [0.39, 0.55] {
            box_part(
                &mut m,
                Vec3::new(0.42, 0.025, 0.42),
                Vec3::new(x, y - 0.065, 0.0),
                paint,
            );
            for z in [-0.20, 0.20] {
                for dy in [-0.025, 0.035] {
                    box_part(
                        &mut m,
                        Vec3::new(0.42, 0.028, 0.024),
                        Vec3::new(x, y + dy, z),
                        paint,
                    );
                }
            }
            for dx in [-0.195, 0.195] {
                box_part(
                    &mut m,
                    Vec3::new(0.024, 0.125, 0.42),
                    Vec3::new(x + dx, y, 0.0),
                    paint,
                );
            }
        }
    }
    // Recessed refuse bucket
    tapered_cyl(
        &mut m,
        0.115,
        0.10,
        0.33,
        6,
        Vec3::new(0.57, 0.43, 0.0),
        [0.0; 3],
        0x37664f,
    );
    tapered_cyl(
        &mut m,
        0.12,
        0.12,
        0.028,
        6,
        Vec3::new(0.57, 0.605, 0.0),
        [0.0; 3],
        0x263e35,
    );
    // Compact rear stainless soup pot + ladle + condiment box (strictly y <= 0.99, |z| <= 0.30)
    tapered_cyl(
        &mut m,
        0.135,
        0.135,
        0.11,
        8,
        Vec3::new(0.50, 0.855, -0.10),
        [0.0; 3],
        0xb8c0ba,
    );
    tapered_cyl(
        &mut m,
        0.115,
        0.115,
        0.015,
        8,
        Vec3::new(0.50, 0.905, -0.10),
        [0.0; 3],
        0x5a3e22,
    );
    rot_box(
        &mut m,
        Vec3::new(0.018, 0.14, 0.018),
        Vec3::new(0.55, 0.93, -0.06),
        [0.45, 0.0, -0.35],
        0xd4dad6,
    );
    box_part(
        &mut m,
        Vec3::new(0.30, 0.10, 0.16),
        Vec3::new(0.18, 0.855, -0.14),
        0xaab0a4,
    );
    box_part(
        &mut m,
        Vec3::new(0.24, 0.028, 0.13),
        Vec3::new(0.18, 0.915, -0.14),
        0x424c45,
    );
    m.jitter()
}

#[derive(Resource)]
struct InteriorArt {
    material: Handle<StandardMaterial>,
    fixtures: HashMap<FixtureKind, MeshBuf>,
}

#[derive(Component)]
pub(crate) struct InteriorView {
    pub(crate) building: u32,
    pub(crate) stock: Entity,
    fingerprint: u64,
}

/// Retained at the actual upload, since GPU-only meshes release CPU arrays.
#[derive(Component, Clone, Copy)]
pub(crate) struct InteriorGeometry {
    pub(crate) vertices: usize,
    pub(crate) min: Vec3,
    pub(crate) max: Vec3,
}

#[derive(Resource, Default)]
struct InteriorTimer(f32);

/// MapPlugin installs this plugin; no extra platform-specific setup is needed.
pub struct InteriorPlugin;

impl Plugin for InteriorPlugin {
    fn build(&self, app: &mut App) {
        let stage = crate::boot::stage(app, crate::boot::BootStage::Streets);
        app.init_resource::<InteriorTimer>()
            .add_systems(stage, setup)
            .add_systems(Update, stream.after(crate::worldplay::WorldSet));
    }
}

fn setup(mut commands: Commands, mut materials: ResMut<Assets<StandardMaterial>>) {
    let fixtures = [
        FixtureKind::Shelf,
        FixtureKind::Fridge,
        FixtureKind::Counter,
        FixtureKind::Medicine,
        FixtureKind::Locker,
        FixtureKind::Wardrobe,
        FixtureKind::Kitchen,
        FixtureKind::Altar,
        FixtureKind::Bed,
        FixtureKind::Sofa,
        FixtureKind::Table,
    ]
    .into_iter()
    .map(|kind| (kind, body_mesh(kind)))
    .collect();
    commands.insert_resource(InteriorArt {
        material: materials.add(StandardMaterial {
            base_color: Color::WHITE,
            perceptual_roughness: 0.68,
            metallic: 0.08,
            reflectance: 0.48,
            ..default()
        }),
        fixtures,
    });
}

fn product_mesh(item: &str) -> MeshBuf {
    let mut m = MeshBuf::default();
    let hash = crate::worldplay::id_hash(item);
    let color = [0xa7472f, 0xc6ae65, 0x527a4c, 0x3e7190, 0xa87941, 0xc7c6ae][hash as usize % 6];
    if matches!(
        item,
        "water"
            | "tea"
            | "boiled"
            | "rainwater"
            | "cola"
            | "sportsdrink"
            | "milk"
            | "soymilk"
            | "oil"
    ) {
        // Contoured PET bottle (stays strictly inside 0.0 <= y <= 0.25)
        tapered_cyl(
            &mut m,
            0.044,
            0.044,
            0.144,
            8,
            Vec3::new(0.0, 0.073, 0.0),
            [0.0; 3],
            if item == "water" { 0x7ab4c4 } else { color },
        );
        tapered_cyl(
            &mut m,
            0.022,
            0.044,
            0.048,
            8,
            Vec3::new(0.0, 0.168, 0.0),
            [0.0; 3],
            0xc7d6cc,
        );
        tapered_cyl(
            &mut m,
            0.025,
            0.025,
            0.032,
            6,
            Vec3::new(0.0, 0.208, 0.0),
            [0.0; 3],
            0x2d6482,
        );
        box_part(
            &mut m,
            Vec3::new(0.068, 0.068, 0.014),
            Vec3::new(0.0, 0.082, 0.038),
            0xe4dfc2,
        );
    } else if matches!(item, "noodle" | "hotnoodle" | "oden") {
        // Tapered Taiwanese instant-noodle cup + foil rim lid (y <= 0.165)
        tapered_cyl(
            &mut m,
            0.056,
            0.040,
            0.135,
            8,
            Vec3::new(0.0, 0.068, 0.0),
            [0.0; 3],
            color,
        );
        tapered_cyl(
            &mut m,
            0.059,
            0.057,
            0.020,
            8,
            Vec3::new(0.0, 0.145, 0.0),
            [0.0; 3],
            0xebe5cc,
        );
        box_part(
            &mut m,
            Vec3::new(0.074, 0.044, 0.014),
            Vec3::new(0.0, 0.080, 0.046),
            0xd8462c,
        );
    } else if matches!(
        item,
        "can" | "peanutcan" | "canfruit" | "pill" | "vitamin" | "antibiotic"
    ) {
        // Rolled-rim tin can + top silver lid + pull-tab strip (y <= 0.165)
        tapered_cyl(
            &mut m,
            0.054,
            0.054,
            0.135,
            8,
            Vec3::new(0.0, 0.068, 0.0),
            [0.0; 3],
            color,
        );
        tapered_cyl(
            &mut m,
            0.056,
            0.056,
            0.016,
            8,
            Vec3::new(0.0, 0.143, 0.0),
            [0.0; 3],
            0xc8cdc2,
        );
        box_part(
            &mut m,
            Vec3::new(0.024, 0.008, 0.036),
            Vec3::new(0.0, 0.155, 0.0),
            0x7b8280,
        );
    } else {
        // Taiwanese bento / snack box + wraparound paper sleeve (y <= 0.185)
        box_part(
            &mut m,
            Vec3::new(0.135, 0.165, 0.085),
            Vec3::new(0.0, 0.083, 0.0),
            color,
        );
        box_part(
            &mut m,
            Vec3::new(0.140, 0.052, 0.090),
            Vec3::new(0.0, 0.095, 0.0),
            0xe4dec2,
        );
        box_part(
            &mut m,
            Vec3::new(0.142, 0.018, 0.092),
            Vec3::new(0.0, 0.172, 0.0),
            0x3c4448,
        );
    }
    m
}

/// Product shapes are a bounded display of actual stacks, not a second stock
/// ledger. Empty records always clear the display; unopened previews use the
/// same deterministic generator and night bonus as the scavenging panel.
fn display_units(stock: &Stash) -> Vec<&str> {
    let mut units = Vec::new();
    // Round-robin keeps each remaining type visible before extra quantities.
    for copy in 0..4 {
        for (id, count) in stock.stacks() {
            if *count > copy && units.len() < MAX_PRODUCTS {
                units.push(id.as_str());
            }
        }
    }
    units
}

fn stock_mesh(fixtures: &[&Fixture], stocks: &[Stash]) -> MeshBuf {
    let mut m = MeshBuf::default();
    for (f, stock) in fixtures.iter().zip(stocks) {
        let cart = super::world()
            .blds
            .get(f.building as usize)
            .is_some_and(|b| market_cart_fixture(b, f.kind));
        if !matches!(
            f.kind,
            FixtureKind::Shelf | FixtureKind::Fridge | FixtureKind::Medicine
        ) && !cart
        {
            continue;
        }
        let size = f.kind.size();
        let transform = f.transform();
        for (i, id) in display_units(stock).into_iter().enumerate() {
            if cart && i >= 5 {
                break;
            }
            let row = i / 5;
            let col = i % 5;
            let p = if cart {
                Vec3::new(-0.61 + i as f32 * 0.21, 0.81, 0.08)
            } else {
                Vec3::new(
                    (col as f32 - 2.0) * (size.x - 0.25) / 5.0,
                    0.163 + row as f32 * 0.43,
                    size.z * 0.24,
                )
            };
            let scale = if cart { Vec3::splat(0.7) } else { Vec3::ONE };
            m.add_white(
                &product_mesh(id),
                transform * Mat4::from_translation(p) * Mat4::from_scale(scale),
            );
        }
    }
    m
}

pub(crate) fn stock_visual_geometry(fixtures: &[&Fixture], stocks: &[Stash]) -> MeshBuf {
    stock_mesh(fixtures, stocks)
}

fn room_body(b: &Bld, fixtures: &[&Fixture], art: &HashMap<FixtureKind, MeshBuf>) -> MeshBuf {
    let mut mesh = MeshBuf::default();
    for f in fixtures {
        if market_cart_fixture(b, f.kind) {
            mesh.add_white(&market_cart_mesh(), f.transform());
        } else {
            mesh.add_white(&art[&f.kind], f.transform());
        }
    }
    if b.kind == "home"
        && let Some(door) = b.door
    {
        let transform = geom::place(door.p.x, 0.06, door.p.y, door.n.x.atan2(door.n.y));
        // Sculpted Taiwanese blue-and-white slippers (藍白拖) & layered coir welcome mat
        for (idx, x) in [-0.84_f32, -0.64].into_iter().enumerate() {
            let yaw = if idx == 0 { 0.08 } else { -0.06 };
            let slip_tf = transform * geom::place(x, 0.0, -0.65, yaw);
            mesh.add(
                &geom::capsule(0.056, 0.16, 2, 6),
                slip_tf
                    * Mat4::from_translation(Vec3::new(0.0, 0.012, 0.0))
                    * Mat4::from_rotation_x(std::f32::consts::FRAC_PI_2)
                    * Mat4::from_scale(Vec3::new(1.0, 1.0, 0.28)),
                hex(0x2e58a2),
            );
            mesh.add(
                &geom::cuboid(0.116, 0.022, 0.075),
                slip_tf * geom::at(0.0, 0.024, 0.015),
                hex(0xdce2d6),
            );
            mesh.add(
                &geom::cuboid(0.120, 0.012, 0.016),
                slip_tf * geom::at(0.0, 0.028, 0.015),
                hex(0x2e58a2),
            );
        }
        mesh.add(
            &geom::cuboid(0.76, 0.014, 0.44),
            transform * geom::at(0.0, 0.0, -0.68),
            hex(0x8c2f26),
        );
        mesh.add(
            &geom::cuboid(0.68, 0.017, 0.36),
            transform * geom::at(0.0, 0.002, -0.68),
            hex(0x8f7e5e),
        );
    }
    mesh
}

/// Regenerate the exact production room body for geometry audits; this is not
/// an alternate display mesh and does not insert entities or change fixtures.
pub(crate) fn room_visual_geometry(b: &Bld, fixtures: &[&Fixture]) -> MeshBuf {
    let art = fixtures
        .iter()
        .map(|fixture| (fixture.kind, body_mesh(fixture.kind)))
        .collect();
    room_body(b, fixtures, &art)
}

fn stock_fingerprint(stocks: &[Stash]) -> u64 {
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    for stock in stocks {
        stock.stacks().hash(&mut hash);
    }
    hash.finish()
}

/// Keep the room's stock entity/parent stable while dropping empty render data.
/// Empty home cupboards and depleted shelves must not upload vertex-less meshes.
fn replace_stock_mesh(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    entity: Entity,
    stock: MeshBuf,
) {
    if stock.is_empty() {
        commands
            .entity(entity)
            .remove::<(Mesh3d, InteriorGeometry)>()
            .insert(Visibility::Hidden);
    } else {
        let (min, max) = stock.aabb();
        let geometry = InteriorGeometry {
            vertices: stock.vcount(),
            min,
            max,
        };
        commands.entity(entity).insert((
            Mesh3d(meshes.add(stock.into_mesh())),
            geometry,
            Visibility::Inherited,
        ));
    }
}

#[allow(clippy::too_many_arguments)]
fn stream(
    mut commands: Commands,
    time: Res<Time>,
    mut timer: ResMut<InteriorTimer>,
    art: Res<InteriorArt>,
    progress: Res<ScavengeState>,
    campaign: Res<Campaign>,
    player: Query<&Transform, With<Player>>,
    mut views: Query<(Entity, &mut InteriorView)>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    timer.0 -= time.delta_secs();
    if timer.0 > 0.0 {
        return;
    }
    timer.0 = 0.25;
    let Ok(player) = player.single() else {
        return;
    };
    let pos = player.translation.xz();
    let world = super::world();
    let mut nearest: Vec<_> = world
        .interiors
        .iter()
        // v24.15 no rooms are left in the buildings under the temple
        .filter(|f| !world.is_replaced(f.building))
        .map(|f| (f.building, f.pos.distance_squared(pos)))
        .filter(|(_, d)| *d < LIVE_RANGE * LIVE_RANGE)
        .collect();
    nearest.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut desired = Vec::new();
    for (id, _) in nearest {
        if !desired.contains(&id) {
            desired.push(id);
        }
        if desired.len() == MAX_LIVE_ROOMS {
            break;
        }
    }
    let mut existing = HashSet::new();
    for (entity, mut view) in &mut views {
        if !desired.contains(&view.building) {
            commands.entity(entity).despawn();
            continue;
        }
        existing.insert(view.building);
        let fixtures: Vec<_> = world
            .interiors
            .iter()
            .filter(|f| f.building == view.building)
            .collect();
        let stocks: Vec<_> = fixtures
            .iter()
            .map(|f| {
                f.loot.map_or_else(Stash::default, |kind| {
                    crate::worldplay::preview_container_loot(
                        &f.id,
                        kind,
                        campaign.game_min,
                        &progress,
                    )
                })
            })
            .collect();
        let fingerprint = stock_fingerprint(&stocks);
        if view.fingerprint != fingerprint {
            view.fingerprint = fingerprint;
            let stock = stock_mesh(&fixtures, &stocks);
            replace_stock_mesh(&mut commands, &mut meshes, view.stock, stock);
        }
    }
    for id in desired.into_iter().filter(|id| !existing.contains(id)) {
        let Some(building) = world.blds.iter().find(|b| b.id == id) else {
            continue;
        };
        let fixtures: Vec<_> = world
            .interiors
            .iter()
            .filter(|f| f.building == id)
            .collect();
        let stocks: Vec<_> = fixtures
            .iter()
            .map(|f| {
                f.loot.map_or_else(Stash::default, |kind| {
                    crate::worldplay::preview_container_loot(
                        &f.id,
                        kind,
                        campaign.game_min,
                        &progress,
                    )
                })
            })
            .collect();
        let stock = commands
            .spawn((
                MeshMaterial3d(art.material.clone()),
                Transform::default(),
                Visibility::Hidden,
            ))
            .id();
        replace_stock_mesh(
            &mut commands,
            &mut meshes,
            stock,
            stock_mesh(&fixtures, &stocks),
        );
        let body = room_body(building, &fixtures, &art.fixtures);
        let (min, max) = body.aabb();
        let geometry = InteriorGeometry {
            vertices: body.vcount(),
            min,
            max,
        };
        commands
            .spawn((
                InteriorView {
                    building: id,
                    stock,
                    fingerprint: stock_fingerprint(&stocks),
                },
                geometry,
                Mesh3d(meshes.add(body.into_mesh())),
                MeshMaterial3d(art.material.clone()),
                Transform::default(),
                Visibility::default(),
            ))
            .add_child(stock);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn planned_rooms_keep_entrances_and_every_fixture_reachable() {
        let world = super::super::world();
        assert!(world.interiors.len() > 500, "catalogue must be substantial");
        let mut rooms: HashMap<u32, Vec<&Fixture>> = HashMap::new();
        for f in &world.interiors {
            rooms.entry(f.building).or_default().push(f);
        }
        let mut kinds = HashSet::new();
        for (id, fixtures) in rooms {
            let b = world.blds.iter().find(|b| b.id == id).unwrap();
            assert!(fixtures.len() <= MAX_ROOM_FIXTURES);
            assert_eq!(
                fixtures.iter().filter(|f| f.id == format!("c{id}")).count(),
                1
            );
            let door = b.door.unwrap();
            let anchor = door.p - door.n * 1.4;
            for f in &fixtures {
                kinds.insert(f.kind);
                for corner in f.corners() {
                    assert!(circle_inside(b, corner, 0.13));
                }
                let steps = (anchor.distance(f.approach) / 0.15).ceil().max(1.0) as usize;
                for i in 0..=steps {
                    let p = anchor.lerp(f.approach, i as f32 / steps as f32);
                    assert!(
                        world.free(p, PLAYER_RADIUS + 0.05),
                        "{} route hits real collision at {:?}",
                        f.id,
                        p
                    );
                    assert!(
                        circle_inside(b, p, PLAYER_RADIUS + 0.05),
                        "{} route leaves footprint",
                        f.id
                    );
                    assert!(
                        fixtures
                            .iter()
                            .all(|other| !other.contains(p, PLAYER_RADIUS + 0.05)),
                        "{} unreachable",
                        f.id
                    );
                }
            }
            let repeated = plan_room(world, b);
            assert_eq!(
                fixtures
                    .iter()
                    .map(|f| (&f.id, f.pos, f.approach))
                    .collect::<Vec<_>>(),
                repeated
                    .iter()
                    .map(|f| (&f.id, f.pos, f.approach))
                    .collect::<Vec<_>>()
            );
        }
        assert_eq!(kinds.len(), 11);
        eprintln!(
            "INTERIORS fixtures={} rooms={} kinds={}",
            world.interiors.len(),
            world
                .interiors
                .iter()
                .map(|f| f.building)
                .collect::<HashSet<_>>()
                .len(),
            kinds.len()
        );
        for kind in [
            FixtureKind::Shelf,
            FixtureKind::Medicine,
            FixtureKind::Wardrobe,
            FixtureKind::Altar,
        ] {
            let f = world
                .interiors
                .iter()
                .filter(|f| f.kind == kind)
                .min_by(|a, b| {
                    a.pos
                        .distance_squared(world.spawn)
                        .total_cmp(&b.pos.distance_squared(world.spawn))
                })
                .unwrap();
            eprintln!(
                "INTERIOR_QA {:?} id={} building={} pos={:?} approach={:?}",
                kind, f.id, f.building, f.pos, f.approach
            );
        }
    }

    #[test]
    fn solid_furniture_stops_walkers_but_low_furniture_can_be_shot_over() {
        let world = super::super::world();
        let obstacles = super::super::Obstacles::new(world.clone());
        for kind in [FixtureKind::Shelf, FixtureKind::Bed, FixtureKind::Table] {
            let f = world.interiors.iter().find(|f| f.kind == kind).unwrap();
            let behind = f.pos - f.front * (f.kind.size().z * 0.5 + 0.8);
            let moved = obstacles.move_circle(f.approach, behind, PLAYER_RADIUS);
            assert!(!f.contains(moved, PLAYER_RADIUS - 0.01));
            assert!(!obstacles.los(f.approach, f.pos));
            // The nearby-own-wall exception must not erase solid furniture.
            assert!(obstacles.shot_ray(f.approach, f.pos, 0.3, 0.3, 10.0) < 1.0);
            let hit = obstacles.segment_hit(f.approach, f.pos, 0.3, 0.3).unwrap();
            assert_eq!(hit.h, Some(f.kind.size().y));
            if kind != FixtureKind::Shelf {
                assert!(obstacles.segment_hit(f.approach, f.pos, 1.7, 1.7).is_none());
            }
        }
    }

    #[test]
    fn legacy_save_inside_new_furniture_is_unstuck_without_moving_clear_positions() {
        let world = super::super::world();
        for f in world
            .interiors
            .iter()
            .filter(|f| f.loot.is_some())
            .take(200)
        {
            assert_eq!(restore_position(world, f.approach), f.approach);
            let restored = restore_position(world, f.pos);
            assert_ne!(restored, f.pos, "{} remained inside furniture", f.id);
            assert!(world.free(restored, PLAYER_RADIUS));
            assert!(
                world
                    .interiors
                    .iter()
                    .all(|other| !other.contains(restored, PLAYER_RADIUS))
            );
            let b = world.blds.iter().find(|b| b.id == f.building).unwrap();
            assert!(pip(restored, &b.pts));
        }
    }

    #[test]
    fn furniture_and_stock_have_bounded_meshes_and_empty_stock_disappears() {
        for kind in [
            FixtureKind::Shelf,
            FixtureKind::Fridge,
            FixtureKind::Counter,
            FixtureKind::Medicine,
            FixtureKind::Locker,
            FixtureKind::Wardrobe,
            FixtureKind::Kitchen,
            FixtureKind::Altar,
            FixtureKind::Bed,
            FixtureKind::Sofa,
            FixtureKind::Table,
        ] {
            let mesh = body_mesh(kind);
            assert!(
                mesh.vcount() > 0 && mesh.vcount() < 2300,
                "{kind:?}: {}",
                mesh.vcount()
            );
            assert!(
                mesh.pos.iter().flatten().all(|v| v.is_finite()),
                "{kind:?} contains non-finite vertex"
            );
        }
        for item in ["water", "noodle", "can", "bento"] {
            let pmesh = product_mesh(item);
            assert!(
                pmesh.vcount() > 0 && pmesh.vcount() <= 260,
                "{item}: {} verts",
                pmesh.vcount()
            );
            assert!(
                pmesh
                    .pos
                    .iter()
                    .all(|v| v[1] >= 0.0 && v[1] <= 0.26 && v.iter().all(|c| c.is_finite())),
                "{item} vertex out of cart bounds"
            );
        }
        let mut stock = Stash::default();
        stock.add("water", 1000);
        stock.add("can", 1000);
        stock.add("pill", 3);
        assert!(display_units(&stock).len() <= MAX_PRODUCTS);
        assert!(display_units(&stock).contains(&"pill"));
        let f = super::super::world()
            .interiors
            .iter()
            .find(|f| f.kind == FixtureKind::Shelf)
            .unwrap();
        let full = stock_mesh(&[f], &[stock]);
        assert!(full.vcount() > 0 && full.vcount() < 8000);
        assert!(stock_mesh(&[f], &[Stash::default()]).is_empty());
        assert_ne!(
            stock_fingerprint(&[Stash::default()]),
            stock_fingerprint(&[{
                let mut s = Stash::default();
                s.add("water", 1);
                s
            }])
        );
    }

    #[test]
    fn market_cart_treatment_preserves_the_existing_fixture_and_live_stock() {
        let world = super::super::world();
        let fixture = world
            .interiors
            .iter()
            .find(|f| market_cart_fixture(&world.blds[f.building as usize], f.kind))
            .expect("at least one original signed food frontage has a kitchen fixture");
        let mesh = market_cart_mesh();
        assert!(mesh.vcount() < 1_500);
        let size = fixture.kind.size();
        for vertex in &mesh.pos {
            assert!(vertex[0].abs() <= size.x * 0.5 + 0.001);
            assert!(vertex[2].abs() <= size.z * 0.5 + 0.001);
            assert!((0.0..=size.y).contains(&vertex[1]));
        }
        let mut actual = Stash::default();
        actual.add("water", 2);
        actual.add("can", 3);
        let displayed = stock_mesh(&[fixture], &[actual]);
        assert!(!displayed.is_empty());
        let inverse = fixture.transform().inverse();
        for vertex in &displayed.pos {
            let local = inverse.transform_point3(Vec3::from(*vertex));
            assert!(local.x.abs() <= size.x * 0.5);
            assert!(local.z.abs() <= size.z * 0.5);
            assert!((0.80..=size.y).contains(&local.y));
        }
        assert!(stock_mesh(&[fixture], &[Stash::default()]).is_empty());
    }
    #[test]
    fn stock_renderer_removes_empty_meshes_and_restores_visible_products() {
        let mut world = World::new();
        let mut assets = Assets::<Mesh>::default();
        let stock = world
            .spawn((Transform::from_xyz(1.0, 2.0, 3.0), Visibility::Hidden))
            .id();
        let fixture = super::super::world()
            .interiors
            .iter()
            .find(|f| f.kind == FixtureKind::Shelf)
            .unwrap();
        let mut inventory = Stash::default();
        inventory.add("water", 3);
        replace_stock_mesh(
            &mut world.commands(),
            &mut assets,
            stock,
            MeshBuf::default(),
        );
        world.flush();
        assert!(world.get::<Mesh3d>(stock).is_none());
        assert_eq!(assets.len(), 0, "empty stock must not allocate a GPU mesh");
        for _ in 0..2 {
            replace_stock_mesh(
                &mut world.commands(),
                &mut assets,
                stock,
                stock_mesh(&[fixture], std::slice::from_ref(&inventory)),
            );
            world.flush();
            let handle = world.get::<Mesh3d>(stock).unwrap();
            assert!(assets.get(&handle.0).unwrap().count_vertices() > 0);
            assert_eq!(
                *world.get::<Visibility>(stock).unwrap(),
                Visibility::Inherited
            );
            let allocated = assets.len();
            replace_stock_mesh(
                &mut world.commands(),
                &mut assets,
                stock,
                MeshBuf::default(),
            );
            world.flush();
            assert!(world.get::<Mesh3d>(stock).is_none());
            assert_eq!(*world.get::<Visibility>(stock).unwrap(), Visibility::Hidden);
            assert_eq!(
                assets.len(),
                allocated,
                "depletion must not create an empty replacement"
            );
            assert_eq!(
                world.get::<Transform>(stock).unwrap().translation,
                Vec3::new(1.0, 2.0, 3.0)
            );
        }
    }

    #[test]
    fn android_smoke_descriptor_targets_real_reachable_interactions() {
        #[derive(serde::Deserialize)]
        struct Descriptor {
            version: u8,
            shelf: Shelf,
            door: Entrance,
        }
        #[derive(serde::Deserialize)]
        struct Shelf {
            id: String,
            building: u32,
            approach: [f32; 2],
        }
        #[derive(serde::Deserialize)]
        struct Entrance {
            id: u32,
            position: [f32; 2],
        }
        let descriptor: Descriptor = serde_json::from_str(include_str!(
            "../../tests/fixtures/android-indoor-smoke.json"
        ))
        .unwrap();
        assert_eq!(descriptor.version, 1);
        let world = super::super::world();
        let shelf = world
            .interiors
            .iter()
            .find(|f| f.id == descriptor.shelf.id)
            .unwrap();
        let shelf_position = Vec2::from_array(descriptor.shelf.approach);
        assert_eq!(shelf.kind, FixtureKind::Shelf);
        assert_eq!(shelf.building, descriptor.shelf.building);
        assert!(shelf.approach.distance(shelf_position) < 0.01);
        assert!(world.free(shelf_position, PLAYER_RADIUS));
        assert_eq!(restore_position(world, shelf_position), shelf_position);
        assert_eq!(world.bld_at(shelf_position).unwrap().id, shelf.building);
        let nearest = world
            .interiors
            .iter()
            .filter(|f| f.loot.is_some())
            .min_by(|a, b| {
                a.approach
                    .distance_squared(shelf_position)
                    .total_cmp(&b.approach.distance_squared(shelf_position))
            })
            .unwrap();
        assert_eq!(nearest.id, shelf.id);
        assert!(
            world.blds[shelf.building as usize]
                .door
                .unwrap()
                .p
                .distance(shelf_position)
                > crate::doors::INTERACT_RANGE
        );

        let entrance = world
            .blds
            .iter()
            .find(|b| b.id == descriptor.door.id)
            .unwrap()
            .door
            .unwrap();
        let door_position = Vec2::from_array(descriptor.door.position);
        assert!(door_position.distance(entrance.p + entrance.n * 1.5) < 0.01);
        assert!(world.free(door_position, PLAYER_RADIUS));
        let obstacles = super::super::Obstacles::new(world.clone());
        obstacles.doors().set_open(descriptor.door.id, false);
        assert!(
            obstacles
                .collide(door_position, PLAYER_RADIUS)
                .distance(door_position)
                < 0.01
        );
        assert!(obstacles.los(door_position, entrance.p + entrance.n * 0.22));
        assert_eq!(
            crate::doors::nearest_door(door_position, &obstacles)
                .unwrap()
                .id,
            descriptor.door.id
        );
    }
}
