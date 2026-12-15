use crate::{
    accessibility::Accessibility,
    display::IosDisplay,
    display_link::DisplayLink,
    guard,
    hooks::Observers,
    keyboard::HeldModifiers,
    platform::{PlatformState, platform_state},
    text_input::TextInputSession,
};
use block2::RcBlock;
use gpui::{
    A11yCallbacks, AnyWindowHandle, Bounds, Capslock, DevicePixels, DispatchEventResult, Edges,
    GpuSpecs, Modifiers, Pixels, PlatformAtlas, PlatformDisplay, PlatformInput,
    PlatformInputHandler, PlatformWindow, Point, PromptButton, PromptLevel, RequestFrameOptions,
    Scene, Size, TextInputConfiguration, TextInputStateChange, WindowAppearance,
    WindowBackgroundAppearance, WindowBounds, WindowControlArea, WindowInsets, WindowKind,
    WindowParams, WindowVisibility, px, size,
};
use gpui_apple::metal_renderer::MetalRenderer;
use objc2::{
    ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, msg_send,
    rc::{Retained, Weak as ObjcWeak},
    runtime::{AnyObject, ProtocolObject},
};
use objc2_core_foundation::{CGFloat, CGRect};
use objc2_foundation::{NSArray, NSString};
use objc2_quartz_core::{CAMetalLayer, CATransaction};
use objc2_ui_kit::{
    NSLayoutConstraint, UIAlertAction, UIAlertActionStyle, UIAlertController,
    UIAlertControllerStyle, UIEdgeInsets, UITraitChangeRegistration, UITraitCollection,
    UITraitDisplayScale, UITraitEnvironment, UITraitUserInterfaceStyle, UIUserInterfaceStyle,
    UIView, UIViewController, UIWindow,
};
use raw_window_handle as rwh;
use std::{
    cell::{Cell, RefCell},
    ffi::c_void,
    ptr::NonNull,
    rc::{Rc, Weak},
    sync::Arc,
    time::{Duration, Instant},
};

pub(crate) use crate::view::{GPUIView, GPUIViewController};

/// An input event draws the frame it dirtied right away, at most this often.
const INPUT_FRAME_INTERVAL: Duration = Duration::from_millis(3);
/// A display link tick this soon after an input-driven frame has nothing new to show.
const INPUT_FRAME_SHADOW: Duration = Duration::from_millis(8);

pub(crate) fn appearance_of(traits: &UITraitCollection) -> WindowAppearance {
    // SAFETY: reading a trait has no preconditions.
    match unsafe { traits.userInterfaceStyle() } {
        UIUserInterfaceStyle::Dark => WindowAppearance::Dark,
        _ => WindowAppearance::Light,
    }
}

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
}

/// Everything about one GPUI window. Owned by [`IosWindow`]; UIKit objects reach it through
/// weak references so dropping the GPUI window releases the view, its layer and its display
/// link.
pub(crate) struct WindowState {
    pub(crate) mtm: MainThreadMarker,
    pub(crate) handle: AnyWindowHandle,
    pub(crate) view: Retained<GPUIView>,
    pub(crate) controller: Retained<GPUIViewController>,
    renderer: RefCell<MetalRenderer>,
    display: RefCell<Rc<IosDisplay>>,
    display_link: RefCell<Option<DisplayLink>>,
    callbacks: RefCell<Callbacks>,
    pub(crate) input_handler: RefCell<Option<PlatformInputHandler>>,
    pub(crate) text: TextInputSession,
    content_size: Cell<Size<Pixels>>,
    scale: Cell<f32>,
    safe_area: Cell<Edges<Pixels>>,
    ime: Cell<Edges<Pixels>>,
    appearance: Cell<WindowAppearance>,
    background_appearance: Cell<WindowBackgroundAppearance>,
    active: Cell<bool>,
    visible: Cell<bool>,
    closed: Cell<bool>,
    attached: Cell<bool>,
    /// A dialog window: presented by the app over another window, never the scene's content.
    presented_kind: bool,
    frame_requested: Cell<bool>,
    presented: Cell<bool>,
    force_render: Cell<bool>,
    last_input_frame: Cell<Instant>,
    /// How many GPUI callbacks this window is inside of. UIKit can call back synchronously
    /// from work GPUI starts (a layout pass, a first-responder change); those notifications are
    /// queued instead of re-entering GPUI.
    gpui_depth: Cell<u32>,
    /// Inside `frame`, including the transaction flush that ends it.
    in_frame: Cell<bool>,
    pub(crate) touches: RefCell<collections::HashMap<usize, u64>>,
    pub(crate) next_touch_id: Cell<u64>,
    pub(crate) held_modifiers: Cell<HeldModifiers>,
    pub(crate) capslock: Cell<Capslock>,
    pub(crate) mouse_position: Cell<Point<Pixels>>,
    pub(crate) observers: Observers,
    trait_registration: RefCell<Option<Retained<ProtocolObject<dyn UITraitChangeRegistration>>>>,
    pub(crate) accessibility: RefCell<Option<Rc<Accessibility>>>,
    /// Hosted UIKit views changed in this frame: present it with the CATransaction that
    /// carries their changes, so both show on the same refresh.
    sync_present: Cell<bool>,
    hosted_changed: Cell<bool>,
    /// A zero-width view pinned to the keyboard layout guide. Its layer's presentation frame
    /// is the keyboard's position mid-animation, on the system's own curve.
    keyboard_tracker: RefCell<Option<Retained<UIView>>>,
    keyboard_animating: Cell<bool>,
    /// The drawables were released after a memory warning in the background.
    trimmed: Cell<bool>,
    pub(crate) key_repeat: crate::keyboard::KeyRepeat,
}

impl WindowState {
    pub(crate) fn from_view(view: &UIView) -> Option<Rc<Self>> {
        view.downcast_ref::<GPUIView>()?.state()
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.closed.get()
    }

    pub(crate) fn is_active(&self) -> bool {
        self.active.get()
    }

    pub(crate) fn insets(&self) -> WindowInsets {
        WindowInsets {
            safe_area: self.safe_area.get(),
            ime: self.ime.get(),
        }
    }

    /// Runs `f` now, or on the next main-queue turn when GPUI is on the stack.
    pub(crate) fn notify(self: &Rc<Self>, f: impl FnOnce(&Rc<Self>) + 'static) {
        if self.gpui_depth.get() == 0 {
            f(self);
            return;
        }
        let window = Rc::downgrade(self);
        crate::platform::defer_on_main(move |_| {
            if let Some(window) = window.upgrade() {
                f(&window);
            }
        });
    }

    fn in_gpui<R>(&self, f: impl FnOnce() -> R) -> R {
        self.gpui_depth.set(self.gpui_depth.get() + 1);
        let result = f();
        self.gpui_depth.set(self.gpui_depth.get() - 1);
        result
    }

    /// Delivers one input event and returns GPUI's verdict, or `None` when GPUI never saw it:
    /// the window closed, or GPUI is busy (a nested run loop inside a GPUI callback) and the
    /// event is dropped rather than re-entering it.
    pub(crate) fn dispatch_input(&self, input: PlatformInput) -> Option<DispatchEventResult> {
        if self.closed.get() {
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

    /// Delivers a key and returns whether it should go on to UIKit: GPUI left it unhandled,
    /// or never saw it.
    pub(crate) fn propagates(&self, input: PlatformInput) -> bool {
        self.dispatch_input(input)
            .is_none_or(|result| result.propagate)
    }

    /// After a batch of input: draws the frame it dirtied now, so feedback lands on the next
    /// refresh instead of waiting for a display link tick.
    pub(crate) fn input_frame(self: &Rc<Self>) {
        if self.last_input_frame.get().elapsed() >= INPUT_FRAME_INTERVAL {
            self.last_input_frame.set(Instant::now());
            if self.frame() {
                self.start_display_link();
            }
        }
    }

    /// One frame: GPUI draws and presents if anything is dirty. Returns whether GPUI wants
    /// another tick: it presented, or asked for another frame.
    fn frame(&self) -> bool {
        if self.closed.get() || !self.visible.get() || !self.attached.get() {
            return false;
        }
        let outer = self.in_frame.replace(true);
        let wants_more = self.frame_inner();
        self.in_frame.set(outer);
        wants_more
    }

    fn frame_inner(&self) -> bool {
        self.sample_keyboard();
        // Nothing to draw with yet: the link stops, and registering the callback asks again.
        let Some(mut callback) = self.callbacks.borrow_mut().request_frame.take() else {
            return false;
        };
        self.frame_requested.set(false);
        self.presented.set(false);
        let force = self.force_render.replace(false);
        self.in_gpui(|| {
            callback(RequestFrameOptions {
                require_presentation: force,
                force_render: force,
                ..Default::default()
            })
        });
        {
            let mut callbacks = self.callbacks.borrow_mut();
            if callbacks.request_frame.is_none() {
                callbacks.request_frame = Some(callback);
            }
        }
        if self.hosted_changed.replace(false) {
            let accessibility = self.accessibility.borrow().clone();
            if let Some(accessibility) = accessibility {
                accessibility.hosted_views_changed();
            }
        }
        // Commits the drawable together with any UIKit changes made during the frame, so a
        // hosted UIKit view and the scene under it update in the same refresh.
        CATransaction::flush();
        self.frame_requested.get() || self.presented.get() || self.keyboard_animating.get()
    }

    /// Draws now, inside the UIKit layout pass that changed the view's size, so the frame at
    /// the new size commits with the new bounds and nothing shows stretched.
    pub(crate) fn layout_frame(self: &Rc<Self>) {
        if self.gpui_depth.get() == 0 && self.frame() {
            self.start_display_link();
        }
    }

    /// Draws now if GPUI is dirty, inside the UIKit pass that is running: content that follows
    /// a UIKit view (a list cell as it scrolls) commits in the same transaction as the view.
    pub(crate) fn follow_frame(self: &Rc<Self>) {
        if self.gpui_depth.get() == 0 && !self.in_frame.get() && self.frame() {
            self.start_display_link();
        }
    }

    /// The realizer moved or resized hosted UIKit views in the frame being painted.
    pub(crate) fn sync_next_present(&self) {
        self.sync_present.set(true);
    }

    /// The realizer added, removed, restacked, showed or hid hosted UIKit views in the frame
    /// being painted.
    pub(crate) fn hosted_views_changed(&self) {
        self.sync_present.set(true);
        self.hosted_changed.set(true);
    }

    /// Redraws everything on the next refresh.
    pub(crate) fn force_full_frame(self: &Rc<Self>) {
        self.force_render.set(true);
        self.request_frame();
    }

    fn tick(&self) {
        if !self.frame() {
            self.stop_display_link();
        }
    }

    fn step(&self) {
        if self.last_input_frame.get().elapsed() >= INPUT_FRAME_SHADOW {
            self.tick();
        }
    }

    fn start_display_link(&self) {
        if let Some(link) = self.display_link.borrow().as_ref() {
            link.start();
        }
    }

    fn stop_display_link(&self) {
        if let Some(link) = self.display_link.borrow().as_ref() {
            link.stop();
        }
    }

    fn display_link_running(&self) -> bool {
        self.display_link
            .borrow()
            .as_ref()
            .is_some_and(DisplayLink::is_running)
    }

    /// GPUI wants a frame. An idle window restarts its display link and ticks on the next
    /// main-queue turn rather than waiting up to a refresh for the link's first callback.
    pub(crate) fn request_frame(self: &Rc<Self>) {
        self.frame_requested.set(true);
        if self.closed.get() || !self.visible.get() || self.display_link_running() {
            return;
        }
        self.start_display_link();
        let window = Rc::downgrade(self);
        crate::platform::defer_on_main(move |_| {
            let Some(window) = window.upgrade() else {
                return;
            };
            let just_drew = window.presented.get()
                && window.last_input_frame.get().elapsed() < INPUT_FRAME_SHADOW;
            if !just_drew {
                window.tick();
            }
        });
    }

    fn create_display_link(self: &Rc<Self>) {
        let window = Rc::downgrade(self);
        let link = DisplayLink::new(
            self.mtm,
            self.display.borrow().maximum_frames_per_second(),
            Box::new(move || {
                if let Some(window) = window.upgrade() {
                    window.step();
                }
            }),
        );
        *self.display_link.borrow_mut() = Some(link);
    }

    /// Makes this window the scene's content.
    pub(crate) fn attach(self: &Rc<Self>, scene_window: &UIWindow) {
        if let Some(platform) = platform_state() {
            *self.display.borrow_mut() = platform.display();
            self.active.set(platform.scene_is_active());
            self.visible.set(platform.scene_is_foreground());
        }
        let already_root = scene_window
            .rootViewController()
            .is_some_and(|root| std::ptr::eq(&*root, &**self.controller as &UIViewController));
        if !already_root {
            scene_window.setRootViewController(Some(&self.controller));
        }
        self.attached.set(true);
        self.force_render.set(true);
        self.update_geometry();
        self.update_safe_area();
        self.request_frame();
    }

    /// A presented window's view entered or left a UIKit window: it draws only while shown.
    pub(crate) fn presented_moved(self: &Rc<Self>, shown: bool) {
        if !self.presented_kind || self.closed.get() || self.attached.get() == shown {
            return;
        }
        self.attached.set(shown);
        if !shown {
            self.stop_display_link();
            return;
        }
        if let Some(platform) = platform_state() {
            *self.display.borrow_mut() = platform.display();
            self.active.set(platform.scene_is_active());
            self.visible.set(platform.scene_is_foreground());
        }
        self.force_render.set(true);
        self.request_frame();
    }

    pub(crate) fn is_presented_kind(&self) -> bool {
        self.presented_kind
    }

    pub(crate) fn is_attached(&self) -> bool {
        self.attached.get()
    }

    pub(crate) fn scene_disconnected(self: &Rc<Self>) {
        if self.closed.replace(true) {
            return;
        }
        self.attached.set(false);
        self.stop_display_link();
        self.notify(|window| {
            let should_close = window.callbacks.borrow_mut().should_close.take();
            if let Some(mut should_close) = should_close {
                // The system has already removed the scene; the answer cannot keep it.
                let _ = should_close();
            }
            let close = window.callbacks.borrow_mut().close.take();
            if let Some(close) = close {
                close();
            }
        });
    }

    pub(crate) fn set_active(self: &Rc<Self>, active: bool) {
        if self.active.replace(active) == active {
            return;
        }
        if !active {
            self.held_modifiers.set(HeldModifiers::default());
            self.key_repeat.stop();
        }
        self.notify(move |window| {
            let callback = window.callbacks.borrow_mut().active_status_change.take();
            if let Some(mut callback) = callback {
                callback(active);
                let mut callbacks = window.callbacks.borrow_mut();
                callbacks.active_status_change.get_or_insert(callback);
            }
        });
    }

    /// Background scenes must not touch the GPU: the link stops and `draw` does nothing until
    /// the scene is back in the foreground, which then forces a full frame.
    pub(crate) fn set_visible(self: &Rc<Self>, visible: bool) {
        if self.visible.replace(visible) == visible {
            return;
        }
        if visible {
            if self.trimmed.replace(false) {
                self.update_geometry();
            }
            self.force_render.set(true);
            self.request_frame();
        } else {
            self.stop_display_link();
            self.key_repeat.stop();
            log::debug!("background: display link stopped");
        }
        let visibility = if visible {
            WindowVisibility::Visible
        } else {
            WindowVisibility::Hidden
        };
        self.notify(move |window| {
            let callback = window.callbacks.borrow_mut().visibility_change.take();
            if let Some(mut callback) = callback {
                callback(visibility);
                let mut callbacks = window.callbacks.borrow_mut();
                callbacks.visibility_change.get_or_insert(callback);
            }
        });
    }

    fn view_scale(&self) -> f32 {
        // SAFETY: reading a trait has no preconditions.
        let scale = unsafe { self.view.traitCollection().displayScale() } as f32;
        if scale > 0.0 {
            return scale;
        }
        self.view
            .window()
            .map(|window| window.screen().scale() as f32)
            .unwrap_or(1.0)
    }

    /// Reads the view's size and scale; on a change resizes the drawable and tells GPUI.
    pub(crate) fn update_geometry(self: &Rc<Self>) -> bool {
        let bounds = self.view.bounds();
        let content_size = size(px(bounds.size.width as f32), px(bounds.size.height as f32));
        let scale = self.view_scale();
        if content_size == self.content_size.get() && scale == self.scale.get() {
            return false;
        }
        if !self.visible.get() && self.trimmed.get() {
            // The drawables stay released until the scene is back; `set_visible` restores them.
            return false;
        }
        self.content_size.set(content_size);
        self.scale.set(scale);
        let layer = self.metal_layer();
        self.view.setContentScaleFactor(scale as CGFloat);
        layer.setContentsScale(scale as CGFloat);
        let device_size: Size<DevicePixels> = size(
            ((bounds.size.width * scale as f64).round() as i32).into(),
            ((bounds.size.height * scale as f64).round() as i32).into(),
        );
        log::debug!("resized to {content_size:?} at {scale}x, drawable {device_size:?}");
        self.renderer.borrow_mut().update_drawable_size(device_size);
        self.force_render.set(true);
        self.sync_present.set(true);
        self.notify(move |window| {
            let callback = window.callbacks.borrow_mut().resize.take();
            if let Some(mut callback) = callback {
                callback(content_size, scale);
                let mut callbacks = window.callbacks.borrow_mut();
                callbacks.resize.get_or_insert(callback);
            }
        });
        self.request_frame();
        true
    }

    /// After a memory warning in the background, releases the drawables and path textures
    /// (about three screens of pixels each) by shrinking the drawable. Nothing is drawn; the
    /// first foreground frame restores the size. A visible window keeps them: it needs them.
    pub(crate) fn trim_memory(&self) {
        if self.visible.get() || self.trimmed.get() {
            return;
        }
        let Ok(mut renderer) = self.renderer.try_borrow_mut() else {
            return;
        };
        renderer.update_drawable_size(size(1.into(), 1.into()));
        self.trimmed.set(true);
        self.content_size.set(Size::default());
        log::debug!("memory warning in the background: drawables released");
    }

    fn metal_layer(&self) -> Retained<CAMetalLayer> {
        self.view
            .layer()
            .downcast::<CAMetalLayer>()
            .expect("GPUIView's layerClass is CAMetalLayer")
    }

    pub(crate) fn update_safe_area(self: &Rc<Self>) {
        let UIEdgeInsets {
            top,
            left,
            bottom,
            right,
        } = self.view.safeAreaInsets();
        let edges = Edges {
            top: px(top as f32),
            right: px(right as f32),
            bottom: px(bottom as f32),
            left: px(left as f32),
        };
        if self.safe_area.replace(edges) != edges {
            log::debug!("safe area {edges:?}");
            self.insets_changed();
        }
    }

    fn insets_changed(self: &Rc<Self>) {
        let insets = self.insets();
        self.notify(move |window| {
            let callback = window.callbacks.borrow_mut().insets_changed.take();
            if let Some(mut callback) = callback {
                callback(insets.clone());
                let mut callbacks = window.callbacks.borrow_mut();
                callbacks.insets_changed.get_or_insert(callback);
            }
            window.observers.insets_changed(&insets);
        });
    }

    fn traits_changed(self: &Rc<Self>) {
        let appearance = appearance_of(&self.view.traitCollection());
        if self.appearance.replace(appearance) != appearance {
            // Colors resolved from the appearance are cached in views; redraw all of them.
            self.force_render.set(true);
            self.request_frame();
            self.notify(|window| {
                let callback = window.callbacks.borrow_mut().appearance_changed.take();
                if let Some(mut callback) = callback {
                    callback();
                    let mut callbacks = window.callbacks.borrow_mut();
                    callbacks.appearance_changed.get_or_insert(callback);
                }
            });
        }
        self.view.setNeedsLayout();
    }

    /// Reads the keyboard's top edge from the tracker: the presentation layer while UIKit
    /// animates it, so GPUI content rides the keyboard's own curve frame by frame, else the
    /// model frame. Starts the display link when an animation begins and lets it stop when the
    /// animation ends, so nothing ticks for a keyboard at rest.
    pub(crate) fn sample_keyboard(&self) {
        let Some(tracker) = self.keyboard_tracker.borrow().clone() else {
            return;
        };
        let height = self.view.bounds().size.height;
        let covered = |top: CGFloat| if top >= height { 0.0 } else { height - top };
        let at_rest = covered(tracker.frame().origin.y);
        let layer = tracker.layer();
        let in_flight = layer
            .animationKeys()
            .is_some_and(|keys| keys.count() > 0)
            // SAFETY: the presentation layer is a read-only copy of the layer's current state.
            .then(|| unsafe { layer.presentationLayer() })
            .flatten()
            .map(|presentation| covered(presentation.frame().origin.y));
        // The tracker also animates when the view itself resizes (rotation); only a keyboard
        // moving relative to the view is worth a frame.
        let (covered, animating) = match in_flight {
            Some(now) if (now - at_rest).abs() > 0.5 => (now, true),
            _ => (at_rest, false),
        };
        if animating || self.keyboard_animating.get() {
            log::debug!("keyboard covers {covered:.1} (animating: {animating})");
        }
        self.keyboard_animating.set(animating);
        self.set_keyboard_bottom_now(covered as f32);
    }

    /// The layout pass that moves the tracker: begins sampling if UIKit animated the move.
    pub(crate) fn keyboard_layout_changed(self: &Rc<Self>) {
        let was_animating = self.keyboard_animating.get();
        self.sample_keyboard();
        if self.keyboard_animating.get() && !was_animating {
            self.request_frame();
        }
    }

    fn set_keyboard_bottom_now(&self, bottom: f32) {
        let edges = Edges {
            bottom: px(bottom.max(0.0)),
            ..Edges::default()
        };
        if self.ime.replace(edges) != edges
            && let Some(window) = self.view.state()
        {
            window.insets_changed();
        }
    }

    fn track_keyboard(&self) {
        let tracker = UIView::initWithFrame(UIView::alloc(self.mtm), CGRect::default());
        tracker.setUserInteractionEnabled(false);
        tracker.setTranslatesAutoresizingMaskIntoConstraints(false);
        self.view.addSubview(&tracker);
        let guide = self.view.keyboardLayoutGuide();
        guide.setUsesBottomSafeArea(false);
        let constraints = [
            tracker
                .leadingAnchor()
                .constraintEqualToAnchor(&self.view.leadingAnchor()),
            tracker.widthAnchor().constraintEqualToConstant(0.0),
            tracker
                .bottomAnchor()
                .constraintEqualToAnchor(&self.view.bottomAnchor()),
            tracker
                .topAnchor()
                .constraintEqualToAnchor(&guide.topAnchor()),
        ];
        NSLayoutConstraint::activateConstraints(
            &NSArray::from_retained_slice(&constraints),
            self.mtm,
        );
        *self.keyboard_tracker.borrow_mut() = Some(tracker);
    }

    fn observe(self: &Rc<Self>) {
        self.track_keyboard();

        let window = Rc::downgrade(self);
        let handler = RcBlock::new(
            move |_: NonNull<ProtocolObject<dyn UITraitEnvironment>>,
                  _: NonNull<UITraitCollection>| {
                guard(|| {
                    if let Some(window) = window.upgrade() {
                        window.traits_changed();
                    }
                });
            },
        );
        let traits = trait_array(&[
            UITraitUserInterfaceStyle::class(),
            UITraitDisplayScale::class(),
        ]);
        // SAFETY: `registerForTraitChanges:withHandler:` (UITraitChangeObservable, iOS 17)
        // takes an array of UITraitDefinition classes and a handler block; it returns the
        // registration, which Drop passes back to `unregisterForTraitChanges:`.
        let registration: Retained<ProtocolObject<dyn UITraitChangeRegistration>> = unsafe {
            msg_send![&*self.view, registerForTraitChanges: &*traits, withHandler: &*handler]
        };
        *self.trait_registration.borrow_mut() = Some(registration);
    }

    fn prompt(
        self: &Rc<Self>,
        level: PromptLevel,
        message: &str,
        detail: Option<&str>,
        answers: &[PromptButton],
    ) -> futures::channel::oneshot::Receiver<usize> {
        let (sender, receiver) = futures::channel::oneshot::channel();
        let sender = Rc::new(Cell::new(Some(sender)));
        let alert = UIAlertController::alertControllerWithTitle_message_preferredStyle(
            Some(&NSString::from_str(message)),
            detail.map(NSString::from_str).as_deref(),
            UIAlertControllerStyle::Alert,
            self.mtm,
        );
        for (index, answer) in answers.iter().enumerate() {
            let style = if answer.is_cancel() {
                UIAlertActionStyle::Cancel
            } else if level == PromptLevel::Critical && index == 0 {
                UIAlertActionStyle::Destructive
            } else {
                UIAlertActionStyle::Default
            };
            let sender = sender.clone();
            let handler = RcBlock::new(move |_: NonNull<UIAlertAction>| {
                if let Some(sender) = sender.take() {
                    sender.send(index).ok();
                }
            });
            let action = UIAlertAction::actionWithTitle_style_handler(
                Some(&NSString::from_str(answer.label())),
                style,
                Some(&handler),
                self.mtm,
            );
            alert.addAction(&action);
        }
        let controller = ObjcWeak::from_retained(&self.controller);
        crate::platform::defer_on_main(move |_| {
            if let Some(controller) = controller.load() {
                controller.presentViewController_animated_completion(&alert, true, None);
            }
        });
        receiver
    }
}

pub(crate) fn trait_array(traits: &[&objc2::runtime::AnyClass]) -> Retained<NSArray<AnyObject>> {
    let objects: Vec<&AnyObject> = traits
        .iter()
        // SAFETY: a class is an Objective-C object; the array retains it as one.
        .map(|class| unsafe { &*(*class as *const objc2::runtime::AnyClass).cast::<AnyObject>() })
        .collect();
    NSArray::from_slice(&objects)
}

impl Drop for WindowState {
    fn drop(&mut self) {
        if let Some(registration) = self.trait_registration.take() {
            // SAFETY: the registration came from this view's `registerForTraitChanges:`.
            let _: () =
                unsafe { msg_send![&*self.view, unregisterForTraitChanges: &*registration] };
        }
        self.display_link.take();
        self.accessibility.take();
        self.view.ivars().clear();
        self.controller.clear();
        // A page pushed inside a presented navigation controller is not what was presented:
        // dismissing from it would close the sheet around it.
        let pushed = self
            .controller
            .navigationController()
            .is_some_and(|navigation| {
                navigation
                    .viewControllers()
                    .firstObject()
                    .is_none_or(|root| {
                        !std::ptr::eq(&*root, &**self.controller as &UIViewController)
                    })
            });
        if self.presented_kind
            && !pushed
            && let Some(presenter) = self.controller.presentingViewController()
        {
            presenter.dismissViewControllerAnimated_completion(true, None);
        }
        if let Some(window) = self.view.window() {
            let is_root = window
                .rootViewController()
                .is_some_and(|root| std::ptr::eq(&*root, &**self.controller as &UIViewController));
            if is_root {
                window.setRootViewController(None);
            }
        }
    }
}

/// GPUI's handle on a [`WindowState`].
pub(crate) struct IosWindow(pub(crate) Rc<WindowState>);

impl IosWindow {
    pub(crate) fn new(
        platform: &PlatformState,
        handle: AnyWindowHandle,
        params: WindowParams,
    ) -> Self {
        let mtm = platform.mtm;
        let display = platform.display();
        let initial = display.bounds();
        let transparent = false;
        let state = Rc::new_cyclic(|weak: &Weak<WindowState>| {
            let frame = CGRect::new(
                objc2_core_foundation::CGPoint::new(0.0, 0.0),
                objc2_core_foundation::CGSize::new(
                    initial.size.width.as_f32() as f64,
                    initial.size.height.as_f32() as f64,
                ),
            );
            let view = GPUIView::new(mtm, weak.clone(), frame);
            let controller = GPUIViewController::new(mtm, weak.clone(), &view);
            let layer = view
                .layer()
                .downcast::<CAMetalLayer>()
                .expect("GPUIView's layerClass is CAMetalLayer");
            let mut renderer =
                MetalRenderer::from_layer(platform.renderer_context.clone(), &layer, transparent);
            renderer.set_presents_with_transaction(false);
            let appearance = appearance_of(&view.traitCollection());
            WindowState {
                mtm,
                handle,
                view,
                controller,
                renderer: RefCell::new(renderer),
                display: RefCell::new(display),
                display_link: RefCell::new(None),
                callbacks: RefCell::new(Callbacks::default()),
                input_handler: RefCell::new(None),
                text: TextInputSession::default(),
                content_size: Cell::new(Size::default()),
                scale: Cell::new(0.0),
                safe_area: Cell::new(Edges::default()),
                ime: Cell::new(Edges::default()),
                appearance: Cell::new(appearance),
                background_appearance: Cell::new(WindowBackgroundAppearance::Opaque),
                active: Cell::new(false),
                visible: Cell::new(true),
                closed: Cell::new(false),
                attached: Cell::new(false),
                presented_kind: matches!(params.kind, WindowKind::Dialog),
                frame_requested: Cell::new(false),
                presented: Cell::new(false),
                force_render: Cell::new(true),
                last_input_frame: Cell::new(Instant::now() - INPUT_FRAME_SHADOW),
                gpui_depth: Cell::new(0),
                in_frame: Cell::new(false),
                touches: RefCell::new(Default::default()),
                next_touch_id: Cell::new(1),
                held_modifiers: Cell::new(HeldModifiers::default()),
                capslock: Cell::new(Capslock::default()),
                mouse_position: Cell::new(Point::default()),
                observers: Observers::default(),
                trait_registration: RefCell::new(None),
                accessibility: RefCell::new(None),
                sync_present: Cell::new(false),
                hosted_changed: Cell::new(false),
                keyboard_tracker: RefCell::new(None),
                keyboard_animating: Cell::new(false),
                trimmed: Cell::new(false),
                key_repeat: Default::default(),
            }
        });
        state.create_display_link();
        state.observe();
        state.update_geometry();
        Self(state)
    }
}

impl rwh::HasWindowHandle for IosWindow {
    fn window_handle(&self) -> Result<rwh::WindowHandle<'_>, rwh::HandleError> {
        let view = NonNull::from(&*self.0.view).cast::<c_void>();
        let mut handle = rwh::UiKitWindowHandle::new(view);
        handle.ui_view_controller = Some(NonNull::from(&*self.0.controller).cast::<c_void>());
        // SAFETY: the view and controller live as long as `self`.
        Ok(unsafe { rwh::WindowHandle::borrow_raw(rwh::RawWindowHandle::UiKit(handle)) })
    }
}

impl rwh::HasDisplayHandle for IosWindow {
    fn display_handle(&self) -> Result<rwh::DisplayHandle<'_>, rwh::HandleError> {
        Ok(rwh::DisplayHandle::uikit())
    }
}

impl PlatformWindow for IosWindow {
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

    /// The scene decides the window's size; does nothing.
    fn resize(&mut self, _size: Size<Pixels>) {}

    fn scale_factor(&self) -> f32 {
        let scale = self.0.scale.get();
        if scale > 0.0 { scale } else { 1.0 }
    }

    fn appearance(&self) -> WindowAppearance {
        self.0.appearance.get()
    }

    fn display(&self) -> Option<Rc<dyn PlatformDisplay>> {
        Some(self.0.display.borrow().clone())
    }

    fn mouse_position(&self) -> Point<Pixels> {
        self.0.mouse_position.get()
    }

    fn modifiers(&self) -> Modifiers {
        self.0.held_modifiers.get().modifiers()
    }

    fn capslock(&self) -> Capslock {
        self.0.capslock.get()
    }

    fn set_input_handler(&mut self, input_handler: PlatformInputHandler) {
        *self.0.input_handler.borrow_mut() = Some(input_handler);
    }

    fn take_input_handler(&mut self) -> Option<PlatformInputHandler> {
        self.0.input_handler.borrow_mut().take()
    }

    fn set_text_input_configuration(&mut self, configuration: TextInputConfiguration) {
        crate::text_input::configure(&self.0, configuration);
    }

    fn prompt(
        &self,
        level: PromptLevel,
        msg: &str,
        detail: Option<&str>,
        answers: &[PromptButton],
    ) -> Option<futures::channel::oneshot::Receiver<usize>> {
        Some(self.0.prompt(level, msg, detail, answers))
    }

    /// Only the user brings a scene forward; does nothing.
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

    /// There is no hover over a touch screen window as a whole.
    fn is_hovered(&self) -> bool {
        false
    }

    fn background_appearance(&self) -> WindowBackgroundAppearance {
        self.0.background_appearance.get()
    }

    /// iOS windows have no title bar; the title is kept for the scene's app switcher snapshot
    /// only through the scene's `title`, which iPhone does not show. Does nothing.
    fn set_title(&mut self, _title: &str) {}

    fn set_background_appearance(&self, background_appearance: WindowBackgroundAppearance) {
        self.0.background_appearance.set(background_appearance);
        self.0
            .renderer
            .borrow_mut()
            .update_transparency(background_appearance != WindowBackgroundAppearance::Opaque);
    }

    /// Does nothing: a scene cannot be minimized.
    fn minimize(&self) {}

    /// Does nothing: a scene is always full screen on iPhone.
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

    /// A scene never moves; never called.
    fn on_moved(&self, _callback: Box<dyn FnMut()>) {}

    /// The scene's screen is fixed while it is connected; never called.
    fn on_display_changed(&self, _callback: Box<dyn FnMut()>) {}

    /// Called when the system disconnects the scene, just before `on_close`. The answer is
    /// ignored: the scene is already gone.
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
        if self.0.closed.get() || !self.0.visible.get() {
            log::debug!("draw skipped: the scene is in the background");
            return;
        }
        let mut renderer = self.0.renderer.borrow_mut();
        renderer.set_presents_with_transaction(self.0.sync_present.replace(false));
        renderer.draw(scene);
        self.0.presented.set(true);
    }

    fn sprite_atlas(&self) -> Arc<dyn PlatformAtlas> {
        self.0.renderer.borrow().sprite_atlas().clone()
    }

    fn is_subpixel_rendering_supported(&self) -> bool {
        false
    }

    fn gpu_specs(&self) -> Option<GpuSpecs> {
        None
    }

    /// UIKit asks for the caret through `UITextInput` (`firstRectForRange:`) instead.
    fn update_ime_position(&self, _bounds: Bounds<Pixels>) {}

    fn insets(&self) -> WindowInsets {
        self.0.insets()
    }

    fn on_insets_changed(&self, callback: Box<dyn FnMut(WindowInsets)>) {
        self.0.callbacks.borrow_mut().insets_changed = Some(callback);
    }

    fn show_soft_keyboard(&self) {
        crate::text_input::show_keyboard(&self.0);
    }

    fn hide_soft_keyboard(&self) {
        crate::text_input::hide_keyboard(&self.0);
    }

    fn text_input_state_changed(&self, change: TextInputStateChange) {
        crate::text_input::state_changed(&self.0, change);
    }

    fn a11y_init(&self, callbacks: A11yCallbacks) {
        *self.0.accessibility.borrow_mut() = Some(Accessibility::new(&self.0, callbacks));
    }

    fn a11y_tree_update(&self, tree_update: gpui::accesskit::TreeUpdate) {
        let accessibility = self.0.accessibility.borrow().clone();
        if let Some(accessibility) = accessibility {
            accessibility.update(tree_update);
        }
    }

    /// Frames are computed from the view whenever VoiceOver asks; nothing to update.
    fn a11y_update_window_bounds(&self) {}
}
