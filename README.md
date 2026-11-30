# NativeGPUI

Native controls, chrome and menus for GPUI apps on macOS, Windows and Linux, from one codebase.

| Platform | What renders the controls |
|---|---|
| macOS | Real AppKit views hosted over the GPUI window |
| Windows | Real WinUI 3 controls in XAML Islands over the GPUI window |
| Linux | GPUI, drawn to the libadwaita spec with Breeze adjustments on KDE |

GPUI owns layout and state. Each platform owns what it can: pixels, input, accessibility and motion.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/windows-dark.png">
  <img alt="Gallery on Windows" src="docs/screenshots/windows-light.png">
</picture>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/linux-dark.png">
  <img alt="Gallery on Linux" src="docs/screenshots/linux-light.png">
</picture>

macOS screenshots are pending: this revision was not run on a Mac.

## Quick start

Requires Rust 1.97 or later and one of: macOS 26 or later on Apple silicon; Windows 10 or 11 with the Windows App SDK 2.7 runtime; Linux on X11 or Wayland with Vulkan.

Use the GPUI revision the framework builds against, and take the patched platform crates from this repository:

```toml
[dependencies]
native-gpui = { git = "https://github.com/slukedev/NativeGPUI" }
gpui = { git = "https://github.com/zed-industries/zed", rev = "90d8514059561f0e44af0a32e84e1c329cef3232" }
gpui_platform = { git = "https://github.com/zed-industries/zed", rev = "90d8514059561f0e44af0a32e84e1c329cef3232", features = ["font-kit"] }

# Without x11 and wayland, Linux windows are headless.
[target.'cfg(target_os = "linux")'.dependencies]
gpui_platform = { git = "https://github.com/zed-industries/zed", rev = "90d8514059561f0e44af0a32e84e1c329cef3232", features = ["font-kit", "x11", "wayland"] }

[patch."https://github.com/zed-industries/zed"]
gpui_macos = { git = "https://github.com/slukedev/NativeGPUI" }
gpui_windows = { git = "https://github.com/slukedev/NativeGPUI" }
```

On Windows the app needs the Windows App SDK runtime installed and `Microsoft.WindowsAppRuntime.Bootstrap.dll` next to the exe. A missing runtime is an error that says what to install, not a crash. See [docs/windows.md](docs/windows.md). Linux specifics, such as portals and the header bar, are in [docs/linux.md](docs/linux.md).

A settings page: a switch row, and a button row that asks before it acts and confirms with a toast.

```rust
use gpui::{App, Context, Render, Window, prelude::*};
use native_gpui::{
    Alert, AlertRole, Toast, form_button_row, form_row, form_section, install_menus, native_form,
    native_root, present_alert, show_toast, window_options,
};

struct Account {
    sync: bool,
}

impl Account {
    fn sign_out(&mut self, _: &(), window: &mut Window, cx: &mut Context<Self>) {
        let alert = Alert::new("Sign Out?")
            .button("Cancel", AlertRole::Cancel)
            .button("Sign Out", AlertRole::Destructive);
        let answer = present_alert(alert, window, cx);
        cx.spawn_in(window, async move |_, cx| {
            if answer.await == Some(1) {
                cx.update(|window, cx| show_toast(Toast::new("Signed out"), window, cx))
                    .ok();
            }
        })
        .detach();
    }
}

impl Render for Account {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        native_root(
            native_form("account").section(
                form_section()
                    .title("Account")
                    .row(form_row("sync", "Sync").switch(
                        self.sync,
                        cx.listener(|this, on: &bool, _, cx| {
                            this.sync = *on;
                            cx.notify();
                        }),
                    ))
                    .row(
                        form_button_row("sign-out", "Sign Out", cx.listener(Self::sign_out))
                            .destructive(),
                    ),
            ),
        )
    }
}

fn main() {
    gpui_platform::application().run(|cx: &mut App| {
        install_menus(cx);
        cx.open_window(window_options(), |_, cx| cx.new(|_| Account { sync: true }))
            .unwrap();
        cx.activate(true);
    });
}
```

Run the gallery with `cargo run --release --example gallery`. On macOS, `custom_glass` and `glass_variants` also need `--features private-api` (undocumented material values and private AppKit selectors, off by default). Without it, `set_corner_radius` does nothing and windows keep the system's corners.

## Features

- **Controls:** buttons, checkboxes, radios, switches, segmented controls, pop-ups and combo boxes, sliders, steppers, progress and level indicators, spinners, text, search and secure fields, date pickers, color wells, path controls, labels, images, symbols, rules and scroll bars.
- **Forms:** settings pages of titled sections and rows (`native_form`, `form_section`, `form_row`): System Settings' grouped form on macOS, Settings cards on Windows, `AdwPreferencesGroup` on Linux. A row's title names its control for screen readers.
- **Alerts and toasts:** `present_alert` (NSAlert sheet, `ContentDialog`, `AdwAlertDialog`) resolves to the chosen button; `show_toast` queues one toast at a time (`InfoBar` on Windows, `AdwToast` on Linux).
- **Accessibility:** every control reports its platform role; `accessible_label` names icon-only controls and controls outside a form row.
- **Window and chrome:** platform title bars and toolbars; Mica and dark captions on Windows; a header bar on GNOME.
- **Sidebar:** a source list with groups, icons, expand and collapse, drag and drop, and minimal updates when the model changes.
- **Menus:** the menu bar on macOS, a title-area menu bar on Windows, a primary menu on Linux, and context menus everywhere, all from one menu model.
- **Theme and motion:** live light and dark, accent, high contrast and reduced motion from the OS; springs and curves with macOS, Fluent and Adwaita presets, timed by the display's refresh rate.
- **Platform extras (macOS only):** liquid glass and materials, Quick Look, Services, AirDrop and share sheets, window tabs.

Platform-only options compile everywhere and are ignored where they do not apply, so app code needs no `cfg`.

## Threading model

- The UI thread only diffs props, applies them and dispatches input. Native views never leave it.
- Anything that can block (I/O, decoding, portals, file dialogs) runs on GPUI's background executor via `spawn_background`; stale results are dropped by a `Latest` token.
- Feedback is immediate: hosted controls draw their own pressed state, and drawn controls change state in the input event itself, in the same frame.
- Motion runs on elapsed time at the display's refresh rate, and nothing ticks while idle.

## More

- [ARCHITECTURE.md](ARCHITECTURE.md): the shared core and the per-platform realizers.
- [docs/windows.md](docs/windows.md) and [docs/linux.md](docs/linux.md): platform notes and deployment.
- [CONTRIBUTING.md](CONTRIBUTING.md): building, the gate and commit style.
- [SECURITY.md](SECURITY.md): reporting a vulnerability.

## License

MIT; see [LICENSE](LICENSE). `crates/gpui-macos` and `crates/gpui-windows` are zed's platform crates plus small patch series, under Apache-2.0. Not affiliated with or endorsed by Apple, Microsoft or GNOME.
