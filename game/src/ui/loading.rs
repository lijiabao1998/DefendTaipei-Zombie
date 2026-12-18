//! The loading screen: a picture of the game, a tip, and a bar that follows the
//! work actually being done.
//!
//! It is up from the first frame of a cold start ([`crate::boot`]): through the
//! world thread's phases and the startup stages, until the title is drawn. It
//! comes back when a saved run is continued, from the press until the restored
//! survivor's streets are on screen, and on departure if the streets round the
//! starting point are still being built behind the title. Nothing on it is
//! timed for show: when the work is done it fades out.
//!
//! On screen is not yet drawn. Until the graphics card has compiled a pipeline,
//! whatever it draws is left out of the picture, and right after a load that
//! can be whole streets for seconds. So before a street is shown the screen
//! also waits for the pipelines ([`Compiling`]), for [`DRAWING_SECS`] at most.
//! The title and the opening hide the city and the compiling carries on behind
//! them; an opening that ends before its street can be drawn (skipped at once,
//! say) brings the screen up ([`cover_the_street`]).
//!
//! The run underneath stands still until it has faded ([`hold_world`]): nobody
//! is shot at, and no clock moves, before the street can be seen.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use bevy::prelude::*;
use bevy::render::render_resource::PipelineCache;
use bevy::render::{Render, RenderApp, RenderSystems};
use bevy::state::state::StateTransitionEvent;
use bevy::ui::UiTargetCamera;
use bevy::window::{AppLifecycle, PrimaryWindow, WindowFocused};

use super::backdrop::{BACKDROPS, BackdropImages};
use super::style::{DIM, INK, SIGNAL, TEXT};
use super::{ConsumedPresses, PauseOpen};
use crate::boot::{Boot, STREETS_EN, STREETS_ZH};
use crate::game_flow::{GameFlow, StartGame};
use crate::i18n::{Language, UiFont, tr};
use crate::input::{ScreenRect, safe_insets};
use crate::map::MapReady;
use crate::save::{ContinueGame, LoadCompleted, SaveStatus};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadingJob {
    Boot,
    Continue,
    /// A new run departed before the streets round the start were built.
    Streets,
}

#[derive(Resource, Debug)]
pub struct LoadingScreen {
    pub job: Option<LoadingJob>,
    /// 1 while up, falling to 0 as it fades out.
    pub alpha: f32,
    /// The bar never moves back.
    pub progress: f32,
    tip: usize,
    tip_age: f32,
    backdrop: usize,
    loaded: bool,
    waited: u32,
    settled: u32,
    /// Seconds the survivor's streets have been on screen, there to be seen,
    /// while pipelines were still compiling.
    drawing: f32,
    /// The most pipelines compiling at once meanwhile.
    peak: usize,
}

impl Default for LoadingScreen {
    fn default() -> Self {
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos() as usize);
        Self {
            job: None,
            alpha: 0.0,
            progress: 0.0,
            tip: seed % TIPS.len(),
            tip_age: 0.0,
            backdrop: seed / 7,
            loaded: false,
            waited: 0,
            settled: 0,
            drawing: 0.0,
            peak: 0,
        }
    }
}

impl LoadingScreen {
    /// Up, or still fading out.
    pub fn visible(&self) -> bool {
        self.job.is_some() || self.alpha > 0.0
    }

    fn start(&mut self, job: LoadingJob) {
        self.job = Some(job);
        self.alpha = 1.0;
        self.progress = 0.0;
        self.loaded = false;
        self.waited = 0;
        self.settled = 0;
        self.drawing = 0.0;
        self.peak = 0;
        self.tip = (self.tip + 1) % TIPS.len();
        self.tip_age = 0.0;
        if !BACKDROPS.is_empty() {
            self.backdrop = (self.backdrop + 1) % BACKDROPS.len();
        }
    }

    /// The survivor's streets are on screen and, where they can be seen, drawn:
    /// no pipeline is left compiling, or the screen has waited [`DRAWING_SECS`].
    /// `secs` is the real time since the last frame.
    fn street_ready(&mut self, near_full: bool, seen: bool, compiling: usize, secs: f32) -> bool {
        if !near_full {
            return false;
        }
        if !seen || compiling == 0 {
            return true;
        }
        self.drawing += secs;
        self.peak = self.peak.max(compiling);
        self.drawing > DRAWING_SECS
    }

    /// Ends the job, and says how long the drawing held it up.
    fn finish(&mut self, compiling: usize) {
        if let Some(job) = self.job
            && self.drawing > 0.0
        {
            println!(
                "DTLOADING drawn job={job:?} waited_ms={:.0} peak={} compiling={compiling}",
                self.drawing * 1000.0,
                self.peak
            );
        }
        self.job = None;
        self.progress = 1.0;
    }
}

/// The streets wanted round the survivor are all on screen.
fn near_full(ready: Option<&MapReady>) -> bool {
    ready.is_some_and(|r| r.near.1 > 0 && r.near.0 == r.near.1)
}

/// Pipelines the render world has still to compile, counted after each frame it
/// renders. Nothing renders in this module's tests: there it is 0 unless set.
#[derive(Resource, Clone, Default)]
pub(crate) struct Compiling(Arc<AtomicUsize>);

impl Compiling {
    pub(crate) fn get(&self) -> usize {
        self.0.load(Ordering::Relaxed)
    }

    fn set(&self, compiling: usize) {
        self.0.store(compiling, Ordering::Relaxed);
    }
}

/// One count, kept by the render world and read by the game.
pub(super) fn share_compiling(app: &mut App) {
    let compiling = Compiling::default();
    app.insert_resource(compiling.clone());
    if let Some(render) = app.get_sub_app_mut(RenderApp) {
        render.insert_resource(compiling).add_systems(
            Render,
            // after the frame's `PipelineCache::process_queue`, which takes in the
            // pipelines asked for this frame and lets go of the finished ones
            count_compiling.in_set(RenderSystems::Cleanup),
        );
    }
}

fn count_compiling(cache: Option<Res<PipelineCache>>, compiling: Res<Compiling>) {
    if let Some(cache) = cache {
        compiling.set(cache.waiting_pipelines().count());
    }
}

/// The opening hides the city, so the street the run opens on may still be
/// loading or compiling when it ends. The screen then comes up before the run's
/// first frame, and waits as it does for a continued run.
pub(super) fn cover_the_street(
    mut changes: MessageReader<StateTransitionEvent<GameFlow>>,
    mut screen: ResMut<LoadingScreen>,
    ready: Option<Res<MapReady>>,
    compiling: Option<Res<Compiling>>,
) {
    let mut opened = false;
    for change in changes.read() {
        opened |=
            change.exited == Some(GameFlow::Prologue) && change.entered == Some(GameFlow::Playing);
    }
    let compiling = compiling.map_or(0, |c| c.get());
    // with no streets wanted round the survivor, there is nothing to wait for
    let (shown, wanted) = ready.map_or((0, 0), |r| r.near);
    if opened && screen.job.is_none() && wanted > 0 && (shown < wanted || compiling > 0) {
        screen.start(LoadingJob::Streets);
        println!("DTLOADING job=Streets compiling={compiling}");
    }
}

/// The run behind the loading screen, standing still until the screen is gone.
#[derive(Resource, Default, Debug)]
pub(crate) struct LoadingHold {
    pub on: bool,
    /// Esc, Back or leaving the app meanwhile: the run opens on the pause menu.
    pub menu: bool,
}

/// Nothing to look at yet: the screen is up or fading, or the run under it has
/// still to move. The picture-taking test runs wait for this.
#[cfg(not(target_os = "android"))]
pub(crate) fn covers(world: &World) -> bool {
    world
        .get_resource::<LoadingScreen>()
        .is_some_and(LoadingScreen::visible)
        || world
            .get_resource::<LoadingHold>()
            .is_some_and(|hold| hold.on)
}

/// Holds the run under the screen still, and lets it go once the screen has
/// faded away. [`PauseOpen`] is what everything in the run already stops for;
/// there is no pause menu ([`super::pause::drive_pause`]).
///
/// Runs right after the flow has changed, so not even the first frame of a
/// run passes unseen.
pub(super) fn hold_world(
    flow: Res<State<GameFlow>>,
    screen: Res<LoadingScreen>,
    mut hold: ResMut<LoadingHold>,
    mut pause: ResMut<PauseOpen>,
    mut consumed: ResMut<ConsumedPresses>,
    mut focus: MessageReader<WindowFocused>,
    mut lifecycle: MessageReader<AppLifecycle>,
) {
    let left = focus.read().filter(|event| !event.focused).count()
        + lifecycle
            .read()
            .filter(|event| matches!(event, AppLifecycle::WillSuspend | AppLifecycle::Suspended))
            .count();
    let playing = flow.get() == &GameFlow::Playing;
    let covered = screen.visible() && (playing || flow.get() == &GameFlow::Prologue);
    if !covered && !hold.on {
        return;
    }
    hold.menu |= left > 0;
    // the buttons under the screen cannot be seen, so they cannot be pressed
    consumed.points.clear();
    if covered {
        if !hold.on {
            println!("DTLOADING held flow={:?}", flow.get());
        }
        hold.on = true;
        pause.0 = true;
    } else {
        // the opening has no pause menu
        pause.0 = playing && hold.menu;
        *hold = LoadingHold::default();
        println!("DTLOADING lifted flow={:?} pause={}", flow.get(), pause.0);
    }
}

/// Things worth knowing about the outbreak streets, each true of this build.
pub const TIPS: [(&str, &str); 16] = [
    (
        "感染者聽覺敏銳，開槍或碰撞會引來周圍屍群；能用近戰或走位甩開就別白白開火。",
        "Infected are drawn to gunfire and noise. Use melee or weave around corners whenever a shot would only summon more.",
    ),
    (
        "近距離交戰很容易被咬傷或抓傷。點「蹲」放低身子，善用街角、車輛與巷弄拉開距離。",
        "Close-quarters brawls risk bites and scratches. Tap Crouch and use corners, cars and alleys to keep space.",
    ),
    (
        "被咬或受傷後立刻打開背包處理傷口、止痛或服藥；拖到感染惡化將無可挽回。",
        "Check bites and wounds immediately in your pack — treat bleeding or take antivirals before infection progresses.",
    ),
    (
        "用木板加固住處門窗能擋下夜間突襲，但敲擊聲可能驚動附近的感染者。",
        "Boarding up doors and windows protects the shelter at night, though hammering can draw nearby infected.",
    ),
    (
        "門關上能擋住視線，但看見或聽見你進去的感染者會撞門。蹲低別出聲，牠們找不到人就會走。騎樓不算室內。",
        "A shut door hides you, but infected that saw or heard you go in will beat on it. Stay low and quiet and they give up. A street arcade is still outdoors.",
    ),
    (
        "上樓能躲，牠們爬不上來，但會在樓梯口守一陣子；蹲著走，腳步聲才不會留住牠們。",
        "Upstairs is safe, they cannot climb, but they wait at the foot of the stairs for a while. Crouch, or your steps will keep them there.",
    ),
    (
        "避難所的門撞壞了要馬上用木板修，不然夜裡每一波都會直接走進來。家裡留幾塊木板，守夜的人會補。",
        "Mend the shelter door with planks as soon as it breaks, or every wave of the night walks straight in. Leave planks at home and whoever keeps watch will nail them up.",
    ),
    (
        "停電之後，冰箱與容器內的新鮮食物會逐漸腐敗；趁新鮮先吃，或拿去以物易物。",
        "After the power goes out, fresh food in fridges and containers spoils. Eat it early or barter it before it turns.",
    ),
    (
        "屋外水桶會在下雨時接雨水；沒過濾或煮沸的水別直接生飲。",
        "Outdoor buckets catch rain when the weather turns wet. Purify or boil raw water before drinking it.",
    ),
    (
        "每天清晨六點結算避難所的共同存糧，出門搜刮前記得留夠大家的份。",
        "The shelter's shared stock settles at 06:00 every day. Leave enough for everyone before you go out.",
    ),
    (
        "藥局與診所能找到醫療補給與抗病毒藥，超商與民宅則常有乾糧與罐頭。",
        "Pharmacies and clinics stock medical kits and antivirals; convenience stores and homes hold dry food and cans.",
    ),
    (
        "每把槍需要對應口徑的彈藥。撿到槍之前，先留意補給箱和現場留下的彈匣。",
        "Every firearm takes its own calibre. Check crates and scavenged containers for matching magazines before picking fights.",
    ),
    (
        "龍山寺廟埕可以祈福與交易；紅樓、剝皮寮與華西街各有不同掩體與物資。",
        "Pray or trade in Longshan Temple square; the Red House, Bopiliao and Huaxi Street each offer distinct cover and supplies.",
    ),
    (
        "機車或車輛雖然跑得快，引擎聲卻會吸引沿街感染者；熄火前先確認退路。",
        "Scooters and vehicles cross blocks fast, but engine noise pulls wandering infected — pick a clear exit before stopping.",
    ),
    (
        "加速時間時，附近一有危險或威脅逼近就會自動停下來。",
        "Accelerated time stops automatically as soon as danger closes in nearby.",
    ),
    (
        "死亡就是結束，沒有讀檔。遊戲會自動存檔，也可以在暫停選單存檔回主選單。",
        "Death ends the run with no reload. The game saves automatically, and you can save and quit from Pause.",
    ),
];

/// Seconds a tip stays before the next one, on a long wait.
const TIP_SECS: f32 = 7.0;
const FADE_SECS: f32 = 0.35;
/// Frames the survivor's streets must stay on screen before the screen lifts.
const SETTLE_FRAMES: u32 = 8;
/// Frames after the boot for the title to be laid out and drawn underneath.
const TITLE_FRAMES: u32 = 3;
/// The longest the screen waits for pipelines once the streets are on screen,
/// in real seconds: one that never compiles must not keep the run from starting.
/// On the development laptop the street came 5 to 12 seconds after a Continue
/// pressed two seconds after the title, or after an opening skipped at once.
const DRAWING_SECS: f32 = 25.0;
/// Where the bar goes over from the streets to drawing them, for a street that
/// will be seen.
const DRAWING_FROM: f32 = 0.85;
const DRAWING_ZH: &str = "準備畫面";
const DRAWING_EN: &str = "Preparing the graphics";

#[derive(Component)]
pub(super) struct LoadingRoot;

#[derive(Component)]
pub(super) struct BootCamera;

#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub(super) enum Part {
    Picture,
    Wash,
    TopWash,
    Title,
    Caption,
    TipLabel,
    Tip,
    Step,
    Percent,
    Track,
    Fill,
}

/// Spawned in the first frame, before the world exists, with a camera of its own
/// until the game's presentation camera is up.
pub(super) fn spawn(mut commands: Commands, mut screen: ResMut<LoadingScreen>, font: Res<UiFont>) {
    let camera = commands
        .spawn((
            BootCamera,
            Camera2d,
            Camera {
                order: 50,
                ..default()
            },
        ))
        .id();
    screen.start(LoadingJob::Boot);
    // `apply_font` runs in the held-back `Update`: give the text its face now
    spawn_root(&mut commands, Some(camera), &font.0);
}

fn spawn_root(commands: &mut Commands, camera: Option<Entity>, font: &Handle<Font>) {
    let mut root = commands.spawn((
        LoadingRoot,
        Node {
            position_type: PositionType::Absolute,
            width: percent(100.0),
            height: percent(100.0),
            flex_direction: FlexDirection::Column,
            justify_content: JustifyContent::FlexEnd,
            ..default()
        },
        BackgroundColor(INK),
        GlobalZIndex(500),
        Pickable {
            should_block_lower: true,
            is_hoverable: true,
        },
    ));
    if let Some(camera) = camera {
        root.insert(UiTargetCamera(camera));
    }
    root.with_children(|root| {
        let full = Node {
            position_type: PositionType::Absolute,
            left: px(0.0),
            top: px(0.0),
            width: percent(100.0),
            height: percent(100.0),
            ..default()
        };
        root.spawn((Part::Picture, full.clone(), ImageNode::default()));
        root.spawn((Part::Wash, full.clone(), wash(Part::Wash, 1.0, false)));
        root.spawn((Part::TopWash, full, wash(Part::TopWash, 1.0, false)));
        root.spawn((
            Part::Title,
            Node {
                position_type: PositionType::Absolute,
                ..default()
            },
            Text::new("保衛台北：屍城"),
            TextFont::from_font_size(FontSize::Px(20.0)).with_font(font.clone()),
            TextColor(TEXT),
        ));
        root.spawn((
            Part::Caption,
            Node {
                position_type: PositionType::Absolute,
                max_width: percent(48.0),
                ..default()
            },
            Text::new(""),
            TextFont::from_font_size(FontSize::Px(11.0)).with_font(font.clone()),
            TextColor(DIM),
            TextLayout::justify(Justify::Right),
        ));
        root.spawn((
            Node {
                flex_direction: FlexDirection::Column,
                width: percent(100.0),
                max_width: px(620.0),
                ..default()
            },
            ContentColumn,
        ))
        .with_children(|column| {
            column.spawn((
                Part::TipLabel,
                Node {
                    margin: UiRect::bottom(px(6.0)),
                    ..default()
                },
                Text::new(""),
                TextFont::from_font_size(FontSize::Px(12.0)).with_font(font.clone()),
                TextColor(DIM),
            ));
            column.spawn((
                Part::Tip,
                Node {
                    margin: UiRect::bottom(px(22.0)),
                    ..default()
                },
                Text::new(""),
                TextFont::from_font_size(FontSize::Px(15.0)).with_font(font.clone()),
                TextColor(TEXT),
            ));
            column
                .spawn(Node {
                    flex_direction: FlexDirection::Row,
                    justify_content: JustifyContent::SpaceBetween,
                    align_items: AlignItems::End,
                    margin: UiRect::bottom(px(8.0)),
                    column_gap: px(12.0),
                    ..default()
                })
                .with_children(|row| {
                    row.spawn((
                        Part::Step,
                        Text::new(""),
                        TextFont::from_font_size(FontSize::Px(13.0)).with_font(font.clone()),
                        TextColor(TEXT),
                    ));
                    row.spawn((
                        Part::Percent,
                        Text::new(""),
                        TextFont::from_font_size(FontSize::Px(13.0)).with_font(font.clone()),
                        TextColor(DIM),
                    ));
                });
            column
                .spawn((
                    Part::Track,
                    Node {
                        width: percent(100.0),
                        height: px(3.0),
                        ..default()
                    },
                    BackgroundColor(Color::srgba(1.0, 1.0, 1.0, 0.18)),
                ))
                .with_children(|track| {
                    track.spawn((
                        Part::Fill,
                        Node {
                            width: percent(0.0),
                            height: percent(100.0),
                            ..default()
                        },
                        BackgroundColor(SIGNAL),
                    ));
                });
        });
    });
}

#[derive(Component)]
pub(super) struct ContentColumn;

/// The dark washes that keep the text readable over any picture. The blend is
/// in linear light, where a wash darkens far less than its alpha suggests (0.8
/// leaves about half the brightness), so the stops behind text are near 1.
fn wash(part: Part, alpha: f32, portrait: bool) -> BackgroundGradient {
    let stops = |stops: &[(f32, f32)]| {
        stops
            .iter()
            .map(|(dark, at)| ColorStop::percent(INK.with_alpha(dark * alpha), *at))
            .collect::<Vec<_>>()
    };
    if part == Part::TopWash {
        LinearGradient::to_bottom(stops(&[(0.88, 0.0), (0.55, 12.0), (0.0, 26.0)])).into()
    } else if portrait {
        LinearGradient::to_top(stops(&[
            (0.98, 0.0),
            (0.94, 34.0),
            (0.6, 52.0),
            (0.0, 76.0),
        ]))
        .into()
    } else {
        LinearGradient::to_top(stops(&[
            (0.98, 0.0),
            (0.93, 24.0),
            (0.6, 42.0),
            (0.0, 70.0),
        ]))
        .into()
    }
}

/// What the bar says and how far it is. `seen`: the street will be in view
/// once the screen is gone, so drawing it takes the end of the bar.
fn measure(
    screen: &LoadingScreen,
    boot: Option<&Boot>,
    ready: Option<&MapReady>,
    (compiling, seen): (usize, bool),
    lang: Language,
) -> (String, f32) {
    let streets = |share_before: f32| {
        if seen && near_full(ready) && compiling > 0 {
            let peak = screen.peak.max(compiling);
            let done = peak - compiling;
            return (
                format!("{}  {} / {}", tr(lang, DRAWING_ZH, DRAWING_EN), done, peak),
                DRAWING_FROM + (1.0 - DRAWING_FROM) * done as f32 / peak as f32,
            );
        }
        let (shown, wanted) = ready.map_or((0, 1), |r| r.near);
        let fraction = if wanted == 0 {
            0.0
        } else {
            shown as f32 / wanted as f32
        };
        let end = if seen { DRAWING_FROM } else { 1.0 };
        (
            format!(
                "{}  {} / {}",
                tr(lang, STREETS_ZH, STREETS_EN),
                shown,
                wanted.max(1)
            ),
            share_before + (end - share_before) * fraction,
        )
    };
    match screen.job {
        Some(LoadingJob::Boot) => match boot.map(crate::boot::boot_progress) {
            Some((Some(index), progress)) => {
                let part = &crate::boot::PARTS[index];
                (tr(lang, part.zh, part.en).to_owned(), progress)
            }
            _ => (tr(lang, "打開主選單", "Opening the menu").to_owned(), 1.0),
        },
        Some(LoadingJob::Continue) if !screen.loaded => {
            (tr(lang, "讀取存檔", "Reading your save").to_owned(), 0.08)
        }
        Some(LoadingJob::Continue) => streets(0.15),
        Some(LoadingJob::Streets) => streets(0.0),
        None => (String::new(), 1.0),
    }
}

/// Starts the screen for a continued run, tracks the job, and lays out and fades the screen.
#[allow(clippy::too_many_arguments)]
pub(super) fn update(
    mut commands: Commands,
    time: Res<Time<Real>>,
    mut screen: ResMut<LoadingScreen>,
    (boot, ready, flow, status, compiling): (
        Option<Res<Boot>>,
        Option<Res<MapReady>>,
        Res<State<GameFlow>>,
        Option<Res<SaveStatus>>,
        Option<Res<Compiling>>,
    ),
    (language, font): (Res<Language>, Res<UiFont>),
    windows: Query<&Window, With<PrimaryWindow>>,
    (mut continues, mut loads, mut starts): (
        MessageReader<ContinueGame>,
        MessageReader<LoadCompleted>,
        MessageReader<StartGame>,
    ),
    (presentation, boot_cameras): (
        Query<(), With<crate::performance::render::PresentationCamera>>,
        Query<Entity, With<BootCamera>>,
    ),
    (mut images, mut pictures): (Option<ResMut<Assets<Image>>>, ResMut<BackdropImages>),
    mut roots: Query<(Entity, &mut Node, &mut Visibility, &mut BackgroundColor), With<LoadingRoot>>,
    mut parts: Query<
        (
            &Part,
            &mut Node,
            Option<&mut Text>,
            Option<&mut TextColor>,
            Option<&mut TextFont>,
            Option<&mut BackgroundColor>,
            Option<&mut ImageNode>,
            Option<&mut BackgroundGradient>,
        ),
        Without<LoadingRoot>,
    >,
    mut columns: Query<&mut Node, (With<ContentColumn>, Without<LoadingRoot>, Without<Part>)>,
) {
    let continued = continues.read().count() > 0;
    let loaded = loads.read().count() > 0;
    let departed = starts.read().count() > 0;
    // The title only takes input once the boot is done, so a press while the boot
    // screen is still fading away hands the screen straight to the next job.
    let free = matches!(screen.job, None | Some(LoadingJob::Boot));
    if (continued || departed) && screen.job == Some(LoadingJob::Boot) {
        println!(
            "DTLOADING done job=Boot ms={}",
            crate::boot::since_launch_ms()
        );
        screen.job = None;
    }
    if continued && free {
        screen.start(LoadingJob::Continue);
        println!("DTLOADING job=Continue");
    }
    // only a departure waits for streets: walking or driving never brings the screen up
    if departed && free && !continued && !near_full(ready.as_deref()) {
        screen.start(LoadingJob::Streets);
        println!("DTLOADING job=Streets");
    }
    if loaded && screen.job == Some(LoadingJob::Continue) {
        screen.loaded = true;
    }
    // the game's presentation camera now draws the UI
    if !presentation.is_empty() {
        for camera in &boot_cameras {
            commands.entity(camera).despawn();
            for (root, _, _, _) in &roots {
                commands.entity(root).remove::<UiTargetCamera>();
            }
        }
    }
    let lang = *language;
    let compiling = compiling.as_deref().map_or(0, Compiling::get);
    let playing = flow.get() == &GameFlow::Playing;
    // behind the opening the street cannot be seen
    let seen = screen.job == Some(LoadingJob::Continue) || playing;
    let (step, progress) = measure(
        &screen,
        boot.as_deref(),
        ready.as_deref(),
        (compiling, seen),
        lang,
    );
    screen.progress = screen.progress.max(progress.clamp(0.0, 1.0));
    let secs = time.delta_secs();
    // finished?
    match screen.job {
        Some(LoadingJob::Boot) => {
            // a few frames for the title to be drawn underneath; the streets round
            // the start keep building behind it
            if boot.as_ref().is_none_or(|b| b.done) {
                screen.settled += 1;
            }
            if screen.settled > TITLE_FRAMES {
                screen.job = None;
                screen.progress = 1.0;
                println!(
                    "DTLOADING done job=Boot ms={}",
                    crate::boot::since_launch_ms()
                );
            }
        }
        Some(LoadingJob::Streets) => {
            if screen.street_ready(near_full(ready.as_deref()), playing, compiling, secs) {
                screen.settled += 1;
            } else {
                screen.settled = 0;
            }
            if screen.settled > SETTLE_FRAMES {
                screen.finish(compiling);
                println!(
                    "DTLOADING done job=Streets ms={}",
                    crate::boot::since_launch_ms()
                );
            }
        }
        Some(LoadingJob::Continue) => {
            screen.waited += 1;
            if screen.loaded
                && playing
                && screen.street_ready(near_full(ready.as_deref()), true, compiling, secs)
            {
                screen.settled += 1;
            } else {
                screen.settled = 0;
            }
            let failed = !screen.loaded
                && screen.waited > 30
                && (flow.get() == &GameFlow::Title
                    || status.as_ref().is_some_and(|s| s.error.is_some()));
            if screen.settled > SETTLE_FRAMES || failed {
                screen.finish(compiling);
                println!("DTLOADING done job=Continue failed={failed}");
            }
        }
        None => {}
    }
    let dt = secs.min(0.1);
    if screen.job.is_none() && screen.alpha > 0.0 {
        screen.alpha = (screen.alpha - dt / FADE_SECS).max(0.0);
    }
    let alpha = screen.alpha;
    for (_, _, mut visibility, mut background) in &mut roots {
        visibility.set_if_neq(if alpha > 0.0 {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
        background.0 = INK.with_alpha(alpha);
    }
    if alpha <= 0.0 {
        return;
    }
    screen.tip_age += dt;
    if screen.tip_age > TIP_SECS {
        screen.tip_age = 0.0;
        screen.tip = (screen.tip + 1) % TIPS.len();
    }
    let viewport = windows.iter().next().map_or(Vec2::new(1280.0, 720.0), |w| {
        Vec2::new(w.width(), w.height())
    });
    let portrait = viewport.y > viewport.x;
    let safe = safe_insets(viewport);
    let side = (viewport.x * 0.06).clamp(20.0, 72.0);
    let frame = ScreenRect::new(
        safe.left.max(side),
        safe.top.max(18.0),
        viewport.x - safe.left.max(side) - safe.right.max(side),
        viewport.y - safe.top.max(18.0) - safe.bottom.max(24.0) - 4.0,
    );
    for (_, mut node, _, _) in &mut roots {
        let padding = UiRect {
            left: px(frame.min.x),
            right: px(viewport.x - frame.max.x),
            top: px(frame.min.y),
            bottom: px(viewport.y - frame.max.y),
        };
        if node.padding != padding {
            node.padding = padding;
        }
    }
    for mut column in &mut columns {
        let width = if portrait { percent(100.0) } else { px(620.0) };
        if column.max_width != width {
            column.max_width = width;
        }
    }
    let picture = BACKDROPS
        .len()
        .checked_sub(1)
        .map(|_| screen.backdrop % BACKDROPS.len())
        .and_then(|index| {
            images
                .as_deref_mut()
                .and_then(|images| super::backdrop::image(images, &mut pictures, index))
                .map(|found| (index, found))
        });
    let face = FontSource::Handle(font.0.clone());
    let fade = |color: Color, base: f32| color.with_alpha(base * alpha);
    for (part, mut node, text, color, text_font, background, image, gradient) in &mut parts {
        if let Some(mut text_font) = text_font
            && font.0 != Handle::default()
            && text_font.font != face
        {
            text_font.font = face.clone();
        }
        let set = |text: Option<Mut<Text>>, value: &str| {
            if let Some(mut text) = text
                && text.0 != value
            {
                text.0 = value.to_owned();
            }
        };
        match part {
            Part::Picture => {
                if let (Some(mut image), Some((index, (handle, size)))) = (image, picture.clone()) {
                    let rect = super::style::cover_rect(size, viewport, BACKDROPS[index].focus);
                    if image.image != handle || image.rect != Some(rect) {
                        image.image = handle;
                        image.rect = Some(rect);
                    }
                    image.color = Color::WHITE.with_alpha(alpha);
                    node.display = Display::Flex;
                } else {
                    node.display = Display::None;
                }
            }
            Part::Wash | Part::TopWash => {
                if let Some(mut gradient) = gradient {
                    let next = wash(*part, alpha, portrait);
                    if *gradient != next {
                        *gradient = next;
                    }
                }
            }
            Part::Title => {
                node.left = px(frame.min.x);
                node.top = px(frame.min.y);
                set(text, tr(lang, "保衛台北：屍城", "Defend Taipei: Zombie"));
                if let Some(mut color) = color {
                    color.0 = fade(TEXT, 1.0);
                }
            }
            Part::Caption => {
                node.right = px(viewport.x - frame.max.x);
                node.top = px(frame.min.y + 4.0);
                let caption = picture.as_ref().map_or(String::new(), |(index, _)| {
                    format!(
                        "{}  {}",
                        tr(lang, "遊戲畫面", "In game"),
                        BACKDROPS[*index].caption(lang)
                    )
                });
                set(text, &caption);
                if let Some(mut color) = color {
                    color.0 = fade(DIM, 1.0);
                }
            }
            Part::TipLabel => {
                set(text, tr(lang, "提示", "Tip"));
                if let Some(mut color) = color {
                    color.0 = fade(DIM, 1.0);
                }
            }
            Part::Tip => {
                let (zh, en) = TIPS[screen.tip % TIPS.len()];
                set(text, tr(lang, zh, en));
                if let Some(mut color) = color {
                    color.0 = fade(TEXT, 1.0);
                }
            }
            Part::Step => {
                set(text, &step);
                if let Some(mut color) = color {
                    color.0 = fade(TEXT, 1.0);
                }
            }
            Part::Percent => {
                set(text, &format!("{:.0}%", screen.progress * 100.0));
                if let Some(mut color) = color {
                    color.0 = fade(DIM, 1.0);
                }
            }
            Part::Track => {
                if let Some(mut background) = background {
                    background.0 = Color::srgba(1.0, 1.0, 1.0, 0.18 * alpha);
                }
            }
            Part::Fill => {
                let width = percent(screen.progress * 100.0);
                if node.width != width {
                    node.width = width;
                }
                if let Some(mut background) = background {
                    background.0 = fade(SIGNAL, 1.0);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game_flow::{Campaign, FlowSet, GameFlowPlugin, SkipPrologue};
    use crate::input::{InputPlugin, InputSet, PlayerInput};
    use crate::ui::{FlowUiPlugin, TogglePause, UiModal, pause::PauseRoot, shelter};
    use crate::worldplay::WorldInputSet;
    use bevy::{state::app::StatesPlugin, time::TimeUpdateStrategy};
    use std::time::Duration;

    const VIEW: Vec2 = Vec2::new(390.0, 844.0);

    /// The flow, the touch controls and the game's own UI, ten frames a second.
    fn app(flow: GameFlow) -> App {
        let mut app = App::new();
        app.insert_resource(crate::boot::BootEnabled)
            .add_plugins((MinimalPlugins, StatesPlugin))
            .init_resource::<Language>()
            .init_resource::<UiFont>()
            .init_resource::<crate::combat::GameState>()
            .init_resource::<crate::inventory::Inventory>()
            .init_resource::<crate::survival::Shelter>()
            .init_resource::<crate::worldplay::PlayerNeeds>()
            .init_resource::<crate::worldplay::MoralPrompt>()
            .init_resource::<crate::worldplay::WorldNotice>()
            .init_resource::<SaveStatus>()
            .init_resource::<MapReady>()
            .init_resource::<crate::player::MoveInput>()
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<ButtonInput<MouseButton>>()
            .init_resource::<Touches>()
            .add_message::<WindowFocused>()
            .add_message::<AppLifecycle>()
            .add_message::<crate::combat::ResetCombat>()
            .add_message::<crate::combat::PlayerDied>()
            .add_message::<crate::audio::SfxEvent>()
            .add_message::<crate::worldplay::WorldAction>()
            .add_message::<crate::save::SaveGame>()
            .add_message::<ContinueGame>()
            .add_message::<LoadCompleted>()
            .add_message::<crate::save::SaveAndMenu>()
            .add_plugins((GameFlowPlugin, InputPlugin, FlowUiPlugin))
            .insert_state(flow)
            .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
                100,
            )))
            .configure_sets(Update, WorldInputSet.after(InputSet).before(FlowSet));
        app.world_mut().spawn((
            Window {
                resolution: (VIEW.x as u32, VIEW.y as u32).into(),
                ..default()
            },
            PrimaryWindow,
        ));
        app.world_mut()
            .spawn((crate::player::Player, Transform::default()));
        app
    }

    /// The loading screen over a run whose streets are not on screen yet.
    fn cover(app: &mut App, job: LoadingJob) {
        app.world_mut().resource_mut::<MapReady>().near = (3, 9);
        let mut screen = app.world_mut().resource_mut::<LoadingScreen>();
        screen.start(job);
        // the save has been read; what is left is the streets
        screen.loaded = true;
    }

    /// The streets arrive: plays until the screen is gone, and the frame after it.
    fn uncover(app: &mut App, mut each: impl FnMut(&App)) {
        app.world_mut().resource_mut::<MapReady>().near = (9, 9);
        for _ in 0..60 {
            if !app.world().resource::<LoadingScreen>().visible() {
                app.update();
                return;
            }
            each(app);
            app.update();
        }
        panic!("the loading screen never faded");
    }

    /// What the render world counts: pipelines it has still to compile.
    fn compiling(app: &App, pipelines: usize) {
        app.world().resource::<Compiling>().set(pipelines);
    }

    fn up(app: &App) -> bool {
        app.world().resource::<LoadingScreen>().job.is_some()
    }

    fn clock(app: &App) -> f32 {
        app.world().resource::<Campaign>().game_min
    }

    fn paused(app: &App) -> bool {
        app.world().resource::<PauseOpen>().0
    }

    fn menus(app: &mut App) -> usize {
        let world = app.world_mut();
        world
            .query_filtered::<(), With<PauseRoot>>()
            .iter(world)
            .count()
    }

    #[test]
    fn a_continued_run_stands_still_until_its_loading_screen_is_gone() {
        let mut app = app(GameFlow::Title);
        app.update();
        app.world_mut().resource_mut::<Campaign>().game_min = 440.0;
        // what a load does: the run begins behind the screen
        cover(&mut app, LoadingJob::Continue);
        app.world_mut()
            .resource_mut::<NextState<GameFlow>>()
            .set(GameFlow::Playing);
        for _ in 0..50 {
            app.update();
            assert_eq!(
                app.world().resource::<State<GameFlow>>().get(),
                &GameFlow::Playing
            );
            // from its first frame on
            assert_eq!(clock(&app), 440.0);
            assert!(paused(&app));
        }
        assert_eq!(menus(&mut app), 0, "a pause menu behind the loading screen");
        uncover(&mut app, |app| {
            assert!(paused(app), "the run moved while the screen was fading");
            assert_eq!(clock(app), 440.0);
        });
        assert!(!paused(&app));
        assert!(clock(&app) > 440.0);
        assert_eq!(menus(&mut app), 0);
    }

    #[test]
    fn a_press_on_the_loading_screen_reaches_nothing_under_it() {
        let mut app = app(GameFlow::Playing);
        app.update();
        cover(&mut app, LoadingJob::Continue);
        app.update();
        // where the pause button, the shelter button and the ground will be
        for point in [
            shelter::toolbar_rects(VIEW)[4].center(),
            shelter::toolbar_rects(VIEW)[1].center(),
            VIEW * 0.5,
        ] {
            app.world_mut()
                .query_filtered::<&mut Window, With<PrimaryWindow>>()
                .single_mut(app.world_mut())
                .unwrap()
                .set_cursor_position(Some(point));
            let mut mouse = app.world_mut().resource_mut::<ButtonInput<MouseButton>>();
            mouse.clear();
            mouse.press(MouseButton::Left);
            app.update();
            assert!(!app.world().resource::<PlayerInput>().fire);
            assert!(!app.world().resource::<UiModal>().open);
            app.world_mut()
                .resource_mut::<ButtonInput<MouseButton>>()
                .release(MouseButton::Left);
            app.update();
        }
        uncover(&mut app, |_| {});
        assert!(!paused(&app), "a press meanwhile opened the pause menu");
        assert!(!app.world().resource::<UiModal>().open);
    }

    #[test]
    fn leaving_while_it_loads_opens_the_run_on_the_pause_menu() {
        let away = |app: &mut App| {
            app.world_mut().write_message(WindowFocused {
                window: Entity::PLACEHOLDER,
                focused: false,
            });
        };
        let suspend = |app: &mut App| {
            app.world_mut().write_message(AppLifecycle::WillSuspend);
        };
        let escape = |app: &mut App| {
            app.world_mut().write_message(TogglePause);
        };
        let twice = |app: &mut App| {
            app.world_mut().write_message(TogglePause);
            app.update();
            app.world_mut().write_message(TogglePause);
        };
        let cases: [(&str, &dyn Fn(&mut App), bool); 4] = [
            ("another window", &away, true),
            ("the app put away", &suspend, true),
            ("Esc or Back", &escape, true),
            ("Esc and Esc again", &twice, false),
        ];
        for (name, act, menu) in cases {
            let mut app = app(GameFlow::Playing);
            app.update();
            cover(&mut app, LoadingJob::Continue);
            app.update();
            act(&mut app);
            app.update();
            app.update();
            assert_eq!(menus(&mut app), 0, "{name}: no menu under the screen");
            let before = clock(&app);
            uncover(&mut app, |_| {});
            assert_eq!(paused(&app), menu, "{name}");
            assert_eq!(menus(&mut app), usize::from(menu), "{name}");
            assert_eq!(clock(&app) == before, menu, "{name}");
        }
    }

    #[test]
    fn the_opening_waits_for_the_loading_screen_too() {
        let mut app = app(GameFlow::Prologue);
        cover(&mut app, LoadingJob::Streets);
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::Space);
        for _ in 0..20 {
            app.update();
            assert_eq!(app.world().resource::<Campaign>().prologue_t, 0.0);
        }
        // a key down behind the screen has not skipped what nobody has seen
        assert_eq!(
            app.world().resource::<State<GameFlow>>().get(),
            &GameFlow::Prologue
        );
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .reset_all();
        uncover(&mut app, |app| {
            assert_eq!(app.world().resource::<Campaign>().prologue_t, 0.0);
        });
        assert!(app.world().resource::<Campaign>().prologue_t > 0.0);
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::Space);
        for _ in 0..3 {
            app.update();
        }
        assert_eq!(
            app.world().resource::<State<GameFlow>>().get(),
            &GameFlow::Playing
        );
    }

    #[test]
    fn a_run_with_no_loading_screen_is_never_held() {
        let mut app = app(GameFlow::Playing);
        app.update();
        let before = clock(&app);
        app.update();
        assert!(!paused(&app) && clock(&app) > before);
        // and the pause menu is still the player's own
        app.world_mut().write_message(TogglePause);
        app.update();
        app.update();
        assert!(paused(&app));
        assert_eq!(menus(&mut app), 1);
    }

    #[test]
    fn a_continued_run_waits_until_its_street_can_be_drawn() {
        let mut app = app(GameFlow::Playing);
        app.update();
        cover(&mut app, LoadingJob::Continue);
        app.world_mut().resource_mut::<MapReady>().near = (9, 9);
        compiling(&app, 26);
        // every street is on screen and nothing of it drawn: twenty seconds on,
        // the run still waits, and the bar has not reached its end
        for _ in 0..200 {
            app.update();
            assert!(up(&app) && paused(&app));
        }
        let before = app.world().resource::<LoadingScreen>().progress;
        assert!((DRAWING_FROM..1.0).contains(&before), "{before}");
        compiling(&app, 3);
        app.update();
        let progress = app.world().resource::<LoadingScreen>().progress;
        assert!(before < progress && progress < 1.0, "{before} {progress}");
        assert!(up(&app));
        compiling(&app, 0);
        uncover(&mut app, |app| assert!(paused(app)));
        assert!(!paused(&app));
    }

    #[test]
    fn the_bar_names_the_drawing_once_the_streets_are_on_screen() {
        let mut screen = LoadingScreen::default();
        screen.start(LoadingJob::Continue);
        screen.loaded = true;
        let ready = |near| {
            let mut ready = MapReady::default();
            ready.near = near;
            ready
        };
        let lang = Language::ZhTw;
        let (step, progress) = measure(&screen, None, Some(&ready((3, 9))), (26, true), lang);
        assert!(
            step.starts_with(STREETS_ZH) && progress < DRAWING_FROM,
            "{step}"
        );
        let (step, progress) = measure(&screen, None, Some(&ready((9, 9))), (0, true), lang);
        assert!(step.starts_with(STREETS_ZH), "{step}");
        assert!((progress - DRAWING_FROM).abs() < 1e-6, "{progress}");
        screen.peak = 26;
        let (step, progress) = measure(&screen, None, Some(&ready((9, 9))), (13, true), lang);
        assert_eq!(step, format!("{DRAWING_ZH}  13 / 26"));
        assert!((progress - (DRAWING_FROM + 1.0) / 2.0).abs() < 1e-6);
        // behind the opening the streets take the whole bar
        screen.start(LoadingJob::Streets);
        let (step, progress) = measure(&screen, None, Some(&ready((9, 9))), (13, false), lang);
        assert!(step.starts_with(STREETS_ZH), "{step}");
        assert!((progress - 1.0).abs() < 1e-6, "{progress}");
    }

    #[test]
    fn a_pipeline_that_never_compiles_holds_the_run_no_longer_than_the_limit() {
        let mut app = app(GameFlow::Playing);
        app.update();
        cover(&mut app, LoadingJob::Continue);
        app.world_mut().resource_mut::<MapReady>().near = (9, 9);
        compiling(&app, 1);
        let mut frames = 0;
        while up(&app) {
            app.update();
            frames += 1;
            assert!(frames < 400, "never lifted");
        }
        // a tenth of a second a frame
        let waited = frames as f32 / 10.0;
        assert!(
            (DRAWING_SECS..DRAWING_SECS + 2.0).contains(&waited),
            "lifted after {waited} s"
        );
        uncover(&mut app, |_| {});
        assert!(!paused(&app));
    }

    #[test]
    fn an_opening_skipped_before_its_street_is_drawn_ends_on_the_loading_screen() {
        // streets on screen and pipelines compiling when it ends
        for (shown, left) in [(9, 0), (9, 7), (3, 0)] {
            let mut app = app(GameFlow::Prologue);
            app.world_mut().resource_mut::<MapReady>().near = (shown, 9);
            app.update();
            compiling(&app, left);
            let before = clock(&app);
            app.world_mut().write_message(SkipPrologue);
            app.update();
            let covered = shown < 9 || left > 0;
            for _ in 0..20 {
                app.update();
                assert_eq!(
                    app.world().resource::<State<GameFlow>>().get(),
                    &GameFlow::Playing
                );
                // from the run's first frame on
                assert_eq!(paused(&app), covered, "{shown} shown, {left} compiling");
                assert_eq!(clock(&app) == before, covered, "{shown} shown");
            }
            assert_eq!(menus(&mut app), 0);
            if covered {
                compiling(&app, 0);
                uncover(&mut app, |app| assert_eq!(clock(app), before));
                assert!(!paused(&app) && clock(&app) > before);
            }
        }
    }

    #[test]
    fn the_opening_does_not_wait_for_what_it_hides() {
        let mut app = app(GameFlow::Prologue);
        cover(&mut app, LoadingJob::Streets);
        app.update();
        // the streets arrive; their pipelines compile behind the opening
        compiling(&app, 7);
        uncover(&mut app, |_| {});
        app.update();
        assert!(app.world().resource::<Campaign>().prologue_t > 0.0);
    }
}
