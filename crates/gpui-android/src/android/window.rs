use super::{
    display::AndroidDisplay,
    hooks::ControlLayer,
    host::Host,
    platform::PlatformState,
    render::{Moving, Owned, RenderThread},
};
use crate::config::HostConfig;
use anyhow::{Result, anyhow};
use futures::StreamExt as _;
use gpui::{
    AnyWindowHandle, Bounds, Capslock, DevicePixels, DispatchEventResult, Edges, GpuSpecs,
    Modifiers, Pixels, PlatformAtlas, PlatformDisplay, PlatformInput, PlatformInputHandler,
    PlatformWindow, Point, PromptButton, PromptLevel, RequestFrameOptions, Scene, Size,
    TextInputStateChange, WindowAppearance, WindowBackgroundAppearance, WindowBounds,
    WindowControlArea, WindowInsets, WindowParams, WindowVisibility, px, size,
};
use gpui_wgpu::{WgpuSurfaceConfig, wgpu};
use raw_window_handle as rwh;
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// `NativeGpuiActivity.textInput` ops: the soft keyboard, and GPUI's focused input changing.
const TEXT_INPUT_SHOW: i32 = 0;
const TEXT_INPUT_HIDE: i32 = 1;
const TEXT_INPUT_FOCUSED: i32 = 2;
const TEXT_INPUT_BLURRED: i32 = 3;
const TEXT_INPUT_CHANGED: i32 = 4;

/// Consecutive presented frames after which content counts as animating, so the display is
/// asked for its top refresh rate. A single redraw (a tap's highlight) does not ask.
const ANIMATING_STREAK: u32 = 2;

/// A UI-thread frame this long drops several refreshes at any rate; it is logged.
const SLOW_FRAME: Duration = Duration::from_millis(100);

/// Redraws in a row after the swapchain refused a frame, before waiting for the next change.
const MAX_REDRAWS: u32 = 4;

#[derive(Default)]
struct Callbacks {
    request_frame: Option<Box<dyn FnMut(RequestFrameOptions)>>,
    input: Option<Box<dyn FnMut(PlatformInput) -> DispatchEventResult>>,
    active_status_change: Option<Box<dyn FnMut(bool)>>,
    visibility_change: Option<Box<dyn FnMut(WindowVisibility)>>,
    resize: Option<Box<dyn FnMut(Size<Pixels>, f32)>>,
    should_close: Option<Box<dyn FnMut() -> bool>>,
    close: Option<Box<dyn FnOnce()>>,
    appearance_changed: Option<Box<dyn FnMut()>>,
    insets_changed: Option<Box<dyn FnMut(WindowInsets)>>,
    back: Option<Box<dyn FnMut()>>,
}

/// Takes the callback in `$slot` out while it runs, so it may replace itself, and puts it back
/// unless it did.
macro_rules! with_callback {
    ($window:expr, $slot:ident, |$callback:ident| $body:expr) => {{
        let taken = $window.callbacks.borrow_mut().$slot.take();
        if let Some(mut $callback) = taken {
            $window.in_gpui(|| $body);
            let mut callbacks = $window.callbacks.borrow_mut();
            if callbacks.$slot.is_none() {
                callbacks.$slot = Some($callback);
            }
        }
    }};
}

/// Everything about one GPUI window. Owned by [`AndroidWindow`]; the platform and the JNI
/// entries hold it weakly.
pub(crate) struct WindowState {
    pub(crate) handle: AnyWindowHandle,
    host: RefCell<Weak<Host>>,
    /// The handle of the activity this window was last shown in.
    shown_in: Cell<i64>,
    /// Draws and presents on its own thread; see [`super::render`].
    renderer: RefCell<RenderThread>,
    /// The first frame GPUI drew since the control layer's batch was last handed to Kotlin, and
    /// when. The batch waits until the render thread has drawn that frame, so hosted controls
    /// move with the pixels around them instead of ahead of them.
    hold_from: Cell<Option<(u64, Instant)>>,
    /// The renderer has a configured surface to draw into.
    configured: Cell<bool>,
    callbacks: RefCell<Callbacks>,
    pub(crate) input_handler: RefCell<Option<PlatformInputHandler>>,
    content_size: Cell<Size<Pixels>>,
    drawable_size: Cell<(i32, i32)>,
    scale: Cell<f32>,
    insets: Cell<(Edges<Pixels>, Edges<Pixels>)>,
    appearance: Cell<WindowAppearance>,
    background_appearance: Cell<WindowBackgroundAppearance>,
    active: Cell<bool>,
    visible: Cell<bool>,
    closed: Cell<bool>,
    frame_requested: Cell<bool>,
    presented: Cell<bool>,
    presented_streak: Cell<u32>,
    /// Frames in a row whose drawing the swapchain refused (out of date, suboptimal, timed out).
    unpresented: Cell<u32>,
    force_render: Cell<bool>,
    /// How many GPUI callbacks this window is inside of. JNI entries that arrive while GPUI is
    /// on the stack (Kotlin calling back during a Rust-initiated call) are dropped or deferred
    /// rather than re-entering it.
    gpui_depth: Cell<u32>,
    pub(crate) input: super::events::InputState,
    control_layer: RefCell<Option<Rc<dyn ControlLayer>>>,
    /// The direct `ByteBuffer` over the control layer's batch storage, and where that storage
    /// was when it was made: re-made only when the storage moves.
    batch_buffer: RefCell<Option<BatchBuffer>>,
    pub(crate) a11y: super::accessibility::A11y,
}

pub(crate) struct BatchBuffer {
    pub(crate) storage: (usize, usize),
    pub(crate) buffer: jni::refs::Global<jni::objects::JByteBuffer<'static>>,
}

impl WindowState {
    pub(crate) fn is_closed(&self) -> bool {
        self.closed.get()
    }

    pub(crate) fn is_active(&self) -> bool {
        self.active.get()
    }

    pub(crate) fn host(&self) -> Option<Rc<Host>> {
        self.host.borrow().upgrade()
    }

    pub(crate) fn insets(&self) -> WindowInsets {
        let (safe_area, ime) = self.insets.get();
        WindowInsets { safe_area, ime }
    }

    pub(crate) fn scale(&self) -> f32 {
        self.scale.get()
    }

    pub(crate) fn in_gpui<R>(&self, f: impl FnOnce() -> R) -> R {
        self.gpui_depth.set(self.gpui_depth.get() + 1);
        let result = f();
        self.gpui_depth.set(self.gpui_depth.get() - 1);
        result
    }

    pub(crate) fn is_in_gpui(&self) -> bool {
        self.gpui_depth.get() > 0
    }

    /// Delivers one input event and returns GPUI's verdict, or `None` when GPUI never saw it:
    /// the window closed, or GPUI is already on the stack.
    pub(crate) fn dispatch_input(&self, input: PlatformInput) -> Option<DispatchEventResult> {
        if self.closed.get() || self.is_in_gpui() {
            return None;
        }
        let mut callback = self.callbacks.borrow_mut().input.take()?;
        let result = self.in_gpui(|| callback(input));
        let mut callbacks = self.callbacks.borrow_mut();
        if callbacks.input.is_none() {
            callbacks.input = Some(callback);
        }
        Some(result)
    }

    fn can_draw(&self) -> bool {
        !self.closed.get() && self.visible.get() && self.configured.get()
    }

    pub(crate) fn set_control_layer(&self, layer: Option<Rc<dyn ControlLayer>>) {
        *self.control_layer.borrow_mut() = layer;
    }

    pub(crate) fn control_layer(&self) -> Option<Rc<dyn ControlLayer>> {
        self.control_layer.borrow().clone()
    }

    pub(crate) fn batch_buffer(&self) -> &RefCell<Option<BatchBuffer>> {
        &self.batch_buffer
    }

    /// GPUI wants a frame: ask Kotlin for the next Choreographer callback.
    pub(crate) fn request_frame(&self) {
        self.frame_requested.set(true);
        if !self.can_draw() {
            return;
        }
        if let Some(host) = self.host() {
            host.request_frame();
        }
    }

    pub(crate) fn force_full_frame(&self) {
        self.force_render.set(true);
        self.request_frame();
    }

    /// One Choreographer frame. Returns whether another one is wanted: GPUI presented (the
    /// next frame tells whether it is still animating) or asked for one while drawing.
    pub(crate) fn frame(&self) -> bool {
        if !self.can_draw() || self.is_in_gpui() {
            return false;
        }
        self.renderer.borrow_mut().check_stalled();
        let report = self.renderer.borrow().take_report();
        self.unpresented.set(report.unpresented);
        if report.unpresented > 0 {
            log::info!(
                "the swapchain did not take a frame ({} in a row); redrawing",
                report.unpresented
            );
        }
        // A frame the swapchain did not take (out of date, suboptimal, timed out) left the old
        // buffer, or none, on screen: draw it again, a few times at most.
        if report.needs_redraw || (1..=MAX_REDRAWS).contains(&report.unpresented) {
            self.force_render.set(true);
        }
        let Some(mut callback) = self.callbacks.borrow_mut().request_frame.take() else {
            return false;
        };
        self.frame_requested.set(false);
        self.presented.set(false);
        let force = self.force_render.replace(false);
        let started = Instant::now();
        self.in_gpui(|| {
            callback(RequestFrameOptions {
                require_presentation: force,
                force_render: force,
                ..Default::default()
            })
        });
        let took = started.elapsed();
        if took >= SLOW_FRAME {
            log::info!(
                "slow frame: {} ms on the UI thread{}",
                took.as_millis(),
                if force { ", full redraw" } else { "" }
            );
        }
        {
            let mut callbacks = self.callbacks.borrow_mut();
            if callbacks.request_frame.is_none() {
                callbacks.request_frame = Some(callback);
            }
        }
        let presented = self.presented.get();
        let streak = if presented {
            self.presented_streak.get().saturating_add(1)
        } else {
            0
        };
        self.presented_streak.set(streak);
        let wants_more = self.frame_requested.get() || presented;
        if let Some(host) = self.host() {
            host.set_high_frame_rate(self.input.is_touching() || streak >= ANIMATING_STREAK);
        }
        wants_more
    }

    /// The render thread finished a frame: hand Kotlin a held batch, or redraw what the
    /// swapchain refused.
    fn rendered(&self) {
        if !self.can_draw() {
            return;
        }
        if self.hold_from.get().is_some() || self.renderer.borrow().wants_frame() {
            if self.renderer.borrow().wants_frame() {
                self.frame_requested.set(true);
            }
            if let Some(host) = self.host() {
                host.request_frame();
            }
        }
    }

    /// Whether the control layer's batch may go to Kotlin now: the render thread drew the frame
    /// it started in, or a newer one.
    pub(crate) fn batch_may_go(&self) -> bool {
        let Some((first, since)) = self.hold_from.get() else {
            return true;
        };
        if self.renderer.borrow().done() < first {
            return false;
        }
        self.hold_from.set(None);
        let held = since.elapsed();
        if held >= SLOW_FRAME {
            log::info!(
                "controls held {} ms for their frame's pixels",
                held.as_millis()
            );
        }
        true
    }

    /// Shows this window in `host`'s activity.
    pub(crate) fn attach(&self, host: &Rc<Host>) {
        *self.host.borrow_mut() = Rc::downgrade(host);
        let moved = self.shown_in.replace(host.handle.get()) != host.handle.get();
        if moved {
            // The old activity's swapchain goes before the new one's surface is configured.
            self.surface_destroyed();
        }
        self.set_visible(host.started.get());
        self.set_active(host.resumed.get());
        self.config_changed(&host.config.get());
        self.surface_changed();
        if moved && let Some(layer) = self.control_layer() {
            layer.reattached();
        }
    }

    /// The activity went away; nothing is drawn until another one attaches.
    pub(crate) fn detach(&self) {
        self.surface_destroyed();
        *self.host.borrow_mut() = Weak::new();
    }

    /// The activity's surface was created or resized: (re)configure the renderer on it and
    /// draw everything at the new size.
    pub(crate) fn surface_changed(&self) {
        let Some(host) = self.host() else {
            return;
        };
        let Some(surface) = host.surface.borrow().clone() else {
            self.surface_destroyed();
            return;
        };
        let (width, height) = host.surface_size.get();
        if width <= 0 || height <= 0 {
            return;
        }
        if !self.configured.get() {
            let result = self
                .renderer
                .borrow()
                .replace_surface(&surface, (width, height));
            match result {
                Ok(()) => {
                    self.configured.set(true);
                    self.drawable_size.set((width, height));
                }
                Err(error) => {
                    log::error!("could not configure the renderer on the new surface: {error:#}");
                    return;
                }
            }
        }
        self.update_geometry(&host);
        self.force_full_frame();
    }

    /// Android is destroying the surface: drop the swapchain now, before `surfaceDestroyed`
    /// returns and the native window goes away. The device and atlas stay for the next surface.
    pub(crate) fn surface_destroyed(&self) {
        if self.configured.replace(false) {
            self.renderer.borrow().unconfigure();
            self.hold_from.set(None);
            log::debug!("surface released");
        }
    }

    fn update_geometry(&self, host: &Host) {
        let config = host.config.get();
        let (width, height) = host.surface_size.get();
        let scale = config.density;
        let content_size = size(
            px(config.to_dp(width as f32)),
            px(config.to_dp(height as f32)),
        );
        self.drawable_size.set((width, height));
        if content_size == self.content_size.get() && scale == self.scale.get() {
            return;
        }
        self.content_size.set(content_size);
        self.scale.set(scale);
        self.force_render.set(true);
        with_callback!(self, resize, |callback| callback(content_size, scale));
    }

    /// Kotlin reported a new configuration: insets, density, night mode.
    pub(crate) fn config_changed(&self, config: &HostConfig) {
        let edges = |edges: crate::config::EdgesPx| Edges {
            top: px(config.to_dp(edges.top)),
            right: px(config.to_dp(edges.right)),
            bottom: px(config.to_dp(edges.bottom)),
            left: px(config.to_dp(edges.left)),
        };
        let insets = (edges(config.safe_area), edges(config.ime));
        if let Some(host) = self.host() {
            self.update_geometry(&host);
        }
        if self.insets.replace(insets) != insets {
            let insets = self.insets();
            with_callback!(self, insets_changed, |callback| callback(insets.clone()));
            self.request_frame();
        }
        let appearance = if config.night {
            WindowAppearance::Dark
        } else {
            WindowAppearance::Light
        };
        if self.appearance.replace(appearance) != appearance {
            with_callback!(self, appearance_changed, |callback| callback());
            self.force_full_frame();
        }
    }

    pub(crate) fn set_active(&self, active: bool) {
        if self.active.replace(active) == active {
            return;
        }
        if !active {
            self.input.reset();
        }
        with_callback!(self, active_status_change, |callback| callback(active));
    }

    /// A stopped activity draws nothing; its surface is usually destroyed too. Coming back
    /// forces a full frame.
    pub(crate) fn set_visible(&self, visible: bool) {
        if self.visible.replace(visible) == visible {
            return;
        }
        if visible {
            self.force_full_frame();
        } else if let Some(host) = self.host() {
            host.set_high_frame_rate(false);
        }
        let visibility = if visible {
            WindowVisibility::Visible
        } else {
            WindowVisibility::Hidden
        };
        with_callback!(self, visibility_change, |callback| callback(visibility));
    }

    /// The activity finished for good (the user left it with back, or closed its task): its
    /// windows close, as iOS closes a disconnected scene's. A later activity asks the app to
    /// reopen one.
    pub(crate) fn activity_finished(&self) {
        self.detach();
        if self.closed.replace(true) {
            return;
        }
        let should_close = self.callbacks.borrow_mut().should_close.take();
        if let Some(mut should_close) = should_close {
            // The activity is already finishing; the answer cannot keep it.
            let _ = self.in_gpui(&mut should_close);
        }
        let close = self.callbacks.borrow_mut().close.take();
        if let Some(close) = close {
            self.in_gpui(close);
        }
    }

    /// Runs one input method op on the focused text input ([`crate::ime::run`]). `None` when
    /// there is none, or GPUI is drawing and must not be re-entered.
    pub(crate) fn ime(&self, op: i32, a: i32, b: i32, text: Option<&str>) -> Option<String> {
        if self.closed.get() || self.is_in_gpui() {
            return None;
        }
        let mut handler = self.input_handler.borrow_mut().take()?;
        let result = self.in_gpui(|| crate::ime::run(&mut Editor(&mut handler), op, a, b, text));
        let mut slot = self.input_handler.borrow_mut();
        if slot.is_none() {
            *slot = Some(handler);
        }
        drop(slot);
        if op >= crate::ime::COMMIT {
            self.request_frame();
        }
        result
    }

    /// The system back gesture or key, when the app enabled its handler.
    pub(crate) fn back(&self) {
        with_callback!(self, back, |callback| callback());
        self.request_frame();
    }
}

/// GPUI's input handler as the input method ops see it.
struct Editor<'a>(&'a mut PlatformInputHandler);

impl crate::ime::Editor for Editor<'_> {
    fn selection(&mut self) -> Option<std::ops::Range<usize>> {
        self.0
            .selected_text_range(false)
            .map(|selection| selection.range)
    }

    fn marked(&mut self) -> Option<std::ops::Range<usize>> {
        self.0.marked_text_range()
    }

    fn text(&mut self, range: std::ops::Range<usize>) -> Option<String> {
        let mut adjusted = None;
        self.0.text_for_range(range, &mut adjusted)
    }

    fn replace(&mut self, range: Option<std::ops::Range<usize>>, text: &str) {
        self.0.replace_text_in_range(range, text);
    }

    fn replace_and_mark(
        &mut self,
        range: Option<std::ops::Range<usize>>,
        text: &str,
        selected: Option<std::ops::Range<usize>>,
    ) {
        self.0.replace_and_mark_text_in_range(range, text, selected);
    }

    fn unmark(&mut self) {
        self.0.unmark_text();
    }
}

pub(crate) fn surface_config(width: i32, height: i32) -> WgpuSurfaceConfig {
    WgpuSurfaceConfig {
        size: size(DevicePixels(width.max(1)), DevicePixels(height.max(1))),
        transparent: false,
        // Mailbox never blocks the UI thread in `get_current_texture` when a frame is still
        // queued; the renderer falls back to FIFO where the surface lacks it.
        preferred_present_mode: Some(wgpu::PresentMode::Mailbox),
    }
}

/// GPUI's handle on a [`WindowState`].
pub(crate) struct AndroidWindow(pub(crate) Rc<WindowState>);

impl AndroidWindow {
    pub(crate) fn new(
        platform: &PlatformState,
        handle: AnyWindowHandle,
        _params: WindowParams,
    ) -> Result<Self> {
        let host = platform
            .host()
            .ok_or_else(|| anyhow!("no activity to show a window in"))?;
        let surface = host
            .surface
            .borrow()
            .clone()
            .ok_or_else(|| anyhow!("the activity has no surface yet"))?;
        let prewarmed = platform.prewarm.borrow_mut().take(&surface);
        let (owned, (width, height)) = match prewarmed {
            Some(prewarmed) => {
                if platform.gpu.borrow().is_none() {
                    *platform.gpu.borrow_mut() = Some(prewarmed.context);
                }
                (Some(Moving(prewarmed.owned)), prewarmed.size)
            }
            None => (None, host.surface_size.get()),
        };
        let shared = platform.gpu.borrow().clone();
        let thread_surface = surface.clone();
        let started = Instant::now();
        let make = move || match owned {
            Some(owned) => Ok(owned),
            None => {
                let owned = Owned::build(shared, &thread_surface, (width, height))?;
                log::info!(
                    "renderer ready in {} ms, made on the render thread",
                    started.elapsed().as_millis()
                );
                Ok(Moving(owned))
            }
        };
        let (wake, mut woken) = futures::channel::mpsc::unbounded::<()>();
        let queued = Arc::new(AtomicBool::new(false));
        let posted = queued.clone();
        let renderer = RenderThread::start(make, surface.clone(), (width, height), move || {
            if !posted.swap(true, Ordering::AcqRel) {
                let _ = wake.unbounded_send(());
            }
        })?;
        if platform.gpu.borrow().is_none() {
            *platform.gpu.borrow_mut() = renderer.context();
        }
        let state = Rc::new(WindowState {
            handle,
            host: RefCell::new(Rc::downgrade(&host)),
            shown_in: Cell::new(host.handle.get()),
            renderer: RefCell::new(renderer),
            hold_from: Cell::new(None),
            configured: Cell::new(true),
            callbacks: RefCell::new(Callbacks::default()),
            input_handler: RefCell::new(None),
            content_size: Cell::new(Size::default()),
            drawable_size: Cell::new((width, height)),
            scale: Cell::new(0.0),
            insets: Cell::new(Default::default()),
            appearance: Cell::new(WindowAppearance::Light),
            background_appearance: Cell::new(WindowBackgroundAppearance::Opaque),
            active: Cell::new(false),
            visible: Cell::new(true),
            closed: Cell::new(false),
            frame_requested: Cell::new(false),
            presented: Cell::new(false),
            presented_streak: Cell::new(0),
            unpresented: Cell::new(0),
            force_render: Cell::new(true),
            gpui_depth: Cell::new(0),
            input: Default::default(),
            control_layer: RefCell::new(None),
            batch_buffer: RefCell::new(None),
            a11y: Default::default(),
        });
        state.config_changed(&host.config.get());
        let weak = Rc::downgrade(&state);
        platform
            .foreground_executor
            .spawn(async move {
                while woken.next().await.is_some() {
                    queued.store(false, Ordering::Release);
                    let Some(state) = weak.upgrade() else {
                        break;
                    };
                    state.rendered();
                }
            })
            .detach();
        Ok(Self(state))
    }
}

impl Drop for AndroidWindow {
    fn drop(&mut self) {
        self.0.closed.set(true);
        self.0.control_layer.borrow_mut().take();
        self.0.batch_buffer.borrow_mut().take();
        self.0.surface_destroyed();
        if let Some(platform) = super::platform::platform_state() {
            platform.show_front_later();
        }
    }
}

impl rwh::HasWindowHandle for AndroidWindow {
    fn window_handle(&self) -> Result<rwh::WindowHandle<'_>, rwh::HandleError> {
        let surface = self
            .0
            .host()
            .and_then(|host| {
                host.surface
                    .borrow()
                    .as_ref()
                    .map(|surface| surface.0.ptr())
            })
            .ok_or(rwh::HandleError::Unavailable)?;
        let raw =
            rwh::RawWindowHandle::AndroidNdk(rwh::AndroidNdkWindowHandle::new(surface.cast()));
        // SAFETY: the host holds a reference on the ANativeWindow while it is its surface.
        Ok(unsafe { rwh::WindowHandle::borrow_raw(raw) })
    }
}

impl rwh::HasDisplayHandle for AndroidWindow {
    fn display_handle(&self) -> Result<rwh::DisplayHandle<'_>, rwh::HandleError> {
        Ok(rwh::DisplayHandle::android())
    }
}

impl PlatformWindow for AndroidWindow {
    fn bounds(&self) -> Bounds<Pixels> {
        Bounds::new(Point::default(), self.0.content_size.get())
    }

    fn is_maximized(&self) -> bool {
        true
    }

    fn window_bounds(&self) -> WindowBounds {
        WindowBounds::Fullscreen(self.bounds())
    }

    fn content_size(&self) -> Size<Pixels> {
        self.0.content_size.get()
    }

    /// The activity decides the window's size; does nothing.
    fn resize(&mut self, _size: Size<Pixels>) {}

    fn scale_factor(&self) -> f32 {
        let scale = self.0.scale.get();
        if scale > 0.0 { scale } else { 1.0 }
    }

    fn appearance(&self) -> WindowAppearance {
        self.0.appearance.get()
    }

    fn display(&self) -> Option<Rc<dyn PlatformDisplay>> {
        let config = self
            .0
            .host()
            .map(|host| host.config.get())
            .unwrap_or_default();
        Some(Rc::new(AndroidDisplay::new(&config)))
    }

    fn mouse_position(&self) -> Point<Pixels> {
        self.0.input.mouse_position()
    }

    fn modifiers(&self) -> Modifiers {
        self.0.input.modifiers()
    }

    fn capslock(&self) -> Capslock {
        self.0.input.capslock()
    }

    fn set_input_handler(&mut self, input_handler: PlatformInputHandler) {
        *self.0.input_handler.borrow_mut() = Some(input_handler);
    }

    fn take_input_handler(&mut self) -> Option<PlatformInputHandler> {
        self.0.input_handler.borrow_mut().take()
    }

    /// GPUI draws its own prompt; the realizer shows Material alerts.
    fn prompt(
        &self,
        _level: PromptLevel,
        _msg: &str,
        _detail: Option<&str>,
        _answers: &[PromptButton],
    ) -> Option<futures::channel::oneshot::Receiver<usize>> {
        None
    }

    /// Only the user brings an activity forward; does nothing.
    fn activate(&self) {}

    fn is_active(&self) -> bool {
        self.0.active.get()
    }

    fn visibility(&self) -> WindowVisibility {
        if self.0.visible.get() {
            WindowVisibility::Visible
        } else {
            WindowVisibility::Hidden
        }
    }

    fn is_hovered(&self) -> bool {
        false
    }

    fn background_appearance(&self) -> WindowBackgroundAppearance {
        self.0.background_appearance.get()
    }

    /// The Recents label is the app's; does nothing.
    fn set_title(&mut self, _title: &str) {}

    fn set_background_appearance(&self, background_appearance: WindowBackgroundAppearance) {
        self.0.background_appearance.set(background_appearance);
    }

    fn minimize(&self) {}

    fn zoom(&self) {}

    fn toggle_fullscreen(&self) {}

    fn is_fullscreen(&self) -> bool {
        true
    }

    fn frame_waker(&self) -> Option<Rc<dyn Fn()>> {
        let window = Rc::downgrade(&self.0);
        Some(Rc::new(move || {
            if let Some(window) = window.upgrade() {
                window.request_frame();
            }
        }))
    }

    fn schedule_frame(&self) {
        self.0.request_frame();
    }

    fn on_request_frame(&self, callback: Box<dyn FnMut(RequestFrameOptions)>) {
        self.0.callbacks.borrow_mut().request_frame = Some(callback);
        self.0.request_frame();
    }

    fn on_input(&self, callback: Box<dyn FnMut(PlatformInput) -> DispatchEventResult>) {
        self.0.callbacks.borrow_mut().input = Some(callback);
    }

    fn on_active_status_change(&self, callback: Box<dyn FnMut(bool)>) {
        self.0.callbacks.borrow_mut().active_status_change = Some(callback);
    }

    fn on_visibility_change(&self, callback: Box<dyn FnMut(WindowVisibility)>) {
        self.0.callbacks.borrow_mut().visibility_change = Some(callback);
    }

    fn on_hover_status_change(&self, _callback: Box<dyn FnMut(bool)>) {}

    fn on_resize(&self, callback: Box<dyn FnMut(Size<Pixels>, f32)>) {
        self.0.callbacks.borrow_mut().resize = Some(callback);
    }

    fn on_moved(&self, _callback: Box<dyn FnMut()>) {}

    fn on_display_changed(&self, _callback: Box<dyn FnMut()>) {}

    /// Called when the activity finishes for good, just before `on_close`. The answer is
    /// ignored: the activity is already going.
    fn on_should_close(&self, callback: Box<dyn FnMut() -> bool>) {
        self.0.callbacks.borrow_mut().should_close = Some(callback);
    }

    fn on_hit_test_window_control(&self, _callback: Box<dyn FnMut() -> Option<WindowControlArea>>) {
    }

    fn on_close(&self, callback: Box<dyn FnOnce()>) {
        self.0.callbacks.borrow_mut().close = Some(callback);
    }

    fn on_appearance_changed(&self, callback: Box<dyn FnMut()>) {
        self.0.callbacks.borrow_mut().appearance_changed = Some(callback);
    }

    fn draw(&self, scene: &Scene) {
        if !self.0.can_draw() {
            log::info!(
                "frame not drawn: visible {}, surface configured {}",
                self.0.visible.get(),
                self.0.configured.get()
            );
            return;
        }
        let seq = self
            .0
            .renderer
            .borrow_mut()
            .submit(scene, self.0.drawable_size.get());
        self.0.presented.set(true);
        if self.0.hold_from.get().is_none() {
            self.0.hold_from.set(Some((seq, Instant::now())));
        }
    }

    fn sprite_atlas(&self) -> Arc<dyn PlatformAtlas> {
        self.0.renderer.borrow().atlas().clone()
    }

    fn is_subpixel_rendering_supported(&self) -> bool {
        false
    }

    fn gpu_specs(&self) -> Option<GpuSpecs> {
        self.0.renderer.borrow().gpu_specs()
    }

    // TODO(android-m4): CursorAnchorInfo through GpuiInputConnection.
    fn update_ime_position(&self, _bounds: Bounds<Pixels>) {}

    fn insets(&self) -> WindowInsets {
        self.0.insets()
    }

    fn on_insets_changed(&self, callback: Box<dyn FnMut(WindowInsets)>) {
        self.0.callbacks.borrow_mut().insets_changed = Some(callback);
    }

    /// The back gesture reaches `callback` while [`Self::set_back_enabled`] is on; otherwise
    /// the system plays its predictive back-to-home.
    fn set_back_handler(&self, callback: Box<dyn FnMut()>) {
        self.0.callbacks.borrow_mut().back = Some(callback);
    }

    fn set_back_enabled(&self, enabled: bool) {
        if let Some(host) = self.0.host() {
            host.set_back_enabled(enabled);
        }
    }

    fn show_soft_keyboard(&self) {
        if let Some(host) = self.0.host() {
            host.activity.text_input(TEXT_INPUT_SHOW);
        }
    }

    fn hide_soft_keyboard(&self) {
        if let Some(host) = self.0.host() {
            host.activity.text_input(TEXT_INPUT_HIDE);
        }
    }

    /// Focus moving into or out of a GPUI text input restarts the input method's connection;
    /// the keyboard shows and hides with it.
    fn text_input_state_changed(&self, change: TextInputStateChange) {
        let op = match change {
            TextInputStateChange::FocusGained => TEXT_INPUT_FOCUSED,
            TextInputStateChange::FocusLost => TEXT_INPUT_BLURRED,
            TextInputStateChange::SelectionChanged | TextInputStateChange::ContentChanged => {
                TEXT_INPUT_CHANGED
            }
        };
        if let Some(host) = self.0.host() {
            host.activity.text_input(op);
        }
    }

    /// GPUI's tree is built only while an accessibility service is on; the realizer mirrors it
    /// into Compose's semantics beside the hosted controls.
    fn a11y_init(&self, callbacks: gpui::A11yCallbacks) {
        self.0.a11y.init(callbacks);
    }

    fn a11y_tree_update(&self, tree_update: gpui::accesskit::TreeUpdate) {
        self.0.a11y.update(tree_update);
    }
}
