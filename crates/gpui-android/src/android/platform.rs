use super::{
    dispatcher::AndroidDispatcher,
    display::AndroidDisplay,
    host::Host,
    prewarm::Prewarm,
    text_system,
    window::{AndroidWindow, WindowState},
};
use crate::url::{DEFAULT_SCHEMES, allowed_scheme};
use anyhow::{Result, anyhow};
use collections::HashMap;
use futures::channel::oneshot;
use gpui::{
    Action, ActivityGuard, AnyWindowHandle, AppLifecyclePhase, BackgroundExecutor, ClipboardItem,
    CursorStyle, ForegroundExecutor, GestureTuning, KeybindingKeystroke, Keymap, Keystroke, Menu,
    MenuItem, PathPromptOptions, Platform, PlatformDisplay, PlatformGestures,
    PlatformKeyboardLayout, PlatformKeyboardMapper, PlatformTextSystem, PlatformWindow,
    ScrollPhysics, Task, ThermalState, WindowAppearance, WindowParams, px,
};
use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    rc::{Rc, Weak},
    sync::Arc,
    time::Duration,
};

thread_local! {
    static PLATFORM: RefCell<Weak<PlatformState>> = const { RefCell::new(Weak::new()) };
}

/// The platform state, for JNI entries that GPUI does not call.
pub(crate) fn platform_state() -> Option<Rc<PlatformState>> {
    PLATFORM.with(|platform| platform.borrow().upgrade())
}

type Callback<T> = RefCell<Option<Box<T>>>;

pub(crate) struct PlatformState {
    background_executor: BackgroundExecutor,
    pub(crate) foreground_executor: ForegroundExecutor,
    text_system: Arc<gpui_wgpu::CosmicTextSystem>,
    pub(crate) gpu: gpui_wgpu::GpuContext,
    /// The activity GPUI's windows are shown in: the newest one that registered.
    host: RefCell<Option<Rc<Host>>>,
    windows: RefCell<Vec<Weak<WindowState>>>,
    finish_launching: Callback<dyn FnOnce()>,
    launched: Cell<bool>,
    /// GPUI panics if it cannot resolve a font, so it launches only once the system fonts are
    /// loaded.
    fonts_ready: Cell<bool>,
    reopen: Callback<dyn FnMut()>,
    lifecycle: Callback<dyn FnMut(AppLifecyclePhase)>,
    memory_warning: Callback<dyn FnMut()>,
    keyboard_mapper: Rc<AndroidKeyboardMapper>,
    /// The first window's renderer, made on a worker before GPUI launches.
    pub(crate) prewarm: RefCell<Prewarm>,
}

impl PlatformState {
    pub(crate) fn host(&self) -> Option<Rc<Host>> {
        self.host.borrow().clone()
    }

    pub(crate) fn display(&self) -> Rc<AndroidDisplay> {
        let config = self
            .host()
            .map(|host| host.config.get())
            .unwrap_or_default();
        Rc::new(AndroidDisplay::new(&config))
    }

    pub(crate) fn live_windows(&self) -> Vec<Rc<WindowState>> {
        let mut windows = self.windows.borrow_mut();
        windows.retain(|window| window.strong_count() > 0);
        windows.iter().filter_map(Weak::upgrade).collect()
    }

    /// The window on screen: the newest open one.
    pub(crate) fn front_window(&self) -> Option<Rc<WindowState>> {
        self.live_windows()
            .into_iter()
            .rev()
            .find(|window| !window.is_closed())
    }

    /// `host`'s surface is going away: every window shown in it lets go of it, not only the
    /// front one.
    pub(crate) fn release_surface_of(&self, host: &Rc<Host>) {
        for window in self.live_windows() {
            if window.host().is_some_and(|shown| Rc::ptr_eq(&shown, host)) {
                window.surface_destroyed();
            }
        }
    }

    /// Shows the front window in the current activity on a later turn, after the window in
    /// front of it closed or failed to open. Later, because GPUI is mid-update then and the
    /// window's callbacks re-enter it.
    pub(crate) fn show_front_later(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.foreground_executor
            .spawn(async move {
                let Some(state) = weak.upgrade() else {
                    return;
                };
                if let (Some(host), Some(window)) = (state.host(), state.front_window()) {
                    window.attach(&host);
                }
            })
            .detach();
    }

    /// Runs `f` with a callback taken out of its slot, so the callback may register another.
    fn with_callback<T: ?Sized>(slot: &Callback<T>, f: impl FnOnce(&mut T)) {
        let Some(mut callback) = slot.borrow_mut().take() else {
            return;
        };
        f(&mut callback);
        let mut slot = slot.borrow_mut();
        if slot.is_none() {
            *slot = Some(callback);
        }
    }

    /// Whether `host` is the activity GPUI's windows show in.
    pub(crate) fn is_current(&self, host: &Rc<Host>) -> bool {
        self.host
            .borrow()
            .as_ref()
            .is_some_and(|current| Rc::ptr_eq(current, host))
    }

    /// A new activity registered, or an older one started again while another was current: it
    /// becomes the one GPUI's windows show in.
    pub(crate) fn attach_host(&self, host: Rc<Host>) {
        *self.host.borrow_mut() = Some(host.clone());
        if let Some(window) = self.front_window() {
            window.attach(&host);
        }
    }

    /// The activity was destroyed: windows let go of its surface; the process lives on and a
    /// later activity takes over.
    pub(crate) fn detach_host(self: &Rc<Self>, host: &Rc<Host>) {
        let current = self.host.borrow().clone();
        if current
            .as_ref()
            .is_some_and(|current| Rc::ptr_eq(current, host))
        {
            self.host.borrow_mut().take();
            for window in self.live_windows() {
                window.detach();
            }
            // Another instance of the activity is still alive (a second one was launched into
            // another task): the windows move back to it.
            if let Some(next) = super::host::all()
                .into_iter()
                .filter(|other| !Rc::ptr_eq(other, host))
                .max_by_key(|other| other.started.get())
            {
                self.attach_host(next.clone());
                if next.has_surface() {
                    self.surface_ready(&next);
                }
            }
        }
    }

    /// The activity's surface exists. GPUI launches on the first one, so the app's first
    /// window can create its renderer at once; a later activity reattaches the front window,
    /// or asks the app to reopen one.
    pub(crate) fn surface_ready(self: &Rc<Self>, host: &Rc<Host>) {
        self.start_prewarm(host);
        if self.try_launch() {
            return;
        }
        if self.launched.get() && self.front_window().is_none() {
            Self::with_callback(&self.reopen, |callback| callback());
        }
        if let Some(window) = self.front_window() {
            window.attach(host);
            window.surface_changed();
        }
    }

    fn can_launch(&self) -> bool {
        self.fonts_ready.get()
            && self.host().is_some_and(|host| host.has_surface())
            && !self.prewarm.borrow().is_running()
    }

    /// Before the first window exists, starts making its renderer on a worker; GPUI launches
    /// when it is ready.
    fn start_prewarm(self: &Rc<Self>, host: &Host) {
        if self.launched.get() || self.gpu.borrow().is_some() {
            return;
        }
        let Some(surface) = host.surface.borrow().clone() else {
            return;
        };
        let (width, height) = host.surface_size.get();
        if width <= 0 || height <= 0 {
            return;
        }
        let (sender, receiver) = oneshot::channel::<()>();
        let started = self.prewarm.borrow_mut().start(
            &surface,
            super::window::surface_config(width, height),
            move || {
                let _ = sender.send(());
            },
        );
        let Some(run) = started else {
            return;
        };
        let weak = Rc::downgrade(self);
        self.foreground_executor
            .spawn(async move {
                let _ = receiver.await;
                if let Some(state) = weak.upgrade() {
                    state.prewarm.borrow_mut().finish_run(run);
                    state.try_launch();
                }
            })
            .detach();
    }

    /// The activity's surface is going away: a renderer still being made on it is finished and
    /// dropped first, so no swapchain outlives the native window.
    pub(crate) fn surface_lost(&self, surface: usize) {
        self.prewarm.borrow_mut().surface_lost(surface);
    }

    /// Runs GPUI's launch callback once fonts and a surface are both there. Returns whether it
    /// ran now.
    fn try_launch(&self) -> bool {
        if !self.can_launch() {
            return false;
        }
        let Some(launch) = self.finish_launching.borrow_mut().take() else {
            return false;
        };
        self.launched.set(true);
        launch();
        if let (Some(host), Some(window)) = (self.host(), self.front_window()) {
            window.attach(&host);
        }
        true
    }

    pub(crate) fn lifecycle_changed(&self, phase: AppLifecyclePhase) {
        for window in self.live_windows() {
            match phase {
                AppLifecyclePhase::Active => window.set_active(true),
                AppLifecyclePhase::Inactive => window.set_active(false),
                AppLifecyclePhase::Foreground => window.set_visible(true),
                AppLifecyclePhase::Background => window.set_visible(false),
            }
        }
        Self::with_callback(&self.lifecycle, |callback| callback(phase));
        super::lifecycle::changed(phase);
    }

    pub(crate) fn memory_warning(&self) {
        Self::with_callback(&self.memory_warning, |callback| callback());
    }
}

/// GPUI's platform on Android phones, foldables and tablets.
///
/// [`Platform::run`] returns at once: Android owns the main loop. The launch callback runs when
/// the first activity's surface exists and the system fonts are loaded, so the app's first
/// window can draw text immediately.
pub struct AndroidPlatform(pub(crate) Rc<PlatformState>);

impl AndroidPlatform {
    /// Must be called on the UI thread, which becomes GPUI's main thread.
    pub fn new(_headless: bool) -> Self {
        let dispatcher = Arc::new(
            AndroidDispatcher::new().expect("GPUI's dispatcher needs the UI thread's looper"),
        );
        let background_executor = BackgroundExecutor::new(dispatcher.clone());
        let foreground_executor = ForegroundExecutor::new(dispatcher);
        let text_system = text_system::new();
        let state = Rc::new(PlatformState {
            background_executor: background_executor.clone(),
            foreground_executor: foreground_executor.clone(),
            text_system: text_system.clone(),
            gpu: Default::default(),
            host: RefCell::new(None),
            windows: RefCell::new(Vec::new()),
            finish_launching: RefCell::new(None),
            launched: Cell::new(false),
            fonts_ready: Cell::new(false),
            reopen: RefCell::new(None),
            lifecycle: RefCell::new(None),
            memory_warning: RefCell::new(None),
            keyboard_mapper: Rc::new(AndroidKeyboardMapper),
            prewarm: RefCell::new(Prewarm::Idle),
        });
        PLATFORM.with(|platform| *platform.borrow_mut() = Rc::downgrade(&state));
        let weak = Rc::downgrade(&state);
        text_system::load_system_fonts(
            text_system,
            &background_executor,
            &foreground_executor,
            move || {
                if let Some(state) = weak.upgrade() {
                    state.fonts_ready.set(true);
                    state.try_launch();
                }
            },
        );
        Self(state)
    }

    fn not_supported<T>(what: &str) -> oneshot::Receiver<Result<T>> {
        let (sender, receiver) = oneshot::channel();
        sender
            .send(Err(anyhow!("{what} is not available on Android yet")))
            .ok();
        receiver
    }
}

/// Opens `url` in the app that handles it, if its scheme is one of `schemes` and none Android
/// refuses (`intent:`, `file:`, `content:` and the like). Kotlin parses the link again and
/// opens it only if both parsers agree. Returns whether an app took it. Main thread only.
pub fn open_url_allowing(url: &str, schemes: &[&str]) -> bool {
    let Some(scheme) = allowed_scheme(url, schemes) else {
        log::warn!("open_url: refused a link by its scheme");
        return false;
    };
    let Some(host) = platform_state().and_then(|state| state.host()) else {
        return false;
    };
    host.activity.open_url(url, &scheme)
}

impl Platform for AndroidPlatform {
    fn background_executor(&self) -> BackgroundExecutor {
        self.0.background_executor.clone()
    }

    fn foreground_executor(&self) -> ForegroundExecutor {
        self.0.foreground_executor.clone()
    }

    fn text_system(&self) -> Arc<dyn PlatformTextSystem> {
        self.0.text_system.clone()
    }

    /// Returns at once. The launch callback runs when the first activity has a surface, the
    /// system fonts are loaded and the first renderer is made.
    fn run(&self, on_finish_launching: Box<dyn FnOnce()>) {
        *self.0.finish_launching.borrow_mut() = Some(on_finish_launching);
        self.0.try_launch();
    }

    /// Finishes the activity and removes its task; the process is Android's to end.
    fn quit(&self) {
        if let Some(host) = self.0.host() {
            host.activity.finish_task();
        }
    }

    /// Does nothing: an Android app does not relaunch itself.
    fn restart(&self, _binary_path: Option<PathBuf>, _arguments: Vec<std::ffi::OsString>) {}

    /// Does nothing: only the user brings an app to the foreground.
    fn activate(&self, _ignoring_other_apps: bool) {}

    /// Does nothing: apps do not hide themselves on Android.
    fn hide(&self) {}

    fn hide_other_apps(&self) {}

    fn unhide_other_apps(&self) {}

    fn displays(&self) -> Vec<Rc<dyn PlatformDisplay>> {
        vec![self.0.display()]
    }

    fn primary_display(&self) -> Option<Rc<dyn PlatformDisplay>> {
        Some(self.0.display())
    }

    /// The activity reports display changes as configuration changes, which resize the window.
    fn on_displays_changed(&self, _callback: Box<dyn FnMut()>) {}

    fn active_window(&self) -> Option<AnyWindowHandle> {
        self.0
            .front_window()
            .filter(|window| window.is_active())
            .map(|window| window.handle)
    }

    fn window_stack(&self) -> Option<Vec<AnyWindowHandle>> {
        Some(
            self.0
                .live_windows()
                .iter()
                .rev()
                .map(|window| window.handle)
                .collect(),
        )
    }

    /// The new window fills the activity; an earlier one stays open behind it, as on iOS.
    fn open_window(
        &self,
        handle: AnyWindowHandle,
        options: WindowParams,
    ) -> Result<Box<dyn PlatformWindow>> {
        // A native window takes one swapchain at a time, and a window behind gets no frames:
        // the window going behind lets go of the surface the new one is about to configure.
        for window in self.0.live_windows() {
            window.surface_destroyed();
        }
        let window = match AndroidWindow::new(&self.0, handle, options) {
            Ok(window) => window,
            Err(error) => {
                self.0.show_front_later();
                return Err(error);
            }
        };
        self.0.windows.borrow_mut().push(Rc::downgrade(&window.0));
        if let Some(host) = self.0.host() {
            window.0.attach(&host);
        }
        Ok(Box::new(window))
    }

    fn window_appearance(&self) -> WindowAppearance {
        match self.0.host() {
            Some(host) if host.config.get().night => WindowAppearance::Dark,
            _ => WindowAppearance::Light,
        }
    }

    /// Opens `http`, `https` and `mailto` links in the app that handles them. See
    /// [`open_url_allowing`] for other schemes.
    fn open_url(&self, url: &str) {
        open_url_allowing(url, &DEFAULT_SCHEMES);
    }

    // TODO(android-m5): VIEW intents for links the app's manifest declares a filter for.
    fn on_open_urls(&self, _callback: Box<dyn FnMut(Vec<String>)>) {}

    /// URL schemes are declared with intent filters in the app's manifest, not at runtime.
    fn register_url_scheme(&self, _url: &str) -> Task<Result<()>> {
        Task::ready(Err(anyhow!(
            "declare URL schemes with an intent filter in AndroidManifest.xml"
        )))
    }

    /// The realizer opens the Storage Access Framework's pickers instead.
    fn prompt_for_paths(
        &self,
        _options: PathPromptOptions,
    ) -> oneshot::Receiver<Result<Option<Vec<PathBuf>>>> {
        Self::not_supported("choosing files")
    }

    /// The realizer opens the Storage Access Framework's pickers instead.
    fn prompt_for_new_path(
        &self,
        _directory: &Path,
        _suggested_name: Option<&str>,
    ) -> oneshot::Receiver<Result<Option<PathBuf>>> {
        Self::not_supported("choosing a save location")
    }

    fn can_select_mixed_files_and_dirs(&self) -> bool {
        false
    }

    /// Does nothing: there is no file manager to reveal an app's private path in.
    fn reveal_path(&self, _path: &Path) {}

    /// Does nothing: other apps cannot open this app's private files by path.
    fn open_with_system(&self, _path: &Path) {}

    /// Never called: Android ends apps without asking.
    fn on_quit(&self, _callback: Box<dyn FnMut() -> bool>) {}

    /// Called when a new activity's surface appears and no GPUI window is open, as after the
    /// user closed the task while the process lived on.
    fn on_reopen(&self, callback: Box<dyn FnMut()>) {
        *self.0.reopen.borrow_mut() = Some(callback);
    }

    fn on_system_sleep(&self, _callback: Box<dyn FnMut()>) {}

    fn on_system_wake(&self, _callback: Box<dyn FnMut()>) {}

    fn on_app_lifecycle(&self, callback: Box<dyn FnMut(AppLifecyclePhase)>) {
        *self.0.lifecycle.borrow_mut() = Some(callback);
    }

    fn on_memory_warning(&self, callback: Box<dyn FnMut()>) {
        *self.0.memory_warning.borrow_mut() = Some(callback);
    }

    fn gestures(&self) -> Option<Rc<dyn PlatformGestures>> {
        Some(Rc::new(AndroidGestures))
    }

    /// Menus become hardware keyboard shortcuts in the Pelage realizer.
    fn set_menus(&self, _menus: Vec<Menu>, _keymap: &Keymap) {}

    fn set_dock_menu(&self, _menu: Vec<MenuItem>, _keymap: &Keymap) {}

    fn on_app_menu_action(&self, _callback: Box<dyn FnMut(&dyn Action)>) {}

    fn on_will_open_app_menu(&self, _callback: Box<dyn FnMut()>) {}

    fn on_validate_app_menu_command(&self, _callback: Box<dyn FnMut(&dyn Action) -> bool>) {}

    // TODO(android-m4): PowerManager thermal status and its listener.
    fn thermal_state(&self) -> ThermalState {
        ThermalState::Nominal
    }

    fn on_thermal_state_change(&self, _callback: Box<dyn FnMut()>) {}

    // TODO(android-m4): FLAG_KEEP_SCREEN_ON while a guard is held.
    fn prevent_idle_sleep(&self, _reason: &str) -> Task<Result<ActivityGuard>> {
        Task::ready(Ok(ActivityGuard::noop()))
    }

    fn app_path(&self) -> Result<PathBuf> {
        std::env::current_exe().map_err(Into::into)
    }

    fn path_for_auxiliary_executable(&self, name: &str) -> Result<PathBuf> {
        Err(anyhow!(
            "Android apps cannot run auxiliary executables ({name})"
        ))
    }

    // TODO(android-m5): PointerIcon for mice and trackpads.
    fn set_cursor_style(&self, _style: CursorStyle) {}

    fn hide_cursor_until_mouse_moves(&self) {}

    fn is_cursor_visible(&self) -> bool {
        false
    }

    fn should_auto_hide_scrollbars(&self) -> bool {
        true
    }

    /// Reads `ClipboardManager` only when GPUI pastes; Android shows its own access notice.
    fn read_from_clipboard(&self) -> Option<ClipboardItem> {
        let text = self.0.host()?.activity.read_clipboard()?;
        Some(ClipboardItem::new_string(text))
    }

    fn write_to_clipboard(&self, item: ClipboardItem) {
        let (Some(host), Some(text)) = (self.0.host(), item.text()) else {
            return;
        };
        host.activity.write_clipboard(&text, false);
    }

    // TODO(android-m4): Keystore-wrapped files under noBackupFilesDir (design section 3.1).
    fn write_credentials(&self, _url: &str, _username: &str, _password: &[u8]) -> Task<Result<()>> {
        Task::ready(Err(anyhow!("credentials are not available on Android yet")))
    }

    fn read_credentials(&self, _url: &str) -> Task<Result<Option<(String, Vec<u8>)>>> {
        Task::ready(Err(anyhow!("credentials are not available on Android yet")))
    }

    fn delete_credentials(&self, _url: &str) -> Task<Result<()>> {
        Task::ready(Err(anyhow!("credentials are not available on Android yet")))
    }

    fn keyboard_layout(&self) -> Box<dyn PlatformKeyboardLayout> {
        Box::new(AndroidKeyboardLayout)
    }

    fn keyboard_mapper(&self) -> Rc<dyn PlatformKeyboardMapper> {
        self.0.keyboard_mapper.clone()
    }

    fn on_keyboard_layout_change(&self, _callback: Box<dyn FnMut()>) {}
}

/// Gesture feel from the device's `ViewConfiguration`, converted to dp.
struct AndroidGestures;

impl PlatformGestures for AndroidGestures {
    fn tuning(&self) -> GestureTuning {
        let config = platform_state()
            .and_then(|state| state.host())
            .map(|host| host.config.get())
            .unwrap_or_default();
        GestureTuning {
            touch_slop: px(config.to_dp(config.touch_slop_px)),
            multi_tap_interval: Duration::from_millis(u64::from(config.double_tap_ms)),
            long_press_duration: Duration::from_millis(u64::from(config.long_press_ms)),
            scroll_physics: ScrollPhysics::FrictionSpline {
                friction: config.scroll_friction,
                pixels_per_inch: config.xdpi / config.density,
            },
            min_fling_velocity: config.to_dp(config.min_fling_px_per_s),
            ..GestureTuning::default()
        }
    }
}

/// Android reports no layout name to apps; `KeyEvent` characters already follow the layout.
struct AndroidKeyboardLayout;

impl PlatformKeyboardLayout for AndroidKeyboardLayout {
    fn id(&self) -> &str {
        "android"
    }

    fn name(&self) -> &str {
        "Android"
    }
}

struct AndroidKeyboardMapper;

impl PlatformKeyboardMapper for AndroidKeyboardMapper {
    fn map_key_equivalent(
        &self,
        keystroke: Keystroke,
        _use_key_equivalents: bool,
    ) -> KeybindingKeystroke {
        KeybindingKeystroke::from_keystroke(keystroke)
    }

    fn get_key_equivalents(&self) -> Option<&HashMap<char, char>> {
        None
    }
}
