//! Isolated GPU galleries of the production procedural models.
//!
//! This is a geometry/material inspection tool, not gameplay, Web pixel parity
//! or a performance benchmark. Each model is uniformly fitted to its tile; the
//! manifest retains unscaled bounds so tile size cannot be mistaken for scale.

use std::{
    fs,
    path::PathBuf,
    time::{Duration, Instant},
};

use bevy::{
    app::AppExit,
    camera::{RenderTarget, ScalingMode},
    prelude::*,
    render::{
        render_resource::{TextureFormat, TextureUsages},
        renderer::RenderAdapterInfo,
        view::screenshot::{Screenshot, ScreenshotCaptured},
    },
};
use serde::Serialize;

use crate::{
    geom::MeshBuf,
    human::{
        self,
        rig::{Fabric, J, JOINTS, RigOpts},
    },
    roles::ROLES,
    vehicles::{VehicleKind, visual},
};

const SIZE: [u32; 2] = [2048, 1536];
const WORLD_SIZE: Vec2 = Vec2::new(64.0, 48.0);
const HEADER: f32 = 104.0;
const FOOTER: f32 = 40.0;
const SETTLE_FRAMES: u32 = 60;
const STAGES: [&str; 4] = ["vehicles-front", "vehicles-rear", "survivors", "melee"];

#[derive(Serialize, Clone)]
struct ModelEvidence {
    id: String,
    name: String,
    vertices: usize,
    triangles: usize,
    raw_min: [f32; 3],
    raw_max: [f32; 3],
    display_scale: f32,
    projected_bounds: [u32; 4],
    foreground_pixels: usize,
}

#[derive(Serialize, Clone)]
struct CaptureEvidence {
    file: String,
    size: [u32; 2],
    view: &'static str,
    models: Vec<ModelEvidence>,
}

#[derive(Resource)]
struct GalleryRun {
    output: PathBuf,
    started: Instant,
    index: usize,
    frames: u32,
    waiting: Option<Instant>,
    ready: bool,
    finished: bool,
    error: Option<String>,
    target: Handle<Image>,
    font: Handle<Font>,
    camera_rotation: Quat,
    palette: Palette,
    entities: Vec<Entity>,
    current: Option<CaptureEvidence>,
    captures: Vec<CaptureEvidence>,
}

struct Palette {
    vehicle: Handle<StandardMaterial>,
    skin: Handle<StandardMaterial>,
    fabrics: [Handle<StandardMaterial>; 5],
    melee: Handle<StandardMaterial>,
}

struct GalleryModel {
    id: String,
    name: String,
    parts: Vec<(MeshBuf, Handle<StandardMaterial>)>,
}

#[derive(Component)]
struct CaptureTicket(usize);

pub fn run() {
    let mut app = App::new();
    app.add_plugins(
        DefaultPlugins
            .set(WindowPlugin {
                primary_window: None,
                exit_condition: bevy::window::ExitCondition::DontExit,
                ..default()
            })
            .disable::<bevy::winit::WinitPlugin>()
            .disable::<bevy::audio::AudioPlugin>(),
    )
    .add_plugins(bevy::app::ScheduleRunnerPlugin::run_loop(
        Duration::from_millis(16),
    ))
    .insert_resource(ClearColor(Color::srgb(0.055, 0.065, 0.08)))
    .insert_resource(GlobalAmbientLight {
        color: Color::srgb(0.81, 0.89, 1.0),
        brightness: 600.0,
        ..default()
    })
    .add_systems(Startup, setup)
    .add_systems(Update, drive);
    if app.run().is_error() {
        std::process::exit(1);
    }
}

fn setup(world: &mut World) {
    let output = std::env::var_os("DEFEND_TAIPEI_ZOMBIE_MODEL_QA_OUT")
        .map_or_else(|| PathBuf::from("model-qa"), PathBuf::from);
    let error = fs::create_dir_all(&output).err().map(|e| e.to_string());
    let mut image =
        Image::new_target_texture(SIZE[0], SIZE[1], TextureFormat::Rgba8UnormSrgb, None);
    image.texture_descriptor.usage |= TextureUsages::COPY_SRC;
    let target = world.resource_mut::<Assets<Image>>().add(image);
    let font = world.resource_mut::<Assets<Font>>().add(Font::from_bytes(
        include_bytes!("../../assets/fonts/DefendTaipeiUI.otf").to_vec(),
    ));
    let view = Transform::from_xyz(52.0, 40.0, 78.0).looking_at(Vec3::ZERO, Vec3::Y);
    world.spawn((
        Camera3d::default(),
        Projection::from(OrthographicProjection {
            scaling_mode: ScalingMode::Fixed {
                width: WORLD_SIZE.x,
                height: WORLD_SIZE.y,
            },
            near: 0.1,
            far: 300.0,
            ..OrthographicProjection::default_3d()
        }),
        RenderTarget::Image(target.clone().into()),
        IsDefaultUiCamera,
        Msaa::Off,
        view,
    ));
    world.spawn((
        DirectionalLight {
            illuminance: 12_000.0,
            color: Color::srgb(1.0, 0.94, 0.84),
            shadow_maps_enabled: false,
            ..default()
        },
        Transform::from_xyz(25.0, 48.0, 30.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    let palette = {
        let mut materials = world.resource_mut::<Assets<StandardMaterial>>();
        Palette {
            vehicle: materials.add(visual::material()),
            skin: materials.add(human::skin_material()),
            fabrics: Fabric::ALL.map(|fabric| materials.add(human::fabric_material(fabric))),
            melee: materials.add(human::melee_material()),
        }
    };
    world.insert_resource(GalleryRun {
        output,
        started: Instant::now(),
        index: 0,
        frames: 0,
        waiting: None,
        ready: false,
        finished: false,
        error,
        target,
        font,
        camera_rotation: view.rotation,
        palette,
        entities: Vec::new(),
        current: None,
        captures: Vec::new(),
    });
}

fn vehicle_models(palette: &Palette) -> Vec<GalleryModel> {
    VehicleKind::ALL
        .into_iter()
        .map(|kind| {
            let model = visual::model(kind);
            GalleryModel {
                id: format!("{kind:?}"),
                name: kind.spec().name_en.into(),
                parts: [model.body, model.wheels, model.turret]
                    .into_iter()
                    .filter(|mesh| !mesh.is_empty())
                    .map(|mesh| (mesh, palette.vehicle.clone()))
                    .collect(),
            }
        })
        .collect()
}

fn joint_matrices(rig: &human::rig::RigModel) -> [Mat4; JOINTS] {
    let mut matrices = [Mat4::IDENTITY; JOINTS];
    for index in 0..JOINTS {
        let local = Mat4::from_rotation_translation(rig.rest_rot[index], rig.offset[index]);
        matrices[index] =
            rig.parent[index].map_or(Mat4::IDENTITY, |parent| matrices[parent as usize]) * local;
    }
    matrices
}

fn survivor_models(palette: &Palette) -> Vec<GalleryModel> {
    ROLES
        .iter()
        .take(6)
        .flat_map(|role| {
            [false, true].map(|female| {
                let look = if female { role.look_f } else { role.look_m };
                let rig = human::rig::make_rig(&RigOpts {
                    female,
                    top: look.top,
                    bottom: look.bottom,
                    shoes: look.shoes,
                    soldier: false,
                    jacket: look.jacket,
                    pack: None,
                    outfit: role.id,
                    gun: "",
                    helmet: "",
                    vest: "",
                });
                let matrices = joint_matrices(&rig);
                let mut parts: Vec<_> = rig
                    .skin
                    .into_iter()
                    .map(|(joint, mesh)| {
                        (
                            mesh.transformed(matrices[joint as usize]),
                            palette.skin.clone(),
                        )
                    })
                    .collect();
                parts.extend(rig.cloth.into_iter().zip(rig.cloth_fabric).map(
                    |((joint, mesh), fabric)| {
                        (
                            mesh.transformed(matrices[joint as usize]),
                            palette.fabrics[fabric as usize].clone(),
                        )
                    },
                ));
                GalleryModel {
                    id: format!("{}-{}", role.id, if female { "female" } else { "male" }),
                    name: format!(
                        "{} / {}",
                        role.name_en,
                        if female { "female" } else { "male" }
                    ),
                    parts,
                }
            })
        })
        .collect()
}

fn melee_models(palette: &Palette) -> Vec<GalleryModel> {
    ["bat", "pipe", "hammer", "knife"]
        .into_iter()
        .map(|weapon| {
            let role = &ROLES[0];
            let look = role.look_m;
            let rig = human::rig::make_rig(&RigOpts {
                female: false,
                top: look.top,
                bottom: look.bottom,
                shoes: look.shoes,
                soldier: false,
                jacket: look.jacket,
                pack: None,
                outfit: role.id,
                gun: weapon,
                helmet: "",
                vest: "",
            });
            let matrices = joint_matrices(&rig);
            GalleryModel {
                id: weapon.into(),
                name: weapon.into(),
                parts: rig
                    .gun
                    .into_iter()
                    .map(|mesh| {
                        (
                            mesh.transformed(matrices[J::GunInner as usize]),
                            palette.melee.clone(),
                        )
                    })
                    .collect(),
            }
        })
        .collect()
}

fn label(
    world: &mut World,
    run: &mut GalleryRun,
    value: String,
    rect: [f32; 4],
    size: f32,
    color: Color,
) {
    let entity = world
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: px(rect[0]),
                top: px(rect[1]),
                width: px(rect[2]),
                height: px(rect[3]),
                ..default()
            },
            Text::new(value),
            TextFont::from_font_size(FontSize::Px(size)).with_font(run.font.clone()),
            TextColor(color),
            TextLayout::justify(Justify::Left),
        ))
        .id();
    run.entities.push(entity);
}

fn make_scene(world: &mut World, run: &mut GalleryRun) -> Result<(), String> {
    for entity in run.entities.drain(..) {
        world.despawn(entity);
    }
    let stage = STAGES[run.index];
    let (models, columns, rows, title, yaw) = match run.index {
        0 => (
            vehicle_models(&run.palette),
            4,
            4,
            "Production vehicles / front three-quarter",
            0.0,
        ),
        1 => (
            vehicle_models(&run.palette),
            4,
            4,
            "Production vehicles / rear three-quarter",
            std::f32::consts::PI,
        ),
        2 => (
            survivor_models(&run.palette),
            4,
            3,
            "Production survivors / source rest poses",
            0.0,
        ),
        _ => (
            melee_models(&run.palette),
            2,
            2,
            "Production melee geometry / source grip orientation",
            0.0,
        ),
    };
    label(
        world,
        run,
        title.into(),
        [28.0, 16.0, SIZE[0] as f32 - 56.0, 44.0],
        32.0,
        Color::srgb(0.94, 0.94, 0.91),
    );
    label(world, run, "Native GPU inspection; individual uniform fitting. Tile size is not real-world scale. Not a gameplay screenshot.".into(),
        [28.0, 62.0, SIZE[0] as f32 - 56.0, 32.0], 19.0, Color::srgb(0.67, 0.73, 0.8));
    label(
        world,
        run,
        format!(
            "{}  |  build {}",
            stage,
            option_env!("DTP_BUILD_REVISION").unwrap_or("unknown")
        ),
        [28.0, SIZE[1] as f32 - 30.0, SIZE[0] as f32 - 56.0, 26.0],
        16.0,
        Color::srgb(0.67, 0.73, 0.8),
    );
    let cell_w = SIZE[0] as f32 / columns as f32;
    let cell_h = (SIZE[1] as f32 - HEADER - FOOTER) / rows as f32;
    let right = run.camera_rotation * Vec3::X;
    let up = run.camera_rotation * Vec3::Y;
    let rotation = Quat::from_rotation_y(yaw);
    let mut evidence = Vec::new();
    for (index, model) in models.into_iter().enumerate() {
        let vertices: usize = model.parts.iter().map(|(mesh, _)| mesh.pos.len()).sum();
        let triangles: usize = model.parts.iter().map(|(mesh, _)| mesh.idx.len() / 3).sum();
        if vertices == 0 || triangles == 0 {
            return Err(format!("{} has no production geometry", model.id));
        }
        let mut raw_min = Vec3::splat(f32::MAX);
        let mut raw_max = Vec3::splat(f32::MIN);
        let mut projected_min = Vec2::splat(f32::MAX);
        let mut projected_max = Vec2::splat(f32::MIN);
        for (mesh, _) in &model.parts {
            for position in &mesh.pos {
                let point = Vec3::from(*position);
                if !point.is_finite() {
                    return Err(format!("{} has non-finite geometry", model.id));
                }
                raw_min = raw_min.min(point);
                raw_max = raw_max.max(point);
                let rotated = rotation * point;
                let projected = Vec2::new(rotated.dot(right), rotated.dot(up));
                projected_min = projected_min.min(projected);
                projected_max = projected_max.max(projected);
            }
        }
        let x = (index % columns) as f32 * cell_w;
        let y = HEADER + (index / columns) as f32 * cell_h;
        label(
            world,
            run,
            format!("{:02}  {}", index + 1, model.name),
            [x + 22.0, y + 6.0, cell_w - 44.0, 32.0],
            21.0,
            Color::WHITE,
        );
        let dimensions = raw_max - raw_min;
        label(
            world,
            run,
            format!(
                "x {:.2} / y {:.2} / z {:.2} m",
                dimensions.x, dimensions.y, dimensions.z
            ),
            [x + 22.0, y + cell_h - 26.0, cell_w - 44.0, 25.0],
            16.0,
            Color::srgb(0.67, 0.73, 0.8),
        );
        let available = Vec2::new(
            (cell_w - 76.0) / SIZE[0] as f32 * WORLD_SIZE.x,
            (cell_h - 100.0) / SIZE[1] as f32 * WORLD_SIZE.y,
        );
        let projected_size = (projected_max - projected_min).max(Vec2::splat(0.001));
        let scale = (available.x / projected_size.x).min(available.y / projected_size.y);
        let center_px = Vec2::new(x + cell_w * 0.5, y + cell_h * 0.5 + 8.0);
        let center_world = Vec2::new(
            (center_px.x / SIZE[0] as f32 - 0.5) * WORLD_SIZE.x,
            (0.5 - center_px.y / SIZE[1] as f32) * WORLD_SIZE.y,
        );
        let offset = center_world - (projected_min + projected_max) * (0.5 * scale);
        let transform = Transform {
            translation: right * offset.x + up * offset.y,
            rotation,
            scale: Vec3::splat(scale),
        };
        for (mesh, material) in model.parts {
            let mesh = world.resource_mut::<Assets<Mesh>>().add(mesh.into_mesh());
            run.entities.push(
                world
                    .spawn((Mesh3d(mesh), MeshMaterial3d(material), transform))
                    .id(),
            );
        }
        let half_px = projected_size
            * scale
            * Vec2::new(SIZE[0] as f32 / WORLD_SIZE.x, SIZE[1] as f32 / WORLD_SIZE.y)
            * 0.5;
        let min = center_px - half_px;
        let max = center_px + half_px;
        evidence.push(ModelEvidence {
            id: model.id,
            name: model.name,
            vertices,
            triangles,
            raw_min: raw_min.into(),
            raw_max: raw_max.into(),
            display_scale: scale,
            projected_bounds: [
                min.x.floor().max(0.0) as u32,
                min.y.floor().max(0.0) as u32,
                max.x.ceil().min(SIZE[0] as f32 - 1.0) as u32,
                max.y.ceil().min(SIZE[1] as f32 - 1.0) as u32,
            ],
            foreground_pixels: 0,
        });
    }
    run.current = Some(CaptureEvidence {
        file: format!("{stage}.png"),
        size: SIZE,
        view: if run.index == 1 {
            "rear_three_quarter"
        } else {
            "front_three_quarter"
        },
        models: evidence,
    });
    Ok(())
}

fn drive(world: &mut World) {
    let Some(mut run) = world.remove_resource::<GalleryRun>() else {
        return;
    };
    if run.finished {
        world.insert_resource(run);
        return;
    }
    if run.started.elapsed() > Duration::from_secs(360) {
        run.error = Some("Model gallery exceeded its 360-second deadline".into());
    }
    if run
        .waiting
        .is_some_and(|time| time.elapsed() > Duration::from_secs(90))
    {
        run.error = Some("GPU screenshot readback exceeded 90 seconds".into());
    }
    if run.ready {
        run.index += 1;
        run.frames = 0;
        run.ready = false;
    }
    if run.error.is_some() || run.index == STAGES.len() {
        finish(world, &mut run);
    } else if run.waiting.is_none() {
        if run.frames == 0 {
            if let Err(error) = make_scene(world, &mut run) {
                run.error = Some(error);
            }
        } else if run.frames >= SETTLE_FRAMES {
            world
                .spawn((
                    Screenshot::image(run.target.clone()),
                    CaptureTicket(run.index),
                ))
                .observe(captured);
            run.waiting = Some(Instant::now());
        }
        run.frames += 1;
    }
    world.insert_resource(run);
}

fn captured(
    event: On<ScreenshotCaptured>,
    tickets: Query<&CaptureTicket>,
    mut run: ResMut<GalleryRun>,
) {
    let Ok(ticket) = tickets.get(event.entity) else {
        return;
    };
    if ticket.0 != run.index || run.waiting.is_none() {
        return;
    }
    let result = (|| -> Result<CaptureEvidence, String> {
        let image = event
            .image
            .clone()
            .try_into_dynamic()
            .map_err(|error| error.to_string())?
            .to_rgba8();
        if [image.width(), image.height()] != SIZE {
            return Err("Unexpected model screenshot dimensions".into());
        }
        let mut capture = run.current.take().ok_or("No pending model evidence")?;
        let background = image.get_pixel(2, SIZE[1] - 2).0;
        for model in &mut capture.models {
            let [left, top, right, bottom] = model.projected_bounds;
            for y in top..=bottom {
                for x in left..=right {
                    let pixel = image.get_pixel(x, y).0;
                    let difference: u32 = (0..3)
                        .map(|channel| u32::from(pixel[channel].abs_diff(background[channel])))
                        .sum();
                    if difference > 36 {
                        model.foreground_pixels += 1;
                    }
                }
            }
            if model.foreground_pixels < 64 {
                return Err(format!(
                    "{} produced no visible model pixels in its projected geometry bounds",
                    model.id
                ));
            }
        }
        image
            .save(run.output.join(&capture.file))
            .map_err(|error| error.to_string())?;
        Ok(capture)
    })();
    run.waiting = None;
    match result {
        Ok(capture) => {
            println!(
                "DTMODEL captured={} models={}",
                capture.file,
                capture.models.len()
            );
            run.captures.push(capture);
            run.ready = true;
        }
        Err(error) => run.error = Some(error),
    }
}

fn finish(world: &mut World, run: &mut GalleryRun) {
    run.finished = true;
    let mut success = run.error.is_none() && run.captures.len() == STAGES.len();
    let gpu = world.get_resource::<RenderAdapterInfo>().map(|info| {
        serde_json::json!({
            "name": info.name, "backend": format!("{:?}", info.backend), "driver": info.driver,
        })
    });
    let report = serde_json::json!({
        "schema_version": 1, "success": success, "error": run.error,
        "scope": "isolated_production_model_gpu_galleries_not_gameplay_or_performance",
        "build_revision": option_env!("DTP_BUILD_REVISION").unwrap_or("unknown"),
        "android_foundation": "6dbfd691cd5c82ffd375da20711533596cd52102",
        "web_reference": "b9b0a2736642b37dd45925a4719dfef08b8f36b4",
        "renderer": gpu, "expected_captures": STAGES.len(), "captures": run.captures,
        "notes": [
            "Geometry and material constructors are the production vehicle and humanoid generators.",
            "Models are uniformly fitted independently to tiles. Unscaled bounds are preserved in metres; image sizes do not compare real-world scale.",
            "Vehicles are neutral upright models without driving animation or parked-stand lean. Rear view rotates the same generated models by pi.",
            "Survivors use source rest transforms, six roles and both genders. Melee geometry uses its production grip transform.",
            "GPU pixels are checked inside each projected model bound, excluding the surrounding labels. This is not a per-surface visibility or pixel-parity proof.",
            "Inspection lighting is fixed and does not reproduce the Web renderer, gameplay environment, textures not yet ported or phone performance."
        ]
    });
    if let Err(error) = serde_json::to_vec_pretty(&report)
        .map_err(|error| error.to_string())
        .and_then(|bytes| {
            fs::write(run.output.join("model-qa-report.json"), bytes)
                .map_err(|error| error.to_string())
        })
    {
        eprintln!("DTMODEL report write failed: {error}");
        success = false;
    }
    if let Some(error) = &run.error {
        eprintln!("DTMODEL failure: {error}");
    }
    println!("DTMODEL success={success} captures={}", run.captures.len());
    world.write_message(if success {
        AppExit::Success
    } else {
        AppExit::error()
    });
}
