//! macOS: alerts as `NSAlert` sheets, toasts as a HUD capsule on a material, and forms in System
//! Settings' grouped style with AppKit controls.

use std::cell::Cell;
use std::mem;
use std::ptr::{self, NonNull};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use block2::RcBlock;
use futures_channel::oneshot;
use gpui::{
    AnyElement, App, ElementId, FocusHandle, FontWeight, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, Pixels, SharedString, StatefulInteractiveElement, Styled, Task,
    Window, div, prelude::FluentBuilder, px,
};
use objc2::rc::{Retained, Weak};
use objc2::runtime::AnyObject;
use objc2::sel;
use objc2_app_kit::{
    NSAccessibilityAnnouncementKey, NSAccessibilityAnnouncementRequestedNotification,
    NSAccessibilityPostNotificationWithUserInfo, NSAccessibilityPriorityKey,
    NSAccessibilityPriorityLevel, NSAlert, NSAlertFirstButtonReturn, NSAlertStyle, NSEvent,
    NSEventMask, NSEventModifierFlags, NSModalResponse, NSModalResponseCancel, NSWindow,
};
use objc2_foundation::{MainThreadMarker, NSDictionary, NSNumber, NSObjectProtocol, NSString};

use crate::controls::alert::{Alert, AlertRole, AlertStyle};
use crate::controls::form::{Disclosure, FormRow, FormSection, NativeForm, RowHandler, RowKind};
use crate::controls::toast::ToastView;
use crate::controls::{
    ButtonBezel, MenuEntry, native_button, native_context_menu, native_label, native_popup,
    native_secure_field, native_switch, native_text_field,
};
use crate::core::a11y;
use crate::core::alert::return_button;
use crate::core::element::ComposedElement;
use crate::core::motion::{Animation, Curve, Easing, Motion, Spring, animate};
use crate::core::theme::SystemColor;
use crate::core::value::{ControlSize, Layer};
use crate::platform::macos::appkit::gpui_window;
use crate::platform::macos::host::defer;
use crate::platform::macos::materials::{Blending, Material, material};
use crate::platform::macos::root::native_opacity;
use crate::platform::macos::system::tokens::{
    SymbolColor, sf_symbol_colored, small_system_font_size, system_color, system_font,
    system_font_size,
};
use crate::platform::macos::system::wording::worded;

pub(crate) fn present_alert(
    alert: Alert,
    window: &mut Window,
    cx: &mut App,
) -> Task<Option<usize>> {
    let Some(mtm) = MainThreadMarker::new() else {
        return Task::ready(None);
    };
    let buttons = alert.resolved_buttons();
    let keys = alert.keys();
    let panel = NSAlert::new(mtm);
    panel.setMessageText(&worded(&alert.title));
    if let Some(message) = &alert.message {
        panel.setInformativeText(&worded(message));
    }
    panel.setAlertStyle(match alert.style {
        AlertStyle::Informational => NSAlertStyle::Informational,
        AlertStyle::Warning => NSAlertStyle::Warning,
        AlertStyle::Critical => NSAlertStyle::Critical,
    });
    let roles: Vec<AlertRole> = buttons.iter().map(|(_, role)| *role).collect();
    let on_return = return_button(&roles);
    // A button holds one key: Escape needs a monitor when none holds it.
    let escape_held = keys.cancel.is_some() && keys.cancel != on_return;
    for (index, (label, role)) in buttons.iter().enumerate() {
        let button = panel.addButtonWithTitle(&worded(label));
        // AppKit gives the first button Return and one titled Cancel Escape; the roles decide.
        let key = if on_return == Some(index) {
            "\r"
        } else if escape_held && keys.cancel == Some(index) {
            "\u{1b}"
        } else {
            ""
        };
        button.setKeyEquivalent(&NSString::from_str(key));
        if *role == AlertRole::Destructive
            && button.respondsToSelector(sel!(setHasDestructiveAction:))
        {
            button.setHasDestructiveAction(true);
        }
    }

    let (sender, answer) = oneshot::channel();
    let sender = Cell::new(Some(sender));
    let async_cx = window.to_async(cx);
    let count = buttons.len();
    let retained = panel.clone();
    let monitor = Rc::new(Cell::new(None::<Retained<AnyObject>>));
    let completion = RcBlock::new({
        let monitor = monitor.clone();
        move |response: NSModalResponse| {
            // The alert lives as long as its sheet: this block is released when the sheet ends.
            let _ = &retained;
            if let Some(monitor) = monitor.take() {
                // SAFETY: the monitor AppKit returned for this sheet, removed once.
                unsafe { NSEvent::removeMonitor(&monitor) };
            }
            let index = response
                .checked_sub(NSAlertFirstButtonReturn)
                .and_then(|index| usize::try_from(index).ok())
                .filter(|index| *index < count);
            if let Some(sender) = sender.take() {
                defer(&async_cx, move |_, _| {
                    let _ = sender.send(index);
                });
            }
        }
    });
    let parent = gpui_window(window);
    panel.beginSheetModalForWindow_completionHandler(&parent, Some(&completion));
    if !escape_held {
        let response = keys.cancel.map_or(NSModalResponseCancel, |cancel| {
            NSAlertFirstButtonReturn + cancel as NSModalResponse
        });
        monitor.set(on_escape(&parent, &panel.window(), response));
    }
    cx.spawn(async move |_| answer.await.ok().flatten())
}

/// Escape ends the sheet with `response` when no button holds it: as `Cancel` when that button
/// holds Return, and as a dismissal when the alert has none.
fn on_escape(
    parent: &NSWindow,
    sheet: &NSWindow,
    response: NSModalResponse,
) -> Option<Retained<AnyObject>> {
    let (parent, sheet) = (Weak::new(parent), Weak::new(sheet));
    let block = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
        // SAFETY: AppKit hands the handler a live event for the length of the call.
        let key = unsafe { event.as_ref() };
        let modified = key.modifierFlags().intersects(
            NSEventModifierFlags::Command
                | NSEventModifierFlags::Control
                | NSEventModifierFlags::Option,
        );
        let (Some(parent), Some(sheet)) = (parent.load(), sheet.load()) else {
            return event.as_ptr();
        };
        if key.keyCode() != ESCAPE_KEY_CODE
            || modified
            || key.windowNumber() != sheet.windowNumber()
        {
            return event.as_ptr();
        }
        parent.endSheet_returnCode(&sheet, response);
        ptr::null_mut()
    });
    // SAFETY: the handler returns the event it was given or null, as AppKit requires.
    unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &block) }
}

/// `kVK_Escape`.
const ESCAPE_KEY_CODE: u16 = 0x35;

pub(crate) fn announce(text: &SharedString, window: &mut Window, _: &mut App) {
    let element = gpui_window(window);
    let message = NSString::from_str(text);
    let priority = NSNumber::new_isize(NSAccessibilityPriorityLevel::High.0);
    // SAFETY: AppKit's constant keys, initialised before any code runs.
    let keys = unsafe { [NSAccessibilityAnnouncementKey, NSAccessibilityPriorityKey] };
    let values: [&AnyObject; 2] = [&message, &priority];
    let info = NSDictionary::from_slices(&keys, &values);
    // SAFETY: the element is a live window and the user info has the documented keys and types.
    unsafe {
        NSAccessibilityPostNotificationWithUserInfo(
            &element,
            NSAccessibilityAnnouncementRequestedNotification,
            Some(&info),
        );
    }
}

/// SwiftUI's default `.spring()`: settles in about half a second with a hint of overshoot.
const SYSTEM_SPRING: Easing = Easing::Spring(Spring::new(0.55, 0.825));
const REDUCED_FADE: Easing = Easing::Curve(Curve::LINEAR, Duration::from_millis(200));
const TOAST_HEIGHT: f32 = 36.;
const TOAST_MARGIN: f32 = 20.;
const TOAST_TRAVEL: f32 = 48.;

pub(crate) fn toast(view: ToastView, window: &mut Window, _: &mut App) -> AnyElement {
    let (opacity, lowered) = match view.leaving {
        Some(started) => {
            let exit = Animation {
                easing: Motion::APPLE.exit,
                started,
                reduced: false,
            };
            let progress = animate(window, &exit);
            let sink = if view.reduced_motion { 0. } else { 8. };
            (1. - progress, sink * progress)
        }
        None => {
            let easing = if view.reduced_motion {
                REDUCED_FADE
            } else {
                SYSTEM_SPRING
            };
            let enter = Animation {
                easing,
                started: view.entered,
                reduced: false,
            };
            let progress = animate(window, &enter);
            let travel = if view.reduced_motion {
                0.
            } else {
                TOAST_TRAVEL * (1. - progress)
            };
            ((progress * 1.5).min(1.), travel)
        }
    };

    let ToastView {
        id,
        title,
        action,
        closable,
        on_action,
        on_close,
        on_hover,
        ..
    } = view;
    let trailing = if action.is_some() || closable {
        6.
    } else {
        16.
    };
    let capsule = material("hud", Material::Popover)
        .blending(Blending::WithinWindow)
        .layer(Layer::Above)
        .corner_radius(px(TOAST_HEIGHT / 2.))
        .h(px(TOAST_HEIGHT))
        .flex()
        .items_center()
        .gap(px(10.))
        .pl(px(16.))
        .pr(px(trailing))
        .child(
            native_label("title", &title)
                .font_size(px(13.))
                .weight(FontWeight::SEMIBOLD),
        )
        .when_some(action, |this, label| {
            this.child(
                native_button("action", label.to_string())
                    .control_size(ControlSize::Small)
                    .on_click(move |_, window, cx| on_action(window, cx)),
            )
        })
        .when(closable, |this| {
            this.child(
                native_button("close", "Close")
                    .symbol("xmark")
                    .bezel_style(ButtonBezel::AccessoryBar)
                    .border_on_hover(true)
                    .control_size(ControlSize::Small)
                    .on_click(move |_, window, cx| on_close(window, cx)),
            )
        });
    native_opacity(
        opacity.clamp(0., 1.),
        div()
            .id(id)
            .mb(px(TOAST_MARGIN - lowered))
            .max_w(px(560.))
            .rounded(px(TOAST_HEIGHT / 2.))
            .shadow_md()
            .on_hover(move |hovered, window, cx| on_hover(*hovered, window, cx))
            .child(capsule),
    )
    .into_any_element()
}

const FORM_WIDTH: f32 = 640.;
const CARD_RADIUS: f32 = 10.;
const ROW_INSET: f32 = 10.;
const ICON_BOX: f32 = 20.;
const ICON_GAP: f32 = 8.;
const NEST_INSET: f32 = 20.;

impl ComposedElement for NativeForm {
    fn render(&mut self, window: &mut Window, cx: &mut App) -> AnyElement {
        let sections = mem::take(&mut self.sections);
        let hairline = px(1. / window.scale_factor().max(1.));
        div()
            .w_full()
            .flex()
            .justify_center()
            .font(system_font(FontWeight::NORMAL))
            .text_size(system_font_size())
            .text_color(system_color(SystemColor::Label))
            .child(
                div()
                    .w_full()
                    .max_w(px(FORM_WIDTH))
                    .flex()
                    .flex_col()
                    .gap(px(20.))
                    .p(px(20.))
                    .children(
                        sections
                            .into_iter()
                            .map(|section| render_section(section, hairline, window, cx)),
                    ),
            )
            .into_any_element()
    }
}

fn render_section(
    mut section: FormSection,
    hairline: Pixels,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let mut rows = Vec::new();
    for row in mem::take(&mut section.rows) {
        flatten(row, 0, window, cx, &mut rows);
    }
    let header = (section.title.is_some() || section.header_suffix.is_some()).then(|| {
        div()
            .flex()
            .items_end()
            .gap(px(8.))
            .px(px(ROW_INSET))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .font_weight(FontWeight::SEMIBOLD)
                    .children(section.title.take()),
            )
            .children(section.header_suffix.take())
    });
    let card = (!rows.is_empty()).then(|| {
        div()
            .flex()
            .flex_col()
            .rounded(px(CARD_RADIUS))
            .bg(system_color(SystemColor::QuinarySystemFill))
            .border(hairline)
            .border_color(system_color(SystemColor::Separator))
            .overflow_hidden()
            .children(rows.into_iter().enumerate().map(|(i, row)| {
                div().relative().child(row.element).when(i > 0, |this| {
                    this.child(
                        div()
                            .absolute()
                            .top_0()
                            .left(px(row.separator_inset))
                            .right_0()
                            .h(hairline)
                            .bg(system_color(SystemColor::Separator)),
                    )
                })
            }))
    });
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .children(header)
        .children(card)
        .when_some(section.description, |this, text| {
            this.child(
                div()
                    .px(px(ROW_INSET))
                    .text_size(small_system_font_size())
                    .text_color(system_color(SystemColor::SecondaryLabel))
                    .child(text),
            )
        })
        .into_any_element()
}

struct Line {
    element: AnyElement,
    /// Where the separator above this row starts: under the title, past any icon.
    separator_inset: f32,
}

type Activate = Rc<dyn Fn(&mut Window, &mut App)>;

/// An expander's open rows follow it in the same card, inset.
fn flatten(row: FormRow, depth: usize, window: &mut Window, cx: &mut App, out: &mut Vec<Line>) {
    let FormRow {
        id,
        title,
        subtitle,
        icon,
        enabled,
        destructive: _,
        kind,
    } = row;
    let inset = ROW_INSET + NEST_INSET * depth as f32;
    let mut trailing: Option<AnyElement> = None;
    let mut activate: Option<Activate> = None;
    let mut chevron = None;
    let mut menu: Option<(Vec<MenuEntry>, RowHandler<usize>)> = None;
    let mut disclosed = Vec::new();
    let mut labelled = true;
    match kind {
        RowKind::Plain {
            control,
            on_activate,
        } => {
            trailing = control;
            if let Some(handler) = on_activate {
                activate = Some(Rc::new(move |window, cx| handler(&(), window, cx)));
                chevron = Some("chevron.right");
            }
        }
        RowKind::Switch { on, on_change } => {
            let flip = on_change.clone();
            activate = Some(Rc::new(move |window, cx| flip(&!on, window, cx)));
            trailing = Some(
                native_switch("switch", on)
                    .control_size(ControlSize::Mini)
                    .enabled(enabled)
                    .on_change(move |on, window, cx| on_change(on, window, cx))
                    .into_any_element(),
            );
        }
        RowKind::Popup {
            items,
            selected,
            on_change,
        } => {
            menu = Some((
                items
                    .iter()
                    .enumerate()
                    .map(|(index, item)| {
                        MenuEntry::item(item.to_string()).checked(index == selected)
                    })
                    .collect(),
                on_change.clone(),
            ));
            trailing = Some(
                native_popup("popup", selected)
                    .items(items.iter().map(|item| item.to_string()))
                    .enabled(enabled)
                    .on_change(move |index, window, cx| on_change(index, window, cx))
                    .into_any_element(),
            );
        }
        RowKind::Entry {
            text,
            secure,
            on_change,
        } => {
            let field = if secure {
                native_secure_field("field", &text)
            } else {
                native_text_field("field", &text)
            };
            trailing = Some(
                div()
                    .w(px(240.))
                    .child(
                        field
                            .placeholder(title.clone())
                            .stretch()
                            .enabled(enabled)
                            .on_change(move |text, window, cx| on_change(text, window, cx)),
                    )
                    .into_any_element(),
            );
        }
        RowKind::Expander {
            rows,
            expanded,
            on_expand,
        } => {
            let disclosure = Disclosure::of(&id, expanded, window, cx);
            chevron = Some(if disclosure.open {
                "chevron.down"
            } else {
                "chevron.right"
            });
            if disclosure.open {
                disclosed = rows;
            }
            activate = Some(Rc::new(move |window, cx| {
                let open = disclosure.toggle(cx);
                if let Some(handler) = &on_expand {
                    handler(&open, window, cx);
                }
                window.refresh();
            }));
        }
        RowKind::Button { on_click } => {
            labelled = false;
            trailing = Some(
                native_button("button", title.to_string())
                    .enabled(enabled)
                    .on_click(move |value, window, cx| on_click(value, window, cx))
                    .into_any_element(),
            );
        }
    }
    let activate = activate.filter(|_| enabled);
    let trailing = trailing.map(|control| {
        if labelled {
            a11y::labelled(title.clone(), control).into_any_element()
        } else {
            control
        }
    });
    let icon = icon.and_then(|name| {
        sf_symbol_colored(
            &name,
            px(15.),
            FontWeight::NORMAL,
            &SymbolColor::Hierarchical(SystemColor::ControlAccent),
        )
    });
    let separator_inset = inset
        + if icon.is_some() {
            ICON_BOX + ICON_GAP
        } else {
            0.
        };
    let title_color = if enabled {
        SystemColor::Label
    } else {
        SystemColor::DisabledControlText
    };
    let focus = activate.as_ref().map(|_| row_focus(&id, window, cx));
    let label = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .when(labelled, |this| {
            this.child(div().text_color(system_color(title_color)).child(title))
        })
        .when_some(subtitle, |this, subtitle| {
            this.child(
                div()
                    .text_size(small_system_font_size())
                    .text_color(system_color(SystemColor::SecondaryLabel))
                    .child(subtitle),
            )
        });
    let element = div()
        .id(id.clone())
        .min_h(px(40.))
        .pl(px(inset))
        .pr(px(ROW_INSET))
        .py(px(6.))
        .flex()
        .items_center()
        .gap(px(ICON_GAP))
        .border_2()
        .border_color(gpui::transparent_black())
        .rounded(px(CARD_RADIUS - 2.))
        .when_some(icon, |this, icon| {
            this.child(
                div()
                    .size(px(ICON_BOX))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon.img()),
            )
        })
        .child(label)
        .children(trailing)
        .when_some(chevron, |this, chevron| {
            this.children(
                sf_symbol_colored(
                    chevron,
                    px(11.),
                    FontWeight::SEMIBOLD,
                    &SymbolColor::Hierarchical(SystemColor::TertiaryLabel),
                )
                .map(|symbol| symbol.img()),
            )
        })
        .when_some(focus.zip(activate), |this, (focus, activate)| {
            let on_key = activate.clone();
            this.track_focus(&focus)
                .focus_visible(|style| {
                    style.border_color(system_color(SystemColor::KeyboardFocusIndicator))
                })
                .active(|style| style.bg(system_color(SystemColor::QuaternarySystemFill)))
                .on_click(move |_, window, cx| activate(window, cx))
                .on_key_down(move |event: &KeyDownEvent, window, cx| {
                    let key = event.keystroke.key.as_str();
                    if (key == "space" || key == "enter") && !event.keystroke.modifiers.modified() {
                        cx.stop_propagation();
                        on_key(window, cx);
                    }
                })
        })
        .into_any_element();
    let element = match menu.filter(|_| enabled) {
        Some((entries, on_change)) => {
            native_context_menu(ElementId::NamedChild(Arc::new(id), "menu".into()), element)
                .opens_on_click()
                .entries(entries)
                .on_select(move |index, window, cx| on_change(index, window, cx))
                .into_any_element()
        }
        None => element,
    };
    out.push(Line {
        element,
        separator_inset,
    });
    for row in disclosed {
        flatten(row, depth + 1, window, cx, out);
    }
}

fn row_focus(row: &ElementId, window: &mut Window, cx: &mut App) -> FocusHandle {
    let key = ElementId::NamedChild(Arc::new(row.clone()), "focus".into());
    window
        .use_keyed_state(key, cx, |_, cx| cx.focus_handle().tab_stop(true))
        .read(cx)
        .clone()
}
