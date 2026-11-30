//! iOS: alerts as `UIAlertController`, toasts as a GPUI capsule, and forms in Settings'
//! inset-grouped style with UIKit controls.
//!
//! Phase one: alerts and announcements are complete; the toast and the form are minimal and
//! follow the shared layer's bottom placement.

use std::cell::Cell;
use std::mem;
use std::ptr::NonNull;
use std::rc::Rc;
use std::time::Duration;

use block2::RcBlock;
use futures_channel::oneshot;
use gpui::{
    AnyElement, App, FontWeight, InteractiveElement, IntoElement, ParentElement, Pixels,
    SharedString, StatefulInteractiveElement, Styled, Task, Window, div, prelude::FluentBuilder,
    px,
};
use objc2::rc::Retained;
use objc2_foundation::{MainThreadMarker, NSString};
use objc2_ui_kit::{
    UIAccessibilityAnnouncementNotification, UIAccessibilityPostNotification, UIAlertAction,
    UIAlertActionStyle, UIAlertController, UIAlertControllerStyle, UIViewController,
};

use crate::controls::alert::{Alert, AlertRole};
use crate::controls::form::{Disclosure, FormRow, FormSection, NativeForm, RowHandler, RowKind};
use crate::controls::toast::ToastView;
use crate::controls::{
    ButtonBezel, native_button, native_popup, native_secure_field, native_switch, native_symbol,
    native_text_field,
};
use crate::core::a11y;
use crate::core::alert::{AlertKeys, chosen};
use crate::core::element::ComposedElement;
use crate::core::motion::{Animation, Curve, Easing, Motion, Spring, animate};
use crate::core::theme::{SystemColor, Theme};
use crate::platform::ios::host::defer;
use crate::platform::ios::root::native_opacity;
use crate::platform::ios::system::tokens::system_color;
use crate::platform::ios::uikit::{gpui_view, guarded};

fn presenter(window: &Window) -> Option<Retained<UIViewController>> {
    let mut top = gpui_view(window).window()?.rootViewController()?;
    while let Some(presented) = top.presentedViewController() {
        top = presented;
    }
    Some(top)
}

pub(crate) fn present_alert(
    alert: Alert,
    window: &mut Window,
    cx: &mut App,
) -> Task<Option<usize>> {
    let Some(mtm) = MainThreadMarker::new() else {
        return Task::ready(None);
    };
    let Some(presenter) = presenter(window) else {
        return Task::ready(None);
    };
    let buttons = alert.resolved_buttons();
    let keys = AlertKeys::of(buttons.iter().map(|(_, role)| *role));
    let controller = UIAlertController::alertControllerWithTitle_message_preferredStyle(
        Some(&NSString::from_str(&alert.title)),
        alert.message.as_deref().map(NSString::from_str).as_deref(),
        UIAlertControllerStyle::Alert,
        mtm,
    );
    let (sender, answer) = oneshot::channel();
    let sender = Rc::new(Cell::new(Some(sender)));
    let async_cx = window.to_async(cx);
    let count = buttons.len();
    for (index, (label, role)) in buttons.iter().enumerate() {
        // UIKit allows one cancel action and raises on a second: only the first takes the style.
        let style = match role {
            AlertRole::Cancel if keys.cancel == Some(index) => UIAlertActionStyle::Cancel,
            AlertRole::Destructive => UIAlertActionStyle::Destructive,
            _ => UIAlertActionStyle::Default,
        };
        let sender = sender.clone();
        let async_cx = async_cx.clone();
        let handler = RcBlock::new(move |_: NonNull<UIAlertAction>| {
            guarded(
                || (),
                || {
                    if let Some(sender) = sender.take() {
                        defer(&async_cx, move |_, _| {
                            let _ = sender.send(chosen(Some(index), count));
                        });
                    }
                },
            )
        });
        let action = UIAlertAction::actionWithTitle_style_handler(
            Some(&NSString::from_str(label)),
            style,
            Some(&handler),
            mtm,
        );
        controller.addAction(&action);
        // The preferred action is bold and takes Return on a hardware keyboard.
        if keys.default == Some(index) && *role != AlertRole::Destructive {
            controller.setPreferredAction(Some(&action));
        }
    }
    presenter.presentViewController_animated_completion(&controller, true, None);
    cx.spawn(async move |_| answer.await.ok().flatten())
}

pub(crate) fn announce(text: &SharedString, _: &mut Window, _: &mut App) {
    let message = NSString::from_str(text);
    // SAFETY: UIKit's constant notification, posted with the string it documents.
    unsafe {
        UIAccessibilityPostNotification(UIAccessibilityAnnouncementNotification, Some(&message));
    }
}

/// SwiftUI's default `.spring()`: settles in about half a second with a hint of overshoot.
const SYSTEM_SPRING: Easing = Easing::Spring(Spring::new(0.55, 0.825));
const REDUCED_FADE: Easing = Easing::Curve(Curve::LINEAR, Duration::from_millis(200));
const TOAST_HEIGHT: f32 = 48.;
const TOAST_MARGIN: f32 = 24.;
const TOAST_TRAVEL: f32 = 48.;

pub(crate) fn toast(view: ToastView, window: &mut Window, cx: &mut App) -> AnyElement {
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
        ..
    } = view;
    let font_size = Theme::global(cx).font_size;
    let capsule = div()
        .h(px(TOAST_HEIGHT))
        .flex()
        .items_center()
        .gap(px(8.))
        .pl(px(20.))
        .pr(px(if action.is_some() || closable {
            8.
        } else {
            20.
        }))
        .rounded(px(TOAST_HEIGHT / 2.))
        .bg(system_color(SystemColor::ControlBackground))
        .shadow_lg()
        .text_size(font_size * (15. / 17.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(system_color(SystemColor::Label))
        .child(title)
        .when_some(action, |this, label| {
            this.child(
                native_button("action", label.to_string())
                    .bezel_style(ButtonBezel::Toolbar)
                    .on_click(move |_, window, cx| on_action(window, cx)),
            )
        })
        .when(closable, |this| {
            this.child(
                native_button("close", "Close")
                    .symbol("xmark")
                    .bezel_style(ButtonBezel::Toolbar)
                    .on_click(move |_, window, cx| on_close(window, cx)),
            )
        });
    native_opacity(
        opacity.clamp(0., 1.),
        div()
            .id(id)
            .mb(px(TOAST_MARGIN - lowered))
            .mx(px(16.))
            .child(capsule),
    )
    .into_any_element()
}

const FORM_WIDTH: f32 = 600.;
const MARGIN: f32 = 16.;
const CARD_RADIUS: f32 = 10.;
const ROW_INSET: f32 = 16.;
const ROW_HEIGHT: f32 = 44.;
const ICON_BOX: f32 = 29.;
const ICON_GAP: f32 = 12.;
const NEST_INSET: f32 = 16.;

/// Point sizes at the default text size, scaled with the body size Dynamic Type sets.
fn scaled(points: f32, body: Pixels) -> Pixels {
    body * (points / 17.)
}

impl ComposedElement for NativeForm {
    fn render(&mut self, window: &mut Window, cx: &mut App) -> AnyElement {
        let sections = mem::take(&mut self.sections);
        let hairline = px(1. / window.scale_factor().max(1.));
        let body = Theme::global(cx).font_size;
        div()
            .w_full()
            .flex()
            .justify_center()
            .text_size(body)
            .text_color(system_color(SystemColor::Label))
            .child(
                div()
                    .w_full()
                    .max_w(px(FORM_WIDTH))
                    .flex()
                    .flex_col()
                    .gap(px(24.))
                    .px(px(MARGIN))
                    .py(px(16.))
                    .children(
                        sections
                            .into_iter()
                            .map(|section| render_section(section, hairline, body, window, cx)),
                    ),
            )
            .into_any_element()
    }
}

fn render_section(
    mut section: FormSection,
    hairline: Pixels,
    body: Pixels,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let mut rows = Vec::new();
    for row in mem::take(&mut section.rows) {
        flatten(row, 0, body, window, cx, &mut rows);
    }
    let small = scaled(13., body);
    let header = (section.title.is_some() || section.header_suffix.is_some()).then(|| {
        div()
            .flex()
            .items_end()
            .gap(px(8.))
            .px(px(ROW_INSET))
            .text_size(small)
            .text_color(system_color(SystemColor::SecondaryLabel))
            .child(div().flex_1().min_w_0().children(section.title.take()))
            .children(section.header_suffix.take())
    });
    let card = (!rows.is_empty()).then(|| {
        div()
            .flex()
            .flex_col()
            .rounded(px(CARD_RADIUS))
            .bg(system_color(SystemColor::ControlBackground))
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
        .gap(px(7.))
        .children(header)
        .children(card)
        .when_some(section.description, |this, text| {
            this.child(
                div()
                    .px(px(ROW_INSET))
                    .text_size(small)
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

fn flatten(
    row: FormRow,
    depth: usize,
    body: Pixels,
    window: &mut Window,
    cx: &mut App,
    out: &mut Vec<Line>,
) {
    let FormRow {
        id,
        title,
        subtitle,
        icon,
        enabled,
        destructive,
        kind,
    } = row;
    let inset = ROW_INSET + NEST_INSET * depth as f32;
    let mut trailing: Option<AnyElement> = None;
    let mut activate: Option<Activate> = None;
    let mut chevron = None;
    let mut disclosed = Vec::new();
    let mut labelled = true;
    let mut button_row: Option<RowHandler<()>> = None;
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
            trailing = Some(
                native_switch("switch", on)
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
                    .flex_1()
                    .min_w(px(120.))
                    .child(
                        field
                            .placeholder(title.clone())
                            .borderless()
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
            button_row = Some(on_click);
        }
    }
    let trailing = trailing.map(|control| {
        if labelled {
            a11y::labelled(title.clone(), control).into_any_element()
        } else {
            control
        }
    });
    let separator_inset = inset
        + if icon.is_some() {
            ICON_BOX + ICON_GAP
        } else {
            0.
        };
    let title_color = match (enabled, destructive || button_row.is_some()) {
        (false, _) => SystemColor::TertiaryLabel,
        (true, true) if destructive => SystemColor::SystemRed,
        (true, true) => SystemColor::ControlAccent,
        (true, false) => SystemColor::Label,
    };
    if let Some(on_click) = button_row.filter(|_| enabled) {
        activate = Some(Rc::new(move |window, cx| on_click(&(), window, cx)));
    }
    let activate = activate.filter(|_| enabled);
    let label = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .py(px(11.))
        .child(div().text_color(system_color(title_color)).child(title))
        .when_some(subtitle, |this, subtitle| {
            this.child(
                div()
                    .text_size(scaled(13., body))
                    .text_color(system_color(SystemColor::SecondaryLabel))
                    .child(subtitle),
            )
        });
    let element = div()
        .id(id)
        .min_h(px(ROW_HEIGHT))
        .pl(px(inset))
        .pr(px(ROW_INSET))
        .flex()
        .items_center()
        .gap(px(ICON_GAP))
        .when_some(icon, |this, name| {
            this.child(
                div()
                    .size(px(ICON_BOX))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        native_symbol("icon", &name, 17., FontWeight::NORMAL)
                            .tint(SystemColor::ControlAccent),
                    ),
            )
        })
        .child(label)
        .children(trailing)
        .when_some(chevron, |this, chevron| {
            this.child(
                native_symbol("chevron", chevron, 13., FontWeight::SEMIBOLD)
                    .tint(SystemColor::TertiaryLabel),
            )
        })
        .when_some(activate, |this, activate| {
            this.active(|style| style.bg(system_color(SystemColor::SystemFill)))
                .on_click(move |_, window, cx| activate(window, cx))
        })
        .into_any_element();
    out.push(Line {
        element,
        separator_inset,
    });
    for row in disclosed {
        flatten(row, depth + 1, body, window, cx, out);
    }
}
