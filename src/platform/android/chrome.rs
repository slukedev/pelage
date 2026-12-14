//! [`NativeNavigation`]'s tabs and the page's bar as Material 3 Expressive draws them around the
//! page: a navigation bar or rail for the tabs, and for the [`NativePage`](crate::NativePage)
//! painted this frame, top app bar actions, a floating action button or FAB menu, a floating
//! toolbar and a search bar with its search view. Each is one window node's props, written only
//! when they change; Kotlin lays the page out around the bar or rail.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{App, Global, SharedString, Window, WindowId};

use crate::controls::SearchResult;
use crate::controls::navigation::{Action, BarItem, PageBar, Pick, Tab};
use crate::controls::page_search::SearchHandler;
use crate::core::menu::MenuEntry;
use crate::core::scroll_hide::ScrollHide;
use crate::core::value::{NativeDispatch, hash_of};
use crate::platform::android::batch::{Kind, Prop};
use crate::platform::android::controls::symbols::material_name;
use crate::platform::android::host::{EventPayload, NativeEvent, NativeHost, NativeRead};
use crate::platform::android::navigation::NativeNavigation;

/// Event channels on the page chrome node, as Kotlin's `ChromeChannel` numbers them.
const ACTION: u16 = 0;
const TOOLBAR: u16 = 1;
const PRIMARY: u16 = 2;
const PRIMARY_ITEM: u16 = 3;
const QUERY: u16 = 4;
const SUBMIT: u16 = 5;
const PICK: u16 = 6;

/// Channels on the tab bar node: a tab's id, the room the rail or bar takes from the page's
/// left, right and bottom edges in dp, and Back on a pushed page: committed, its gesture's
/// progress, and the gesture let go.
const TAB: u16 = 0;
const INSET_LEFT: u16 = 1;
const INSET_RIGHT: u16 = 2;
const INSET_BOTTOM: u16 = 3;
const BACK: u16 = 4;
const BACK_PROGRESS: u16 = 5;
const BACK_CANCEL: u16 = 6;

thread_local! {
    /// The bar of the page painted this frame; the last one painted wins.
    static DECLARED: RefCell<Option<PageBar>> = const { RefCell::new(None) };
}

pub(crate) fn declare(bar: PageBar) {
    DECLARED.with_borrow_mut(|declared| *declared = Some(bar));
}

/// What a tap on a flattened bar item runs: a button's handler, or a menu's with the row's
/// depth-first index.
#[derive(Clone)]
enum Run {
    Click(Action),
    Pick(Pick, usize),
}

impl Run {
    fn call(&self, window: &mut Window, cx: &mut App) {
        match self {
            Self::Click(handler) => handler(window, cx),
            Self::Pick(handler, index) => handler(*index, window, cx),
        }
    }
}

/// A bar item as Kotlin draws it: an icon button, or a row of a menu.
struct Entry {
    id: String,
    title: SharedString,
    symbol: String,
    enabled: bool,
    /// A menu's row, which always goes under More options.
    overflow: bool,
    run: Run,
}

/// Buttons as they are, and each menu as its rows, ids `menu#index`, groups opened up.
fn flatten(items: &[BarItem], out: &mut Vec<Entry>) {
    for item in items {
        match item {
            BarItem::Button {
                id,
                symbol,
                label,
                enabled,
                on_click,
            } => out.push(Entry {
                id: id.to_string(),
                title: label.clone(),
                symbol: material_name(symbol).to_owned(),
                enabled: *enabled,
                overflow: false,
                run: Run::Click(on_click.clone()),
            }),
            BarItem::Menu {
                id,
                entries,
                on_pick,
                ..
            } => {
                let mut index = 0;
                menu_rows(id, entries, on_pick, &mut index, out);
            }
            BarItem::Group(items) => flatten(items, out),
        }
    }
}

/// Every entry takes an index, separators and submenu rows too, and a submenu's rows follow
/// their parent's, as Pelage's menus count them.
fn menu_rows(
    menu: &SharedString,
    entries: &[MenuEntry],
    on_pick: &Pick,
    index: &mut usize,
    out: &mut Vec<Entry>,
) {
    for entry in entries {
        let at = *index;
        *index += 1;
        let MenuEntry::Item {
            title,
            symbol,
            enabled,
            submenu,
            ..
        } = entry
        else {
            continue;
        };
        if !submenu.is_empty() {
            menu_rows(menu, submenu, on_pick, index, out);
            continue;
        }
        out.push(Entry {
            id: format!("{menu}#{at}"),
            title: title.clone().into(),
            symbol: symbol
                .as_deref()
                .map(material_name)
                .unwrap_or_default()
                .to_owned(),
            enabled: *enabled,
            overflow: true,
            run: Run::Pick(on_pick.clone(), at),
        });
    }
}

/// This frame's handlers, looked up when Kotlin's event arrives a turn later.
#[derive(Default)]
struct Handlers {
    actions: HashMap<String, Run>,
    toolbar: HashMap<String, Run>,
    primary: Option<Run>,
    items: HashMap<String, Run>,
    on_query: Option<SearchHandler>,
    on_submit: Option<SearchHandler>,
    on_pick: Option<SearchHandler>,
}

#[derive(Default)]
struct State {
    handlers: RefCell<Handlers>,
    hide: Cell<ScrollHide>,
    wired: Cell<bool>,
    tabs_wired: Cell<bool>,
    /// The navigation's generation and stack depth as last written.
    tabs_written: Cell<(u64, usize)>,
    /// Left, right and bottom, as Kotlin last measured the bar or rail.
    insets: Cell<(f32, f32, f32)>,
}

#[derive(Default)]
struct Chromes {
    windows: HashMap<WindowId, Rc<State>>,
    hooked: bool,
}

impl Global for Chromes {}

fn state(window: &Window, cx: &mut App) -> Rc<State> {
    let chromes = cx.default_global::<Chromes>();
    if !std::mem::replace(&mut chromes.hooked, true) {
        cx.on_window_closed(|cx, closed| {
            cx.default_global::<Chromes>().windows.remove(&closed);
        })
        .detach();
    }
    cx.default_global::<Chromes>()
        .windows
        .entry(window.window_handle().window_id())
        .or_default()
        .clone()
}

/// The room the window's bar or rail takes from the page, left, right and bottom, in dp.
pub(crate) fn tab_insets(window: &Window, cx: &App) -> (f32, f32, f32) {
    if NativeNavigation::get(window, cx).is_none() {
        return (0., 0., 0.);
    }
    cx.try_global::<Chromes>()
        .and_then(|chromes| chromes.windows.get(&window.window_handle().window_id()))
        .map_or((0., 0., 0.), |state| state.insets.get())
}

/// The top app bar's title for the page painted this frame (its own, else its tab's) and
/// whether it shows the back arrow. `None` without tabs.
pub(crate) fn page_title(window: &Window, cx: &App) -> Option<(SharedString, bool)> {
    let navigation = NativeNavigation::get(window, cx)?;
    let declared = DECLARED.with_borrow(|bar| bar.as_ref().and_then(|bar| bar.title.clone()));
    let title = declared.or_else(|| {
        let selected = navigation.selected_tab()?;
        navigation
            .tabs()
            .into_iter()
            .find(|tab| tab.id == selected)
            .map(|tab| tab.title)
    });
    Some((title.unwrap_or_default(), navigation.depth() > 0))
}

/// Writes the tabs and this frame's page bar into the batch. `scrolled` is how far the page's
/// GPUI scrolling is from its top, in dp: the floating action button hides on the way down.
pub(crate) fn sync(scrolled: f32, window: &mut Window, cx: &mut App) {
    let state = state(window, cx);
    let host = NativeHost::get(window, cx);
    if let Some(navigation) = NativeNavigation::get(window, cx) {
        sync_tabs(&host, &state, &navigation);
    }
    let declared = DECLARED.with_borrow_mut(Option::take);
    if declared.is_none() && !state.wired.get() {
        return;
    }
    let bar = declared.unwrap_or_default();
    let key = hash_of("pelage.android.page-chrome");
    let node = host.window_node(key, Kind::PageChrome);
    if !state.wired.replace(true) {
        wire(&host, key, &state);
    }
    let mut hide = state.hide.get();
    let shown = hide.update(scrolled);
    state.hide.set(hide);

    let mut actions = Vec::new();
    flatten(&bar.trailing, &mut actions);
    let mut toolbar = Vec::new();
    flatten(&bar.toolbar, &mut toolbar);
    let primary = bar.primary.as_ref().map(primary_of);
    let search = bar.search.as_ref();
    host.props(node, |props| {
        props
            .strs(Prop::Actions, &entry_fields(&actions))
            .strs(Prop::Toolbar, &entry_fields(&toolbar))
            .opt(
                Prop::Title,
                primary.as_ref().map(|p| p.title.as_ref()),
                |props, prop, v| props.str(prop, v),
            )
            .opt(
                Prop::Symbol,
                primary.as_ref().map(|p| p.symbol.as_str()),
                |props, prop, v| props.str(prop, v),
            )
            .strs(
                Prop::Items,
                &primary
                    .as_ref()
                    .map(|p| entry_fields(&p.items))
                    .unwrap_or_default(),
            )
            .bool(Prop::Shown, shown)
            .opt(
                Prop::Placeholder,
                search.map(|s| s.placeholder.as_ref()),
                |props, prop, v| props.str(prop, v),
            )
            .str(Prop::Text, search.map_or("", |s| s.query.as_ref()))
            .strs(
                Prop::Results,
                &search
                    .map(|s| result_fields(&s.results))
                    .unwrap_or_default(),
            )
            .strs(
                Prop::Suggestions,
                &search.map(|s| s.suggestions.clone()).unwrap_or_default(),
            );
    });

    let keyed = |entries: Vec<Entry>| entries.into_iter().map(|e| (e.id, e.run)).collect();
    let (primary_run, items) = match primary {
        Some(p) => (p.run, keyed(p.items)),
        None => (None, HashMap::new()),
    };
    *state.handlers.borrow_mut() = Handlers {
        actions: keyed(actions),
        toolbar: keyed(toolbar),
        primary: primary_run,
        items,
        on_query: search.and_then(|s| s.on_query.clone()),
        on_submit: search.and_then(|s| s.on_submit.clone()),
        on_pick: search.and_then(|s| s.on_pick.clone()),
    };
}

/// The floating action button: a button's own handler, or a menu's rows for the FAB menu. A
/// group shows its first item, since a page has one floating action button.
struct Primary {
    title: SharedString,
    symbol: String,
    run: Option<Run>,
    items: Vec<Entry>,
}

fn primary_of(item: &BarItem) -> Primary {
    match item {
        BarItem::Button {
            symbol,
            label,
            on_click,
            ..
        } => Primary {
            title: label.clone(),
            symbol: material_name(symbol).to_owned(),
            run: Some(Run::Click(on_click.clone())),
            items: Vec::new(),
        },
        BarItem::Menu { symbol, label, .. } => {
            let mut items = Vec::new();
            flatten(std::slice::from_ref(item), &mut items);
            Primary {
                title: label.clone(),
                symbol: material_name(symbol).to_owned(),
                run: None,
                items,
            }
        }
        BarItem::Group(items) => items.first().map_or_else(
            || Primary {
                title: SharedString::default(),
                symbol: String::new(),
                run: None,
                items: Vec::new(),
            },
            primary_of,
        ),
    }
}

fn sync_tabs(host: &NativeHost, state: &Rc<State>, navigation: &NativeNavigation) {
    let key = hash_of("pelage.android.tab-bar");
    let node = host.window_node(key, Kind::TabBar);
    if !state.tabs_wired.replace(true) {
        wire_tabs(host, key, state, navigation);
    }
    let written = (navigation.generation(), navigation.depth());
    if state.tabs_written.replace(written) == written {
        return;
    }
    host.props(node, |props| {
        props
            .strs(Prop::Items, &tab_fields(&navigation.tabs()))
            .str(
                Prop::Text,
                navigation.selected_tab().as_deref().unwrap_or_default(),
            )
            .f64(Prop::Value, written.1 as f64);
    });
}

fn wire_tabs(host: &NativeHost, key: u64, state: &Rc<State>, navigation: &NativeNavigation) {
    let weak = Rc::downgrade(&navigation.0);
    let dispatch: NativeDispatch = Rc::new(move |value: Box<dyn Any>, window, cx| {
        let (Some(navigation), Ok(event)) = (weak.upgrade(), value.downcast::<NativeEvent>())
        else {
            return;
        };
        if let EventPayload::Text(id) = event.payload {
            NativeNavigation(navigation).picked(&id, window, cx);
        }
    });
    host.on_event_channel(key, key ^ u64::from(TAB), event_read(), Some(dispatch));
    let weak = Rc::downgrade(&navigation.0);
    let dispatch: NativeDispatch = Rc::new(move |value: Box<dyn Any>, window, cx| {
        let (Some(navigation), Ok(_)) = (weak.upgrade(), value.downcast::<NativeEvent>()) else {
            return;
        };
        NativeNavigation(navigation).back(window, cx);
    });
    host.on_event_channel(key, key ^ u64::from(BACK), event_read(), Some(dispatch));
    let weak = Rc::downgrade(&navigation.0);
    let dispatch: NativeDispatch = Rc::new(move |value: Box<dyn Any>, window, _| {
        let (Some(navigation), Ok(event)) = (weak.upgrade(), value.downcast::<NativeEvent>())
        else {
            return;
        };
        if let EventPayload::Number(progress) = event.payload {
            NativeNavigation(navigation).preview(progress as f32, window);
        }
    });
    host.on_event_channel(
        key,
        key ^ u64::from(BACK_PROGRESS),
        event_read(),
        Some(dispatch),
    );
    let weak = Rc::downgrade(&navigation.0);
    let dispatch: NativeDispatch = Rc::new(move |value: Box<dyn Any>, window, _| {
        let (Some(navigation), Ok(_)) = (weak.upgrade(), value.downcast::<NativeEvent>()) else {
            return;
        };
        NativeNavigation(navigation).cancel_preview(window);
    });
    host.on_event_channel(
        key,
        key ^ u64::from(BACK_CANCEL),
        event_read(),
        Some(dispatch),
    );
    for channel in [INSET_LEFT, INSET_RIGHT, INSET_BOTTOM] {
        let weak = Rc::downgrade(state);
        let dispatch: NativeDispatch = Rc::new(move |value: Box<dyn Any>, window, _| {
            let (Some(state), Ok(event)) = (weak.upgrade(), value.downcast::<NativeEvent>()) else {
                return;
            };
            let EventPayload::Number(dp) = event.payload else {
                return;
            };
            let (mut left, mut right, mut bottom) = state.insets.get();
            match channel {
                INSET_LEFT => left = dp as f32,
                INSET_RIGHT => right = dp as f32,
                _ => bottom = dp as f32,
            }
            state.insets.set((left, right, bottom));
            window.refresh();
        });
        host.on_event_channel(key, key ^ u64::from(channel), event_read(), Some(dispatch));
    }
}

/// Five fields per entry: id, title, Material symbol, enabled, overflow.
fn entry_fields(entries: &[Entry]) -> Vec<String> {
    let flag = |on: bool| if on { "1" } else { "0" }.to_owned();
    entries
        .iter()
        .flat_map(|entry| {
            [
                entry.id.clone(),
                entry.title.to_string(),
                entry.symbol.clone(),
                flag(entry.enabled),
                flag(entry.overflow),
            ]
        })
        .collect()
}

/// Five fields per result: id, title, detail, Material symbol, group.
fn result_fields(results: &[SearchResult]) -> Vec<String> {
    results
        .iter()
        .flat_map(|result| {
            [
                result.id.to_string(),
                result.title.to_string(),
                result.detail.as_deref().unwrap_or_default().to_owned(),
                result
                    .symbol
                    .as_deref()
                    .map(material_name)
                    .unwrap_or_default()
                    .to_owned(),
                result.group.as_deref().unwrap_or_default().to_owned(),
            ]
        })
        .collect()
}

/// Four fields per tab: id, title, Material symbol, badge (empty for none).
fn tab_fields(tabs: &[Tab]) -> Vec<String> {
    tabs.iter()
        .flat_map(|tab| {
            [
                tab.id.to_string(),
                tab.title.to_string(),
                material_name(&tab.symbol).to_owned(),
                tab.badge.as_deref().unwrap_or_default().to_owned(),
            ]
        })
        .collect()
}

fn event_read() -> NativeRead {
    Rc::new(|event: &NativeEvent| Box::new(event.clone()) as Box<dyn Any>)
}

/// Routes the page chrome node's events to this frame's handlers. Each runs a turn after Kotlin
/// sent it.
fn wire(host: &NativeHost, key: u64, state: &Rc<State>) {
    let on = |channel: u16, find: fn(&Handlers, EventPayload) -> Option<Found>| {
        let weak = Rc::downgrade(state);
        let dispatch: NativeDispatch = Rc::new(move |value: Box<dyn Any>, window, cx| {
            let (Some(state), Ok(event)) = (weak.upgrade(), value.downcast::<NativeEvent>()) else {
                return;
            };
            let found = find(&state.handlers.borrow(), event.payload);
            match found {
                Some(Found::Run(run)) => run.call(window, cx),
                Some(Found::Text(handler, text)) => handler(&text, window, cx),
                None => return,
            }
            window.refresh();
        });
        host.on_event_channel(key, key ^ u64::from(channel), event_read(), Some(dispatch));
    };
    on(ACTION, |h, p| by_id(&h.actions, p));
    on(TOOLBAR, |h, p| by_id(&h.toolbar, p));
    on(PRIMARY_ITEM, |h, p| by_id(&h.items, p));
    on(PRIMARY, |h, _| h.primary.clone().map(Found::Run));
    on(QUERY, |h, p| with_text(&h.on_query, p));
    on(SUBMIT, |h, p| with_text(&h.on_submit, p));
    on(PICK, |h, p| with_text(&h.on_pick, p));
}

enum Found {
    Run(Run),
    Text(SearchHandler, SharedString),
}

fn by_id(handlers: &HashMap<String, Run>, payload: EventPayload) -> Option<Found> {
    let EventPayload::Text(id) = payload else {
        return None;
    };
    handlers.get(&id).cloned().map(Found::Run)
}

fn with_text(handler: &Option<SearchHandler>, payload: EventPayload) -> Option<Found> {
    let text = match payload {
        EventPayload::Text(text) | EventPayload::Submit(text) => text,
        _ => return None,
    };
    Some(Found::Text(handler.clone()?, text.into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controls::{bar_button, bar_group, bar_menu, search_result, tab};

    fn flat(items: &[BarItem]) -> Vec<String> {
        let mut entries = Vec::new();
        flatten(items, &mut entries);
        entry_fields(&entries)
    }

    #[test]
    fn buttons_write_five_fields_with_material_symbols() {
        let fields = flat(&[
            bar_button("find", "magnifyingglass", "Search", |_, _| {}),
            bar_button("off", "", "Share", |_, _| {}).enabled(false),
        ]);
        assert_eq!(
            fields,
            [
                "find", "Search", "search", "1", "0", "off", "Share", "", "0", "0"
            ]
        );
    }

    #[test]
    fn menus_become_overflow_rows_by_depth_first_index() {
        let fields = flat(&[bar_group([bar_menu(
            "more",
            "ellipsis",
            "More",
            [
                MenuEntry::item("Rename"),
                MenuEntry::Separator,
                MenuEntry::item("Move").submenu([MenuEntry::item("Up"), MenuEntry::item("Down")]),
            ],
            |_, _, _| {},
        )])]);
        let ids: Vec<_> = fields
            .chunks(5)
            .map(|f| (f[0].as_str(), f[4].as_str()))
            .collect();
        assert_eq!(ids, [("more#0", "1"), ("more#3", "1"), ("more#4", "1")]);
    }

    #[test]
    fn results_write_five_fields() {
        let fields = result_fields(&[search_result("r1", "Essay")
            .detail("Due Friday")
            .group("Assignments")]);
        assert_eq!(fields, ["r1", "Essay", "Due Friday", "", "Assignments"]);
    }

    #[test]
    fn tabs_write_their_badge_as_given() {
        let fields = tab_fields(&[
            tab("today", "Today", "sun.max").badge("3"),
            tab("work", "Work", "folder"),
        ]);
        assert_eq!(fields[3], "3");
        assert_eq!(fields[7], "");
    }
}
