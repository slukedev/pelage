use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, ElementId, Global, IntoElement, ParentElement, SharedString, Styled, Task,
    Window, WindowId, div,
};

use crate::core::element::{ComposedElement, composed_element};
use crate::core::motion::Motion;
use crate::core::theme::Theme;
pub use crate::core::toast::ToastPriority;
use crate::core::toast::{Entry, ToastQueue};
use crate::platform::{self, feedback};

pub(crate) type ToastCallback = Rc<dyn Fn(&mut Window, &mut App)>;

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(5);

/// A brief note about something that just happened, with at most one action, such as Undo.
/// Shown by [`native_root`](crate::native_root).
///
/// - macOS: a Liquid Glass capsule (`NSGlassEffectView`), bottom center, moving with the system
///   spring.
/// - iOS: a `UIGlassEffect` capsule at the top center, under the Dynamic Island; a swipe up
///   dismisses it.
/// - Windows: a WinUI `InfoBar`, bottom center.
/// - Linux: an `AdwToast`, sliding up from the bottom.
/// - Android: Material 3's `Snackbar` above the navigation bar and keyboard; a swipe dismisses
///   it, and a timeout lasts at least the user's accessibility "time to take action".
#[derive(Clone)]
pub struct Toast {
    pub(crate) title: SharedString,
    pub(crate) action: Option<(SharedString, ToastCallback)>,
    pub(crate) timeout: Option<Duration>,
    pub(crate) priority: ToastPriority,
}

impl Toast {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            action: None,
            timeout: Some(DEFAULT_TIMEOUT),
            priority: ToastPriority::default(),
        }
    }

    /// The toast's one button; choosing it runs `on` and dismisses the toast.
    pub fn action(
        mut self,
        label: impl Into<SharedString>,
        on: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.action = Some((label.into(), Rc::new(on)));
        self
    }

    /// Five seconds by default; `None` keeps it up until the user closes it. The clock stops
    /// while the pointer is over the toast.
    pub fn timeout(mut self, after: Option<Duration>) -> Self {
        self.timeout = after;
        self
    }

    pub fn priority(mut self, priority: ToastPriority) -> Self {
        self.priority = priority;
        self
    }
}

/// Queues `toast` in this window. One shows at a time; a toast with the same title as one shown
/// or waiting replaces it instead of queueing again.
pub fn show_toast(toast: Toast, window: &mut Window, cx: &mut App) {
    let id = window.window_handle().window_id();
    let toasts = cx.default_global::<Toasts>();
    if !std::mem::replace(&mut toasts.hooked, true) {
        cx.on_window_closed(|cx, closed| {
            if let Some(toasts) = cx.try_global::<Toasts>() {
                if toasts.windows.contains_key(&closed) {
                    cx.global_mut::<Toasts>().windows.remove(&closed);
                }
            }
        })
        .detach();
    }
    let toasts = &mut cx.global_mut::<Toasts>().windows;
    toasts.entry(id).or_default().queue.push(
        Entry {
            title: toast.title,
            priority: toast.priority,
            timeout: toast
                .timeout
                .map(|timeout| platform::toast_timeout(timeout, toast.action.is_some())),
            payload: toast.action,
        },
        Instant::now(),
    );
    arm(window, cx);
    window.refresh();
}

/// Dismisses the toast shown in this window, if any; the next one waiting comes in.
pub fn dismiss_toast(window: &mut Window, cx: &mut App) {
    let id = window.window_handle().window_id();
    if let Some(toasts) = toasts(cx, id) {
        toasts.queue.dismiss(Instant::now());
        arm(window, cx);
        window.refresh();
    }
}

/// Each window's toasts, forgotten with the window, its timer with them.
#[derive(Default)]
struct Toasts {
    windows: HashMap<WindowId, WindowToasts>,
    hooked: bool,
}

impl Global for Toasts {}

#[derive(Default)]
struct WindowToasts {
    queue: ToastQueue<Option<(SharedString, ToastCallback)>>,
    timer: Option<Task<()>>,
    announced: u64,
}

fn toasts(cx: &mut App, id: WindowId) -> Option<&mut WindowToasts> {
    if !cx.has_global::<Toasts>() {
        return None;
    }
    cx.global_mut::<Toasts>().windows.get_mut(&id)
}

/// The window's toasts while `serial` is the one shown: a leaving toast's hooks must not reach
/// the toast that replaced it.
fn showing(cx: &mut App, id: WindowId, serial: u64) -> Option<&mut WindowToasts> {
    toasts(cx, id).filter(|state| state.queue.shown().is_some_and(|s| s.serial == serial))
}

/// Dismisses toast `serial` if it is the one shown; whether it was. A second click on a leaving
/// toast does nothing.
fn close(owner: WindowId, serial: u64, window: &mut Window, cx: &mut App) -> bool {
    let closed =
        toasts(cx, owner).is_some_and(|state| state.queue.dismiss_shown(serial, Instant::now()));
    if closed {
        arm(window, cx);
        window.refresh();
    }
    closed
}

/// One timer per window, for the shown toast's deadline; none while hovered or untimed.
fn arm(window: &mut Window, cx: &mut App) {
    let id = window.window_handle().window_id();
    let Some(state) = toasts(cx, id) else {
        return;
    };
    let Some(deadline) = state.queue.deadline() else {
        state.timer = None;
        return;
    };
    let wait = deadline.saturating_duration_since(Instant::now());
    let timer = window.spawn(cx, async move |cx| {
        cx.background_executor().timer(wait).await;
        let _ = cx.update(|window, cx| {
            let Some(state) = toasts(cx, id) else {
                return;
            };
            // This task is the one being replaced: let it finish rather than drop it mid-poll.
            if let Some(this) = state.timer.take() {
                this.detach();
            }
            if state.queue.expire(Instant::now()) {
                window.refresh();
            }
            arm(window, cx);
        });
    });
    if let Some(state) = toasts(cx, id) {
        state.timer = Some(timer);
    }
}

/// What a platform draws for one toast, and the hooks its controls call.
pub(crate) struct ToastView {
    pub id: ElementId,
    pub title: SharedString,
    pub action: Option<SharedString>,
    /// Untimed toasts carry a close button: nothing else would take them away. Linux draws
    /// `AdwToast`'s, which every toast has.
    #[cfg_attr(target_os = "linux", allow(dead_code))]
    pub closable: bool,
    pub entered: Instant,
    /// When it started leaving; it is drawn until [`Motion::exit`] has run from then.
    pub leaving: Option<Instant>,
    pub reduced_motion: bool,
    pub on_action: ToastCallback,
    pub on_close: ToastCallback,
    pub on_hover: Rc<dyn Fn(bool, &mut Window, &mut App)>,
}

/// The window's toasts over its content; `native_root` puts it last so it draws on top.
pub(crate) fn toast_layer() -> ToastLayer {
    ToastLayer {
        id: "ng-toasts".into(),
    }
}

pub(crate) struct ToastLayer {
    id: ElementId,
}

impl ComposedElement for ToastLayer {
    fn render(&mut self, window: &mut Window, cx: &mut App) -> AnyElement {
        let id = window.window_handle().window_id();
        let now = Instant::now();
        let exit = crate::core::motion::scaled(Motion::native().exit.duration());
        let reduced_motion = Theme::global(cx).reduced_motion;
        let Some(state) = toasts(cx, id) else {
            return div().into_any_element();
        };
        state.queue.settle(exit, now);
        // The platform's exit animation reads its own clock: it may finish before `now` does.
        if state.queue.leaving().is_some() {
            window.request_animation_frame();
        }

        let mut views = Vec::new();
        let mut announce = None;
        if let Some(leaving) = state.queue.leaving() {
            views.push(view(
                id,
                leaving.serial,
                &leaving.entry,
                leaving.since,
                Some(leaving.since),
                reduced_motion,
            ));
        }
        if let Some(shown) = state.queue.shown() {
            views.push(view(
                id,
                shown.serial,
                &shown.entry,
                shown.since,
                None,
                reduced_motion,
            ));
            if state.announced != shown.serial {
                state.announced = shown.serial;
                announce = Some(shown.entry.title.clone());
            }
        }
        if state.queue.is_idle() {
            cx.global_mut::<Toasts>().windows.remove(&id);
        }
        if let Some(title) = announce {
            feedback::announce(&title, window, cx);
        }

        div()
            .absolute()
            .inset_0()
            .children(views.into_iter().map(|view| {
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .flex_col()
                    .justify_end()
                    .items_center()
                    .child(feedback::toast(view, window, cx))
            }))
            .into_any_element()
    }
}

composed_element!(ToastLayer);

fn view(
    owner: WindowId,
    serial: u64,
    entry: &Entry<Option<(SharedString, ToastCallback)>>,
    entered: Instant,
    leaving: Option<Instant>,
    reduced_motion: bool,
) -> ToastView {
    let on_close: ToastCallback = Rc::new(move |window, cx| {
        close(owner, serial, window, cx);
    });
    let action = entry.payload.clone();
    let on_action: ToastCallback = Rc::new(move |window, cx| {
        if close(owner, serial, window, cx) {
            if let Some((_, run)) = &action {
                run(window, cx);
            }
        }
    });
    ToastView {
        id: ElementId::NamedInteger("ng-toast".into(), serial),
        title: entry.title.clone(),
        action: entry.payload.as_ref().map(|(label, _)| label.clone()),
        closable: entry.timeout.is_none(),
        entered,
        leaving,
        reduced_motion,
        on_action,
        on_close,
        on_hover: Rc::new(move |hovered, window, cx| {
            if let Some(state) = showing(cx, owner, serial) {
                state.queue.hover(hovered, Instant::now());
                arm(window, cx);
            }
        }),
    }
}
