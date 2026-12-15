//! `GtkPopoverMenu` rows, the dropdown (`NativePopup`) and context menus built on them.
//!
//! Submenus slide in place inside the same popover, with a back row, as GTK 4 menus do.
//! Arrow keys move the highlight, Enter or Space picks, Right and Left enter and leave a submenu,
//! a letter jumps to the next row it starts, and Escape closes.

use std::rc::Rc;

use gpui::{
    AnyElement, App, Bounds, ClickEvent, Div, Entity, FocusHandle, InteractiveElement, IntoElement,
    KeyDownEvent, Modifiers, MouseButton, MouseDownEvent, ParentElement, Pixels, Point, Role,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px,
};

use super::{BOLD, Disabled, Focus, control_height, font_scale, keyed, shape, symbol, text_base};
use crate::controls::{NativeContextMenu, NativePopup};
use crate::core::a11y::accessible_name;
use crate::core::element::{ComposedElement, composed_element};
use crate::core::menu::{MenuEntry, MenuOrigin};
use crate::core::value::CheckState;
use crate::platform::linux::chrome::header_bar::in_header_bar;
use crate::platform::linux::controls::FocusStop;
use crate::platform::linux::controls::button::{Look, fills};
use crate::platform::linux::glyph::Glyph;
use crate::platform::linux::popover::{self, Placement};
use crate::platform::linux::style::{Palette, palette};
use crate::platform::linux::tokens::adwaita::metrics as m;

/// One menu row, flattened from whichever API described it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Row {
    pub title: SharedString,
    pub enabled: bool,
    pub checked: CheckState,
    pub accel: Option<SharedString>,
    pub symbol: Option<String>,
    pub dot: Option<(u8, u8, u8)>,
    pub separator: bool,
    pub children: Vec<Row>,
    /// What a pick of this row reports.
    pub id: usize,
}

impl Row {
    pub fn separator() -> Self {
        Self {
            title: SharedString::default(),
            enabled: false,
            checked: CheckState::Off,
            accel: None,
            symbol: None,
            dot: None,
            separator: true,
            children: Vec::new(),
            id: usize::MAX,
        }
    }

    /// An enabled row with no title yet, to fill in.
    pub fn blank() -> Self {
        Self {
            enabled: true,
            separator: false,
            id: 0,
            ..Self::separator()
        }
    }

    fn pickable(&self) -> bool {
        !self.separator && self.enabled
    }
}

/// Rows for `entries`, each reporting its depth-first index with separators and submenu rows
/// counted, as `NativeContextMenu::on_select` documents.
pub(crate) fn rows_of(entries: &[MenuEntry]) -> Vec<Row> {
    fn walk(entries: &[MenuEntry], next: &mut usize) -> Vec<Row> {
        let mut rows = Vec::with_capacity(entries.len());
        for entry in entries {
            let id = *next;
            *next += 1;
            match entry {
                MenuEntry::Item {
                    title,
                    symbol,
                    dot,
                    enabled,
                    checked,
                    key,
                    alternate,
                    submenu,
                    ..
                } => {
                    let children = walk(submenu, next);
                    if *alternate {
                        continue;
                    }
                    rows.push(Row {
                        title: title.clone().into(),
                        enabled: *enabled,
                        checked: *checked,
                        accel: key
                            .as_ref()
                            .map(|(key, modifiers)| accel_label(key, *modifiers).into()),
                        symbol: symbol.clone(),
                        dot: *dot,
                        separator: false,
                        children,
                        id,
                    });
                }
                MenuEntry::Separator => rows.push(Row::separator()),
                MenuEntry::View(_) => {}
            }
        }
        rows
    }
    walk(entries, &mut 0)
}

/// GTK's accelerator label: `Ctrl+Shift+S`. The platform key (⌘ on a Mac) is Ctrl here.
pub(crate) fn accel_label(key: &str, modifiers: Modifiers) -> String {
    let mut label = String::new();
    for (on, name) in [
        (modifiers.control || modifiers.platform, "Ctrl+"),
        (modifiers.alt, "Alt+"),
        (modifiers.shift, "Shift+"),
        (modifiers.function, "Fn+"),
    ] {
        if on {
            label.push_str(name);
        }
    }
    let key = match key {
        "\r" | "enter" => "Return".to_string(),
        "\t" | "tab" => "Tab".to_string(),
        " " | "space" => "Space".to_string(),
        "\u{8}" | "backspace" => "Backspace".to_string(),
        "\u{7f}" | "delete" => "Delete".to_string(),
        "escape" => "Escape".to_string(),
        "up" | "down" | "left" | "right" | "home" | "end" | "pageup" | "pagedown" => {
            let mut chars = key.chars();
            chars
                .next()
                .map(|c| c.to_ascii_uppercase().to_string() + chars.as_str())
                .unwrap_or_default()
        }
        other => other.to_uppercase(),
    };
    label.push_str(&key);
    label
}

/// An open menu: the submenu path, the highlighted row and its keyboard focus.
pub(crate) struct OpenMenu {
    pub rows: Rc<Vec<Row>>,
    pub path: Vec<usize>,
    pub highlight: Option<usize>,
    pub placement: Placement,
    pub focus: FocusHandle,
    /// The row under keyboard focus is shown only after keyboard use, like `:focus-visible`.
    pub keyboard: bool,
}

pub(crate) type Pick = Rc<dyn Fn(&Row, &mut Window, &mut App)>;

/// What a menu does when a row is picked or it closes, and where focus goes back to.
pub(crate) struct Hooks {
    pub pick: Pick,
    pub restore: Option<FocusHandle>,
    pub on_close: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
}

impl OpenMenu {
    pub fn new(rows: Vec<Row>, placement: Placement, window: &mut Window, cx: &mut App) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self {
            rows: Rc::new(rows),
            path: Vec::new(),
            highlight: None,
            placement,
            focus,
            keyboard: false,
        }
    }

    pub fn level(&self) -> &[Row] {
        let mut rows: &[Row] = &self.rows;
        for &i in &self.path {
            match rows.get(i) {
                Some(row) => rows = &row.children,
                None => return &[],
            }
        }
        rows
    }

    fn parent_title(&self) -> Option<SharedString> {
        let (&last, rest) = self.path.split_last()?;
        let mut rows: &[Row] = &self.rows;
        for &i in rest {
            rows = &rows.get(i)?.children;
        }
        rows.get(last).map(|row| row.title.clone())
    }

    /// The next pickable row from `from` in `step` direction, wrapping around.
    pub fn step(&self, from: Option<usize>, step: isize) -> Option<usize> {
        next_pickable(self.level(), from, step)
    }
}

pub(crate) fn next_pickable(rows: &[Row], from: Option<usize>, step: isize) -> Option<usize> {
    let len = rows.len() as isize;
    if len == 0 {
        return None;
    }
    let mut at = match from {
        Some(i) => i as isize,
        None if step > 0 => -1,
        None => len,
    };
    for _ in 0..len {
        at = (at + step).rem_euclid(len);
        if rows[at as usize].pickable() {
            return Some(at as usize);
        }
    }
    None
}

/// The row after `from` whose title starts with `letter`, ignoring case.
pub(crate) fn typeahead(rows: &[Row], from: Option<usize>, letter: &str) -> Option<usize> {
    let len = rows.len();
    let start = from.map_or(0, |i| i + 1);
    (0..len).map(|k| (start + k) % len).find(|&i| {
        rows[i].pickable()
            && rows[i].title.chars().next().is_some_and(|c| {
                c.to_lowercase()
                    .eq(letter.chars().flat_map(char::to_lowercase))
            })
    })
}

pub(crate) enum KeyResult {
    Ignored,
    Moved,
    Pick(Row),
    Close,
}

/// What a key does to an open menu.
pub(crate) fn key(menu: &mut OpenMenu, key: &str, typed: Option<&str>) -> KeyResult {
    menu.keyboard = true;
    match key {
        "down" => menu.highlight = menu.step(menu.highlight, 1),
        "up" => menu.highlight = menu.step(menu.highlight, -1),
        "home" => menu.highlight = next_pickable(menu.level(), None, 1),
        "end" => menu.highlight = next_pickable(menu.level(), None, -1),
        "escape" => return KeyResult::Close,
        "left" => {
            if menu.path.pop().is_none() {
                return KeyResult::Ignored;
            }
            menu.highlight = next_pickable(menu.level(), None, 1);
        }
        "right" | "enter" | "space" => {
            let Some(row) = menu.highlight.and_then(|i| menu.level().get(i)).cloned() else {
                return if key == "right" {
                    KeyResult::Ignored
                } else {
                    KeyResult::Moved
                };
            };
            if !row.children.is_empty() {
                if let Some(i) = menu.highlight {
                    menu.path.push(i);
                }
                menu.highlight = next_pickable(menu.level(), None, 1);
            } else if key != "right" {
                return KeyResult::Pick(row);
            }
        }
        _ => match typed.filter(|t| t.chars().count() == 1 && !t.trim().is_empty()) {
            Some(letter) => {
                let found = typeahead(menu.level(), menu.highlight, letter);
                if found.is_none() {
                    return KeyResult::Ignored;
                }
                menu.highlight = found;
            }
            None => return KeyResult::Ignored,
        },
    }
    KeyResult::Moved
}

/// Draws the open menu level and wires its input; `state` owns the `OpenMenu`.
pub(crate) fn panel<S: 'static>(
    state: &Entity<S>,
    menu: &OpenMenu,
    palette: &Palette,
    min_width: Pixels,
    open: fn(&mut S) -> &mut Option<OpenMenu>,
    hooks: Hooks,
) -> AnyElement {
    let Hooks {
        pick,
        restore,
        on_close,
    } = hooks;
    let rows = menu.level();
    let has_checks = rows.iter().any(|r| r.checked != CheckState::Off);
    let entity = state.clone();
    let close = {
        let entity = entity.clone();
        let restore = restore.clone();
        Rc::new(move |window: &mut Window, cx: &mut App| {
            entity.update(cx, |state, cx| {
                *open(state) = None;
                cx.notify();
            });
            if let Some(restore) = &restore {
                window.focus(restore, cx);
            }
            if let Some(on_close) = &on_close {
                on_close(window, cx);
            }
        })
    };

    let mut list = div()
        .flex()
        .flex_col()
        .p(px(m::MENU_BOX_PADDING))
        .min_w(min_width.max(px(m::MENU_MIN_WIDTH)));
    if let Some(parent) = menu.parent_title() {
        let entity = entity.clone();
        list = list.child(
            row_shell("ng-menu-back", palette, false)
                .justify_center()
                // Room for the arrow on both sides, so the centered title never runs under it.
                .px(px(m::MENU_ITEM_PAD_X + 16. + 8.))
                .font_weight(BOLD)
                .on_click(move |_, _, cx| {
                    entity.update(cx, |state, cx| {
                        if let Some(menu) = open(state) {
                            menu.path.pop();
                            menu.highlight = None;
                        }
                        cx.notify();
                    })
                })
                .child(div().absolute().left(px(m::MENU_ITEM_PAD_X)).child(shape(
                    Glyph::PanStart,
                    px(16.),
                    palette.fg(palette.alpha.dimmer),
                )))
                .child(parent),
        );
        list = list.child(separator(palette));
    }
    for (i, row) in rows.iter().enumerate() {
        if row.separator {
            list = list.child(separator(palette));
            continue;
        }
        let highlighted = menu.highlight == Some(i);
        let entity = entity.clone();
        let pick = pick.clone();
        let close = close.clone();
        let item = row.clone();
        let element = row_shell(("ng-menu-row", i), palette, highlighted && menu.keyboard)
            .disabled_look(row.enabled, palette)
            .when(row.enabled, |this| {
                let hover_entity = entity.clone();
                this.on_hover(move |hovered, _, cx| {
                    if *hovered {
                        hover_entity.update(cx, |state, cx| {
                            if let Some(menu) = open(state) {
                                if menu.highlight != Some(i) || menu.keyboard {
                                    menu.highlight = Some(i);
                                    menu.keyboard = false;
                                    cx.notify();
                                }
                            }
                        })
                    }
                })
                .on_click(move |_, window, cx| {
                    if item.children.is_empty() {
                        close(window, cx);
                        pick(&item, window, cx);
                    } else {
                        entity.update(cx, |state, cx| {
                            if let Some(menu) = open(state) {
                                menu.path.push(i);
                                menu.highlight = None;
                            }
                            cx.notify();
                        });
                    }
                })
            })
            .when(has_checks, |this| {
                this.child(indicator(row.checked, palette))
            })
            .when_some(row.dot, |this, (r, g, b)| {
                this.child(div().size(px(10.)).rounded_full().bg(gpui::rgb(
                    u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b),
                )))
            })
            .child(div().flex_1().min_w_0().truncate().child(row.title.clone()))
            .when_some(row.accel.clone(), |this, accel| {
                this.child(
                    div()
                        .ml(px(m::MENU_ACCEL_MARGIN))
                        .text_color(palette.dim())
                        .child(accel),
                )
            })
            .when(!row.children.is_empty(), |this| {
                this.child(shape(
                    Glyph::PanEnd,
                    px(16.),
                    palette.fg(palette.alpha.dimmer),
                ))
            });
        list = list.child(element);
    }

    let key_entity = entity.clone();
    let key_pick = pick.clone();
    let key_close = close.clone();
    let surface = popover::surface(palette)
        .id("ng-menu")
        .track_focus(&menu.focus)
        .role(Role::Menu)
        .on_mouse_down_out({
            let close = close.clone();
            move |_, window, cx| close(window, cx)
        })
        .on_key_down(move |event: &KeyDownEvent, window, cx| {
            let keystroke = &event.keystroke;
            let mut result = KeyResult::Ignored;
            key_entity.update(cx, |state, cx| {
                if let Some(menu) = open(state) {
                    result = key(menu, &keystroke.key, keystroke.key_char.as_deref());
                    cx.notify();
                }
            });
            match result {
                KeyResult::Ignored => return,
                KeyResult::Moved => {}
                KeyResult::Close => key_close(window, cx),
                KeyResult::Pick(row) => {
                    key_close(window, cx);
                    key_pick(&row, window, cx);
                }
            }
            cx.stop_propagation();
        })
        .child(list);
    popover::float(menu.placement, palette, surface)
}

fn row_shell(
    id: impl Into<gpui::ElementId>,
    palette: &Palette,
    focused: bool,
) -> gpui::Stateful<Div> {
    let hover = palette.fg(palette.alpha.selected);
    let active = palette.fg(palette.alpha.selected_active);
    div()
        .id(id)
        .relative()
        .flex()
        .items_center()
        .gap(px(8.))
        .min_h(px(m::MENU_ITEM_MIN_HEIGHT))
        .min_w(px(m::MENU_ITEM_MIN_WIDTH))
        .px(px(m::MENU_ITEM_PAD_X))
        .rounded(palette.radius.menu_item)
        .role(Role::MenuItem)
        .when(focused, |this| this.bg(hover))
        .hover(move |style| style.bg(hover))
        .active(move |style| style.bg(active))
}

fn separator(palette: &Palette) -> Div {
    div()
        .h(px(1.))
        .my(px(m::MENU_SEPARATOR_MARGIN_Y))
        .bg(palette.border())
}

/// A menu's check or mixed mark, 14 px with no fill, as GTK menus draw toggles.
fn indicator(state: CheckState, palette: &Palette) -> AnyElement {
    let glyph = match state {
        CheckState::On => Some(Glyph::Check),
        CheckState::Mixed => Some(Glyph::Dash),
        CheckState::Off => None,
    };
    div()
        .size(px(m::CHECK_ICON + 4.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .children(glyph.map(|g| shape(g, px(m::CHECK_ICON), palette.fg)))
        .into_any_element()
}

struct PopupState {
    focus: Focus,
    bounds: Bounds<Pixels>,
    open: Option<OpenMenu>,
}

fn popup_open(state: &mut PopupState) -> &mut Option<OpenMenu> {
    &mut state.open
}

impl ComposedElement for NativePopup {
    fn render(&mut self, window: &mut Window, cx: &mut App) -> AnyElement {
        let name = accessible_name(self.accessible_label.as_ref());
        let p = palette();
        let state = keyed(window, cx, |cx| PopupState {
            focus: Focus::new(cx),
            bounds: Bounds::default(),
            open: None,
        });
        let icon = self.symbol_face().map(str::to_owned);
        let first = usize::from(self.pull_down);
        let face_index = if self.pull_down { 0 } else { self.selected };
        let face = match self.entries.get(face_index) {
            Some(MenuEntry::Item { title, .. }) => SharedString::from(title.clone()),
            _ => SharedString::default(),
        };
        let look = if self.tinted {
            Look::Suggested
        } else if in_header_bar() {
            Look::Flat
        } else {
            Look::Raised
        };
        let fill = fills(&p, look, false);
        let enabled = self.enabled;
        let scale = font_scale(self.control_size);
        let height = control_height(self.control_size);

        let read = state.read(cx);
        let ring = read
            .focus
            .ring(window, &p, p.radius.button, m::FOCUS_OFFSET_INSET);
        let focus = read.focus.handle.clone();
        let is_open = read.open.is_some();
        let menu = read.open.as_ref().map(|menu| {
            let on_change = self.on_change.clone();
            let pick: Pick = Rc::new(move |row: &Row, window, cx| {
                if let Some(on_change) = &on_change {
                    on_change(Box::new(row.id as isize), window, cx);
                }
            });
            panel(
                &state,
                menu,
                &p,
                read.bounds.size.width,
                popup_open,
                Hooks {
                    pick,
                    restore: Some(focus.clone()),
                    on_close: None,
                },
            )
        });

        let entries = self.entries.clone();
        let selected = self.selected;
        let open_entity = state.clone();
        let opener = move |window: &mut Window, cx: &mut App| {
            let bounds = open_entity.read(cx).bounds;
            let rows = if first > 0 {
                pull_down_rows(&entries)
            } else {
                popup_rows(&entries, first, selected)
            };
            let highlight = (first == 0)
                .then(|| rows.iter().position(|r| r.checked == CheckState::On))
                .flatten();
            let mut menu = OpenMenu::new(rows, Placement::Below(bounds), window, cx);
            menu.highlight = highlight.or_else(|| menu.step(None, 1));
            open_entity.update(cx, |state, cx| {
                state.open = Some(menu);
                cx.notify();
            });
        };
        let key_opener = Rc::new(opener);
        let click_opener = key_opener.clone();
        let store = state.clone();

        text_base(div(), &p)
            .id(self.id.clone())
            .role(if icon.is_some() || first > 0 {
                Role::Button
            } else {
                Role::ComboBox
            })
            .aria_expanded(is_open)
            .map(|this| match &name {
                Some(name) => this.aria_label(name.clone()).aria_value(face.clone()),
                None => this.aria_label(face.clone()),
            })
            .focus_stop(&focus, enabled)
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(m::DROPDOWN_SPACING))
            .h(height)
            .px(px(m::ARROW_BUTTON_PAD_X + 1.))
            .when_some(self.width, |this, width| this.w(width))
            .rounded(p.radius.button)
            .bg(if is_open { fill.active } else { fill.rest })
            .when_some(fill.border, |this, border| {
                this.border_1().border_color(border)
            })
            .text_color(fill.text)
            .text_size(self.font_size.unwrap_or(p.font_size * scale))
            .when(enabled, |this| {
                this.hover(move |s| s.bg(fill.hover))
                    .active(move |s| s.bg(fill.active))
                    .on_click(move |_: &ClickEvent, window, cx| click_opener(window, cx))
                    .on_key_down(move |event: &KeyDownEvent, window, cx| {
                        if matches!(event.keystroke.key.as_str(), "down" | "up") {
                            key_opener(window, cx);
                            cx.stop_propagation();
                        }
                    })
            })
            .disabled_look(enabled, &p)
            .map(|this| match &icon {
                // `GtkMenuButton` with an icon: the icon alone, square, no arrow.
                Some(name) => this.w(height).px_0().justify_center().child(symbol(
                    name,
                    px(m::ICON_SIZE * scale),
                    fill.text,
                    cx,
                )),
                None => this
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .px(px(m::IMAGE_TEXT_LABEL_PAD_X))
                            .child(face.clone()),
                    )
                    .child(shape(Glyph::PanDown, px(m::DROPDOWN_ARROW), fill.text)),
            })
            .child(popover::track_bounds(move |bounds, _, cx| {
                store.update(cx, |state, _| state.bounds = bounds);
            }))
            .children(ring)
            .children(menu)
            .into_any_element()
    }
}

composed_element!(NativePopup);

/// A dropdown's rows: a pick reports the entry's own index, counting the entries a dropdown
/// leaves out (alternates, views); the current one is checked.
fn popup_rows(entries: &[MenuEntry], first: usize, selected: usize) -> Vec<Row> {
    entries
        .iter()
        .enumerate()
        .skip(first)
        .flat_map(|(i, entry)| {
            rows_of(std::slice::from_ref(entry))
                .into_iter()
                .map(move |mut row| {
                    if !row.separator {
                        row.id = i;
                        row.checked = (i == selected).into();
                    }
                    row.children.clear();
                    row
                })
        })
        .collect()
}

/// A pull-down's rows past its face, with submenus, each reporting its depth-first index with
/// the face counted, as a context menu's do.
fn pull_down_rows(entries: &[MenuEntry]) -> Vec<Row> {
    let mut rows = rows_of(entries);
    if matches!(entries.first(), Some(MenuEntry::Item { .. })) && !rows.is_empty() {
        rows.remove(0);
    }
    rows
}

struct ContextState {
    open: Option<OpenMenu>,
    bounds: Bounds<Pixels>,
    restore: Option<FocusHandle>,
}

fn context_open(state: &mut ContextState) -> &mut Option<OpenMenu> {
    &mut state.open
}

/// The wrapper takes its child's layout, as the other platforms' do: a row keeps its own height
/// in a list and a `flex_1` child still grows. The open menu floats above it all.
pub struct ContextLayout {
    child: AnyElement,
    menu: Option<AnyElement>,
    state: Entity<ContextState>,
    open: Opener,
}

type Opener = Rc<dyn Fn(Point<Pixels>, &mut Window, &mut App)>;

impl NativeContextMenu {
    fn compose(&mut self, window: &mut Window, cx: &mut App) -> ContextLayout {
        let p = palette();
        let state = keyed(window, cx, |_| ContextState {
            open: None,
            bounds: Bounds::default(),
            restore: None,
        });
        let child = std::mem::replace(&mut self.child, div().into_any_element());
        let read = state.read(cx);
        let menu = read.open.as_ref().map(|menu| {
            let on_select = self.on_select.clone();
            let pick: Pick = Rc::new(move |row: &Row, window, cx| {
                if let Some(on_select) = &on_select {
                    on_select(&row.id, window, cx);
                }
            });
            let restore = read.restore.clone();
            panel(
                &state,
                menu,
                &p,
                px(0.),
                context_open,
                Hooks {
                    pick,
                    restore,
                    on_close: self.on_close.clone(),
                },
            )
        });

        let entries = self.entries.clone();
        let build = self.build.clone();
        let origin = self.origin;
        let open_state = state.clone();
        let open: Opener = Rc::new(move |position, window, cx| {
            let bounds = open_state.read(cx).bounds;
            let local = position - bounds.origin;
            let entries = match &build {
                Some(build) => build(local, window, cx),
                None => entries.clone(),
            };
            if entries.is_empty() {
                return;
            }
            let at = match origin {
                MenuOrigin::Pointer => position,
                MenuOrigin::ElementTopLeft => bounds.origin,
            };
            let restore = window.focused(cx);
            let menu = OpenMenu::new(rows_of(&entries), Placement::At(at), window, cx);
            open_state.update(cx, |state, cx| {
                state.restore = restore;
                state.open = Some(menu);
                cx.notify();
            });
        });
        ContextLayout {
            child,
            menu,
            state,
            open,
        }
    }
}

impl gpui::Element for NativeContextMenu {
    type RequestLayoutState = ContextLayout;
    type PrepaintState = gpui::Hitbox;

    fn id(&self) -> Option<gpui::ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (gpui::LayoutId, ContextLayout) {
        let mut layout = self.compose(window, cx);
        (layout.child.request_layout(window, cx), layout)
    }

    fn prepaint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut ContextLayout,
        window: &mut Window,
        cx: &mut App,
    ) -> gpui::Hitbox {
        layout.state.update(cx, |state, _| state.bounds = bounds);
        // Before the child's, so the child's own handlers hear a press first.
        let hitbox = window.insert_hitbox(bounds, gpui::HitboxBehavior::Normal);
        layout.child.prepaint(window, cx);
        if let Some(menu) = &mut layout.menu {
            menu.prepaint_as_root(
                bounds.origin,
                gpui::size(
                    gpui::AvailableSpace::MinContent,
                    gpui::AvailableSpace::MinContent,
                ),
                window,
                cx,
            );
        }
        hitbox
    }

    fn paint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: Bounds<Pixels>,
        layout: &mut ContextLayout,
        hitbox: &mut gpui::Hitbox,
        window: &mut Window,
        cx: &mut App,
    ) {
        let on_click = self.on_click;
        let (open, hitbox_for_press) = (layout.open.clone(), hitbox.clone());
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            let opens = event.button == MouseButton::Right
                || (on_click && event.button == MouseButton::Left);
            if phase == gpui::DispatchPhase::Bubble && opens && hitbox_for_press.is_hovered(window)
            {
                cx.stop_propagation();
                open(event.position, window, cx);
            }
        });
        layout.child.paint(window, cx);
        if let Some(menu) = &mut layout.menu {
            menu.paint(window, cx);
        }
    }
}

impl IntoElement for NativeContextMenu {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_popup_pick_reports_the_entry_index_past_hidden_entries() {
        let entries = [
            MenuEntry::item("Pull down"),
            MenuEntry::item("One"),
            MenuEntry::item("One, held").option_alternate(),
            MenuEntry::separator(),
            MenuEntry::item("Two").submenu([MenuEntry::item("Inner")]),
            MenuEntry::item("Three"),
        ];
        let rows = popup_rows(&entries, 1, 5);
        let ids: Vec<_> = rows
            .iter()
            .map(|r| (r.title.to_string(), r.separator, r.id))
            .collect();
        assert_eq!(
            ids,
            [
                ("One".into(), false, 1),
                (String::new(), true, usize::MAX),
                ("Two".into(), false, 4),
                ("Three".into(), false, 5),
            ]
        );
        assert_eq!(rows[3].checked, CheckState::On);
        assert!(rows.iter().all(|r| r.children.is_empty()));
    }

    #[test]
    fn a_pull_down_keeps_submenus_and_counts_them_depth_first() {
        let entries = [
            MenuEntry::item("").symbol("ellipsis"),
            MenuEntry::item("Open"),
            MenuEntry::item("Sort By").submenu([MenuEntry::item("Name"), MenuEntry::item("Date")]),
            MenuEntry::separator(),
            MenuEntry::item("Delete"),
        ];
        let rows = pull_down_rows(&entries);
        let ids: Vec<_> = rows.iter().map(|r| (r.title.to_string(), r.id)).collect();
        assert_eq!(
            ids,
            [
                ("Open".into(), 1),
                ("Sort By".into(), 2),
                (String::new(), usize::MAX),
                ("Delete".into(), 6),
            ]
        );
        let inner: Vec<_> = rows[1].children.iter().map(|r| r.id).collect();
        assert_eq!(inner, [3, 4]);
    }
}
