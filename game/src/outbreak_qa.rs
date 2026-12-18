//! Wave 3 outbreak evidence from the real game and renderer.
//!
//! The run starts a production campaign (title → briefing → prologue → play)
//! with the population director switched on. Fixture inputs are limited to the
//! clock, a few infected placed beside the survivor (or outside a house they
//! saw the survivor go into) so the camera can see them up close, horde heat,
//! the survivor's health floor while being attacked, and the infection level
//! for the final turning. Every bite, scream, horde, blow on a door, notice,
//! save and ending comes from production systems.

use std::{
    collections::HashSet,
    fs,
    path::PathBuf,
    time::{Duration, Instant},
};

use bevy::{
    app::AppExit,
    prelude::*,
    render::view::screenshot::{Screenshot, ScreenshotCaptured},
    time::TimeUpdateStrategy,
};
use serde::Serialize;

use crate::{
    combat::{Enemy, EnemyKind, GameState, soldier::SolState},
    game_flow::{Campaign, Ending, GameFlow, SkipPrologue},
    i18n::Language,
    map::{
        MapReady, Obstacles,
        data::{Door, WorldData},
    },
    outbreak::{self, Infected, OutbreakDirector, OutbreakState, break_in},
    player::Player,
    ui::{TitleAction, TitleMenu, TitlePage},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Stage {
    Boot,
    CloseUp,
    Bitten,
    Director,
    Horde,
    HouseDoor,
    HouseBroken,
    Night,
    Siege,
    Breach,
    ShelterPanel,
    Turned,
    Done,
}

const SHOTS: [(Stage, &str, [u32; 2]); 11] = [
    (Stage::CloseUp, "infected-day", [1280, 720]),
    (Stage::Bitten, "bitten-hud", [390, 844]),
    (Stage::Director, "director-street", [1280, 720]),
    (Stage::Horde, "horde", [800, 360]),
    (Stage::HouseDoor, "house-door", [1280, 720]),
    (Stage::HouseBroken, "house-broken", [1280, 720]),
    (Stage::Night, "infected-night", [1280, 720]),
    (Stage::Siege, "siege-door", [1280, 720]),
    (Stage::Breach, "siege-breach", [390, 844]),
    (Stage::ShelterPanel, "shelter-companion", [1280, 720]),
    (Stage::Turned, "turned-ending", [390, 844]),
];

#[derive(Serialize, Default)]
struct Capture {
    stage: &'static str,
    file: String,
    size: [u32; 2],
    infected_alive: usize,
    infected_hunting: usize,
    director_target: usize,
    infection: f32,
    bites: u32,
    hp: f32,
    game_min: f32,
    hordes: u32,
    door_damage: f32,
    door_bangers: usize,
    breaches: u32,
    /// The house the survivor hid in: blows on its door, whether it has given
    /// way, and how many are in there.
    house_damage: f32,
    house_broken: bool,
    house_infected: usize,
    companions_infected: usize,
    sampled_colors: usize,
    visible_text: Vec<String>,
}

#[derive(Serialize, Default)]
struct Report {
    success: bool,
    scope: &'static str,
    renderer: String,
    captures: Vec<Capture>,
    saved_infection: Option<f32>,
    kinds_seen: Vec<String>,
    error: Option<String>,
    fixtures: [&'static str; 4],
}

#[derive(Resource)]
struct Run {
    output: PathBuf,
    save_dir: PathBuf,
    stage: Stage,
    frames: u32,
    target: Option<Handle<Image>>,
    waiting: bool,
    captured: bool,
    started: Instant,
    finished: bool,
    boot_step: u8,
    placed: bool,
    /// The street the survivor left to hide, the house, and whether the
    /// infected that saw them go in are there yet.
    street: Option<Vec2>,
    house: Option<(u32, Door)>,
    chased: bool,
    /// A capture whose render target is set and is settling for a few frames.
    pending: Option<(usize, u32)>,
    report: Report,
}

#[derive(Component)]
struct Ticket(usize, PathBuf);

pub struct OutbreakQaPlugin;

impl Plugin for OutbreakQaPlugin {
    fn build(&self, app: &mut App) {
        let output = std::env::var_os("DEFEND_TAIPEI_ZOMBIE_QA_OUT")
            .map_or_else(|| PathBuf::from("qa-artifacts"), PathBuf::from);
        let save_dir = PathBuf::from(
            std::env::var_os("DEFEND_TAIPEI_ZOMBIE_SAVE_DIR")
                .expect("Outbreak QA requires an explicit disposable save directory"),
        );
        assert!(
            save_dir.starts_with(&output),
            "Outbreak QA saves must be inside its disposable output directory"
        );
        fs::create_dir_all(&save_dir).expect("create outbreak QA directory");
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f64(
            1.0 / 60.0,
        )))
        .insert_resource(Language::ZhTw)
        .insert_resource(Run {
            output,
            save_dir,
            stage: Stage::Boot,
            frames: 0,
            target: None,
            waiting: false,
            captured: false,
            started: Instant::now(),
            finished: false,
            boot_step: 0,
            placed: false,
            street: None,
            house: None,
            chased: false,
            pending: None,
            report: Report {
                scope: "outbreak_wave3",
                fixtures: [
                    "Infected placed 5–10 m from the survivor for close-ups; the survivor is moved onto open street 60–110 m from the shelter for the director, night and horde scenes, and into the nearest house with its door shut and five infected outside who saw it for the house scenes",
                    "Survivor health is restored every frame and infection held at 50 % or less while the crowd attacks, so the run reaches the turning stage (bites, infection and saves are still real)",
                    "Clock jumps to 22:00 the same day for the night scene (needs refilled); horde heat and the horde cooldown are set directly; for the siege the survivor is placed home with the door barricaded and the clock just before 22:30, then the door is set one blow from breaking; for the panel they are back home with five planks and the street is cleared",
                    "Infection is set to 99.5 before the final hour so the production clock turns the survivor",
                ],
                ..default()
            },
        })
        .add_systems(
            Last,
            drive
                .after(crate::save::service_requests)
                .run_if(crate::boot::done),
        );
    }
}

fn finish(world: &mut World, run: &mut Run) {
    run.finished = true;
    run.report.success = run.report.error.is_none() && run.report.captures.len() == SHOTS.len();
    if let Ok(bytes) = serde_json::to_vec_pretty(&run.report) {
        let _ = fs::write(run.output.join("outbreak-qa-report.json"), bytes);
    }
    println!(
        "DTOUTBREAKQA success={} captures={} error={:?}",
        run.report.success,
        run.report.captures.len(),
        run.report.error
    );
    world.write_message(if run.report.success {
        AppExit::Success
    } else {
        AppExit::error()
    });
}

fn drive(world: &mut World) {
    let Some(mut run) = world.remove_resource::<Run>() else {
        return;
    };
    if !run.finished {
        if let Err(error) = step(world, &mut run) {
            run.report.error = Some(error);
            finish(world, &mut run);
        } else if run.stage == Stage::Done {
            finish(world, &mut run);
        }
    }
    world.insert_resource(run);
}

fn next_stage(stage: Stage) -> Stage {
    match stage {
        Stage::Boot => Stage::CloseUp,
        Stage::CloseUp => Stage::Bitten,
        Stage::Bitten => Stage::Director,
        Stage::Director => Stage::Horde,
        Stage::Horde => Stage::HouseDoor,
        Stage::HouseDoor => Stage::HouseBroken,
        Stage::HouseBroken => Stage::Night,
        Stage::Night => Stage::Siege,
        Stage::Siege => Stage::Breach,
        Stage::Breach => Stage::ShelterPanel,
        Stage::ShelterPanel => Stage::Turned,
        Stage::Turned | Stage::Done => Stage::Done,
    }
}

fn player_pos(world: &mut World) -> Option<Vec2> {
    world
        .query_filtered::<&Transform, With<Player>>()
        .iter(world)
        .next()
        .map(|t| t.translation.xz())
}

fn move_player(world: &mut World, to: Vec2) {
    for mut t in world
        .query_filtered::<&mut Transform, With<Player>>()
        .iter_mut(world)
    {
        t.translation.x = to.x;
        t.translation.z = to.y;
    }
}

/// Puts the survivor in the middle of the shelter.
fn go_home(world: &mut World) -> Result<(), String> {
    let home = world
        .resource::<crate::survival::Shelter>()
        .home
        .map(Vec2::from_array)
        .ok_or("Shelter has no home")?;
    move_player(world, home);
    Ok(())
}

fn clear_infected(world: &mut World) {
    let all: Vec<Entity> = world
        .query_filtered::<Entity, With<Infected>>()
        .iter(world)
        .collect();
    for e in all {
        world.despawn(e);
    }
}

fn set_clock(world: &mut World, fps: f64) {
    world.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f64(
        1.0 / fps,
    )));
}

/// How deep inside its door the survivor hides (m).
const HIDING: f32 = 2.2;

/// The flat nearest `here` to hide in: not the shelter, its door in a wall the
/// camera sees the front of, open street before it, and nobody with a gun
/// (`guns`) near enough to spoil the scene.
fn house_to_hide_in(
    data: &WorldData,
    obstacles: &Obstacles,
    here: Vec2,
    guns: &[Vec2],
) -> Option<(u32, Door)> {
    const OUT_OF_RANGE: f32 = 50.0;
    let home = crate::outbreak::siege::home_door().map(|(id, _)| id);
    let camera = crate::camera::CAM_OFFSET.xz().normalize();
    data.blds
        .iter()
        .filter(|b| Some(b.id) != home && b.kind == "home" && !data.is_replaced(b.id))
        .filter_map(|b| Some((b, b.door?)))
        .filter(|(b, door)| {
            door.n.dot(camera) > 0.5
                && b.is_indoors(door.p - door.n * HIDING)
                && obstacles.static_clear(door.p - door.n * HIDING, 0.4)
                && obstacles.los_static(door.p + door.n * 0.5, door.p + door.n * 6.0)
                && !obstacles.blocked(door.p + door.n * 3.5, 1.0)
                && guns.iter().all(|g| g.distance(door.p) > OUT_OF_RANGE)
        })
        .min_by(|a, b| {
            let from = |d: &Door| d.p.distance_squared(here);
            from(&a.1).total_cmp(&from(&b.1))
        })
        .map(|(b, door)| (b.id, door))
}

/// Everyone in the city with a gun: the militia, and the soldiers still
/// holding a position.
fn guns(world: &mut World) -> Vec<Vec2> {
    world
        .query_filtered::<&Enemy, Without<Infected>>()
        .iter(world)
        .filter(|e| e.0.alive())
        .map(|e| e.0.pos)
        .chain(crate::map::world().remnants.iter().map(|site| site.p))
        .collect()
}

/// Every street wanted round the survivor is on screen.
fn streets_shown(world: &World) -> bool {
    let (shown, wanted) = world.resource::<MapReady>().near;
    wanted > 0 && shown == wanted
}

/// Open spots in the street round the shut `door`, for a handful of infected.
fn spots_before(obstacles: &Obstacles, door: Door) -> Vec<Vec2> {
    let step = door.p + door.n * 0.6;
    (0..5)
        .filter_map(|i| {
            (0..40)
                .map(|t| {
                    let a = (i as f32 - 2.0) * 0.45 + t as f32 * 0.11;
                    let out = Vec2::from_angle(a).rotate(door.n);
                    door.p + out * (3.4 + ((i + t) % 4) as f32 * 0.7)
                })
                .find(|p| !obstacles.blocked(*p, 0.5) && obstacles.los_static(*p, step))
        })
        .collect()
}

/// Infected in the street outside `door` that have just seen the survivor go
/// in and shut it.
fn chased_to(world: &mut World, door: Door) -> Result<(), String> {
    let spots = spots_before(world.resource::<Obstacles>(), door);
    if spots.len() < 3 {
        return Err("No street in front of the house".into());
    }
    for (i, p) in spots.into_iter().enumerate() {
        let kind = if i == 2 {
            EnemyKind::Runner
        } else {
            EnemyKind::Walker
        };
        let id = world.resource_mut::<OutbreakDirector>().take_id();
        let mut s = outbreak::new_infected(id, kind, p, (door.p - p).to_angle());
        s.state = SolState::Combat;
        s.alert = 1.0;
        s.last_seen = Some(door.p);
        s.timer = outbreak::ai::CHASE_MEMORY;
        let mut commands = world.commands();
        outbreak::spawn_infected(&mut commands, s);
    }
    world.flush();
    Ok(())
}

/// How many are in building `id`.
fn infected_in(world: &mut World, id: u32) -> usize {
    let data = crate::map::world();
    world
        .query_filtered::<&Enemy, With<Infected>>()
        .iter(world)
        .filter(|e| e.0.alive() && data.indoor_bld_at(e.0.pos).is_some_and(|b| b.id == id))
        .count()
}

/// A small mixed group around the survivor, on free ground.
fn place_group(world: &mut World, kinds: &[EnemyKind], radius: (f32, f32)) -> Result<(), String> {
    let here = player_pos(world).ok_or("No player")?;
    let mut commands_queue = Vec::new();
    {
        let obstacles = world.resource::<crate::map::Obstacles>();
        let mut director = world.resource::<OutbreakDirector>().next_id;
        for (i, kind) in kinds.iter().enumerate() {
            let candidate = |t: usize| {
                let a = (i as f32 * 2.399 + t as f32 * 0.7).rem_euclid(std::f32::consts::TAU);
                let r = radius.0 + (radius.1 - radius.0) * ((i * 7 + t) % 10) as f32 / 10.0;
                here + Vec2::from_angle(a) * r
            };
            let placed = (0..24)
                .map(candidate)
                .find(|p| !obstacles.blocked(*p, 0.6) && obstacles.los_static(here, *p))
                .or_else(|| (0..24).map(candidate).find(|p| !obstacles.blocked(*p, 0.6)));
            if let Some(p) = placed {
                let face = (here - p).to_angle();
                commands_queue.push(outbreak::new_infected(director, *kind, p, face));
                director += 1;
            }
        }
        if commands_queue.len() < kinds.len() / 2 {
            return Err("No free ground for the infected fixture".into());
        }
        let _ = obstacles;
        world.resource_mut::<OutbreakDirector>().next_id = director;
    }
    for s in commands_queue {
        let mut commands = world.commands();
        outbreak::spawn_infected(&mut commands, s);
    }
    world.flush();
    Ok(())
}

/// Open street 60–110 m from the shelter, where the director may fill the
/// neighbourhood, as far as can be from everyone with a gun (`guns`): they cut a
/// horde down on its way.
fn open_street(data: &WorldData, obstacles: &Obstacles, home: Vec2, guns: &[Vec2]) -> Option<Vec2> {
    let from_guns = |p: Vec2| {
        guns.iter()
            .map(|g| g.distance_squared(p))
            .min_by(f32::total_cmp)
            .unwrap_or(f32::MAX)
    };
    let in_ring = |p: &Vec2| (60.0..110.0).contains(&p.distance(home));
    let wide: Vec<Vec2> = data
        .roads
        .iter()
        .filter(|road| road.w >= 12.0)
        .flat_map(|road| {
            road.p.windows(2).flat_map(|pair| {
                let len = pair[0].distance(pair[1]);
                let steps = (len / 10.0).ceil().max(1.0) as usize;
                (0..=steps).map(move |s| pair[0].lerp(pair[1], s as f32 / steps as f32))
            })
        })
        .filter(in_ring)
        .collect();
    let widest = |room: f32| {
        wide.iter()
            .copied()
            .filter(|p| !obstacles.blocked(*p, room))
            .max_by(|a, b| from_guns(*a).total_cmp(&from_guns(*b)))
    };
    widest(2.5).or_else(|| widest(2.0)).or_else(|| {
        data.roads
            .iter()
            .flat_map(|road| road.p.iter().copied())
            .filter(|p| in_ring(p) && !obstacles.blocked(*p, 1.0))
            .min_by(|a, b| a.distance(home).total_cmp(&b.distance(home)))
    })
}

/// Moves the survivor onto [`open_street`].
fn step_outside(world: &mut World) -> Result<(), String> {
    let here = player_pos(world).ok_or("No player")?;
    let home = world
        .resource::<crate::survival::Shelter>()
        .home
        .map(Vec2::from_array)
        .unwrap_or(here);
    let guns = guns(world);
    let spot = open_street(
        crate::map::world(),
        world.resource::<Obstacles>(),
        home,
        &guns,
    )
    .ok_or("No open street near the shelter")?;
    move_player(world, spot);
    Ok(())
}

fn counts(world: &mut World) -> (usize, usize) {
    let mut alive = 0;
    let mut hunting = 0;
    for enemy in world.query_filtered::<&Enemy, With<Infected>>().iter(world) {
        if enemy.0.alive() {
            alive += 1;
            if matches!(enemy.0.state, SolState::Combat | SolState::Investigate) {
                hunting += 1;
            }
        }
    }
    (alive, hunting)
}

fn step(world: &mut World, run: &mut Run) -> Result<(), String> {
    if run.started.elapsed() > Duration::from_secs(3000) {
        return Err("Outbreak QA exceeded 3000 seconds".into());
    }
    if run.stage != Stage::Boot && run.stage != Stage::Turned {
        // The fixture survivor never dies, or turns, before the turning stage.
        // Full health every frame: a militia grenade or several simultaneous
        // strikes can take 60+ in one frame, before this runs again. That
        // includes the frames spent waiting for a screenshot to come back,
        // while the infected round the survivor keep biting.
        let mut game = world.resource_mut::<GameState>();
        game.hp = 100.0;
        game.bleed = false;
        let mut outbreak = world.resource_mut::<OutbreakState>();
        if outbreak.infection > 50.0 {
            outbreak.infection = 50.0;
        }
    }
    if run.captured {
        run.captured = false;
        run.waiting = false;
        run.frames = 0;
        run.placed = false;
        run.stage = next_stage(run.stage);
        if run.stage != Stage::Turned && run.stage != Stage::Done {
            run.target = Some(crate::qa::render_target(world, [320, 180])?);
        }
        println!("DTOUTBREAKQA entering {:?}", run.stage);
        return Ok(());
    }
    if run.waiting {
        return Ok(());
    }
    if run.report.renderer.is_empty()
        && let Some(adapter) = world.get_resource::<bevy::render::renderer::RenderAdapterInfo>()
    {
        run.report.renderer = format!("{} ({:?})", adapter.name, adapter.backend);
    }
    if crate::ui::loading::covers(world) {
        return Ok(());
    }
    run.frames += 1;
    if run.frames > 4000 {
        return Err(format!("Stage {:?} did not settle", run.stage));
    }
    let flow = world.resource::<State<GameFlow>>().get().clone();
    if let Some((shot, left)) = run.pending {
        if left > 0 {
            run.pending = Some((shot, left - 1));
            return Ok(());
        }
        run.pending = None;
        return shoot(world, run, shot);
    }
    if run.frames.is_multiple_of(30) {
        let (alive, hunting) = counts(world);
        let o = world.resource::<OutbreakState>();
        println!(
            "DTOUTBREAKQA stage={:?} frame={} flow={:?} hp={:.0} alive={} hunting={} infection={:.1} bites={} hordes={}",
            run.stage,
            run.frames,
            flow,
            world.resource::<GameState>().hp,
            alive,
            hunting,
            o.infection,
            o.bites,
            o.hordes
        );
    }
    match run.stage {
        Stage::Boot => {
            let page = world.resource::<TitleMenu>().page;
            match (run.boot_step, &flow) {
                (0, GameFlow::Title) if page == TitlePage::Home && run.frames > 30 => {
                    world.write_message(TitleAction::NewGame);
                    run.boot_step = 1;
                }
                (1, GameFlow::Title) if page == TitlePage::Survivor => {
                    world.write_message(TitleAction::Next);
                    run.boot_step = 2;
                }
                (2, GameFlow::Title) if page == TitlePage::Briefing => {
                    world.write_message(TitleAction::Depart);
                    run.boot_step = 3;
                }
                (3, GameFlow::Prologue) => {
                    world.write_message(SkipPrologue);
                    run.boot_step = 4;
                }
                (4, GameFlow::Playing) => {
                    // Software rendering: keep the frames small between captures.
                    run.target = Some(crate::qa::render_target(world, [320, 180])?);
                    world.resource_mut::<OutbreakDirector>().enabled = true;
                    world.resource_mut::<crate::camera::CameraZoom>().0 = 3.0;
                    run.stage = Stage::CloseUp;
                    run.frames = 0;
                }
                _ => {}
            }
            return Ok(());
        }
        Stage::CloseUp => {
            if !run.placed && run.frames > 10 {
                // Starting inside a sealed shelter isolates the survivor from street crowds;
                // step onto open street beside the shelter so close-up and bite stages can reach.
                let street = crate::map::world().spawn;
                if !world
                    .resource::<crate::map::Obstacles>()
                    .blocked(street, 0.5)
                {
                    move_player(world, street);
                } else {
                    step_outside(world)?;
                }
                place_group(
                    world,
                    &[
                        EnemyKind::Walker,
                        EnemyKind::Walker,
                        EnemyKind::Runner,
                        EnemyKind::Brute,
                        EnemyKind::Screamer,
                        EnemyKind::Walker,
                        EnemyKind::Walker,
                    ],
                    (5.0, 9.0),
                )?;
                run.placed = true;
            }
            if run.frames == 55 {
                return capture(world, run);
            }
        }
        Stage::Bitten => {
            {
                let mut game = world.resource_mut::<GameState>();
                if game.hp < 35.0 {
                    game.hp = 80.0;
                    game.bleed = false;
                }
            }
            let bites = world.resource::<OutbreakState>().bites;
            if bites > 0 && run.frames > 60 && !run.placed {
                world.write_message(crate::save::SaveGame);
                run.placed = true;
                run.frames = 1000;
            }
            if run.placed && run.frames == 1030 {
                let bytes = fs::read(run.save_dir.join(crate::world_lore::SAVE_NAME))
                    .map_err(|e| format!("save after bite: {e}"))?;
                let saved: serde_json::Value =
                    serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
                let infection = saved["outbreak"]["infection"]
                    .as_f64()
                    .ok_or("Save has no outbreak infection")?;
                if infection <= 0.0 {
                    return Err("Saved infection is zero after a bite".into());
                }
                run.report.saved_infection = Some(infection as f32);
                return capture(world, run);
            }
            if run.frames == 3000 {
                return Err("The crowd never bit the survivor".into());
            }
        }
        Stage::Director => {
            {
                let mut game = world.resource_mut::<GameState>();
                if game.hp < 35.0 {
                    game.hp = 80.0;
                }
            }
            // Clear the close-up group so the director's own population shows.
            if !run.placed {
                clear_infected(world);
                step_outside(world)?;
                world.resource_mut::<crate::camera::CameraZoom>().0 = 1.3;
                run.placed = true;
            }
            let director = world.resource::<OutbreakDirector>();
            let (alive, target) = (director.alive, director.target);
            if run.frames > 300 && target > 0 && alive * 10 >= target * 8 {
                return capture(world, run);
            }
            if run.frames == 3000 {
                return Err(format!("Director reached {alive} of {target}"));
            }
        }
        Stage::HouseDoor => {
            if !run.placed {
                let here = player_pos(world).ok_or("No player")?;
                run.street = Some(here);
                clear_infected(world);
                let guns = guns(world);
                let obstacles = world.resource::<Obstacles>().clone();
                let (id, door) = house_to_hide_in(crate::map::world(), &obstacles, here, &guns)
                    .ok_or("No house to hide in")?;
                println!(
                    "DTOUTBREAKQA hiding in {id} at {:.0},{:.0}, {:.0} m away",
                    door.p.x,
                    door.p.y,
                    door.p.distance(here)
                );
                move_player(world, door.p - door.n * HIDING);
                obstacles.doors().set_open(id, false);
                world
                    .resource_mut::<crate::worldplay::ScavengeState>()
                    .closed_doors = obstacles.doors().closed_ids();
                world.resource_mut::<crate::camera::CameraZoom>().0 = 2.6;
                run.house = Some((id, door));
                run.placed = true;
            }
            let (_, door) = run.house.ok_or("No house")?;
            if !run.chased && run.frames > 30 && streets_shown(world) {
                chased_to(world, door)?;
                run.chased = true;
            }
            let bangers = world
                .resource::<crate::outbreak::siege::SiegeRuntime>()
                .bangers
                .len();
            if run.chased && bangers >= 2 {
                return capture(world, run);
            }
            if run.frames == 1500 {
                return Err(format!(
                    "Nobody went for the house door (streets shown {})",
                    run.chased
                ));
            }
        }
        Stage::HouseBroken => {
            let (id, _) = run.house.ok_or("No house")?;
            let broken = world
                .resource::<OutbreakState>()
                .doors
                .iter()
                .any(|d| d.id == id && d.broken());
            if broken && infected_in(world, id) >= 1 {
                return capture(world, run);
            }
            if run.frames == 1500 {
                return Err(format!("The house door held (broken {broken})"));
            }
        }
        Stage::Night => {
            if !run.placed {
                // Back out on the street the horde was drawn to.
                set_clock(world, 60.0);
                clear_infected(world);
                move_player(world, run.street.ok_or("No street to go back to")?);
                world.resource_mut::<crate::camera::CameraZoom>().0 = 2.6;
                // Same-day jump to 22:00: a multi-day jump would starve the survivor in one frame.
                world.resource_mut::<Campaign>().game_min = 22.0 * 60.0;
                let mut needs = world.resource_mut::<crate::worldplay::PlayerNeeds>();
                needs.hunger = 85.0;
                needs.thirst = 85.0;
                needs.fatigue = 10.0;
                place_group(
                    world,
                    &[
                        EnemyKind::Walker,
                        EnemyKind::Runner,
                        EnemyKind::Brute,
                        EnemyKind::Walker,
                        EnemyKind::Walker,
                    ],
                    (6.0, 10.0),
                )?;
                run.placed = true;
            }
            {
                let mut game = world.resource_mut::<GameState>();
                if game.hp < 35.0 {
                    game.hp = 80.0;
                }
            }
            if run.frames == 120 {
                return capture(world, run);
            }
        }
        Stage::Siege => {
            if !run.placed {
                // Home, door shut and barricaded, a clean street, and the clock just
                // before the production schedule's 22:30 wave.
                clear_infected(world);
                go_home(world)?;
                let (door_id, _) = crate::outbreak::siege::home_door().ok_or("No shelter door")?;
                {
                    let obstacles = world.resource::<crate::map::Obstacles>().clone();
                    obstacles.doors().set_barricaded(door_id, true);
                    let mut progress = world.resource_mut::<crate::worldplay::ScavengeState>();
                    progress.closed_doors = obstacles.doors().closed_ids();
                    progress.barricaded_doors = obstacles.doors().barricaded_ids();
                }
                world.resource_mut::<OutbreakState>().door_damage = 0.0;
                world.resource_mut::<Campaign>().game_min = 22.5 * 60.0 - 0.2;
                world.resource_mut::<crate::camera::CameraZoom>().0 = 2.2;
                set_clock(world, 20.0);
                run.placed = true;
            }
            let bangers = world
                .resource::<crate::outbreak::siege::SiegeRuntime>()
                .bangers
                .len();
            if bangers > 0 && world.resource::<OutbreakState>().door_damage > 0.0 && run.frames > 60
            {
                return capture(world, run);
            }
            if run.frames == 3000 {
                return Err("No infected reached the shelter door".into());
            }
        }
        Stage::Breach => {
            if !run.placed {
                // One more blow breaks it: the breach itself is production behaviour.
                let barricaded = {
                    let (door_id, _) = crate::outbreak::siege::home_door().ok_or("No door")?;
                    world
                        .resource::<crate::map::Obstacles>()
                        .doors()
                        .is_barricaded(door_id)
                };
                let max = crate::outbreak::siege::shelter_door_max(
                    world.resource::<crate::survival::Shelter>(),
                    barricaded,
                );
                world.resource_mut::<OutbreakState>().door_damage = max - 0.5;
                world.resource_mut::<crate::camera::CameraZoom>().0 = 2.6;
                run.placed = true;
            }
            let outbreak = world.resource::<OutbreakState>();
            if outbreak.breaches > 0
                && outbreak.companions.iter().any(|c| c.infection > 0.0)
                && run.frames > 30
            {
                return capture(world, run);
            }
            if run.frames == 3500 {
                return Err(format!(
                    "No breach bite (breaches {}, infected companions {})",
                    outbreak.breaches,
                    outbreak.companions.len()
                ));
            }
        }
        Stage::ShelterPanel => {
            if !run.placed {
                // Rid of them and back inside, with planks to put the door right.
                clear_infected(world);
                go_home(world)?;
                world
                    .resource_mut::<crate::inventory::Inventory>()
                    .add("plank", 2);
                world
                    .resource_mut::<crate::survival::Shelter>()
                    .stash
                    .add("plank", 3);
                set_clock(world, 60.0);
                world.write_message(crate::ui::OpenPanel(crate::ui::PanelKind::Shelter));
                run.placed = true;
            }
            if run.frames == 45 {
                return capture(world, run);
            }
        }
        Stage::Horde => {
            if !run.placed {
                world.resource_mut::<crate::camera::CameraZoom>().0 = 1.3;
                set_clock(world, 20.0);
                run.placed = true;
            }
            // A horde that comes past the soldiers still holding a position is
            // cut down on the way: gunfire draws another after 45 s.
            if run.frames % 900 == 1 {
                let mut director = world.resource_mut::<OutbreakDirector>();
                director.heat = 30.0;
                director.horde_cd = 0.0;
            }
            {
                let mut game = world.resource_mut::<GameState>();
                if game.hp < 35.0 {
                    game.hp = 80.0;
                }
            }
            if world.resource::<OutbreakState>().hordes == 0 && run.frames > 600 {
                return Err("Horde heat did not draw a horde".into());
            }
            // Capture once the horde has actually closed in around the survivor.
            if world.resource::<OutbreakState>().hordes > 0 && run.frames > 100 {
                let here = player_pos(world).ok_or("No player")?;
                let closing = world
                    .query_filtered::<&Enemy, With<Infected>>()
                    .iter(world)
                    .filter(|e| {
                        e.0.alive()
                            && matches!(e.0.state, SolState::Combat | SolState::Investigate)
                            && e.0.pos.distance(here) < 25.0
                    })
                    .count();
                if closing >= 8 {
                    return capture(world, run);
                }
                if run.frames == 3600 {
                    return Err(format!("The horde never closed in ({closing} within 25 m)"));
                }
            }
        }
        Stage::Turned => {
            if !run.placed {
                world.resource_mut::<OutbreakState>().infection = 99.5;
                world.resource_mut::<OutbreakState>().suppressed_until = 0.0;
                run.placed = true;
            }
            if flow == GameFlow::Playing {
                let turned = world.resource::<OutbreakState>().turned;
                if !turned {
                    // Only the infection may end this run.
                    world.resource_mut::<GameState>().hp = 100.0;
                }
                // Production clock, a minute per frame: the infection crosses 100 %.
                world.resource_mut::<Campaign>().game_min += 1.0;
            }
            if flow == GameFlow::GameOver(Ending::Death) {
                if !world.resource::<OutbreakState>().turned {
                    return Err("Died without turning".into());
                }
                run.frames = run.frames.min(5000);
                if run.boot_step < 40 {
                    run.boot_step += 1;
                } else {
                    return capture(world, run);
                }
            }
        }
        Stage::Done => {}
    }
    Ok(())
}

/// Switches to the stage's picture size and lets the renderer settle before
/// reading it back.
fn capture(world: &mut World, run: &mut Run) -> Result<(), String> {
    let shot = SHOTS
        .iter()
        .position(|(stage, ..)| *stage == run.stage)
        .ok_or("This stage has no picture")?;
    let (_, name, size) = SHOTS[shot];
    run.target = Some(crate::qa::render_target(world, size)?);
    run.pending = Some((shot, 20));
    println!("DTOUTBREAKQA preparing {name}");
    Ok(())
}

fn shoot(world: &mut World, run: &mut Run, shot: usize) -> Result<(), String> {
    let (_, name, size) = SHOTS[shot];
    let (alive, hunting) = counts(world);
    let kinds: HashSet<String> = world
        .query_filtered::<&Enemy, With<Infected>>()
        .iter(world)
        .map(|e| format!("{:?}", e.0.kind))
        .collect();
    for k in kinds {
        if !run.report.kinds_seen.contains(&k) {
            run.report.kinds_seen.push(k);
        }
    }
    let texts: Vec<String> = world
        .query::<(&Text, &InheritedVisibility)>()
        .iter(world)
        .filter(|(t, v)| v.get() && !t.is_empty())
        .map(|(t, _)| t.0.clone())
        .collect();
    let house_infected = run.house.map_or(0, |(id, _)| infected_in(world, id));
    let outbreak = world.resource::<OutbreakState>().clone();
    let house = run
        .house
        .and_then(|(id, _)| outbreak.doors.iter().find(|d| d.id == id));
    let director = world.resource::<OutbreakDirector>();
    run.report.captures.push(Capture {
        stage: name,
        file: format!("{name}.png"),
        size,
        infected_alive: alive,
        infected_hunting: hunting,
        director_target: director.target,
        infection: outbreak.infection,
        bites: outbreak.bites,
        hp: world.resource::<GameState>().hp,
        game_min: world.resource::<Campaign>().game_min,
        hordes: outbreak.hordes,
        door_damage: outbreak.door_damage,
        door_bangers: world
            .resource::<crate::outbreak::siege::SiegeRuntime>()
            .bangers
            .len(),
        breaches: outbreak.breaches,
        house_damage: house.map_or(0.0, |d| d.damage),
        house_broken: house.is_some_and(break_in::DoorDamage::broken),
        house_infected,
        companions_infected: outbreak
            .companions
            .iter()
            .filter(|c| c.infection > 0.0)
            .count(),
        sampled_colors: 0,
        visible_text: texts,
    });
    let index = run.report.captures.len() - 1;
    let target = run.target.clone().ok_or("Missing render target")?;
    world
        .spawn((
            Screenshot::image(target),
            Ticket(index, run.output.join(format!("{name}.png"))),
        ))
        .observe(captured);
    run.waiting = true;
    Ok(())
}

fn captured(event: On<ScreenshotCaptured>, tickets: Query<&Ticket>, mut run: ResMut<Run>) {
    let Ok(ticket) = tickets.get(event.entity) else {
        return;
    };
    let result = (|| -> Result<usize, String> {
        let image = event
            .image
            .clone()
            .try_into_dynamic()
            .map_err(|e| e.to_string())?
            .to_rgba8();
        let colors: HashSet<_> = image
            .pixels()
            .step_by(37)
            .map(|p| [p[0], p[1], p[2]])
            .collect();
        if colors.len() < 8 {
            return Err("Blank screenshot".into());
        }
        image.save(&ticket.1).map_err(|e| e.to_string())?;
        Ok(colors.len())
    })();
    match result {
        Ok(n) => {
            if let Some(c) = run.report.captures.get_mut(ticket.0) {
                c.sampled_colors = n;
            }
            run.captured = true;
        }
        Err(e) => {
            run.report.error = Some(e);
            run.captured = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_is_a_house_to_hide_in_near_the_streets_the_run_stands_on() {
        let data = crate::map::world();
        let obstacles = Obstacles::new(data.clone());
        let soldiers: Vec<Vec2> = data.remnants.iter().map(|site| site.p).collect();
        let street = open_street(data, &obstacles, data.spawn, &soldiers).expect("no street");
        let reach = |p: &Vec2| p.distance(street);
        let nearest = soldiers.iter().map(reach).min_by(f32::total_cmp).unwrap();
        assert!(nearest > 75.0, "{street} is {nearest:.0} m from soldiers");
        for here in [data.spawn, street] {
            let (id, door) =
                house_to_hide_in(data, &obstacles, here, &soldiers).expect("no house to hide in");
            assert_eq!(data.blds[id as usize].kind, "home");
            obstacles.doors().set_open(id, false);
            let spots = spots_before(&obstacles, door);
            assert_eq!(spots.len(), 5, "{id}: {spots:?}");
            assert!(
                door.p.distance(here) < 150.0,
                "{id} is {:.0} m from {here}",
                door.p.distance(here)
            );
        }
    }
}
