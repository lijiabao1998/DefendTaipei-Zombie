//! 白面人 model: a port of `makeRig` (src/npc/human.ts) and the character-rig kit — the
//! faceless glossy mannequin, built from lathes / cylinders / spheres / boxes per joint, with the
//! soldier gear (plate carrier, pouches, radio, helmet, goggles) and the profession outfits
//! (office, student, courier, nurse, tech), plus the firearms.ts gun models.
//!
//! Geometry is merged to one mesh per joint and material (skin / cloth), like `Parts.build`.

use bevy::prelude::*;
use std::f32::consts::{PI, TAU};

use crate::geom::{self, MeshBuf, hex, scale_col, trs};

/// Joints, in hierarchy order (a parent always comes first).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(usize)]
pub enum J {
    Body,
    Hips,
    Spine,
    Chest,
    Neck,
    Head,
    UaL,
    LaL,
    HandL,
    UaR,
    LaR,
    HandR,
    ThL,
    ShL,
    FtL,
    ThR,
    ShR,
    FtR,
    Weapon,
    GunInner,
}

pub const JOINTS: usize = 20;

pub const SKIN: u32 = 0xf1eee8;

/// Shared garment families from character-rig `pickFabrics` / `fabric.ts`.
/// Geometry remains merged per joint and family, as in the original `Parts`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Fabric {
    Cotton,
    Denim,
    Plaid,
    Leather,
    Gear,
}

impl Fabric {
    pub const ALL: [Self; 5] = [
        Self::Cotton,
        Self::Denim,
        Self::Plaid,
        Self::Leather,
        Self::Gear,
    ];

    pub fn roughness(self) -> f32 {
        match self {
            Self::Cotton => 0.9,
            Self::Denim => 0.82,
            Self::Plaid => 0.88,
            Self::Leather => 0.45,
            Self::Gear => 0.85,
        }
    }
}

fn fabrics(o: &RigOpts) -> [Fabric; 3] {
    let bluish = |color: u32| (color & 0xff) > ((color >> 16) & 0xff) + 12;
    let civilian = !o.soldier && o.outfit.is_empty();
    [
        if o.soldier {
            Fabric::Gear
        } else if civilian && (o.top >> 3).is_multiple_of(3) {
            Fabric::Plaid
        } else {
            Fabric::Cotton
        },
        if o.soldier {
            Fabric::Gear
        } else if bluish(o.bottom) && o.outfit.is_empty() {
            Fabric::Denim
        } else {
            Fabric::Cotton
        },
        if o.jacket.is_some_and(bluish) {
            Fabric::Denim
        } else {
            Fabric::Cotton
        },
    ]
}

#[derive(Clone, Debug, PartialEq)]
pub struct RigOpts {
    pub female: bool,
    pub top: u32,
    pub bottom: u32,
    pub shoes: u32,
    pub soldier: bool,
    pub jacket: Option<u32>,
    pub pack: Option<u32>,
    pub outfit: &'static str,
    /// Gun id held (firearms.ts spec), "" for none.
    pub gun: &'static str,
    /// Equipped armor item ids ("mhelmet" | "helmet" | "rochelm", "pvest" | "vest" | "rocvest").
    pub helmet: &'static str,
    pub vest: &'static str,
}

impl RigOpts {
    /// SOLDIER_OPTS of main.ts.
    pub fn soldier(gun: &'static str) -> Self {
        Self {
            female: false,
            top: 0x55603c,
            bottom: 0x4a5434,
            shoes: 0x1a1a1a,
            soldier: true,
            jacket: None,
            pack: None,
            outfit: "",
            gun,
            helmet: "",
            vest: "",
        }
    }
    /// A cache key for the built meshes.
    pub fn key(&self) -> String {
        format!(
            "{}|{:06x}|{:06x}|{:06x}|{}|{:?}|{:?}|{}|{}|{}|{}",
            self.female as u8,
            self.top,
            self.bottom,
            self.shoes,
            self.soldier as u8,
            self.jacket,
            self.pack,
            self.outfit,
            self.gun,
            self.helmet,
            self.vest
        )
    }
}

/// Built model: joint rest offsets (parent-relative), geometry per joint, leg lengths.
pub struct RigModel {
    pub parent: [Option<J>; JOINTS],
    pub offset: [Vec3; JOINTS],
    /// Rest rotations (weapon pitch and the office briefcase's carrying arm).
    pub rest_rot: [Quat; JOINTS],
    pub skin: Vec<(J, MeshBuf)>,
    pub cloth: Vec<(J, MeshBuf)>,
    /// One garment family per entry of `cloth`; portraits can still use its
    /// combined vertex colours without allocating additional render passes.
    pub cloth_fabric: Vec<Fabric>,
    pub gun: Option<MeshBuf>,
    pub muzzle: Vec3,
    pub lt: f32,
    pub ls: f32,
}

/// shared mannequin proportions (character-rig `bodyDims`).
pub fn body_dims(female: bool) -> (f32, f32, f32) {
    let k = if female { 0.95 } else { 1.0 };
    let (lt, ls) = (0.45 * k, 0.43 * k);
    (lt, ls, lt + ls + 0.075)
}

struct Kit {
    skin: Vec<MeshBuf>,
    cloth: Vec<Vec<MeshBuf>>,
    fabric: Fabric,
    /// LOD detail is merged in too (phones get the whole mannequin; the detail is tiny).
    skin_c: [f32; 4],
}

impl Kit {
    fn put(v: &mut [MeshBuf], j: J, g: MeshBuf, c: u32, p: [f32; 3], r: [f32; 3], s: [f32; 3]) {
        let g = g.tinted(hex(c)).jitter();
        v[j as usize].add(&g, trs(p, r, s), [1.0; 4]);
    }
    fn cl(&mut self, j: J, g: MeshBuf, c: u32, p: [f32; 3], r: [f32; 3], s: [f32; 3]) {
        Self::put(&mut self.cloth[self.fabric as usize], j, g, c, p, r, s);
    }
    fn c0(&mut self, j: J, g: MeshBuf, c: u32) {
        self.cl(j, g, c, [0.0; 3], [0.0; 3], [1.0; 3]);
    }
    fn cp(&mut self, j: J, g: MeshBuf, c: u32, p: [f32; 3]) {
        self.cl(j, g, c, p, [0.0; 3], [1.0; 3]);
    }
    fn sk(&mut self, j: J, g: MeshBuf, p: [f32; 3], r: [f32; 3], s: [f32; 3]) {
        let g = g.tinted(self.skin_c).jitter();
        self.skin[j as usize].add(&g, trs(p, r, s), [1.0; 4]);
    }
    fn ring(&mut self, j: J, r: f32, y: f32, c: u32, sz: [f32; 3]) {
        self.cl(
            j,
            geom::torus(r, 0.006, 4, 20, TAU),
            c,
            [0.0, y, 0.0],
            [PI / 2.0, 0.0, 0.0],
            sz,
        );
    }
}

fn lathe(pts: &[[f32; 2]], seg: usize) -> MeshBuf {
    lathe_slice(pts, seg, 0.0, TAU)
}

/// The Web rig's Three.js LatheGeometry uses profile-derived normals. Reusing
/// generic triangle smoothing leaves a lighting seam in the faceless head and
/// weights the top/bottom of the torso differently from the reference.
fn lathe_slice(pts: &[[f32; 2]], seg: usize, start: f32, arc: f32) -> MeshBuf {
    let mut mesh = geom::lathe(pts, seg, start, arc);
    let mut profile = Vec::with_capacity(pts.len());
    let mut previous = Vec2::ZERO;
    for j in 0..pts.len() {
        let normal = if j + 1 == pts.len() {
            previous
        } else {
            let delta = Vec2::from(pts[j + 1]) - Vec2::from(pts[j]);
            let current = Vec2::new(delta.y, -delta.x);
            let normal = if j == 0 { current } else { current + previous };
            previous = current;
            normal.normalize_or_zero()
        };
        profile.push(normal);
    }
    for i in 0..=seg {
        let (sin, cos) = (start + i as f32 / seg as f32 * arc).sin_cos();
        for (j, normal) in profile.iter().enumerate() {
            mesh.nrm[i * pts.len() + j] = [normal.x * sin, normal.y, normal.x * cos];
        }
    }
    mesh
}
fn cyl(r0: f32, r1: f32, len: f32, seg: usize) -> MeshBuf {
    geom::cyl(r0, r1, len, seg)
}
fn sph(r: f32) -> MeshBuf {
    geom::sphere(r, 12, 9)
}
fn sphn(r: f32, w: usize, h: usize) -> MeshBuf {
    geom::sphere(r, w, h)
}
fn bx(x: f32, y: f32, z: f32) -> MeshBuf {
    geom::cuboid(x, y, z)
}
fn cap(r: f32, l: f32) -> MeshBuf {
    // Three Path.getPoints doubles divisions for each elliptical arc. With
    // CapsuleGeometry(r, l, 3, 8), each half cap therefore has six intervals.
    let mut profile = Vec::with_capacity(14);
    for (center_y, start) in [(-l / 2.0, -PI / 2.0), (l / 2.0, 0.0)] {
        for i in 0..=6 {
            let angle = start + i as f32 / 6.0 * PI / 2.0;
            profile.push([r * angle.cos(), center_y + r * angle.sin()]);
        }
    }
    lathe(&profile, 8)
}
fn dk(c: u32, k: f32) -> u32 {
    // three Color(c).multiplyScalar(k).getHex(): linear scale, back to sRGB hex
    let l = scale_col(hex(c), k);
    let s = |v: f32| {
        let v = v.clamp(0.0, 1.0);
        let e = if v <= 0.0031308 {
            v * 12.92
        } else {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        };
        (e * 255.0).round() as u32
    };
    (s(l[0]) << 16) | (s(l[1]) << 8) | s(l[2])
}
fn light(c: u32) -> f32 {
    // three Color.getHSL() reads the linear working colour, not the input sRGB
    // bytes. In particular, medium-light grey shoes do not get white laces.
    let [r, g, b, _] = hex(c);
    (r.max(g).max(b) + r.min(g).min(b)) / 2.0
}

const NO: [f32; 3] = [0.0; 3];
const ONE: [f32; 3] = [1.0; 3];

pub fn make_rig(o: &RigOpts) -> RigModel {
    let f = o.female;
    let s = o.soldier;
    let (lt, ls, hip_h) = body_dims(f);
    let [top_fabric, bottom_fabric, jacket_fabric] = fabrics(o);
    let mut parent = [None; JOINTS];
    let mut offset = [Vec3::ZERO; JOINTS];
    let mut jt = |j: J, p: Option<J>, x: f32, y: f32, z: f32| {
        parent[j as usize] = p;
        offset[j as usize] = Vec3::new(x, y, z);
    };
    let mut k = Kit {
        skin: vec![MeshBuf::default(); JOINTS],
        cloth: vec![vec![MeshBuf::default(); JOINTS]; Fabric::ALL.len()],
        fabric: bottom_fabric,
        skin_c: hex(SKIN),
    };
    use J::*;
    jt(Body, None, 0.0, 0.0, 0.0);
    jt(Hips, Some(Body), 0.0, hip_h, 0.0);
    // pelvis / pants seat
    let pelvis: &[[f32; 2]] = if f {
        &[
            [0.0, -0.1],
            [0.12, -0.09],
            [0.165, -0.02],
            [0.155, 0.06],
            [0.13, 0.1],
        ]
    } else {
        &[
            [0.0, -0.1],
            [0.12, -0.09],
            [0.155, -0.02],
            [0.15, 0.06],
            [0.14, 0.1],
        ]
    };
    k.cl(Hips, lathe(pelvis, 14), o.bottom, NO, NO, [1.0, 1.0, 0.68]);
    k.fabric = Fabric::Leather;
    k.cl(
        Hips,
        cyl(0.145, 0.145, 0.035, 14),
        if s { 0x2a2a1e } else { 0x2a2420 },
        [0.0, 0.1, 0.0],
        NO,
        [1.0, 1.0, 0.7],
    ); // belt
    if !s {
        k.cp(Hips, bx(0.045, 0.032, 0.012), 0xb8a070, [0.0, 0.1, 0.103]); // buckle
        k.fabric = bottom_fabric;
        for x in [-0.065, 0.065] {
            k.cl(
                Hips,
                bx(0.075, 0.085, 0.008),
                o.bottom,
                [x, 0.03, -0.1],
                [0.15, 0.0, 0.0],
                ONE,
            );
        }
        k.cp(Hips, bx(0.006, 0.09, 0.006), 0x1c1a18, [0.012, 0.03, 0.1]);
        for x in [-0.07f32, 0.07] {
            k.cl(
                Hips,
                bx(0.06, 0.006, 0.01),
                0x1c1a18,
                [x, 0.075, 0.095],
                [0.0, 0.0, x * 6.0],
                ONE,
            );
        }
    } else {
        k.fabric = bottom_fabric;
        for x in [-0.11f32, 0.0, 0.11] {
            k.cp(
                Hips,
                bx(0.06, 0.07, 0.04),
                0x3c4428,
                [x, 0.07, if x == 0.0 { -0.11 } else { 0.1 }],
            );
        }
    }
    jt(Spine, Some(Hips), 0.0, 0.09, 0.0);
    let torso: Vec<[f32; 2]> = if f {
        vec![
            [0.125, 0.0],
            [0.11, 0.1],
            [0.135, 0.22],
            [0.155, 0.3],
            [0.16, 0.36],
            [0.14, 0.42],
            [0.07, 0.45],
        ]
    } else {
        vec![
            [0.14, 0.0],
            [0.132, 0.1],
            [0.155, 0.22],
            [0.18, 0.32],
            [0.19, 0.38],
            [0.165, 0.43],
            [0.07, 0.46],
        ]
    };
    k.fabric = top_fabric;
    k.cl(Spine, lathe(&torso, 16), o.top, NO, NO, [1.0, 1.0, 0.62]);
    jt(Chest, Some(Spine), 0.0, 0.36, 0.0);
    if f {
        for x in [-0.06, 0.06] {
            k.cl(
                Chest,
                sph(0.075),
                o.top,
                [x, -0.06, 0.07],
                NO,
                [1.0, 0.85, 0.75],
            );
        }
    }
    k.cl(
        Chest,
        sphn(1.0, 14, 8),
        o.top,
        [0.0, 0.03, 0.0],
        NO,
        [if f { 0.165 } else { 0.2 }, 0.075, 0.115],
    ); // shoulders
    if let Some(jc) = o.jacket {
        k.fabric = jacket_fabric;
        let jp: Vec<[f32; 2]> = torso.iter().take(6).map(|p| [p[0] + 0.018, p[1]]).collect();
        k.cl(
            Spine,
            lathe_slice(&jp, 16, 0.45, TAU - 0.9),
            jc,
            NO,
            NO,
            [1.0, 1.0, 0.66],
        );
        k.cl(
            Chest,
            cyl(0.1, 0.12, 0.05, 14),
            jc,
            [0.0, 0.1, -0.01],
            NO,
            [1.0, 1.0, 0.75],
        ); // collar
        for sd in [-1.0f32, 1.0] {
            k.cl(
                Chest,
                bx(0.035, 0.17, 0.012),
                jc,
                [sd * 0.062, -0.02, 0.115],
                [-0.12, 0.0, -sd * 0.3],
                ONE,
            );
            k.cl(
                Spine,
                bx(0.07, 0.05, 0.012),
                jc,
                [sd * 0.09, 0.14, 0.105],
                [0.0, sd * 0.2, 0.0],
                ONE,
            );
        }
        k.fabric = top_fabric;
    } else {
        k.cl(
            Chest,
            cyl(0.075, 0.085, 0.03, 12),
            o.top,
            [0.0, 0.09, 0.0],
            NO,
            [1.0, 1.0, 0.8],
        );
    }
    if s {
        k.fabric = Fabric::Gear;
        // plate carrier + pouches + radio
        k.cp(Chest, bx(0.34, 0.3, 0.06), 0x39412a, [0.0, -0.13, 0.11]);
        k.cp(Chest, bx(0.34, 0.32, 0.06), 0x39412a, [0.0, -0.13, -0.12]);
        for x in [-0.11, 0.0, 0.11] {
            k.cp(Chest, bx(0.085, 0.11, 0.05), 0x46502f, [x, -0.2, 0.155]);
        }
        k.cp(Chest, bx(0.06, 0.06, 0.03), 0x8a7a40, [0.12, -0.02, 0.15]);
        k.cp(Chest, bx(0.07, 0.13, 0.05), 0x222222, [-0.15, -0.05, -0.15]);
        k.cp(
            Chest,
            cyl(0.006, 0.004, 0.35, 4),
            0x111111,
            [-0.16, 0.3, -0.16],
        );
        k.cp(Chest, bx(0.25, 0.22, 0.1), 0x3a422b, [0.0, -0.12, -0.2]); // hydration pack
    }
    if let Some(pc) = o.pack {
        k.cp(Chest, bx(0.3, 0.38, 0.16), pc, [0.0, -0.14, -0.2]);
        k.cp(Chest, bx(0.26, 0.12, 0.06), pc, [0.0, -0.24, -0.3]);
        k.cp(Chest, bx(0.24, 0.05, 0.14), 0x222222, [0.0, 0.06, -0.2]);
        for x in [-0.1, 0.1] {
            k.cl(
                Chest,
                bx(0.04, 0.36, 0.015),
                0x222222,
                [x, -0.12, 0.105],
                [-0.1, 0.0, 0.0],
                ONE,
            );
            k.cp(Chest, bx(0.04, 0.015, 0.2), 0x222222, [x, 0.07, -0.02]);
        }
    }
    jt(Neck, Some(Chest), 0.0, 0.08, 0.0);
    k.sk(Neck, cyl(0.05, 0.042, 0.11, 12), [0.0, 0.095, 0.0], NO, ONE);
    jt(Head, Some(Neck), 0.0, 0.09, 0.0);
    // egg head: one smooth lathe, wider crown tapering to a soft chin, no features
    let head: &[[f32; 2]] = &[
        [0.0, -0.03],
        [0.04, -0.022],
        [0.068, 0.01],
        [0.084, 0.06],
        [0.091, 0.11],
        [0.086, 0.16],
        [0.066, 0.2],
        [0.034, 0.222],
        [0.0, 0.228],
    ];
    k.sk(
        Head,
        lathe(head, 22),
        NO,
        [-0.08, 0.0, 0.0],
        [0.92, 0.9, 1.04],
    );
    if s {
        k.cl(
            Head,
            geom::sphere_ex(0.118, 16, 8, 0.0, TAU, 0.0, PI * 0.52),
            0x4c5733,
            [0.0, 0.1, -0.01],
            NO,
            [0.98, 0.95, 1.08],
        );
        k.cl(
            Head,
            geom::torus(0.115, 0.01, 4, 18, TAU),
            0x3e4828,
            [0.0, 0.105, -0.01],
            [PI / 2.0, 0.0, 0.0],
            [0.98, 1.08, 1.0],
        );
        k.cp(Head, bx(0.15, 0.035, 0.05), 0x1c1c1c, [0.0, 0.135, 0.095]);
        k.cp(Head, bx(0.2, 0.012, 0.02), 0x1c1c1c, [0.0, 0.13, 0.03]); // goggles on helmet
        k.cp(Head, bx(0.012, 0.09, 0.012), 0x222222, [-0.085, 0.04, 0.02]);
        k.cp(Head, bx(0.012, 0.09, 0.012), 0x222222, [0.085, 0.04, 0.02]); // chin strap
    }
    // arms (+x is the character's left)
    k.fabric = if o.jacket.is_some() && !s {
        jacket_fabric
    } else {
        top_fabric
    };
    let arm_c = if s { o.top } else { o.jacket.unwrap_or(o.top) };
    for (sd, ua, la, hand) in [(1.0f32, UaL, LaL, HandL), (-1.0, UaR, LaR, HandR)] {
        jt(ua, Some(Chest), sd * if f { 0.165 } else { 0.2 }, 0.0, 0.0);
        k.cp(
            ua,
            sph(if f { 0.05 } else { 0.06 }),
            arm_c,
            [0.0, -0.01, 0.0],
        );
        k.cl(
            ua,
            cyl(if f { 0.05 } else { 0.058 }, 0.046, 0.28, 10),
            arm_c,
            NO,
            NO,
            [1.0, 1.0, 0.92],
        );
        if s {
            k.cp(ua, bx(0.05, 0.05, 0.01), 0x8a7a40, [sd * 0.058, -0.06, 0.0]);
        }
        jt(la, Some(ua), 0.0, -0.28, 0.0);
        let long = s || o.jacket.is_some();
        let d = dk(arm_c, 0.72);
        if long {
            k.c0(la, sphn(0.046, 10, 8), arm_c);
            k.c0(la, cyl(0.046, 0.04, 0.22, 10), arm_c);
            k.cp(la, cyl(0.043, 0.043, 0.025, 10), arm_c, [0.0, -0.2, 0.0]);
            k.sk(la, cyl(0.032, 0.03, 0.05, 8), [0.0, -0.21, 0.0], NO, ONE);
            for y in [-0.01, 0.02] {
                k.ring(la, 0.047, y, d, ONE);
            }
        } else {
            k.cp(la, cyl(0.05, 0.048, 0.04, 10), arm_c, [0.0, 0.02, 0.0]);
            k.sk(la, sphn(0.041, 10, 8), NO, NO, ONE);
            k.sk(la, cyl(0.04, 0.03, 0.26, 10), NO, NO, ONE);
        }
        jt(hand, Some(la), 0.0, -0.26, 0.0);
        if s {
            k.cl(
                hand,
                sph(0.04),
                0x252520,
                [0.0, -0.04, 0.005],
                NO,
                [0.85, 1.2, 1.0],
            );
        } else {
            k.sk(
                hand,
                sphn(0.036, 10, 8),
                [0.0, -0.035, 0.003],
                NO,
                [0.62, 1.15, 1.0],
            );
            for i in 0..4 {
                k.sk(
                    hand,
                    cap(0.0085, 0.045),
                    [0.0, -0.085, 0.024 - i as f32 * 0.015],
                    [0.0, 0.0, sd * 0.06],
                    ONE,
                );
            }
            k.sk(
                hand,
                cap(0.009, 0.035),
                [sd * 0.005, -0.045, 0.04],
                [0.6, 0.0, 0.0],
                ONE,
            );
        }
    }
    // legs
    k.fabric = bottom_fabric;
    for (sd, th, sh, ft) in [(1.0f32, ThL, ShL, FtL), (-1.0, ThR, ShR, FtR)] {
        jt(
            th,
            Some(Hips),
            sd * if f { 0.088 } else { 0.085 },
            -0.03,
            0.0,
        );
        k.c0(
            th,
            cyl(if f { 0.08 } else { 0.078 }, 0.056, lt, 12),
            o.bottom,
        );
        jt(sh, Some(th), 0.0, -lt, 0.0);
        k.c0(sh, sph(0.056), o.bottom);
        k.c0(sh, cyl(0.055, 0.044, ls, 10), o.bottom);
        if !s {
            k.cp(
                sh,
                cyl(0.05, 0.056, 0.05, 12),
                o.bottom,
                [0.0, -ls + 0.06, 0.0],
            );
            let d = dk(o.bottom, 0.7);
            for y in [0.03, -0.02] {
                k.ring(sh, 0.057, y, d, ONE);
            }
            k.ring(sh, 0.052, -ls + 0.1, d, ONE);
            k.cp(
                th,
                bx(0.005, lt * 0.9, 0.006),
                d,
                [sd * 0.072, -lt / 2.0, 0.0],
            );
        } else {
            k.cp(sh, bx(0.09, 0.1, 0.04), 0x2a2e20, [0.0, -0.02, 0.05]);
            k.cp(
                sh,
                cyl(0.05, 0.048, 0.14, 10),
                0x1a1a1a,
                [0.0, -ls + 0.13, 0.0],
            );
        }
        jt(ft, Some(sh), 0.0, -ls, 0.0);
        k.fabric = Fabric::Leather;
        k.cp(
            ft,
            bx(0.1, 0.03, 0.26),
            if s { 0x111111 } else { 0x3a3a3a },
            [0.0, -0.06, 0.045],
        );
        k.cl(
            ft,
            cap(0.045, 0.14),
            o.shoes,
            [0.0, -0.03, 0.05],
            [PI / 2.0, 0.0, 0.0],
            [1.0, 1.0, 0.75],
        );
        if !s && light(o.shoes) > 0.7 {
            k.cp(ft, bx(0.098, 0.012, 0.265), 0xe8e4da, [0.0, -0.044, 0.045]);
            for i in 0..3 {
                let i = i as f32;
                k.cp(
                    ft,
                    bx(0.05, 0.005, 0.008),
                    0xf0f0f0,
                    [0.0, -0.005 - i * 0.004, 0.06 + i * 0.025],
                );
            }
        }
        k.fabric = bottom_fabric;
    }
    k.fabric = Fabric::Cotton;
    outfit(&mut k, o, &torso, ls);
    if !o.soldier {
        worn_armor(&mut k, o);
    }
    // weapon pivot in the right hand
    jt(Weapon, Some(HandR), 0.0, 0.0, 0.0);
    jt(GunInner, Some(Weapon), 0.0, 0.0, 0.0);
    let mut rest_rot = [Quat::IDENTITY; JOINTS];
    rest_rot[UaL as usize] = Quat::from_rotation_z(office_briefcase_arm_z(o, 0.0));
    rest_rot[Weapon as usize] = Quat::from_rotation_x(weapon_rest_pitch(o.gun));
    let (gun, muzzle) = gun_model(o.gun)
        .or_else(|| melee_model(o.gun).map(|mesh| (mesh, Vec3::ZERO)))
        .map_or((None, Vec3::ZERO), |(g, m)| (Some(g), m));
    let take = |v: Vec<MeshBuf>| -> Vec<(J, MeshBuf)> {
        v.into_iter()
            .enumerate()
            .filter(|(_, m)| !m.is_empty())
            .map(|(i, m)| (JOINT_LIST[i], m))
            .collect()
    };
    let mut cloth = Vec::new();
    let mut cloth_fabric = Vec::new();
    for (fabric, meshes) in Fabric::ALL.into_iter().zip(k.cloth) {
        for part in take(meshes) {
            cloth.push(part);
            cloth_fabric.push(fabric);
        }
    }
    RigModel {
        parent,
        offset,
        rest_rot,
        skin: take(k.skin),
        cloth,
        cloth_fabric,
        gun,
        muzzle,
        lt,
        ls,
    }
}

/// Keep the source office briefcase attached to the hand while clearing the
/// female skirt in the neutral pose. This corrects an inherited attachment
/// intersection, not the bag/skirt dimensions. Callers must restrict animated
/// use to ordinary unarmed idle; combat, movement and riding poses are separate.
pub(crate) fn office_briefcase_arm_z(o: &RigOpts, z: f32) -> f32 {
    if o.female && !o.soldier && o.outfit == "office" && o.gun.is_empty() {
        z.max(0.15)
    } else {
        z
    }
}

/// Web `human.ts::setWeapon`: long hand tools lean forward by 0.3 radians;
/// the knife and firearms use the right-hand pivot's quarter turn.
pub fn weapon_rest_pitch(id: &str) -> f32 {
    PI / 2.0
        - if matches!(
            id,
            "bat" | "hammer" | "pipe" | "fireaxe" | "machete" | "baton" | "crowbar" | "wrench"
        ) {
            0.3
        } else {
            0.0
        }
}

/// Sculpted Rust 3D models for Taiwanese melee weapons (`knife` cleaver, turned ash `bat`,
/// elbowed galvanized `pipe`, forged claw `hammer`). Grip sits at the hand origin along +Z.
pub fn melee_model(id: &str) -> Option<MeshBuf> {
    let mut m = MeshBuf::default();
    let rot_z = Mat4::from_rotation_x(PI / 2.0);
    match id {
        "knife" => {
            // Lathed hardwood handle + steel bolster + rectangular Taiwanese stainless 菜刀 blade
            let handle = geom::lathe(
                &[
                    [0.004, -0.058],
                    [0.013, -0.048],
                    [0.0155, 0.0],
                    [0.0135, 0.044],
                    [0.011, 0.054],
                ],
                12,
                0.0,
                TAU,
            );
            m.add(&handle, rot_z, hex(0x6b4628));
            m.add(
                &geom::cylinder(0.014, 0.013, 0.018, 12),
                geom::at(0.0, 0.0, 0.058) * rot_z,
                hex(0x9aa2aa),
            );
            m.add(
                &geom::cuboid(0.004, 0.082, 0.19),
                geom::at(0.0, -0.014, 0.16),
                hex(0xbec5cc),
            );
            m.add(
                &geom::cuboid(0.0024, 0.016, 0.19),
                geom::at(0.0, -0.049, 0.16),
                hex(0xe4e9ee),
            );
            m.add(
                &geom::cuboid(0.005, 0.006, 0.19),
                geom::at(0.0, 0.025, 0.16),
                hex(0x7d858d),
            );
            m.add(
                &geom::cylinder(0.0045, 0.0045, 0.005, 8),
                geom::at(0.0, 0.014, 0.236) * Mat4::from_rotation_z(PI / 2.0),
                hex(0x222528),
            );
        }
        "bat" => {
            // Turned 14-segment ash baseball bat with pommel knob and taped grip
            let grip = geom::lathe(
                &[
                    [0.002, -0.094],
                    [0.023, -0.086],
                    [0.021, -0.072],
                    [0.0145, -0.062],
                    [0.0145, 0.04],
                    [0.0155, 0.14],
                ],
                14,
                0.0,
                TAU,
            );
            let barrel = geom::lathe(
                &[
                    [0.0155, 0.14],
                    [0.019, 0.30],
                    [0.026, 0.48],
                    [0.031, 0.64],
                    [0.030, 0.695],
                    [0.020, 0.715],
                    [0.002, 0.722],
                ],
                14,
                0.0,
                TAU,
            );
            m.add(&grip, rot_z, hex(0x222528));
            m.add(&barrel, rot_z, hex(0xb58d59));
            m.add(
                &geom::cylinder(0.0215, 0.0215, 0.024, 14),
                geom::at(0.0, 0.0, 0.36) * rot_z,
                hex(0x4a3520),
            );
        }
        "pipe" => {
            // Galvanized steel utility pipe with cloth grip, threaded couplers & 90-deg L-elbow
            m.add(
                &geom::cylinder(0.016, 0.016, 0.76, 12),
                geom::at(0.0, 0.0, 0.28) * rot_z,
                hex(0x7d878f),
            );
            m.add(
                &geom::cylinder(0.0185, 0.0185, 0.19, 12),
                geom::at(0.0, 0.0, 0.02) * rot_z,
                hex(0x26292c),
            );
            for z in [-0.09f32, 0.63] {
                m.add(
                    &geom::cylinder(0.020, 0.020, 0.028, 12),
                    geom::at(0.0, 0.0, z) * rot_z,
                    hex(0x5c646b),
                );
            }
            m.add(
                &geom::cylinder(0.023, 0.023, 0.06, 12),
                geom::at(0.0, 0.0, 0.67) * rot_z,
                hex(0x687178),
            );
            m.add(
                &geom::cylinder(0.022, 0.022, 0.065, 12),
                geom::at(0.0, -0.024, 0.68),
                hex(0x687178),
            );
            m.add(
                &geom::cylinder(0.014, 0.014, 0.012, 10),
                geom::at(0.0, -0.055, 0.68),
                hex(0x141618),
            );
        }
        "hammer" => {
            // Contoured hickory handle, rubber grip & forged claw hammer head
            m.add(
                &geom::cuboid(0.024, 0.032, 0.44),
                geom::at(0.0, 0.0, 0.14),
                hex(0x94683b),
            );
            m.add(
                &geom::cuboid(0.028, 0.036, 0.19),
                geom::at(0.0, 0.0, 0.01),
                hex(0x1e2023),
            );
            m.add(
                &geom::cuboid(0.036, 0.056, 0.052),
                geom::at(0.0, 0.0, 0.35),
                hex(0x383d42),
            );
            m.add(
                &geom::cylinder(0.019, 0.021, 0.042, 10),
                geom::at(0.0, -0.044, 0.35),
                hex(0x383d42),
            );
            m.add(
                &geom::cylinder(0.022, 0.022, 0.014, 10),
                geom::at(0.0, -0.066, 0.35),
                hex(0xa4acb4),
            );
            for sx in [-0.010f32, 0.010] {
                m.add(
                    &geom::cuboid(0.011, 0.046, 0.022),
                    geom::at(sx, 0.046, 0.342) * Mat4::from_rotation_x(-0.45),
                    hex(0x464c52),
                );
            }
        }
        "fireaxe" => {
            // Contoured fiberglass fire-red shaft, rubber grip + forged curved axe blade + rear breaching spike
            let grip = geom::lathe(
                &[
                    [0.018, -0.09],
                    [0.022, -0.07],
                    [0.016, 0.04],
                    [0.017, 0.24],
                    [0.018, 0.56],
                    [0.020, 0.68],
                ],
                12,
                0.0,
                TAU,
            );
            m.add(&grip, rot_z, hex(0xc83226));
            m.add(
                &geom::cylinder(0.0195, 0.0195, 0.18, 12),
                geom::at(0.0, 0.0, 0.02) * rot_z,
                hex(0x1f2226),
            );
            // Forged steel cheek collar
            m.add(
                &geom::cuboid(0.034, 0.056, 0.068),
                geom::at(0.0, 0.0, 0.62),
                hex(0x2d3238),
            );
            // Curved axe blade (-Y cutting direction) + bright bevel edge
            m.add(
                &geom::cuboid(0.012, 0.11, 0.092),
                geom::at(0.0, -0.072, 0.62),
                hex(0x424850),
            );
            m.add(
                &geom::cuboid(0.004, 0.026, 0.104),
                geom::at(0.0, -0.132, 0.62),
                hex(0xdce2e8),
            );
            // Rear breaching pick spike (+Y)
            m.add(
                &geom::cuboid(0.014, 0.088, 0.024),
                geom::at(0.0, 0.068, 0.618) * Mat4::from_rotation_x(-0.22),
                hex(0x3a4046),
            );
        }
        "machete" => {
            // Hardwood riveted grip + flared bushcraft blade + spine ridge & bright bevel
            let grip = geom::lathe(
                &[
                    [0.012, -0.065],
                    [0.016, -0.04],
                    [0.015, 0.02],
                    [0.016, 0.065],
                ],
                12,
                0.0,
                TAU,
            );
            m.add(&grip, rot_z, hex(0x52341e));
            for z in [-0.03f32, 0.01, 0.045] {
                m.add(
                    &geom::cylinder(0.004, 0.004, 0.032, 8),
                    geom::at(0.0, 0.0, z) * Mat4::from_rotation_z(PI / 2.0),
                    hex(0xc49c48),
                );
            }
            m.add(
                &geom::cuboid(0.0045, 0.042, 0.19),
                geom::at(0.0, -0.004, 0.17),
                hex(0x889098),
            );
            m.add(
                &geom::cuboid(0.0042, 0.064, 0.24),
                geom::at(0.0, -0.014, 0.37),
                hex(0x889098),
            );
            m.add(
                &geom::cuboid(0.0022, 0.012, 0.42),
                geom::at(0.0, -0.042, 0.28),
                hex(0xdce2e8),
            );
            m.add(
                &geom::cuboid(0.0055, 0.007, 0.41),
                geom::at(0.0, 0.018, 0.275),
                hex(0x282c30),
            );
        }
        "baton" => {
            // Knurled foam grip + pommel + 3 stepped chrome/gunmetal telescoping shafts
            m.add(
                &geom::cylinder(0.016, 0.016, 0.19, 12),
                geom::at(0.0, 0.0, 0.02) * rot_z,
                hex(0x1b1e22),
            );
            m.add(
                &geom::cylinder(0.0175, 0.0175, 0.018, 12),
                geom::at(0.0, 0.0, -0.082) * rot_z,
                hex(0x4b5158),
            );
            m.add(
                &geom::cylinder(0.013, 0.013, 0.16, 12),
                geom::at(0.0, 0.0, 0.19) * rot_z,
                hex(0x363b42),
            );
            m.add(
                &geom::cylinder(0.010, 0.010, 0.16, 12),
                geom::at(0.0, 0.0, 0.34) * rot_z,
                hex(0x525962),
            );
            m.add(
                &geom::cylinder(0.0075, 0.0075, 0.14, 12),
                geom::at(0.0, 0.0, 0.48) * rot_z,
                hex(0x7c848e),
            );
            m.add(
                &geom::sphere(0.009, 10, 8),
                geom::at(0.0, 0.0, 0.555),
                hex(0x222529),
            );
        }
        "crowbar" => {
            // Red hex steel pry bar with gooseneck curved claw head & flat beveled chisel tip
            m.add(
                &geom::cylinder(0.012, 0.012, 0.54, 6),
                geom::at(0.0, 0.0, 0.19) * rot_z,
                hex(0xb83024),
            );
            // Chisel tip at grip end
            m.add(
                &geom::cuboid(0.022, 0.006, 0.055),
                geom::at(0.0, 0.0, -0.095) * Mat4::from_rotation_x(0.22),
                hex(0x98a0a8),
            );
            // Gooseneck bend + split nail-puller claws (-Y hook)
            m.add(
                &geom::cuboid(0.018, 0.068, 0.048),
                geom::at(0.0, -0.028, 0.475) * Mat4::from_rotation_x(-0.65),
                hex(0xb83024),
            );
            for sx in [-0.0065f32, 0.0065] {
                m.add(
                    &geom::cuboid(0.0075, 0.048, 0.026),
                    geom::at(sx, -0.062, 0.45) * Mat4::from_rotation_x(0.45),
                    hex(0x9ca4ac),
                );
            }
        }
        "wrench" => {
            // Heavy brushed steel mechanic wrench with recessed beam, worm knurl & fixed/sliding jaws
            m.add(
                &geom::cuboid(0.024, 0.016, 0.38),
                geom::at(0.0, 0.0, 0.14),
                hex(0x8a929a),
            );
            m.add(
                &geom::cuboid(0.028, 0.010, 0.24),
                geom::at(0.0, 0.0, 0.11),
                hex(0x5d646b),
            );
            m.add(
                &geom::cylinder(0.016, 0.016, 0.020, 12),
                geom::at(0.0, 0.0, -0.055) * Mat4::from_rotation_z(PI / 2.0),
                hex(0x8a929a),
            );
            // Forged wrench head + fixed upper jaw + movable lower jaw + knurled worm gear
            m.add(
                &geom::cuboid(0.036, 0.028, 0.072),
                geom::at(0.0, -0.004, 0.345),
                hex(0x747c84),
            );
            m.add(
                &geom::cuboid(0.020, 0.042, 0.066),
                geom::at(0.0, 0.026, 0.375) * Mat4::from_rotation_x(-0.22),
                hex(0x969ea6),
            );
            m.add(
                &geom::cuboid(0.020, 0.036, 0.056),
                geom::at(0.0, -0.028, 0.378) * Mat4::from_rotation_x(-0.18),
                hex(0x969ea6),
            );
            m.add(
                &geom::cylinder(0.012, 0.012, 0.022, 10),
                geom::at(0.0, -0.018, 0.335) * Mat4::from_rotation_z(PI / 2.0),
                hex(0x282c32),
            );
        }
        "tknife" => {
            // G10 olive-drab folding tactical knife with pivot bolster, thumb stud & drop-point blade
            m.add(
                &geom::cuboid(0.014, 0.024, 0.115),
                geom::at(0.0, 0.0, 0.0),
                hex(0x3c4434),
            );
            m.add(
                &geom::cylinder(0.007, 0.007, 0.018, 8),
                geom::at(0.0, 0.002, 0.048) * Mat4::from_rotation_z(PI / 2.0),
                hex(0x1f2226),
            );
            // Dark stonewashed blade + bright cutting bevel + thumb stud
            m.add(
                &geom::cuboid(0.0038, 0.024, 0.125),
                geom::at(0.0, 0.002, 0.118),
                hex(0x3a4046),
            );
            m.add(
                &geom::cuboid(0.0020, 0.008, 0.115),
                geom::at(0.0, -0.010, 0.116),
                hex(0xd2d8de),
            );
            m.add(
                &geom::cylinder(0.0035, 0.0035, 0.016, 8),
                geom::at(0.0, 0.009, 0.082) * Mat4::from_rotation_z(PI / 2.0),
                hex(0x98a0a8),
            );
        }
        _ => return None,
    }
    Some(m)
}

pub const JOINT_LIST: [J; JOINTS] = [
    J::Body,
    J::Hips,
    J::Spine,
    J::Chest,
    J::Neck,
    J::Head,
    J::UaL,
    J::LaL,
    J::HandL,
    J::UaR,
    J::LaR,
    J::HandR,
    J::ThL,
    J::ShL,
    J::FtL,
    J::ThR,
    J::ShR,
    J::FtR,
    J::Weapon,
    J::GunInner,
];

/// Keep the Web skirt's exact profile and vertices, but correct its inward
/// winding. The source profile descends from waist to hem, unlike the torso;
/// its generated front faces and profile normals therefore point into the
/// skirt. Flipping this primitive only restores the exterior with ordinary
/// one-sided garment materials. Other source lathes are unchanged.
fn skirt_shell(len: f32) -> MeshBuf {
    let mut mesh = lathe(&[[0.15, 0.08], [0.17, 0.0], [0.2, -0.12], [0.23, -len]], 18);
    for triangle in mesh.idx.as_chunks_mut::<3>().0 {
        triangle.swap(1, 2);
    }
    for normal in &mut mesh.nrm {
        for component in normal {
            *component = -*component;
        }
    }
    mesh
}

/// Profession outfits: detail only through clothing.
fn outfit(k: &mut Kit, o: &RigOpts, torso: &[[f32; 2]], ls: f32) {
    use J::*;
    let f = o.female;
    let seam = 0x1c1a18;
    let skirt = |k: &mut Kit, c: u32, len: f32, pleats: bool| {
        k.cl(Hips, skirt_shell(len), c, NO, NO, [1.0, 1.0, 0.75]);
        if pleats {
            for i in 0..14 {
                let a = i as f32 / 14.0 * TAU;
                k.cl(
                    Hips,
                    bx(0.012, len * 0.85, 0.02),
                    dk(c, 0.72),
                    [a.sin() * 0.2, -len * 0.5, a.cos() * 0.2 * 0.75],
                    [a.cos() * -0.18, a, 0.0],
                    ONE,
                );
            }
        }
    };
    let collar = |k: &mut Kit, c: u32| {
        for sd in [-1.0f32, 1.0] {
            k.cl(
                Chest,
                bx(0.07, 0.012, 0.06),
                c,
                [sd * 0.045, 0.085, 0.07],
                [0.5, sd * 0.5, sd * 0.3],
                ONE,
            );
        }
    };
    let badge = |k: &mut Kit, y: f32, x: f32| {
        k.cp(Chest, bx(0.05, 0.07, 0.006), 0xf4f4f0, [x, y, 0.135]);
        k.cp(Chest, bx(0.04, 0.02, 0.007), 0x3a6aa8, [x, y + 0.02, 0.136]);
    };
    match o.outfit {
        "office" => {
            collar(k, 0xf4f4f6);
            k.cp(
                Chest,
                bx(0.035, 0.03, 0.02),
                if f { 0xf4f4f6 } else { 0x7a1e2a },
                [0.0, 0.06, 0.1],
            );
            if !f {
                k.cl(
                    Chest,
                    bx(0.04, 0.24, 0.012),
                    0x7a1e2a,
                    [0.0, -0.07, 0.122],
                    [0.08, 0.0, 0.0],
                    ONE,
                );
            }
            k.cl(
                Chest,
                geom::torus(0.09, 0.004, 3, 16, PI),
                0x2a5aa8,
                [0.0, 0.02, 0.06],
                [-0.4, 0.0, PI],
                ONE,
            );
            badge(k, -0.12, 0.0);
            for y in [-0.12, -0.2] {
                k.cp(Chest, sph(0.008), 0x111111, [0.02, y, 0.128]);
            }
            k.ring(Hips, 0.15, 0.1, seam, [1.0, 1.0, 0.66]);
            if f {
                skirt(k, o.bottom, 0.3, false);
            }
            k.cp(HandL, bx(0.08, 0.28, 0.36), 0x3a2a1e, [0.0, -0.2, 0.0]);
            k.cp(HandL, bx(0.02, 0.04, 0.12), 0x1a1a1a, [0.0, -0.05, 0.0]);
            for ft in [FtL, FtR] {
                k.cp(ft, bx(0.098, 0.025, 0.24), 0x111111, [0.0, -0.05, 0.05]);
            }
        }
        "student" => {
            collar(k, 0xffffff);
            k.cp(Chest, bx(0.05, 0.012, 0.005), 0x2a4a9a, [0.08, -0.03, 0.13]);
            if f {
                skirt(k, o.bottom, 0.34, true);
                k.cp(Chest, bx(0.03, 0.06, 0.01), 0x2a3a6a, [0.0, 0.05, 0.11]);
            } else {
                k.ring(Hips, 0.15, 0.1, 0x111111, [1.0, 1.0, 0.66]);
            }
            k.cl(
                Chest,
                bx(0.06, 0.6, 0.012),
                0x2a2a2a,
                [0.0, -0.1, 0.1],
                [0.0, 0.0, 0.75],
                ONE,
            );
            k.cl(
                Hips,
                bx(0.3, 0.24, 0.09),
                o.pack.unwrap_or(0x2a3a6a),
                [-0.2, 0.02, 0.02],
                [0.0, PI / 2.0, 0.0],
                ONE,
            );
            for sh in [ShL, ShR] {
                k.cp(
                    sh,
                    cyl(0.045, 0.043, 0.1, 10),
                    0xffffff,
                    [0.0, -ls + 0.1, 0.0],
                );
            }
        }
        "courier" => {
            if o.helmet.is_empty() {
                k.cl(
                    Head,
                    geom::sphere_ex(0.128, 16, 10, 0.0, TAU, 0.0, PI * 0.55),
                    0x2f6a4c,
                    [0.0, 0.1, -0.01],
                    [-0.15, 0.0, 0.0],
                    ONE,
                );
                k.cl(
                    Head,
                    bx(0.2, 0.012, 0.08),
                    0x2a2e30,
                    [0.0, 0.175, 0.1],
                    [-0.25, 0.0, 0.0],
                    ONE,
                );
                k.cp(Head, bx(0.26, 0.03, 0.01), 0xffe680, [0.0, 0.17, 0.0]);
            }
            k.cp(Chest, bx(0.42, 0.42, 0.28), 0x3a3f8a, [0.0, -0.1, -0.26]);
            k.cp(Chest, bx(0.425, 0.07, 0.285), 0xffe680, [0.0, 0.03, -0.26]);
            k.cp(Chest, bx(0.2, 0.08, 0.005), 0xffe680, [0.0, -0.14, -0.402]);
            for x in [-0.1, 0.1] {
                k.cl(
                    Chest,
                    bx(0.04, 0.34, 0.015),
                    0x222222,
                    [x, -0.12, 0.112],
                    [-0.1, 0.0, 0.0],
                    ONE,
                );
            }
            k.ring(Spine, 0.15, 0.0, seam, [1.0, 1.0, 0.66]);
            for x in [-0.1, 0.1] {
                k.cp(Chest, bx(0.012, 0.3, 0.005), 0xd8d8d8, [x, -0.15, 0.124]);
            }
            k.cp(Chest, bx(0.008, 0.3, 0.008), 0x222222, [0.01, -0.12, 0.125]);
        }
        "nurse" => {
            let d = dk(o.top, 0.7);
            k.cl(
                Chest,
                bx(0.1, 0.012, 0.03),
                d,
                [-0.03, 0.06, 0.1],
                [0.0, 0.0, 0.7],
                ONE,
            );
            k.cl(
                Chest,
                bx(0.1, 0.012, 0.03),
                d,
                [0.03, 0.06, 0.1],
                [0.0, 0.0, -0.7],
                ONE,
            );
            k.cp(
                Chest,
                bx(0.08, 0.06, 0.01),
                dk(o.top, 0.85),
                [-0.08, -0.12, 0.125],
            );
            k.cp(
                Chest,
                bx(0.006, 0.05, 0.006),
                0x2a2a2a,
                [-0.06, -0.09, 0.128],
            );
            badge(k, -0.05, 0.08);
            k.cp(Neck, bx(0.13, 0.05, 0.02), 0x8ac8e0, [0.0, 0.0, 0.06]);
            for sd in [-1.0f32, 1.0] {
                k.cp(
                    Neck,
                    bx(0.004, 0.004, 0.08),
                    0xf4f4f4,
                    [sd * 0.06, 0.02, 0.02],
                );
            }
            for sh in [ShL, ShR] {
                k.ring(sh, 0.044, -ls + 0.16, dk(o.bottom, 0.7), ONE);
            }
            for ft in [FtL, FtR] {
                k.cp(ft, bx(0.1, 0.035, 0.25), 0xf4f4f4, [0.0, -0.055, 0.05]);
            }
        }
        "tech" => {
            let vp: Vec<[f32; 2]> = torso.iter().take(6).map(|p| [p[0] + 0.03, p[1]]).collect();
            k.cl(
                Spine,
                lathe_slice(&vp, 16, 0.5, TAU - 1.0),
                0x8a7a4a,
                NO,
                NO,
                [1.0, 1.0, 0.7],
            );
            for x in [-0.08, 0.08] {
                for y in [0.15, 0.25] {
                    k.cp(Spine, bx(0.07, 0.06, 0.02), 0x6a5a34, [x, y, 0.12]);
                }
            }
            k.cl(
                Hips,
                cyl(0.17, 0.17, 0.05, 16),
                0x4a3420,
                [0.0, 0.11, 0.0],
                NO,
                [1.0, 1.0, 0.72],
            );
            for a in [-1.1f32, 1.1, 2.4] {
                k.cp(
                    Hips,
                    bx(0.07, 0.1, 0.05),
                    0x5a4028,
                    [a.sin() * 0.17, 0.05, a.cos() * 0.13],
                );
            }
            k.cp(
                Hips,
                cyl(0.012, 0.012, 0.18, 6),
                0x7a5a3a,
                [-0.17, 0.08, 0.06],
            );
            k.cp(Hips, bx(0.09, 0.03, 0.03), 0x555555, [-0.17, 0.09, 0.06]);
            for sh in [ShL, ShR] {
                k.cp(
                    sh,
                    cyl(0.06, 0.058, 0.3, 12),
                    0x2a4a8a,
                    [0.0, -ls + 0.31, 0.0],
                );
            }
            for ft in [FtL, FtR] {
                k.cp(ft, bx(0.11, 0.05, 0.27), 0x2a4a8a, [0.0, -0.045, 0.045]);
            }
            if o.helmet.is_empty() {
                k.cp(
                    Head,
                    geom::sphere_ex(0.11, 16, 8, 0.0, TAU, 0.0, PI * 0.42),
                    0x3a5a7a,
                    [0.0, 0.105, -0.01],
                );
                k.cl(
                    Head,
                    bx(0.15, 0.012, 0.09),
                    0x3a5a7a,
                    [0.0, 0.135, 0.1],
                    [-0.15, 0.0, 0.0],
                    ONE,
                );
            }
        }
        "jp" => {
            collar(k, 0xf2f4f6);
            badge(k, -0.10, 0.06);
            if !f {
                k.cl(
                    Chest,
                    bx(0.036, 0.22, 0.012),
                    0x243a58,
                    [0.0, -0.06, 0.122],
                    [0.08, 0.0, 0.0],
                    ONE,
                );
            } else {
                skirt(k, o.bottom, 0.34, false);
            }
            k.cp(HandL, bx(0.07, 0.24, 0.32), 0x26282e, [0.0, -0.19, 0.0]);
        }
        "firefighter" => {
            if o.helmet.is_empty() {
                k.cp(
                    Head,
                    geom::sphere_ex(0.132, 16, 10, 0.0, TAU, 0.0, PI * 0.52),
                    0xc93b2b,
                    [0.0, 0.108, -0.01],
                );
                k.cp(Head, bx(0.04, 0.05, 0.025), 0xf2c83a, [0.0, 0.155, 0.125]);
                k.cp(Head, bx(0.24, 0.015, 0.18), 0x9c281e, [0.0, 0.095, -0.05]);
            }
            for y in [-0.14, 0.04] {
                k.ring(Chest, 0.165, y, 0xdfe842, [1.0, 1.0, 0.72]);
            }
            k.ring(Spine, 0.158, -0.05, 0xdfe842, [1.0, 1.0, 0.7]);
            for sh in [ShL, ShR] {
                k.ring(sh, 0.058, -ls + 0.14, 0xdfe842, ONE);
            }
            k.cp(Chest, bx(0.18, 0.26, 0.12), 0x454a52, [0.0, -0.08, -0.18]);
            for ft in [FtL, FtR] {
                k.cp(ft, bx(0.115, 0.06, 0.28), 0x141414, [0.0, -0.04, 0.045]);
            }
        }
        "police" => {
            if o.helmet.is_empty() {
                k.cp(
                    Head,
                    geom::sphere_ex(0.124, 16, 8, 0.0, TAU, 0.0, PI * 0.44),
                    0x1b2940,
                    [0.0, 0.105, -0.01],
                );
                k.cl(
                    Head,
                    bx(0.18, 0.014, 0.095),
                    0x111824,
                    [0.0, 0.135, 0.105],
                    [-0.18, 0.0, 0.0],
                    ONE,
                );
                k.cp(Head, bx(0.036, 0.036, 0.01), 0xe6c34e, [0.0, 0.165, 0.115]);
            }
            collar(k, 0x2d4363);
            k.cp(Chest, bx(0.042, 0.05, 0.012), 0xe6c34e, [0.075, 0.02, 0.13]);
            k.ring(Hips, 0.165, 0.1, 0x181a1f, [1.0, 1.0, 0.7]);
            k.cp(Hips, bx(0.07, 0.12, 0.06), 0x1b1d22, [0.16, 0.03, 0.02]);
            k.cp(Chest, bx(0.03, 0.08, 0.03), 0x1a1a1a, [-0.12, 0.08, 0.09]);
        }
        "reservist" => {
            if o.helmet.is_empty() {
                k.cp(
                    Head,
                    geom::sphere_ex(0.122, 16, 8, 0.0, TAU, 0.0, PI * 0.44),
                    0x3c4731,
                    [0.0, 0.102, -0.01],
                );
                k.cl(
                    Head,
                    bx(0.17, 0.012, 0.09),
                    0x36402c,
                    [0.0, 0.13, 0.10],
                    [-0.16, 0.0, 0.0],
                    ONE,
                );
            }
            if o.vest.is_empty() {
                k.cp(Chest, bx(0.24, 0.2, 0.06), 0x353d2b, [0.0, -0.06, 0.125]);
                for x in [-0.07, 0.0, 0.07] {
                    k.cp(Chest, bx(0.05, 0.1, 0.035), 0x293022, [x, -0.09, 0.15]);
                }
            }
            k.ring(Hips, 0.165, 0.1, 0x2a2e24, [1.0, 1.0, 0.7]);
        }
        "chef" => {
            k.ring(Head, 0.116, 0.06, 0xf4f4f0, ONE);
            k.cp(Chest, bx(0.24, 0.34, 0.02), 0x8c2f26, [0.0, -0.09, 0.132]);
            k.cl(
                Hips,
                bx(0.26, 0.28, 0.03),
                0x8c2f26,
                [0.0, -0.08, 0.145],
                NO,
                ONE,
            );
            k.cp(Hips, bx(0.16, 0.1, 0.02), 0x6e231b, [0.0, -0.02, 0.155]);
        }
        "doctor" => {
            collar(k, 0xf6f8fa);
            for sd in [-1.0f32, 1.0] {
                k.cl(
                    Chest,
                    bx(0.03, 0.24, 0.012),
                    0x22262b,
                    [sd * 0.065, -0.02, 0.128],
                    [0.0, 0.0, -sd * 0.18],
                    ONE,
                );
            }
            k.cp(
                Chest,
                cyl(0.022, 0.022, 0.012, 10),
                0xc8ccd0,
                [0.06, -0.14, 0.135],
            );
            badge(k, -0.02, -0.075);
            for ft in [FtL, FtR] {
                k.cp(ft, bx(0.1, 0.035, 0.25), 0xeef2f4, [0.0, -0.055, 0.05]);
            }
        }
        "mechanic" => {
            if o.helmet.is_empty() {
                k.cp(
                    Head,
                    geom::sphere_ex(0.118, 16, 8, 0.0, TAU, 0.0, PI * 0.43),
                    0x363b44,
                    [0.0, 0.104, -0.01],
                );
                k.cl(
                    Head,
                    bx(0.17, 0.012, 0.09),
                    0x282c34,
                    [0.0, 0.132, 0.10],
                    [-0.16, 0.0, 0.0],
                    ONE,
                );
            }
            k.cp(Chest, bx(0.26, 0.28, 0.04), 0xb85c28, [0.0, -0.06, 0.125]);
            k.ring(Hips, 0.168, 0.1, 0x3b2d20, [1.0, 1.0, 0.72]);
            k.cp(Hips, bx(0.08, 0.1, 0.045), 0x523f2c, [-0.15, 0.05, 0.04]);
            k.cp(Hips, bx(0.025, 0.16, 0.02), 0x8e969e, [0.16, 0.06, 0.02]);
        }
        "reporter" => {
            for x in [-0.08, 0.08] {
                k.cp(Chest, bx(0.09, 0.11, 0.025), 0x202832, [x, -0.1, 0.132]);
            }
            k.cp(
                Chest,
                bx(0.08, 0.045, 0.015),
                0x2e64b8,
                [-0.075, 0.02, 0.135],
            );
            k.cl(
                Chest,
                bx(0.045, 0.56, 0.012),
                0x1b1d20,
                [0.0, -0.09, 0.105],
                [0.0, 0.0, 0.72],
                ONE,
            );
            k.cp(Hips, bx(0.12, 0.085, 0.09), 0x16181c, [0.13, 0.02, 0.08]);
            k.cp(
                Hips,
                cyl(0.03, 0.03, 0.05, 10),
                0x2d3238,
                [0.15, 0.02, 0.13],
            );
        }
        "coach" => {
            k.ring(Head, 0.116, 0.065, 0xeb6a2b, ONE);
            for sd in [-1.0f32, 1.0] {
                k.cp(
                    Chest,
                    bx(0.022, 0.3, 0.01),
                    0xeb6a2b,
                    [sd * 0.12, -0.05, 0.115],
                );
            }
            for sh in [ShL, ShR] {
                k.ring(sh, 0.05, -ls + 0.22, 0xeb6a2b, ONE);
            }
            for ft in [FtL, FtR] {
                k.cp(ft, bx(0.105, 0.04, 0.26), 0xeb6a2b, [0.0, -0.05, 0.05]);
            }
        }
        "temple" => {
            collar(k, 0xd4c6aa);
            k.cl(
                Chest,
                bx(0.07, 0.56, 0.014),
                0x9c2820,
                [0.0, -0.07, 0.105],
                [0.0, 0.0, -0.7],
                ONE,
            );
            k.cl(
                Chest,
                geom::torus(0.085, 0.009, 6, 16, PI),
                0x6e4326,
                [0.0, 0.015, 0.06],
                [-0.35, 0.0, PI],
                ONE,
            );
            k.cp(Chest, bx(0.06, 0.08, 0.015), 0xc9962b, [0.0, 0.02, 0.135]);
        }
        "pharmacist" => {
            collar(k, 0xf2f4f2);
            k.cl(
                Chest,
                bx(0.06, 0.22, 0.01),
                0x4b8e78,
                [0.0, -0.04, 0.12],
                [0.06, 0.0, 0.0],
                ONE,
            );
            badge(k, -0.03, 0.075);
            k.cp(
                Chest,
                bx(0.045, 0.045, 0.01),
                0x3b8e5e,
                [-0.075, 0.03, 0.135],
            );
        }
        "droneop" => {
            k.cp(
                Head,
                geom::sphere_ex(0.122, 16, 8, 0.0, TAU, 0.0, PI * 0.44),
                0x22262e,
                [0.0, 0.105, -0.01],
            );
            k.cp(Chest, bx(0.32, 0.36, 0.18), 0x262b35, [0.0, -0.08, -0.2]);
            k.cp(Chest, bx(0.325, 0.04, 0.185), 0xd96b27, [0.0, 0.04, -0.2]);
            k.cp(
                Chest,
                cyl(0.006, 0.004, 0.24, 6),
                0x16181c,
                [-0.11, 0.16, -0.22],
            );
            k.cp(Chest, bx(0.12, 0.06, 0.04), 0x1f2228, [0.0, -0.14, 0.14]);
        }
        "mountaineer" => {
            if o.helmet.is_empty() {
                k.cp(
                    Head,
                    geom::sphere_ex(0.122, 16, 8, 0.0, TAU, 0.0, PI * 0.43),
                    0x5a4632,
                    [0.0, 0.105, -0.01],
                );
            }
            k.cp(Chest, bx(0.34, 0.42, 0.2), 0x355e4b, [0.0, -0.06, -0.22]);
            k.cp(
                Chest,
                cyl(0.07, 0.07, 0.32, 10),
                0xc47d24,
                [0.0, 0.16, -0.22],
            );
            k.ring(Hips, 0.168, 0.1, 0x2b241c, [1.0, 1.0, 0.72]);
            for ft in [FtL, FtR] {
                k.cp(ft, bx(0.112, 0.05, 0.27), 0x4d3320, [0.0, -0.045, 0.045]);
            }
        }
        _ => {}
    }
}

/// 3D worn headgear & ballistic armor vests mounted onto `Head` / `Chest` joints.
fn worn_armor(k: &mut Kit, o: &RigOpts) {
    use J::*;
    match o.helmet {
        "mhelmet" => {
            // Commuter full-face motorcycle helmet with smoked visor, chin bar & racing vent stripes
            k.cl(
                Head,
                geom::sphere_ex(0.128, 18, 10, 0.0, TAU, 0.0, PI * 0.58),
                0xf0f2f5,
                [0.0, 0.10, -0.01],
                NO,
                [0.98, 0.98, 1.08],
            );
            k.cl(
                Head,
                geom::torus(0.124, 0.010, 4, 20, TAU),
                0x22252b,
                [0.0, 0.095, -0.01],
                [PI / 2.0, 0.0, 0.0],
                [0.98, 1.08, 1.0],
            );
            // Dark polycarbonate shield + chin guard
            k.cl(
                Head,
                geom::sphere_ex(0.121, 14, 7, -0.88, 1.76, 0.58, 0.76),
                0x171c24,
                [0.0, 0.095, 0.01],
                NO,
                [0.98, 0.96, 1.08],
            );
            k.cp(Head, bx(0.16, 0.05, 0.065), 0xe6e8ec, [0.0, 0.018, 0.092]);
            k.cp(Head, bx(0.06, 0.025, 0.015), 0x22252b, [0.0, 0.018, 0.126]);
            k.cp(Head, bx(0.026, 0.022, 0.15), 0xd94b2b, [0.0, 0.225, -0.01]);
            for sd in [-1.0f32, 1.0] {
                k.cp(
                    Head,
                    bx(0.012, 0.026, 0.10),
                    0xd94b2b,
                    [sd * 0.122, 0.11, -0.01],
                );
            }
        }
        "helmet" => {
            // Composite steel-pot combat helmet with liner ring and straps
            k.cl(
                Head,
                geom::sphere_ex(0.122, 16, 9, 0.0, TAU, 0.0, PI * 0.54),
                0x4a5433,
                [0.0, 0.102, -0.01],
                NO,
                [0.98, 0.96, 1.08],
            );
            k.cl(
                Head,
                geom::torus(0.119, 0.010, 4, 18, TAU),
                0x3a4326,
                [0.0, 0.105, -0.01],
                [PI / 2.0, 0.0, 0.0],
                [0.98, 1.08, 1.0],
            );
            for sd in [-1.0f32, 1.0] {
                k.cp(
                    Head,
                    bx(0.012, 0.09, 0.012),
                    0x222222,
                    [sd * 0.088, 0.04, 0.02],
                );
            }
        }
        "rochelm" => {
            // FAST high-cut Kevlar helmet with NVG shroud, side ARC rails & battery pack
            k.cl(
                Head,
                geom::sphere_ex(0.124, 18, 9, 0.0, TAU, 0.0, PI * 0.52),
                0x465232,
                [0.0, 0.104, -0.01],
                NO,
                [0.98, 0.96, 1.08],
            );
            k.cl(
                Head,
                geom::torus(0.121, 0.009, 4, 18, TAU),
                0x2b3220,
                [0.0, 0.108, -0.01],
                [PI / 2.0, 0.0, 0.0],
                [0.98, 1.08, 1.0],
            );
            // Front aluminum NVG shroud
            k.cp(Head, bx(0.048, 0.046, 0.018), 0x1b1e20, [0.0, 0.155, 0.118]);
            // Twin side ARC Picatinny rails
            for sd in [-1.0f32, 1.0] {
                k.cl(
                    Head,
                    bx(0.014, 0.022, 0.11),
                    0x252822,
                    [sd * 0.116, 0.125, -0.01],
                    [0.0, 0.0, -sd * 0.12],
                    ONE,
                );
                k.cp(
                    Head,
                    bx(0.012, 0.088, 0.012),
                    0x22241f,
                    [sd * 0.09, 0.04, 0.02],
                );
            }
            // Counterweight battery pouch + morale patch
            k.cp(
                Head,
                bx(0.072, 0.045, 0.032),
                0x5c533c,
                [0.0, 0.128, -0.132],
            );
        }
        _ => {}
    }
    let w = if o.female { 0.88 } else { 1.0 };
    match o.vest {
        "pvest" => {
            // Taipei police navy Kevlar patrol vest with reflective badge strip and shoulder radio mic
            k.cp(
                Chest,
                bx(0.32 * w, 0.28, 0.055),
                0x1b2b44,
                [0.0, -0.12, 0.108],
            );
            k.cp(
                Chest,
                bx(0.32 * w, 0.30, 0.055),
                0x1b2b44,
                [0.0, -0.12, -0.115],
            );
            k.cp(
                Chest,
                bx(0.28 * w, 0.026, 0.012),
                0xd8e2ee,
                [0.0, -0.03, 0.136],
            );
            k.cp(
                Chest,
                bx(0.28 * w, 0.026, 0.012),
                0xd8e2ee,
                [0.0, -0.04, -0.144],
            );
            for x in [-0.07 * w, 0.07 * w] {
                k.cp(Chest, bx(0.075, 0.095, 0.035), 0x162235, [x, -0.17, 0.14]);
            }
            k.cp(
                Chest,
                bx(0.045, 0.06, 0.025),
                0x121417,
                [-0.11 * w, -0.02, 0.138],
            );
            for sd in [-1.0f32, 1.0] {
                k.cp(
                    Chest,
                    bx(0.055, 0.024, 0.22),
                    0x1b2b44,
                    [sd * 0.10 * w, 0.055, -0.004],
                );
            }
        }
        "vest" => {
            // Charcoal ballistic plate carrier with MOLLE webbing and triple mag pouches
            k.cp(
                Chest,
                bx(0.34 * w, 0.30, 0.06),
                0x2b3036,
                [0.0, -0.13, 0.11],
            );
            k.cp(
                Chest,
                bx(0.34 * w, 0.31, 0.06),
                0x2b3036,
                [0.0, -0.13, -0.118],
            );
            for y in [-0.07f32, -0.13, -0.19] {
                k.cp(Chest, bx(0.28 * w, 0.014, 0.01), 0x1d2024, [0.0, y, 0.142]);
            }
            for x in [-0.09 * w, 0.0, 0.09 * w] {
                k.cp(Chest, bx(0.075, 0.10, 0.042), 0x383e46, [x, -0.20, 0.152]);
            }
            for sd in [-1.0f32, 1.0] {
                k.cp(
                    Chest,
                    bx(0.06, 0.026, 0.23),
                    0x2b3036,
                    [sd * 0.105 * w, 0.055, -0.004],
                );
            }
        }
        "rocvest" => {
            // Level-III digital-olive ceramic plate carrier, triple 5.56 pouches, IFAK & camelbak
            k.cp(
                Chest,
                bx(0.35 * w, 0.31, 0.065),
                0x444e32,
                [0.0, -0.13, 0.112],
            );
            k.cp(
                Chest,
                bx(0.35 * w, 0.32, 0.065),
                0x444e32,
                [0.0, -0.13, -0.12],
            );
            // Beveled SAPI armor plate face
            k.cp(
                Chest,
                bx(0.26 * w, 0.22, 0.022),
                0x394228,
                [0.0, -0.10, 0.142],
            );
            for x in [-0.105 * w, 0.0, 0.105 * w] {
                k.cp(Chest, bx(0.082, 0.115, 0.048), 0x525e3c, [x, -0.20, 0.158]);
            }
            // Upper chest admin pouch + coyote tan patch
            k.cp(Chest, bx(0.11, 0.065, 0.025), 0x8e7d4a, [0.0, -0.03, 0.152]);
            // Side cummerbund soft-armor plates & shoulder pads
            for sd in [-1.0f32, 1.0] {
                k.cp(
                    Chest,
                    bx(0.03, 0.13, 0.18),
                    0x3e472c,
                    [sd * 0.175 * w, -0.18, -0.005],
                );
                k.cp(
                    Chest,
                    bx(0.068, 0.030, 0.24),
                    0x444e32,
                    [sd * 0.11 * w, 0.055, -0.004],
                );
                k.cp(
                    Chest,
                    bx(0.038, 0.022, 0.035),
                    0x22241f,
                    [sd * 0.11 * w, 0.05, 0.095],
                );
            }
            // Rear hydration pack + drag handle
            k.cp(
                Chest,
                bx(0.24 * w, 0.22, 0.09),
                0x3a422b,
                [0.0, -0.13, -0.185],
            );
            k.cp(Chest, bx(0.08, 0.022, 0.024), 0x22241f, [0.0, 0.04, -0.158]);
        }
        _ => {}
    }
}

// ---- firearms.ts (the models the soldiers and the player carry) ----
// One stylised low-poly model per gun: origin at the pistol grip in the hand, muzzle
// along +Z, top +Y, the gun's right side (ejection port, bolt handle) −X.
const STEEL: u32 = 0x2c3034;
const BLK: u32 = 0x1b1e21;
const DARK: u32 = 0x24282b;
const GUNM: u32 = 0x3a3f43;
const PLA_OD: u32 = 0x4c5340;
const PLA_TAN: u32 = 0x6d6650;
const ROC_GRN: u32 = 0x3c4434;
const OD: u32 = 0x55603a;
const BRASS: u32 = 0xb08a3a;
const LENS: u32 = 0x1f3a48;
const RED: u32 = 0x7a2a22;

enum P {
    B(f32, f32, f32, f32, f32, f32, u32, f32),
    C(f32, f32, f32, f32, f32, u32, usize),
    Cy(f32, f32, f32, f32, f32, u32, usize),
    Cx(f32, f32, f32, f32, f32, u32, usize),
}
fn b(w: f32, h: f32, l: f32, x: f32, y: f32, z: f32, c: u32) -> P {
    P::B(w, h, l, x, y, z, c, 0.0)
}
fn br(w: f32, h: f32, l: f32, x: f32, y: f32, z: f32, c: u32, rx: f32) -> P {
    P::B(w, h, l, x, y, z, c, rx)
}
fn c(r: f32, l: f32, x: f32, y: f32, z: f32, col: u32) -> P {
    P::C(r, l, x, y, z, col, 8)
}
fn cs(r: f32, l: f32, x: f32, y: f32, z: f32, col: u32, seg: usize) -> P {
    P::C(r, l, x, y, z, col, seg)
}
fn cy(r: f32, l: f32, x: f32, y: f32, z: f32, col: u32) -> P {
    P::Cy(r, l, x, y, z, col, 10)
}
fn cx(r: f32, l: f32, x: f32, y: f32, z: f32, col: u32) -> P {
    P::Cx(r, l, x, y, z, col, 10)
}

type Spec = (Vec<P>, [f32; 3]);

fn push_rail_teeth(v: &mut Vec<P>, y: f32, z_start: f32, z_end: f32, col: u32) {
    let mut z = z_start;
    while z <= z_end {
        v.push(b(0.022, 0.005, 0.007, 0.0, y, z, col));
        z += 0.022;
    }
}

fn pistol(frame: u32, slide: u32) -> Spec {
    (
        vec![
            b(0.03, 0.034, 0.19, 0.0, 0.045, 0.05, slide),
            b(0.032, 0.006, 0.12, 0.0, 0.064, 0.03, GUNM),
            b(0.026, 0.006, 0.038, -0.004, 0.061, 0.055, DARK), // ejection port recess
            b(0.028, 0.022, 0.15, 0.0, 0.019, 0.045, frame),
            br(0.03, 0.1, 0.046, 0.0, -0.034, -0.008, frame, -0.26),
            br(0.032, 0.008, 0.05, 0.0, -0.084, -0.022, BLK, -0.26),
            b(0.008, 0.008, 0.05, 0.0, -0.005, 0.035, frame),
            b(0.008, 0.026, 0.008, 0.0, 0.006, 0.06, frame),
            b(0.006, 0.018, 0.006, 0.0, 0.007, 0.028, STEEL),
            b(0.006, 0.009, 0.008, 0.0, 0.066, 0.138, BLK),
            b(0.022, 0.009, 0.008, 0.0, 0.066, -0.036, BLK),
            c(0.008, 0.02, 0.0, 0.045, 0.15, STEEL),
            b(0.012, 0.012, 0.02, 0.0, 0.045, -0.05, STEEL),
        ],
        [0.0, 0.045, 0.165],
    )
}

/// Glock 19 9mm police service pistol with serrated squared slide and tactical weapon light.
fn glock19() -> Spec {
    let mut v = vec![
        b(0.031, 0.032, 0.186, 0.0, 0.046, 0.048, BLK),
        b(0.027, 0.006, 0.036, -0.004, 0.061, 0.055, STEEL), // extractor/chamber hood
        b(0.028, 0.021, 0.155, 0.0, 0.019, 0.045, DARK),
        br(0.030, 0.098, 0.045, 0.0, -0.034, -0.008, DARK, -0.28),
        br(0.033, 0.010, 0.050, 0.0, -0.083, -0.023, BLK, -0.28),
        b(0.008, 0.007, 0.052, 0.0, -0.004, 0.036, DARK),
        b(0.008, 0.024, 0.008, 0.0, 0.007, 0.060, DARK),
        b(0.005, 0.016, 0.006, 0.0, 0.007, 0.030, STEEL),
        // White-dot tritium sights
        b(0.006, 0.009, 0.007, 0.0, 0.066, 0.132, 0xe8edf2),
        b(0.022, 0.009, 0.008, 0.0, 0.066, -0.036, BLK),
        c(0.0085, 0.022, 0.0, 0.045, 0.148, STEEL),
        // Under-barrel compact tactical weapon light + glowing bezel lens
        b(0.026, 0.024, 0.062, 0.0, -0.002, 0.096, STEEL),
        c(0.013, 0.028, 0.0, -0.002, 0.128, GUNM),
        c(0.010, 0.004, 0.0, -0.002, 0.143, LENS),
    ];
    for z in [-0.026f32, -0.016, -0.006, 0.104, 0.114] {
        v.push(b(0.033, 0.024, 0.004, 0.0, 0.046, z, GUNM));
    }
    (v, [0.0, 0.045, 0.165])
}

/// AR-pattern rifle (T91 flat-top with flip sights, T65K2 with carry handle).
fn ar_rifle(handle: bool, poly: u32) -> Spec {
    let mut v = vec![
        b(0.038, 0.05, 0.2, 0.0, 0.022, 0.02, GUNM),
        b(0.042, 0.046, 0.25, 0.0, 0.066, 0.035, GUNM),
        b(0.006, 0.02, 0.05, -0.022, 0.068, 0.06, BLK),
        b(0.03, 0.01, 0.025, 0.0, 0.094, -0.085, BLK),
    ];
    if handle {
        v.push(b(0.02, 0.034, 0.13, 0.0, 0.11, 0.02, GUNM));
        v.push(b(0.02, 0.03, 0.02, 0.0, 0.12, -0.035, BLK));
    } else {
        v.push(b(0.024, 0.012, 0.24, 0.0, 0.095, 0.04, BLK));
        push_rail_teeth(&mut v, 0.102, -0.06, 0.14, DARK);
        v.push(b(0.02, 0.022, 0.018, 0.0, 0.11, -0.06, BLK));
    }
    v.extend([
        b(0.056, 0.06, 0.26, 0.0, 0.062, 0.29, poly),
        b(0.058, 0.004, 0.24, 0.0, 0.093, 0.29, BLK),
        c(0.011, 0.2, 0.0, 0.066, 0.5, STEEL),
        b(0.012, 0.06, 0.016, 0.0, 0.1, 0.43, BLK),
        b(0.03, 0.008, 0.02, 0.0, 0.068, 0.43, BLK),
        c(0.015, 0.055, 0.0, 0.066, 0.625, BLK),
        br(0.03, 0.088, 0.04, 0.0, -0.034, -0.025, BLK, -0.32),
        b(0.006, 0.008, 0.055, 0.0, -0.004, 0.035, BLK),
        br(0.028, 0.09, 0.062, 0.0, -0.035, 0.095, DARK, 0.12),
        br(0.028, 0.07, 0.058, 0.0, -0.105, 0.112, DARK, 0.32),
        c(0.016, 0.16, 0.0, 0.05, -0.17, GUNM),
        b(0.04, 0.085, 0.16, 0.0, 0.032, -0.28, poly),
        b(0.044, 0.1, 0.016, 0.0, 0.026, -0.365, BLK),
    ]);
    (v, [0.0, 0.066, 0.655])
}

/// Modern XT-112 combat rifle: monolithic Picatinny rail, M-LOK free-float handguard,
/// red-dot optic + riser, angled foregrip, windowed curved PMAG & ribbed adjustable stock.
fn xt112() -> Spec {
    const FDE: u32 = 0x6c6148;
    let mut v = vec![
        b(0.038, 0.048, 0.21, 0.0, 0.022, 0.02, GUNM),
        b(0.040, 0.046, 0.26, 0.0, 0.066, 0.035, ROC_GRN),
        b(0.006, 0.020, 0.055, -0.021, 0.068, 0.06, STEEL),
        // Monolithic full-length top rail + vented M-LOK handguard
        b(0.024, 0.010, 0.48, 0.0, 0.094, 0.16, BLK),
        b(0.048, 0.056, 0.28, 0.0, 0.064, 0.29, ROC_GRN),
        // Vented barrel sleeve visible under rail
        c(0.012, 0.22, 0.0, 0.065, 0.49, STEEL),
        // 3-prong tactical flash hider
        c(0.016, 0.058, 0.0, 0.065, 0.618, BLK),
        b(0.032, 0.008, 0.024, 0.0, 0.065, 0.615, DARK),
        // Angled tactical foregrip on handguard bottom
        br(0.026, 0.062, 0.030, 0.0, 0.012, 0.26, BLK, 0.35),
        // Pistol grip + trigger guard + brass cartridge window PMAG
        br(0.030, 0.088, 0.040, 0.0, -0.034, -0.025, FDE, -0.32),
        b(0.006, 0.008, 0.055, 0.0, -0.004, 0.035, BLK),
        br(0.028, 0.092, 0.062, 0.0, -0.036, 0.096, BLK, 0.12),
        br(0.028, 0.072, 0.058, 0.0, -0.106, 0.114, FDE, 0.32),
        b(0.030, 0.038, 0.014, 0.0, -0.062, 0.102, BRASS),
        // Red-dot tactical optic on riser mount
        b(0.026, 0.022, 0.062, 0.0, 0.110, 0.04, BLK),
        c(0.021, 0.092, 0.0, 0.132, 0.04, BLK),
        c(0.017, 0.004, 0.0, 0.132, 0.088, LENS),
        c(0.016, 0.004, 0.0, 0.132, -0.008, LENS),
        // Buffer tube + crane buttstock with cheek rest
        c(0.017, 0.17, 0.0, 0.050, -0.17, GUNM),
        b(0.044, 0.088, 0.17, 0.0, 0.034, -0.28, ROC_GRN),
        b(0.046, 0.028, 0.13, 0.0, 0.084, -0.27, FDE),
        b(0.046, 0.104, 0.018, 0.0, 0.026, -0.368, BLK),
    ];
    push_rail_teeth(&mut v, 0.101, -0.06, 0.38, DARK);
    (v, [0.0, 0.065, 0.655])
}

/// T77 compact 9mm SMG: stamped receiver, perforated circular barrel shroud,
/// grip-fed long 9mm magazine, and collapsible twin-rod wire buttstock.
fn t77() -> Spec {
    let mut v = vec![
        b(0.040, 0.056, 0.25, 0.0, 0.052, 0.07, GUNM),
        b(0.026, 0.012, 0.16, 0.0, 0.086, 0.06, STEEL),
        // Perforated tubular shroud + protruding muzzle barrel
        c(0.019, 0.15, 0.0, 0.052, 0.24, DARK),
        c(0.010, 0.07, 0.0, 0.052, 0.33, STEEL),
        // Grip + long vertical 30rd 9mm magazine protruding below grip
        br(0.034, 0.095, 0.044, 0.0, -0.026, -0.005, BLK, -0.10),
        br(0.026, 0.145, 0.034, 0.0, -0.105, -0.016, DARK, -0.10),
        b(0.007, 0.008, 0.046, 0.0, -0.002, 0.044, BLK),
        // Cocking handle knob & sights
        cx(0.006, 0.028, -0.028, 0.068, 0.12, STEEL),
        b(0.014, 0.018, 0.014, 0.0, 0.098, 0.16, BLK),
        b(0.018, 0.018, 0.016, 0.0, 0.098, -0.04, BLK),
        // Collapsible twin wire stock rails + buttpad
        b(0.008, 0.008, 0.21, -0.018, 0.048, -0.15, STEEL),
        b(0.008, 0.008, 0.21, 0.018, 0.048, -0.15, STEEL),
        b(0.038, 0.082, 0.018, 0.0, 0.036, -0.255, BLK),
    ];
    for z in [0.19f32, 0.23, 0.27] {
        v.push(cx(0.0195, 0.040, 0.0, 0.052, z, STEEL));
    }
    (v, [0.0, 0.052, 0.37])
}

/// MP5SD integrally suppressed 9mm SMG: fluted steel receiver, wide suppressor tube,
/// iconic curved 9mm magazine, H&K rotary drum sight, and collapsible A3 wire stock.
fn mp5() -> Spec {
    let mut v = vec![
        b(0.038, 0.056, 0.24, 0.0, 0.052, 0.07, GUNM),
        b(0.028, 0.020, 0.15, 0.0, 0.086, 0.05, BLK),
        // Ribbed circular SD forearm + thick integrated matte suppressor cylinder
        c(0.024, 0.16, 0.0, 0.048, 0.24, DARK),
        c(0.022, 0.18, 0.0, 0.048, 0.39, GUNM),
        c(0.023, 0.016, 0.0, 0.048, 0.47, BLK),
        // Forward cocking tube & charging handle above suppressor
        c(0.011, 0.14, 0.0, 0.076, 0.24, STEEL),
        cx(0.006, 0.028, 0.022, 0.078, 0.28, BLK),
        // Rotary drum rear sight & hooded front sight
        cy(0.011, 0.016, 0.0, 0.098, -0.02, BLK),
        c(0.012, 0.018, 0.0, 0.096, 0.28, BLK),
        // Angled grip & classic curved 9mm magazine
        br(0.032, 0.092, 0.042, 0.0, -0.028, -0.01, BLK, -0.28),
        b(0.007, 0.008, 0.05, 0.0, -0.002, 0.04, BLK),
        br(0.022, 0.09, 0.038, 0.0, -0.036, 0.10, DARK, 0.18),
        br(0.022, 0.075, 0.036, 0.0, -0.106, 0.122, DARK, 0.40),
        // Dual collapsible A3 stock rods + rubber buttplate
        b(0.008, 0.008, 0.24, -0.018, 0.050, -0.16, STEEL),
        b(0.008, 0.008, 0.24, 0.018, 0.050, -0.16, STEEL),
        b(0.040, 0.094, 0.020, 0.0, 0.032, -0.285, BLK),
    ];
    push_rail_teeth(&mut v, 0.098, -0.01, 0.11, DARK);
    (v, [0.0, 0.048, 0.485])
}

/// Police M870 pump-action 12-gauge shotgun with full-length tube mag, ribbed pump, and 4-shell side saddle.
fn m870() -> Spec {
    let mut v = vec![
        b(0.042, 0.064, 0.23, 0.0, 0.046, 0.03, STEEL),
        b(0.028, 0.008, 0.052, -0.008, 0.058, 0.05, GUNM),
        // Heavy matte barrel + full-length magazine tube + front clamp
        c(0.013, 0.48, 0.0, 0.066, 0.37, STEEL),
        c(0.0135, 0.42, 0.0, 0.034, 0.34, GUNM),
        b(0.030, 0.048, 0.018, 0.0, 0.050, 0.51, BLK),
        b(0.014, 0.016, 0.016, 0.0, 0.084, 0.59, 0xf2b83a), // tritium bead sight
        b(0.018, 0.018, 0.024, 0.0, 0.086, -0.04, BLK),     // ghost ring sight
        // Polymer pump forend + grip ribs
        b(0.046, 0.046, 0.16, 0.0, 0.034, 0.28, BLK),
        // Trigger guard + polymer police stock + thick recoil buttpad
        br(0.030, 0.088, 0.042, 0.0, -0.032, -0.06, BLK, -0.42),
        b(0.007, 0.008, 0.052, 0.0, -0.002, 0.02, BLK),
        b(0.040, 0.082, 0.27, 0.0, 0.026, -0.23, BLK),
        b(0.044, 0.102, 0.024, 0.0, 0.020, -0.372, DARK),
        // Side-saddle plate + 4 vertical 12-gauge shells on receiver
        b(0.008, 0.036, 0.11, 0.024, 0.046, 0.03, DARK),
    ];
    for z in [-0.012f32, 0.016, 0.044, 0.072] {
        v.push(cy(0.009, 0.044, 0.030, 0.048, z, RED));
        v.push(cy(0.0095, 0.012, 0.030, 0.024, z, BRASS));
    }
    for z in [0.22f32, 0.25, 0.28, 0.31, 0.34] {
        v.push(b(0.050, 0.040, 0.010, 0.0, 0.032, z, DARK));
    }
    (v, [0.0, 0.066, 0.62])
}

/// T108 heavy bolt-action precision sniper chassis with fluted barrel, baffled brake, bipod & LPVO.
fn t108() -> Spec {
    let mut v = vec![
        b(0.042, 0.058, 0.26, 0.0, 0.048, 0.04, DARK),
        b(0.044, 0.044, 0.29, 0.0, 0.042, 0.28, ROC_GRN),
        // Top chassis rail + bottom bipod rail
        b(0.024, 0.010, 0.52, 0.0, 0.082, 0.15, BLK),
        // Heavy fluted free-float barrel + 3-baffle rectangular muzzle brake
        c(0.014, 0.58, 0.0, 0.058, 0.45, STEEL),
        b(0.034, 0.028, 0.068, 0.0, 0.058, 0.76, BLK),
        b(0.038, 0.032, 0.014, 0.0, 0.058, 0.74, DARK),
        b(0.038, 0.032, 0.014, 0.0, 0.058, 0.78, DARK),
        // Oversized tactical bolt handle + cylindrical bolt knob on right side (-X)
        cx(0.006, 0.052, -0.044, 0.062, -0.02, STEEL),
        cx(0.011, 0.016, -0.072, 0.062, -0.02, BLK),
        // Folded precision bipod legs
        br(0.009, 0.18, 0.012, -0.024, -0.06, 0.39, BLK, 0.48),
        br(0.009, 0.18, 0.012, 0.024, -0.06, 0.39, BLK, 0.48),
        // Ergonomic grip, trigger guard & AICS 5-round box magazine
        br(0.032, 0.090, 0.042, 0.0, -0.036, -0.03, BLK, -0.26),
        b(0.006, 0.008, 0.052, 0.0, -0.002, 0.03, BLK),
        b(0.028, 0.048, 0.074, 0.0, -0.012, 0.075, DARK),
        // Skeletonized precision chassis stock + adjustable cheek riser + monopod
        b(0.034, 0.028, 0.25, 0.0, 0.058, -0.23, ROC_GRN),
        b(0.028, 0.022, 0.23, 0.0, 0.004, -0.23, DARK),
        b(0.044, 0.034, 0.15, 0.0, 0.092, -0.23, BLK),
        b(0.048, 0.118, 0.020, 0.0, 0.032, -0.365, BLK),
        b(0.018, 0.036, 0.020, 0.0, -0.020, -0.31, STEEL),
    ];
    push_rail_teeth(&mut v, 0.089, -0.08, 0.38, DARK);
    v.extend(scope_parts(0.126, 0.06, 0.38));
    (v, [0.0, 0.058, 0.805])
}

/// QBZ-191-like conventional rifle; `long` + `scope` make the QBU-191 marksman rifle.
fn pla191(poly: u32, long: bool, scope: bool) -> Spec {
    let l = if long { 0.16 } else { 0.0 };
    let mut v = vec![
        b(0.042, 0.075, 0.27, 0.0, 0.042, 0.03, poly),
        b(0.024, 0.012, 0.44 + l, 0.0, 0.087, 0.1 + l / 2.0, BLK),
        b(0.006, 0.02, 0.05, -0.023, 0.06, 0.06, BLK),
        b(
            0.05,
            0.055,
            0.25 + l * 0.5,
            0.0,
            0.055,
            0.3 + l * 0.25,
            poly,
        ),
        c(0.011, 0.16 + l, 0.0, 0.062, 0.5 + l * 0.75, STEEL),
        c(0.016, 0.05, 0.0, 0.062, 0.6 + l * 1.25, BLK),
        br(0.03, 0.086, 0.042, 0.0, -0.036, -0.02, BLK, -0.3),
        b(0.006, 0.008, 0.05, 0.0, -0.002, 0.035, BLK),
        br(0.028, 0.095, 0.06, 0.0, -0.04, 0.1, DARK, 0.15),
        br(0.028, 0.06, 0.056, 0.0, -0.11, 0.12, DARK, 0.35),
        b(0.022, 0.022, 0.12, 0.0, 0.05, -0.14, BLK),
        b(0.036, 0.08, 0.16, 0.0, 0.035, -0.27, poly),
        b(0.04, 0.03, 0.12, 0.0, 0.082, -0.26, poly),
        b(0.042, 0.09, 0.016, 0.0, 0.032, -0.355, BLK),
    ];
    push_rail_teeth(&mut v, 0.094, -0.08, 0.28 + l * 0.4, DARK);
    if scope {
        v.extend(scope_parts(0.12, 0.08, 0.3));
    } else {
        v.push(b(0.018, 0.022, 0.018, 0.0, 0.104, 0.36 + l, BLK));
        v.push(b(0.02, 0.024, 0.02, 0.0, 0.104, -0.04, BLK));
    }
    (v, [0.0, 0.062, 0.63 + l * 1.25])
}

fn scope_parts(y: f32, z: f32, len: f32) -> Vec<P> {
    vec![
        c(0.02, len, 0.0, y, z, BLK),
        c(0.027, 0.07, 0.0, y, z + len / 2.0 - 0.02, BLK),
        c(0.024, 0.06, 0.0, y, z - len / 2.0 + 0.03, BLK),
        c(0.02, 0.004, 0.0, y, z + len / 2.0 + 0.016, LENS),
        c(0.018, 0.004, 0.0, y, z - len / 2.0 - 0.002, LENS),
        cy(0.011, 0.018, 0.0, y + 0.026, z, GUNM),
        cx(0.010, 0.018, -0.026, y, z, GUNM),
        b(0.016, 0.028, 0.03, 0.0, y - 0.03, z - 0.08, BLK),
        b(0.016, 0.028, 0.03, 0.0, y - 0.03, z + 0.08, BLK),
    ]
}

/// Bullpup: QBZ-95-1 with a carry handle; QBU-88 with a scope.
fn bullpup(poly: u32, sniper: bool) -> Spec {
    let l = if sniper { 0.28 } else { 0.0 };
    let mut v = vec![
        b(0.05, 0.085, 0.52, 0.0, 0.04, -0.09, poly),
        b(0.054, 0.1, 0.12, 0.0, 0.03, -0.37, poly),
        b(0.056, 0.104, 0.016, 0.0, 0.03, -0.435, BLK),
        b(0.04, 0.045, 0.18, 0.0, 0.03, 0.24, poly),
        c(0.011, 0.14 + l, 0.0, 0.045, 0.39 + l / 2.0, STEEL),
        c(0.015, 0.05, 0.0, 0.045, 0.47 + l, BLK),
        br(0.032, 0.09, 0.044, 0.0, -0.04, 0.0, BLK, -0.2),
        b(0.03, 0.05, 0.11, 0.0, -0.03, 0.06, poly),
        br(0.03, 0.1, 0.064, 0.0, -0.055, -0.13, DARK, 0.18),
        b(0.006, 0.026, 0.06, -0.028, 0.06, -0.2, BLK),
    ];
    if sniper {
        v.extend(scope_parts(0.14, -0.03, 0.3));
        v.push(b(0.04, 0.03, 0.12, 0.0, 0.1, -0.3, poly));
    } else {
        v.push(b(0.026, 0.03, 0.06, 0.0, 0.1, 0.12, poly));
        v.push(b(0.026, 0.03, 0.06, 0.0, 0.1, -0.18, poly));
        v.push(b(0.03, 0.024, 0.36, 0.0, 0.128, -0.03, poly));
    }
    (v, [0.0, 0.045, 0.5 + l])
}

fn t93() -> Spec {
    let mut v = vec![
        b(0.04, 0.05, 0.24, 0.0, 0.05, 0.04, STEEL),
        b(0.022, 0.008, 0.20, 0.0, 0.080, 0.04, BLK),
        c(0.013, 0.56, 0.0, 0.055, 0.44, STEEL),
        c(0.018, 0.06, 0.0, 0.055, 0.74, BLK),
        cx(0.006, 0.048, -0.044, 0.06, -0.02, STEEL),
        cx(0.01, 0.014, -0.075, 0.06, -0.02, BLK),
        b(0.05, 0.06, 0.32, 0.0, 0.03, 0.27, ROC_GRN),
        br(0.008, 0.16, 0.012, -0.02, -0.06, 0.38, BLK, 0.5),
        br(0.008, 0.16, 0.012, 0.02, -0.06, 0.38, BLK, 0.5),
        br(0.032, 0.085, 0.04, 0.0, -0.035, -0.03, ROC_GRN, -0.3),
        b(0.006, 0.008, 0.05, 0.0, -0.002, 0.03, BLK),
        b(0.026, 0.04, 0.07, 0.0, -0.012, 0.07, DARK),
        b(0.048, 0.11, 0.26, 0.0, 0.03, -0.24, ROC_GRN),
        b(0.044, 0.035, 0.16, 0.0, 0.098, -0.24, ROC_GRN),
        b(0.05, 0.12, 0.018, 0.0, 0.03, -0.38, BLK),
    ];
    push_rail_teeth(&mut v, 0.086, -0.05, 0.12, DARK);
    v.extend(scope_parts(0.12, 0.05, 0.36));
    (v, [0.0, 0.055, 0.78])
}

/// Belt-fed GPMG (QJY-88: belt box on the left) or box-fed SAW (T75 / MINIMI).
fn lmg(pla: bool) -> Spec {
    let poly = if pla { PLA_OD } else { ROC_GRN };
    let mut v = vec![
        b(0.062, 0.09, 0.34, 0.0, 0.05, 0.03, GUNM),
        b(0.066, 0.02, 0.2, 0.0, 0.104, 0.0, GUNM),
        c(0.014, 0.46, 0.0, 0.06, 0.45, STEEL),
        c(0.01, 0.34, 0.0, 0.03, 0.38, STEEL),
        b(0.05, 0.05, 0.16, 0.0, 0.055, 0.25, BLK),
        c(0.018, 0.06, 0.0, 0.06, 0.7, BLK),
        b(0.016, 0.07, 0.016, 0.0, 0.13, 0.26, GUNM),
        b(0.016, 0.014, 0.14, 0.0, 0.165, 0.22, GUNM),
        b(0.014, 0.05, 0.014, 0.0, 0.1, 0.62, BLK),
        br(0.01, 0.22, 0.012, -0.035, -0.07, 0.58, BLK, -0.35),
        br(0.01, 0.22, 0.012, 0.035, -0.07, 0.58, BLK, -0.35),
        br(0.034, 0.09, 0.045, 0.0, -0.035, -0.04, BLK, -0.3),
        b(0.006, 0.008, 0.055, 0.0, -0.003, 0.02, BLK),
    ];
    if pla {
        v.push(b(0.08, 0.1, 0.12, 0.075, 0.02, 0.07, poly));
        v.push(b(0.04, 0.03, 0.06, 0.03, 0.07, 0.07, BRASS));
    } else {
        v.push(b(0.08, 0.11, 0.12, 0.0, -0.06, 0.1, poly));
    }
    v.extend([
        b(0.02, 0.06, 0.18, 0.0, 0.04, -0.2, GUNM),
        b(0.044, 0.1, 0.06, 0.0, 0.03, -0.3, poly),
        b(0.046, 0.11, 0.016, 0.0, 0.03, -0.335, BLK),
    ]);
    (v, [0.0, 0.06, 0.73])
}

/// QCW-05-like compact bullpup SMG with an integral suppressor.
fn smg() -> Spec {
    (
        vec![
            b(0.046, 0.07, 0.38, 0.0, 0.035, -0.06, PLA_OD),
            b(0.05, 0.085, 0.08, 0.0, 0.03, -0.27, PLA_OD),
            b(0.022, 0.012, 0.22, 0.0, 0.077, -0.02, BLK),
            c(0.024, 0.24, 0.0, 0.042, 0.25, BLK),
            br(0.03, 0.085, 0.04, 0.0, -0.035, 0.03, BLK, -0.25),
            b(0.028, 0.04, 0.09, 0.0, -0.025, 0.08, PLA_OD),
            br(0.026, 0.09, 0.05, 0.0, -0.05, -0.1, DARK, 0.15),
            b(0.02, 0.02, 0.03, 0.0, 0.096, 0.04, BLK),
        ],
        [0.0, 0.042, 0.37],
    )
}

fn shotgun() -> Spec {
    (
        vec![
            b(0.042, 0.065, 0.22, 0.0, 0.045, 0.02, BLK),
            c(0.013, 0.46, 0.0, 0.065, 0.36, STEEL),
            c(0.014, 0.36, 0.0, 0.03, 0.3, BLK),
            b(0.05, 0.05, 0.14, 0.0, 0.032, 0.25, PLA_TAN),
            b(0.012, 0.012, 0.012, 0.0, 0.082, 0.58, BRASS),
            br(0.03, 0.085, 0.042, 0.0, -0.035, -0.04, BLK, -0.3),
            b(0.006, 0.008, 0.05, 0.0, -0.002, 0.02, BLK),
            b(0.04, 0.08, 0.26, 0.0, 0.03, -0.22, PLA_TAN),
            b(0.044, 0.1, 0.018, 0.0, 0.025, -0.36, BLK),
            b(0.012, 0.016, 0.06, 0.022, 0.035, 0.0, RED),
        ],
        [0.0, 0.065, 0.6],
    )
}

/// Javelin / LMAT command-launch tube, or the AT4 / Kestrel rocket tube.
fn launcher(id: &str) -> Spec {
    if id == "jav" {
        return (
            vec![
                cs(0.075, 1.12, 0.0, 0.12, 0.1, OD, 14),
                cs(0.085, 0.06, 0.0, 0.12, 0.64, BLK, 14),
                cs(0.085, 0.06, 0.0, 0.12, -0.44, BLK, 14),
                b(0.17, 0.13, 0.2, 0.13, 0.12, -0.12, OD),
                c(0.03, 0.05, 0.13, 0.13, -0.24, LENS),
                br(0.03, 0.08, 0.04, 0.0, -0.01, 0.0, BLK, -0.2),
            ],
            [0.0, 0.12, 0.68],
        );
    }
    let at4 = id == "at4";
    (
        vec![
            cs(
                if at4 { 0.042 } else { 0.05 },
                1.0,
                0.0,
                0.1,
                0.12,
                if at4 { OD } else { ROC_GRN },
                12,
            ),
            cs(
                if at4 { 0.05 } else { 0.058 },
                0.05,
                0.0,
                0.1,
                0.62,
                BLK,
                12,
            ),
            cs(
                if at4 { 0.056 } else { 0.065 },
                0.08,
                0.0,
                0.1,
                -0.4,
                BLK,
                12,
            ),
            br(0.03, 0.08, 0.04, 0.0, -0.005, 0.0, BLK, -0.2),
            br(0.03, 0.07, 0.035, 0.0, 0.0, 0.2, BLK, 0.1),
            b(
                0.03,
                0.05,
                if at4 { 0.06 } else { 0.12 },
                0.06,
                0.15,
                0.08,
                BLK,
            ),
            b(0.02, 0.03, 0.02, 0.0, 0.15, 0.4, BLK),
        ],
        [0.0, 0.1, 0.66],
    )
}

/// Indigenous Taiwanese elder's side-by-side double-barrel hunting shotgun with walnut furniture.
fn hunting_shotgun() -> Spec {
    const WALNUT: u32 = 0x6f482a;
    (
        vec![
            b(0.052, 0.056, 0.18, 0.0, 0.044, 0.01, STEEL),
            c(0.011, 0.56, -0.011, 0.062, 0.36, STEEL),
            c(0.011, 0.56, 0.011, 0.062, 0.36, STEEL),
            b(0.018, 0.010, 0.52, 0.0, 0.072, 0.34, GUNM),
            b(0.008, 0.008, 0.010, 0.0, 0.080, 0.62, BRASS),
            b(0.052, 0.046, 0.17, 0.0, 0.036, 0.25, WALNUT),
            br(0.030, 0.085, 0.042, 0.0, -0.025, -0.08, WALNUT, -0.55),
            b(0.042, 0.088, 0.27, 0.0, 0.020, -0.23, WALNUT),
            b(0.044, 0.098, 0.016, 0.0, 0.015, -0.37, BLK),
            b(0.012, 0.016, 0.028, 0.0, 0.002, 0.0, BRASS),
        ],
        [0.0, 0.062, 0.65],
    )
}

/// JGSDF Howa Type 89 5.56 mm rifle with folded steel bipod legs under the handguard.
fn jsdf_type89() -> Spec {
    let mut base = ar_rifle(false, 0x2e302c);
    base.0.extend([
        br(
            0.008,
            0.21,
            0.010,
            -0.026,
            0.036,
            0.35,
            STEEL,
            std::f32::consts::FRAC_PI_2 - 0.08,
        ),
        br(
            0.008,
            0.21,
            0.010,
            0.026,
            0.036,
            0.35,
            STEEL,
            std::f32::consts::FRAC_PI_2 - 0.08,
        ),
        b(0.022, 0.016, 0.036, -0.024, 0.056, 0.03, BLK),
    ]);
    base
}

/// JGSDF Type 01 LMAT olive-drab missile launcher with tan end bumpers and side CLU sight.
fn jsdf_lmat() -> Spec {
    const TAN: u32 = 0x6b624c;
    (
        vec![
            cs(0.064, 1.02, 0.0, 0.115, 0.08, ROC_GRN, 14),
            cs(0.076, 0.065, 0.0, 0.115, 0.59, TAN, 14),
            cs(0.076, 0.065, 0.0, 0.115, -0.43, TAN, 14),
            b(0.15, 0.12, 0.19, 0.115, 0.12, -0.10, ROC_GRN),
            c(0.028, 0.045, 0.115, 0.125, -0.21, LENS),
            br(0.028, 0.075, 0.038, 0.0, -0.005, 0.0, BLK, -0.2),
            br(0.028, 0.070, 0.035, 0.0, 0.0, 0.22, BLK, 0.12),
        ],
        [0.0, 0.115, 0.62],
    )
}

fn spec(id: &str) -> Option<Spec> {
    Some(match id {
        "pistol" | "qsz92" => pistol(BLK, DARK),
        "t75p" => pistol(STEEL, STEEL),
        "glock19" => glock19(),
        "rifle" | "qbz191" => pla191(PLA_OD, false, false),
        "qbu191" => pla191(PLA_TAN, true, true),
        "t91" => ar_rifle(false, ROC_GRN),
        "t65k2" => ar_rifle(true, BLK),
        "xt112" => xt112(),
        "qbz95" => bullpup(PLA_OD, false),
        "qbu88" => bullpup(PLA_OD, true),
        "t93" => t93(),
        "t108" => t108(),
        "qjy88" => lmg(true),
        "t75saw" | "minimi" => lmg(false),
        "qcw05" => smg(),
        "t77" => t77(),
        "mp5" => mp5(),
        "qbs09" => shotgun(),
        "m870" => m870(),
        "huntsg" => hunting_shotgun(),
        "kestrel" | "at4" | "jav" => launcher(id),
        // Type 20 in coyote tan, Type 89 with bipod, 9 mm pistol, Type 01 tube
        "type20" => ar_rifle(false, 0x6b5f47),
        "type89" => jsdf_type89(),
        "p220" => pistol(BLK, BLK),
        "lmat" => jsdf_lmat(),
        _ => return None,
    })
}

/// firearms.ts `gunModel`: one merged vertex-coloured model, +Z forward, plus the muzzle point.
pub fn gun_model(id: &str) -> Option<(MeshBuf, Vec3)> {
    let (parts, muzzle) = spec(id)?;
    let mut m = MeshBuf::default();
    for p in parts {
        match p {
            P::B(w, h, l, x, y, z, col, rx) => {
                m.add(
                    &geom::cuboid(w, h, l),
                    geom::at(x, y, z) * Mat4::from_rotation_x(rx),
                    hex(col),
                );
            }
            P::C(r, l, x, y, z, col, seg) => {
                m.add(
                    &geom::cylinder(r, r, l, seg),
                    geom::at(x, y, z) * Mat4::from_rotation_x(PI / 2.0),
                    hex(col),
                );
            }
            P::Cy(r, l, x, y, z, col, seg) => {
                m.add(&geom::cylinder(r, r, l, seg), geom::at(x, y, z), hex(col));
            }
            P::Cx(r, l, x, y, z, col, seg) => {
                m.add(
                    &geom::cylinder(r, r, l, seg),
                    geom::at(x, y, z) * Mat4::from_rotation_z(PI / 2.0),
                    hex(col),
                );
            }
        }
    }
    // Dark recessed muzzle bore disc so barrels never look like solid plastic rods.
    m.add(
        &geom::cylinder(0.0045, 0.0045, 0.004, 10),
        geom::at(muzzle[0], muzzle[1], muzzle[2]) * Mat4::from_rotation_x(PI / 2.0),
        hex(0x0b0c0e),
    );
    Some((m, Vec3::from(muzzle)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds(mesh: &MeshBuf) -> (Vec3, Vec3) {
        mesh.pos.iter().fold(
            (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
            |(min, max), point| {
                let point = Vec3::from(*point);
                (min.min(point), max.max(point))
            },
        )
    }

    #[test]
    fn held_tools_match_sculpted_bounds_and_keep_distinct_parts() {
        let expected_z = [
            ("bat", -0.094, 0.722),
            ("pipe", -0.10, 0.70),
            ("hammer", -0.085, 0.376),
            ("knife", -0.058, 0.255),
        ];
        for (id, min_z, max_z) in expected_z {
            let mut options = RigOpts::soldier("");
            options.gun = id;
            let model = make_rig(&options);
            let mesh = model.gun.as_ref().expect("equipped hand tool is visible");
            let (min, max) = bounds(mesh);
            assert!(
                min.z <= min_z + 0.005 && max.z >= max_z - 0.005,
                "{id}: z bounds {:?}..{:?}",
                min.z,
                max.z
            );
            assert!(
                mesh.idx
                    .iter()
                    .all(|index| (*index as usize) < mesh.pos.len())
            );
            let first = mesh.col[0];
            assert!(
                mesh.col.iter().any(|color| *color != first),
                "{id} loses its distinct material part colour"
            );
            match id {
                "knife" => assert!(max.y - min.y > 0.075 && max.x < 0.02),
                "hammer" => assert!(max.y - min.y > 0.12),
                _ => {}
            }
        }
    }

    #[test]
    fn soldier_boots_and_belt_do_not_use_the_uniform_material() {
        let model = make_rig(&RigOpts::soldier("qbz95"));
        assert_eq!(model.cloth.len(), model.cloth_fabric.len());
        let has = |joint, fabric| {
            model
                .cloth
                .iter()
                .zip(&model.cloth_fabric)
                .any(|((j, mesh), f)| *j == joint && *f == fabric && !mesh.is_empty())
        };
        assert!(has(J::Chest, Fabric::Gear));
        assert!(has(J::Hips, Fabric::Gear));
        assert!(has(J::Hips, Fabric::Leather));
        assert!(has(J::FtL, Fabric::Leather));
        assert!(has(J::FtR, Fabric::Leather));
        assert!(!has(J::FtL, Fabric::Gear));
        assert!(!has(J::FtR, Fabric::Gear));
    }

    #[test]
    fn shoe_detail_uses_linear_colour_lightness() {
        // The Web's Color(0xd8d8d8).getHSL().l is about 0.686685, even
        // though the encoded byte value is 0.847. It must not add white laces.
        assert!((light(0xd8d8d8) - 0.686_685_3).abs() < 0.00001);
        assert!(light(0xd8d8d8) < 0.7);
        assert!(light(0xe8e8e8) > 0.7);
    }

    #[test]
    fn head_shading_matches_three_profile_normals_across_the_seam() {
        let model = make_rig(&RigOpts::soldier(""));
        let head = &model.skin.iter().find(|(j, _)| *j == J::Head).unwrap().1;
        // Executed Three.js r170 LatheGeometry, followed by the exact source
        // scale(0.92, 0.9, 1.04) and rotateX(-0.08); values are independent of
        // the native triangle topology and its former area-weighted normals.
        let reference = [
            (0, [0.0, -0.968_570_3, 0.248_739_99]),
            (4, [0.0, 0.056_862_317, 0.998_382_03]),
            (8, [0.0, 0.997_441_8, 0.071_483_046]),
            (99, [0.0, -0.995_827_85, -0.091_252_014]),
        ];
        for (i, expected) in reference {
            assert!(Vec3::from(head.nrm[i]).abs_diff_eq(Vec3::from(expected), 0.00001));
        }
        for j in 0..9 {
            assert!(Vec3::from(head.nrm[j]).abs_diff_eq(Vec3::from(head.nrm[198 + j]), 0.00001));
        }
    }

    #[test]
    fn hand_and_shoe_capsules_keep_three_arc_sampling() {
        let capsule = cap(0.045, 0.14);
        // Executed Three.js r170 CapsuleGeometry(0.045, 0.14, 3, 8).
        assert_eq!(capsule.pos.len(), 126);
        assert_eq!(capsule.idx.len(), 624);
        assert!(
            Vec3::from(capsule.pos[1])
                .abs_diff_eq(Vec3::new(0.0, -0.113_466_665, 0.011_646_857), 0.00001)
        );
        assert!(
            Vec3::from(capsule.pos[8])
                .abs_diff_eq(Vec3::new(0.0, 0.081_646_86, 0.043_466_66), 0.00001)
        );
    }

    #[test]
    fn skirt_shells_preserve_the_web_profile_and_face_outward() {
        for length in [0.3, 0.34] {
            let mesh = skirt_shell(length);
            // Web office/student skirt profile: every meridian keeps the
            // original waist/hip/hem radii and elevations. The fix may change
            // face orientation, but must not move or enlarge the garment.
            assert_eq!(mesh.pos.len(), 19 * 4);
            assert_eq!(mesh.idx.len(), 18 * 3 * 6);
            let source_profile = [(0.15, 0.08), (0.17, 0.0), (0.2, -0.12), (0.23, -length)];
            for meridian in mesh.pos.as_chunks::<4>().0 {
                for (point, (radius, height)) in meridian.iter().zip(source_profile) {
                    assert!((point[0].hypot(point[2]) - radius).abs() < 0.00001);
                    assert!((point[1] - height).abs() < 0.00001);
                }
            }
            // Check both the triangles that determine back-face culling and
            // the independently interpolated lighting normals. The original
            // descending-profile winding fails both exterior-facing checks.
            for triangle in mesh.idx.as_chunks::<3>().0 {
                let [a, b, c] = [0, 1, 2].map(|i| Vec3::from(mesh.pos[triangle[i] as usize]));
                let radial = Vec3::new(a.x + b.x + c.x, 0.0, a.z + b.z + c.z);
                assert!((b - a).cross(c - a).dot(radial) > 0.0);
            }
            for (point, normal) in mesh.pos.iter().zip(&mesh.nrm) {
                let radial = Vec3::new(point[0], 0.0, point[2]);
                assert!(Vec3::from(*normal).dot(radial) > 0.0);
            }
        }
    }
}
