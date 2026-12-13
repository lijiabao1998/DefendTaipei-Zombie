//! Floor-relative foot contacts for the rendered rig. The root already lives
//! on the active storey. Never feed presentation offsets back into movement.
use super::{
    anim::{Anim, Joints, sm},
    rig::{J, JOINTS},
};
use bevy::prelude::*;
use std::f32::consts::{PI, TAU};

#[derive(Default, Clone, Debug)]
pub(crate) struct Feet {
    // Root-relative in world axes. Independent of map origin and facing.
    anchors: [Vec2; 2],
    held: [bool; 2],
    yaw: [f32; 2],
    moving: f32,
    stride: f32,
    duty: f32,
    pub landed: bool,
}

pub(super) fn rotation(v: Vec3) -> Quat {
    Quat::from_euler(EulerRot::XYZ, v.x, v.y, v.z)
}

// The shin is a hinge. Roll the whole leg into its plane, then solve for
// the knee and thigh there. The ankle cancels both the hinge and pelvis.
fn leg(delta: Vec3, a: f32, b: f32, sole: Quat) -> (Vec3, f32, Quat) {
    let d = delta.length().clamp((a - b).abs() + 0.0001, a + b - 0.0001);
    let knee = ((d * d - a * a - b * b) / (2.0 * a * b))
        .clamp(-1.0, 1.0)
        .acos();
    let bend = ((a * a + d * d - b * b) / (2.0 * a * d))
        .clamp(-1.0, 1.0)
        .acos();
    let roll = delta.x.atan2(-delta.y);
    let pitch = -delta.z.atan2(delta.xy().length()) - bend;
    let thigh = Quat::from_rotation_z(roll) * Quat::from_rotation_x(pitch);
    let (x, y, z) = thigh.to_euler(EulerRot::XYZ);
    (
        Vec3::new(x, y, z),
        knee,
        (thigh * Quat::from_rotation_x(knee)).inverse() * sole,
    )
}

impl Anim {
    pub(super) fn advance_feet(&mut self, dt: f32, stride: f32, run: f32, turn: f32) {
        let speed = if self.motion.sampled {
            self.motion.velocity.length()
        } else {
            self.last_speed
        };
        let f = &mut self.feet;
        let lateral = self.motion.travel.x.abs().min(1.0);
        // Shorter side steps keep the passing knee clear of the other boot.
        f.stride = (stride * (1.0 - 0.34 * lateral)).clamp(0.78, 3.1);
        f.duty = 0.51 - 0.17 * run;
        let target = sm(speed / 0.62).max(turn);
        f.moving += (target - f.moving) * (1.0 - (-16.0 * dt).exp());
        let previous = self.phase;
        self.phase +=
            TAU * speed * dt / f.stride + if speed < 0.08 { turn * dt * 9.0 } else { 0.0 };
        // Left and right contacts are half a cycle apart. Detect crossings,
        // including the first sample after a slow frame, never count idle turns.
        f.landed = speed > 0.08
            && ((previous - PI * 0.5) / PI).floor() != ((self.phase - PI * 0.5) / PI).floor();
    }

    pub(super) fn plant(&mut self, o: &mut Joints, off: &[Vec3; JOINTS], dt: f32) {
        let m = &self.motion;
        let f = &mut self.feet;
        let yaw = self.last_yaw;
        let (s, c) = yaw.sin_cos();
        let world = Vec2::new(c, -s);
        let local = Vec2::new(c, s);
        let body = rotation(o.body_rot);
        let pelvis = body * Quat::from_rotation_y(o.hips_yaw);
        let up = body * Vec3::Y;
        let stride = f.stride * f.moving;
        let run = sm((self.last_speed - 3.6) / 2.2);
        let side = m.travel.x.clamp(-1.0, 1.0);
        let moving = m.velocity.length_squared() > 0.0064;
        let mut targets = [Vec3::ZERO; 2];
        let mut soles = [Quat::IDENTITY; 2];
        let mut roots = [Vec3::ZERO; 2];
        let mut height = self.lt + self.ls + 0.105
            - 0.017
            - self.w_sneak * 0.215
            - self.motion.bend * 0.088
            - (self.phase.cos().powi(2) * 0.045 + 0.022) * f.moving
            - 0.041 * sm(self.hurt_t / 0.35)
            - 0.035 * self.motion.flinch
            + 0.003 * (self.t * 1.7).sin();
        for (i, j) in [J::ThL, J::ThR].into_iter().enumerate() {
            let sign = if i == 0 { 1.0 } else { -1.0 };
            let u = (self.phase / TAU - 0.25 + i as f32 * 0.5).rem_euclid(1.0);
            let swing = ((u - f.duty) / (1.0 - f.duty)).max(0.0);
            let arc = (PI * swing).sin().powi(2);
            // Hermite return: match ground velocity on both sides of toe-off.
            let along = stride * (0.5 * f.duty - u + sm(swing));
            let lateral = side.abs() * f.moving;
            let stance = Vec2::new(
                sign * (0.128 + 0.052 * self.w_sneak + 0.046 * lateral),
                sign * (0.025 + 0.16 * side * f.moving),
            );
            let mut goal = stance + m.travel * along;
            let drag = (m.limp * sign).max(0.0);
            let lift = (0.096 + 0.122 * run)
                * (1.0 - 0.43 * self.w_sneak)
                * (1.0 - 0.70 * drag)
                * f.moving
                * arc;
            let held = moving && u < f.duty;
            if held && f.held[i] {
                let anchor = local.rotate(f.anchors[i] - m.velocity * dt);
                // Break contact on a warp or sharp reversal instead of stretching.
                if anchor.distance_squared(goal) < 0.034 {
                    goal = anchor;
                } else {
                    f.yaw[i] = yaw;
                }
            } else {
                f.yaw[i] = yaw;
            }
            f.anchors[i] = world.rotate(goal);
            f.held[i] = held;
            targets[i] = Vec3::new(goal.x, 0.075 + lift, goal.y);
            let twist = f.yaw[i] - yaw;
            let toe = arc
                * (0.22 + 0.20 * run)
                * f.moving
                * (1.0 - 0.7 * drag)
                * (1.0 - 0.5 * self.w_sneak);
            soles[i] = Quat::from_rotation_y(
                twist.sin().atan2(twist.cos()).clamp(-0.48, 0.48) + 0.065 * sign,
            ) * Quat::from_rotation_x(toe * (1.0 - 1.5 * swing));
            roots[i] = o.body_pos + pelvis * off[j as usize];
            // Both feet constrain the same hip height, even during a lean.
            let v = targets[i] - roots[i];
            let along = v.dot(up);
            let reach = (self.lt + self.ls - 0.001).powi(2);
            height =
                height.min(along + (reach - v.length_squared() + along * along).max(0.0).sqrt());
        }
        o.hips_y = height.max(0.48);
        let solve = |i: usize| {
            leg(
                pelvis.inverse() * (targets[i] - roots[i] - up * o.hips_y),
                self.lt,
                self.ls,
                pelvis.inverse() * soles[i],
            )
        };
        (o.th_l, o.sh_l, o.sole_l) = solve(0);
        (o.th_r, o.sh_r, o.sole_r) = solve(1);
    }
}

/// The pivot starts at the feet. Once the knees give way, keep the pelvis
/// near the root and let the nearest knee, shoulder, head or boot stop the fall.
pub(super) fn settle(o: &mut Joints, thigh: f32, shin: f32, fall: f32, bounce: f32) {
    let body = rotation(o.body_rot);
    let hips = body * Quat::from_rotation_y(o.hips_yaw);
    let centre = body * Vec3::Y * o.hips_y;
    o.body_pos.x -= 0.55 * centre.x * fall;
    o.body_pos.z -= 0.55 * centre.z * fall;
    let back = hips * rotation(o.spine);
    let shoulders = centre + hips * Vec3::Y * 0.09 + back * Vec3::Y * 0.36;
    let chest = back * rotation(o.chest);
    let head = shoulders + chest * Vec3::Y * 0.17 + chest * rotation(o.head) * Vec3::Y * 0.094;
    let mut floor = (centre.y - 0.13).min(shoulders.y - 0.12).min(head.y - 0.11);
    for (side, th, sh, sole, ua, la) in [
        (1.0, o.th_l, o.sh_l, o.sole_l, o.ua_l, o.la_l),
        (-1.0, o.th_r, o.sh_r, o.sole_r, o.ua_r, o.la_r),
    ] {
        let leg = hips * rotation(th);
        let knee = centre + hips * Vec3::new(0.085 * side, -0.03, 0.0) - leg * Vec3::Y * thigh;
        let calf = leg * Quat::from_rotation_x(sh);
        let ankle = knee - calf * Vec3::Y * shin;
        let boot = calf * sole;
        let sole_y = ankle.y + (boot * Vec3::new(0.0, -0.06, 0.045)).y
            - (boot.inverse() * Vec3::Y)
                .abs()
                .dot(Vec3::new(0.05, 0.015, 0.13));
        let shoulder = shoulders + chest * Vec3::X * (0.18 * side);
        let arm = chest * rotation(ua);
        let elbow = shoulder - arm * Vec3::Y * 0.28;
        let hand = elbow - arm * rotation(la) * Vec3::Y * 0.26;
        floor = floor
            .min(knee.y - 0.057)
            .min(sole_y)
            .min(shoulder.y - 0.06)
            .min(elbow.y - 0.05)
            .min(hand.y - 0.042);
    }
    o.body_pos.y = -floor + 0.055 * bounce;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::human::{
        anim::AnimState,
        rig::{RigOpts, make_rig},
    };

    #[test]
    fn support_foot_is_stationary_in_world_space_and_sound_lands_on_contact() {
        for female in [false, true] {
            let mut opts = RigOpts::soldier("");
            opts.female = female;
            let model = make_rig(&opts);
            for (v, low) in [
                (Vec2::Y * 1.6, false),
                (Vec2::NEG_Y * 2.0, true),
                (Vec2::X * 2.35, false),
                (Vec2::Y * 5.4, false),
            ] {
                let mut counts = Vec::new();
                for hz in [30, 60, 120] {
                    let mut a = Anim::new(model.lt, model.ls, None, 31);
                    let dt = 1.0 / hz as f32;
                    let mut contacts = 0;
                    let mut previous = [None; 2];
                    a.motion.low = low;
                    for n in 0..4 * hz {
                        a.motion.sample(v * dt, dt);
                        a.animate(AnimState::Walk, 0.0, v.length(), dt);
                        let mut o = a.out;
                        a.plant(&mut o, &model.offset, dt);
                        let mut fresh = false;
                        for (i, (j, th, sh, sole)) in [
                            (J::ThL, o.th_l, o.sh_l, o.sole_l),
                            (J::ThR, o.th_r, o.sh_r, o.sole_r),
                        ]
                        .into_iter()
                        .enumerate()
                        {
                            if !a.feet.held[i] {
                                previous[i] = None;
                                continue;
                            }
                            let body = rotation(o.body_rot);
                            let hips = body * Quat::from_rotation_y(o.hips_yaw);
                            let thigh = hips * rotation(th);
                            let shin = thigh * Quat::from_rotation_x(sh);
                            let foot = o.body_pos
                                + body * Vec3::Y * o.hips_y
                                + hips * model.offset[j as usize]
                                - thigh * Vec3::Y * model.lt
                                - shin * Vec3::Y * model.ls;
                            assert!(
                                (foot.y - 0.075).abs() < 0.0002,
                                "{hz} {v:?} height {}",
                                foot.y
                            );
                            assert!((shin * sole * Vec3::Y).abs_diff_eq(Vec3::Y, 0.0001));
                            if let Some(last) = previous[i] {
                                if n > hz {
                                    assert!(
                                        (foot.xz() + v * dt).distance(last) < 0.0002,
                                        "{hz} {n} {v:?}"
                                    );
                                }
                            } else {
                                fresh = true;
                            }
                            previous[i] = Some(foot.xz());
                        }
                        if n > 0 {
                            assert_eq!(a.feet.landed, fresh, "{hz} {n} {v:?}");
                        }
                        contacts += usize::from(a.feet.landed);
                    }
                    assert!(contacts >= 6);
                    counts.push(contacts);
                    for i in 0..hz {
                        a.motion
                            .sample(if i == 0 { Vec2::X * 180.0 } else { Vec2::ZERO }, dt);
                        a.animate(AnimState::Idle, i as f32 * dt * 2.3, 0.0, dt);
                        assert!(!a.feet.landed);
                    }
                }
                assert!(counts.iter().max().unwrap() - counts.iter().min().unwrap() <= 1);
            }
        }
    }

    #[test]
    fn interruption_turn_stop_and_fall_settle_at_all_rates() {
        let model = make_rig(&RigOpts::soldier(""));
        for hz in [30, 60, 120] {
            let mut a = Anim::new(model.lt, model.ls, None, 33);
            let dt = 1.0 / hz as f32;
            for n in 0..hz * 3 {
                if n == hz {
                    a.motion.startle(Vec2::X, 0.0, 0.8);
                    a.motion.use_time = 0.62;
                }
                if n == hz * 2 {
                    a.hurt();
                }
                let v = if n < hz { Vec2::Y * 3.5 } else { Vec2::ZERO };
                a.motion.sample(v * dt, dt);
                a.animate(
                    AnimState::Walk,
                    if n < hz { 3.12 } else { -3.12 },
                    v.length(),
                    dt,
                );
                let mut o = a.out;
                a.motion.interact(&mut o, &model.offset);
                a.plant(&mut o, &model.offset, dt);
                a.out = o;
                assert!(o.hand_l.is_normalized() && o.sole_r.is_normalized());
                assert!(a.motion.pivot.abs() < 0.05);
                if n == hz + hz / 4 {
                    assert!(a.motion.flinch > 0.9 && a.motion.bend > 0.9);
                }
            }
            assert!(a.motion.flinch < 0.001 && a.motion.brake.length() < 0.001);
            let start = a.out;
            for n in 0..hz {
                a.animate(AnimState::Death, 0.0, 0.0, dt);
                if n == 0 {
                    assert!(a.out.ua_l.distance(start.ua_l) < 0.21);
                }
            }
            assert_eq!(a.dead_t, 1.0);
            let rest = a.out.body_pos;
            // A side fall rests on the shoulder, a back fall on the torso.
            assert!((0.10..0.32).contains(&rest.y));
            for _ in 0..hz / 2 {
                a.animate(AnimState::Death, 0.0, 0.0, dt);
            }
            assert!(a.out.body_pos.distance(rest) < 0.012);
        }
    }
}
