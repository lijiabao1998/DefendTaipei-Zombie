//! Presentation only. Motion is sampled from the moving root and existing action
//! clocks. No gameplay timers, contacts or entity transforms are driven from here.
use super::anim::{Joints, sm};
use super::rig::{J, JOINTS};
use crate::combat::tuning::GunFam;
use bevy::prelude::*;
use std::f32::consts::{FRAC_PI_2, PI};

#[derive(Clone, Debug, Default)]
pub(super) struct Motion {
    // Actual root samples are separate from smoothed speed/remote reports.
    pub sampled: bool,
    pub limp: f32,
    pub load: f32,
    pub bend: f32,
    pub flinch: f32,
    pub alarm: f32,
    pub look: f32,
    pub use_time: f32,
    pub high: bool,
    pub change: f32,
    pub landing: f32,
    pub floor: Option<f32>,
    pub pivot: f32,
    pub brake: Vec2,
    last_velocity: Vec2,
    pub velocity: Vec2,
    pub travel: Vec2,
    pub low: bool,
    pub health: Option<f32>,
    pub reach: f32,
    pub coil: f32,
    pub call: f32,
}

impl Motion {
    pub fn sample(&mut self, delta: Vec2, dt: f32) {
        self.sampled = true;
        self.velocity = if dt > 0.0 && delta.length_squared() <= (12.0 * dt).powi(2) {
            delta / dt
        } else {
            Vec2::ZERO
        };
    }

    // One-shot impulses decay in seconds. Don't smear a teleport across a street.
    pub fn balance(&mut self, yaw: f32, yaw_rate: f32, dt: f32) {
        self.brake = (self.brake + (self.last_velocity - self.velocity) * 0.022)
            .clamp_length_max(0.092)
            * (-10.0 * dt).exp();
        self.last_velocity = self.velocity;
        self.pivot +=
            ((-0.049 * yaw_rate).clamp(-0.60, 0.60) - self.pivot) * (1.0 - (-18.0 * dt).exp());
        self.flinch += (sm(self.alarm * 2.4) - self.flinch) * (1.0 - (-16.0 * dt).exp());
        self.alarm = (self.alarm - dt).max(0.0);
        self.use_time = (self.use_time - dt).max(0.0);
        self.change = (self.change - dt * 3.3).max(0.0);
        self.landing = (self.landing - dt * 2.8).max(0.0);
        let (s, c) = yaw.sin_cos();
        let local = Vec2::new(c, s).rotate(self.brake);
        let use_weight = self.use_weight();
        self.bend = use_weight * if self.high { 0.18 } else { 1.0 }
            + (PI * self.landing).sin() * 0.86
            + 0.25 * self.load;
        self.bend = self.bend.max(local.y.abs() * 2.0);
    }

    pub fn use_weight(&self) -> f32 {
        sm(self.use_time / 0.28) * sm((0.62 - self.use_time) / 0.18)
    }

    pub fn startle(&mut self, delta: Vec2, yaw: f32, time: f32) {
        let angle = delta.x.atan2(delta.y) - yaw;
        self.look = angle.sin().atan2(angle.cos()).clamp(-1.0, 1.0);
        self.alarm = self.alarm.max(time);
    }

    pub fn interact(&self, o: &mut Joints, off: &[Vec3; JOINTS]) {
        let w = self.use_weight();
        if w > 0.0 {
            let lift = if self.high { 0.09 } else { -0.24 };
            let hand = Vec3::new(0.12, lift + 0.035 * (self.use_time * 21.0).sin(), 0.48);
            let (u, l, palm) = arm(
                hand - off[J::UaL as usize],
                off[J::LaL as usize].length(),
                off[J::HandL as usize].length(),
                1.0,
                Quat::from_rotation_x(-1.3),
            );
            let blend = |a, b| angles(rotation(a).slerp(rotation(b), w));
            o.ua_l = blend(o.ua_l, u);
            o.la_l = blend(o.la_l, l);
            o.hand_l = o.hand_l.slerp(palm, w);
        }
    }

    pub fn ride(&self, o: &mut Joints, w: f32) {
        // Keep the authored carrying arm and its attached bag on its
        // original arc. The other joints ease into the seat.
        o.ua_l.x = o.ua_l.x * (1.0 - w) - 0.9 * w;
        let w = sm(w);
        // One leg clears the seat first, then the rider settles on both hips.
        let arc = 4.0 * w * (1.0 - w);
        o.body_pos.x += 0.077 * arc;
        o.body_rot.z += -0.15 * arc + 0.45 * self.pivot * w;
        o.hips_y += (0.83 - o.hips_y) * w + 0.045 * arc;
        o.spine.x += (0.23 - o.spine.x) * w;
        let blend = |a, b| angles(rotation(a).slerp(rotation(b), w));
        o.th_l = blend(o.th_l, Vec3::new(-1.35, 0.0, 0.24));
        o.th_r = blend(o.th_r, Vec3::new(-1.35, 0.0, -0.24));
        o.th_l.z += arc * 0.42;
        o.sh_l += (1.54 - o.sh_l) * w;
        o.sh_r += (1.54 - o.sh_r) * w;
        o.sole_l = o.sole_l.slerp(Quat::from_rotation_x(-0.17), w);
        o.sole_r = o.sole_r.slerp(Quat::from_rotation_x(-0.17), w);
        o.ua_r = blend(o.ua_r, Vec3::new(-0.96, 0.0, -0.09));
        o.la_l = blend(o.la_l, Vec3::new(-0.48, 0.0, 0.0));
        o.la_r = blend(o.la_r, Vec3::new(-0.48, 0.0, 0.0));
    }
    /// +Z is model forward. Do not choose a new facing at a stop or on warp.
    pub fn steer(&mut self, yaw: f32, dt: f32) {
        if let Some(v) = self.velocity.try_normalize() {
            let (s, c) = yaw.sin_cos();
            let local = Vec2::new(v.x * c - v.y * s, v.x * s + v.y * c);
            self.travel = if self.travel == Vec2::ZERO {
                local
            } else {
                self.travel.lerp(local, 1.0 - (-16.0 * dt).exp())
            };
        }
    }

    /// The existing AI clock counts down. If it is interrupted, relax from
    /// the current pose instead of replaying the missing frames.
    pub fn gesture(&mut self, remaining: Option<f32>, duration: f32, calling: bool, dt: f32) {
        let t = remaining.map_or(0.0, |r| (1.0 - r / duration).clamp(0.0, 1.0));
        let extend = sm((t - 0.36) / 0.54);
        let gather = sm(t / 0.38) * (1.0 - extend);
        let approach = |w: &mut f32, target: f32| {
            let rate = if target > *w { 38.0 } else { 11.0 };
            *w += (target - *w) * (1.0 - (-rate * dt).exp());
        };
        approach(&mut self.coil, gather);
        approach(&mut self.reach, extend);
        approach(&mut self.call, if calling { 1.0 } else { 0.0 });
    }
}

fn rotation(v: Vec3) -> Quat {
    Quat::from_euler(EulerRot::XYZ, v.x, v.y, v.z)
}

fn angles(q: Quat) -> Vec3 {
    let (x, y, z) = q.to_euler(EulerRot::XYZ);
    Vec3::new(x, y, z)
}

/// Solve shoulder -> elbow -> wrist in chest space with a stable outward
/// elbow pole. Clamp reach to the actual bones, including on small rigs.
fn arm(delta: Vec3, upper: f32, lower: f32, side: f32, palm: Quat) -> (Vec3, Vec3, Quat) {
    let axis = delta.try_normalize().unwrap_or(Vec3::Z);
    let distance = delta
        .length()
        .clamp((upper - lower).abs() + 0.0001, upper + lower - 0.0001);
    let along = (upper * upper + distance * distance - lower * lower) / (2.0 * distance);
    let pole = Vec3::new(0.48 * side, -1.0, -0.18);
    let bend = (pole - axis * axis.dot(pole))
        .try_normalize()
        .unwrap_or_else(|| axis.any_orthonormal_vector());
    let elbow = axis * along + bend * (upper * upper - along * along).max(0.0).sqrt();
    let shoulder = Quat::from_rotation_arc(Vec3::NEG_Y, elbow.normalize());
    let forearm = Quat::from_rotation_arc(Vec3::NEG_Y, (axis * distance - elbow).normalize());
    (
        angles(shoulder),
        angles(shoulder.inverse() * forearm),
        forearm.inverse() * palm,
    )
}

/// The prop is a child of the right palm. Solve both wrists against a single
/// animated frame, including the small translation of the inner model.
pub(super) fn carry(
    o: &mut Joints,
    offsets: &[Vec3; JOINTS],
    fam: GunFam,
    aim: f32,
    phase: f32,
    speed: f32,
    motion: &Motion,
) {
    let a = sm(aim);
    let single = fam == GunFam::Pistol;
    let sway = (1.0 - a) * sm(speed / 3.8);
    let mut anchor = if single {
        Vec3::new(-0.23, -0.39, 0.20).lerp(Vec3::new(-0.094, -0.065, 0.475), a)
    } else {
        Vec3::new(-0.12, -0.215, 0.214).lerp(Vec3::new(-0.026, -0.065, 0.268), a)
    };
    anchor.x += 0.021 * phase.sin() * sway;
    anchor.y += 0.018 * (phase * 2.0).cos() * sway;
    anchor.z += 0.036 * motion.reach - 0.055 * motion.coil + 0.45 * o.gun_back;
    anchor.y += 0.045 * motion.coil - 0.082 * motion.change - 0.05 * motion.use_weight();
    anchor.z -= 0.05 * motion.change;
    anchor.x -= 0.07 * motion.use_weight() + 0.032 * motion.pivot;
    let pitch = if single { 0.87 } else { 0.29 };
    let yaw = if single { 0.08 } else { 0.53 };
    let palm = Quat::from_euler(
        EulerRot::YXZ,
        (1.0 - a) * yaw - (o.spine.y + o.chest.y + o.hips_yaw) * a + motion.reach * 0.2,
        (1.0 - a) * pitch + 0.38 * motion.change - (o.spine.x + o.chest.x) * a - FRAC_PI_2,
        0.05 * sway * phase.sin(),
    );
    let solve = |target: Vec3, ua: J, la: J, hand: J, side: f32, orientation: Quat| {
        arm(
            target - offsets[ua as usize],
            offsets[la as usize].length(),
            offsets[hand as usize].length(),
            side,
            orientation,
        )
    };
    (o.ua_r, o.la_r, o.hand_r) = solve(anchor, J::UaR, J::LaR, J::HandR, -1.0, palm);
    if !single {
        let prop = palm * rotation(o.weapon);
        let z = if matches!(fam, GunFam::Smg | GunFam::Bullpup) {
            0.146
        } else {
            0.183
        };
        let support = anchor + prop * Vec3::new(0.019, -0.012, z + o.gun_back);
        (o.ua_l, o.la_l, o.hand_l) = solve(
            support,
            J::UaL,
            J::LaL,
            J::HandL,
            1.0,
            prop * Quat::from_rotation_x(-FRAC_PI_2),
        );
    }
}

/// Lead with the torso, follow through at the wrist, then relax the elbow.
/// All layers are zero at either end, irrespective of the item's duration.
pub(super) fn swing(o: &mut Joints, t: f32, item: &str) {
    let weight = match item {
        "" => 0.0,
        "knife" | "wrench" | "baton" => 0.45,
        _ => 1.0,
    };
    let brace = sm(t / 0.24) * (1.0 - sm((t - 0.24) / 0.21));
    let sweep = sm((t - 0.21) / 0.26) * (1.0 - sm((t - 0.48) / 0.46));
    let follow = sm((t - 0.34) / 0.29) * (1.0 - sm((t - 0.63) / 0.37));
    let turn = (0.17 + 0.23 * weight) * (brace - follow);
    o.hips_yaw += 0.32 * turn;
    o.chest.y += turn;
    o.head.y -= 0.62 * turn;
    o.spine.x += 0.16 * sweep - 0.08 * brace;
    o.body_pos.z += 0.047 * sweep - 0.019 * brace;
    o.ua_r.x += 0.31 * brace + (-1.43 - o.ua_r.x) * sweep;
    o.ua_r.z += -0.38 * brace * weight + 0.29 * follow;
    o.la_r.x += (-0.87 - o.la_r.x) * brace + (-0.12 - o.la_r.x) * sweep;
    o.ua_l.x -= 0.47 * brace;
    o.la_l.x -= 0.56 * sweep;
    o.hand_r *= Quat::from_euler(
        EulerRot::XYZ,
        -0.32 * brace + 0.21 * follow,
        0.27 * follow * weight,
        0.0,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::human::{
        anim::{Anim, AnimState},
        rig::{RigOpts, make_rig},
    };

    #[test]
    fn forward_reverse_and_strafe_follow_model_axes() {
        for yaw in [0.0_f32, FRAC_PI_2, -2.8] {
            let (s, c) = yaw.sin_cos();
            for (velocity, expected) in [
                (Vec2::new(s, c), Vec2::Y),
                (Vec2::new(-s, -c), Vec2::NEG_Y),
                (Vec2::new(c, -s), Vec2::X),
            ] {
                let mut a = Anim::new(0.45, 0.43, None, 2);
                a.motion.velocity = velocity;
                let mut forward = 0.0_f32;
                let mut lateral = 0.0_f32;
                for _ in 0..120 {
                    a.animate(AnimState::Walk, yaw, 2.1, 1.0 / 60.0);
                    forward = forward.max((a.out.th_l.x - a.out.th_r.x).abs());
                    lateral = lateral.max((a.out.th_l.z - a.out.th_r.z).abs());
                    assert!((0.76..1.06).contains(&a.out.hips_y));
                }
                assert!(a.motion.travel.abs_diff_eq(expected, 0.001));
                if expected == Vec2::X {
                    assert!(lateral > 0.25 && lateral > forward);
                } else {
                    assert!(forward > 0.6 && lateral < 0.16);
                }
            }
        }
    }

    #[test]
    fn both_palms_stay_on_the_same_prop_during_low_moving_action() {
        for female in [false, true] {
            let mut opts = RigOpts::soldier("rifle");
            opts.female = female;
            let model = make_rig(&opts);
            let off = &model.offset;
            assert_eq!(model.parent[J::Weapon as usize], Some(J::HandR));
            let mut anim = Anim::new(model.lt, model.ls, Some(GunFam::Rifle), 42);
            anim.motion.low = true;
            for i in 0..120 {
                if i == 50 {
                    anim.fire();
                }
                anim.animate(
                    if i < 40 {
                        AnimState::Sneak
                    } else {
                        AnimState::Aim
                    },
                    0.0,
                    2.4,
                    1.0 / 60.0,
                );
                let mut o = anim.out;
                carry(
                    &mut o,
                    off,
                    GunFam::Rifle,
                    anim.w_aim,
                    anim.phase,
                    2.4,
                    &anim.motion,
                );
                let wrist = |ua: J, la: J, hand: J, u: Vec3, l: Vec3| {
                    off[ua as usize]
                        + rotation(u) * (off[la as usize] + rotation(l) * off[hand as usize])
                };
                let left = wrist(J::UaL, J::LaL, J::HandL, o.ua_l, o.la_l);
                let right = wrist(J::UaR, J::LaR, J::HandR, o.ua_r, o.la_r);
                let prop = rotation(o.ua_r) * rotation(o.la_r) * o.hand_r * rotation(o.weapon);
                let socket = right + prop * Vec3::new(0.019, -0.012, 0.183 + o.gun_back);
                assert!(
                    left.distance(socket) < 0.001,
                    "{i}: {:?} vs {:?}",
                    left,
                    socket
                );
                assert!(o.hand_l.is_normalized() && o.hand_r.is_normalized());
            }
            assert!(anim.w_sneak > 0.99);
        }
    }

    #[test]
    fn contact_and_recovery_are_clamped_and_frame_rate_independent() {
        for hz in [30, 60, 120] {
            let dt = 1.0 / hz as f32;
            let mut a = Motion::default();
            for i in 1..=hz / 2 {
                a.gesture(Some(0.5 - dt * i as f32), 0.5, true, dt);
            }
            assert!(a.reach > 0.96 && a.call > 0.99);
            for _ in 0..hz / 2 {
                a.gesture(None, 0.5, false, dt);
            }
            assert!(a.reach < 0.01 && a.coil < 0.01 && a.call < 0.01);
        }
        for item in ["", "knife", "bat"] {
            for t in [0.0, 1.0] {
                let mut o = Joints::default();
                swing(&mut o, t, item);
                assert!(
                    o.ua_r.length() < 0.0001
                        && o.chest.length() < 0.0001
                        && o.hand_r.abs_diff_eq(Quat::IDENTITY, 0.0001)
                );
            }
            let mut o = Joints::default();
            swing(&mut o, 0.47, item);
            assert!(o.ua_r.x < -1.35 && o.body_pos.z > 0.04);
        }
    }
}
