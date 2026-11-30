use windows_core::HRESULT;

pub type Result<T, E = Error> = core::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// No compatible `Microsoft.WindowsAppRuntime.2` framework package is installed.
    #[error(
        "Windows App Runtime {version} ({arch}) is not installed ({hresult}). Install it from \
         {url} or ship the app self-contained"
    )]
    RuntimeNotInstalled {
        version: &'static str,
        arch: &'static str,
        url: &'static str,
        hresult: HRESULT,
    },

    /// The framework-dependent bootstrapper DLL is not next to the executable.
    #[error(
        "Microsoft.WindowsAppRuntime.Bootstrap.dll was not found next to the executable ({0}). \
         Copy it from the Microsoft.WindowsAppSDK.Foundation {version} NuGet package \
         (runtimes/win-<arch>/native)",
        version = crate::WINDOWSAPPSDK_VERSION
    )]
    BootstrapDllMissing(windows_core::Error),

    /// The bootstrapper failed for a reason other than a missing runtime.
    #[error("MddBootstrapInitialize2 failed: {0}")]
    Bootstrap(windows_core::Error),

    /// A runtime DLL is loaded but lacks an export this crate needs.
    #[error("{export} was not found in {dll}")]
    MissingExport {
        dll: &'static str,
        export: &'static str,
    },

    /// The calling thread was initialized as a multithreaded apartment.
    #[error("WinUI requires a single-threaded (STA) UI thread, but this thread is MTA")]
    NotSta,

    #[error("WinUI is already initialized on this thread")]
    AlreadyInitialized,

    #[error("WinUI is not initialized on this thread; call WinUi::init first")]
    NotInitialized,

    /// A step of [`WinUi::init`](crate::WinUi::init) failed.
    #[error("{step} failed: {source}")]
    Init {
        step: &'static str,
        source: windows_core::Error,
    },

    #[error(transparent)]
    Windows(#[from] windows_core::Error),
}

impl From<Error> for windows_core::Error {
    fn from(error: Error) -> Self {
        match error {
            Error::Windows(error) | Error::Init { source: error, .. } => error,
            other => windows_core::Error::new(windows_core::HRESULT(E_FAIL), other.to_string()),
        }
    }
}

const E_FAIL: i32 = 0x8000_4005_u32 as i32;
