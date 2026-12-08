//! Shared, brand-free procedural ground vehicles. Shapes follow drive.ts and
//! armor.ts; native vertex-colour batches keep one body/wheel/turret mesh per kind.
use bevy::prelude::*;
use std::collections::{HashMap, HashSet};
use std::f32::consts::FRAC_PI_2;

use super::{VehicleFleet, VehicleKind};
use crate::geom::{self, MeshBuf, hex};

pub struct VehicleModel {
    pub body: MeshBuf,
    pub wheels: MeshBuf,
    pub turret: MeshBuf,
}

fn bx(out: &mut MeshBuf, size: Vec3, pos: Vec3, color: u32) {
    out.add(
        &geom::cuboid(size.x, size.y, size.z),
        Mat4::from_translation(pos),
        hex(color),
    );
}
fn bx_r(out: &mut MeshBuf, size: Vec3, pos: Vec3, rx: f32, ry: f32, rz: f32, color: u32) {
    out.add(
        &geom::cuboid(size.x, size.y, size.z),
        Mat4::from_translation(pos)
            * Mat4::from_rotation_y(ry)
            * Mat4::from_rotation_x(rx)
            * Mat4::from_rotation_z(rz),
        hex(color),
    );
}
fn cyl(
    out: &mut MeshBuf,
    rt: f32,
    rb: f32,
    len: f32,
    pos: Vec3,
    rot: Mat4,
    seg: usize,
    color: u32,
) {
    out.add(
        &geom::cylinder(rt, rb, len, seg),
        Mat4::from_translation(pos) * rot,
        hex(color),
    );
}
fn wheel(out: &mut MeshBuf, radius: f32, width: f32, pos: Vec3) {
    out.add(
        &geom::cylinder(radius, radius, width, 14),
        Mat4::from_translation(pos) * Mat4::from_rotation_z(FRAC_PI_2),
        hex(0x17191a),
    );
    for sign in [-1.0, 1.0] {
        out.add(
            &geom::cylinder(radius * 0.56, radius * 0.56, 0.014, 10),
            Mat4::from_translation(pos + Vec3::X * sign * (width * 0.5 + 0.008))
                * Mat4::from_rotation_z(FRAC_PI_2),
            hex(0x90979a),
        );
        out.add(
            &geom::cylinder(radius * 0.20, radius * 0.20, 0.018, 8),
            Mat4::from_translation(pos + Vec3::X * sign * (width * 0.5 + 0.012))
                * Mat4::from_rotation_z(FRAC_PI_2),
            hex(0x2c3034),
        );
    }
}
fn barrel(out: &mut MeshBuf, radius: f32, length: f32, pos: Vec3) {
    out.add(
        &geom::cylinder(radius, radius, length, 10),
        Mat4::from_translation(pos) * Mat4::from_rotation_x(FRAC_PI_2),
        hex(0x282c22),
    );
}

pub fn model(kind: VehicleKind) -> VehicleModel {
    let mut m = VehicleModel {
        body: MeshBuf::default(),
        wheels: MeshBuf::default(),
        turret: MeshBuf::default(),
    };
    let s = kind.spec();
    let b = &mut m.body;
    if s.armored {
        let col = 0x627046;
        let dark = 0x2a2e22;
        let tread = 0x1d201b;
        let steel = 0x454a3b;
        if matches!(kind, VehicleKind::Zbd05 | VehicleKind::Ztd05) {
            // Sloped amphibious hull + bow wave-deflector trim vane + rear water-jet shrouds
            bx(
                b,
                Vec3::new(3.3, 1.25, 7.2),
                Vec3::new(0.0, 1.25, -0.35),
                col,
            );
            bx_r(
                b,
                Vec3::new(3.26, 0.72, 2.2),
                Vec3::new(0.0, 1.38, 3.65),
                0.28,
                0.0,
                0.0,
                col,
            );
            bx_r(
                b,
                Vec3::new(3.34, 0.10, 0.65),
                Vec3::new(0.0, 1.68, 4.72),
                -0.36,
                0.0,
                0.0,
                steel,
            );
            bx(
                b,
                Vec3::new(3.55, 0.18, 8.2),
                Vec3::new(0.0, 1.90, 0.0),
                0x596744,
            );
            // Driver roof hatch + armored periscope + front caged headlights + water-jet nozzles
            bx(
                b,
                Vec3::new(0.75, 0.10, 0.75),
                Vec3::new(-0.75, 1.98, 2.2),
                steel,
            );
            bx(
                b,
                Vec3::new(0.42, 0.14, 0.16),
                Vec3::new(-0.75, 2.04, 2.65),
                dark,
            );
            for sx in [-1.25f32, 1.25] {
                bx(
                    b,
                    Vec3::new(0.24, 0.16, 0.12),
                    Vec3::new(sx, 1.56, 4.55),
                    0xe6dfb8,
                );
                cyl(
                    b,
                    0.26,
                    0.30,
                    0.38,
                    Vec3::new(sx * 0.72, 1.15, -4.15),
                    Mat4::from_rotation_x(FRAC_PI_2),
                    10,
                    dark,
                );
            }
            for side in [-1.0, 1.0] {
                bx(
                    &mut m.wheels,
                    Vec3::new(0.55, 0.9, 8.0),
                    Vec3::new(side * 1.55, 0.55, -0.2),
                    tread,
                );
                bx(
                    b,
                    Vec3::new(0.10, 0.42, 8.2),
                    Vec3::new(side * 1.82, 1.28, -0.1),
                    0x53603e,
                );
                for i in 0..6 {
                    wheel(
                        &mut m.wheels,
                        0.38,
                        0.6,
                        Vec3::new(side * 1.55, 0.45, -3.6 + i as f32 * 1.35),
                    );
                }
            }
            if kind == VehicleKind::Ztd05 {
                // ZTD-05 105mm assault gun turret: mantlet, bore evacuator, muzzle brake & bustle rack
                bx_r(
                    &mut m.turret,
                    Vec3::new(2.75, 0.88, 3.15),
                    Vec3::new(0.0, 2.45, 0.2),
                    -0.08,
                    0.0,
                    0.0,
                    col,
                );
                bx(
                    &mut m.turret,
                    Vec3::new(2.4, 0.6, 1.25),
                    Vec3::new(0.0, 2.38, -1.8),
                    col,
                );
                bx(
                    &mut m.turret,
                    Vec3::new(1.1, 0.52, 0.55),
                    Vec3::new(0.0, 2.48, 1.85),
                    steel,
                );
                barrel(&mut m.turret, 0.105, 5.4, Vec3::new(0.0, 2.55, 4.3));
                cyl(
                    &mut m.turret,
                    0.165,
                    0.165,
                    0.65,
                    Vec3::new(0.0, 2.55, 4.15),
                    Mat4::from_rotation_x(FRAC_PI_2),
                    10,
                    steel,
                );
                bx(
                    &mut m.turret,
                    Vec3::new(0.32, 0.24, 0.36),
                    Vec3::new(0.0, 2.55, 6.95),
                    dark,
                );
            } else {
                // ZBD-05 30mm IFV turret + ATGM rail & smoke dischargers
                bx_r(
                    &mut m.turret,
                    Vec3::new(2.2, 0.82, 2.25),
                    Vec3::new(0.0, 2.4, 0.55),
                    -0.06,
                    0.0,
                    0.0,
                    col,
                );
                bx(
                    &mut m.turret,
                    Vec3::new(0.7, 0.44, 0.55),
                    Vec3::new(0.0, 2.46, 1.65),
                    steel,
                );
                barrel(&mut m.turret, 0.08, 2.8, Vec3::new(0.0, 2.5, 2.1));
                cyl(
                    &mut m.turret,
                    0.11,
                    0.11,
                    1.15,
                    Vec3::new(1.22, 2.65, 0.6),
                    Mat4::from_rotation_x(FRAC_PI_2),
                    10,
                    steel,
                );
            }
            // Shared commander cupola, optics & smoke discharger banks on amphibious turrets
            bx(
                &mut m.turret,
                Vec3::new(0.65, 0.22, 0.65),
                Vec3::new(-0.55, 2.95, 0.0),
                steel,
            );
            bx(
                &mut m.turret,
                Vec3::new(0.45, 0.32, 0.45),
                Vec3::new(0.55, 2.98, 0.7),
                dark,
            );
            for side in [-1.0f32, 1.0] {
                bx_r(
                    &mut m.turret,
                    Vec3::new(0.28, 0.24, 0.36),
                    Vec3::new(side * 1.18, 2.42, 0.9),
                    -0.25,
                    side * 0.28,
                    0.0,
                    dark,
                );
                cyl(
                    &mut m.turret,
                    0.014,
                    0.018,
                    1.45,
                    Vec3::new(side * 1.05, 3.35, -1.2),
                    Mat4::IDENTITY,
                    6,
                    dark,
                );
            }
        } else if kind == VehicleKind::Zbl08 {
            // ZBL-08 8x8 sloped glacis, side applique skirts, wave vane, twin side ATGM & 30mm gun
            bx(
                b,
                Vec3::new(2.96, 1.46, 6.5),
                Vec3::new(0.0, 1.56, -0.45),
                col,
            );
            bx_r(
                b,
                Vec3::new(2.88, 1.08, 1.65),
                Vec3::new(0.0, 1.64, 2.95),
                0.32,
                0.0,
                0.0,
                col,
            );
            bx_r(
                b,
                Vec3::new(2.92, 0.08, 0.55),
                Vec3::new(0.0, 1.84, 3.72),
                -0.30,
                0.0,
                0.0,
                steel,
            );
            for side in [-1.0, 1.0] {
                bx(
                    b,
                    Vec3::new(0.08, 0.52, 6.4),
                    Vec3::new(side * 1.54, 1.38, -0.3),
                    steel,
                );
                bx(
                    b,
                    Vec3::new(0.22, 0.16, 0.12),
                    Vec3::new(side * 1.12, 1.78, 3.68),
                    0xe6dfb8,
                );
                for z in [-2.9, -1.5, 1.2, 2.6] {
                    wheel(&mut m.wheels, 0.55, 0.45, Vec3::new(side * 1.45, 0.55, z));
                }
            }
            bx_r(
                &mut m.turret,
                Vec3::new(2.05, 0.72, 2.10),
                Vec3::new(0.0, 2.68, 0.35),
                -0.06,
                0.0,
                0.0,
                col,
            );
            bx(
                &mut m.turret,
                Vec3::new(0.55, 0.38, 0.5),
                Vec3::new(0.0, 2.70, 1.38),
                steel,
            );
            barrel(&mut m.turret, 0.07, 2.4, Vec3::new(0.0, 2.75, 1.9));
            cyl(
                &mut m.turret,
                0.10,
                0.10,
                1.05,
                Vec3::new(1.12, 2.86, 0.35),
                Mat4::from_rotation_x(FRAC_PI_2),
                10,
                steel,
            );
            bx(
                &mut m.turret,
                Vec3::new(0.55, 0.22, 0.55),
                Vec3::new(-0.48, 3.12, 0.05),
                dark,
            );
            cyl(
                &mut m.turret,
                0.014,
                0.018,
                1.35,
                Vec3::new(0.85, 3.45, -0.55),
                Mat4::IDENTITY,
                6,
                dark,
            );
        } else {
            // Mengshi CSK-181 armored 4x4: bullbar bumper, slanted hood, armored louvers & 360 shield turret
            bx(
                b,
                Vec3::new(2.18, 0.96, 4.85),
                Vec3::new(0.0, 0.98, 0.0),
                col,
            );
            bx(
                b,
                Vec3::new(2.10, 0.90, 2.55),
                Vec3::new(0.0, 1.90, -0.58),
                col,
            );
            bx_r(
                b,
                Vec3::new(1.94, 0.62, 0.06),
                Vec3::new(0.0, 1.88, 0.74),
                -0.22,
                0.0,
                0.0,
                0x1a2228,
            );
            // Armored center windshield post + bullbar + spare tire on rear door
            bx(
                b,
                Vec3::new(0.10, 0.62, 0.08),
                Vec3::new(0.0, 1.88, 0.75),
                col,
            );
            bx(
                b,
                Vec3::new(2.22, 0.24, 0.20),
                Vec3::new(0.0, 0.72, 2.50),
                dark,
            );
            bx(
                b,
                Vec3::new(1.10, 0.42, 0.08),
                Vec3::new(0.0, 1.05, 2.56),
                steel,
            );
            for side in [-1.0, 1.0] {
                bx(
                    b,
                    Vec3::new(0.24, 0.16, 0.10),
                    Vec3::new(side * 0.85, 1.18, 2.43),
                    0xe6dfb8,
                );
                bx(
                    b,
                    Vec3::new(0.16, 0.08, 2.2),
                    Vec3::new(side * 1.14, 0.56, -0.35),
                    dark,
                );
                for z in [-1.6, 1.6] {
                    wheel(&mut m.wheels, 0.48, 0.4, Vec3::new(side * 1.05, 0.48, z));
                }
            }
            // Roof armored gun shield turret + heavy MG + side shields
            bx(
                &mut m.turret,
                Vec3::new(0.84, 0.44, 0.84),
                Vec3::new(0.0, 2.58, -0.58),
                steel,
            );
            bx(
                &mut m.turret,
                Vec3::new(0.62, 0.48, 0.06),
                Vec3::new(0.0, 2.72, -0.14),
                dark,
            );
            bx(
                &mut m.turret,
                Vec3::new(0.28, 0.22, 0.22),
                Vec3::new(0.26, 2.70, -0.45),
                0x6f5a30,
            );
            barrel(&mut m.turret, 0.045, 1.35, Vec3::new(0.0, 2.75, 0.12));
        }
        // Shared stencil-like panels and irregular block camouflage, no insignia.
        for side in [-1.0, 1.0] {
            for i in 0..5 {
                bx(
                    b,
                    Vec3::new(0.012, 0.22, 0.55),
                    Vec3::new(
                        side * (s.width * 0.5 + 0.01),
                        1.2 + (i % 2) as f32 * 0.3,
                        -s.length * 0.33 + i as f32 * s.length * 0.15,
                    ),
                    if i % 2 == 0 { 0x39452e } else { 0x797655 },
                );
            }
        }
        return m;
    }
    if s.two {
        if s.pedal {
            let ubike = kind == VehicleKind::Ubike;
            let frame = if ubike { 0xf4f4ec } else { 0x2f6c88 };
            let accent = if ubike { 0xf2c12e } else { 0xc8a472 };
            // Step-through double frame tubes + saddle post + front fork
            bx_r(
                b,
                Vec3::new(0.045, 0.045, 0.86),
                Vec3::new(0.0, 0.44, 0.02),
                -0.25,
                0.0,
                0.0,
                frame,
            );
            bx_r(
                b,
                Vec3::new(0.045, 0.62, 0.045),
                Vec3::new(0.0, 0.58, -0.22),
                0.20,
                0.0,
                0.0,
                frame,
            );
            bx_r(
                b,
                Vec3::new(0.055, 0.68, 0.055),
                Vec3::new(0.0, 0.66, 0.44),
                -0.24,
                0.0,
                0.0,
                frame,
            );
            // Yellow YouBike 2.0 curved rear fender + silver kickstand + bell
            bx(
                b,
                Vec3::new(0.08, 0.14, 0.38),
                Vec3::new(0.0, 0.50, -0.52),
                accent,
            );
            bx(
                b,
                Vec3::new(0.08, 0.14, 0.28),
                Vec3::new(0.0, 0.50, 0.58),
                accent,
            );
            bx(
                b,
                Vec3::new(0.52, 0.04, 0.04),
                Vec3::new(0.0, 0.99, 0.41),
                0x242728,
            );
            bx(
                b,
                Vec3::new(0.20, 0.07, 0.28),
                Vec3::new(0.0, 0.88, -0.24),
                0x1e2022,
            );
            // Front carrier basket (yellow top rim on YouBike 2.0, woven basket on commuter)
            bx(
                b,
                Vec3::new(0.34, 0.22, 0.28),
                Vec3::new(0.0, 0.80, 0.62),
                0x2c3034,
            );
            bx(
                b,
                Vec3::new(0.36, 0.04, 0.30),
                Vec3::new(0.0, 0.90, 0.62),
                accent,
            );
            for z in [-0.55, 0.6] {
                wheel(&mut m.wheels, 0.33, 0.05, Vec3::new(0.0, 0.33, z));
            }
        } else {
            let color = match kind {
                VehicleKind::Delivery => 0x2c5c8a,
                VehicleKind::Escooter => 0x8dc2be,
                VehicleKind::Moto => 0x713a30,
                _ => 0xb8382c,
            };
            if kind == VehicleKind::Moto {
                // Motorcycle: sculpted tank, exposed cooling-finned engine block, chrome fork & exhaust
                bx_r(
                    b,
                    Vec3::new(0.30, 0.26, 0.54),
                    Vec3::new(0.0, 0.90, 0.18),
                    0.10,
                    0.0,
                    0.0,
                    color,
                );
                bx(
                    b,
                    Vec3::new(0.24, 0.32, 0.52),
                    Vec3::new(0.0, 0.50, 0.05),
                    0x3b3f44,
                );
                bx(
                    b,
                    Vec3::new(0.28, 0.09, 0.64),
                    Vec3::new(0.0, 0.84, -0.26),
                    0x1d1f22,
                );
                bx_r(
                    b,
                    Vec3::new(0.06, 0.72, 0.06),
                    Vec3::new(0.0, 0.68, 0.60),
                    -0.38,
                    0.0,
                    0.0,
                    0xb8bec4,
                );
                cyl(
                    b,
                    0.055,
                    0.05,
                    0.72,
                    Vec3::new(-0.22, 0.34, -0.32),
                    Mat4::from_rotation_x(FRAC_PI_2 - 0.14),
                    10,
                    0xa6acb2,
                );
                for z in [-0.72, 0.78] {
                    wheel(&mut m.wheels, 0.31, 0.14, Vec3::new(0.0, 0.31, z));
                }
            } else {
                // Taiwanese urban scooters (`Scooter`, `Escooter`, `Delivery`)
                bx(
                    b,
                    Vec3::new(0.38, 0.30, 0.95),
                    Vec3::new(0.0, 0.42, -0.05),
                    color,
                );
                bx_r(
                    b,
                    Vec3::new(0.34, 0.64, 0.18),
                    Vec3::new(0.0, 0.66, 0.48),
                    -0.22,
                    0.0,
                    0.0,
                    color,
                );
                bx(
                    b,
                    Vec3::new(0.34, 0.11, 0.58),
                    Vec3::new(0.0, 0.63, -0.20),
                    0x1e2024,
                );
                bx(
                    b,
                    Vec3::new(0.32, 0.08, 0.44),
                    Vec3::new(0.0, 0.32, 0.25),
                    0x2e3136,
                );
                // Passenger grab rail + speedometer pod + twin rearview mirrors
                bx(
                    b,
                    Vec3::new(0.34, 0.04, 0.18),
                    Vec3::new(0.0, 0.68, -0.52),
                    0x5c6268,
                );
                bx(
                    b,
                    Vec3::new(0.18, 0.06, 0.10),
                    Vec3::new(0.0, 1.06, 0.54),
                    0x22262a,
                );
                for sx in [-0.24f32, 0.24] {
                    bx(
                        b,
                        Vec3::new(0.022, 0.20, 0.022),
                        Vec3::new(sx, 1.12, 0.53),
                        0x2a2d32,
                    );
                    bx(
                        b,
                        Vec3::new(0.11, 0.07, 0.04),
                        Vec3::new(sx, 1.22, 0.53),
                        0x1d2024,
                    );
                    bx(
                        b,
                        Vec3::new(0.08, 0.05, 0.01),
                        Vec3::new(sx, 1.22, 0.505),
                        0xaec2ca,
                    );
                }
                if kind != VehicleKind::Escooter {
                    cyl(
                        b,
                        0.055,
                        0.05,
                        0.55,
                        Vec3::new(-0.23, 0.28, -0.32),
                        Mat4::from_rotation_x(FRAC_PI_2 - 0.1),
                        10,
                        0x2a2d30,
                    );
                }
                for z in [-0.45, 0.55] {
                    wheel(&mut m.wheels, 0.2, 0.1, Vec3::new(0.0, 0.2, z));
                }
            }
            bx(
                b,
                Vec3::new(0.62, 0.04, 0.04),
                Vec3::new(0.0, 1.0, 0.56),
                0x9ca2a6,
            );
            bx(
                b,
                Vec3::new(0.16, 0.10, 0.06),
                Vec3::new(0.0, 0.88, 0.62),
                0xf6ecc2,
            );
            bx(
                b,
                Vec3::new(0.20, 0.10, 0.015),
                Vec3::new(0.0, 0.36, -0.57),
                0xf2f0e6,
            );
            bx(
                b,
                Vec3::new(0.20, 0.07, 0.02),
                Vec3::new(0.0, 0.52, -0.56),
                0xc42822,
            );
            if kind == VehicleKind::Delivery {
                bx(
                    b,
                    Vec3::new(0.46, 0.04, 0.44),
                    Vec3::new(0.0, 0.69, -0.38),
                    0x454a50,
                );
                bx(
                    b,
                    Vec3::new(0.46, 0.42, 0.44),
                    Vec3::new(0.0, 0.92, -0.38),
                    0x1e8f4e,
                );
                bx(
                    b,
                    Vec3::new(0.47, 0.08, 0.45),
                    Vec3::new(0.0, 1.11, -0.38),
                    0x166d3b,
                );
                bx(
                    b,
                    Vec3::new(0.32, 0.10, 0.015),
                    Vec3::new(0.0, 0.92, -0.61),
                    0xf4df8c,
                );
            }
        }
        return m;
    }
    let (l, w) = (s.length, s.width);
    let paint = match kind {
        VehicleKind::Taxi => 0xeabc27,
        VehicleKind::Kei => 0x2c6eb2,
        VehicleKind::Van => 0xcfd2ca,
        VehicleKind::Bus => 0xe8eee8,
        VehicleKind::Garbage => 0xedc624,
        _ => 0x627387,
    };
    if matches!(kind, VehicleKind::Bus | VehicleKind::Garbage) {
        if kind == VehicleKind::Bus {
            // Taipei low-floor green/white city bus + LED route board + twin roof AC pods + mirrors
            bx(b, Vec3::new(w, 2.55, l), Vec3::new(0.0, 1.62, 0.0), paint);
            bx(
                b,
                Vec3::new(w * 0.94, 0.82, 0.04),
                Vec3::new(0.0, 2.02, l * 0.5 + 0.015),
                0x1e2a32,
            );
            bx(
                b,
                Vec3::new(w * 0.62, 0.22, 0.04),
                Vec3::new(0.0, 2.66, l * 0.5 + 0.016),
                0x15181a,
            );
            bx(
                b,
                Vec3::new(0.85, 0.14, 0.05),
                Vec3::new(0.0, 2.66, l * 0.5 + 0.022),
                0xf4a828,
            );
            // Rooftop white AC condenser pods + escape hatch
            for z in [-2.0f32, 1.4] {
                bx(
                    b,
                    Vec3::new(1.85, 0.34, 2.1),
                    Vec3::new(0.0, 3.06, z),
                    0xd8dedc,
                );
                bx(
                    b,
                    Vec3::new(1.65, 0.08, 1.9),
                    Vec3::new(0.0, 3.24, z),
                    0x565e62,
                );
            }
            for sign in [-1.0, 1.0] {
                bx(
                    b,
                    Vec3::new(0.02, 0.92, l * 0.88),
                    Vec3::new(sign * (w * 0.5 + 0.012), 2.05, 0.0),
                    0x223038,
                );
                bx(
                    b,
                    Vec3::new(0.02, 0.36, l * 0.94),
                    Vec3::new(sign * (w * 0.5 + 0.014), 0.88, 0.0),
                    0x267e54,
                );
                // Side extended jumbo mirrors
                bx(
                    b,
                    Vec3::new(0.14, 0.36, 0.14),
                    Vec3::new(sign * (w * 0.5 + 0.14), 2.12, l * 0.5 - 0.12),
                    0x22262a,
                );
            }
        } else {
            // Iconic Taiwan bright-yellow garbage compactor truck + olive compactor + amber lightbar
            bx(
                b,
                Vec3::new(w, 2.05, 2.2),
                Vec3::new(0.0, 1.42, l * 0.5 - 1.15),
                paint,
            );
            bx(
                b,
                Vec3::new(w * 0.92, 0.72, 0.04),
                Vec3::new(0.0, 1.92, l * 0.5 - 0.04),
                0x202b32,
            );
            bx(
                b,
                Vec3::new(1.10, 0.14, 0.24),
                Vec3::new(0.0, 2.52, l * 0.5 - 1.05),
                0xf59b1e,
            );
            bx(
                b,
                Vec3::new(w, 2.15, l - 2.45),
                Vec3::new(0.0, 1.50, -1.18),
                0x4b7844,
            );
            bx(
                b,
                Vec3::new(w * 0.92, 0.26, l - 2.6),
                Vec3::new(0.0, 2.66, -1.18),
                paint,
            );
            // Angled rear compactor hopper + safety stripes
            bx_r(
                b,
                Vec3::new(w * 0.92, 1.15, 0.85),
                Vec3::new(0.0, 1.35, -l * 0.5 + 0.32),
                0.35,
                0.0,
                0.0,
                0x355c31,
            );
            bx(
                b,
                Vec3::new(w * 0.94, 0.22, 0.06),
                Vec3::new(0.0, 0.62, -l * 0.5 + 0.01),
                0xeabc27,
            );
        }
    } else if kind == VehicleKind::Kei {
        // Taiwanese blue flat-nose mini-truck (`小發財車`): windshield wipers, steel headache rack & ribbed bed
        bx(
            b,
            Vec3::new(w, 1.38, 1.28),
            Vec3::new(0.0, 1.02, l * 0.5 - 0.64),
            paint,
        );
        bx_r(
            b,
            Vec3::new(w * 0.92, 0.58, 0.04),
            Vec3::new(0.0, 1.34, l * 0.5 + 0.01),
            -0.15,
            0.0,
            0.0,
            0x202c34,
        );
        bx(
            b,
            Vec3::new(w * 0.65, 0.16, 0.04),
            Vec3::new(0.0, 0.84, l * 0.5 + 0.01),
            0x1e2226,
        );
        bx(
            b,
            Vec3::new(w * 1.04, 0.16, 0.14),
            Vec3::new(0.0, 0.46, l * 0.5 + 0.04),
            0x1c1f22,
        );
        bx(
            b,
            Vec3::new(w, 0.14, l - 1.32),
            Vec3::new(0.0, 0.62, -0.64),
            0x5c6064,
        );
        // Steel headache safety frame behind cab + corrugated cargo sidewalls
        for sx in [-0.72f32, 0.72] {
            bx(
                b,
                Vec3::new(0.06, 0.72, 0.06),
                Vec3::new(sx, 1.38, l * 0.5 - 1.32),
                0x9aa2a8,
            );
        }
        bx(
            b,
            Vec3::new(w * 0.96, 0.06, 0.06),
            Vec3::new(0.0, 1.72, l * 0.5 - 1.32),
            0x9aa2a8,
        );
        for sign in [-1.0, 1.0] {
            bx(
                b,
                Vec3::new(0.05, 0.38, l - 1.32),
                Vec3::new(sign * w * 0.5, 0.86, -0.64),
                paint,
            );
            bx(
                b,
                Vec3::new(0.14, 0.18, 0.06),
                Vec3::new(sign * (w * 0.5 + 0.08), 1.18, l * 0.5 - 0.16),
                0x1d2024,
            );
        }
        bx(
            b,
            Vec3::new(w, 0.38, 0.05),
            Vec3::new(0.0, 0.86, -l * 0.5 + 0.02),
            paint,
        );
        bx(
            b,
            Vec3::new(w * 0.96, 0.14, 0.10),
            Vec3::new(0.0, 0.44, -l * 0.5 - 0.02),
            0x222528,
        );
    } else if kind == VehicleKind::Van {
        // Van with recessed side window glass, roof rails, front grille & bumper
        bx(
            b,
            Vec3::new(w, 1.56, l * 0.88),
            Vec3::new(0.0, 1.12, -l * 0.06),
            paint,
        );
        bx(
            b,
            Vec3::new(w, 0.80, l * 0.15),
            Vec3::new(0.0, 0.75, l * 0.43),
            paint,
        );
        bx(
            b,
            Vec3::new(w * 0.58, 0.24, 0.04),
            Vec3::new(0.0, 0.72, l * 0.505),
            0x1e2226,
        );
        bx(
            b,
            Vec3::new(w * 1.02, 0.16, 0.16),
            Vec3::new(0.0, 0.44, l * 0.50),
            0x24282c,
        );
        bx_r(
            b,
            Vec3::new(w * 0.92, 0.64, 0.04),
            Vec3::new(0.0, 1.42, l * 0.38),
            -0.25,
            0.0,
            0.0,
            0x223038,
        );
        for sign in [-1.0, 1.0] {
            bx(
                b,
                Vec3::new(0.02, 0.46, l * 0.62),
                Vec3::new(sign * (w * 0.5 + 0.01), 1.46, -0.1),
                0x223038,
            );
            bx(
                b,
                Vec3::new(0.05, 0.06, l * 0.68),
                Vec3::new(sign * 0.62, 1.94, -0.2),
                0x2c3034,
            );
        }
    } else {
        // Taiwanese Sedan / Taxi (台灣小黃): sloped cabin, front grille, bumpers, side mirrors & TAXI crown light
        bx(b, Vec3::new(w, 0.60, l), Vec3::new(0.0, 0.66, 0.0), paint);
        bx(
            b,
            Vec3::new(w * 0.88, 0.55, l * 0.46),
            Vec3::new(0.0, 1.22, -0.15),
            paint,
        );
        bx(
            b,
            Vec3::new(w * 0.52, 0.22, 0.04),
            Vec3::new(0.0, 0.66, l * 0.5 + 0.01),
            0x1c2024,
        );
        for bz in [-l * 0.5 - 0.03, l * 0.5 + 0.03] {
            bx(
                b,
                Vec3::new(w * 1.01, 0.16, 0.14),
                Vec3::new(0.0, 0.42, bz),
                0x22262a,
            );
        }
        bx(
            b,
            Vec3::new(0.46, 0.14, 0.02),
            Vec3::new(0.0, 0.50, l * 0.5 + 0.08),
            0xf2f0e6,
        );
        bx(
            b,
            Vec3::new(0.46, 0.14, 0.02),
            Vec3::new(0.0, 0.50, -l * 0.5 - 0.08),
            0xf2f0e6,
        );
        for sign in [-1.0, 1.0] {
            bx_r(
                b,
                Vec3::new(w * 0.84, 0.48, 0.03),
                Vec3::new(0.0, 1.22, -0.15 + sign * (l * 0.24 + 0.03)),
                sign * -0.45,
                0.0,
                0.0,
                0x223038,
            );
            bx(
                b,
                Vec3::new(0.028, 0.40, l * 0.40),
                Vec3::new(sign * (w * 0.44 + 0.014), 1.24, -0.15),
                0x223038,
            );
            bx(
                b,
                Vec3::new(0.16, 0.10, 0.10),
                Vec3::new(sign * (w * 0.5 + 0.05), 1.02, 0.42),
                0x1f2226,
            );
            bx(
                b,
                Vec3::new(0.025, 0.05, l * 0.84),
                Vec3::new(sign * (w * 0.5 + 0.008), 0.72, 0.0),
                if kind == VehicleKind::Taxi {
                    0xd89c18
                } else {
                    0x26282c
                },
            );
        }
        if kind == VehicleKind::Taxi {
            bx(
                b,
                Vec3::new(0.62, 0.06, 0.28),
                Vec3::new(0.0, 1.52, -0.10),
                0x1f2226,
            );
            bx(
                b,
                Vec3::new(0.56, 0.20, 0.22),
                Vec3::new(0.0, 1.65, -0.10),
                0xf6eed4,
            );
            bx(
                b,
                Vec3::new(0.42, 0.08, 0.23),
                Vec3::new(0.0, 1.65, -0.10),
                0xc42822,
            );
        }
    }
    let wr = if matches!(kind, VehicleKind::Bus | VehicleKind::Garbage) {
        0.5
    } else if kind == VehicleKind::Kei {
        0.28
    } else {
        0.32
    };
    for sign in [-1.0, 1.0] {
        for z in [
            -l * 0.5 + (l * 0.17).max(0.6),
            l * 0.5 - (l * 0.17).max(0.55),
        ] {
            wheel(
                &mut m.wheels,
                wr,
                0.22,
                Vec3::new(sign * (w * 0.5 - 0.05), wr, z),
            );
        }
        bx(
            b,
            Vec3::new(0.28, 0.12, 0.03),
            Vec3::new(sign * (w * 0.5 - 0.30), 0.72, l * 0.5 + 0.015),
            0xf6f0c8,
        );
        bx(
            b,
            Vec3::new(0.25, 0.12, 0.03),
            Vec3::new(sign * (w * 0.5 - 0.30), 0.72, -l * 0.5 - 0.015),
            0xc42822,
        );
    }
    m
}

/// Shared by the renderer and the reproducible geometry workload inventory.
pub fn docking_post() -> MeshBuf {
    let mut m = MeshBuf::default();
    m.add(
        &geom::cuboid(0.22, 0.04, 0.24),
        Mat4::from_translation(Vec3::new(0.0, -0.43, 0.0)),
        hex(0x52565a),
    );
    m.add(
        &geom::cuboid(0.14, 0.88, 0.14),
        Mat4::IDENTITY,
        hex(0xf2f2ec),
    );
    m.add(
        &geom::cuboid(0.15, 0.18, 0.15),
        Mat4::from_translation(Vec3::new(0.0, 0.38, 0.0)),
        hex(0xf2c12e),
    );
    m.add(
        &geom::cuboid(0.09, 0.12, 0.02),
        Mat4::from_translation(Vec3::new(0.0, 0.16, 0.075)),
        hex(0x1f2428),
    );
    m
}

#[derive(Component)]
pub struct VehicleVisual(pub u32, pub VehicleKind);
#[derive(Component)]
pub(crate) struct VehicleTurret(pub u32);
#[derive(Component)]
pub(crate) struct BikeDock;

/// Retained upload metadata: Bevy may discard CPU arrays after extraction.
#[derive(Component, Clone, Copy, Debug)]
pub struct VehicleGeometry {
    pub vertices: usize,
    pub indices: usize,
    pub min: Vec3,
    pub max: Vec3,
}
impl VehicleGeometry {
    fn from_mesh(mesh: &MeshBuf) -> Self {
        let (min, max) = mesh.aabb();
        Self {
            vertices: mesh.pos.len(),
            indices: mesh.idx.len(),
            min,
            max,
        }
    }
}

#[derive(Resource, Default)]
pub(crate) struct VehicleArt {
    models: HashMap<
        VehicleKind,
        (
            (Handle<Mesh>, VehicleGeometry),
            (Handle<Mesh>, VehicleGeometry),
            Option<(Handle<Mesh>, VehicleGeometry)>,
        ),
    >,
    material: Handle<StandardMaterial>,
}

/// Production material shared with the isolated model-capture scene.
pub(crate) fn material() -> StandardMaterial {
    StandardMaterial {
        base_color: Color::WHITE,
        perceptual_roughness: 0.50,
        metallic: 0.28,
        reflectance: 0.55,
        ..default()
    }
}

pub(crate) fn setup_art(
    mut commands: Commands,
    fleet: Res<VehicleFleet>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut art: ResMut<VehicleArt>,
) {
    art.material = materials.add(material());
    for kind in VehicleKind::ALL {
        let m = model(kind);
        let body_geometry = VehicleGeometry::from_mesh(&m.body);
        let wheel_geometry = VehicleGeometry::from_mesh(&m.wheels);
        let turret = (!m.turret.is_empty()).then(|| {
            let geometry = VehicleGeometry::from_mesh(&m.turret);
            (meshes.add(m.turret.into_mesh()), geometry)
        });
        art.models.insert(
            kind,
            (
                (meshes.add(m.body.into_mesh()), body_geometry),
                (meshes.add(m.wheels.into_mesh()), wheel_geometry),
                turret,
            ),
        );
    }
    // The original docking posts stay on the pavement when a bike is freed.
    // They are created from the deterministic initial fleet, not parented to a
    // moving bicycle or recreated from its saved current position.
    let dock = meshes.add(docking_post().into_mesh());
    for v in fleet.vehicles.iter().filter(|v| v.docked) {
        let p = v.position() + Vec2::new(v.heading.sin(), v.heading.cos()) * 0.7;
        commands.spawn((
            BikeDock,
            Mesh3d(dock.clone()),
            MeshMaterial3d(art.material.clone()),
            Transform::from_xyz(p.x, 0.45, p.y),
            Visibility::Hidden,
        ));
    }
}

pub(crate) fn sync_visuals(
    mut commands: Commands,
    fleet: Res<VehicleFleet>,
    art: Res<VehicleArt>,
    mut roots: Query<
        (Entity, &VehicleVisual, &mut Transform, &mut Visibility),
        Without<VehicleTurret>,
    >,
    mut turrets: Query<(&VehicleTurret, &mut Transform), Without<VehicleVisual>>,
    mut docks: Query<
        (&Transform, &mut Visibility),
        (
            With<BikeDock>,
            Without<VehicleVisual>,
            Without<VehicleTurret>,
        ),
    >,
    player: Query<
        &Transform,
        (
            With<crate::player::Player>,
            Without<VehicleVisual>,
            Without<VehicleTurret>,
        ),
    >,
    flow: Res<State<crate::game_flow::GameFlow>>,
) {
    let position = player.single().map_or(Vec2::ZERO, |p| p.translation.xz());
    let live = matches!(
        flow.get(),
        crate::game_flow::GameFlow::Playing | crate::game_flow::GameFlow::Prologue
    );
    let mut found = HashSet::new();
    for (entity, visual, mut transform, mut visibility) in &mut roots {
        let Some(v) = fleet.get(visual.0) else {
            commands.entity(entity).despawn();
            continue;
        };
        if visual.1 != v.kind {
            commands.entity(entity).despawn();
            continue;
        }
        found.insert(v.id);
        transform.translation = Vec3::new(v.pos[0], 0.0, v.pos[1]);
        transform.rotation = Quat::from_rotation_y(v.heading)
            * Quat::from_rotation_z(
                if v.spec().two && !v.spec().pedal && fleet.current != Some(v.id) {
                    0.12
                } else {
                    0.0
                },
            );
        *visibility = if live && v.position().distance(position) < 220.0 {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };
    }
    for v in &fleet.vehicles {
        if found.contains(&v.id) {
            continue;
        }
        let Some((body, wheels, turret)) = art.models.get(&v.kind) else {
            continue;
        };
        commands
            .spawn((
                VehicleVisual(v.id, v.kind),
                Mesh3d(body.0.clone()),
                body.1,
                MeshMaterial3d(art.material.clone()),
                Transform::from_xyz(v.pos[0], 0.0, v.pos[1])
                    .with_rotation(Quat::from_rotation_y(v.heading)),
                Visibility::Hidden,
            ))
            .with_children(|p| {
                p.spawn((
                    Mesh3d(wheels.0.clone()),
                    wheels.1,
                    MeshMaterial3d(art.material.clone()),
                    Transform::default(),
                ));
                if let Some(turret) = turret {
                    p.spawn((
                        VehicleTurret(v.id),
                        Mesh3d(turret.0.clone()),
                        turret.1,
                        MeshMaterial3d(art.material.clone()),
                        Transform::default(),
                    ));
                }
            });
    }
    for (turret, mut transform) in &mut turrets {
        if let Some(v) = fleet.get(turret.0) {
            transform.rotation = Quat::from_rotation_y(v.turret_yaw);
        }
    }
    for (transform, mut visibility) in &mut docks {
        *visibility = if live && transform.translation.xz().distance(position) < 220.0 {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_sixteen_vehicle_models_and_docking_post_build_bounded_valid_geometry() {
        for kind in VehicleKind::ALL {
            let m = model(kind);
            assert!(!m.body.is_empty(), "{kind:?} body must not be empty");
            assert!(!m.wheels.is_empty(), "{kind:?} wheels must not be empty");
            assert_eq!(m.turret.is_empty(), !kind.spec().armored);
            let total_verts = m.body.vcount() + m.wheels.vcount() + m.turret.vcount();
            assert!(
                total_verts <= 4_000,
                "{kind:?} exceeded mobile vertex budget: {total_verts}"
            );
            for part in [&m.body, &m.wheels, &m.turret] {
                assert_eq!(part.idx.len() % 3, 0);
                assert!(part.idx.iter().all(|&i| (i as usize) < part.pos.len()));
                assert!(part.pos.iter().all(|p| p.iter().all(|v| v.is_finite())));
            }
        }
        let dock = docking_post();
        assert!(!dock.is_empty());
        assert!(dock.vcount() <= 512);
        assert_eq!(dock.idx.len() % 3, 0);
        assert!(dock.idx.iter().all(|&i| (i as usize) < dock.pos.len()));
    }
}
