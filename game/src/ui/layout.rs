//! Title and death-screen geometry. Buttons stay large enough to tap.
//! Portrait stacks the six survivors in two columns; a wide landscape window
//! uses one row.

use bevy::prelude::*;

use crate::game_flow::GameFlow;
use crate::input::{Orientation, ScreenRect, orientation, safe_insets};

/// Home and survivor pages share the safe-area bounds but use different
/// compositions. The short landscape layout puts the profile beside the cards.
#[derive(Clone, Debug, PartialEq)]
pub struct TitleLayout {
    pub orientation: Orientation,
    pub frame: ScreenRect,
    pub heading: ScreenRect,
    pub steps: ScreenRect,
    pub male: ScreenRect,
    pub female: ScreenRect,
    pub page_prev: ScreenRect,
    pub page_label: ScreenRect,
    pub page_next: ScreenRect,
    pub lang_zh: ScreenRect,
    pub lang_en: ScreenRect,
    pub roles: [ScreenRect; 6],
    pub detail: ScreenRect,
    pub back: ScreenRect,
    pub start: ScreenRect,
    pub save_status: ScreenRect,
    pub heading_font: f32,
    pub body_font: f32,
    pub compact: bool,
}

pub fn title_layout(viewport: Vec2) -> TitleLayout {
    let orientation = orientation(viewport);
    let safe = safe_insets(viewport);
    let portrait = orientation == Orientation::Portrait;
    let compact = viewport.y < 700.0;
    let width = (viewport.x - safe.left - safe.right).clamp(1.0, 1120.0);
    let x = (viewport.x - width) * 0.5;
    let top = safe.top;
    let bottom = viewport.y - safe.bottom;
    let gap = if compact { 8.0 } else { 12.0 };
    let action_h = if portrait || !compact { 56.0 } else { 48.0 };
    let back_w = if portrait { width * 0.34 } else { 150.0 };
    let start_w = if portrait {
        width - back_w - gap
    } else {
        260.0
    };
    let back = ScreenRect::new(x, bottom - action_h, back_w, action_h);
    let start = ScreenRect::new(x + width - start_w, back.min.y, start_w, action_h);
    let save_status = ScreenRect::new(x, back.min.y - 28.0, width, 20.0);
    let lang_w = if portrait { 58.0 } else { 74.0 };
    let lang_en = ScreenRect::new(x + width - lang_w, top, lang_w, 32.0);
    let lang_zh = ScreenRect::new(lang_en.min.x - lang_w - 6.0, top, lang_w, 32.0);
    let heading = ScreenRect::new(x, top + 40.0, width, if compact { 28.0 } else { 36.0 });
    let steps = ScreenRect::new(x, heading.max.y + 6.0, width, 22.0);
    let male = ScreenRect::new(x, steps.max.y + 10.0, 66.0, 34.0);
    let female = ScreenRect::new(x + 70.0, male.min.y, 66.0, 34.0);
    let roles_top = male.max.y + 10.0;
    let detail_h = if compact { 100.0 } else { 140.0 };
    let (grid_w, grid_bottom, detail) = if portrait {
        let detail = ScreenRect::new(x, save_status.min.y - gap - detail_h, width, detail_h);
        (width, detail.min.y - gap, detail)
    } else {
        let detail_w = (width * 0.28).clamp(208.0, 300.0);
        let detail = ScreenRect::new(
            x + width - detail_w,
            male.min.y,
            detail_w,
            save_status.min.y - male.min.y - gap,
        );
        (width - detail_w - gap, save_status.min.y - gap, detail)
    };
    let page_next = ScreenRect::new(x + grid_w - 32.0, male.min.y, 32.0, 34.0);
    let page_label = ScreenRect::new(page_next.min.x - 48.0, male.min.y, 44.0, 34.0);
    let page_prev = ScreenRect::new(page_label.min.x - 36.0, male.min.y, 32.0, 34.0);
    let columns = if portrait && !compact { 2 } else { 3 };
    let rows = 6 / columns;
    let card_w = (grid_w - gap * (columns - 1) as f32) / columns as f32;
    let card_h = (grid_bottom - roles_top - gap * (rows - 1) as f32) / rows as f32;
    let roles = std::array::from_fn(|index| {
        ScreenRect::new(
            x + (index % columns) as f32 * (card_w + gap),
            roles_top + (index / columns) as f32 * (card_h + gap),
            card_w,
            card_h,
        )
    });
    TitleLayout {
        orientation,
        frame: ScreenRect::new(x, top, width, bottom - top),
        heading,
        steps,
        male,
        female,
        page_prev,
        page_label,
        page_next,
        lang_zh,
        lang_en,
        roles,
        detail,
        back,
        start,
        save_status,
        heading_font: if compact { 23.0 } else { 28.0 },
        body_font: if compact { 12.0 } else { 14.0 },
        compact,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct HomeLayout {
    pub frame: ScreenRect,
    /// The story block: shield, title, subtitle and paragraph, centred.
    pub story: ScreenRect,
    pub continue_game: ScreenRect,
    pub new_game: ScreenRect,
    pub settings: ScreenRect,
    pub help: ScreenRect,
    pub endings: ScreenRect,
    pub about: ScreenRect,
    pub notice: ScreenRect,
    /// The Web's key hint under the menu (desktop only).
    pub keys: ScreenRect,
    pub lang_zh: ScreenRect,
    pub lang_en: ScreenRect,
    pub title_font: f32,
    pub body_font: f32,
    /// Room for the shield above the title.
    pub logo: bool,
}

/// The Web's `#title`: a centred story over a 320 px menu column
/// (`#tmenu`). Phones on their side put the menu beside the story.
/// Portrait keeps Continue, New game and Settings on the points the
/// Android checks tap (195,599 / 195,667 / 195,730 at 390x844).
pub fn home_layout(viewport: Vec2) -> HomeLayout {
    let safe = safe_insets(viewport);
    let portrait = orientation(viewport) == Orientation::Portrait;
    let width = (viewport.x - safe.left - safe.right).clamp(1.0, 1120.0);
    let x = (viewport.x - width) * 0.5;
    let top = safe.top;
    let bottom = viewport.y - safe.bottom;
    let lang_w = if portrait { 58.0 } else { 74.0 };
    let lang_en = ScreenRect::new(x + width - lang_w, top, lang_w, 32.0);
    let lang_zh = ScreenRect::new(lang_en.min.x - lang_w - 6.0, top, lang_w, 32.0);
    let menu_w = width.min(320.0);
    let big_h = 52.0;
    let small_h = 44.0;
    // New game down to the small row; Continue sits 62 px above New game.
    let menu_h = big_h * 2.0 + 10.0 + 8.0 + small_h;
    // One centred column when it all fits, as on the Web.
    let column = portrait || (viewport.y >= 600.0 && viewport.x >= 900.0);
    let keys_h = if column && !portrait { 22.0 } else { 0.0 };
    let (menu_x, menu_top, story) = if portrait {
        let menu_top = bottom - 6.0 - menu_h;
        let story_top = top + 36.0;
        (
            (viewport.x - menu_w) * 0.5,
            menu_top,
            ScreenRect::new(
                x,
                story_top,
                width,
                (menu_top - 62.0 - 30.0 - story_top).max(40.0),
            ),
        )
    } else if column {
        let story_h = (bottom - top - keys_h - menu_h - 62.0 - 40.0).min(400.0);
        let total = story_h + 30.0 + 62.0 + menu_h;
        let story_top = top + ((bottom - keys_h - top - total) * 0.5).max(8.0);
        (
            (viewport.x - menu_w) * 0.5,
            story_top + story_h + 30.0 + 62.0,
            ScreenRect::new(
                (viewport.x - width.min(760.0)) * 0.5,
                story_top,
                width.min(760.0),
                story_h,
            ),
        )
    } else {
        let gap = 32.0;
        let story_w = (width - menu_w - gap).min(560.0);
        let group_x = (viewport.x - story_w - gap - menu_w) * 0.5;
        let menu_top = top + 36.0 + ((bottom - top - 36.0 - menu_h - 62.0) * 0.5).max(0.0) + 62.0;
        (
            group_x + story_w + gap,
            menu_top,
            ScreenRect::new(group_x, top + 36.0, story_w, bottom - top - 36.0),
        )
    };
    let continue_game = ScreenRect::new(menu_x, menu_top - 62.0, menu_w, big_h);
    let new_game = ScreenRect::new(menu_x, menu_top, menu_w, big_h);
    let settings = ScreenRect::new(menu_x, new_game.max.y + 10.0, menu_w, big_h);
    let small_w = (menu_w - 16.0) / 3.0;
    let help = ScreenRect::new(menu_x, settings.max.y + 8.0, small_w, small_h);
    let endings = ScreenRect::new(help.max.x + 8.0, help.min.y, small_w, small_h);
    let about = ScreenRect::new(endings.max.x + 8.0, help.min.y, small_w, small_h);
    let notice = if portrait || column {
        ScreenRect::new(x, continue_game.min.y - 26.0, width, 20.0)
    } else {
        ScreenRect::new(
            menu_x,
            (continue_game.min.y - 24.0).max(top + 36.0),
            menu_w,
            20.0,
        )
    };
    let keys = ScreenRect::new(x, bottom - keys_h, width, keys_h.max(1.0));
    let short = story.height() < 260.0;
    let title_font = if short {
        if portrait { 34.0 } else { 38.0 }
    } else if portrait {
        44.0
    } else {
        60.0
    };
    HomeLayout {
        frame: ScreenRect::new(x, top, width, bottom - top),
        story,
        continue_game,
        new_game,
        settings,
        help,
        endings,
        about,
        notice,
        keys,
        lang_zh,
        lang_en,
        title_font,
        body_font: if story.height() < 230.0 {
            11.5
        } else if short || story.width() < 420.0 {
            13.0
        } else {
            15.0
        },
        logo: story.height() >= 230.0,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct BriefLayout {
    pub identity: ScreenRect,
    pub supplies: ScreenRect,
    pub notice: ScreenRect,
}

pub fn brief_layout(viewport: Vec2) -> BriefLayout {
    let title = title_layout(viewport);
    let x = title.frame.min.x;
    let width = title.frame.width();
    let top = title.steps.max.y + 16.0;
    let bottom = title.save_status.min.y - 12.0;
    let height = bottom - top;
    let gap = 12.0;
    let (identity, supplies) = if title.orientation == Orientation::Portrait {
        let identity_h = (height * 0.43).min(250.0);
        (
            ScreenRect::new(x, top, width, identity_h),
            ScreenRect::new(x, top + identity_h + gap, width, height - identity_h - gap),
        )
    } else {
        let left_w = width * 0.43;
        (
            ScreenRect::new(x, top, left_w, height),
            ScreenRect::new(x + left_w + gap, top, width - left_w - gap, height),
        )
    };
    BriefLayout {
        identity,
        supplies,
        notice: title.save_status,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DeathLayout {
    pub heading: ScreenRect,
    pub sub: ScreenRect,
    pub body: ScreenRect,
    pub restart: ScreenRect,
    pub heading_font: f32,
    pub body_font: f32,
}

pub fn death_layout(viewport: Vec2) -> DeathLayout {
    let insets = safe_insets(viewport);
    let portrait = orientation(viewport) == Orientation::Portrait;
    let width = (viewport.x - insets.left - insets.right).max(1.0);
    let top = insets.top + 18.0;
    let heading = ScreenRect::new(insets.left, top, width, if portrait { 100.0 } else { 62.0 });
    let sub = ScreenRect::new(
        insets.left,
        heading.max.y + 8.0,
        width,
        if portrait { 64.0 } else { 48.0 },
    );
    let button_w = width.min(460.0);
    let restart = ScreenRect::new(
        insets.left + (width - button_w) * 0.5,
        viewport.y - insets.bottom - 80.0,
        button_w,
        72.0,
    );
    let body = ScreenRect::new(
        insets.left,
        sub.max.y + 8.0,
        width,
        (restart.min.y - sub.max.y - 24.0).max(1.0),
    );
    DeathLayout {
        heading,
        sub,
        body,
        restart,
        heading_font: if portrait { 26.0 } else { 30.0 },
        body_font: if viewport.y < 500.0 { 14.0 } else { 16.0 },
    }
}

/// Shared by the opening screen, its real phone notice and the Skip hit target.
/// A long notice gets its own rectangle instead of growing over the heading.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PrologueLayout {
    pub screen: DeathLayout,
    pub notice: ScreenRect,
    pub notice_font: f32,
}

pub fn prologue_layout(viewport: Vec2) -> PrologueLayout {
    let insets = safe_insets(viewport);
    let portrait = orientation(viewport) == Orientation::Portrait;
    let inner_w = (viewport.x - insets.left - insets.right).max(1.0);
    let x = insets.left;
    let top = insets.top;
    let bottom = viewport.y - insets.bottom;
    if portrait {
        let compact = viewport.y < 700.0;
        let context_gap = if compact { 6.0 } else { 8.0 };
        let notice_gap = if compact { 8.0 } else { 12.0 };
        let button_gap = if compact { 12.0 } else { 16.0 };
        let heading = ScreenRect::new(x, top, inner_w, if compact { 64.0 } else { 76.0 });
        let sub = ScreenRect::new(
            x,
            heading.max.y + context_gap,
            inner_w,
            if compact { 36.0 } else { 44.0 },
        );
        let body = ScreenRect::new(
            x,
            sub.max.y + context_gap,
            inner_w,
            if compact { 72.0 } else { 88.0 },
        );
        let skip_w = inner_w.min(260.0);
        let restart = ScreenRect::new(x + (inner_w - skip_w) * 0.5, bottom - 72.0, skip_w, 72.0);
        let notice = ScreenRect::new(
            x,
            body.max.y + notice_gap,
            inner_w,
            (restart.min.y - body.max.y - notice_gap - button_gap).max(1.0),
        );
        PrologueLayout {
            screen: DeathLayout {
                heading,
                sub,
                body,
                restart,
                heading_font: if compact { 26.0 } else { 30.0 },
                body_font: if compact { 14.0 } else { 16.0 },
            },
            notice,
            notice_font: if compact { 14.0 } else { 16.0 },
        }
    } else if viewport.y >= 500.0 {
        // A desktop window: one centred column, as on the Web.
        let column_w = inner_w.min(640.0);
        let cx = x + (inner_w - column_w) * 0.5;
        let skip_w = column_w.min(260.0);
        let restart = ScreenRect::new(cx + (column_w - skip_w) * 0.5, bottom - 72.0, skip_w, 72.0);
        let heading = ScreenRect::new(cx, top + (bottom - top) * 0.1, column_w, 72.0);
        let sub = ScreenRect::new(cx, heading.max.y + 8.0, column_w, 44.0);
        let body = ScreenRect::new(cx, sub.max.y + 8.0, column_w, 72.0);
        let notice = ScreenRect::new(
            cx,
            body.max.y + 16.0,
            column_w,
            (restart.min.y - body.max.y - 40.0).max(1.0),
        );
        PrologueLayout {
            screen: DeathLayout {
                heading,
                sub,
                body,
                restart,
                heading_font: 34.0,
                body_font: 16.0,
            },
            notice,
            notice_font: 16.0,
        }
    } else {
        // Short landscape screens need the full height for the notice. Keep
        // context and its 72 px Skip target in a separate left-hand column.
        let context_w = (inner_w * 0.4).clamp(260.0, 360.0).min(inner_w * 0.5);
        let gap = 16.0;
        let heading = ScreenRect::new(x, top, context_w, 64.0);
        let sub = ScreenRect::new(x, heading.max.y + 8.0, context_w, 44.0);
        let skip_w = context_w.min(260.0);
        let restart = ScreenRect::new(x + (context_w - skip_w) * 0.5, bottom - 72.0, skip_w, 72.0);
        let body = ScreenRect::new(
            x,
            sub.max.y + 8.0,
            context_w,
            (restart.min.y - sub.max.y - 20.0).max(1.0),
        );
        PrologueLayout {
            screen: DeathLayout {
                heading,
                sub,
                body,
                restart,
                heading_font: 26.0,
                body_font: 14.0,
            },
            notice: ScreenRect::new(
                x + context_w + gap,
                top,
                (inner_w - context_w - gap).max(1.0),
                (bottom - top).max(1.0),
            ),
            notice_font: 16.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PauseLayout {
    pub settings: ScreenRect,
    pub frame: ScreenRect,
    pub summary: ScreenRect,
    pub heading: ScreenRect,
    pub resume: ScreenRect,
    pub menu: ScreenRect,
    /// The Web pause menu's other entries: save, map, inventory, shelter,
    /// journal and controls.
    pub items: [ScreenRect; 6],
    pub status: ScreenRect,
    /// The controls pages shown inside the pause frame.
    pub help_text: ScreenRect,
    pub help_back: ScreenRect,
    pub help_next: ScreenRect,
}

/// Resume and Save-and-menu keep the points the Android checks tap
/// (195,380 / 195,464, Settings 330,314 at 390x844); the other entries
/// sit under them, or beside them on a phone on its side.
pub fn pause_layout(viewport: Vec2) -> PauseLayout {
    let insets = safe_insets(viewport);
    let inner_w = (viewport.x - insets.left - insets.right).max(1.0);
    let short = viewport.y < 600.0;
    let beside = short && viewport.x > viewport.y;
    let height = 72.0;
    let gap = 12.0;
    let item_gap = 8.0;
    let top = ((viewport.y - height * 2.0 - gap) * 0.5).max(insets.top + 48.0);
    let summary_y = if short { insets.top } else { top - 110.0 };
    let (block_x, block_w, column_w, items) = if beside {
        let block_w = inner_w.min(760.0);
        let block_x = insets.left + (inner_w - block_w) * 0.5;
        let column_w = (block_w - 16.0) * 0.5;
        let grid_x = block_x + column_w + 16.0;
        let item_w = (column_w - item_gap) * 0.5;
        let item_h = (height * 2.0 + gap - item_gap * 2.0) / 3.0;
        let items = std::array::from_fn(|i| {
            ScreenRect::new(
                grid_x + (i % 2) as f32 * (item_w + item_gap),
                top + (i / 2) as f32 * (item_h + item_gap),
                item_w,
                item_h,
            )
        });
        (block_x, block_w, column_w, items)
    } else {
        let block_w = inner_w.min(420.0);
        let block_x = insets.left + (inner_w - block_w) * 0.5;
        let item_w = (block_w - item_gap * 2.0) / 3.0;
        let item_h = if short { 46.0 } else { 52.0 };
        let grid_y = top + height * 2.0 + gap * 2.0;
        let items = std::array::from_fn(|i| {
            ScreenRect::new(
                block_x + (i % 3) as f32 * (item_w + item_gap),
                grid_y + (i / 3) as f32 * (item_h + item_gap),
                item_w,
                item_h,
            )
        });
        (block_x, block_w, block_w, items)
    };
    let items_bottom = items[5].max.y;
    let status = ScreenRect::new(
        block_x,
        items_bottom + 6.0,
        block_w,
        if short { 34.0 } else { 44.0 },
    );
    let frame_top = (summary_y - 14.0).max(4.0);
    let frame = ScreenRect::new(
        (block_x - 12.0).max(4.0),
        frame_top,
        (block_w + 24.0).min(viewport.x - 8.0),
        (status.max.y + 8.0 - frame_top).min(viewport.y - insets.bottom - frame_top),
    );
    let help_row_y = items_bottom - 48.0;
    PauseLayout {
        frame,
        summary: ScreenRect::new(block_x, summary_y, block_w, if short { 28.0 } else { 48.0 }),
        heading: ScreenRect::new(block_x, (top - 48.0).max(insets.top), block_w - 100.0, 40.0),
        settings: ScreenRect::new(
            block_x + block_w - 88.0,
            (top - 48.0).max(insets.top),
            88.0,
            36.0,
        ),
        resume: ScreenRect::new(block_x, top, column_w, height),
        menu: ScreenRect::new(block_x, top + height + gap, column_w, height),
        items,
        status,
        help_text: ScreenRect::new(block_x, top, block_w, (help_row_y - 8.0 - top).max(40.0)),
        help_back: ScreenRect::new(block_x, help_row_y, (block_w - 8.0) * 0.4, 48.0),
        help_next: ScreenRect::new(
            block_x + (block_w - 8.0) * 0.4 + 8.0,
            help_row_y,
            (block_w - 8.0) * 0.6,
            48.0,
        ),
    }
}

/// True when a pointer press lands on a screen this UI owns.
/// Those presses are consumed so they do not fall through to the flow overlay.
pub fn control_hit(flow: &GameFlow, _viewport: Vec2, _point: Vec2, paused: bool) -> bool {
    match flow {
        GameFlow::Title | GameFlow::Prologue | GameFlow::GameOver(_) => true,
        GameFlow::Playing => paused,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inside(rect: ScreenRect, viewport: Vec2) {
        let insets = safe_insets(viewport);
        assert!(rect.min.x >= insets.left - 1.0, "{rect:?} {viewport:?}");
        assert!(rect.max.x <= viewport.x - insets.right + 1.0, "{rect:?}");
        assert!(rect.min.y >= -1.0, "{rect:?}");
        assert!(rect.max.y <= viewport.y + 1.0, "{rect:?}");
        assert!(rect.width() > 8.0 && rect.height() > 8.0, "{rect:?}");
    }

    const VIEWPORTS: [Vec2; 7] = [
        Vec2::new(320.0, 568.0),
        Vec2::new(320.0, 640.0),
        Vec2::new(390.0, 844.0),
        Vec2::new(720.0, 1280.0),
        Vec2::new(800.0, 360.0),
        Vec2::new(844.0, 390.0),
        Vec2::new(1280.0, 720.0),
    ];

    #[test]
    fn title_cards_and_navigation_fit_small_and_rotated_screens() {
        for viewport in VIEWPORTS {
            let layout = title_layout(viewport);
            assert!(layout.start.height() >= 48.0, "{viewport:?}");
            for rect in [
                layout.heading,
                layout.steps,
                layout.start,
                layout.back,
                layout.male,
                layout.female,
                layout.page_prev,
                layout.page_label,
                layout.page_next,
                layout.lang_zh,
                layout.lang_en,
                layout.detail,
                layout.save_status,
            ] {
                inside(rect, viewport);
            }
            for (index, a) in [
                layout.male,
                layout.female,
                layout.page_prev,
                layout.page_label,
                layout.page_next,
            ]
            .iter()
            .enumerate()
            {
                for b in [
                    layout.male,
                    layout.female,
                    layout.page_prev,
                    layout.page_label,
                    layout.page_next,
                ]
                .iter()
                .skip(index + 1)
                {
                    assert!(!a.intersects(*b), "{viewport:?}: {a:?} overlaps {b:?}");
                }
            }
            assert!(!layout.start.intersects(layout.back));
            assert!(layout.start.max.y <= viewport.y - safe_insets(viewport).bottom + 1.0);
            for (index, card) in layout.roles.iter().enumerate() {
                inside(*card, viewport);
                assert!(card.height() >= 40.0, "{viewport:?}: {card:?}");
                for other in layout.roles.iter().skip(index + 1) {
                    assert!(!card.intersects(*other));
                }
                for other in [
                    layout.detail,
                    layout.save_status,
                    layout.start,
                    layout.back,
                    layout.male,
                    layout.female,
                    layout.page_prev,
                    layout.page_label,
                    layout.page_next,
                ] {
                    assert!(
                        !card.intersects(other),
                        "{viewport:?}: {card:?} overlaps {other:?}"
                    );
                }
            }
            let brief = brief_layout(viewport);
            for rect in [brief.identity, brief.supplies, brief.notice] {
                inside(rect, viewport);
            }
            assert!(!brief.identity.intersects(brief.supplies));
            assert!(!brief.supplies.intersects(layout.start));
        }
        let tall = title_layout(Vec2::new(390.0, 844.0));
        assert_eq!(tall.orientation, Orientation::Portrait);
        assert!(tall.roles[1].min.x > tall.roles[0].max.x);
        assert!(tall.roles[2].min.y > tall.roles[0].max.y);
        let wide = title_layout(Vec2::new(1280.0, 720.0));
        assert_eq!(wide.orientation, Orientation::Landscape);
        assert_eq!(wide.roles[1].min.y, wide.roles[0].min.y);
    }

    #[test]
    fn home_has_separate_finger_targets_without_covering_the_story() {
        for viewport in VIEWPORTS {
            let layout = home_layout(viewport);
            let buttons = [
                layout.continue_game,
                layout.new_game,
                layout.settings,
                layout.help,
                layout.endings,
                layout.about,
            ];
            for (index, rect) in buttons.iter().enumerate() {
                inside(*rect, viewport);
                assert!(rect.height() >= 44.0);
                for other in buttons.iter().skip(index + 1) {
                    assert!(!rect.intersects(*other));
                }
                for other in [layout.story, layout.notice, layout.lang_zh, layout.lang_en] {
                    assert!(
                        !rect.intersects(other),
                        "{viewport:?}: {rect:?} overlaps {other:?}"
                    );
                }
            }
            assert!(!layout.story.intersects(layout.lang_en));
            assert!(!layout.story.intersects(layout.lang_zh));
        }
        // The Android checks tap these on the shipped portrait title.
        let phone = home_layout(Vec2::new(390.0, 844.0));
        assert!(phone.continue_game.contains(Vec2::new(195.0, 599.0)));
        assert!(phone.new_game.contains(Vec2::new(195.0, 667.0)));
        assert!(phone.settings.contains(Vec2::new(195.0, 730.0)));
    }

    #[test]
    fn death_restart_is_a_finger_button() {
        for viewport in [Vec2::new(1280.0, 720.0), Vec2::new(390.0, 844.0)] {
            let layout = death_layout(viewport);
            assert!(layout.restart.height() >= 64.0);
            inside(layout.restart, viewport);
        }
    }

    #[test]
    fn prologue_notice_context_and_skip_have_separate_screen_space() {
        for viewport in VIEWPORTS {
            let layout = prologue_layout(viewport);
            let screen = layout.screen;
            let regions = [
                screen.heading,
                screen.sub,
                screen.body,
                layout.notice,
                screen.restart,
            ];
            assert!(screen.restart.height() >= 72.0);
            assert!(layout.notice_font >= 14.0 && screen.body_font >= 14.0);
            for (index, rect) in regions.iter().enumerate() {
                inside(*rect, viewport);
                for other in regions.iter().skip(index + 1) {
                    assert!(
                        !rect.intersects(*other),
                        "{viewport:?}: {rect:?} overlaps {other:?}"
                    );
                }
            }
            if orientation(viewport) == Orientation::Portrait || viewport.y >= 500.0 {
                assert!(layout.notice.min.y > screen.body.max.y);
                assert!(layout.notice.max.y < screen.restart.min.y);
            } else {
                assert!(layout.notice.min.x > screen.heading.max.x);
                assert!(layout.notice.min.x > screen.restart.max.x);
            }
        }
    }

    #[test]
    fn menu_screens_consume_the_pointer() {
        let viewport = Vec2::new(1280.0, 720.0);
        let female = title_layout(viewport).female.center();
        assert!(control_hit(&GameFlow::Title, viewport, female, false));
        assert!(control_hit(&GameFlow::Prologue, viewport, female, false));
        assert!(control_hit(
            &GameFlow::GameOver(crate::game_flow::Ending::Death),
            viewport,
            female,
            false
        ));
        assert!(!control_hit(&GameFlow::Playing, viewport, female, false));
        assert!(control_hit(&GameFlow::Playing, viewport, female, true));
        assert!(pause_layout(viewport).resume.height() >= 64.0);
    }

    #[test]
    fn pause_entries_fit_and_keep_the_android_points() {
        let phone = pause_layout(Vec2::new(390.0, 844.0));
        assert!(phone.resume.contains(Vec2::new(195.0, 380.0)));
        assert!(phone.menu.contains(Vec2::new(195.0, 464.0)));
        assert!(phone.settings.contains(Vec2::new(330.0, 314.0)));
        for viewport in VIEWPORTS {
            let l = pause_layout(viewport);
            let mut rects = vec![l.settings, l.resume, l.menu, l.status];
            rects.extend(l.items);
            for (index, rect) in rects.iter().enumerate() {
                inside(*rect, viewport);
                assert!(
                    rect.max.y <= viewport.y - safe_insets(viewport).bottom + 1.0,
                    "{viewport:?}: {rect:?}"
                );
                for other in rects.iter().skip(index + 1) {
                    assert!(!rect.intersects(*other), "{viewport:?}: {rect:?} {other:?}");
                }
            }
            for item in l.items {
                assert!(
                    item.height() >= 44.0 && item.width() >= 80.0,
                    "{viewport:?}: {item:?}"
                );
            }
            assert!(!l.help_back.intersects(l.help_next));
            assert!(l.help_text.max.y <= l.help_back.min.y);
        }
    }
}
