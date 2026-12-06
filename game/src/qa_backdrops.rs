//! Pictures for the loading screen, taken from this build.
//!
//! `--qa` with `DEFEND_TAIPEI_ZOMBIE_QA_BACKDROPS=<folder>` starts a new run the way a
//! player does (title -> survivor -> departure -> skip the prologue), then stands
//! the survivor at each place in [`SHOTS`] at its hour, waits until the streets
//! around them are on screen, and saves the frame without the HUD as
//! `<folder>/<name>.png`. `tools/make_backdrops.py` shrinks them into
//! `assets/backdrops/`, which `ui/backdrop.rs` embeds.

use std::path::PathBuf;
use std::time::Duration;

use bevy::{
    camera::RenderTarget,
    prelude::*,
    render::{
        render_resource::{TextureFormat, TextureUsages},
        view::screenshot::{Screenshot, ScreenshotCaptured},
    },
    time::TimeUpdateStrategy,
    ui::UiTargetCamera,
    window::PrimaryWindow,
};

use crate::game_flow::{Campaign, GameFlow, SkipPrologue};
use crate::ui::TitleAction;

/// Every picture is square, so the loading screen can crop it for any screen aspect.
const SIZE: u32 = 1200;
/// Frames to wait after the streets are on screen: shadows, lamps and the
/// streamed props settle.
const SETTLE: u32 = 150;
/// Give up on a place whose streets never finish loading.
const MAX_WAIT: u32 = 1800;

struct Shot {
    name: &'static str,
    /// Where the survivor stands.
    at: fn() -> Vec2,
    /// In-game minutes from 00:00.
    minute: f32,
    zoom: f32,
}

const SHOTS: &[Shot] = &[
    Shot {
        // the temple square at dusk, at the front hall's doors
        name: "longshan",
        at: || crate::map::temple::ORIGIN + Vec2::new(0.0, 21.8),
        minute: 1110.0,
        zoom: 0.85,
    },
    Shot {
        name: "redhouse",
        at: || crate::map::landmarks::SITES[0].origin + Vec2::new(4.0, 20.0),
        minute: 960.0,
        zoom: 0.85,
    },
    Shot {
        name: "bopiliao",
        at: || crate::map::landmarks::SITES[1].origin + Vec2::new(0.0, 14.0),
        minute: 600.0,
        zoom: 0.9,
    },
    Shot {
        name: "huaxi",
        at: || {
            crate::map::huaxi::plan()
                .as_ref()
                .map_or(crate::map::world().spawn, |h| h.bounds.center())
        },
        minute: 1290.0,
        zoom: 0.9,
    },
    Shot {
        name: "street-morning",
        at: street,
        minute: 400.0,
        zoom: 0.8,
    },
    Shot {
        name: "street-night",
        at: street,
        minute: 1350.0,
        zoom: 0.8,
    },
];

/// A main-road sidewalk with nothing between the camera and the survivor
/// (the street captures' own choice), else the start.
fn street() -> Vec2 {
    let world = crate::map::world();
    crate::qa::street_view(world).map_or(world.spawn, |(at, _)| at)
}

#[derive(Resource)]
struct Run {
    out: PathBuf,
    /// Steps of the new-game route already sent.
    route: u8,
    /// Index into [`SHOTS`] once the run is playing.
    shot: usize,
    frame: u32,
    ready: u32,
    target: Option<Handle<Image>>,
    waiting: bool,
    saved: usize,
    /// `DEFEND_TAIPEI_ZOMBIE_QA_BACKDROPS_ONLY=<name>,<name>`: retake only these.
    only: Option<Vec<String>>,
}

#[derive(Component)]
struct Ticket(PathBuf);

/// A camera that never draws: UI sent to it is not on the picture.
#[derive(Component)]
struct Blind;

pub struct BackdropPlugin;

impl Plugin for BackdropPlugin {
    fn build(&self, app: &mut App) {
        let out = std::env::var_os("DEFEND_TAIPEI_ZOMBIE_QA_BACKDROPS")
            .map_or_else(|| PathBuf::from("backdrops"), PathBuf::from);
        println!("DTBACKDROP out={}", out.display());
        app.insert_resource(crate::combat::armor::ArmorQaFreeze(true))
            .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f64(
                1.0 / 60.0,
            )))
            .insert_resource(Run {
                out,
                route: 0,
                shot: 0,
                frame: 0,
                ready: 0,
                target: None,
                waiting: false,
                saved: 0,
                only: std::env::var("DEFEND_TAIPEI_ZOMBIE_QA_BACKDROPS_ONLY")
                    .ok()
                    .map(|names| {
                        names
                            .split(',')
                            .map(|name| name.trim().to_owned())
                            .collect()
                    }),
            })
            .add_observer(saved)
            .add_systems(Last, drive.run_if(crate::boot::done));
    }
}

fn drive(world: &mut World) {
    let Some(mut run) = world.remove_resource::<Run>() else {
        return;
    };
    if let Err(error) = step(world, &mut run) {
        println!("DTBACKDROP error {error}");
        world.write_message(AppExit::error());
    }
    world.insert_resource(run);
}

fn flow(world: &World) -> GameFlow {
    world.resource::<State<GameFlow>>().get().clone()
}

fn step(world: &mut World, run: &mut Run) -> Result<(), String> {
    if world
        .get_resource::<crate::ui::loading::LoadingScreen>()
        .is_some_and(crate::ui::loading::LoadingScreen::visible)
    {
        return Ok(());
    }
    run.frame += 1;
    // the new-game route, one step a second
    if run.route < 4 {
        if run.frame < 60 {
            return Ok(());
        }
        match run.route {
            0 if flow(world) == GameFlow::Title => {
                world.write_message(TitleAction::NewGame);
            }
            1 => {
                world.write_message(TitleAction::Next);
            }
            2 => {
                world.write_message(TitleAction::Depart);
            }
            3 if flow(world) == GameFlow::Prologue => {
                world.write_message(SkipPrologue);
            }
            _ => return Ok(()),
        }
        run.route += 1;
        run.frame = 0;
        return Ok(());
    }
    match flow(world) {
        GameFlow::Playing => {}
        GameFlow::GameOver(ending) => {
            let name = SHOTS.get(run.shot).map_or("the end", |shot| shot.name);
            return Err(format!("the run ended ({ending:?}) during {name}"));
        }
        _ => {
            run.frame = 0;
            return Ok(());
        }
    }
    while let (Some(shot), Some(only)) = (SHOTS.get(run.shot), &run.only) {
        if only.iter().any(|name| name == shot.name) {
            break;
        }
        run.shot += 1;
    }
    let Some(shot) = SHOTS.get(run.shot) else {
        if !run.waiting {
            println!("DTBACKDROP done saved={}", run.saved);
            world.write_message(AppExit::Success);
            run.waiting = true;
        }
        return Ok(());
    };
    if run.target.is_none() {
        retarget(world, run)?;
    }
    // the same scene every frame: the hour, a living survivor, no HUD
    world.resource_mut::<Campaign>().game_min = shot.minute;
    {
        let mut game = world.resource_mut::<crate::combat::GameState>();
        game.hp = 100.0;
        game.bleed = false;
    }
    {
        let mut needs = world.resource_mut::<crate::worldplay::PlayerNeeds>();
        needs.hunger = 100.0;
        needs.thirst = 100.0;
        needs.fatigue = 0.0;
    }
    hide_ui(world);
    if run.frame == 1 {
        let at = (shot.at)();
        crate::qa::move_view(world, at, shot.zoom)?;
        println!(
            "DTBACKDROP shot={} at=({:.1}, {:.1}) minute={}",
            shot.name, at.x, at.y, shot.minute
        );
        run.ready = 0;
        return Ok(());
    }
    if run.waiting {
        return Ok(());
    }
    let (shown, wanted) = world.resource::<crate::map::MapReady>().near;
    if wanted > 0 && shown == wanted {
        run.ready += 1;
    }
    if run.frame > MAX_WAIT {
        return Err(format!(
            "{} never finished loading ({shown}/{wanted})",
            shot.name
        ));
    }
    if run.ready >= SETTLE {
        let image = run.target.clone().ok_or("No render target")?;
        std::fs::create_dir_all(&run.out).map_err(|e| e.to_string())?;
        world.spawn((
            Screenshot::image(image),
            Ticket(run.out.join(format!("{}.png", shot.name))),
        ));
        run.waiting = true;
    }
    Ok(())
}

/// Render the presentation camera (the world under the UI) into a square image.
fn retarget(world: &mut World, run: &mut Run) -> Result<(), String> {
    let camera = world
        .query_filtered::<Entity, With<crate::performance::render::PresentationCamera>>()
        .iter(world)
        .next()
        .ok_or("Presentation camera did not spawn")?;
    let window = world
        .query_filtered::<Entity, With<PrimaryWindow>>()
        .iter(world)
        .next()
        .ok_or("Virtual primary window did not spawn")?;
    {
        let mut window = world
            .get_mut::<Window>(window)
            .ok_or("Missing window dimensions")?;
        window.resolution.set_scale_factor_override(Some(1.0));
        window.resolution.set_physical_resolution(SIZE, SIZE);
    }
    let mut image = Image::new_target_texture(SIZE, SIZE, TextureFormat::Rgba8UnormSrgb, None);
    image.texture_descriptor.usage |= TextureUsages::COPY_SRC;
    let handle = world.resource_mut::<Assets<Image>>().add(image);
    world.entity_mut(camera).insert((
        RenderTarget::Image(handle.clone().into()),
        IsDefaultUiCamera,
        Msaa::Off,
    ));
    // the full 3D resolution: no upscaling blur in a still picture
    world
        .resource_mut::<crate::performance::PerformancePreferences>()
        .render_scale = 100;
    run.target = Some(handle);
    Ok(())
}

/// Send every UI root except the full-screen picture of the 3D scene to a
/// camera that never draws. (Hiding them does not hold: the HUD and the touch
/// controls show their own roots every frame.)
fn hide_ui(world: &mut World) {
    let blind = match world
        .query_filtered::<Entity, With<Blind>>()
        .iter(world)
        .next()
    {
        Some(blind) => blind,
        None => world
            .spawn((
                Blind,
                Camera2d,
                Camera {
                    is_active: false,
                    order: 90,
                    ..default()
                },
            ))
            .id(),
    };
    let roots: Vec<Entity> = world
        .query_filtered::<(Entity, Option<&GlobalZIndex>, Option<&UiTargetCamera>), (With<Node>, Without<ChildOf>)>()
        .iter(world)
        .filter(|(_, z, target)| {
            z.is_none_or(|z| z.0 != -1000) && target.is_none_or(|t| t.0 != blind)
        })
        .map(|(entity, _, _)| entity)
        .collect();
    for root in roots {
        world.entity_mut(root).insert(UiTargetCamera(blind));
    }
}

fn saved(event: On<ScreenshotCaptured>, tickets: Query<&Ticket>, mut run: ResMut<Run>) {
    let Ok(Ticket(path)) = tickets.get(event.entity) else {
        return;
    };
    let result = event
        .image
        .clone()
        .try_into_dynamic()
        .map_err(|e| e.to_string())
        .and_then(|image| image.to_rgb8().save(path).map_err(|e| e.to_string()));
    match result {
        Ok(()) => {
            println!("DTBACKDROP saved {}", path.display());
            run.saved += 1;
        }
        Err(error) => println!("DTBACKDROP failed {}: {error}", path.display()),
    }
    run.shot += 1;
    run.frame = 0;
    run.waiting = false;
}
