//! Wave 3 outbreak evidence from the real game and renderer.
//!
//! The run starts a production campaign (title → briefing → prologue → play)
//! with the population director switched on. Fixture inputs are limited to the
//! clock, a few infected placed beside the survivor so the camera can see them
//! up close, horde heat, the survivor's health floor while being attacked, and
//! the infection level for the final turning. Every bite, scream, horde,
//! notice, save and ending comes from production systems.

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
    outbreak::{self, Infected, OutbreakDirector, OutbreakState},
    player::Player,
    ui::{TitleAction, TitleMenu, TitlePage},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Stage {
    Boot,
    CloseUp,
    Bitten,
    Director,
    Night,
    Horde,
    Siege,
    Breach,
    ShelterPanel,
    Turned,
    Done,
}

const SHOTS: [(Stage, &str, [u32; 2]); 9] = [
    (Stage::CloseUp, "infected-day", [1280, 720]),
    (Stage::Bitten, "bitten-hud", [390, 844]),
    (Stage::Director, "director-street", [1280, 720]),
    (Stage::Horde, "horde", [800, 360]),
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
            pending: None,
            report: Report {
                scope: "outbreak_wave3",
                fixtures: [
                    "Infected placed 5–10 m from the survivor for close-ups; the survivor is moved onto open street 60–110 m from the shelter for the director, night and horde scenes",
                    "Survivor health is restored every frame and infection held at 50 % or less while the crowd attacks, so the run reaches the turning stage (bites, infection and saves are still real)",
                    "Clock jumps to 22:00 the same day for the night scene (needs refilled); horde heat and the horde cooldown are set directly; for the siege the survivor is placed home with the door barricaded and the clock just before 22:30, then the door is set one blow from breaking",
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
        Stage::Horde => Stage::Night,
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

/// Moves the survivor onto open street 60–110 m from the shelter, where the
/// director is allowed to fill the neighbourhood and no militia patrol camps on top of the horde.
fn step_outside(world: &mut World) -> Result<(), String> {
    let here = player_pos(world).ok_or("No player")?;
    let home = world
        .resource::<crate::survival::Shelter>()
        .home
        .map(Vec2::from_array)
        .unwrap_or(here);
    let militia: Vec<Vec2> = world
        .query_filtered::<&crate::combat::Enemy, Without<Infected>>()
        .iter(world)
        .filter(|e| e.0.alive())
        .map(|e| e.0.pos)
        .collect();
    let min_militia = |p: Vec2| {
        militia
            .iter()
            .map(|m| m.distance_squared(p))
            .min_by(f32::total_cmp)
            .unwrap_or(f32::MAX)
    };
    let spot = {
        let obstacles = world.resource::<crate::map::Obstacles>();
        let data = crate::map::world();
        let wide_points: Vec<Vec2> = data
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
            .collect();
        wide_points
            .iter()
            .copied()
            .filter(|p| {
                (60.0..110.0).contains(&p.distance(home))
                    && !obstacles.blocked(*p, 2.5)
                    && min_militia(*p) >= 55.0 * 55.0
            })
            .max_by(|a, b| min_militia(*a).total_cmp(&min_militia(*b)))
            .or_else(|| {
                wide_points
                    .iter()
                    .copied()
                    .filter(|p| {
                        (60.0..110.0).contains(&p.distance(home)) && !obstacles.blocked(*p, 2.0)
                    })
                    .max_by(|a, b| min_militia(*a).total_cmp(&min_militia(*b)))
            })
            .or_else(|| {
                data.roads
                    .iter()
                    .flat_map(|road| road.p.iter().copied())
                    .filter(|p| {
                        (60.0..110.0).contains(&p.distance(home)) && !obstacles.blocked(*p, 1.0)
                    })
                    .min_by(|a, b| a.distance(home).total_cmp(&b.distance(home)))
            })
    }
    .ok_or("No open street near the shelter")?;
    for mut t in world
        .query_filtered::<&mut Transform, With<Player>>()
        .iter_mut(world)
    {
        t.translation.x = spot.x;
        t.translation.z = spot.y;
    }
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
    if world
        .get_resource::<crate::ui::loading::LoadingScreen>()
        .is_some_and(crate::ui::loading::LoadingScreen::visible)
    {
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
                    for mut t in world
                        .query_filtered::<&mut Transform, With<Player>>()
                        .iter_mut(world)
                    {
                        t.translation.x = street.x;
                        t.translation.z = street.y;
                    }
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
                return capture(world, run, 0);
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
                return capture(world, run, 1);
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
                let fixture: Vec<Entity> = world
                    .query_filtered::<Entity, With<Infected>>()
                    .iter(world)
                    .collect();
                for e in fixture {
                    world.despawn(e);
                }
                step_outside(world)?;
                world.resource_mut::<crate::camera::CameraZoom>().0 = 1.3;
                run.placed = true;
            }
            let director = world.resource::<OutbreakDirector>();
            let (alive, target) = (director.alive, director.target);
            if run.frames > 300 && target > 0 && alive * 10 >= target * 8 {
                return capture(world, run, 2);
            }
            if run.frames == 3000 {
                return Err(format!("Director reached {alive} of {target}"));
            }
        }
        Stage::Night => {
            if !run.placed {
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
                return capture(world, run, 4);
            }
        }
        Stage::Siege => {
            if !run.placed {
                // Home, door shut and barricaded, a clean street, and the clock just
                // before the production schedule's 22:30 wave.
                let stray: Vec<Entity> = world
                    .query_filtered::<Entity, With<Infected>>()
                    .iter(world)
                    .collect();
                for e in stray {
                    world.despawn(e);
                }
                let home = world
                    .resource::<crate::survival::Shelter>()
                    .home
                    .map(Vec2::from_array)
                    .ok_or("Shelter has no home")?;
                for mut t in world
                    .query_filtered::<&mut Transform, With<Player>>()
                    .iter_mut(world)
                {
                    t.translation.x = home.x;
                    t.translation.z = home.y;
                }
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
                world.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f64(
                    1.0 / 20.0,
                )));
                run.placed = true;
            }
            let bangers = world
                .resource::<crate::outbreak::siege::SiegeRuntime>()
                .bangers
                .len();
            if bangers > 0 && world.resource::<OutbreakState>().door_damage > 0.0 && run.frames > 60
            {
                return capture(world, run, 5);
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
                return capture(world, run, 6);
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
                world.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f64(
                    1.0 / 60.0,
                )));
                world.write_message(crate::ui::OpenPanel(crate::ui::PanelKind::Shelter));
                run.placed = true;
            }
            if run.frames == 45 {
                return capture(world, run, 7);
            }
        }
        Stage::Horde => {
            if !run.placed {
                world.resource_mut::<crate::camera::CameraZoom>().0 = 1.3;
                let mut director = world.resource_mut::<OutbreakDirector>();
                director.heat = 30.0;
                director.horde_cd = 0.0;
                run.placed = true;
            }
            {
                let mut game = world.resource_mut::<GameState>();
                if game.hp < 35.0 {
                    game.hp = 80.0;
                }
            }
            if world.resource::<OutbreakState>().hordes == 0 && run.frames > 2000 {
                return Err("Horde heat did not draw a horde".into());
            }
            // Capture once the horde has actually closed in around the survivor.
            if world.resource::<OutbreakState>().hordes > 0 && run.frames > 300 {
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
                    return capture(world, run, 3);
                }
                if run.frames == 3500 {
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
                    return capture(world, run, 8);
                }
            }
        }
        Stage::Done => {}
    }
    Ok(())
}

/// Switches to the capture's size and lets the renderer settle before reading it back.
fn capture(world: &mut World, run: &mut Run, shot: usize) -> Result<(), String> {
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
    let outbreak = world.resource::<OutbreakState>().clone();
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
