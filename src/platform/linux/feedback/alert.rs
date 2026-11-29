//! `AdwAlertDialog`: a floating sheet over the dimmed window, its responses side by side or
//! stacked when they do not fit, opening on libadwaita's dialog spring.

use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use futures_channel::oneshot;
use gpui::{
    AnyElement, App, ClickEvent, FocusHandle, FontWeight, Global, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, Pixels, Role, SharedString, StatefulInteractiveElement, Styled,
    Task, TextRun, Window, WindowId, deferred, div, font, prelude::FluentBuilder, px, relative,
};

use super::super::controls::Focus;
use super::super::controls::button::blend;
use super::super::style::{Palette, hsla, palette, shadow};
use super::super::tokens::adwaita::{metrics as m, motion as adw_motion, typography as ty};
use super::super::tokens::rgba_pct;
use crate::controls::alert::{Alert, AlertRole};
use crate::core::alert::AlertKeys;
use crate::core::motion::Spring;

/// adw-alert-dialog.c: `DIALOG_MAX_WIDTH`, `DIALOG_MAX_WIDE_WIDTH`, `DIALOG_PREFERRED_WIDTH`,
/// `DIALOG_MIN_WIDTH`, `BUTTON_SPACING`, `RESPONSE_HORZ_PADDING(_SHORT)`.
const MAX_WIDTH: f32 = 372.;
const MAX_WIDE_WIDTH: f32 = 600.;
const PREFERRED_WIDTH: f32 = 300.;
const MIN_WIDTH: f32 = 300.;
const BUTTON_SPACING: f32 = 12.;
/// `_message-dialog.scss`: `$alert_radius`.
const RADIUS: f32 = 18.;
/// adw-floating-sheet.c: `MIN_SCALE`.
const MIN_SCALE: f32 = 0.8;
/// adw-dialog.c: `LANDSCAPE_CONDITION`, the height at which a dialog turns `.short`.
const SHORT_HEIGHT: f32 = 360.;

/// The `.message-area` and `.response-area` of `_message-dialog.scss`, regular or `.short`.
#[derive(Copy, Clone, Debug, PartialEq)]
struct Areas {
    message_top: f32,
    message_bottom: f32,
    message_x: f32,
    heading_body_gap: f32,
    response_pad: f32,
    response_top: f32,
    button_pad_x: f32,
    button_pad_y: f32,
    button_min_width: f32,
}

impl Areas {
    fn of(short: bool) -> Self {
        if short {
            Self {
                message_top: 24.,
                message_bottom: 9.,
                message_x: 18.,
                heading_body_gap: 6.,
                response_pad: 18.,
                response_top: 9.,
                button_pad_x: 16.,
                button_pad_y: 8.,
                button_min_width: 0.,
            }
        } else {
            Self {
                message_top: 32.,
                message_bottom: 9.,
                message_x: 24.,
                heading_body_gap: 10.,
                response_pad: 24.,
                response_top: 12.,
                button_pad_x: 20.,
                button_pad_y: 10.,
                button_min_width: 60.,
            }
        }
    }

    fn button_width(&self, label: f32) -> f32 {
        label.max(self.button_min_width) + 2. * self.button_pad_x
    }
}

/// How wide the sheet is and whether its responses stack, as `measure_child` and
/// `allocate_responses` decide it. Widths are the natural widths of each piece.
#[derive(Copy, Clone, Debug, PartialEq)]
struct Fit {
    width: f32,
    stacked: bool,
}

fn fit(heading: f32, body: f32, buttons: &[f32], short: bool, room: f32) -> Fit {
    let areas = Areas::of(short);
    let pad = 2. * areas.response_pad;
    let spacing = BUTTON_SPACING * buttons.len().saturating_sub(1) as f32;
    let widest = buttons.iter().copied().fold(0., f32::max);
    let wide = widest * buttons.len() as f32 + spacing;
    let wide_nat = wide + pad;
    let narrow_nat = (widest + pad).max(PREFERRED_WIDTH);
    let message_x = 2. * areas.message_x;
    let heading_nat = (heading + message_x).clamp(narrow_nat, wide_nat.max(narrow_nat));
    let min = MIN_WIDTH.max(widest + pad);
    let max = if buttons.len() > 1 && wide_nat > min {
        if short {
            if wide_nat > MAX_WIDE_WIDTH {
                wide_nat
            } else {
                wide_nat.min(MAX_WIDE_WIDTH)
            }
        } else {
            MAX_WIDTH.min(heading_nat)
        }
    } else {
        MAX_WIDTH
    }
    .max(min);
    let natural = (heading + message_x).max(body + message_x).max(wide_nat);
    let width = natural.clamp(min, max).min(room).max(min);
    Fit {
        width,
        stacked: !short && wide > width - pad,
    }
}

/// Left to right, as GNOME reads a choice: Cancel first, the action last.
fn layout_order(buttons: &[(SharedString, AlertRole)]) -> Vec<usize> {
    let rank = |role: AlertRole| match role {
        AlertRole::Cancel => 0,
        AlertRole::Normal => 1,
        AlertRole::Destructive => 2,
        AlertRole::Default => 3,
    };
    let mut order: Vec<usize> = (0..buttons.len()).collect();
    order.sort_by_key(|&i| rank(buttons[i].1));
    order
}

/// AdwAlertDialog's first focus: the default response, else the first one.
fn initial_focus(keys: AlertKeys, order: &[usize]) -> usize {
    keys.default.or(order.first().copied()).unwrap_or(0)
}

/// adw-floating-sheet.c: margins around the sheet grow with the window.
fn sheet_padding(extent: f32, min_extent: f32, min: f32) -> f32 {
    let t = ((extent - min_extent) / (1440. - min_extent)).max(0.);
    min + (120. - min) * t
}

/// The dialog spring: damping ratio 0.62, mass 1, stiffness 500; critically damped (a fade) under
/// reduced motion.
fn spring(reduced: bool) -> Spring {
    let s = adw_motion::DIALOG;
    let omega = (s.stiffness / s.mass).sqrt();
    let damping = if reduced { 1. } else { s.damping_ratio };
    Spring::new(std::f32::consts::TAU / omega, damping)
}

/// When a clamped spring first reaches its target: closing stops there instead of ringing.
fn arrival(spring: Spring) -> Duration {
    let settle = spring.settling_time();
    let step = Duration::from_millis(1);
    let mut t = Duration::ZERO;
    while t < settle {
        if spring.sample(t.as_secs_f32()) >= 1. {
            return t;
        }
        t += step;
    }
    settle
}

struct Open {
    serial: u64,
    title: SharedString,
    message: Option<SharedString>,
    buttons: Vec<(SharedString, AlertRole)>,
    order: Vec<usize>,
    keys: AlertKeys,
    focus: Vec<Rc<Focus>>,
    initial: usize,
    restore: Option<FocusHandle>,
    opened: Instant,
    reduced: bool,
    /// When it started closing and how far open it was then.
    closing: Option<(Instant, f32)>,
    answer: Option<oneshot::Sender<Option<usize>>>,
}

impl Open {
    fn value(&self, now: Instant) -> f32 {
        let spring = spring(self.reduced);
        match self.closing {
            None => spring.sample(now.saturating_duration_since(self.opened).as_secs_f32()),
            Some((since, from)) => {
                let t = now.saturating_duration_since(since);
                if t >= arrival(spring) {
                    0.
                } else {
                    (from * (1. - spring.sample(t.as_secs_f32()))).max(0.)
                }
            }
        }
    }

    fn moving(&self, now: Instant) -> bool {
        let spring = spring(self.reduced);
        match self.closing {
            None => now.saturating_duration_since(self.opened) < spring.settling_time(),
            Some((since, _)) => now.saturating_duration_since(since) < arrival(spring),
        }
    }
}

#[derive(Default)]
struct Alerts {
    open: HashMap<WindowId, Vec<Open>>,
    serial: u64,
    hooked: bool,
}

impl Global for Alerts {}

pub(crate) fn present_alert(
    alert: Alert,
    window: &mut Window,
    cx: &mut App,
) -> Task<Option<usize>> {
    let (sender, answer) = oneshot::channel();
    let buttons = alert.resolved_buttons();
    let keys = alert.keys();
    let order = layout_order(&buttons);
    let focus: Vec<Rc<Focus>> = buttons.iter().map(|_| Rc::new(Focus::new(cx))).collect();
    let initial = initial_focus(keys, &order);
    let restore = window.focused(cx);
    let reduced = palette().reduced_motion;
    let id = window.window_handle().window_id();
    if let Some(first) = focus.get(initial) {
        window.focus(&first.handle, cx);
    }
    let alerts = cx.default_global::<Alerts>();
    alerts.serial += 1;
    let serial = alerts.serial;
    alerts.open.entry(id).or_default().push(Open {
        serial,
        title: alert.title,
        message: alert.message,
        buttons,
        order,
        keys,
        focus,
        initial,
        restore,
        opened: Instant::now(),
        reduced,
        closing: None,
        answer: Some(sender),
    });
    if !std::mem::replace(&mut alerts.hooked, true) {
        cx.on_window_closed(|cx, closed| {
            let known = cx
                .try_global::<Alerts>()
                .is_some_and(|alerts| alerts.open.contains_key(&closed));
            if known {
                cx.global_mut::<Alerts>().open.remove(&closed);
            }
        })
        .detach();
    }
    window.refresh();
    cx.spawn(async move |_| answer.await.ok().flatten())
}

/// Answers the alert and starts its close; later answers to the same alert are ignored.
fn respond(id: WindowId, serial: u64, answer: Option<usize>, window: &mut Window, cx: &mut App) {
    let Some(open) = cx
        .try_global::<Alerts>()
        .is_some()
        .then(|| cx.global_mut::<Alerts>())
        .and_then(|alerts| alerts.open.get_mut(&id))
        .and_then(|list| list.iter_mut().find(|open| open.serial == serial))
    else {
        return;
    };
    if open.closing.is_some() {
        return;
    }
    let now = Instant::now();
    open.closing = Some((now, open.value(now).clamp(0., 1.)));
    if let Some(sender) = open.answer.take() {
        let _ = sender.send(answer);
    }
    let restore = open.restore.clone();
    if let Some(restore) = restore {
        window.focus(&restore, cx);
    }
    window.refresh();
}

/// A snapshot of one alert to draw, so drawing never holds the global.
struct Shown {
    serial: u64,
    title: SharedString,
    message: Option<SharedString>,
    buttons: Vec<(SharedString, AlertRole)>,
    order: Vec<usize>,
    keys: AlertKeys,
    focus: Vec<Rc<Focus>>,
    value: f32,
    fade: bool,
    closing: bool,
}

/// Every alert open in this window, the newest on top; `native_root` draws it over everything.
pub(crate) fn alert_layer(window: &mut Window, cx: &mut App) -> Option<AnyElement> {
    let id = window.window_handle().window_id();
    let now = Instant::now();
    let shown: Vec<Shown> = {
        let alerts = cx.try_global::<Alerts>()?.open.get(&id)?;
        if alerts.is_empty() {
            return None;
        }
        alerts
            .iter()
            .filter(|open| open.closing.is_none() || open.moving(now))
            .map(|open| Shown {
                serial: open.serial,
                title: open.title.clone(),
                message: open.message.clone(),
                buttons: open.buttons.clone(),
                order: open.order.clone(),
                keys: open.keys,
                focus: open.focus.clone(),
                value: open.value(now),
                fade: open.reduced,
                closing: open.closing.is_some(),
            })
            .collect()
    };
    let moving = {
        let alerts = cx.global_mut::<Alerts>();
        let list = alerts.open.entry(id).or_default();
        list.retain(|open| open.closing.is_none() || open.moving(now));
        let moving = list.iter().any(|open| open.moving(now));
        let top = list
            .iter()
            .rev()
            .find(|open| open.closing.is_none())
            .map(|open| (open.focus.clone(), open.initial));
        if list.is_empty() {
            alerts.open.remove(&id);
        }
        if let Some((focus, initial)) = top {
            let held = focus.iter().any(|f| f.handle.is_focused(window));
            match focus.get(initial) {
                Some(first) if !held => window.focus(&first.handle, cx),
                _ => {}
            }
        }
        moving
    };
    if moving {
        window.request_animation_frame();
    }
    if shown.is_empty() {
        return None;
    }
    let p = palette();
    let layers: Vec<AnyElement> = shown
        .into_iter()
        .map(|alert| sheet(id, alert, &p, window, cx))
        .collect();
    Some(
        deferred(div().absolute().inset_0().children(layers))
            .with_priority(2)
            .into_any_element(),
    )
}

fn text_width(
    text: &SharedString,
    size: Pixels,
    weight: FontWeight,
    p: &Palette,
    window: &Window,
) -> f32 {
    let mut face = font(p.font_family.clone());
    face.weight = weight;
    let run = TextRun {
        len: text.len(),
        font: face,
        color: p.fg,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let widest = text
        .split('\n')
        .map(|line| {
            let line = SharedString::from(line.to_owned());
            let run = TextRun {
                len: line.len(),
                ..run.clone()
            };
            f32::from(
                window
                    .text_system()
                    .shape_line(line, size, &[run], None)
                    .width,
            )
        })
        .fold(0., f32::max);
    widest.ceil()
}

fn sheet(
    id: WindowId,
    alert: Shown,
    p: &Rc<Palette>,
    window: &mut Window,
    _: &mut App,
) -> AnyElement {
    let viewport = window.viewport_size();
    let inset = f32::from(window.client_inset().unwrap_or(px(0.)));
    let (win_w, win_h) = (
        f32::from(viewport.width) - 2. * inset,
        f32::from(viewport.height) - 2. * inset,
    );
    let short = win_h <= SHORT_HEIGHT;
    let areas = Areas::of(short);
    let base = p.font_size;
    let title_2 = base * ty::TITLE_2.scale;
    let label_widths: Vec<f32> = alert
        .buttons
        .iter()
        .map(|(label, _)| areas.button_width(text_width(label, base, FontWeight::BOLD, p, window)))
        .collect();
    let heading = text_width(&alert.title, title_2, FontWeight::EXTRA_BOLD, p, window);
    let body = alert.message.as_ref().map_or(0., |message| {
        text_width(message, base, FontWeight::NORMAL, p, window)
    });
    let room = win_w - 2. * sheet_padding(win_w, 720., 30.);
    let Fit { width, stacked } = fit(heading, body, &label_widths, short, room);
    let max_height = (win_h - 2. * sheet_padding(win_h, 720., 20.)).max(0.);
    let small_heading = heading > width - 2. * areas.message_x;

    let value = alert.value;
    let opacity = value.clamp(0., 1.);
    let k = if alert.fade {
        1.
    } else {
        MIN_SCALE + (1. - MIN_SCALE) * value
    };
    let s = |v: f32| px(v * k);

    let heading_style = if small_heading {
        ty::TITLE_4
    } else {
        ty::TITLE_2
    };
    let heading_el = div()
        .w_full()
        .px(s(areas.message_x))
        .text_center()
        .text_size(base * heading_style.scale * k)
        .line_height(relative(1.2))
        .font_weight(FontWeight(heading_style.weight.into()))
        .when(!small_heading, |this| this.whitespace_nowrap().truncate())
        .child(alert.title.clone());
    let body_el = alert.message.clone().map(|message| {
        div()
            .w_full()
            .px(s(areas.message_x))
            .text_center()
            .text_size(base * k)
            .line_height(relative(ty::BODY.line_height.unwrap_or(1.4)))
            .child(message)
    });
    let message = div()
        .id(("ng-alert-message", alert.serial))
        .flex()
        .flex_col()
        .flex_shrink(1.)
        .min_h_0()
        .overflow_y_scroll()
        .pt(s(areas.message_top))
        .pb(s(areas.message_bottom))
        .gap(s(areas.heading_body_gap))
        .child(heading_el)
        .children(body_el);

    let serial = alert.serial;
    let interactive = !alert.closing;
    let buttons: Vec<AnyElement> = alert
        .order
        .iter()
        .map(|&index| {
            let (label, role) = alert.buttons[index].clone();
            let focus = alert.focus[index].clone();
            response(
                id,
                serial,
                index,
                label,
                role,
                &focus,
                interactive,
                &areas,
                k,
                p,
                window,
            )
        })
        .collect();
    let responses = div()
        .flex()
        .flex_none()
        .px(s(areas.response_pad))
        .pb(s(areas.response_pad))
        .pt(s(areas.response_top))
        .gap(s(BUTTON_SPACING))
        .map(|this| {
            if stacked {
                this.flex_col_reverse()
            } else {
                this.flex_row()
            }
        })
        .children(buttons);

    let order = alert.order.clone();
    let handles: Vec<FocusHandle> = alert.focus.iter().map(|f| f.handle.clone()).collect();
    let cancel = alert.keys.cancel;
    let outline = (!p.high_contrast).then_some(p.window_outline);
    let ring = if p.high_contrast {
        gpui::black().opacity(0.8)
    } else {
        gpui::black().opacity(0.05)
    };
    let shade = gpui::Hsla {
        a: (p.shade.a * 2.).min(1.),
        ..p.shade
    };
    let surface = div()
        .id(("ng-alert", serial))
        .role(Role::AlertDialog)
        .aria_label(alert.title.clone())
        .when_some(alert.message.clone(), |this, message| {
            this.aria_description(message)
        })
        .relative()
        .flex()
        .flex_col()
        .w(px(width * k))
        .max_h(px(max_height))
        .rounded(s(RADIUS))
        .bg(p.dialog_bg)
        .text_color(p.dialog_fg)
        .font_family(p.font_family.clone())
        .shadow(vec![
            shadow(0., 0., 14. * k, 2. * k, hsla(rgba_pct(0, 0, 6, 3.))),
            shadow(0., 0., 5. * k, 2. * k, hsla(rgba_pct(0, 0, 6, 10.))),
            shadow(0., 0., 0., 1., ring),
        ])
        .when(interactive, |this| {
            this.on_key_down(move |event: &KeyDownEvent, window, cx| {
                let keystroke = &event.keystroke;
                let mods = keystroke.modifiers;
                let at = handles.iter().position(|h| h.is_focused(window));
                let step = |by: isize| {
                    let place = at
                        .and_then(|i| order.iter().position(|&o| o == i))
                        .map_or(0, |p| p as isize);
                    let len = order.len() as isize;
                    order[(place + by).rem_euclid(len.max(1)) as usize]
                };
                let target = match keystroke.key.as_str() {
                    "escape" if !mods.modified() => {
                        cx.stop_propagation();
                        respond(id, serial, cancel, window, cx);
                        return;
                    }
                    "tab" if !mods.control && !mods.alt && !mods.platform => {
                        Some(step(if mods.shift { -1 } else { 1 }))
                    }
                    "left" | "up" if !mods.modified() => Some(step(-1)),
                    "right" | "down" if !mods.modified() => Some(step(1)),
                    _ => None,
                };
                if let Some(target) = target.filter(|_| !order.is_empty()) {
                    cx.stop_propagation();
                    if let Some(handle) = handles.get(target) {
                        window.focus(handle, cx);
                    }
                }
            })
        })
        .child(message)
        .child(responses)
        .when_some(outline, |this, outline| {
            this.child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(s(RADIUS))
                    .border_1()
                    .border_color(outline),
            )
        });

    div()
        .id(("ng-alert-scrim", serial))
        .absolute()
        .inset_0()
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .child(div().absolute().inset_0().bg(shade).opacity(opacity))
        .child(div().opacity(opacity).child(surface))
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn response(
    id: WindowId,
    serial: u64,
    index: usize,
    label: SharedString,
    role: AlertRole,
    focus: &Rc<Focus>,
    interactive: bool,
    areas: &Areas,
    k: f32,
    p: &Palette,
    window: &Window,
) -> AnyElement {
    let (rest, text) = match role {
        AlertRole::Default => (p.accent_bg, p.accent_fg),
        AlertRole::Destructive => (p.destructive_bg, p.destructive_fg),
        AlertRole::Cancel | AlertRole::Normal => (p.fg(p.alpha.button), p.dialog_fg),
    };
    let filled = matches!(role, AlertRole::Default | AlertRole::Destructive);
    let (hover, active) = if filled {
        (
            blend(rest, text.opacity(0.1)),
            blend(rest, gpui::black().opacity(0.2)),
        )
    } else {
        (p.fg(p.alpha.button_hover), p.fg(p.alpha.button_active))
    };
    let radius = px(12. * k);
    let offset = if filled {
        m::FOCUS_OFFSET_OUTER
    } else {
        m::FOCUS_OFFSET_INSET
    };
    let ring = focus.ring(window, p, radius, offset);
    let height = (24. + 2. * areas.button_pad_y) * k;
    div()
        .id(("ng-alert-response", index))
        .role(Role::Button)
        .aria_label(label.clone())
        .track_focus(&focus.handle.clone().tab_stop(true))
        .relative()
        .flex()
        .flex_1()
        .flex_basis(px(0.))
        .min_w_0()
        .items_center()
        .justify_center()
        .h(px(height))
        .px(px(areas.button_pad_x * k))
        .rounded(radius)
        .bg(rest)
        .text_color(text)
        .text_size(p.font_size * k)
        .font_weight(FontWeight::BOLD)
        .when(interactive, |this| {
            this.hover(move |style| style.bg(hover))
                .active(move |style| style.bg(active))
                .on_click(move |_: &ClickEvent, window, cx| {
                    cx.stop_propagation();
                    respond(id, serial, Some(index), window, cx);
                })
                .on_key_down(move |event: &KeyDownEvent, _, cx| {
                    if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                        cx.stop_propagation();
                    }
                })
        })
        .child(div().min_w_0().truncate().child(label))
        .children(ring)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(roles: &[AlertRole]) -> Vec<(SharedString, AlertRole)> {
        roles
            .iter()
            .map(|r| (SharedString::from("x"), *r))
            .collect()
    }

    #[test]
    fn two_short_responses_sit_side_by_side_in_the_regular_width() {
        let fit = fit(200., 250., &[100., 100.], false, 2000.);
        assert!(!fit.stacked);
        assert!(fit.width >= MIN_WIDTH && fit.width <= MAX_WIDTH, "{fit:?}");
    }

    #[test]
    fn long_responses_stack_and_the_sheet_stays_narrow() {
        let fit = fit(150., 150., &[180., 200., 160.], false, 2000.);
        assert!(fit.stacked);
        assert!(fit.width <= MAX_WIDTH);
    }

    #[test]
    fn a_short_window_lays_responses_out_wide_instead_of_stacking() {
        let fit = fit(150., 150., &[180., 200.], true, 2000.);
        assert!(!fit.stacked);
        assert!(fit.width > MAX_WIDTH && fit.width <= MAX_WIDE_WIDTH);
    }

    #[test]
    fn a_narrow_window_never_shrinks_the_sheet_below_its_minimum() {
        assert_eq!(fit(400., 900., &[100.], false, 250.).width, MIN_WIDTH);
    }

    #[test]
    fn cancel_reads_first_and_the_action_last() {
        use AlertRole::*;
        let buttons = labels(&[Default, Cancel, Destructive, Normal]);
        assert_eq!(layout_order(&buttons), vec![1, 3, 2, 0]);
    }

    #[test]
    fn focus_starts_on_the_default_response_or_the_first() {
        use AlertRole::*;
        let buttons = labels(&[Destructive, Cancel]);
        let order = layout_order(&buttons);
        assert_eq!(
            initial_focus(AlertKeys::of([Destructive, Cancel]), &order),
            1
        );
        assert_eq!(initial_focus(AlertKeys::of([Cancel, Default]), &[0, 1]), 1);
    }

    #[test]
    fn the_sheet_margins_grow_from_the_small_window_minimum() {
        assert_eq!(sheet_padding(600., 720., 30.), 30.);
        assert_eq!(sheet_padding(1440., 720., 30.), 120.);
    }

    #[test]
    fn the_open_spring_overshoots_and_closing_stops_at_the_first_arrival() {
        let open = spring(false);
        let peak = (0..600)
            .map(|ms| open.sample(ms as f32 / 1000.))
            .fold(0., f32::max);
        assert!(peak > 1.01, "libadwaita's dialog spring is underdamped");
        let arrives = arrival(open);
        assert!(arrives < open.settling_time());
        assert!(open.sample(arrives.as_secs_f32()) >= 1.);
        let fade = spring(true);
        assert!((0..600).all(|ms| fade.sample(ms as f32 / 1000.) <= 1.0001));
    }
}
