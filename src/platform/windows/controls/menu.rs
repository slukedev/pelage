use std::cell::Cell;
use std::panic::Location;
use std::rc::Rc;

use gpui::{
    App, Bounds, DispatchPhase, Element, ElementId, GlobalElementId, InspectorElementId,
    IntoElement, LayoutId, MouseButton, MouseDownEvent, Pixels, Point, Style, Window,
};
use winui::bindings::{
    ComboBox, ComboBoxItem, ContentControl, Control, DropDownButton, FlyoutBase, IconElement,
    MenuFlyout, MenuFlyoutItem, MenuFlyoutItemBase, MenuFlyoutSeparator, MenuFlyoutSubItem,
    Selector, ToggleMenuFlyoutItem,
};
use winui::windows_collections::IVector;
use winui::windows_core::{Interface, Result};

use crate::controls::menu::*;
use crate::core::value::CheckState;
use crate::platform::windows::accel::Accelerator;
use crate::platform::windows::controls::button::face;
use crate::platform::windows::controls::{
    Held, Live, NativeElement, Shared, WinHost, font_size_for, measured, place, sync_enabled, text,
    with_width,
};
use crate::platform::windows::fallback::labelled;
use crate::platform::windows::palette::rgb8;
use crate::platform::windows::surface::{Slot, defer, pass};
use crate::platform::windows::xaml::{brush, changed, contain, report, symbol_icon};

/// The icon a row shows: its symbol's glyph, or a filled disc in its dot colour.
fn row_icon(symbol: Option<&str>, dot: Option<(u8, u8, u8)>) -> Option<IconElement> {
    if let Some(icon) = symbol.and_then(|name| symbol_icon(name, 16.)) {
        return icon.cast().ok();
    }
    let icon = symbol_icon("circle.fill", 12.)?;
    let painted = brush(rgb8(dot?)).and_then(|ink| icon.cast::<IconElement>()?.SetForeground(&ink));
    report("menu.dot", painted);
    icon.cast().ok()
}

/// Appends `entries` as flyout rows, numbering every row depth-first as macOS does; a pick calls
/// `pick` with the row's number.
pub(crate) fn build_menu(
    items: &IVector<MenuFlyoutItemBase>,
    entries: &[MenuEntry],
    next: &Cell<usize>,
    pick: &Rc<dyn Fn(usize)>,
) -> Result<()> {
    for entry in entries {
        let index = next.get();
        next.set(index + 1);
        let MenuEntry::Item {
            title,
            symbol,
            dot,
            enabled,
            checked,
            key,
            alternate,
            submenu,
            ..
        } = entry
        else {
            if matches!(entry, MenuEntry::Separator) {
                items.Append(&MenuFlyoutSeparator::new()?.cast::<MenuFlyoutItemBase>()?)?;
            }
            continue;
        };
        // Windows has no Option-key alternates; the row they stand in for is shown.
        if *alternate {
            continue;
        }
        let icon = row_icon(symbol.as_deref(), *dot);
        let row: MenuFlyoutItemBase = if !submenu.is_empty() {
            let sub = MenuFlyoutSubItem::new()?;
            sub.SetText(title)?;
            if let Some(icon) = &icon {
                sub.SetIcon(icon)?;
            }
            build_menu(&sub.Items()?, submenu, next, pick)?;
            sub.cast()?
        } else {
            let item = if *checked == CheckState::Off {
                MenuFlyoutItem::new()?
            } else {
                let toggle = ToggleMenuFlyoutItem::new()?;
                toggle.SetIsChecked(true)?;
                toggle.cast()?
            };
            item.SetText(title)?;
            if let Some(icon) = &icon {
                item.SetIcon(icon)?;
            }
            if let Some((equivalent, modifiers)) = key {
                if let Some(accelerator) = Accelerator::from_parts(equivalent, *modifiers) {
                    item.SetKeyboardAcceleratorTextOverride(&accelerator.label)?;
                }
            }
            let pick = pick.clone();
            // The flyout owns the delegate, and the delegate owns nothing of the flyout.
            item.Click(move |_, _| contain("menu.Click", || pick(index)))?
                .into_token();
            item.cast()?
        };
        row.cast::<Control>()?.SetIsEnabled(*enabled)?;
        items.Append(&row)?;
    }
    Ok(())
}

/// The rows a popup's list shows, each with its index into the entries; separators and
/// submenus have no place in a combo box's list.
fn listed(entries: &[MenuEntry]) -> Vec<(usize, &str, bool)> {
    entries
        .iter()
        .enumerate()
        .filter_map(|(index, entry)| match entry {
            MenuEntry::Item {
                title,
                enabled,
                alternate: false,
                ..
            } => Some((index, title.as_str(), *enabled)),
            _ => None,
        })
        .collect()
}

#[derive(Default)]
struct PopupShadow {
    entries: Option<Vec<MenuEntry>>,
    enabled: Option<bool>,
}

#[derive(Clone)]
struct Combo(
    Shared<ComboBox, PopupShadow>,
    Held<isize>,
    Rc<std::cell::RefCell<Vec<usize>>>,
);

#[derive(Clone)]
struct PullDown(Shared<DropDownButton, PopupShadow>, Held<isize>);

impl NativePopup {
    fn face(&self) -> &str {
        match self.entries.first() {
            Some(MenuEntry::Item { title, .. }) => title,
            _ => "",
        }
    }
}

impl NativePopup {
    /// A pull-down's face: its title, or a `FontIcon` when it shows only a symbol.
    fn face_content(&self) -> Result<winui::windows_core::IInspectable> {
        match self.symbol_face() {
            Some(symbol) => face(
                "",
                Some(symbol),
                true,
                false,
                font_size_for(self.control_size),
            ),
            None => text(self.face()),
        }
    }
}

impl NativeElement for NativePopup {
    type Host = WinHost;

    fn layout(&self, window: &mut Window, cx: &mut App) -> Style {
        let fitted = if self.pull_down {
            let face = self.face().to_owned();
            let icon = self.symbol_face().map(str::to_owned);
            measured(
                window,
                cx,
                "DropDownButton",
                (&face, &icon),
                labelled(&face, 14., 44.),
                || {
                    let button = DropDownButton::new()?;
                    button
                        .cast::<ContentControl>()?
                        .SetContent(&self.face_content()?)?;
                    button.cast()
                },
            )
        } else {
            let rows = listed(&self.entries);
            let widest = rows
                .iter()
                .map(|(_, title, _)| *title)
                .max_by_key(|title| title.chars().count())
                .unwrap_or("")
                .to_owned();
            measured(
                window,
                cx,
                "ComboBox",
                &widest,
                labelled(&widest, 14., 48.),
                || {
                    let combo = ComboBox::new()?;
                    let items = combo.cast::<winui::bindings::ItemsControl>()?.Items()?;
                    let item = ComboBoxItem::new()?;
                    item.cast::<ContentControl>()?.SetContent(&text(&widest)?)?;
                    items.Append(&item)?;
                    combo.cast::<Selector>()?.SetSelectedIndex(0)?;
                    combo.cast()
                },
            )
        };
        with_width(fitted, self.width)
    }

    fn paint(&mut self, slot: Slot, window: &mut Window, cx: &mut App) {
        let slot = super::snapped(slot, window);
        let handler = self.on_change.take();
        if self.pull_down {
            self.paint_pull_down(&slot, cx, handler);
        } else {
            self.paint_combo(&slot, cx, handler);
        }
    }
}

impl NativePopup {
    fn paint_combo(
        &mut self,
        slot: &Slot,
        cx: &App,
        handler: Option<crate::core::value::NativeDispatch>,
    ) {
        let Some(Combo(live, held, map)) = place(slot, cx, "ComboBox", |events, key| {
            let combo = ComboBox::new()?;
            let held = Held::default();
            let map: Rc<std::cell::RefCell<Vec<usize>>> = Rc::default();
            let (user, events, indices) = (held.clone(), events.clone(), map.clone());
            let changed = combo
                .cast::<Selector>()?
                .SelectionChanged(move |sender, _| {
                    contain("menu.SelectionChanged", || {
                        let Some(row) = sender
                            .as_ref()
                            .and_then(|sender| sender.cast::<Selector>().ok())
                            .and_then(|selector| selector.SelectedIndex().ok())
                        else {
                            return;
                        };
                        let index = usize::try_from(row)
                            .ok()
                            .and_then(|row| indices.borrow().get(row).copied())
                            .map_or(-1, |index| index as isize);
                        if index >= 0 && user.user(index) {
                            user.sent(events.fire(key, &index));
                        }
                    })
                })?;
            let (live, element) = Live::new(combo, vec![changed])?;
            Ok((Combo(live, held, map), element))
        }) else {
            return;
        };
        let shadow = &mut *live.shadow.borrow_mut();
        if changed(&mut shadow.entries, self.entries.clone()) {
            let rows = listed(&self.entries);
            *map.borrow_mut() = rows.iter().map(|(index, ..)| *index).collect();
            held.forget();
            let result = held.quiet(|| -> Result<()> {
                let items = live.x.cast::<winui::bindings::ItemsControl>()?.Items()?;
                items.Clear()?;
                for (_, title, enabled) in &rows {
                    let item = ComboBoxItem::new()?;
                    item.cast::<ContentControl>()?.SetContent(&text(title)?)?;
                    item.cast::<Control>()?.SetIsEnabled(*enabled)?;
                    items.Append(&item)?;
                }
                Ok(())
            });
            report("popup.items", result);
        }
        let wanted = self.selected as isize;
        if held.write(wanted) {
            let row = map
                .borrow()
                .iter()
                .position(|index| *index == self.selected);
            let row = row.map_or(-1, |row| row as i32);
            let result = held.quiet(|| {
                live.x
                    .cast::<Selector>()
                    .and_then(|s| s.SetSelectedIndex(row))
            });
            report("popup.select", result);
        }
        sync_enabled(&live.control, &mut shadow.enabled, self.enabled);
        live.sync_name(self.accessible_label.as_ref(), "");
        slot.on_event(pass::<isize>(), held.acking_dispatch(handler));
    }

    fn paint_pull_down(
        &mut self,
        slot: &Slot,
        cx: &App,
        handler: Option<crate::core::value::NativeDispatch>,
    ) {
        let Some(PullDown(live, held)) = place(slot, cx, "DropDownButton", |_, _| {
            let button = DropDownButton::new()?;
            let (live, element) = Live::new(button, Vec::new())?;
            Ok((PullDown(live, Held::default()), element))
        }) else {
            return;
        };
        let shadow = &mut *live.shadow.borrow_mut();
        if changed(&mut shadow.entries, self.entries.clone()) {
            let events = slot.host.inspect(|surface, _| surface.events().clone());
            let (key, user) = (slot.key, held.clone());
            let result = (|| -> Result<()> {
                live.x
                    .cast::<ContentControl>()?
                    .SetContent(&self.face_content()?)?;
                let flyout = MenuFlyout::new()?;
                let pick: Rc<dyn Fn(usize)> = Rc::new(move |index| {
                    let index = index as isize;
                    user.user(index);
                    user.sent(events.fire(key, &index));
                });
                build_menu(
                    &flyout.Items()?,
                    self.entries.get(1..).unwrap_or(&[]),
                    &Cell::new(1),
                    &pick,
                )?;
                live.x
                    .cast::<winui::bindings::Button>()?
                    .SetFlyout(&flyout.cast::<FlyoutBase>()?)
            })();
            report("pull_down.menu", result);
        }
        sync_enabled(&live.control, &mut shadow.enabled, self.enabled);
        live.sync_name(self.accessible_label.as_ref(), "");
        slot.on_event(pass::<isize>(), held.acking_dispatch(handler));
    }
}

crate::core::element::hosted_element!(NativePopup);

thread_local! {
    static SHOWING: Cell<bool> = const { Cell::new(false) };
}

impl Element for NativeContextMenu {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let mask = window.content_mask().bounds;
        let handler = self
            .on_select
            .take()
            .filter(|_| !self.entries.is_empty() || self.build.is_some());
        if let Some(handler) = handler {
            let build = self.build.take();
            let closed = self.on_close.take();
            let entries = std::mem::take(&mut self.entries);
            let (origin, on_click) = (self.origin, self.on_click);
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                let contextual = event.button == MouseButton::Right
                    || (event.button == MouseButton::Left && on_click);
                if phase != DispatchPhase::Bubble
                    || !contextual
                    || SHOWING.get()
                    || !bounds.contains(&event.position)
                    || !mask.contains(&event.position)
                {
                    return;
                }
                let entries = match &build {
                    Some(build) => build(event.position - bounds.origin, window, cx),
                    None => entries.clone(),
                };
                if entries.is_empty() {
                    return;
                }
                let at = match origin {
                    MenuOrigin::Pointer => event.position,
                    MenuOrigin::ElementTopLeft => bounds.origin,
                };
                show_context_menu(window, cx, at, &entries, handler.clone(), closed.clone());
            });
        }
        self.child.paint(window, cx);
    }
}

impl IntoElement for NativeContextMenu {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

/// Shows `entries` as a `MenuFlyout` at `at`, in window coordinates; the pick and the close reach
/// their handlers a turn later, outside GPUI's borrow.
pub(crate) fn show_context_menu(
    window: &mut Window,
    cx: &mut App,
    at: Point<Pixels>,
    entries: &[MenuEntry],
    picked: SelectHandler,
    closed: Option<CloseHandler>,
) {
    let Some(host) = crate::platform::windows::surface::host(window, cx) else {
        return;
    };
    let shared = host.inspect(|surface, _| surface.shared().clone());
    let async_cx = window.to_async(cx);
    let result = (|| -> Result<()> {
        let flyout = MenuFlyout::new()?;
        let pick_cx = async_cx.clone();
        let pick: Rc<dyn Fn(usize)> = Rc::new(move |index| {
            let picked = picked.clone();
            defer(&pick_cx, move |window, cx| picked(&index, window, cx));
        });
        build_menu(&flyout.Items()?, entries, &Cell::new(0), &pick)?;
        let base: FlyoutBase = flyout.cast()?;
        let anchor = shared.clone();
        let close_cx = async_cx.clone();
        base.Closed(move |_, _| {
            contain("menu.Closed", || {
                SHOWING.set(false);
                anchor.hide_anchor();
                if let Some(closed) = closed.clone() {
                    defer(&close_cx, move |window, cx| closed(window, cx));
                }
            })
        })?
        .into_token();
        SHOWING.set(true);
        shared.show_at(at, &base)
    })();
    if result.is_err() {
        SHOWING.set(false);
    }
    report("context_menu.show", result);
}
