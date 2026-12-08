//! Authentic batched 3D Taipei streetscape dressing streamed per loaded map chunk.
//!
//! Renders Taipei-specific street props—illuminated **小綠人** pedestrian countdown signals,
//! **YouBike 2.0** stations & bicycles, **Taipei bus shelters & green route totem signs**,
//! curb **scooter bays** (`機車停車格`), **Chunghwa Post red/green twin mailboxes**, painted
//! **Taipower** transformer boxes, **orange convex alley mirrors**, and **shophouse arcade red
//! lanterns**—as lean per-chunk vertex-colored & metallic batches with [`NotShadowCaster`] and
//! **no** `MapMeshGeometry`, keeping `WorldData`, physics collisions, doorways, and spawn clean.

use bevy::{light::NotShadowCaster, prelude::*};
use std::collections::{HashMap, HashSet};
use std::f32::consts::{FRAC_PI_2, TAU};

use super::data::{WorldData, seg_dist};
use super::street::Prop;
use super::street::furnishings::{SignalPhase, SignalSite, plans as furnishing_plans};
use super::textures::MapMaterials;
use super::{Chunk, ChunkKey, Lod};
use crate::game_flow::GameFlow;
use crate::geom::{self, MeshBuf, cuboid, cylinder, hex, lathe, place};
use crate::survival::ShelterEnvironment;

pub const MAX_CHUNK_STREETSCAPE_VERTICES: usize = 45_000;

pub struct TaipeiStreetscapePlugin;

impl Plugin for TaipeiStreetscapePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<TaipeiStreetscapeState>().add_systems(
            Update,
            (stream_taipei_streetscape, update_pedestrian_signals),
        );
    }
}

#[derive(Resource, Default)]
struct TaipeiStreetscapeState {
    built: HashMap<ChunkKey, Vec<Entity>>,
}

#[derive(Resource)]
struct TaipeiStreetscapeAssets {
    metal_mat: Handle<StandardMaterial>,
    walk_mats: [Handle<StandardMaterial>; 2],
    stop_mats: [Handle<StandardMaterial>; 2],
}

/// CPU geometry batches built for one map chunk (without `MapMeshGeometry`).
pub(crate) struct ChunkStreetscapeMeshes {
    pub vcol: MeshBuf,
    pub metal: MeshBuf,
    pub walk_glow: [MeshBuf; 2],
    pub stop_glow: [MeshBuf; 2],
}

fn hash_u32(mut x: u32) -> u32 {
    x = x.wrapping_add(0x9e37_79b9);
    x ^= x >> 16;
    x = x.wrapping_mul(0x85eb_ca6b);
    x ^= x >> 13;
    x = x.wrapping_mul(0xc2b2_ae35);
    x ^ (x >> 16)
}

fn near_any_door(w: &WorldData, p: Vec2, radius: f32) -> bool {
    let r2 = radius * radius;
    w.live_blds_in(p - (radius + 4.0), p + (radius + 4.0))
        .into_iter()
        .any(|id| {
            let b = &w.blds[id as usize];
            b.door.is_some_and(|door| {
                door.p.distance_squared(p) < r2 || (door.p + door.n * 2.0).distance_squared(p) < r2
            })
        })
}

fn near_other_road(
    segs: &[(usize, Vec2, Vec2, f32)],
    ri: usize,
    p: Vec2,
    extra_clear: f32,
) -> bool {
    segs.iter()
        .any(|&(rj, a, b, rw)| rj != ri && seg_dist(p, a, b) - rw * 0.5 < extra_clear)
}

fn near_any_vertex(verts: &[Vec2], p: Vec2, radius: f32) -> bool {
    let r2 = radius * radius;
    verts.iter().any(|&v| v.distance_squared(p) < r2)
}

fn near_existing_prop(props: &[&Prop], p: Vec2, radius: f32) -> bool {
    let r2 = radius * radius;
    props.iter().any(|prop| prop.p.distance_squared(p) < r2)
}

fn near_landmark(w: &WorldData, p: Vec2, radius: f32) -> bool {
    let r2 = radius * radius;
    w.blds
        .iter()
        .any(|b| matches!(b.kind, "temple" | "landmark") && b.c.distance_squared(p) < r2)
}

fn sidewalk_footprint_clear(
    w: &WorldData,
    center: Vec2,
    dir: Vec2,
    side_dir: Vec2,
    half_len: f32,
    half_depth: f32,
) -> bool {
    if center.distance(w.spawn) < 18.0 || near_landmark(w, center, 24.0) {
        return false;
    }
    let samples = [
        center,
        center + dir * half_len + side_dir * half_depth,
        center + dir * half_len - side_dir * half_depth,
        center - dir * half_len + side_dir * half_depth,
        center - dir * half_len - side_dir * half_depth,
    ];
    samples.into_iter().all(|q| {
        q.x >= w.min.x + 8.0
            && q.x <= w.max.x - 8.0
            && q.y >= w.min.y + 8.0
            && q.y <= w.max.y - 8.0
            && w.live_bld_at(q).is_none()
            && w.road_dist(q) > 0.10
            && w.free(q, 0.45)
    })
}

fn bx(buf: &mut MeshBuf, t: Mat4, w: f32, h: f32, d: f32, x: f32, y: f32, z: f32, col: u32) {
    buf.add(&cuboid(w, h, d), t * geom::at(x, y, z), hex(col));
}

fn cy(buf: &mut MeshBuf, t: Mat4, rt: f32, rb: f32, h: f32, x: f32, y: f32, z: f32, col: u32) {
    buf.add(&cylinder(rt, rb, h, 10), t * geom::at(x, y, z), hex(col));
}

/// 1. Taiwanese illuminated 「小綠人」 pedestrian countdown box mounted overhead on existing signal poles.
fn add_pedestrian_signal(out: &mut ChunkStreetscapeMeshes, site: &SignalSite) {
    let t = place(
        site.position.x,
        0.0,
        site.position.y,
        site.direction.x.atan2(site.direction.y),
    );
    let ax = (site.axis as usize) % 2;

    // Steel bracket clamps onto existing 5 m lamp shaft cleanly at y = 2.75..3.48 m.
    bx(
        &mut out.metal,
        t,
        0.14,
        0.08,
        0.16,
        0.0,
        3.05,
        0.12,
        0x5c6166,
    );
    bx(
        &mut out.vcol,
        t,
        0.34,
        0.72,
        0.18,
        0.0,
        3.12,
        0.28,
        0x202428,
    );

    // Visor hoods over top red figure / countdown window and bottom green walking man window.
    for (wy, z) in [(3.30f32, 0.38), (2.94, 0.38)] {
        bx(
            &mut out.vcol,
            t,
            0.30,
            0.025,
            0.12,
            0.0,
            wy + 0.13,
            z,
            0x181a1d,
        );
        bx(
            &mut out.vcol,
            t,
            0.024,
            0.24,
            0.10,
            -0.14,
            wy,
            z - 0.01,
            0x181a1d,
        );
        bx(
            &mut out.vcol,
            t,
            0.024,
            0.24,
            0.10,
            0.14,
            wy,
            z - 0.01,
            0x181a1d,
        );
    }

    // Dark recessed backing plates inside both windows.
    bx(
        &mut out.vcol,
        t,
        0.26,
        0.24,
        0.02,
        0.0,
        3.30,
        0.372,
        0x101315,
    );
    bx(
        &mut out.vcol,
        t,
        0.26,
        0.24,
        0.02,
        0.0,
        2.94,
        0.372,
        0x101315,
    );

    // Upper red countdown digits / standing silhouette (`stop_glow`).
    let sg = &mut out.stop_glow[ax];
    bx(sg, t, 0.055, 0.055, 0.016, -0.05, 3.37, 0.384, 0xff3b1f);
    bx(sg, t, 0.055, 0.11, 0.016, -0.05, 3.27, 0.384, 0xff3b1f);
    bx(sg, t, 0.07, 0.14, 0.016, 0.06, 3.30, 0.384, 0xff9224);

    // Lower sculpted 「小綠人」 striding figure silhouette (`walk_glow`).
    let wg = &mut out.walk_glow[ax];
    bx(wg, t, 0.048, 0.048, 0.016, 0.005, 3.025, 0.384, 0x24ee72); // head
    bx(wg, t, 0.052, 0.088, 0.016, 0.0, 2.95, 0.384, 0x24ee72); // torso
    wg.add(
        &cuboid(0.026, 0.085, 0.016),
        t * geom::at(-0.032, 2.865, 0.384) * Mat4::from_rotation_z(0.45),
        hex(0x24ee72),
    ); // rear striding leg
    wg.add(
        &cuboid(0.026, 0.085, 0.016),
        t * geom::at(0.036, 2.865, 0.384) * Mat4::from_rotation_z(-0.48),
        hex(0x24ee72),
    ); // forward striding leg
    wg.add(
        &cuboid(0.022, 0.072, 0.014),
        t * geom::at(0.044, 2.965, 0.384) * Mat4::from_rotation_z(-0.62),
        hex(0x24ee72),
    ); // leading arm
    wg.add(
        &cuboid(0.022, 0.068, 0.014),
        t * geom::at(-0.042, 2.955, 0.384) * Mat4::from_rotation_z(0.55),
        hex(0x24ee72),
    ); // trailing arm
}

/// 2. Sculpted Taipei YouBike 2.0 dock station & 4 parked yellow/white bicycles.
fn add_youbike_station(out: &mut ChunkStreetscapeMeshes, center: Vec2, dir: Vec2, y: f32) {
    let t = place(center.x, y, center.y, dir.x.atan2(dir.y));

    // Concrete deck strip + YouBike yellow curb bumper.
    bx(&mut out.vcol, t, 1.25, 0.05, 5.2, 0.0, 0.025, 0.0, 0x9ea2a4);
    bx(
        &mut out.vcol,
        t,
        0.14,
        0.06,
        5.1,
        -0.54,
        0.03,
        0.0,
        0xf2c12e,
    );

    // YouBike 2.0 tall white-and-yellow solar totem kiosk at station front.
    bx(
        &mut out.vcol,
        t,
        0.24,
        1.82,
        0.26,
        0.0,
        0.91,
        -2.28,
        0xf2f2ec,
    );
    bx(
        &mut out.vcol,
        t,
        0.25,
        0.28,
        0.27,
        0.0,
        1.66,
        -2.28,
        0xf2c12e,
    );
    bx(
        &mut out.vcol,
        t,
        0.03,
        0.28,
        0.20,
        -0.13,
        1.30,
        -2.28,
        0x1a2026,
    );
    bx(
        &mut out.metal,
        t,
        0.32,
        0.03,
        0.34,
        0.0,
        1.84,
        -2.28,
        0x263448,
    );

    // 5 docking bollards + 4 parked YouBike 2.0 bicycles.
    for (slot, z) in [-1.5f32, -0.75, 0.0, 0.75, 1.5].into_iter().enumerate() {
        bx(
            &mut out.metal,
            t,
            0.10,
            0.72,
            0.10,
            -0.44,
            0.38,
            z,
            0x454a4f,
        );
        bx(&mut out.vcol, t, 0.11, 0.16, 0.11, -0.44, 0.76, z, 0xf2c12e);

        if slot == 3 {
            continue; // One empty dock makes it look alive and active.
        }
        let bt = t * geom::at(0.10, 0.05, z) * Mat4::from_rotation_y(FRAC_PI_2 - 0.12);
        // Front and rear wheels (black tires + brushed metal hubs)
        for wz in [-0.42f32, 0.42] {
            bt.pipe(&mut out.vcol, wz, 0x1e2022);
            out.metal.add(
                &cylinder(0.16, 0.16, 0.032, 10),
                bt * geom::at(0.0, 0.26, wz) * Mat4::from_rotation_z(FRAC_PI_2),
                hex(0xb8bec4),
            );
        }
        // White step-through frame + yellow rear fender + fork
        out.vcol.add(
            &cuboid(0.05, 0.56, 0.06),
            bt * geom::at(0.0, 0.46, 0.24) * Mat4::from_rotation_x(-0.55),
            hex(0xf4f4ee),
        );
        bx(
            &mut out.vcol,
            bt,
            0.045,
            0.05,
            0.52,
            0.0,
            0.38,
            0.0,
            0xf4f4ee,
        );
        bx(
            &mut out.vcol,
            bt,
            0.08,
            0.16,
            0.28,
            0.0,
            0.42,
            -0.44,
            0xf2c12e,
        );
        // Black seat, handlebars & yellow front basket
        bx(
            &mut out.vcol,
            bt,
            0.14,
            0.06,
            0.22,
            0.0,
            0.80,
            -0.18,
            0x1f2124,
        );
        bx(
            &mut out.metal,
            bt,
            0.48,
            0.035,
            0.035,
            0.0,
            0.88,
            0.34,
            0x3b4046,
        );
        bx(
            &mut out.vcol,
            bt,
            0.24,
            0.18,
            0.20,
            0.0,
            0.74,
            0.46,
            0x2d3034,
        );
        bx(
            &mut out.vcol,
            bt,
            0.25,
            0.03,
            0.21,
            0.0,
            0.83,
            0.46,
            0xf2c12e,
        );
    }
}

trait BikeWheelExt {
    fn pipe(self, buf: &mut MeshBuf, wz: f32, col: u32);
}

impl BikeWheelExt for Mat4 {
    fn pipe(self, buf: &mut MeshBuf, wz: f32, col: u32) {
        buf.add(
            &cylinder(0.24, 0.24, 0.045, 12),
            self * geom::at(0.0, 0.26, wz) * Mat4::from_rotation_z(FRAC_PI_2),
            hex(col),
        );
    }
}

/// 3. Taipei modern cantilevered bus shelter + backlit route board + bench + classic route totem.
fn add_bus_shelter(out: &mut ChunkStreetscapeMeshes, center: Vec2, dir: Vec2, y: f32) {
    let t = place(center.x, y, center.y, dir.x.atan2(dir.y));

    // Concrete foundation pad.
    bx(&mut out.vcol, t, 1.30, 0.04, 4.50, 0.0, 0.02, 0.0, 0x8e9294);
    // 3 charcoal steel H-posts on the back edge (+X, inward away from street).
    for z in [-1.85f32, 0.0, 1.85] {
        bx(&mut out.metal, t, 0.12, 2.38, 0.12, 0.48, 1.21, z, 0x2f353b);
        bx(
            &mut out.metal,
            t,
            1.15,
            0.09,
            0.10,
            -0.02,
            2.36,
            z,
            0x2f353b,
        );
    }
    // Frosted blue glass/polycarbonate canopy + charcoal fascia border.
    bx(
        &mut out.vcol,
        t,
        1.24,
        0.05,
        4.35,
        -0.02,
        2.41,
        0.0,
        0x6c90aa,
    );
    bx(
        &mut out.metal,
        t,
        0.06,
        0.10,
        4.40,
        -0.64,
        2.40,
        0.0,
        0x2f353b,
    );

    // Back glazed windscreen + Taipei backlit bus-route map light box (north bay).
    bx(
        &mut out.vcol,
        t,
        0.04,
        1.55,
        1.75,
        0.46,
        1.25,
        -0.92,
        0x9ab0bf,
    );
    bx(
        &mut out.metal,
        t,
        0.14,
        1.78,
        1.15,
        0.44,
        1.18,
        1.10,
        0x24292e,
    );
    bx(
        &mut out.vcol,
        t,
        0.04,
        1.38,
        0.96,
        0.36,
        1.22,
        1.10,
        0xf2f0e6,
    );
    bx(
        &mut out.vcol,
        t,
        0.045,
        0.16,
        0.96,
        0.355,
        1.80,
        1.10,
        0xd8a828,
    ); // header bar
    for (ry, col) in [
        (1.52f32, 0xc93b2b),
        (1.30, 0x2d68b2),
        (1.08, 0x2d8a4e),
        (0.86, 0xd98424),
    ] {
        bx(&mut out.vcol, t, 0.045, 0.08, 0.78, 0.355, ry, 1.10, col);
    }

    // Three-seat brushed stainless bench with armrest dividers.
    bx(
        &mut out.metal,
        t,
        0.42,
        0.05,
        1.65,
        0.18,
        0.46,
        -0.82,
        0xa8b0b8,
    );
    for z in [-1.52f32, -0.12] {
        bx(&mut out.metal, t, 0.32, 0.44, 0.06, 0.18, 0.24, z, 0x454b52);
    }
    for z in [-1.62f32, -1.08, -0.54, 0.0] {
        bx(&mut out.metal, t, 0.38, 0.14, 0.03, 0.18, 0.56, z, 0x5c636b);
    }

    // Classic green-and-white vertical Taipei bus-stop route totem (`公車站牌`) at curb corner.
    cy(
        &mut out.metal,
        t,
        0.038,
        0.038,
        2.52,
        -0.35,
        1.28,
        -2.55,
        0xc2c8cc,
    );
    bx(
        &mut out.vcol,
        t,
        0.30,
        0.88,
        0.12,
        -0.35,
        1.92,
        -2.55,
        0x1d6840,
    );
    bx(
        &mut out.vcol,
        t,
        0.26,
        0.54,
        0.13,
        -0.35,
        1.88,
        -2.55,
        0xf2f2ec,
    );
    cy(
        &mut out.vcol,
        t,
        0.17,
        0.17,
        0.06,
        -0.35,
        2.52,
        -2.55,
        0x1d6840,
    );
    bx(
        &mut out.vcol,
        t,
        0.24,
        0.12,
        0.08,
        -0.35,
        1.40,
        -2.55,
        0x181c20,
    );
}

/// 4. Painted Taipei street scooter bay (`機車停車格`) + 3–4 parked scooters with plates & helmets.
fn add_scooter_bay_row(
    out: &mut ChunkStreetscapeMeshes,
    center: Vec2,
    dir: Vec2,
    y: f32,
    seed: u32,
) {
    let t = place(center.x, y, center.y, dir.x.atan2(dir.y));

    // Crisp white painted scooter parking box at road surface.
    for x in [-0.78f32, 0.78] {
        bx(&mut out.vcol, t, 0.08, 0.008, 3.70, x, 0.005, 0.0, 0xe8e5da);
    }
    for z in [-1.81f32, 1.81] {
        bx(&mut out.vcol, t, 1.62, 0.008, 0.08, 0.0, 0.005, z, 0xe8e5da);
    }

    const COLORS: [u32; 7] = [
        0xeaeae4, 0x2c323b, 0x8ea4a0, 0x264b7c, 0x9c2c26, 0x484d54, 0x708b9e,
    ];
    let count = 3 + (hash_u32(seed) % 2) as usize;
    for i in 0..count {
        let z = -1.25 + i as f32 * 0.90;
        let h = hash_u32(seed.wrapping_add(i as u32 * 97));
        let col = COLORS[(h as usize) % COLORS.len()];
        let yaw = FRAC_PI_2 + ((h & 3) as f32 - 1.5) * 0.06;
        let st = t * geom::at(0.02, 0.0, z) * Mat4::from_rotation_y(yaw);

        // Tires + silver forks + engine housing
        for wz in [-0.52f32, 0.52] {
            out.vcol.add(
                &cylinder(0.21, 0.21, 0.095, 10),
                st * geom::at(0.0, 0.21, wz) * Mat4::from_rotation_z(FRAC_PI_2),
                hex(0x1b1d20),
            );
            out.metal.add(
                &cylinder(0.11, 0.11, 0.10, 8),
                st * geom::at(0.0, 0.21, wz) * Mat4::from_rotation_z(FRAC_PI_2),
                hex(0x9ca2a8),
            );
        }
        // Main body, flat scooter floorboard, seat, apron, handlebars & mirrors
        bx(&mut out.vcol, st, 0.34, 0.30, 0.66, 0.0, 0.44, -0.30, col);
        bx(
            &mut out.vcol,
            st,
            0.30,
            0.09,
            0.58,
            0.0,
            0.64,
            -0.28,
            0x242629,
        );
        bx(
            &mut out.vcol,
            st,
            0.30,
            0.07,
            0.42,
            0.0,
            0.24,
            0.12,
            0x36383c,
        );
        out.vcol.add(
            &cuboid(0.32, 0.66, 0.13),
            st * geom::at(0.0, 0.56, 0.44) * Mat4::from_rotation_x(-0.22),
            hex(col),
        );
        bx(
            &mut out.vcol,
            st,
            0.15,
            0.08,
            0.05,
            0.0,
            0.88,
            0.54,
            0xf6eed4,
        );
        bx(
            &mut out.metal,
            st,
            0.56,
            0.04,
            0.04,
            0.0,
            1.04,
            0.48,
            0x282c30,
        );
        for sx in [-0.20f32, 0.20] {
            bx(
                &mut out.metal,
                st,
                0.02,
                0.18,
                0.02,
                sx,
                1.14,
                0.46,
                0x282c30,
            );
            bx(
                &mut out.metal,
                st,
                0.10,
                0.06,
                0.03,
                sx,
                1.23,
                0.46,
                0x363b40,
            );
        }
        // Exhaust silencer + white rear plate + red taillight lens
        cy(
            &mut out.metal,
            st,
            0.05,
            0.045,
            0.44,
            -0.20,
            0.26,
            -0.34,
            0x2a2d30,
        );
        bx(
            &mut out.vcol,
            st,
            0.18,
            0.10,
            0.02,
            0.0,
            0.38,
            -0.65,
            0xeaeae4,
        );
        bx(
            &mut out.vcol,
            st,
            0.18,
            0.07,
            0.02,
            0.0,
            0.54,
            -0.64,
            0xb82822,
        );

        // Taiwan street detail: delivery thermal bag OR commuter helmet left on seat!
        if h.is_multiple_of(5) {
            let bag_col = if h.is_multiple_of(10) {
                0xd93878
            } else {
                0x1b8e48
            };
            bx(
                &mut out.vcol,
                st,
                0.42,
                0.38,
                0.42,
                0.0,
                0.88,
                -0.36,
                bag_col,
            );
        } else if h.is_multiple_of(4) {
            out.vcol.add(
                &geom::sphere(0.13, 10, 8),
                st * geom::at(0.0, 0.78, -0.24),
                hex(if h.is_multiple_of(8) {
                    0xf2f2ec
                } else {
                    0x2b3038
                }),
            );
        }
    }
}

/// 5. Curbside Taipei street furniture: (0) Postboxes, (1) Taipower box, (2) Alley convex mirror.
fn add_taipei_curb_prop(
    out: &mut ChunkStreetscapeMeshes,
    pos: Vec2,
    dir: Vec2,
    y: f32,
    variant: u32,
) {
    let t = place(pos.x, y, pos.y, dir.x.atan2(dir.y));
    match variant % 3 {
        // 中華郵政紅綠雙口郵筒
        0 => {
            bx(&mut out.vcol, t, 0.46, 0.10, 0.92, 0.0, 0.05, 0.0, 0x8e9294);
            for (z, col) in [(-0.22f32, 0x1b6d43), (0.22, 0xb82924)] {
                bx(&mut out.vcol, t, 0.36, 1.08, 0.34, 0.0, 0.64, z, col);
                bx(&mut out.vcol, t, 0.40, 0.16, 0.38, 0.0, 1.18, z, col);
                bx(
                    &mut out.metal,
                    t,
                    0.03,
                    0.06,
                    0.22,
                    -0.185,
                    0.94,
                    z,
                    0x1f2226,
                );
                bx(
                    &mut out.vcol,
                    t,
                    0.03,
                    0.14,
                    0.18,
                    -0.185,
                    0.74,
                    z,
                    0xf2f0e6,
                );
            }
        }
        // 台電彩繪配電箱
        1 => {
            bx(&mut out.vcol, t, 0.62, 0.12, 1.05, 0.0, 0.06, 0.0, 0x8a8e90);
            bx(&mut out.vcol, t, 0.56, 1.14, 0.96, 0.0, 0.69, 0.0, 0x3b6848);
            bx(&mut out.vcol, t, 0.60, 0.08, 1.02, 0.0, 1.28, 0.0, 0x526258);
            // Yellow/black lower warning bumper & painted landscape sky stripe
            bx(&mut out.vcol, t, 0.58, 0.14, 0.98, 0.0, 0.22, 0.0, 0xe5bd2c);
            for z in [-0.28f32, 0.0, 0.28] {
                bx(&mut out.vcol, t, 0.59, 0.14, 0.12, 0.0, 0.22, z, 0x1e2022);
            }
            bx(
                &mut out.vcol,
                t,
                0.02,
                0.36,
                0.76,
                -0.285,
                0.94,
                0.0,
                0x7cb0c4,
            );
            bx(
                &mut out.vcol,
                t,
                0.025,
                0.20,
                0.76,
                -0.288,
                0.80,
                0.0,
                0x4d7c46,
            );
        }
        // 巷口橘邊轉角鏡
        _ => {
            cy(
                &mut out.metal,
                t,
                0.042,
                0.046,
                2.65,
                0.0,
                1.325,
                0.0,
                0xb8bec4,
            );
            out.vcol.add(
                &cylinder(0.32, 0.32, 0.09, 14),
                t * geom::at(0.0, 2.55, 0.08) * Mat4::from_rotation_x(FRAC_PI_2 - 0.14),
                hex(0xe85a1c),
            );
            out.metal.add(
                &cylinder(0.28, 0.28, 0.04, 14),
                t * geom::at(0.0, 2.55, 0.12) * Mat4::from_rotation_x(FRAC_PI_2 - 0.14),
                hex(0xc4d8e4),
            );
        }
    }
}

/// 6. Warm crimson Taiwan lanterns hung under commercial arcades + corrugated rain awnings (`波浪遮雨棚`) over residential/shop doorways.
fn add_shopfront_awnings_and_lanterns(
    out: &mut ChunkStreetscapeMeshes,
    w: &WorldData,
    key: ChunkKey,
) {
    let lantern_body = lathe(
        &[
            [0.01, -0.14],
            [0.10, -0.12],
            [0.145, -0.05],
            [0.155, 0.0],
            [0.145, 0.05],
            [0.10, 0.12],
            [0.01, 0.14],
        ],
        10,
        0.0,
        TAU,
    );
    const AWN_PALETTE: [(u32, u32); 4] = [
        (0x28664e, 0xeae8de),
        (0x2b5a8a, 0xeae8de),
        (0x8e3329, 0xf0e4cf),
        (0x4b6a78, 0xdce2e4),
    ];
    for b in &w.blds {
        if w.is_replaced(b.id)
            || ChunkKey::of(b.c) != key
            || matches!(b.kind, "temple" | "landmark")
        {
            continue;
        }
        let Some(door) = b.door else { continue };
        let h = hash_u32(b.id);
        let tangent = door.tangent();

        // A) Arcaded shophouses get crimson/gold celebratory/alley lanterns (`y = 2.95..3.30 m`).
        if b.arcade.is_some() && matches!(b.kind, "store" | "pharmacy") && h.is_multiple_of(3) {
            let out_pos = door.p + door.n * 2.8;
            for sx in [-1.15f32, 1.15] {
                let p = out_pos + tangent * sx;
                if w.road_dist(p) < 0.0 {
                    continue;
                }
                let lt = place(p.x, 3.12, p.y, 0.0);
                out.metal.add(
                    &cylinder(0.008, 0.008, 0.42, 6),
                    lt * geom::at(0.0, 0.26, 0.0),
                    hex(0x282a2e),
                );
                out.vcol.add(&lantern_body, lt, hex(0xc92c22));
                for y in [-0.145f32, 0.145] {
                    cy(
                        &mut out.vcol,
                        lt,
                        0.065,
                        0.065,
                        0.025,
                        0.0,
                        y,
                        0.0,
                        0xd8a836,
                    );
                }
                cy(
                    &mut out.vcol,
                    lt,
                    0.014,
                    0.024,
                    0.10,
                    0.0,
                    -0.21,
                    0.0,
                    0xb8241c,
                );
            }
            continue;
        }

        // B) Non-arcaded apartments / alley shops without commercial canopies get corrugated rain awnings (`y = 2.68..2.94 m`).
        if b.arcade.is_none()
            && b.lv >= 2
            && h.is_multiple_of(3)
            && super::commercial::plan(b, w).is_none_or(|p| p.canopy.is_none())
            && w.road_dist(door.p + door.n * 0.72) > 0.05
        {
            let (col_a, col_b) = AWN_PALETTE[(h as usize / 3) % AWN_PALETTE.len()];
            let yaw = door.n.x.atan2(door.n.y);
            let t = place(door.p.x, 0.0, door.p.y, yaw);
            let slope = 0.34f32;
            let canopy_m = t * geom::at(0.0, 2.86, 0.34) * Mat4::from_rotation_x(slope);
            out.vcol
                .add(&cuboid(2.10, 0.024, 0.66), canopy_m, hex(col_a));
            // 7 corrugated steel ribs alternating roof accent color
            for i in -3..=3 {
                let c = if i % 2 == 0 { col_a } else { col_b };
                out.vcol.add(
                    &cuboid(0.042, 0.030, 0.66),
                    t * geom::at(i as f32 * 0.31, 2.88, 0.34) * Mat4::from_rotation_x(slope),
                    hex(c),
                );
            }
            // Front eave drip lip & wall steel support brackets
            bx(&mut out.vcol, t, 2.12, 0.042, 0.022, 0.0, 2.74, 0.65, col_b);
            for sx in [-0.90f32, 0.90] {
                out.metal.add(
                    &cuboid(0.026, 0.026, 0.60),
                    t * geom::at(sx, 2.74, 0.30) * Mat4::from_rotation_x(-0.28),
                    hex(0x4b5156),
                );
            }
        }
    }
}

pub(crate) fn build_chunk_streetscape(w: &WorldData, key: ChunkKey) -> ChunkStreetscapeMeshes {
    let (cmin, cmax) = key.rect();
    let lo = cmin - 28.0;
    let hi = cmax + 28.0;

    let mut local_segs: Vec<(usize, Vec2, Vec2, f32)> = Vec::new();
    let mut local_verts: Vec<Vec2> = Vec::new();
    for (ri, r) in w.roads.iter().enumerate() {
        for &v in &r.p {
            if v.x >= lo.x && v.x <= hi.x && v.y >= lo.y && v.y <= hi.y {
                local_verts.push(v);
            }
        }
        for edge in r.p.windows(2) {
            let (a, b) = (edge[0], edge[1]);
            let emin = a.min(b);
            let emax = a.max(b);
            if emax.x >= lo.x && emin.x <= hi.x && emax.y >= lo.y && emin.y <= hi.y {
                local_segs.push((ri, a, b, r.w));
            }
        }
    }

    let local_props: Vec<&Prop> = w
        .props
        .iter()
        .filter(|p| p.p.x >= lo.x && p.p.x <= hi.x && p.p.y >= lo.y && p.p.y <= hi.y)
        .collect();

    let mut out = ChunkStreetscapeMeshes {
        vcol: MeshBuf::default(),
        metal: MeshBuf::default(),
        walk_glow: [MeshBuf::default(), MeshBuf::default()],
        stop_glow: [MeshBuf::default(), MeshBuf::default()],
    };

    // 1. Pedestrian 「小綠人」 countdown boxes at real signal sites in this chunk.
    for site in furnishing_plans(w).signals.iter() {
        if ChunkKey::of(site.position) == key {
            add_pedestrian_signal(&mut out, site);
        }
    }

    // 2–5. Sidewalk stations, bus shelters, scooter parking bays, and curb street props.
    let mut placed: Vec<(Vec2, f32)> = Vec::new();
    let clear_placed = |placed: &[(Vec2, f32)], p: Vec2, radius: f32| {
        placed
            .iter()
            .all(|&(q, r)| q.distance_squared(p) >= (r + radius) * (r + radius))
    };

    for (ri, r) in w.roads.iter().enumerate() {
        let rw = r.w;
        for (si, edge) in r.p.windows(2).enumerate() {
            let (a, b) = (edge[0], edge[1]);
            let mid = (a + b) * 0.5;
            if ChunkKey::of(mid) != key {
                continue;
            }
            let diff = b - a;
            let len = diff.length();
            if len < 18.0 {
                continue;
            }
            let dir = diff / len;
            let side_dir = Vec2::new(dir.y, -dir.x);
            let h_edge = hash_u32((ri as u32).wrapping_mul(131) ^ (si as u32).wrapping_mul(37));

            // A) Scooter curb parking bay rows along medium/wide streets (on asphalt curb edge).
            if rw >= 7.5 && len >= 26.0 {
                let s = 13.0 + ((h_edge & 7) as f32);
                if s <= len - 13.0 {
                    let sd = if (h_edge & 1) == 0 { 1.0 } else { -1.0 };
                    let bay_p = a + dir * s - side_dir * (sd * (rw * 0.5 - 0.90));
                    let bay_yaw_dir = if sd > 0.0 { dir } else { -dir };
                    if bay_p.distance(w.spawn) >= 18.0
                        && w.live_bld_at(bay_p).is_none()
                        && !near_any_vertex(&local_verts, bay_p, 15.0)
                        && !near_other_road(&local_segs, ri, bay_p, 9.0)
                        && !near_any_door(w, bay_p, 3.2)
                        && !near_existing_prop(&local_props, bay_p, 3.6)
                        && clear_placed(&placed, bay_p, 3.4)
                    {
                        add_scooter_bay_row(
                            &mut out,
                            bay_p,
                            bay_yaw_dir,
                            0.025 + rw * 0.0005,
                            h_edge,
                        );
                        placed.push((bay_p, 2.8));
                    }
                }
            }

            // B) Wide-avenue sidewalk stations: YouBike 2.0 or Taipei Bus Shelter on y = 0.15 m slab.
            if rw >= 10.5 && len >= 38.0 {
                let sd = if ((h_edge >> 2) & 1) == 0 { 1.0 } else { -1.0 };
                let s = len * (0.36 + ((h_edge >> 4) & 7) as f32 * 0.04);
                let station_p = a + dir * s - side_dir * (sd * (rw * 0.5 + 1.55));
                let face_dir = if sd > 0.0 { dir } else { -dir };
                let station_side = Vec2::new(face_dir.y, -face_dir.x);
                if !near_any_vertex(&local_verts, station_p, 16.0)
                    && !near_other_road(&local_segs, ri, station_p, 11.0)
                    && !near_any_door(w, station_p, 3.6)
                    && !near_existing_prop(&local_props, station_p, 3.8)
                    && clear_placed(&placed, station_p, 4.5)
                    && sidewalk_footprint_clear(w, station_p, face_dir, station_side, 2.75, 0.72)
                {
                    if ((h_edge >> 8) & 1) == 0 {
                        add_youbike_station(&mut out, station_p, face_dir, 0.15);
                    } else if rw >= 11.5 {
                        add_bus_shelter(&mut out, station_p, face_dir, 0.15);
                    }
                    placed.push((station_p, 3.6));
                }
            }

            // C) Curbside props: Postboxes, Taipower boxes, or orange alley corner mirrors.
            if (4.5..16.5).contains(&rw) && len >= 20.0 {
                let sd = if ((h_edge >> 1) & 1) == 0 { -1.0 } else { 1.0 };
                let is_mirror = rw < 9.5 && ((h_edge >> 5) % 3 == 2);
                let s = if is_mirror {
                    len - 6.8
                } else {
                    8.5 + ((h_edge >> 5) & 7) as f32 * 0.8
                };
                if s > 5.5 && s < len - 5.5 {
                    let offset = if rw >= 9.0 {
                        rw * 0.5 + 0.62
                    } else {
                        rw * 0.5 + 0.28
                    };
                    let base_y = if rw >= 9.0 { 0.15 } else { 0.02 };
                    let prop_p = a + dir * s - side_dir * (sd * offset);
                    let face_dir = if sd > 0.0 { dir } else { -dir };
                    let prop_side = Vec2::new(face_dir.y, -face_dir.x);
                    let variant = if is_mirror { 2 } else { (h_edge >> 7) % 2 };
                    if !near_other_road(&local_segs, ri, prop_p, 6.0)
                        && !near_any_door(w, prop_p, 3.2)
                        && !near_existing_prop(&local_props, prop_p, 2.6)
                        && clear_placed(&placed, prop_p, 2.2)
                        && sidewalk_footprint_clear(w, prop_p, face_dir, prop_side, 0.65, 0.45)
                    {
                        add_taipei_curb_prop(&mut out, prop_p, face_dir, base_y, variant);
                        placed.push((prop_p, 1.6));
                    }
                }
            }
        }
    }

    // 6. Overhead arcade red lanterns & striped corrugated doorway rain awnings.
    add_shopfront_awnings_and_lanterns(&mut out, w, key);

    out
}

fn stream_taipei_streetscape(
    mut commands: Commands,
    mut state: ResMut<TaipeiStreetscapeState>,
    assets: Option<Res<TaipeiStreetscapeAssets>>,
    mats: Option<Res<MapMaterials>>,
    chunks: Query<&Chunk>,
    (mut meshes, mut materials): (ResMut<Assets<Mesh>>, ResMut<Assets<StandardMaterial>>),
) {
    let Some(mats) = mats else { return };
    let assets = match assets {
        Some(a) => a.into_inner(),
        None => {
            let built = TaipeiStreetscapeAssets {
                metal_mat: materials.add(StandardMaterial {
                    base_color: Color::WHITE,
                    metallic: 0.48,
                    perceptual_roughness: 0.36,
                    ..default()
                }),
                walk_mats: std::array::from_fn(|_| {
                    materials.add(StandardMaterial {
                        base_color: Color::srgb(0.14, 0.92, 0.44),
                        perceptual_roughness: 0.4,
                        ..default()
                    })
                }),
                stop_mats: std::array::from_fn(|_| {
                    materials.add(StandardMaterial {
                        base_color: Color::srgb(0.96, 0.25, 0.14),
                        perceptual_roughness: 0.4,
                        ..default()
                    })
                }),
            };
            commands.insert_resource(built);
            return;
        }
    };

    let wanted: HashSet<ChunkKey> = chunks
        .iter()
        .filter(|c| matches!(c.lod, Lod::Near | Lod::Mid))
        .map(|c| c.key)
        .collect();

    state.built.retain(|key, entities| {
        if wanted.contains(key) {
            true
        } else {
            for &e in entities.iter() {
                commands.entity(e).despawn();
            }
            false
        }
    });

    let mut missing: Vec<ChunkKey> = wanted
        .into_iter()
        .filter(|k| !state.built.contains_key(k))
        .collect();
    if missing.is_empty() {
        return;
    }
    missing.sort_by_key(|k| (k.0, k.1));

    let world = super::world();
    for key in missing.into_iter().take(2) {
        let built = build_chunk_streetscape(world, key);
        let mut spawned = Vec::new();
        let batches = [
            (built.vcol, mats.vcol.clone()),
            (built.metal, assets.metal_mat.clone()),
            (built.walk_glow[0].clone(), assets.walk_mats[0].clone()),
            (built.walk_glow[1].clone(), assets.walk_mats[1].clone()),
            (built.stop_glow[0].clone(), assets.stop_mats[0].clone()),
            (built.stop_glow[1].clone(), assets.stop_mats[1].clone()),
        ];
        for (buf, mat) in batches {
            if buf.is_empty() {
                continue;
            }
            let e = commands
                .spawn((
                    Mesh3d(meshes.add(buf.into_mesh())),
                    MeshMaterial3d(mat),
                    Transform::default(),
                    Visibility::default(),
                    NotShadowCaster,
                ))
                .id();
            spawned.push(e);
        }
        state.built.insert(key, spawned);
    }
}

fn update_pedestrian_signals(
    flow: Option<Res<State<GameFlow>>>,
    env: Option<Res<ShelterEnvironment>>,
    phase: Option<Res<SignalPhase>>,
    assets: Option<Res<TaipeiStreetscapeAssets>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut previous: Local<Option<[bool; 4]>>,
) {
    let Some(assets) = assets else { return };
    let live = flow.is_some_and(|f| matches!(f.get(), GameFlow::Prologue | GameFlow::Playing));
    let powered = live && env.is_some_and(|e| e.power);
    let aspects = phase.map_or([false; 6], |p| p.aspects(powered));
    // [walk0, walk1, stop0, stop1]
    let next = [
        aspects[2],
        aspects[5],
        powered && !aspects[2],
        powered && !aspects[5],
    ];
    if *previous == Some(next) {
        return;
    }
    *previous = Some(next);
    for (ax, mat_handle) in assets.walk_mats.iter().enumerate() {
        if let Some(mut mat) = materials.get_mut(mat_handle) {
            mat.emissive = if next[ax] {
                LinearRgba::rgb(0.20, 2.6, 0.90)
            } else {
                LinearRgba::BLACK
            };
        }
    }
    for (ax, mat_handle) in assets.stop_mats.iter().enumerate() {
        if let Some(mut mat) = materials.get_mut(mat_handle) {
            mat.emissive = if next[2 + ax] {
                LinearRgba::rgb(2.4, 0.35, 0.12)
            } else {
                LinearRgba::BLACK
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spawn_chunks_build_bounded_valid_taipei_streetscape() {
        let w = crate::map::world();
        let center = ChunkKey::of(w.spawn);
        let mut total_vcol = 0usize;
        let mut total_metal = 0usize;
        let mut total_signal_verts = 0usize;

        for dz in -1..=1 {
            for dx in -1..=1 {
                let key = ChunkKey(center.0 + dx, center.1 + dz);
                let out = build_chunk_streetscape(w, key);
                let chunk_verts = out.vcol.vcount()
                    + out.metal.vcount()
                    + out.walk_glow[0].vcount()
                    + out.walk_glow[1].vcount()
                    + out.stop_glow[0].vcount()
                    + out.stop_glow[1].vcount();
                assert!(
                    chunk_verts <= MAX_CHUNK_STREETSCAPE_VERTICES,
                    "chunk {key:?} streetscape vertex count too large: {chunk_verts}"
                );
                total_vcol += out.vcol.vcount();
                total_metal += out.metal.vcount();
                total_signal_verts += out.walk_glow[0].vcount()
                    + out.walk_glow[1].vcount()
                    + out.stop_glow[0].vcount()
                    + out.stop_glow[1].vcount();

                for buf in [
                    &out.vcol,
                    &out.metal,
                    &out.walk_glow[0],
                    &out.walk_glow[1],
                    &out.stop_glow[0],
                    &out.stop_glow[1],
                ] {
                    assert_eq!(buf.idx.len() % 3, 0);
                    assert!(buf.idx.iter().all(|&i| (i as usize) < buf.pos.len()));
                    for p in &buf.pos {
                        let v = Vec3::from(*p);
                        assert!(v.is_finite());
                        if v.y < 2.2 {
                            assert!(
                                v.xz().distance(w.spawn) >= 16.0,
                                "streetscape prop vertex {v:?} too close to player spawn"
                            );
                        }
                    }
                }
            }
        }
        assert!(total_vcol > 100, "expected Taipei streetscape props");
        assert!(total_metal > 50, "expected Taipei metallic fixtures");
        assert!(
            total_signal_verts > 0,
            "expected illuminated 小綠人 signals near spawn"
        );
    }

    #[test]
    fn pedestrian_signals_stay_above_head_clearance() {
        let out = ChunkStreetscapeMeshes {
            vcol: MeshBuf::default(),
            metal: MeshBuf::default(),
            walk_glow: [MeshBuf::default(), MeshBuf::default()],
            stop_glow: [MeshBuf::default(), MeshBuf::default()],
        };
        let mut out = out;
        let site = SignalSite {
            prop_index: 0,
            position: Vec2::new(10.0, 20.0),
            direction: Vec2::X,
            axis: 0,
        };
        add_pedestrian_signal(&mut out, &site);
        assert!(!out.walk_glow[0].is_empty());
        assert!(!out.stop_glow[0].is_empty());
        for p in out
            .vcol
            .pos
            .iter()
            .chain(out.metal.pos.iter())
            .chain(out.walk_glow[0].pos.iter())
            .chain(out.stop_glow[0].pos.iter())
        {
            assert!(
                p[1] >= 2.60,
                "pedestrian signal dipped below clearance: y={}",
                p[1]
            );
        }
    }
}
