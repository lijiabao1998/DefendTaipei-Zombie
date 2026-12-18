//! Native inventory, shelter, barter and conscience panels.
//!
//! These panels consume player input but keep the world clock running, just as
//! the web panels do. Pages are laid out from the actual viewport; a small
//! landscape phone gets fewer rows instead of losing buttons below the screen.

use bevy::{ecs::system::SystemParam, prelude::*, window::PrimaryWindow};

use crate::audio::SfxEvent;
use crate::game_flow::{Campaign, GameFlow};
use crate::i18n::{Language, UiFont, tr};
use crate::input::{ScreenRect, safe_insets};
use crate::inventory::{Inventory, ItemKind, item};
use crate::player::Player;
use crate::save::{SaveGame, SaveStatus};
use crate::story::TIMELINE;
use crate::survival::{MoralChoice, Shelter, TRADE_ITEMS, TRADE_SPOTS, Upgrade, trade_at};
use crate::worldplay::{
    InteractionHint, LootTake, MoralPrompt, PlayerNeeds, ScavengeSession, ScavengeState,
    WorldAction, WorldNotice,
};

use super::{ConsumedPresses, PauseOpen, StateScoped, TogglePause};

/// Input capture is separate from pause: looking in a bag does not stop dawn.
#[derive(Resource, Default, Debug)]
pub struct UiModal {
    pub open: bool,
    /// Keeps a toolbar press captured until every pointer has been released.
    pub pointer_captured: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelKind {
    Inventory,
    Shelter,
    Trade,
    Journal,
    Scavenge,
    Close,
}

#[derive(Message, Clone, Copy, Debug)]
pub struct OpenPanel(pub PanelKind);

impl UiModal {
    pub fn blocks_input(&self) -> bool {
        self.open || self.pointer_captured
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum View {
    Inventory,
    Shelter,
    Trade,
    Journal,
    Moral,
    Scavenge,
    /// A conversation card from [`crate::dialogue::Dialogue`].
    Talk,
}

#[derive(Resource, Default)]
pub(super) struct PanelState {
    view: Option<View>,
    /// How far the list is scrolled, in logical pixels.
    scroll: f32,
    /// A press that landed in the list: it scrolls when dragged, or fires the
    /// button under it when released in place.
    drag: Option<Drag>,
}

impl PanelState {
    #[cfg(test)]
    pub(super) fn showing(view: View) -> Self {
        Self {
            view: Some(view),
            ..default()
        }
    }

    fn show(&mut self, view: Option<View>) {
        if self.view != view {
            self.scroll = 0.0;
            self.drag = None;
        }
        self.view = view;
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Drag {
    start: Vec2,
    scroll: f32,
    moved: f32,
}

/// A press that moves less than this is a tap, not a scroll.
const DRAG_SLOP: f32 = 8.0;

#[derive(Component)]
pub(super) struct SurvivalUiRoot;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Action {
    Open(View),
    Close,
    Page(usize),
    Deposit,
    Pray,
    Build(Upgrade),
    Buy(String),
    Sell(String),
    Use(String),
    Sleep,
    FillWater,
    Speed(u8),
    Interact,
    Save,
    Pause,
    Moral(MoralChoice),
    Loot(LootTake),
    Barricade,
    /// An option of the open conversation card, by index.
    Talk(usize),
    /// Wave 4: patch the shelter door with a plank.
    RepairDoor,
    /// Give companion (id) an antiviral.
    Treat(String),
    /// Isolate / release companion (id).
    Isolate(String),
    /// Ask the next one who can to keep watch at night, or nobody.
    Watch,
    /// Leave a plank at home, or take one back.
    StorePlank,
    TakePlank,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Tone {
    #[default]
    Normal,
    Heading,
    Muted,
    Selected,
    Badge(ItemKind),
    ArmorBadge,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Widget {
    pub(super) rect: ScreenRect,
    pub(super) text: String,
    pub(super) action: Option<Action>,
    pub(super) enabled: bool,
    font_size: f32,
    tone: Tone,
    /// In the scrolling list: `rect` is where it sits before scrolling.
    pub(super) scrolls: bool,
    /// Centre the text vertically. Buttons and badges always are.
    middle: bool,
}

#[derive(Clone, Default, Debug, PartialEq)]
pub(super) struct Frame {
    pub(super) panel: Option<ScreenRect>,
    pub(super) widgets: Vec<Widget>,
    /// Row backgrounds. They scroll with the list when there is one.
    pub(super) cards: Vec<(ScreenRect, bool)>,
    /// The visible window of the scrolling list.
    pub(super) list: Option<ScreenRect>,
    /// Height of everything in the list.
    pub(super) content_h: f32,
    /// Applied scroll, already clamped to the content.
    pub(super) scroll: f32,
    in_list: bool,
}

impl Frame {
    fn push(&mut self, widget: Widget) {
        self.widgets.push(Widget {
            scrolls: self.in_list,
            ..widget
        });
    }

    pub(super) fn text(&mut self, rect: ScreenRect, text: String, font_size: f32) {
        self.push(Widget {
            rect,
            text,
            action: None,
            enabled: true,
            font_size,
            tone: Tone::Normal,
            scrolls: false,
            middle: false,
        });
    }

    pub(super) fn button(&mut self, rect: ScreenRect, text: String, action: Action, enabled: bool) {
        self.push(Widget {
            rect,
            text,
            action: Some(action),
            enabled,
            font_size: 15.0,
            tone: Tone::Normal,
            scrolls: false,
            middle: true,
        });
    }

    pub(super) fn tone(&mut self, tone: Tone) {
        if let Some(widget) = self.widgets.last_mut() {
            widget.tone = tone;
        }
    }

    /// Centre the last widget's text vertically.
    pub(super) fn middle(&mut self) {
        if let Some(widget) = self.widgets.last_mut() {
            widget.middle = true;
        }
    }

    /// Widgets and cards added until [`Frame::end_list`] scroll inside `rect`.
    pub(super) fn begin_list(&mut self, rect: ScreenRect) {
        self.list = Some(rect);
        self.in_list = true;
    }

    pub(super) fn end_list(&mut self, content_h: f32, scroll: f32) {
        self.in_list = false;
        self.content_h = content_h;
        self.scroll = scroll.clamp(0.0, self.max_scroll());
    }

    pub(super) fn max_scroll(&self) -> f32 {
        self.list
            .map_or(0.0, |list| (self.content_h - list.height()).max(0.0))
    }

    /// Where a widget is on screen now, and the part of it that shows.
    pub(super) fn shown(&self, widget: &Widget) -> Option<ScreenRect> {
        if !widget.scrolls {
            return Some(widget.rect);
        }
        let list = self.list?;
        let rect = shift(widget.rect, Vec2::new(0.0, -self.scroll));
        let shown = ScreenRect {
            min: rect.min.max(list.min),
            max: rect.max.min(list.max),
        };
        (shown.height() >= 12.0 && shown.width() > 0.0).then_some(shown)
    }

    pub(super) fn in_list(&self, point: Vec2) -> bool {
        self.list.is_some_and(|list| list.contains(point))
    }

    fn action_at(&self, point: Vec2) -> Option<Action> {
        self.widgets
            .iter()
            .rev()
            .find(|widget| {
                widget.enabled
                    && widget.action.is_some()
                    && self.shown(widget).is_some_and(|rect| rect.contains(point))
            })
            .and_then(|widget| widget.action.clone())
    }

    /// Step buttons for the list, for players without a wheel or a drag.
    /// `Page(n)` scrolls to step `n`; the Android checks page with them.
    pub(super) fn scroll_buttons(&mut self, up: ScreenRect, down: ScreenRect) {
        let Some(list) = self.list else { return };
        let max = self.max_scroll();
        if max <= 0.0 {
            return;
        }
        let step = scroll_step(list.height());
        let at = self.scroll / step;
        let next = (at + 0.001).floor() as usize + 1;
        let previous = ((at - 0.001).max(0.0).ceil() as usize).saturating_sub(1);
        self.button(
            up,
            "↑".to_owned(),
            Action::Page(previous),
            self.scroll > 0.5,
        );
        self.button(
            down,
            "↓".to_owned(),
            Action::Page(next),
            self.scroll < max - 0.5,
        );
    }

    /// The scrollbar track and thumb, when the list is longer than its window.
    pub(super) fn scrollbar(&self) -> Option<(ScreenRect, ScreenRect)> {
        let list = self.list?;
        let max = self.max_scroll();
        if max <= 0.0 {
            return None;
        }
        let panel = self.panel?;
        let track = ScreenRect::new(panel.max.x - 7.0, list.min.y, 3.0, list.height());
        let thumb_h = (list.height() * list.height() / self.content_h).max(28.0);
        let thumb_y = list.min.y + (list.height() - thumb_h) * self.scroll / max;
        Some((track, ScreenRect::new(track.min.x, thumb_y, 3.0, thumb_h)))
    }

    /// Everything but the scroll position, so a scroll alone moves nodes.
    fn same_layout(&self, other: &Self) -> bool {
        self.panel == other.panel
            && self.widgets == other.widgets
            && self.cards == other.cards
            && self.list == other.list
            && self.content_h == other.content_h
    }
}

pub(super) fn shift(rect: ScreenRect, by: Vec2) -> ScreenRect {
    ScreenRect {
        min: rect.min + by,
        max: rect.max + by,
    }
}

pub(super) fn scroll_step(list_h: f32) -> f32 {
    (list_h * 0.8).max(40.0)
}

#[derive(Clone)]
struct Row {
    text: String,
    buttons: Vec<(String, Action, bool)>,
    item_kind: Option<ItemKind>,
    equipped: bool,
    armor: bool,
    /// A section title between cards.
    heading: bool,
}

impl Row {
    fn text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            buttons: Vec::new(),
            item_kind: None,
            equipped: false,
            armor: false,
            heading: false,
        }
    }

    fn heading(text: impl Into<String>) -> Self {
        Self {
            heading: true,
            ..Self::text(text)
        }
    }

    fn action(text: impl Into<String>, label: &str, action: Action, enabled: bool) -> Self {
        Self {
            buttons: vec![(label.to_owned(), action, enabled)],
            ..Self::text(text)
        }
    }
}

#[derive(Resource, Default)]
pub(super) struct RenderCache {
    frame: Frame,
    /// The node that holds the list's rows, moved by scrolling.
    content: Option<Entity>,
    thumb: Option<Entity>,
}

pub(super) fn toolbar_rects(viewport: Vec2) -> [ScreenRect; 5] {
    let insets = safe_insets(viewport);
    let gap = 5.0;
    let width = (viewport.x - insets.left - insets.right).max(1.0);
    let button_w = (width - gap * 4.0) / 5.0;
    let y = viewport.y - insets.bottom - 46.0;
    std::array::from_fn(|i| {
        ScreenRect::new(insets.left + i as f32 * (button_w + gap), y, button_w, 42.0)
    })
}

pub(super) fn toolbar_hit(viewport: Vec2, point: Vec2) -> bool {
    toolbar_rects(viewport)
        .iter()
        .any(|rect| rect.contains(point))
}

pub(super) fn quick_action_rects(viewport: Vec2) -> [ScreenRect; 2] {
    let y = toolbar_rects(viewport)[0].min.y - 38.0;
    let cx = viewport.x * 0.5;
    [
        ScreenRect::new(cx - 69.0, y, 66.0, 34.0),
        ScreenRect::new(cx + 3.0, y, 66.0, 34.0),
    ]
}

pub(super) fn quick_action_hit(viewport: Vec2, point: Vec2, inventory: Option<&Inventory>) -> bool {
    let Some(inventory) = inventory else {
        return false;
    };
    let rects = quick_action_rects(viewport);
    ((inventory.count("grenade") > 0 || inventory.count("oldgrenade") > 0)
        && rects[0].contains(point))
        || (inventory.count("jpradio") > 0 && rects[1].contains(point))
}

pub(super) fn panel_rect(viewport: Vec2) -> ScreenRect {
    let insets = safe_insets(viewport);
    let width = (viewport.x - insets.left - insets.right).clamp(1.0, 900.0);
    ScreenRect::new(
        (viewport.x - width) * 0.5,
        insets.top + 4.0,
        width,
        (viewport.y - insets.top - insets.bottom - 8.0).max(1.0),
    )
}

fn position(player: &Query<&Transform, With<Player>>) -> [f32; 2] {
    player
        .iter()
        .next()
        .map(|transform| [transform.translation.x, transform.translation.z])
        .unwrap_or([f32::MAX, f32::MAX])
}

fn item_name(id: &str, lang: Language) -> &str {
    item(id).map_or(id, |definition| definition.name(lang))
}

pub(super) fn item_category(kind: ItemKind, lang: Language) -> &'static str {
    match kind {
        ItemKind::Food => tr(lang, "食物", "Food"),
        ItemKind::Drink => tr(lang, "飲水", "Drink"),
        ItemKind::Med => tr(lang, "醫療", "Medical"),
        ItemKind::Melee => tr(lang, "近戰", "Melee"),
        ItemKind::Gun => tr(lang, "槍械", "Firearm"),
        ItemKind::Ammo => tr(lang, "彈藥", "Ammunition"),
        ItemKind::Tool => tr(lang, "工具", "Tools"),
    }
}

pub(super) fn item_category_for(
    definition: crate::inventory::ItemDef,
    lang: Language,
) -> &'static str {
    if definition.is_armor() {
        tr(lang, "防具", "Armor")
    } else {
        item_category(definition.kind, lang)
    }
}

fn item_badge(kind: ItemKind, lang: Language) -> &'static str {
    match kind {
        ItemKind::Food => tr(lang, "食", "FD"),
        ItemKind::Drink => tr(lang, "飲", "H2O"),
        ItemKind::Med => tr(lang, "醫", "+"),
        ItemKind::Melee => tr(lang, "刃", "ML"),
        ItemKind::Gun => tr(lang, "槍", "GN"),
        ItemKind::Ammo => tr(lang, "彈", "AM"),
        ItemKind::Tool => tr(lang, "具", "TL"),
    }
}

fn item_color(kind: ItemKind) -> Color {
    match kind {
        ItemKind::Food => Color::srgb(0.79, 0.58, 0.29),
        ItemKind::Drink => Color::srgb(0.43, 0.66, 0.83),
        ItemKind::Med => Color::srgb(0.62, 0.75, 0.56),
        ItemKind::Melee | ItemKind::Gun => Color::srgb(0.83, 0.62, 0.49),
        ItemKind::Ammo => Color::srgb(0.79, 0.71, 0.46),
        ItemKind::Tool => Color::srgb(0.65, 0.69, 0.70),
    }
}

/// Fired timeline IDs already belong to the atomic save. Derive the localized
/// report text from those IDs, never reveal later broadcasts or fabricate a
/// reception timestamp; the displayed time is the report's scheduled time.
fn journal_rows(campaign: &Campaign, shelter: &Shelter, lang: Language) -> Vec<Row> {
    let mut rows = vec![Row::heading(tr(
        lang,
        "收音機與通報",
        "Radio and public notices",
    ))];
    let mut received = false;
    for line in TIMELINE
        .iter()
        .rev()
        .filter(|line| campaign.fired.iter().any(|id| id == line.id))
    {
        received = true;
        rows.push(Row::text(format!(
            "{} {}{} · {:02}:{:02} · {}\n{}",
            tr(lang, "第", "Day"),
            line.minute / 1440 + 1,
            tr(lang, " 天", ""),
            line.minute / 60 % 24,
            line.minute % 60,
            line.speaker(lang),
            line.body(lang)
        )));
    }
    if !received {
        rows.push(Row::text(tr(
            lang,
            "還沒有收到通報。",
            "No broadcasts received yet.",
        )));
    }
    rows.push(Row::heading(tr(
        lang,
        "避難所每日紀錄",
        "Daily shelter record",
    )));
    if shelter.log.is_empty() {
        rows.push(Row::text(tr(
            lang,
            "每天清晨六點結算，紀錄會留在這裡。",
            "Daily records appear here after the 06:00 settlement.",
        )));
    } else {
        rows.extend(shelter.log.iter().map(|line| Row::text(line.clone())));
    }
    rows
}

fn apply_binding_labels(
    frame: &mut Frame,
    controls: Option<&crate::input::ControlPreferences>,
    language: Language,
) {
    if frame.panel.is_some() {
        return;
    }
    let controls = controls.unwrap_or_else(|| crate::input::ControlPreferences::default_ref());
    // A phone has no keyboard: its toolbar shows the words alone. So does a
    // window too narrow for every key to sit on the same line as its word.
    let fits = |widget: &Widget, text: &str| {
        let units: f32 = text
            .chars()
            .map(|ch| if ch.is_ascii() { 0.56 } else { 1.0 })
            .sum();
        units * widget.font_size + 12.0 <= widget.rect.width()
    };
    let labels: Vec<(usize, String, String)> = frame
        .widgets
        .iter()
        .enumerate()
        .filter_map(|(index, widget)| {
            let (label, key) = match widget.action.as_ref() {
                Some(Action::Pause) => (tr(language, "暫停", "Pause"), "Esc".to_owned()),
                Some(Action::Open(View::Inventory)) => (
                    tr(language, "背包", "Bag"),
                    controls.key_label(crate::input::ControlAction::Inventory),
                ),
                Some(Action::Open(View::Shelter)) => (
                    tr(language, "避難所", "Shelter"),
                    controls.key_label(crate::input::ControlAction::Shelter),
                ),
                Some(Action::Open(View::Trade)) => (
                    tr(language, "交易", "Trade"),
                    controls.key_label(crate::input::ControlAction::Trade),
                ),
                Some(Action::Interact) => (
                    widget
                        .text
                        .strip_suffix(" E")
                        .unwrap_or(tr(language, "互動", "Use")),
                    controls.key_label(crate::input::ControlAction::Interact),
                ),
                _ => return None,
            };
            Some((index, label.to_owned(), format!("{label} {key}")))
        })
        .collect();
    let keys = !cfg!(target_os = "android")
        && labels
            .iter()
            .all(|(index, _, keyed)| fits(&frame.widgets[*index], keyed));
    for (index, label, keyed) in labels {
        let widget = &mut frame.widgets[index];
        widget.text = if keys { keyed } else { label };
        // A five-way toolbar on a 320 px phone leaves about 45 px for 避難所:
        // the word shrinks a little rather than breaking over two lines.
        let units: f32 = widget
            .text
            .chars()
            .map(|ch| if ch.is_ascii() { 0.56 } else { 1.0 })
            .sum();
        let fit = ((widget.rect.width() - 14.0) / units.max(1.0)).floor();
        widget.font_size = widget.font_size.min(fit).max(12.0);
    }
}

fn apply_interaction_label(frame: &mut Frame, hint: Option<&InteractionHint>) {
    if let Some(hint) = hint.filter(|hint| !hint.label.is_empty()) {
        for widget in &mut frame.widgets {
            if widget.action == Some(Action::Interact) {
                widget.text = if cfg!(target_os = "android") {
                    hint.label.clone()
                } else {
                    format!("{} E", hint.label)
                };
                // apply_binding_labels shrinks a long one to fit.
                widget.font_size = 15.0;
            }
        }
    }
}

fn widget_colors(widget: &Widget, panel: bool) -> (Color, Color, Color) {
    let ink = Color::srgb(0.91, 0.89, 0.82);
    let gold = Color::srgb(0.91, 0.77, 0.47);
    if let Tone::Badge(kind) = widget.tone {
        return (
            Color::srgb(0.065, 0.078, 0.083),
            Color::srgba(0.37, 0.40, 0.38, 0.7),
            item_color(kind),
        );
    }
    if widget.tone == Tone::ArmorBadge {
        return (
            Color::srgb(0.065, 0.078, 0.083),
            Color::srgba(0.37, 0.40, 0.38, 0.7),
            Color::srgb(0.49, 0.67, 0.78),
        );
    }
    if widget.action.is_some() {
        if widget.tone == Tone::Selected {
            return (
                Color::srgb(0.24, 0.22, 0.15),
                Color::srgb(0.68, 0.56, 0.31),
                gold,
            );
        }
        if !widget.enabled {
            return (
                Color::srgb(0.075, 0.087, 0.09),
                Color::srgba(0.29, 0.31, 0.29, 0.45),
                Color::srgb(0.44, 0.47, 0.44),
            );
        }
        return (
            Color::srgb(0.19, 0.20, 0.17),
            Color::srgba(0.56, 0.49, 0.31, 0.75),
            ink,
        );
    }
    let bg = if panel {
        Color::NONE
    } else {
        Color::srgba(0.025, 0.03, 0.035, 0.90)
    };
    let text = match widget.tone {
        Tone::Heading => gold,
        Tone::Muted => Color::srgb(0.67, 0.72, 0.67),
        _ => ink,
    };
    (bg, Color::NONE, text)
}

fn inventory_rows(
    inventory: &Inventory,
    campaign: &Campaign,
    lang: Language,
    door: Option<bool>,
) -> Vec<Row> {
    let mut rows = vec![Row::action(
        tr(
            lang,
            "找個安全的室內休息，恢復疲勞。",
            "Rest safely indoors to recover fatigue.",
        ),
        if campaign.sleeping {
            tr(lang, "起床", "Wake")
        } else {
            tr(lang, "睡覺", "Sleep")
        },
        Action::Sleep,
        true,
    )];
    if let Some(barricaded) = door {
        rows.push(Row::action(
            tr(
                lang,
                if barricaded {
                    "附近入口已封住。拆除可取回一塊木板。"
                } else {
                    "封住附近入口：需要槌子與木板 ×1，敲打會引起注意。"
                },
                if barricaded {
                    "Nearby entrance is barricaded. Remove it to recover one plank."
                } else {
                    "Barricade nearby entrance: needs a hammer and 1 plank. Hammering makes noise."
                },
            ),
            tr(
                lang,
                if barricaded {
                    "拆木板 B"
                } else {
                    "封門 B"
                },
                if barricaded { "Remove B" } else { "Board B" },
            ),
            Action::Barricade,
            barricaded || (inventory.count("hammer") > 0 && inventory.count("plank") > 0),
        ));
    }
    rows.push(Row {
        text: tr(lang, "時間速度", "Time speed").to_owned(),
        item_kind: None,
        equipped: false,
        armor: false,
        heading: false,
        buttons: [1, 3, 20]
            .into_iter()
            .map(|speed| {
                (
                    format!("×{speed}"),
                    Action::Speed(speed),
                    campaign.speed != speed,
                )
            })
            .collect(),
    });
    for (id, count) in inventory.stacks().iter().filter(|(_, n)| *n > 0) {
        let Some(definition) = item(id) else { continue };
        let equipped = inventory.is_equipped(id);
        // The Web's verbs (`main.ts` inventory column).
        let label = if equipped {
            tr(lang, "卸下", "Unequip")
        } else if definition.is_armor() {
            tr(lang, "穿戴", "Wear")
        } else if matches!(definition.kind, ItemKind::Gun | ItemKind::Melee) {
            tr(lang, "裝備", "Equip")
        } else if definition.id == "cstove" {
            tr(lang, "開火煮", "Cook")
        } else if definition.raw {
            tr(lang, "煮", "Cook")
        } else if definition.mag > 0 {
            tr(lang, "取出子彈", "Unload")
        } else {
            match definition.kind {
                ItemKind::Food => tr(lang, "食用", "Eat"),
                ItemKind::Drink => tr(lang, "飲用", "Drink"),
                ItemKind::Med => tr(lang, "治療", "Heal"),
                _ => tr(lang, "使用", "Use"),
            }
        };
        let usable = definition.usable();
        let text = format!(
            "{} ×{}{}\n{} · {:.2} kg\n{}",
            definition.name(lang),
            count,
            if equipped {
                if definition.is_armor() {
                    tr(lang, " · 已穿戴", " · Worn")
                } else {
                    tr(lang, " · 已裝備", " · Equipped")
                }
            } else {
                ""
            },
            item_category_for(*definition, lang),
            definition.weight * *count as f32,
            definition.description(lang)
        );
        let mut row = if usable {
            Row::action(text, label, Action::Use(id.clone()), true)
        } else {
            Row::text(text)
        };
        row.item_kind = Some(definition.kind);
        row.equipped = equipped;
        row.armor = definition.is_armor();
        rows.push(row);
    }
    if inventory.stacks().iter().all(|(_, count)| *count == 0) {
        rows.push(Row::text(tr(lang, "背包是空的。", "Your bag is empty.")));
    }
    rows
}

fn shelter_rows(
    shelter: &Shelter,
    inventory: &Inventory,
    campaign: &Campaign,
    pos: [f32; 2],
    lang: Language,
    extras: &PanelExtras,
) -> Vec<Row> {
    let here = shelter.at_home(pos);
    let mut rows = Vec::new();
    if !here {
        let home = shelter.home.map_or_else(
            || tr(lang, "還沒有落腳的地方。", "You have no home yet.").to_string(),
            |home| match lang {
                Language::ZhTw => format!("家在你的{}。", bearing(pos, home, lang)),
                Language::En => format!("Home is {}.", bearing(pos, home, lang)),
            },
        );
        rows.push(Row::text(format!(
            "{}\n{home}",
            tr(
                lang,
                "回到家才能建造、存放或拜拜。",
                "Return home to build, deposit or pray."
            )
        )));
    }
    rows.push(Row::action(
        tr(
            lang,
            "把背包裡所有食物、水和藥放進共同存糧。",
            "Deposit all food, drinks and medicine from your bag.",
        ),
        tr(lang, "存放", "Deposit"),
        Action::Deposit,
        here,
    ));
    rows.push(Row::action(
        tr(
            lang,
            "神明廳拜拜：每天一次，安定大家的心。",
            "Pray at the household shrine once each day.",
        ),
        tr(lang, "拜拜", "Pray"),
        Action::Pray,
        here && shelter.pray_day != shelter.day,
    ));
    // Wave 4: the door and any infected companions come right after the
    // daily actions, ahead of the upgrades, so they stay on the first page.
    if let Some(outbreak) = extras.outbreak {
        rows.extend(defense_rows(
            shelter,
            inventory,
            outbreak,
            extras.home_barricaded,
            here.then_some(extras.home_cover).flatten(),
            campaign.game_min,
            here,
            lang,
        ));
        rows.extend(companion_rows(shelter, inventory, outbreak, here, lang));
        rows.extend(watch_rows(shelter, inventory, outbreak, here, lang));
    }
    rows.push(Row::heading(tr(lang, "整頓避難所", "Fix up the shelter")));
    for upgrade in [
        Upgrade::Boards,
        Upgrade::Steel,
        Upgrade::Beds,
        Upgrade::Stove,
        Upgrade::Rain,
        Upgrade::Planter,
    ] {
        let built = shelter.has(upgrade);
        let cost = upgrade
            .cost()
            .iter()
            .map(|(id, amount)| format!("{} ×{}", item_name(id, lang), amount))
            .collect::<Vec<_>>()
            .join(" / ");
        let enough = upgrade
            .cost()
            .iter()
            .all(|(id, count)| inventory.count(id) >= *count);
        rows.push(Row::action(
            format!(
                "{}\n{}\n{}",
                upgrade.name(lang),
                cost,
                upgrade.description(lang)
            ),
            if built {
                tr(lang, "已完成", "Built")
            } else {
                tr(lang, "建造", "Build")
            },
            Action::Build(upgrade),
            here && enough && !built,
        ));
    }
    rows.push(Row::heading(tr(lang, "一起住的人", "Who lives here")));
    for survivor in &shelter.group {
        let status = if survivor.dead {
            tr(lang, "已過世", "Deceased").to_owned()
        } else if !survivor.here {
            tr(lang, "還沒來", "Not here yet").to_owned()
        } else {
            match lang {
                Language::ZhTw => format!(
                    "飽 {:.0} / 病 {:.0} / 傷 {:.0} / 心情 {:.0}",
                    survivor.hunger, survivor.sick, survivor.hurt, survivor.mood
                ),
                Language::En => format!(
                    "Full {:.0} / Ill {:.0} / Hurt {:.0} / Mood {:.0}",
                    survivor.hunger, survivor.sick, survivor.hurt, survivor.mood
                ),
            }
        };
        let infection = extras
            .outbreak
            .and_then(|o| o.companions.iter().find(|c| c.id == survivor.id))
            .filter(|c| c.infection > 0.0 && survivor.here && !survivor.dead);
        let status = match infection {
            Some(c) => format!(
                "{status}\n{} {:.0}%·{}{}{}",
                tr(lang, "感染", "Infected"),
                c.infection.ceil(),
                crate::outbreak::Stage::of(c.infection).label(lang),
                if c.isolated {
                    tr(lang, "·隔離中", " · isolated")
                } else {
                    ""
                },
                if extras.outbreak.is_some_and(|_| c.held_until > 0.0) {
                    tr(lang, "·用過藥", " · treated")
                } else {
                    ""
                }
            ),
            None => status,
        };
        rows.push(Row::text(format!(
            "{} · {}\n{}",
            survivor.name(lang),
            survivor.role(lang),
            status
        )));
    }
    let stock = shelter
        .stash
        .stacks()
        .iter()
        .filter(|(_, count)| *count > 0)
        .map(|(id, count)| format!("{} ×{count}", item_name(id, lang)))
        .collect::<Vec<_>>();
    rows.push(Row::text(format!(
        "{}\n{}",
        tr(lang, "存糧", "Stockpile"),
        if stock.is_empty() {
            tr(lang, "空的", "Empty").to_owned()
        } else {
            stock.join(tr(lang, "、", ", "))
        }
    )));
    rows.push(Row::action(
        tr(
            lang,
            "到住處的水源附近接一瓶水。停水時無法取水。",
            "Fill a bottle near the water fixture at home. Unavailable during water cuts.",
        ),
        tr(lang, "裝飲用水", "Fill water"),
        Action::FillWater,
        here,
    ));
    rows
}

fn trade_rows(
    shelter: &Shelter,
    inventory: &Inventory,
    pos: [f32; 2],
    lang: Language,
    barter: u8,
) -> Vec<Row> {
    let nearby = trade_at(pos).is_some();
    let mut rows = Vec::new();
    if !nearby {
        rows.push(Row::text(tr(
            lang,
            "走到交易點附近才能買賣。",
            "Walk close to a trading spot to barter.",
        )));
        for spot in TRADE_SPOTS {
            rows.push(Row::text(format!(
                "{}\n{}",
                spot.name(lang),
                bearing(pos, spot.pos, lang)
            )));
        }
    }
    for id in TRADE_ITEMS.iter().copied().filter(|id| *id != "cig") {
        let buy = shelter.buy_price(id, barter);
        let sell = shelter.sell_price(id, barter);
        let def = item(id);
        rows.push(Row {
            text: format!("{} ×{}", item_name(id, lang), inventory.count(id)),
            item_kind: def.map(|d| d.kind),
            equipped: false,
            armor: def.is_some_and(|d| d.is_armor()),
            heading: false,
            buttons: vec![
                (
                    format!("{} {}", tr(lang, "買", "Buy"), buy),
                    Action::Buy(id.to_owned()),
                    nearby && inventory.count("cig") >= buy as u32,
                ),
                (
                    format!("{} {}", tr(lang, "賣", "Sell"), sell),
                    Action::Sell(id.to_owned()),
                    nearby && inventory.count(id) > 0,
                ),
            ],
        });
    }
    rows
}

fn moral_rows(inventory: &Inventory, lang: Language) -> Vec<Row> {
    vec![
        Row::text(tr(
            lang,
            "這戶還有人住。門縫裡，一位獨居的阿公縮在床邊，櫃子裡是他的藥和最後一點米。",
            "Someone still lives here. An elderly man is alone by his bed. The cabinet holds his medicine and the last of his rice.",
        )),
        Row::action(
            tr(
                lang,
                "還是拿走：大家心情下降，良心下降。",
                "Take it anyway: group morale and conscience fall.",
            ),
            tr(lang, "拿走", "Take"),
            Action::Moral(MoralChoice::Take),
            true,
        ),
        Row::action(
            tr(
                lang,
                "留一包米給他：花費米 ×1，良心提升。",
                "Leave him rice: costs rice ×1, raises conscience.",
            ),
            tr(lang, "送米", "Give"),
            Action::Moral(MoralChoice::Give),
            inventory.count("rice") > 0,
        ),
        Row::action(
            tr(lang, "輕輕把門帶上。", "Quietly close the door."),
            tr(lang, "離開", "Leave"),
            Action::Moral(MoralChoice::Leave),
            true,
        ),
    ]
}

/// Which way and how far, for a survivor without a map open.
fn bearing(from: [f32; 2], to: [f32; 2], lang: Language) -> String {
    let (dx, dz) = (to[0] - from[0], to[1] - from[1]);
    let distance = dx.hypot(dz);
    if distance < 8.0 {
        return tr(lang, "就在附近", "close by").to_owned();
    }
    // The survivor map puts north up: −z is north, +x is east.
    let turn = (dx.atan2(-dz).to_degrees() + 360.0 + 22.5) % 360.0;
    let (zh, en) = [
        ("北", "north"),
        ("東北", "north-east"),
        ("東", "east"),
        ("東南", "south-east"),
        ("南", "south"),
        ("西南", "south-west"),
        ("西", "west"),
        ("西北", "north-west"),
    ][(turn / 45.0) as usize % 8];
    let metres = ((distance / 10.0).round() * 10.0) as u32;
    match lang {
        Language::ZhTw => format!("{zh}方，約 {metres} 公尺"),
        Language::En => format!("{metres} m {en}"),
    }
}

/// Wrapped lines of `text` at `font` px in `width`, with full-width CJK.
fn wrapped_lines(text: &str, font: f32, width: f32) -> f32 {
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

const BUTTON_W: f32 = 72.0;
const BUTTON_GAP: f32 = 5.0;
const BADGE_W: f32 = 42.0;
const TITLE_LINE: f32 = 19.0;
const DETAIL_LINE: f32 = 16.0;
const HEADING_H: f32 = 34.0;

/// Three or more buttons (the time speeds) are narrower, so the label keeps
/// room for a word.
fn button_w(row: &Row) -> f32 {
    if row.buttons.len() >= 3 {
        return 52.0;
    }
    // Room for a longer label such as 裝飲用水 at the button's 15 px.
    let label = row
        .buttons
        .iter()
        .map(|(label, _, _)| {
            label
                .chars()
                .map(|ch| if ch.is_ascii() { 0.56 } else { 1.0 })
                .sum::<f32>()
        })
        .fold(0.0, f32::max);
    (label * 15.0 + 20.0).clamp(BUTTON_W, 112.0)
}

fn text_width(row: &Row, width: f32) -> f32 {
    let buttons = row.buttons.len() as f32 * (button_w(row) + BUTTON_GAP);
    let badge = if row.item_kind.is_some() {
        BADGE_W
    } else {
        0.0
    };
    // Node padding is 4 px each side.
    (width - buttons - badge - 18.0).max(40.0)
}

/// A card's height from the fonts it is drawn in: a 14 px title over 12 px
/// details, or one 15 px block.
fn row_height(row: &Row, width: f32) -> f32 {
    if row.heading {
        return HEADING_H;
    }
    let text_w = text_width(row, width);
    match row.text.split_once('\n') {
        Some((title, detail)) => (12.0
            + wrapped_lines(title, 14.0, text_w) * TITLE_LINE
            + wrapped_lines(detail, 12.0, text_w) * DETAIL_LINE
            + 10.0)
            .max(52.0),
        None => (wrapped_lines(&row.text, 15.0, text_w) * 20.0 + 16.0).max(52.0),
    }
}

/// Lays `rows` out top to bottom from `top`; returns the content height.
fn list_rows(frame: &mut Frame, rows: &[Row], x: f32, width: f32, top: f32, lang: Language) -> f32 {
    let mut y = top;
    for row in rows {
        let height = row_height(row, width);
        if row.heading {
            frame.text(
                ScreenRect::new(x + 2.0, y + 6.0, width - 4.0, height - 8.0),
                row.text.clone(),
                15.0,
            );
            frame.tone(Tone::Heading);
            frame.middle();
            y += height;
            continue;
        }
        let bw = button_w(row);
        let action_width = row.buttons.len() as f32 * (bw + BUTTON_GAP);
        frame.cards.push((
            ScreenRect::new(x, y + 1.0, width, height - 5.0),
            row.equipped,
        ));
        let badge_w = if row.item_kind.is_some() {
            BADGE_W
        } else {
            0.0
        };
        if let Some(kind) = row.item_kind {
            let badge = if row.armor {
                tr(lang, "甲", "AR")
            } else {
                item_badge(kind, lang)
            };
            frame.text(
                ScreenRect::new(x + 5.0, y + 9.0, 32.0, 32.0),
                badge.to_owned(),
                13.0,
            );
            frame.tone(if row.armor {
                Tone::ArmorBadge
            } else {
                Tone::Badge(kind)
            });
        }
        let text_x = x + badge_w + 3.0;
        let text_w = (width - action_width - badge_w - 6.0).max(1.0);
        if let Some((title, detail)) = row.text.split_once('\n') {
            let title_h = wrapped_lines(title, 14.0, text_width(row, width)) * TITLE_LINE;
            frame.text(
                ScreenRect::new(text_x, y + 4.0, text_w, title_h + 8.0),
                title.to_owned(),
                14.0,
            );
            frame.text(
                ScreenRect::new(
                    text_x,
                    y + 4.0 + title_h + 2.0,
                    text_w,
                    (height - title_h - 12.0).max(DETAIL_LINE + 8.0),
                ),
                detail.to_owned(),
                12.0,
            );
            frame.tone(Tone::Muted);
        } else {
            frame.text(
                ScreenRect::new(text_x, y + 1.0, text_w, height - 5.0),
                row.text.clone(),
                15.0,
            );
            if wrapped_lines(&row.text, 15.0, text_width(row, width)) <= 1.0 {
                frame.middle();
            }
        }
        let button_h = (height - 12.0).clamp(36.0, 44.0);
        let button_y = y + 1.0 + (height - 5.0 - button_h) * 0.5;
        for (i, (label, action, enabled)) in row.buttons.iter().enumerate() {
            frame.button(
                ScreenRect::new(
                    x + width - action_width + BUTTON_GAP + i as f32 * (bw + BUTTON_GAP),
                    button_y,
                    bw,
                    button_h,
                ),
                label.clone(),
                action.clone(),
                *enabled,
            );
        }
        y += height;
    }
    y - top
}

fn view_name(view: View, lang: Language) -> &'static str {
    match view {
        View::Inventory => tr(lang, "背包", "Bag"),
        View::Shelter => tr(lang, "避難所", "Shelter"),
        View::Trade => tr(lang, "交易", "Barter"),
        View::Journal => tr(lang, "日誌", "Journal"),
        View::Moral => tr(lang, "門後的人", "Behind the door"),
        View::Scavenge => tr(lang, "搜刮", "Scavenge"),
        View::Talk => tr(lang, "交談", "Talk"),
    }
}

#[derive(Default)]
struct PanelExtras<'a> {
    loot: Option<(&'a ScavengeSession, &'a ScavengeState)>,
    door: Option<bool>,
    talk: Option<&'a crate::dialogue::DialogueCard>,
    /// Wave 4: the outbreak record and whether the shelter door is barricaded.
    outbreak: Option<&'a crate::outbreak::OutbreakState>,
    home_barricaded: bool,
    home_cover: Option<crate::outbreak::siege::ShelterCover>,
    selected: Option<crate::roles::SelectedRole>,
}

/// Wave 4: urgent rows for each infected companion (treat / isolate).
fn companion_rows(
    shelter: &Shelter,
    inventory: &Inventory,
    outbreak: &crate::outbreak::OutbreakState,
    here: bool,
    lang: Language,
) -> Vec<Row> {
    let mut rows = Vec::new();
    let doses = inventory.count("antiviral") + shelter.stash.count("antiviral");
    for survivor in shelter.group.iter().filter(|g| g.here && !g.dead) {
        let Some(c) = outbreak
            .companions
            .iter()
            .find(|c| c.id == survivor.id && c.infection > 0.0)
        else {
            continue;
        };
        let stage = crate::outbreak::Stage::of(c.infection).label(lang);
        rows.push(Row::action(
            match lang {
                Language::ZhTw => format!(
                    "{}被感染了（{:.0}%·{stage}）。給一劑廣效抗病毒劑（背包＋存糧 ×{doses}）：感染 −40%，十小時內不惡化。",
                    survivor.name(lang),
                    c.infection.ceil()
                ),
                Language::En => format!(
                    "{} is infected ({:.0}% · {stage}). Give a broad-spectrum antiviral (pack + stockpile ×{doses}): infection −40 %, held for ten hours.",
                    survivor.name(lang),
                    c.infection.ceil()
                ),
            },
            tr(lang, "給藥", "Treat"),
            Action::Treat(survivor.id.clone()),
            here && doses > 0,
        ));
        // The costs as they are charged (siege.rs).
        let (now, others, hourly, low) = (
            crate::outbreak::siege::ISOLATE_MOOD,
            crate::outbreak::siege::ISOLATE_OTHERS_MOOD,
            crate::outbreak::siege::ISOLATED_MOOD_PER_HOUR,
            crate::outbreak::siege::LOW_MOOD,
        );
        let name = survivor.name(lang);
        rows.push(Row::action(
            match (lang, c.isolated) {
                (Language::ZhTw, false) => format!(
                    "{name}沒有隔離。隔離後屍變不會咬到別人，但{name}心情先 −{now}，之後每小時 −{hourly}，其他人 −{others}。心情低於 {low}，感染惡化得更快。"
                ),
                (Language::ZhTw, true) => format!(
                    "{name}正在隔離，屍變不會咬到別人。心情每小時 −{hourly}；低於 {low}，感染惡化得更快。"
                ),
                (Language::En, false) => format!(
                    "{name} is not isolated. Isolated, {name} cannot bite anyone on turning, but loses {now} mood at once and {hourly} an hour; everyone else loses {others}. Below {low} mood the infection grows faster."
                ),
                (Language::En, true) => format!(
                    "{name} is isolated and cannot bite anyone on turning. Mood falls {hourly} an hour; below {low} the infection grows faster."
                ),
            },
            if c.isolated {
                tr(lang, "解除隔離", "Release")
            } else {
                tr(lang, "隔離", "Isolate")
            },
            Action::Isolate(survivor.id.clone()),
            here,
        ));
    }
    rows
}

/// Wave 4: who keeps watch at night, and the planks left at home for it.
fn watch_rows(
    shelter: &Shelter,
    inventory: &Inventory,
    outbreak: &crate::outbreak::OutbreakState,
    here: bool,
    lang: Language,
) -> Vec<Row> {
    use crate::outbreak::siege;
    let mut rows = Vec::new();
    let home = || shelter.group.iter().filter(|g| g.here && !g.dead);
    if home().next().is_some() {
        let keeper = home().find(|g| g.id == outbreak.watch);
        let who = match keeper {
            Some(g) => {
                let hurdle = siege::watch_hurdle(g, &outbreak.companions, lang);
                match lang {
                    Language::ZhTw => hurdle.map_or_else(
                        || g.name(lang).to_owned(),
                        |why| format!("{}（{why}，今晚顧不了）", g.name(lang)),
                    ),
                    Language::En => hurdle.map_or_else(
                        || g.name(lang).to_owned(),
                        |why| format!("{} ({why}: not tonight)", g.name(lang)),
                    ),
                }
            }
            None => tr(lang, "沒有人", "nobody").to_owned(),
        };
        let planks = siege::WATCH_PLANKS;
        let mood = siege::WATCH_MOOD;
        rows.push(Row::action(
            match lang {
                Language::ZhTw => format!(
                    "守夜：{who}\n感染者撞門時，守夜的人用家裡的木板補門，每波最多 {planks} 塊（阿迪 {} 塊），心情 −{mood}。門破了，守夜的人最先被咬。",
                    planks + 1
                ),
                Language::En => format!(
                    "On watch: {who}\nWhile the infected batter the door, the watch nails planks from home over it: up to {planks} a wave (Adi {}), at {mood} mood. If the door breaks, the watch is bitten first.",
                    planks + 1
                ),
            },
            if keeper.is_some() {
                tr(lang, "換人", "Change")
            } else {
                tr(lang, "派人", "Assign")
            },
            Action::Watch,
            here && (keeper.is_some()
                || !siege::next_watch("", &shelter.group, &outbreak.companions).is_empty()),
        ));
    }
    let stored = shelter.stash.count("plank");
    let carried = inventory.count("plank");
    let mut planks = Row::action(
        match lang {
            Language::ZhTw => format!("家裡的木板 ×{stored}\n守夜和修門都會用到。"),
            Language::En => format!("Planks at home ×{stored}\nFor the watch and for repairs."),
        },
        tr(lang, "放一塊", "Leave 1"),
        Action::StorePlank,
        here && carried > 0,
    );
    planks.buttons.push((
        tr(lang, "拿一塊", "Take 1").to_owned(),
        Action::TakePlank,
        here && stored > 0,
    ));
    rows.push(planks);
    rows
}

/// Wave 4: the shelter door's state and its repair.
fn defense_rows(
    shelter: &Shelter,
    inventory: &Inventory,
    outbreak: &crate::outbreak::OutbreakState,
    barricaded: bool,
    cover: Option<crate::outbreak::siege::ShelterCover>,
    now: f32,
    here: bool,
    lang: Language,
) -> Vec<Row> {
    let max = crate::outbreak::siege::shelter_door_max(shelter, barricaded);
    let damage = outbreak.door_damage.min(max);
    let broken = damage >= max;
    let state = format!(
        "{} {:.0}/{:.0}{}{}",
        tr(lang, "避難所大門 耐久", "Shelter door"),
        max - damage,
        max,
        if barricaded {
            tr(lang, " · 已封門", " · barricaded")
        } else {
            ""
        },
        if broken {
            tr(lang, " · 已撞壞", " · broken")
        } else {
            ""
        }
    );
    let mut exposure = cover
        // A broken door cannot be shut: what to do about it comes next.
        .filter(|cover| !broken || *cover != crate::outbreak::siege::ShelterCover::DoorOpen)
        .and_then(|cover| cover.unsafe_night_notice(lang))
        .map_or_else(String::new, |notice| format!("{notice}\n"));
    if broken {
        exposure.push_str(tr(
            lang,
            "修好以前，每一波都會直接走進來，咬人、打翻存糧。\n",
            "Until it is repaired every wave walks straight in, bites and tramples the stores.\n",
        ));
    }
    let planks = inventory.count("plank");
    let stored = shelter.stash.count("plank");
    let plan = crate::outbreak::siege::next_wave_minute(now).map_or_else(String::new, |at| {
        let hour = at / 60 % 24;
        let minute = at % 60;
        match lang {
            Language::ZhTw => {
                format!("下波 {hour:02}:{minute:02} · 木板：背包 {planks}、家裡 {stored}\n")
            }
            Language::En => {
                format!(
                    "Next wave {hour:02}:{minute:02} · Planks: {planks} in bag, {stored} at home\n"
                )
            }
        }
    });
    vec![Row::action(
        format!(
            "{state}\n{exposure}{plan}{}",
            tr(
                lang,
                "每塊木板修復 30 點。封門（槌子＋木板）、釘木板封窗、鐵板加固大門都會提高上限。",
                "Each plank repairs 30. A barricade (hammer + plank), boarded windows and steel plates all raise the cap.",
            )
        ),
        tr(lang, "修門", "Repair"),
        Action::RepairDoor,
        here && damage > 0.0 && planks + stored > 0,
    )]
}

fn talk_rows(card: Option<&crate::dialogue::DialogueCard>) -> Vec<Row> {
    let Some(card) = card else {
        return Vec::new();
    };
    let mut rows = vec![Row::text(card.body.clone())];
    rows.extend(card.options.iter().enumerate().map(|(i, option)| {
        Row::action(
            option.detail.clone(),
            &option.label,
            Action::Talk(i),
            option.enabled,
        )
    }));
    rows
}

fn make_frame(
    viewport: Vec2,
    state: &PanelState,
    shelter: &Shelter,
    inventory: &Inventory,
    campaign: &Campaign,
    needs: &PlayerNeeds,
    pos: [f32; 2],
    lang: Language,
    notice: &WorldNotice,
    save: &SaveStatus,
    extras: PanelExtras,
) -> Frame {
    if state.view == Some(View::Scavenge) {
        return super::scavenge::make_frame(
            viewport,
            state.scroll,
            extras.loot,
            inventory,
            lang,
            notice,
            save,
        );
    }
    let mut frame = Frame::default();
    let toolbar = toolbar_rects(viewport);
    let Some(view) = state.view else {
        for (rect, label, action) in [
            (
                toolbar[0],
                tr(lang, "背包 I", "Bag I"),
                Action::Open(View::Inventory),
            ),
            (
                toolbar[1],
                tr(lang, "避難所 H", "Shelter H"),
                Action::Open(View::Shelter),
            ),
            (
                toolbar[2],
                tr(lang, "交易 T", "Trade T"),
                Action::Open(View::Trade),
            ),
            (toolbar[3], tr(lang, "互動 E", "Use E"), Action::Interact),
            (toolbar[4], tr(lang, "暫停", "Pause"), Action::Pause),
        ] {
            frame.button(rect, label.to_owned(), action, true);
        }
        let quick = quick_action_rects(viewport);
        if inventory.count("grenade") > 0 || inventory.count("oldgrenade") > 0 {
            let gren_id = if inventory.count("grenade") > 0 {
                "grenade"
            } else {
                "oldgrenade"
            };
            frame.button(
                quick[0],
                tr(lang, "投彈", "Frag").to_owned(),
                Action::Use(gren_id.to_owned()),
                true,
            );
        }
        if inventory.count("jpradio") > 0 {
            frame.button(
                quick[1],
                tr(lang, "無線電", "Radio").to_owned(),
                Action::Use("jpradio".to_owned()),
                true,
            );
        }
        // Gameplay notices share the HUD context slot and expire there. A fixed
        // screen-centre toast obscured the radio card on short portrait phones.
        return frame;
    };

    let panel = panel_rect(viewport);
    frame.panel = Some(panel);
    // A phone on its side: one summary line, the status beside the buttons.
    let compact = panel.height() < 480.0;
    let x = panel.min.x + 10.0;
    let width = (panel.width() - 20.0).max(1.0);
    let header_y = panel.min.y + 8.0;
    let title = match view {
        View::Shelter => match lang {
            Language::ZhTw => format!("避難所・第 {} 天", shelter.day),
            Language::En => format!("Shelter · Day {}", shelter.day),
        },
        View::Trade => trade_at(pos).map_or_else(
            || view_name(view, lang).to_string(),
            |i| TRADE_SPOTS[i].name(lang).to_string(),
        ),
        View::Talk => extras.talk.map_or_else(
            || view_name(view, lang).to_string(),
            |card| card.title.clone(),
        ),
        _ => view_name(view, lang).to_string(),
    };
    frame.text(
        ScreenRect::new(x, header_y, width - 64.0, 42.0),
        title,
        23.0,
    );
    frame.tone(Tone::Heading);
    frame.middle();
    frame.button(
        ScreenRect::new(x + width - 64.0, header_y, 64.0, 42.0),
        tr(lang, "關閉", "Close").to_owned(),
        Action::Close,
        true,
    );

    let mut y = header_y + 50.0;
    if view != View::Moral && view != View::Talk {
        let gap = 5.0;
        let tab_w = (width - gap * 3.0) / 4.0;
        for (i, tab) in [View::Inventory, View::Shelter, View::Trade, View::Journal]
            .into_iter()
            .enumerate()
        {
            frame.button(
                ScreenRect::new(x + i as f32 * (tab_w + gap), y, tab_w, 38.0),
                view_name(tab, lang).to_owned(),
                Action::Open(tab),
                view != tab,
            );
            if view == tab {
                frame.tone(Tone::Selected);
            }
        }
        y += 46.0;
    }
    let barter = extras.selected.map_or(0, |s| s.role().skills.barter);
    let summary = match view {
        View::Inventory => {
            let armor_pct = (inventory.armor_reduction() * 100.0).round() as u32;
            let armor_text = if armor_pct > 0 {
                match lang {
                    Language::ZhTw => format!(" · 防護 -{armor_pct}%"),
                    Language::En => format!(" · Armor -{armor_pct}%"),
                }
            } else {
                String::new()
            };
            let base = match lang {
                Language::ZhTw => format!(
                    "負重 {:.1} kg · 飽食 {:.0} · 水分 {:.0} · 疲勞 {:.0}{armor_text}",
                    inventory.weight(),
                    needs.hunger,
                    needs.thirst,
                    needs.fatigue
                ),
                Language::En => format!(
                    "Pack {:.1} kg · Fullness {:.0} · Hydration {:.0} · Fatigue {:.0}{armor_text}",
                    inventory.weight(),
                    needs.hunger,
                    needs.thirst,
                    needs.fatigue
                ),
            };
            if let Some(sel) = extras.selected {
                let role = sel.role();
                format!(
                    "{base}\n{} · {}",
                    role.card_line(sel.gender, lang),
                    role.skill_summary(lang)
                )
            } else {
                base
            }
        }
        // The Web's own line (`main.ts` openSurv).
        View::Shelter => {
            let line = match lang {
                Language::ZhTw => format!(
                    "平均心情 {} · 物資緊縮 ×{:.2} · 良心 {}",
                    shelter.avg_mood(),
                    shelter.scarcity,
                    shelter.karma
                ),
                Language::En => format!(
                    "Average morale {} · Supply scarcity ×{:.2} · Conscience {}",
                    shelter.avg_mood(),
                    shelter.scarcity,
                    shelter.karma
                ),
            };
            if shelter.event.is_empty() {
                line
            } else {
                format!("{}\n{line}", shelter.event)
            }
        }
        View::Trade => {
            let base = match lang {
                Language::ZhTw => format!(
                    "你有 長樂菸 ×{}。今天的行情（物資緊縮 ×{:.2}），以包菸計價。",
                    inventory.count("cig"),
                    shelter.scarcity
                ),
                Language::En => format!(
                    "You have Changle cigarettes ×{}. Today's prices (supply scarcity ×{:.2}), in packs.",
                    inventory.count("cig"),
                    shelter.scarcity
                ),
            };
            if barter > 0 {
                let suffix = match lang {
                    Language::ZhTw => format!("議價專長 Lv{barter}"),
                    Language::En => format!("Barter perk Lv{barter}"),
                };
                format!("{base}\n{suffix}")
            } else {
                base
            }
        }
        View::Journal | View::Moral | View::Scavenge | View::Talk => String::new(),
    };
    if !summary.is_empty() {
        if compact {
            frame.text(
                ScreenRect::new(x, y, width, 24.0),
                summary.replace('\n', " · "),
                13.0,
            );
            frame.middle();
            y += 26.0;
        } else {
            // Two lines, or three when the survivor's skills wrap on a phone.
            let height = wrapped_lines(&summary, 14.0, width - 4.0).clamp(2.0, 4.0) * 19.0 + 6.0;
            frame.text(ScreenRect::new(x, y, width, height), summary, 14.0);
            y += height + 4.0;
        }
        frame.tone(Tone::Muted);
    }
    let footer_y = panel.max.y - 52.0;
    let list_bottom = if compact {
        footer_y - 4.0
    } else {
        footer_y - 46.0
    };
    let rows = match view {
        View::Inventory => inventory_rows(inventory, campaign, lang, extras.door),
        View::Shelter => shelter_rows(shelter, inventory, campaign, pos, lang, &extras),
        View::Trade => trade_rows(shelter, inventory, pos, lang, barter),
        View::Moral => moral_rows(inventory, lang),
        View::Talk => talk_rows(extras.talk),
        View::Journal => journal_rows(campaign, shelter, lang),
        View::Scavenge => Vec::new(),
    };
    let list = ScreenRect::new(x, y, width, (list_bottom - y).max(42.0));
    frame.begin_list(list);
    let content_h = list_rows(&mut frame, &rows, x, width, y, lang);
    frame.end_list(content_h, state.scroll);
    let status = if let Some(error) = &save.error {
        error.clone()
    } else if !notice.text.is_empty() {
        notice.text.clone()
    } else {
        save.notice.clone()
    };
    let arrow_w = 52.0;
    let scrollable = frame.max_scroll() > 0.0;
    frame.scroll_buttons(
        ScreenRect::new(x, footer_y, arrow_w, 42.0),
        ScreenRect::new(x + arrow_w + 5.0, footer_y, arrow_w, 42.0),
    );
    let saves = view != View::Moral && view != View::Talk;
    let nav_w = (width * 0.24).min(110.0);
    if compact {
        let left = if scrollable {
            x + arrow_w * 2.0 + 14.0
        } else {
            x
        };
        let right = if saves {
            x + width - nav_w - 8.0
        } else {
            x + width
        };
        frame.text(
            ScreenRect::new(left, footer_y, (right - left).max(1.0), 42.0),
            status,
            12.0,
        );
        frame.middle();
    } else {
        frame.text(
            ScreenRect::new(x, footer_y - 42.0, width, 38.0),
            status,
            13.0,
        );
        frame.middle();
    }
    frame.tone(Tone::Muted);
    if saves {
        frame.button(
            ScreenRect::new(x + width - nav_w, footer_y, nav_w, 42.0),
            tr(lang, "儲存", "Save").to_owned(),
            Action::Save,
            true,
        );
    }
    frame
}

#[derive(SystemParam)]
pub(super) struct PanelWorld<'w, 's> {
    player: Query<'w, 's, &'static Transform, With<Player>>,
    shelter: ResMut<'w, Shelter>,
    inventory: ResMut<'w, Inventory>,
    campaign: Res<'w, Campaign>,
    needs: Res<'w, PlayerNeeds>,
    prompt: Res<'w, MoralPrompt>,
    dialogue: ResMut<'w, crate::dialogue::Dialogue>,
    lang: Res<'w, Language>,
    notice: ResMut<'w, WorldNotice>,
    save_status: Res<'w, SaveStatus>,
    hint: Option<Res<'w, InteractionHint>>,
    geometry: Option<Res<'w, crate::hud::HudGeometry>>,
    scavenge: ResMut<'w, ScavengeSession>,
    progress: Option<Res<'w, ScavengeState>>,
    obstacles: Option<Res<'w, crate::map::Obstacles>>,
    outbreak: Option<ResMut<'w, crate::outbreak::OutbreakState>>,
    selected: Option<Res<'w, crate::roles::SelectedRole>>,
}

/// What scrolls a panel's list: the wheel, and a held mouse or finger.
#[derive(SystemParam)]
pub(super) struct PanelPointer<'w, 's> {
    mouse: Option<Res<'w, ButtonInput<MouseButton>>>,
    touches: Option<Res<'w, Touches>>,
    wheel: MessageReader<'w, 's, bevy::input::mouse::MouseWheel>,
    map: Option<Res<'w, crate::worldmap::MapOpen>>,
}

impl PanelPointer<'_, '_> {
    fn held(&self) -> bool {
        self.mouse
            .as_ref()
            .is_some_and(|mouse| mouse.pressed(MouseButton::Left))
            || self
                .touches
                .as_ref()
                .is_some_and(|touches| touches.iter().next().is_some())
    }

    fn position(&self, window: Option<&Window>) -> Option<Vec2> {
        if self.mouse.as_ref().is_some_and(|mouse| {
            mouse.pressed(MouseButton::Left) || mouse.just_released(MouseButton::Left)
        }) {
            return window.and_then(Window::cursor_position);
        }
        let touches = self.touches.as_ref()?;
        touches
            .iter()
            .next()
            .or_else(|| touches.iter_just_released().next())
            .map(|touch| touch.position())
    }
}

pub(super) fn drive_panels(
    flow: Res<State<GameFlow>>,
    pause: Res<PauseOpen>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    controls: Option<Res<crate::input::ControlPreferences>>,
    consumed: Res<ConsumedPresses>,
    mut state: ResMut<PanelState>,
    mut modal: ResMut<UiModal>,
    world: PanelWorld,
    mut opens: MessageReader<OpenPanel>,
    mut world_actions: MessageWriter<WorldAction>,
    mut saves: MessageWriter<SaveGame>,
    mut pauses: MessageWriter<TogglePause>,
    mut sound: MessageWriter<SfxEvent>,
    mut talk_choices: MessageWriter<crate::dialogue::DialogueChosen>,
    mut pointer: PanelPointer,
) {
    let PanelWorld {
        player,
        mut shelter,
        mut inventory,
        campaign,
        needs,
        prompt,
        mut dialogue,
        lang,
        mut notice,
        save_status,
        hint,
        geometry,
        mut scavenge,
        progress,
        obstacles,
        mut outbreak,
        selected,
    } = world;
    let home_barricaded = obstacles.as_deref().is_some_and(|o| {
        crate::outbreak::siege::home_door_for(shelter.home)
            .is_some_and(|(id, _)| o.doors().is_barricaded(id))
    });
    let previous_view = state.view;
    if flow.get() != &GameFlow::Playing || pause.0 {
        state.show(None);
        scavenge.target = None;
        modal.open = false;
        opens.clear();
        return;
    }
    if pointer.map.as_ref().is_some_and(|m| m.0) && opens.is_empty() {
        state.show(None);
        scavenge.target = None;
        modal.open = true;
        return;
    }
    for open in opens.read() {
        let view = match open.0 {
            PanelKind::Inventory => Some(View::Inventory),
            PanelKind::Shelter => Some(View::Shelter),
            PanelKind::Trade => Some(View::Trade),
            PanelKind::Journal => Some(View::Journal),
            PanelKind::Scavenge => scavenge.target.as_ref().map(|_| View::Scavenge),
            PanelKind::Close => None,
        };
        // Another container is a new list even in the same view.
        state.show(None);
        state.show(view);
    }
    if prompt.0.is_some() && state.view != Some(View::Moral) {
        state.show(Some(View::Moral));
    } else if prompt.0.is_none() && state.view == Some(View::Moral) {
        state.show(None);
    }
    if prompt.0.is_none() {
        if dialogue.0.is_some() && state.view != Some(View::Talk) {
            state.show(Some(View::Talk));
            scavenge.target = None;
        } else if dialogue.0.is_none() && state.view == Some(View::Talk) {
            state.show(None);
        }
    }
    let viewport = windows
        .iter()
        .next()
        .map(|w| Vec2::new(w.width(), w.height()))
        .unwrap_or(Vec2::new(1280.0, 720.0));
    let pos = position(&player);
    let mut frame = make_frame(
        viewport,
        &state,
        &shelter,
        &inventory,
        &campaign,
        &needs,
        pos,
        *lang,
        &notice,
        &save_status,
        PanelExtras {
            loot: progress.as_deref().map(|progress| (&*scavenge, progress)),
            door: obstacles.as_deref().and_then(|obstacles| {
                crate::doors::nearest_door(Vec2::from_array(pos), obstacles)
                    .map(|door| obstacles.doors().is_barricaded(door.id))
            }),
            talk: dialogue.0.as_ref(),
            outbreak: outbreak.as_deref(),
            home_barricaded,
            home_cover: obstacles.as_deref().and_then(|o| {
                crate::outbreak::siege::shelter_cover(o, shelter.home, Vec2::from_array(pos))
            }),
            selected: selected.as_deref().copied(),
        },
    );
    apply_interaction_label(&mut frame, hint.as_deref());
    apply_binding_labels(&mut frame, controls.as_deref(), *lang);
    // A press in the list waits: dragged, it scrolls; released in place, it
    // presses what is under it. Everything else acts on the press.
    let mut action = None;
    for point in &consumed.points {
        if state.view.is_some() && frame.in_list(*point) {
            state.drag = Some(Drag {
                start: *point,
                scroll: frame.scroll,
                moved: 0.0,
            });
            continue;
        }
        if action.is_none() {
            action = frame.action_at(*point).or_else(|| {
                (state.view.is_none()
                    && campaign.notice_t > 0.0
                    && geometry
                        .as_ref()
                        .and_then(|g| g.banner)
                        .is_some_and(|rect| rect.contains(*point)))
                .then_some(Action::Open(View::Journal))
            });
        }
    }
    let window = windows.iter().next();
    let mut scroll = frame.scroll;
    let max_scroll = frame.max_scroll();
    if let Some(mut drag) = state.drag {
        if let Some(at) = pointer.position(window) {
            let dy = at.y - drag.start.y;
            drag.moved = drag.moved.max(dy.abs());
            if drag.moved > DRAG_SLOP {
                scroll = drag.scroll - dy;
            }
        }
        if pointer.held() {
            state.drag = Some(drag);
        } else {
            state.drag = None;
            if drag.moved <= DRAG_SLOP && action.is_none() {
                action = frame.action_at(drag.start);
            }
        }
    }
    if let Some(list) = frame.list {
        let over = window
            .and_then(Window::cursor_position)
            .is_some_and(|at| frame.panel.is_some_and(|panel| panel.contains(at)));
        for wheel in pointer.wheel.read() {
            if over {
                scroll -= match wheel.unit {
                    bevy::input::mouse::MouseScrollUnit::Line => wheel.y * 48.0,
                    bevy::input::mouse::MouseScrollUnit::Pixel => wheel.y,
                };
            }
        }
        if keys.just_pressed(KeyCode::PageDown) {
            scroll += scroll_step(list.height());
        }
        if keys.just_pressed(KeyCode::PageUp) {
            scroll -= scroll_step(list.height());
        }
    } else {
        pointer.wheel.clear();
    }
    state.scroll = scroll.clamp(0.0, max_scroll);
    if state.view.is_some() && keys.just_pressed(KeyCode::Escape) {
        keys.clear_just_pressed(KeyCode::Escape);
        action = Some(Action::Close);
    } else if state.view != Some(View::Moral) && state.view != Some(View::Talk) {
        let controls = controls
            .as_deref()
            .unwrap_or_else(|| crate::input::ControlPreferences::default_ref());
        for (action_key, view) in [
            (crate::input::ControlAction::Inventory, View::Inventory),
            (crate::input::ControlAction::Shelter, View::Shelter),
            (crate::input::ControlAction::Trade, View::Trade),
        ] {
            if controls.just_pressed(&keys, action_key) {
                controls.clear_just_pressed(&mut keys, action_key);
                action = Some(if state.view == Some(view) {
                    Action::Close
                } else {
                    Action::Open(view)
                });
            }
        }
    }
    if let Some(action) = &action {
        println!("DTUI action={action:?}");
    }
    let buying = matches!(action, Some(Action::Buy(_)));
    match action {
        Some(Action::Open(view)) => {
            state.show(Some(view));
            sound.write(SfxEvent::Ui { confirm: false });
        }
        Some(Action::Close) => {
            if state.view == Some(View::Moral) {
                world_actions.write(WorldAction::Moral(MoralChoice::Leave));
            }
            if state.view == Some(View::Talk) {
                dialogue.0 = None;
            }
            state.show(None);
            sound.write(SfxEvent::Ui { confirm: false });
        }
        Some(Action::Page(step)) => {
            let to = frame
                .list
                .map_or(0.0, |list| step as f32 * scroll_step(list.height()))
                .min(max_scroll);
            if to != state.scroll {
                sound.write(SfxEvent::Ui { confirm: false });
            }
            state.scroll = to;
        }
        Some(Action::Deposit) => {
            notice.text = match shelter.deposit(&mut inventory, pos) {
                Ok(count) => {
                    if count > 0 {
                        sound.write(SfxEvent::Pickup);
                    }
                    tr(
                        *lang,
                        "物資放進了存糧。",
                        "Supplies added to the stockpile.",
                    )
                    .to_owned()
                }
                Err(error) => error.message(*lang).to_owned(),
            }
        }
        Some(Action::Pray) => {
            let before = shelter.pray_day;
            notice.text = match shelter.pray_at(pos, *lang) {
                Ok(message) => {
                    if shelter.pray_day != before {
                        sound.write(SfxEvent::Ui { confirm: true });
                    }
                    message
                }
                Err(error) => error.message(*lang).to_owned(),
            }
        }
        Some(Action::Build(upgrade)) => {
            notice.text = match shelter.build(upgrade, &mut inventory, pos) {
                Ok(()) => {
                    sound.write(SfxEvent::Build);
                    format!("{}: {}", upgrade.name(*lang), tr(*lang, "完成", "complete"))
                }
                Err(error) => error.message(*lang).to_owned(),
            }
        }
        Some(Action::Buy(id)) | Some(Action::Sell(id)) => {
            let barter_skill = selected.as_deref().map_or(0, |s| s.role().skills.barter);
            notice.text =
                match shelter.barter_with_skill(&mut inventory, &id, buying, pos, barter_skill) {
                    Ok(()) => {
                        sound.write(SfxEvent::Ui { confirm: true });
                        format!(
                            "{} {}",
                            tr(*lang, "交易完成：", "Traded:"),
                            item_name(&id, *lang)
                        )
                    }
                    Err(error) => error.message(*lang).to_owned(),
                };
        }
        Some(Action::Use(id)) => {
            world_actions.write(WorldAction::Use(id));
        }
        Some(Action::Sleep) => {
            world_actions.write(WorldAction::Sleep);
            state.show(None);
        }
        Some(Action::FillWater) => {
            world_actions.write(WorldAction::FillWater);
        }
        Some(Action::Speed(speed)) => {
            world_actions.write(WorldAction::Speed(speed));
        }
        Some(Action::Interact) => {
            world_actions.write(WorldAction::Interact);
        }
        Some(Action::Save) => {
            notice.text.clear();
            saves.write(SaveGame);
        }
        Some(Action::Pause) => {
            state.show(None);
            pauses.write(TogglePause);
        }
        Some(Action::Moral(choice)) => {
            world_actions.write(WorldAction::Moral(choice));
            state.show(None);
        }
        Some(Action::Talk(index)) => {
            if let Some(option) = dialogue
                .0
                .take()
                .and_then(|card| card.options.get(index).cloned())
                .filter(|option| option.enabled)
            {
                talk_choices.write(crate::dialogue::DialogueChosen(option.key));
                sound.write(SfxEvent::Ui { confirm: true });
            }
            state.show(None);
        }
        Some(Action::Loot(take)) => {
            if let Some(target) = &scavenge.target {
                world_actions.write(WorldAction::TakeLoot {
                    container: target.id.clone(),
                    take,
                });
            }
        }
        Some(Action::Barricade) => {
            world_actions.write(WorldAction::Barricade);
        }
        Some(Action::RepairDoor) => {
            if let Some(outbreak) = outbreak.as_deref_mut() {
                notice.text = if !shelter.at_home(pos) {
                    tr(
                        *lang,
                        "回到避難所才能修門。",
                        "Return to the shelter to repair the door.",
                    )
                    .to_owned()
                } else {
                    let max = crate::outbreak::siege::shelter_door_max(&shelter, home_barricaded);
                    match crate::outbreak::siege::repair_door(
                        &mut outbreak.door_damage,
                        max,
                        &mut inventory,
                        &mut shelter.stash,
                    ) {
                        Ok(fixed) => {
                            sound.write(SfxEvent::Build);
                            format!(
                                "{} +{fixed:.0} · {:.0}/{max:.0}",
                                tr(*lang, "修好了門板", "Door repaired"),
                                max - outbreak.door_damage.min(max)
                            )
                        }
                        Err(error) => error.message(*lang).to_owned(),
                    }
                };
            }
        }
        Some(Action::Treat(id)) => {
            if let Some(outbreak) = outbreak.as_deref_mut() {
                let now = campaign.game_min;
                let shelter = &mut *shelter;
                notice.text = match crate::outbreak::siege::treat_companion(
                    &mut outbreak.companions,
                    &id,
                    &mut inventory,
                    &mut shelter.stash,
                    now,
                ) {
                    Ok(left) => {
                        sound.write(SfxEvent::Heal);
                        format!(
                            "{} {left:.0}%",
                            tr(*lang, "用了抗病毒劑。感染", "Antiviral given. Infection")
                        )
                    }
                    Err(error) => error.message(*lang).to_owned(),
                };
            }
        }
        Some(Action::Isolate(id)) => {
            if let Some(outbreak) = outbreak.as_deref_mut()
                && let Some(isolated) = crate::outbreak::siege::toggle_isolation(
                    &mut outbreak.companions,
                    &mut shelter.group,
                    &id,
                )
            {
                sound.write(SfxEvent::Ui { confirm: true });
                notice.text = if isolated {
                    let (cost, others) = (
                        crate::outbreak::siege::ISOLATE_MOOD,
                        crate::outbreak::siege::ISOLATE_OTHERS_MOOD,
                    );
                    match *lang {
                        Language::ZhTw => format!("已隔離。心情 −{cost}，其他人 −{others}。"),
                        Language::En => {
                            format!("Isolated. Mood −{cost}, and −{others} for everyone else.")
                        }
                    }
                } else {
                    tr(*lang, "已解除隔離。", "Released from isolation.").to_owned()
                };
            }
        }
        Some(Action::Watch) => {
            if let Some(outbreak) = outbreak.as_deref_mut()
                && shelter.at_home(pos)
            {
                outbreak.watch = crate::outbreak::siege::next_watch(
                    &outbreak.watch,
                    &shelter.group,
                    &outbreak.companions,
                );
                sound.write(SfxEvent::Ui { confirm: true });
                notice.text = match shelter.group.iter().find(|g| g.id == outbreak.watch) {
                    Some(g) => match *lang {
                        Language::ZhTw => format!("今晚由{}守夜。", g.name(*lang)),
                        Language::En => format!("{} keeps watch tonight.", g.name(*lang)),
                    },
                    None => tr(*lang, "今晚沒有人守夜。", "Nobody keeps watch tonight.").to_owned(),
                };
            }
        }
        Some(store @ (Action::StorePlank | Action::TakePlank)) if shelter.at_home(pos) => {
            let moved = if store == Action::StorePlank {
                let left = inventory.take("plank", 1);
                if left {
                    shelter.stash.add("plank", 1);
                }
                left
            } else {
                let taken = shelter.stash.take("plank", 1);
                if taken {
                    inventory.add("plank", 1);
                }
                taken
            };
            if moved {
                sound.write(SfxEvent::Pickup);
                let (bag, home) = (inventory.count("plank"), shelter.stash.count("plank"));
                notice.text = match *lang {
                    Language::ZhTw => format!("木板：背包 {bag}、家裡 {home}。"),
                    Language::En => format!("Planks: {bag} in bag, {home} at home."),
                };
            }
        }
        None | Some(Action::StorePlank | Action::TakePlank) => {}
    }
    if state.view != Some(View::Scavenge) {
        scavenge.target = None;
    }
    modal.open = state.view.is_some();
    if previous_view != state.view {
        println!("DTUI panel={:?}", state.view);
    }
}

#[derive(SystemParam)]
pub(super) struct PanelRenderWorld<'w> {
    shelter: Res<'w, Shelter>,
    inventory: Res<'w, Inventory>,
    campaign: Res<'w, Campaign>,
    needs: Res<'w, PlayerNeeds>,
    lang: Res<'w, Language>,
    notice: Res<'w, WorldNotice>,
    save: Res<'w, SaveStatus>,
    font: Res<'w, UiFont>,
    map: Option<Res<'w, crate::worldmap::MapOpen>>,
    hint: Option<Res<'w, InteractionHint>>,
    scavenge: Res<'w, ScavengeSession>,
    progress: Option<Res<'w, ScavengeState>>,
    obstacles: Option<Res<'w, crate::map::Obstacles>>,
    controls: Option<Res<'w, crate::input::ControlPreferences>>,
    dialogue: Option<Res<'w, crate::dialogue::Dialogue>>,
    outbreak: Option<Res<'w, crate::outbreak::OutbreakState>>,
    selected: Option<Res<'w, crate::roles::SelectedRole>>,
}

pub(super) fn render_panels(
    mut commands: Commands,
    flow: Res<State<GameFlow>>,
    pause: Res<PauseOpen>,
    windows: Query<&Window, With<PrimaryWindow>>,
    player: Query<&Transform, With<Player>>,
    state: Res<PanelState>,
    world: PanelRenderWorld,
    roots: Query<Entity, With<SurvivalUiRoot>>,
    mut cache: ResMut<RenderCache>,
    mut nodes: Query<&mut Node>,
) {
    let PanelRenderWorld {
        shelter,
        inventory,
        campaign,
        needs,
        lang,
        notice,
        save,
        font,
        map,
        hint,
        scavenge,
        progress,
        obstacles,
        controls,
        dialogue,
        outbreak,
        selected,
    } = world;
    let home_barricaded = obstacles.as_deref().is_some_and(|o| {
        crate::outbreak::siege::home_door_for(shelter.home)
            .is_some_and(|(id, _)| o.doors().is_barricaded(id))
    });
    let mut frame =
        if flow.get() == &GameFlow::Playing && !pause.0 && !map.as_ref().is_some_and(|m| m.0) {
            let viewport = windows
                .iter()
                .next()
                .map(|w| Vec2::new(w.width(), w.height()))
                .unwrap_or(Vec2::new(1280.0, 720.0));
            make_frame(
                viewport,
                &state,
                &shelter,
                &inventory,
                &campaign,
                &needs,
                position(&player),
                *lang,
                &notice,
                &save,
                PanelExtras {
                    loot: progress.as_deref().map(|progress| (&*scavenge, progress)),
                    door: obstacles.as_deref().and_then(|obstacles| {
                        crate::doors::nearest_door(Vec2::from_array(position(&player)), obstacles)
                            .map(|door| obstacles.doors().is_barricaded(door.id))
                    }),
                    talk: dialogue.as_deref().and_then(|d| d.0.as_ref()),
                    outbreak: outbreak.as_deref(),
                    home_barricaded,
                    home_cover: obstacles.as_deref().and_then(|o| {
                        crate::outbreak::siege::shelter_cover(
                            o,
                            shelter.home,
                            Vec2::from_array(position(&player)),
                        )
                    }),
                    selected: selected.as_deref().copied(),
                },
            )
        } else {
            Frame::default()
        };
    apply_interaction_label(&mut frame, hint.as_deref());
    apply_binding_labels(&mut frame, controls.as_deref(), *lang);
    let built = !roots.is_empty() || frame.widgets.is_empty();
    if built && cache.frame == frame {
        return;
    }
    if built && cache.frame.same_layout(&frame) {
        // Only the scroll moved: slide the rows and the thumb.
        if let Some(mut node) = cache.content.and_then(|id| nodes.get_mut(id).ok()) {
            node.top = px(-frame.scroll);
        }
        if let (Some(mut node), Some((_, thumb))) = (
            cache.thumb.and_then(|id| nodes.get_mut(id).ok()),
            frame.scrollbar(),
        ) {
            node.top = px(thumb.min.y);
        }
        cache.frame.scroll = frame.scroll;
        return;
    }
    for entity in &roots {
        commands.entity(entity).despawn();
    }
    cache.frame = frame.clone();
    cache.content = None;
    cache.thumb = None;
    if frame.widgets.is_empty() {
        return;
    }
    let viewport = windows
        .iter()
        .next()
        .map_or(Vec2::new(1280.0, 720.0), |window| window.size());
    let buttons: Vec<_> = frame
        .widgets
        .iter()
        .filter_map(|widget| {
            let action = widget.action.as_ref()?;
            let rect = frame.shown(widget)?;
            Some(serde_json::json!({"action":format!("{action:?}"),"rect":[rect.min.x,rect.min.y,rect.max.x,rect.max.y],"enabled":widget.enabled}))
        })
        .collect();
    println!(
        "DTPANEL layout={}",
        serde_json::json!({"viewport":[viewport.x,viewport.y],"view":format!("{:?}",state.view),"buttons":buttons})
    );
    let panel_open = frame.panel.is_some();
    let font = font.0.clone();
    let mut content = None;
    let mut thumb = None;
    commands
        .spawn((
            SurvivalUiRoot,
            StateScoped(GameFlow::Playing),
            Node {
                position_type: PositionType::Absolute,
                left: px(0.0),
                top: px(0.0),
                width: percent(100.0),
                height: percent(100.0),
                ..default()
            },
            GlobalZIndex(if panel_open { 60 } else { 25 }),
            Pickable::IGNORE,
        ))
        .with_children(|parent| {
            if let Some(panel) = frame.panel {
                parent.spawn((
                    node_at(panel),
                    BackgroundColor(Color::srgba(0.045, 0.054, 0.058, 0.97)),
                    BorderColor::all(Color::srgb(0.5, 0.43, 0.25)),
                ));
            }
            for widget in frame.widgets.iter().filter(|widget| !widget.scrolls) {
                spawn_widget(parent, widget, Vec2::ZERO, panel_open, &font);
            }
            let Some(list) = frame.list else { return };
            parent
                .spawn((
                    Node {
                        position_type: PositionType::Absolute,
                        left: px(list.min.x),
                        top: px(list.min.y),
                        width: px(list.width()),
                        height: px(list.height()),
                        overflow: Overflow::clip(),
                        ..default()
                    },
                    Pickable::IGNORE,
                ))
                .with_children(|clip| {
                    let mut rows = clip.spawn((
                        Node {
                            position_type: PositionType::Absolute,
                            left: px(0.0),
                            top: px(-frame.scroll),
                            width: percent(100.0),
                            height: px(frame.content_h.max(list.height())),
                            ..default()
                        },
                        Pickable::IGNORE,
                    ));
                    content = Some(rows.id());
                    let origin = -list.min;
                    rows.with_children(|rows| {
                        for (rect, selected) in &frame.cards {
                            rows.spawn((
                                node_at(shift(*rect, origin)),
                                BackgroundColor(if *selected {
                                    Color::srgb(0.20, 0.20, 0.15)
                                } else {
                                    Color::srgb(0.105, 0.122, 0.13)
                                }),
                                BorderColor::all(if *selected {
                                    Color::srgb(0.62, 0.51, 0.29)
                                } else {
                                    Color::srgba(0.24, 0.27, 0.26, 0.55)
                                }),
                                Pickable::IGNORE,
                            ));
                        }
                        for widget in frame.widgets.iter().filter(|widget| widget.scrolls) {
                            spawn_widget(rows, widget, origin, panel_open, &font);
                        }
                    });
                });
            if let Some((track, bar)) = frame.scrollbar() {
                parent.spawn((
                    node_at(track),
                    BackgroundColor(Color::srgba(0.32, 0.33, 0.30, 0.35)),
                    BorderColor::all(Color::NONE),
                    Pickable::IGNORE,
                ));
                thumb = Some(
                    parent
                        .spawn((
                            Node {
                                padding: UiRect::ZERO,
                                border: UiRect::ZERO,
                                ..node_at(bar)
                            },
                            BackgroundColor(Color::srgba(0.82, 0.68, 0.40, 0.85)),
                            Pickable::IGNORE,
                        ))
                        .id(),
                );
            }
        });
    cache.content = content;
    cache.thumb = thumb;
}

/// A widget's box, with its text in a child so it can sit in the middle.
fn spawn_widget(
    parent: &mut ChildSpawnerCommands,
    widget: &Widget,
    offset: Vec2,
    panel: bool,
    font: &Handle<Font>,
) {
    let centred =
        widget.action.is_some() || matches!(widget.tone, Tone::Badge(_) | Tone::ArmorBadge);
    let (bg, border, text_color) = widget_colors(widget, panel);
    let mut node = node_at(shift(widget.rect, offset));
    node.justify_content = if centred {
        JustifyContent::Center
    } else {
        JustifyContent::FlexStart
    };
    node.align_items = if centred || widget.middle {
        AlignItems::Center
    } else {
        AlignItems::FlexStart
    };
    parent
        .spawn((node, BackgroundColor(bg), BorderColor::all(border)))
        .with_child((
            Node {
                width: if centred { Val::Auto } else { percent(100.0) },
                max_width: percent(100.0),
                ..default()
            },
            Text::new(widget.text.clone()),
            TextFont::from_font_size(FontSize::Px(widget.font_size)).with_font(font.clone()),
            TextColor(text_color),
            TextLayout::justify(if centred {
                Justify::Center
            } else {
                Justify::Left
            }),
            Pickable::IGNORE,
        ));
}

fn node_at(rect: ScreenRect) -> Node {
    Node {
        position_type: PositionType::Absolute,
        left: px(rect.min.x),
        top: px(rect.min.y),
        width: px(rect.width()),
        height: px(rect.height()),
        padding: UiRect::all(px(4.0)),
        align_items: AlignItems::Center,
        justify_content: JustifyContent::Center,
        border: UiRect::all(px(1.0)),
        border_radius: BorderRadius::all(px(5.0)),
        overflow: Overflow::clip(),
        ..default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_actions_cannot_be_selected() {
        let rect = ScreenRect::new(10.0, 20.0, 80.0, 48.0);
        let mut frame = Frame::default();
        frame.button(
            rect,
            "Buy".to_owned(),
            Action::Buy("medkit".to_owned()),
            false,
        );
        assert_eq!(frame.action_at(rect.center()), None);
        frame.widgets[0].enabled = true;
        assert_eq!(
            frame.action_at(rect.center()),
            Some(Action::Buy("medkit".to_owned()))
        );
    }

    #[test]
    fn toolbar_and_pages_fit_phone_orientations() {
        for viewport in [
            Vec2::new(390.0, 844.0),
            Vec2::new(844.0, 390.0),
            Vec2::new(1280.0, 720.0),
        ] {
            let rects = toolbar_rects(viewport);
            for (i, rect) in rects.iter().enumerate() {
                assert!(rect.min.x >= 0.0 && rect.max.x <= viewport.x);
                assert!(rect.max.y <= viewport.y);
                assert!(rect.height() >= 40.0);
                for other in &rects[i + 1..] {
                    assert!(!rect.intersects(*other));
                }
            }
            let rows: Vec<_> = (0..31)
                .map(|_| {
                    Row::text("A longer journal entry that wraps safely on a narrow phone screen.")
                })
                .collect();
            let width = panel_rect(viewport).width() - 20.0;
            let mut frame = Frame::default();
            let height = list_rows(&mut frame, &rows, 0.0, width, 0.0, Language::En);
            assert_eq!(frame.cards.len(), 31);
            assert!(height >= 31.0 * 52.0);
        }
    }

    #[test]
    fn modal_capture_is_not_a_pause_flag() {
        let mut modal = UiModal::default();
        assert!(!modal.blocks_input());
        modal.pointer_captured = true;
        assert!(modal.blocks_input());
        modal.pointer_captured = false;
        modal.open = true;
        assert!(modal.blocks_input());
    }

    /// A bad night: the door broken, one companion shut away, one bitten.
    fn bad_night() -> crate::outbreak::OutbreakState {
        let mut outbreak = crate::outbreak::OutbreakState {
            door_damage: crate::outbreak::siege::DOOR_BASE,
            watch: "mei".into(),
            ..default()
        };
        crate::outbreak::siege::bite_companion(&mut outbreak.companions, "ama", 70.0);
        crate::outbreak::siege::bite_companion(&mut outbreak.companions, "mei", 25.0);
        outbreak.companions[0].isolated = true;
        outbreak
    }

    #[test]
    fn every_panel_action_stays_inside_the_viewport() {
        let outbreak = bad_night();
        let shelter = Shelter {
            home: Some([0.0, 0.0]),
            ..default()
        };
        let inventory = Inventory::from_role(&crate::roles::ROLES[0]);
        let campaign = Campaign::default();
        let needs = PlayerNeeds {
            hunger: 100.0,
            thirst: 100.0,
            fatigue: 0.0,
        };
        let notice = WorldNotice {
            text: String::new(),
        };
        let save = SaveStatus::default();
        for viewport in [Vec2::new(390.0, 844.0), Vec2::new(844.0, 390.0)] {
            for view in [
                View::Inventory,
                View::Shelter,
                View::Trade,
                View::Journal,
                View::Moral,
            ] {
                for (lang, outbreak) in [
                    (Language::ZhTw, None),
                    (Language::En, None),
                    (Language::ZhTw, Some(&outbreak)),
                    (Language::En, Some(&outbreak)),
                ] {
                    for step in 0..40 {
                        let state = PanelState {
                            scroll: step as f32 * 90.0,
                            ..PanelState::showing(view)
                        };
                        let frame = make_frame(
                            viewport,
                            &state,
                            &shelter,
                            &inventory,
                            &campaign,
                            &needs,
                            [0.0, 0.0],
                            lang,
                            &notice,
                            &save,
                            PanelExtras {
                                outbreak,
                                ..default()
                            },
                        );
                        let actions: Vec<_> = frame
                            .widgets
                            .iter()
                            .filter(|w| w.action.is_some())
                            .filter_map(|w| Some((frame.shown(w)?, w)))
                            .collect();
                        for (i, (rect, widget)) in actions.iter().enumerate() {
                            assert!(rect.min.x >= 0.0 && rect.min.y >= 0.0);
                            assert!(
                                rect.max.x <= viewport.x && rect.max.y <= viewport.y,
                                "{view:?}: {widget:?}"
                            );
                            for (other_rect, other) in &actions[i + 1..] {
                                assert!(
                                    !rect.intersects(*other_rect),
                                    "{view:?}: {} / {}",
                                    widget.text,
                                    other.text
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    /// The panels' driver with the survivor at home, in a 1280 × 720 window.
    fn panel_app(view: View) -> App {
        use bevy::state::app::StatesPlugin;

        let mut app = App::new();
        app.add_plugins((MinimalPlugins, StatesPlugin))
            .insert_state(GameFlow::Playing)
            .init_resource::<PauseOpen>()
            .init_resource::<ScavengeSession>()
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<ConsumedPresses>()
            .init_resource::<UiModal>()
            .insert_resource(PanelState::showing(view))
            .add_message::<bevy::input::mouse::MouseWheel>()
            .init_resource::<Shelter>()
            .init_resource::<Inventory>()
            .init_resource::<Campaign>()
            .insert_resource(PlayerNeeds {
                hunger: 100.0,
                thirst: 100.0,
                fatigue: 0.0,
            })
            .insert_resource(MoralPrompt(None))
            .init_resource::<Language>()
            .insert_resource(WorldNotice {
                text: String::new(),
            })
            .init_resource::<SaveStatus>()
            .add_message::<OpenPanel>()
            .add_message::<WorldAction>()
            .add_message::<SaveGame>()
            .add_message::<TogglePause>()
            .add_message::<SfxEvent>()
            .init_resource::<crate::dialogue::Dialogue>()
            .add_message::<crate::dialogue::DialogueChosen>()
            .add_systems(Update, drive_panels);
        app.world_mut().spawn((Player, Transform::default()));
        app.world_mut().resource_mut::<Shelter>().home = Some([0.0, 0.0]);
        app
    }

    /// Scrolls the shelter panel to the button for `action` and presses it.
    /// `false` when it is greyed out.
    fn press(app: &mut App, action: &Action) -> bool {
        let frame = |app: &App| {
            let world = app.world();
            make_frame(
                Vec2::new(1280.0, 720.0),
                world.resource::<PanelState>(),
                world.resource::<Shelter>(),
                world.resource::<Inventory>(),
                world.resource::<Campaign>(),
                world.resource::<PlayerNeeds>(),
                [0.0, 0.0],
                Language::ZhTw,
                world.resource::<WorldNotice>(),
                world.resource::<SaveStatus>(),
                PanelExtras {
                    outbreak: world.get_resource::<crate::outbreak::OutbreakState>(),
                    ..default()
                },
            )
        };
        let find = |frame: &Frame| {
            frame
                .widgets
                .iter()
                .find(|w| w.action.as_ref() == Some(action))
                .unwrap_or_else(|| panic!("no button for {action:?}"))
                .clone()
        };
        let top = find(&frame(app)).rect.min.y;
        app.world_mut().resource_mut::<PanelState>().scroll = (top - 200.0).max(0.0);
        let frame = frame(app);
        let button = find(&frame);
        let point = frame.shown(&button).unwrap().center();
        let mut presses = app.world_mut().resource_mut::<ConsumedPresses>();
        presses.points.clear();
        presses.points.push(point);
        app.update();
        app.world_mut()
            .resource_mut::<ConsumedPresses>()
            .points
            .clear();
        button.enabled
    }

    #[test]
    fn the_night_watch_home_planks_repairs_and_isolation_work_from_the_panel() {
        use crate::outbreak::{OutbreakState, siege};

        let mut app = panel_app(View::Shelter);
        app.insert_resource(OutbreakState {
            door_damage: siege::DOOR_BASE,
            ..default()
        });
        let outbreak = |app: &App| app.world().resource::<OutbreakState>().clone();
        let planks = |app: &App| {
            (
                app.world().resource::<Inventory>().count("plank"),
                app.world().resource::<Shelter>().stash.count("plank"),
            )
        };
        // 派人, 換人 … 沒有人.
        for keeper in ["ama", "mei", "", "ama"] {
            assert!(press(&mut app, &Action::Watch));
            assert_eq!(outbreak(&app).watch, keeper);
        }
        assert!(app.world().resource::<WorldNotice>().text.contains("守夜"));
        // Nothing to leave or take, then planks go over and come back.
        assert!(!press(&mut app, &Action::StorePlank));
        assert!(!press(&mut app, &Action::TakePlank));
        assert!(!press(&mut app, &Action::RepairDoor));
        app.world_mut().resource_mut::<Inventory>().add("plank", 2);
        assert!(press(&mut app, &Action::StorePlank));
        assert!(press(&mut app, &Action::StorePlank));
        assert_eq!(planks(&app), (0, 2));
        assert!(press(&mut app, &Action::TakePlank));
        assert_eq!(planks(&app), (1, 1));
        // The door takes the one in the pack, then the one at home.
        assert!(press(&mut app, &Action::RepairDoor));
        assert_eq!(planks(&app), (0, 1));
        assert!(press(&mut app, &Action::RepairDoor));
        assert_eq!(planks(&app), (0, 0));
        assert_eq!(
            outbreak(&app).door_damage,
            siege::DOOR_BASE - 2.0 * siege::REPAIR_PER_PLANK
        );
        // Isolation costs what the row says it costs.
        siege::bite_companion(
            &mut app.world_mut().resource_mut::<OutbreakState>().companions,
            "mei",
            20.0,
        );
        let mood = |app: &App, id: &str| {
            let shelter = app.world().resource::<Shelter>();
            shelter.group.iter().find(|g| g.id == id).unwrap().mood
        };
        let (mei, ama) = (mood(&app, "mei"), mood(&app, "ama"));
        assert!(press(&mut app, &Action::Isolate("mei".into())));
        assert!(outbreak(&app).companions[0].isolated);
        assert_eq!(mood(&app, "mei"), mei - siege::ISOLATE_MOOD);
        assert_eq!(mood(&app, "ama"), ama - siege::ISOLATE_OTHERS_MOOD);
        let rows: String = companion_rows(
            app.world().resource::<Shelter>(),
            app.world().resource::<Inventory>(),
            &outbreak(&app),
            true,
            Language::ZhTw,
        )
        .into_iter()
        .map(|row| row.text)
        .collect();
        assert!(rows.contains("正在隔離") && rows.contains("−1.5"), "{rows}");
    }

    #[test]
    fn shelter_deposit_click_moves_supplies_and_keeps_world_unpaused() {
        use bevy::ecs::message::{MessageCursor, Messages};

        let mut app = panel_app(View::Shelter);
        app.world_mut().resource_mut::<Inventory>().add("rice", 3);
        app.world_mut().resource_mut::<Inventory>().add("plank", 2);
        let world = app.world();
        let frame = make_frame(
            Vec2::new(1280.0, 720.0),
            world.resource::<PanelState>(),
            world.resource::<Shelter>(),
            world.resource::<Inventory>(),
            world.resource::<Campaign>(),
            world.resource::<PlayerNeeds>(),
            [0.0, 0.0],
            Language::ZhTw,
            world.resource::<WorldNotice>(),
            world.resource::<SaveStatus>(),
            PanelExtras::default(),
        );
        let point = frame
            .widgets
            .iter()
            .find(|w| w.action == Some(Action::Deposit))
            .unwrap()
            .rect
            .center();
        app.world_mut()
            .resource_mut::<ConsumedPresses>()
            .points
            .push(point);
        let mut sounds = MessageCursor::<SfxEvent>::default();
        app.update();
        let emitted: Vec<_> = sounds
            .read(app.world().resource::<Messages<SfxEvent>>())
            .copied()
            .collect();
        assert!(matches!(emitted.as_slice(), [SfxEvent::Pickup]));
        assert_eq!(app.world().resource::<Inventory>().count("rice"), 0);
        assert_eq!(app.world().resource::<Inventory>().count("plank"), 2);
        assert_eq!(app.world().resource::<Shelter>().stash.count("rice"), 5);
        assert!(app.world().resource::<UiModal>().open);
        assert!(!app.world().resource::<PauseOpen>().0);
        app.update();
        assert_eq!(
            sounds
                .read(app.world().resource::<Messages<SfxEvent>>())
                .count(),
            0,
            "empty deposit cannot replay the success sound"
        );
    }
    #[test]
    fn journal_only_shows_received_reports_and_survives_campaign_roundtrip() {
        let mut campaign = Campaign {
            game_min: 20_000.0,
            ..default()
        };
        campaign.fired.push("a".to_owned());
        let received = TIMELINE.iter().find(|line| line.id == "a").unwrap();
        let future = TIMELINE.iter().find(|line| line.id == "e1").unwrap();
        let shelter = Shelter {
            log: vec!["Daily shelter entry".to_owned()],
            ..default()
        };
        let copy = journal_rows(&campaign, &shelter, Language::En)
            .into_iter()
            .map(|row| row.text)
            .collect::<Vec<_>>()
            .join("\n");
        assert!(copy.contains(received.body(Language::En)));
        assert!(copy.contains(received.speaker(Language::En)));
        assert!(!copy.contains(received.body(Language::ZhTw)));
        assert!(copy.contains("08:05"));
        assert!(copy.contains("Daily shelter entry"));
        assert!(!copy.contains(future.body(Language::En)));
        let restored: Campaign =
            serde_json::from_slice(&serde_json::to_vec(&campaign).unwrap()).unwrap();
        let restored_copy = journal_rows(&restored, &shelter, Language::En)
            .into_iter()
            .map(|row| row.text)
            .collect::<Vec<_>>()
            .join("\n");
        assert_eq!(copy, restored_copy);
    }

    #[test]
    fn equipped_item_card_and_context_action_use_live_inventory_and_hint() {
        let mut inventory = Inventory::from_role(&crate::roles::ROLES[0]);
        inventory.add("knife", 1);
        inventory.equipped = "knife".to_owned();
        let rows = inventory_rows(&inventory, &Campaign::default(), Language::En, None);
        let weapon = rows.iter().find(|row| row.equipped).unwrap();
        assert_eq!(weapon.item_kind, Some(ItemKind::Melee));
        assert!(weapon.text.contains("Equipped"));
        assert_eq!(weapon.buttons[0].1, Action::Use("knife".to_owned()));
        let mut frame = Frame::default();
        let rect = toolbar_rects(Vec2::new(390.0, 844.0))[3];
        frame.button(rect, "Use E".to_owned(), Action::Interact, true);
        apply_interaction_label(
            &mut frame,
            Some(&InteractionHint {
                label: "Open door".to_owned(),
                detail: String::new(),
            }),
        );
        assert_eq!(frame.widgets[0].tone, Tone::Normal);
        assert_eq!(frame.widgets[0].text, "Open door E");
        assert_eq!(frame.action_at(rect.center()), Some(Action::Interact));
    }

    #[test]
    fn android_barricade_smoke_point_hits_the_live_inventory_action() {
        let mut inventory = Inventory::default();
        inventory.add("hammer", 1);
        inventory.add("plank", 2);
        for barricaded in [false, true] {
            let frame = make_frame(
                Vec2::new(390.0, 844.0),
                &PanelState::showing(View::Inventory),
                &Shelter::default(),
                &inventory,
                &Campaign::default(),
                &PlayerNeeds::default(),
                [0.0, 0.0],
                Language::ZhTw,
                &WorldNotice::default(),
                &SaveStatus::default(),
                PanelExtras {
                    door: Some(barricaded),
                    ..default()
                },
            );
            let button = frame
                .widgets
                .iter()
                .find(|widget| widget.action == Some(Action::Barricade))
                .unwrap();
            println!("barricade {barricaded}: {:?}", button.rect.center());
            assert!(button.rect.contains(Vec2::new(323.0, 279.0)));
            assert_eq!(
                frame.action_at(Vec2::new(323.0, 279.0)),
                Some(Action::Barricade)
            );
        }
    }
}
