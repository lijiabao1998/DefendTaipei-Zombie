//! The Web's building cut for the walk-in landmarks (`occlusion.ts`, `uCutMe`,
//! driven by `District.landmarkCut` and `huaxi.cut`), shared by the Longshan
//! Temple, 西門紅樓, 剝皮寮 and the 華西街 night market.
//!
//! While the player is inside a landmark's cut box, the Web discards every
//! fragment of its cut materials above 1.5 m that either lies inside that box
//! or hides a floor point of the box from the camera (the view ray followed
//! down to the ground). The second rule also takes the eaves, gables and
//! upper storeys between the camera and the room you stand in. Furniture is
//! never cut. The camera's offset is fixed, so here the same region is
//! clipped out of each mesh once, when it is built ([`Cut::mesh`]).

use bevy::math::{Mat4, Vec2, Vec3, Vec4};

use crate::geom::MeshBuf;

/// Height above which the cut takes everything in its region (Web
/// `setBuildingCut(box)` default `y = 1.5`).
pub const CUT_Y: f32 = 1.5;

/// How far a point 1 m up shifts along the ground when it is followed down
/// the (orthographic) view direction to the floor.
pub fn view_shear() -> Vec2 {
    let c = crate::camera::CAM_OFFSET;
    Vec2::new(c.x, c.z) / c.y
}

/// A cut box on the ground, axis-aligned (Web `ub` with `U = (1, 0)`): `lo`
/// and `hi` corners in the coordinates of the meshes it cuts.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Cut {
    pub lo: Vec2,
    pub hi: Vec2,
}

impl Cut {
    /// The Web's `[umin, umax, vmin, vmax]` around `origin`.
    pub const fn ub(origin: Vec2, ub: [f32; 4]) -> Self {
        Self {
            lo: Vec2::new(origin.x + ub[0], origin.y + ub[2]),
            hi: Vec2::new(origin.x + ub[1], origin.y + ub[3]),
        }
    }

    /// The same box, moved by `by` (world box → mesh-local box).
    pub fn shifted(self, by: Vec2) -> Self {
        Self {
            lo: self.lo + by,
            hi: self.hi + by,
        }
    }

    /// Inside the box (strictly, as the Web's test).
    pub fn contains(&self, p: Vec2) -> bool {
        p.x > self.lo.x && p.x < self.hi.x && p.y > self.lo.y && p.y < self.hi.y
    }

    /// What the Web's cut discards at `p` while it is on: above [`CUT_Y`], a
    /// fragment inside the box, or one that hides a floor point of the box.
    pub fn cuts(&self, p: Vec3) -> bool {
        let xz = Vec2::new(p.x, p.z);
        p.y > CUT_Y && (self.contains(xz) || self.contains(xz - view_shear() * p.y))
    }

    /// The landmark stands between the iso camera (at +x +z) and a player at
    /// `p`: the line from the chest toward the camera crosses the box below
    /// `top`. This is the native stand-in for the Web's occlusion cylinder.
    pub fn hides(&self, p: Vec2, top: f32) -> bool {
        let d = crate::camera::CAM_OFFSET.normalize();
        let mut q = Vec3::new(p.x, 1.1, p.y);
        while q.y < top {
            if self.contains(Vec2::new(q.x, q.z)) {
                return true;
            }
            q += d * 0.5;
        }
        false
    }

    /// `m` as seen from inside, as the Web draws it: whatever [`Cut::cuts`]
    /// says is gone. Triangles are clipped exactly at the cut height, at the
    /// box and at the box's slanted column toward the camera, so what lies
    /// clear of both keeps its shape.
    pub fn mesh(&self, m: &MeshBuf) -> MeshBuf {
        self.mesh_along(m, view_shear())
    }

    /// [`Cut::mesh`] for a view ray that shifts by `k` along the ground per
    /// metre down, in the mesh's own coordinates.
    fn mesh_along(&self, m: &MeshBuf, k: Vec2) -> MeshBuf {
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
        let (lo, hi) = (self.lo, self.hi);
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
        for t in m.idx.as_chunks::<3>().0 {
            let vs = [get(t[0]), get(t[1]), get(t[2])];
            let min = vs[0].p.min(vs[1].p).min(vs[2].p);
            let max = vs[0].p.max(vs[1].p).max(vs[2].p);
            // the box and its column reach at most this far (the column leans by k)
            let lean = k * max.y.max(0.0);
            let (rlo, rhi) = (lo + lean.min(Vec2::ZERO), hi + lean.max(Vec2::ZERO));
            let near = max.x > rlo.x && min.x < rhi.x && max.z > rlo.y && min.z < rhi.y;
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
}

/// A cut box turned on the ground: the Web's `{ O, U, ub }` for any `U`, with
/// `v` along `(-U.z, U.x)` as in the shader (`cutV = dot(q, vec2(-U.y, U.x))`).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct TurnedCut {
    pub o: Vec2,
    pub u: Vec2,
    /// `[umin, umax] × [vmin, vmax]` in the box's own coordinates.
    pub ub: Cut,
}

impl TurnedCut {
    pub fn new(o: Vec2, u: Vec2, ub: [f32; 4]) -> Self {
        Self {
            o,
            u: u.normalize(),
            ub: Cut::ub(Vec2::ZERO, ub),
        }
    }

    fn v(&self) -> Vec2 {
        Vec2::new(-self.u.y, self.u.x)
    }

    /// A ground point in the box's coordinates (`u`, `v`).
    pub fn local(&self, p: Vec2) -> Vec2 {
        let d = p - self.o;
        Vec2::new(d.dot(self.u), d.dot(self.v()))
    }

    pub fn contains(&self, p: Vec2) -> bool {
        self.ub.contains(self.local(p))
    }

    /// See [`Cut::cuts`].
    pub fn cuts(&self, p: Vec3) -> bool {
        let xz = Vec2::new(p.x, p.z);
        p.y > CUT_Y && (self.contains(xz) || self.contains(xz - view_shear() * p.y))
    }

    /// Where the line from a player at `p` toward the camera first crosses the
    /// box below `top`, in the box's coordinates (see [`Cut::hides`]).
    pub fn hides(&self, p: Vec2, top: f32) -> Option<Vec2> {
        let d = crate::camera::CAM_OFFSET.normalize();
        let mut q = Vec3::new(p.x, 1.1, p.y);
        while q.y < top {
            let l = self.local(Vec2::new(q.x, q.z));
            if self.ub.contains(l) {
                return Some(l);
            }
            q += d * 0.5;
        }
        None
    }

    /// See [`Cut::mesh`]: the mesh is turned into the box's frame (`u` → +x,
    /// `v` → +z), clipped there, and turned back.
    pub fn mesh(&self, m: &MeshBuf) -> MeshBuf {
        let (u, v) = (self.u, self.v());
        let into = Mat4::from_cols(
            Vec4::new(u.x, 0.0, v.x, 0.0),
            Vec4::new(0.0, 1.0, 0.0, 0.0),
            Vec4::new(u.y, 0.0, v.y, 0.0),
            Vec4::new(-self.o.dot(u), 0.0, -self.o.dot(v), 1.0),
        );
        let mut local = MeshBuf::default();
        local.add(m, into, [1.0; 4]);
        let k = view_shear();
        let cut = self.ub.mesh_along(&local, Vec2::new(k.dot(u), k.dot(v)));
        let mut out = MeshBuf::default();
        out.add(&cut, into.inverse(), [1.0; 4]);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cut_keeps_low_walls_and_what_stands_clear_of_its_column() {
        let cut = Cut::ub(Vec2::ZERO, [-5.0, 5.0, -4.0, 4.0]);
        // a wall across the box, 6 m tall, and another well to the north-west
        let mut m = MeshBuf::default();
        m.add(
            &crate::geom::cuboid(10.0, 6.0, 0.4),
            crate::geom::at(0.0, 3.0, 0.0),
            [1.0; 4],
        );
        m.add(
            &crate::geom::cuboid(4.0, 6.0, 0.4),
            crate::geom::at(-20.0, 3.0, -20.0),
            [1.0; 4],
        );
        let out = cut.mesh(&m);
        for p in &out.pos {
            let p = Vec3::from(*p);
            let shrunk = Cut {
                lo: cut.lo + 0.01,
                hi: cut.hi - 0.01,
            };
            assert!(!(p.y > CUT_Y + 0.01 && shrunk.cuts(p)), "{p:?} survived");
        }
        // the low part of the wall stays, and the far wall keeps its full height
        assert!(
            out.pos
                .iter()
                .any(|p| (p[1] - CUT_Y).abs() < 1e-4 && p[2].abs() < 0.3)
        );
        assert!(out.pos.iter().any(|p| p[1] == 6.0 && p[0] < -17.0));
        // standing behind the box (on the far side from the camera) it hides you
        assert!(cut.hides(Vec2::new(0.0, -6.0), 8.0));
        assert!(!cut.hides(Vec2::new(0.0, 9.0), 8.0));
        assert!(cut.contains(Vec2::ZERO) && !cut.contains(Vec2::new(5.0, 0.0)));
    }

    #[test]
    fn a_turned_cut_takes_the_same_region_as_the_web_shader() {
        // a box 30 m along a street running north-north-east, off the origin
        let u = Vec2::new(0.35, 1.0).normalize();
        let cut = TurnedCut::new(Vec2::new(40.0, -12.0), u, [-2.5, 32.5, -3.6, 5.2]);
        let mut m = MeshBuf::default();
        // a 2 m grid of tall posts around the box
        for i in -6..22 {
            for j in -8..8 {
                let p = Vec2::new(40.0, -12.0) + u * (i as f32 * 2.0) + cut.v() * (j as f32 * 1.3);
                m.add(
                    &crate::geom::cuboid(0.3, 8.0, 0.3),
                    crate::geom::at(p.x, 4.0, p.y),
                    [1.0; 4],
                );
            }
        }
        let out = cut.mesh(&m);
        assert!(out.pos.len() > m.pos.len() / 2);
        let shrunk = TurnedCut {
            ub: Cut {
                lo: cut.ub.lo + 0.02,
                hi: cut.ub.hi - 0.02,
            },
            ..cut
        };
        let mut low = 0;
        for t in out.idx.as_chunks::<3>().0 {
            let c = t
                .iter()
                .map(|&i| Vec3::from(out.pos[i as usize]))
                .sum::<Vec3>()
                / 3.0;
            assert!(!(c.y > CUT_Y + 0.02 && shrunk.cuts(c)), "{c:?} survived");
            low += usize::from(c.y < CUT_Y);
        }
        assert!(low > 0);
        // a post well clear of the box and its column keeps its full height
        assert!(out.pos.iter().any(|p| p[1] == 8.0));
        // the winding survives the turn there and back: normals still face out
        for t in out.idx.as_chunks::<3>().0 {
            let [a, b, c] = [0, 1, 2].map(|k| Vec3::from(out.pos[t[k] as usize]));
            let n = (b - a).cross(c - a);
            if n.length() > 1e-6 {
                assert!(n.dot(Vec3::from(out.nrm[t[0] as usize])) > 0.0);
            }
        }
        // behind the box (away from the camera) it hides you; in front it does not
        let o = Vec2::new(40.0, -12.0) + u * 10.0;
        assert!(cut.hides(o + cut.v() * 8.0, 9.0).is_some());
        assert!(cut.hides(o - cut.v() * 8.0, 9.0).is_none());
    }
}
