//! v24.5 停下來的車流 — the occupied city's streets (Web `src/map/wreckage.ts`).
//!
//! Three days after the landing the traffic simply stopped: cars left in their
//! lanes (some slewed, some crashed, a few burnt out), buses abandoned on the
//! wide roads, scooters packed nose-in along the kerbs and dropped in the lanes,
//! water-filled and jersey barriers across lanes, and litter everywhere.
//! Vehicles and barriers are low cover (cars 1.45 m, buses 2.8 m, barriers 1 m),
//! planned with the world so movement, sight and shots share them. Rendering
//! merges each 80 m cell and material into one mesh, so off-screen cells are
//! culled whole.

use bevy::prelude::*;
use std::collections::HashMap;
use std::f32::consts::FRAC_PI_2;

use super::data::{WorldData, seg_dist};
use crate::geom::{MeshBuf, cuboid, cylinder, hex, scale_col, trs};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WreckKind {
    Car,
    Bus,
    Scooter,
    Barrier,
    Debris,
    Scorch,
}

/// One placed piece: kind, ground position, heading, roll (a scooter on its
/// side) and the instance colour that tints its white parts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wreck {
    pub kind: WreckKind,
    pub p: Vec2,
    pub ang: f32,
    pub tilt: f32,
    pub color: u32,
}

impl Wreck {
    /// The Web's `Euler(0, ang, tilt, 'YXZ')` at ground level.
    pub fn matrix(&self) -> Mat4 {
        Mat4::from_translation(Vec3::new(self.p.x, 0.0, self.p.y))
            * Mat4::from_rotation_y(self.ang)
            * Mat4::from_rotation_z(self.tilt)
    }
}

/// Instances are grouped by 80 m cells.
pub const CELL_W: f32 = 80.0;

const CAR: [u32; 8] = [
    0xd8d8d8, 0x30343a, 0x8a1a1a, 0x2a4a7a, 0xbfbfbf, 0xe8e8e8, 0x6a6e72, 0x1f3a2a,
];
const SCOOT: [u32; 11] = [
    0xd8d8d4, 0xd8d8d4, 0x26282a, 0x26282a, 0x8e9498, 0x8e9498, 0xa63a30, 0x2f4f86, 0x7fa8a2,
    0xb8963a, 0xb07f90,
];
const BURNT: u32 = 0x1c1a18;
const TAXI: u32 = 0xf2c21a;

struct Rng(u32);

impl Rng {
    fn f(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as f32 / (1u32 << 24) as f32
    }
    fn pick(&mut self, v: &[u32]) -> u32 {
        v[(self.f() * v.len() as f32) as usize % v.len()]
    }
}

/// `buildWreckage`: plans every piece (`Obstacles` group 4 builds cover colliders from it).
/// `blocked` keeps doorways and the start clear; `keep_off` leaves
/// fortified corners, checkpoints, road junctions and armor routes alone
/// (checked last, so the stream is stable).
pub fn plan(
    w: &WorldData,
    blocked: impl Fn(Vec2) -> bool,
    keep_off: impl Fn(Vec2) -> bool,
) -> Vec<Wreck> {
    let mut rng = Rng(0x0005_e1ec);
    let mut out: Vec<Wreck> = Vec::new();
    let mut taken: Vec<Vec2> = Vec::new();
    let free = |p: Vec2, r: f32, taken: &[Vec2]| {
        w.bld_at(p).is_none() && !blocked(p) && taken.iter().all(|q| q.distance(p) > r)
    };
    let put = |out: &mut Vec<Wreck>, kind, p: Vec2, ang, color, tilt| {
        if keep_off(p) {
            return;
        }
        out.push(Wreck {
            kind,
            p,
            ang,
            tilt,
            color,
        });
    };
    for r in &w.roads {
        let width = r.w;
        let main = width >= 9.0; // tertiary and up: lanes of traffic
        for pair in r.p.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let l = a.distance(b);
            if l < 6.0 {
                continue;
            }
            let t = (b - a) / l;
            let n = Vec2::new(-t.y, t.x);
            let head = t.x.atan2(t.y);
            let at = |s: f32, off: f32| a + t * s + n * off;
            // kerbside scooter rows: 4–9 scooters nose-in, 0.75 m apart
            if width >= 6.0 {
                let mut s = 4.0 + rng.f() * 16.0;
                while s < l - 4.0 {
                    let side = if rng.f() < 0.5 { -1.0 } else { 1.0 };
                    let off = width / 2.0 - 0.7;
                    let count = 4 + (rng.f() * 6.0) as u32;
                    for k in 0..count {
                        let ts = s + k as f32 * 0.75;
                        if ts > l - 2.0 {
                            break;
                        }
                        let p = at(ts, off * side);
                        if w.bld_at(p).is_some() || blocked(p) {
                            continue;
                        }
                        let down = rng.f() < 0.12; // knocked over in the panic
                        let ang = head + std::f32::consts::FRAC_PI_2 * side + (rng.f() - 0.5) * 0.3;
                        let color = rng.pick(&SCOOT);
                        put(
                            &mut out,
                            WreckKind::Scooter,
                            p,
                            ang,
                            color,
                            if down { 1.35 } else { 0.0 },
                        );
                    }
                    s += 34.0 + rng.f() * 40.0;
                }
            }
            if !main && width >= 6.0 {
                // residential lanes: cars nose to tail along one kerb
                let side = if rng.f() < 0.5 { -1.0 } else { 1.0 };
                let mut s = 5.0 + rng.f() * 12.0;
                while s < l - 4.0 {
                    if rng.f() >= 0.4 {
                        let p = at(s, (width / 2.0 - 1.05) * side);
                        if free(p, 4.6, &taken) {
                            taken.push(p);
                            let burnt = rng.f() < 0.04;
                            let flip = if rng.f() < 0.5 {
                                std::f32::consts::PI
                            } else {
                                0.0
                            };
                            let ang = head + flip + (rng.f() - 0.5) * 0.12;
                            let color = if burnt {
                                BURNT
                            } else if rng.f() < 0.12 {
                                TAXI
                            } else {
                                rng.pick(&CAR)
                            };
                            put(&mut out, WreckKind::Car, p, ang, color, 0.0);
                            if burnt {
                                let a2 = rng.f() * std::f32::consts::TAU;
                                put(&mut out, WreckKind::Scorch, p, a2, 0x0c0a08, 0.0);
                            }
                        }
                    }
                    s += 6.0 + rng.f() * 14.0;
                }
            }
            if !main {
                // a dropped scooter or two on the narrow streets
                let mut s = rng.f() * 30.0;
                while s < l {
                    let p = at(s, (rng.f() - 0.5) * width * 0.5);
                    if free(p, 1.2, &taken) {
                        let ang = rng.f() * std::f32::consts::TAU;
                        let color = rng.pick(&SCOOT);
                        put(&mut out, WreckKind::Scooter, p, ang, color, 1.4);
                    }
                    s += 28.0 + rng.f() * 40.0;
                }
            } else {
                // abandoned traffic: one vehicle every 9–24 m per direction
                for dir in [-1.0_f32, 1.0] {
                    let mut s = 3.0 + rng.f() * 10.0;
                    while s < l - 3.0 {
                        let lane = dir * (width / 4.0 + (rng.f() - 0.5) * 0.8);
                        let p = at(s, lane);
                        let bus = width >= 12.0 && rng.f() < 0.1;
                        if free(p, if bus { 7.0 } else { 3.4 }, &taken) {
                            let crash = rng.f() < 0.18;
                            let slew = if crash {
                                (rng.f() - 0.5) * 1.6
                            } else {
                                (rng.f() - 0.5) * 0.22
                            };
                            let ang =
                                head + if dir < 0.0 { std::f32::consts::PI } else { 0.0 } + slew;
                            let burnt = rng.f() < 0.09;
                            taken.push(p);
                            if bus {
                                let color = if burnt {
                                    BURNT
                                } else {
                                    rng.pick(&[0x2a8a5a, 0x3a6ab8, 0xe8e8e8])
                                };
                                put(&mut out, WreckKind::Bus, p, ang, color, 0.0);
                            } else {
                                let taxi = !burnt && rng.f() < 0.2;
                                let color = if burnt {
                                    BURNT
                                } else if taxi {
                                    TAXI
                                } else {
                                    rng.pick(&CAR)
                                };
                                put(&mut out, WreckKind::Car, p, ang, color, 0.0);
                            }
                            if burnt {
                                let a2 = rng.f() * std::f32::consts::TAU;
                                put(&mut out, WreckKind::Scorch, p, a2, 0x0c0a08, 0.0);
                            }
                            // glass and paper around it
                            for _ in 0..3 {
                                let q = p + Vec2::new(rng.f() - 0.5, rng.f() - 0.5) * 5.0;
                                let a2 = rng.f() * std::f32::consts::TAU;
                                let color =
                                    rng.pick(&[0xe8e4d6, 0xbfe0e8, 0xd84a3a, 0x3a6ab8, 0xf2f2f2]);
                                put(&mut out, WreckKind::Debris, q, a2, color, 0.0);
                            }
                        }
                        s += 9.0 + rng.f() * 15.0;
                    }
                }
                // a barrier line across one lane here and there
                if l > 30.0 && rng.f() < 0.35 {
                    let s = l * (0.3 + rng.f() * 0.4);
                    let side = if rng.f() < 0.5 { -1.0 } else { 1.0 };
                    for k in 0..(width / 4.2).ceil() as u32 {
                        let p = at(s, side * (0.6 + k as f32 * 2.1));
                        if !free(p, 1.5, &taken) {
                            continue;
                        }
                        let water = rng.f() < 0.6;
                        let ang = head + std::f32::consts::FRAC_PI_2 + (rng.f() - 0.5) * 0.25;
                        let color = if water {
                            if k % 2 == 1 { 0xd8d8d8 } else { 0xc8302a }
                        } else {
                            0x9a9a94
                        };
                        put(&mut out, WreckKind::Barrier, p, ang, color, 0.0);
                    }
                }
            }
            // litter along every road
            let mut s = rng.f() * 8.0;
            while s < l {
                let p = at(s, (rng.f() - 0.5) * width);
                let a2 = rng.f() * std::f32::consts::TAU;
                let color = rng.pick(&[0xe8e4d6, 0xf2f2f2, 0x2a2a2a, 0xd84a3a, 0x8fc8c0]);
                put(&mut out, WreckKind::Debris, p, a2, color, 0.0);
                s += 7.0 + rng.f() * 10.0;
            }
        }
    }
    out
}

/// Low cover colliders for [`crate::map::Obstacles`] group 4 (vehicles and barriers).
pub fn colliders(wrecks: &[Wreck]) -> Vec<super::collide::DynamicCollider> {
    let mut out = Vec::new();
    let mut id = 0x3_0000_0000_u64;
    for x in wrecks {
        let (hw, hl, height) = match x.kind {
            WreckKind::Car => (0.9, 2.2, 1.45),
            WreckKind::Bus => (1.25, 5.5, 2.8),
            WreckKind::Barrier => (1.0, 0.25, 1.0),
            WreckKind::Scooter | WreckKind::Debris | WreckKind::Scorch => continue,
        };
        // v24.17 a walk-in landmark stands here now (later ids keep their numbers)
        if super::landmarks::hides(x.p) {
            id += 1;
            continue;
        }
        let u = Vec2::new(x.ang.sin(), x.ang.cos());
        let v = Vec2::new(u.y, -u.x);
        out.push(super::collide::DynamicCollider {
            id,
            corners: [
                x.p + u * hl + v * hw,
                x.p + u * hl - v * hw,
                x.p - u * hl - v * hw,
                x.p - u * hl + v * hw,
            ],
            height,
        });
        id += 1;
    }
    out
}

/// Adds the wreckage to the world without mutating `w.segs` (cover lives in
/// `Obstacles` group 4), keeping fortified corners, checkpoints, road
/// endpoints and armoured patrol routes clear.
pub fn install(w: &mut WorldData) {
    let doors: Vec<Vec2> = w.blds.iter().filter_map(|b| b.door.map(|d| d.p)).collect();
    let spawn = w.spawn;
    let corners: Vec<Vec2> = w
        .remnants
        .iter()
        .map(|s| s.p)
        .chain(w.checkpoints.iter().map(|c| c.p))
        .collect();
    let endpoints: Vec<Vec2> = w
        .roads
        .iter()
        .filter_map(|r| r.p.first().copied())
        .chain(w.roads.iter().filter_map(|r| r.p.last().copied()))
        .collect();
    let armor_routes: Vec<Vec<[f32; 2]>> = crate::combat::armor::ArmorFleet::planned(w)
        .units
        .into_iter()
        .map(|u| u.route)
        .collect();
    w.wrecks = plan(
        w,
        |p| p.distance(spawn) < 25.0 || doors.iter().any(|d| d.distance(p) < 3.5),
        |p| {
            corners.iter().any(|c| c.distance(p) < 10.0)
                || endpoints.iter().any(|e| e.distance(p) < 8.0)
                || armor_routes.iter().any(|route| {
                    route.windows(2).any(|ab| {
                        seg_dist(p, Vec2::from_array(ab[0]), Vec2::from_array(ab[1])) < 6.5
                    })
                })
        },
    );
}

struct WreckPartGeo {
    paint: MeshBuf,
    trim: MeshBuf,
}

impl WreckPartGeo {
    fn combined(mut self) -> MeshBuf {
        self.paint.append(self.trim);
        self.paint
    }
}

fn part(m: &mut MeshBuf, w: f32, h: f32, d: f32, x: f32, y: f32, z: f32, c: u32) {
    m.add(
        &cuboid(w, h, d),
        Mat4::from_translation(Vec3::new(x, y, z)),
        hex(c),
    );
}

fn rot_part(m: &mut MeshBuf, w: f32, h: f32, d: f32, p: [f32; 3], r: [f32; 3], c: u32) {
    m.add(&cuboid(w, h, d), trs(p, r, [1.0; 3]), hex(c));
}

fn wheel_pair(m: &mut MeshBuf, track_x: f32, y: f32, z: f32, radius: f32, width: f32) {
    for sx in [-1.0_f32, 1.0] {
        let x = sx * track_x;
        m.add(
            &cylinder(radius, radius, width, 8),
            Mat4::from_translation(Vec3::new(x, y, z)) * Mat4::from_rotation_z(FRAC_PI_2),
            hex(0x16181a),
        );
        m.add(
            &cylinder(radius * 0.56, radius * 0.56, width + 0.016, 6),
            Mat4::from_translation(Vec3::new(x, y, z)) * Mat4::from_rotation_z(FRAC_PI_2),
            hex(0xb6bec4),
        );
    }
}

fn car_parts() -> WreckPartGeo {
    let mut paint = MeshBuf::default();
    let mut trim = MeshBuf::default();
    // Main sedan shell, hood, trunk deck & painted side mirrors (tinted per instance)
    part(&mut paint, 1.80, 0.50, 4.30, 0.0, 0.62, 0.0, 0xffffff);
    part(&mut paint, 1.72, 0.14, 1.25, 0.0, 0.88, 1.48, 0xffffff);
    part(&mut paint, 1.70, 0.14, 0.90, 0.0, 0.88, -1.68, 0xffffff);
    part(&mut paint, 1.54, 0.10, 1.75, 0.0, 1.42, -0.22, 0xffffff);
    for sx in [-0.95_f32, 0.95] {
        part(&mut paint, 0.14, 0.10, 0.16, sx, 0.92, 0.72, 0xffffff);
    }
    // Lower dark rocker sill & front/rear wrap bumpers
    part(&mut trim, 1.76, 0.14, 4.24, 0.0, 0.30, 0.0, 0x1e2124);
    part(&mut trim, 1.84, 0.22, 0.20, 0.0, 0.42, 2.15, 0x26292e);
    part(&mut trim, 1.84, 0.22, 0.20, 0.0, 0.42, -2.14, 0x26292e);
    // Dark cabin glasshouse + sloped front & rear windshields + B-pillars
    part(&mut trim, 1.50, 0.44, 1.92, 0.0, 1.15, -0.22, 0x2f363e);
    rot_part(
        &mut trim,
        1.48,
        0.54,
        0.10,
        [0.0, 1.14, 0.84],
        [-0.74, 0.0, 0.0],
        0x363e47,
    );
    rot_part(
        &mut trim,
        1.46,
        0.52,
        0.10,
        [0.0, 1.14, -1.24],
        [0.72, 0.0, 0.0],
        0x363e47,
    );
    for sx in [-0.77_f32, 0.77] {
        part(&mut trim, 0.04, 0.42, 0.11, sx, 1.15, -0.18, 0x1a1d21);
    }
    // Front grille, clear headlights, amber indicators, rear taillights & Taiwan plates
    part(&mut trim, 0.86, 0.22, 0.06, 0.0, 0.62, 2.16, 0x1a1c1f);
    for sx in [-0.66_f32, 0.66] {
        part(&mut trim, 0.28, 0.14, 0.06, sx, 0.66, 2.15, 0xf2eac4);
        part(&mut trim, 0.10, 0.12, 0.06, sx * 1.24, 0.66, 2.14, 0xe88f24);
        part(&mut trim, 0.34, 0.14, 0.06, sx, 0.70, -2.15, 0xc82a24);
    }
    part(&mut trim, 0.40, 0.14, 0.03, 0.0, 0.44, 2.26, 0xe8ecf0);
    part(&mut trim, 0.40, 0.14, 0.03, 0.0, 0.50, -2.25, 0xe8ecf0);
    wheel_pair(&mut trim, 0.84, 0.30, 1.35, 0.31, 0.22);
    wheel_pair(&mut trim, 0.84, 0.30, -1.40, 0.31, 0.22);
    WreckPartGeo { paint, trim }
}

fn taxi_crown_geo() -> MeshBuf {
    let mut m = MeshBuf::default();
    part(&mut m, 0.56, 0.04, 0.24, 0.0, 1.49, 0.12, 0x181a1d);
    part(&mut m, 0.48, 0.13, 0.18, 0.0, 1.56, 0.12, 0xf6de68);
    part(&mut m, 0.42, 0.07, 0.20, 0.0, 1.56, 0.12, 0x202224);
    m
}

fn bus_parts() -> WreckPartGeo {
    let mut paint = MeshBuf::default();
    let mut trim = MeshBuf::default();
    // Low-floor Taipei transit bus body shell & lower skirt
    part(&mut paint, 2.50, 2.38, 10.95, 0.0, 1.54, 0.0, 0xffffff);
    // Dark lower trim & front/rear heavy bumpers
    part(&mut trim, 2.54, 0.34, 0.26, 0.0, 0.52, 5.44, 0x202428);
    part(&mut trim, 2.54, 0.34, 0.26, 0.0, 0.52, -5.44, 0x202428);
    // Panoramic front windshield + continuous side window strip + vertical mullions
    part(&mut trim, 2.26, 1.05, 0.08, 0.0, 1.88, 5.46, 0x242c34);
    part(&mut trim, 2.53, 0.94, 10.10, 0.0, 1.98, -0.22, 0x262e36);
    for z in [-3.8_f32, -2.0, -0.2, 1.6, 3.4] {
        part(&mut trim, 2.55, 0.96, 0.12, 0.0, 1.98, z, 0x191d22);
    }
    // Front & center boarding door frames
    for z in [4.15_f32, -0.55] {
        part(&mut trim, 0.05, 1.96, 0.96, -1.26, 1.38, z, 0x1d2329);
    }
    // Quad headlights, amber route indicators, rear taillights, engine vents & plates
    for sx in [-0.94_f32, 0.94] {
        part(&mut trim, 0.32, 0.16, 0.06, sx, 0.86, 5.48, 0xf4eec8);
        part(
            &mut trim,
            0.18,
            0.52,
            0.06,
            sx * 1.12,
            1.08,
            -5.48,
            0xc82a24,
        );
        // Forward extended transit side mirrors
        part(&mut trim, 0.22, 0.04, 0.18, sx * 1.38, 2.15, 5.56, 0x1a1e22);
        part(&mut trim, 0.08, 0.32, 0.10, sx * 1.44, 1.98, 5.62, 0x1a1e22);
    }
    part(&mut trim, 0.52, 0.18, 0.04, 0.0, 0.62, 5.58, 0xe8ecf0);
    part(&mut trim, 0.52, 0.18, 0.04, 0.0, 0.68, -5.56, 0xe8ecf0);
    part(&mut trim, 1.48, 0.48, 0.05, 0.0, 0.95, -5.48, 0x1c1f22);
    // Twin roof HVAC compressor units + fan grilles
    for z in [-1.8_f32, 1.8] {
        part(&mut trim, 1.68, 0.34, 2.40, 0.0, 2.90, z, 0xc8cdd0);
        part(&mut trim, 1.24, 0.06, 1.10, 0.0, 3.09, z, 0x3b4248);
    }
    wheel_pair(&mut trim, 1.14, 0.45, 3.40, 0.45, 0.28);
    wheel_pair(&mut trim, 1.14, 0.45, -3.60, 0.45, 0.28);
    WreckPartGeo { paint, trim }
}

fn bus_livery_geo() -> MeshBuf {
    let mut m = MeshBuf::default();
    part(&mut m, 2.53, 0.22, 10.80, 0.0, 1.36, -0.04, 0xedeff2);
    part(&mut m, 1.86, 0.20, 0.06, 0.0, 2.54, 5.47, 0x1c2024);
    part(&mut m, 1.56, 0.12, 0.03, 0.0, 2.54, 5.49, 0xeb9828);
    m
}

fn scooter_parts() -> WreckPartGeo {
    let mut paint = MeshBuf::default();
    let mut trim = MeshBuf::default();
    // Taiwanese commuter scooter body shell, front legshield & handlebar cowl (painted)
    part(&mut paint, 0.34, 0.34, 1.18, 0.0, 0.42, -0.06, 0xffffff);
    rot_part(
        &mut paint,
        0.34,
        0.54,
        0.22,
        [0.0, 0.66, 0.45],
        [-0.22, 0.0, 0.0],
        0xffffff,
    );
    part(&mut paint, 0.30, 0.14, 0.22, 0.0, 0.96, 0.42, 0xffffff);
    part(&mut paint, 0.18, 0.08, 0.28, 0.0, 0.36, 0.56, 0xffffff);
    // Flat footboard, two-tone dark seat & rear steel grab rail
    part(&mut trim, 0.36, 0.06, 0.44, 0.0, 0.23, 0.18, 0x1a1d20);
    part(&mut trim, 0.36, 0.14, 0.58, 0.0, 0.63, -0.18, 0x1c1d20);
    part(&mut trim, 0.24, 0.06, 0.18, 0.0, 0.62, -0.50, 0x8e969c);
    // Headlight, handlebars, twin mirrors, rear cargo box, exhaust, taillight & plate
    part(&mut trim, 0.16, 0.11, 0.05, 0.0, 0.95, 0.53, 0xf4ecc8);
    part(&mut trim, 0.62, 0.05, 0.05, 0.0, 0.97, 0.40, 0x1a1c1e);
    for sx in [-0.24_f32, 0.24] {
        part(&mut trim, 0.025, 0.14, 0.025, sx, 1.05, 0.40, 0x1a1c1e);
        part(&mut trim, 0.09, 0.06, 0.03, sx, 1.13, 0.40, 0x202428);
    }
    part(&mut trim, 0.32, 0.26, 0.36, 0.0, 0.72, -0.60, 0x2a6a3a);
    part(&mut trim, 0.09, 0.11, 0.44, -0.20, 0.26, -0.34, 0x222528);
    part(&mut trim, 0.16, 0.09, 0.05, 0.0, 0.52, -0.70, 0xc82a24);
    part(&mut trim, 0.20, 0.12, 0.02, 0.0, 0.38, -0.71, 0xe8ecf0);
    // Front & rear 8-sided cylindrical tires + forks
    for z in [0.56_f32, -0.50] {
        trim.add(
            &cylinder(0.20, 0.20, 0.10, 8),
            Mat4::from_translation(Vec3::new(0.0, 0.20, z)) * Mat4::from_rotation_z(FRAC_PI_2),
            hex(0x16181a),
        );
    }
    part(&mut trim, 0.08, 0.34, 0.08, 0.0, 0.38, 0.52, 0x3b4248);
    WreckPartGeo { paint, trim }
}

fn barrier_parts() -> WreckPartGeo {
    let mut paint = MeshBuf::default();
    let mut trim = MeshBuf::default();
    // Flared trapezoid Taiwanese Jersey / water-filled barrier shell
    part(&mut paint, 2.00, 0.24, 0.50, 0.0, 0.12, 0.0, 0xffffff);
    part(&mut paint, 1.96, 0.42, 0.36, 0.0, 0.45, 0.0, 0xffffff);
    part(&mut paint, 1.90, 0.24, 0.22, 0.0, 0.78, 0.0, 0xffffff);
    for sx in [-0.98_f32, 0.98] {
        part(&mut paint, 0.08, 0.62, 0.24, sx, 0.38, 0.0, 0xffffff);
    }
    // Top fill plug + high-visibility yellow/black reflective safety band
    part(&mut trim, 0.12, 0.05, 0.12, -0.45, 0.91, 0.0, 0x1a1c1e);
    part(&mut trim, 1.72, 0.10, 0.38, 0.0, 0.46, 0.0, 0xf2c838);
    for x in [-0.56_f32, 0.0, 0.56] {
        part(&mut trim, 0.18, 0.11, 0.39, x, 0.46, 0.0, 0x202428);
    }
    WreckPartGeo { paint, trim }
}

/// Sedan / taxi: body tinted by the instance colour, dark glass, black wheels.
pub fn car_geo() -> MeshBuf {
    car_parts().combined()
}

/// City bus: long body, window band, roof unit.
pub fn bus_geo() -> MeshBuf {
    bus_parts().combined()
}

/// Scooter (機車): body, front shield, seat, the green delivery box.
pub fn scooter_geo() -> MeshBuf {
    scooter_parts().combined()
}

/// Water-filled barrier (red / white) or concrete jersey barrier, 2 m long.
pub fn barrier_geo() -> MeshBuf {
    barrier_parts().combined()
}

/// A scrap of paper, plastic or glass flat on the road.
pub fn debris_geo() -> MeshBuf {
    cuboid(0.4, 0.005, 0.3).transformed(Mat4::from_translation(Vec3::new(0.0, 0.02, 0.0)))
}

/// A burnt car's scorch mark (`CircleGeometry(2.6, 14)`).
pub fn scorch_geo() -> MeshBuf {
    let pts: Vec<Vec2> = (0..14)
        .map(|i| Vec2::from_angle(i as f32 / 14.0 * std::f32::consts::TAU) * 2.6)
        .collect();
    crate::geom::shape(&pts).transformed(
        Mat4::from_translation(Vec3::new(0.0, 0.015, 0.0))
            * Mat4::from_rotation_x(-std::f32::consts::FRAC_PI_2),
    )
}

/// Spawns the merged wreckage meshes: per 80 m cell, one vertex-coloured mesh
/// for the vehicles and barriers, one for the litter and one for scorch marks.
pub struct WreckagePlugin;

impl Plugin for WreckagePlugin {
    fn build(&self, app: &mut App) {
        let stage = crate::boot::stage(app, crate::boot::BootStage::Streets);
        app.add_systems(stage, spawn_wreckage);
    }
}

fn spawn_wreckage(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let w = super::world();
    let car = car_parts();
    let bus = bus_parts();
    let scooter = scooter_parts();
    let barrier = barrier_parts();
    let taxi_crown = taxi_crown_geo();
    let bus_livery = bus_livery_geo();
    let debris = debris_geo();
    let scorch = scorch_geo();
    let char_tint = scale_col([1.0; 4], 0.22);
    // 0: vehicles and barriers, 1: litter, 2: scorch
    let mut cells: HashMap<(i32, i32, u8), MeshBuf> = HashMap::new();
    for x in w.wrecks.iter().filter(|x| !super::landmarks::hides(x.p)) {
        let layer = match x.kind {
            WreckKind::Debris => 1,
            WreckKind::Scorch => 2,
            _ => 0,
        };
        let key = (
            (x.p.x / CELL_W).floor() as i32,
            (x.p.y / CELL_W).floor() as i32,
            layer,
        );
        let cell = cells.entry(key).or_default();
        let mat = x.matrix();
        let burnt = x.color == BURNT;
        let add_vehicle = |buf: &mut MeshBuf, parts: &WreckPartGeo| {
            buf.add(&parts.paint, mat, hex(x.color));
            buf.add(&parts.trim, mat, if burnt { char_tint } else { [1.0; 4] });
        };
        match x.kind {
            WreckKind::Car => {
                add_vehicle(cell, &car);
                if x.color == TAXI {
                    cell.add_white(&taxi_crown, mat);
                }
            }
            WreckKind::Bus => {
                add_vehicle(cell, &bus);
                if !burnt {
                    cell.add_white(&bus_livery, mat);
                }
            }
            WreckKind::Scooter => add_vehicle(cell, &scooter),
            WreckKind::Barrier => add_vehicle(cell, &barrier),
            WreckKind::Debris => cell.add(&debris, mat, hex(x.color)),
            WreckKind::Scorch => cell.add(&scorch, mat, hex(x.color)),
        }
    }
    let paint = materials.add(StandardMaterial {
        perceptual_roughness: 0.45,
        metallic: 0.3,
        ..default()
    });
    let litter = materials.add(StandardMaterial {
        perceptual_roughness: 0.9,
        double_sided: true,
        cull_mode: None,
        ..default()
    });
    let scorch = materials.add(StandardMaterial {
        base_color: Color::srgba(1.0, 1.0, 1.0, 0.55),
        alpha_mode: AlphaMode::Blend,
        unlit: true,
        ..default()
    });
    let mut keys: Vec<_> = cells.keys().copied().collect();
    keys.sort_unstable();
    for key in keys {
        let buf = cells.remove(&key).unwrap();
        let material = match key.2 {
            0 => paint.clone(),
            1 => litter.clone(),
            _ => scorch.clone(),
        };
        let mut e = commands.spawn((
            WreckCell,
            Mesh3d(meshes.add(buf.into_mesh())),
            MeshMaterial3d(material),
            Transform::default(),
            Visibility::default(),
        ));
        if key.2 != 0 {
            e.insert(bevy::light::NotShadowCaster);
        }
    }
}

/// One merged cell of wreckage.
#[derive(Component)]
pub struct WreckCell;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_streets_are_full_and_the_start_is_clear() {
        let w = crate::map::world();
        let count = |k| w.wrecks.iter().filter(|x| x.kind == k).count();
        assert!(
            count(WreckKind::Car) > 100,
            "cars {}",
            count(WreckKind::Car)
        );
        assert!(count(WreckKind::Scooter) > 200);
        assert!(count(WreckKind::Debris) > 500);
        assert!(count(WreckKind::Barrier) > 0);
        for x in &w.wrecks {
            if matches!(x.kind, WreckKind::Car | WreckKind::Bus | WreckKind::Barrier) {
                assert!(x.p.distance(w.spawn) >= 25.0);
                assert!(w.bld_at(x.p).is_none());
            }
        }
        for site in &w.remnants {
            assert!(w.wrecks.iter().all(|x| x.p.distance(site.p) >= 10.0));
        }
    }

    #[test]
    fn plan_is_deterministic() {
        let w = crate::map::world();
        let a = plan(w, |_| false, |_| false);
        let b = plan(w, |_| false, |_| false);
        assert_eq!(a, b);
    }

    #[test]
    fn vehicles_are_low_cover() {
        let w = crate::map::world();
        let car = w
            .wrecks
            .iter()
            .find(|x| x.kind == WreckKind::Car)
            .expect("a car");
        let cols = colliders(&w.wrecks);
        assert!(cols.iter().any(|c| {
            (c.height - 1.45).abs() < 0.01 && c.corners.iter().any(|p| p.distance(car.p) < 3.0)
        }));
        let obs = crate::map::Obstacles::new(w.clone());
        assert_eq!(obs.find_cover(car.p, 2.4), Some(true));
    }

    #[test]
    fn wreck_geometries_are_valid_finite_and_bounded() {
        for (name, mesh, max_verts) in [
            ("car", car_geo(), 850),
            ("bus", bus_geo(), 950),
            ("scooter", scooter_geo(), 650),
            ("barrier", barrier_geo(), 320),
            ("taxi_crown", taxi_crown_geo(), 120),
            ("bus_livery", bus_livery_geo(), 120),
            ("debris", debris_geo(), 64),
            ("scorch", scorch_geo(), 64),
        ] {
            assert!(!mesh.is_empty(), "{name} should not be empty");
            assert!(
                mesh.vcount() <= max_verts,
                "{name} vertices {} > {max_verts}",
                mesh.vcount()
            );
            assert!(mesh.pos.iter().flatten().all(|v| v.is_finite()));
            assert!(mesh.nrm.iter().flatten().all(|v| v.is_finite()));
            assert!(mesh.idx.iter().all(|&idx| (idx as usize) < mesh.pos.len()));
        }
    }
}
