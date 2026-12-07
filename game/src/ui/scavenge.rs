//! Selective scavenging uses the same saved stock as the visible furniture.
//! The stock scrolls in its own list; the take / bag / save controls stay
//! put below it, and a phone on its side keeps them all in one row.

use bevy::prelude::*;

use crate::i18n::{Language, tr};
use crate::input::ScreenRect;
use crate::inventory::{Inventory, item};
use crate::save::SaveStatus;
use crate::worldplay::{
    LOOT_CAPACITY_KG, LootTake, ScavengeSession, ScavengeState, WorldNotice, pickable_count,
};

use super::shelter::{Action, Frame, Tone, View, item_category_for, panel_rect};

const ROW_H: f32 = 74.0;

pub(super) fn make_frame(
    viewport: Vec2,
    scroll: f32,
    source: Option<(&ScavengeSession, &ScavengeState)>,
    inventory: &Inventory,
    lang: Language,
    notice: &WorldNotice,
    save: &SaveStatus,
) -> Frame {
    let panel = panel_rect(viewport);
    let compact = panel.height() <= 480.0;
    let mut frame = Frame::default();
    frame.panel = Some(panel);
    let x = panel.min.x + 10.0;
    let width = (panel.width() - 20.0).max(1.0);
    let top = panel.min.y + 8.0;
    let target = source.and_then(|(session, _)| session.target.as_ref());
    let stock = source.and_then(|(session, progress)| {
        session.target.as_ref().and_then(|target| {
            progress
                .loot
                .iter()
                .find(|(id, _)| id == &target.id)
                .map(|(_, stash)| stash)
        })
    });
    let reachable = source.is_some_and(|(session, _)| session.reachable);
    let entries: Vec<_> = stock
        .into_iter()
        .flat_map(|stock| stock.stacks())
        .filter(|(_, n)| *n > 0)
        .collect();
    let title = target.map_or_else(
        || tr(lang, "搜刮", "Scavenge").into(),
        |target| target.name(lang).to_owned(),
    );
    frame.text(ScreenRect::new(x, top, width - 64.0, 48.0), title, 19.0);
    frame.tone(Tone::Heading);
    frame.middle();
    frame.button(
        ScreenRect::new(x + width - 60.0, top, 60.0, 42.0),
        tr(lang, "關閉", "Close").into(),
        Action::Close,
        true,
    );

    let mut y = top + 54.0;
    // The Web's column header: 背包（3.6 / 15 kg）.
    frame.text(
        ScreenRect::new(x, y, width, 28.0),
        match lang {
            Language::ZhTw => format!(
                "背包（{:.1} / {:.0} kg）",
                inventory.weight(),
                LOOT_CAPACITY_KG
            ),
            Language::En => format!(
                "Pack ({:.1} / {:.0} kg)",
                inventory.weight(),
                LOOT_CAPACITY_KG
            ),
        },
        14.0,
    );
    frame.tone(Tone::Muted);
    frame.middle();
    y += 30.0;
    if !compact {
        frame.text(
            ScreenRect::new(x, y, width, 38.0),
            tr(
                lang,
                "一件一件挑，沒拿的會留在原處。",
                "Pick piece by piece; whatever you leave stays here.",
            )
            .into(),
            13.0,
        );
        frame.tone(Tone::Muted);
        y += 42.0;
    }
    let nav_y = panel.max.y - 50.0;
    let (action_y, list_bottom) = if compact {
        (nav_y, nav_y - 26.0)
    } else {
        (nav_y - 48.0, nav_y - 52.0)
    };
    frame.begin_list(ScreenRect::new(
        x,
        y,
        width,
        (list_bottom - y).max(ROW_H.min(40.0)),
    ));
    let mut row_y = y;
    for (id, count) in entries.iter().copied() {
        let Some(definition) = item(id) else { continue };
        let can_take = reachable && pickable_count(inventory, id, *count) > 0;
        frame
            .cards
            .push((ScreenRect::new(x, row_y, width, ROW_H - 4.0), false));
        let button_w = 56.0;
        let buttons_x = x + width - button_w * 2.0 - 9.0;
        let text_w = (buttons_x - x - 12.0).max(1.0);
        frame.text(
            ScreenRect::new(x + 6.0, row_y + 4.0, text_w, 34.0),
            format!("{} ×{}", definition.name(lang), count),
            14.0,
        );
        frame.middle();
        frame.text(
            ScreenRect::new(x + 6.0, row_y + 36.0, text_w, ROW_H - 42.0),
            format!(
                "{} · {:.2} kg · {} {}",
                item_category_for(*definition, lang),
                definition.weight * *count as f32,
                tr(lang, "身上有", "carrying"),
                inventory.count(id)
            ),
            11.0,
        );
        frame.tone(Tone::Muted);
        for (i, (label, take)) in [
            (tr(lang, "拿 1", "Take 1"), LootTake::One(id.clone())),
            (tr(lang, "整疊", "Stack"), LootTake::Stack(id.clone())),
        ]
        .into_iter()
        .enumerate()
        {
            frame.button(
                ScreenRect::new(
                    buttons_x + i as f32 * (button_w + 5.0),
                    row_y + 6.0,
                    button_w,
                    ROW_H - 16.0,
                ),
                label.into(),
                Action::Loot(take),
                can_take,
            );
        }
        row_y += ROW_H;
    }
    if entries.is_empty() {
        frame.text(
            ScreenRect::new(x + 8.0, row_y + 8.0, width - 16.0, 40.0),
            tr(lang, "已經搜刮一空。", "Already looted.").into(),
            16.0,
        );
        frame.tone(Tone::Muted);
        row_y += 56.0;
    }
    frame.end_list(row_y - y, scroll);
    let any_fit = reachable
        && entries
            .iter()
            .any(|(id, n)| pickable_count(inventory, id, *n) > 0);
    let status = if !reachable {
        tr(
            lang,
            "離物資太遠了，關掉再走近一點。",
            "Too far from the supplies. Close this and step closer.",
        )
        .into()
    } else if let Some(error) = &save.error {
        error.clone()
    } else if !notice.text.is_empty() {
        notice.text.clone()
    } else if !entries.is_empty() && !any_fit {
        tr(
            lang,
            "背包滿了，剩下的留在原處。",
            "Your pack is full. The rest stays here.",
        )
        .into()
    } else {
        save.notice.clone()
    };
    let arrow_w = 52.0;
    let arrows = frame.max_scroll() > 0.0;
    let mut left = x;
    if arrows {
        frame.scroll_buttons(
            ScreenRect::new(x, nav_y, arrow_w, 42.0),
            ScreenRect::new(x + arrow_w + 5.0, nav_y, arrow_w, 42.0),
        );
        left = x + arrow_w * 2.0 + 12.0;
    }
    let (status_rect, controls_x) = if compact {
        (ScreenRect::new(x, nav_y - 24.0, width, 22.0), left)
    } else {
        (
            ScreenRect::new(left, nav_y, (x + width - left).max(1.0), 42.0),
            x,
        )
    };
    frame.text(status_rect, status, 12.0);
    frame.tone(Tone::Muted);
    frame.middle();
    let controls_w = x + width - controls_x;
    let take_w = controls_w * 0.5;
    let small_w = (controls_w - take_w - 10.0) / 2.0;
    frame.button(
        ScreenRect::new(controls_x, action_y, take_w, 42.0),
        tr(lang, "全部拿取", "Take all").into(),
        Action::Loot(LootTake::All),
        any_fit,
    );
    frame.button(
        ScreenRect::new(controls_x + take_w + 5.0, action_y, small_w, 42.0),
        tr(lang, "背包", "Bag").into(),
        Action::Open(View::Inventory),
        true,
    );
    frame.button(
        ScreenRect::new(
            controls_x + take_w + small_w + 10.0,
            action_y,
            small_w,
            42.0,
        ),
        tr(lang, "儲存", "Save").into(),
        Action::Save,
        true,
    );
    frame
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::survival::Stash;
    use crate::worldplay::LootTarget;

    #[test]
    fn compact_loot_controls_fit_without_overlaps_in_both_languages() {
        let mut stock = Stash::default();
        for id in [
            "water", "rice", "noodle", "bandage", "mag191", "a556", "plank", "cstove",
        ] {
            stock.add(id, 4);
        }
        let session = ScavengeSession {
            target: Some(LootTarget {
                id: "c97".into(),
                label_zh: "泡麵零食貨架".into(),
                label_en: "Noodles and snacks".into(),
            }),
            reachable: true,
        };
        let mut progress = ScavengeState::default();
        progress.loot.push(("c97".into(), stock));
        for viewport in [
            Vec2::new(320.0, 640.0),
            Vec2::new(390.0, 844.0),
            Vec2::new(640.0, 360.0),
            Vec2::new(844.0, 390.0),
        ] {
            for lang in [Language::ZhTw, Language::En] {
                for step in 0..8 {
                    let frame = make_frame(
                        viewport,
                        step as f32 * 60.0,
                        Some((&session, &progress)),
                        &Inventory::default(),
                        lang,
                        &WorldNotice::default(),
                        &SaveStatus::default(),
                    );
                    let panel = frame.panel.unwrap();
                    let controls: Vec<_> = frame
                        .widgets
                        .iter()
                        .filter(|widget| widget.action.is_some())
                        .filter_map(|widget| Some((frame.shown(widget)?, widget)))
                        .collect();
                    for (index, (rect, widget)) in controls.iter().enumerate() {
                        assert!(
                            rect.min.cmpge(panel.min).all() && rect.max.cmple(panel.max).all(),
                            "{viewport:?}: {:?}",
                            widget.action
                        );
                        assert!(rect.width() >= 44.0);
                        assert!(rect.height() >= 36.0 || widget.scrolls);
                        for (other_rect, other) in &controls[index + 1..] {
                            let overlap = rect.min.cmplt(other_rect.max).all()
                                && other_rect.min.cmplt(rect.max).all();
                            assert!(
                                !overlap,
                                "{viewport:?}: {:?} overlaps {:?}",
                                widget.action, other.action
                            );
                        }
                    }
                    assert!(
                        controls
                            .iter()
                            .any(|(_, widget)| widget.action == Some(Action::Close))
                    );
                    assert!(controls.iter().any(|(_, widget)| matches!(
                        widget.action,
                        Some(Action::Loot(LootTake::All))
                    )));
                }
            }
        }
    }

    #[test]
    fn empty_full_or_unreachable_stock_disables_all_pickup_controls() {
        let target = LootTarget {
            id: "c97".into(),
            label_zh: "貨架".into(),
            label_en: "Shelf".into(),
        };
        for mode in 0..3 {
            let session = ScavengeSession {
                target: Some(target.clone()),
                reachable: mode != 2,
            };
            let mut stock = Stash::default();
            if mode != 0 {
                stock.add("water", 5);
            }
            let mut progress = ScavengeState::default();
            progress.loot.push((target.id.clone(), stock));
            let mut inventory = Inventory::default();
            if mode == 1 {
                inventory.add("plank", 15);
            }
            let frame = make_frame(
                Vec2::new(390.0, 844.0),
                0.0,
                Some((&session, &progress)),
                &inventory,
                Language::ZhTw,
                &WorldNotice::default(),
                &SaveStatus::default(),
            );
            assert!(
                frame
                    .widgets
                    .iter()
                    .filter(|widget| matches!(widget.action, Some(Action::Loot(_))))
                    .all(|widget| !widget.enabled)
            );
            assert!(
                frame
                    .widgets
                    .iter()
                    .any(|widget| widget.action == Some(Action::Close) && widget.enabled)
            );
        }
    }

    #[test]
    fn android_scavenge_smoke_points_hit_actual_pickup_and_close_controls() {
        let session = ScavengeSession {
            target: Some(LootTarget {
                id: "x814_3".into(),
                label_zh: "結帳櫃台".into(),
                label_en: "Checkout counter".into(),
            }),
            reachable: true,
        };
        let mut stock = Stash::default();
        stock.add("water", 3);
        stock.add("can", 2);
        let mut progress = ScavengeState::default();
        progress.loot.push(("x814_3".into(), stock));
        let frame = make_frame(
            Vec2::new(390.0, 844.0),
            0.0,
            Some((&session, &progress)),
            &Inventory::default(),
            Language::ZhTw,
            &WorldNotice::default(),
            &SaveStatus::default(),
        );
        for (action, point) in [
            (
                Action::Loot(LootTake::One("water".into())),
                Vec2::new(271.0, 217.0),
            ),
            (
                Action::Loot(LootTake::Stack("water".into())),
                Vec2::new(332.0, 217.0),
            ),
            (Action::Loot(LootTake::All), Vec2::new(110.0, 731.0)),
            (Action::Save, Vec2::new(324.0, 731.0)),
            (Action::Close, Vec2::new(334.0, 77.0)),
        ] {
            let button = frame
                .widgets
                .iter()
                .find(|widget| widget.action.as_ref() == Some(&action))
                .unwrap();
            assert!(
                button.enabled && button.rect.contains(point),
                "{action:?}: {:?}",
                button.rect
            );
        }
    }
}
