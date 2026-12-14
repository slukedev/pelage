use crate::{
    display::IosDisplay,
    guard,
    keyboard::{IosKeyboardLayout, IosKeyboardMapper},
    pasteboard,
    window::{IosWindow, WindowState},
};
use anyhow::{Result, anyhow};
use dispatch2::DispatchQueue;
use futures::channel::oneshot;
use gpui::{
    Action, ActivityGuard, AnyWindowHandle, AppLifecyclePhase, BackgroundExecutor, ClipboardItem,
    CursorStyle, ForegroundExecutor, Keymap, Menu, MenuItem, PathPromptOptions, Platform,
    PlatformDisplay, PlatformKeyboardLayout, PlatformKeyboardMapper, PlatformTextSystem,
    PlatformWindow, Task, ThermalState, WindowAppearance, WindowParams,
};
use gpui_apple::{
    AppleDispatcher, keychain,
    metal_renderer::Context as RendererContext,
    thermal::{self, ThermalObserver},
};
use objc2::{
    ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send,
    rc::Retained, runtime::AnyObject,
};
use objc2_foundation::{
    NSDictionary, NSObject, NSObjectProtocol, NSSet, NSString, NSURL, NSUserActivity,
    NSUserActivityTypeBrowsingWeb,
};
use objc2_ui_kit::{
    UIApplication, UIApplicationDelegate, UIOpenURLContext, UIResponder, UIScene,
    UISceneConfiguration, UISceneConnectionOptions, UISceneDelegate, UISceneSession,
    UITraitEnvironment, UIWindow, UIWindowScene, UIWindowSceneDelegate,
    UIWindowSceneSessionRoleApplication,
};
use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    rc::{Rc, Weak},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

thread_local! {
    static PLATFORM: RefCell<Weak<PlatformState>> = const { RefCell::new(Weak::new()) };
}

/// The platform state for the UIKit delegates, which UIKit creates and GPUI cannot reach.
pub(crate) fn platform_state() -> Option<Rc<PlatformState>> {
    PLATFORM.with(|platform| platform.borrow().upgrade())
}

type Callback<T> = RefCell<Option<Box<T>>>;

pub(crate) struct PlatformState {
    pub(crate) mtm: MainThreadMarker,
    background_executor: BackgroundExecutor,
    foreground_executor: ForegroundExecutor,
    text_system: Arc<dyn PlatformTextSystem>,
    pub(crate) renderer_context: RendererContext,
    headless: bool,
    finish_launching: Callback<dyn FnOnce()>,
    launched: Cell<bool>,
    scene: RefCell<Option<SceneEntry>>,
    windows: RefCell<Vec<Weak<WindowState>>>,
    display: RefCell<Rc<IosDisplay>>,
    open_urls: Callback<dyn FnMut(Vec<String>)>,
    pending_urls: RefCell<Vec<String>>,
    reopen: Callback<dyn FnMut()>,
    lifecycle: Callback<dyn FnMut(AppLifecyclePhase)>,
    memory_warning: Callback<dyn FnMut()>,
    thermal_observer: RefCell<Option<ThermalObserver>>,
    keyboard_mapper: Rc<IosKeyboardMapper>,
}

struct SceneEntry {
    scene: Retained<UIWindowScene>,
    window: Retained<UIWindow>,
}

impl PlatformState {
    pub(crate) fn display(&self) -> Rc<IosDisplay> {
        self.display.borrow().clone()
    }

    pub(crate) fn scene_is_foreground(&self) -> bool {
        use objc2_ui_kit::UISceneActivationState as State;
        self.scene.borrow().as_ref().is_some_and(|entry| {
            matches!(
                entry.scene.activationState(),
                State::ForegroundActive | State::ForegroundInactive
            )
        })
    }

    pub(crate) fn scene_is_active(&self) -> bool {
        self.scene.borrow().as_ref().is_some_and(|entry| {
            entry.scene.activationState() == objc2_ui_kit::UISceneActivationState::ForegroundActive
        })
    }

    /// Whether `scene` is the application scene GPUI runs in. UIKit sends every scene's
    /// lifecycle to its own delegate, and only that one scene may drive GPUI's windows.
    fn is_our_scene(&self, scene: &UIScene) -> bool {
        self.scene.borrow().as_ref().is_some_and(|entry| {
            std::ptr::eq(
                Retained::as_ptr(&entry.scene).cast::<UIScene>(),
                std::ptr::from_ref(scene),
            )
        })
    }

    pub(crate) fn scene_window(&self) -> Option<Retained<UIWindow>> {
        self.scene
            .borrow()
            .as_ref()
            .map(|entry| entry.window.clone())
    }

    fn live_windows(&self) -> Vec<Rc<WindowState>> {
        let mut windows = self.windows.borrow_mut();
        windows.retain(|window| window.strong_count() > 0);
        windows.iter().filter_map(Weak::upgrade).collect()
    }

    /// The window shown in the scene: the newest open one that is not presented over another.
    fn front_window(&self) -> Option<Rc<WindowState>> {
        self.live_windows()
            .into_iter()
            .rev()
            .find(|window| !window.is_closed() && !window.is_presented_kind())
    }

    /// The window in front of the person: a presented one on screen, else the scene's.
    fn top_window(&self) -> Option<Rc<WindowState>> {
        self.live_windows().into_iter().rev().find(|window| {
            !window.is_closed() && (!window.is_presented_kind() || window.is_attached())
        })
    }

    fn attach_front_window(&self) {
        let (Some(window), Some(scene_window)) = (self.front_window(), self.scene_window()) else {
            return;
        };
        window.attach(&scene_window);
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

    fn lifecycle_changed(&self, phase: AppLifecyclePhase) {
        Self::with_callback(&self.lifecycle, |callback| callback(phase));
    }

    fn deliver_urls(&self, urls: Vec<String>) {
        if urls.is_empty() {
            return;
        }
        if self.open_urls.borrow().is_some() {
            Self::with_callback(&self.open_urls, |callback| callback(urls));
        } else {
            self.pending_urls.borrow_mut().extend(urls);
        }
    }
}

/// GPUI's platform on iOS and iPadOS.
///
/// [`Platform::run`] never returns: it hands the main thread to `UIApplicationMain`. The launch
/// callback runs when the first scene connects, so windows opened from it fill that scene.
pub struct IosPlatform(Rc<PlatformState>);

impl IosPlatform {
    pub fn new(headless: bool) -> Self {
        let mtm =
            MainThreadMarker::new().expect("the iOS platform must be created on the main thread");
        let dispatcher = Arc::new(AppleDispatcher::new());

        #[cfg(feature = "font-kit")]
        let text_system: Arc<dyn PlatformTextSystem> = Arc::new(gpui_apple::AppleTextSystem::new());
        #[cfg(not(feature = "font-kit"))]
        let text_system: Arc<dyn PlatformTextSystem> = {
            log::warn!("gpui_ios was built without `font-kit`: no text will be drawn");
            Arc::new(gpui::NoopTextSystem::new())
        };

        let state = Rc::new(PlatformState {
            mtm,
            background_executor: BackgroundExecutor::new(dispatcher.clone()),
            foreground_executor: ForegroundExecutor::new(dispatcher),
            text_system,
            renderer_context: RendererContext::default(),
            headless,
            finish_launching: RefCell::new(None),
            launched: Cell::new(false),
            scene: RefCell::new(None),
            windows: RefCell::new(Vec::new()),
            display: RefCell::new(Rc::new(IosDisplay::main(mtm))),
            open_urls: RefCell::new(None),
            pending_urls: RefCell::new(Vec::new()),
            reopen: RefCell::new(None),
            lifecycle: RefCell::new(None),
            memory_warning: RefCell::new(None),
            thermal_observer: RefCell::new(None),
            keyboard_mapper: Rc::new(IosKeyboardMapper),
        });
        PLATFORM.with(|platform| *platform.borrow_mut() = Rc::downgrade(&state));
        Self(state)
    }

    fn not_supported<T>(what: &str) -> oneshot::Receiver<Result<T>> {
        let (sender, receiver) = oneshot::channel();
        sender
            .send(Err(anyhow!("{what} is not supported on iOS")))
            .ok();
        receiver
    }
}

impl Platform for IosPlatform {
    fn background_executor(&self) -> BackgroundExecutor {
        self.0.background_executor.clone()
    }

    fn foreground_executor(&self) -> ForegroundExecutor {
        self.0.foreground_executor.clone()
    }

    fn text_system(&self) -> Arc<dyn PlatformTextSystem> {
        self.0.text_system.clone()
    }

    fn run(&self, on_finish_launching: Box<dyn FnOnce()>) {
        let mtm = self.0.mtm;
        if self.0.headless {
            self.0.launched.set(true);
            on_finish_launching();
            objc2_core_foundation::CFRunLoop::run();
            return;
        }
        *self.0.finish_launching.borrow_mut() = Some(on_finish_launching);
        // UIKit finds the scene delegate class by name; it must be registered first.
        let _ = SceneDelegate::class();
        let delegate = NSString::from_class(AppDelegate::class());
        UIApplication::main(None, Some(&delegate), mtm);
    }

    /// iOS apps do not quit themselves; the system ends them. Does nothing.
    fn quit(&self) {
        log::info!("quit is ignored on iOS");
    }

    /// Does nothing: an iOS app cannot relaunch itself.
    fn restart(&self, _binary_path: Option<PathBuf>, _arguments: Vec<std::ffi::OsString>) {}

    /// Does nothing: only the user brings an app to the foreground.
    fn activate(&self, _ignoring_other_apps: bool) {}

    /// Does nothing: there is no programmatic hide on iOS.
    fn hide(&self) {}

    fn hide_other_apps(&self) {}

    fn unhide_other_apps(&self) {}

    fn displays(&self) -> Vec<Rc<dyn PlatformDisplay>> {
        vec![self.0.display()]
    }

    fn primary_display(&self) -> Option<Rc<dyn PlatformDisplay>> {
        Some(self.0.display())
    }

    /// The scene's screen does not change while it is connected; never called.
    fn on_displays_changed(&self, _callback: Box<dyn FnMut()>) {}

    fn active_window(&self) -> Option<AnyWindowHandle> {
        self.0
            .top_window()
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

    fn open_window(
        &self,
        handle: AnyWindowHandle,
        options: WindowParams,
    ) -> Result<Box<dyn PlatformWindow>> {
        let window = IosWindow::new(&self.0, handle, options);
        self.0.windows.borrow_mut().push(Rc::downgrade(&window.0));
        self.0.attach_front_window();
        Ok(Box::new(window))
    }

    fn window_appearance(&self) -> WindowAppearance {
        match self.0.scene_window() {
            Some(window) => crate::window::appearance_of(&window.traitCollection()),
            None => WindowAppearance::Light,
        }
    }

    fn open_url(&self, url: &str) {
        let Some(url) = NSURL::URLWithString(&NSString::from_str(url)) else {
            log::warn!("open_url: not a URL");
            return;
        };
        let application = UIApplication::sharedApplication(self.0.mtm);
        let options = NSDictionary::new();
        // SAFETY: an empty options dictionary is valid, and no completion handler is passed.
        unsafe { application.openURL_options_completionHandler(&url, &options, None) };
    }

    fn on_open_urls(&self, callback: Box<dyn FnMut(Vec<String>)>) {
        *self.0.open_urls.borrow_mut() = Some(callback);
        let pending = std::mem::take(&mut *self.0.pending_urls.borrow_mut());
        if !pending.is_empty() {
            let state = Rc::downgrade(&self.0);
            self.0
                .foreground_executor
                .spawn(async move {
                    if let Some(state) = state.upgrade() {
                        state.deliver_urls(pending);
                    }
                })
                .detach();
        }
    }

    /// URL schemes are declared in Info.plist (`CFBundleURLTypes`), not at runtime.
    fn register_url_scheme(&self, _url: &str) -> Task<Result<()>> {
        Task::ready(Err(anyhow!(
            "declare URL schemes in Info.plist under CFBundleURLTypes"
        )))
    }

    /// Not supported yet: iOS needs a UIDocumentPickerViewController presented by the window.
    fn prompt_for_paths(
        &self,
        _options: PathPromptOptions,
    ) -> oneshot::Receiver<Result<Option<Vec<PathBuf>>>> {
        Self::not_supported("choosing files")
    }

    /// Not supported yet, like [`Self::prompt_for_paths`].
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

    /// Does nothing: there is no file browser to reveal a sandboxed path in.
    fn reveal_path(&self, _path: &Path) {}

    /// Does nothing: other apps cannot open files in this app's sandbox by path.
    fn open_with_system(&self, _path: &Path) {}

    /// Never called: the system ends iOS apps without asking.
    fn on_quit(&self, _callback: Box<dyn FnMut() -> bool>) {}

    /// Called when the system connects a new scene after the previous one was disconnected
    /// (for example after the user closed it in the app switcher while the process lived on).
    fn on_reopen(&self, callback: Box<dyn FnMut()>) {
        *self.0.reopen.borrow_mut() = Some(callback);
    }

    /// iOS reports no system sleep to apps; never called.
    fn on_system_sleep(&self, _callback: Box<dyn FnMut()>) {}

    /// Never called, like [`Self::on_system_sleep`].
    fn on_system_wake(&self, _callback: Box<dyn FnMut()>) {}

    fn on_app_lifecycle(&self, callback: Box<dyn FnMut(AppLifecyclePhase)>) {
        *self.0.lifecycle.borrow_mut() = Some(callback);
    }

    fn on_memory_warning(&self, callback: Box<dyn FnMut()>) {
        *self.0.memory_warning.borrow_mut() = Some(callback);
    }

    /// Menus become `UIKeyCommand`s in the Pelage realizer; GPUI's menu model is unused here.
    fn set_menus(&self, _menus: Vec<Menu>, _keymap: &Keymap) {}

    /// There is no dock on iOS.
    fn set_dock_menu(&self, _menu: Vec<MenuItem>, _keymap: &Keymap) {}

    fn on_app_menu_action(&self, _callback: Box<dyn FnMut(&dyn Action)>) {}

    fn on_will_open_app_menu(&self, _callback: Box<dyn FnMut()>) {}

    fn on_validate_app_menu_command(&self, _callback: Box<dyn FnMut(&dyn Action) -> bool>) {}

    fn thermal_state(&self) -> ThermalState {
        thermal::thermal_state()
    }

    fn on_thermal_state_change(&self, callback: Box<dyn FnMut()>) {
        let observer = ThermalObserver::new(&self.0.foreground_executor, callback);
        *self.0.thermal_observer.borrow_mut() = Some(observer);
    }

    /// Keeps the screen on (`idleTimerDisabled`) until every returned guard is dropped.
    fn prevent_idle_sleep(&self, _reason: &str) -> Task<Result<ActivityGuard>> {
        static HOLDS: AtomicUsize = AtomicUsize::new(0);
        fn set_idle_timer_disabled(disabled: bool) {
            DispatchQueue::main().exec_async(move || {
                if let Some(mtm) = MainThreadMarker::new() {
                    UIApplication::sharedApplication(mtm).setIdleTimerDisabled(disabled);
                }
            });
        }
        if HOLDS.fetch_add(1, Ordering::AcqRel) == 0 {
            set_idle_timer_disabled(true);
        }
        Task::ready(Ok(ActivityGuard::new(|| {
            if HOLDS.fetch_sub(1, Ordering::AcqRel) == 1 {
                set_idle_timer_disabled(false);
            }
        })))
    }

    fn app_path(&self) -> Result<PathBuf> {
        let bundle = objc2_foundation::NSBundle::mainBundle();
        Ok(PathBuf::from(bundle.bundlePath().to_string()))
    }

    fn path_for_auxiliary_executable(&self, name: &str) -> Result<PathBuf> {
        Err(anyhow!(
            "iOS apps cannot run auxiliary executables ({name})"
        ))
    }

    /// The pointer on iPad is styled by `UIPointerInteraction`, not a cursor; does nothing.
    fn set_cursor_style(&self, _style: CursorStyle) {}

    fn hide_cursor_until_mouse_moves(&self) {}

    fn is_cursor_visible(&self) -> bool {
        false
    }

    fn should_auto_hide_scrollbars(&self) -> bool {
        true
    }

    fn read_from_clipboard(&self) -> Option<ClipboardItem> {
        pasteboard::read()
    }

    fn write_to_clipboard(&self, item: ClipboardItem) {
        pasteboard::write(&item);
    }

    fn write_credentials(&self, url: &str, username: &str, password: &[u8]) -> Task<Result<()>> {
        let (url, username, password) = (url.to_string(), username.to_string(), password.to_vec());
        self.background_executor()
            .spawn(async move { Ok(keychain::write_credentials(&url, &username, &password)?) })
    }

    fn read_credentials(&self, url: &str) -> Task<Result<Option<(String, Vec<u8>)>>> {
        let url = url.to_string();
        self.background_executor()
            .spawn(async move { Ok(keychain::read_credentials(&url)?) })
    }

    fn delete_credentials(&self, url: &str) -> Task<Result<()>> {
        let url = url.to_string();
        self.background_executor()
            .spawn(async move { Ok(keychain::delete_credentials(&url)?) })
    }

    fn keyboard_layout(&self) -> Box<dyn PlatformKeyboardLayout> {
        Box::new(IosKeyboardLayout)
    }

    fn keyboard_mapper(&self) -> Rc<dyn PlatformKeyboardMapper> {
        self.0.keyboard_mapper.clone()
    }

    /// iOS does not report hardware layout changes; `UIKey` characters already follow the layout.
    fn on_keyboard_layout_change(&self, _callback: Box<dyn FnMut()>) {}
}

fn urls_from(contexts: &NSSet<UIOpenURLContext>) -> Vec<String> {
    contexts
        .iter()
        .filter_map(|context| context.URL().absoluteString())
        .map(|url| url.to_string())
        .collect()
}

/// The https link of a web browsing activity, which is how a universal link arrives.
fn universal_link(activity: &NSUserActivity) -> Option<String> {
    // SAFETY: reading an immutable Foundation constant.
    let browsing = unsafe { NSUserActivityTypeBrowsingWeb };
    if &*activity.activityType() != browsing {
        return None;
    }
    activity
        .webpageURL()
        .and_then(|url| url.absoluteString())
        .map(|url| url.to_string())
}

/// Runs `f` on the next main-queue turn, outside whatever UIKit callback is on the stack.
pub(crate) fn defer_on_main(f: impl FnOnce(&PlatformState) + 'static) {
    defer_on_main_after(None, f);
}

/// Runs `f` on the main queue after `delay`, or on the next turn without one.
pub(crate) fn defer_on_main_after(
    delay: Option<std::time::Duration>,
    f: impl FnOnce(&PlatformState) + 'static,
) {
    let f = std::cell::Cell::new(Some(f));
    let block = move || {
        if let (Some(f), Some(state)) = (f.take(), platform_state()) {
            guard(|| f(&state));
        }
    };
    // SAFETY: the block runs on the main queue, the thread this closure was created on, so the
    // non-Send state it captures never crosses threads.
    unsafe { exec_on_main_unchecked(delay, block) };
}

unsafe fn exec_on_main_unchecked(
    delay: Option<std::time::Duration>,
    block: impl FnOnce() + 'static,
) {
    struct AssertSend<F>(F);
    // SAFETY: see `defer_on_main`; the value is only touched on the main thread.
    unsafe impl<F> Send for AssertSend<F> {}
    impl<F: FnOnce()> AssertSend<F> {
        fn run(self) {
            (self.0)()
        }
    }
    let block = AssertSend(block);
    let when = delay.and_then(|delay| dispatch2::DispatchTime::try_from(delay).ok());
    match when {
        Some(when) => {
            // `after` only fails for a time it cannot represent, which `try_from` rules out.
            let _ = DispatchQueue::main().after(when, move || block.run());
        }
        None => DispatchQueue::main().exec_async(move || block.run()),
    }
}

define_class!(
    // SAFETY: UIResponder has no subclassing requirements and this class does not implement Drop.
    #[unsafe(super(UIResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "GPUIAppDelegate"]
    struct AppDelegate;

    unsafe impl NSObjectProtocol for AppDelegate {}

    unsafe impl UIApplicationDelegate for AppDelegate {
        #[unsafe(method(application:didFinishLaunchingWithOptions:))]
        fn did_finish_launching(
            &self,
            _application: &UIApplication,
            _options: Option<&NSDictionary<NSString, AnyObject>>,
        ) -> bool {
            guard(|| true)
        }

        #[unsafe(method_id(application:configurationForConnectingSceneSession:options:))]
        fn configuration_for_connecting(
            &self,
            _application: &UIApplication,
            session: &UISceneSession,
            _options: &UISceneConnectionOptions,
        ) -> Retained<UISceneConfiguration> {
            guard(|| {
                let role = session.role();
                let configuration = UISceneConfiguration::configurationWithName_sessionRole(
                    None,
                    &role,
                    self.mtm(),
                );
                // SAFETY: reading an immutable UIKit constant.
                let application_role = unsafe { UIWindowSceneSessionRoleApplication };
                // Other roles (an external display, CarPlay) get the system's default
                // configuration: GPUI's windows live only in the application scene.
                if &*role == application_role {
                    // SAFETY: SceneDelegate is an NSObject subclass conforming to
                    // UIWindowSceneDelegate.
                    unsafe { configuration.setDelegateClass(Some(SceneDelegate::class())) };
                }
                configuration
            })
        }

        #[unsafe(method(applicationDidReceiveMemoryWarning:))]
        fn did_receive_memory_warning(&self, _application: &UIApplication) {
            guard(|| {
                if let Some(state) = platform_state() {
                    for window in state.live_windows() {
                        window.trim_memory();
                    }
                }
            });
            defer_on_main(|state| {
                PlatformState::with_callback(&state.memory_warning, |callback| callback());
            });
        }
    }
);

pub(crate) struct SceneIvars {
    window: RefCell<Option<Retained<UIWindow>>>,
}

define_class!(
    // SAFETY: UIResponder has no subclassing requirements and this class does not implement Drop.
    #[unsafe(super(UIResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "GPUISceneDelegate"]
    #[ivars = SceneIvars]
    pub(crate) struct SceneDelegate;

    impl SceneDelegate {
        #[unsafe(method_id(init))]
        fn init(this: objc2::rc::Allocated<Self>) -> Option<Retained<Self>> {
            let this = this.set_ivars(SceneIvars {
                window: RefCell::new(None),
            });
            // SAFETY: UIResponder's `init` is its designated initializer.
            unsafe { msg_send![super(this), init] }
        }
    }

    unsafe impl NSObjectProtocol for SceneDelegate {}

    unsafe impl UISceneDelegate for SceneDelegate {
        #[unsafe(method(scene:willConnectToSession:options:))]
        fn will_connect(
            &self,
            scene: &UIScene,
            _session: &UISceneSession,
            options: &UISceneConnectionOptions,
        ) {
            guard(|| self.connect(scene, options));
        }

        #[unsafe(method(sceneDidDisconnect:))]
        fn did_disconnect(&self, scene: &UIScene) {
            guard(|| {
                self.ivars().window.borrow_mut().take();
                let Some(state) = platform_state() else { return };
                if !state.is_our_scene(scene) {
                    return;
                }
                state.scene.borrow_mut().take();
                for window in state.live_windows() {
                    window.scene_disconnected();
                }
            });
        }

        #[unsafe(method(sceneDidBecomeActive:))]
        fn did_become_active(&self, scene: &UIScene) {
            guard(|| scene_event(scene, AppLifecyclePhase::Active));
        }

        #[unsafe(method(sceneWillResignActive:))]
        fn will_resign_active(&self, scene: &UIScene) {
            guard(|| scene_event(scene, AppLifecyclePhase::Inactive));
        }

        #[unsafe(method(sceneWillEnterForeground:))]
        fn will_enter_foreground(&self, scene: &UIScene) {
            guard(|| scene_event(scene, AppLifecyclePhase::Foreground));
        }

        #[unsafe(method(sceneDidEnterBackground:))]
        fn did_enter_background(&self, scene: &UIScene) {
            guard(|| scene_event(scene, AppLifecyclePhase::Background));
        }

        #[unsafe(method(scene:openURLContexts:))]
        fn open_url_contexts(&self, scene: &UIScene, contexts: &NSSet<UIOpenURLContext>) {
            guard(|| {
                if !platform_state().is_some_and(|state| state.is_our_scene(scene)) {
                    return;
                }
                let urls = urls_from(contexts);
                defer_on_main(move |state| state.deliver_urls(urls));
            });
        }

        #[unsafe(method(scene:continueUserActivity:))]
        fn continue_user_activity(&self, scene: &UIScene, activity: &NSUserActivity) {
            guard(|| {
                if !platform_state().is_some_and(|state| state.is_our_scene(scene)) {
                    return;
                }
                let urls: Vec<String> = universal_link(activity).into_iter().collect();
                defer_on_main(move |state| state.deliver_urls(urls));
            });
        }
    }

    unsafe impl UIWindowSceneDelegate for SceneDelegate {
        #[unsafe(method_id(window))]
        fn window(&self) -> Option<Retained<UIWindow>> {
            guard(|| self.ivars().window.borrow().clone())
        }

        #[unsafe(method(setWindow:))]
        fn set_window(&self, window: Option<&UIWindow>) {
            guard(|| *self.ivars().window.borrow_mut() = window.map(|window| window.retain()));
        }
    }
);

impl SceneDelegate {
    fn connect(&self, scene: &UIScene, options: &UISceneConnectionOptions) {
        let Some(state) = platform_state() else {
            return;
        };
        let Ok(scene) = scene.retain().downcast::<UIWindowScene>() else {
            log::warn!("ignoring a scene that is not a UIWindowScene");
            return;
        };
        // SAFETY: reading an immutable UIKit constant.
        let application_role = unsafe { UIWindowSceneSessionRoleApplication };
        if &*scene.session().role() != application_role {
            log::warn!("ignoring a scene with a non-application role");
            return;
        }
        if state.scene.borrow().is_some() {
            log::warn!("ignoring a second application scene");
            return;
        }
        let window = UIWindow::initWithWindowScene(UIWindow::alloc(self.mtm()), &scene);
        *self.ivars().window.borrow_mut() = Some(window.clone());
        *state.display.borrow_mut() = Rc::new(IosDisplay::new(scene.screen()));
        *state.scene.borrow_mut() = Some(SceneEntry {
            scene,
            window: window.clone(),
        });

        // UIKit returns nil here when launched without URLs, despite the nonnull annotation.
        // SAFETY: `URLContexts` takes no arguments and returns an NSSet of UIOpenURLContext.
        let contexts: Option<Retained<NSSet<UIOpenURLContext>>> =
            unsafe { msg_send![options, URLContexts] };
        if let Some(contexts) = contexts {
            state.pending_urls.borrow_mut().extend(urls_from(&contexts));
        }
        // A universal link that launched the app; nil when there is none, as with URLContexts.
        // SAFETY: `userActivities` takes no arguments and returns an NSSet of NSUserActivity.
        let activities: Option<Retained<NSSet<NSUserActivity>>> =
            unsafe { msg_send![options, userActivities] };
        if let Some(activities) = activities {
            let links = activities
                .iter()
                .filter_map(|activity| universal_link(&activity));
            state.pending_urls.borrow_mut().extend(links);
        }

        let launch = state.finish_launching.borrow_mut().take();
        if let Some(launch) = launch {
            state.launched.set(true);
            launch();
        } else if state.front_window().is_none() {
            PlatformState::with_callback(&state.reopen, |callback| callback());
        }
        state.attach_front_window();
        window.makeKeyAndVisible();
    }
}

fn scene_event(scene: &UIScene, phase: AppLifecyclePhase) {
    let Some(state) = platform_state() else {
        return;
    };
    if !state.is_our_scene(scene) {
        return;
    }

    for window in state.live_windows() {
        match phase {
            AppLifecyclePhase::Active => window.set_active(true),
            AppLifecyclePhase::Inactive => window.set_active(false),
            AppLifecyclePhase::Foreground => window.set_visible(true),
            AppLifecyclePhase::Background => window.set_visible(false),
        }
    }
    state.lifecycle_changed(phase);
    crate::lifecycle::changed(phase);
}
