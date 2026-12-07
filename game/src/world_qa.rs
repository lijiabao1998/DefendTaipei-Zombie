//! Bounded second-wave narrative evidence from the real game and renderer.
//! Only viewport, language, time and the final fourteen-district checkpoint are
//! controlled fixtures. Production actions/dispatchers generate every notice,
//! journal row, save, Continue and ending; QA never inserts expected UI copy.

use std::{
    collections::HashSet,
    fs,
    path::PathBuf,
    time::{Duration, Instant},
};

use bevy::{
    app::AppExit,
    prelude::*,
    render::{
        renderer::RenderAdapterInfo,
        view::screenshot::{Screenshot, ScreenshotCaptured},
    },
    time::TimeUpdateStrategy,
};
use serde::Serialize;

use crate::{
    game_flow::{Campaign, Ending, GameFlow, RestartGame, SkipPrologue},
    i18n::Language,
    save::{SaveAndMenu, SaveStatus},
    ui::{OpenPanel, PanelKind, TitleAction, TitleMenu, TitlePage},
    world_lore::{self, Faction},
};

const LEGACY: &[u8] = include_bytes!("../tests/fixtures/wave6-android-save.json");
const KINDS: [&str; 11] = [
    "home",
    "about",
    "briefing",
    "prologue",
    "prologue-wide",
    "prologue-small",
    "radio",
    "journal",
    "saved-title",
    "continued",
    "ending",
];
const SIZES: [[u32; 2]; 11] = [
    [320, 640],
    [800, 360],
    [320, 640],
    [390, 844],
    [800, 360],
    [320, 568],
    [390, 844],
    [1280, 720],
    [320, 640],
    [390, 844],
    [800, 360],
];
const CAPTURE_COUNT: usize = KINDS.len() * 2;
/// A capture taken while a software renderer is still compiling pipelines comes
/// back as the bare clear colour. Wait another settle interval and capture again;
/// a stage that is still blank after this many retries fails.
const BLANK_RETRIES: u32 = 20;
const RETIRED: [&str; 9] = [
    "解放軍",
    "共軍",
    "國軍",
    "自衛隊",
    "佔領軍",
    "USS Gerald",
    "JSDF",
    "Republic of China",
    "PLA ",
];

#[derive(Serialize, Clone)]
struct TextEvidence {
    text: String,
    node_size: [f32; 2],
    layout_size: [f32; 2],
    center: [f32; 2],
    glyphs: usize,
    glyph_bounds: Option<[f32; 4]>,
    clip_rect: Option<[f32; 4]>,
}

fn text_evidence(
    text: &Text,
    node: &ComputedNode,
    layout: &bevy::text::TextLayoutInfo,
    transform: &UiGlobalTransform,
    clip: Option<&bevy::ui::CalculatedClip>,
    size: [u32; 2],
) -> Result<TextEvidence, String> {
    // Match Bevy's UI glyph extraction: the content-box origin is relative to
    // the node centre and each positioned glyph locates the atlas quad centre.
    let mut glyph_min = Vec2::splat(f32::INFINITY);
    let mut glyph_max = Vec2::splat(f32::NEG_INFINITY);
    for glyph in &layout.glyphs {
        let half = glyph.atlas_info.rect.size() * 0.5;
        for corner in [
            Vec2::new(-half.x, -half.y),
            Vec2::new(half.x, -half.y),
            half,
            Vec2::new(-half.x, half.y),
        ] {
            let point = transform
                .affine()
                .transform_point2(node.content_box().min + glyph.position + corner);
            glyph_min = glyph_min.min(point);
            glyph_max = glyph_max.max(point);
        }
    }
    let mut clip_min = Vec2::ZERO;
    let mut clip_max = Vec2::new(size[0] as f32, size[1] as f32);
    match clip {
        Some(bevy::ui::CalculatedClip::FullyClipped) => clip_max = clip_min,
        Some(bevy::ui::CalculatedClip::Rects(regions)) => {
            for region in regions {
                let inverse = region.world_to_clip_local.inverse();
                // These production screens use axis-aligned UI. Refuse an
                // unsupported transform instead of overstating visible ink.
                if inverse.matrix2.x_axis.y.abs() > 0.0001
                    || inverse.matrix2.y_axis.x.abs() > 0.0001
                {
                    return Err("World text clipping requires an axis-aligned UI transform".into());
                }
                // Keep axes separate so an unbounded overflow axis does not
                // introduce NaN through 0 * infinity in a full matrix product.
                let x0 = inverse.matrix2.x_axis.x * region.rect.min.x + inverse.translation.x;
                let x1 = inverse.matrix2.x_axis.x * region.rect.max.x + inverse.translation.x;
                let y0 = inverse.matrix2.y_axis.y * region.rect.min.y + inverse.translation.y;
                let y1 = inverse.matrix2.y_axis.y * region.rect.max.y + inverse.translation.y;
                clip_min = clip_min.max(Vec2::new(x0.min(x1), y0.min(y1)));
                clip_max = clip_max.min(Vec2::new(x0.max(x1), y0.max(y1)));
            }
        }
        None => {}
    }
    clip_max = clip_max.max(clip_min);
    Ok(TextEvidence {
        text: text.0.clone(),
        node_size: node.size().to_array(),
        layout_size: layout.size.to_array(),
        center: transform.affine().translation.to_array(),
        glyphs: layout.glyphs.len(),
        glyph_bounds: (!layout.glyphs.is_empty()).then_some([
            glyph_min.x,
            glyph_min.y,
            glyph_max.x,
            glyph_max.y,
        ]),
        clip_rect: Some([clip_min.x, clip_min.y, clip_max.x, clip_max.y]),
    })
}

#[derive(Serialize, Clone)]
struct BroadcastEvidence {
    id: String,
    station: String,
    text: String,
    language: &'static str,
}

#[derive(Resource, Default)]
struct Broadcasts(Vec<BroadcastEvidence>);

#[derive(Serialize, Clone)]
struct Observation {
    stage: String,
    language: &'static str,
    size: [u32; 2],
    flow: String,
    visible_text: Vec<String>,
    text_layout: Vec<TextEvidence>,
    fired: Vec<String>,
    broadcasts: Vec<BroadcastEvidence>,
    human_actor_factions: Vec<(String, usize)>,
    legacy_preserved: bool,
    save_identity_verified: bool,
    save_file: Option<String>,
    continue_available: bool,
    sampled_colors: usize,
    file: String,
}

#[derive(Serialize)]
struct Report {
    success: bool,
    scope: &'static str,
    build_revision: &'static str,
    world_id: &'static str,
    world_revision: u32,
    save_version: u32,
    expected_captures: usize,
    renderer: String,
    captures: Vec<Observation>,
    fixtures: [&'static str; 3],
    error: Option<String>,
}

#[derive(Resource)]
struct Run {
    output: PathBuf,
    save_dir: PathBuf,
    stage: usize,
    entered: bool,
    phase: bool,
    frames: u32,
    stable: u32,
    target: Option<Handle<Image>>,
    waiting: bool,
    captured: bool,
    blank_retries: u32,
    checkpoint: Option<Campaign>,
    started: Instant,
    finished: bool,
    report: Report,
}

#[derive(Component)]
struct Ticket(Observation, PathBuf);

pub struct WorldQaPlugin;

impl Plugin for WorldQaPlugin {
    fn build(&self, app: &mut App) {
        let output = std::env::var_os("DEFEND_TAIPEI_ZOMBIE_QA_OUT")
            .map_or_else(|| PathBuf::from("qa-artifacts"), PathBuf::from);
        let save_dir = PathBuf::from(
            std::env::var_os("DEFEND_TAIPEI_ZOMBIE_SAVE_DIR")
                .expect("World QA requires an explicit disposable save directory"),
        );
        assert!(
            save_dir.starts_with(&output),
            "World QA saves must be inside its disposable output directory"
        );
        let settings_dir = PathBuf::from(
            std::env::var_os("DEFEND_TAIPEI_ZOMBIE_SETTINGS_DIR")
                .expect("World QA requires an explicit disposable settings directory"),
        );
        assert!(
            settings_dir.starts_with(&output),
            "World QA settings must be inside its disposable output directory"
        );
        fs::create_dir_all(&save_dir).expect("create world QA directory");
        fs::create_dir_all(output.join("checkpoints"))
            .expect("create world QA checkpoint directory");
        assert!(
            !save_dir.join(world_lore::SAVE_NAME).exists(),
            "World QA must start in a fresh output directory, never replace an existing campaign"
        );
        let legacy = save_dir.join(world_lore::LEGACY_SAVE_NAME);
        if legacy.exists() {
            assert_eq!(
                fs::read(&legacy).expect("read prior QA legacy file"),
                LEGACY,
                "refuse to overwrite an unrelated legacy file"
            );
        } else {
            fs::write(&legacy, LEGACY).expect("install explicit legacy preservation fixture");
        }
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f64(1.0 / 60.0)))
            .init_resource::<Broadcasts>()
            .insert_resource(Run {
                output, save_dir, stage: 0, entered: false, phase: false, frames: 0, stable: 0,
                target: None, waiting: false, captured: false, blank_retries: 0, checkpoint: None,
                started: Instant::now(), finished: false,
                report: Report {
                    success: false, scope: "world_wave2", build_revision: option_env!("DTP_BUILD_REVISION").unwrap_or("unknown"),
                    world_id: world_lore::WORLD_ID, world_revision: world_lore::WORLD_REVISION,
                    save_version: world_lore::SAVE_VERSION, expected_captures: CAPTURE_COUNT, renderer: String::new(),
                    captures: Vec::new(), error: None,
                    fixtures: ["Original first-wave save is a preservation/rejection fixture, never loaded into this world", "Only prologue/game clock is advanced; notices and journal rows come from production dispatch", "Ending presentation uses fourteen connected districts plus the real final DistrictReclaimed message; combat completion is covered separately"],
                },
            })
            .add_systems(PostUpdate, observe_broadcasts)
            .add_systems(
                Last,
                drive
                    .after(crate::save::service_requests)
                    .run_if(crate::boot::done),
            );
    }
}

fn observe_broadcasts(
    mut messages: MessageReader<crate::story::StoryBroadcast>,
    language: Res<Language>,
    mut observed: ResMut<Broadcasts>,
) {
    for message in messages.read() {
        observed.0.push(BroadcastEvidence {
            id: message.id.into(),
            station: message.station.into(),
            text: message.text.into(),
            language: if *language == Language::ZhTw {
                "zh-TW"
            } else {
                "en"
            },
        });
    }
}

fn finish(world: &mut World, run: &mut Run) {
    run.finished = true;
    run.report.success = run.report.error.is_none() && run.report.captures.len() == CAPTURE_COUNT;
    let result = serde_json::to_vec_pretty(&run.report)
        .map_err(|e| e.to_string())
        .and_then(|bytes| {
            fs::write(run.output.join("world-qa-report.json"), bytes).map_err(|e| e.to_string())
        });
    if let Err(error) = result {
        run.report.success = false;
        eprintln!("DTWORLDQA report: {error}");
    }
    println!(
        "DTWORLDQA success={} captures={} error={:?}",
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
        if run.report.error.is_some() {
            finish(world, &mut run);
        } else if let Err(error) = step(world, &mut run) {
            run.report.error = Some(error);
            finish(world, &mut run);
        }
    }
    world.insert_resource(run);
}

fn step(world: &mut World, run: &mut Run) -> Result<(), String> {
    if run.started.elapsed() > Duration::from_secs(900) {
        return Err("World narrative QA exceeded 900 seconds".into());
    }
    if run.captured {
        run.stage += 1;
        run.captured = false;
        run.waiting = false;
        run.entered = false;
        run.blank_retries = 0;
        if run.stage == CAPTURE_COUNT {
            finish(world, run);
            return Ok(());
        }
    }
    if run.waiting {
        return Ok(());
    }
    if run.report.renderer.is_empty() {
        let Some(adapter) = world.get_resource::<RenderAdapterInfo>() else {
            return Ok(());
        };
        run.report.renderer = format!(
            "{} ({:?}, {:?})",
            adapter.name, adapter.backend, adapter.device_type
        );
    }
    let kind = run.stage % KINDS.len();
    let lang = if run.stage < KINDS.len() {
        Language::ZhTw
    } else {
        Language::En
    };
    let language = if lang == Language::ZhTw {
        "zh-TW"
    } else {
        "en"
    };
    let radio_line = crate::story::TIMELINE
        .iter()
        .find(|line| line.radio)
        .ok_or("No real radio timeline line")?;
    let size = SIZES[kind];
    if !run.entered {
        run.target = Some(crate::qa::render_target(world, size)?);
        if *world.resource::<Language>() != lang {
            world.insert_resource(lang);
        }
        run.frames = 0;
        run.stable = 0;
        run.phase = false;
        match kind {
            0 if run.stage > 0 => {
                world.write_message(RestartGame);
            }
            0 => {}
            1 => {
                world.write_message(TitleAction::About);
            }
            2 => {
                world.write_message(TitleAction::Back);
            }
            3 => {
                world.write_message(TitleAction::Depart);
            }
            4 | 5 => {}
            6 => {
                world.write_message(SkipPrologue);
            }
            7 => {
                world.write_message(OpenPanel(PanelKind::Journal));
            }
            8 => {
                world.write_message(OpenPanel(PanelKind::Close));
                world.resource_mut::<crate::ui::PauseOpen>().0 = true;
                run.checkpoint = Some(world.resource::<Campaign>().clone());
                world.write_message(SaveAndMenu);
            }
            9 => {
                world.write_message(TitleAction::Continue);
            }
            10 => {
                world.write_message(OpenPanel(PanelKind::Close));
                world.resource_mut::<crate::ui::PauseOpen>().0 = false;
                world.resource_mut::<Campaign>().reclaimed = crate::story::WANHUA_DISTRICTS[..14]
                    .iter()
                    .map(|s| (*s).into())
                    .collect();
                world.write_message(crate::story::DistrictReclaimed {
                    name: crate::story::WANHUA_DISTRICTS[14].into(),
                });
            }
            _ => unreachable!(),
        }
        run.entered = true;
        println!(
            "DTWORLDQA entering {}-{}",
            if lang == Language::ZhTw { "zh" } else { "en" },
            KINDS[kind]
        );
    }
    if world
        .get_resource::<crate::ui::loading::LoadingScreen>()
        .is_some_and(crate::ui::loading::LoadingScreen::visible)
    {
        return Ok(());
    }
    run.frames += 1;
    if run.frames > 1800 {
        return Err(format!("World stage {kind} did not settle"));
    }
    let flow = world.resource::<State<GameFlow>>().get().clone();
    if !run.phase {
        match kind {
            2 if flow == GameFlow::Title
                && world.resource::<TitleMenu>().page == TitlePage::Home =>
            {
                world.write_message(TitleAction::NewGame);
            }
            2 if flow == GameFlow::Title
                && world.resource::<TitleMenu>().page == TitlePage::Survivor =>
            {
                world.write_message(TitleAction::Next);
                run.phase = true;
            }
            3 if flow == GameFlow::Prologue => {
                world.resource_mut::<Campaign>().prologue_t = 40.0;
                run.phase = true;
            }
            6 if flow == GameFlow::Playing => {
                world.resource_mut::<Campaign>().game_min = radio_line.minute as f32 - 0.01;
                run.phase = true;
            }
            _ => {}
        }
    }
    let correct_flow = match kind {
        0 | 8 => flow == GameFlow::Title && world.resource::<TitleMenu>().page == TitlePage::Home,
        1 => flow == GameFlow::Title && world.resource::<TitleMenu>().page == TitlePage::About,
        2 => flow == GameFlow::Title && world.resource::<TitleMenu>().page == TitlePage::Briefing,
        3..=5 => flow == GameFlow::Prologue && world.resource::<Campaign>().raid,
        6 | 7 | 9 => flow == GameFlow::Playing,
        10 => flow == GameFlow::GameOver(Ending::Reclaimed),
        _ => false,
    };
    if !correct_flow {
        run.stable = 0;
        return Ok(());
    }
    run.stable += 1;
    if run.stable < 35 {
        return Ok(());
    }
    let text_layout: Vec<TextEvidence> = world
        .query::<(
            &Text,
            &InheritedVisibility,
            &ComputedNode,
            &bevy::text::TextLayoutInfo,
            &UiGlobalTransform,
            Option<&bevy::ui::CalculatedClip>,
        )>()
        .iter(world)
        .filter(|(text, visibility, node, _, _, _)| {
            visibility.get() && node.size().x > 0.0 && node.size().y > 0.0 && !text.is_empty()
        })
        .map(|(text, _, node, layout, transform, clip)| {
            text_evidence(text, node, layout, transform, clip, size)
        })
        .collect::<Result<_, _>>()?;
    let texts: Vec<String> = text_layout
        .iter()
        .map(|evidence| evidence.text.clone())
        .collect();
    let displayed = texts.join("\n");
    if displayed.is_empty() {
        return Err("No laid-out visible production UI text".into());
    }
    for retired in RETIRED {
        if displayed.contains(retired) {
            return Err(format!("Retired war narrative still visible: {retired}"));
        }
    }
    let campaign = world.resource::<Campaign>();
    let first = &crate::story::TIMELINE[0];
    let broadcasts: Vec<BroadcastEvidence> = world
        .resource::<Broadcasts>()
        .0
        .iter()
        .filter(|event| event.language == language)
        .cloned()
        .collect();
    if kind == 0 {
        let marker = if lang == Language::ZhTw {
            "萬華封鎖區"
        } else {
            "wanhua cordon"
        };
        if !displayed.to_lowercase().contains(marker)
            || !world.resource::<SaveStatus>().legacy_present
        {
            return Err("Title lacks current-world scope or legacy-file notice state".into());
        }
        let retained = if lang == Language::ZhTw {
            "第一波存檔已保留"
        } else {
            "Wave 1 save retained"
        };
        if !displayed.contains(retained) {
            return Err("Title did not render the legacy preservation notice".into());
        }
    }
    if kind == 1 && !displayed.contains(world_lore::BUILD_SCOPE.text(lang)) {
        return Err("About lacks the selected-language scope description".into());
    }
    if matches!(kind, 3..=5) && (!displayed.contains(&campaign.notice) || !campaign.raid) {
        return Err("The real outbreak alert was not displayed".into());
    }
    if matches!(kind, 6 | 7 | 9) {
        if campaign
            .fired
            .iter()
            .filter(|id| id.as_str() == first.id)
            .count()
            != 1
        {
            return Err("Story event missing or duplicated across dispatch/Continue".into());
        }
        let radio: Vec<_> = broadcasts
            .iter()
            .filter(|event| event.id == radio_line.id)
            .collect();
        if radio.len() != 1
            || radio[0].station != radio_line.speaker(lang)
            || radio[0].text != radio_line.body(lang)
        {
            return Err(
                "Actual localized radio broadcast was missing, duplicated or incorrect".into(),
            );
        }
        if campaign
            .fired
            .iter()
            .filter(|id| id.as_str() == radio_line.id)
            .count()
            != 1
        {
            return Err("Radio event missing or duplicated across dispatch/Continue".into());
        }
        if matches!(kind, 6 | 7) && !displayed.contains(radio_line.body(lang)) {
            return Err(
                "Selected-language timeline body is absent from the actual banner/journal".into(),
            );
        }
    }
    let mut save_file = None;
    let save_verified = if matches!(kind, 8 | 9) {
        let bytes =
            fs::read(run.save_dir.join(world_lore::SAVE_NAME)).map_err(|e| e.to_string())?;
        let saved: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        if saved["version"] != world_lore::SAVE_VERSION
            || saved["world_id"] != world_lore::WORLD_ID
            || saved["world_revision"] != world_lore::WORLD_REVISION
        {
            return Err("Production save has wrong world identity".into());
        }
        if kind == 9 {
            let before = run
                .checkpoint
                .as_ref()
                .ok_or("Missing pre-save story checkpoint")?;
            if campaign.fired != before.fired
                || campaign.game_min < before.game_min
                || campaign.game_min > before.game_min + 5.0
            {
                return Err("Continue reset or replayed story progress".into());
            }
        }
        let file = format!(
            "checkpoints/{}-{}.json",
            if lang == Language::ZhTw { "zh" } else { "en" },
            KINDS[kind]
        );
        fs::write(run.output.join(&file), &bytes).map_err(|error| error.to_string())?;
        save_file = Some(file);
        true
    } else {
        false
    };
    if fs::read(run.save_dir.join(world_lore::LEGACY_SAVE_NAME)).map_err(|e| e.to_string())?
        != LEGACY
    {
        return Err("First-wave save bytes changed".into());
    }
    let fired = campaign.fired.clone();
    let factions: Vec<(String, usize)> = [
        Faction::MutualAid,
        Faction::StreetWatch,
        Faction::RiverRelief,
        Faction::CordonMilitia,
    ]
    .into_iter()
    .map(|faction| {
        (
            format!("{faction:?}"),
            world
                .query::<&Faction>()
                .iter(world)
                .filter(|f| **f == faction)
                .count(),
        )
    })
    .collect();
    if kind == 6
        && factions
            .iter()
            .find(|(f, _)| f == "CordonMilitia")
            .is_none_or(|(_, n)| *n == 0)
    {
        return Err("No real hostile human actors have a Cordon Militia affiliation".into());
    }
    let name = format!(
        "{}-{:02}-{}",
        if lang == Language::ZhTw { "zh" } else { "en" },
        kind + 1,
        KINDS[kind]
    );
    let observation = Observation {
        stage: name.clone(),
        language,
        size,
        flow: format!("{flow:?}"),
        visible_text: texts,
        text_layout,
        fired,
        broadcasts,
        human_actor_factions: factions,
        legacy_preserved: true,
        save_identity_verified: save_verified,
        save_file,
        continue_available: world.resource::<SaveStatus>().available,
        sampled_colors: 0,
        file: format!("{name}.png"),
    };
    world
        .spawn((
            Screenshot::image(run.target.clone().ok_or("Missing render target")?),
            Ticket(observation, run.output.join(format!("{name}.png"))),
        ))
        .observe(captured);
    run.waiting = true;
    Ok(())
}

fn captured(event: On<ScreenshotCaptured>, tickets: Query<&Ticket>, mut run: ResMut<Run>) {
    let Ok(ticket) = tickets.get(event.entity) else {
        return;
    };
    let result = (|| -> Result<Observation, String> {
        let image = event
            .image
            .clone()
            .try_into_dynamic()
            .map_err(|e| e.to_string())?
            .to_rgba8();
        if [image.width(), image.height()] != ticket.0.size {
            return Err("Wrong screenshot size".into());
        }
        let colors: HashSet<_> = image
            .pixels()
            .step_by(37)
            .map(|p| [p[0], p[1], p[2]])
            .collect();
        if colors.len() < 8 {
            let mut sample: Vec<_> = colors.into_iter().collect();
            sample.sort_unstable();
            return Err(format!("Blank screenshot (sampled colors {sample:?})"));
        }
        image.save(&ticket.1).map_err(|e| e.to_string())?;
        let mut observation = ticket.0.clone();
        observation.sampled_colors = colors.len();
        Ok(observation)
    })();
    match result {
        Ok(observation) => {
            println!("DTWORLDQA captured {}", observation.stage);
            run.report.captures.push(observation);
            run.captured = true;
        }
        Err(error)
            if error.starts_with("Blank screenshot") && run.blank_retries < BLANK_RETRIES =>
        {
            run.blank_retries += 1;
            println!(
                "DTWORLDQA {} {error}; capturing again after it settles ({}/{BLANK_RETRIES})",
                ticket.0.stage, run.blank_retries
            );
            run.stable = 0;
            run.waiting = false;
        }
        Err(error) => {
            run.report.error = Some(match run.blank_retries {
                0 => error,
                n => format!("{error} after {n} retries"),
            })
        }
    }
}
