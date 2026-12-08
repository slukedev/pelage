# native-gpui-winui

WinUI 3 bindings for hosting XAML controls in a foreign Win32 window, generated for
Windows App SDK 2.7.0 with `windows-bindgen` 0.100. `lib` is `winui`; it compiles to nothing off
Windows.

- `WinUi::init` starts the runtime on the UI thread: OLE (STA), the bootstrapper, a
  `DispatcherQueue`, the XAML `Application` with `XamlControlsResources`, and XAML itself.
- `Island` is one `DesktopWindowXamlSource` in a parent HWND: place, show, hide, z-order and focus.
- `pre_translate` must see every message of the UI thread before it is translated.
- `bindings` also holds `AppNotificationManager` and `AppNotification` from the Foundation
  package, which work once the bootstrapper has run.
- Only `HWND`, `MSG` and `RECT` cross into other `windows` crate versions, as raw values.

## Deployment

| | Framework-dependent (default) | Self-contained (`self-contained` feature of `native-gpui`) |
|---|---|---|
| Next to the exe | `Microsoft.WindowsAppRuntime.Bootstrap.dll` from the `Microsoft.WindowsAppSDK.Foundation` 2.7.0 NuGet, `runtimes/win-<arch>/native` | the files of `Microsoft.WindowsAppRuntime.2.msix` (`Microsoft.WindowsAppSDK.Runtime` NuGet, `tools/MSIX/win10-<arch>`) and an application manifest registering their classes |
| On the machine | Windows App Runtime 2.7, from `RUNTIME_INSTALLER_URL` | nothing |
| At startup | `MddBootstrapInitialize2` resolves the installed framework package | nothing to resolve |

A missing runtime or bootstrapper is an `Error` naming what to install; nothing panics. DLLs load
with `LoadLibraryExW`: the bootstrapper from the application directory only, the runtime's own
exports from the application directory, System32 and the framework package directory the
bootstrapper registered, never the current directory or `PATH`.

## Application manifest

An island host's executable needs an application manifest declaring Windows 10 and later in
`supportedOS`, per-monitor v2 DPI awareness and Common Controls 6. Without one Windows runs it in
Windows 8 compatibility mode and XAML fails fast (`0xC0000409`) as the island starts. A GPUI app
gets one from GPUI's default `windows-manifest` feature; this crate's examples embed
`resources/host.manifest` through `build.rs`. Any other host embeds the same at link time
(`/MANIFEST:EMBED /MANIFESTINPUT:host.manifest` with MSVC's linker).

## Regenerating

`./regen.sh` downloads the three NuGet packages (cached under `~/.cache`), checks each against
the SHA-256 pinned in the script, unpacks it fresh, then `tools/regen` writes `src/bindings.rs` from `tools/regen/filter.txt`. The output is
deterministic: the same filter and packages give the same bytes. A filter entry names a type,
or members by ABI name (`get_X`, `put_X`, `add_X`/`remove_X`); `windows-bindgen` refuses names that
do not exist. Members of a class's non-default interface (`INavigationView2`) are reached with
`cast`.

## Licence

The crate is MIT or Apache-2.0. `src/bindings.rs` is generated from the `.winmd` metadata in the
Windows App SDK NuGet packages, which ship under the Microsoft Software License Terms for the
Windows App SDK; the same API definitions are published under MIT in `microsoft/WindowsAppSDK` and
`microsoft/microsoft-ui-xaml`. The bindings hold names, GUIDs and signatures only; no Microsoft
binary or metadata file is redistributed. The bootstrapper DLL an app ships is a file the NuGet
package places next to the app, which that licence permits redistributing. Confirm with counsel
before publishing the crate.
