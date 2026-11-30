# Architecture

NativeGPUI lets one GPUI app look and behave like it belongs on macOS, iOS, Windows and Linux. GPUI owns layout, state and rendering of app content. Each platform owns the pixels and behavior of its controls wherever that platform allows it.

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
- Two vendored GPUI platform crates (`crates/gpui-macos`, `crates/gpui-windows`) must move to a new zed rev together.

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

## Layout

```
src/
  lib.rs              re-exports; shared names everywhere, macOS-only names under cfg
  dialogs.rs          file dialogs, links, the screen colour picker: one API, a Task per call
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
  controls/           builders, the public API: props and setters shared by every platform
    alert.rs toast.rs form.rs   present_alert, show_toast, native_form and its rows
  platform/
    mod.rs            the realizer contract
    interim.rs        GPUI's prompt, where WinUI cannot show an alert
    shell_dialogs.rs  GPUI's own file panels (macOS, Windows)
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
crates/winui          WinUI 3 bindings, the island host and the Windows App SDK bootstrap
crates/gpui-macos     vendored zed gpui_macos + patches
crates/gpui-ios       GPUI's iOS platform: UIScene lifecycle, CAMetalLayer view, display link, touch,
                      keys, UITextInput, insets, VoiceOver; NativeWindow hooks for the realizer
crates/gpui-platform  vendored zed gpui_platform with an iOS branch
crates/gpui-windows   vendored zed gpui_windows + patches (island z-order, message filter)
```

A realizer implements `Element` for each builder in `controls/`; builder fields are `pub(crate)`
for it. Until a platform has one, its builders compile but are not elements.

## Element model

- **Hosted (macOS, iOS, Windows).** A builder implements `NativeElement { type Host; layout; paint }`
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
- **Composed (Linux).** A builder implements `ComposedElement::render`, returning GPUI elements,
  and `composed_element!` forwards layout and paint to them. Interaction state (hover, press,
  focus, the thumb position mid-drag) lives in keyed element state, so it updates in the same
  frame as the input.

## Feedback seam

Alerts, toasts and forms are one API in `controls/` over a `feedback` module per platform
(`platform/mod.rs` lists its four items). The shared side owns what must not drift: button order
and which button Return and Escape pick (`AlertKeys`), the toast queue and its timing
(`ToastQueue`), and an expander's open state (`Disclosure`). The platform side draws: `NSAlert`,
`UIAlertController`, `ContentDialog` on an overlay island, or an `AdwAlertDialog` drawn in GPUI;
a glass capsule (`NSGlassEffectView`, or `UIGlassEffect` at the top on iOS), an `InfoBar`, or an
`AdwToast`; System Settings rows, a `UICollectionView` list, Settings cards, or boxed lists. Form
rows are GPUI-drawn except on iOS and hold native controls, each named by its row's title
(`core::a11y`).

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

## Theme

`Theme` is a GPUI global holding appearance, accent, contrast, reduced motion, reduced transparency and the system font. Each platform calls `core::theme::feed` from its own source; windows refresh only when a field changed, and `Theme::observe` re-renders without a relaunch. `tokens::init` starts the feed on every platform. `SystemColor` names are shared. Values are resolved per platform: NSColor, Fluent tokens plus the UISettings accent, or Adwaita / Breeze tokens plus the portal accent.

## Security

- `unsafe` is confined to `platform/*`, `crates/winui` and `crates/gpui-ios`. Every block carries a SAFETY comment. `core/` denies `unsafe_code`.
- iOS uses public UIKit API only: no private selectors and no `dlopen`. Values crossing from UIKit are checked for nil and class before use, and Objective-C callbacks that run Rust catch panics instead of unwinding into UIKit.
- Runtime DLLs load with `LoadLibraryExW(LOAD_LIBRARY_SEARCH_APPLICATION_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32)`, never the default search path.
- A missing Windows App SDK runtime returns an error that names what to install. It never crashes at load.
- Portal and OS inputs are treated as untrusted: values are clamped and validated, and their absence is tolerated.
- URLs open only through the platform opener (NSWorkspace, `UIApplication.open`, ShellExecuteW with the `open` verb on validated schemes, OpenURI portal). iOS also checks that UIKit parsed the same scheme the allowlist passed.
- On iOS a picked file's security scope is opened only for files the user picked, and held for the newest 32. Saved bytes are staged in the app's `tmp` and deleted after the export. The pasteboard is read only when the app pastes; enabling Paste asks `hasStrings`, which never prompts.
- CI runs `cargo deny` (advisories and licenses) on every push.

## Deployment (Windows)

Framework-dependent by default: the app needs the Windows App SDK runtime installed, plus the bootstrap DLL next to the exe. Self-contained mode is a cargo feature. See `crates/winui/README.md`.
