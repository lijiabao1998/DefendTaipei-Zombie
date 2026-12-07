//! Batched Taipei street markings and open-lot micro-scenes streamed per loaded chunk.
//!
//! Renders Taipei-specific streetscapes—alley green marked sidewalks (標線型人行道),
//! red/yellow no-parking curb lines (紅線／黃線), sidewalk yellow tactile tiles (導盲磚),
//! asphalt stencils (`慢`, `停`, `禁行機車`, `機車優先`), and small open-lot urban pockets
//! (阿嬤菜園, 鐵皮香蕉角隅, 巷角小土地公石龕)—as a small per-chunk batch with
//! [`NotShadowCaster`] and **no** `MapMeshGeometry` tag, preserving `WorldData`,
//! `street::markings` counts, and junction asphalt probes.

use bevy::{light::NotShadowCaster, prelude::*, render::render_resource::Face};
use std::collections::{HashMap, HashSet};
use std::f32::consts::{FRAC_PI_2, PI};

use super::canvas::{Canvas, rgba};
use super::data::{WorldData, seg_dist};
use super::textures::MapMaterials;
use super::{Chunk, ChunkKey, Lod};
use crate::geom::{self, MeshBuf, cuboid, cylinder, hex};

pub struct TaipeiPavingPlugin;

impl Plugin for TaipeiPavingPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<TaipeiPavingState>()
            .add_systems(Update, stream_taipei_paving);
    }
}

#[derive(Resource, Default)]
struct TaipeiPavingState {
    built: HashMap<ChunkKey, Vec<Entity>>,
}

#[derive(Resource)]
struct TaipeiPavingAssets {
    paint_mat: Handle<StandardMaterial>,
    stencil_mat: Handle<StandardMaterial>,
}

/// Output CPU meshes built for one map chunk (without touching `MapMeshGeometry`).
pub(crate) struct ChunkPavingMeshes {
    pub paint: MeshBuf,
    pub stencils: MeshBuf,
    pub lots: MeshBuf,
}

fn hash_u32(mut x: u32) -> u32 {
    x = x.wrapping_add(0x9e37_79b9);
    x ^= x >> 16;
    x = x.wrapping_mul(0x85eb_ca6b);
    x ^= x >> 13;
    x = x.wrapping_mul(0xc2b2_ae35);
    x ^ (x >> 16)
}

fn hash_cell(cx: i32, cz: i32) -> u32 {
    hash_u32((cx as u32).wrapping_mul(73856093) ^ (cz as u32).wrapping_mul(19349663))
}

fn taipei_stencil_image() -> Image {
    let mut c = Canvas::new(512, 512);
    let white = rgba(235.0, 232.0, 222.0, 0.92);
    let yellow = rgba(236.0, 186.0, 44.0, 0.94);

    // Quadrant (0, 0) [0..256, 0..256]: `慢` (Slow)
    {
        let ox = 0.0;
        let oy = 0.0;
        // Left radical 忄
        c.fill_rect(ox + 58.0, oy + 40.0, 12.0, 176.0, white);
        c.fill_rect(ox + 42.0, oy + 82.0, 10.0, 32.0, white);
        c.fill_rect(ox + 74.0, oy + 72.0, 10.0, 26.0, white);
        // Right top 日
        c.stroke_rect(ox + 98.0, oy + 42.0, 102.0, 46.0, 11.0, white);
        c.fill_rect(ox + 102.0, oy + 62.0, 94.0, 9.0, white);
        // Middle 罒
        c.stroke_rect(ox + 92.0, oy + 102.0, 114.0, 36.0, 10.0, white);
        c.fill_rect(ox + 128.0, oy + 104.0, 9.0, 32.0, white);
        c.fill_rect(ox + 162.0, oy + 104.0, 9.0, 32.0, white);
        // Bottom 又
        c.fill_rect(ox + 94.0, oy + 150.0, 110.0, 11.0, white);
        c.line(ox + 196.0, oy + 156.0, ox + 96.0, oy + 214.0, 12.0, white);
        c.line(ox + 104.0, oy + 164.0, ox + 206.0, oy + 214.0, 12.0, white);
    }

    // Quadrant (1, 0) [256..512, 0..256]: `停` (Stop)
    {
        let ox = 256.0;
        let oy = 0.0;
        // Left radical 亻
        c.line(ox + 84.0, oy + 38.0, ox + 42.0, oy + 126.0, 12.0, white);
        c.fill_rect(ox + 60.0, oy + 98.0, 12.0, 118.0, white);
        // Right side 亭
        c.fill_rect(ox + 144.0, oy + 36.0, 14.0, 18.0, white);
        c.fill_rect(ox + 94.0, oy + 52.0, 116.0, 11.0, white);
        c.stroke_rect(ox + 108.0, oy + 72.0, 88.0, 28.0, 10.0, white);
        c.fill_rect(ox + 92.0, oy + 114.0, 120.0, 14.0, white);
        c.fill_rect(ox + 92.0, oy + 114.0, 11.0, 22.0, white);
        c.fill_rect(ox + 201.0, oy + 114.0, 11.0, 22.0, white);
        c.fill_rect(ox + 106.0, oy + 142.0, 92.0, 10.0, white);
        c.fill_rect(ox + 146.0, oy + 148.0, 12.0, 68.0, white);
        c.fill_rect(ox + 126.0, oy + 204.0, 28.0, 11.0, white);
    }

    // Quadrant (0, 1) [0..256, 256..512]: `禁行機車` yellow vertical caution bar + glyphs
    {
        let ox = 0.0;
        let oy = 256.0;
        c.stroke_rect(ox + 28.0, oy + 24.0, 200.0, 208.0, 8.0, yellow);
        // 4 stylized stacked kanji blocks for crisp mobile mip clarity
        for row in 0..4 {
            let y = oy + 38.0 + row as f32 * 46.0;
            c.fill_rect(ox + 54.0, y, 148.0, 7.0, yellow);
            c.fill_rect(ox + 64.0, y + 14.0, 128.0, 6.0, yellow);
            c.fill_rect(ox + 122.0, y + 4.0, 12.0, 34.0, yellow);
            if row % 2 == 0 {
                c.fill_rect(ox + 72.0, y + 26.0, 112.0, 6.0, yellow);
            } else {
                c.stroke_rect(ox + 82.0, y + 18.0, 92.0, 16.0, 5.5, yellow);
            }
        }
    }

    // Quadrant (1, 1) [256..512, 256..512]: `機車優先` diamond + scooter pictogram + bar
    {
        let ox = 256.0;
        let oy = 256.0;
        let cx = ox + 128.0;
        let cy = oy + 104.0;
        c.line(cx, cy - 72.0, cx + 82.0, cy, 9.0, white);
        c.line(cx + 82.0, cy, cx, cy + 72.0, 9.0, white);
        c.line(cx, cy + 72.0, cx - 82.0, cy, 9.0, white);
        c.line(cx - 82.0, cy, cx, cy - 72.0, 9.0, white);
        // Stylized top-down scooter/motorcycle glyph
        c.fill_rect(cx - 8.0, cy - 42.0, 16.0, 64.0, white);
        c.fill_rect(cx - 28.0, cy - 22.0, 56.0, 10.0, white);
        c.fill_ellipse(cx, cy + 28.0, 14.0, 16.0, white);
        // Bottom priority bar `優先`
        c.fill_rect(ox + 56.0, oy + 194.0, 144.0, 10.0, white);
        c.fill_rect(ox + 72.0, oy + 212.0, 112.0, 8.0, white);
    }

    // Subtle weathered asphalt grain cutout along stencil lines
    let mut seed = 0x51a7_2026u32;
    for _ in 0..900 {
        seed = hash_u32(seed);
        let x = (seed % 512) as f32;
        seed = hash_u32(seed);
        let y = (seed % 512) as f32;
        c.fill_rect(x, y, 2.0, 3.0, rgba(0.0, 0.0, 0.0, 0.0));
    }
    c.to_image(true, false)
}

fn push_quad(
    m: &mut MeshBuf,
    center: Vec2,
    dir: Vec2,
    width: f32,
    length: f32,
    y: f32,
    uv_min: [f32; 2],
    uv_max: [f32; 2],
    rgb: [f32; 4],
) {
    let dir = dir.normalize_or_zero();
    if dir == Vec2::ZERO {
        return;
    }
    let right = Vec2::new(dir.y, -dir.x);
    let hw = width * 0.5;
    let hl = length * 0.5;
    let b = m.pos.len() as u32;
    let n = [0.0, 1.0, 0.0];
    let mut push = |p2: Vec2, uv: [f32; 2]| {
        m.pos.push([p2.x, y, p2.y]);
        m.nrm.push(n);
        m.uv.push(uv);
        m.col.push(rgb);
    };
    push(center + right * hw - dir * hl, [uv_min[0], uv_max[1]]);
    push(center - right * hw - dir * hl, [uv_max[0], uv_max[1]]);
    push(center + right * hw + dir * hl, [uv_min[0], uv_min[1]]);
    push(center - right * hw + dir * hl, [uv_max[0], uv_min[1]]);
    m.idx
        .extend_from_slice(&[b, b + 1, b + 2, b + 1, b + 3, b + 2]);
}

fn near_any_door(w: &WorldData, p: Vec2, radius: f32) -> bool {
    w.live_blds_in(p - (radius + 4.0), p + (radius + 4.0))
        .into_iter()
        .any(|id| {
            w.blds[id as usize]
                .door
                .is_some_and(|door| door.p.distance_squared(p) < radius * radius)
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

fn add_open_lot_pocket(m: &mut MeshBuf, origin: Vec2, yaw: f32, variant: u32) {
    let t = geom::place(origin.x, 0.0, origin.y, yaw);
    let box_part = |m: &mut MeshBuf, w: f32, h: f32, d: f32, x: f32, y: f32, z: f32, c: u32| {
        m.add(&cuboid(w, h, d), t * geom::at(x, y, z), hex(c));
    };
    let cyl_part = |m: &mut MeshBuf, rt: f32, rb: f32, h: f32, x: f32, y: f32, z: f32, c: u32| {
        m.add(&cylinder(rt, rb, h, 10), t * geom::at(x, y, z), hex(c));
    };

    match variant % 3 {
        // Variant 0: 阿嬤菜園 (Grandma's Urban Vegetable Plot)
        0 => {
            for z in [-0.75f32, 0.75] {
                box_part(m, 2.5, 0.14, 0.85, 0.0, 0.07, z, 0x8e4a3b);
                box_part(m, 2.34, 0.16, 0.70, 0.0, 0.08, z, 0x463629);
                for gx in -2..=2 {
                    let cx = gx as f32 * 0.44;
                    let leaf_col = if (gx & 1) == 0 { 0x3e6b34 } else { 0x55823f };
                    box_part(m, 0.24, 0.18, 0.24, cx, 0.24, z, leaf_col);
                    box_part(m, 0.18, 0.14, 0.18, cx + 0.05, 0.34, z, 0x629448);
                }
            }
            // Bamboo A-frame trellis
            for sx in [-0.9f32, 0.9] {
                m.add(
                    &cylinder(0.02, 0.024, 1.08, 6),
                    t * geom::at(sx, 0.54, -0.58) * Mat4::from_rotation_x(-0.26),
                    hex(0x9c8b56),
                );
                m.add(
                    &cylinder(0.02, 0.024, 1.08, 6),
                    t * geom::at(sx, 0.54, -0.92) * Mat4::from_rotation_x(0.26),
                    hex(0x9c8b56),
                );
            }
            m.add(
                &cylinder(0.02, 0.02, 2.1, 6),
                t * geom::at(0.0, 1.02, -0.75) * Mat4::from_rotation_z(FRAC_PI_2),
                hex(0x9c8b56),
            );
            // Blue plastic water buckets & red Taiwanese plastic stool
            cyl_part(m, 0.21, 0.18, 0.46, -1.55, 0.23, -0.2, 0x245896);
            cyl_part(m, 0.19, 0.16, 0.40, -1.52, 0.20, 0.38, 0x2c68ad);
            box_part(m, 0.32, 0.06, 0.32, 1.50, 0.36, 0.05, 0xb82924);
            for (lx, lz) in [(-0.12, -0.12), (0.12, -0.12), (-0.12, 0.12), (0.12, 0.12)] {
                box_part(m, 0.05, 0.34, 0.05, 1.50 + lx, 0.17, 0.05 + lz, 0xa2211d);
            }
        }
        // Variant 1: 鐵皮香蕉角隅 (Weathered Corrugated Sheet & Banana Clump)
        1 => {
            box_part(m, 2.4, 1.38, 0.07, 0.0, 0.69, -0.95, 0x3d6356);
            box_part(m, 2.38, 0.35, 0.08, 0.0, 0.22, -0.95, 0x6e432c);
            box_part(m, 0.07, 1.32, 1.85, -1.20, 0.66, -0.04, 0x456b5d);
            // Banana stems and broad leaves
            for (bx, bz, h, tilt) in [
                (-0.4, -0.15, 1.45, 0.08f32),
                (0.25, 0.1, 1.72, -0.06),
                (0.7, -0.25, 1.25, 0.12),
            ] {
                cyl_part(m, 0.065, 0.095, h, bx, h * 0.5, bz, 0x687a3c);
                for li in 0..4 {
                    let a = li as f32 * PI * 0.5 + tilt * 3.0;
                    m.add(
                        &cuboid(0.28, 0.03, 0.88),
                        t * geom::at(bx + a.sin() * 0.36, h * 0.96, bz + a.cos() * 0.36)
                            * Mat4::from_rotation_y(a)
                            * Mat4::from_rotation_x(0.42),
                        hex(if li % 2 == 0 { 0x497832 } else { 0x5c8b42 }),
                    );
                }
            }
            box_part(m, 0.45, 0.22, 0.25, 1.1, 0.11, 0.55, 0x8a877e);
            box_part(m, 0.38, 0.20, 0.22, 1.14, 0.31, 0.56, 0x7d7a72);
        }
        // Variant 2: 巷角小土地公石龕 (Alley Earth-God Miniature Shrine)
        _ => {
            box_part(m, 1.55, 0.16, 1.35, 0.0, 0.08, 0.0, 0x7d7a72);
            box_part(m, 0.88, 0.54, 0.72, 0.0, 0.43, -0.15, 0x88847b);
            box_part(m, 0.44, 0.42, 0.12, 0.0, 0.40, 0.18, 0x2b2520);
            box_part(m, 1.12, 0.14, 0.94, 0.0, 0.76, -0.15, 0x9e2c25);
            box_part(m, 0.96, 0.11, 0.14, 0.0, 0.88, -0.15, 0xc89d3c);
            cyl_part(m, 0.11, 0.09, 0.22, 0.0, 0.27, 0.42, 0x5c5850);
            // Potted bougainvillea beside the shrine
            cyl_part(m, 0.18, 0.14, 0.28, -0.78, 0.30, 0.24, 0x7a4332);
            box_part(m, 0.34, 0.34, 0.34, -0.78, 0.56, 0.24, 0x3b6332);
            box_part(m, 0.26, 0.20, 0.26, -0.78, 0.72, 0.24, 0xb83b5e);
        }
    }
}

pub(crate) fn build_chunk_paving(w: &WorldData, key: ChunkKey) -> ChunkPavingMeshes {
    let (cmin, cmax) = key.rect();
    let pad = 28.0;
    let lo = cmin - pad;
    let hi = cmax + pad;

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

    let mut paint = MeshBuf::default();
    let mut stencils = MeshBuf::default();
    let mut lots = MeshBuf::default();

    let white_col = hex(0xe6e3d8);
    let green_col = hex(0x2d784c);
    let red_col = hex(0xb8322b);
    let yellow_col = hex(0xd8a628);
    let tactile_col = hex(0xd6aa2c);
    let tactile_rib = hex(0xb88e1e);

    for (ri, r) in w.roads.iter().enumerate() {
        let rw = r.w;
        let base_y = 0.025 + rw * 0.0005;
        let marked_walk = (4.5..9.0).contains(&rw) && hash_u32(ri as u32).is_multiple_of(2);
        for (si, edge) in r.p.windows(2).enumerate() {
            let (a, b) = (edge[0], edge[1]);
            let mid = (a + b) * 0.5;
            if ChunkKey::of(mid) != key {
                continue;
            }
            let diff = b - a;
            let len = diff.length();
            if len < 8.0 {
                continue;
            }
            let dir = diff / len;
            let side_dir = Vec2::new(dir.y, -dir.x);

            if (4.5..9.0).contains(&rw) {
                // Curb red/yellow lines + optional green marked sidewalk
                let seg_start = 4.5;
                let seg_end = len - 4.5;
                let walk_side = if ((ri + si) & 1) == 0 { 1.0 } else { -1.0 };
                let mut s = seg_start;
                while s + 1.5 <= seg_end {
                    let span = (seg_end - s).min(3.5);
                    let c2 = a + dir * (s + span * 0.5);
                    if !near_other_road(&local_segs, ri, c2, 4.5) {
                        for &sd in &[-1.0f32, 1.0] {
                            let curb_p = c2 - side_dir * (sd * (rw * 0.5 - 0.16));
                            if !near_any_door(w, curb_p, 1.8) {
                                let yellow =
                                    hash_u32((ri as u32) * 31 + (s as u32)).is_multiple_of(4);
                                push_quad(
                                    &mut paint,
                                    curb_p,
                                    dir,
                                    0.12,
                                    span,
                                    base_y - 0.0005,
                                    [0.0, 0.0],
                                    [1.0, 1.0],
                                    if yellow { yellow_col } else { red_col },
                                );
                            }
                        }
                        if marked_walk
                            && s >= 5.5
                            && s + span <= len - 5.5
                            && !near_other_road(&local_segs, ri, c2, 10.0)
                        {
                            let wp = c2 - side_dir * (walk_side * (rw * 0.5 - 0.62));
                            if !near_any_door(w, wp, 2.0) && w.live_bld_at(wp).is_none() {
                                push_quad(
                                    &mut paint,
                                    wp,
                                    dir,
                                    1.02,
                                    span,
                                    base_y,
                                    [0.0, 0.0],
                                    [1.0, 1.0],
                                    green_col,
                                );
                                let border_p = wp + side_dir * (walk_side * 0.55);
                                push_quad(
                                    &mut paint,
                                    border_p,
                                    dir,
                                    0.11,
                                    span,
                                    base_y + 0.0004,
                                    [0.0, 0.0],
                                    [1.0, 1.0],
                                    white_col,
                                );
                            }
                        }
                    }
                    s += 3.5;
                }

                // `慢` / `停` alley corner stencils
                if len >= 20.0 {
                    for (idx_end, &(dist_from_a, orient)) in
                        [(6.5f32, -1.0f32), (len - 6.5, 1.0)].iter().enumerate()
                    {
                        let p = a + dir * dist_from_a;
                        if !near_other_road(&local_segs, ri, p, 8.0) && !near_any_door(w, p, 2.0) {
                            let is_stop = ((ri + si + idx_end) & 1) == 1;
                            let uv_min = if is_stop { [0.5, 0.0] } else { [0.0, 0.0] };
                            let uv_max = if is_stop { [1.0, 0.5] } else { [0.5, 0.5] };
                            push_quad(
                                &mut stencils,
                                p,
                                dir * orient,
                                1.5,
                                2.1,
                                base_y + 0.001,
                                uv_min,
                                uv_max,
                                [1.0; 4],
                            );
                        }
                    }
                }
            } else if rw >= 9.0 {
                // Yellow tactile sidewalk paving (黃色導盲磚) on outer sidewalks
                let s_min = rw + 10.0;
                let s_max = len - rw - 10.0;
                let mut s = s_min;
                while s + 2.0 <= s_max {
                    let span = (s_max - s).min(4.0);
                    let c2 = a + dir * (s + span * 0.5);
                    if !near_any_vertex(&local_verts, c2, 14.0) {
                        for &sd in &[-1.0f32, 1.0] {
                            let tp = c2 - side_dir * (sd * (rw * 0.5 + 0.85));
                            if w.live_bld_at(tp).is_none() && !near_any_door(w, tp, 2.2) {
                                push_quad(
                                    &mut paint,
                                    tp,
                                    dir,
                                    0.34,
                                    span,
                                    0.124,
                                    [0.0, 0.0],
                                    [1.0, 1.0],
                                    tactile_col,
                                );
                                push_quad(
                                    &mut paint,
                                    tp,
                                    dir,
                                    0.12,
                                    span - 0.15,
                                    0.1246,
                                    [0.0, 0.0],
                                    [1.0, 1.0],
                                    tactile_rib,
                                );
                            }
                        }
                    }
                    s += 4.2;
                }

                // Wide avenue lane stencils (`禁行機車` inner lane & `機車優先` outer lane),
                // strictly clear of junction asphalt QA probes (>= 16.0 m from all vertices).
                if rw >= 14.0 && len >= 44.0 {
                    let min_s = (rw + 9.0).max(16.0);
                    let max_s = (len - rw - 9.0).min(len - 16.0);
                    let mut ks = min_s + 4.0;
                    let mut step_idx = 0usize;
                    while ks <= max_s - 4.0 {
                        let center = a + dir * ks;
                        if !near_any_vertex(&local_verts, center, 16.0)
                            && !near_other_road(&local_segs, ri, center, 12.0)
                        {
                            let lane_side = if (step_idx & 1) == 0 { 1.0 } else { -1.0 };
                            let fdir = dir * lane_side;
                            let inner_p = center - side_dir * (lane_side * 1.8);
                            let outer_p = center - side_dir * (lane_side * (rw * 0.5 - 2.1));
                            push_quad(
                                &mut stencils,
                                inner_p,
                                fdir,
                                1.35,
                                2.5,
                                base_y + 0.0012,
                                [0.0, 0.5],
                                [0.5, 1.0],
                                [1.0; 4],
                            );
                            push_quad(
                                &mut stencils,
                                outer_p,
                                fdir,
                                1.35,
                                2.4,
                                base_y + 0.0012,
                                [0.5, 0.5],
                                [1.0, 1.0],
                                [1.0; 4],
                            );
                        }
                        ks += 28.0;
                        step_idx += 1;
                    }
                }
            }
        }
    }

    // Open-lot Taipei micro-scenes on open vacant cells away from spawn, roads, and landmarks.
    let gx0 = (cmin.x / 16.0).ceil() as i32;
    let gx1 = (cmax.x / 16.0).floor() as i32;
    let gz0 = (cmin.y / 16.0).ceil() as i32;
    let gz1 = (cmax.y / 16.0).floor() as i32;
    for gz in gz0..=gz1 {
        for gx in gx0..=gx1 {
            let h = hash_cell(gx, gz);
            if !h.is_multiple_of(5) {
                continue;
            }
            let p = Vec2::new(
                gx as f32 * 16.0 + ((h & 7) as f32 - 3.5) * 0.7,
                gz as f32 * 16.0 + (((h >> 3) & 7) as f32 - 3.5) * 0.7,
            );
            if p.x < w.min.x + 8.0
                || p.x > w.max.x - 8.0
                || p.y < w.min.y + 8.0
                || p.y > w.max.y - 8.0
                || ChunkKey::of(p) != key
                || p.distance(w.spawn) <= 18.0
                || w.live_bld_at(p).is_some()
                || w.road_dist(p) <= 4.6
                || !w.free(p, 2.8)
            {
                continue;
            }
            let near_landmark = w.blds.iter().any(|b| {
                matches!(b.kind, "temple" | "landmark") && b.c.distance_squared(p) < 24.0 * 24.0
            });
            if near_landmark {
                continue;
            }
            let yaw = (((h >> 6) & 3) as f32) * FRAC_PI_2;
            add_open_lot_pocket(&mut lots, p, yaw, h >> 8);
        }
    }

    ChunkPavingMeshes {
        paint,
        stencils,
        lots,
    }
}

fn stream_taipei_paving(
    mut commands: Commands,
    mut state: ResMut<TaipeiPavingState>,
    assets: Option<Res<TaipeiPavingAssets>>,
    mats: Option<Res<MapMaterials>>,
    chunks: Query<&Chunk>,
    (mut meshes, mut materials, mut images): (
        ResMut<Assets<Mesh>>,
        ResMut<Assets<StandardMaterial>>,
        ResMut<Assets<Image>>,
    ),
) {
    let Some(mats) = mats else { return };
    let assets = match assets {
        Some(a) => a.into_inner(),
        None => {
            let stencil_img = images.add(taipei_stencil_image());
            let built_assets = TaipeiPavingAssets {
                paint_mat: materials.add(StandardMaterial {
                    base_color: Color::WHITE,
                    perceptual_roughness: 0.92,
                    metallic: 0.0,
                    depth_bias: 5.5,
                    cull_mode: Some(Face::Back),
                    ..default()
                }),
                stencil_mat: materials.add(StandardMaterial {
                    base_color: Color::WHITE,
                    base_color_texture: Some(stencil_img),
                    alpha_mode: AlphaMode::Mask(0.45),
                    perceptual_roughness: 0.88,
                    metallic: 0.0,
                    depth_bias: 6.0,
                    cull_mode: Some(Face::Back),
                    ..default()
                }),
            };
            commands.insert_resource(TaipeiPavingAssets {
                paint_mat: built_assets.paint_mat.clone(),
                stencil_mat: built_assets.stencil_mat.clone(),
            });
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
    missing.sort_by_key(|k| (k.0, k.1));

    let world = super::world();
    for key in missing.into_iter().take(2) {
        let built = build_chunk_paving(world, key);
        let mut spawned = Vec::new();
        for (buf, mat) in [
            (built.paint, assets.paint_mat.clone()),
            (built.stencils, assets.stencil_mat.clone()),
            (built.lots, mats.vcol.clone()),
        ] {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spawn_chunks_build_valid_markings_without_junction_overlap() {
        let w = crate::map::world();
        let center = ChunkKey::of(w.spawn);
        let mut paint_verts = 0;
        let mut stencil_verts = 0;
        for dz in -1..=1 {
            for dx in -1..=1 {
                let key = ChunkKey(center.0 + dx, center.1 + dz);
                let out = build_chunk_paving(w, key);
                paint_verts += out.paint.vcount();
                stencil_verts += out.stencils.vcount();
                for buf in [&out.paint, &out.stencils, &out.lots] {
                    assert_eq!(buf.idx.len() % 3, 0);
                    assert!(buf.idx.iter().all(|&i| (i as usize) < buf.pos.len()));
                    assert!(buf.pos.iter().all(|p| p.iter().all(|v| v.is_finite())));
                }
                for p in &out.stencils.pos {
                    let pt = Vec2::new(p[0], p[2]);
                    for r in w.roads.iter().filter(|r| r.w >= 9.0) {
                        let on_wide =
                            r.p.windows(2)
                                .any(|e| seg_dist(pt, e[0], e[1]) < r.w * 0.5 + 0.5);
                        if on_wide {
                            for v in &r.p {
                                assert!(
                                    v.distance(pt) >= 14.0,
                                    "wide stencil {pt:?} too close to junction vertex {v:?}"
                                );
                            }
                        }
                    }
                }
            }
        }
        assert!(paint_verts > 0, "expected Taipei lane paint near spawn");
        assert!(stencil_verts > 0, "expected Taipei stencils near spawn");
    }
}
