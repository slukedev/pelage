//! Material 3's modal bottom sheet, or its full-screen dialog, around a GPUI view. Compose's own
//! sheet is a separate window that cannot show GPUI's pixels, so GPUI draws the sheet, its header
//! and its motion, and Kotlin draws what must sit over the page's hosted controls: the 32% scrim,
//! with a hole where the sheet is, and the back gesture. While a sheet is up, the page's hosted
//! controls are cut off at its top edge ([`occluded`]), so none floats over it.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::time::{Duration, Instant};

use futures_channel::oneshot;
use gpui::{
    AnyElement, AnyView, App, Bounds, DispatchPhase, ElementId, FontWeight, Global,
    InteractiveElement, IntoElement, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement,
    Pixels, StatefulInteractiveElement, Styled, Task, Window, WindowId, canvas, div,
    prelude::FluentBuilder, px,
};

use crate::controls::sheet::{Mount, SheetHandle, SheetMetrics};
use crate::controls::{ButtonBezel, Detent, Sheet, SheetError, SheetStyle, native_button};
use crate::core::element::{ComposedElement, wrapper_element};
use crate::core::motion::material::DEFAULT_SPATIAL;
use crate::core::motion::{Animation, Curve, Easing, Spring, animate};
use crate::core::sheet_pages::{PageStyle, page_stack};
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
/// The header over a sheet's content, and the full-screen dialog's small top app bar.
const HEADER: f32 = 56.;
const APP_BAR: f32 = 64.;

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
const BACK_DONE: u16 = 2;

struct Pending {
    sheet: Sheet,
    handle: SheetHandle,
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
    handle: SheetHandle,
    view: AnyView,
    done: Option<oneshot::Sender<()>>,
    /// How much of the sheet shows, 0 to 1, moving from `from` to `to` along `motion`.
    from: f32,
    to: f32,
    motion: Option<Animation>,
    drag: Option<Drag>,
    /// The back gesture's progress, 0 to 1.
    back: f32,
    /// The back gesture's progress over a pushed page, which it previews popping.
    page_back: f32,
    /// Whether the sheet is on its way out. A sheet that has not risen yet also sits at 0,
    /// so the position alone cannot tell.
    exiting: bool,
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
        self.exiting = to == 0.;
    }

    fn closing(&self) -> bool {
        self.exiting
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
                handle: next.handle,
                view: next.view,
                done: Some(next.done),
                from: 0.,
                to: 0.,
                motion: None,
                drag: None,
                back: 0.,
                page_back: 0.,
                exiting: false,
            });
        }
    }

    /// Ends a sheet whose exit finished and shows the next; the caller resolves what it returns.
    fn settle(&mut self, window: &Window) -> Option<(Sheet, Option<oneshot::Sender<()>>)> {
        let gone = self.shown.as_ref().is_some_and(|shown| {
            shown.closing() && shown.drag.is_none() && shown.position(window) <= 0.
        }) && self.panel != Bounds::default();
        if !gone {
            return None;
        }
        let shown = self.shown.take()?;
        self.promote();
        Some((shown.sheet, shown.done))
    }

    fn height(&self) -> f32 {
        f32::from(self.panel.size.height).max(1.)
    }

    fn close(&mut self, window: &Window, reduced: bool) {
        let height = self.height();
        let Some(shown) = self.shown.as_mut().filter(|shown| !shown.closing()) else {
            return;
        };
        shown.handle.closed();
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

pub(crate) fn present(
    sheet: Sheet,
    handle: SheetHandle,
    view: AnyView,
    window: &mut Window,
    cx: &mut App,
) -> Task<Result<(), SheetError>> {
    let (done, finished) = oneshot::channel();
    let state = sheet_of(window, cx);
    let closer = handle.clone();
    handle.mount(Mount {
        window: window.window_handle(),
        close: Rc::new(move |window, cx| close(&closer, window, cx)),
        changed: None,
    });
    {
        let mut state = state.borrow_mut();
        state.waiting.push_back(Pending {
            sheet,
            handle,
            view,
            done,
        });
        state.promote();
    }
    window.refresh();
    // A window that closes first drops the sender: the sheet is gone all the same.
    cx.spawn(async move |_| {
        let _ = finished.await;
        Ok(())
    })
}

/// Closes `handle`'s sheet: its exit runs if it is up, and a waiting one is dropped at once.
fn close(handle: &SheetHandle, window: &mut Window, cx: &mut App) {
    let Some(state) = existing(window, cx) else {
        return;
    };
    let dropped = {
        let mut state = state.borrow_mut();
        if state
            .shown
            .as_ref()
            .is_some_and(|shown| shown.handle.same(handle))
        {
            state.close(window, reduced(cx));
            None
        } else {
            let at = state
                .waiting
                .iter()
                .position(|pending| pending.handle.same(handle));
            at.and_then(|at| state.waiting.remove(at))
        }
    };
    if let Some(dropped) = dropped {
        dropped.sheet.fire_dismissed(cx);
        let _ = dropped.done.send(());
    }
    window.refresh();
}

pub(crate) fn dismiss_top(window: &mut Window, cx: &mut App) {
    let top = existing(window, cx).and_then(|state| {
        let state = state.borrow();
        state
            .shown
            .as_ref()
            .filter(|shown| !shown.closing())
            .map(|shown| shown.handle.clone())
    });
    if let Some(top) = top {
        close(&top, window, cx);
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
        let settled = state.borrow_mut().settle(window);
        if let Some((sheet, done)) = settled {
            sheet.fire_dismissed(cx);
            if let Some(done) = done {
                let _ = done.send(());
            }
        }
        let reduced = reduced(cx);
        let laid_out;
        let (view, handle, sheet, position, back, page_back, height) = {
            let mut sheet = state.borrow_mut();
            laid_out = sheet.panel != Bounds::default();
            let height = sheet.height();
            // The first frame lays the sheet out unseen; it rises to its first detent once its
            // height is known.
            let first = sheet.stops.first().copied().unwrap_or(1.);
            let Some(shown) = sheet.shown.as_mut() else {
                return div().into_any_element();
            };
            if laid_out
                && shown.motion.is_none()
                && shown.to == 0.
                && !shown.exiting
                && shown.drag.is_none()
            {
                shown.move_to(first, 0., reduced);
            }
            if !laid_out {
                window.request_animation_frame();
            }
            (
                shown.view.clone(),
                shown.handle.clone(),
                shown.sheet.clone(),
                shown.position(window),
                shown.back,
                shown.page_back,
                height,
            )
        };

        let full = sheet.style == SheetStyle::Dialog;
        let grabber = !full && sheet.grabber.unwrap_or(true);
        let chrome = handle.chrome();
        let header = if full {
            px(APP_BAR)
        } else if sheet.has_chrome() || handle.depth() > 0 {
            px(HEADER)
        } else {
            px(0.)
        };
        let viewport = window.viewport_size();
        let visible = window.fully_visible_bounds();
        let width = if full {
            viewport.width
        } else {
            viewport.width.min(px(MAX_WIDTH))
        };
        let left = (viewport.width - width) / 2.;
        let inset = viewport.height - visible.bottom();
        let max_height = if full {
            viewport.height
        } else {
            viewport.height - visible.top() - px(TOP_GAP)
        };
        let around = inset + header + if grabber { px(HANDLE_ROW) } else { px(0.) };
        let detents = if full {
            vec![Detent::Large]
        } else {
            sheet.detents.clone()
        };
        let heights: Vec<Pixels> = detents
            .iter()
            .map(|detent| {
                match detent {
                    Detent::Medium => viewport.height * 0.5,
                    Detent::Large => max_height,
                    Detent::Height(content) => *content + around,
                    Detent::Fit if handle.fit() > 0. => px(handle.fit()) + around,
                    Detent::Fit => max_height,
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
        if handle.set_metrics(SheetMetrics {
            content_width: width,
            max_height: (rest - around).max(px(0.)),
        }) {
            window.refresh();
        }
        let surface = if full {
            material(MaterialRole::Surface)
        } else {
            material(MaterialRole::SurfaceContainerLow)
        };
        // Material's shared axis X between pages, on the default spatial spring.
        let pages = page_stack(
            &handle,
            view,
            PageStyle::Axis { distance: 30. },
            Easing::Spring(Spring::new(DEFAULT_SPATIAL.response, 1.)),
            surface,
            page_back,
            window,
        );
        let record = state.clone();
        let fit = handle.clone();
        let content = div().w_full().child(pages).child(
            canvas(
                move |bounds, window, _| {
                    let before = fit.fit();
                    fit.set_fit(f32::from(bounds.size.height));
                    if (before - fit.fit()).abs() >= 0.5 {
                        window.refresh();
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .size_full(),
        );
        let interactive = !handle.is_closing();
        let panel = div()
            .id("ng-sheet")
            .role(gpui::Role::Dialog)
            .when_some(chrome.title.clone(), |this, title| this.aria_label(title))
            .absolute()
            .left(left)
            .bottom(px(-offset))
            .w(width)
            .h(rest)
            .flex()
            .flex_col()
            .overflow_hidden()
            .when(!full, |panel| {
                panel
                    .rounded_tl(px(RADIUS))
                    .rounded_tr(px(RADIUS))
                    .bg(material(MaterialRole::SurfaceContainerLow))
            })
            .when(full, |panel| panel.bg(material(MaterialRole::Surface)))
            .opacity(if laid_out { opacity } else { 0. })
            .occlude()
            .when(grabber, |panel| panel.child(drag_handle(state.clone())))
            .when(full, |panel| {
                panel.child(app_bar(&handle, &chrome, visible.top(), interactive))
            })
            .when(
                !full && (sheet.has_chrome() || handle.depth() > 0),
                |panel| panel.child(sheet_header(&handle, &chrome, interactive)),
            )
            .child(
                div()
                    .id("ng-sheet-content")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(content),
            )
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

fn title(text: gpui::SharedString, size: f32, weight: FontWeight) -> impl IntoElement {
    div()
        .min_w_0()
        .truncate()
        .text_size(px(size))
        .font_weight(weight)
        .text_color(material(MaterialRole::OnSurface))
        .child(text)
}

/// The title and, under it, the subtitle, as a top app bar's title slot holds them.
fn titles(
    text: Option<gpui::SharedString>,
    subtitle: Option<gpui::SharedString>,
    size: f32,
    weight: FontWeight,
) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .children(text.map(|text| title(text, size, weight)))
        .children(subtitle.map(|subtitle| {
            div()
                .min_w_0()
                .truncate()
                .text_size(px(14.))
                .text_color(material(MaterialRole::OnSurfaceVariant))
                .child(subtitle)
        }))
}

/// The back arrow a pushed page leads with, as a top app bar's navigation icon.
fn back_button(handle: &SheetHandle) -> impl IntoElement {
    let handle = handle.clone();
    native_button("ng-sheet-back", "")
        .symbol("arrow.left")
        .accessible_label("Back")
        .bezel_style(ButtonBezel::Toolbar)
        .on_click(move |_, _, cx| handle.pop_page(cx))
}

/// A sheet's header: Cancel, the title, and the primary action as a filled button; on a pushed
/// page, the back arrow and the page's title. The title is centered between the buttons, and
/// leads after the back arrow.
fn sheet_header(
    handle: &SheetHandle,
    chrome: &crate::controls::sheet::Chrome,
    interactive: bool,
) -> impl IntoElement {
    if let Some(entry) = handle.top_page() {
        let close = entry.page.cancel.clone().map(|label| {
            let handle = handle.clone();
            native_button("ng-sheet-cancel", label.to_string())
                .bezel_style(ButtonBezel::Toolbar)
                .on_click(move |_, window, cx| handle.request_dismiss(true, window, cx))
        });
        let primary = entry.page.primary.clone().map(|label| {
            let handle = handle.clone();
            native_button("ng-sheet-primary", label.to_string())
                .default_button(interactive)
                .enabled(entry.page.primary_enabled)
                .on_click(move |_, window, cx| handle.activate_primary(window, cx))
        });
        return div()
            .flex_none()
            .h(px(HEADER))
            .px(px(4.))
            .flex()
            .items_center()
            .gap(px(4.))
            .when(entry.page.can_pop, |this| this.child(back_button(handle)))
            .child(div().flex_1().min_w_0().child(titles(
                Some(entry.page.title),
                entry.page.subtitle,
                16.,
                FontWeight::MEDIUM,
            )))
            .children(close)
            .children(primary)
            .child(div().w(px(8.)));
    }
    let cancel = chrome.cancel.clone().map(|label| {
        let handle = handle.clone();
        native_button("ng-sheet-cancel", label.to_string())
            .bezel_style(ButtonBezel::Toolbar)
            .on_click(move |_, window, cx| handle.request_dismiss(true, window, cx))
    });
    let primary = chrome.primary.clone().map(|label| {
        let handle = handle.clone();
        native_button("ng-sheet-primary", label.to_string())
            .default_button(interactive)
            .enabled(chrome.primary_enabled)
            .on_click(move |_, window, cx| handle.activate_primary(window, cx))
    });
    div()
        .relative()
        .flex_none()
        .h(px(HEADER))
        .px(px(12.))
        .flex()
        .items_center()
        .children(cancel)
        .child(div().flex_1())
        .children(primary)
        .when(chrome.title.is_some(), |this| {
            this.child(
                div()
                    .absolute()
                    .inset_0()
                    .px(px(96.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(titles(
                        chrome.title.clone(),
                        chrome.subtitle.clone(),
                        16.,
                        FontWeight::MEDIUM,
                    )),
            )
        })
}

/// The full-screen dialog's top app bar: close, the title, and the primary action as a text
/// button; on a pushed page, the back arrow and the page's title.
fn app_bar(
    handle: &SheetHandle,
    chrome: &crate::controls::sheet::Chrome,
    top: Pixels,
    interactive: bool,
) -> impl IntoElement {
    let page = handle.top_page();
    // A pushed page keeps its own close and action; without them it shows only back.
    let (cancel, cancel_done) = match &page {
        Some(entry) => (entry.page.cancel.clone(), entry.page.cancel_done),
        None => (
            chrome
                .cancel
                .clone()
                .or_else(|| chrome.dismissible.then(|| "Close".into())),
            chrome.cancel_done,
        ),
    };
    let close = cancel.map(|label| {
        let handle = handle.clone();
        native_button("ng-sheet-cancel", "")
            .symbol(if cancel_done { "checkmark" } else { "xmark" })
            .accessible_label(label)
            .bezel_style(ButtonBezel::Toolbar)
            .on_click(move |_, window, cx| handle.request_dismiss(true, window, cx))
    });
    let back = page
        .as_ref()
        .is_some_and(|entry| entry.page.can_pop)
        .then(|| back_button(handle));
    let (primary_label, primary_enabled) = match &page {
        Some(entry) => (entry.page.primary.clone(), entry.page.primary_enabled),
        None => (chrome.primary.clone(), chrome.primary_enabled),
    };
    let primary = primary_label.map(|label| {
        let handle = handle.clone();
        native_button("ng-sheet-primary", label.to_string())
            .bezel_style(ButtonBezel::Toolbar)
            .enabled(primary_enabled && interactive)
            .on_click(move |_, window, cx| handle.activate_primary(window, cx))
    });
    let (text, subtitle) = match page {
        Some(entry) => (Some(entry.page.title), entry.page.subtitle),
        None => (chrome.title.clone(), chrome.subtitle.clone()),
    };
    div().flex_none().pt(top).child(
        div()
            .h(px(APP_BAR))
            .px(px(4.))
            .flex()
            .items_center()
            .gap(px(4.))
            .children(back)
            .children(close)
            .child(div().flex_1().min_w_0().pl(px(12.)).child(titles(
                text,
                subtitle,
                22.,
                FontWeight::NORMAL,
            )))
            .children(primary)
            .child(div().w(px(8.))),
    )
}

/// The drag handle's row: dragging it moves the sheet between its detents, and a release far or
/// fast enough down dismisses it. A tap steps to the next detent, as Material's handle does.
fn drag_handle(state: Rc<RefCell<WindowSheet>>) -> impl IntoElement {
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
            !shown.closing() && (shown.handle.hears_dismissal() || shown.sheet.detents.len() > 1)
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
        let floor = if shown.handle.hears_dismissal() {
            0.
        } else {
            lowest
        };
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
        let heard = shown.handle.hears_dismissal();
        let to = if tapped {
            sheet_tap(at, &stops)
        } else {
            sheet_release(at, drag.velocity, FLING, &stops, heard)
        };
        // A sheet with edits springs back and asks the content.
        let ask = to == 0. && !shown.handle.closes_freely();
        let to = if ask {
            stops.first().copied().unwrap_or(1.)
        } else {
            to
        };
        if to == 0. {
            shown.handle.closed();
        }
        shown.move_to(to, at, reduced(cx));
        let handle = shown.handle.clone();
        drop(sheet);
        if ask {
            handle.request_dismiss(false, window, cx);
        }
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
    let dismissible = shown.is_some_and(|shown| shown.handle.hears_dismissal());
    // A full-screen dialog's hole reaches past the top, so its rounding shows nothing.
    let top = shown.map_or(panel.top(), |shown| {
        if shown.sheet.style == SheetStyle::Dialog {
            panel.top() - px(RADIUS)
        } else {
            panel.top()
        }
    });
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
            .f64(Prop::CutoutTop, f64::from(f32::from(top)));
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
        let Some(shown) = sheet.shown.as_mut().filter(|shown| !shown.closing()) else {
            return;
        };
        let paged = shown.handle.can_go_back();
        if !paged && !shown.handle.hears_dismissal() {
            return;
        }
        match (event.channel, event.payload) {
            // Back over a pushed page pops it.
            (BACK_DONE, _) if paged => {
                shown.page_back = 0.;
                let handle = shown.handle.clone();
                drop(sheet);
                handle.pop_page(cx);
            }
            (DISMISS, _) | (BACK_DONE, _) if shown.handle.hears_dismissal() => {
                shown.back = 0.;
                let handle = shown.handle.clone();
                drop(sheet);
                handle.request_dismiss(false, window, cx);
            }
            (BACK, EventPayload::Number(progress)) if paged => {
                shown.page_back = (progress as f32).clamp(0., 1.);
            }
            // Back previews only what it would close; a sheet with edits asks instead.
            (BACK, EventPayload::Number(progress)) if shown.handle.closes_freely() => {
                shown.back = (progress as f32).clamp(0., 1.);
            }
            _ => return,
        }
        window.refresh();
    });
    for channel in [DISMISS, BACK, BACK_DONE] {
        host.on_event_channel(
            key,
            key ^ u64::from(channel),
            read.clone(),
            Some(dispatch.clone()),
        );
    }
}
