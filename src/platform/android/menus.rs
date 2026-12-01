//! The app's menu commands as hardware keyboard shortcuts. Android shows no menu bar: a row with
//! a key chord runs when its chord is pressed (Ctrl stands for Command), and the system's
//! Keyboard Shortcuts helper (Meta+/) lists the rows under their menus' titles.
//!
//! Rows are data until a window paints; `sync` then writes them into the window's key commands
//! node, once per change. Kotlin matches a chord GPUI left unhandled against them and sends the
//! row's index back; the enabled callback runs before the row's action does, and the enabled,
//! state and title callbacks run each time the list is written.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{Action, App, Keystroke, Modifiers, SharedString, Window};

use crate::core::menu::{MenuCommand, MenuEntry, MenuSection};
use crate::core::value::{CheckState, NativeDispatch, hash_of};
use crate::platform::android::batch::{Kind, Prop};
use crate::platform::android::controls::symbols::material_name;
use crate::platform::android::host::{EventPayload, NativeEvent, NativeHost, NativeRead};

struct Row {
    title: String,
    chord: Option<(String, Modifiers)>,
    action: Option<Box<dyn Action>>,
    checked: CheckState,
}

struct Menu {
    title: String,
    section: Option<MenuSection>,
    rows: Vec<Rc<Row>>,
}

type StateCheck = Rc<dyn Fn(&dyn Action) -> Option<CheckState>>;
type EnabledCheck = Rc<dyn Fn(&dyn Action) -> bool>;
type TitleCheck = Rc<dyn Fn(&dyn Action) -> Option<SharedString>>;

thread_local! {
    static MENUS: RefCell<Vec<Menu>> = const { RefCell::new(Vec::new()) };
    static GENERATION: Cell<u64> = const { Cell::new(1) };
    static STATE: RefCell<Option<StateCheck>> = const { RefCell::new(None) };
    static ENABLED: RefCell<Option<EnabledCheck>> = const { RefCell::new(None) };
    static TITLE: RefCell<Option<TitleCheck>> = const { RefCell::new(None) };
}

fn node_key() -> u64 {
    hash_of("native-gpui.android.key-commands")
}

fn changed(edit: impl FnOnce(&mut Vec<Menu>)) {
    MENUS.with_borrow_mut(edit);
    GENERATION.set(GENERATION.get() + 1);
}

/// `cmd-shift-s` as the key and modifiers a shortcut is matched by; `None` when GPUI cannot
/// parse it.
fn chord(text: &str) -> Option<(String, Modifiers)> {
    let keystroke = Keystroke::parse(text).ok()?;
    Some((keystroke.key, keystroke.modifiers))
}

fn rows(commands: impl IntoIterator<Item = MenuCommand>) -> Vec<Rc<Row>> {
    let mut out = Vec::new();
    for command in commands {
        flatten(command, &mut out);
    }
    out
}

/// Submenus flatten: the shortcut helper lists one level under each menu's title.
fn flatten(command: MenuCommand, out: &mut Vec<Rc<Row>>) {
    if command.selector.is_some() || command.alternate || command.option_only {
        return;
    }
    for row in command.rows {
        flatten(row, out);
    }
    if command.title.is_empty() || command.action.is_none() {
        return;
    }
    out.push(Rc::new(Row {
        title: command.title,
        chord: command.chord.as_deref().and_then(chord),
        action: command.action,
        checked: command.checked,
    }));
}

/// The stock menus, empty: Android's text fields answer cut, copy, paste and undo on their own,
/// and the app's rows join them by section.
pub fn install_menus(_: &mut App) {
    changed(|menus| {
        if menus.iter().any(|menu| menu.section.is_some()) {
            return;
        }
        let mut stock: Vec<Menu> = [
            MenuSection::App,
            MenuSection::File,
            MenuSection::Edit,
            MenuSection::View,
            MenuSection::Window,
            MenuSection::Help,
        ]
        .into_iter()
        .map(|section| Menu {
            title: format!("{section:?}"),
            section: Some(section),
            rows: Vec::new(),
        })
        .collect();
        stock.append(menus);
        *menus = stock;
    });
}

pub fn add_menu(title: &str, commands: impl IntoIterator<Item = MenuCommand>) {
    let rows = rows(commands);
    changed(|menus| {
        menus.push(Menu {
            title: title.into(),
            section: None,
            rows,
        })
    });
}

pub fn set_menu(title: &str, commands: impl IntoIterator<Item = MenuCommand>) {
    let rows = rows(commands);
    changed(|menus| {
        if let Some(menu) = menus.iter_mut().find(|menu| menu.title == title) {
            menu.rows = rows;
        }
    });
}

pub fn prepend_menu(section: MenuSection, commands: impl IntoIterator<Item = MenuCommand>) {
    let rows = rows(commands);
    changed(|menus| {
        if let Some(menu) = menus.iter_mut().find(|m| m.section == Some(section)) {
            menu.rows.splice(0..0, rows);
        }
    });
}

pub fn extend_menu(section: MenuSection, commands: impl IntoIterator<Item = MenuCommand>) {
    let rows = rows(commands);
    changed(|menus| {
        if let Some(menu) = menus.iter_mut().find(|m| m.section == Some(section)) {
            menu.rows.extend(rows);
        }
    });
}

/// Replaces the Edit rows. Rows that only edit text (`edits_text` without an action) are left
/// to the focused text field, which answers its own shortcuts.
pub fn replace_edit_rows(commands: impl IntoIterator<Item = MenuCommand>) {
    let rows = rows(commands);
    changed(|menus| {
        if let Some(menu) = menus
            .iter_mut()
            .find(|m| m.section == Some(MenuSection::Edit))
        {
            menu.rows = rows;
        }
    });
}

/// Android has no About row; ignored.
pub fn replace_about_row(_: impl Action) {}

pub fn on_menu_state<S: Into<CheckState>>(check: impl Fn(&dyn Action) -> Option<S> + 'static) {
    STATE.set(Some(Rc::new(move |action| check(action).map(Into::into))));
    GENERATION.set(GENERATION.get() + 1);
}

pub fn on_menu_enabled(check: impl Fn(&dyn Action) -> bool + 'static) {
    ENABLED.set(Some(Rc::new(check)));
    GENERATION.set(GENERATION.get() + 1);
}

pub fn on_menu_title(title: impl Fn(&dyn Action) -> Option<SharedString> + 'static) {
    TITLE.set(Some(Rc::new(title)));
    GENERATION.set(GENERATION.get() + 1);
}

fn enabled(action: &dyn Action) -> bool {
    ENABLED
        .with_borrow(Clone::clone)
        .is_none_or(|check| check(action))
}

/// The menus as menu entries, one item per menu with its chorded rows as the item's submenu, and
/// each depth-first index's row (menu items take an index, then their rows). Menus with no chord
/// are left out.
fn entries() -> (Vec<MenuEntry>, Vec<Option<Rc<Row>>>) {
    let state = STATE.with_borrow(Clone::clone);
    let title = TITLE.with_borrow(Clone::clone);
    let mut by_index = Vec::new();
    let mut entries = Vec::new();
    MENUS.with_borrow(|menus| {
        for menu in menus {
            let mut submenu = Vec::new();
            let mut indices = Vec::new();
            for row in &menu.rows {
                let (Some((key, modifiers)), Some(action)) = (&row.chord, &row.action) else {
                    continue;
                };
                let label = title
                    .as_ref()
                    .and_then(|title| title(action.as_ref()))
                    .map(|title| title.to_string())
                    .unwrap_or_else(|| row.title.clone());
                let checked = state
                    .as_ref()
                    .and_then(|state| state(action.as_ref()))
                    .unwrap_or(row.checked);
                let entry = MenuEntry::item(label)
                    .checked(checked)
                    .key(key.clone(), *modifiers);
                submenu.push(if enabled(action.as_ref()) {
                    entry
                } else {
                    entry.disabled()
                });
                indices.push(Some(row.clone()));
            }
            if submenu.is_empty() {
                continue;
            }
            by_index.push(None);
            by_index.extend(indices);
            entries.push(MenuEntry::item(menu.title.clone()).submenu(submenu));
        }
    });
    (entries, by_index)
}

thread_local! {
    /// Each depth-first index's row, as last written.
    static WRITTEN: RefCell<Vec<Option<Rc<Row>>>> = const { RefCell::new(Vec::new()) };
    /// The generation each window's node last got, by window id.
    static SYNCED: RefCell<HashMap<u64, u64>> = RefCell::new(HashMap::new());
}

/// Writes the window's key commands when the menus or their callbacks changed.
pub(crate) fn sync(window: &mut Window, cx: &mut App) {
    let generation = GENERATION.get();
    let window_id = window.window_handle().window_id().as_u64();
    if SYNCED.with_borrow(|synced| synced.get(&window_id) == Some(&generation)) {
        return;
    }
    let has_rows = MENUS.with_borrow(|menus| menus.iter().any(|menu| !menu.rows.is_empty()));
    if !has_rows {
        return;
    }
    SYNCED.with_borrow_mut(|synced| synced.insert(window_id, generation));
    let host = NativeHost::get(window, cx);
    let key = node_key();
    let node = host.window_node(key, Kind::KeyCommands);
    wire(&host, key);
    let (menu, by_index) = entries();
    WRITTEN.set(by_index);
    host.props(node, |props| {
        props.menu(Prop::Menu, &menu, &material_name);
    });
}

/// A picked index runs its row's action on the window, if the row is still enabled.
fn wire(host: &NativeHost, key: u64) {
    let read: NativeRead = Rc::new(|event: &NativeEvent| Box::new(event.clone()) as Box<dyn Any>);
    let dispatch: NativeDispatch = Rc::new(|value: Box<dyn Any>, window, cx| {
        let Ok(event) = value.downcast::<NativeEvent>() else {
            return;
        };
        let EventPayload::MenuPick(index) = event.payload else {
            return;
        };
        let action = WRITTEN.with_borrow(|rows| {
            rows.get(index as usize)
                .cloned()
                .flatten()
                .and_then(|row| row.action.as_ref().map(|action| action.boxed_clone()))
        });
        if let Some(action) = action.filter(|action| enabled(action.as_ref())) {
            window.dispatch_action(action, cx);
        }
    });
    host.on_event_channel(key, key, read, Some(dispatch));
}

#[cfg(test)]
mod tests {
    use super::*;

    gpui::actions!(menu_tests, [Open, Save]);

    #[test]
    fn a_chord_parses_into_its_key_and_modifiers() {
        let (key, modifiers) = chord("cmd-shift-s").unwrap();
        assert_eq!(key, "s");
        assert!(modifiers.platform && modifiers.shift && !modifiers.control);
    }

    #[test]
    fn rows_without_an_action_or_title_are_left_out_and_submenus_flatten() {
        let flat = rows([
            MenuCommand::new("Open", Open).key("cmd-o"),
            MenuCommand::separator(),
            MenuCommand::submenu("Export", [MenuCommand::new("Save", Save).key("cmd-s")]),
        ]);
        let titles: Vec<&str> = flat.iter().map(|row| row.title.as_str()).collect();
        assert_eq!(titles, ["Open", "Save"]);
    }
}
