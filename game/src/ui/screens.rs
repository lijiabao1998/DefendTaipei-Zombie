//! Prologue and the four ending screens. Title navigation lives in `title`.

use bevy::{prelude::*, window::PrimaryWindow};

use crate::audio::SfxEvent;
use crate::combat::GameState;
use crate::game_flow::{Campaign, Ending, GameFlow, RestartGame, SkipPrologue};
use crate::i18n::{Language, UiFont, tr};
use crate::input::ScreenRect;
use crate::survival::Shelter;
use crate::world_lore::{Faction, PREMISE, faction_name};

use super::layout::{death_layout, prologue_layout};
use super::pause::{MenuButton, PauseHeading, ResumeButton};
use super::{ConsumedPresses, StateScoped};

#[derive(Component)]
pub(super) struct HeadingText;
#[derive(Component)]
pub(super) struct IntroText;
#[derive(Component)]
pub(super) struct DetailText;
#[derive(Component)]
pub(super) struct RestartButton;
#[derive(Component)]
pub(super) struct SkipButton;
#[derive(Component)]
pub(super) struct PrologueRoot;
#[derive(Component)]
pub(super) struct EndingRoot;

pub(super) fn restyle(
    flow: Res<State<GameFlow>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut nodes: Query<
        (
            &mut Node,
            &mut TextFont,
            Option<&HeadingText>,
            Option<&IntroText>,
            Option<&DetailText>,
            Option<&RestartButton>,
            Option<&SkipButton>,
        ),
        (
            Without<ResumeButton>,
            Without<MenuButton>,
            Without<PauseHeading>,
        ),
    >,
) {
    let viewport = viewport_of(&windows);
    let layout = match flow.get() {
        GameFlow::Prologue => prologue_layout(viewport).screen,
        GameFlow::GameOver(_) => death_layout(viewport),
        _ => return,
    };
    for (mut node, mut font, heading, intro, detail, restart, skip) in &mut nodes {
        let placed = if heading.is_some() {
            Some((layout.heading, layout.heading_font))
        } else if intro.is_some() {
            Some((layout.sub, layout.body_font))
        } else if detail.is_some() {
            Some((layout.body, layout.body_font))
        } else if restart.is_some() || skip.is_some() {
            Some((layout.restart, layout.body_font + 2.0))
        } else {
            None
        };
        if let Some((rect, size)) = placed {
            if node.left != px(rect.min.x)
                || node.top != px(rect.min.y)
                || node.width != px(rect.width())
                || node.height != px(rect.height())
            {
                place(&mut node, rect);
            }
            if font.font_size != FontSize::Px(size) {
                font.font_size = FontSize::Px(size);
            }
            // A Text leaf does not centre its own line; pad the button.
            if restart.is_some() || skip.is_some() {
                let pad = UiRect::vertical(px(((rect.height() - size * 1.3) * 0.5).max(0.0)));
                if node.padding != pad {
                    node.padding = pad;
                }
            }
        }
    }
}

pub(super) fn refresh_copy(
    flow: Res<State<GameFlow>>,
    lang: Res<Language>,
    game: Res<GameState>,
    campaign: Res<Campaign>,
    shelter: Res<Shelter>,
    outbreak: Option<Res<crate::outbreak::OutbreakState>>,
    endings: Option<Res<crate::endings::EndingsRecord>>,
    mut texts: Query<
        (
            &mut Text,
            Option<&HeadingText>,
            Option<&IntroText>,
            Option<&DetailText>,
            Option<&RestartButton>,
            Option<&SkipButton>,
        ),
        (
            Without<ResumeButton>,
            Without<MenuButton>,
            Without<PauseHeading>,
        ),
    >,
) {
    for (mut text, heading, intro, detail, restart, skip) in &mut texts {
        let next = match flow.get() {
            GameFlow::Prologue if heading.is_some() => {
                Some(tr(*lang, "07:20　鬧鐘響了", "07:20  The alarm goes off").to_owned())
            }
            GameFlow::Prologue if intro.is_some() => Some(
                tr(
                    *lang,
                    "萬華，異常通報接連傳來",
                    "Wanhua. Reports of an unexplained outbreak.",
                )
                .to_owned(),
            ),
            GameFlow::Prologue if detail.is_some() => Some(PREMISE.text(*lang).to_owned()),
            GameFlow::Prologue if skip.is_some() => {
                Some(tr(*lang, "跳過開場 ▶", "Skip intro ▶").to_owned())
            }
            GameFlow::GameOver(ending) => {
                let infected = outbreak.as_ref().map_or(0, |o| o.player_infected_kills);
                let turned =
                    *ending == Ending::Death && outbreak.as_ref().is_some_and(|o| o.turned);
                turned_line(*lang, heading.is_some(), intro.is_some())
                    .filter(|_| turned)
                    .or_else(|| {
                        ending_line(
                            *ending,
                            *lang,
                            shelter.day as i32,
                            // Endings name the militia; the infected are counted on their own.
                            game.kills.saturating_sub(infected),
                            campaign.reclaimed.len(),
                            heading.is_some(),
                            intro.is_some(),
                            detail.is_some(),
                            restart.is_some(),
                        )
                    })
                    .map(|line| {
                        if detail.is_some() {
                            let fallen = if *ending == Ending::Death {
                                infected_line(*lang, infected)
                            } else {
                                String::new()
                            };
                            // The Web's `endingsLine`, kept on the stats line so
                            // a small landscape phone does not grow the text.
                            let reached = endings
                                .as_ref()
                                .filter(|_| crate::endings::LISTED.iter().any(|(_, e)| e == ending))
                                .map_or(String::new(), |record| {
                                    let (count, of) =
                                        (record.count(), crate::endings::LISTED.len());
                                    match *lang {
                                        Language::En => {
                                            format!(" Endings reached: {count} / {of}.")
                                        }
                                        _ => format!("　已達成的結局 {count} / {of}"),
                                    }
                                });
                            let line = match line.split_once('\n') {
                                Some((first, rest)) => format!("{first}{reached}\n{rest}"),
                                None => format!("{line}{reached}"),
                            };
                            format!("{line}{fallen}\n\n{}", shelter.ending_text(*lang))
                        } else {
                            line
                        }
                    })
            }
            _ => None,
        };
        if let Some(next) = next
            && text.0 != next
        {
            text.0 = next;
        }
    }
}

pub(super) fn death_clicks(
    flow: Res<State<GameFlow>>,
    keys: Res<ButtonInput<KeyCode>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    consumed: Res<ConsumedPresses>,
    mut restart: MessageWriter<RestartGame>,
    mut sfx: MessageWriter<SfxEvent>,
) {
    if !matches!(flow.get(), GameFlow::GameOver(_)) {
        return;
    }
    let restart_rect = death_layout(viewport_of(&windows)).restart;
    let on_button = consumed
        .points
        .iter()
        .any(|point| restart_rect.contains(*point));
    if on_button || keys.any_just_pressed([KeyCode::Enter, KeyCode::Space, KeyCode::KeyR]) {
        restart.write(RestartGame);
        sfx.write(SfxEvent::Clink { dist: 0.0 });
    }
}

pub(super) fn prologue_clicks(
    flow: Res<State<GameFlow>>,
    keys: Res<ButtonInput<KeyCode>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    consumed: Res<ConsumedPresses>,
    pause: Res<super::PauseOpen>,
    mut skip: MessageWriter<SkipPrologue>,
    mut sfx: MessageWriter<SfxEvent>,
) {
    // held still: the loading screen is over it, and it has not been seen yet
    if pause.0 || !matches!(flow.get(), GameFlow::Prologue) {
        return;
    }
    let skip_rect = prologue_layout(viewport_of(&windows)).screen.restart;
    let on_button = consumed
        .points
        .iter()
        .any(|point| skip_rect.contains(*point));
    if on_button || keys.any_just_pressed([KeyCode::Enter, KeyCode::Space, KeyCode::Escape]) {
        println!("DTUI action=Skip");
        skip.write(SkipPrologue);
        sfx.write(SfxEvent::Clink { dist: 0.0 });
    }
}

pub(super) fn ensure_screens(
    mut commands: Commands,
    flow: Res<State<GameFlow>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    font: Res<UiFont>,
    prologue: Query<Entity, With<PrologueRoot>>,
    endings: Query<Entity, With<EndingRoot>>,
) {
    if flow.is_changed() {
        let viewport = viewport_of(&windows);
        println!(
            "DTUI flow={:?} viewport={}x{}",
            flow.get(),
            viewport.x,
            viewport.y
        );
    }
    match flow.get().clone() {
        GameFlow::Prologue if prologue.is_empty() => {
            spawn_overlay(
                &mut commands,
                viewport_of(&windows),
                &font,
                false,
                GameFlow::Prologue,
            );
        }
        GameFlow::GameOver(ending) if endings.is_empty() => {
            spawn_overlay(
                &mut commands,
                viewport_of(&windows),
                &font,
                true,
                GameFlow::GameOver(ending),
            );
        }
        _ => {}
    }
}

fn spawn_overlay(
    commands: &mut Commands,
    viewport: Vec2,
    font: &UiFont,
    ending: bool,
    state: GameFlow,
) {
    let layout = if ending {
        death_layout(viewport)
    } else {
        prologue_layout(viewport).screen
    };
    let color = if ending {
        Color::srgb(0.86, 0.22, 0.18)
    } else {
        Color::srgb(0.96, 0.82, 0.38)
    };
    let spawn = |parent: &mut bevy::ecs::hierarchy::ChildSpawnerCommands| {
        parent.spawn(labeled(
            HeadingText,
            layout.heading,
            layout.heading_font,
            font,
            color,
        ));
        parent.spawn(labeled(
            IntroText,
            layout.sub,
            layout.body_font,
            font,
            Color::WHITE,
        ));
        parent.spawn(labeled(
            DetailText,
            layout.body,
            layout.body_font,
            font,
            Color::srgb(0.95, 0.93, 0.86),
        ));
        if ending {
            parent.spawn(choice_bg(
                RestartButton,
                layout.restart,
                layout.body_font + 2.0,
                font,
                Color::srgb(0.55, 0.12, 0.1),
            ));
        } else {
            parent.spawn(choice(
                SkipButton,
                layout.restart,
                layout.body_font + 2.0,
                font,
            ));
        }
    };
    let mut root = if ending {
        commands.spawn((EndingRoot, StateScoped(state), dimmer(), GlobalZIndex(40)))
    } else {
        commands.spawn((PrologueRoot, StateScoped(state), dimmer(), GlobalZIndex(40)))
    };
    root.with_children(|parent| spawn(parent));
}

/// The survivor turned: the infection, not a wound, ended the run.
fn turned_line(lang: Language, heading: bool, intro: bool) -> Option<String> {
    if heading {
        Some(tr(lang, "你屍變了", "You turned").to_owned())
    } else if intro {
        Some(
            tr(
                lang,
                "感染吞沒了你。萬華又多了一個遊蕩的身影。",
                "The infection took you. One more figure wanders Wanhua.",
            )
            .to_owned(),
        )
    } else {
        None
    }
}

fn infected_line(lang: Language, infected: u32) -> String {
    match lang {
        Language::ZhTw => format!("\n你親手讓 {infected} 名感染者倒下。"),
        Language::En => format!("\nInfected you put down: {infected}."),
    }
}

fn ending_line(
    ending: Ending,
    lang: Language,
    day: i32,
    kills: u32,
    reclaimed: usize,
    heading: bool,
    intro: bool,
    detail: bool,
    restart: bool,
) -> Option<String> {
    let (head, sub, body, button) = match ending {
        Ending::Death => (
            tr(lang, "你陣亡了", "You died"),
            tr(lang, "這就是你的結局。", "This is how your story ends.").to_owned(),
            match lang {
                Language::ZhTw => format!(
                    "你在萬華災變中撐過了 {day} 天，擊倒 {kills} 名{}成員，接通了 {reclaimed} 個互助區。",
                    faction_name(Faction::CordonMilitia, lang)
                ),
                Language::En => format!(
                    "Days survived in Wanhua: {day}. You defeated {kills} {} members and reconnected {reclaimed} mutual-aid zones.",
                    faction_name(Faction::CordonMilitia, lang)
                ),
            },
            tr(lang, "重新開始（新的倖存者）", "Start again (new survivor)"),
        ),
        Ending::Reclaimed => (
            tr(lang, "救援走廊恢復", "Relief corridor restored"),
            match lang {
                Language::ZhTw => format!(
                    "你與{}、{}接通了 {reclaimed} 個街區的補給路線。",
                    faction_name(Faction::MutualAid, lang),
                    faction_name(Faction::StreetWatch, lang)
                ),
                Language::En => format!(
                    "With {} and {}, you reconnected relief routes across all {reclaimed} zones.",
                    faction_name(Faction::MutualAid, lang),
                    faction_name(Faction::StreetWatch, lang)
                ),
            },
            match lang {
                Language::ZhTw => {
                    format!("存活 {day} 天　互助區 {reclaimed}　擊倒人類武裝 {kills}\n主要路口的武裝封鎖已解除，感染事件仍未解決。")
                }
                Language::En => {
                    format!("Days survived: {day}. Aid zones {reclaimed}. Human opponents defeated {kills}.\nThe militia cordon is broken; the outbreak remains unresolved.")
                }
            },
            tr(lang, "再玩一次", "Play again"),
        ),
        Ending::EvacHelicopter => (
            tr(
                lang,
                "已抵達沿岸救援站",
                "Reached the relief station",
            ),
            match lang {
                Language::ZhTw => format!(
                    "{}的直升機帶你離開封鎖區。你把萬華的消息帶了出去。",
                    faction_name(Faction::RiverRelief, lang)
                ),
                Language::En => format!(
                    "A {} helicopter carried you out of the cordon, with news from Wanhua.",
                    faction_name(Faction::RiverRelief, lang)
                ),
            },
            tr(
                lang,
                "撤離路線：直升機・河濱接應區\n你活了下來，感染事件仍未解決。",
                "Route: helicopter from the riverside.\nYou survived; the outbreak remains unresolved.",
            )
            .to_string(),
            tr(lang, "新遊戲", "New game"),
        ),
        Ending::EvacBoat => (
            tr(
                lang,
                "撤離紀錄",
                "Evacuation record",
            ),
            tr(
                lang,
                "這條撤離路線還沒開放。",
                "This evacuation route is not open yet.",
            )
            .to_owned(),
            tr(
                lang,
                "現在只能從河濱接應區搭直升機離開。",
                "For now the only way out is a helicopter from the riverside.",
            )
            .to_string(),
            tr(lang, "新遊戲", "New game"),
        ),
    };
    if heading {
        Some(head.to_string())
    } else if intro {
        Some(sub)
    } else if detail {
        Some(body)
    } else if restart {
        Some(button.to_string())
    } else {
        None
    }
}

fn labeled(
    marker: impl Component,
    rect: ScreenRect,
    size: f32,
    font: &UiFont,
    color: Color,
) -> impl Bundle {
    (
        marker,
        Node {
            position_type: PositionType::Absolute,
            left: px(rect.min.x),
            top: px(rect.min.y),
            width: px(rect.width()),
            height: px(rect.height()),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        },
        Text::new(""),
        TextFont::from_font_size(FontSize::Px(size)).with_font(font.0.clone()),
        TextColor(color),
        TextLayout::justify(Justify::Center),
    )
}

fn choice(marker: impl Component, rect: ScreenRect, size: f32, font: &UiFont) -> impl Bundle {
    choice_bg(
        marker,
        rect,
        size,
        font,
        Color::srgba(0.16, 0.13, 0.1, 0.92),
    )
}

fn choice_bg(
    marker: impl Component,
    rect: ScreenRect,
    size: f32,
    font: &UiFont,
    background: Color,
) -> impl Bundle {
    (
        marker,
        placed(rect),
        BackgroundColor(background),
        BorderColor::all(Color::srgba(0.85, 0.7, 0.4, 0.45)),
        Text::new(""),
        TextFont::from_font_size(FontSize::Px(size)).with_font(font.0.clone()),
        TextColor(Color::srgb(0.98, 0.94, 0.9)),
        TextLayout::justify(Justify::Center),
    )
}

fn placed(rect: ScreenRect) -> Node {
    Node {
        position_type: PositionType::Absolute,
        left: px(rect.min.x),
        top: px(rect.min.y),
        width: px(rect.width()),
        height: px(rect.height()),
        justify_content: JustifyContent::Center,
        align_items: AlignItems::Center,
        border: UiRect::all(px(1.0)),
        border_radius: BorderRadius::all(px(8.0)),
        ..default()
    }
}

fn dimmer() -> impl Bundle {
    (
        Node {
            position_type: PositionType::Absolute,
            left: px(0.0),
            top: px(0.0),
            width: percent(100.0),
            height: percent(100.0),
            ..default()
        },
        BackgroundColor(Color::srgb(0.04, 0.03, 0.025)),
        Pickable {
            should_block_lower: true,
            is_hoverable: true,
        },
    )
}

fn viewport_of(windows: &Query<&Window, With<PrimaryWindow>>) -> Vec2 {
    windows
        .iter()
        .next()
        .map(|window| Vec2::new(window.width(), window.height()))
        .unwrap_or(Vec2::new(1280.0, 720.0))
}

fn place(node: &mut Node, rect: ScreenRect) {
    node.left = px(rect.min.x);
    node.top = px(rect.min.y);
    node.width = px(rect.width());
    node.height = px(rect.height());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ending_copy(ending: Ending, language: Language) -> String {
        [
            (true, false, false),
            (false, true, false),
            (false, false, true),
        ]
        .into_iter()
        .map(|(heading, intro, detail)| {
            ending_line(ending, language, 8, 109, 15, heading, intro, detail, false).unwrap()
        })
        .collect::<Vec<_>>()
        .join("\n")
    }

    #[test]
    fn endings_distinguish_relief_from_an_end_to_the_outbreak() {
        for language in [Language::ZhTw, Language::En] {
            let death = ending_copy(Ending::Death, language);
            assert!(death.contains(faction_name(Faction::CordonMilitia, language)));
            let reclaimed = ending_copy(Ending::Reclaimed, language);
            assert!(reclaimed.contains(faction_name(Faction::MutualAid, language)));
            assert!(reclaimed.contains(faction_name(Faction::StreetWatch, language)));
            let helicopter = ending_copy(Ending::EvacHelicopter, language);
            assert!(helicopter.contains(faction_name(Faction::RiverRelief, language)));
            for copy in [&reclaimed, &helicopter] {
                assert!(copy.contains(tr(
                    language,
                    "感染事件仍未解決",
                    "outbreak remains unresolved"
                )));
            }
            let unavailable = ending_copy(Ending::EvacBoat, language);
            assert!(unavailable.contains(tr(language, "還沒開放", "not open yet")));
            assert!(!unavailable.contains("小艇") && !unavailable.contains("boat"));
        }
        for (ending, first_day_label, eighth_day_label) in [
            (
                Ending::Death,
                "Days survived in Wanhua: 1.",
                "Days survived in Wanhua: 8.",
            ),
            (Ending::Reclaimed, "Days survived: 1.", "Days survived: 8."),
        ] {
            let first_day =
                ending_line(ending, Language::En, 1, 109, 15, false, false, true, false).unwrap();
            assert!(first_day.starts_with(first_day_label));
            assert!(ending_copy(ending, Language::En).contains(eighth_day_label));
        }
    }
}
