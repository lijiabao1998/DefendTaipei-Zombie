//! Defend Taipei: Zombie — shared native foundation.
//!
//! All gameplay lives in this crate so the desktop binary (`src/main.rs`) and the
//! Android `cdylib` (`mobile/`) run exactly the same code.

use bevy::{prelude::*, window::WindowMode};

mod audio;
#[cfg(not(target_os = "android"))]
mod audio_qa;
pub mod boot;
mod camera;
pub mod chunk;
mod city;
pub mod combat;
pub mod device;
pub mod dialogue;
pub mod doors;
mod endings;
pub mod game_flow;
mod geom;
pub mod heli;
mod hud;
mod human;
pub mod i18n;
pub mod input;
pub mod inventory;
pub mod japan;
pub mod map;
#[cfg(not(target_os = "android"))]
mod model_qa;
pub mod net;
pub mod npu;
pub mod outbreak;
#[cfg(not(target_os = "android"))]
mod outbreak_qa;
mod perf;
pub mod performance;
mod player;
#[cfg(not(target_os = "android"))]
mod qa;
#[cfg(not(target_os = "android"))]
mod qa_backdrops;
pub mod reclaim_street;
pub mod remnant;
pub mod rescue;
pub mod roles;
pub mod save;
pub mod sectors;
pub mod settings;
pub mod sniper;
mod story;
pub mod survival;
mod touch;
pub mod ui;
pub mod upstairs;
pub mod vehicles;
pub mod war;
pub mod world_lore;
#[cfg(not(target_os = "android"))]
mod world_qa;
pub mod worldmap;
pub mod worldplay;

/// Builds and runs the game. Called by the desktop `main` and by the Android entry point.
pub fn run() {
    // Capture the thread that will drive the event loop before Bevy's worker
    // pools exist; the Android Performance Hint session is created for it.
    device::init_android_frame_thread();
    #[cfg(not(target_os = "android"))]
    if std::env::args().any(|arg| arg == "--model-qa") {
        model_qa::run();
        return;
    }
    #[cfg(not(target_os = "android"))]
    if std::env::args().any(|arg| arg == "--audio-qa") {
        audio_qa::run();
        return;
    }
    // Early marker for CI / logcat grepping (before window / GPU init).
    println!("DTPERF boot starting");
    println!(
        "DTWORLD id={} revision={} save_schema={} infected_ai=false",
        world_lore::WORLD_ID,
        world_lore::WORLD_REVISION,
        world_lore::SAVE_VERSION
    );
    boot::mark_launch();
    map::begin_world_build();

    let window = Window {
        title: "保衛台北：屍城 / Defend Taipei: Zombie".into(),
        // Phones run fullscreen; desktop opens a resizable landscape window you can
        // drag into a portrait shape to test the phone layout.
        mode: if cfg!(target_os = "android") {
            WindowMode::BorderlessFullscreen(MonitorSelection::Primary)
        } else {
            WindowMode::Windowed
        },
        resolution: (1280, 720).into(),
        resizable: true,
        ..default()
    };

    #[cfg(not(target_os = "android"))]
    let qa_mode = std::env::args().any(|arg| arg == "--qa");
    #[cfg(target_os = "android")]
    let qa_mode = false;
    let plugins = DefaultPlugins
        .set(WindowPlugin {
            primary_window: Some(window),
            exit_condition: if qa_mode {
                bevy::window::ExitCondition::DontExit
            } else {
                bevy::window::ExitCondition::OnAllClosed
            },
            ..default()
        })
        // The crate lives in `game/`; audio and the UI font live in the repo-root `assets/`.
        // `cargo run` sets CARGO_MANIFEST_DIR to `game/`. Android ignores this and
        // reads the APK asset root. Override with BEVY_ASSET_ROOT when launching
        // the binary directly.
        .set(bevy::asset::AssetPlugin {
            file_path: "../assets".to_string(),
            ..default()
        });
    #[cfg(not(target_os = "android"))]
    let plugins = if qa_mode {
        plugins.disable::<bevy::winit::WinitPlugin>()
    } else {
        plugins
    };
    let mut app = App::new();
    app.add_plugins(plugins)
        .add_plugins(boot::BootPlugin)
        .insert_resource(ClearColor(Color::srgb(0.08, 0.075, 0.07)))
        .insert_resource(GlobalAmbientLight {
            color: Color::srgb(0.81, 0.89, 1.0),
            brightness: 600.0,
            ..default()
        })
        .add_plugins((
            map::MapPlugin,
            human::HumanPlugin,
            player::PlayerPlugin,
            camera::CameraPlugin,
            i18n::I18nPlugin,
            input::InputPlugin,
            touch::TouchPlugin,
            combat::CombatPlugin,
        ))
        .add_plugins((
            settings::SettingsPlugin,
            device::DevicePlugin,
            performance::PerformancePlugin,
            game_flow::GameFlowPlugin,
            audio::AudioPlugin,
            hud::HudPlugin,
            ui::FlowUiPlugin,
            chunk::ChunkPlugin,
            perf::PerfPlugin,
            survival::ShelterPlugin,
            worldplay::WorldPlayPlugin,
            save::SavePlugin,
            doors::DoorPlugin,
            worldmap::WorldMapPlugin,
            map::atmosphere::AtmospherePlugin,
        ))
        .add_plugins((vehicles::VehiclePlugin, combat::armor::ArmorPlugin))
        .add_plugins((
            sectors::SectorPlugin,
            dialogue::DialoguePlugin,
            remnant::RemnantPlugin,
            japan::JapanPlugin,
            map::wreckage::WreckagePlugin,
            reclaim_street::ReclaimStreetPlugin,
            upstairs::UpstairsPlugin,
            rescue::RescuePlugin,
            war::WarPlugin,
            sniper::SniperPlugin,
            heli::HeliPlugin,
            npu::NpuPlugin,
            world_lore::WorldLorePlugin,
            outbreak::OutbreakPlugin,
        ))
        .add_plugins((
            map::temple::TemplePlugin,
            map::landmarks::LandmarkPlugin,
            map::huaxi::HuaxiPlugin,
            map::taipei_paving::TaipeiPavingPlugin,
            map::taipei_streetscape::TaipeiStreetscapePlugin,
            net::NetPlugin,
            endings::EndingsPlugin,
        ));
    #[cfg(not(target_os = "android"))]
    if qa_mode {
        app.add_plugins(bevy::app::ScheduleRunnerPlugin::run_loop(
            std::time::Duration::from_millis(16),
        ));
        // The inherited capture suites predate the infected; keep their scenes
        // comparable. The outbreak QA turns the director back on itself.
        app.world_mut()
            .resource_mut::<outbreak::OutbreakDirector>()
            .enabled = false;
        if std::env::var_os("DEFEND_TAIPEI_ZOMBIE_QA_BACKDROPS").is_some() {
            app.add_plugins(qa_backdrops::BackdropPlugin);
        } else if std::env::var_os("DEFEND_TAIPEI_ZOMBIE_OUTBREAK_QA")
            .is_some_and(|value| value == "1")
        {
            app.add_plugins(outbreak_qa::OutbreakQaPlugin);
        } else if std::env::var_os("DEFEND_TAIPEI_ZOMBIE_WORLD_QA")
            .is_some_and(|value| value == "1")
        {
            app.add_plugins(world_qa::WorldQaPlugin);
        } else {
            app.add_plugins(qa::QaPlugin);
        }
    }
    let exit = app.run();
    #[cfg(not(target_os = "android"))]
    if qa_mode && exit.is_error() {
        std::process::exit(1);
    }
    #[cfg(target_os = "android")]
    let _ = exit;
}
