//! Pause screen on top of [`GameFlow::Playing`]. It is not a flow state.
//!
//! Visibility follows [`super::TogglePause`]. This module does not read the keyboard.

use bevy::{prelude::*, window::PrimaryWindow};

use crate::audio::SfxEvent;
use crate::combat::GameState;
use crate::game_flow::{Campaign, GameFlow};
use crate::i18n::{Language, UiFont, tr};
use crate::input::ScreenRect;
use crate::save::{SaveAndMenu, SaveStatus};
use crate::survival::Shelter;

use super::layout::pause_layout;
use super::shelter::{OpenPanel, PanelKind};
use super::{ConsumedPresses, PauseOpen, StateScoped, TogglePause};
use crate::save::SaveGame;
use crate::worldmap::ToggleMap;

/// The Web pause menu's entries under Resume (`main.ts` `togglePause`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PauseItem {
    Save,
    Map,
    Inventory,
    Shelter,
    Journal,
    Help,
}

pub(super) const PAUSE_ITEMS: [PauseItem; 6] = [
    PauseItem::Save,
    PauseItem::Map,
    PauseItem::Inventory,
    PauseItem::Shelter,
    PauseItem::Journal,
    PauseItem::Help,
];

impl PauseItem {
    fn label(self, lang: Language) -> &'static str {
        match self {
            PauseItem::Save => tr(lang, "存檔", "Save"),
            PauseItem::Map => tr(lang, "地圖", "Map"),
            PauseItem::Inventory => tr(lang, "背包", "Inventory"),
            PauseItem::Shelter => tr(lang, "避難所", "Shelter"),
            PauseItem::Journal => tr(lang, "日誌", "Journal"),
            PauseItem::Help => tr(lang, "操作說明", "Controls"),
        }
    }
}

/// Which controls page the pause frame shows, if any, and what the
/// pause screen was last built for.
#[derive(Resource, Default)]
pub(super) struct PauseView {
    pub help: Option<usize>,
    built: Option<(Vec2, Language, Option<usize>)>,
}

#[derive(Component)]
pub(super) struct PauseItemButton;

#[derive(Component)]
pub(super) struct PauseRoot;

#[derive(Component)]
pub(super) struct ResumeButton;

#[derive(Component)]
pub(super) struct MenuButton;

#[derive(Component)]
pub(super) struct SettingsButton;

#[derive(Component)]
pub(super) struct PauseHeading;

#[derive(Component)]
pub(super) struct PauseStatus;
#[derive(Component)]
pub(super) struct PauseSummary;
#[derive(Component)]
pub(super) struct PauseFrame;

pub(super) fn drive_pause(
    mut commands: Commands,
    flow: Res<State<GameFlow>>,
    mut pause: ResMut<PauseOpen>,
    mut toggles: MessageReader<TogglePause>,
    consumed: Res<ConsumedPresses>,
    windows: Query<&Window, With<PrimaryWindow>>,
    font: Res<UiFont>,
    lang: Res<Language>,
    mut sfx: MessageWriter<SfxEvent>,
    mut save_menu: MessageWriter<SaveAndMenu>,
    existing: Query<Entity, With<PauseRoot>>,
    mut settings: ResMut<super::settings::SettingsUi>,
    mut flush: MessageWriter<crate::settings::FlushSettings>,
    mut view: ResMut<PauseView>,
    mut out: (
        MessageWriter<SaveGame>,
        MessageWriter<ToggleMap>,
        MessageWriter<OpenPanel>,
    ),
    mut hold: ResMut<super::loading::LoadingHold>,
) {
    if hold.on {
        // Still behind the loading screen, where no menu could be seen. Esc or
        // Back meanwhile is kept for when the screen is gone.
        for _ in toggles.read() {
            hold.menu = !hold.menu;
        }
        return;
    }
    if !matches!(flow.get(), GameFlow::Playing) {
        toggles.clear();
        view.help = None;
        view.built = None;
        close(&mut commands, &mut pause, &existing);
        return;
    }
    if settings.open || settings.captured {
        if !toggles.is_empty() && settings.open {
            settings.open = false;
            settings.captured = true;
            flush.write(crate::settings::FlushSettings);
            println!("DTUI action=SettingsClose");
        }
        toggles.clear();
        return;
    }
    let viewport = windows
        .iter()
        .next()
        .map(|window| Vec2::new(window.width(), window.height()))
        .unwrap_or(Vec2::new(1280.0, 720.0));
    let layout = pause_layout(viewport);
    let hit = |rect: ScreenRect| consumed.points.iter().any(|p| rect.contains(*p));
    let was_open = pause.0;
    let mut open = pause.0;
    for _ in toggles.read() {
        // Esc on a controls page goes back to the menu, as the Web's
        // Esc closes the top window first.
        if open && view.help.is_some() {
            view.help = None;
        } else {
            open = !open;
        }
    }
    if was_open && open {
        if let Some(page) = view.help {
            if hit(layout.help_back) {
                view.help = page.checked_sub(1);
                sfx.write(SfxEvent::Ui { confirm: false });
            } else if hit(layout.help_next) {
                view.help = (page < 2).then_some(page + 1);
                sfx.write(SfxEvent::Ui { confirm: false });
            }
        } else if hit(layout.resume) {
            open = false;
        } else if hit(layout.menu) {
            println!("DTUI action=SaveMenu");
            save_menu.write(SaveAndMenu);
        } else if hit(layout.settings) {
            settings.open = true;
            settings.captured = true;
            sfx.write(SfxEvent::Ui { confirm: false });
            println!("DTUI action=SettingsOpen");
        } else if let Some(item) = PAUSE_ITEMS
            .iter()
            .zip(layout.items)
            .find_map(|(item, rect)| hit(rect).then_some(*item))
        {
            println!("DTUI action=Pause{item:?}");
            sfx.write(SfxEvent::Ui { confirm: false });
            match item {
                PauseItem::Save => {
                    out.0.write(SaveGame);
                }
                PauseItem::Help => view.help = Some(0),
                PauseItem::Map => {
                    open = false;
                    out.1.write(ToggleMap);
                }
                PauseItem::Inventory | PauseItem::Shelter | PauseItem::Journal => {
                    open = false;
                    out.2.write(OpenPanel(match item {
                        PauseItem::Inventory => PanelKind::Inventory,
                        PauseItem::Shelter => PanelKind::Shelter,
                        _ => PanelKind::Journal,
                    }));
                }
            }
        } else if consumed.points.iter().any(|p| !layout.frame.contains(*p)) {
            // The Web resumes on a tap on the dimmed backdrop.
            open = false;
        }
    }
    if !open {
        view.help = None;
    }
    let changed = open != pause.0;
    pause.0 = open;
    if changed {
        println!("DTUI pause={open}");
        sfx.write(SfxEvent::Ui { confirm: false });
    }
    let key = (viewport, *lang, view.help);
    if open && (existing.is_empty() || view.built != Some(key)) {
        for entity in &existing {
            commands.entity(entity).despawn();
        }
        spawn_pause(&mut commands, viewport, &font, *lang, view.help);
        view.built = Some(key);
    } else if !open {
        for entity in &existing {
            commands.entity(entity).despawn();
        }
        view.built = None;
    }
}

pub(super) fn place_pause(
    windows: Query<&Window, With<PrimaryWindow>>,
    lang: Res<Language>,
    save: Res<SaveStatus>,
    campaign: Option<Res<Campaign>>,
    shelter: Option<Res<Shelter>>,
    game: Option<Res<GameState>>,
    mut decorations: Query<
        (&mut Node, Option<&PauseFrame>),
        (
            Or<(With<PauseFrame>, With<PauseSummary>)>,
            Without<PauseHeading>,
            Without<ResumeButton>,
            Without<MenuButton>,
            Without<PauseStatus>,
        ),
    >,
    mut summary: Query<
        &mut Text,
        (
            With<PauseSummary>,
            Without<PauseHeading>,
            Without<ResumeButton>,
            Without<MenuButton>,
            Without<PauseStatus>,
        ),
    >,
    mut heading: Query<
        (&mut Node, &mut Text),
        (
            With<PauseHeading>,
            Without<PauseSummary>,
            Without<PauseFrame>,
        ),
    >,
    mut resume: Query<
        (&mut Node, &mut Text),
        (
            With<ResumeButton>,
            Without<PauseHeading>,
            Without<PauseSummary>,
            Without<PauseFrame>,
        ),
    >,
    mut menu: Query<
        (&mut Node, &mut Text),
        (
            With<MenuButton>,
            Without<PauseHeading>,
            Without<ResumeButton>,
            Without<PauseSummary>,
            Without<PauseFrame>,
        ),
    >,
    mut setting_buttons: Query<
        (&mut Node, &mut Text),
        (
            With<SettingsButton>,
            Without<PauseHeading>,
            Without<ResumeButton>,
            Without<MenuButton>,
            Without<PauseSummary>,
            Without<PauseFrame>,
            Without<PauseStatus>,
        ),
    >,
    mut status: Query<
        (&mut Node, &mut Text),
        (
            With<PauseStatus>,
            Without<PauseHeading>,
            Without<ResumeButton>,
            Without<MenuButton>,
            Without<PauseSummary>,
            Without<PauseFrame>,
        ),
    >,
) {
    let Some(window) = windows.iter().next() else {
        return;
    };
    let layout = pause_layout(Vec2::new(window.width(), window.height()));
    for (mut node, frame) in &mut decorations {
        place(
            &mut node,
            if frame.is_some() {
                layout.frame
            } else {
                layout.summary
            },
        );
    }
    let minute = campaign.as_ref().map_or(0, |c| c.game_min.max(0.0) as u32);
    let day = shelter.as_ref().map_or(1, |s| s.day);
    let hp = game.as_ref().map_or(100.0, |g| g.hp);
    let copy = match *lang {
        Language::ZhTw => format!(
            "第 {day} 天 · {:02}:{:02} · 生命 {hp:.0}",
            minute / 60 % 24,
            minute % 60
        ),
        Language::En => format!(
            "Day {day} · {:02}:{:02} · Health {hp:.0}",
            minute / 60 % 24,
            minute % 60
        ),
    };
    for mut text in &mut summary {
        if text.0 != copy {
            text.0 = copy.clone();
        }
    }
    for (mut node, mut text) in &mut heading {
        place(&mut node, layout.heading);
        let next = tr(*lang, "已暫停", "Paused");
        if text.0 != next {
            text.0 = next.to_string();
        }
    }
    for (mut node, mut text) in &mut resume {
        place(&mut node, layout.resume);
        let next = tr(*lang, "繼續", "Resume");
        if text.0 != next {
            text.0 = next.to_string();
        }
    }
    for (mut node, mut text) in &mut menu {
        place(&mut node, layout.menu);
        let next = tr(*lang, "儲存並返回主選單", "Save and return to menu");
        if text.0 != next {
            text.0 = next.to_string();
        }
    }
    for (mut node, mut text) in &mut setting_buttons {
        place(&mut node, layout.settings);
        let next = tr(*lang, "設定", "Settings");
        if text.0 != next {
            text.0 = next.to_owned();
        }
    }
    for (mut node, mut text) in &mut status {
        place(&mut node, layout.status);
        let next = save
            .error
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                if save.notice.is_empty() {
                    ""
                } else {
                    &save.notice
                }
            });
        if text.0 != next {
            text.0 = next.to_owned();
        }
    }
}

fn close(
    commands: &mut Commands,
    pause: &mut PauseOpen,
    existing: &Query<Entity, With<PauseRoot>>,
) {
    pause.0 = false;
    for entity in existing {
        commands.entity(entity).despawn();
    }
}

fn spawn_pause(
    commands: &mut Commands,
    viewport: Vec2,
    font: &UiFont,
    lang: Language,
    help: Option<usize>,
) {
    let layout = pause_layout(viewport);
    commands
        .spawn((
            PauseRoot,
            StateScoped(GameFlow::Playing),
            Node {
                position_type: PositionType::Absolute,
                left: px(0.0),
                top: px(0.0),
                width: percent(100.0),
                height: percent(100.0),
                ..default()
            },
            BackgroundColor(Color::srgba(0.02, 0.025, 0.03, 0.72)),
            Pickable {
                should_block_lower: true,
                is_hoverable: true,
            },
            GlobalZIndex(50),
        ))
        .with_children(|parent| {
            parent.spawn((
                PauseFrame,
                placed_node(layout.frame, true),
                BackgroundColor(Color::srgba(0.045, 0.054, 0.058, 0.97)),
                BorderColor::all(Color::srgb(0.51, 0.44, 0.28)),
            ));
            parent.spawn(label(PauseSummary, layout.summary, 13.0, font, ""));
            if let Some(page) = help {
                parent.spawn(label(
                    PauseItemButton,
                    layout.heading,
                    22.0,
                    font,
                    &format!("{}　{} / 3", tr(lang, "操作說明", "Controls"), page + 1),
                ));
                parent.spawn((
                    placed_node(layout.help_text, false),
                    Text::new(super::title::help_page_text(page, lang)),
                    TextFont::from_font_size(FontSize::Px(if layout.help_text.height() < 220.0 {
                        12.0
                    } else {
                        14.0
                    }))
                    .with_font(font.0.clone()),
                    TextColor(Color::srgb(0.94, 0.91, 0.82)),
                    TextLayout::justify(Justify::Left),
                ));
                parent.spawn(button(
                    PauseItemButton,
                    layout.help_back,
                    font,
                    if page == 0 {
                        tr(lang, "← 返回", "← Back")
                    } else {
                        tr(lang, "← 上一頁", "← Previous")
                    },
                ));
                parent.spawn(button(
                    PauseItemButton,
                    layout.help_next,
                    font,
                    if page < 2 {
                        tr(lang, "下一頁 →", "Next →")
                    } else {
                        tr(lang, "回到選單", "Back to the menu")
                    },
                ));
                return;
            }
            parent.spawn(label(
                PauseHeading,
                layout.heading,
                28.0,
                font,
                tr(lang, "已暫停", "Paused"),
            ));
            parent
                .spawn(button(
                    ResumeButton,
                    layout.resume,
                    font,
                    tr(lang, "繼續", "Resume"),
                ))
                .insert((
                    BackgroundColor(Color::srgb(0.910, 0.408, 0.110)),
                    BorderColor::all(Color::srgb(0.910, 0.408, 0.110)),
                    TextColor(Color::WHITE),
                ));
            parent.spawn(button(
                MenuButton,
                layout.menu,
                font,
                tr(lang, "儲存並返回主選單", "Save and return to menu"),
            ));
            parent.spawn(button(
                SettingsButton,
                layout.settings,
                font,
                tr(lang, "設定", "Settings"),
            ));
            for (item, rect) in PAUSE_ITEMS.iter().zip(layout.items) {
                parent.spawn(button(PauseItemButton, rect, font, item.label(lang)));
            }
            parent.spawn(label(PauseStatus, layout.status, 14.0, font, ""));
        });
}

fn label(
    marker: impl Component,
    rect: ScreenRect,
    size: f32,
    font: &UiFont,
    text: &str,
) -> impl Bundle {
    (
        marker,
        placed_node(rect, false),
        Text::new(text),
        TextFont::from_font_size(FontSize::Px(size)).with_font(font.0.clone()),
        TextColor(Color::srgb(0.96, 0.93, 0.84)),
        TextLayout::justify(Justify::Center),
    )
}

fn button(marker: impl Component, rect: ScreenRect, font: &UiFont, text: &str) -> impl Bundle {
    // A Bevy Text leaf does not vertically centre its own glyphs through flex
    // alignment. Inset the line box while preserving the full finger target.
    let size = if rect.height() < 60.0 { 16.0 } else { 20.0 };
    let mut node = placed_node(rect, true);
    node.padding = UiRect::vertical(px(((rect.height() - size * 1.3) * 0.5).max(0.0)));
    (
        marker,
        node,
        BackgroundColor(Color::srgb(0.14, 0.16, 0.15)),
        BorderColor::all(Color::srgba(0.95, 0.85, 0.55, 0.8)),
        Text::new(text),
        TextFont::from_font_size(FontSize::Px(size)).with_font(font.0.clone()),
        TextColor(Color::srgb(0.98, 0.96, 0.9)),
        TextLayout::justify(Justify::Center),
    )
}

fn placed_node(rect: ScreenRect, border: bool) -> Node {
    Node {
        position_type: PositionType::Absolute,
        left: px(rect.min.x),
        top: px(rect.min.y),
        width: px(rect.width()),
        height: px(rect.height()),
        justify_content: JustifyContent::Center,
        align_items: AlignItems::Center,
        border: UiRect::all(px(if border { 1.0 } else { 0.0 })),
        border_radius: BorderRadius::all(px(8.0)),
        ..default()
    }
}

fn place(node: &mut Node, rect: ScreenRect) {
    node.left = px(rect.min.x);
    node.top = px(rect.min.y);
    node.width = px(rect.width());
    node.height = px(rect.height());
}
