//! v24.16 華西街觀光夜市 (Web `src/map/huaxi.ts`, placed by `core/main.ts`), built from
//! street photos: a steel-truss arcade with a glazed barrel roof over the real
//! pedestrian stretch of 華西街 (桂林路 to 廣州街), a red and gold gate at each end,
//! shopfronts under lit fascia boards, fluorescent tubes and red lanterns, patterned
//! floor tiles, and stalls to search for food. All signage is invented, on real geography.
//!
//! It stands on the street, not on buildings, so nothing planned is replaced. The
//! street lamps and wrecks planned on its walkway are not drawn and do not collide
//! (through [`super::landmarks::hides`]), its columns, shopfront walls, counters and
//! gate pillars are dynamic colliders (`Obstacles` group 7), and walking in cuts it as
//! the Web does (`huaxi.cut`: the street's box, see [`super::walkin::TurnedCut`]). The
//! layout replays the Web's random stream draw for draw.

use bevy::prelude::*;
use std::f32::consts::PI;
use std::sync::OnceLock;

use super::collide::DynamicCollider;
use super::data::{WorldData, seg_dist};
use super::walkin::TurnedCut;
use crate::geom::{self, MeshBuf, cuboid, cylinder, hex, sphere};

/// Length of a bay, half width between the shopfront walls, column and crown heights.
pub const BAY: f32 = 4.5;
pub const HW: f32 = 4.4;
const COL_H: f32 = 4.3;
const ROOF_H: f32 = 7.4;
/// Rafter segments across the barrel roof.
const NA: usize = 8;
const IRON: u32 = 0x56606a;

/// The sixteen stall boards (atlas order): sign, English name, board colour.
const STALLS: [(&str, &str); 16] = [
    ("海產攤", "Seafood stall"),
    ("當歸鴨攤", "Angelica duck stall"),
    ("鱔魚麵攤", "Eel noodle stall"),
    ("魯肉飯攤", "Braised pork rice stall"),
    ("米粉湯攤", "Rice noodle soup stall"),
    ("麵線攤", "Vermicelli stall"),
    ("肉粥攤", "Pork congee stall"),
    ("蜜餞攤", "Candied fruit stall"),
    ("青草茶攤", "Herbal tea stall"),
    ("藥燉排骨攤", "Herbal pork rib stall"),
    ("甜不辣攤", "Tempura stall"),
    ("足底按摩攤", "Foot massage stall"),
    ("腳底按摩攤", "Reflexology stall"),
    ("古早味攤", "Old-time snack stall"),
    ("水果攤", "Fruit stall"),
    ("金飾攤", "Gold jewellery stall"),
];

const FOOD: [&[(&str, u32)]; 8] = [
    &[("bento", 1), ("boiled", 1)],
    &[("hotnoodle", 1), ("water", 1)],
    &[("mantou", 2), ("tea", 1)],
    &[("rice", 2), ("oden", 1)],
    &[("egg", 2), ("can", 1)],
    &[("cookedrice", 1), ("driedtofu", 1)],
    &[("snack", 2), ("sport", 1)],
    &[("roufong", 1), ("coffee", 1)],
];

/// A frame on the street: position, along (`u`) and across (`n`); local +z runs
/// along, local +x across (`frames` in huaxi.ts).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub p: Vec2,
    pub u: Vec2,
    pub n: Vec2,
    pub ry: f32,
}

impl Frame {
    /// World point `a` across and `l` along.
    fn at(&self, a: f32, l: f32) -> Vec2 {
        self.p + self.n * a + self.u * l
    }
    /// World transform of a local point.
    fn place(&self) -> Mat4 {
        geom::place(self.p.x, 0.0, self.p.y, self.ry)
    }
    /// Side `s` of the street faces the camera (at +x +z).
    fn near(&self, s: f32) -> bool {
        s * (self.n.x + self.n.y) > 0.0
    }
}

/// `frames(road, step)`: a frame every `step` metres along the polyline.
pub fn frames(road: &[Vec2], step: f32) -> Vec<Frame> {
    let mut out = Vec::new();
    let mut carry = 0.0_f32;
    for ab in road.windows(2) {
        let (a, b) = (ab[0], ab[1]);
        let l = a.distance(b);
        if l < 0.01 {
            continue;
        }
        let u = (b - a) / l;
        let mut s = carry;
        while s < l {
            out.push(Frame {
                p: a + u * s,
                u,
                n: Vec2::new(u.y, -u.x),
                ry: u.x.atan2(u.y),
            });
            carry = s + step - l;
            s += step;
        }
    }
    out
}

/// The covered stretch: the pedestrian 華西街 north of 桂林路, in order (main.ts).
pub fn street(w: &WorldData) -> Option<Vec<Vec2>> {
    let mut hx: Vec<_> = w
        .roads
        .iter()
        .filter(|r| r.name == "華西街" && r.t == "pedestrian")
        .collect();
    hx.sort_by(|a, b| a.p[0].y.total_cmp(&b.p[0].y));
    let line: Vec<Vec2> = hx
        .into_iter()
        .filter(|r| r.p.last().is_some_and(|p| p.y > 300.0))
        .flat_map(|r| r.p.iter().copied())
        .collect();
    (line.len() >= 2).then_some(line)
}

/// A searchable food stall (world position).
#[derive(Clone, Debug)]
pub struct HuaxiCont {
    pub id: String,
    pub p: Vec2,
    pub label_zh: &'static str,
    pub label_en: &'static str,
    pub items: &'static [(&'static str, u32)],
}

/// The night market, in world coordinates.
#[derive(Default)]
pub struct Huaxi {
    pub frames: Vec<Frame>,
    /// The frames' box grown by the walkway half width (a quick reject).
    pub bounds: Rect,
    /// The far row, away from the camera: columns, shopfront walls, shutters and gate
    /// pillars (lowered only while the arcade hides the player from the camera).
    pub walls: MeshBuf,
    /// The far row's lit shop windows (unlit lamp material).
    pub wall_lamps: MeshBuf,
    /// The near row, on the camera side (lowered whenever the player is in).
    pub near: MeshBuf,
    pub near_lamps: MeshBuf,
    /// Rafters, purlins, gate beams and roof trim (hidden by the cutaway).
    pub roof: MeshBuf,
    pub glass: MeshBuf,
    /// Tubes and lanterns (unlit lamp material, hidden by the cutaway).
    pub roof_lamps: MeshBuf,
    /// Fascia boards, blade signs and the gate plaques (never cut, as on the Web).
    pub signs: MeshBuf,
    /// Gate roof tiles (hidden by the cutaway).
    pub tiles: MeshBuf,
    /// Counters, things on them, stools and pillar bases (low: below the cut).
    pub base: MeshBuf,
    /// The outbreak's notes, banner and spray marks (`landmarks::PAINTED`; cut
    /// with what they are painted on).
    pub paint: MeshBuf,
    pub floor: MeshBuf,
    pub segs: Vec<(Vec2, Vec2)>,
    pub conts: Vec<HuaxiCont>,
    /// The Web's cut box (`huaxi.cut`): from the first frame to the last, 2.5 m
    /// past each, `[-HW + 0.8, HW + 0.8]` across.
    pub cut: TurnedCut,
}

/// The Web's stream (`rs = imul(rs, 1664525) + 1013904223`).
struct Stream(u32);
impl Stream {
    fn f(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 as f64 / 4_294_967_296.0) as f32
    }
}

/// A box `w × h × d` at local (`a` across, `y`, `l` along) on frame `f`, turned by `rz`.
#[allow(clippy::too_many_arguments)]
fn bx(
    out: &mut MeshBuf,
    f: &Frame,
    w: f32,
    h: f32,
    d: f32,
    a: f32,
    y: f32,
    l: f32,
    c: u32,
    rz: f32,
) {
    let t = f.place() * geom::at(a, y, l) * Mat4::from_rotation_z(rz);
    out.add(&cuboid(w, h, d), t, hex(c));
}

/// Sign atlas UVs (`tools/generate_huaxi_signs.py`): sixteen 256 × 64 boards in the
/// top half, the gate plaque across the bottom half.
fn board(g: MeshBuf, shop: usize) -> MeshBuf {
    let (col, row) = ((shop % 4) as f32, (shop / 4) as f32);
    g.map_uv(|[u, v], _| [(col + u) / 4.0, (row + 1.0 - v) / 8.0])
}

/// `buildHuaxi`: everything along `road`; `crossing` says where another road meets
/// the street (the shopfront row stays open there).
pub fn build(road: &[Vec2], crossing: impl Fn(Vec2) -> bool) -> Huaxi {
    let mut r = Stream(0x48a51);
    // the shopfronts (bay, side), for the outbreak's marks
    let mut fronts = Vec::new();
    let f = frames(road, BAY);
    let bounds = f
        .iter()
        .fold(Rect::EMPTY, |r, fr| r.union_point(fr.p))
        .inflate(HW + 0.5);
    let cut = match (f.first(), f.last()) {
        (Some(a), Some(b)) if a.p.distance(b.p) > 1.0 => {
            let l = a.p.distance(b.p);
            TurnedCut::new(a.p, (b.p - a.p) / l, [-2.5, l + 2.5, -HW + 0.8, HW + 0.8])
        }
        _ => TurnedCut::default(),
    };
    let mut h = Huaxi {
        frames: f.clone(),
        bounds,
        cut,
        ..default()
    };
    // the arch of the roof, from the column heads up over the crown
    let arc = |t: f32| {
        let ang = PI * (1.0 - t);
        (ang.cos() * HW, COL_H + ang.sin() * (ROOF_H - COL_H))
    };
    for (i, fr) in f.iter().enumerate() {
        // columns and the rafter
        for s in [-1.0_f32, 1.0] {
            bx(
                if fr.near(s) {
                    &mut h.near
                } else {
                    &mut h.walls
                },
                fr,
                0.2,
                COL_H,
                0.2,
                s * HW,
                COL_H / 2.0,
                0.0,
                IRON,
                0.0,
            );
        }
        for k in 0..NA {
            let (a0, y0) = arc(k as f32 / NA as f32);
            let (a1, y1) = arc((k + 1) as f32 / NA as f32);
            let l = (a1 - a0).hypot(y1 - y0);
            let rz = (y1 - y0).atan2(a1 - a0);
            bx(
                &mut h.roof,
                fr,
                l,
                0.13,
                0.13,
                (a0 + a1) / 2.0,
                (y0 + y1) / 2.0,
                0.0,
                IRON,
                rz,
            );
        }
        for s in [-1.0_f32, 1.0] {
            let p = fr.at(s * HW, 0.0);
            h.segs.push((p - Vec2::X * 0.1, p + Vec2::X * 0.1));
        }
        let Some(next) = f.get(i + 1) else {
            continue;
        };
        let len = fr.p.distance(next.p);
        // purlins and the glass between this rafter and the next
        for t in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let (a0, y0) = arc(t);
            bx(
                &mut h.roof,
                fr,
                0.09,
                0.09,
                len,
                a0,
                y0,
                len / 2.0,
                IRON,
                0.0,
            );
        }
        for k in 0..NA {
            let (a0, y0) = arc(k as f32 / NA as f32);
            let (a1, y1) = arc((k + 1) as f32 / NA as f32);
            let (pa, pb) = (fr.at(a0, 0.0), fr.at(a1, 0.0));
            let (pc, pd) = (next.at(a1, 0.0), next.at(a0, 0.0));
            let quad = [
                [pa.x, y0, pa.y],
                [pb.x, y1, pb.y],
                [pc.x, y1, pc.y],
                [pd.x, y0, pd.y],
            ];
            let n: [f32; 3] = (Vec3::from(quad[1]) - Vec3::from(quad[0]))
                .cross(Vec3::from(quad[2]) - Vec3::from(quad[0]))
                .normalize_or_zero()
                .into();
            let base = h.glass.pos.len() as u32;
            for q in quad {
                h.glass.pos.push(q);
                h.glass.nrm.push(n);
                h.glass.uv.push([0.0, 0.0]);
                h.glass.col.push([1.0; 4]);
            }
            h.glass
                .idx
                .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        }
        // floor
        {
            let g = geom::plane(HW * 2.0, len + 0.02)
                .map_uv(|[u, v], _| [u * 6.0, v * len / 1.5 + i as f32 * 3.0]);
            let t = fr.place() * geom::at(0.0, 0.03, len / 2.0) * Mat4::from_rotation_x(-PI / 2.0);
            h.floor.add(&g, t, [1.0; 4]);
        }
        // ---- a bay of shops on each side
        for s in [-1.0_f32, 1.0] {
            let c = fr.at(s * (HW + 1.4), len / 2.0);
            let open = crossing(c) || i == 0 || f.get(i + 2).is_none();
            if open {
                continue; // a lane meets the street here
            }
            let shop = (r.f() * STALLS.len() as f32) as usize % STALLS.len();
            let wall_hex = [0x8a8074, 0x9a8f7e, 0x6f6a62, 0x7f6f5a][(r.f() * 4.0) as usize % 4];
            fronts.push((i, s));
            // the shopfront: a wall with its lit window and a shutter half down
            bx(
                if fr.near(s) {
                    &mut h.near
                } else {
                    &mut h.walls
                },
                fr,
                0.24,
                4.05,
                len,
                s * HW,
                2.03,
                len / 2.0,
                wall_hex,
                0.0,
            );
            h.segs.push((fr.at(s * HW, 0.0), fr.at(s * HW, len)));
            bx(
                if fr.near(s) {
                    &mut h.near_lamps
                } else {
                    &mut h.wall_lamps
                },
                fr,
                0.06,
                1.5,
                len * 0.76,
                s * (HW - 0.14),
                1.55,
                len / 2.0,
                0xffe8b8,
                0.0,
            );
            bx(
                if fr.near(s) {
                    &mut h.near
                } else {
                    &mut h.walls
                },
                fr,
                0.08,
                0.8,
                len * 0.8,
                s * (HW - 0.17),
                2.6,
                len / 2.0,
                0x5a5f63,
                0.0,
            );
            // the fascia board over it, facing the street
            {
                let g = board(geom::plane(len * 0.96, 0.78), shop);
                let turn = if s > 0.0 { -PI / 2.0 } else { PI / 2.0 };
                let t = fr.place()
                    * geom::at(s * (HW - 0.26), 3.62, len / 2.0)
                    * Mat4::from_rotation_y(turn);
                h.signs.add(&g, t, [1.0; 4]);
            }
            // a blade sign sticking out over the walkway on some bays
            if r.f() < 0.4 {
                let g = board(geom::plane(1.5, 0.46), shop);
                let t = fr.place() * geom::at(s * (HW - 0.95), 4.12, 0.3);
                h.signs.add(&g, t, [1.0; 4]);
            }
            // the fluorescent tube under the eave
            bx(
                &mut h.roof_lamps,
                fr,
                0.09,
                0.05,
                len * 0.7,
                s * (HW - 0.85),
                3.28,
                len / 2.0,
                0xf4fbff,
                0.0,
            );
            // the stall out front on every other bay: counter, its goods, two stools
            if i % 2 == 0 {
                let a = s * (HW - 1.15);
                let counter = [0xb9bec2, 0xa8b0b6, 0xc2b48a][(r.f() * 3.0) as usize % 3];
                bx(
                    &mut h.base,
                    fr,
                    0.86,
                    0.88,
                    2.6,
                    a,
                    0.44,
                    len / 2.0,
                    counter,
                    0.0,
                );
                bx(
                    &mut h.base,
                    fr,
                    0.96,
                    0.05,
                    2.76,
                    a,
                    0.91,
                    len / 2.0,
                    0x8e9498,
                    0.0,
                );
                for k in 0..7 {
                    let c = [0xc8501a, 0xd8a020, 0x8a2f1a, 0x5a8a2a, 0xe8dcc0, 0xb33a14]
                        [(r.f() * 6.0) as usize % 6];
                    let x = a + (r.f() - 0.5) * 0.6;
                    let t = fr.place() * geom::at(x, 0.98, len / 2.0 - 1.05 + k as f32 * 0.35);
                    h.base.add(&cylinder(0.09, 0.07, 0.09, 6), t, hex(c));
                }
                for l in [len / 2.0 - 0.7, len / 2.0 + 0.7] {
                    let t = fr.place() * geom::at(a - s * 0.86, 0.21, l);
                    h.base.add(&cylinder(0.16, 0.16, 0.42, 6), t, hex(0xc8281c));
                }
                let (c0, c1) = (fr.at(a, len / 2.0 - 1.3), fr.at(a, len / 2.0 + 1.3));
                let o = fr.n * 0.44;
                h.segs.push((c0 - o, c1 - o));
                h.segs.push((c0 + o, c1 + o));
                let food = FOOD[(r.f() * FOOD.len() as f32) as usize % FOOD.len()];
                h.conts.push(HuaxiCont {
                    id: format!("hx{i}_{}", if s > 0.0 { 1 } else { 0 }),
                    p: fr.at(a - s * 0.95, len / 2.0),
                    label_zh: STALLS[shop].0,
                    label_en: STALLS[shop].1,
                    items: food,
                });
            }
        }
        // red lanterns down the middle
        if i % 2 == 1 {
            let t = fr.place() * geom::at(0.0, 5.2, len / 2.0);
            h.roof_lamps.add(&sphere(0.28, 8, 5), t, hex(0xe0301c));
        }
    }
    // ---- the gate at each end: red pillars, gold beams, the lit plaque, a tiered roof
    let ends: Vec<Frame> = match (f.first(), f.last()) {
        (Some(a), Some(b)) if f.len() > 1 => vec![*a, *b],
        _ => Vec::new(),
    };
    for fr in &ends {
        for s in [-1.0_f32, 1.0] {
            let t = fr.place() * geom::at(s * (HW + 0.5), 3.6, 0.0);
            if fr.near(s) {
                &mut h.near
            } else {
                &mut h.walls
            }
            .add(&cylinder(0.42, 0.46, 7.2, 10), t, hex(0xb3201a));
            bx(
                &mut h.base,
                fr,
                1.3,
                0.7,
                1.3,
                s * (HW + 0.5),
                0.35,
                0.0,
                0x6f6c66,
                0.0,
            );
            h.segs
                .push((fr.at(s * (HW + 0.9), -0.5), fr.at(s * (HW + 0.1), 0.5)));
        }
        let span = HW * 2.0 + 2.4;
        bx(
            &mut h.roof,
            fr,
            span,
            0.5,
            0.6,
            0.0,
            6.05,
            0.0,
            0xc2281c,
            0.0,
        );
        bx(
            &mut h.roof,
            fr,
            span,
            0.13,
            0.66,
            0.0,
            5.72,
            0.0,
            0xd8a93a,
            0.0,
        );
        bx(
            &mut h.roof,
            fr,
            span,
            0.13,
            0.66,
            0.0,
            6.36,
            0.0,
            0xd8a93a,
            0.0,
        );
        bx(&mut h.roof, fr, 6.4, 3.3, 0.3, 0.0, 8.0, 0.0, 0xc2281c, 0.0);
        for side in [-1.0_f32, 1.0] {
            let g = geom::plane(6.0, 1.46).map_uv(|[u, v], _| [u, 1.0 - v * 0.5]);
            let turn = if side < 0.0 { PI } else { 0.0 };
            let t = fr.place() * geom::at(0.0, 7.55, side * 0.18) * Mat4::from_rotation_y(turn);
            h.signs.add(&g, t, [1.0; 4]);
        }
        // the temple's hall roof makes its ridge along local x: across the street
        let mut roofs = vec![super::temple::hall_roof_parts(
            0.0, 0.0, 9.0, 2.4, 9.55, 1.15, 0.85, true,
        )];
        for s in [-1.0_f32, 1.0] {
            roofs.push(super::temple::hall_roof_parts(
                s * (HW + 0.9),
                0.0,
                5.4,
                2.8,
                6.5,
                0.85,
                0.6,
                false,
            ));
        }
        for (tiles, trim) in roofs {
            h.tiles.add(&tiles, fr.place(), [1.0; 4]);
            h.roof.add(&trim, fr.place(), [1.0; 4]);
        }
        for a in [-3.2, -1.1, 1.1, 3.2] {
            let t = fr.place() * geom::at(a, 5.3, 0.0);
            h.roof_lamps.add(&sphere(0.24, 8, 5), t, hex(0xe0301c));
        }
    }
    outbreak_market(&mut h, &fronts);
    h
}

/// 華西街 a few days into the outbreak: the market shut in the middle of an
/// evening. Stools knocked over and lanterns down on the walkway, notes left on
/// the stalls, shops sprayed 已搜 under their windows, and stall carts pushed
/// across both sides of the 廣州街 gate under a 夜市暫停營業 banner, the middle
/// left open. Walking in cuts everything above 1.5 m (as the Web does), so all
/// of it sits low. It draws from its own stream: the Web's layout keeps every draw.
fn outbreak_market(h: &mut Huaxi, fronts: &[(usize, f32)]) {
    use super::landmarks::{
        PAINT_LEAVE_ONE, PAINT_MARKET_CLOSED, PAINT_QUIET, PAINT_SEARCHED, painted,
    };
    let f = h.frames.clone();
    if f.len() < 4 {
        return;
    }
    let mut r = Stream(0x2026_1204);
    let l = BAY / 2.0;
    // a board facing the walkway from side `s` (as the fascia boards turn)
    let facing = |s: f32| Mat4::from_rotation_y(if s > 0.0 { -PI / 2.0 } else { PI / 2.0 });
    let stalls: Vec<(usize, f32)> = h
        .conts
        .iter()
        .filter_map(|c| {
            let (i, side) = c.id.strip_prefix("hx")?.split_once('_')?;
            Some((i.parse().ok()?, if side == "1" { 1.0 } else { -1.0 }))
        })
        .collect();
    for (k, &(i, s)) in stalls.iter().enumerate() {
        let fr = f[i];
        let a = s * (HW - 1.15);
        // a stool on its side out on the walkway
        if r.f() < 0.45 {
            let t = fr.place()
                * geom::at(a - s * (1.35 + r.f() * 0.5), 0.16, l + (r.f() - 0.5) * 1.6)
                * Mat4::from_rotation_y(r.f() * PI)
                * Mat4::from_rotation_z(PI / 2.0);
            h.base.add(&cylinder(0.16, 0.16, 0.42, 6), t, hex(0xc8281c));
        }
        // 小聲！牠們聽得到 propped on the counter, or 每攤留一份 taped to its front
        if k % 6 == 1 {
            let t = fr.place()
                * geom::at(a - s * 0.3, 1.09, l + 0.75)
                * facing(s)
                * Mat4::from_rotation_x(-0.14);
            h.base.add(
                &cuboid(0.58, 0.3, 0.01),
                t * geom::at(0.0, 0.0, -0.008),
                hex(0xa8865a),
            );
            h.paint.add(&painted(PAINT_QUIET, 0.56, 0.28), t, [1.0; 4]);
        } else if k % 6 == 4 {
            let t = fr.place()
                * geom::at(a - s * 0.445, 0.6, l + (r.f() - 0.5) * 1.2)
                * facing(s)
                * Mat4::from_rotation_z((r.f() - 0.5) * 0.12);
            h.paint
                .add(&painted(PAINT_LEAVE_ONE, 0.5, 0.25), t, [1.0; 4]);
        }
    }
    // 已搜 ╳ sprayed under the windows of shops with no stall in front
    for &(i, s) in fronts {
        if i % 2 == 1 && r.f() < 0.35 {
            let t = fr_at(&f[i], s * (HW - 0.13), 0.48, l + (r.f() - 0.5) * 0.6) * facing(s);
            h.paint
                .add(&painted(PAINT_SEARCHED, 1.1, 0.55), t, [1.0; 4]);
        }
    }
    // red lanterns down on the walkway
    for _ in 0..4 {
        let fr = f[1 + (r.f() * (f.len() - 3) as f32) as usize];
        let side = if r.f() < 0.5 { -1.0 } else { 1.0 };
        let p = fr_at(&fr, side * (0.4 + r.f() * 1.2), 0.25, r.f() * BAY);
        h.base.add(&sphere(0.28, 8, 5), p, hex(0x9e2416));
        h.base.add(
            &cylinder(0.1, 0.1, 0.06, 8),
            p * Mat4::from_rotation_z(1.2) * geom::at(0.0, 0.27, 0.0),
            hex(0xc89a30),
        );
    }
    // the 廣州街 gate: stall carts across both sides, the middle open
    let gate = f[f.len() - 1];
    for s in [-1.0_f32, 1.0] {
        let (a0, a1) = (s * 1.7, s * (HW - 0.1));
        let mid = (a0 + a1) / 2.0;
        bx(
            &mut h.base,
            &gate,
            1.25,
            0.8,
            0.75,
            mid - s * 0.6,
            0.55,
            -0.9,
            0xb9bec2,
            0.0,
        );
        bx(
            &mut h.base,
            &gate,
            1.33,
            0.05,
            0.83,
            mid - s * 0.6,
            0.97,
            -0.9,
            0x8e9498,
            0.0,
        );
        for (da, dl) in [(-0.5, -0.28), (0.5, -0.28), (-0.5, 0.28), (0.5, 0.28)] {
            let t =
                fr_at(&gate, mid - s * 0.6 + da, 0.12, -0.9 + dl) * Mat4::from_rotation_z(PI / 2.0);
            h.base.add(&cylinder(0.12, 0.12, 0.06, 8), t, hex(0x2a2a2a));
        }
        // another cart on its side, and a folding table top leant on them
        bx(
            &mut h.base,
            &gate,
            1.2,
            0.75,
            0.85,
            mid + s * 0.65,
            0.43,
            -0.95,
            0xa8b0b6,
            s * 0.08,
        );
        let lean = fr_at(&gate, mid, 0.37, -0.3) * Mat4::from_rotation_x(-0.25);
        h.base.add(&cuboid(1.5, 0.75, 0.04), lean, hex(0xd6d0c4));
        // 夜市暫停營業 draped over the one on the east side, facing 廣州街
        if s > 0.0 {
            h.paint.add(
                &painted(PAINT_MARKET_CLOSED, 1.6, 0.8),
                lean * geom::at(0.0, 0.12, 0.03),
                [1.0; 4],
            );
        }
        // red stools stacked on the far end
        for k in 0..3 {
            let t = fr_at(&gate, a1 - s * 0.35, 0.21 + k as f32 * 0.3, -1.55);
            h.base.add(&cylinder(0.16, 0.16, 0.42, 6), t, hex(0xc8281c));
        }
        h.segs.push((gate.at(a0, -0.9), gate.at(a1, -0.9)));
        h.segs.push((gate.at(a0, -1.35), gate.at(a0, -0.45)));
    }
}

/// The world transform of a local point (`a` across, `y`, `l` along) on `f`.
fn fr_at(f: &Frame, a: f32, y: f32, l: f32) -> Mat4 {
    f.place() * geom::at(a, y, l)
}

/// The night market planned once from the world (its street and the roads meeting it).
pub fn plan() -> &'static Option<Huaxi> {
    static PLAN: OnceLock<Option<Huaxi>> = OnceLock::new();
    PLAN.get_or_init(|| {
        let w = super::world();
        let road = street(w)?;
        let others: Vec<&super::data::Road> = w
            .roads
            .iter()
            .filter(|q| !(q.name == "華西街" && q.t == "pedestrian"))
            .collect();
        Some(build(&road, |c| {
            others.iter().any(|q| {
                q.p.iter()
                    .any(|p| (p.x - c.x).abs() < 5.0 && (p.y - c.y).abs() < 5.0)
            })
        }))
    })
}

/// On the covered walkway between the shopfronts (the street objects planned
/// there are not drawn and do not collide; the roof keeps the rain off).
pub fn on_walkway(p: Vec2) -> bool {
    let Some(h) = plan() else {
        return false;
    };
    h.bounds.contains(p)
        && h.frames
            .windows(2)
            .any(|ab| seg_dist(p, ab[0].p, ab[1].p) < HW + 0.2)
}

/// On the covered street or under its gates (`covers`): the cut is on.
fn covers(h: &Huaxi, p: Vec2) -> bool {
    h.bounds.inflate(2.2).contains(p) && h.frames.iter().any(|f| f.p.distance(p) < HW + 2.6)
}

/// Near the night market (navigation reads its colliders only here).
pub fn near(p: Vec2, r: f32) -> bool {
    plan()
        .as_ref()
        .is_some_and(|h| h.bounds.inflate(3.0 + r).contains(p))
}

/// The segment `p`–`q` may pass the night market.
pub fn near_line(p: Vec2, q: Vec2) -> bool {
    plan().as_ref().is_some_and(|h| {
        let b = h.bounds.inflate(3.0);
        let s = Rect::from_corners(p, q);
        !b.intersect(s).is_empty() || b.contains(p)
    })
}

/// Length along the street of one cut section (four bays).
const SECTION: f32 = 4.0 * BAY;
/// The gates' roofs top out below this (the hides test's ceiling).
const TOP: f32 = 11.5;
/// Standing behind the arcade cuts it this far either side of where the line to
/// the camera crosses it (the Web cuts a cylinder round that line).
const BEHIND: f32 = 9.0;

impl Huaxi {
    /// How many cut sections the street has.
    fn sections(&self) -> usize {
        (((self.cut.ub.hi.x - self.cut.ub.lo.x) / SECTION).ceil() as usize).max(1)
    }

    /// The cut section of a ground point.
    fn section(&self, p: Vec2) -> usize {
        let u = self.cut.local(p).x - self.cut.ub.lo.x;
        ((u / SECTION).floor().max(0.0) as usize).min(self.sections() - 1)
    }

    /// The sections cut away for a player at `p`: all of them on the covered
    /// street, the ones round the line to the camera when the arcade hides the
    /// player, none otherwise.
    pub fn cut_sections(&self, p: Vec2) -> Option<(usize, usize)> {
        if covers(self, p) {
            return Some((0, self.sections() - 1));
        }
        let l = self.cut.hides(p, TOP)?;
        let at = |u: f32| self.section(self.cut.o + self.cut.u * u);
        Some((at(l.x - BEHIND), at(l.x + BEHIND)))
    }
}

/// Everything that can be searched, with fixed food.
pub fn containers() -> Vec<HuaxiCont> {
    plan().as_ref().map_or_else(Vec::new, |h| h.conts.clone())
}

/// The food of a 華西街 stall (it does not reroll).
pub fn fixed_loot(id: &str) -> Option<&'static [(&'static str, u32)]> {
    if !id.starts_with("hx") {
        return None;
    }
    plan()
        .as_ref()?
        .conts
        .iter()
        .find(|c| c.id == id)
        .map(|c| c.items)
}

/// First collider id of the night market (temple 0x4_…, landmarks 0x5_…).
const COLLIDER_ID: u64 = 0x6_0000_0000;

/// Columns, shopfront walls, counters and gate pillars as thin solid colliders
/// (`Obstacles` group 7).
pub fn colliders() -> Vec<DynamicCollider> {
    let Some(h) = plan() else {
        return Vec::new();
    };
    h.segs
        .iter()
        .filter(|(a, b)| a.distance(*b) > 1e-3)
        .enumerate()
        .map(|(i, (a, b))| {
            let d = (*b - *a).normalize();
            let n = Vec2::new(-d.y, d.x) * 0.03;
            DynamicCollider {
                id: COLLIDER_ID + i as u64,
                corners: [*a - n, *b - n, *b + n, *a + n],
                height: 12.0,
            }
        })
        .collect()
}

// ------------------------------------------------------------------------- runtime

/// A piece of the arcade in cut section `section`: whole, or its cut twin.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct HuaxiPiece {
    pub section: usize,
    pub cut: bool,
}

/// `m`'s triangles sorted into `pieces` by `key` of their centre.
fn split_into(pieces: &mut [MeshBuf], m: &MeshBuf, key: impl Fn(Vec3) -> usize) {
    let mut seen = vec![vec![u32::MAX; m.pos.len()]; pieces.len()];
    for t in m.idx.as_chunks::<3>().0 {
        let c = t
            .iter()
            .map(|&i| Vec3::from(m.pos[i as usize]))
            .sum::<Vec3>()
            / 3.0;
        let k = key(c).min(pieces.len() - 1);
        let piece = &mut pieces[k];
        for &i in t {
            let i = i as usize;
            if seen[k][i] == u32::MAX {
                seen[k][i] = piece.pos.len() as u32;
                piece.pos.push(m.pos[i]);
                piece.nrm.push(m.nrm[i]);
                piece.uv.push(m.uv[i]);
                piece.col.push(m.col[i]);
            }
            piece.idx.push(seen[k][i]);
        }
    }
}

/// The materials that light up at night.
#[derive(Resource)]
struct HuaxiArt {
    signs: Handle<StandardMaterial>,
    lamps: Handle<StandardMaterial>,
    floor: Handle<StandardMaterial>,
}

/// `floorTex`: pale tiles with a dark diamond, worn.
fn floor_image() -> Image {
    const S: usize = 128;
    let mut px = vec![0u8; S * S * 4];
    let mut r = Stream(0x00f1_0012);
    for y in 0..S {
        for x in 0..S {
            let i = (y * S + x) * 4;
            let inside = (x as f32 - 64.0).abs() + (y as f32 - 64.0).abs() <= 38.0;
            let edge = x < 1 || y < 1 || x >= S - 1 || y >= S - 1;
            let c: [u8; 3] = if edge {
                [0x6b, 0x60, 0x50]
            } else if inside {
                [0x6f, 0x5a, 0x4a]
            } else {
                [0xb9, 0xac, 0x96]
            };
            px[i..i + 4].copy_from_slice(&[c[0], c[1], c[2], 0xff]);
        }
    }
    for _ in 0..260 {
        let (x0, y0) = ((r.f() * 128.0) as usize, (r.f() * 128.0) as usize);
        let (w, hgt) = (1 + (r.f() * 9.0) as usize, 1 + (r.f() * 5.0) as usize);
        let dark = r.f() < 0.5;
        let a = r.f() * 0.12;
        let tone = if dark {
            [20.0, 16.0, 10.0]
        } else {
            [240.0, 230.0, 210.0]
        };
        for y in y0..(y0 + hgt).min(S) {
            for x in x0..(x0 + w).min(S) {
                let i = (y * S + x) * 4;
                for k in 0..3 {
                    let v = px[i + k] as f32;
                    px[i + k] = (v + (tone[k] - v) * a).round() as u8;
                }
            }
        }
    }
    repeat_image(px, S as u32)
}

fn repeat_image(px: Vec<u8>, size: u32) -> Image {
    let mut img = Image::new(
        bevy::render::render_resource::Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: 1,
        },
        bevy::render::render_resource::TextureDimension::D2,
        px,
        bevy::render::render_resource::TextureFormat::Rgba8UnormSrgb,
        bevy::asset::RenderAssetUsages::RENDER_WORLD,
    );
    img.sampler = bevy::image::ImageSampler::Descriptor(bevy::image::ImageSamplerDescriptor {
        address_mode_u: bevy::image::ImageAddressMode::Repeat,
        address_mode_v: bevy::image::ImageAddressMode::Repeat,
        ..bevy::image::ImageSamplerDescriptor::linear()
    });
    img
}

pub struct HuaxiPlugin;

impl Plugin for HuaxiPlugin {
    fn build(&self, app: &mut App) {
        let stage = crate::boot::stage(app, crate::boot::BootStage::Landmarks);
        app.add_systems(stage, spawn_huaxi).add_systems(
            PostUpdate,
            (cut_huaxi, light_huaxi).run_if(crate::boot::done),
        );
    }
}

fn spawn_huaxi(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
) {
    let Some(h) = plan() else {
        return;
    };
    let steel = materials.add(StandardMaterial {
        perceptual_roughness: 0.72,
        metallic: 0.15,
        double_sided: true,
        cull_mode: None,
        ..default()
    });
    let atlas = images.add(super::textures::embedded(include_bytes!(
        "../../../assets/textures/huaxi_signs.png"
    )));
    let signs = materials.add(StandardMaterial {
        base_color_texture: Some(atlas.clone()),
        emissive: LinearRgba::rgb(0.15, 0.15, 0.15) * ACES_INPUT,
        emissive_texture: Some(atlas),
        perceptual_roughness: 0.6,
        double_sided: true,
        cull_mode: None,
        ..default()
    });
    // unlit, so the lanterns keep their red (`MeshBasicMaterial` with vertex colours)
    let lamps = materials.add(StandardMaterial {
        base_color: Color::from(LinearRgba::rgb(0.5, 0.5, 0.5) * ACES_INPUT),
        unlit: true,
        ..default()
    });
    let glass = materials.add(StandardMaterial {
        base_color: Color::srgba_u8(0xd6, 0xe8, 0xee, 112),
        alpha_mode: AlphaMode::Blend,
        perceptual_roughness: 0.12,
        metallic: 0.1,
        double_sided: true,
        cull_mode: None,
        ..default()
    });
    let floor_tex = images.add(floor_image());
    let floor = materials.add(StandardMaterial {
        base_color_texture: Some(floor_tex.clone()),
        emissive: LinearRgba::BLACK,
        emissive_texture: Some(floor_tex),
        perceptual_roughness: 0.82,
        ..default()
    });
    let tile_px = super::temple::tile_image();
    let tiles = materials.add(StandardMaterial {
        base_color: Color::srgb_u8(0xf0, 0x8a, 0x6a),
        base_color_texture: Some(images.add(repeat_image(tile_px, 128))),
        perceptual_roughness: 0.42,
        double_sided: true,
        cull_mode: None,
        ..default()
    });
    // the Web cuts its steel, lamps, glass and gate tiles; the boards and the
    // floor stay. Each cut material is split into sections along the street, so
    // standing behind the arcade can cut just the part that hides you.
    let n = h.sections();
    let paint = super::landmarks::paint_material(&mut images, &mut materials);
    let cut_parts: [(&[&MeshBuf], &Handle<StandardMaterial>); 5] = [
        (&[&h.walls, &h.near, &h.roof, &h.base], &steel),
        (&[&h.wall_lamps, &h.near_lamps, &h.roof_lamps], &lamps),
        (&[&h.glass], &glass),
        (&[&h.tiles], &tiles),
        (&[&h.paint], &paint),
    ];
    for (bufs, material) in cut_parts {
        let mut pieces: Vec<MeshBuf> = (0..n).map(|_| MeshBuf::default()).collect();
        for m in bufs {
            split_into(&mut pieces, m, |c| h.section(Vec2::new(c.x, c.z)));
        }
        for (section, whole) in pieces.into_iter().enumerate() {
            if whole.is_empty() {
                continue;
            }
            let twin = h.cut.mesh(&whole);
            for (mesh, cut) in [(whole, false), (twin, true)] {
                if mesh.is_empty() {
                    continue;
                }
                // unshadowed, like the Web's merged meshes
                commands.spawn((
                    HuaxiPiece { section, cut },
                    Mesh3d(meshes.add(mesh.into_mesh())),
                    MeshMaterial3d(material.clone()),
                    Transform::default(),
                    if cut {
                        Visibility::Hidden
                    } else {
                        Visibility::default()
                    },
                    bevy::light::NotShadowCaster,
                ));
            }
        }
    }
    for (mesh, material) in [(&h.signs, &signs), (&h.floor, &floor)] {
        if mesh.is_empty() {
            continue;
        }
        let mut copy = MeshBuf::default();
        copy.add(mesh, Mat4::IDENTITY, [1.0; 4]);
        commands.spawn((
            Mesh3d(meshes.add(copy.into_mesh())),
            MeshMaterial3d(material.clone()),
            Transform::default(),
            Visibility::default(),
            bevy::light::NotShadowCaster,
        ));
    }
    commands.insert_resource(HuaxiArt {
        signs,
        lamps,
        floor,
    });
}

/// The Web's cut: on the covered street every section shows its cut twin;
/// behind the arcade only the sections round the line to the camera do.
fn cut_huaxi(
    player: Query<&Transform, With<crate::player::Player>>,
    mut pieces: Query<(&HuaxiPiece, &mut Visibility)>,
    mut last: Local<Option<Option<(usize, usize)>>>,
) {
    let (Ok(player), Some(h)) = (player.single(), plan()) else {
        return;
    };
    let range = h.cut_sections(player.translation.xz());
    if *last == Some(range) {
        return;
    }
    *last = Some(range);
    for (piece, mut vis) in &mut pieces {
        let on = range.is_some_and(|(a, b)| (a..=b).contains(&piece.section));
        vis.set_if_neq(if piece.cut == on {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
    }
}

/// three.js multiplies everything by 1 / 0.6 before its ACES curve. The camera's
/// exposure does that for lit surfaces only, so the market's glow and its unlit
/// lamps take the factor here. Without it the market at 21:00 was about half as
/// bright as the Web's (04d43 next to `v2416-huaxi-night.png`).
const ACES_INPUT: f32 = 1.0 / 0.6;

/// The tiles' glow at full night: the Web's 0.42 times `ACES_INPUT`, raised to 1.0
/// for the sky and street light the Web's tiles also catch at night, which the
/// floor here does not.
const FLOOR_GLOW: f32 = 1.0;

/// Lit while there is power, at night (`update(night × power)`).
fn light_huaxi(
    art: Option<Res<HuaxiArt>>,
    atmosphere: Option<Res<super::atmosphere::AtmosphereState>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut last: Local<Option<f32>>,
) {
    let (Some(art), Some(atmosphere)) = (art, atmosphere) else {
        return;
    };
    let night = if atmosphere.power {
        atmosphere.night
    } else {
        0.0
    };
    if *last == Some(night) {
        return;
    }
    *last = Some(night);
    if let Some(mut m) = materials.get_mut(&art.signs) {
        let k = (0.15 + night * 0.85) * ACES_INPUT;
        m.emissive = LinearRgba::rgb(k, k, k);
    }
    if let Some(mut m) = materials.get_mut(&art.lamps) {
        let k = (0.5 + night * 0.6) * ACES_INPUT;
        m.base_color = Color::linear_rgb(k, k, k);
    }
    if let Some(mut m) = materials.get_mut(&art.floor) {
        // the Web's warm white 0xfff2d8, in linear light
        let k = night * FLOOR_GLOW;
        m.emissive = LinearRgba::rgb(k, 0.888 * k, 0.686 * k);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_market_covers_the_pedestrian_street_with_stalls_and_gates() {
        let h = plan().as_ref().expect("華西街 is in the core map");
        assert!(h.frames.len() > 30, "about 184 m of street");
        assert!(h.conts.len() >= 10, "stalls to search");
        assert!(!h.glass.is_empty() && !h.tiles.is_empty() && !h.signs.is_empty());
        let w = super::super::world();
        let obstacles = super::super::Obstacles::new(w.clone());
        // the walkway down the middle stays open from gate to gate
        let (a, b) = (h.frames[1].p, h.frames[h.frames.len() - 2].p);
        assert!(!obstacles.blocked(a, 0.35) && !obstacles.blocked(b, 0.35));
        for f in &h.frames[1..h.frames.len() - 1] {
            assert!(on_walkway(f.p));
            assert!(!obstacles.blocked(f.p, 0.35), "walkway at {:?}", f.p);
        }
        // every stall can be reached and searched, with real food
        for c in &h.conts {
            assert!(!obstacles.blocked(c.p, 0.3), "{} is clear", c.id);
            assert!(w.live_bld_at(c.p).is_none());
            assert_eq!(fixed_loot(&c.id), Some(c.items));
            for (key, n) in c.items {
                assert!(crate::inventory::item(key).is_some(), "{key}");
                assert!(*n > 0);
            }
        }
        assert!(fixed_loot("hx999_0").is_none() && fixed_loot("lmk_b0").is_none());
        // the near row is on the camera side (+x +z); walking in cuts it and the roof
        assert!(!h.near.is_empty() && !h.walls.is_empty() && !h.near_lamps.is_empty());
        let centre = |m: &MeshBuf| {
            m.pos
                .iter()
                .fold(Vec2::ZERO, |a, p| a + Vec2::new(p[0], p[2]))
                / m.pos.len() as f32
        };
        let d = centre(&h.near) - centre(&h.walls);
        assert!(d.x + d.y > 0.0, "the near row faces the camera");
        let mid = &h.frames[h.frames.len() / 2];
        assert!(covers(h, mid.p) && covers(h, mid.at(HW + 2.0, 0.0)));
        assert!(!covers(h, mid.p + Vec2::splat(30.0)));
        // a shopfront wall stops a walker
        let wall = h.segs.iter().find(|(a, b)| a.distance(*b) > 3.0).unwrap();
        assert!(obstacles.blocked((wall.0 + wall.1) / 2.0, 0.3));
    }

    #[test]
    fn walking_in_cuts_the_street_as_the_web_does() {
        let h = plan().as_ref().expect("華西街 is in the core map");
        let n = h.sections();
        assert!(n >= 8, "{n} sections of four bays");
        let mid = h.frames[h.frames.len() / 2];
        // on the covered street the whole box is cut; on the camera's side, out
        // on the next street, nothing is
        assert_eq!(h.cut_sections(mid.p), Some((0, n - 1)));
        let toward_camera = if mid.near(1.0) { 1.0 } else { -1.0 };
        assert_eq!(
            h.cut_sections(mid.at(toward_camera * (HW + 8.0), 0.0)),
            None
        );
        // behind the arcade only the sections round the line to the camera
        let (a, b) = h
            .cut_sections(mid.at(-toward_camera * (HW + 3.0), 0.0))
            .expect("the arcade hides you from behind");
        assert!(
            b - a <= 2 && (a..=b).contains(&h.section(mid.p)),
            "{a}..{b}"
        );
        // the cut twin keeps nothing above 1.5 m in the box or over it
        let mut all = MeshBuf::default();
        for m in [
            &h.walls,
            &h.near,
            &h.roof,
            &h.glass,
            &h.tiles,
            &h.roof_lamps,
        ] {
            all.add(m, Mat4::IDENTITY, [1.0; 4]);
        }
        let twin = h.cut.mesh(&all);
        assert!(!twin.is_empty());
        let shrunk = TurnedCut {
            ub: super::super::walkin::Cut {
                lo: h.cut.ub.lo + 0.05,
                hi: h.cut.ub.hi - 0.05,
            },
            ..h.cut
        };
        for t in twin.idx.as_chunks::<3>().0 {
            let c = t
                .iter()
                .map(|&i| Vec3::from(twin.pos[i as usize]))
                .sum::<Vec3>()
                / 3.0;
            assert!(!(c.y > 1.55 && shrunk.cuts(c)), "{c:?} survived the cut");
        }
        // the gates' roofs stand past the box's ends and stay (as on the Web)
        assert!(twin.pos.iter().any(|p| p[1] > 9.0));
        // the outbreak's dressing all sits under the cut
        assert!(!h.paint.is_empty());
        assert!(h.paint.pos.iter().all(|p| p[1] < 1.5));
    }

    #[test]
    fn the_outbreak_leaves_the_market_open_gate_to_gate() {
        use crate::outbreak::nav::FlowField;
        let h = plan().as_ref().unwrap();
        let w = super::super::world();
        let obstacles = super::super::Obstacles::new(w.clone());
        // the carts close both sides of the 廣州街 gate, the middle stays open
        let gate = h.frames[h.frames.len() - 1];
        assert!(!obstacles.blocked(gate.at(0.0, -0.9), 0.35));
        assert!(obstacles.blocked(gate.at(3.0, -0.9), 0.3));
        assert!(obstacles.blocked(gate.at(-3.0, -0.9), 0.3));
        assert!(
            !obstacles.static_clear(gate.at(3.0, -0.9), 0.3),
            "navigation sees the carts"
        );
        // a horde on 廣州街 finds its way in through the gap and up the street
        let from = gate.at(0.0, 4.0);
        let to = h.frames[h.frames.len() - 6].p;
        assert!(obstacles.static_clear(from, 0.3));
        let field = FlowField::build(&obstacles, to, 40.0);
        let mut p = from;
        let mut arrived = false;
        for _ in 0..800 {
            if p.distance(to) < 1.5 {
                arrived = true;
                break;
            }
            let Some(dir) = field.direction(p, &obstacles) else {
                break;
            };
            p = obstacles.move_circle(p, p + dir * 0.5, 0.3);
        }
        assert!(arrived, "stuck walking in from 廣州街, reached {p:?}");
        // a shopfront wall is a wall to navigation too
        let wall = h.segs.iter().find(|(a, b)| a.distance(*b) > 3.0).unwrap();
        assert!(!obstacles.static_clear((wall.0 + wall.1) / 2.0, 0.3));
        assert!(!obstacles.los_static(
            wall.0.lerp(wall.1, 0.5) + (wall.1 - wall.0).perp().normalize() * 1.5,
            wall.0.lerp(wall.1, 0.5) - (wall.1 - wall.0).perp().normalize() * 1.5,
        ));
    }

    #[test]
    fn the_web_layout_replays_deterministically() {
        let road = street(super::super::world()).unwrap();
        let a = build(&road, |_| false);
        let b = build(&road, |_| false);
        let ids = |h: &Huaxi| {
            h.conts
                .iter()
                .map(|c| (c.id.clone(), c.label_zh))
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(&a), ids(&b));
        // frames every 4.5 m with the across vector to the right of the street
        let f = frames(&[Vec2::ZERO, Vec2::new(0.0, 10.0)], BAY);
        assert_eq!(f.len(), 3);
        assert_eq!(f[1].p, Vec2::new(0.0, 4.5));
        assert_eq!(f[0].n, Vec2::new(1.0, 0.0));
    }

    #[test]
    fn street_objects_on_the_walkway_are_hidden_and_the_roof_keeps_rain_off() {
        let w = super::super::world();
        let lamps = w.props.iter().filter(|p| on_walkway(p.p)).count();
        assert!(lamps > 0, "the street lamps of 華西街 are under the arcade");
        assert!(
            w.props
                .iter()
                .filter(|p| on_walkway(p.p))
                .all(|p| super::super::landmarks::hides(p.p))
        );
        let cols = colliders();
        assert!(
            cols.iter()
                .all(|c| c.id >= COLLIDER_ID && c.id < COLLIDER_ID + 0x1_0000_0000)
        );
        assert!(!cols.is_empty());
    }
}
