//! Cold start with a loading screen whose bar follows the real work.
//!
//! Before this, a phone showed a blank window for the whole city build: the
//! planned Wanhua world was made while the plugins were registered, and every
//! world-dependent `Startup` system ran in the first update, all before the
//! first frame. Now the first frame only draws the loading screen. The world is
//! planned on its own thread ([`crate::map::begin_world_build`]) and reports each
//! phase here. Once it is ready, the original startup schedules run in one frame
//! and the heaviest startup work runs in [`BootStage`]s, one per frame, so the bar
//! moves between them. `Update` and the fixed loop are held back until the last
//! stage; the engine's own `First`, `PreUpdate`, `PostUpdate` and `Last` keep
//! running so the screen can be laid out and drawn.
//!
//! Unit-test apps never add [`BootPlugin`]: there [`stage`] answers `Startup`
//! and everything starts the way it always did.

use std::panic::Location;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Instant;

use bevy::app::{MainScheduleOrder, RunFixedMainLoop};
use bevy::ecs::schedule::{InternedScheduleLabel, ScheduleLabel};
use bevy::prelude::*;

/// Runs in place of `Update` while the game is booting.
#[derive(ScheduleLabel, Clone, Debug, PartialEq, Eq, Hash)]
pub struct BootUpdate;

/// Runs once in the very first update, before the world exists: only things
/// the loading screen needs.
#[derive(ScheduleLabel, Clone, Debug, PartialEq, Eq, Hash)]
pub struct BootStartup;

/// The world-dependent startup work, split so the bar can move between parts.
/// Each runs once, in its own frame, after the original startup schedules.
#[derive(ScheduleLabel, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BootStage {
    /// Painted wall, roof and street textures; the sun; collision.
    Materials,
    /// 龍山寺 and its banyans.
    Temple,
    /// 西門紅樓, 剝皮寮 and 華西街夜市.
    Landmarks,
    /// Wreckage, reclaimed-street flags, stairs, doors, interiors, street lights.
    Streets,
    /// Loot, the shelter's world plan and safe-zone markers.
    World,
    /// The survivor, civilians, liaison, snipers, drones, helicopters and vehicles.
    People,
}

impl BootStage {
    pub const ALL: [BootStage; 6] = [
        BootStage::Materials,
        BootStage::Temple,
        BootStage::Landmarks,
        BootStage::Streets,
        BootStage::World,
        BootStage::People,
    ];
}

/// Present only in the game app. Decides where [`stage`] puts startup work.
#[derive(Resource)]
pub struct BootEnabled;

/// Where a plugin's world-dependent startup system goes: its boot stage in the
/// game, plain `Startup` in unit-test apps that never add [`BootPlugin`].
pub fn stage(app: &App, stage: BootStage) -> InternedScheduleLabel {
    if app.world().contains_resource::<BootEnabled>() {
        stage.intern()
    } else {
        Startup.intern()
    }
}

/// Like [`stage`] for work that used to wait for `PostStartup`.
pub fn post_stage(app: &App, stage: BootStage) -> InternedScheduleLabel {
    if app.world().contains_resource::<BootEnabled>() {
        stage.intern()
    } else {
        PostStartup.intern()
    }
}

/// Where the boot is.
#[derive(Resource, Debug, Default, Clone, PartialEq)]
pub struct Boot {
    /// The original `PreStartup`/`Startup`/`PostStartup` have run.
    pub started: bool,
    /// Stages finished, out of [`BootStage::ALL`].
    pub stages_done: usize,
    /// `Update` runs again: every stage is done.
    pub done: bool,
    /// Milliseconds since launch at which each part finished, for the log and the bar's weights.
    pub marks: Vec<(&'static str, u128)>,
}

/// Run condition: the game has started (`true` in unit-test apps, which have no [`Boot`]).
pub fn started(boot: Option<Res<Boot>>) -> bool {
    boot.is_none_or(|b| b.started)
}

/// Run condition: booting is over and `Update` runs (`true` in unit-test apps).
pub fn done(boot: Option<Res<Boot>>) -> bool {
    boot.is_none_or(|b| b.done)
}

/// What the boot held back. `Main` keeps `MainScheduleOrder`
/// borrowed while it runs, so `Update` and the fixed loop are held by taking
/// their schedules out of [`Schedules`] (a missing schedule is skipped) and put
/// back from inside [`BootUpdate`].
#[derive(Resource)]
struct HeldOrder {
    main: Vec<Schedule>,
    startup: Vec<InternedScheduleLabel>,
}

static LAUNCH: Mutex<Option<Instant>> = Mutex::new(None);

/// Milliseconds since [`mark_launch`] (the start of `run`).
pub fn since_launch_ms() -> u128 {
    LAUNCH
        .lock()
        .ok()
        .and_then(|t| *t)
        .map_or(0, |t| t.elapsed().as_millis())
}

/// Called first thing in the game's `run`, before the world thread starts.
/// Turns on the boot log; unit tests never call it.
pub fn mark_launch() {
    if let Ok(mut launch) = LAUNCH.lock() {
        launch.get_or_insert_with(Instant::now);
    }
    GAME.store(true, Ordering::Release);
}

// ---- the world thread's progress ----------------------------------------------------------------

/// The planning phases of [`crate::map::WorldData::load`] and the district atlas, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum WorldPhase {
    Roads = 0,
    Frontage = 1,
    Blocks = 2,
    Buildings = 3,
    Streets = 4,
    Wreckage = 5,
    Rooms = 6,
    Stairs = 7,
    Districts = 8,
    Done = 9,
}

static WORLD_PHASE: AtomicU32 = AtomicU32::new(0);
/// Progress through the current phase, in thousandths.
static WORLD_PART: AtomicU32 = AtomicU32::new(0);
static WORLD_MARKS: Mutex<Vec<(u32, u128)>> = Mutex::new(Vec::new());
static GAME: AtomicBool = AtomicBool::new(false);

/// The world thread entered `phase`.
pub fn world_phase(phase: WorldPhase) {
    let previous = WORLD_PHASE.swap(phase as u32, Ordering::AcqRel);
    WORLD_PART.store(0, Ordering::Release);
    if GAME.load(Ordering::Acquire)
        && previous != phase as u32
        && let Ok(mut marks) = WORLD_MARKS.lock()
    {
        marks.push((previous, since_launch_ms()));
    }
}

/// `done` of `total` through the current phase.
pub fn world_part(done: usize, total: usize) {
    if let Some(part) = (done.min(total) * 1000).checked_div(total) {
        WORLD_PART.store(part as u32, Ordering::Release);
    }
}

/// The current world phase and the fraction through it.
pub fn world_progress() -> (u32, f32) {
    (
        WORLD_PHASE.load(Ordering::Acquire),
        WORLD_PART.load(Ordering::Acquire) as f32 / 1000.0,
    )
}

/// A world caller ran before the world thread had finished: it waits for the
/// build, which freezes the loading screen. Logged once per call site so the
/// system can be held until the boot is over.
pub fn early_world(at: &'static Location<'static>) {
    if !GAME.load(Ordering::Acquire) || std::thread::current().name() == Some("dt-world") {
        return;
    }
    static SEEN: Mutex<Vec<(&'static str, u32)>> = Mutex::new(Vec::new());
    if let Ok(mut seen) = SEEN.lock()
        && !seen.contains(&(at.file(), at.line()))
    {
        seen.push((at.file(), at.line()));
        println!(
            "DTBOOT early_world caller={}:{} ms={}",
            at.file(),
            at.line(),
            since_launch_ms()
        );
    }
}

// ---- what the loading bar shows -----------------------------------------------------------------

/// One labelled part of the boot, with its share of the bar. Shares were set
/// from timed boots of a debug build on the development laptop (see the
/// `DTBOOT` lines), so the bar moves at the pace of the real work.
pub struct Part {
    pub zh: &'static str,
    pub en: &'static str,
    pub share: f32,
}

/// World phases first, then the startup schedules, then the stages. The
/// streets round the start build behind the title (see `ui::loading`).
pub const PARTS: [Part; 16] = [
    Part {
        zh: "讀取萬華的街道",
        en: "Reading Wanhua's streets",
        share: 0.001,
    },
    Part {
        zh: "排出臨街的房子",
        en: "Lining the streets with houses",
        share: 0.002,
    },
    Part {
        zh: "填滿街廓裡的房子",
        en: "Filling the blocks",
        share: 0.025,
    },
    Part {
        zh: "規劃每一棟樓",
        en: "Planning every building",
        share: 0.004,
    },
    Part {
        zh: "擺上街上的東西和工事",
        en: "Street furniture and barricades",
        share: 0.001,
    },
    Part {
        zh: "散落殘骸和廢車",
        en: "Scattering the wreckage",
        share: 0.021,
    },
    Part {
        zh: "擺好每間房的家具",
        en: "Furnishing the rooms",
        share: 0.51,
    },
    Part {
        zh: "找出每棟樓的樓梯",
        en: "Finding every building's stairs",
        share: 0.05,
    },
    Part {
        zh: "畫出十五個街區",
        en: "Mapping the fifteen districts",
        share: 0.01,
    },
    Part {
        zh: "準備畫面和介面",
        en: "Preparing the screen",
        share: 0.007,
    },
    Part {
        zh: "畫牆面、屋頂和路面",
        en: "Painting walls, roofs and roads",
        share: 0.129,
    },
    Part {
        zh: "蓋龍山寺",
        en: "Raising Longshan Temple",
        share: 0.006,
    },
    Part {
        zh: "蓋紅樓、剝皮寮和華西街",
        en: "The Red House, Bopiliao and Huaxi Street",
        share: 0.069,
    },
    Part {
        zh: "殘骸、路障和室內",
        en: "Wreckage, barricades and rooms",
        share: 0.058,
    },
    Part {
        zh: "藏好物資",
        en: "Hiding the supplies",
        share: 0.069,
    },
    Part {
        zh: "街上的人和車",
        en: "People and vehicles on the street",
        share: 0.038,
    },
];

/// Waiting for the chunks the survivor can see, built and on screen.
pub const STREETS_ZH: &str = "載入你周圍的街區";
pub const STREETS_EN: &str = "Loading the streets around you";

/// Which part of [`PARTS`] is running and how far the whole bar is, `0..=1`.
/// `None` once every part is done.
pub fn boot_progress(boot: &Boot) -> (Option<usize>, f32) {
    let world_parts = WorldPhase::Done as usize;
    let (index, part) = if !crate::map::world_ready() {
        let (phase, part) = world_progress();
        ((phase as usize).min(world_parts - 1), part)
    } else if !boot.started {
        (world_parts, 0.0)
    } else if boot.stages_done < BootStage::ALL.len() {
        (world_parts + 1 + boot.stages_done, 0.0)
    } else {
        return (None, 1.0);
    };
    let before: f32 = PARTS[..index].iter().map(|p| p.share).sum();
    (Some(index), before + PARTS[index].share * part)
}

// ---- the plugin ---------------------------------------------------------------------------------

pub struct BootPlugin;

impl Plugin for BootPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(BootEnabled)
            .init_resource::<Boot>()
            .init_schedule(BootUpdate)
            .init_schedule(BootStartup)
            .add_systems(BootStartup, hold_update)
            .add_systems(BootUpdate, drive);
        for stage in BootStage::ALL {
            app.init_schedule(stage);
        }
    }

    /// Every plugin has inserted its schedules by now: hold back `Update`, the
    /// fixed loop and the original startup schedules until the world is ready.
    fn cleanup(&self, app: &mut App) {
        let mut order = app.world_mut().resource_mut::<MainScheduleOrder>();
        let held = HeldOrder {
            main: Vec::new(),
            startup: order
                .startup_labels
                .iter()
                .copied()
                .filter(|label| {
                    [PreStartup.intern(), Startup.intern(), PostStartup.intern()].contains(label)
                })
                .collect(),
        };
        order.insert_before(PostUpdate, BootUpdate);
        order
            .startup_labels
            .retain(|label| !held.startup.contains(label));
        order.startup_labels.push(BootStartup.intern());
        app.insert_resource(held);
    }
}

/// Take `Update` and the fixed loop out before the first frame, after every
/// plugin (and its `cleanup`) has added its systems.
fn hold_update(world: &mut World) {
    let main: Vec<Schedule> = {
        let mut schedules = world.resource_mut::<Schedules>();
        [Update.intern(), RunFixedMainLoop.intern()]
            .into_iter()
            .filter_map(|label| schedules.remove(label))
            .collect()
    };
    world.resource_mut::<HeldOrder>().main = main;
}

/// One step of the boot per frame, after the world thread is done.
fn drive(world: &mut World) {
    if world.resource::<Boot>().done || !crate::map::world_ready() {
        return;
    }
    let now = since_launch_ms();
    if !world.resource::<Boot>().started {
        if let Ok(marks) = WORLD_MARKS.lock() {
            for (phase, ms) in marks.iter() {
                println!("DTBOOT world_phase={phase} ms={ms}");
            }
        }
        println!("DTBOOT world_ready ms={now}");
        let labels = world.resource::<HeldOrder>().startup.clone();
        for label in labels {
            let _ = world.try_run_schedule(label);
        }
        let mut boot = world.resource_mut::<Boot>();
        boot.started = true;
        boot.marks.push(("startup", since_launch_ms()));
        println!("DTBOOT startup ms={}", since_launch_ms());
        return;
    }
    let index = world.resource::<Boot>().stages_done;
    if let Some(stage) = BootStage::ALL.get(index).copied() {
        let _ = world.try_run_schedule(stage);
        let ms = since_launch_ms();
        let mut boot = world.resource_mut::<Boot>();
        boot.stages_done += 1;
        boot.marks.push((stage_name(stage), ms));
        println!("DTBOOT stage={} ms={ms}", stage_name(stage));
        return;
    }
    let main = std::mem::take(&mut world.resource_mut::<HeldOrder>().main);
    let mut schedules = world.resource_mut::<Schedules>();
    for schedule in main {
        schedules.insert(schedule);
    }
    world.resource_mut::<Boot>().done = true;
    println!("DTBOOT done ms={}", since_launch_ms());
}

fn stage_name(stage: BootStage) -> &'static str {
    match stage {
        BootStage::Materials => "materials",
        BootStage::Temple => "temple",
        BootStage::Landmarks => "landmarks",
        BootStage::Streets => "streets",
        BootStage::World => "world",
        BootStage::People => "people",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_parts_fill_the_bar_once() {
        let total: f32 = PARTS.iter().map(|p| p.share).sum::<f32>();
        assert!((total - 1.0).abs() < 1e-4, "shares add up to {total}");
        assert_eq!(
            PARTS.len(),
            WorldPhase::Done as usize + 1 + BootStage::ALL.len()
        );
    }

    #[test]
    fn test_apps_keep_plain_startup() {
        let app = App::new();
        assert_eq!(stage(&app, BootStage::Temple), Startup.intern());
        assert_eq!(post_stage(&app, BootStage::Temple), PostStartup.intern());
        let mut app = App::new();
        app.insert_resource(BootEnabled);
        assert_eq!(stage(&app, BootStage::Temple), BootStage::Temple.intern());
    }
}
