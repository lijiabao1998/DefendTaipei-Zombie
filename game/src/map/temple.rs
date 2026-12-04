//! v24.15 走進廟裡 — the walk-in Longshan Temple (Web `src/map/temple.ts` and the
//! landmark placement in `src/map/district.ts`).
//!
//! The district's great temple was a solid block. Now it is a walled complex:
//! a granite temple square (廟埕) with stone lions, banyans and an arch at the
//! road; the front hall (三川殿) with three doors and dragon pillars; side
//! corridors round a courtyard with bell and drum towers, a bronze incense
//! burner and strings of red lanterns; the free-standing main hall (正殿) under a
//! double roof and the rear hall (後殿). Roofs are curved glazed tile with
//! swallowtail ridges, porcelain bands, dragons and a pagoda finial. Four altars
//! and two donation boxes can be searched. The whole temple is four merged meshes.
//!
//! The temple is an overlay on the planned city: the core buildings it stands on
//! stay in [`WorldData`] unchanged (ids, random streams and the audited world
//! identity), listed in [`WorldData::replaced`]. The runtime skips them — no
//! meshes, walls, furniture, doors, stairs or loot — and the temple brings its own
//! walls as dynamic colliders ([`colliders`], `Obstacles` group 5).
//!
//! Local origin is the temple centre; the front faces +Z.

use bevy::math::{Mat4, Vec2, Vec3, Vec4};

use super::collide::DynamicCollider;
use super::data::WorldData;
use crate::geom::{MeshBuf, capsule, cuboid, cylinder, cylinder_ex, hex, sphere, torus};

/// The temple's centre (Web `landmarks`: 龍山寺).
pub const ORIGIN: Vec2 = Vec2::new(-316.0, 413.0);

/// Every temple collider (walls, arch, banyans) lies within this distance of
/// [`ORIGIN`], so navigation can skip them everywhere else.
pub const REACH: f32 = 42.0;

/// Inside the walls (or hidden behind them) every temple surface above this
/// height is cut away (Web `setBuildingCut(landmarkCut(..))` at 1.5 m): low
/// walls, no roofs, ceilings or lanterns overhead. Furniture is never cut.
pub const CUT_Y: f32 = 1.5;

/// Half the size of the cut's box around the walls (Web `landmarkCut`:
/// ±16.6 × ±20 around the centre).
pub const CUT_HALF: Vec2 = Vec2::new(16.6, 20.0);

/// Inside the cut's box (strictly).
pub fn in_cut_box(p: Vec2) -> bool {
    let l = (p - ORIGIN).abs();
    l.x < CUT_HALF.x && l.y < CUT_HALF.y
}

/// How far a point 1 m up shifts along the ground when it is followed down
/// the (orthographic) view direction to the floor.
fn view_shear() -> Vec2 {
    let c = crate::camera::CAM_OFFSET;
    Vec2::new(c.x, c.z) / c.y
}

/// What the Web's cut discards at `p` (`occlusion.ts`, `uCutMe`): above
/// [`CUT_Y`], a fragment inside the box, or one that hides a floor point of
/// the box from the camera. The second rule also takes the eaves and roofs
/// between the camera and the courtyard.
pub fn cut_away(p: Vec3) -> bool {
    let xz = Vec2::new(p.x, p.z);
    p.y > CUT_Y && (in_cut_box(xz) || in_cut_box(xz - view_shear() * p.y))
}

/// `m` as seen from inside, as the Web draws it: whatever [`cut_away`] says is
/// gone. Triangles are clipped exactly at the cut height, at the box and at
/// the box's slanted column toward the camera, so what lies clear of both,
/// such as the arch and its roof, keeps its shape.
pub fn cut_mesh(m: &MeshBuf) -> MeshBuf {
    #[derive(Clone, Copy)]
    struct V {
        p: Vec3,
        n: Vec3,
        uv: Vec2,
        c: Vec4,
    }
    /// The half-space `n · p <= d`.
    #[derive(Clone, Copy)]
    struct Half {
        n: Vec3,
        d: f32,
    }
    /// Sutherland–Hodgman against one half-space (keeps the winding).
    fn clip(poly: &[V], h: Half) -> Vec<V> {
        let side = |v: &V| h.n.dot(v.p) - h.d;
        let mut out = Vec::with_capacity(poly.len() + 1);
        for k in 0..poly.len() {
            let (a, b) = (poly[k], poly[(k + 1) % poly.len()]);
            let (sa, sb) = (side(&a), side(&b));
            if sa <= 0.0 {
                out.push(a);
            }
            if (sa <= 0.0) != (sb <= 0.0) {
                let f = sa / (sa - sb);
                out.push(V {
                    p: a.p.lerp(b.p, f),
                    n: a.n.lerp(b.n, f).normalize_or_zero(),
                    uv: a.uv.lerp(b.uv, f),
                    c: a.c.lerp(b.c, f),
                });
            }
        }
        out
    }
    fn push(out: &mut MeshBuf, v: V) -> u32 {
        out.pos.push(v.p.into());
        out.nrm.push(v.n.into());
        out.uv.push(v.uv.into());
        out.col.push(v.c.into());
        (out.pos.len() - 1) as u32
    }
    let get = |i: u32| {
        let i = i as usize;
        V {
            p: m.pos[i].into(),
            n: m.nrm[i].into(),
            uv: m.uv[i].into(),
            c: m.col[i].into(),
        }
    };
    let (lo, hi) = (ORIGIN - CUT_HALF, ORIGIN + CUT_HALF);
    let k = view_shear();
    let half = |n: Vec3, d: f32| Half { n, d };
    let below = half(Vec3::Y, CUT_Y);
    let above = half(-Vec3::Y, -CUT_Y);
    // Outside the box as four convex pieces: west, east, and north and south
    // of it between those two. `lean`: how far the box shifts per metre up.
    let outside = |lean: Vec2| -> [Vec<Half>; 4] {
        let x = Vec3::new(1.0, -lean.x, 0.0);
        let z = Vec3::new(0.0, -lean.y, 1.0);
        [
            vec![half(x, lo.x)],
            vec![half(-x, -hi.x)],
            vec![half(-x, -lo.x), half(x, hi.x), half(z, lo.y)],
            vec![half(-x, -lo.x), half(x, hi.x), half(-z, -hi.y)],
        ]
    };
    // What stays above the cut: outside the box and outside its column toward
    // the camera, as (at most) sixteen convex pieces.
    let mut keep_above: Vec<Vec<Half>> = Vec::new();
    for a in outside(Vec2::ZERO) {
        for b in outside(k) {
            let mut sides = vec![above];
            sides.extend(&a);
            sides.extend(&b);
            keep_above.push(sides);
        }
    }
    let mut out = MeshBuf::default();
    let mut kept = vec![u32::MAX; m.pos.len()];
    for t in m.idx.chunks_exact(3) {
        let vs = [get(t[0]), get(t[1]), get(t[2])];
        let min = vs[0].p.min(vs[1].p).min(vs[2].p);
        let max = vs[0].p.max(vs[1].p).max(vs[2].p);
        // the box and its column reach at most this far toward the camera
        let reach = hi + k * max.y.max(0.0);
        let near = max.x > lo.x && min.x < reach.x && max.z > lo.y && min.z < reach.y;
        if max.y <= CUT_Y || !near {
            for &i in t {
                if kept[i as usize] == u32::MAX {
                    kept[i as usize] = push(&mut out, get(i));
                }
                out.idx.push(kept[i as usize]);
            }
            continue;
        }
        let mut pieces = vec![clip(&vs, below)];
        for sides in &keep_above {
            let mut piece = vs.to_vec();
            for &h in sides {
                piece = clip(&piece, h);
                if piece.len() < 3 {
                    break;
                }
            }
            pieces.push(piece);
        }
        for poly in pieces {
            if poly.len() < 3 {
                continue;
            }
            let base = out.pos.len() as u32;
            for v in &poly {
                push(&mut out, *v);
            }
            for k in 1..poly.len() as u32 - 1 {
                out.idx.extend_from_slice(&[base, base + k, base + k + 1]);
            }
        }
    }
    out
}

/// Core buildings whose centre lies on the temple or its square are not placed.
pub fn clears_building(c: Vec2) -> bool {
    let l = c - ORIGIN;
    (l.x > -16.0 && l.x < 16.0 && l.y > -19.0 && l.y < 19.0)
        || (l.x > -20.0 && l.x < 20.0 && l.y > 19.0 && l.y < 36.0)
}

/// No vehicles, wrecks or street lamps here (`keepOut`).
pub fn keep_out(p: Vec2) -> bool {
    let l = p - ORIGIN;
    (l.x > -17.2 && l.x < 17.2 && l.y > -20.2 && l.y < 20.2)
        || (l.x > -18.0 && l.x < 26.0 && l.y > 19.0 && l.y < 38.0)
}

/// Inside the temple walls: the roofs lift off (`landmarkCut`).
pub fn inside_walls(p: Vec2) -> bool {
    let l = p - ORIGIN;
    l.x.abs() <= 16.2 && l.y.abs() <= 19.6
}

/// Under one of the temple's roofs; the courtyard is open to the sky (`landmarkRoofAt`).
pub fn under_roof(p: Vec2) -> bool {
    let l = p - ORIGIN;
    let dx = l.x.abs();
    (dx <= 13.0 && (12.0..=19.6).contains(&l.y))
        || ((12.4..=16.0).contains(&dx) && l.y.abs() <= 12.0)
        || (dx <= 9.8 && (-6.8..=5.8).contains(&l.y))
        || (dx <= 14.0 && (-19.0..=-11.6).contains(&l.y))
}

const GRANITE: u32 = 0x8f8b82;
const GRANITE_D: u32 = 0x6f6c66;
const LACQUER: u32 = 0x8e2019;
const BRICK: u32 = 0xa8442e;
const TEAL: u32 = 0x2c6c66;
const GOLD: u32 = 0xd8a93a;
const CREAM: u32 = 0xe8dcc0;
const GREEN: u32 = 0x2f7a5a;
const BRONZE: u32 = 0x4a3f2a;
const WOOD: u32 = 0x5a2a18;

/// A searchable altar or donation box: id, local position, labels, fixed offerings.
#[derive(Clone, Debug)]
pub struct TempleCont {
    pub id: &'static str,
    pub p: Vec2,
    pub label_zh: &'static str,
    pub label_en: &'static str,
    pub items: &'static [(&'static str, u32)],
}

/// The offerings of a temple container (they do not reroll).
pub fn fixed_loot(id: &str) -> Option<&'static [(&'static str, u32)]> {
    CONTS.iter().find(|c| c.id == id).map(|c| c.items)
}

pub const CONTS: [TempleCont; 6] = [
    TempleCont {
        id: "lmk_t0",
        p: Vec2::new(0.0, -3.6 + 0.95),
        label_zh: "供桌",
        label_en: "Offering table",
        items: &[("mantou", 3), ("canfruit", 2), ("pineapple", 2), ("tea", 1)],
    },
    TempleCont {
        id: "lmk_t1",
        p: Vec2::new(-6.0, -16.8 + 0.95),
        label_zh: "供桌",
        label_en: "Offering table",
        items: &[("rice", 2), ("peanutcan", 2), ("water", 1)],
    },
    TempleCont {
        id: "lmk_t2",
        p: Vec2::new(0.0, -16.8 + 0.95),
        label_zh: "供桌",
        label_en: "Offering table",
        items: &[
            ("mantou", 2),
            ("canfruit", 1),
            ("cracker", 2),
            ("bandage", 1),
        ],
    },
    TempleCont {
        id: "lmk_t3",
        p: Vec2::new(6.0, -16.8 + 0.95),
        label_zh: "供桌",
        label_en: "Offering table",
        items: &[("driedtofu", 2), ("water", 2), ("cig", 1)],
    },
    TempleCont {
        id: "lmk_t4",
        p: Vec2::new(-5.2, 14.4 - 0.9),
        label_zh: "功德箱",
        label_en: "Donation box",
        items: &[("cig", 2), ("battery", 1)],
    },
    TempleCont {
        id: "lmk_t5",
        p: Vec2::new(5.2, 14.4 - 0.9),
        label_zh: "功德箱",
        label_en: "Donation box",
        items: &[("cig", 1), ("tissue", 2)],
    },
];

/// The four merged parts and the collision of the temple, in world space.
#[derive(Default)]
pub struct TempleGeo {
    /// Glazed tile roofs (textured).
    pub tiles: MeshBuf,
    /// Ridges, swallowtails, dragons and the ceilings under the roofs: lifted
    /// off with the tiles when the player walks in.
    pub trim: MeshBuf,
    /// Walls, pillars, paving, trim (vertex coloured).
    pub body: MeshBuf,
    /// Altars, burner, lions (vertex coloured).
    pub props: MeshBuf,
    /// Lanterns (emissive).
    pub lamps: MeshBuf,
    pub segs: Vec<(Vec2, Vec2)>,
}

struct B<'a> {
    g: &'a mut TempleGeo,
    o: Vec3,
}

impl B<'_> {
    fn at(&self, x: f32, y: f32, z: f32) -> Mat4 {
        Mat4::from_translation(self.o + Vec3::new(x, y, z))
    }
    fn seg(&mut self, ax: f32, az: f32, bx: f32, bz: f32) {
        let o = Vec2::new(self.o.x, self.o.z);
        self.g
            .segs
            .push((o + Vec2::new(ax, az), o + Vec2::new(bx, bz)));
    }
    #[allow(clippy::too_many_arguments)]
    fn boxb(&mut self, w: f32, h: f32, d: f32, x: f32, y: f32, z: f32, c: u32, ry: f32) {
        let m = self.at(x, y, z) * Mat4::from_rotation_y(ry);
        self.g.body.add(&cuboid(w, h, d), m, hex(c));
    }
    #[allow(clippy::too_many_arguments)]
    fn boxr(&mut self, w: f32, h: f32, d: f32, x: f32, y: f32, z: f32, c: u32) {
        let m = self.at(x, y, z);
        self.g.trim.add(&cuboid(w, h, d), m, hex(c));
    }
    #[allow(clippy::too_many_arguments)]
    fn boxp(&mut self, w: f32, h: f32, d: f32, x: f32, y: f32, z: f32, c: u32) {
        let m = self.at(x, y, z);
        self.g.props.add(&cuboid(w, h, d), m, hex(c));
    }
    #[allow(clippy::too_many_arguments)]
    fn cyl(
        &mut self,
        props: bool,
        r0: f32,
        r1: f32,
        h: f32,
        seg: usize,
        x: f32,
        y: f32,
        z: f32,
        c: u32,
    ) {
        let m = self.at(x, y, z);
        let g = cylinder(r0, r1, h, seg);
        if props {
            self.g.props.add(&g, m, hex(c));
        } else {
            self.g.body.add(&g, m, hex(c));
        }
    }
    fn ball(&mut self, props: bool, r: f32, x: f32, y: f32, z: f32, c: u32) {
        let m = self.at(x, y, z);
        let g = sphere(r, 6, 4);
        if props {
            self.g.props.add(&g, m, hex(c));
        } else {
            self.g.body.add(&g, m, hex(c));
        }
    }

    /// A wall run: stone skirt, red brick, a painted band under the eaves.
    fn wall(&mut self, ax: f32, az: f32, bx: f32, bz: f32, h: f32) {
        let l = (bx - ax).hypot(bz - az);
        if l < 0.05 {
            return;
        }
        let ry = (-(bz - az)).atan2(bx - ax);
        let (mx, mz) = ((ax + bx) / 2.0, (az + bz) / 2.0);
        self.boxb(l, 0.9, 0.46, mx, 0.45, mz, GRANITE, ry);
        self.boxb(l, h - 1.5, 0.4, mx, 0.9 + (h - 1.5) / 2.0, mz, BRICK, ry);
        self.boxb(l, 0.42, 0.44, mx, h - 0.39, mz, TEAL, ry);
        self.boxb(l, 0.1, 0.46, mx, h - 0.59, mz, GOLD, ry);
        self.boxb(l, 0.1, 0.46, mx, h - 0.14, mz, GOLD, ry);
        self.seg(ax, az, bx, bz);
    }

    /// A pillar on a stone drum; dragon pillars are dark granite with gold rings.
    fn pillar(&mut self, x: f32, z: f32, h: f32, dragon: bool) {
        self.cyl(false, 0.46, 0.5, 0.42, 8, x, 0.21, z, GRANITE);
        self.cyl(
            false,
            0.3,
            0.32,
            h,
            8,
            x,
            h / 2.0,
            z,
            if dragon { 0x3f4240 } else { LACQUER },
        );
        if dragon {
            for k in 0..4 {
                let m = self.at(x, 1.0 + k as f32 * ((h - 1.4) / 3.0), z)
                    * Mat4::from_rotation_y(k as f32 * 1.9)
                    * Mat4::from_rotation_x(std::f32::consts::FRAC_PI_2 + 0.34);
                self.g.body.add(
                    &torus(0.33, 0.05, 3, 8, std::f32::consts::TAU),
                    m,
                    hex(if k % 2 == 1 { GOLD } else { GREEN }),
                );
            }
        }
        self.boxb(0.9, 0.2, 0.9, x, h - 0.1, z, TEAL, 0.0);
        self.seg(x - 0.3, z, x + 0.3, z);
        self.seg(x, z - 0.3, x, z + 0.3);
    }

    /// A pair of red doors standing open against the jambs, with gold nails.
    fn door(&mut self, x: f32, z: f32, w: f32, h: f32) {
        self.boxb(w + 0.5, 0.4, 0.5, x, h + 0.2, z, TEAL, 0.0);
        for s in [-1.0_f32, 1.0] {
            self.boxb(
                0.2,
                h,
                0.46,
                x + s * (w + 0.2) / 2.0,
                h / 2.0,
                z,
                GRANITE_D,
                0.0,
            );
            let (lx, lz) = (x + s * (w / 2.0 - 0.08), z - w / 4.0);
            self.boxb(0.09, h - 0.05, w / 2.0, lx, h / 2.0, lz, LACQUER, 0.0);
            for a in 0..4 {
                for b in 0..3 {
                    self.boxb(
                        0.03,
                        0.09,
                        0.09,
                        lx + s * 0.05,
                        0.75 + a as f32 * ((h - 1.2) / 3.0),
                        lz - w / 4.0 + 0.2 + b as f32 * ((w / 2.0 - 0.4) / 2.0),
                        GOLD,
                        0.0,
                    );
                }
            }
        }
    }

    fn lantern(&mut self, x: f32, y: f32, z: f32) {
        let m = self.at(x, y, z);
        self.g.lamps.add(&sphere(0.2, 7, 4), m, hex(0xd8281c));
        for dy in [0.2, -0.2] {
            let m = self.at(x, y + dy, z);
            self.g
                .lamps
                .add(&cylinder(0.11, 0.11, 0.05, 6), m, hex(0xe8b818));
        }
    }

    /// A curved hall roof (`hallRoof`): the ridge along local x sweeps up into
    /// swallowtails, the eaves lift towards the corners, the slopes are concave.
    #[allow(clippy::too_many_arguments)]
    fn hall_roof(
        &mut self,
        x: f32,
        z: f32,
        w: f32,
        d: f32,
        y: f32,
        h: f32,
        lift: f32,
        rot: bool,
        rich: bool,
    ) {
        const NU: usize = 12;
        const NV: usize = 5;
        let ridge_y = |e: f32| y + h + lift * 1.25 * e.powi(3);
        let eave_y = |e: f32| y + lift * 0.55 * e.powf(2.5);
        let place = Mat4::from_translation(self.o + Vec3::new(x, 0.0, z))
            * if rot {
                Mat4::from_rotation_y(std::f32::consts::FRAC_PI_2)
            } else {
                Mat4::IDENTITY
            };
        let mut roof = MeshBuf::default();
        for s in [-1.0_f32, 1.0] {
            let base = roof.pos.len() as u32;
            for j in 0..=NV {
                for i in 0..=NU {
                    let u = i as f32 / NU as f32;
                    let v = j as f32 / NV as f32;
                    let e = (2.0 * u - 1.0).abs();
                    let py = eave_y(e) + (ridge_y(e) - eave_y(e)) * v.powf(1.5);
                    let px = (u - 0.5) * w * (1.0 - 0.05 * v);
                    let pz = s * (d / 2.0) * (1.0 - v);
                    roof.pos.push([px, py, pz]);
                    roof.nrm.push([0.0, 1.0, 0.0]);
                    roof.uv.push([px * 0.5, (1.0 - v) * (d / 2.0) * 0.5]);
                    roof.col.push([1.0; 4]);
                }
            }
            for j in 0..NV {
                for i in 0..NU {
                    let a = base + (j * (NU + 1) + i) as u32;
                    let b = a + 1;
                    let c = a + (NU + 1) as u32;
                    let dd = c + 1;
                    if s > 0.0 {
                        roof.idx.extend_from_slice(&[a, b, c, b, dd, c]);
                    } else {
                        roof.idx.extend_from_slice(&[a, c, b, b, c, dd]);
                    }
                }
            }
        }
        roof.smooth_normals();
        self.g.tiles.add(&roof, place, [1.0; 4]);
        // ridge and eave trim follow the curves, a short block per step
        let along = |g: &mut TempleGeo,
                     y_of: &dyn Fn(f32) -> f32,
                     z_off: f32,
                     th: f32,
                     c: u32,
                     c2: Option<u32>| {
            for i in 0..NU {
                let (u0, u1) = (i as f32 / NU as f32, (i + 1) as f32 / NU as f32);
                let (x0, x1) = ((u0 - 0.5) * w, (u1 - 0.5) * w);
                let (y0, y1) = (y_of((2.0 * u0 - 1.0).abs()), y_of((2.0 * u1 - 1.0).abs()));
                let len = (x1 - x0).hypot(y1 - y0);
                let m = place
                    * Mat4::from_translation(Vec3::new((x0 + x1) / 2.0, (y0 + y1) / 2.0, z_off))
                    * Mat4::from_rotation_z((y1 - y0).atan2(x1 - x0));
                let col = match c2 {
                    Some(alt) if i % 2 == 1 => alt,
                    _ => c,
                };
                g.trim.add(&cuboid(len + 0.04, th, th * 0.9), m, hex(col));
            }
        };
        along(
            self.g,
            &|e| ridge_y(e) + 0.12,
            0.0,
            0.34,
            CREAM,
            Some(0xc8523a),
        );
        along(self.g, &|e| ridge_y(e) + 0.34, 0.0, 0.1, GREEN, None);
        along(self.g, &eave_y, d / 2.0, 0.14, GREEN, None);
        along(self.g, &eave_y, -d / 2.0, 0.14, GREEN, None);
        // swallowtails and the upturned eave corners
        for sx in [-1.0_f32, 1.0] {
            let ex = sx * w / 2.0;
            let ey = ridge_y(1.0) + 0.15;
            for sz in [-1.0_f32, 1.0] {
                let m = place
                    * Mat4::from_translation(Vec3::new(ex + sx * 0.5, ey + 0.42, sz * 0.13))
                    * Mat4::from_rotation_x(sz * 0.22)
                    * Mat4::from_rotation_z(-sx * 0.95);
                self.g.trim.add(
                    &cylinder_ex(0.0, 0.13, 1.5, 5, false, 0.0, std::f32::consts::TAU),
                    m,
                    hex(if sz > 0.0 { CREAM } else { GREEN }),
                );
                let m = place
                    * Mat4::from_translation(Vec3::new(
                        ex + sx * 0.25,
                        eave_y(1.0) + 0.2,
                        sz * d / 2.0,
                    ))
                    * Mat4::from_rotation_z(-sx * 1.05);
                self.g.trim.add(
                    &cylinder_ex(0.0, 0.09, 0.8, 4, false, 0.0, std::f32::consts::TAU),
                    m,
                    hex(GREEN),
                );
            }
        }
        if rich {
            // a pagoda finial between two dragons, heads towards the pearl
            let top = ridge_y(0.0) + 0.3;
            for (r, hh, yy) in [
                (0.32_f32, 0.3_f32, 0.2_f32),
                (0.24, 0.3, 0.5),
                (0.16, 0.3, 0.8),
            ] {
                let m = place * Mat4::from_translation(Vec3::new(0.0, top + yy, 0.0));
                self.g.trim.add(&cylinder(r * 0.75, r, hh, 6), m, hex(GOLD));
            }
            let m = place * Mat4::from_translation(Vec3::new(0.0, top + 1.14, 0.0));
            self.g.trim.add(&sphere(0.17, 6, 4), m, hex(0xf4d67a));
            for sx in [-1.0_f32, 1.0] {
                let pts = [
                    Vec3::new(sx * w * 0.34, ridge_y(0.68) + 0.2, 0.0),
                    Vec3::new(sx * w * 0.27, ridge_y(0.54) + 0.86, 0.12),
                    Vec3::new(sx * w * 0.18, ridge_y(0.36) + 0.38, -0.12),
                    Vec3::new(sx * w * 0.1, ridge_y(0.2) + 0.84, 0.1),
                    Vec3::new(sx * 0.8, ridge_y(0.1) + 0.72, 0.0),
                ];
                tube(&mut self.g.trim, place, &pts, 0.11, GREEN);
                let m =
                    place * Mat4::from_translation(Vec3::new(sx * 0.72, ridge_y(0.1) + 0.76, 0.0));
                self.g.trim.add(&sphere(0.17, 6, 4), m, hex(GOLD));
            }
        }
    }

    /// A hexagonal tower roof for the bell and drum towers.
    fn tower_roof(&mut self, x: f32, z: f32, y: f32) {
        for (r, h, yy) in [(2.8_f32, 1.3_f32, 0.0_f32), (1.7, 1.9, 1.5)] {
            let cone = cylinder_ex(0.0, r, h, 6, true, 0.0, std::f32::consts::TAU)
                .map_uv(|uv, _| [uv[0] * 4.0, uv[1] * 1.5]);
            let m = self.at(x, y + yy + h / 2.0, z);
            self.g.tiles.add(&cone, m, [1.0; 4]);
            let m =
                self.at(x, y + yy + 0.02, z) * Mat4::from_rotation_x(std::f32::consts::FRAC_PI_2);
            self.g
                .trim
                .add(&torus(r, 0.07, 3, 6, std::f32::consts::TAU), m, hex(GREEN));
        }
        let m = self.at(x, y + 3.75, z);
        self.g.trim.add(&sphere(0.22, 6, 4), m, hex(GOLD));
        let m = self.at(x, y + 3.45, z);
        self.g.trim.add(&cylinder(0.05, 0.1, 0.5, 5), m, hex(GOLD));
    }

    fn altar(&mut self, x: f32, z: f32, w: f32) {
        self.boxp(w, 0.1, 1.15, x, 1.06, z, 0x6a2a18);
        self.boxp(w - 0.2, 1.0, 0.95, x, 0.5, z, LACQUER);
        self.boxp(w - 0.5, 0.06, 0.98, x, 0.72, z, GOLD);
        self.boxp(w * 0.55, 0.9, 0.6, x, 1.55, z - 0.82, WOOD);
        let m = self.at(x, 1.42, z - 0.72);
        self.g.props.add(&capsule(0.2, 0.34, 2, 6), m, hex(GOLD));
        self.ball(true, 0.13, x, 1.86, z - 0.72, GOLD);
        for k in 0..5 {
            self.ball(
                true,
                0.06,
                x - 0.5 + k as f32 * 0.25,
                1.17,
                z + 0.26,
                if k % 2 == 1 { 0xd8a020 } else { 0xc8501a },
            );
        }
        self.cyl(true, 0.11, 0.09, 0.15, 6, x + 0.56, 1.18, z - 0.1, BRONZE);
        self.seg(x - w / 2.0, z - 0.6, x + w / 2.0, z - 0.6);
        self.seg(x - w / 2.0, z + 0.6, x + w / 2.0, z + 0.6);
    }
}

/// A Catmull-Rom tube through `pts` (the ridge dragons), as short cylinders.
fn tube(out: &mut MeshBuf, place: Mat4, pts: &[Vec3], r: f32, c: u32) {
    let cr = |p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3, t: f32| {
        let t2 = t * t;
        let t3 = t2 * t;
        0.5 * ((2.0 * p1)
            + (-p0 + p2) * t
            + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2
            + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t3)
    };
    let mut samples = Vec::new();
    for i in 0..pts.len() - 1 {
        let p0 = pts[i.saturating_sub(1)];
        let p3 = pts[(i + 2).min(pts.len() - 1)];
        for k in 0..4 {
            samples.push(cr(p0, pts[i], pts[i + 1], p3, k as f32 / 4.0));
        }
    }
    samples.push(*pts.last().unwrap());
    for pair in samples.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let len = a.distance(b);
        if len < 1e-3 {
            continue;
        }
        let rot = bevy::math::Quat::from_rotation_arc(Vec3::Y, (b - a) / len);
        let m = place * Mat4::from_rotation_translation(rot, (a + b) * 0.5);
        out.add(&cylinder(r, r, len, 4), m, hex(c));
    }
}

/// `buildTemple`: every part of the temple at `origin`, in world space.
pub fn build(origin: Vec2) -> TempleGeo {
    let mut g = TempleGeo::default();
    let mut b = B {
        g: &mut g,
        o: Vec3::new(origin.x, 0.0, origin.y),
    };
    let slab = |b: &mut B, x0: f32, x1: f32, z0: f32, z1: f32| {
        let mut x = x0;
        while x < x1 {
            let mut z = z0;
            while z < z1 {
                let tone = if (x + 1.0).abs() < 3.0 {
                    GRANITE_D
                } else {
                    GRANITE
                };
                let j = ((x * 12.9898 + z * 78.233).sin() * 43_758.547).fract() * 0.05 - 0.025;
                let col = hex(tone);
                let m = b.at(x + 1.0, 0.03, z + 1.0);
                b.g.body.add(
                    &cuboid(1.96, 0.02, 1.96),
                    m,
                    [col[0] + j, col[1] + j, col[2] + j, 1.0],
                );
                z += 2.0;
            }
            x += 2.0;
        }
    };
    // granite paving inside, and the temple square out to the street
    slab(&mut b, -16.0, 16.0, -19.0, 19.0);
    slab(&mut b, -17.0, 25.0, 19.0, 38.0);
    // front hall: three doors, dragon pillars across the front, open to the courtyard behind
    let fh = 5.4;
    let front = 18.6;
    for (a, z) in [(-13.0, -8.6), (-5.4, -2.3), (2.3, 5.4), (8.6, 13.0)] {
        b.wall(a, front, z, front, fh);
    }
    b.door(0.0, front, 4.2, 4.4);
    b.door(-7.0, front, 2.8, 3.8);
    b.door(7.0, front, 2.8, 3.8);
    for x in [-11.5, -4.0, 4.0, 11.5] {
        b.pillar(x, 19.4, fh, true);
    }
    b.wall(-13.0, 12.0, -13.0, front, fh);
    b.wall(13.0, 12.0, 13.0, front, fh);
    b.wall(-16.0, 12.0, -13.0, 12.0, 3.9);
    b.wall(13.0, 12.0, 16.0, 12.0, 3.9);
    for x in [-9.0, -3.4, 3.4, 9.0] {
        b.pillar(x, 12.3, fh, false);
    }
    b.boxr(26.6, 0.34, 7.4, 0.0, fh + 0.17, 15.5, WOOD);
    b.hall_roof(0.0, 15.8, 15.5, 10.4, fh + 1.7, 2.7, 1.5, false, true);
    b.hall_roof(-11.3, 15.8, 11.0, 10.0, fh + 0.25, 2.3, 1.1, false, false);
    b.hall_roof(11.3, 15.8, 11.0, 10.0, fh + 0.25, 2.3, 1.1, false, false);
    b.boxr(15.0, 1.7, 0.3, 0.0, fh + 0.85, 15.8, TEAL);
    // side corridors round the courtyard
    for s in [-1.0_f32, 1.0] {
        b.wall(s * 16.0, -12.0, s * 16.0, 12.0, 3.9);
        let mut z = -10.0;
        while z <= 10.0 {
            b.pillar(s * 12.6, z, 3.9, false);
            z += 4.0;
        }
        b.boxr(3.9, 0.26, 24.0, s * 14.2, 4.03, 0.0, WOOD);
        b.hall_roof(s * 14.2, 0.0, 24.6, 6.2, 4.2, 1.5, 0.5, true, false);
    }
    // main hall: free-standing, a verandah of pillars, under a double roof
    let mh = 5.2;
    b.wall(-8.0, -6.0, 8.0, -6.0, mh);
    b.wall(-8.0, -6.0, -8.0, 4.0, mh);
    b.wall(8.0, -6.0, 8.0, 4.0, mh);
    b.wall(-8.0, 4.0, -3.0, 4.0, mh);
    b.wall(3.0, 4.0, 8.0, 4.0, mh);
    b.door(0.0, 4.0, 5.4, 4.3);
    for x in [-9.6_f32, -5.4, 5.4, 9.6] {
        b.pillar(x, 5.5, mh, x.abs() < 7.0);
    }
    for z in [1.5, -3.2] {
        for s in [-1.0_f32, 1.0] {
            b.pillar(s * 9.6, z, mh, false);
        }
    }
    b.boxr(20.0, 0.34, 12.8, 0.0, mh + 0.17, -0.6, WOOD);
    b.hall_roof(0.0, -0.6, 23.5, 16.0, mh + 0.3, 1.9, 1.2, false, false);
    b.boxr(14.5, 1.1, 8.4, 0.0, mh + 2.1, -0.6, TEAL);
    b.hall_roof(0.0, -0.6, 16.0, 10.6, mh + 2.6, 2.8, 1.9, false, true);
    // rear hall: walls on three sides, open to the courtyard
    let rh = 5.2;
    b.wall(-14.0, -19.0, 14.0, -19.0, rh);
    b.wall(-14.0, -19.0, -14.0, -12.0, rh);
    b.wall(14.0, -19.0, 14.0, -12.0, rh);
    b.wall(-16.0, -12.0, -14.0, -12.0, 3.9);
    b.wall(14.0, -12.0, 16.0, -12.0, 3.9);
    for x in [-10.0, -3.6, 3.6, 10.0] {
        b.pillar(x, -12.3, rh, false);
    }
    b.boxr(28.6, 0.34, 7.4, 0.0, rh + 0.17, -15.5, WOOD);
    b.hall_roof(0.0, -15.6, 31.5, 10.6, rh + 0.25, 2.7, 1.5, false, true);
    // bell tower and drum tower
    for s in [-1.0_f32, 1.0] {
        let (x, z, r) = (s * 9.3, 8.4, 1.5);
        b.wall(x - r, z - r, x + r, z - r, 5.4);
        b.wall(x - r, z + r, x + r, z + r, 5.4);
        b.wall(x - r, z - r, x - r, z + r, 5.4);
        b.wall(x + r, z - r, x + r, z + r, 5.4);
        b.boxr(3.5, 0.22, 3.5, x, 5.5, z, WOOD);
        b.tower_roof(x, z, 5.6);
    }
    // the bronze incense burner, on three legs under a little roof
    {
        let (x, z) = (0.0, 8.4);
        b.cyl(true, 1.15, 1.25, 0.34, 8, x, 0.17, z, GRANITE);
        for k in 0..3 {
            let a = k as f32 / 3.0 * std::f32::consts::TAU;
            b.boxp(
                0.2,
                0.56,
                0.2,
                x + a.cos() * 0.62,
                0.62,
                z + a.sin() * 0.62,
                BRONZE,
            );
        }
        b.cyl(true, 0.98, 0.72, 0.8, 10, x, 1.28, z, BRONZE);
        let m = b.at(x, 1.68, z) * Mat4::from_rotation_x(std::f32::consts::FRAC_PI_2);
        b.g.props.add(
            &torus(0.98, 0.07, 4, 10, std::f32::consts::TAU),
            m,
            hex(GOLD),
        );
        for s in [-1.0_f32, 1.0] {
            b.boxp(0.12, 0.42, 0.34, x + s * 1.05, 1.5, z, GOLD);
        }
        b.cyl(true, 0.72, 0.84, 0.1, 10, x, 1.7, z, 0x8f8878);
        for k in 0..9 {
            let a = k as f32 * 2.4;
            let d = 0.18 + (k % 3) as f32 * 0.2;
            b.boxp(
                0.025,
                0.48,
                0.025,
                x + a.cos() * d,
                1.95,
                z + a.sin() * d,
                0xa8522a,
            );
        }
        for k in 0..4 {
            let a = 0.785 + k as f32 * std::f32::consts::FRAC_PI_2;
            b.boxp(
                0.1,
                1.5,
                0.1,
                x + a.cos() * 1.05,
                2.45,
                z + a.sin() * 1.05,
                BRONZE,
            );
        }
        let m = b.at(x, 3.5, z) * Mat4::from_rotation_y(0.785);
        b.g.props.add(
            &cylinder_ex(0.0, 1.6, 0.8, 4, false, 0.0, std::f32::consts::TAU),
            m,
            hex(GREEN),
        );
        b.ball(true, 0.13, x, 3.98, z, GOLD);
        b.seg(x - 1.0, z - 1.0, x + 1.0, z - 1.0);
        b.seg(x + 1.0, z - 1.0, x + 1.0, z + 1.0);
        b.seg(x + 1.0, z + 1.0, x - 1.0, z + 1.0);
        b.seg(x - 1.0, z + 1.0, x - 1.0, z - 1.0);
    }
    // altars and donation boxes
    b.altar(0.0, -3.6, 4.8);
    b.altar(-6.0, -16.8, 3.6);
    b.altar(0.0, -16.8, 4.2);
    b.altar(6.0, -16.8, 3.6);
    for s in [-1.0_f32, 1.0] {
        let (x, z) = (s * 5.2, 14.4);
        b.boxp(1.0, 1.0, 0.7, x, 0.5, z, LACQUER);
        b.boxp(1.04, 0.08, 0.74, x, 1.02, z, GOLD);
        b.boxp(0.5, 0.03, 0.06, x, 1.07, z, 0x1a1a1a);
        b.seg(x - 0.5, z - 0.35, x + 0.5, z - 0.35);
        b.seg(x - 0.5, z + 0.35, x + 0.5, z + 0.35);
    }
    // lanterns: strings across the courtyard and a row along each front
    for x in [-5.6, 5.6] {
        let mut z = 5.8;
        while z <= 11.6 {
            b.lantern(x, 4.5, z);
            b.boxb(0.02, 0.02, 1.45, x, 4.8, z, 0x2a2a2a, 0.0);
            z += 1.45;
        }
    }
    let mut x = -7.4;
    while x <= 7.4 {
        b.lantern(x, 4.05, 20.1);
        b.lantern(x, 4.25, 5.9);
        x += 2.1;
    }
    // stone lions at the door
    for s in [-1.0_f32, 1.0] {
        let (x, z) = (s * 5.4, 21.0);
        let stone = 0xa29e94;
        b.boxp(1.2, 0.75, 1.2, x, 0.375, z, GRANITE_D);
        let m = b.at(x, 1.12, z) * Mat4::from_rotation_x(0.5);
        b.g.props.add(&capsule(0.3, 0.42, 2, 6), m, hex(stone));
        b.ball(true, 0.34, x, 1.68, z + 0.26, stone);
        b.ball(true, 0.2, x, 1.62, z + 0.54, 0x8a867c);
        for k in [-1.0_f32, 1.0] {
            b.boxp(0.17, 0.42, 0.2, x + k * 0.2, 0.96, z + 0.4, stone);
        }
        b.ball(true, 0.12, x - s * 0.3, 1.02, z + 0.56, GOLD);
        b.seg(x - 0.6, z - 0.6, x + 0.6, z - 0.6);
        b.seg(x + 0.6, z - 0.6, x + 0.6, z + 0.6);
        b.seg(x + 0.6, z + 0.6, x - 0.6, z + 0.6);
        b.seg(x - 0.6, z + 0.6, x - 0.6, z - 0.6);
    }
    // the arch (牌樓) where the square meets the road
    {
        let (z, ax) = (36.6, 4.0);
        for x in [-7.0_f32, -2.8, 2.8, 7.0] {
            b.cyl(
                false,
                0.34,
                0.38,
                5.2,
                8,
                ax + x,
                2.6,
                z,
                if x.abs() < 4.0 { 0x3f4240 } else { GRANITE },
            );
            b.boxb(0.92, 0.5, 0.92, ax + x, 0.25, z, GRANITE_D, 0.0);
            b.seg(ax + x - 0.4, z, ax + x + 0.4, z);
            b.seg(ax + x, z - 0.4, ax + x, z + 0.4);
        }
        b.boxb(14.8, 0.46, 0.62, ax, 5.1, z, TEAL, 0.0);
        b.boxb(14.8, 0.08, 0.66, ax, 4.86, z, GOLD, 0.0);
        b.boxb(14.8, 0.08, 0.66, ax, 5.34, z, GOLD, 0.0);
        b.boxb(4.4, 1.05, 0.26, ax, 4.24, z, LACQUER, 0.0);
        b.boxb(4.6, 0.08, 0.3, ax, 3.68, z, GOLD, 0.0);
        b.hall_roof(ax, z, 7.2, 2.9, 5.95, 0.95, 0.55, false, true);
        for s in [-1.0_f32, 1.0] {
            b.hall_roof(ax + s * 6.4, z, 5.4, 2.5, 5.42, 0.72, 0.34, false, false);
        }
        for x in [-6.2, -4.1, 4.1, 6.2] {
            b.lantern(ax + x, 4.35, z);
        }
    }
    outbreak_traces(&mut b);
    barter_stall(&mut b);
    g
}

/// The Zombie city's temple sheltered people in the first days of the
/// outbreak: sleeping mats, bags and water jugs under the side corridors, a
/// board of missing-person notes in the front hall, candles still burning on
/// the altars. None of it stops a walker except the board.
fn outbreak_traces(b: &mut B) {
    const MATS: [u32; 4] = [0x3f5f7a, 0x5d6b4a, 0x6e6a66, 0x7a4a3a];
    const BLANKETS: [u32; 4] = [0xb59a6a, 0x8a3a3a, 0x4a5a7a, 0xc8c0b0];
    for (i, s) in [-1.0_f32, 1.0].into_iter().enumerate() {
        for (k, z) in [-9.0_f32, -5.2, 1.6, 6.0].into_iter().enumerate() {
            let x = s * 14.3;
            let n = i * 4 + k;
            b.boxp(1.9, 0.05, 0.95, x, 0.055, z, MATS[n % 4]);
            // a rolled blanket at the head of the mat, a bag at its foot
            let m = b.at(x + s * 0.72, 0.2, z) * Mat4::from_rotation_x(std::f32::consts::FRAC_PI_2);
            b.g.props.add(
                &cylinder(0.15, 0.15, 0.85, 7),
                m,
                hex(BLANKETS[(n + 1) % 4]),
            );
            if n % 3 != 1 {
                b.boxp(0.42, 0.3, 0.28, x - s * 0.75, 0.2, z + 0.25, 0x2c3440);
            }
            if n % 2 == 0 {
                b.cyl(
                    true,
                    0.13,
                    0.13,
                    0.36,
                    7,
                    x - s * 0.6,
                    0.23,
                    z - 0.62,
                    0x9ec8e0,
                );
            }
        }
    }
    // the missing-person board against the front hall's west wall
    {
        let (x, z) = (-12.55, 15.6);
        b.boxp(0.08, 1.25, 1.9, x, 1.5, z, 0x8a6a44);
        b.boxp(0.1, 1.3, 0.06, x + 0.05, 0.65, z - 0.9, 0x4a3a2a);
        b.boxp(0.1, 1.3, 0.06, x + 0.05, 0.65, z + 0.9, 0x4a3a2a);
        for k in 0..14 {
            let (row, col) = (k / 5, k % 5);
            let tone = [0xf2eee4, 0xf4e8b8, 0xe8eef4][k % 3];
            let y = 1.95 - row as f32 * 0.4 + (k % 2) as f32 * 0.04;
            let dz = -0.72 + col as f32 * 0.36 + (row % 2) as f32 * 0.08;
            b.boxp(0.02, 0.28, 0.21, x + 0.05, y, z + dz, tone);
        }
        b.seg(x, z - 0.95, x, z + 0.95);
    }
    // candles on every altar (the flames glow with the lanterns)
    for (x, z, w) in [
        (0.0_f32, -3.6_f32, 4.8_f32),
        (-6.0, -16.8, 3.6),
        (0.0, -16.8, 4.2),
        (6.0, -16.8, 3.6),
    ] {
        for s in [-1.0_f32, 1.0] {
            let cx = x + s * (w / 2.0 - 0.35);
            b.cyl(true, 0.045, 0.05, 0.24, 6, cx, 1.23, z + 0.15, 0xf0e6d0);
            let m = b.at(cx, 1.39, z + 0.15);
            b.g.lamps.add(&sphere(0.04, 5, 3), m, hex(0xffc860));
        }
    }
}

/// Where the barter stall's customer stands, in temple coordinates: on the
/// square, in front of the table. `survival::TRADE_SPOTS[0]` is this point.
pub const STALL: Vec2 = Vec2::new(-8.2, 31.8);

/// The barter stall on the temple square (廟埕・以物易物): a table under a
/// striped tarp with what people trade now, crates behind it and a work lamp.
fn barter_stall(b: &mut B) {
    let (x, z0, z1) = (STALL.x - 1.4, STALL.y - 1.2, STALL.y + 1.2);
    let zc = (z0 + z1) / 2.0;
    // table and its legs
    b.boxp(0.8, 0.05, z1 - z0, x, 0.82, zc, 0x9a8f7a);
    for (dx, dz) in [(-0.34, -1.1), (0.34, -1.1), (-0.34, 1.1), (0.34, 1.1)] {
        b.boxp(0.04, 0.8, 0.04, x + dx, 0.4, zc + dz, 0x3a3a3a);
    }
    // canopy: four poles and a blue-and-white striped tarp sloping to the front
    for (dx, dz) in [(-1.0, -1.7), (1.0, -1.7), (-1.0, 1.7), (1.0, 1.7)] {
        b.cyl(true, 0.03, 0.03, 2.3, 5, x + dx, 1.15, zc + dz, 0x707070);
    }
    for k in 0..6 {
        let z = zc - 1.75 + (k as f32 + 0.5) * (3.5 / 6.0);
        let m = b.at(x, 2.36, z) * Mat4::from_rotation_z(-0.12);
        let c = if k % 2 == 0 { 0x2f5f9e } else { 0xe8e8e0 };
        b.g.props.add(&cuboid(2.3, 0.03, 3.5 / 6.0), m, hex(c));
    }
    // goods: cans, rice, cigarette cartons, water, batteries, a radio
    for k in 0..5 {
        b.cyl(
            true,
            0.055,
            0.055,
            0.12,
            7,
            x + 0.25,
            0.91,
            z0 + 0.25 + k as f32 * 0.11,
            0xb8402a,
        );
    }
    b.boxp(0.32, 0.22, 0.45, x - 0.1, 0.96, zc - 0.35, 0xeae4d4);
    b.boxp(0.3, 0.2, 0.42, x - 0.12, 0.96, zc + 0.15, 0xe2dccb);
    for k in 0..3 {
        b.boxp(
            0.22,
            0.06,
            0.1,
            x + 0.22,
            0.88 + k as f32 * 0.06,
            zc + 0.2,
            0xd8d0c0,
        );
    }
    for k in 0..4 {
        b.cyl(
            true,
            0.04,
            0.04,
            0.24,
            6,
            x + 0.22,
            0.97,
            zc + 0.55 + k as f32 * 0.1,
            0x8fc0e8,
        );
    }
    b.boxp(0.16, 0.05, 0.2, x + 0.25, 0.875, z1 - 0.3, 0x2a2a2a);
    b.boxp(0.3, 0.18, 0.12, x - 0.15, 0.94, z1 - 0.25, 0x3a4048);
    // a hand-lettered board along the front edge
    b.boxp(0.03, 0.34, 1.6, x + 0.42, 0.62, zc, 0xc8a878);
    // crates, a jerrycan and the trader's stool behind the table
    b.boxp(0.6, 0.45, 0.5, x - 0.85, 0.225, z0 + 0.3, 0x8a6a3e);
    b.boxp(0.6, 0.45, 0.5, x - 0.85, 0.675, z0 + 0.35, 0x7a5a32);
    b.boxp(0.6, 0.45, 0.5, x - 0.9, 0.225, z1 - 0.4, 0x8a6a3e);
    b.boxp(0.18, 0.42, 0.34, x - 0.75, 0.21, zc + 0.3, 0xa82a1e);
    b.cyl(
        true,
        0.17,
        0.15,
        0.42,
        8,
        x - 0.75,
        0.21,
        zc - 0.25,
        0xc83a2a,
    );
    // the work lamp under the tarp
    b.boxp(0.02, 0.3, 0.02, x, 2.15, zc, 0x2a2a2a);
    let m = b.at(x, 1.96, zc);
    b.g.lamps.add(&sphere(0.09, 6, 4), m, hex(0xffd27a));
    b.seg(x - 0.4, z0, x - 0.4, z1);
    b.seg(x + 0.4, z0, x + 0.4, z1);
    b.seg(x - 0.4, z0, x + 0.4, z0);
    b.seg(x - 0.4, z1, x + 0.4, z1);
}

/// The terracotta barrel-tile texture of the roofs (`tileTex`), 128 × 128.
pub fn tile_image() -> Vec<u8> {
    let n = 128usize;
    let mut px = vec![0u8; n * n * 4];
    for y in 0..n {
        for x in 0..n {
            // rounded ribs down the slope, one course across
            let f = (x % 16) as f32 / 16.0;
            let rib = if f < 0.35 {
                -0.55 + f / 0.35 * 0.83
            } else if f < 0.7 {
                0.28 - (f - 0.35) / 0.35 * 0.23
            } else {
                0.05 - (f - 0.7) / 0.3 * 0.6
            };
            let course = match y % 32 {
                0 | 1 => -0.42,
                2 | 3 => 0.14,
                _ => 0.0,
            };
            let noise =
                ((x as f32 * 12.9898 + y as f32 * 78.233).sin() * 43_758.547).fract() * 0.12 - 0.06;
            let k = 1.0 + rib * 0.5 + course + noise;
            let base = [0xb4 as f32, 0x62 as f32, 0x2c as f32];
            let i = (y * n + x) * 4;
            for c in 0..3 {
                px[i + c] = (base[c] * k).clamp(0.0, 255.0) as u8;
            }
            px[i + 3] = 255;
        }
    }
    px
}

/// The planned buildings the temple stands on (their centre lies on the temple or
/// its square), sorted by id.
pub fn replaced_ids(w: &WorldData) -> Vec<u32> {
    let mut ids: Vec<u32> = w
        .blds
        .iter()
        .filter(|b| clears_building(b.c))
        .map(|b| b.id)
        .collect();
    ids.sort_unstable();
    ids
}

/// First collider id of the temple (fortify uses 0x2_…, wreckage 0x3_…).
const COLLIDER_ID: u64 = 0x4_0000_0000;
/// Walls and trunks stop everything: taller than any shot or eye line.
const WALL_HEIGHT: f32 = 12.0;

/// A wall as a thin box: as thin as the zero-width planned walls it stands in for.
fn slab(id: u64, a: Vec2, b: Vec2, half: f32) -> DynamicCollider {
    let d = (b - a).normalize_or_zero();
    let n = Vec2::new(-d.y, d.x) * half;
    DynamicCollider {
        id,
        corners: [a - n, b - n, b + n, a + n],
        height: WALL_HEIGHT,
    }
}

/// The temple's walls, pillars and the banyan trunks on its square, as solid
/// colliders for `Obstacles` group 5 (the planned segments stay untouched).
pub fn colliders() -> Vec<DynamicCollider> {
    let mut out: Vec<DynamicCollider> = build(ORIGIN)
        .segs
        .into_iter()
        .filter(|(a, b)| a.distance(*b) > 1e-3)
        .enumerate()
        .map(|(i, (a, b))| slab(COLLIDER_ID + i as u64, a, b, 0.03))
        .collect();
    let base = COLLIDER_ID + out.len() as u64;
    for (k, p) in BANYANS.iter().enumerate() {
        let c = ORIGIN + *p;
        out.push(slab(
            base + k as u64,
            c - Vec2::X * 0.9,
            c + Vec2::X * 0.9,
            0.9,
        ));
    }
    out
}

/// Old banyans shading the square (local positions, from the Web landmark).
pub const BANYANS: [Vec2; 3] = [
    Vec2::new(-12.0, 27.0),
    Vec2::new(13.0, 26.0),
    Vec2::new(19.0, 34.0),
];

/// Each banyan's turn, size and tint, drawn as the Web draws them (its own
/// Park–Miller stream seeded with 11: turn, then scale, then tint per tree).
pub fn banyan_looks() -> [(f32, f32, f32); 3] {
    let mut sd: u64 = 11;
    let mut rr = || {
        sd = sd * 16807 % 2_147_483_647;
        sd as f32 / 2_147_483_647.0
    };
    std::array::from_fn(|_| {
        let turn = rr() * 6.0;
        let scale = 1.2 + rr() * 0.3;
        let tint = 0.9 + rr() * 0.2;
        (turn, scale, tint)
    })
}

/// Banyan `k`, placed, turned, sized and tinted as the Web does it.
fn banyan_parts(k: usize) -> super::build::Parts {
    let (turn, scale, tint) = banyan_looks()[k];
    let c = ORIGIN + BANYANS[k];
    let t = Mat4::from_scale_rotation_translation(
        Vec3::splat(scale),
        bevy::math::Quat::from_rotation_y(turn),
        Vec3::new(c.x, 0.0, c.y),
    );
    let mut parts = super::build::Parts::default();
    super::street::banyan(&mut parts, t, tint);
    parts
}

/// The three crowns in world space, each with a bounding sphere.
fn banyan_crowns() -> &'static [(MeshBuf, Vec3, f32); 3] {
    static CROWNS: std::sync::OnceLock<[(MeshBuf, Vec3, f32); 3]> = std::sync::OnceLock::new();
    CROWNS.get_or_init(|| {
        std::array::from_fn(|k| {
            let crown = banyan_parts(k)
                .0
                .remove(&super::build::Mat::Foliage)
                .unwrap_or_default();
            let (lo, hi) = crown.aabb();
            let centre = (lo + hi) / 2.0;
            let r = (hi - lo).length() / 2.0;
            (crown, centre, r)
        })
    })
}

/// Whether banyan `k`'s crown stands between the camera and the player at
/// `p`: the line from the player's chest toward the camera meets its leaves.
pub fn banyan_hides(k: usize, p: Vec2) -> bool {
    let (crown, centre, r) = &banyan_crowns()[k];
    let o = Vec3::new(p.x, 1.1, p.y);
    let d = crate::camera::CAM_OFFSET.normalize();
    let along = (*centre - o).dot(d).max(0.0);
    if (o + d * along).distance(*centre) > *r {
        return false;
    }
    crown.idx.chunks_exact(3).any(|t| {
        let [a, b, c] = [t[0], t[1], t[2]].map(|i| Vec3::from(crown.pos[i as usize]));
        // Möller–Trumbore, in front of the player only
        let (e1, e2) = (b - a, c - a);
        let h = d.cross(e2);
        let det = e1.dot(h);
        if det.abs() < 1e-7 {
            return false;
        }
        let f = 1.0 / det;
        let s = o - a;
        let u = f * s.dot(h);
        let q = s.cross(e1);
        let v = f * d.dot(q);
        (0.0..=1.0).contains(&u) && v >= 0.0 && u + v <= 1.0 && f * e2.dot(q) > 0.0
    })
}

/// The temple's meshes, and the cut that lowers its walls when the player is
/// inside them or behind them.
pub struct TemplePlugin;

/// A whole temple mesh. `casts`: it shades the city, so while the temple is
/// cut it moves to [`SHADOW_ONLY_LAYER`] instead of being hidden.
#[derive(bevy::prelude::Component)]
struct TempleWhole {
    casts: bool,
}

/// The same mesh as seen from inside (see [`cut_mesh`]); never casts.
#[derive(bevy::prelude::Component)]
struct TempleCutaway;

/// A banyan's crown. `faded`: the see-through copy drawn while it hides the
/// player; the solid one then only shades the square ([`SHADOW_ONLY_LAYER`]).
#[derive(bevy::prelude::Component)]
struct BanyanCrown {
    tree: usize,
    faded: bool,
}

/// Render layer of the whole temple while it is cut: no camera draws it, the
/// sun still does. The Web cuts only the colour pass, so its roofs keep
/// shading the halls and the courtyard you are standing in; this does the same.
pub const SHADOW_ONLY_LAYER: usize = 1;

impl bevy::prelude::Plugin for TemplePlugin {
    fn build(&self, app: &mut bevy::prelude::App) {
        use bevy::prelude::*;
        app.add_systems(Startup, spawn_temple)
            // the map materials exist once Startup has run
            .add_systems(PostStartup, spawn_banyans)
            .add_systems(PostUpdate, (cut_temple, fade_banyans));
    }
}

fn spawn_temple(
    mut commands: bevy::prelude::Commands,
    mut meshes: bevy::prelude::ResMut<bevy::prelude::Assets<bevy::prelude::Mesh>>,
    mut materials: bevy::prelude::ResMut<bevy::prelude::Assets<bevy::prelude::StandardMaterial>>,
    mut images: bevy::prelude::ResMut<bevy::prelude::Assets<bevy::prelude::Image>>,
) {
    use bevy::prelude::*;
    let g = build(ORIGIN);
    let mut img = Image::new(
        bevy::render::render_resource::Extent3d {
            width: 128,
            height: 128,
            depth_or_array_layers: 1,
        },
        bevy::render::render_resource::TextureDimension::D2,
        tile_image(),
        bevy::render::render_resource::TextureFormat::Rgba8UnormSrgb,
        bevy::asset::RenderAssetUsages::RENDER_WORLD,
    );
    img.sampler = bevy::image::ImageSampler::Descriptor(bevy::image::ImageSamplerDescriptor {
        address_mode_u: bevy::image::ImageAddressMode::Repeat,
        address_mode_v: bevy::image::ImageAddressMode::Repeat,
        ..bevy::image::ImageSamplerDescriptor::linear()
    });
    let tiles = materials.add(StandardMaterial {
        base_color_texture: Some(images.add(img)),
        perceptual_roughness: 0.42,
        metallic: 0.08,
        double_sided: true,
        cull_mode: None,
        ..default()
    });
    let body = materials.add(StandardMaterial {
        perceptual_roughness: 0.74,
        double_sided: true,
        cull_mode: None,
        ..default()
    });
    let props = materials.add(StandardMaterial {
        perceptual_roughness: 0.55,
        ..default()
    });
    let lamps = materials.add(StandardMaterial {
        perceptual_roughness: 0.5,
        emissive: LinearRgba::rgb(1.0, 0.29, 0.09) * 0.55,
        ..default()
    });
    let cut = [
        cut_mesh(&g.tiles),
        cut_mesh(&g.trim),
        cut_mesh(&g.body),
        cut_mesh(&g.lamps),
    ];
    let parts = [
        (g.tiles, MeshMaterial3d(tiles), true),
        (g.trim, MeshMaterial3d(body.clone()), true),
        (g.body, MeshMaterial3d(body), true),
        (g.lamps, MeshMaterial3d(lamps), false),
    ];
    for ((whole, material, casts), cut) in parts.into_iter().zip(cut) {
        let mut e = commands.spawn((
            TempleWhole { casts },
            Mesh3d(meshes.add(whole.into_mesh())),
            material.clone(),
            Transform::default(),
            Visibility::default(),
        ));
        if !casts {
            e.insert(bevy::light::NotShadowCaster);
        }
        if !cut.is_empty() {
            commands.spawn((
                TempleCutaway,
                Mesh3d(meshes.add(cut.into_mesh())),
                material,
                Transform::default(),
                Visibility::Hidden,
                bevy::light::NotShadowCaster,
            ));
        }
    }
    commands.spawn((
        Mesh3d(meshes.add(g.props.into_mesh())),
        MeshMaterial3d(props),
        Transform::default(),
        Visibility::default(),
    ));
}

/// The old banyans on the square (Web `trees.ts` `banyan`, at the Web's own
/// sizes). Each crown has a see-through twin for when it hides the player:
/// the Web cuts a hole round the player instead (`occlusion.ts`).
fn spawn_banyans(
    mut commands: bevy::prelude::Commands,
    mut meshes: bevy::prelude::ResMut<bevy::prelude::Assets<bevy::prelude::Mesh>>,
    mut materials: bevy::prelude::ResMut<bevy::prelude::Assets<bevy::prelude::StandardMaterial>>,
    mats: Option<bevy::prelude::Res<super::textures::MapMaterials>>,
) {
    use super::build::Mat;
    use bevy::prelude::*;
    let Some(mats) = mats else {
        return;
    };
    let leaves = super::material(&mats, Mat::Foliage);
    let faded = materials.get(&leaves).cloned().map(|mut m| {
        m.base_color = m.base_color.with_alpha(0.32);
        m.alpha_mode = AlphaMode::Blend;
        materials.add(m)
    });
    for k in 0..BANYANS.len() {
        let mut parts: Vec<_> = banyan_parts(k)
            .0
            .into_iter()
            .filter(|(_, m)| !m.is_empty())
            .collect();
        parts.sort_by_key(|(m, _)| *m);
        for (m, g) in parts {
            let mesh = meshes.add(g.into_mesh());
            if m != Mat::Foliage {
                commands.spawn((
                    Mesh3d(mesh),
                    MeshMaterial3d(super::material(&mats, m)),
                    Transform::default(),
                    Visibility::default(),
                ));
                continue;
            }
            commands.spawn((
                BanyanCrown {
                    tree: k,
                    faded: false,
                },
                Mesh3d(mesh.clone()),
                MeshMaterial3d(leaves.clone()),
                Transform::default(),
                Visibility::default(),
            ));
            if let Some(faded) = &faded {
                commands.spawn((
                    BanyanCrown {
                        tree: k,
                        faded: true,
                    },
                    Mesh3d(mesh),
                    MeshMaterial3d(faded.clone()),
                    Transform::default(),
                    Visibility::Hidden,
                    bevy::light::NotShadowCaster,
                ));
            }
        }
    }
}

/// A crown that hides the player turns see-through and keeps its shadow. (The
/// Web dithers a 6 m hole round the player instead; its crowns cover the same
/// ground, and on the square in front of the door they do cover the player.)
fn fade_banyans(
    mut commands: bevy::prelude::Commands,
    player: bevy::prelude::Query<
        &bevy::prelude::Transform,
        bevy::prelude::With<crate::player::Player>,
    >,
    mut crowns: bevy::prelude::Query<(
        bevy::prelude::Entity,
        &BanyanCrown,
        &mut bevy::prelude::Visibility,
    )>,
    mut was: bevy::prelude::Local<[bool; 3]>,
) {
    use bevy::camera::visibility::RenderLayers;
    use bevy::prelude::*;
    let Ok(p) = player.single().map(|t| t.translation.xz()) else {
        return;
    };
    let hidden: [bool; 3] = std::array::from_fn(|k| banyan_hides(k, p));
    if hidden == *was {
        return;
    }
    for (e, crown, mut v) in &mut crowns {
        let fade = hidden[crown.tree];
        if fade == was[crown.tree] {
            continue;
        }
        if crown.faded {
            v.set_if_neq(if fade {
                Visibility::Inherited
            } else {
                Visibility::Hidden
            });
        } else if fade {
            commands
                .entity(e)
                .insert(RenderLayers::layer(SHADOW_ONLY_LAYER));
        } else {
            commands.entity(e).remove::<RenderLayers>();
        }
    }
    *was = hidden;
}

/// Walking in lifts the roofs off, as in every other building (`landmarkCut`).
/// The camera looks down from +x +z ([`crate::camera::CAM_OFFSET`], an
/// orthographic view). The temple hides the player when that line of sight
/// crosses the walls' box below the highest ridge.
pub fn hides_player(p: Vec2) -> bool {
    let d = crate::camera::CAM_OFFSET.normalize();
    let mut q = Vec3::new(p.x, 1.1, p.y);
    while q.y < 13.5 {
        if in_cut_box(Vec2::new(q.x, q.z)) {
            return true;
        }
        q += d * 0.5;
    }
    false
}

/// Inside the walls, or hidden behind them: the whole temple goes shadow-only
/// and its cut version is drawn instead (Web `landmarkCut` / occlusion).
#[allow(clippy::type_complexity)]
fn cut_temple(
    mut commands: bevy::prelude::Commands,
    player: bevy::prelude::Query<
        &bevy::prelude::Transform,
        bevy::prelude::With<crate::player::Player>,
    >,
    mut whole: bevy::prelude::Query<(
        bevy::prelude::Entity,
        &TempleWhole,
        &mut bevy::prelude::Visibility,
    )>,
    mut cutaway: bevy::prelude::Query<
        &mut bevy::prelude::Visibility,
        (
            bevy::prelude::With<TempleCutaway>,
            bevy::prelude::Without<TempleWhole>,
        ),
    >,
    mut was: bevy::prelude::Local<bool>,
) {
    use bevy::camera::visibility::RenderLayers;
    use bevy::prelude::*;
    let cut = player.single().is_ok_and(|t| {
        let p = t.translation.xz();
        inside_walls(p) || hides_player(p)
    });
    if cut == *was && !whole.is_empty() {
        return;
    }
    *was = cut;
    for (e, w, mut v) in &mut whole {
        if w.casts {
            v.set_if_neq(Visibility::Inherited);
            if cut {
                commands
                    .entity(e)
                    .insert(RenderLayers::layer(SHADOW_ONLY_LAYER));
            } else {
                commands.entity(e).remove::<RenderLayers>();
            }
        } else {
            v.set_if_neq(if cut {
                Visibility::Hidden
            } else {
                Visibility::Inherited
            });
        }
    }
    for mut v in &mut cutaway {
        v.set_if_neq(if cut {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_temple_replaces_its_buildings_only_at_runtime() {
        let w = super::super::world();
        assert!(!w.replaced.is_empty());
        assert_eq!(w.replaced, replaced_ids(w));
        for &id in &w.replaced {
            let b = &w.blds[id as usize];
            // the planned building is untouched (ids, doors and walls stay audited)
            assert_eq!(b.id, id);
            assert!(clears_building(b.c));
            assert!(
                w.bld_at(b.c).is_some_and(|x| x.id == id) || !super::super::data::pip(b.c, &b.pts)
            );
            // but nobody meets it
            assert!(w.live_bld_at(b.c).is_none_or(|x| !w.is_replaced(x.id)));
            assert!(!w.live_blds_in(b.min, b.max).contains(&id));
        }
        assert!(w.live_bld_at(ORIGIN).is_none());
        // a building next to the temple is still there
        let other = w
            .blds
            .iter()
            .find(|b| !w.is_replaced(b.id) && b.c.distance(ORIGIN) < 80.0)
            .unwrap();
        assert!(!w.live_blds_in(other.min, other.max).is_empty());
    }

    #[test]
    fn temple_walls_stand_and_the_old_blocks_are_gone() {
        let w = super::super::world();
        let obstacles = super::super::Obstacles::new(w.clone());
        // the courtyard and the square are open ground
        assert!(!obstacles.blocked(ORIGIN + Vec2::new(0.0, 8.5), 0.35));
        assert!(!obstacles.blocked(ORIGIN + Vec2::new(0.0, 28.0), 0.35));
        // every temple wall stops a walker and a bullet
        let g = build(ORIGIN);
        let (a, b) = g
            .segs
            .iter()
            .find(|(a, b)| a.distance(*b) > 2.0)
            .copied()
            .unwrap();
        let mid = (a + b) / 2.0;
        assert!(obstacles.blocked(mid, 0.3));
        let n = (b - a).perp().normalize();
        assert!(!obstacles.los(mid + n * 1.0, mid - n * 1.0));
        // where an old block stood outside the walls there is only ground now
        let free = w.replaced.iter().find_map(|&id| {
            let b = &w.blds[id as usize];
            (0..400).find_map(|k| {
                let p = Vec2::new(
                    b.min.x + (k % 20) as f32 / 19.0 * (b.max.x - b.min.x),
                    b.min.y + (k / 20) as f32 / 19.0 * (b.max.y - b.min.y),
                );
                (super::super::data::pip(p, &b.pts)
                    && !keep_out(p)
                    && w.live_bld_at(p).is_none()
                    && obstacles.collide(p, 0.35).distance(p) < 1e-3)
                    .then_some(p)
            })
        });
        let p = free.expect("open ground on a replaced footprint");
        assert!(w.bld_at(p).is_some(), "the planned building is still there");
        assert!(!obstacles.blocked(p, 0.35));
    }

    #[test]
    fn offerings_are_real_items_and_do_not_reroll() {
        for c in &CONTS {
            assert!(
                inside_walls(ORIGIN + c.p),
                "{} sits inside the temple",
                c.id
            );
            for (key, n) in c.items {
                assert!(crate::inventory::item(key).is_some(), "{key}");
                assert!(*n > 0);
            }
            assert_eq!(fixed_loot(c.id), Some(c.items));
        }
        assert!(fixed_loot("c4").is_none());
    }

    #[test]
    fn the_altars_are_reached_through_the_main_door() {
        let w = super::super::world();
        let g = build(ORIGIN);
        assert!(g.segs.len() > 100);
        assert!(
            !g.tiles.is_empty() && !g.body.is_empty() && !g.props.is_empty() && !g.lamps.is_empty()
        );
        let obs = super::super::Obstacles::new(w.clone());
        for c in &CONTS {
            assert!(!obs.blocked(ORIGIN + c.p, 0.3), "{}", c.id);
        }
        let square = ORIGIN + Vec2::new(0.0, 26.0);
        assert!(
            obs.los(square, ORIGIN + Vec2::new(0.0, 16.0)),
            "through the main door"
        );
    }

    #[test]
    fn roofs_cover_the_halls_but_not_the_courtyard() {
        assert!(under_roof(ORIGIN + Vec2::new(0.0, 15.0)));
        assert!(under_roof(ORIGIN + Vec2::new(0.0, 0.0)));
        assert!(!under_roof(ORIGIN + Vec2::new(0.0, 9.5)), "courtyard");
        assert!(inside_walls(ORIGIN + Vec2::new(10.0, -15.0)));
        assert!(!inside_walls(ORIGIN + Vec2::new(0.0, 25.0)));
    }

    #[test]
    fn colliders_have_their_own_id_range() {
        let cols = colliders();
        assert!(cols.len() > BANYANS.len());
        assert!(
            cols.iter()
                .all(|c| c.id >= COLLIDER_ID && c.id < COLLIDER_ID + 0x1_0000_0000)
        );
        let mut ids: Vec<_> = cols.iter().map(|c| c.id).collect();
        ids.dedup();
        assert_eq!(ids.len(), cols.len());
        for c in &cols {
            for p in c.corners {
                assert!(p.distance(ORIGIN) < REACH - 0.5, "{p:?} beyond REACH");
            }
        }
    }

    #[test]
    fn walking_in_cuts_everything_above_the_cut_inside_the_walls_only() {
        let g = build(ORIGIN);
        // a hair inside what the Web discards
        let shrunk = |q: Vec2| {
            let l = (q - ORIGIN).abs();
            l.x < CUT_HALF.x - 1e-3 && l.y < CUT_HALF.y - 1e-3
        };
        let gone = |p: Vec3| {
            let q = Vec2::new(p.x, p.z);
            p.y > CUT_Y + 1e-3 && (shrunk(q) || shrunk(q - view_shear() * p.y))
        };
        for (name, whole) in [
            ("tiles", &g.tiles),
            ("trim", &g.trim),
            ("body", &g.body),
            ("lamps", &g.lamps),
        ] {
            let cut = cut_mesh(whole);
            assert!(
                !cut.pos.iter().any(|&p| gone(Vec3::from(p))),
                "{name} keeps what the Web cuts"
            );
            // what is left above the cut lies beside it, not across it
            for t in cut.idx.chunks_exact(3) {
                let c = t
                    .iter()
                    .map(|&i| Vec3::from(cut.pos[i as usize]))
                    .sum::<Vec3>()
                    / 3.0;
                assert!(!gone(c), "{name} keeps {c:?}");
            }
            assert_eq!(cut.pos.len(), cut.nrm.len());
            assert_eq!(cut.pos.len(), cut.uv.len());
            assert_eq!(cut.pos.len(), cut.col.len());
        }
        // the eaves over the square in front go; the arch's roof and the rear
        // hall's roof (it hides nothing) stay
        assert!(cut_away(Vec3::new(ORIGIN.x, 5.0, ORIGIN.y + 21.0)));
        assert!(cut_away(Vec3::new(ORIGIN.x + 17.5, 4.0, ORIGIN.y)));
        assert!(!cut_away(Vec3::new(ORIGIN.x + 4.0, 6.0, ORIGIN.y + 30.0)));
        assert!(!cut_away(Vec3::new(ORIGIN.x, 8.0, ORIGIN.y - 21.0)));
        let tiles = cut_mesh(&g.tiles);
        assert!(
            tiles
                .pos
                .iter()
                .any(|p| !in_cut_box(Vec2::new(p[0], p[2])) && p[1] > 4.0),
            "the arch keeps its tiles"
        );
        // low walls stand: the body still reaches the cut height inside the box
        let body = cut_mesh(&g.body);
        let low_wall = body
            .pos
            .iter()
            .filter(|p| in_cut_box(Vec2::new(p[0], p[2])) && (p[1] - CUT_Y).abs() < 1e-3)
            .count();
        assert!(low_wall > 100, "only {low_wall} vertices on the cut line");
    }

    #[test]
    fn the_temple_is_cut_inside_and_behind_it_not_from_the_square() {
        assert!(inside_walls(ORIGIN + Vec2::new(3.0, 8.4)));
        assert!(
            !hides_player(ORIGIN + Vec2::new(0.0, 26.0)),
            "the square in front"
        );
        assert!(
            !hides_player(ORIGIN + Vec2::new(24.0, 0.0)),
            "beside it, camera side"
        );
        assert!(
            hides_player(ORIGIN + Vec2::new(-19.0, 0.0)),
            "behind the west wall"
        );
        assert!(
            hides_player(ORIGIN + Vec2::new(0.0, -22.0)),
            "behind the rear hall"
        );
        assert!(
            !hides_player(ORIGIN + Vec2::new(0.0, -40.0)),
            "well behind it"
        );
    }

    #[test]
    fn the_banyans_are_the_webs_old_trees_and_fade_over_the_player() {
        // the Web's stream: turn in [0, 6), scale 1.2..1.5, tint 0.9..1.1
        let looks = banyan_looks();
        for (turn, scale, tint) in looks {
            assert!((0.0..6.0).contains(&turn));
            assert!((1.2..=1.5).contains(&scale));
            assert!((0.9..=1.1).contains(&tint));
        }
        assert_ne!(looks[0], looks[1]);
        // crowns wider than a street tree is tall
        for (k, (_, centre, r)) in banyan_crowns().iter().enumerate() {
            assert!(*r > 7.0 && centre.y > 5.0, "{k}: {centre:?} {r}");
            let trunk = ORIGIN + BANYANS[k];
            // behind the trunk the player is hidden; on the camera side, or
            // trading at the stall, not
            assert!(banyan_hides(k, trunk - Vec2::new(1.0, 1.0)), "{k}");
            assert!(!banyan_hides(k, trunk + Vec2::new(8.0, 8.0)), "{k}");
            assert!(!banyan_hides(k, ORIGIN + STALL), "{k}");
        }
        let mut parts = super::super::build::Parts::default();
        super::super::street::banyan(&mut parts, Mat4::IDENTITY, 1.0);
        assert!(parts.0.contains_key(&super::super::build::Mat::Foliage));
        assert!(parts.0.contains_key(&super::super::build::Mat::VCol));
    }

    #[test]
    fn the_barter_stall_stands_on_the_square_where_you_trade() {
        let w = super::super::world();
        let obstacles = super::super::Obstacles::new(w.clone());
        let spot = Vec2::from_array(crate::survival::TRADE_SPOTS[0].pos);
        assert!(spot.distance(ORIGIN + STALL) < 1e-3);
        assert!(keep_out(spot), "no parked car or wreck on it");
        assert!(!inside_walls(spot));
        assert!(!obstacles.blocked(spot, 0.35), "the customer has room");
        assert_eq!(crate::survival::trade_at(spot.to_array()), Some(0));
        // the table stops you walking through it
        let customer = ORIGIN + STALL;
        let behind = customer - Vec2::X * 2.8;
        let moved = obstacles.move_circle(customer, behind, 0.3);
        assert!(
            moved.distance(behind) > 1.0,
            "walked through the table to {moved:?}"
        );
        // the path from the square to the front door is still clear
        assert!(obstacles.los(ORIGIN + Vec2::new(1.5, 34.0), ORIGIN + Vec2::new(1.5, 22.0)));
    }

    /// Infected navigation only reads fixed walls. The temple's walls are
    /// overlay colliders, so a hunter outside must still see them, find no
    /// straight line through the front hall's wall, and walk in by a door.
    #[test]
    fn the_infected_walk_in_through_a_door_not_through_the_wall() {
        use crate::outbreak::nav::FlowField;
        let w = super::super::world();
        let obstacles = super::super::Obstacles::new(w.clone());
        let g = build(ORIGIN);
        let (a, b) = g
            .segs
            .iter()
            .find(|(a, b)| a.distance(*b) > 2.0)
            .copied()
            .unwrap();
        assert!(
            !obstacles.static_clear((a + b) / 2.0, 0.3),
            "a wall is not open ground"
        );
        // the main door is a straight way in; the front hall's walls are not
        let door = ORIGIN + Vec2::new(1.5, 34.0);
        assert!(obstacles.los_static(door, ORIGIN + Vec2::new(1.5, 11.0)));
        let target = ORIGIN + Vec2::new(3.0, 9.0);
        let field = FlowField::build(&obstacles, target, 40.0, 1.5);
        for start in [Vec2::new(12.0, 30.0), Vec2::new(-12.0, 31.0)] {
            let start = ORIGIN + start;
            assert!(
                obstacles.static_clear(start, 0.3),
                "{start:?} is open square"
            );
            assert!(
                !obstacles.los_static(start, target),
                "the front hall's wall stands between {start:?} and the courtyard"
            );
            let mut p = start;
            let mut arrived = false;
            for _ in 0..400 {
                if p.distance(target) < 1.5 {
                    arrived = true;
                    break;
                }
                let Some(dir) = field.direction(p, &obstacles) else {
                    break;
                };
                p = obstacles.move_circle(p, p + dir * 0.5, 0.3);
            }
            assert!(arrived, "stuck walking from {start:?}, reached {p:?}");
        }
    }
}
