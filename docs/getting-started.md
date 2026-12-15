# Getting started

From `cargo new` to a window of native controls, then to a packaged app, then the patterns that
keep it fast. `examples/reading_list.rs` is a complete app built the way this page describes.

## Requirements

Rust 1.97 or later, and one of:

- macOS 26 or later on Apple silicon.
- iOS 26 or later on iPhone, built on a Mac with Xcode 26 or later.
- Windows 10 or 11 with the Windows App SDK 2.7 runtime ([windows.md](windows.md)).
- Linux on X11 or Wayland with Vulkan ([linux.md](linux.md)).
- Android 12 (API 31) or later, built with the Android SDK, NDK r30 and JDK 21
  ([android.md](android.md)).

## Start from the template

`templates/app` is a finished version of the steps below: a window, a manifest and an icon.

```sh
cargo generate --git https://github.com/slukedev/pelage templates/app --name my-app
cd my-app
cargo run
```

Without cargo-generate, copy it:

```sh
git clone --depth 1 https://github.com/slukedev/pelage
cp -r Pelage/templates/app my-app
cd my-app
cargo run
```

Either way the app is still called Hello: rename the package in `Cargo.toml`, set `[app] name`
and `id` in `NativeApp.toml`, and replace `icon.png` and `icon.svg`.

## Step by step

### 1. A crate

```sh
cargo new hello
cd hello
```

Use the GPUI revision the framework builds against, and take the patched platform crates from
this repository. Replace the `[dependencies]` section of `Cargo.toml`:

```toml
[dependencies]
pelage = { git = "https://github.com/slukedev/pelage" }
gpui = { git = "https://github.com/zed-industries/zed", rev = "90d8514059561f0e44af0a32e84e1c329cef3232" }
gpui_platform = { git = "https://github.com/zed-industries/zed", rev = "90d8514059561f0e44af0a32e84e1c329cef3232", features = ["font-kit"] }
log = "0.4"

# Without x11 and wayland, Linux windows are headless.
[target.'cfg(target_os = "linux")'.dependencies]
gpui_platform = { git = "https://github.com/zed-industries/zed", rev = "90d8514059561f0e44af0a32e84e1c329cef3232", features = ["font-kit", "x11", "wayland"] }

[patch."https://github.com/zed-industries/zed"]
gpui_macos = { git = "https://github.com/slukedev/pelage" }
gpui_windows = { git = "https://github.com/slukedev/pelage" }
gpui_linux = { git = "https://github.com/slukedev/pelage" }
gpui_platform = { git = "https://github.com/slukedev/pelage" }
```

The patched `gpui_platform` adds the iOS and Android branches zed's lacks; it changes nothing
on the other platforms.

### 2. A window

`src/main.rs`:

```rust
use gpui::{App, Context, Render, Window, prelude::*};
use pelage::{
    Toast, form_button_row, form_row, form_section, install_menus, native_form, native_root,
    show_toast, tokens, window_options,
};

struct Hello {
    name: String,
}

impl Render for Hello {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        native_root(
            native_form("hello").section(
                form_section()
                    .row(form_row("name", "Name").entry(
                        self.name.clone(),
                        cx.listener(|this, text: &String, _, cx| {
                            this.name = text.clone();
                            cx.notify();
                        }),
                    ))
                    .row(form_button_row(
                        "greet",
                        "Say Hello",
                        cx.listener(|this, _: &(), window, cx| {
                            let toast = Toast::new(format!("Hello, {}", this.name.trim()));
                            show_toast(toast, window, cx);
                        }),
                    )),
            ),
        )
        .title("Hello")
    }
}

fn launch(cx: &mut App) {
    tokens::init(cx);
    install_menus(cx);
    cx.open_window(window_options(), |_, cx| {
        cx.new(|_| Hello {
            name: String::new(),
        })
    })
    .expect("the window opens");
    cx.activate(true);
}

// Android starts the app from its activity; elsewhere this expands to nothing.
pelage::android_main!(launch);

fn main() {
    gpui_platform::application().run(launch);
}
```

```sh
cargo run
```

Android starts the app from its activity, so the launch code is a function that
`android_main!` names. The macro expands to nothing elsewhere, and `main` stays for the desktop.
`native_root` gives the window its platform chrome: a header bar on Linux, the title bar
everywhere else. `.title` and `.subtitle` are shown in the Linux header bar, as `AdwWindowTitle`
draws them; with a sidebar, `.sidebar_title` heads the sidebar's own bar. The others take the
window title.

### 3. The app's identity

One file names the app and holds its icon for every platform. `NativeApp.toml`, next to
`Cargo.toml`:

```toml
[app]
name = "Hello"
id = "com.example.hello"            # Reverse DNS you own. It names the app's folders and keys.
description = "Says hello."

[icon]
source = "icon.png"                 # Square, 1024 px or larger.
```

A build script checks it and passes the id and name to the app:

```toml
# Cargo.toml
[build-dependencies]
pelage-app = { git = "https://github.com/slukedev/pelage" }

[profile.dev.build-override]
opt-level = 2                       # Icons are resized in the build script.
```

```rust
// build.rs
fn main() {
    pelage_app::build::configure();
}
```

Then, first thing in `launch`:

```rust
if let Err(error) = pelage::system::configure(pelage::app_info!()) {
    log::warn!("configure: {error}");
}
```

The id names the app's data folder (`system::app_dirs`), its entries in the secure store, its
notifications and, passed as `WindowOptions::app_id`, how Linux matches windows to the desktop
entry. Every field is in [app.md](app.md).

### 4. A packaged app

`pelage-app` writes each platform's icons and manifests from `NativeApp.toml`:

```sh
cargo install --git https://github.com/slukedev/pelage pelage-app
pelage-app check
pelage-app generate            # every platform, into target/native-app
```

**macOS.** An `.app` is a folder:

```sh
cargo build --release
mkdir -p Hello.app/Contents/MacOS Hello.app/Contents/Resources
cp target/release/hello Hello.app/Contents/MacOS/
cp target/native-app/macos/Info.plist Hello.app/Contents/
cp target/native-app/macos/AppIcon.icns Hello.app/Contents/Resources/
codesign --force --sign - Hello.app
open Hello.app
```

**Linux.** Install the desktop entry, metainfo and icons, and put the binary on `PATH`:

```sh
cargo build --release
id=com.example.hello
install -Dm755 target/release/hello ~/.local/bin/hello
install -Dm644 target/native-app/linux/$id.desktop ~/.local/share/applications/$id.desktop
install -Dm644 target/native-app/linux/$id.metainfo.xml ~/.local/share/metainfo/$id.metainfo.xml
cp -r target/native-app/linux/icons ~/.local/share/
```

**Windows.** The build script links the icon and version into the exe. Ship it with
`Microsoft.WindowsAppRuntime.Bootstrap.dll` next to it and the Windows App Runtime installed, or
as an MSIX from `target/native-app/windows/msix`. A missing runtime is an error that says what
to install, not a crash. See [windows.md](windows.md).

**iOS.** iOS runs only `.app` bundles. Add the targets and build with the iOS 26 deployment
target:

```sh
rustup target add aarch64-apple-ios-sim aarch64-apple-ios
IPHONEOS_DEPLOYMENT_TARGET=26.0 cargo build --target aarch64-apple-ios-sim
```

`scripts/ios/bundle.sh` from this repository wraps an executable built elsewhere, as
`com.example.hello` here:

```sh
IOS_BUNDLE_ID_PREFIX=com.example Pelage/scripts/ios/bundle.sh hello \
    --binary target/aarch64-apple-ios-sim/debug/hello
```

`target/native-app/ios` has the Info.plist and icons for a bundle of your own. Signing and the
keys iOS needs are in [ios.md](ios.md).

**Android.** Add the targets and cargo-ndk:

```sh
rustup target add aarch64-linux-android x86_64-linux-android
cargo install cargo-ndk --version 4.1.2 --locked
```

`android_main!` is the entry point. Package the library with the Gradle project in
`android/sample` as the template, and `target/native-app/android` for the icons, label and
intent filters: [android.md](android.md).

In this repository, the scripts build and run any example on a simulator or device:

```sh
scripts/ios/run.sh reading_list                 # IOS_SIMULATOR_UDID=<udid> picks one
scripts/android/run.sh reading_list             # the only device adb sees
```

## Patterns

The UI thread only renders and handles input. Each pattern below is in
`examples/reading_list.rs`.

### Threading

Anything that can block runs off the UI thread. `spawn_background` runs the work on GPUI's
background executor and the result on the UI thread, unless something newer began meanwhile:

```rust
use pelage::{Debounce, Latest, spawn_background};

struct Search {
    query: String,
    shown: Vec<Item>,
    items: Arc<Vec<Item>>,    // cheap to clone into the background
    latest: Latest,           // a newer search makes an older answer stale
    debounce: Debounce,       // Debounce::new(Duration::from_millis(120))
    running: Option<Task<()>>,
}

impl Search {
    fn set_query(&mut self, query: String, cx: &mut Context<Self>) {
        self.query = query.clone();
        let items = self.items.clone();
        let latest = self.latest.clone();
        let this = cx.entity().downgrade();
        // Waits for a pause in typing; every keystroke replaces the pending call.
        self.debounce.call(cx, move |cx| {
            let task = spawn_background(
                cx,
                &latest,
                move || filter(&items, &query),          // background thread
                move |shown, cx| {                       // UI thread, only if still current
                    this.update(cx, |this, cx| {
                        this.shown = shown;
                        cx.notify();
                    })
                    .ok();
                },
            );
            this.update(cx, |this, _| this.running = Some(task)).ok();
        });
    }
}
```

- Keep the returned `Task`: dropping it cancels the work.
- `Latest::cancel` makes running work stale without starting more, for a view that closes.
- Clicks and toggles update state at once and never wait for I/O. Save afterwards.

### State

Keep the model in one entity and derive the rest. In the reading list, `links` is the model,
`shown` is the filtered, sorted view of it, and the sidebar's badge is a count of it. A change
updates the model, patches what is visible straight away, then refilters in the background.

Share large collections as `Arc<Vec<Arc<T>>>`: the background filter gets a clone of the outer
`Arc`, and an edit replaces one item without copying the others.

### Persistence

Store a small file in the app's data folder, written off the UI thread, atomically, after a
pause:

```rust
fn schedule_save(&mut self, cx: &mut Context<Self>) {
    self.dirty = true;
    let this = cx.entity().downgrade();
    self.save_debounce.call(cx, move |cx| {       // Debounce::new(Duration::from_millis(400))
        this.update(cx, |this, cx| this.save(cx)).ok();
    });
}

fn save(&mut self, cx: &mut Context<Self>) {
    self.dirty = false;
    let items = self.items.clone();
    cx.background_executor()
        .spawn(async move {
            let text = serialize(&items);
            // app_dirs creates the folder on first use, so it belongs off the UI thread too.
            let saved = pelage::system::app_dirs()
                .map_err(std::io::Error::other)
                .and_then(|dirs| write_atomically(&dirs.data.join("items.tsv"), text.as_bytes()));
            if let Err(error) = saved {
                log::warn!("save: {error}");
            }
        })
        .detach();
}

/// Written beside it, flushed, then renamed over it: a crash leaves the old file or the new.
fn write_atomically(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let partial = path.with_extension("partial");
    let mut file = std::fs::File::create(&partial)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    std::fs::rename(&partial, path)
}
```

- Keep one save in flight. A change made during a save marks the model dirty, and the save
  runs again when the first finishes.
- Load in the background at launch and show nothing until it arrives, rather than an empty state
  that flashes.
- On quit, write what is still pending: `cx.on_app_quit` returns a future the app waits for.
- A file that does not parse is not overwritten: keep working in memory and say so once.
- Secrets go in `system::SecureStore`, never in the file.

### Navigation

`NativeSidebar` is a desktop source list, and on iPhone and Android a root list that pushes
each page. Put the app's places in it: a few rows, such as All, Unread and Settings. Put the
items themselves, which can number thousands, in a `uniform_list` inside `native_scroll`, which
draws only the visible rows.

The content pane starts below a phone's bars and beside a sidebar:

```rust
let inset = SidebarMetrics::current(cx);
div().size_full().pl(inset.left).pt(inset.top).pr(inset.right).pb(inset.bottom)
```

and redraws when they change: `cx.observe_global::<SidebarMetrics>(|_, cx| cx.notify())`.

On a wide window show the list and the selected item side by side; on a narrow one show one at
a time with a back button. Decide by the content's width, not the platform, so a resized desktop
window behaves like a phone. `inset.content_size(window)` is that width and height: the window
less the insets and whatever the root already lays the content beside (on Linux the window frame,
the header bar and the sidebar).

Rows the app marks `.draggable(true)` drag onto rows marked `.accepts_drops(true)` and arrive at
`on_drop_row` (set `draggable_rows` in `SidebarOptions`); a `reorderable` sidebar's rows move
within their parent and arrive at `on_reorder`. Both work on macOS and Linux.

Where the sidebar collapses into pushed pages (a narrow Linux window, iPhone, Android under
600 dp), `show_content(true)` pushes the content page from code and `show_content(false)` pops
back to the list; on a wide window it decides which page shows once the window narrows, and a
row the person picks shows its page then too. `set_hidden(true)` takes the sidebar away
entirely (no list, toggle or back button) for a full-window first run. When the app pushes pages
of its own inside the content, call `set_content_back(true)` while it has any and pop one in
`on_content_back`: the root's back button and the back gesture then pop the app's page first, so
a pushed page never shows two Back buttons. macOS and Windows keep the sidebar beside the
content, so there `show_content` and the content back are no-ops.

### Sheets

`present_sheet` shows a view as the platform's sheet. `SheetHandle` changes it after it opens:
`set_title`, `set_subtitle`, `set_primary` (the label), `set_primary_enabled`, and `set_cancel`,
whose `done` flag makes the cancel button a Done that closes without asking (no edits, nothing to
lose). `Sheet::done_trailing` puts iOS's Done on the bar's trailing side, as Settings does,
for a sheet with no primary action. On macOS, where a sheet's title leads, a sheet with no primary action centers it; Linux,
iOS and Android's bottom sheet center theirs already, and Windows' `ContentDialog` and Android's
full-screen dialog keep theirs leading, as those platforms do. `metrics().content_width` is the
width the content gets inside the sheet's margins, so a layout never copies a platform's formula.

`push_page` pushes a page inside the sheet, with its title and a back button in the sheet's bar:

```rust
sheet.push_page(sheet_page("Repeat"), window, cx, |sheet, _, _| RepeatPage::new(sheet));
```

The back button, the platform's back key (Alt+Left, Command-[, Android's back gesture, iOS's
edge swipe) and `pop_page` pop it; Escape still closes the sheet, and Cancel and the primary
action belong to the root page. A step of a flow keeps its own Close and action:

```rust
let next = sheet.clone();
let page = sheet_page("Priorities")
    .cancel("Close")
    .primary("Next", move |window, cx| next.push_page(sheet_page("Schedule"), window, cx, Schedule::new))
    .primary_enabled(false);
```

Linux heads a pushed page as `AdwNavigationView` does: back alone at the start, the page's
action and its Close (a close button, or Done with `SheetPage::done`) at the end.
`SheetPage::done_trailing` puts a page's Done on iOS's trailing side too, as the root's.

`set_page_primary_enabled` enables the top page's action as its step becomes ready, and
`replace_top_page` swaps the top page's bar in place, keeping its content, so a last step can
become its result without pushing a page that brings a back button. `SheetPage::can_pop(false)`,
as `AdwNavigationPage`'s `can-pop`, hides the back button and stops the back key popping it:

```rust
sheet.replace_top_page(sheet_page("Day Closed").done_trailing("Done").can_pop(false), cx);
```

iOS pushes a `UINavigationController` page; elsewhere the sheet
keeps its own stack with the platform's push motion, which follows Reduce Motion.

### Menus and shortcuts

`install_menus` adds the standard menus. `extend_menu` adds commands to them and `add_menu`
adds menus of your own:

```rust
extend_menu(MenuSection::File, [MenuCommand::new("New Item", NewItem).key("cmd-n")]);
```

`cmd` is Ctrl on Windows, Linux and Android. Handle commands with `cx.on_action`; when a
command acts on a window, defer to it with `cx.defer`, since a shortcut pressed in that window
arrives while it is still handling the key. Avoid shortcuts that text fields use, such as
`cmd-backspace`, and bind bare keys like Delete in a key context that only the list has.

### Settings

Settings are a `native_form` of sections and rows. On the desktop open them in their own
window from the app menu's Settings command (`cmd-,`); on a phone make them a page of the root
list. Build the rows once and use them in both places. Apply a change at once; there is no Save
button.

A page that picks one of several values lists them as choice rows, each with a checkmark on the
chosen one and no chevron. A value that opens a menu of a few choices is a titled menu button:

```rust
form_row(repeat, repeat).choice(repeat == chosen, cx.listener(move |this, _, _, cx| { /* .. */ }));
native_titled_menu_button("due-day", "Tomorrow").entries(days).on_select(on_due);
```

Copy: one to three words per label, buttons named for what they do, an empty state that is a
short title and the one action that fills it, errors in one sentence.
