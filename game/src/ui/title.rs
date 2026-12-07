//! Native title and departure flow, following the Web game's separate menu,
//! survivor cards and final departure review. Only Depart creates a new run.

use bevy::{prelude::*, window::PrimaryWindow};

use crate::audio::SfxEvent;
use crate::endings::{self, EndingsRecord};
use crate::game_flow::{GameFlow, StartGame};
use crate::i18n::{Language, UiFont, tr};
use crate::input::ScreenRect;
use crate::inventory::item;
use crate::roles::{Gender, ROLES, Role, SelectedRole};
use crate::save::{ContinueGame, SaveStatus};
use crate::world_lore::BUILD_SCOPE;

use super::layout::{HomeLayout, TitleLayout, brief_layout, home_layout, title_layout};
use super::{ConsumedPresses, StateScoped, portrait};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum TitlePage {
    #[default]
    Home,
    Survivor,
    Briefing,
    Controls,
    About,
    Endings,
}

const ROLES_PER_PAGE: usize = 6;

#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TitleMenu {
    pub page: TitlePage,
    pub help_page: usize,
    pub role_page: usize,
}

/// Semantic actions are shared by pointer input, keyboard input and native QA.
#[derive(Message, Clone, Copy, Debug)]
pub(crate) enum TitleAction {
    NewGame,
    Settings,
    Role(usize),
    RolePage(bool),
    Gender(Gender),
    Language(Language),
    Next,
    Back,
    Continue,
    Depart,
    Help,
    About,
    Endings,
    HelpNext,
    HelpPrevious,
}

#[derive(Component)]
pub(super) struct TitleRoot;

#[derive(Resource, Default)]
pub(super) struct TitleAssets {
    portraits: Vec<(usize, Gender, Handle<Image>)>,
    plan: Option<Handle<Image>>,
}

#[derive(Clone, Debug, PartialEq)]
struct RenderKey {
    viewport: Vec2,
    menu: TitleMenu,
    selected: SelectedRole,
    language: Language,
    available: bool,
    legacy_present: bool,
    notice: String,
    error: Option<String>,
    day_hours: u8,
    endings: EndingsRecord,
}

#[derive(Resource, Default)]
pub(super) struct TitleCache(Option<RenderKey>);

const PAPER: Color = Color::srgb(0.94, 0.91, 0.82);
const MUTED: Color = Color::srgb(0.66, 0.66, 0.6);
const GOLD: Color = Color::srgb(0.82, 0.68, 0.40);
const LINE: Color = Color::srgb(0.34, 0.31, 0.24);
/// The Web title's colours (`style.css` `#title`).
const WEB_RED: Color = Color::srgb(0.541, 0.165, 0.125);
const WEB_ORANGE: Color = Color::srgb(0.910, 0.408, 0.110);
const TITLE_GOLD: Color = Color::srgb(0.949, 0.824, 0.478);
const SUBTITLE: Color = Color::srgb(0.8, 0.6, 0.733);
const STORY: Color = Color::srgb(0.91, 0.89, 0.85);
const KEYS: Color = Color::srgb(0.6, 0.6, 0.533);

pub(super) fn reset(mut menu: ResMut<TitleMenu>, mut cache: ResMut<TitleCache>) {
    *menu = TitleMenu::default();
    cache.0 = None;
}

pub(super) fn pointer_actions(
    flow: Res<State<GameFlow>>,
    menu: Res<TitleMenu>,
    windows: Query<&Window, With<PrimaryWindow>>,
    consumed: Res<ConsumedPresses>,
    keys: Res<ButtonInput<KeyCode>>,
    mut actions: MessageWriter<TitleAction>,
    settings: Option<Res<super::settings::SettingsUi>>,
) {
    if flow.get() != &GameFlow::Title || settings.as_ref().is_some_and(|s| s.open || s.captured) {
        return;
    }
    let viewport = viewport(&windows);
    for point in &consumed.points {
        if let Some(action) = hit_action(*menu, viewport, *point) {
            actions.write(action);
        }
    }
    if keys.just_pressed(KeyCode::Escape) {
        actions.write(TitleAction::Back);
    } else if keys.any_just_pressed([KeyCode::Enter, KeyCode::Space]) {
        actions.write(match menu.page {
            TitlePage::Home => TitleAction::NewGame,
            TitlePage::Survivor => TitleAction::Next,
            TitlePage::Briefing => TitleAction::Depart,
            TitlePage::Controls => TitleAction::HelpNext,
            TitlePage::About | TitlePage::Endings => TitleAction::Back,
        });
    }
}

fn hit_action(menu: TitleMenu, viewport: Vec2, point: Vec2) -> Option<TitleAction> {
    if menu.page == TitlePage::Home {
        let layout = home_layout(viewport);
        return [
            (layout.new_game, TitleAction::NewGame),
            (layout.continue_game, TitleAction::Continue),
            (layout.help, TitleAction::Help),
            (layout.settings, TitleAction::Settings),
            (layout.about, TitleAction::About),
            (layout.endings, TitleAction::Endings),
            (layout.lang_zh, TitleAction::Language(Language::ZhTw)),
            (layout.lang_en, TitleAction::Language(Language::En)),
        ]
        .into_iter()
        .find_map(|(rect, action)| rect.contains(point).then_some(action));
    }
    let layout = title_layout(viewport);
    if layout.lang_zh.contains(point) {
        return Some(TitleAction::Language(Language::ZhTw));
    }
    if layout.lang_en.contains(point) {
        return Some(TitleAction::Language(Language::En));
    }
    if layout.back.contains(point) {
        return Some(if menu.page == TitlePage::Controls && menu.help_page > 0 {
            TitleAction::HelpPrevious
        } else {
            TitleAction::Back
        });
    }
    if layout.start.contains(point) {
        return Some(match menu.page {
            TitlePage::Survivor => TitleAction::Next,
            TitlePage::Briefing => TitleAction::Depart,
            TitlePage::Controls => TitleAction::HelpNext,
            _ => TitleAction::Back,
        });
    }
    if menu.page == TitlePage::Survivor {
        if layout.male.contains(point) {
            return Some(TitleAction::Gender(Gender::Male));
        }
        if layout.female.contains(point) {
            return Some(TitleAction::Gender(Gender::Female));
        }
        if layout.page_prev.contains(point) {
            return Some(TitleAction::RolePage(false));
        }
        if layout.page_next.contains(point) {
            return Some(TitleAction::RolePage(true));
        }
        return layout
            .roles
            .iter()
            .position(|r| r.contains(point))
            .map(|slot| menu.role_page * ROLES_PER_PAGE + slot)
            .filter(|&index| index < ROLES.len())
            .map(TitleAction::Role);
    }
    None
}

pub(super) fn apply_actions(
    flow: Res<State<GameFlow>>,
    mut events: MessageReader<TitleAction>,
    mut menu: ResMut<TitleMenu>,
    mut selected: ResMut<SelectedRole>,
    mut language: ResMut<Language>,
    save: Res<SaveStatus>,
    mut start: MessageWriter<StartGame>,
    mut load: MessageWriter<ContinueGame>,
    mut sfx: MessageWriter<SfxEvent>,
    mut settings: Option<ResMut<super::settings::SettingsUi>>,
) {
    let mut departing = false;
    for action in events.read() {
        if flow.get() != &GameFlow::Title
            || departing
            || settings.as_ref().is_some_and(|s| s.open || s.captured)
        {
            continue;
        }
        let applied = match *action {
            TitleAction::Settings if menu.page == TitlePage::Home => {
                if let Some(settings) = settings.as_deref_mut() {
                    settings.open = true;
                    settings.captured = true;
                    println!("DTUI action=SettingsOpen");
                }
                true
            }
            TitleAction::Language(value) => {
                *language = value;
                true
            }
            TitleAction::NewGame if menu.page == TitlePage::Home => {
                menu.page = TitlePage::Survivor;
                menu.role_page =
                    ROLES.iter().position(|r| r.id == selected.id).unwrap_or(0) / ROLES_PER_PAGE;
                println!("DTUI action=ChooseSurvivor");
                true
            }
            TitleAction::Role(index) if menu.page == TitlePage::Survivor && index < ROLES.len() => {
                selected.id = ROLES[index].id;
                menu.role_page = index / ROLES_PER_PAGE;
                println!("DTUI action=SelectRole role={}", selected.id);
                true
            }
            TitleAction::RolePage(next) if menu.page == TitlePage::Survivor => {
                let pages = ROLES.len().div_ceil(ROLES_PER_PAGE);
                menu.role_page = if next {
                    (menu.role_page + 1) % pages
                } else {
                    (menu.role_page + pages - 1) % pages
                };
                println!("DTUI action=RolePage page={}", menu.role_page);
                true
            }
            TitleAction::Gender(value) if menu.page == TitlePage::Survivor => {
                selected.gender = value;
                true
            }
            TitleAction::Next if menu.page == TitlePage::Survivor => {
                menu.page = TitlePage::Briefing;
                println!("DTUI action=ReviewDeparture");
                true
            }
            TitleAction::Depart if menu.page == TitlePage::Briefing => {
                println!("DTUI action=NewGame");
                start.write(StartGame);
                departing = true;
                true
            }
            TitleAction::Continue if menu.page == TitlePage::Home && save.available => {
                println!("DTUI action=Continue");
                load.write(ContinueGame);
                departing = true;
                true
            }
            TitleAction::Help if menu.page == TitlePage::Home => {
                menu.page = TitlePage::Controls;
                menu.help_page = 0;
                true
            }
            TitleAction::About if menu.page == TitlePage::Home => {
                menu.page = TitlePage::About;
                true
            }
            TitleAction::Endings if menu.page == TitlePage::Home => {
                menu.page = TitlePage::Endings;
                println!("DTUI action=Endings");
                true
            }
            TitleAction::HelpNext if menu.page == TitlePage::Controls => {
                if menu.help_page < 2 {
                    menu.help_page += 1;
                } else {
                    menu.page = TitlePage::Home;
                }
                true
            }
            TitleAction::HelpPrevious if menu.page == TitlePage::Controls => {
                menu.help_page = menu.help_page.saturating_sub(1);
                true
            }
            TitleAction::Back => {
                menu.page = if menu.page == TitlePage::Briefing {
                    TitlePage::Survivor
                } else {
                    TitlePage::Home
                };
                true
            }
            _ => false,
        };
        if applied {
            sfx.write(SfxEvent::Ui { confirm: false });
        }
    }
}

pub(super) fn render(
    mut commands: Commands,
    flow: Res<State<GameFlow>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    menu: Res<TitleMenu>,
    selected: Res<SelectedRole>,
    language: Res<Language>,
    save: Res<SaveStatus>,
    font: Res<UiFont>,
    mut images: Option<ResMut<Assets<Image>>>,
    mut assets: ResMut<TitleAssets>,
    mut cache: ResMut<TitleCache>,
    preferences: Option<Res<crate::settings::GamePreferences>>,
    endings_record: Option<Res<EndingsRecord>>,
    roots: Query<Entity, With<TitleRoot>>,
) {
    if flow.get() != &GameFlow::Title {
        return;
    }
    let key = RenderKey {
        viewport: viewport(&windows),
        menu: *menu,
        selected: *selected,
        language: *language,
        available: save.available,
        legacy_present: save.legacy_present,
        notice: save.notice.clone(),
        error: save.error.clone(),
        day_hours: preferences.as_ref().map_or(1, |p| p.day_hours),
        endings: endings_record.map(|r| r.clone()).unwrap_or_default(),
    };
    if cache.0.as_ref() == Some(&key) && !roots.is_empty() {
        return;
    }
    for root in &roots {
        commands.entity(root).despawn();
    }
    if let Some(images) = images.as_deref_mut() {
        if assets.plan.is_none() {
            assets.plan = Some(images.add(city_plan()));
        }
        if matches!(menu.page, TitlePage::Survivor | TitlePage::Briefing) {
            let page_start = menu.role_page * ROLES_PER_PAGE;
            let page_end = (page_start + ROLES_PER_PAGE).min(ROLES.len());
            let selected_idx = ROLES.iter().position(|r| r.id == selected.id).unwrap_or(0);
            for index in (page_start..page_end).chain(std::iter::once(selected_idx)) {
                if !assets
                    .portraits
                    .iter()
                    .any(|(i, g, _)| *i == index && *g == selected.gender)
                {
                    assets.portraits.push((
                        index,
                        selected.gender,
                        images.add(portrait::render(&ROLES[index], selected.gender)),
                    ));
                }
            }
        }
    }
    commands
        .spawn((
            TitleRoot,
            StateScoped(GameFlow::Title),
            Node {
                position_type: PositionType::Absolute,
                width: percent(100.0),
                height: percent(100.0),
                ..default()
            },
            BackgroundColor(Color::srgb(0.02, 0.02, 0.024)),
            GlobalZIndex(40),
            Pickable {
                should_block_lower: true,
                is_hoverable: true,
            },
        ))
        .with_children(|root| {
            if let Some(plan) = &assets.plan {
                root.spawn((
                    node(ScreenRect::new(0.0, 0.0, key.viewport.x, key.viewport.y)),
                    ImageNode::new(plan.clone()).with_mode(NodeImageMode::Stretch),
                ));
            }
            // `radial-gradient(circle, #2a1d14cc, #050506f0)` over the city.
            root.spawn((
                node(ScreenRect::new(0.0, 0.0, key.viewport.x, key.viewport.y)),
                BackgroundGradient::from(RadialGradient::new(
                    UiPosition::CENTER,
                    RadialGradientShape::FarthestCorner,
                    vec![
                        ColorStop::auto(Color::srgba(0.165, 0.114, 0.078, 0.8)),
                        ColorStop::auto(Color::srgba(0.02, 0.02, 0.024, 0.94)),
                    ],
                )),
            ));
            if menu.page == TitlePage::Home {
                render_home(root, &key, &font);
            } else {
                render_header(root, &key, &font);
                match menu.page {
                    TitlePage::Survivor => render_survivors(root, &key, &assets, &font),
                    TitlePage::Briefing => render_briefing(root, &key, &assets, &font),
                    TitlePage::Controls | TitlePage::About => render_information(root, &key, &font),
                    TitlePage::Endings => render_endings(root, &key, &font),
                    TitlePage::Home => {}
                }
            }
        });
    cache.0 = Some(key);
}

fn render_home(root: &mut ChildSpawnerCommands, key: &RenderKey, font: &UiFont) {
    let l = home_layout(key.viewport);
    let lang = key.language;
    languages(root, l.lang_zh, l.lang_en, lang, font);
    render_story(root, &l, lang, font);
    // The Web shows Continue only with a save, as the primary button.
    if key.available {
        button(
            root,
            l.continue_game,
            tr(lang, "繼續遊戲", "Continue game"),
            ButtonStyle::Primary,
            font,
        );
    }
    button(
        root,
        l.new_game,
        tr(lang, "新遊戲", "New game"),
        if key.available {
            ButtonStyle::Menu
        } else {
            ButtonStyle::Primary
        },
        font,
    );
    button(
        root,
        l.settings,
        tr(lang, "設定", "Settings"),
        ButtonStyle::Menu,
        font,
    );
    button(
        root,
        l.help,
        tr(lang, "操作說明", "Controls"),
        ButtonStyle::Menu,
        font,
    );
    button(
        root,
        l.endings,
        tr(lang, "結局", "Endings"),
        ButtonStyle::Menu,
        font,
    );
    button(
        root,
        l.about,
        tr(lang, "製作名單", "Credits"),
        ButtonStyle::Menu,
        font,
    );
    let notice = home_notice(key);
    if !notice.is_empty() {
        text_center(
            root,
            if key.available {
                l.notice
            } else {
                l.continue_game
            },
            &notice,
            12.0,
            KEYS,
            font,
        );
    }
    if l.keys.height() > 1.0 {
        text_center(
            root,
            l.keys,
            tr(
                lang,
                "Esc 開選單・按鍵可在「設定」中更改",
                "Esc opens the menu · Keys can be changed in Settings",
            ),
            13.0,
            KEYS,
            font,
        );
    }
}

const STORY_ZH: &str = "原因不明的感染讓萬華整區被封鎖。燈還亮著、水還有——但撐不了多久。\n你躲在萬華的巷弄裡：趁還有水電時囤貨，守住避難所，照顧一起住的人。\n搜刮物資、避開屍群和封鎖線上的武裝，一區一區接通街坊的互助路線。";
const STORY_EN: &str = "An outbreak nobody can explain has sealed Wanhua off. The lights are still on and the taps still run, but not for long.\nYou are hiding in its lanes: stock up while there is power and water, hold your shelter and look after the people who live with you.\nScavenge, keep clear of the infected and the armed men on the cordon, and reconnect the neighbourhood relief routes one area at a time.";

/// Lines `text` wraps to at `font` px in `width` (CJK full width).
fn wrapped(text: &str, font: f32, width: f32) -> f32 {
    text.split('\n')
        .map(|line| {
            let units: f32 = line
                .chars()
                .map(|ch| if ch.is_ascii() { 0.56 } else { 1.0 })
                .sum();
            (units * font / width.max(40.0)).ceil().max(1.0)
        })
        .sum()
}

/// The Web's `#title` block: shield, spaced gold title with a red glow,
/// subtitle and the story, centred. Shrinks until it fits.
fn render_story(root: &mut ChildSpawnerCommands, l: &HomeLayout, lang: Language, font: &UiFont) {
    let s = l.story;
    let title = tr(lang, "保衛台北：屍城", "DEFEND TAIPEI: ZOMBIE");
    let story = tr(lang, STORY_ZH, STORY_EN);
    let ending = tr(lang, "死亡即永久結束。", "Death is permanent.");
    let chars = title.chars().count() as f32;
    let (glyph, spacing) = if lang == Language::En {
        (0.64, 0.08)
    } else {
        (1.0, 0.19)
    };
    // Each glyph plus the spacing after it, the left padding that balances
    // the trailing spacing, and a margin for the font's own side bearings.
    let max_title = s.width() * 0.94 / (chars * glyph + (chars + 1.0) * spacing);
    let para_w = s.width().min(620.0);
    let fits = |logo: bool, title_f: f32, body: f32, line: f32| {
        let lines = wrapped(story, body, para_w) + 1.0;
        let height = if logo { 46.0 } else { 0.0 } + title_f * 1.3 + 40.0 + lines * body * line;
        height <= s.height()
    };
    let base = l.title_font.min(max_title);
    // The story gives way before the title does.
    let (logo, title_f, body, line) = [
        (l.logo, base, l.body_font, 1.8),
        (false, base, l.body_font, 1.6),
        (false, base, l.body_font.min(13.0), 1.5),
        (false, base, 12.0, 1.4),
        (false, base * 0.85, 12.0, 1.4),
        (false, base * 0.7, 11.0, 1.3),
    ]
    .into_iter()
    .find(|&(logo, t, b, h)| fits(logo, t, b, h))
    .unwrap_or((false, base * 0.6, 11.0, 1.25));
    root.spawn(Node {
        flex_direction: FlexDirection::Column,
        justify_content: JustifyContent::Center,
        align_items: AlignItems::Center,
        ..node(s)
    })
    .with_children(|column| {
        if logo {
            column.spawn((
                Node {
                    width: px(30.0),
                    height: px(36.0),
                    margin: UiRect::bottom(px(10.0)),
                    border: UiRect::all(px(2.0)),
                    border_radius: BorderRadius {
                        top_left: px(5.0).into(),
                        top_right: px(5.0).into(),
                        bottom_left: px(15.0).into(),
                        bottom_right: px(15.0).into(),
                    },
                    ..default()
                },
                BackgroundColor(WEB_RED),
                BorderColor::all(WEB_ORANGE),
                BoxShadow::new(
                    WEB_ORANGE.with_alpha(0.55),
                    px(0.0),
                    px(0.0),
                    px(0.0),
                    px(14.0),
                ),
            ));
        }
        let gap = title_f * spacing;
        // The glow fades out in the room beside the title; a clip would
        // cut it into a box on a narrow phone.
        let title_w = title_f * (chars * glyph + (chars + 1.0) * spacing);
        let glow = ((s.width() - title_w) / 2.0 + 12.0).clamp(8.0, 30.0);
        column.spawn((
            Node {
                padding: UiRect::left(px(gap)),
                ..default()
            },
            Text::new(title),
            TextFont::from_font_size(FontSize::Px(title_f)).with_font(font.0.clone()),
            bevy::text::LetterSpacing::Px(gap),
            TextColor(TITLE_GOLD),
            TextShadow {
                offset: Vec2::new(0.0, 2.0),
                color: Color::srgba(0.67, 0.2, 0.2, 0.6),
            },
            BoxShadow::new(
                Color::srgba(0.67, 0.2, 0.2, 0.14),
                px(0.0),
                px(0.0),
                px(-title_f * 0.3),
                px(glow),
            ),
            TextLayout::new(Justify::Center, LineBreak::NoWrap),
        ));
        column.spawn((
            Node {
                margin: UiRect::new(px(0.0), px(0.0), px(4.0), px(16.0)),
                ..default()
            },
            Text::new(format!(
                "{} · v{}",
                tr(lang, "萬華封鎖區", "Wanhua Cordon"),
                env!("CARGO_PKG_VERSION")
            )),
            TextFont::from_font_size(FontSize::Px(15.0)).with_font(font.0.clone()),
            TextColor(SUBTITLE),
        ));
        column
            .spawn((
                Node {
                    max_width: px(para_w),
                    ..default()
                },
                Text::new(story),
                TextFont::from_font_size(FontSize::Px(body)).with_font(font.0.clone()),
                bevy::text::LineHeight::RelativeToFont(line),
                TextColor(STORY),
                TextLayout::justify(Justify::Center),
            ))
            .with_child((
                TextSpan::new(format!("\n{ending}")),
                TextFont::from_font_size(FontSize::Px(body)).with_font(font.0.clone()),
                TextColor(TITLE_GOLD),
            ));
    });
}

/// Save errors and notices; a kept Wave 1 save is always mentioned.
fn home_notice(key: &RenderKey) -> String {
    let mut parts: Vec<&str> = Vec::new();
    if let Some(error) = key.error.as_deref() {
        parts.push(error);
    } else if !key.notice.is_empty() {
        parts.push(&key.notice);
    }
    if key.legacy_present {
        parts.push(tr(
            key.language,
            "第一波存檔已保留，跟這裡分開。",
            "Wave 1 save retained, kept apart from this one.",
        ));
    }
    parts.join("　")
}

fn render_header(root: &mut ChildSpawnerCommands, key: &RenderKey, font: &UiFont) {
    let l = title_layout(key.viewport);
    let lang = key.language;
    text(
        root,
        ScreenRect::new(
            l.frame.min.x,
            l.frame.min.y + 5.0,
            (l.lang_zh.min.x - l.frame.min.x - 8.0).max(120.0),
            22.0,
        ),
        tr(lang, "保衛台北：屍城", "DEFEND TAIPEI: ZOMBIE"),
        if lang == Language::En { 11.0 } else { 12.0 },
        TITLE_GOLD,
        font,
    );
    languages(root, l.lang_zh, l.lang_en, lang, font);
    let heading = match key.menu.page {
        TitlePage::Survivor => tr(lang, "選擇你的倖存者", "Choose your survivor"),
        TitlePage::Briefing => tr(lang, "出發前確認", "Before you set out"),
        TitlePage::Controls => tr(lang, "操作說明", "Controls"),
        TitlePage::Endings => tr(lang, "結局", "Endings"),
        _ => tr(lang, "製作名單／關於", "Credits / About"),
    };
    text(root, l.heading, heading, l.heading_font, PAPER, font);
    let steps = match key.menu.page {
        TitlePage::Survivor => tr(lang, "1 / 2　角色", "1 / 2  Survivor"),
        TitlePage::Briefing => tr(lang, "2 / 2　出發", "2 / 2  Departure"),
        TitlePage::Controls => match key.menu.help_page {
            0 => tr(lang, "1 / 3　移動與戰鬥", "1 / 3  Moving and fighting"),
            1 => tr(lang, "2 / 3　搜刮與生存", "2 / 3  Scavenging and survival"),
            _ => tr(lang, "3 / 3　存檔與續玩", "3 / 3  Saving and returning"),
        },
        _ => "",
    };
    text(root, l.steps, steps, 12.0, KEYS, font);
    line(
        root,
        ScreenRect::new(l.steps.min.x, l.steps.max.y + 5.0, l.steps.width(), 1.0),
        LINE,
    );
}
fn render_survivors(
    root: &mut ChildSpawnerCommands,
    key: &RenderKey,
    assets: &TitleAssets,
    font: &UiFont,
) {
    let l = title_layout(key.viewport);
    let lang = key.language;
    let male_label = if lang == Language::En && l.male.width() < 76.0 {
        format!("M ({})", ROLES.len())
    } else {
        format!("{} ({})", Gender::Male.label(lang), ROLES.len())
    };
    let female_label = if lang == Language::En && l.female.width() < 76.0 {
        format!("F ({})", ROLES.len())
    } else {
        format!("{} ({})", Gender::Female.label(lang), ROLES.len())
    };
    button(
        root,
        l.male,
        &male_label,
        if key.selected.gender == Gender::Male {
            ButtonStyle::Selected
        } else {
            ButtonStyle::Quiet
        },
        font,
    );
    button(
        root,
        l.female,
        &female_label,
        if key.selected.gender == Gender::Female {
            ButtonStyle::Selected
        } else {
            ButtonStyle::Quiet
        },
        font,
    );
    let total_pages = ROLES.len().div_ceil(ROLES_PER_PAGE);
    let page = key.menu.role_page.min(total_pages.saturating_sub(1));
    button(root, l.page_prev, "◀", ButtonStyle::Quiet, font);
    text_center(
        root,
        l.page_label,
        &format!("{}/{total_pages}", page + 1),
        13.0,
        PAPER,
        font,
    );
    button(root, l.page_next, "▶", ButtonStyle::Quiet, font);
    let base = page * ROLES_PER_PAGE;
    for (slot, rect) in l.roles.iter().copied().enumerate() {
        let index = base + slot;
        let Some(role) = ROLES.get(index) else {
            continue;
        };
        let selected = key.selected.id == role.id;
        panel(
            root,
            rect,
            if selected {
                Color::srgba(0.91, 0.41, 0.11, 0.16)
            } else {
                Color::srgba(0.0, 0.0, 0.0, 0.4)
            },
            if selected { WEB_ORANGE } else { LINE },
        );
        let tall = rect.height() >= 96.0;
        let thumb_h = if tall {
            (rect.height() - 45.0).min(140.0)
        } else {
            (rect.height() - 10.0).min(50.0)
        };
        let thumb_w = thumb_h * 160.0 / 208.0;
        let thumb = ScreenRect::new(
            if tall {
                rect.center().x - thumb_w * 0.5
            } else {
                rect.min.x + 3.0
            },
            rect.min.y + 3.0,
            thumb_w,
            thumb_h,
        );
        portrait_node(root, assets, index, key.selected.gender, thumb);
        if tall {
            text_center(
                root,
                ScreenRect::new(
                    rect.min.x + 5.0,
                    rect.max.y - 41.0,
                    rect.width() - 10.0,
                    20.0,
                ),
                role.given(key.selected.gender, lang),
                14.0,
                PAPER,
                font,
            );
            text_center(
                root,
                ScreenRect::new(
                    rect.min.x + 4.0,
                    rect.max.y - 20.0,
                    rect.width() - 8.0,
                    17.0,
                ),
                role_short(role, lang),
                11.0,
                if selected { TITLE_GOLD } else { MUTED },
                font,
            );
        } else {
            let tx = thumb.max.x + 4.0;
            let tw = rect.max.x - tx - 4.0;
            text(
                root,
                ScreenRect::new(tx, rect.min.y + 6.0, tw, rect.height() - 11.0),
                &format!(
                    "{}\n{}",
                    role.given(key.selected.gender, lang),
                    role_short(role, lang)
                ),
                if tw < 65.0 { 10.0 } else { 11.0 },
                PAPER,
                font,
            );
        }
        if selected {
            line(
                root,
                ScreenRect::new(rect.min.x + 1.0, rect.min.y + 1.0, 3.0, rect.height() - 2.0),
                WEB_ORANGE,
            );
        }
    }
    profile(root, l.detail, key, assets, font);
    button(
        root,
        l.back,
        tr(lang, "← 返回", "← Back"),
        ButtonStyle::Quiet,
        font,
    );
    button(
        root,
        l.start,
        tr(lang, "下一步  →", "Next  →"),
        ButtonStyle::Primary,
        font,
    );
    if key.available {
        text(
            root,
            l.save_status,
            tr(
                lang,
                "出發後，新的一局會取代目前的存檔。",
                "Once you set out, the new run replaces your current save.",
            ),
            11.0,
            KEYS,
            font,
        );
    }
}

fn profile(
    root: &mut ChildSpawnerCommands,
    rect: ScreenRect,
    key: &RenderKey,
    assets: &TitleAssets,
    font: &UiFont,
) {
    let role = key.selected.role();
    let lang = key.language;
    panel(root, rect, Color::srgba(0.0, 0.0, 0.0, 0.35), LINE);
    let x = rect.min.x + 12.0;
    let width = rect.width() - 24.0;
    let mut y = rect.min.y + 8.0;
    if rect.height() > 280.0 {
        y += 6.0;
        let index = ROLES.iter().position(|r| r.id == role.id).unwrap_or(0);
        portrait_node(
            root,
            assets,
            index,
            key.selected.gender,
            ScreenRect::new(rect.center().x - 55.0, y, 110.0, 143.0),
        );
        y += 148.0;
        text(
            root,
            ScreenRect::new(x, y, width, 56.0),
            role.blurb(lang),
            12.0,
            MUTED,
            font,
        );
        y += 62.0;
    }
    text(
        root,
        ScreenRect::new(x, y, width, 24.0),
        &identity(role, key.selected.gender, lang),
        if width < 220.0 { 12.0 } else { 14.0 },
        PAPER,
        font,
    );
    y += 27.0;
    let trait_h = if width < 220.0 { 31.0 } else { 20.0 };
    text(
        root,
        ScreenRect::new(x, y, width, trait_h),
        &role.skill_summary(lang),
        11.0,
        TITLE_GOLD,
        font,
    );
    y += trait_h + 4.0;
    if (130.0..=280.0).contains(&rect.height()) && width >= 250.0 {
        text(
            root,
            ScreenRect::new(x, y, width, 32.0),
            role.blurb(lang),
            11.0,
            MUTED,
            font,
        );
        y += 35.0;
    }
    text(
        root,
        ScreenRect::new(x, y, width, (rect.max.y - y - 6.0).max(16.0)),
        &format!(
            "{} {}",
            tr(lang, "物資：", "KIT:"),
            supplies(role, lang, " · ")
        ),
        10.0,
        MUTED,
        font,
    );
}

fn render_briefing(
    root: &mut ChildSpawnerCommands,
    key: &RenderKey,
    assets: &TitleAssets,
    font: &UiFont,
) {
    let title = title_layout(key.viewport);
    let l = brief_layout(key.viewport);
    let lang = key.language;
    let role = key.selected.role();
    let index = ROLES.iter().position(|r| r.id == role.id).unwrap_or(0);
    panel(root, l.identity, Color::srgba(0.0, 0.0, 0.0, 0.4), LINE);
    let portrait_h = (l.identity.height() - 18.0).min(190.0);
    let portrait_w = portrait_h * 160.0 / 208.0;
    portrait_node(
        root,
        assets,
        index,
        key.selected.gender,
        ScreenRect::new(
            l.identity.min.x + 5.0,
            l.identity.min.y + 10.0,
            portrait_w,
            portrait_h,
        ),
    );
    let x = l.identity.min.x + portrait_w + 14.0;
    let width = l.identity.max.x - x - 12.0;
    text(
        root,
        ScreenRect::new(x, l.identity.min.y + 14.0, width, 16.0),
        tr(lang, "你的倖存者", "YOUR SURVIVOR"),
        10.0,
        GOLD,
        font,
    );
    let name_f = if title.compact { 17.0 } else { 22.0 };
    text(
        root,
        ScreenRect::new(x, l.identity.min.y + 39.0, width, 58.0),
        &format!(
            "{}\n{}",
            role.given(key.selected.gender, lang),
            role_short(role, lang)
        ),
        name_f,
        PAPER,
        font,
    );
    if l.identity.height() >= 150.0 {
        // Right under the two name lines, so a narrow card keeps room for
        // the whole description.
        let top = l.identity.min.y + 39.0 + name_f * 2.6 + 6.0;
        text(
            root,
            ScreenRect::new(x, top, width, l.identity.max.y - top - 8.0),
            &format!(
                "{}\n{}",
                identity(role, key.selected.gender, lang),
                role.blurb(lang)
            ),
            if title.compact { 11.0 } else { 12.0 },
            MUTED,
            font,
        );
    }
    panel(root, l.supplies, Color::srgba(0.0, 0.0, 0.0, 0.35), LINE);
    let r = l.supplies;
    let x = r.min.x + 14.0;
    let width = r.width() - 28.0;
    let short = r.height() < 205.0;
    text(
        root,
        ScreenRect::new(x, r.min.y + 12.0, width, 18.0),
        tr(lang, "出發資訊", "DEPARTURE BRIEF"),
        11.0,
        GOLD,
        font,
    );
    text(
        root,
        ScreenRect::new(x, r.min.y + 38.0, width, if short { 40.0 } else { 56.0 }),
        &departure_summary(lang, key.day_hours, short),
        if short { 11.0 } else { 12.0 },
        PAPER,
        font,
    );
    let kit_y = r.min.y + if short { 82.0 } else { 105.0 };
    text(
        root,
        ScreenRect::new(x, kit_y, width, r.max.y - kit_y - 12.0),
        &format!(
            "{}\n{}",
            tr(lang, "初始背包", "STARTING KIT"),
            supplies(role, lang, if short { " · " } else { "\n" })
        ),
        if short { 11.0 } else { 13.0 },
        GOLD,
        font,
    );
    text(
        root,
        l.notice,
        if key.available {
            tr(
                lang,
                "出發將取代本世界存檔；死亡會結束本局。",
                "Replaces this world's save. Death ends this run.",
            )
        } else if key.legacy_present {
            tr(
                lang,
                "第一波存檔保留；新局另行儲存。",
                "Wave 1 save kept. New run saves separately.",
            )
        } else {
            tr(
                lang,
                "離開遊戲可儲存；死亡會結束本局。",
                "You can save and leave. Death ends this run.",
            )
        },
        10.0,
        MUTED,
        font,
    );
    button(
        root,
        title.back,
        tr(lang, "← 上一步", "← Back"),
        ButtonStyle::Quiet,
        font,
    );
    button(
        root,
        title.start,
        tr(lang, "出發  ▶", "Set out  ▶"),
        ButtonStyle::Primary,
        font,
    );
}

fn departure_summary(lang: Language, day_hours: u8, short: bool) -> String {
    let zones = crate::story::WANHUA_DISTRICTS.len();
    let hours = if day_hours == 1 { "hour" } else { "hours" };
    match (lang, short) {
        (Language::ZhTw, true) => {
            format!("目標：接通 {zones} 個互助區。\n一天 = 現實 {day_hours} 小時（1×）。")
        }
        (Language::En, true) => {
            format!("Goal: reconnect {zones} aid zones.\nOne day = {day_hours} real {hours} at 1×.")
        }
        (Language::ZhTw, false) => format!(
            "找物資，照顧一起住的人。夜裡屍群會撞門。\n目標：接通 {zones} 個互助區。\n一天 = 現實 {day_hours} 小時（1×）。"
        ),
        (Language::En, false) => format!(
            "Find supplies and look after the people with you.\nGoal: reconnect {zones} aid zones.\nOne day = {day_hours} real {hours} at 1×."
        ),
    }
}

fn render_information(root: &mut ChildSpawnerCommands, key: &RenderKey, font: &UiFont) {
    let l = title_layout(key.viewport);
    let lang = key.language;
    let rect = information_rect(&l);
    panel(root, rect, Color::srgba(0.0, 0.0, 0.0, 0.35), LINE);
    let about;
    let content = if key.menu.page == TitlePage::About {
        about = format!(
            "{}　v{}\n\n{}\n{}\n\n{}\n\n{}",
            tr(lang, "保衛台北：屍城", "Defend Taipei: Zombie"),
            env!("CARGO_PKG_VERSION"),
            BUILD_SCOPE.text(lang),
            tr(
                lang,
                "虛構作品。感染的原因與日期不明；人物、團體、商店與品牌皆為虛構，如有雷同純屬巧合。",
                "A work of fiction. The outbreak's cause and date are unknown; all people, groups, shops and brands are fictional.",
            ),
            tr(
                lang,
                "地圖資料 © OpenStreetMap contributors（ODbL）\n引擎：Rust・Bevy\n字型：Noto Sans CJK TC（SIL OFL）\n槍聲錄音：Free Firearm Sound Library／rubberduck（CC0）",
                "Map data © OpenStreetMap contributors (ODbL)\nEngine: Rust · Bevy\nFont: Noto Sans CJK TC (SIL OFL)\nGunshots: Free Firearm Sound Library / rubberduck (CC0)",
            ),
            tr(
                lang,
                "設計與開發：DefendTaipei-Lab",
                "Design and development: DefendTaipei-Lab",
            ),
        );
        about.as_str()
    } else {
        help_page_text(key.menu.help_page, lang)
    };
    let font_size = if key.viewport.y < 500.0 {
        11.0
    } else if key.viewport.y < 700.0 {
        12.0
    } else {
        15.0
    };
    if key.viewport.y < 500.0 {
        let sections: Vec<_> = content.split("\n\n").collect();
        let columns: Vec<String> = if key.menu.page == TitlePage::About {
            vec![sections[..2].join("\n"), sections[2..].join("\n")]
        } else {
            sections.iter().map(|s| (*s).to_owned()).collect()
        };
        let gap = 20.0;
        let column_width =
            (rect.width() - 32.0 - gap * (columns.len() - 1) as f32) / columns.len() as f32;
        for (index, content) in columns.iter().enumerate() {
            text(
                root,
                ScreenRect::new(
                    rect.min.x + 16.0 + index as f32 * (column_width + gap),
                    rect.min.y + 12.0,
                    column_width,
                    rect.height() - 24.0,
                ),
                content,
                font_size,
                PAPER,
                font,
            );
        }
    } else {
        text(
            root,
            ScreenRect::new(
                rect.min.x + 16.0,
                rect.min.y + 14.0,
                rect.width() - 32.0,
                rect.height() - 28.0,
            ),
            content,
            font_size,
            PAPER,
            font,
        );
    }
    button(
        root,
        l.back,
        if key.menu.page == TitlePage::Controls && key.menu.help_page > 0 {
            tr(lang, "← 上一頁", "← Previous")
        } else {
            tr(lang, "← 返回", "← Back")
        },
        ButtonStyle::Quiet,
        font,
    );
    button(
        root,
        l.start,
        if key.menu.page == TitlePage::Controls && key.menu.help_page < 2 {
            tr(lang, "下一頁  →", "Next  →")
        } else {
            tr(lang, "返回主選單", "Back to menu")
        },
        ButtonStyle::Primary,
        font,
    );
}

/// The Web's endings list: reached ones by name and day, the rest locked
/// with a hint.
fn render_endings(root: &mut ChildSpawnerCommands, key: &RenderKey, font: &UiFont) {
    let l = title_layout(key.viewport);
    let lang = key.language;
    let rect = information_rect(&l);
    let gap = 10.0;
    let footer = 24.0;
    let count = endings::LISTED.len() as f32;
    let card_h = ((rect.height() - footer - gap * (count + 1.0)) / count).min(104.0);
    let mut y = rect.min.y + gap;
    for (_, ending) in endings::LISTED {
        let card = ScreenRect::new(rect.min.x, y, rect.width(), card_h);
        let reached = key.endings.get(ending);
        panel(
            root,
            card,
            if reached.is_some() {
                Color::srgba(0.91, 0.41, 0.11, 0.12)
            } else {
                Color::srgba(0.0, 0.0, 0.0, 0.35)
            },
            if reached.is_some() { WEB_ORANGE } else { LINE },
        );
        let x = card.min.x + 16.0;
        let width = card.width() - 32.0;
        let title_h = if card_h < 70.0 { 22.0 } else { 28.0 };
        text(
            root,
            ScreenRect::new(x, card.min.y + 10.0, width, title_h),
            if reached.is_some() {
                endings::name(ending, lang)
            } else {
                "？？？"
            },
            if card_h < 70.0 { 15.0 } else { 18.0 },
            if reached.is_some() { TITLE_GOLD } else { MUTED },
            font,
        );
        let detail = match (reached, lang) {
            (Some(r), Language::ZhTw) if r.n > 1 => format!("第 {} 天達成（{} 次）", r.day, r.n),
            (Some(r), Language::ZhTw) => format!("第 {} 天達成", r.day),
            (Some(r), Language::En) if r.n > 1 => {
                format!("Reached on day {} ({} times)", r.day, r.n)
            }
            (Some(r), Language::En) => format!("Reached on day {}", r.day),
            (None, _) => endings::hint(ending, lang).to_owned(),
        };
        text(
            root,
            ScreenRect::new(
                x,
                card.min.y + 12.0 + title_h,
                width,
                (card_h - title_h - 18.0).max(16.0),
            ),
            &detail,
            if card_h < 70.0 { 12.0 } else { 14.0 },
            PAPER,
            font,
        );
        y += card_h + gap;
    }
    text(
        root,
        ScreenRect::new(rect.min.x, rect.max.y - footer, rect.width(), footer),
        &match lang {
            Language::ZhTw => format!("已達成 {} / {}", key.endings.count(), endings::LISTED.len()),
            Language::En => format!(
                "Reached {} / {}",
                key.endings.count(),
                endings::LISTED.len()
            ),
        },
        13.0,
        KEYS,
        font,
    );
    button(
        root,
        l.back,
        tr(lang, "← 返回", "← Back"),
        ButtonStyle::Quiet,
        font,
    );
    button(
        root,
        l.start,
        tr(lang, "返回主選單", "Back to menu"),
        ButtonStyle::Primary,
        font,
    );
}

/// The panel under the heading on the information pages.
fn information_rect(l: &TitleLayout) -> ScreenRect {
    ScreenRect::new(
        l.frame.min.x,
        l.steps.max.y + 16.0,
        l.frame.width(),
        l.save_status.min.y - l.steps.max.y - 28.0,
    )
}

/// The three controls pages, shared by the title and the pause menu.
pub(super) fn help_page_text(page: usize, lang: Language) -> &'static str {
    match page {
        0 => tr(
            lang,
            "移動\n拖曳左側搖桿；推到底可奔跑。\n\n戰鬥\n按住「打」攻擊；槍械需要對應彈藥。\n點「蹲」降低姿態，善用牆角與掩蔽物。\n\n視角\n雙指縮放；可隨時旋轉手機。\n預設：WASD 移動、C 蹲低、左鍵攻擊。\n設定 → 遊戲 → 操作可改按鍵與按鈕大小。",
            "MOVE\nDrag the left pad. Full deflection runs.\n\nFIGHT\nHold Attack. Guns need matching ammunition.\nTap Crouch and use corners and cover.\n\nCAMERA\nPinch to zoom; rotate your phone freely.\nDefaults: WASD move, C crouch, left mouse fire.\nSettings → Game → Controls: keys and button size.",
        ),
        1 => tr(
            lang,
            "搜刮\n接近物資箱、倒下的敵人或門，點「互動」。\n\n照顧自己\n從「背包」裝備、飲食、包紮或睡眠。\n加速時間時，附近的危險會讓你停下。\n\n避難所\n把食物、水與藥品存入共同存糧。\n清晨六點結算；記得留夠大家的份。",
            "SCAVENGE\nApproach a box, fallen enemy or door; tap Interact.\n\nLOOK AFTER YOURSELF\nOpen Bag to equip, eat, drink, treat wounds or sleep.\nNearby danger cancels accelerated time.\n\nSHELTER\nDeposit food, water and medicine in shared stock.\nDaily needs settle at 06:00. Leave enough for everyone.",
        ),
        _ => tr(
            lang,
            "儲存\n遊戲會定期自動儲存。\n面板裡也有「儲存」按鈕。\n\n離開與繼續\n暫停後選「儲存並返回主選單」。\n下次從「繼續遊戲」回到原來的位置。\n\n只有一條命\n新局會取代目前的存檔，第一波的存檔另外保留。\n死亡即永久結束，存檔會刪除。",
            "SAVE\nThe game saves itself every so often.\nPanels also have a Save button.\n\nLEAVE AND RETURN\nPause, then choose Save and return to menu.\nContinue puts you back where you were.\n\nONE LIFE\nA new run replaces the current save; the Wave 1 save is kept apart.\nDeath is permanent and deletes the save.",
        ),
    }
}

fn identity(role: &Role, gender: Gender, lang: Language) -> String {
    format!(
        "{} · {} · {}{}",
        role.given(gender, lang),
        gender.label(lang),
        role.age_of(gender),
        tr(lang, " 歲", " years")
    )
}

fn supplies(role: &Role, lang: Language, separator: &str) -> String {
    role.inv
        .iter()
        .map(|(id, count)| {
            format!(
                "{} ×{}",
                item(id).map_or(*id, |item| item.name(lang)),
                count
            )
        })
        .collect::<Vec<_>>()
        .join(separator)
}

fn role_short(role: &Role, lang: Language) -> &'static str {
    match role.id {
        "tech" => tr(lang, "水電師傅", "Technician"),
        "jp" => tr(lang, "日籍駐在員", "Expat engineer"),
        "courier" => tr(lang, "外送員", "Courier"),
        "reservist" => tr(lang, "退伍義務役", "Reservist"),
        "chef" => tr(lang, "夜市攤販", "Vendor"),
        "doctor" => tr(lang, "外科醫師", "Surgeon"),
        "mechanic" => tr(lang, "機車行老闆", "Mechanic"),
        "reporter" => tr(lang, "新聞記者", "Reporter"),
        "coach" => tr(lang, "健身教練", "Coach"),
        "pharmacist" => tr(lang, "社區藥師", "Pharmacist"),
        "droneop" => tr(lang, "無人機飛手", "Drone pilot"),
        "mountaineer" => tr(lang, "山岳嚮導", "Mountain guide"),
        _ => role.name(lang),
    }
}

fn portrait_node(
    root: &mut ChildSpawnerCommands,
    assets: &TitleAssets,
    role: usize,
    gender: Gender,
    rect: ScreenRect,
) {
    if let Some((_, _, image)) = assets
        .portraits
        .iter()
        .find(|(i, g, _)| *i == role && *g == gender)
    {
        root.spawn((node(rect), ImageNode::new(image.clone())));
    }
}

fn languages(
    root: &mut ChildSpawnerCommands,
    zh: ScreenRect,
    en: ScreenRect,
    lang: Language,
    font: &UiFont,
) {
    button(
        root,
        zh,
        "繁中",
        if lang == Language::ZhTw {
            ButtonStyle::Selected
        } else {
            ButtonStyle::Quiet
        },
        font,
    );
    button(
        root,
        en,
        "EN",
        if lang == Language::En {
            ButtonStyle::Selected
        } else {
            ButtonStyle::Quiet
        },
        font,
    );
}

#[derive(Clone, Copy)]
enum ButtonStyle {
    /// `#tmenu button.pri`.
    Primary,
    /// The Web title's other buttons.
    Menu,
    Quiet,
    Selected,
}

fn button(
    root: &mut ChildSpawnerCommands,
    rect: ScreenRect,
    label: &str,
    style: ButtonStyle,
    font: &UiFont,
) {
    let (bg, fg, border) = match style {
        ButtonStyle::Primary => (WEB_ORANGE, Color::WHITE, WEB_ORANGE),
        ButtonStyle::Menu => (WEB_RED, Color::WHITE, WEB_RED),
        ButtonStyle::Selected => (Color::srgba(0.91, 0.41, 0.11, 0.2), TITLE_GOLD, WEB_ORANGE),
        ButtonStyle::Quiet => (Color::srgba(0.0, 0.0, 0.0, 0.4), PAPER, LINE),
    };
    panel(root, rect, bg, border);
    text_center(
        root,
        ScreenRect::new(
            rect.min.x + 5.0,
            rect.min.y + 3.0,
            rect.width() - 10.0,
            rect.height() - 6.0,
        ),
        label,
        if rect.height() <= 36.0 {
            13.0
        } else if rect.height() <= 48.0 {
            15.0
        } else {
            18.0
        },
        fg,
        font,
    );
}

fn panel(root: &mut ChildSpawnerCommands, rect: ScreenRect, background: Color, border: Color) {
    root.spawn((
        Node {
            border: UiRect::all(px(1.0)),
            border_radius: BorderRadius::all(px(6.0)),
            ..node(rect)
        },
        BackgroundColor(background),
        BorderColor::all(border),
    ));
}

fn line(root: &mut ChildSpawnerCommands, rect: ScreenRect, color: Color) {
    root.spawn((node(rect), BackgroundColor(color)));
}

fn text(
    root: &mut ChildSpawnerCommands,
    rect: ScreenRect,
    value: &str,
    size: f32,
    color: Color,
    font: &UiFont,
) {
    root.spawn((
        node(rect),
        Text::new(value),
        TextFont::from_font_size(FontSize::Px(size)).with_font(font.0.clone()),
        TextColor(color),
        TextLayout::justify(Justify::Left),
    ));
}

fn text_center(
    root: &mut ChildSpawnerCommands,
    rect: ScreenRect,
    value: &str,
    size: f32,
    color: Color,
    font: &UiFont,
) {
    root.spawn(Node {
        justify_content: JustifyContent::Center,
        align_items: AlignItems::Center,
        ..node(rect)
    })
    .with_children(|parent| {
        parent.spawn((
            Node {
                max_width: percent(100.0),
                ..default()
            },
            Text::new(value),
            TextFont::from_font_size(FontSize::Px(size)).with_font(font.0.clone()),
            TextColor(color),
            TextLayout::justify(Justify::Center),
        ));
    });
}

fn node(rect: ScreenRect) -> Node {
    Node {
        position_type: PositionType::Absolute,
        left: px(rect.min.x),
        top: px(rect.min.y),
        width: px(rect.width()),
        height: px(rect.height()),
        ..default()
    }
}

fn viewport(windows: &Query<&Window, With<PrimaryWindow>>) -> Vec2 {
    windows
        .iter()
        .next()
        .map(|w| Vec2::new(w.width(), w.height()))
        .unwrap_or(Vec2::new(1280.0, 720.0))
}

/// The real Wanhua street plan, subdued behind the menu. Deterministic and built once.
fn city_plan() -> Image {
    use crate::map::canvas::{Canvas, rgba};
    let mut c = Canvas::new(640, 640);
    for y in 0..640 {
        for x in 0..640 {
            let noise = (((x * 73 + y * 151) ^ (x * y + 19)) % 17) as f32 / 2550.0;
            let glow = (1.0
                - Vec2::new((x as f32 - 520.0) / 650.0, (y as f32 - 210.0) / 600.0).length())
            .max(0.0);
            c.px[y * 640 + x] = [
                0.045 + glow * 0.025 + noise,
                0.052 + glow * 0.024 + noise,
                0.049 + glow * 0.017 + noise,
                1.0,
            ];
        }
    }
    let world = crate::map::world();
    let project = |p: Vec2| {
        (
            (p.x - world.min.x) / (world.max.x - world.min.x) * 640.0,
            (p.y - world.min.y) / (world.max.y - world.min.y) * 640.0,
        )
    };
    for road in &world.roads {
        let points: Vec<_> = road.p.iter().map(|p| project(*p)).collect();
        c.polyline(
            &points,
            (road.w * 0.24).clamp(0.5, 3.0),
            rgba(
                163.0,
                151.0,
                111.0,
                if road.w > 12.0 { 0.12 } else { 0.045 },
            ),
        );
    }
    c.to_image(true, false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::state::app::StatesPlugin;

    fn app(available: bool) -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, StatesPlugin))
            .insert_state(GameFlow::Title)
            .init_resource::<TitleMenu>()
            .init_resource::<SelectedRole>()
            .init_resource::<Language>()
            .insert_resource(SaveStatus {
                available,
                ..default()
            })
            .add_message::<TitleAction>()
            .add_message::<StartGame>()
            .add_message::<ContinueGame>()
            .add_message::<SfxEvent>()
            .add_systems(Update, apply_actions);
        app
    }

    fn act(app: &mut App, action: TitleAction) {
        app.world_mut().write_message(action);
        app.update();
    }

    #[test]
    fn selection_and_back_never_start_or_overwrite_a_saved_run() {
        let mut app = app(true);
        act(&mut app, TitleAction::Depart);
        assert!(app.world().resource::<Messages<StartGame>>().is_empty());
        act(&mut app, TitleAction::NewGame);
        act(&mut app, TitleAction::Role(3));
        act(&mut app, TitleAction::Gender(Gender::Female));
        act(&mut app, TitleAction::Next);
        assert_eq!(
            app.world().resource::<TitleMenu>().page,
            TitlePage::Briefing
        );
        assert!(app.world().resource::<Messages<StartGame>>().is_empty());
        assert!(app.world().resource::<SaveStatus>().available);
        act(&mut app, TitleAction::Back);
        assert_eq!(
            app.world().resource::<TitleMenu>().page,
            TitlePage::Survivor
        );
        act(&mut app, TitleAction::Next);
        act(&mut app, TitleAction::Depart);
        assert_eq!(app.world().resource::<Messages<StartGame>>().len(), 1);
        assert_eq!(app.world().resource::<SelectedRole>().id, "nurse");
        assert_eq!(
            app.world().resource::<SelectedRole>().gender,
            Gender::Female
        );
    }

    #[test]
    fn continue_only_loads_an_available_save_from_home() {
        for (available, legacy_present) in
            [(false, false), (false, true), (true, false), (true, true)]
        {
            let mut app = app(available);
            app.world_mut().resource_mut::<SaveStatus>().legacy_present = legacy_present;
            act(&mut app, TitleAction::Continue);
            assert_eq!(
                app.world().resource::<Messages<ContinueGame>>().is_empty(),
                !available
            );
            assert!(app.world().resource::<Messages<StartGame>>().is_empty());
            app.world_mut()
                .resource_mut::<Messages<ContinueGame>>()
                .clear();
            act(&mut app, TitleAction::NewGame);
            act(&mut app, TitleAction::Continue);
            assert!(app.world().resource::<Messages<ContinueGame>>().is_empty());
        }
    }

    #[test]
    fn legacy_notice_remains_visible_when_the_active_slot_has_an_error() {
        for language in [Language::ZhTw, Language::En] {
            let mut key = RenderKey {
                viewport: Vec2::new(320.0, 640.0),
                menu: TitleMenu::default(),
                selected: SelectedRole::default(),
                language,
                available: false,
                legacy_present: true,
                notice: String::new(),
                error: Some("Outbreak save could not be loaded".to_owned()),
                day_hours: 1,
                endings: EndingsRecord::default(),
            };
            let retained = tr(language, "第一波存檔已保留", "Wave 1 save retained");
            let notice = home_notice(&key);
            assert!(notice.contains("Outbreak save could not be loaded"));
            assert!(notice.contains(retained));
            key.error = None;
            assert!(home_notice(&key).contains(retained));
            key.legacy_present = false;
            assert!(home_notice(&key).is_empty());
        }
    }

    #[test]
    fn endings_open_from_home_and_go_back() {
        let viewport = Vec2::new(390.0, 844.0);
        let mut app = app(false);
        let action = hit_action(
            *app.world().resource::<TitleMenu>(),
            viewport,
            home_layout(viewport).endings.center(),
        )
        .unwrap();
        act(&mut app, action);
        assert_eq!(app.world().resource::<TitleMenu>().page, TitlePage::Endings);
        act(&mut app, TitleAction::Back);
        assert_eq!(app.world().resource::<TitleMenu>().page, TitlePage::Home);
    }

    #[test]
    fn pointer_uses_the_same_guarded_navigation_as_qa() {
        let viewport = Vec2::new(390.0, 844.0);
        let mut app = app(false);
        let action = hit_action(
            *app.world().resource::<TitleMenu>(),
            viewport,
            home_layout(viewport).new_game.center(),
        )
        .unwrap();
        act(&mut app, action);
        let action = hit_action(
            *app.world().resource::<TitleMenu>(),
            viewport,
            title_layout(viewport).start.center(),
        )
        .unwrap();
        act(&mut app, action);
        assert_eq!(
            app.world().resource::<TitleMenu>().page,
            TitlePage::Briefing
        );
        assert!(app.world().resource::<Messages<StartGame>>().is_empty());
    }

    #[test]
    fn survivor_pagination_cycles_eighteen_roles_across_three_pages() {
        let viewport = Vec2::new(390.0, 844.0);
        let layout = title_layout(viewport);
        let mut app = app(false);
        act(&mut app, TitleAction::NewGame);
        assert_eq!(app.world().resource::<TitleMenu>().role_page, 0);

        let next_action = hit_action(
            *app.world().resource::<TitleMenu>(),
            viewport,
            layout.page_next.center(),
        );
        assert!(matches!(next_action, Some(TitleAction::RolePage(true))));
        act(&mut app, next_action.unwrap());
        assert_eq!(app.world().resource::<TitleMenu>().role_page, 1);

        let pick_page2 = hit_action(
            *app.world().resource::<TitleMenu>(),
            viewport,
            layout.roles[1].center(),
        );
        assert!(matches!(pick_page2, Some(TitleAction::Role(7))));
        act(&mut app, pick_page2.unwrap());
        assert_eq!(app.world().resource::<SelectedRole>().id, "police");

        act(&mut app, TitleAction::RolePage(true));
        assert_eq!(app.world().resource::<TitleMenu>().role_page, 2);
        let pick_page3 = hit_action(
            *app.world().resource::<TitleMenu>(),
            viewport,
            layout.roles[5].center(),
        );
        assert!(matches!(pick_page3, Some(TitleAction::Role(17))));
        act(&mut app, pick_page3.unwrap());
        assert_eq!(app.world().resource::<SelectedRole>().id, "mountaineer");

        act(&mut app, TitleAction::Gender(Gender::Female));
        assert_eq!(app.world().resource::<SelectedRole>().id, "mountaineer");
        assert_eq!(
            app.world().resource::<SelectedRole>().gender,
            Gender::Female
        );

        act(&mut app, TitleAction::RolePage(true));
        assert_eq!(app.world().resource::<TitleMenu>().role_page, 0);
        act(&mut app, TitleAction::RolePage(false));
        assert_eq!(app.world().resource::<TitleMenu>().role_page, 2);
    }
}
