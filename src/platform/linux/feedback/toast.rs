//! `AdwToast` in an `AdwToastOverlay`: a pill at the bottom centre that slides up, and fades and
//! shrinks a little as it goes.

use std::cell::RefCell;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, ClickEvent, ElementId, FontWeight, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, Role, SharedString, StatefulInteractiveElement, Styled, Window,
    WindowId, div, prelude::FluentBuilder, px,
};

use super::super::controls::{Focus, shape};
use super::super::glyph::Glyph;
use super::super::style::{hsla, palette, shadow};
use super::super::tokens::adwaita::{fixed, metrics as m, motion as adw_motion};
use super::super::tokens::rgba_pct;
use crate::controls::toast::ToastView;
use crate::core::motion::{Curve, Easing};

/// adw-toast-overlay.c: `SHOW_DURATION`, `REPLACE_DURATION`, `HIDE_DURATION`, `SCALE_AMOUNT`,
/// `NATURAL_WIDTH` (the least width of a toast with a button, margins included).
const SHOW: Duration = adw_motion::TOAST_SHOW;
const REPLACE: Duration = Duration::from_millis(500);
const HIDE: Duration = adw_motion::TOAST_HIDE;
const SCALE_AMOUNT: f32 = 0.05;
const NATURAL_WIDTH: f32 = 450.;
/// `_misc.scss` `toast`: margins, padding, spacing and the 34 px buttons inside.
const MARGIN: f32 = 12.;
const MARGIN_BOTTOM: f32 = 24.;
const PADDING: f32 = 6.;
const PADDING_START: f32 = 12.;
const SPACING: f32 = 6.;
const HEIGHT: f32 = PADDING * 2. + m::BUTTON_HEIGHT;

/// `ADW_EASE` (CSS `ease`) over `duration`, from 0 to 1.
fn eased(elapsed: Duration, duration: Duration) -> f32 {
    if elapsed >= duration {
        return 1.;
    }
    let c = adw_motion::EASE;
    Easing::Curve(Curve::new(c.0, c.1, c.2, c.3), duration).sample(elapsed.min(duration))
}

/// How far the entering toast still has to rise, as a fraction of its height with margins.
fn rise(elapsed: Duration, replacing: bool) -> f32 {
    1. - eased(elapsed, if replacing { REPLACE } else { SHOW })
}

/// The leaving toast's opacity and scale: an eased value from 1 to 0, its opacity eased out.
fn fall(elapsed: Duration) -> (f32, f32) {
    let value = 1. - eased(elapsed, HIDE);
    (
        adw_motion::ease_out_cubic(value),
        1. - SCALE_AMOUNT + SCALE_AMOUNT * value,
    )
}

thread_local! {
    /// Each window's last toast to start leaving: a toast that comes in while one leaves rises
    /// over `REPLACE` instead of `SHOW`, as the overlay does while it has hiding toasts.
    static LEAVING: RefCell<Vec<(WindowId, Instant)>> = const { RefCell::new(Vec::new()) };
}

fn replacing(window: WindowId, entered: Instant) -> bool {
    LEAVING.with(|leaving| {
        leaving.borrow().iter().any(|(w, since)| {
            *w == window && *since <= entered && entered.duration_since(*since) < HIDE
        })
    })
}

fn left(window: WindowId, since: Instant) {
    LEAVING.with(|leaving| {
        let mut leaving = leaving.borrow_mut();
        leaving.retain(|(w, _)| *w != window);
        leaving.push((window, since));
    });
}

pub(crate) fn toast(view: ToastView, window: &mut Window, cx: &mut App) -> AnyElement {
    let p = palette();
    let owner = window.window_handle().window_id();
    let now = Instant::now();
    let reduced = view.reduced_motion;
    let (opacity, scale, lowered) = match view.leaving {
        Some(since) => {
            left(owner, since);
            let elapsed = now.saturating_duration_since(since);
            if elapsed < HIDE {
                window.request_animation_frame();
            }
            let (opacity, scale) = fall(elapsed);
            (opacity, if reduced { 1. } else { scale }, 0.)
        }
        None => {
            let elapsed = now.saturating_duration_since(view.entered);
            let replacing = replacing(owner, view.entered);
            let left = rise(elapsed, replacing);
            if left > 0. {
                window.request_animation_frame();
            }
            if reduced {
                (1. - left, 1., 0.)
            } else {
                (1., 1., left * (HEIGHT + MARGIN + MARGIN_BOTTOM))
            }
        }
    };
    let k = scale;
    let s = |v: f32| px(v * k);
    let live = view.leaving.is_none();
    let fg = hsla(fixed::TOAST_FG);
    let bg = hsla(fixed::TOAST_BG);
    let viewport = window.viewport_size();
    let inset = window.client_inset().unwrap_or(px(0.));
    let room = (viewport.width - inset * 2. - px(2. * MARGIN)).max(px(0.));
    let has_action = view.action.is_some();
    let font_size = p.font_size * k;
    let key = |name: &'static str| ElementId::NamedChild(Arc::new(view.id.clone()), name.into());
    let action_focus = window
        .use_keyed_state(key("action-focus"), cx, |_, cx| Focus::new(cx))
        .clone();
    let close_focus = window
        .use_keyed_state(key("close-focus"), cx, |_, cx| Focus::new(cx))
        .clone();

    let ToastView {
        id,
        title,
        action,
        on_action,
        on_close,
        on_hover,
        ..
    } = view;

    let button_fill = (
        fg.opacity(p.alpha.button),
        fg.opacity(p.alpha.button_hover),
        fg.opacity(p.alpha.button_active),
    );
    let action_el = action.map(|label| {
        let focus = action_focus.read(cx);
        let ring = focus.ring(window, &p, s(m::BUTTON_RADIUS), m::FOCUS_OFFSET_INSET);
        let (rest, hover, active) = button_fill;
        let on_action = on_action.clone();
        div()
            .id("action")
            .role(Role::Button)
            .aria_label(label.clone())
            .track_focus(&focus.handle.clone().tab_stop(live))
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .h(s(m::BUTTON_HEIGHT))
            .px(s(m::TEXT_BUTTON_PAD_X))
            .rounded(s(m::BUTTON_RADIUS))
            .bg(rest)
            .font_weight(FontWeight::BOLD)
            .when(live, |this| {
                this.hover(move |style| style.bg(hover))
                    .active(move |style| style.bg(active))
                    .on_click(move |_: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        on_action(window, cx);
                    })
            })
            .child(div().truncate().child(label))
            .children(ring)
    });
    let close_el = {
        let focus = close_focus.read(cx);
        let ring = focus.ring(window, &p, s(m::BUTTON_HEIGHT / 2.), m::FOCUS_OFFSET_INSET);
        let hover = fg.opacity(p.alpha.hover);
        let active = fg.opacity(p.alpha.active);
        div()
            .id("close")
            .role(Role::Button)
            .aria_label(SharedString::new_static("Dismiss"))
            .track_focus(&focus.handle.clone().tab_stop(live))
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(s(m::BUTTON_HEIGHT))
            .rounded_full()
            .when(live, |this| {
                this.hover(move |style| style.bg(hover))
                    .active(move |style| style.bg(active))
                    .on_click(move |_: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        on_close(window, cx);
                    })
            })
            .child(shape(Glyph::Close, s(m::ICON_SIZE), fg))
            .children(ring)
    };

    let hc = p.high_contrast;
    let pill = div()
        .id(id)
        .role(Role::Alert)
        .aria_label(title.clone())
        .a11y_synthetic_children(|tree| {
            tree.parent_node().set_live(gpui::accesskit::Live::Polite);
        })
        .flex()
        .items_center()
        .gap(s(SPACING))
        .h(s(HEIGHT))
        .pl(s(PADDING_START))
        .pr(s(PADDING))
        .max_w(room)
        .when(has_action, |this| {
            this.min_w((px(NATURAL_WIDTH - 2. * MARGIN) * k).min(room))
        })
        .rounded_full()
        .bg(bg)
        .text_color(fg)
        .font_family(p.font_family.clone())
        .text_size(font_size)
        .line_height(font_size * 1.2)
        .map(|this| {
            if hc {
                this.border_1().border_color(fg.opacity(p.alpha.border))
            } else {
                this.shadow(vec![
                    shadow(0., 1. * k, 3. * k, 1. * k, hsla(rgba_pct(0, 0, 6, 7.))),
                    shadow(0., 2. * k, 6. * k, 2. * k, hsla(rgba_pct(0, 0, 6, 3.))),
                ])
            }
        })
        .when(live, |this| {
            this.occlude()
                .on_hover(move |hovered, window, cx| on_hover(*hovered, window, cx))
                .on_key_down(|event: &KeyDownEvent, _, cx| {
                    if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                        cx.stop_propagation();
                    }
                })
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .mx(s(SPACING))
                .font_weight(FontWeight::BOLD)
                .truncate()
                .child(title),
        )
        .children(action_el)
        .child(close_el);

    // Shrinking about its centre keeps the pill's middle where it was.
    let sink = (1. - k) * HEIGHT / 2.;
    div()
        .mb(px(MARGIN_BOTTOM + sink - lowered))
        .mx(px(MARGIN))
        .opacity(opacity.clamp(0., 1.))
        .child(pill)
        .into_any_element()
}

/// The toast element is a polite live region (role alert, as `AdwToastWidget`), so assistive
/// technology hears it through AccessKit; there is nothing more to send.
pub(crate) fn announce(_: &SharedString, _: &mut Window, _: &mut App) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_toast_rises_its_whole_height_in_its_show_time() {
        assert_eq!(rise(Duration::ZERO, false), 1.);
        assert!(rise(Duration::from_millis(150), false) < 0.5);
        assert_eq!(rise(SHOW, false), 0.);
        assert!(rise(SHOW, true) > 0., "a replacing toast takes longer");
        assert_eq!(rise(REPLACE, true), 0.);
    }

    #[test]
    fn a_leaving_toast_fades_out_and_shrinks_by_five_percent() {
        let (opacity, scale) = fall(Duration::ZERO);
        assert_eq!((opacity, scale), (1., 1.));
        let (opacity, scale) = fall(HIDE);
        assert!(opacity.abs() < 1e-4);
        assert!((scale - 0.95).abs() < 1e-4);
        let steps: Vec<f32> = (0..=30).map(|i| fall(HIDE * i / 30).0).collect();
        assert!(steps.windows(2).all(|w| w[1] <= w[0]), "it only ever fades");
    }

    #[test]
    fn only_a_toast_that_comes_in_while_another_leaves_is_replacing() {
        let w = WindowId::from(7u64);
        let t0 = Instant::now();
        left(w, t0);
        assert!(replacing(w, t0 + Duration::from_millis(10)));
        assert!(!replacing(w, t0 + HIDE));
        assert!(!replacing(WindowId::from(8u64), t0));
    }
}
