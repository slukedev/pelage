# Pelage

A fork of https://github.com/Cafekery/NativeGPUI

Native controls, chrome and menus for GPUI apps on macOS, iOS, Windows, Linux and Android, from one codebase.

| Platform | What renders the controls |
|---|---|
| macOS | Real AppKit views hosted over the GPUI window |
| iOS (iPhone) | Real UIKit views hosted over the GPUI view |
| Windows | Real WinUI 3 controls in XAML Islands over the GPUI window |
| Linux | GPUI, drawn to the libadwaita spec with Breeze adjustments on KDE |
| Android | Material 3 Expressive Compose controls hosted over the GPUI surface |

GPUI owns layout and state. Each platform owns what it can: pixels, input, accessibility and motion.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/macos-dark.png">
  <img alt="Gallery on macOS" src="docs/screenshots/macos-light.png">
</picture>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/ios-dark.png">
  <img alt="Gallery on iPhone" src="docs/screenshots/ios-light.png">
</picture>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/android-dark.png">
  <img alt="Settings form on Android" src="docs/screenshots/android-light.png">
</picture>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/windows-dark.png">
  <img alt="Gallery on Windows" src="docs/screenshots/windows-light.png">
</picture>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/linux-dark.png">
  <img alt="Gallery on Linux" src="docs/screenshots/linux-light.png">
</picture>

## Quick start

Requires Rust 1.97 or later. Start from the app template:

```sh
cargo generate --git https://github.com/slukedev/pelage templates/app --name my-app
cd my-app
cargo run
```

[docs/getting-started.md](docs/getting-started.md) goes from `cargo new` to a window and a packaged app on each platform, with the requirements, the dependencies and the GPUI revision to use, then the patterns: threading, state, persistence, navigation and settings. `examples/reading_list.rs` is a complete app built that way: a list with search, detail, settings, import and export, sharing, notifications and secure storage.

A settings page: a switch row, and a button row that asks before it acts and confirms with a toast.

```rust
use gpui::{App, Context, Render, Window, prelude::*};
use pelage::{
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

App services: set the app's identity at launch, ask before notifying, and keep a token in the system's secure store.

```rust
use pelage::system::{self, Notification, NotificationPermission, Secret, SecureStore};

fn launch(cx: &mut App) {
    // Before any other system call: the id names the app's folders and its secure store.
    system::configure(pelage::app_info!()).expect("a valid app id");
    // ...open the window
}

impl Account {
    fn remind(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let asked = system::request_notification_permission(window, cx);
        cx.spawn(async move |_, cx| {
            if !asked.await.is_ok_and(NotificationPermission::allows_posting) {
                return;
            }
            let reminder = Notification::new("Sync").body("Your notes are backed up.");
            if let Err(error) = cx.update(|cx| system::notify(reminder, cx)).await {
                eprintln!("notify: {error}");
            }
        })
        .detach();
    }

    fn save_token(&mut self, token: String, cx: &mut Context<Self>) {
        let saved = SecureStore::for_app().save("sync", Secret::from(token), cx);
        cx.spawn(async move |_, _| {
            if let Err(error) = saved.await {
                eprintln!("secure store: {error}");
            }
        })
        .detach();
    }
}
```

Run the examples with `cargo run --release --example reading_list`, `--example tabs` or `--example gallery` (on iOS, `scripts/ios/run.sh gallery`; on Android, `scripts/android/run.sh gallery`). On macOS, `custom_glass` and `glass_variants` also need `--features private-api` (undocumented material values and private AppKit selectors, off by default). Without it, `set_corner_radius` does nothing and windows keep the system's corners.

## Features

- **Controls:** buttons, checkboxes, radios, switches, segmented controls, pop-ups and combo boxes, sliders, steppers, progress and level indicators, spinners, text, search and secure fields, date pickers, color wells, path controls, labels, images, symbols, rules and scroll bars.
- **Forms:** settings pages of titled sections and rows (`native_form`, `form_section`, `form_row`): System Settings' grouped form on macOS, an inset-grouped `UICollectionView` list on iOS, Settings cards on Windows, `AdwPreferencesGroup` on Linux, Android 16 Settings' grouped list on Android. A row's title names its control for screen readers.
- **Alerts and toasts:** `present_alert` (NSAlert sheet, `UIAlertController`, `ContentDialog`, `AdwAlertDialog`, Material's `AlertDialog`) resolves to the chosen button; `show_toast` queues one toast at a time (a glass capsule on macOS and iOS, `InfoBar` on Windows, `AdwToast` on Linux, a `Snackbar` on Android).
- **Accessibility:** every control reports its platform role; `accessible_label` names icon-only controls and controls outside a form row.
- **Window and chrome:** platform title bars and toolbars; Mica and dark captions on Windows; a header bar on GNOME.
- **Sidebar:** a source list with groups, icons, row menus, expand and collapse, drag and drop, and minimal updates when the model changes. On iPhone it is a list that pushes each page, as Settings does, with a search field in its navigation bar.
- **Tabs and pages:** `NativeNavigation` gives a window tabs, each with its own stack of pages drawn by `native_pages`, and `native_page` gives each page its bar. On iPhone a `UITabBarController` with a search tab, a bottom accessory and a tab bar that minimizes on scroll; each tab a navigation stack whose pushes, pops and back swipe are UIKit's, the GPUI page moving with the bar, and bar buttons, menus and a prominent primary action per page. On Android a navigation bar on phones and a navigation rail from 600 dp, pages pushed with Material's motion and predictive back, and each page's top app bar actions, floating action button or FAB menu, floating toolbar and search view. Elsewhere the tabs are the sidebar.
- **Sheets:** `present_sheet` presents a GPUI view as a form sheet and resolves when it closes: a page sheet with detents, a grabber and a navigation bar on iOS, a window sheet sized to its content on macOS, a `ContentDialog` on Windows, an adaptive `AdwDialog` on Linux, and Material 3's modal bottom sheet or full-screen dialog on Android. Its `SheetHandle` sets the title, enables the primary button as the content becomes valid, and marks edits, which turn Cancel, Escape, a swipe down, a tap outside and Back into a question the app asks. Form rows on iOS and Android take swipe actions (`leading_swipe`, `trailing_swipe`).
- **Menus:** the menu bar on macOS, hardware keyboard commands on iOS, a title-area menu bar on Windows, a primary menu on Linux, and context menus everywhere, all from one menu model.
- **Theme and motion:** live light and dark, accent, high contrast and reduced motion from the OS, and dynamic colour from the wallpaper on Android; springs and curves with macOS, Fluent, Adwaita and Material 3 Expressive presets, timed by the display's refresh rate.
- **Haptics:** `haptic` plays iPhone's and Android's feedback; a no-op elsewhere.
- **App services:** notifications, the app badge, sharing, reveal in the file manager, launch at login, keeping the display awake, requesting attention, secure storage (a locked store is its own error), opening links, the app's own link schemes and universal links delivered at launch and while running, whether the app is in front, network changes and background refresh, plus the app's folders and identity, in `pelage::system`. `supports` says what a platform cannot do. What each platform uses: [docs/system.md](docs/system.md).
- **Packaging:** one `NativeApp.toml` describes the app, and `pelage-app` writes every platform's icons, Info.plist, manifests and resources from it, from `build.rs` or the command line. See [docs/app.md](docs/app.md).
- **Custom components:** `pelage::kit` gives app code each platform's spacing, radii, control heights, type, colours, focus ring, state layers and motion, with hover, press and focus tracking, so a component drawn with GPUI still feels native; `native_view` hosts a view made with AppKit, UIKit or WinUI. See [docs/components.md](docs/components.md).
- **Platform extras:** pull to refresh on iPhone (`native_scroll(..).on_refresh`). On macOS only: toolbars with groups, search and share items, popovers, sheets, an inspector, liquid glass and materials, Quick Look, Services, AirDrop and share sheets, window tabs; see [docs/macos.md](docs/macos.md).

Platform-only options compile everywhere and are ignored where they do not apply, so app code needs no `cfg`.

## Threading model

- The UI thread only diffs props, applies them and dispatches input. Native views never leave it.
- Anything that can block (I/O, decoding, portals, file dialogs) runs on GPUI's background executor via `spawn_background`; stale results are dropped by a `Latest` token.
- Feedback is immediate: hosted controls draw their own pressed state, and drawn controls change state in the input event itself, in the same frame.
- Motion runs on elapsed time at the display's refresh rate, and nothing ticks while idle.

## More

- [docs/getting-started.md](docs/getting-started.md): a new app, packaging, and the patterns that keep it fast.
- [ARCHITECTURE.md](ARCHITECTURE.md): the shared core and the per-platform realizers.
- [docs/macos.md](docs/macos.md), [docs/ios.md](docs/ios.md), [docs/android.md](docs/android.md), [docs/windows.md](docs/windows.md) and [docs/linux.md](docs/linux.md): platform notes and deployment.
- [docs/system.md](docs/system.md): app services per platform. [docs/app.md](docs/app.md): `NativeApp.toml` and packaging.
- [docs/components.md](docs/components.md): building your own components.
- [CONTRIBUTING.md](CONTRIBUTING.md): building, the gate and commit style.
- [SECURITY.md](SECURITY.md): reporting a vulnerability.

## License

MIT; see [LICENSE](LICENSE). `crates/gpui-macos`, `crates/gpui-windows` and `crates/gpui-linux` are zed's platform crates plus small patch series, `crates/gpui-platform` is zed's with iOS and Android branches, and `crates/gpui-ios` and `crates/gpui-android` are this project's own iOS and Android platforms for GPUI. All of them are under Apache-2.0. Not affiliated with or endorsed by Apple, Microsoft, GNOME or Google.
