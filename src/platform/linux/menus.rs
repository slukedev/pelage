//! The app's menus, GNOME style: one primary menu (`open-menu-symbolic`) at the end of the
//! header bar holding every app-wide row as sections, About last. Their key chords become GPUI
//! key bindings with Ctrl standing in for ⌘. Edit rows are left to the focused text field.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{Action, App, KeyBinding, SharedString, Window};

use super::chrome::sidebar::NativeSidebar;
use super::controls::menu::Row;
use crate::core::menu::{MenuCommand, MenuSection};
use crate::core::value::CheckState;

struct Menu {
    title: String,
    section: Option<MenuSection>,
    commands: Vec<MenuCommand>,
}

#[derive(Default)]
struct Menus {
    installed: bool,
    menus: Vec<Menu>,
    about: Option<Box<dyn Action>>,
    state: Option<Rc<dyn Fn(&dyn Action) -> Option<CheckState>>>,
    enabled: Option<Rc<dyn Fn(&dyn Action) -> bool>>,
    title: Option<Rc<dyn Fn(&dyn Action) -> Option<SharedString>>>,
    bound: Vec<String>,
    /// Rows changed since their chords were last bound; `native_root` binds them next frame.
    unbound: bool,
}

thread_local! {
    static MENUS: RefCell<Menus> = RefCell::default();
}

const SECTIONS: [MenuSection; 6] = [
    MenuSection::App,
    MenuSection::File,
    MenuSection::Edit,
    MenuSection::View,
    MenuSection::Window,
    MenuSection::Help,
];

fn section_title(section: MenuSection) -> &'static str {
    match section {
        MenuSection::App => "App",
        MenuSection::File => "File",
        MenuSection::Edit => "Edit",
        MenuSection::View => "View",
        MenuSection::Window => "Window",
        MenuSection::Help => "Help",
    }
}

/// Sets up the stock sections and the bindings every GNOME app has: Ctrl+Q quits, Ctrl+W closes,
/// and F9 shows or hides the sidebar, as View's Show Sidebar row does; `native_root` handles it.
pub fn install_menus(cx: &mut App) {
    let first = MENUS.with(|menus| {
        let mut menus = menus.borrow_mut();
        let first = !menus.installed;
        if first {
            menus.installed = true;
            menus.menus = SECTIONS
                .iter()
                .map(|&section| Menu {
                    title: section_title(section).into(),
                    section: Some(section),
                    commands: if section == MenuSection::View {
                        vec![MenuCommand::new("Show Sidebar", ToggleSidebar).key("f9")]
                    } else {
                        Vec::new()
                    },
                })
                .collect();
        }
        first
    });
    if first {
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.on_action(|_: &CloseWindow, cx| {
            if let Some(window) = cx.active_window() {
                window
                    .update(cx, |_, window, _| window.remove_window())
                    .ok();
            }
        });
        cx.bind_keys([
            KeyBinding::new("ctrl-q", Quit, None),
            KeyBinding::new("ctrl-w", CloseWindow, None),
        ]);
    }
    bind_all(cx);
}

gpui::actions!(native_gpui, [Quit, CloseWindow, ToggleSidebar]);

pub fn add_menu(title: &str, commands: impl IntoIterator<Item = MenuCommand>) {
    let commands = commands.into_iter().collect();
    MENUS.with(|menus| {
        let mut menus = menus.borrow_mut();
        let before = menus
            .menus
            .iter()
            .position(|m| m.section == Some(MenuSection::Window))
            .unwrap_or(menus.menus.len());
        menus.menus.insert(
            before,
            Menu {
                title: title.into(),
                section: None,
                commands,
            },
        );
        menus.unbound = true;
    });
}

pub fn set_menu(title: &str, commands: impl IntoIterator<Item = MenuCommand>) {
    let commands: Vec<MenuCommand> = commands.into_iter().collect();
    MENUS.with(|menus| {
        let mut menus = menus.borrow_mut();
        if let Some(menu) = menus.menus.iter_mut().find(|m| m.title == title) {
            menu.commands = commands;
            menus.unbound = true;
        }
    });
}

pub fn prepend_menu(section: MenuSection, commands: impl IntoIterator<Item = MenuCommand>) {
    rows_into(section, commands, true);
}

pub fn extend_menu(section: MenuSection, commands: impl IntoIterator<Item = MenuCommand>) {
    rows_into(section, commands, false);
}

/// The Edit section's rows; GNOME's primary menu has no Edit rows, so only their keys bind.
pub fn replace_edit_rows(commands: impl IntoIterator<Item = MenuCommand>) {
    let commands: Vec<MenuCommand> = commands.into_iter().collect();
    MENUS.with(|menus| {
        let mut menus = menus.borrow_mut();
        if let Some(menu) = menus
            .menus
            .iter_mut()
            .find(|m| m.section == Some(MenuSection::Edit))
        {
            menu.commands = commands;
            menus.unbound = true;
        }
    });
}

/// The About row, last in the primary menu, sends `action`.
pub fn replace_about_row(action: impl Action) {
    MENUS.with(|menus| menus.borrow_mut().about = Some(Box::new(action)));
}

pub fn on_menu_state<S: Into<CheckState>>(check: impl Fn(&dyn Action) -> Option<S> + 'static) {
    MENUS.with(|menus| {
        menus.borrow_mut().state = Some(Rc::new(move |action| check(action).map(Into::into)))
    });
}

pub fn on_menu_enabled(check: impl Fn(&dyn Action) -> bool + 'static) {
    MENUS.with(|menus| menus.borrow_mut().enabled = Some(Rc::new(check)));
}

pub fn on_menu_title(title: impl Fn(&dyn Action) -> Option<SharedString> + 'static) {
    MENUS.with(|menus| menus.borrow_mut().title = Some(Rc::new(title)));
}

fn rows_into(section: MenuSection, commands: impl IntoIterator<Item = MenuCommand>, front: bool) {
    let commands: Vec<MenuCommand> = commands.into_iter().collect();
    MENUS.with(|menus| {
        let mut menus = menus.borrow_mut();
        let Some(menu) = menus.menus.iter_mut().find(|m| m.section == Some(section)) else {
            return;
        };
        if front {
            menu.commands.splice(0..0, commands);
        } else {
            menu.commands.extend(commands);
        }
        menus.unbound = true;
    });
}

/// `cmd` is the platform key on a Mac; GNOME's primary modifier is Ctrl.
pub(crate) fn linux_chord(chord: &str) -> String {
    chord
        .split(' ')
        .map(|stroke| {
            let mut parts: Vec<&str> = stroke.split('-').collect();
            let key = parts.pop().unwrap_or_default();
            let has_ctrl = parts.contains(&"ctrl");
            let mut out: Vec<&str> = Vec::with_capacity(parts.len() + 1);
            for part in parts {
                match part {
                    "cmd" | "super" | "platform" if !has_ctrl => out.push("ctrl"),
                    "cmd" | "super" | "platform" => out.push("super"),
                    other => out.push(other),
                }
            }
            out.push(key);
            out.join("-")
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Binds the chords of rows added since the last call; `native_root` calls it every frame, as
/// the menu setters have no `App` to bind with.
pub(crate) fn bind_pending(cx: &mut App) {
    if MENUS.with(|menus| menus.borrow().unbound) {
        bind_all(cx);
    }
}

fn bind_all(cx: &mut App) {
    let bindings = unbound_bindings();
    if !bindings.is_empty() {
        cx.bind_keys(bindings);
    }
}

/// Every row's chord not bound yet; the same chord for the same action binds once.
fn unbound_bindings() -> Vec<KeyBinding> {
    MENUS.with(|menus| {
        let mut menus = menus.borrow_mut();
        menus.unbound = false;
        let mut fresh = Vec::new();
        let mut seen = std::mem::take(&mut menus.bound);
        for menu in &menus.menus {
            collect_bindings(&menu.commands, &mut seen, &mut fresh);
        }
        menus.bound = seen;
        fresh
    })
}

fn collect_bindings(commands: &[MenuCommand], seen: &mut Vec<String>, out: &mut Vec<KeyBinding>) {
    for command in commands {
        collect_bindings(&command.rows, seen, out);
        let (Some(chord), Some(action)) = (&command.chord, &command.action) else {
            continue;
        };
        let chord = linux_chord(chord);
        let key = format!("{chord}\u{0}{}", action.name());
        if seen.contains(&key) {
            continue;
        }
        match KeyBinding::load(
            &chord,
            action.boxed_clone(),
            None,
            false,
            None,
            &gpui::DummyKeyboardMapper,
        ) {
            Ok(binding) => {
                seen.push(key);
                out.push(binding);
            }
            Err(error) => log::warn!("menu chord {chord:?} is not a keystroke: {error}"),
        }
    }
}

/// Whether the primary menu has anything to show.
pub(crate) fn has_primary_menu(window: &Window, cx: &App) -> bool {
    let sidebar = NativeSidebar::get(window, cx).is_some();
    MENUS.with(|menus| {
        let menus = menus.borrow();
        menus.about.is_some()
            || menus
                .menus
                .iter()
                .filter(|m| m.section != Some(MenuSection::Edit))
                .flat_map(|m| &m.commands)
                .any(|c| {
                    sidebar
                        || !c
                            .action
                            .as_ref()
                            .is_some_and(|a| a.as_any().is::<ToggleSidebar>())
                })
    })
}

/// The primary menu's rows for `window`; a row's id indexes the actions `dispatch` takes.
pub(crate) fn primary_rows(window: &Window, cx: &mut App) -> (Vec<Row>, Vec<Box<dyn Action>>) {
    MENUS.with(|menus| {
        let menus = menus.borrow();
        let mut rows = Vec::new();
        let mut actions: Vec<Box<dyn Action>> = Vec::new();
        for menu in menus
            .menus
            .iter()
            .filter(|m| m.section != Some(MenuSection::Edit) && !m.commands.is_empty())
        {
            let section = command_rows(&menu.commands, &menus, &mut actions, window, cx);
            if section.is_empty() {
                continue;
            }
            if !rows.is_empty() {
                rows.push(Row::separator());
            }
            if menu.section.is_none() && section.len() > 4 {
                rows.push(Row {
                    title: menu.title.clone().into(),
                    enabled: true,
                    children: section,
                    ..Row::blank()
                });
            } else {
                rows.extend(section);
            }
        }
        if let Some(about) = &menus.about {
            if !rows.is_empty() {
                rows.push(Row::separator());
            }
            rows.push(Row {
                title: format!("About {}", app_name()).into(),
                enabled: true,
                id: actions.len(),
                ..Row::blank()
            });
            actions.push(about.boxed_clone());
        }
        (rows, actions)
    })
}

fn command_rows(
    commands: &[MenuCommand],
    menus: &Menus,
    actions: &mut Vec<Box<dyn Action>>,
    window: &Window,
    cx: &mut App,
) -> Vec<Row> {
    let mut rows = Vec::new();
    for command in commands {
        if command.selector.is_some()
            || command.view.is_some()
            || command.option_only
            || command.alternate
        {
            continue;
        }
        if command.title.is_empty() && command.action.is_none() && command.rows.is_empty() {
            if rows.last().is_some_and(|r: &Row| !r.separator) {
                rows.push(Row::separator());
            }
            continue;
        }
        let sidebar = command
            .action
            .as_ref()
            .filter(|action| action.as_any().is::<ToggleSidebar>())
            .map(|_| NativeSidebar::get(window, cx));
        if let Some(None) = sidebar {
            continue;
        }
        let mut row = Row {
            title: match &sidebar {
                Some(Some(sidebar)) if !sidebar.is_collapsed() => "Hide Sidebar".into(),
                _ => command.title.clone().into(),
            },
            enabled: true,
            checked: command.checked,
            accel: command
                .chord
                .as_deref()
                .map(|c| chord_label(&linux_chord(c)).into()),
            ..Row::blank()
        };
        let filled;
        let children: &[MenuCommand] = match &command.fill {
            Some(fill) => {
                filled = fill();
                &filled
            }
            None => &command.rows,
        };
        if !children.is_empty() {
            row.children = command_rows(children, menus, actions, window, cx);
        }
        if let Some(action) = &command.action {
            row.enabled = match &menus.enabled {
                Some(check) => check(action.as_ref()),
                None => {
                    window.is_action_available(action.as_ref(), cx)
                        || cx.is_action_available(action.as_ref())
                }
            };
            if let Some(state) = menus.state.as_ref().and_then(|s| s(action.as_ref())) {
                row.checked = state;
            }
            if let Some(title) = menus.title.as_ref().and_then(|t| t(action.as_ref())) {
                row.title = title;
            }
            if row.children.is_empty() {
                row.id = actions.len();
                actions.push(action.boxed_clone());
            }
        }
        rows.push(row);
    }
    while rows.last().is_some_and(|r| r.separator) {
        rows.pop();
    }
    rows
}

/// `ctrl-shift-s` as GTK writes it: `Ctrl+Shift+S`.
pub(crate) fn chord_label(chord: &str) -> String {
    let stroke = chord.split(' ').next().unwrap_or_default();
    let mut parts: Vec<&str> = stroke.split('-').collect();
    let key = parts.pop().unwrap_or_default();
    let mut modifiers = gpui::Modifiers::default();
    for part in parts {
        match part {
            "ctrl" => modifiers.control = true,
            "alt" => modifiers.alt = true,
            "shift" => modifiers.shift = true,
            "super" => modifiers.platform = true,
            "fn" => modifiers.function = true,
            _ => {}
        }
    }
    super::controls::menu::accel_label(key, modifiers)
}

pub(crate) fn app_name() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.file_stem().map(|s| s.to_string_lossy().into_owned()))
        .map(|name| {
            let mut chars = name.chars();
            chars
                .next()
                .map(|c| c.to_uppercase().collect::<String>() + chars.as_str())
                .unwrap_or_default()
        })
        .unwrap_or_else(|| "App".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mac_command_key_becomes_ctrl() {
        assert_eq!(linux_chord("cmd-s"), "ctrl-s");
        assert_eq!(linux_chord("cmd-shift-z"), "ctrl-shift-z");
        assert_eq!(linux_chord("cmd-ctrl-f"), "super-ctrl-f");
        assert_eq!(linux_chord("cmd-k cmd-s"), "ctrl-k ctrl-s");
        assert_eq!(linux_chord("alt-f4"), "alt-f4");
    }

    #[test]
    fn rows_added_after_install_bind_on_the_next_frame_once() {
        MENUS.with(|menus| {
            menus.borrow_mut().menus = SECTIONS
                .iter()
                .map(|&section| Menu {
                    title: section_title(section).into(),
                    section: Some(section),
                    commands: Vec::new(),
                })
                .collect();
        });
        assert!(unbound_bindings().is_empty());
        extend_menu(
            MenuSection::File,
            [
                MenuCommand::new("Open", ToggleSidebar).key("cmd-o"),
                MenuCommand::new("Save", Quit).key("cmd-s"),
            ],
        );
        assert!(MENUS.with(|menus| menus.borrow().unbound));
        let chords: Vec<String> = unbound_bindings()
            .iter()
            .map(|b| b.keystrokes().iter().map(|k| k.unparse()).collect())
            .collect();
        assert_eq!(chords, ["ctrl-o", "ctrl-s"]);
        assert!(!MENUS.with(|menus| menus.borrow().unbound));
        add_menu(
            "Tools",
            [MenuCommand::new("Open", ToggleSidebar).key("cmd-o")],
        );
        assert!(
            unbound_bindings().is_empty(),
            "a chord already bound is not bound again"
        );
    }

    #[test]
    fn accelerators_read_as_gtk_writes_them() {
        assert_eq!(chord_label("ctrl-shift-s"), "Ctrl+Shift+S");
        assert_eq!(chord_label("ctrl-,"), "Ctrl+,");
        assert_eq!(chord_label("alt-enter"), "Alt+Return");
    }
}
