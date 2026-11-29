//! A plain GPUI realization of alerts, toasts and forms, for a platform until it has its own: the
//! alert is GPUI's prompt, the toast and the form are simple layouts in neutral colors.

use std::mem;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyElement, App, ElementId, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement,
    Pixels, PromptButton, PromptLevel, SharedString, StatefulInteractiveElement, Styled, Task,
    Window, div, hsla, prelude::FluentBuilder, px,
};

use crate::controls::alert::{Alert, AlertStyle};
use crate::controls::form::{FormRow, FormSection, NativeForm, RowKind};
use crate::controls::toast::ToastView;
use crate::controls::{native_popup, native_secure_field, native_switch, native_text_field};
use crate::core::motion::{Animation, Motion, animate};
use crate::core::theme::{Appearance, Theme};

pub(crate) fn present_alert(
    alert: Alert,
    window: &mut Window,
    cx: &mut App,
) -> Task<Option<usize>> {
    let level = match alert.style {
        AlertStyle::Informational => PromptLevel::Info,
        AlertStyle::Warning => PromptLevel::Warning,
        AlertStyle::Critical => PromptLevel::Critical,
    };
    let keys = alert.keys();
    let buttons: Vec<PromptButton> = alert
        .resolved_buttons()
        .into_iter()
        .enumerate()
        .map(|(index, (label, _))| {
            if keys.default == Some(index) {
                PromptButton::Ok(label)
            } else if keys.cancel == Some(index) {
                PromptButton::Cancel(label)
            } else {
                PromptButton::Other(label)
            }
        })
        .collect();
    let answer = window.prompt(level, &alert.title, alert.message.as_deref(), &buttons, cx);
    cx.spawn(async move |_| answer.await.ok())
}

pub(crate) fn announce(_: &SharedString, _: &mut Window, _: &mut App) {}

struct Ink {
    fg: Hsla,
    secondary: Hsla,
    card: Hsla,
    line: Hsla,
    hover: Hsla,
    toast: Hsla,
    toast_fg: Hsla,
    destructive: Hsla,
}

fn ink(cx: &App) -> Ink {
    let dark = Theme::global(cx).appearance == Appearance::Dark;
    let (fg, card) = if dark {
        (hsla(0., 0., 1., 1.), hsla(0., 0., 1., 0.08))
    } else {
        (hsla(0., 0., 0., 0.8), hsla(0., 0., 1., 1.))
    };
    Ink {
        fg,
        secondary: fg.opacity(0.55),
        card,
        line: fg.opacity(0.12),
        hover: fg.opacity(0.05),
        toast: hsla(0., 0., 0.18, 0.96),
        toast_fg: hsla(0., 0., 1., 1.),
        destructive: hsla(0.99, 0.75, 0.5, 1.),
    }
}

pub(crate) fn toast(view: ToastView, window: &mut Window, cx: &mut App) -> AnyElement {
    let ink = ink(cx);
    let motion = Motion::native();
    let (opacity, lift) = match view.leaving {
        Some(since) => {
            let mut exit = Animation::new(motion.exit, false);
            exit.started = since;
            (1. - animate(window, &exit), 0.)
        }
        None => {
            let mut enter = Animation::new(motion.standard, false);
            enter.started = view.entered;
            let progress = animate(window, &enter);
            let lift = if view.reduced_motion {
                0.
            } else {
                1. - progress
            };
            (progress.min(1.), lift)
        }
    };
    let on_hover = view.on_hover.clone();
    let on_action = view.on_action.clone();
    let on_close = view.on_close.clone();
    div()
        .id(view.id)
        .mb(px(24.) - px(24.) * lift)
        .opacity(opacity.clamp(0., 1.))
        .flex()
        .items_center()
        .gap(px(12.))
        .px(px(16.))
        .py(px(8.))
        .rounded(px(999.))
        .bg(ink.toast)
        .text_color(ink.toast_fg)
        .text_size(px(14.))
        .on_hover(move |hovered, window, cx| on_hover(*hovered, window, cx))
        .child(view.title)
        .when_some(view.action, |this, label| {
            this.child(
                div()
                    .id("action")
                    .font_weight(FontWeight::SEMIBOLD)
                    .cursor_pointer()
                    .on_click(move |_, window, cx| on_action(window, cx))
                    .child(label),
            )
        })
        .when(view.closable, |this| {
            this.child(
                div()
                    .id("close")
                    .cursor_pointer()
                    .on_click(move |_, window, cx| on_close(window, cx))
                    .child("\u{2715}"),
            )
        })
        .into_any_element()
}

/// `max_width` is the platform's clamp for a page of settings.
pub(crate) fn form(
    form: &mut NativeForm,
    max_width: Pixels,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let ink = Rc::new(ink(cx));
    let sections = mem::take(&mut form.sections);
    div()
        .w_full()
        .flex()
        .justify_center()
        .child(
            div()
                .w_full()
                .max_w(max_width)
                .flex()
                .flex_col()
                .gap(px(24.))
                .p(px(12.))
                .children(
                    sections
                        .into_iter()
                        .map(|section| render_section(section, &ink, window, cx)),
                ),
        )
        .into_any_element()
}

fn render_section(
    mut section: FormSection,
    ink: &Rc<Ink>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let rows = mem::take(&mut section.rows);
    let mut list = Vec::new();
    for row in rows {
        flatten(row, ink, window, cx, &mut list);
    }
    let count = list.len();
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .when(
            section.title.is_some() || section.header_suffix.is_some(),
            |this| {
                this.child(
                    div()
                        .flex()
                        .items_end()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .when_some(section.title, |this, title| {
                                    this.child(div().font_weight(FontWeight::BOLD).child(title))
                                })
                                .when_some(section.description.take(), |this, text| {
                                    this.child(div().text_color(ink.secondary).child(text))
                                }),
                        )
                        .children(section.header_suffix),
                )
            },
        )
        .when_some(section.description, |this, text| {
            this.child(div().text_color(ink.secondary).child(text))
        })
        .when(count > 0, |this| {
            this.child(
                div()
                    .flex()
                    .flex_col()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(ink.line)
                    .bg(ink.card)
                    .overflow_hidden()
                    .children(list.into_iter().enumerate().map(|(i, row)| {
                        div()
                            .when(i > 0, |this| this.border_t_1().border_color(ink.line))
                            .child(row)
                    })),
            )
        })
        .into_any_element()
}

/// An expander's open rows follow it in the same list, inset.
fn flatten(
    row: FormRow,
    ink: &Rc<Ink>,
    window: &mut Window,
    cx: &mut App,
    out: &mut Vec<AnyElement>,
) {
    let FormRow {
        id,
        title,
        subtitle,
        icon: _,
        enabled,
        destructive,
        kind,
    } = row;
    let mut trailing = None;
    let mut activate: Option<Rc<dyn Fn(&mut Window, &mut App)>> = None;
    let mut chevron = None;
    let mut disclosed = Vec::new();
    let mut centered = false;
    match kind {
        RowKind::Plain {
            control,
            on_activate,
        } => {
            trailing = control;
            if let Some(handler) = on_activate {
                activate = Some(Rc::new(move |window, cx| handler(&(), window, cx)));
                chevron = Some("\u{203A}");
            }
        }
        RowKind::Switch { on, on_change } => {
            let flip = on_change.clone();
            activate = Some(Rc::new(move |window, cx| flip(&!on, window, cx)));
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
                    .w(px(220.))
                    .child(
                        field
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
            let state =
                window.use_keyed_state(child_id(&id, "expanded"), cx, |_, _| (expanded, expanded));
            let (open, seen) = *state.read(cx);
            let open = if seen != expanded { expanded } else { open };
            state.update(cx, |state, _| *state = (open, expanded));
            activate = Some(Rc::new(move |window, cx| {
                state.update(cx, |state, _| state.0 = !open);
                if let Some(handler) = &on_expand {
                    handler(&!open, window, cx);
                }
                window.refresh();
            }));
            chevron = Some(if open { "\u{2304}" } else { "\u{203A}" });
            if open {
                disclosed = rows;
            }
        }
        RowKind::Button { on_click } => {
            activate = Some(Rc::new(move |window, cx| on_click(&(), window, cx)));
            centered = true;
        }
    }
    let activate = activate.filter(|_| enabled);
    let title_color = if destructive { ink.destructive } else { ink.fg };
    out.push(
        div()
            .id(id)
            .min_h(px(48.))
            .px(px(12.))
            .py(px(8.))
            .flex()
            .items_center()
            .gap(px(12.))
            .when(!enabled, |this| this.opacity(0.5))
            .when_some(activate, |this, activate| {
                let hover = ink.hover;
                this.cursor_pointer()
                    .hover(move |style| style.bg(hover))
                    .on_click(move |_, window, cx| activate(window, cx))
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .when(centered, |this| this.items_center())
                    .child(div().text_color(title_color).child(title))
                    .when_some(subtitle, |this, subtitle| {
                        this.child(div().text_color(ink.secondary).text_sm().child(subtitle))
                    }),
            )
            .children(trailing)
            .when_some(chevron, |this, chevron| {
                this.child(div().text_color(ink.secondary).child(chevron))
            })
            .into_any_element(),
    );
    for row in disclosed {
        let mut nested = Vec::new();
        flatten(row, ink, window, cx, &mut nested);
        out.extend(
            nested
                .into_iter()
                .map(|row| div().pl(px(24.)).child(row).into_any_element()),
        );
    }
}

fn child_id(row: &ElementId, part: &'static str) -> ElementId {
    ElementId::NamedChild(Arc::new(row.clone()), part.into())
}
