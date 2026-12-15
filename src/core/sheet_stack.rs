//! The sheets a window draws over its own content (Linux and Windows): a stack per window, the
//! newest on top, each opening and closing on its platform's motion. Focus moves into the top
//! sheet while it is up and returns where it was once it closes.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use futures_channel::oneshot;
use gpui::{AnyView, App, Bounds, FocusHandle, Global, Pixels, Task, Window, WindowId};

use crate::controls::sheet::{Mount, Sheet, SheetError, SheetHandle};
use crate::core::motion::Easing;

/// How a platform's sheet moves: in on `open`, out on `close`, which stops the moment it first
/// reaches its end, as a clamped libadwaita spring does.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SheetMotion {
    pub(crate) open: Easing,
    pub(crate) close: Easing,
}

struct Entry {
    handle: SheetHandle,
    sheet: Sheet,
    view: AnyView,
    focus: FocusHandle,
    restore: Option<FocusHandle>,
    opened: Instant,
    /// When it started closing, and how far open it was then once a frame has worked it out.
    closing: Option<(Instant, Option<f32>)>,
    done: Option<oneshot::Sender<()>>,
    panel: Rc<Cell<Bounds<Pixels>>>,
    drag: Rc<Cell<f32>>,
}

#[derive(Default)]
struct Stacks {
    windows: HashMap<WindowId, Vec<Entry>>,
    hooked: bool,
}

impl Global for Stacks {}

/// One sheet to draw this frame.
pub(crate) struct Shown {
    pub(crate) handle: SheetHandle,
    pub(crate) sheet: Sheet,
    pub(crate) view: AnyView,
    pub(crate) focus: FocusHandle,
    /// 0 closed, 1 open; a spring may pass 1 on the way.
    pub(crate) value: f32,
    pub(crate) closing: bool,
    pub(crate) top: bool,
    /// Where it was drawn, recorded by the platform for occlusion and hit testing.
    pub(crate) panel: Rc<Cell<Bounds<Pixels>>>,
    /// How far a drag has pulled it down, in pixels: Linux's bottom sheet.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub(crate) drag: Rc<Cell<f32>>,
}

pub(crate) fn present(
    sheet: Sheet,
    handle: SheetHandle,
    view: AnyView,
    window: &mut Window,
    cx: &mut App,
) -> Task<Result<(), SheetError>> {
    let (done, finished) = oneshot::channel();
    let focus = cx.focus_handle();
    let restore = window.focused(cx);
    window.focus(&focus, cx);
    let id = window.window_handle().window_id();
    let closer = handle.clone();
    handle.mount(Mount {
        window: window.window_handle(),
        close: Rc::new(move |window, cx| close(&closer, window, cx)),
        changed: None,
    });
    let stacks = cx.default_global::<Stacks>();
    stacks.windows.entry(id).or_default().push(Entry {
        handle,
        sheet,
        view,
        focus,
        restore,
        opened: Instant::now(),
        closing: None,
        done: Some(done),
        panel: Rc::new(Cell::new(Bounds::default())),
        drag: Rc::new(Cell::new(0.)),
    });
    if !std::mem::replace(&mut stacks.hooked, true) {
        // A closing window drops its sheets, and each waiting task resolves.
        cx.on_window_closed(|cx, closed| {
            let gone = cx.default_global::<Stacks>().windows.remove(&closed);
            for entry in gone.into_iter().flatten() {
                entry.sheet.fire_dismissed(cx);
            }
        })
        .detach();
    }
    window.refresh();
    cx.spawn(async move |_| {
        let _ = finished.await;
        Ok(())
    })
}

/// Starts `handle`'s sheet closing; it resolves once its exit has run.
pub(crate) fn close(handle: &SheetHandle, window: &mut Window, cx: &mut App) {
    let id = window.window_handle().window_id();
    let Some(stack) = cx
        .try_global::<Stacks>()
        .is_some()
        .then(|| cx.global_mut::<Stacks>())
        .and_then(|stacks| stacks.windows.get_mut(&id))
    else {
        return;
    };
    let Some(entry) = stack
        .iter_mut()
        .find(|entry| entry.handle.same(handle) && entry.closing.is_none())
    else {
        return;
    };
    handle.closed();
    entry.closing = Some((Instant::now(), None));
    let restore = entry.restore.take();
    if let Some(restore) = restore {
        window.focus(&restore, cx);
    }
    window.refresh();
}

/// Closes the newest sheet still open over `window`.
pub(crate) fn dismiss_top(window: &mut Window, cx: &mut App) {
    let id = window.window_handle().window_id();
    let top = cx
        .try_global::<Stacks>()
        .and_then(|stacks| stacks.windows.get(&id))
        .and_then(|stack| stack.iter().rev().find(|entry| entry.closing.is_none()))
        .map(|entry| entry.handle.clone());
    if let Some(top) = top {
        close(&top, window, cx);
    }
}

/// When a clamped easing first reaches its end: closing stops there instead of ringing.
pub(crate) fn arrival(easing: Easing) -> Duration {
    let settle = easing.duration();
    let step = Duration::from_millis(1);
    let mut t = Duration::ZERO;
    while t < settle {
        if easing.sample(t) >= 1. {
            return t;
        }
        t += step;
    }
    settle
}

fn value(entry: &mut Entry, motion: &SheetMotion, now: Instant) -> (f32, bool) {
    let opened = entry.opened;
    let opening = |at: Instant| {
        let t = at.saturating_duration_since(opened);
        (motion.open.sample(t), t < motion.open.duration())
    };
    match entry.closing {
        None => opening(now),
        Some((since, from)) => {
            let from = from.unwrap_or_else(|| opening(since).0.clamp(0., 1.));
            entry.closing = Some((since, Some(from)));
            let t = now.saturating_duration_since(since);
            if t >= arrival(motion.close) {
                (0., false)
            } else {
                ((from * (1. - motion.close.sample(t))).max(0.), true)
            }
        }
    }
}

/// The sheets to draw over `window` this frame, oldest first. Those whose exit has run are
/// removed, their tasks resolved. Asks for another frame while any moves, and keeps focus in the
/// top sheet.
pub(crate) fn frame(motion: SheetMotion, window: &mut Window, cx: &mut App) -> Vec<Shown> {
    let id = window.window_handle().window_id();
    let now = Instant::now();
    let Some(stack) = cx
        .try_global::<Stacks>()
        .is_some()
        .then(|| cx.global_mut::<Stacks>())
        .and_then(|stacks| stacks.windows.get_mut(&id))
    else {
        return Vec::new();
    };
    let mut finished = Vec::new();
    let mut moving = false;
    let mut shown = Vec::new();
    stack.retain_mut(|entry| {
        let (value, running) = value(entry, &motion, now);
        if entry.closing.is_some() && !running {
            if let Some(done) = entry.done.take() {
                finished.push((done, entry.sheet.clone()));
            }
            return false;
        }
        moving |= running;
        shown.push(Shown {
            handle: entry.handle.clone(),
            sheet: entry.sheet.clone(),
            view: entry.view.clone(),
            focus: entry.focus.clone(),
            value,
            closing: entry.closing.is_some(),
            top: false,
            panel: entry.panel.clone(),
            drag: entry.drag.clone(),
        });
        true
    });
    if stack.is_empty() {
        cx.global_mut::<Stacks>().windows.remove(&id);
    }
    if let Some(top) = shown.iter_mut().rev().find(|shown| !shown.closing) {
        top.top = true;
        if !top.focus.contains_focused(window, cx) {
            window.focus(&top.focus, cx);
        }
    }
    for (done, sheet) in finished {
        sheet.fire_dismissed(cx);
        let _ = done.send(());
    }
    if moving {
        window.request_animation_frame();
    }
    shown
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::motion::{Curve, Spring};

    #[test]
    fn a_clamped_spring_arrives_before_it_settles() {
        let spring = Easing::Spring(Spring::new(0.28, 0.62));
        let arrives = arrival(spring);
        assert!(arrives < spring.duration());
        assert!(spring.sample(arrives) >= 1.);
    }

    #[test]
    fn a_curve_arrives_at_its_duration() {
        let curve = Easing::Curve(Curve::LINEAR, Duration::from_millis(167));
        let arrives = arrival(curve);
        assert!(arrives >= Duration::from_millis(166) && arrives <= Duration::from_millis(167));
    }
}
