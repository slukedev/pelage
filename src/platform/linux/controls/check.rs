//! `GtkCheckButton`, as a check box (with its mixed state) and as a radio.

use gpui::{
    AnyElement, App, Hsla, InteractiveElement, IntoElement, ParentElement, Role, SharedString,
    StatefulInteractiveElement, Styled, Toggled, Window, div, prelude::FluentBuilder, px,
};

use super::{Disabled, Focus, font_scale, keyed, shape, text_base};
use crate::controls::{NativeCheckbox, NativeRadio};
use crate::core::a11y::titled_name;
use crate::core::element::{ComposedElement, composed_element};
use crate::core::value::{CheckState, ControlSize, NativeHandler, NativeValue};
use crate::platform::linux::controls::FocusStop;
use crate::platform::linux::glyph::Glyph;
use crate::platform::linux::style::{Palette, palette};
use crate::platform::linux::tokens::adwaita::metrics as m;

/// GTK's click cycle: a mixed box becomes checked, otherwise it toggles.
pub(crate) fn next_state(state: CheckState) -> CheckState {
    match state {
        CheckState::On => CheckState::Off,
        CheckState::Off | CheckState::Mixed => CheckState::On,
    }
}

fn native_state(state: CheckState) -> i64 {
    match state {
        CheckState::Mixed => -1,
        CheckState::Off => 0,
        CheckState::On => 1,
    }
}

struct Indicator {
    state: CheckState,
    radio: bool,
    enabled: bool,
    side: f32,
}

/// The 20 px indicator: a 2 px trough ring when off, an accent fill with its mark when on.
fn indicator(indicator: Indicator, group: &'static str, p: &Palette) -> AnyElement {
    let Indicator {
        state,
        radio,
        enabled,
        side,
    } = indicator;
    let scale = side / m::CHECK_SIZE;
    let radius = if radio {
        px(side / 2.)
    } else {
        p.radius.check * scale
    };
    let on = state != CheckState::Off;
    let a = &p.alpha;
    let mut base = div()
        .id("indicator")
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(side))
        .rounded(radius);
    if let Some(breeze) = p.breeze.as_ref().filter(|_| !on) {
        base = base
            .bg(p.view_bg)
            .border_1()
            .border_color(super::button::blend(breeze.face, p.fg(0.6)))
            .when(enabled, |this| {
                this.group_hover(group, |s| s.border_color(p.accent_bg))
            });
    } else if on {
        let hover = super::button::blend(p.accent_bg, p.accent_fg.opacity(0.1));
        let active = super::button::blend(p.accent_bg, gpui::black().opacity(0.2));
        base = base.bg(p.accent_bg).when(enabled, |this| {
            this.group_hover(group, move |s| s.bg(hover))
                .group_active(group, move |s| s.bg(active))
        });
    } else {
        let ring = p.fg(a.trough);
        let hover = if p.high_contrast {
            p.fg(0.6)
        } else {
            p.fg(a.trough_hover)
        };
        let active = p.fg(a.trough_active);
        base = base
            .border(px(m::CHECK_RING_WIDTH * scale))
            .border_color(ring)
            .when(enabled, |this| {
                this.group_hover(group, move |s| s.border_color(hover))
                    .group_active(group, move |s| s.bg(active).border_color(active))
            });
    }
    let mark_color: Hsla = p.accent_fg;
    let mark = match (state, radio) {
        (CheckState::Off, _) => None,
        (CheckState::Mixed, _) => Some(shape(Glyph::Dash, px(m::CHECK_ICON * scale), mark_color)),
        (CheckState::On, true) => Some(
            div()
                .size(px(m::RADIO_DOT_RADIUS * 2. * scale))
                .rounded_full()
                .bg(mark_color)
                .into_any_element(),
        ),
        (CheckState::On, false) => Some(shape(Glyph::Check, px(m::CHECK_ICON * scale), mark_color)),
    };
    base.children(mark).into_any_element()
}

struct Parts<'a> {
    id: &'a gpui::ElementId,
    title: &'a str,
    name: Option<SharedString>,
    state: CheckState,
    radio: bool,
    enabled: bool,
    size: ControlSize,
    on_change: Option<NativeHandler>,
    value: fn(CheckState) -> NativeValue,
}

fn render(parts: Parts<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
    let p = palette();
    let focus = keyed(window, cx, Focus::new);
    let focus = focus.read(cx);
    let group = if parts.radio { "ng-radio" } else { "ng-check" };
    let scale = font_scale(parts.size);
    let has_title = !parts.title.is_empty();
    let pad = px(if has_title {
        m::CHECKBUTTON_TEXT_PADDING
    } else {
        m::CHECKBUTTON_PADDING
    });
    let ring = focus.ring(window, &p, px(m::CHECKBUTTON_RADIUS), m::FOCUS_OFFSET_INSET);
    let enabled = parts.enabled;
    let state = parts.state;
    let handler = parts.on_change.filter(|_| enabled);
    let value = parts.value;
    let toggled = match state {
        CheckState::On => Toggled::True,
        CheckState::Off => Toggled::False,
        CheckState::Mixed => Toggled::Mixed,
    };

    text_base(div(), &p)
        .id(parts.id.clone())
        .group(group)
        .role(if parts.radio {
            Role::RadioButton
        } else {
            Role::CheckBox
        })
        .aria_toggled(toggled)
        .aria_label(parts.name.unwrap_or_else(|| parts.title.to_owned().into()))
        .focus_stop(&focus.handle, enabled)
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(m::CHECKBUTTON_SPACING))
        .p(pad)
        .rounded(px(m::CHECKBUTTON_RADIUS))
        .text_size(p.font_size * scale)
        .text_color(p.fg)
        .when_some(handler, |this, handler| {
            this.on_click(move |_, window, cx| {
                cx.stop_propagation();
                handler(value(next_state(state)), window, cx)
            })
        })
        .disabled_look(enabled, &p)
        .child(indicator(
            Indicator {
                state,
                radio: parts.radio,
                enabled,
                side: m::CHECK_SIZE * scale.max(0.8),
            },
            group,
            &p,
        ))
        .when(has_title, |this| {
            this.child(div().min_w_0().truncate().child(parts.title.to_owned()))
        })
        .children(ring)
        .into_any_element()
}

impl ComposedElement for NativeCheckbox {
    fn render(&mut self, window: &mut Window, cx: &mut App) -> AnyElement {
        let state = if self.state == CheckState::Mixed && !self.allows_mixed {
            CheckState::On
        } else {
            self.state
        };
        render(
            Parts {
                id: &self.id,
                title: &self.title,
                name: titled_name(self.accessible_label.as_ref(), &self.title),
                state,
                radio: false,
                enabled: self.enabled,
                size: self.control_size,
                on_change: self.on_change.clone(),
                value: |state| NativeValue::Int(native_state(state)),
            },
            window,
            cx,
        )
    }
}

composed_element!(NativeCheckbox);

impl ComposedElement for NativeRadio {
    fn render(&mut self, window: &mut Window, cx: &mut App) -> AnyElement {
        render(
            Parts {
                id: &self.id,
                title: &self.title,
                name: titled_name(self.accessible_label.as_ref(), &self.title),
                state: self.selected.into(),
                radio: true,
                enabled: self.enabled,
                size: self.control_size,
                on_change: self.on_change.clone(),
                value: |_| NativeValue::Bool(true),
            },
            window,
            cx,
        )
    }
}

composed_element!(NativeRadio);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_click_checks_a_mixed_box_and_toggles_the_others() {
        assert_eq!(next_state(CheckState::Mixed), CheckState::On);
        assert_eq!(next_state(CheckState::On), CheckState::Off);
        assert_eq!(next_state(CheckState::Off), CheckState::On);
        assert_eq!(native_state(CheckState::Mixed), -1);
        assert_eq!(
            CheckState::from_native(native_state(CheckState::On)),
            CheckState::On
        );
    }
}
