//! Windows App SDK initialization and teardown for an unpackaged host.

use crate::bindings::{
    APPMODEL_ERROR_NO_PACKAGE, Application, DispatcherQueueController, FreeLibrary,
    GetCurrentPackageFullName, GetProcAddress, HMODULE, HWND, IClosable,
    IDispatcherQueueController2, LOAD_LIBRARY_SEARCH_APPLICATION_DIR,
    LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, LoadLibraryExW, MSG, PACKAGE_VERSION, PACKAGE_VERSION_0,
    RPC_E_CHANGED_MODE, STATEREPOSITORY_E_DEPENDENCY_NOT_RESOLVED, WindowId, WindowsXamlManager,
};
use crate::{Error, Result, app};
use core::ffi::CStr;
use core::ffi::c_void;
use core::marker::PhantomData;
use core::sync::atomic::{AtomicUsize, Ordering};
use std::cell::Cell;
use windows_core::{HRESULT, Interface, PCSTR, PCWSTR, w};

/// Windows App SDK release the bindings were generated from.
pub const WINDOWSAPPSDK_VERSION: &str = "2.7.0";

/// Download for the framework-dependent runtime matching this crate.
#[cfg(target_arch = "x86_64")]
pub const RUNTIME_INSTALLER_URL: &str =
    "https://aka.ms/windowsappsdk/2.7/latest/windowsappruntimeinstall-x64.exe";
#[cfg(target_arch = "aarch64")]
pub const RUNTIME_INSTALLER_URL: &str =
    "https://aka.ms/windowsappsdk/2.7/latest/windowsappruntimeinstall-arm64.exe";
#[cfg(target_arch = "x86")]
pub const RUNTIME_INSTALLER_URL: &str =
    "https://aka.ms/windowsappsdk/2.7/latest/windowsappruntimeinstall-x86.exe";

const ARCH: &str = if cfg!(target_arch = "x86_64") {
    "x64"
} else if cfg!(target_arch = "aarch64") {
    "arm64"
} else {
    "x86"
};

// WINDOWSAPPSDK_RELEASE_MAJORMINOR and WINDOWSAPPSDK_RUNTIME_VERSION_UINT64
// from WindowsAppSDK-VersionInfo.h (Microsoft.WindowsAppSDK.Runtime 2.7.0).
const RELEASE_MAJOR_MINOR: u32 = 0x0002_0007;
const RUNTIME_MIN_VERSION: u64 = 0x0002_0007_0000_0000;

// MddBootstrapInitializeOptions from MddBootstrap.h.
const MDD_ON_NO_MATCH_SHOW_UI: u32 = 0x0008;
const MDD_ON_PACKAGE_IDENTITY_NOOP: u32 = 0x0010;

// HRESULT_FROM_WIN32(ERROR_NO_MATCH), returned when no framework package matches.
const E_NO_MATCH: HRESULT = HRESULT(0x8007_0491_u32 as i32);

type MddBootstrapInitialize2 =
    unsafe extern "system" fn(u32, PCWSTR, PACKAGE_VERSION, u32) -> HRESULT;
type MddBootstrapShutdown = unsafe extern "system" fn();
type ContentPreTranslateMessage = unsafe extern "system" fn(*const MSG) -> i32;
type GetWindowIdFromWindow = unsafe extern "system" fn(HWND, *mut WindowId) -> HRESULT;
type GetWindowFromWindowId = unsafe extern "system" fn(WindowId, *mut HWND) -> HRESULT;

static PRE_TRANSLATE: AtomicUsize = AtomicUsize::new(0);
static WINDOW_ID_FROM_HWND: AtomicUsize = AtomicUsize::new(0);
static HWND_FROM_WINDOW_ID: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    static INITIALIZED: Cell<bool> = const { Cell::new(false) };
}

/// How the Windows App Runtime reaches the process.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Deployment {
    /// Resolve the installed `Microsoft.WindowsAppRuntime.2` framework package
    /// through `Microsoft.WindowsAppRuntime.Bootstrap.dll`, which must sit next
    /// to the executable.
    #[default]
    FrameworkDependent,
    /// The runtime ships next to the executable: the files of
    /// `Microsoft.WindowsAppRuntime.2.msix` (Microsoft.WindowsAppSDK.Runtime
    /// NuGet, `tools/MSIX/win10-<arch>`) plus an embedded application manifest
    /// that registers their activatable classes, as `windows-reactor-setup`
    /// produces. Nothing is resolved at startup.
    SelfContained,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Options {
    pub deployment: Deployment,
    /// Let the bootstrapper show its "install the runtime" prompt when no
    /// compatible runtime is installed. Off by default so the caller decides.
    pub show_install_prompt: bool,
}

/// Owns the per-thread WinUI runtime. Drop it on the same thread, after every
/// [`Island`](crate::Island), to shut down in reverse order of initialization.
pub struct WinUi {
    // Fields drop in declaration order, which is the reverse of `init`.
    _exports: Exports,
    _xaml_manager: XamlManager,
    application: Application,
    _dispatcher: Dispatcher,
    _bootstrap: Option<Bootstrap>,
    _com: Com,
    _not_send: PhantomData<*const ()>,
}

impl WinUi {
    /// Initializes the Windows App SDK, a `DispatcherQueue`, the XAML
    /// application and XAML for the current (UI) thread.
    pub fn init(options: Options) -> Result<Self> {
        if INITIALIZED.get() {
            return Err(Error::AlreadyInitialized);
        }
        let com = Com::init()?;
        let bootstrap = match options.deployment {
            Deployment::FrameworkDependent if !is_packaged() => {
                Some(Bootstrap::init(options.show_install_prompt)?)
            }
            _ => None,
        };
        let dispatcher = Dispatcher(
            DispatcherQueueController::CreateOnCurrentThread()
                .map_err(step("DispatcherQueueController.CreateOnCurrentThread"))?,
        );
        let application = app::create()?;
        let xaml_manager = XamlManager(
            WindowsXamlManager::InitializeForCurrentThread()
                .map_err(step("WindowsXamlManager.InitializeForCurrentThread"))?,
        );
        app::merge_controls(&application)?;
        let exports = Exports::load()?;
        INITIALIZED.set(true);
        Ok(Self {
            _exports: exports,
            _xaml_manager: xaml_manager,
            application,
            _dispatcher: dispatcher,
            _bootstrap: bootstrap,
            _com: com,
            _not_send: PhantomData,
        })
    }

    pub fn application(&self) -> &Application {
        &self.application
    }

    /// Whether `init` succeeded on this thread and the runtime is still alive.
    pub fn is_initialized() -> bool {
        INITIALIZED.get()
    }
}

impl Drop for WinUi {
    fn drop(&mut self) {
        INITIALIZED.set(false);
    }
}

/// Lets WinUI handle keyboard accelerators, access keys and focus keys for
/// islands. Call it for every message before `TranslateMessage`; when it
/// returns `true` the message was consumed and must not be dispatched.
pub fn pre_translate(msg: &MSG) -> bool {
    // SAFETY: `msg` is a valid, live MSG.
    unsafe { pre_translate_raw((msg as *const MSG).cast()) }
}

/// [`pre_translate`] for a `MSG` from another `windows` crate version, which
/// shares the same layout.
///
/// # Safety
/// `msg` must point to a valid `MSG`.
pub unsafe fn pre_translate_raw(msg: *const c_void) -> bool {
    let f = PRE_TRANSLATE.load(Ordering::Acquire);
    if f == 0 {
        return false;
    }
    // SAFETY: the value was stored from the ContentPreTranslateMessage export,
    // whose library stays loaded until it is cleared again.
    let f = unsafe { core::mem::transmute::<usize, ContentPreTranslateMessage>(f) };
    // SAFETY: the caller guarantees `msg` points to a valid MSG.
    unsafe { f(msg.cast()) != 0 }
}

pub(crate) fn step(step: &'static str) -> impl FnOnce(windows_core::Error) -> Error {
    move |source| Error::Init { step, source }
}

pub(crate) fn ensure_initialized() -> Result<()> {
    if INITIALIZED.get() {
        Ok(())
    } else {
        Err(Error::NotInitialized)
    }
}

pub(crate) fn window_id_from_hwnd(hwnd: HWND) -> Result<WindowId> {
    let f = WINDOW_ID_FROM_HWND.load(Ordering::Acquire);
    if f == 0 {
        return Err(Error::NotInitialized);
    }
    // SAFETY: stored from the Windowing_GetWindowIdFromWindow export.
    let f = unsafe { core::mem::transmute::<usize, GetWindowIdFromWindow>(f) };
    let mut id = WindowId::default();
    // SAFETY: `id` is a valid out pointer; an invalid HWND yields an error HRESULT.
    unsafe { f(hwnd, &mut id) }.ok()?;
    Ok(id)
}

pub(crate) fn hwnd_from_window_id(id: WindowId) -> Result<HWND> {
    let f = HWND_FROM_WINDOW_ID.load(Ordering::Acquire);
    if f == 0 {
        return Err(Error::NotInitialized);
    }
    // SAFETY: stored from the Windowing_GetWindowFromWindowId export.
    let f = unsafe { core::mem::transmute::<usize, GetWindowFromWindowId>(f) };
    let mut hwnd: HWND = core::ptr::null_mut();
    // SAFETY: `hwnd` is a valid out pointer.
    unsafe { f(id, &mut hwnd) }.ok()?;
    Ok(hwnd)
}

fn is_packaged() -> bool {
    let mut len = 0u32;
    // SAFETY: a zero length with a null buffer only queries the required size.
    let rc = unsafe { GetCurrentPackageFullName(&mut len, windows_core::PWSTR::null()) };
    rc != APPMODEL_ERROR_NO_PACKAGE
}

struct Library(HMODULE);

impl Library {
    fn load(name: PCWSTR, flags: u32) -> windows_core::Result<Self> {
        // SAFETY: `name` is a nul-terminated wide string literal.
        let module = unsafe { LoadLibraryExW(name, core::ptr::null_mut(), flags) };
        if module.is_null() {
            Err(windows_core::Error::from_thread())
        } else {
            Ok(Self(module))
        }
    }

    fn symbol(&self, dll: &'static str, name: &'static CStr) -> Result<usize> {
        // SAFETY: the module handle is live and `name` is nul-terminated.
        match unsafe { GetProcAddress(self.0, PCSTR(name.as_ptr().cast())) } {
            Some(f) => Ok(f as usize),
            None => Err(Error::MissingExport {
                dll,
                export: name.to_str().unwrap_or("?"),
            }),
        }
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        // SAFETY: the handle came from LoadLibraryExW and is freed once.
        let _ = unsafe { FreeLibrary(self.0) };
    }
}

const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x800;

windows_core::link!("ole32.dll" "system" fn OleInitialize(pvreserved : *const c_void) -> HRESULT);
windows_core::link!("ole32.dll" "system" fn OleUninitialize());

/// OLE in a single-threaded apartment, as GPUI starts it: XAML's clipboard and drag and drop need
/// OLE, not only COM.
struct Com {
    uninitialize: bool,
}

impl Com {
    fn init() -> Result<Self> {
        // SAFETY: plain OLE initialization of the calling thread; it enters an STA.
        let hr = unsafe { OleInitialize(core::ptr::null()) };
        if hr == RPC_E_CHANGED_MODE {
            return Err(Error::NotSta);
        }
        hr.ok()?;
        // S_OK and S_FALSE both take a reference that must be balanced.
        Ok(Self { uninitialize: true })
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.uninitialize {
            // SAFETY: balances the successful OleInitialize in `init`.
            unsafe { OleUninitialize() };
        }
    }
}

struct Bootstrap {
    shutdown: MddBootstrapShutdown,
    _library: Library,
}

impl Bootstrap {
    fn init(show_install_prompt: bool) -> Result<Self> {
        const DLL: &str = "Microsoft.WindowsAppRuntime.Bootstrap.dll";
        // The bootstrapper comes from the application directory; its own imports from System32.
        let library = Library::load(
            w!("Microsoft.WindowsAppRuntime.Bootstrap.dll"),
            (LOAD_LIBRARY_SEARCH_APPLICATION_DIR as u32) | LOAD_LIBRARY_SEARCH_SYSTEM32,
        )
        .map_err(Error::BootstrapDllMissing)?;
        let initialize = library.symbol(DLL, c"MddBootstrapInitialize2")?;
        let shutdown = library.symbol(DLL, c"MddBootstrapShutdown")?;
        // SAFETY: both exports have these signatures per MddBootstrap.h.
        let (initialize, shutdown) = unsafe {
            (
                core::mem::transmute::<usize, MddBootstrapInitialize2>(initialize),
                core::mem::transmute::<usize, MddBootstrapShutdown>(shutdown),
            )
        };

        let mut flags = MDD_ON_PACKAGE_IDENTITY_NOOP;
        if show_install_prompt {
            flags |= MDD_ON_NO_MATCH_SHOW_UI;
        }
        let min_version = PACKAGE_VERSION {
            Anonymous: PACKAGE_VERSION_0 {
                Version: RUNTIME_MIN_VERSION,
            },
        };
        // SAFETY: arguments match the documented contract; a null tag selects stable releases.
        let hr = unsafe { initialize(RELEASE_MAJOR_MINOR, PCWSTR::null(), min_version, flags) };
        if hr == STATEREPOSITORY_E_DEPENDENCY_NOT_RESOLVED || hr == E_NO_MATCH {
            return Err(Error::RuntimeNotInstalled {
                version: WINDOWSAPPSDK_VERSION,
                arch: ARCH,
                url: RUNTIME_INSTALLER_URL,
                hresult: hr,
            });
        }
        hr.ok().map_err(Error::Bootstrap)?;
        Ok(Self {
            shutdown,
            _library: library,
        })
    }
}

impl Drop for Bootstrap {
    fn drop(&mut self) {
        // SAFETY: MddBootstrapInitialize2 succeeded and the DLL is still loaded.
        unsafe { (self.shutdown)() };
    }
}

struct Dispatcher(DispatcherQueueController);

impl Drop for Dispatcher {
    fn drop(&mut self) {
        if let Ok(controller) = self.0.cast::<IDispatcherQueueController2>() {
            let _ = controller.ShutdownQueue();
        }
    }
}

struct XamlManager(WindowsXamlManager);

impl Drop for XamlManager {
    fn drop(&mut self) {
        if let Ok(closable) = self.0.cast::<IClosable>() {
            let _ = closable.Close();
        }
    }
}

/// Flat exports outside WinRT. Both DLLs belong to the runtime and are already
/// loaded once XAML is up, so the loader hands back the loaded module. Should
/// either not be, the search covers only the application directory (self-contained),
/// System32 and the framework package directory the bootstrapper added, never the
/// current directory or `PATH`.
struct Exports {
    _windowing_core: Library,
    _framework_udk: Library,
}

impl Exports {
    fn load() -> Result<Self> {
        const CORE: &str = "Microsoft.UI.Windowing.Core.dll";
        const UDK: &str = "Microsoft.Internal.FrameworkUdk.dll";
        let flags = LOAD_LIBRARY_SEARCH_DEFAULT_DIRS as u32;
        let windowing_core =
            Library::load(w!("Microsoft.UI.Windowing.Core.dll"), flags).map_err(step(CORE))?;
        let framework_udk =
            Library::load(w!("Microsoft.Internal.FrameworkUdk.dll"), flags).map_err(step(UDK))?;
        let pre_translate = windowing_core.symbol(CORE, c"ContentPreTranslateMessage")?;
        let id_from_hwnd = framework_udk.symbol(UDK, c"Windowing_GetWindowIdFromWindow")?;
        let hwnd_from_id = framework_udk.symbol(UDK, c"Windowing_GetWindowFromWindowId")?;
        PRE_TRANSLATE.store(pre_translate, Ordering::Release);
        WINDOW_ID_FROM_HWND.store(id_from_hwnd, Ordering::Release);
        HWND_FROM_WINDOW_ID.store(hwnd_from_id, Ordering::Release);
        Ok(Self {
            _windowing_core: windowing_core,
            _framework_udk: framework_udk,
        })
    }
}

impl Drop for Exports {
    fn drop(&mut self) {
        PRE_TRANSLATE.store(0, Ordering::Release);
        WINDOW_ID_FROM_HWND.store(0, Ordering::Release);
        HWND_FROM_WINDOW_ID.store(0, Ordering::Release);
    }
}
