# Architecture

Pelage lets one GPUI app look and behave like it belongs on macOS, iOS, Windows, Linux and Android. GPUI owns layout, state and rendering of app content. Each platform owns the pixels and behavior of its controls wherever that platform allows it.

## ADR-001: Shared core, per-platform realizers

**Status:** Accepted  **Date:** 2026-11-29  **Deciders:** Luke

### Context

- The crate hosts real AppKit views over a GPUI window. About 85% of `src/` called AppKit directly, and the crate compiled to nothing off macOS.
- Windows can host real WinUI 3 controls through XAML Islands (`DesktopWindowXamlSource`, Windows App SDK 2.x). That needs a patched `gpui_windows`: DirectComposition must not draw above child HWNDs, and the message loop must call `ContentPreTranslateMessage`.
- Linux has no way to embed GTK4 widgets in a foreign window (GtkSocket is gone in GTK 4, and Wayland has no cross-client embedding). Native there means platform specs plus portals.
- Apps must be written once. Platform differences belong to the framework, not to app code.

### Decision

One public API. Three realizers behind it.

| Concern | macOS | Windows | Linux |
|---|---|---|---|
| Controls | AppKit views over GPUI (hosted) | WinUI 3 islands over GPUI (hosted) | GPUI-drawn to libadwaita / Breeze spec (composed) |
| Sidebar | NSSplitView + NSOutlineView | NavigationView in an island | GPUI-drawn navigation sidebar |
| Menus | Menu bar | MenuBar in the title area, MenuFlyout for context menus | Primary menu in the header bar, GPUI popover menus |
| Window | NSWindow chrome, glass, toolbar | DWM: Mica, dark caption, rounded corners | Client-side header bar on GNOME, server-side on KDE |
| Theme | NSAppearance, KVO | UISettings + ColorValuesChanged | xdg Settings portal: color-scheme, accent-color, contrast, reduced-motion |
| Dialogs | NSOpenPanel | IFileDialog | FileChooser portal |

### Options considered

- **A. Shared core + realizers (chosen).** Builders, values, host bookkeeping, theme model, motion and threading helpers are written once. Each platform implements a narrow backend. It has medium complexity, keeps app code free of `cfg`, and lets each platform deviate where its users expect it.
- **B. GPUI-drawn everywhere.** This is the simplest option and gives identical behavior everywhere. It loses system behavior on macOS and Windows (accessibility, text input, IME, autofill, platform motion) and drifts with every OS release. Rejected.
- **C. Separate crates per platform with no shared API.** This gives maximum fidelity but triples app code. Rejected.

### Consequences

- Apps call `native_button(..)` and get NSButton, a WinUI Button, or an Adwaita button.
- Platform-only options (for example `bezel_style`) compile everywhere and are ignored where they do not apply. Their docs say so. App code stays `cfg`-free.
- macOS-only modules (glass, Quick Look, Services, AirDrop, window tabs) stay macOS-only and are documented as such.
- Windows apps ship the Windows App SDK runtime (see Deployment).
- Three vendored GPUI platform crates (`crates/gpui-macos`, `crates/gpui-windows`, `crates/gpui-linux`) must move to a new zed rev together.

## ADR-002: iOS as a fourth realizer, hosted like macOS

**Status:** Accepted  **Date:** 2026-11-29  **Deciders:** Luke

### Context

- GPUI's core is ready for touch at the pinned revision: `TouchEvent`, a gesture arena that turns touches into clicks, pans and pinches, and `WindowInsets` for the safe area and the keyboard. `gpui_apple` (Metal renderer, CoreText, GCD dispatcher, Keychain) already compiles for `target_os = "ios"`.
- Zed ships no iOS platform crate, and `gpui_platform::current_platform` has no iOS branch.
- UIKit can host its own views over a `CAMetalLayer` view the same way AppKit does over GPUI's `NSView`, so the macOS model carries over: real views where the platform has them, GPUI for the rest.
- An iPhone is not a small Mac. Its sidebar is a navigation stack, its menus are long presses and keyboard commands, its window is the whole screen, and its forms are Settings' lists.
- App code must not change. Every builder, prop and handler has to mean something on iOS or be documented as ignored.

### Decision

A fourth realizer in `src/platform/ios`, hosting UIKit views over the GPUI view through `Host<UIKitSurface>`, on a new GPUI platform crate, `crates/gpui-ios`. A vendored `crates/gpui-platform` returns it on iOS. iPhone only, iOS 26 and later.

| Concern | iOS |
|---|---|
| Controls | UIKit views over GPUI (hosted): `UIButton` configurations with glass styles, `UISwitch`, `UISlider`, `UISegmentedControl`, `UIStepper`, `UITextField`, `UIProgressView`, `UIDatePicker`, `UIColorWell`, `UILabel`, `UIImageView` with SF Symbols; pop-ups are buttons whose `UIMenu` is the primary action |
| Sidebar | Push navigation: a `UINavigationController` whose root is a `UICollectionView` inset-grouped list; a selection pushes its page and GPUI draws the page under a clear view controller |
| Menus | `UIMenu`s on buttons, `UIContextMenuInteraction` for context menus, `UIKeyCommand`s for the app's menu commands on a hardware keyboard |
| Window | One full-screen scene, edge to edge; content keeps to the safe area and the keyboard through `WindowInsets`, and the status bar follows the appearance |
| Theme | Trait changes (appearance, contrast, Dynamic Type) and the Reduce Motion and Reduce Transparency notifications, fed to `core::theme::feed` on change only |
| Dialogs | `UIDocumentPickerViewController` to open and to export, `UIColorPickerViewController`, links through `UIApplication` |
| Forms | A native `UICollectionView` list in the inset-grouped style, with list cells, hosted controls as accessories and real section headers and footers |

### Options considered

- **A. Hosted UIKit over GPUI (chosen).** The macOS model again: `core::host` does the bookkeeping, `src/platform/ios` the UIKit half. Controls get the system's touch handling, text input, accessibility, Dynamic Type and Liquid Glass, and they follow each iOS release without work here. It costs a second Apple realizer and a platform crate of our own.
- **B. GPUI-drawn on iOS.** The Linux model. It needs no platform views, but every control would be a copy of UIKit that drifts each release and lacks system text editing, VoiceOver and haptics. Rejected.
- **C. A SwiftUI or UIKit shell with GPUI only for content.** It gives the most native chrome, but apps would need Swift code and a second state model, and the shared builders would not reach iOS. Rejected.

### Consequences

- Apps call the same builders; `native_switch(..)` is a `UISwitch` on iPhone.
- Apps patch `gpui_platform` as well as the platform crates, and ship an `.app` bundle with the Info.plist keys in [docs/ios.md](docs/ios.md).
- Three vendored GPUI crates and `crates/gpui-ios` move to a new zed rev together.
- Platform-only props are ignored or mapped on iOS, and their docs say which. iOS-only additions such as haptics have a portable API that is a no-op elsewhere.
- No iPad, no multiple scenes and no sidebar column. Adding them later is new work in `src/platform/ios` and `crates/gpui-ios`, not an API change.

## ADR-003: Android as a fifth realizer, hosted Compose over GPUI

**Status:** Accepted  **Date:** 2026-12-01  **Deciders:** Luke

### Context

- GPUI's core has the hooks a phone needs at the pinned revision: insets, a back handler, the soft keyboard, and a gesture arena that already carries Android's fling model (`ScrollPhysics::FrictionSpline`). `gpui_wgpu` renders on Vulkan or GL with its own text system, and both build for Android unpatched.
- Zed ships no Android platform crate, and `gpui_platform::current_platform` has no Android branch.
- Android owns the UI thread's loop, the process lifetime, the window and the back gesture. Google's own toolkit is Jetpack Compose with Material 3. Material 3 Expressive lands there first; Material Components for views is in maintenance.
- Targeting API 36 removes choices: edge to edge is mandatory, predictive back is on, and on large screens orientation and resizability limits are ignored.
- An Android phone is not an iPhone. Its toasts are snackbars at the bottom, its dialogs put their buttons at the end, its settings are grouped lists, its back is a predictive gesture and its colours come from the wallpaper.
- App code must not change. Every builder, prop and handler has to mean something on Android or be documented as ignored.

### Decision

A fifth realizer in `src/platform/android`, hosting Material 3 Expressive Compose controls over GPUI's surface, on a new GPUI platform crate, `crates/gpui-android`, and a Kotlin library, `android/pelage`. The vendored `crates/gpui-platform` returns it on Android. Phones, foldables and tablets; minSdk 31, targetSdk 36, compileSdk 37.2.

One `ComponentActivity` holds GPUI's `SurfaceView` and a single `ComposeView` above it. That one composition draws every hosted control at the frame GPUI laid it out. Rust sends a frame's changes as one batch through one JNI call, and Kotlin sends control events back the same way. GPUI's frame runs inside Compose's frame clock (`withFrameNanos`). GPUI lays out and paints on the UI thread and hands a copy of the scene to the window's render thread, which acquires, encodes and presents, at most one frame drawing and one waiting, the newest winning; the UI thread never blocks on the GPU, so input is handled within a frame however slow presenting is. A frame's control batch is applied on the vsync after its pixels are drawn, so controls follow the content around them.

| Concern | Android |
|---|---|
| Controls | Material 3 Expressive composables over GPUI (hosted): shape-morphing buttons, `Switch`, `Checkbox` (`TriStateCheckbox` while mixed), `RadioButton`, connected button groups for segmented controls, the Expressive `Slider`, outlined text fields, exposed dropdown menus, wavy progress indicators and `LoadingIndicator`, date and time picker dialogs, `Text`, Material Symbols |
| Input | `dispatchTouchEvent` in the activity's root sends a touch to the control under it, or lets it fall through to GPUI; a drag that starts on a control inside a GPUI scroll area becomes GPUI's once it passes the touch slop |
| Feedback | `AlertDialog` with predictive back; `Snackbar` at the bottom, above the navigation bar and the keyboard |
| Forms | A hosted `LazyColumn` of segmented list items, grouped as Android 16's Settings groups them, under a `LargeFlexibleTopAppBar` that collapses as the list scrolls |
| Window | One activity, edge to edge; content keeps to the system bars, the cutout and the keyboard through `WindowInsets`; the bar icons follow the appearance |
| Theme | `MaterialExpressiveTheme`: night mode, dynamic colour (`dynamicLightColorScheme`, `dynamicDarkColorScheme`), contrast, font scale, the animator duration scale and the accessibility timeouts, fed to `core::theme::feed` on change only. GPUI content and hosted controls read the same scheme |
| Motion | `MotionScheme.expressive()` springs in Compose; `Motion::MATERIAL` gives GPUI content the same springs, both scaled by the animator duration scale |
| Frames | Choreographer frames on request only; a vote for the display's top refresh rate while a finger is down or GPUI animates, withdrawn at rest |
| Sidebar | Push navigation with predictive back on a phone, list and detail side by side from 600 dp; the page's large flexible top app bar is its title |
| Dialogs | Storage Access Framework pickers through `ContentResolver` file descriptors (folders unavailable); a Material colour sheet; http and https links in a Custom Tab, other allowed schemes through a browsable `ACTION_VIEW` intent |
| Menus | Menu commands as hardware keyboard shortcuts, listed by Meta+/; context menus as a Material `DropdownMenu` at the touch point |
| Accessibility | GPUI's accesskit tree mirrored into Compose semantics, interleaved with the hosted controls |
| Text input | GPUI-drawn editors get the soft keyboard through an `InputConnection` |

### Options considered

- **A. One ComposeView over GPUI, every control in one composition (chosen).** A new control is one keyed node, not a new view with its own owner, semantics tree and snapshot observers. A control that only moved is placed again without recomposing. GPUI's accessibility tree can be mirrored into the same semantics tree, so TalkBack can read GPUI text and controls in one order. It costs a Kotlin library, touch arbitration in the root layout and a wire format between Rust and Kotlin.
- **B. Framework `android.widget` views from JNI, no Kotlin.** No Gradle, but platform widgets draw `Theme.DeviceDefault`, not Material 3; every prop is a JNI call, hundreds per change for a long form; and there is no Material 3 Expressive. Rejected.
- **C. One ComposeView per control.** Reading order by view order and cheap moves, but each is a full `AndroidComposeView`: thirty of them cost tens of milliseconds and real memory, and the first frame of a form janks. Rejected.
- **D. GPUI-drawn Material 3, the Linux model.** Perfect glue and no JNI per control. It loses TalkBack fidelity, Autofill, Material motion and every Material update, and dynamic colour and font scaling must be derived again. Rejected for controls; GPUI still draws everything that is not one.
- **E. A Compose app shell with GPUI only for content.** The most native chrome, but apps would need Kotlin and a second state model, and the shared builders would not reach Android. Rejected; the Kotlin here is a library the app never writes.
- **Activity: `ComponentActivity`, not `NativeActivity` or `GameActivity`.** `NativeActivity` has no view tree, so no Compose, no back dispatcher and no activity results. `GameActivity` runs the app on its own thread, which would put GPUI and the controls on different threads. A `ComponentActivity` with a `SurfaceView` keeps everything on the UI thread and gets AndroidX's back, insets, results and lifecycle.

### Consequences

- Apps call the same builders; `native_switch(..)` is Material 3 Expressive's `Switch` on Android.
- Apps patch `gpui_platform` as on iOS and add one line, `pelage::android_main!(launch);`, which expands to nothing elsewhere. They package with the Gradle project in `android/` or their own, using the `pelage` library. See [docs/android.md](docs/android.md).
- `crates/gpui-android` joins the crates that move to a new zed rev together.
- The Kotlin library is part of the framework: a Gradle wrapper, AGP, Kotlin and a pinned Compose BOM (material3 1.5.0). The batch and event formats carry a protocol version, and golden files shared by the Rust and Kotlin tests keep both sides in step.
- Material 3 Expressive APIs that material3 1.5.0 marks experimental are opted into per file inside the library. App code never sees the opt-in.
- GPUI's pixels and the controls are presented by two buffer queues. Holding a frame's batch until the render thread has drawn it keeps controls from leading the pixels; they can trail them by a refresh. Synchronized presentation (GPUI rendering into `AHardwareBuffer`s merged with the view hierarchy's draw through `applyTransactionOnDraw`, API 34) is deferred; it may need a patched `gpui_wgpu`.
- One process, one task, one activity. Multiple windows and desktop windowing are new work in `crates/gpui-android`, not an API change.
- The sidebar, menus, context menus, file pickers, the accessibility mirror and the soft keyboard for GPUI-drawn text are realized on Android; picking folders answers `DialogError::Unavailable`, and [docs/android.md](docs/android.md) lists the rest of the limits.

## ADR-004: App services and packaging

**Status:** Accepted  **Date:** 2026-12-05  **Deciders:** Luke

### Context

- An app that looks native still has to ship: an icon set, an `Info.plist`, an MSIX manifest, a desktop entry, an Android manifest, and the same name, id and version in each. Every platform spells them differently, and a typo shows up only on that platform.
- Apps also need the system around them: notifications, a badge, sharing, launch at login, keeping the display awake, secure storage, their own folders. Each platform has a current API for each (`UNUserNotificationCenter`, `SMAppService`, the Windows App SDK's `AppNotificationManager`, xdg-desktop-portal, `NotificationManagerCompat`, Android Keystore) and older ones that still work but are deprecated or weaker.
- Not every platform has every service. Linux has no share sheet, phones have no login items, Android has no badge count. A call that does nothing in silence hides that from the app.
- Most of these calls block (the Keychain, D-Bus, the registry, JNI) or prompt the user, and the UI thread must never wait on them.
- Secrets and paths cross a trust boundary here: what the app passes in, and what the OS hands back.

### Decision

Two parts, apart from the controls.

`pelage::system`, a facade like `dialogs`, over a pure core in `src/core/system` and one `app_services` module per platform. The core validates every input and owns every decision that needs no OS: id and text rules, the folder layout, badge clamping, share requests that parse links and resolve paths. It is crate-private; only what `pelage::system` re-exports is public. The platform module makes the OS calls. Every call that can block returns a `Task` that settles on the background executor or through the OS's own callback. `supports(Capability)` answers, without I/O, what the platform cannot do at all, and those calls answer `SystemError::Unsupported`.

| Concern | macOS | iOS | Windows | Linux | Android |
|---|---|---|---|---|---|
| Notifications | `UNUserNotificationCenter` | `UNUserNotificationCenter` | `AppNotificationManager` | Notification portal or server | `NotificationManagerCompat` |
| Launch at login | `SMAppService` | none | `Run` key or MSIX `StartupTask` | autostart entry or Background portal | none |
| Secure storage | Keychain | Keychain | Credential Manager | Secret Service, encrypted session | Keystore AES-GCM |

`crates/pelage-app`, a workspace crate with no GPUI dependency. It reads and validates `NativeApp.toml` and writes every platform's icons and packaging files deterministically, from `build.rs` or as a command. Its build helper sets the `PELAGE_APP_*` variables that `app_info!()` reads, so the running app and its packages agree on who it is. [docs/system.md](docs/system.md) and [docs/app.md](docs/app.md) have the details.

### Options considered

- **A. One facade, a pure core, a module per platform (chosen).** Validation and decisions are written once and tested on any host; each platform is a thin layer of OS calls. App code needs no `cfg`.
- **B. Recommend existing crates (`notify-rust`, `keyring`, `directories`, `auto-launch`).** Less code here, but each covers some platforms, with its own error type and threading, and some use older APIs (`notify-rust` posts through `NSUserNotification` on macOS). None covers iOS and Android together. Rejected; `oo7` is used on Linux, behind the same facade.
- **C. A no-op where a platform lacks a service.** Simpler for the app until it ships a button that does nothing. Rejected for `Unsupported` and `supports`, except `request_attention`, which is documented as nothing on phones.
- **D. Packaging through each platform's tools only (Xcode, `cargo-bundle`, Gradle, `makeappx`).** Those still sign and pack; they do not share one description of the app, and some need the platform to run. Rejected for generation; signing stays with the platform tools.

### Consequences

- Apps call `system::notify(..)` and get each platform's notification, or an error that says what is missing.
- Each platform's pure decisions sit in their own files, compiled with `cfg(test)` on every host, so `cargo test --lib` on Linux covers the macOS, iOS, Windows and Android mappings.
- macOS notifications and login items need an app bundle; Windows notifications need the Windows App Runtime; the Linux services need a session bus. Each answers `Unavailable` without them.
- The Android library declares `POST_NOTIFICATIONS`, a `FileProvider` for shared files and a default notification icon, which apps can remove or replace.
- `pelage-app` is tested and linted in CI on Linux; its golden files change with any change to a generated format.

## Layout

```
src/
  lib.rs              re-exports; shared names everywhere, macOS-only names under cfg
  dialogs.rs          file dialogs, links, the screen colour picker: one API, a Task per call
  system.rs           app services: notifications, badge, share, reveal, login, keep awake,
                      attention, secure storage, folders, identity; app_info!, AwakeGuard, SecureStore
  core/               platform-neutral, #[deny(unsafe_code)]
    value.rs          NativeValue, ValueKind, ControlSize, Layer, CheckState, FileType, Symbol, handlers
    host.rs           Host<S: Surface>: slots, generation GC, paint order, restack plan, focus links, Dispatch
    host/tests.rs     Host driven against a recording fake Surface
    element.rs        NativeElement + hosted_element!, ComposedElement + composed_element!, Slot<H>
    a11y.rs           accessible_name, labelled: a form row's title names the control in it
    theme.rs          Theme global and feed(), Appearance, SystemColor names
    motion.rs         Spring, Curve, Easing, Motion presets (APPLE, FLUENT, ADWAITA), Animation, animate
    exec.rs           Latest/Ticket, spawn_background, Debounce/debounce
    menu.rs           MenuEntry, MenuView, MenuCommand, MenuSection, TextCommand
    sidebar/          SidebarItem and events, model.rs (tree), plan.rs (plan_diff)
    dialogs.rs        what a dialog is asked for: file types, starting folder, link schemes
    alert.rs          AlertStyle, AlertRole, AlertKeys: the buttons Return and Escape pick
    toast.rs          ToastQueue: one toast shown, the rest queued, timed while not hovered
    sheet_stack.rs    the sheets Linux and Windows draw over a window: stack, focus, motion
    system/           app services' checks and decisions: AppInfo and id rules, folder layouts,
                      Notification, ShareRequest (resolves paths), Secret (zeroized), errors
  controls/           builders, the public API: props and setters shared by every platform
    alert.rs toast.rs form.rs   present_alert, show_toast, native_form and its rows
    sheet.rs          present_sheet and SheetHandle: the chrome, edits and the ways out
  platform/
    mod.rs            the realizer contract
    interim.rs        GPUI's prompt, where WinUI cannot show an alert
    shell_dialogs.rs  GPUI's own file panels (macOS, Windows)
    */app_services    pelage::system per platform; their pure rules (macos/app_services/rules.rs,
                      ios/app_services_rules.rs, windows/app_services_rules.rs,
                      android/app_services_plan.rs) are tested on any host
    macos/            AppKitSurface, NativeHost = Host<AppKitSurface>, controls/, chrome/, materials/,
                      feedback.rs, menus, quicklook, services, surfaces, system/ (tokens, wording)
    ios/              UIKitSurface, NativeHost = Host<UIKitSurface>, controls/, feedback/ (alert,
                      toast, form), navigation/ (the sidebar's push stack), menus (UIKeyCommand),
                      context_menu, scroll (native_scroll), dialogs, haptics, system/ (tokens);
                      plan.rs and rules.rs hold its pure decisions, tested on any host; see docs/ios.md
    windows/          IslandSurface (surface.rs), controls/, feedback.rs, focus.rs (Tab ring),
                      sidebar, menus, titlebar, palette, runtime; see docs/windows.md
    linux/            composed controls/, feedback/ (alert, toast, form), chrome/ (header bar,
                      frame, sidebar), tokens/ (Adwaita, Breeze), portals; see docs/linux.md
    android/          ComposeSurface and the frame batch (host.rs, batch.rs), controls/ (Material
                      nodes; rules.rs picks the button), feedback/ (alert, snackbar, form), root
                      (top app bar, insets), system/ (theme record, tokens), haptics, sidebar
                      (list and detail), menus (keyboard shortcuts), context_menu, a11y (the
                      semantics mirror), dialogs and picks (SAF answers), scroll;
                      rules.rs, batch.rs and the controls' props are pure, tested on any host;
                      see docs/android.md
crates/pelage-app  NativeApp.toml: validation, icons (.icns, .ico, PNG sets), Info.plist, MSIX and
                      application manifests, .res, desktop entry, AppStream, Android resources; the
                      build.rs helper; no GPUI dependency
crates/winui          WinUI 3 bindings, the island host and the Windows App SDK bootstrap
crates/gpui-macos     vendored zed gpui_macos + patches
crates/gpui-ios       GPUI's iOS platform: UIScene lifecycle, CAMetalLayer view, display link, touch,
                      keys, UITextInput, insets, VoiceOver; NativeWindow hooks for the realizer
crates/gpui-android  GPUI's Android platform: JNI entry, ALooper dispatcher, SurfaceView swapchain
                      drawn on a per-window render thread (render.rs), Choreographer frames, touch,
                      keys, the InputConnection (ime.rs), the accessibility tree, insets, system
                      fonts; hooks for the realizer
crates/gpui-platform  vendored zed gpui_platform with iOS and Android branches
crates/gpui-windows   vendored zed gpui_windows + patches (island z-order, message filter)
crates/gpui-linux     vendored zed gpui_linux + patches (opaque X11 visual without DRI3)
android/              the Gradle project: pelage (the Kotlin library: PelageActivity, the
                      ComposeView control layer, Material 3 Expressive composables, navigation/,
                      menus/, dialogs/, links/, the InputConnection, theme feed, services/:
                      notifications, share sheet and FileProvider, Keystore secure store)
                      and sample (the APK that packages an example's library)
```

A realizer implements `Element` for each builder in `controls/`; builder fields are `pub(crate)`
for it. Until a platform has one, its builders compile but are not elements.

## Element model

- **Hosted (macOS, iOS, Windows, Android).** A builder implements `NativeElement { type Host; layout; paint }`
  and `hosted_element!` turns it into an element. `layout` returns a cached fitting size, keyed by
  control type and props. `paint` gets a `Slot` (key, bounds, content mask) and claims the view
  with `Host::claim`, which reuses it if its type, layer and parent match. The platform diffs
  props against the live view. `native_root` calls `Host::commit` once per frame:
  - retires views not painted this frame, and the event routes they own;
  - if every surviving view kept its relative order, inserts only the new ones next to a
    neighbour; otherwise restacks all;
  - rewrites only the focus links that changed.

  A `Surface` is the platform half: create a clip container, add, insert next to a sibling,
  remove, set frame, hidden and alpha, link focus, and the terminus that hands focus back to GPUI.
  `core/host/tests.rs` drives `Host` with a recording fake.

  On Android the `Surface` mutates nothing: each call becomes an op in the frame's batch, and
  props are diffed against a shadow of what Kotlin shows, so nothing is read back over JNI.
  Kotlin validates the whole batch before it applies any of it.
- **Composed (Linux).** A builder implements `ComposedElement::render`, returning GPUI elements,
  and `composed_element!` forwards layout and paint to them. Interaction state (hover, press,
  focus, the thumb position mid-drag) lives in keyed element state, so it updates in the same
  frame as the input.

## Feedback seam

Alerts, toasts and forms are one API in `controls/` over a `feedback` module per platform
(`platform/mod.rs` lists its four items). The shared side owns what must not drift: button order
and which button Return and Escape pick (`AlertKeys`), the toast queue and its timing
(`ToastQueue`), and an expander's open state (`Disclosure`). The platform side draws: `NSAlert`,
`UIAlertController`, `ContentDialog` on an overlay island, an `AdwAlertDialog` drawn in GPUI, or
Material's `AlertDialog`; a glass capsule (`NSGlassEffectView`, or `UIGlassEffect` at the top on
iOS), an `InfoBar`, an `AdwToast`, or a `Snackbar`; System Settings rows, a `UICollectionView`
list, Settings cards, boxed lists, or a Compose `LazyColumn` of segmented list items. Form rows
are GPUI-drawn except on iOS and Android and hold native controls, each named by its row's title
(`core::a11y`).

Sheets follow the same split. `SheetHandle` owns the chrome the content sets (title, primary
button, edits) and the rule every platform asks it: Cancel, Escape, a swipe, a tap outside and
Back close a sheet without edits and ask the content while it has them. macOS and iOS present a
GPUI window of kind `Dialog` (`apple/sheet_frame.rs` draws the Mac's title and buttons and
measures the content); Linux, Windows and Android draw the sheet in the asking window. On Windows
the host hides islands under the dialog (`Host::set_occluder`), since XAML would draw them over it.

## Threading

- The UI thread does only three things: diff props, apply them to views, and dispatch input. Platform view objects never leave it (`!Send`).
- I/O, decoding, portal calls, file dialogs, thumbnails, theme watchers and anything that can block run on GPUI's background executor. `core::exec::spawn_background` brings results back through `cx.spawn` and drops stale ones by a `Latest` generation token.
- Input handlers read the control's value synchronously inside the native callback, then defer the app handler with `cx.spawn` so GPUI is never re-entered.
- Feedback is immediate:
  - Hosted controls draw their own pressed and toggled states in the OS compositor before the app handler runs.
  - Composed controls flip their visual state in the input event and refresh the window in the same frame. The app's value reconciles on the next render.
- Motion runs at the display's refresh rate. `core::motion::animate` samples by elapsed time, never by frame count, and asks for another frame only while moving, so nothing ticks while idle. With `Theme::reduced_motion` an `Animation` is already over.
- On iOS a `CADisplayLink` runs at up to the screen's maximum rate and is paused whenever a tick neither drew nor asked for another frame, so an idle window costs no CPU. In the background the link stops and nothing touches Metal, which iOS would end the app for; the first foreground frame redraws everything.
- UIKit callbacks (control actions, delegates, trait changes) read what they need and defer GPUI work to a later main-queue turn, so GPUI is never re-entered from inside UIKit.
- On Android the UI thread is GPUI's main thread. Main-thread tasks run from an eventfd on its `ALooper`, at most 4 ms per looper turn, so input and Choreographer messages interleave with them. The first renderer is made and the system fonts are mapped on workers, never on the UI thread.
- Android frames come from Choreographer only on request, inside Compose's frame clock. A touch that needs a frame gets it in the same vsync, so touch to pixels is one frame. A frame that draws nothing stops the loop, and the refresh rate vote is withdrawn at rest.
- Compose control events reach Rust in one reused direct buffer; stale ones are dropped, and their handlers run a turn later, never inside the JNI call.

## Theme

`Theme` is a GPUI global holding appearance, accent, contrast, reduced motion, reduced transparency and the system font. Each platform calls `core::theme::feed` from its own source; windows refresh only when a field changed, and `Theme::observe` re-renders without a relaunch. `tokens::init` starts the feed on every platform. `SystemColor` names are shared. Values are resolved per platform: NSColor, Fluent tokens plus the UISettings accent, Adwaita / Breeze tokens plus the portal accent, or the roles of the Material colour scheme Kotlin reports (dynamic colour on Android).

## Security

- `unsafe` is confined to `platform/*`, `crates/winui`, `crates/gpui-ios` and `crates/gpui-android`. Every block carries a SAFETY comment. `core/` denies `unsafe_code`.
- iOS uses public UIKit API only: no private selectors and no `dlopen`. Values crossing from UIKit are checked for nil and class before use, and Objective-C callbacks that run Rust catch panics instead of unwinding into UIKit.
- Runtime DLLs load with `LoadLibraryExW(LOAD_LIBRARY_SEARCH_APPLICATION_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32)`, never the default search path.
- A missing Windows App SDK runtime returns an error that names what to install. It never crashes at load.
- Portal and OS inputs are treated as untrusted: values are clamped and validated, and their absence is tolerated.
- URLs open only through the platform opener (NSWorkspace, `UIApplication.open`, ShellExecuteW with the `open` verb on validated schemes, OpenURI portal). iOS also checks that UIKit parsed the same scheme the allowlist passed.
- On iOS a picked file's security scope is opened only for files the user picked, and held for the newest 32. Saved bytes are staged in the app's `tmp` and deleted after the export. The pasteboard is read only when the app pastes; enabling Paste asks `hasStrings`, which never prompts.
- On Android, Kotlin holds each activity as a handle (index and generation), never a pointer. Every native method checks it runs on the UI thread, and a panic aborts instead of unwinding into ART. A batch from a different protocol version is refused.
- Android apps export only their launcher activity, opt into `enforceIntentFilter`, declare no storage permission and read files through the Storage Access Framework only. Links refuse `intent:`, `android-app:`, `file:`, `content:` and `javascript:` whatever the allowlist says, and Kotlin parses the link again before it opens it.
- App services check every input in `core::system` before any of it reaches the OS. Shared links are parsed there, and `file`, `content`, `intent`, `android-app`, `javascript`, `data` and `vbscript` links are refused whatever the app's allowlist says. Errors and log lines name the backend, never a secret, an account or notification text.
- A `Secret` is zeroized on drop, prints as redacted and has no `Display`. Secrets live in the Keychain (this device only, after first unlock, never synced; an unsigned macOS build falls back to the login keychain, which stays on the Mac), Credential Manager (local machine), the Secret Service over an encrypted session (plain sessions are refused), or files encrypted with AES-256-GCM under an Android Keystore key in `no_backup/`, named by a hash of service and account.
- Shared and revealed paths are canonicalized off the UI thread, and must be regular files to share; the resolved path is what reaches the OS. On Android shared files are staged in one cache folder, the only one the library's non-exported `FileProvider` serves, by a read grant.
- A Linux autostart entry quotes and escapes the executable's path for `Exec`; the Background portal gets an argument list, never a shell string. Nothing shells out.
- `pelage-app` escapes every value for its format (XML, plist, desktop entry, `.rc`, Java properties), reads icons only inside the manifest's folder after resolving symlinks, checks PNG and SVG limits before decoding, and writes only inside the output folder, refusing a directory there that links elsewhere.
- CI runs `cargo deny` (advisories and licenses) on every push.

## Deployment (Windows)

Framework-dependent by default: the app needs the Windows App SDK runtime installed, plus the bootstrap DLL next to the exe. Self-contained mode is a cargo feature. See `crates/winui/README.md`.
