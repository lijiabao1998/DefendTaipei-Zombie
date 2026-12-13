//! The bag/skirt defect is a surface intersection, not just overlapping bounds.
//! Exercise production meshes and the actual animation-writing system, keeping
//! collision inspection here rather than adding a runtime collision solver.

use super::*;
use std::time::Duration;

fn office() -> RigOpts {
    player_opts(SelectedRole {
        id: "office",
        gender: Gender::Female,
    })
}

fn matrices(model: &rig::RigModel, local: &[Transform; JOINTS]) -> [Mat4; JOINTS] {
    let mut out = [Mat4::IDENTITY; JOINTS];
    for i in 0..JOINTS {
        out[i] = model.parent[i].map_or(Mat4::IDENTITY, |parent| out[parent as usize])
            * local[i].to_matrix();
    }
    out
}

fn rest(model: &rig::RigModel) -> [Transform; JOINTS] {
    std::array::from_fn(|i| {
        Transform::from_translation(model.offset[i]).with_rotation(model.rest_rot[i])
    })
}

fn triangles(model: &rig::RigModel, joint: J, matrix: Mat4) -> Vec<[Vec3; 3]> {
    model
        .cloth
        .iter()
        .filter(|(j, _)| *j == joint)
        .flat_map(|(_, mesh)| {
            mesh.idx.as_chunks::<3>().0.iter().map(move |indices| {
                [0, 1, 2]
                    .map(|i| matrix.transform_point3(Vec3::from(mesh.pos[indices[i] as usize])))
            })
        })
        .collect()
}

// Two-sided Moller-Trumbore segment/triangle test. These particular shell/case
// faces are not coplanar; both sets of triangle edges must be checked. Bounds
// are only a broad-phase rejection, never evidence of a surface intersection.
fn segment_hits_triangle(start: Vec3, end: Vec3, [a, b, c]: [Vec3; 3]) -> bool {
    let direction = end - start;
    let edge1 = b - a;
    let edge2 = c - a;
    let cross = direction.cross(edge2);
    let determinant = edge1.dot(cross);
    if determinant.abs() < 1e-8 {
        return false;
    }
    let inverse = determinant.recip();
    let from_a = start - a;
    let u = inverse * from_a.dot(cross);
    let q = from_a.cross(edge1);
    let v = inverse * direction.dot(q);
    let t = inverse * edge2.dot(q);
    let interval = -0.000001..=1.000001;
    interval.contains(&u) && v >= -0.000001 && u + v <= 1.000001 && interval.contains(&t)
}

fn surfaces_intersect(a: &[[Vec3; 3]], b: &[[Vec3; 3]]) -> bool {
    a.iter().any(|ta| {
        let min_a = ta[0].min(ta[1]).min(ta[2]);
        let max_a = ta[0].max(ta[1]).max(ta[2]);
        b.iter().any(|tb| {
            let min_b = tb[0].min(tb[1]).min(tb[2]);
            let max_b = tb[0].max(tb[1]).max(tb[2]);
            if min_a.cmpgt(max_b).any() || min_b.cmpgt(max_a).any() {
                return false;
            }
            (0..3).any(|i| {
                segment_hits_triangle(ta[i], ta[(i + 1) % 3], *tb)
                    || segment_hits_triangle(tb[i], tb[(i + 1) % 3], *ta)
            })
        })
    })
}

fn case_intersects_body(model: &rig::RigModel, local: &[Transform; JOINTS]) -> bool {
    let matrices = matrices(model, local);
    let case = triangles(model, J::HandL, matrices[J::HandL as usize]);
    assert!(!case.is_empty());
    [J::Hips, J::ThL]
        .into_iter()
        .any(|joint| surfaces_intersect(&case, &triangles(model, joint, matrices[joint as usize])))
}

#[test]
fn office_briefcase_rest_clears_skirt_without_moving_the_grip() {
    let model = rig::make_rig(&office());
    let corrected = rest(&model);
    let mut source = corrected;
    source[J::UaL as usize].rotation = Quat::IDENTITY;
    assert!(
        case_intersects_body(&model, &source),
        "source defect must be detected"
    );
    assert!(!case_intersects_body(&model, &corrected));

    // The original source bag and handle remain in HandL coordinates. The arm
    // moves the hand and both parts together; no independent bag displacement.
    let case = &model.cloth.iter().find(|(j, _)| *j == J::HandL).unwrap().1;
    assert_eq!(case.pos.len(), 48);
    for (points, expected_min, expected_max) in [
        (&case.pos[..24], [-0.04, -0.34, -0.18], [0.04, -0.06, 0.18]),
        (&case.pos[24..], [-0.01, -0.07, -0.06], [0.01, -0.03, 0.06]),
    ] {
        let (min, max) = points.iter().fold(
            (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
            |(min, max), p| (min.min(Vec3::from(*p)), max.max(Vec3::from(*p))),
        );
        assert!(min.abs_diff_eq(Vec3::from(expected_min), 0.000001));
        assert!(max.abs_diff_eq(Vec3::from(expected_max), 0.000001));
    }
    assert_eq!(model.parent[J::HandL as usize], Some(J::LaL));
    assert_eq!(model.offset[J::HandL as usize], Vec3::new(0.0, -0.26, 0.0));
}

fn fixture(options: RigOpts, state: AnimState, seed: u32) -> (App, Entity, rig::RigModel) {
    let model = rig::make_rig(&options);
    let mut app = App::new();
    app.init_resource::<Time>()
        .add_systems(Update, animate_rigs);
    let world = app.world_mut();
    let root = world
        .spawn((Transform::default(), Visibility::Inherited))
        .id();
    let local = rest(&model);
    let joints = std::array::from_fn(|i| world.spawn(local[i]).id());
    let mut animation = Anim::new(model.lt, model.ls, gun_fam(options.gun), seed);
    animation.weapon_pitch = rig::weapon_rest_pitch(options.gun);
    let entity = world
        .spawn((
            Player,
            RigParts {
                root,
                joints,
                flash: None,
                built: options,
            },
            RigAnim {
                anim: animation,
                state,
                speed: if state == AnimState::Walk { 1.6 } else { 0.0 },
                yaw: 0.0,
                last_pos: Vec2::ZERO,
                hurt_was: 0.0,
                offset: model.offset,
                ride_blend: 0.0,
                ride_height: 0.0,
            },
        ))
        .id();
    (app, entity, model)
}

fn step(app: &mut App) {
    app.world_mut()
        .resource_mut::<Time>()
        .advance_by(Duration::from_secs_f64(1.0 / 60.0));
    app.update();
}

fn local_pose(app: &App, entity: Entity) -> [Transform; JOINTS] {
    let world = app.world();
    let parts = world.get::<RigParts>(entity).unwrap();
    std::array::from_fn(|i| *world.get::<Transform>(parts.joints[i]).unwrap())
}

fn euler(angles: Vec3) -> Quat {
    Quat::from_euler(EulerRot::XYZ, angles.x, angles.y, angles.z)
}

#[test]
fn office_briefcase_actual_idle_clears_skirt_through_breathing() {
    for seed in [7, 7198] {
        let (mut app, entity, model) = fixture(office(), AnimState::Idle, seed);
        let mut original_intersections = 0;
        // Include spring startup and several complete breathing cycles. Actual
        // animate_rigs writes these transforms; testing only the helper would
        // miss a subsequent per-frame overwrite of the corrected rest pose.
        for frame in 0..900 {
            step(&mut app);
            if frame % 5 != 0 {
                continue;
            }
            let corrected = local_pose(&app, entity);
            assert!(
                !case_intersects_body(&model, &corrected),
                "seed {seed}, frame {frame}: corrected idle intersects"
            );
            let mut source = corrected;
            source[J::UaL as usize].rotation =
                euler(app.world().get::<RigAnim>(entity).unwrap().anim.out.ua_l);
            original_intersections += usize::from(case_intersects_body(&model, &source));
        }
        assert!(
            original_intersections > 90,
            "source idle defect must be detected"
        );
        eprintln!(
            "office idle seed {seed}: source intersections {original_intersections}/180; corrected 0/180"
        );
    }
}

fn assert_source_arm(app: &App, entity: Entity) {
    let state = app.world().get::<RigAnim>(entity).unwrap();
    let mut source = state.anim.out.ua_l;
    source.x = source.x * (1.0 - state.ride_blend) - 0.9 * state.ride_blend;
    assert!(
        local_pose(app, entity)[J::UaL as usize]
            .rotation
            .abs_diff_eq(euler(source), 0.000001)
    );
}

#[test]
fn briefcase_clearance_does_not_override_other_roles_or_active_poses() {
    for role in &crate::roles::ROLES {
        for gender in [Gender::Male, Gender::Female] {
            if role.id == "office" && gender == Gender::Female {
                continue;
            }
            let options = player_opts(SelectedRole {
                id: role.id,
                gender,
            });
            let (mut app, entity, model) = fixture(options, AnimState::Idle, 7);
            assert_eq!(model.rest_rot[J::UaL as usize], Quat::IDENTITY);
            step(&mut app);
            assert_source_arm(&app, entity);
        }
    }
    for weapon in ["rifle", "knife"] {
        let mut options = office();
        options.gun = weapon;
        let (mut app, entity, model) = fixture(options, AnimState::Idle, 7);
        assert_eq!(model.rest_rot[J::UaL as usize], Quat::IDENTITY);
        step(&mut app);
        assert_source_arm(&app, entity);
    }
    let mut soldier = office();
    soldier.soldier = true;
    let (mut app, entity, model) = fixture(soldier, AnimState::Idle, 7);
    assert_eq!(model.rest_rot[J::UaL as usize], Quat::IDENTITY);
    step(&mut app);
    assert_source_arm(&app, entity);

    for state in [
        AnimState::Walk,
        AnimState::Run,
        AnimState::Sneak,
        AnimState::Aim,
        AnimState::Shoot,
        AnimState::Death,
    ] {
        let (mut app, entity, _) = fixture(office(), state, 7);
        step(&mut app);
        assert_source_arm(&app, entity);
    }
    for transition in ["riding", "hurt", "aim", "carry", "sneak"] {
        let (mut app, entity, _) = fixture(office(), AnimState::Idle, 7);
        {
            let mut state = app.world_mut().get_mut::<RigAnim>(entity).unwrap();
            match transition {
                "riding" => state.ride_blend = 0.5,
                "hurt" => state.anim.hurt_t = 0.35,
                "aim" => state.anim.w_aim = 0.5,
                "carry" => state.anim.w_carry = 0.5,
                "sneak" => state.anim.w_sneak = 0.5,
                _ => unreachable!(),
            }
        }
        step(&mut app);
        assert_source_arm(&app, entity);
    }
}
