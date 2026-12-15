# Android

Interactive controls are Material 3 Expressive composables, all in one Compose view hosted over
GPUI's surface. GPUI draws everything else with Vulkan, or GL where Vulkan fails, through
`crates/gpui-android`. Phones, foldables and tablets; Android 12 (API 31) and later.

## Requirements

- Rust 1.97 or later with both Android targets:

  ```sh
  rustup target add aarch64-linux-android x86_64-linux-android
  ```

- The Android SDK with `platforms;android-37.2`, `build-tools;37.0.0` and `platform-tools`, and
  NDK r30 (`ndk;30.0.16248370`). The scripts look for the SDK in `ANDROID_HOME`, then
  `ANDROID_SDK_ROOT`, `~/Android/Sdk`, `/opt/android-sdk` and `/usr/local/lib/android/sdk`, and
  for the NDK in `ANDROID_NDK_HOME`, else under the SDK.
- JDK 21. Gradle comes from the wrapper in `android/`.
- cargo-ndk 4.1.2: `cargo install cargo-ndk --version 4.1.2 --locked`.
- For the smoke, an emulator or device on API 31 or later, and Python 3 with Pillow for its
  capture checks.

## Patching

Take `gpui_platform` from this repository, as on iOS. Zed's has no Android branch; ours returns
`gpui_android::AndroidPlatform` there:

```toml
[patch."https://github.com/zed-industries/zed"]
gpui_macos = { git = "https://github.com/slukedev/pelage" }
gpui_windows = { git = "https://github.com/slukedev/pelage" }
gpui_linux = { git = "https://github.com/slukedev/pelage" }
gpui_platform = { git = "https://github.com/slukedev/pelage" }
```

Text on Android is `gpui_wgpu`'s, over the system's own font files; `font-kit` changes nothing
there.

## An app

Android owns the process and starts the app from Kotlin, so the entry point is a function, not
`main`. Name it in `android_main!`, which writes the library's `JNI_OnLoad` on Android and
expands to nothing elsewhere:

```rust
fn launch(cx: &mut gpui::App) {
    cx.open_window(pelage::window_options(), |_, cx| cx.new(|_| Account { sync: true }))
        .unwrap();
    cx.activate(true);
}

pelage::android_main!(launch);

fn main() {
    gpui_platform::application().run(launch);
}
```

`PelageActivity` loads the library and runs `launch` once its surface exists and the
system's primary font is loaded, so the first frame already has text. The theme feed starts
before `launch`, so the first frame also has the right colours. One activity shows the newest
open window, full screen. A window is not closed when the activity is recreated; the next
activity shows it again.

## Building an APK

`scripts/android/build.sh` builds an example as the app's JNI library and packages it with the
Gradle project in `android/`:

```sh
scripts/android/build.sh android_smoke                    # both ABIs, debug library
scripts/android/build.sh android_smoke --release --abi arm64-v8a
```

It prints the APK's path. For each ABI it builds the example with cargo-ndk, links it as a
shared library that exports only `JNI_OnLoad`, fails if a `LOAD` segment is not 16 KB aligned or
`JNI_OnLoad` is missing, and copies it into `android/sample/build/rust/<abi>/`. Then Gradle
builds the `sample` app around it. `--release` optimizes the Rust library; the APK is always the
debuggable variant signed with the debug key. The app id is `dev.sluke.pelage.<example>`;
`ANDROID_APP_ID_PREFIX` replaces the prefix.

The Gradle project has two modules:

| Module | What it is |
|---|---|
| `pelage` | The library: `PelageActivity`, the control layer and every composable, the theme feed and the JNI bridge. Declares one provider, not exported, for shared files, `POST_NOTIFICATIONS` and `ACCESS_NETWORK_STATE` (see System services) |
| `sample` | An app that packages one example's library, named by `-PngExample=<example>` |

Both use compileSdk 37.2 and minSdk 31; the sample targets SDK 36. Versions are pinned in
`android/gradle/libs.versions.toml`: AGP 9.5.3, Kotlin 2.4.21, the Compose BOM 2026.11.01
(material3 1.5.0), activity-compose 1.13.0, Gradle 9.9.3, JDK 21.

### Packaging your own app

Use `android/sample` as the template:

- **The library.** Depend on the `pelage` module, or on the AAR that
  `./gradlew :pelage:assembleRelease` builds.
- **The Rust library.** Build your crate for `arm64-v8a`, and `x86_64` for the emulator, as
  `lib<name>.so`, exporting only `JNI_OnLoad`. A `cdylib` works, as does an executable linked
  with `-shared` and a version script, which is how `build.sh` keeps an example's `main`. Put
  each in `jniLibs` under its ABI and keep `abiFilters` to those two.
- **The manifest.** Declare `dev.sluke.pelage.PelageActivity` as the sample does, with
  its meta-data `dev.sluke.pelage.lib_name` set to `<name>`, every `configChanges` value it
  lists (rotation, resizing and night mode are handled in place, never by recreation),
  `launchMode="singleTask"` (another app's launch intent then brings the app's own task forward
  instead of creating a second instance in the caller's task) and
  `windowSoftInputMode="adjustResize"`. Should a second instance exist anyway, the windows
  move to whichever instance started last and back when it finishes.
- **The app id** is your own `applicationId`.
- **Signing** is the app's. The repository has no release key and never will; add a
  `signingConfig` that reads your keystore from outside the source tree.
- **R8.** The library's `consumer-rules.pro` reaches your app by itself. It keeps the native
  methods `RegisterNatives` binds by name and the `@Keep` members Rust calls; do not override it.
  The sample minifies its release build with it.
- **16 KB pages.** Android 15 devices with 16 KB pages, and Play, need every native library
  16 KB aligned. NDK r30 links that way; keep `packaging.jniLibs.useLegacyPackaging = false` so
  the library stays uncompressed and aligned in the APK, and check it as `build.sh` does.

## Running

```sh
scripts/android/run.sh android_smoke                    # the only device adb sees
scripts/android/run.sh android_smoke emulator-5554 -- --release --abi x86_64
NG_SMOKE_PAGE=form scripts/android/run.sh android_smoke
```

`run.sh` builds, installs and launches the example and prints its process id. The device is
`ANDROID_SERIAL` unless one is named. Options after `--` go to `build.sh`. Every environment
variable named `NG_<NAME>` is passed as a launch extra, and a debuggable build sets it in the
app's environment before the library loads; a release build ignores them. The launch names the
launcher's action and category, since the sample opts into `enforceIntentFilter`. GPUI logs under
the `gpui` tag: `adb logcat -s gpui`.

## Checking it runs

`scripts/android/smoke.sh <example> <serial> <out-dir> [seconds]` installs an example, launches
it and fails if it died, crashed or panicked. Along the way it:

- screenshots it light, after its scripted taps, after a fling, dark while running and dark at
  launch, and fails on a blank capture or on light and dark captures that match;
- runs the steps the example logs (`smoke: step <n> ...`), each of which must log the line it
  promised;
- checks that the fling scrolled and that the status bar icons turned light in dark mode;
- records CPU ticks over 5 seconds at rest and the fling's frame stats.

`NG_SMOKE_PAGE` picks a page of `android_smoke`: the switch list by default, `controls` (every
hosted control), `feedback` (alerts and snackbars) or `form` (a settings page). CI's `android`
job builds both ABIs, runs clippy for both targets, the docs, `gpui_android`'s tests and the Kotlin
library's lint, unit tests and release build, then smokes every page on an API 36 emulator and
uploads the captures and logs as `android-smoke`.

## Manifest and security

| Choice | Why |
|---|---|
| Only the launcher activity is exported | Nothing else can be started from outside: no services, receivers or providers |
| `intentMatchingFlags="enforceIntentFilter"` | Android 16's safer intents: an intent reaches the activity only if it matches its filter |
| `enableOnBackInvokedCallback="true"` | Predictive back. The app's back callback is enabled only while GPUI has a back handler, so otherwise the system's back-to-home preview plays |
| `allowBackup="false"` and `dataExtractionRules` in the sample | Nothing the sample stores leaves the device: `allowBackup="false"` alone stops cloud backup only, and from Android 12 a device-to-device transfer still copies app data, so `res/xml/data_extraction_rules.xml` excludes every domain, credential and device protected, from both. Backup is the app's choice; copy the rules, or include what you want backed up. Not covered: files the user picks through the Storage Access Framework (theirs, not the app's), and a debuggable build, whose data `adb shell run-as` reads anyway |
| No storage permission | Files come through the Storage Access Framework only, one grant per pick |
| `NG_*` launch extras in debuggable builds only | A release build takes nothing from its launch intent |
| `POST_NOTIFICATIONS` in the library's manifest | `system::notify` works without manifest edits. Android asks the user only when the app calls `request_notification_permission`; an app that never notifies removes it with `<uses-permission android:name="android.permission.POST_NOTIFICATIONS" tools:node="remove" />`, and `notify` and the permission calls then answer `Unavailable` |
| `ShareFileProvider`, not exported | Serves only `cache/pelage-share/`, where `system::share` stages files, by a read grant to the app the user picks. Its authority is `<applicationId>.pelage.share`; it is a subclass, so the app's own `FileProvider` does not clash with it |

- **Links.** `open_url` opens `http`, `https` and `mailto`; `open_url_allowing` takes the app's
  own list. `intent:`, `android-app:`, `file:`, `content:` and `javascript:` are refused whatever
  the list says. Kotlin parses the link again and opens it only if both parses agree on the
  scheme, through an `ACTION_VIEW` intent in the browsable category (`ACTION_SENDTO` for
  `mailto`). No component is ever set from a link.
- **JNI.** Kotlin holds each activity as a handle, an index and a generation, never a pointer; a
  stale or forged handle resolves to nothing. Every native method runs on the UI thread or
  refuses, and a Rust panic aborts instead of unwinding into ART. Rust and Kotlin share a
  protocol version and refuse to start on a mismatch; a malformed batch is rejected before any
  of it applies.
- **Secure fields** hide their text, offer no copy or cut, ask for a keyboard that does not learn
  and mark their content as a password, so Autofill can fill them. They do not set
  `FLAG_SECURE`, which would block screenshots of the whole window.
- **The clipboard** is read only when GPUI pastes.
- **No WebView** and no network access in the framework.

## What is native

| Shared API | Android |
|---|---|
| `native_button` | A Material 3 Expressive button whose corners morph on press: filled when it is the default button, tonal otherwise, text and icon buttons in bars (toolbar and accessory bezels), outlined for `SmallSquare`, an assist chip for `Badge`, a help icon button, and an `expand_more` icon or text button for the disclosures. `.on(..)` makes it a toggle button |
| `native_checkbox` | `Checkbox`, `TriStateCheckbox` while mixed, with its title in one toggleable row |
| `native_radio` | `RadioButton` with its title, the row selectable |
| `native_switch` | `Switch`, the check in its thumb when on |
| `native_segmented` | A connected button group of toggle buttons; `SelectAny` keeps its set in Kotlin, `Momentary` checks nothing |
| `native_slider` | The Expressive `Slider`: the thin handle, stop indicators when it snaps, a detent haptic per step; `vertical(true)` is `VerticalSlider` |
| `native_stepper` | Android has none: a connected pair of tonal remove and add icon buttons that repeat while held |
| `native_progress` | `LinearWavyProgressIndicator`, the Expressive indeterminate wave while indeterminate; Small and Mini are the flat track |
| `native_spinner` | `LoadingIndicator`, its shapes morphing; with a fraction, `CircularWavyProgressIndicator` |
| `native_level` | A rating is a row of Material Symbols stars; other levels a linear meter coloured by its thresholds |
| `native_text_field` and kin | `OutlinedTextField` on `TextFieldState`, `OutlinedSecureTextField`, a search field with the Search IME action, and an exposed dropdown menu on an editable field for a combo box. The IME action submits and moves to the next hosted field. `text_align`, `font_weight` and `monospaced_digits` (`tnum`) apply to the text and the placeholder |
| `native_text_view`, `native_tabs`, `native_link` | A multi-line `OutlinedTextField` as tall as its lines, Material's `PrimaryTabRow`, and underlined primary text with a `LinkAnnotation`, so TalkBack reads a link |
| `native_popup` | An exposed dropdown menu: a read-only field showing the selected row. `pull_down(true)` is a button that opens the menu. Submenus open in place with a back row, as Android's popup menus do. `native_menu_button` is an `IconButton` opening the same `DropdownMenu`, submenus included, and `native_titled_menu_button` an `OutlinedButton` with its title and an expand arrow |
| `native_color_well` | A swatch that opens a sheet of Material's palette |
| `native_date_picker` | Field-like buttons opening Material's date and time picker dialogs; `Graphical` shows the calendar inline |
| `native_path_control` | A text button showing the leaf, its menu the ancestors |
| `native_label`, `native_symbol`, `native_image`, `native_rule` | `Text` in the body style, Material Symbols Rounded (SF Symbol names map to them), the app's drawable of that name, a `HorizontalDivider` or `VerticalDivider` |
| `native_raster` | GPUI draws the bitmap; no Compose node |
| `native_scroll`, `native_scroll_bars` | GPUI's own scrolling with Android's friction; the bars draw nothing but mark the scroll area, so a drag that starts on a control inside it still scrolls |
| `native_root(..).title(..)` | `LargeFlexibleTopAppBar` under the status bar; a form under it collapses it, and content scrolling under it tints it |
| `window_options()` | The activity, edge to edge; content keeps to the system bars, the cutout and the keyboard |
| `native_opacity`, `native_cached` | As elsewhere; hosted controls fade with their content |
| `present_alert` | `AlertDialog`: buttons at the end, dismissive left of confirming, stacked when they do not fit; destructive in the error colour. Back, with the dialog's predictive shrink, and a tap outside answer Cancel when there is one |
| `show_toast` | `Snackbar` at the bottom, above the navigation bar and the keyboard, 600 dp wide at most; a sideways swipe dismisses it. Its time stretches to the user's accessibility timeout |
| `native_banner` | A tonal strip (`surfaceContainerHigh`, the error container for an error) with the severity's icon, up to three lines of text and a text button, tonal when suggested, that moves under the text when both do not fit. Rust grows its frame as it opens with the motion scheme's spring; TalkBack hears it as a polite live region |
| `native_status_page` | Material's empty state in Compose: the symbol in the on-surface-variant colour, the title as a heading in Headline Small (Title Large when compact), the description in Body Medium and a filled button, centered and scrolling when the view is short |
| `native_split_button` | Expressive's `SplitButtonLayout`: a leading button for the action and a trailing button, checked while its `DropdownMenu` is open, its chevron turning with the motion scheme. Filled when suggested, tonal otherwise |
| `native_form` | A hosted `LazyColumn` laid out as Android 16's Settings: a section title in the primary color over segmented list items, then its footer. A switch row toggles as a whole, a pop-up row shows its value under the title, a text row edits in a dialog, a row that leads somewhere has a chevron, a choice row (`FormRow::choice`) a check in the primary color when chosen and no chevron, destructive rows use the error color, and rows with swipe actions are a `SwipeToDismissBox` that never removes the row: past the threshold it ticks, and let go it springs back and opens that side's actions as a menu at that edge, so a full swipe never runs one. TalkBack lists the actions on the row |
| `haptic` | `View.performHapticFeedback`, played only when touch feedback is on; selection and light ticks use the segment ticks on API 34 and later |
| `Theme`, `tokens` | See Theme and motion |
| `dialogs::open_url` | See Manifest and security |
| `NativeNavigation`, `native_pages` | A `ShortNavigationBar` under 600 dp, a `WideNavigationRail` from 600 dp, expanded from 1200 dp; each tab keeps its own stack of pages. See Tabs and pages |
| `native_page` | The page's bar: its title in the `LargeFlexibleTopAppBar` with a back arrow on a pushed page, trailing items as actions, the primary item as a FAB or FAB menu, and Android's own `toolbar` (a `HorizontalFloatingToolbar`) and `search` (`SearchBar` and its search view) |
| `present_sheet`, `dismiss_sheet` | Material 3's modal bottom sheet or full-screen dialog drawn in the window over a scrim; see Sheets |
| `NativeSidebar` | Material list and detail: push navigation with predictive back under 600 dp, the list beside the page from 600 dp; see Sidebar |
| `native_context_menu` | A Material `DropdownMenu` at the touch point on long press |
| `install_menus` and the menu API | Hardware keyboard shortcuts, listed by Meta+/ |
| `dialogs::open_files`, `save_file`, `pick_color` | Storage Access Framework pickers and a Material colour sheet; see Dialogs |

Props that do not apply are ignored: `control_size` on checkboxes, radios, segments and sliders
(Material has one size), `style` and `selected_bezel_color` on segmented controls, `bordered` on
pop-ups, `border_on_hover` on buttons, and `subtitle`, `header_start`, `header_end` and
`header_bar` on the root. macOS-only modules do not exist on Android.

## Material 3 Expressive

Every hosted control is drawn inside `MaterialExpressiveTheme`. These are real material3 1.5.0
APIs, most of them experimental there; the library opts in file by file, so app code never sees
`ExperimentalMaterial3ExpressiveApi`:

- the expressive `MotionScheme`, colour scheme, shapes and typography;
- `ButtonDefaults.shapes()` for shape-morphing buttons, `ToggleButton` and its tonal and outlined
  kinds, and `ButtonGroupDefaults`' connected shapes;
- `LoadingIndicator`, `LinearWavyProgressIndicator` and `CircularWavyProgressIndicator`;
- `Slider` and `VerticalSlider`;
- `SegmentedListItem` with `ListItemDefaults.segmentedShapes` for forms;
- `LargeFlexibleTopAppBar`;
- `ShortNavigationBar`, and `WideNavigationRail` with `WideNavigationRailItem`;
- `FloatingActionButtonMenu` with `ToggleFloatingActionButton`, and `HorizontalFloatingToolbar`
  with its vibrant floating action button;
- `SearchBar`, `ExpandedFullScreenSearchBar` and `ExpandedDockedSearchBar` on `TextFieldState`;
- `SplitButtonLayout` with `SplitButtonDefaults`' leading and trailing buttons.

Built from stable parts, because Android has no such widget: the stepper (a connected pair of
icon buttons), the colour well's palette sheet, the rating stars and level meter, the path
control, and the date picker's field-like buttons. Material Symbols are drawn from vector paths
in the library, with no icon font or icon library.

## Theme and motion

- **Colour.** Kotlin sends the system's look in one record whenever any of it changes: light or
  dark, the full Material colour scheme (the wallpaper's dynamic colours, or the expressive
  baseline when dynamic colour is off), contrast (API 34), the font scale, the animator duration
  scale and the accessibility timeouts. `Theme` changes only when a value did. GPUI content reads
  the same scheme through `tokens`: semantic colours resolve to its roles, and hues outside it
  are fixed Material tones.
- **System bars** are transparent, and their icons follow the appearance, including a night mode
  switch while the app runs.
- **Motion.** Compose animates hosted controls with `MotionScheme.expressive()`: spatial springs,
  which may bounce, for movement, and effects springs for colour and opacity. `Motion::native()`
  is `Motion::MATERIAL` on Android, the same springs for GPUI content. Both follow the animator
  duration scale; at 0 ("Remove animations") nothing moves and `Theme::reduced_motion` is set.
- **Refresh rate.** Motion is timed by the frame's timestamp, so it is the same at 60, 90 and
  120 Hz. While a finger is down or GPUI presents frames back to back, the surface votes for the
  display's top rate; at rest the vote is withdrawn.

## Threading

- The UI thread is GPUI's main thread. GPUI's main-thread tasks run from an eventfd on the UI
  thread's `ALooper`, at most 4 ms per looper turn, so input and Choreographer messages
  interleave with them.
- Background tasks run on `max(2, cores - 1)` worker threads. The first renderer is made on a
  worker, and the system fonts are memory-mapped off the UI thread.
- Each window draws on its own render thread. GPUI lays out and paints on the UI thread and hands
  the render thread a copy of the scene; that thread acquires the swapchain image, encodes and
  presents. One frame draws and one waits at most, a newer frame replacing the waiting one, so
  the UI thread never waits on the GPU or SurfaceFlinger and input is handled within a frame
  however slow presenting is. `surfaceDestroyed` waits until the render thread has dropped the
  swapchain; a lost device is recovered there; with nothing to draw it sleeps.
- Frames come from Choreographer on request only, inside Compose's frame clock: GPUI lays out and
  paints and writes the frame's batch. Kotlin applies the batch on the first vsync after the
  render thread has drawn that frame, so controls follow the pixels around them. A touch that asks for a frame gets it in that vsync. A frame that draws
  nothing stops the loop, so an idle window costs no CPU.
- Only the controls whose props changed recompose. A control that only moved is placed again
  without recomposing or measuring.
- A control flips its own state on touch, with its haptic, before Rust hears of it; the app's
  answer arrives as a prop and wins. A field keeps every keystroke the app has not answered yet.
- Control events are handled a turn later, never inside the JNI call, so GPUI is never
  re-entered from Kotlin.

## Navigation, menus, accessibility, text input and dialogs

### Sidebar

`NativeSidebar` is Material list and detail. On a window under 600 dp wide the list fills the
screen under a `LargeFlexibleTopAppBar` titled by `native_root(..).title(..)`, its rows
`SegmentedListItem`s with Material Symbols, badges and expandable groups. Tapping a row pushes
the page with the shared axis transition; back pops it, and the predictive back gesture slides
the page with the swipe and shows the list behind it, committing or cancelling as the system
decides. From 600 dp the list sits beside the page, the selected row highlighted, at the width
the app asked for, clamped to 320 to 412 dp. Only rows whose content changed are sent again.

The page's own bar is the page's title: the selected row's title in a `LargeFlexibleTopAppBar`,
with the back arrow on a phone. It starts expanded, collapses to the small bar as the page's
GPUI scrolling moves, and takes the scrolled colour once content passes under it. Pages start
their content below it (`SidebarMetrics::top`) and must not repeat the title as a heading.
A row's `on_menu` opens a Material menu on long press.

`show_content` pushes or pops the page from code under 600 dp, and from 600 dp decides which
shows once the window narrows. `set_hidden(true)` leaves the page alone in the window with no
list, top app bar or back of the list's. While `set_content_back(true)` is on, the back arrow and
the back gesture call `on_content_back` instead of returning to the list, so the app pops its own
pushed page first; that back has no predictive preview, since GPUI draws the page under it.

### Tabs and pages

`NativeNavigation` is the same API as on iOS: `set_tabs`, the selected tab, a stack of page
keys per tab, and `native_pages` drawing the selected tab's top page. Under 600 dp the tabs are
a `ShortNavigationBar` along the bottom; from 600 dp a `WideNavigationRail` at the start,
collapsed until 1200 dp and expanded from there, its menu button toggling it. A badge is drawn
as given. Kotlin draws the bar or rail over GPUI's surface and reports the room it takes, so
`SidebarMetrics` keeps content clear of it.

Each page's `native_page` bar becomes Material chrome. The title names the page in the
`LargeFlexibleTopAppBar` (the tab's title when the page has none). Trailing buttons are icon
buttons with their label as a tooltip: two fit on a phone and four from 600 dp, the rest and
every trailing menu's rows going under More options. The primary item is the floating action
button at the bottom end, in the rail's header beside a rail; a primary menu opens as the FAB
menu, which Back closes. The button hides while GPUI's scrolling moves down and returns on the
way up. `toolbar` items make a `HorizontalFloatingToolbar` at the bottom center, holding the
primary action as its vibrant floating action button. `search` puts a search icon in the top
app bar that expands into the full screen search view on a phone and a search bar docked beside
the title from 600 dp, with recent searches while the query is empty and grouped results after.
Leading items, large titles, the search tab, the accessory and minimizing are iOS only.

Pages push and pop with Material's shared axis X over 300 ms: the leaving page slides 30 dp
and fades out over the first 35%, the arriving one slides in and fades in over the rest, toward
the start for a push and the end for a pop; the bar changes halfway. Under Reduce Motion they
crossfade in 150 ms. On a pushed page the top app bar shows the back arrow. The arrow and the
system Back gesture both pop it and call `on_stack`. The gesture is a `PredictiveBackHandler`
that scrubs the pop with the swipe, as Navigation Compose does: the page under shows as the
swipe goes, a commit finishes the pop from there, and a cancelled swipe settles back.

### Sheets

`present_sheet` draws Material 3's modal bottom sheet over the window's page: at most 640 dp
wide, 28 dp top corners, `surfaceContainerLow`, a drag handle, over a 32% scrim. It opens at
its first detent (`Medium` is half the window, `Large` the window less 72 dp, `Height` the
content's height) with the motion scheme's spatial spring and closes with a faster one; under
Reduce Motion it crossfades in 150 ms. The sheet is as tall as its tallest detent. Dragging the
handle moves it between detents: let go, it settles on the nearest, a fling moves one detent
its way, and a tap on the handle steps to the next. A drag below half the lowest detent or a
fling down from it, a tap on the scrim, Back and `dismiss_sheet` close it; the predictive back gesture lowers
it with the swipe and a cancelled swipe brings it back. `dismissible(false)` keeps it open until
`dismiss_sheet` and keeps drags above the lowest detent. Sheets presented while one shows wait their turn, and the task resolves once
the sheet is gone. The page's hosted controls stop at the sheet's top edge, and the bar, rail
and page chrome ignore taps while it covers them.

A sheet with a title or buttons has a 56 dp header under its handle: Cancel as a text button,
the title in Title Medium, and the primary action as a filled button. `Detent::Fit` rests at the
content's own height. `dialog()` is the full-screen dialog for long forms: no handle or corners,
a 64 dp top app bar under the status bar with a close icon, the title in Title Large and the
primary action as a text button. While the content has edits (`SheetHandle::set_has_edits`),
a tap on the scrim, Back and a drag past the lowest detent ask it (`on_attempt_dismiss`)
instead of closing: the drag springs back, and the back gesture shows no preview.

`SheetHandle::push_page` pushes a page inside the sheet with Material's shared axis X: the
header shows a back arrow and the page's title (and subtitle) leading, and the primary action
stays with the root page; a page's own `SheetPage::cancel` and `primary` sit at the header's
end. The back arrow pops it, and so does the predictive back gesture, which
slides the page aside with the swipe before committing; a cancelled swipe settles back. Back on
the root page closes the sheet as before.

### Menus and keyboard shortcuts

`install_menus` and the rest of the menu API build the app's menus as on the desktop. Android
has no menu bar, so the commands become hardware keyboard shortcuts: every chorded command
runs from its chord when it is enabled, and Meta+/ lists them grouped by menu
(`onProvideKeyboardShortcuts`). `cmd` is Ctrl. A command without a chord has nowhere to show.

`native_context_menu` opens a Material `DropdownMenu` at the touch point on long press (or a
secondary click), with a haptic tick. Its rows are the same composables as `native_popup`'s,
submenus in place, destructive rows in the error colour.

### Accessibility

GPUI's accesskit tree is mirrored into Compose semantics in the control layer, one node per
GPUI node with its role, label, value, state and actions, and interleaved with the hosted
controls by position, so TalkBack reads GPUI content and controls in one order. The mirror is
written only while an accessibility service is on (and for 15 s after it goes). TalkBack's
actions on a GPUI node (click, focus, scroll, set value) go back to GPUI as accesskit actions.

### Text input

A GPUI-drawn editor that implements `EntityInputHandler` gets the soft keyboard through
`GpuiInputConnection`: composing text, selection, deletes around the cursor and the IME action
go to GPUI's input handler, and the keyboard shows when such an editor is focused by a tap and
hides when it loses focus. Hardware keys go through GPUI's key events as before.

### Dialogs

`open_files` and `save_file` use the Storage Access Framework (`OpenDocument`,
`OpenMultipleDocuments`, `CreateDocument`). The app gets a readable or writable file
descriptor from the `ContentResolver` as a `/proc/self/fd` path, kept open for the newest 32
picks; a provider that cannot give one is copied into the app's cache first. Picking folders
answers `DialogError::Unavailable`. `open_url` opens http and https links in a Custom Tab, and
any other scheme the app allowed through a browsable `ACTION_VIEW` intent, the scheme checked
again in Kotlin. `pick_color` shows a Material colour sheet.

### System services

`pelage::system` goes through the library's `AppServices`, which `PelageActivity`
attaches in `onCreate`. Blocking work (Keystore, files, the notification service) runs on GPUI's
background threads; the permission prompt, the share sheet and the screen flag on the UI thread.

- **Notifications** post through `NotificationManagerCompat` in one channel named after the app,
  tagged with the notification's id; the subtitle is the sub text in the header and a long body
  expands. Tapping one opens the launcher activity. A thread's notifications form a group with
  a silent summary, which goes when the last of them is withdrawn. On Android 13 and later
  `request_notification_permission` shows the system's prompt (one at a time; a second request
  answers `Unavailable`), and `notification_permission` answers `NotDetermined` until the user
  has been asked, and while Android would still ask again. The small icon is the drawable
  `ic_stat_notify`: declare your own of that name, a white glyph on transparency, or let
  `pelage-app` generate one ([app.md](app.md)).
- **The badge** is `Unsupported`: launchers draw it from the app's notifications.
- **Share** opens the system's share sheet. Files are copied into `cache/pelage-share/`
  (up to 1 GiB per share) and shared as `content://` URIs with a read grant. Copies stay an
  hour, for receivers that read late, and go at a later share or the next launch. Android does
  not report a dismissed sheet, so the answer is `Shared` once it shows.
- **Keep awake** sets `FLAG_KEEP_SCREEN_ON` while any guard lives, again on every activity that
  resumes.
- **Secure storage** encrypts each secret with AES-256-GCM under one Android Keystore key
  (StrongBox where the device has it, no user authentication), into `no_backup/pelage-secure/`.
  Files are named by a SHA-256 of service and account, which are also bound in as associated
  data, and written atomically. A secret whose key is gone or permanently invalidated, or whose
  file does not decrypt, is deleted and loads as `None`; any other Keystore failure (some
  devices report a passing one as an unrecoverable key) answers `Unavailable` and keeps the key
  and every item. Before the user first unlocks after a reboot it answers `Locked`.
- **Network** comes from `ConnectivityManager.registerDefaultNetworkCallback` and Data Saver's
  broadcast, reported on the UI thread; **the app's phase** from the activity's lifecycle.
- **Background refresh** is WorkManager periodic work (`androidx.work`, a dependency of the
  library). A run calls the app's handler on the UI thread while Pelage is loaded in the
  process; started for the work alone, the process reports it done at once.
- **App info** is the package name (`_` as `-`), label, `versionName` and `longVersionCode`;
  **system info** `Build.VERSION.RELEASE`, the default locale, and `Tablet` from a smallest width
  of 600 dp; **app dirs** `files/config`, `files/data`, `cache` and `no_backup/logs`.
- Reveal in file manager and launch at login are `Unsupported`; `request_attention` does nothing.

Every platform's behaviour is in [system.md](system.md).

### The examples

`examples/sections.rs` shows the tabs, a page with actions, search and a FAB menu, a page with a
floating toolbar that pushes another, a sheet holding a form with two detents, and form rows
with swipe actions:
`scripts/android/run.sh sections`.

### The gallery

`examples/gallery.rs` runs on Android unchanged: `scripts/android/run.sh gallery`.
`NG_GALLERY_PAGE=<page>` opens a page at launch. What has no Android counterpart is ignored, as
listed under What is native.

## Known limits

- Picking folders answers `DialogError::Unavailable`; menu commands without a chord do not
  show anywhere, as there is no menu bar.
- Back on the task's root finishes the activity and closes its windows; the process may live
  on, and launching the app again runs the launch function again to open its window.
- One process, one task, one activity, one visible window. No multiple windows or desktop
  windowing.
- GPUI's pixels and the controls reach the screen through two buffer queues. A frame's control
  batch is applied once the render thread has drawn that frame, so a moved control lands up to
  one refresh after the content around it, never before it.
- A sheet is dragged by its handle only, not by its content.
- While a page pushes or pops, the hosted controls of both pages are placed, faded with them.
- Content GPUI draws inside a form row, rather than a hosted control, does not show there.
- Material's date and time pickers have no seconds.
- Fixed hues (`SystemColor::SystemBlue` and the rest) are not yet harmonized toward the dynamic
  primary colour.
- Not there yet: thermal state, mouse pointer icons and opening the app from a link
  (`on_open_urls`).
- Only `arm64-v8a` and `x86_64` are built. The CI emulator renders on the CPU; real devices run
  only when someone installs a build.

### Deferred

- **Synchronized presentation.** On API 34 and later GPUI could render into its own
  `SurfaceControl` from a ring of `AHardwareBuffer`s, and every frame that moves a control would
  merge GPUI's buffer into the view hierarchy's draw with `applyTransactionOnDraw`, so both reach
  the screen in the same refresh. It needs Vulkan to render into an imported external texture,
  which may mean a patched `gpui_wgpu`. The plain `SurfaceView` swapchain stays the path for
  every device until then.
- Baseline profiles for the Compose library, to cut the first composition's cost at cold start.
