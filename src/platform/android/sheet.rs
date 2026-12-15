//! Material 3's modal bottom sheet around a GPUI view. Compose's own sheet is a separate window
//! that cannot show GPUI's pixels, so GPUI draws the sheet and its motion, and Kotlin draws what
//! must sit over the page's hosted controls: the 32% scrim, with a hole where the sheet is, and
//! the back gesture. While a sheet is up, the page's hosted controls are cut off at its top edge
//! ([`occluded`]), so none floats over it.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::time::{Duration, Instant};

use futures_channel::oneshot;
use gpui::{
    AnyElement, AnyView, App, AppContext, Bounds, Context, DispatchPhase, ElementId, Global,
    InteractiveElement, IntoElement, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement,
    Pixels, Render, Styled, Task, Window, WindowId, canvas, div, prelude::FluentBuilder, px,
};

use crate::controls::{Detent, Sheet, SheetError};
use crate::core::element::{ComposedElement, wrapper_element};
use crate::core::motion::{Animation, Curve, Easing, Spring, animate};
use crate::core::theme::Theme;
use crate::core::value::hash_of;
use crate::platform::android::batch::{Kind, Prop};
use crate::platform::android::host::{EventPayload, NativeEvent, NativeHost, occluding};
use crate::platform::android::rules::{sheet_release, sheet_tap};
use crate::platform::android::system::tokens::{MaterialRole, material};

/// Material's sheet: at most 640 dp wide, 28 dp top corners, a 48 dp drag handle row, and at
/// least 72 dp of the page left showing above it.
const MAX_WIDTH: f32 = 640.;
const RADIUS: f32 = 28.;
const HANDLE_ROW: f32 = 48.;
const TOP_GAP: f32 = 72.;

/// A release faster than this, in dp per second downward, dismisses whatever the distance.
const FLING: f32 = 1_000.;
/// Less movement than this, in dp, is a tap on the handle rather than a drag.
const TAP_SLOP: f32 = 4.;
/// How far the back gesture's preview lowers the sheet at full progress, in dp.
const BACK_SHIFT: f32 = 48.;

/// Critically damped, so the sheet never bounces; it leaves faster than it arrives.
const ENTER: Easing = Easing::Spring(Spring::new(0.322_32, 1.));
const EXIT: Easing = Easing::Spring(Spring::new(0.222_14, 1.));
/// Reduce Motion fades instead of sliding.
const FADE: Easing = Easing::Curve(Curve::LINEAR, Duration::from_millis(150));

/// Event channels on the sheet node, as Kotlin's `SheetChannel` numbers them.
const DISMISS: u16 = 0;
const BACK: u16 = 1;

struct Pending {
    sheet: Sheet,
    view: AnyView,
    done: oneshot::Sender<()>,
}

struct Drag {
    /// Pointer y and sheet position when the drag began.
    origin: (f32, f32),
    last: (f32, Instant),
    /// dp per second, downward positive.
    velocity: f32,
}

struct Shown {
    sheet: Sheet,
    view: AnyView,
    done: Option<oneshot::Sender<()>>,
    /// How much of the sheet shows, 0 to 1, moving from `from` to `to` along `motion`.
    from: f32,
    to: f32,
    motion: Option<Animation>,
    drag: Option<Drag>,
    /// The back gesture's progress, 0 to 1.
    back: f32,
}

impl Shown {
    fn position(&self, window: &Window) -> f32 {
        match &self.motion {
            Some(motion) => self.from + (self.to - self.from) * animate(window, motion),
            None => self.to,
        }
    }

    fn move_to(&mut self, to: f32, from: f32, reduced: bool) {
        let easing = if reduced {
            FADE
        } else if to > from {
            ENTER
        } else {
            EXIT
        };
        self.from = from;
        self.to = to;
        self.motion = Some(Animation::new(easing, false).jump_when_reduced());
        self.back = 0.;
    }

    fn closing(&self) -> bool {
        self.to == 0.
    }
}

#[derive(Default)]
struct WindowSheet {
    shown: Option<Shown>,
    waiting: VecDeque<Pending>,
    /// The sheet's bounds as last laid out; empty until it has been once.
    panel: Bounds<Pixels>,
    /// The detents as fractions of the tallest, smallest first, as last laid out.
    stops: Vec<f32>,
    wired: bool,
}

impl WindowSheet {
    fn promote(&mut self) {
        if self.shown.is_some() {
            return;
        }
        if let Some(next) = self.waiting.pop_front() {
            self.panel = Bounds::default();
            self.stops.clear();
            self.shown = Some(Shown {
                sheet: next.sheet,
                view: next.view,
                done: Some(next.done),
                from: 0.,
                to: 0.,
                motion: None,
                drag: None,
                back: 0.,
            });
        }
    }

    /// Ends a sheet whose exit finished, resolving its task, and shows the next.
    fn settle(&mut self, window: &Window) {
        let gone = self.shown.as_ref().is_some_and(|shown| {
            shown.closing() && shown.drag.is_none() && shown.position(window) <= 0.
        }) && self.panel != Bounds::default();
        if gone {
            if let Some(done) = self.shown.take().and_then(|shown| shown.done) {
                let _ = done.send(());
            }
            self.promote();
        }
    }

    fn height(&self) -> f32 {
        f32::from(self.panel.size.height).max(1.)
    }

    fn close(&mut self, window: &Window, reduced: bool) {
        let height = self.height();
        let Some(shown) = self.shown.as_mut().filter(|shown| !shown.closing()) else {
            return;
        };
        let mut from = shown.position(window) - shown.back * BACK_SHIFT / height;
        if reduced {
            // Fade out from the first detent rather than sliding down to it.
            from = from.min(self.stops.first().copied().unwrap_or(1.));
        }
        shown.drag = None;
        shown.move_to(0., from.max(0.), reduced);
    }
}

#[derive(Default)]
struct Sheets {
    windows: HashMap<WindowId, Rc<RefCell<WindowSheet>>>,
    hooked: bool,
}

impl Global for Sheets {}

fn sheet_of(window: &Window, cx: &mut App) -> Rc<RefCell<WindowSheet>> {
    let sheets = cx.default_global::<Sheets>();
    if !std::mem::replace(&mut sheets.hooked, true) {
        // A closing window drops its sheets, and every waiting task resolves.
        cx.on_window_closed(|cx, closed| {
            cx.default_global::<Sheets>().windows.remove(&closed);
        })
        .detach();
    }
    cx.default_global::<Sheets>()
        .windows
        .entry(window.window_handle().window_id())
        .or_default()
        .clone()
}

fn existing(window: &Window, cx: &App) -> Option<Rc<RefCell<WindowSheet>>> {
    cx.try_global::<Sheets>()?
        .windows
        .get(&window.window_handle().window_id())
        .cloned()
}

fn reduced(cx: &App) -> bool {
    Theme::global(cx).reduced_motion
}

pub(crate) fn present<V: Render + 'static>(
    sheet: Sheet,
    window: &mut Window,
    cx: &mut App,
    build: impl FnOnce(&mut Window, &mut Context<V>) -> V + 'static,
) -> Task<Result<(), SheetError>> {
    let view = cx.new(|cx| build(window, cx)).into();
    let (done, finished) = oneshot::channel();
    let state = sheet_of(window, cx);
    {
        let mut state = state.borrow_mut();
        state.waiting.push_back(Pending { sheet, view, done });
        state.promote();
    }
    window.refresh();
    // A window that closes first drops the sender: the sheet is gone all the same.
    cx.spawn(async move |_| {
        let _ = finished.await;
        Ok(())
    })
}

pub(crate) fn dismiss(window: &mut Window, cx: &mut App) {
    if let Some(state) = existing(window, cx) {
        state.borrow_mut().close(window, reduced(cx));
        window.refresh();
    }
}

/// How much of the window the page's hosted controls may cover while a sheet is up: everything
/// above the sheet's top edge.
fn uncovered(window: &Window, cx: &App) -> Option<Bounds<Pixels>> {
    let state = existing(window, cx)?;
    let state = state.borrow();
    state.shown.as_ref()?;
    let viewport = window.viewport_size();
    let top = if state.panel == Bounds::default() {
        viewport.height
    } else {
        state.panel.top() + px(RADIUS)
    };
    Some(Bounds::new(
        gpui::Point::default(),
        gpui::size(viewport.width, top.min(viewport.height)),
    ))
}

/// The page under any sheet: its hosted controls stop at the sheet's top edge.
pub(crate) fn occluded(child: impl IntoElement) -> Occluded {
    Occluded {
        child: child.into_any_element(),
    }
}

pub(crate) struct Occluded {
    child: AnyElement,
}

impl Occluded {
    fn paint(&mut self, _: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let visible = uncovered(window, cx);
        occluding(visible, || self.child.paint(window, cx));
    }
}

wrapper_element!(Occluded);

/// The window's sheet, drawn over the page; nothing while none is up.
pub(crate) fn sheet_layer() -> SheetLayer {
    SheetLayer {
        id: "ng-sheet-layer".into(),
    }
}

pub(crate) struct SheetLayer {
    id: ElementId,
}

impl ComposedElement for SheetLayer {
    fn render(&mut self, window: &mut Window, cx: &mut App) -> AnyElement {
        let Some(state) = existing(window, cx) else {
            return div().into_any_element();
        };
        state.borrow_mut().settle(window);
        let reduced = reduced(cx);
        let laid_out;
        let (view, position, back, height, detents, grabber) = {
            let mut sheet = state.borrow_mut();
            laid_out = sheet.panel != Bounds::default();
            let height = sheet.height();
            // The first frame lays the sheet out unseen; it rises to its first detent once its
            // height is known.
            let first = sheet.stops.first().copied().unwrap_or(1.);
            let Some(shown) = sheet.shown.as_mut() else {
                return div().into_any_element();
            };
            if laid_out && shown.motion.is_none() && shown.to == 0. && shown.drag.is_none() {
                shown.move_to(first, 0., reduced);
            }
            if !laid_out {
                window.request_animation_frame();
            }
            (
                shown.view.clone(),
                shown.position(window),
                shown.back,
                height,
                shown.sheet.detents.clone(),
                shown.sheet.grabber.unwrap_or(true),
            )
        };

        let viewport = window.viewport_size();
        let visible = window.fully_visible_bounds();
        let width = viewport.width.min(px(MAX_WIDTH));
        let left = (viewport.width - width) / 2.;
        let inset = viewport.height - visible.bottom();
        let max_height = viewport.height - visible.top() - px(TOP_GAP);
        let heights: Vec<Pixels> = detents
            .iter()
            .map(|detent| {
                match detent {
                    Detent::Medium => viewport.height * 0.5,
                    Detent::Large => max_height,
                    Detent::Height(content) => {
                        *content + inset + if grabber { px(HANDLE_ROW) } else { px(0.) }
                    }
                }
                .min(max_height)
            })
            .collect();
        // The sheet is as tall as its tallest detent; a lower one shows only its top.
        let rest = heights.iter().copied().fold(px(1.), Pixels::max);
        state.borrow_mut().stops = heights.iter().map(|h| *h / rest).collect();
        let first = heights.first().map_or(1., |h| *h / rest).max(0.01);
        // Reduce Motion fades the sheet in and out at its first detent; drags still move it.
        let (offset, opacity) = if reduced {
            (
                (1. - position.max(first)) * height,
                (position / first).min(1.),
            )
        } else {
            ((1. - position) * height + back * BACK_SHIFT, 1.)
        };
        let record = state.clone();
        let panel = div()
            .id("ng-sheet")
            .absolute()
            .left(left)
            .bottom(px(-offset))
            .w(width)
            .h(rest)
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded_tl(px(RADIUS))
            .rounded_tr(px(RADIUS))
            .bg(material(MaterialRole::SurfaceContainerLow))
            .opacity(if laid_out { opacity } else { 0. })
            .occlude()
            .when(grabber, |panel| panel.child(handle(state.clone())))
            .child(div().flex_1().min_h_0().child(view))
            .child(div().flex_none().h(inset))
            .child(
                canvas(
                    move |bounds, _, _| record.borrow_mut().panel = bounds,
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            );
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(panel)
            .into_any_element()
    }
}

crate::core::element::composed_element!(SheetLayer);

/// The drag handle's row: dragging it moves the sheet between its detents, and a release far or
/// fast enough down dismisses it. A tap steps to the next detent, as Material's handle does.
fn handle(state: Rc<RefCell<WindowSheet>>) -> impl IntoElement {
    div()
        .flex_none()
        .h(px(HANDLE_ROW))
        .w_full()
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .w(px(32.))
                .h(px(4.))
                .rounded(px(2.))
                .bg(material(MaterialRole::OnSurfaceVariant)),
        )
        .child(
            canvas(
                |bounds, _, _| bounds,
                move |_, bounds: Bounds<Pixels>, window, _| drag_events(&state, bounds, window),
            )
            .absolute()
            .size_full(),
        )
}

fn drag_events(state: &Rc<RefCell<WindowSheet>>, bounds: Bounds<Pixels>, window: &mut Window) {
    let down = state.clone();
    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
        if phase != DispatchPhase::Bubble || !bounds.contains(&event.position) {
            return;
        }
        let mut sheet = down.borrow_mut();
        let dragging = sheet.shown.as_ref().is_some_and(|shown| {
            !shown.closing() && (shown.sheet.dismissible || shown.sheet.detents.len() > 1)
        });
        if !dragging {
            return;
        }
        let y = f32::from(event.position.y);
        let height = sheet.height();
        if let Some(shown) = &mut sheet.shown {
            let at = shown.position(window) - shown.back * BACK_SHIFT / height;
            shown.motion = None;
            shown.to = at;
            shown.drag = Some(Drag {
                origin: (y, at),
                last: (y, Instant::now()),
                velocity: 0.,
            });
        }
        cx.stop_propagation();
    });
    let moved = state.clone();
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, _| {
        if phase != DispatchPhase::Bubble {
            return;
        }
        let mut sheet = moved.borrow_mut();
        let height = sheet.height();
        let lowest = sheet.stops.first().copied().unwrap_or(1.);
        let Some(shown) = &mut sheet.shown else {
            return;
        };
        let Some(drag) = &mut shown.drag else {
            return;
        };
        let y = f32::from(event.position.y);
        let now = Instant::now();
        let elapsed = now.duration_since(drag.last.1).as_secs_f32();
        if elapsed > 0. {
            drag.velocity = (y - drag.last.0) / elapsed;
        }
        drag.last = (y, now);
        let floor = if shown.sheet.dismissible { 0. } else { lowest };
        shown.to = (drag.origin.1 - (y - drag.origin.0) / height).clamp(floor, 1.);
        window.refresh();
    });
    let up = state.clone();
    window.on_mouse_event(move |_: &MouseUpEvent, phase, window, cx| {
        if phase != DispatchPhase::Bubble {
            return;
        }
        let mut sheet = up.borrow_mut();
        let stops = sheet.stops.clone();
        let Some(shown) = &mut sheet.shown else {
            return;
        };
        let Some(drag) = shown.drag.take() else {
            return;
        };
        let at = shown.to;
        let tapped = (drag.last.0 - drag.origin.0).abs() < TAP_SLOP;
        let to = if tapped {
            sheet_tap(at, &stops)
        } else {
            sheet_release(at, drag.velocity, FLING, &stops, shown.sheet.dismissible)
        };
        shown.move_to(to, at, reduced(cx));
        window.refresh();
    });
}

/// Writes the sheet's scrim node: shown while a sheet is up, with its hole where the sheet is.
pub(crate) fn sync(window: &mut Window, cx: &mut App) {
    let Some(state) = existing(window, cx) else {
        return;
    };
    let host = NativeHost::get(window, cx);
    let key = hash_of("pelage.android.sheet");
    let node = host.window_node(key, Kind::Sheet);
    let mut sheet = state.borrow_mut();
    if !std::mem::replace(&mut sheet.wired, true) {
        wire(&host, key, &state);
    }
    let panel = sheet.panel;
    let shown = sheet.shown.as_ref().filter(|_| panel != Bounds::default());
    // The scrim is full once the sheet reaches its first detent.
    let first = sheet.stops.first().copied().unwrap_or(1.).max(0.01);
    let fraction = shown.map_or(0., |shown| (shown.position(window) / first).clamp(0., 1.));
    let dismissible = shown.is_some_and(|shown| shown.sheet.dismissible);
    host.props(node, |props| {
        props
            .bool(Prop::Shown, shown.is_some())
            .bool(Prop::Enabled, dismissible)
            .f64(Prop::Value, f64::from(fraction))
            .f64_range(
                Prop::Cutout,
                f64::from(f32::from(panel.left())),
                f64::from(f32::from(panel.right())),
            )
            .f64(Prop::CutoutTop, f64::from(f32::from(panel.top())));
    });
}

fn wire(host: &NativeHost, key: u64, state: &Rc<RefCell<WindowSheet>>) {
    let weak = Rc::downgrade(state);
    let read = Rc::new(|event: &NativeEvent| Box::new(event.clone()) as Box<dyn std::any::Any>);
    let dispatch: crate::core::value::NativeDispatch = Rc::new(move |value, window, cx| {
        let (Some(state), Ok(event)) = (weak.upgrade(), value.downcast::<NativeEvent>()) else {
            return;
        };
        let mut sheet = state.borrow_mut();
        let dismissible = sheet
            .shown
            .as_ref()
            .is_some_and(|shown| shown.sheet.dismissible);
        if !dismissible {
            return;
        }
        match (event.channel, event.payload) {
            (DISMISS, _) => sheet.close(window, reduced(cx)),
            (BACK, EventPayload::Number(progress)) => {
                if let Some(shown) = sheet.shown.as_mut().filter(|shown| !shown.closing()) {
                    shown.back = (progress as f32).clamp(0., 1.);
                }
            }
            _ => return,
        }
        window.refresh();
    });
    for channel in [DISMISS, BACK] {
        host.on_event_channel(
            key,
            key ^ u64::from(channel),
            read.clone(),
            Some(dispatch.clone()),
        );
    }
}
