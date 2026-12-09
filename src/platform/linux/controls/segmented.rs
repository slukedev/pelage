//! `AdwToggleGroup`: toggles on a tinted 9 px pill, the checked one raised on a white card.
//! One tab stop; Left and Right move the selection, Home and End jump to the ends.
//!
//! `native_tabs` is `AdwInlineViewSwitcher`, which is this toggle group with tab roles.

use std::collections::BTreeSet;

use gpui::{
    AnyElement, App, InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Role,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px,
};

use super::{BOLD, Disabled, Focus, control_height, font_scale, keyed, symbol, text_base};
use crate::controls::{NativeSegmented, NativeTabs, TrackingMode};
use crate::core::a11y::accessible_name;
use crate::core::element::{ComposedElement, composed_element};
use crate::core::value::NativeValue;
use crate::platform::linux::controls::FocusStop;
use crate::platform::linux::style::{hsla, palette, shadow};
use crate::platform::linux::tokens::{adwaita, adwaita::metrics as m, rgba_pct};

struct GroupState {
    focus: Focus,
    cursor: usize,
    selected: usize,
    any: BTreeSet<usize>,
}

/// The enabled segment `step` away from `from`, stopping at the ends.
pub(crate) fn step(enabled: &[bool], from: usize, step: isize) -> Option<usize> {
    let mut at = from as isize;
    loop {
        at += step;
        if at < 0 || at as usize >= enabled.len() {
            return None;
        }
        if enabled[at as usize] {
            return Some(at as usize);
        }
    }
}

/// The accessibility roles of the group and of each toggle in it.
struct Roles {
    group: Role,
    toggle: Role,
}

impl Roles {
    const RADIOS: Self = Self {
        group: Role::RadioGroup,
        toggle: Role::RadioButton,
    };
    const TABS: Self = Self {
        group: Role::TabList,
        toggle: Role::Tab,
    };
}

impl ComposedElement for NativeSegmented {
    fn render(&mut self, window: &mut Window, cx: &mut App) -> AnyElement {
        group(self, Roles::RADIOS, window, cx)
    }
}

impl ComposedElement for NativeTabs {
    fn render(&mut self, window: &mut Window, cx: &mut App) -> AnyElement {
        group(&mut self.as_segmented(), Roles::TABS, window, cx)
    }
}

fn group(
    this: &mut NativeSegmented,
    roles: Roles,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let name = accessible_name(this.accessible_label.as_ref());
    let p = palette();
    let count = this.segments.len().max(this.symbols.len());
    let enabled: Vec<bool> = (0..count)
        .map(|i| this.enabled && this.segments_enabled.get(i).copied().unwrap_or(true))
        .collect();
    let selected = this.selected;
    let tracking = this.tracking;
    let state = keyed(window, cx, |cx| GroupState {
        focus: Focus::new(cx),
        cursor: selected,
        selected,
        any: BTreeSet::from([selected]),
    });
    if state.read(cx).selected != selected {
        state.update(cx, |state, _| {
            state.selected = selected;
            state.cursor = selected;
        });
    }
    let read = state.read(cx);
    let keyboard = read.focus.visible(window);
    let cursor = read.cursor.min(count.saturating_sub(1));
    let on = |i: usize| match tracking {
        TrackingMode::SelectOne => i == selected,
        TrackingMode::SelectAny => read.any.contains(&i),
        TrackingMode::Momentary => false,
    };
    let checked: Vec<bool> = (0..count).map(on).collect();
    let focus = read.focus.handle.clone();
    let height = control_height(this.control_size);
    let scale = font_scale(this.control_size);
    let a = &p.alpha;
    let card = if p.dark {
        hsla(rgba_pct(255, 255, 255, 20.))
    } else {
        hsla(adwaita::light::SCHEME.active_toggle_bg)
    };
    let card_shadow = vec![
        shadow(0., 1., 3., 1., hsla(rgba_pct(0, 0, 6, 7.))),
        shadow(0., 2., 6., 2., hsla(rgba_pct(0, 0, 6, 3.))),
    ];
    let handler = this.on_change.clone();

    let mut group = text_base(div(), &p)
        .id(this.id.clone())
        .role(roles.group)
        .when_some(name, |this, name| this.aria_label(name))
        .focus_stop(&focus, this.enabled)
        .flex()
        .flex_none()
        .items_center()
        .h(height)
        .p(px(m::TOGGLE_GROUP_PADDING))
        .rounded(p.radius.button)
        .bg(p.fg(a.button))
        .when(p.high_contrast, |this| {
            this.border_1().border_color(p.border())
        })
        .text_size(p.font_size * scale)
        .font_weight(if p.kde {
            gpui::FontWeight::NORMAL
        } else {
            BOLD
        })
        .text_color(p.fg)
        .disabled_look(this.enabled, &p);

    for i in 0..count {
        if i > 0 {
            let hidden = checked[i] || checked[i - 1];
            group = group.child(
                div()
                    .w(px(1.))
                    .h(height - px(2. * (m::TOGGLE_GROUP_PADDING + m::TOGGLE_SEPARATOR_MARGIN_Y)))
                    .flex_none()
                    .bg(p.border())
                    .when(hidden, |this| this.opacity(0.)),
            );
        }
        let title = this.segments.get(i).cloned().unwrap_or_default();
        let face = this
            .symbols
            .get(i)
            .filter(|s| !s.is_empty())
            .map(|name| symbol(name, px(16.), p.fg, cx));
        let is_on = checked[i];
        let segment_enabled = enabled[i];
        let hover = p.fg(a.hover);
        let active = p.fg(a.active);
        let entity = state.clone();
        let handler = handler.clone();
        let ring = (keyboard && cursor == i)
            .then(|| super::ring(p.radius.toggle, m::FOCUS_OFFSET_FLUSH, p.focus_ring));
        let text_toggle = face.is_none();
        group = group.child(
            div()
                .id(("ng-toggle", i))
                .role(roles.toggle)
                .aria_selected(is_on)
                .aria_label(title.clone())
                .relative()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .h_full()
                .min_w(px(if text_toggle {
                    m::TOGGLE_TEXT_MIN_WIDTH
                } else {
                    m::TOGGLE_MIN_WIDTH
                }))
                .px(px(if text_toggle {
                    m::TOGGLE_TEXT_PAD_X
                } else {
                    0.
                }))
                .rounded(p.radius.toggle)
                .when(is_on, |this| this.bg(card).shadow(card_shadow.clone()))
                .when(!segment_enabled, |this| this.opacity(p.alpha.disabled))
                .when(segment_enabled && !is_on, |this| {
                    this.hover(move |s| s.bg(hover))
                        .active(move |s| s.bg(active))
                })
                .when(segment_enabled, |this| {
                    this.on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        entity.update(cx, |state, cx| {
                            state.cursor = i;
                            if tracking == TrackingMode::SelectAny && !state.any.remove(&i) {
                                state.any.insert(i);
                            }
                            cx.notify();
                        });
                        if let Some(handler) = &handler {
                            handler(NativeValue::Int(i as i64), window, cx);
                        }
                    })
                })
                .children(face)
                .when(text_toggle, |this| {
                    this.child(div().whitespace_nowrap().child(title))
                })
                .children(ring),
        );
    }

    let key_state = state.clone();
    let key_handler = handler;
    group
        .on_key_down(move |event: &KeyDownEvent, window, cx| {
            let key = event.keystroke.key.as_str();
            let from = key_state.read(cx).cursor.min(count.saturating_sub(1));
            let to = match key {
                "left" => step(&enabled, from, -1),
                "right" => step(&enabled, from, 1),
                "home" => enabled.iter().position(|e| *e),
                "end" => enabled.iter().rposition(|e| *e),
                _ => return,
            };
            cx.stop_propagation();
            let Some(to) = to.filter(|to| *to != from) else {
                return;
            };
            key_state.update(cx, |state, cx| {
                state.cursor = to;
                cx.notify();
            });
            if tracking == TrackingMode::SelectOne {
                if let Some(handler) = &key_handler {
                    handler(NativeValue::Int(to as i64), window, cx);
                }
            }
        })
        .into_any_element()
}

composed_element!(NativeSegmented);
composed_element!(NativeTabs);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrows_skip_disabled_segments_and_stop_at_the_ends() {
        let enabled = [true, false, true, true];
        assert_eq!(step(&enabled, 0, 1), Some(2));
        assert_eq!(step(&enabled, 2, -1), Some(0));
        assert_eq!(step(&enabled, 3, 1), None);
        assert_eq!(step(&enabled, 0, -1), None);
    }
}
