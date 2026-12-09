//! v24.17 two more landmarks to walk into (Web `src/map/landmarks.ts`, placed by
//! `src/map/district.ts`), built from photographs:
//!
//! - **西門紅樓**: an octagon of red brick banded with white stone, arched windows and a
//!   steep slate cap with dormers, joined to a long cross-shaped hall of craft stalls; a
//!   tea room under the octagon.
//! - **剝皮寮**: nine old shop-houses behind a brick arcade (亭仔腳), each a room of its
//!   own that opens to the lane behind. Shop names are invented or generic.
//!
//! Like the walk-in temple they are runtime overlays on the planned city: the core
//! buildings under them stay in [`WorldData`] unchanged and are listed in
//! [`WorldData::replaced`] (see [`replaced_ids`]); the street lamps, trees and wrecks
//! planned on their footprints are not drawn and do not collide ([`hides`]). Walls
//! become dynamic colliders (`Obstacles` group 6), and the infected's navigation
//! reads them. Walking in, or standing behind one from the camera's side, cuts away
//! everything above 1.5 m in it and in front of it, as the Web does
//! ([`super::walkin`]).
//!
//! In the outbreak the Red House is the Mutual Aid network's supply point (a
//! banner over the porch, donations sorted in the tea room, camp lanterns on the
//! tables), and 剝皮寮's row has boarded windows, a sign pointing to the temple
//! refuge and two upper rooms where someone still lights a lamp at night.
//!
//! Local coordinates follow the Web: origin at the landmark, +X east, +Z south.

use bevy::prelude::*;
use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, FRAC_PI_8, PI, TAU};

use super::collide::DynamicCollider;
use super::data::WorldData;
use super::walkin::Cut;
use crate::geom::{self, MeshBuf, cuboid, cylinder, cylinder_ex, hex, place, sphere, torus, trs};

const WHITE: u32 = 0xe6decb;
const STONE: u32 = 0x8f8b82;
const GLASS: u32 = 0x232a30;
const WOOD: u32 = 0x5a3320;
const FLOOR: u32 = 0xa5825e;
const SLATE: u32 = 0x4a4f55;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    RedHouse,
    Bopiliao,
}

/// One landmark: where it stands, what it clears, and where its roof is cut.
#[derive(Clone, Copy, Debug)]
pub struct Site {
    pub kind: Kind,
    pub origin: Vec2,
    /// Footprint `[x0, z0, x1, z1]` in local coordinates (`District.rects`).
    pub footprint: [f32; 4],
    /// Extra areas whose planned buildings are not placed (`District.squares`).
    pub squares: &'static [[f32; 4]],
    /// The cut box `[x0, x1, z0, z1]` (`walk.ub`): inside it the roof comes off.
    pub cut: [f32; 4],
    /// Its highest point (finial or ridge), for "it hides the player".
    pub top: f32,
}

impl Site {
    /// The cut box in world coordinates.
    pub const fn cut_box(&self) -> Cut {
        Cut::ub(self.origin, self.cut)
    }

    /// Centre and radius of a circle round everything it builds (walls,
    /// counters, pillars), for queries that skip the landmark when far away.
    pub fn bounds(&self) -> (Vec2, f32) {
        let f = self.footprint;
        let lo = Vec2::new(f[0], f[1]);
        let hi = Vec2::new(f[2], f[3]);
        (
            self.origin + (lo + hi) / 2.0,
            (hi - lo).length() / 2.0 + 1.0,
        )
    }
}

/// Web `ix.landmarks` (district index) with `rects`, `squares` and `walk.ub`.
pub const SITES: [Site; 2] = [
    Site {
        kind: Kind::RedHouse,
        origin: Vec2::new(353.0, -121.0),
        footprint: [-26.0, -12.0, 42.0, 12.0],
        squares: &[],
        cut: [-20.0, 42.5, -13.0, 13.0],
        top: 16.0,
    },
    Site {
        kind: Kind::Bopiliao,
        origin: Vec2::new(-160.0, 445.0),
        footprint: [-27.0, -5.0, 27.0, 5.0],
        // the street in front of the arcade and the lane behind the last units
        squares: &[[-20.0, 0.0, 12.0, 30.0], [20.0, -14.0, 34.0, -4.0]],
        cut: [-27.4, 27.4, -5.5, 5.6],
        top: 10.5,
    },
];

fn in_rect(l: Vec2, r: [f32; 4], grow: f32) -> bool {
    l.x > r[0] - grow && l.x < r[2] + grow && l.y > r[1] - grow && l.y < r[3] + grow
}

/// A planned core building whose centre lies on a landmark or its squares is not placed.
pub fn clears_building(c: Vec2) -> bool {
    SITES.iter().any(|s| {
        let l = c - s.origin;
        in_rect(l, s.footprint, 0.0) || s.squares.iter().any(|r| in_rect(l, *r, 0.0))
    })
}

/// No street lamp, tree or wreck inside a landmark (`District.keepOut`).
pub fn keep_out(p: Vec2) -> bool {
    SITES
        .iter()
        .any(|s| in_rect(p - s.origin, s.footprint, 1.2))
}

/// A planned street object (prop, wreck, ownerless cover) that a walk-in landmark,
/// the temple square or the 華西街 arcade has taken the place of.
pub fn hides(p: Vec2) -> bool {
    solid(p) || super::huaxi::on_walkway(p)
}

/// Inside a walk-in landmark's walls or on the temple square: nobody walks a
/// planned route through here (the 華西街 arcade is open to walk down).
fn solid(p: Vec2) -> bool {
    keep_out(p) || super::temple::keep_out(p)
}

/// Every planned building a walk-in landmark (the temple included) stands on, sorted.
/// Computed after all planning, so nothing planned can depend on it.
pub fn replaced_ids(w: &WorldData) -> Vec<u32> {
    let mut ids: Vec<u32> = w
        .blds
        .iter()
        .filter(|b| super::temple::clears_building(b.c) || clears_building(b.c))
        .map(|b| b.id)
        .collect();
    ids.sort_unstable();
    ids
}

/// Red House octagon centre and radius (local).
const OX: f32 = 30.0;
const R: f32 = 11.4;

/// Under a landmark's roof (`walk.roofAt`): no rain, and cover from the sky.
pub fn under_roof(p: Vec2) -> bool {
    SITES.iter().any(|s| {
        let l = p - s.origin;
        match s.kind {
            Kind::RedHouse => {
                Vec2::new(l.x - OX, l.y).length() < R
                    || (l.x.abs() <= 19.0 && l.y.abs() <= 8.0)
                    || (l.x.abs() <= 4.0 && l.y.abs() <= 12.0)
            }
            Kind::Bopiliao => l.x.abs() <= 27.0 && (-5.0..=5.0).contains(&l.y),
        }
    })
}

/// Inside a landmark's cut box (Web `landmarkCut`): everything above 1.5 m in
/// it, or in front of it toward the camera, is cut away.
pub fn inside(site: &Site, p: Vec2) -> bool {
    site.cut_box().contains(p)
}

/// The landmark stands between the iso camera and the player (the native
/// stand-in for the Web's occlusion cylinder, as at the temple).
pub fn hides_player(site: &Site, p: Vec2) -> bool {
    site.cut_box().hides(p, site.top)
}

/// Within `r` of a landmark's walls, counters or pillars (navigation skips
/// group 6 everywhere else).
pub fn near(p: Vec2, r: f32) -> bool {
    SITES.iter().any(|s| {
        let (c, reach) = s.bounds();
        p.distance(c) < reach + r
    })
}

/// The segment `p`–`q` passes a landmark.
pub fn near_line(p: Vec2, q: Vec2) -> bool {
    SITES.iter().any(|s| {
        let (c, reach) = s.bounds();
        super::data::seg_dist(c, p, q) < reach
    })
}

/// Nothing spawns here: inside a landmark's rooms (its footprint).
pub fn no_spawn(p: Vec2) -> bool {
    SITES
        .iter()
        .any(|s| in_rect(p - s.origin, s.footprint, 0.0))
}

/// A planned walking route (a patrol along a road) cut short before it would walk
/// into a landmark: it keeps its start, so the walker keeps its area.
pub fn clear_route(route: Vec<Vec2>) -> Vec<Vec2> {
    let Some(&first) = route.first() else {
        return route;
    };
    if solid(first) {
        return route;
    }
    let mut out = vec![first];
    for ab in route.windows(2) {
        let steps = (ab[0].distance(ab[1]) / 0.5).ceil().max(1.0) as usize;
        if (1..=steps).any(|k| solid(ab[0].lerp(ab[1], k as f32 / steps as f32))) {
            break;
        }
        out.push(ab[1]);
    }
    out
}

// --------------------------------------------------------------------- searchables

/// A searchable stall or shop (world position) with its fixed stock.
#[derive(Clone, Debug)]
pub struct LandCont {
    pub id: String,
    pub p: Vec2,
    pub label_zh: &'static str,
    pub label_en: &'static str,
    pub items: &'static [(&'static str, u32)],
}

const CRAFT: [&[(&str, u32)]; 6] = [
    &[("cloth", 2), ("tissue", 1)],
    &[("snack", 2), ("tea", 1)],
    &[("pineapple", 2), ("coffee", 1)],
    &[("battery", 1), ("cloth", 1)],
    &[("tissue", 2), ("milktea", 1)],
    &[("snack", 1), ("sport", 1), ("cig", 1)],
];
const TEA: &[(&str, u32)] = &[("tea", 2), ("coffee", 2), ("pineapple", 2), ("milktea", 1)];

/// 剝皮寮's shops: sign, English label, board and letter colours (the atlas), stock.
const OLD_SHOPS: [(&str, &str, &[(&str, u32)]); 9] = [
    (
        "中藥行",
        "Herbal medicine shop",
        &[("pill", 2), ("bandage", 1), ("tea", 1)],
    ),
    (
        "老旅社",
        "Old inn",
        &[("cloth", 2), ("water", 1), ("tissue", 2)],
    ),
    (
        "鹹粥",
        "Savoury congee",
        &[("bento", 1), ("cookedrice", 1), ("egg", 1)],
    ),
    (
        "柑仔店",
        "Corner store",
        &[("can", 1), ("noodle", 2), ("cig", 2), ("battery", 1)],
    ),
    ("碾米行", "Rice mill", &[("rawrice", 3), ("rice", 1)]),
    (
        "理髮廳",
        "Barber shop",
        &[("tissue", 2), ("cloth", 1), ("water", 1)],
    ),
    ("舊書店", "Old bookshop", &[("battery", 1), ("snack", 1)]),
    ("布行", "Fabric shop", &[("cloth", 3), ("bandage", 1)]),
    (
        "雜貨",
        "Sundries",
        &[("mantou", 2), ("water", 2), ("cig", 1)],
    ),
];

/// Red House stall positions (local), in the Web's order.
fn red_stalls() -> impl Iterator<Item = (usize, f32, f32)> {
    [-1.0_f32, 1.0]
        .into_iter()
        .flat_map(|s| {
            [-15.5_f32, -10.5, 10.5, 15.5]
                .into_iter()
                .map(move |x| (s, x))
        })
        .enumerate()
        .map(|(ci, (s, x))| (ci, x, s))
}

/// Everything that can be searched in the two landmarks, in world coordinates.
pub fn containers() -> Vec<LandCont> {
    let mut out = Vec::new();
    for site in &SITES {
        match site.kind {
            Kind::RedHouse => {
                for (ci, x, s) in red_stalls() {
                    out.push(LandCont {
                        id: format!("lmk_r{ci}"),
                        p: site.origin + Vec2::new(x, s * 6.3 - s * 1.2),
                        label_zh: "文創小店",
                        label_en: "Craft stall",
                        items: CRAFT[ci % CRAFT.len()],
                    });
                }
                out.push(LandCont {
                    id: "lmk_rt".into(),
                    p: site.origin + Vec2::new(OX + 3.1, 0.2),
                    label_zh: "紅樓茶坊",
                    label_en: "Red House tea room",
                    items: TEA,
                });
            }
            Kind::Bopiliao => {
                for (i, (zh, en, items)) in OLD_SHOPS.iter().enumerate() {
                    out.push(LandCont {
                        id: format!("lmk_b{i}"),
                        p: site.origin + Vec2::new(i as f32 * 6.0 - 24.0, -0.5),
                        label_zh: zh,
                        label_en: en,
                        items,
                    });
                }
            }
        }
    }
    out
}

/// The stock of a landmark stall or shop (it does not reroll).
pub fn fixed_loot(id: &str) -> Option<&'static [(&'static str, u32)]> {
    if id == "lmk_rt" {
        return Some(TEA);
    }
    if let Some(n) = id.strip_prefix("lmk_r") {
        let n: usize = n.parse().ok()?;
        return (n < 8).then(|| CRAFT[n % CRAFT.len()]);
    }
    if let Some(n) = id.strip_prefix("lmk_b") {
        let n: usize = n.parse().ok()?;
        return OLD_SHOPS.get(n).map(|s| s.2);
    }
    None
}

// ------------------------------------------------------------------------ geometry

/// The merged parts of one landmark, in local coordinates.
#[derive(Default)]
pub struct Parts {
    /// Brick-textured walls (vertex colour multiplies the texture).
    pub brick: MeshBuf,
    /// Bands, trim, floors, glass (vertex coloured).
    pub plain: MeshBuf,
    /// Slate roofs (textured).
    pub slate: MeshBuf,
    /// Counters, stalls and stock (vertex coloured).
    pub props: MeshBuf,
    /// Shop signs (atlas).
    pub signs: MeshBuf,
    /// Outbreak boards and banners, painted by hand (`outbreak_signs.png`).
    pub paint: MeshBuf,
    /// Camp lanterns (always lit; never cut).
    pub lamps: MeshBuf,
    /// Collision segments (local).
    pub segs: Vec<(Vec2, Vec2)>,
}

/// three `scaleUV`: the cloth of a box scaled so bricks keep one size on every wall.
fn scale_uv(mut g: MeshBuf, w: f32, h: f32, d: f32, m: f32) -> MeshBuf {
    let faces = [(d, h), (d, h), (w, d), (w, d), (w, h), (w, h)];
    for (f, (fu, fv)) in faces.iter().enumerate() {
        for i in 0..4 {
            let uv = &mut g.uv[f * 4 + i];
            *uv = [uv[0] * fu / m, uv[1] * fv / m];
        }
    }
    g
}

/// Flat-shaded triangles (three non-indexed geometry with `computeVertexNormals`).
fn triangles(pos: &[[f32; 3]], uv: &[[f32; 2]]) -> MeshBuf {
    let mut m = MeshBuf::default();
    for (t, tuv) in pos.chunks(3).zip(uv.chunks(3)) {
        let (a, b, c) = (Vec3::from(t[0]), Vec3::from(t[1]), Vec3::from(t[2]));
        let n: [f32; 3] = (b - a).cross(c - a).normalize_or_zero().into();
        for k in 0..3 {
            let i = m.pos.len() as u32;
            m.pos.push(t[k]);
            m.nrm.push(n);
            m.uv.push(tuv[k]);
            m.col.push([1.0; 4]);
            m.idx.push(i);
        }
    }
    m
}

/// three `CircleGeometry(r, seg, 0, PI)`: a half disc in XY facing +Z.
fn half_disc(r: f32, seg: usize) -> MeshBuf {
    let mut m = MeshBuf::default();
    let n = [0.0, 0.0, 1.0];
    m.pos.push([0.0; 3]);
    m.nrm.push(n);
    m.uv.push([0.5, 0.5]);
    m.col.push([1.0; 4]);
    for i in 0..=seg {
        let a = PI * i as f32 / seg as f32;
        let (x, y) = (a.cos() * r, a.sin() * r);
        m.pos.push([x, y, 0.0]);
        m.nrm.push(n);
        m.uv.push([(x / r + 1.0) / 2.0, (y / r + 1.0) / 2.0]);
        m.col.push([1.0; 4]);
    }
    for i in 1..=seg as u32 {
        m.idx.extend_from_slice(&[i, i + 1, 0]);
    }
    m
}

impl Parts {
    fn plain_box(&mut self, size: [f32; 3], at: [f32; 3], c: u32, ry: f32) {
        self.plain.add(
            &cuboid(size[0], size[1], size[2]),
            place(at[0], at[1], at[2], ry),
            hex(c),
        );
    }

    fn prop_box(&mut self, size: [f32; 3], at: [f32; 3], c: u32) {
        self.props.add(
            &cuboid(size[0], size[1], size[2]),
            geom::at(at[0], at[1], at[2]),
            hex(c),
        );
    }

    /// A brick box `w × h × d` placed by `t`, its cloth scaled to the brick size.
    fn brick_box(&mut self, w: f32, h: f32, d: f32, t: Mat4) {
        self.brick
            .add(&scale_uv(cuboid(w, h, d), w, h, d, 1.6), t, [1.0; 4]);
    }

    fn seg(&mut self, ax: f32, az: f32, bx: f32, bz: f32) {
        self.segs.push((Vec2::new(ax, az), Vec2::new(bx, bz)));
    }

    /// `brickRun`: a brick wall from a to b with its white bands, coping and stone base.
    fn brick_run(&mut self, ax: f32, az: f32, bx: f32, bz: f32, h: f32, bands: &[f32]) {
        let l = (bx - ax).hypot(bz - az);
        if l < 0.05 {
            return;
        }
        let ry = (-(bz - az)).atan2(bx - ax);
        let (mx, mz) = ((ax + bx) / 2.0, (az + bz) / 2.0);
        self.brick_box(l, h, 0.42, place(mx, h / 2.0, mz, ry));
        for &y in bands {
            if y < h {
                self.plain_box([l + 0.02, 0.24, 0.5], [mx, y, mz], WHITE, ry);
            }
        }
        self.plain_box([l + 0.04, 0.3, 0.56], [mx, h, mz], WHITE, ry);
        self.plain_box([l + 0.02, 0.5, 0.5], [mx, 0.25, mz], STONE, ry);
    }

    /// `archWindow`: dark glass, a white arch and a sill, on both faces of a wall.
    fn arch_window(&mut self, x: f32, z: f32, ry: f32, y: f32, w: f32, h: f32) {
        let (nx, nz) = (ry.sin() * 0.23, ry.cos() * 0.23);
        for s in [1.0_f32, -1.0] {
            let (px, pz) = (x + nx * s, z + nz * s);
            self.plain_box([w, h, 0.05], [px, y, pz], GLASS, ry);
            self.plain.add(
                &torus(w / 2.0, 0.09, 4, 10, PI),
                place(px, y + h / 2.0, pz, ry),
                hex(WHITE),
            );
            let cap_ry = if s > 0.0 { ry } else { ry + PI };
            self.plain.add(
                &half_disc(w / 2.0, 10),
                place(px + nx * s * 0.1, y + h / 2.0, pz + nz * s * 0.1, cap_ry),
                hex(GLASS),
            );
            self.plain_box(
                [w + 0.24, 0.1, 0.12],
                [px, y - h / 2.0 - 0.04, pz],
                WHITE,
                ry,
            );
        }
    }

    /// `gable`: a pitched slate roof with its ridge along x (along z with `rot`),
    /// a white ridge and brick end walls.
    #[allow(clippy::too_many_arguments)]
    fn gable(&mut self, x: f32, z: f32, w: f32, d: f32, y: f32, h: f32, rot: bool) {
        let (hw, hd) = (w / 2.0, d / 2.0);
        let pos = [
            [-hw, y, hd],
            [hw, y, hd],
            [hw, y + h, 0.0],
            [-hw, y, hd],
            [hw, y + h, 0.0],
            [-hw, y + h, 0.0],
            [hw, y, -hd],
            [-hw, y, -hd],
            [-hw, y + h, 0.0],
            [hw, y, -hd],
            [-hw, y + h, 0.0],
            [hw, y + h, 0.0],
        ];
        let slope = hd.hypot(h);
        let k = 1.0 / 2.2;
        let uv = [
            [0.0, 0.0],
            [w, 0.0],
            [w, slope],
            [0.0, 0.0],
            [w, slope],
            [0.0, slope],
        ]
        .map(|[u, v]| [u * k, v * k]);
        let uv12: Vec<[f32; 2]> = uv.iter().chain(uv.iter()).copied().collect();
        let turn = if rot {
            Mat4::from_rotation_y(FRAC_PI_2)
        } else {
            Mat4::IDENTITY
        };
        let t = geom::at(x, 0.0, z) * turn;
        self.slate.add(&triangles(&pos, &uv12), t, [1.0; 4]);
        let (rw, rd) = if rot { (0.2, w) } else { (w, 0.2) };
        self.plain_box([rw, 0.14, rd], [x, y + h + 0.04, z], WHITE, 0.0);
        for s in [-1.0_f32, 1.0] {
            let e = s * hw;
            let tri = triangles(
                &[[e, y, -hd + 0.4], [e, y, hd - 0.4], [e, y + h - 0.1, 0.0]],
                &[[0.0, 0.0], [d / 1.6, 0.0], [d / 3.2, h / 1.6]],
            );
            self.brick.add(&tri, t, [1.0; 4]);
        }
    }

    /// `signAt`: a sign from atlas cell `cell` (4 × 4 cells; row 0 at the top).
    #[allow(clippy::too_many_arguments)]
    fn sign(&mut self, cell: usize, w: f32, h: f32, x: f32, y: f32, z: f32, ry: f32) {
        let (col, row) = ((cell % 4) as f32, (cell / 4) as f32);
        let g = geom::plane(w, h).map_uv(|[u, v], _| [(col + u) / 4.0, (row + 1.0 - v) / 4.0]);
        self.signs.add(&g, place(x, y, z, ry), [1.0; 4]);
    }

    /// A hand-painted board or banner from [`PAINTED`] cell `cell`, placed by `t`.
    fn paint(&mut self, cell: usize, w: f32, h: f32, t: Mat4) {
        self.paint.add(&painted(cell, w, h), t, [1.0; 4]);
    }

    /// A plank `l` long nailed across a window, turned `a` about the wall's normal.
    #[allow(clippy::too_many_arguments)]
    fn plank(&mut self, l: f32, x: f32, y: f32, z: f32, a: f32, c: u32) {
        self.plain.add(
            &cuboid(l, 0.14, 0.05),
            geom::at(x, y, z) * Mat4::from_rotation_z(a),
            hex(c),
        );
    }

    /// A pile that stops you (its footprint as four segments).
    fn pile(&mut self, x: f32, z: f32, w: f32, d: f32) {
        let (hw, hd) = (w / 2.0, d / 2.0);
        self.seg(x - hw, z - hd, x + hw, z - hd);
        self.seg(x + hw, z - hd, x + hw, z + hd);
        self.seg(x + hw, z + hd, x - hw, z + hd);
        self.seg(x - hw, z + hd, x - hw, z - hd);
    }

    /// A battery camp lantern standing at `(x, y, z)` (its foot).
    fn lantern(&mut self, x: f32, y: f32, z: f32) {
        self.props.add(
            &cylinder(0.1, 0.11, 0.05, 8),
            geom::at(x, y + 0.025, z),
            hex(0x2a2e30),
        );
        self.lamps.add(
            &cylinder(0.08, 0.08, 0.2, 8),
            geom::at(x, y + 0.15, z),
            [1.0; 4],
        );
        self.props.add(
            &cylinder(0.04, 0.1, 0.06, 8),
            geom::at(x, y + 0.28, z),
            hex(0x2a2e30),
        );
    }
}

/// The hand-painted texts of the outbreak, cells of `assets/textures/outbreak_signs.png`
/// (`tools/generate_landmark_signs.py` reads them from here; two cells a row).
pub const PAINTED: [&str; 8] = [
    "萬華互助網\n物資站",
    "← 往龍山寺",
    "有人住 勿入",
    "每戶一份",
    "夜市暫停營業",
    "小聲！\n牠們聽得到",
    "已搜 ╳",
    "每攤留一份\n給後來的人",
];
const PAINT_MUTUAL_AID: usize = 0;
const PAINT_TO_TEMPLE: usize = 1;
const PAINT_OCCUPIED: usize = 2;
const PAINT_ONE_SHARE: usize = 3;
pub(crate) const PAINT_MARKET_CLOSED: usize = 4;
pub(crate) const PAINT_QUIET: usize = 5;
pub(crate) const PAINT_SEARCHED: usize = 6;
pub(crate) const PAINT_LEAVE_ONE: usize = 7;
const PAINT_ROWS: usize = PAINTED.len().div_ceil(2);

/// A `w × h` plane facing +z showing [`PAINTED`] cell `cell` (row 0 at the top).
pub(crate) fn painted(cell: usize, w: f32, h: f32) -> MeshBuf {
    let (col, row) = ((cell % 2) as f32, (cell / 2) as f32);
    let rows = PAINT_ROWS as f32;
    geom::plane(w, h).map_uv(|[u, v], _| [(col + u) / 2.0, (row + 1.0 - v) / rows])
}

/// The material of the hand-painted boards (`outbreak_signs.png`): paint on
/// cloth, plywood, cardboard, paper and a shutter, never lit.
pub(crate) fn paint_material(
    images: &mut Assets<Image>,
    materials: &mut Assets<StandardMaterial>,
) -> Handle<StandardMaterial> {
    materials.add(StandardMaterial {
        base_color_texture: Some(images.add(super::textures::embedded(include_bytes!(
            "../../../assets/textures/outbreak_signs.png"
        )))),
        perceptual_roughness: 0.85,
        double_sided: true,
        cull_mode: None,
        ..default()
    })
}

/// 剝皮寮 units whose shop windows are boarded up.
const BOARDED: [usize; 3] = [2, 5, 7];
/// 剝皮寮 units where someone still lives upstairs and lights a lamp at night.
const LIT: [usize; 2] = [2, 5];

/// The Red House as the Mutual Aid network's supply point: a banner under the
/// porch, a sign on the tea-room counter, donations sorted along the
/// octagon's north wall and camp lanterns on the counter and the tables.
fn outbreak_red_house(p: &mut Parts) {
    // the front porch: posts at x = OX + R cos(π/8) + 1.6, z = ±2.2
    let porch = OX + R * FRAC_PI_8.cos() + 1.77;
    p.paint(
        PAINT_MUTUAL_AID,
        4.0,
        1.0,
        place(porch, 2.45, 0.0, FRAC_PI_2),
    );
    p.plain_box([0.04, 0.04, 4.5], [porch, 2.97, 0.0], 0x6a6f75, 0.0);
    // the rationing notice on the counter, facing the door
    p.prop_box([0.04, 0.34, 0.64], [OX + 2.05, 1.25, 0.0], 0xa8865a);
    p.paint(
        PAINT_ONE_SHARE,
        0.6,
        0.3,
        place(OX + 2.075, 1.25, 0.0, FRAC_PI_2),
    );
    // rice sacks two high, a pallet of water jugs and cardboard boxes
    for (k, (dx, dz)) in [(-0.4, -0.25), (0.4, -0.25), (-0.4, 0.3), (0.4, 0.3)]
        .into_iter()
        .enumerate()
    {
        p.prop_box([0.72, 0.34, 0.5], [26.4 + dx, 0.17, -7.4 + dz], 0xd8c8a0);
        if k < 3 {
            p.prop_box([0.72, 0.34, 0.5], [26.4 + dx, 0.5, -7.4 + dz], 0xcbb98e);
        }
    }
    p.pile(26.4, -7.4, 1.6, 1.1);
    p.prop_box([1.3, 0.12, 1.0], [30.4, 0.06, -8.3], 0x8a6a48);
    for i in 0..4 {
        for j in 0..3 {
            let (x, z) = (29.95 + i as f32 * 0.3, -8.6 + j as f32 * 0.3);
            p.props.add(
                &cylinder(0.13, 0.14, 0.42, 8),
                geom::at(x, 0.33, z),
                hex(0x3f78a8),
            );
        }
    }
    p.pile(30.4, -8.3, 1.4, 1.1);
    for (dx, y, dz, c) in [
        (0.0, 0.23, 0.0, 0xa8865a),
        (0.62, 0.23, 0.05, 0x9a7a50),
        (0.3, 0.68, 0.02, 0xb4926a),
    ] {
        p.prop_box([0.6, 0.45, 0.5], [34.2 + dx, y, -6.9 + dz], c);
    }
    p.pile(34.5, -6.9, 1.3, 0.7);
    // camp lanterns on the counter and the display tables
    p.lantern(OX - 1.2, 1.08, -1.2);
    p.lantern(OX + 0.9, 1.08, 1.4);
    for x in [-10.0_f32, 10.0] {
        p.lantern(x + 1.35, 0.88, 0.42);
    }
}

/// 剝皮寮 a few days in: shop windows boarded up, the upper windows of the
/// one nobody lives in nailed shut, a notice between the lit windows of
/// another, and a board on the end pier pointing to the temple refuge.
fn outbreak_bopiliao(p: &mut Parts) {
    let (front, arc) = (2.4_f32, 5.0_f32);
    for i in BOARDED {
        let x = i as f32 * 6.0 - 24.0;
        for s in [-1.0_f32, 1.0] {
            let wx = x + s * 1.9;
            p.plank(1.5, wx, 1.35, front + 0.33, 0.12, 0x8a6a48);
            p.plank(1.5, wx, 1.85, front + 0.33, -0.1, 0x7a5a3a);
            p.plank(1.5, wx, 2.3, front + 0.33, 0.06, 0x8a6a48);
            // the shop windows are under the arcade, out of the camera's sight;
            // upstairs, on the street, the house nobody lights is nailed shut
            if !LIT.contains(&i) {
                let ux = x + s * 1.35;
                p.plank(1.3, ux, 5.05, arc + 0.31, -0.08 * s, 0x8a6a48);
                p.plank(1.3, ux, 5.55, arc + 0.31, 0.1 * s, 0x7a5a3a);
                p.plank(1.3, ux, 6.05, arc + 0.31, -0.05, 0x8a6a48);
            }
        }
    }
    // 有人住 勿入: cardboard hung between unit 5's lit windows, over the street
    // (above the white arch across the bay, which tops out at 5.5 m)
    let x5 = 5.0 * 6.0 - 24.0;
    p.plain_box([1.54, 0.79, 0.03], [x5, 6.1, arc + 0.235], 0xa8865a, 0.0);
    p.paint(PAINT_OCCUPIED, 1.5, 0.75, geom::at(x5, 6.1, arc + 0.252));
    // ← 往龍山寺: plywood leaning on the west pier, facing the street
    let lean = geom::at(-26.2, 0.55, 5.66) * Mat4::from_rotation_x(-0.16);
    p.props.add(&cuboid(1.3, 0.95, 0.03), lean, hex(0xb89a6a));
    p.paint(
        PAINT_TO_TEMPLE,
        1.24,
        0.89,
        lean * geom::at(0.0, 0.0, 0.017),
    );
    p.seg(-26.85, 5.7, -25.55, 5.7);
}

/// The upper arched windows of the [`LIT`] units, drawn with the city's
/// window glow (dim by day, lit at night while there is power).
pub fn lit_windows() -> MeshBuf {
    let mut out = MeshBuf::default();
    let arc = 5.0_f32;
    for i in LIT {
        let x = i as f32 * 6.0 - 24.0;
        for s in [-1.0_f32, 1.0] {
            // the glow material is unlit and tinted per pane, like the facades'
            out.add(
                &geom::plane(0.94, 1.5),
                geom::at(x + s * 1.35, 5.5, arc + 0.275),
                hex(0xffd9a0),
            );
        }
    }
    out
}

/// Sign atlas cells (`tools/generate_landmark_signs.py`).
const SIGN_RED_HOUSE: usize = 9;
const SIGN_CROSS_HALL: usize = 10;

/// 西門紅樓: octagon at +x, the hall along x behind it, cross arms in the middle.
pub fn build_red_house() -> Parts {
    let mut p = Parts::default();
    let oh = 8.2;
    let wall = |p: &mut Parts, a: (f32, f32), b: (f32, f32), h: f32, bands: &[f32]| {
        p.brick_run(a.0, a.1, b.0, b.1, h, bands);
        p.seg(a.0, a.1, b.0, b.1);
    };
    // floors
    p.plain.add(
        &cylinder(R, R, 0.1, 8),
        trs([OX, 0.04, 0.0], [0.0, FRAC_PI_8, 0.0], [1.0; 3]),
        hex(FLOOR),
    );
    p.plain_box([38.0, 0.1, 16.0], [0.0, 0.04, 0.0], FLOOR, 0.0);
    p.plain_box([8.0, 0.1, 24.0], [0.0, 0.04, 0.0], FLOOR, 0.0);
    // ---- the octagon: eight sides, doors on +x (the front) and -x (into the hall)
    let pt = |i: usize| {
        let a = FRAC_PI_8 + i as f32 * FRAC_PI_4;
        (OX + a.cos() * R, a.sin() * R)
    };
    let oct_bands = [1.1, 3.7, 6.4];
    for i in 0..8 {
        let (ax, az) = pt(i);
        let (bx, bz) = pt(i + 1);
        let (mx, mz) = ((ax + bx) / 2.0, (az + bz) / 2.0);
        let ry = (-(bz - az)).atan2(bx - ax);
        let front = mz.abs() < 1.0 && mx > OX;
        let back = mz.abs() < 1.0 && mx < OX;
        if front || back {
            // a door 3 m wide; the wall carries on over it
            let l = (bx - ax).hypot(bz - az);
            let (ux, uz) = ((bx - ax) / l, (bz - az) / l);
            let (d0, d1) = (l / 2.0 - 1.5, l / 2.0 + 1.5);
            wall(
                &mut p,
                (ax, az),
                (ax + ux * d0, az + uz * d0),
                oh,
                &oct_bands,
            );
            wall(
                &mut p,
                (ax + ux * d1, az + uz * d1),
                (bx, bz),
                oh,
                &oct_bands,
            );
            p.brick_box(
                3.0,
                oh - 3.0,
                0.42,
                place(mx, 3.0 + (oh - 3.0) / 2.0, mz, ry),
            );
            p.plain_box([3.04, 0.24, 0.5], [mx, 3.7, mz], WHITE, ry);
            p.plain_box([3.04, 0.24, 0.5], [mx, 6.4, mz], WHITE, ry);
            p.plain_box([3.04, 0.3, 0.56], [mx, oh, mz], WHITE, ry);
            p.arch_window(mx, mz, ry, 5.05, 1.2, 1.5);
            if front {
                // the porch over the front door, and the plaque
                p.plain_box([1.8, 0.18, 5.0], [mx + 0.8, 3.15, mz], 0x3a3f44, 0.0);
                for s in [-1.0_f32, 1.0] {
                    p.plain_box([0.2, 3.1, 0.2], [mx + 1.6, 1.55, mz + s * 2.2], WHITE, 0.0);
                }
                p.sign(SIGN_RED_HOUSE, 3.4, 1.05, mx + 0.27, 4.5, mz, FRAC_PI_2);
            }
        } else {
            wall(&mut p, (ax, az), (bx, bz), oh, &oct_bands);
            for k in 0..2 {
                let t = (k as f32 + 0.5) / 2.0;
                let (wx, wz) = (ax + (bx - ax) * t, az + (bz - az) * t);
                p.arch_window(wx, wz, ry, 2.2, 1.1, 1.6);
                p.arch_window(wx, wz, ry, 5.05, 1.1, 1.6);
            }
        }
    }
    // the steep slate cap with dormers, a little drum and a finial on top
    {
        let cap = cylinder_ex(R * 0.54, R * 1.04, 4.2, 8, true, 0.0, TAU)
            .map_uv(|[u, v], _| [u * 14.0, v * 3.0]);
        p.slate.add(
            &cap,
            trs([OX, oh + 2.15, 0.0], [0.0, FRAC_PI_8, 0.0], [1.0; 3]),
            [1.0; 4],
        );
        p.plain.add(
            &cylinder(R * 0.54, R * 0.54, 0.16, 8),
            trs([OX, oh + 4.3, 0.0], [0.0, FRAC_PI_8, 0.0], [1.0; 3]),
            hex(0x6a6f75),
        );
        let drum =
            cylinder_ex(R * 0.26, R * 0.3, 1.5, 8, true, 0.0, TAU).map_uv(|[u, v], _| [u * 8.0, v]);
        p.brick.add(
            &drum,
            trs([OX, oh + 5.1, 0.0], [0.0, FRAC_PI_8, 0.0], [1.0; 3]),
            [1.0; 4],
        );
        let top = cylinder(0.0, R * 0.34, 1.5, 8).map_uv(|[u, v], _| [u * 6.0, v * 1.5]);
        p.slate.add(
            &top,
            trs([OX, oh + 6.6, 0.0], [0.0, FRAC_PI_8, 0.0], [1.0; 3]),
            [1.0; 4],
        );
        p.plain.add(
            &sphere(0.18, 6, 4),
            geom::at(OX, oh + 7.45, 0.0),
            hex(0xc8a84a),
        );
        for i in 0..8 {
            let a = i as f32 * FRAC_PI_4;
            let (dx, dz) = (OX + a.cos() * R * 0.8, a.sin() * R * 0.8);
            let ry = a.cos().atan2(-a.sin()) + FRAC_PI_2;
            p.plain_box([1.5, 1.5, 0.9], [dx, oh + 1.5, dz], WHITE, ry);
            p.plain_box([1.0, 0.95, 0.94], [dx, oh + 1.45, dz], GLASS, ry);
            p.plain.add(
                &cylinder(0.0, 1.1, 0.7, 4),
                place(dx, oh + 2.55, dz, FRAC_PI_4 + ry),
                hex(SLATE),
            );
        }
    }
    // ---- the hall: long walls with doors in the arms and at the far end
    let hh = 6.2;
    let hall_bands = [1.1, 3.7];
    for (a, b) in [
        ((-19.0, -8.0), (-4.0, -8.0)),
        ((4.0, -8.0), (18.8, -8.0)),
        ((-19.0, 8.0), (-4.0, 8.0)),
        ((4.0, 8.0), (18.8, 8.0)),
        // the hall's end towards the octagon, either side of the door between them
        ((19.0, -8.0), (19.0, -4.2)),
        ((19.0, 4.2), (19.0, 8.0)),
        ((-19.0, -8.0), (-19.0, -1.6)),
        ((-19.0, 1.6), (-19.0, 8.0)),
    ] {
        wall(&mut p, a, b, hh, &hall_bands);
    }
    // the arms of the cross, each with a door at its end
    for s in [-1.0_f32, 1.0] {
        wall(&mut p, (-4.0, s * 8.0), (-4.0, s * 12.0), hh, &hall_bands);
        wall(&mut p, (4.0, s * 8.0), (4.0, s * 12.0), hh, &hall_bands);
        wall(&mut p, (-4.0, s * 12.0), (-1.5, s * 12.0), hh, &hall_bands);
        wall(&mut p, (1.5, s * 12.0), (4.0, s * 12.0), hh, &hall_bands);
        p.brick_box(
            3.0,
            hh - 2.9,
            0.42,
            geom::at(0.0, 2.9 + (hh - 2.9) / 2.0, s * 12.0),
        );
        p.plain_box([3.04, 0.3, 0.56], [0.0, hh, s * 12.0], WHITE, 0.0);
        p.plain_box([3.04, 0.24, 0.5], [0.0, 3.7, s * 12.0], WHITE, 0.0);
        for x in [-9.0, -14.5, 9.0, 14.5] {
            p.arch_window(x, s * 8.0, 0.0, 3.0, 1.3, 2.0);
        }
        let sign_ry = if s > 0.0 { 0.0 } else { PI };
        p.sign(SIGN_CROSS_HALL, 2.8, 0.85, 0.0, 4.7, s * 12.24, sign_ry);
    }
    // the end door
    p.brick_box(
        0.42,
        hh - 2.9,
        3.2,
        geom::at(-19.0, 2.9 + (hh - 2.9) / 2.0, 0.0),
    );
    p.plain_box([0.56, 0.3, 3.24], [-19.0, hh, 0.0], WHITE, 0.0);
    p.gable(0.0, 0.0, 38.8, 17.2, hh + 0.12, 3.4, false);
    p.gable(0.0, 0.0, 25.0, 8.8, hh + 0.14, 2.6, true);
    // ---- inside: craft stalls down both long walls, the tea room in the octagon
    let stock = [0xc8501a, 0x2f6f8a, 0xd8a020, 0x7a3f8a, 0x4a8a4a];
    for (ci, x, s) in red_stalls() {
        let z = s * 6.3;
        p.prop_box([3.2, 0.9, 1.3], [x, 0.45, z], 0x8a6a48);
        p.prop_box([3.34, 0.07, 1.42], [x, 0.93, z], 0xc8b490);
        for k in [-1_i32, 0, 1] {
            let c = stock[((ci as i32 + k + 5) % 5) as usize];
            p.prop_box([0.5, 0.26, 0.44], [x + k as f32 * 0.95, 1.1, z], c);
        }
        p.prop_box([3.2, 1.8, 0.14], [x, 1.8, s * 7.72], WOOD);
        p.seg(x - 1.6, z - 0.65, x + 1.6, z - 0.65);
        p.seg(x - 1.6, z + 0.65, x + 1.6, z + 0.65);
    }
    for x in [-13.0, -7.0, 7.0, 13.0] {
        for s in [-1.0_f32, 1.0] {
            p.plain.add(
                &cylinder(0.13, 0.17, hh, 8),
                geom::at(x, hh / 2.0, s * 3.1),
                hex(0x34383c),
            );
            p.seg(x - 0.17, s * 3.1, x + 0.17, s * 3.1);
        }
    }
    let table = [0xc8501a, 0xd8a020, 0x2f6f8a, 0x7a3f8a, 0x4a8a4a];
    for x in [-10.0_f32, 10.0] {
        p.prop_box([3.2, 0.82, 1.3], [x, 0.41, 0.0], 0x6a4a30);
        p.prop_box([3.32, 0.06, 1.42], [x, 0.85, 0.0], 0xc8b490);
        for (k, c) in table.iter().enumerate() {
            let k = k as f32;
            p.prop_box(
                [0.42, 0.2, 0.36],
                [x - 1.1 + k * 0.55, 0.98, (k % 2.0) * 0.5 - 0.25],
                *c,
            );
        }
        p.seg(x - 1.6, -0.65, x + 1.6, -0.65);
        p.seg(x - 1.6, 0.65, x + 1.6, 0.65);
    }
    // the tea room: a round counter with stools, facing the front door
    p.props.add(
        &cylinder(2.3, 2.3, 1.0, 8),
        geom::at(OX, 0.5, 0.0),
        hex(0x6a3f28),
    );
    p.props.add(
        &cylinder(2.45, 2.45, 0.08, 8),
        geom::at(OX, 1.04, 0.0),
        hex(0xc8b490),
    );
    for k in 0..8 {
        let a = k as f32 * FRAC_PI_4 + 0.4;
        p.props.add(
            &cylinder(0.2, 0.2, 0.5, 6),
            geom::at(OX + a.cos() * 3.0, 0.25, a.sin() * 3.0),
            hex(0x8a2f1a),
        );
    }
    for k in 0..8 {
        let a = k as f32 * FRAC_PI_4;
        let b = a + FRAC_PI_4;
        p.seg(
            OX + a.cos() * 2.3,
            a.sin() * 2.3,
            OX + b.cos() * 2.3,
            b.sin() * 2.3,
        );
    }
    p
}

/// 剝皮寮: nine shop-houses in a row; +z is the arcade on the street, -z the lane
/// behind; every unit is a room of its own.
pub fn build_bopiliao() -> Parts {
    let mut p = Parts::default();
    let (w, tall, front, back, arc) = (5.8_f32, 7.4_f32, 2.4_f32, -5.0_f32, 5.0_f32);
    // above the road the OSM data runs through this plot
    p.plain_box([54.4, 0.2, 10.4], [0.0, 0.02, 0.0], 0x8a8478, 0.0);
    for i in 0..9 {
        let x = i as f32 * 6.0 - 24.0;
        let (x0, x1) = (x - w / 2.0, x + w / 2.0);
        let taller = i % 3 == 1;
        let h = if taller { tall + 0.9 } else { tall };
        // party walls (the row is closed at both ends by the same walls)
        let upper = |p: &mut Parts, px: f32| {
            p.brick_box(
                0.42,
                h - 3.1,
                arc - front,
                geom::at(px, 3.1 + (h - 3.1) / 2.0, (arc + front) / 2.0),
            );
        };
        p.brick_run(x0, back, x0, front, h, &[3.9]);
        upper(&mut p, x0);
        p.seg(x0, back, x0, front);
        if i == 8 {
            p.brick_run(x1, back, x1, front, h, &[3.9]);
            upper(&mut p, x1);
            p.seg(x1, back, x1, front);
        }
        // the shop front, set back behind the arcade, with its door
        p.brick_run(x0, front, x - 0.9, front, 3.9, &[]);
        p.brick_run(x + 0.9, front, x1, front, 3.9, &[]);
        p.seg(x0, front, x - 0.9, front);
        p.seg(x + 0.9, front, x1, front);
        p.plain_box([1.8, 0.8, 0.44], [x, 3.5, front], WOOD, 0.0);
        p.plain_box([1.2, 1.3, 0.1], [x - 1.9, 1.8, front + 0.24], GLASS, 0.0);
        p.plain_box([1.2, 1.3, 0.1], [x + 1.9, 1.8, front + 0.24], GLASS, 0.0);
        // the arcade (亭仔腳): two brick piers and a round arch across the bay
        for s in [-1.0_f32, 1.0] {
            let px = x + s * (w / 2.0 - 0.34);
            p.brick_box(0.68, 3.1, 0.68, geom::at(px, 1.55, arc));
            p.plain_box([0.8, 0.14, 0.8], [px, 3.12, arc], WHITE, 0.0);
            p.seg(px - 0.34, arc, px + 0.34, arc);
        }
        p.plain.add(
            &torus(w / 2.0 - 0.68, 0.14, 4, 12, PI),
            geom::at(x, 3.15, arc + 0.2),
            hex(WHITE),
        );
        p.brick_box(w, h - 3.1, 0.42, geom::at(x, 3.1 + (h - 3.1) / 2.0, arc));
        p.plain_box([w + 0.02, 0.24, 0.5], [x, 3.95, arc], WHITE, 0.0);
        p.plain_box([w + 0.04, 0.34, 0.6], [x, h, arc], WHITE, 0.0);
        // upper-floor windows and the little pediment on the taller units
        p.arch_window(x - 1.35, arc, 0.0, 5.5, 1.0, 1.6);
        p.arch_window(x + 1.35, arc, 0.0, 5.5, 1.0, 1.6);
        if taller {
            p.plain.add(
                &cylinder(0.0, 1.5, 0.8, 3),
                trs([x, h + 0.52, arc], [0.0, 0.0, 0.0], [1.0, 1.0, 0.14]),
                hex(WHITE),
            );
        }
        p.sign(i, 2.7, 0.78, x, 3.5, front + 0.26, 0.0);
        // the back wall with a door to the lane
        p.brick_run(x0, back, x - 0.7, back, h, &[3.9]);
        p.brick_run(x + 0.7, back, x1, back, h, &[3.9]);
        p.seg(x0, back, x - 0.7, back);
        p.seg(x + 0.7, back, x1, back);
        p.brick_box(1.4, h - 2.5, 0.42, geom::at(x, 2.5 + (h - 2.5) / 2.0, back));
        // the first-floor ceiling and the roof
        p.plain_box(
            [w, 0.2, 7.4],
            [x, 3.95, (back + front) / 2.0],
            0x4a3a2c,
            0.0,
        );
        p.plain_box(
            [w, 0.16, arc - front],
            [x, 3.1, (arc + front) / 2.0],
            0xcfc4ac,
            0.0,
        );
        p.gable(x, 0.0, 10.8, w + 0.3, h - 0.5, 1.9, true);
        // ---- inside: a counter and shelves; each unit can be searched
        p.prop_box([3.0, 0.9, 0.7], [x, 0.45, -1.6], 0x6a4a30);
        p.prop_box([3.1, 0.06, 0.8], [x, 0.93, -1.6], 0xb89a70);
        for s in [-1.0_f32, 1.0] {
            p.prop_box([1.7, 2.3, 0.4], [x + s * 1.75, 1.15, -4.5], WOOD);
        }
        let shelf = [0xc8501a, 0xd8a020, 0x2f6f8a, 0xe8dcc0, 0x7a3f2a];
        for k in [0_usize, 1, 3, 4] {
            p.prop_box(
                [0.42, 0.34, 0.26],
                [
                    x - 1.9 + k as f32 * 0.95,
                    1.0 + (k % 2) as f32 * 0.72,
                    -4.25,
                ],
                shelf[k],
            );
        }
        p.seg(x - 1.5, -1.95, x + 1.5, -1.95);
        p.seg(x - 1.5, -1.25, x + 1.5, -1.25);
        p.seg(x - w / 2.0 + 0.05, -4.3, x - 0.9, -4.3);
        p.seg(x + 0.9, -4.3, x + w / 2.0 - 0.05, -4.3);
    }
    p
}

/// The parts of a landmark, local to its origin: the Web's building, then
/// what the outbreak has done to it.
pub fn build(site: &Site) -> Parts {
    match site.kind {
        Kind::RedHouse => {
            let mut p = build_red_house();
            outbreak_red_house(&mut p);
            p
        }
        Kind::Bopiliao => {
            let mut p = build_bopiliao();
            outbreak_bopiliao(&mut p);
            p
        }
    }
}

// ----------------------------------------------------------------------- colliders

/// First collider id of the landmarks (fortify 0x2_…, wreckage 0x3_…, temple 0x4_…).
const COLLIDER_ID: u64 = 0x5_0000_0000;
/// Walls stop everything: taller than any shot or eye line.
const WALL_HEIGHT: f32 = 12.0;

/// Every landmark's walls, counters and pillars as thin solid colliders in world
/// space, for `Obstacles` group 6 (the planned segments stay untouched).
pub fn colliders() -> Vec<DynamicCollider> {
    let mut out = Vec::new();
    for site in &SITES {
        for (a, b) in build(site).segs {
            let (a, b) = (site.origin + a, site.origin + b);
            if a.distance(b) < 1e-3 {
                continue;
            }
            let d = (b - a).normalize();
            let n = Vec2::new(-d.y, d.x) * 0.03;
            out.push(DynamicCollider {
                id: COLLIDER_ID + out.len() as u64,
                corners: [a - n, b - n, b + n, a + n],
                height: WALL_HEIGHT,
            });
        }
    }
    out
}

// ------------------------------------------------------------------------ textures

/// A small deterministic stream for the procedural textures.
struct Lcg(u32);
impl Lcg {
    fn f(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as f32 / (1u32 << 24) as f32
    }
}

fn texture(px: Vec<u8>, size: u32) -> Image {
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

fn fill(px: &mut [u8], size: usize, x0: i32, y0: i32, w: i32, h: i32, rgba: [f32; 4]) {
    for y in y0.max(0)..(y0 + h).min(size as i32) {
        for x in x0.max(0)..(x0 + w).min(size as i32) {
            let i = (y as usize * size + x as usize) * 4;
            for k in 0..3 {
                let v = px[i + k] as f32;
                px[i + k] = (v + (rgba[k] - v) * rgba[3]).round() as u8;
            }
        }
    }
}

/// `brickTex`: running-bond red brick on pale mortar, with soot.
pub fn brick_image() -> Image {
    const S: usize = 128;
    let mut px = [[0xb9_u8, 0xb0, 0xa0, 0xff]; S * S].concat();
    let mut r = Lcg(0x5eed_b41c);
    for row in 0..8 {
        for k in -1..4 {
            let x = k * 40 + if row % 2 == 1 { 20 } else { 0 };
            let v = 150.0 + r.f() * 40.0;
            fill(
                &mut px,
                S,
                x + 1,
                row * 16 + 1,
                38,
                14,
                [v, v * 0.42, v * 0.3, 1.0],
            );
        }
    }
    for _ in 0..200 {
        let (x, y) = ((r.f() * 128.0) as i32, (r.f() * 128.0) as i32);
        let (w, h) = (1 + (r.f() * 10.0) as i32, 1 + (r.f() * 4.0) as i32);
        fill(&mut px, S, x, y, w, h, [20.0, 14.0, 10.0, r.f() * 0.12]);
    }
    texture(px, S as u32)
}

/// `slateTex`: grey slate courses with dark joints.
pub fn slate_image() -> Image {
    const S: usize = 128;
    let mut px = [[0x5a_u8, 0x60, 0x66, 0xff]; S * S].concat();
    let mut r = Lcg(0x51a7_e000);
    for row in 0..8 {
        for k in -1..8 {
            let x = k * 18 + if row % 2 == 1 { 9 } else { 0 };
            let y = row * 16;
            let tone = if r.f() < 0.5 {
                [20.0, 24.0, 28.0]
            } else {
                [180.0, 190.0, 200.0]
            };
            fill(
                &mut px,
                S,
                x + 1,
                y + 1,
                16,
                14,
                [tone[0], tone[1], tone[2], r.f() * 0.2],
            );
            fill(&mut px, S, x, y + 14, 18, 2, [15.0, 18.0, 22.0, 0.55]);
        }
    }
    texture(px, S as u32)
}

// ------------------------------------------------------------------------- runtime

/// A whole landmark mesh. `casts`: it shades the city, so while the landmark
/// is cut it moves to [`super::temple::SHADOW_ONLY_LAYER`] instead of being
/// hidden (the Web cuts only the colour pass).
#[derive(Component)]
struct LandmarkWhole {
    site: usize,
    casts: bool,
}

/// The same mesh as seen from inside ([`Cut::mesh`]); never casts.
#[derive(Component)]
struct LandmarkCutaway {
    site: usize,
}

pub struct LandmarkPlugin;

impl Plugin for LandmarkPlugin {
    fn build(&self, app: &mut App) {
        if app.world().contains_resource::<crate::boot::BootEnabled>() {
            app.add_systems(
                crate::boot::BootStage::Landmarks,
                (spawn_landmarks, spawn_lit_windows).chain(),
            );
        } else {
            app.add_systems(Startup, spawn_landmarks)
                // the city's window glow exists once Startup has run
                .add_systems(PostStartup, spawn_lit_windows);
        }
        app.add_systems(PostUpdate, cut_landmarks.run_if(crate::boot::done));
    }
}

/// A landmark mesh and, when anything of it stands in the cut, its cut twin.
fn spawn_cut(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    site: usize,
    mesh: MeshBuf,
    material: &Handle<StandardMaterial>,
    casts: bool,
) {
    if mesh.is_empty() {
        return;
    }
    let s = &SITES[site];
    let origin = Transform::from_xyz(s.origin.x, 0.0, s.origin.y);
    let cut = Cut::ub(Vec2::ZERO, s.cut).mesh(&mesh);
    let mut e = commands.spawn((
        LandmarkWhole { site, casts },
        Mesh3d(meshes.add(mesh.into_mesh())),
        MeshMaterial3d(material.clone()),
        origin,
        Visibility::default(),
    ));
    if !casts {
        e.insert(bevy::light::NotShadowCaster);
    }
    if !cut.is_empty() {
        commands.spawn((
            LandmarkCutaway { site },
            Mesh3d(meshes.add(cut.into_mesh())),
            MeshMaterial3d(material.clone()),
            origin,
            Visibility::Hidden,
            bevy::light::NotShadowCaster,
        ));
    }
}

fn spawn_landmarks(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
) {
    let brick = materials.add(StandardMaterial {
        base_color_texture: Some(images.add(brick_image())),
        perceptual_roughness: 0.9,
        double_sided: true,
        cull_mode: None,
        ..default()
    });
    let plain = materials.add(StandardMaterial {
        perceptual_roughness: 0.78,
        double_sided: true,
        cull_mode: None,
        ..default()
    });
    let slate = materials.add(StandardMaterial {
        base_color_texture: Some(images.add(slate_image())),
        perceptual_roughness: 0.72,
        double_sided: true,
        cull_mode: None,
        ..default()
    });
    let props = materials.add(StandardMaterial {
        perceptual_roughness: 0.7,
        ..default()
    });
    let atlas = images.add(super::textures::embedded(include_bytes!(
        "../../../assets/textures/landmark_signs.png"
    )));
    let signs = materials.add(StandardMaterial {
        base_color_texture: Some(atlas.clone()),
        emissive: LinearRgba::rgb(0.14, 0.14, 0.14),
        emissive_texture: Some(atlas),
        perceptual_roughness: 0.6,
        double_sided: true,
        cull_mode: None,
        ..default()
    });
    let paint = paint_material(&mut images, &mut materials);
    let lamps = materials.add(StandardMaterial {
        base_color: Color::srgb(1.0, 0.93, 0.78),
        emissive: LinearRgba::rgb(1.0, 0.78, 0.45) * 1.6,
        ..default()
    });
    for (index, site) in SITES.iter().enumerate() {
        let parts = build(site);
        for (mesh, material, casts) in [
            (parts.brick, &brick, true),
            (parts.plain, &plain, true),
            (parts.slate, &slate, true),
            (parts.signs, &signs, false),
            (parts.paint, &paint, false),
        ] {
            spawn_cut(&mut commands, &mut meshes, index, mesh, material, casts);
        }
        // furniture, stock and lanterns are never cut
        let origin = Transform::from_xyz(site.origin.x, 0.0, site.origin.y);
        for (mesh, material) in [(parts.props, &props), (parts.lamps, &lamps)] {
            if mesh.is_empty() {
                continue;
            }
            commands.spawn((
                Mesh3d(meshes.add(mesh.into_mesh())),
                MeshMaterial3d(material.clone()),
                origin,
                Visibility::default(),
            ));
        }
    }
}

/// The lit upper rooms of 剝皮寮, with the city's shared window glow.
fn spawn_lit_windows(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mats: Option<Res<super::textures::MapMaterials>>,
) {
    let Some(mats) = mats else {
        return;
    };
    let site = SITES
        .iter()
        .position(|s| s.kind == Kind::Bopiliao)
        .expect("剝皮寮 is a site");
    let glow = super::material(&mats, super::build::Mat::WindowGlow);
    spawn_cut(
        &mut commands,
        &mut meshes,
        site,
        lit_windows(),
        &glow,
        false,
    );
}

/// Inside a landmark, or hidden behind it: its whole meshes go shadow-only
/// and their cut twins are drawn instead (Web `landmarkCut` / occlusion).
#[allow(clippy::type_complexity)]
fn cut_landmarks(
    mut commands: Commands,
    player: Query<&Transform, With<crate::player::Player>>,
    mut whole: Query<(Entity, &LandmarkWhole, &mut Visibility)>,
    mut cutaway: Query<(&LandmarkCutaway, &mut Visibility), Without<LandmarkWhole>>,
    mut was: Local<Option<[bool; 2]>>,
) {
    use bevy::camera::visibility::RenderLayers;
    let cut: [bool; 2] = match player.single() {
        Ok(t) => {
            let p = t.translation.xz();
            std::array::from_fn(|k| inside(&SITES[k], p) || hides_player(&SITES[k], p))
        }
        Err(_) => [false; 2],
    };
    if *was == Some(cut) {
        return;
    }
    let before = was.unwrap_or(cut.map(|c| !c));
    *was = Some(cut);
    for (e, w, mut v) in &mut whole {
        let on = cut[w.site];
        if on == before[w.site] {
            continue;
        }
        if w.casts {
            v.set_if_neq(Visibility::Inherited);
            if on {
                commands
                    .entity(e)
                    .insert(RenderLayers::layer(super::temple::SHADOW_ONLY_LAYER));
            } else {
                commands.entity(e).remove::<RenderLayers>();
            }
        } else {
            v.set_if_neq(if on {
                Visibility::Hidden
            } else {
                Visibility::Inherited
            });
        }
    }
    for (c, mut v) in &mut cutaway {
        let on = cut[c.site];
        if on != before[c.site] {
            v.set_if_neq(if on {
                Visibility::Inherited
            } else {
                Visibility::Hidden
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn landmarks_replace_their_buildings_only_at_runtime() {
        let w = super::super::world();
        for site in &SITES {
            let here: Vec<_> = w
                .blds
                .iter()
                .filter(|b| {
                    // 剝皮寮's own plot is a road: its buildings stand on its squares
                    let l = b.c - site.origin;
                    in_rect(l, site.footprint, 0.0)
                        || site.squares.iter().any(|r| in_rect(l, *r, 0.0))
                })
                .collect();
            assert!(
                !here.is_empty(),
                "{:?} stands on planned buildings",
                site.kind
            );
            for b in here {
                assert!(w.is_replaced(b.id), "{:?} building {}", site.kind, b.id);
                assert!(!w.live_blds_in(b.min, b.max).contains(&b.id));
            }
        }
        // the temple's buildings are in the same list
        for id in super::super::temple::replaced_ids(w) {
            assert!(w.is_replaced(id));
        }
        assert_eq!(w.replaced, replaced_ids(w));
    }

    #[test]
    fn walls_stand_doors_open_and_every_shop_can_be_searched() {
        let w = super::super::world();
        let obstacles = super::super::Obstacles::new(w.clone());
        for site in &SITES {
            let parts = build(site);
            assert!(parts.segs.len() > 40, "{:?}", site.kind);
            assert!(!parts.brick.is_empty() && !parts.slate.is_empty() && !parts.signs.is_empty());
            let (a, b) = parts
                .segs
                .iter()
                .find(|(a, b)| a.distance(*b) > 3.0)
                .copied()
                .unwrap();
            let mid = site.origin + (a + b) / 2.0;
            assert!(obstacles.blocked(mid, 0.3), "{:?} wall", site.kind);
        }
        // in through the Red House front door and the hall's end door
        let red = SITES[0].origin;
        let porch = red + Vec2::new(OX + R + 3.0, 0.0);
        assert!(!obstacles.blocked(porch, 0.35));
        assert!(
            obstacles.los(porch, red + Vec2::new(OX + 4.0, 0.0)),
            "front door"
        );
        assert!(
            obstacles.los(red + Vec2::new(-23.0, 0.0), red + Vec2::new(-16.0, 0.0)),
            "end door"
        );
        // into every 剝皮寮 unit from the arcade
        let bop = SITES[1].origin;
        for i in 0..9 {
            let x = i as f32 * 6.0 - 24.0;
            assert!(
                obstacles.los(bop + Vec2::new(x, 4.0), bop + Vec2::new(x, 0.0)),
                "unit {i}"
            );
        }
        let conts = containers();
        assert_eq!(conts.len(), 18);
        for c in &conts {
            assert!(!obstacles.blocked(c.p, 0.3), "{} is clear", c.id);
            assert!(
                w.live_bld_at(c.p).is_none(),
                "{} is not inside a planned building",
                c.id
            );
            assert_eq!(fixed_loot(&c.id), Some(c.items));
            for (key, n) in c.items {
                assert!(crate::inventory::item(key).is_some(), "{key}");
                assert!(*n > 0);
            }
        }
        assert!(fixed_loot("lmk_r8").is_none() && fixed_loot("lmk_b9").is_none());
        assert!(
            fixed_loot("lmk_t0").is_none(),
            "temple ids belong to the temple"
        );
    }

    #[test]
    fn street_objects_on_the_footprints_are_hidden() {
        let w = super::super::world();
        let hidden: Vec<_> = w.props.iter().filter(|p| keep_out(p.p)).collect();
        assert!(!hidden.is_empty(), "lamps stood where the landmarks are");
        assert!(w.props.iter().filter(|p| hides(p.p)).count() >= hidden.len());
        // the squares in front stay open to the street; the roofs cover the rooms
        let bop = SITES[1].origin;
        assert!(under_roof(bop + Vec2::new(0.0, 0.0)));
        assert!(!under_roof(bop + Vec2::new(0.0, 12.0)));
        assert!(under_roof(SITES[0].origin + Vec2::new(OX, 0.0)));
    }

    #[test]
    fn routes_stop_before_a_landmark_and_keep_their_start() {
        let bop = SITES[1].origin;
        let route = vec![
            bop + Vec2::new(-40.0, 0.0),
            bop + Vec2::new(-32.0, 0.0),
            bop + Vec2::new(0.0, 0.0),
            bop + Vec2::new(40.0, 0.0),
        ];
        let cut = clear_route(route.clone());
        assert_eq!(cut, route[..2].to_vec());
        assert!(cut.iter().all(|p| !solid(*p)));
        let free = vec![bop + Vec2::new(0.0, 40.0), bop + Vec2::new(10.0, 40.0)];
        assert_eq!(clear_route(free.clone()), free);
    }

    #[test]
    fn walking_in_cuts_everything_above_the_cut_as_the_web_does() {
        for site in &SITES {
            let cut = Cut::ub(Vec2::ZERO, site.cut);
            // what the Web would discard, a hair inside its edges
            let shrunk = Cut {
                lo: cut.lo + 0.02,
                hi: cut.hi - 0.02,
            };
            let p = build(site);
            for (name, m) in [
                ("brick", &p.brick),
                ("plain", &p.plain),
                ("slate", &p.slate),
                ("signs", &p.signs),
                ("paint", &p.paint),
            ] {
                let out = cut.mesh(m);
                // the roofs, signs and banners are all overhead; walls stand
                if matches!(name, "brick" | "plain") {
                    assert!(!out.is_empty(), "{:?} {name}", site.kind);
                }
                for t in out.idx.chunks_exact(3) {
                    let c = t
                        .iter()
                        .map(|&i| Vec3::from(out.pos[i as usize]))
                        .sum::<Vec3>()
                        / 3.0;
                    assert!(
                        !(c.y > super::super::walkin::CUT_Y + 0.02 && shrunk.cuts(c)),
                        "{:?} {name}: {c:?} survived the cut",
                        site.kind
                    );
                }
            }
            // the walls stand to the cut height all round
            let low = cut
                .mesh(&p.brick)
                .pos
                .iter()
                .filter(|q| (q[1] - super::super::walkin::CUT_Y).abs() < 1e-4)
                .count();
            assert!(low > 100, "{:?}: {low} vertices on the cut line", site.kind);
        }
        // the upper rooms' lamps go with the walls
        let lit = Cut::ub(Vec2::ZERO, SITES[1].cut).mesh(&lit_windows());
        assert!(lit.is_empty());
    }

    #[test]
    fn a_landmark_is_cut_inside_and_behind_it_not_from_its_street() {
        let red = &SITES[0];
        let bop = &SITES[1];
        // the Web's own check spots: in the hall and in a shop are inside
        assert!(inside(red, red.origin + Vec2::new(2.0, 3.0)));
        assert!(inside(bop, bop.origin + Vec2::new(0.0, -0.6)));
        // outside, in front of the octagon and on the street before the arcade
        for (site, l) in [(red, Vec2::new(47.0, 3.0)), (bop, Vec2::new(0.0, 11.0))] {
            let p = site.origin + l;
            assert!(
                !inside(site, p) && !hides_player(site, p),
                "{:?}",
                site.kind
            );
        }
        // in the lane behind 剝皮寮 and north of the Red House's hall, the
        // building stands between you and the camera
        assert!(hides_player(bop, bop.origin + Vec2::new(0.0, -8.0)));
        assert!(hides_player(red, red.origin + Vec2::new(-10.0, -15.0)));
        assert!(!hides_player(red, red.origin + Vec2::new(-10.0, 25.0)));
    }

    #[test]
    fn the_infected_go_round_to_a_door() {
        use crate::outbreak::nav::FlowField;
        let w = super::super::world();
        let obstacles = super::super::Obstacles::new(w.clone());
        for site in &SITES {
            let (a, b) = build(site)
                .segs
                .iter()
                .find(|(a, b)| a.distance(*b) > 3.0)
                .copied()
                .unwrap();
            let mid = site.origin + (a + b) / 2.0;
            assert!(!obstacles.static_clear(mid, 0.3), "{:?} wall", site.kind);
        }
        let red = SITES[0].origin;
        let bop = SITES[1].origin;
        for (from, to, cell) in [
            // from the street north of the Red House in by the north arm's
            // 3 m door, then down the hall past the stalls (the game's own field)
            (
                red + Vec2::new(5.0, -14.0),
                red + Vec2::new(-10.0, 2.0),
                1.5,
            ),
            // from the lane behind 剝皮寮 in by a 1.4 m back door and round the
            // counter: finer cells, as the nav's own doorway test uses, since a
            // 1.5 m cell can straddle a door that narrow
            (bop + Vec2::new(8.0, -7.0), bop + Vec2::new(6.0, 0.3), 0.5),
        ] {
            assert!(obstacles.static_clear(from, 0.3), "{from:?} is open ground");
            assert!(
                !obstacles.los_static(from, to),
                "a wall stands between {from:?} and {to:?}"
            );
            let field = FlowField::build(&obstacles, to, 20.0, cell);
            let mut p = from;
            let mut arrived = false;
            for _ in 0..500 {
                if p.distance(to) < 1.5 {
                    arrived = true;
                    break;
                }
                let Some(dir) = field.direction(p, &obstacles) else {
                    break;
                };
                p = obstacles.move_circle(p, p + dir * 0.5, 0.3);
            }
            assert!(arrived, "stuck walking from {from:?}, reached {p:?}");
        }
        // the doors themselves are straight ways in
        assert!(obstacles.los_static(red + Vec2::new(44.0, 0.6), red + Vec2::new(35.0, 0.6)));
        assert!(obstacles.los_static(bop + Vec2::new(0.0, 6.5), bop + Vec2::new(0.0, -0.6)));
        assert!(no_spawn(red + Vec2::new(0.0, 0.0)) && no_spawn(bop + Vec2::new(-24.0, 0.0)));
        assert!(!no_spawn(bop + Vec2::new(0.0, 11.0)));
    }

    #[test]
    fn the_outbreak_dressing_leaves_every_way_in_open() {
        let w = super::super::world();
        let obstacles = super::super::Obstacles::new(w.clone());
        let red = SITES[0].origin;
        let bop = SITES[1].origin;
        // the Web check's routes through the Red House still walk
        for (a, b) in [
            ((44.0, 0.6), (35.0, 0.6)),
            ((34.5, 3.6), (24.0, 3.6)),
            ((16.0, 1.5), (-15.0, 1.5)),
            ((0.0, 0.0), (0.0, -13.5)),
        ] {
            let (a, b) = (red + Vec2::from(a), red + Vec2::from(b));
            assert!(obstacles.los(a, b), "{a:?} -> {b:?}");
        }
        // and along 剝皮寮's arcade past the board for the temple
        assert!(obstacles.los(bop + Vec2::new(-24.0, 6.5), bop + Vec2::new(-24.0, 3.4)));
        assert!(obstacles.los(bop + Vec2::new(-26.0, 3.8), bop + Vec2::new(24.0, 3.8)));
        // the sacks, jugs and boxes are solid
        for x in [26.4, 30.4, 34.5] {
            let (a, b) = (red + Vec2::new(x, -6.0), red + Vec2::new(x, -9.0));
            assert!(!obstacles.los(a, b), "nothing stacked at {x}");
        }
        // one painted cell per text: the baked atlas is two cells wide and as
        // many rows tall as the texts need (its PNG header says so)
        let png = include_bytes!("../../../assets/textures/outbreak_signs.png");
        let dim = |at: usize| u32::from_be_bytes(png[at..at + 4].try_into().unwrap());
        assert_eq!((dim(16), dim(20)), (512, 128 * PAINT_ROWS as u32));
        let p = build(&SITES[1]);
        assert!(!p.paint.is_empty() && !build(&SITES[0]).lamps.is_empty());
        assert_eq!(lit_windows().pos.len(), LIT.len() * 2 * 4);
    }

    #[test]
    fn colliders_have_their_own_id_range() {
        let cols = colliders();
        assert!(cols.len() > 100);
        assert!(
            cols.iter()
                .all(|c| c.id >= COLLIDER_ID && c.id < COLLIDER_ID + 0x1_0000_0000)
        );
        let temple = super::super::temple::colliders();
        assert!(temple.iter().all(|t| t.id < COLLIDER_ID));
    }
}
