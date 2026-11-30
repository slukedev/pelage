# gpui_ios

GPUI's platform for iOS (iPhone), written for NativeGPUI and modeled on zed's `gpui_macos`.
Rendering, text, task dispatch, Keychain and thermal state come from zed's `gpui_apple` at the
same revision as every other GPUI crate here (`90d8514059561f0e44af0a32e84e1c329cef3232`).
Apps get it through `gpui_platform::application()`: the vendored `crates/gpui-platform` returns
`IosPlatform` on iOS. Licensed under Apache-2.0 (`LICENSE-APACHE`).

## Lifecycle

`Platform::run` calls `UIApplicationMain` and never returns. The app delegate hands every scene
session a configuration whose delegate is `GPUISceneDelegate`, so Info.plist only needs
`UIApplicationSceneManifest` with `UIApplicationSupportsMultipleScenes` set to `false`
(`scripts/ios/bundle.sh` writes it). GPUI's launch callback runs inside
`scene:willConnectToSession:options:`, so a window opened there fills the scene immediately.

One scene, one visible window: the newest open GPUI window is the scene's root view controller.
A window opened before any scene exists waits and is attached when one connects. If the system
disconnects the scene, each window gets `on_should_close` (its answer is ignored) and then
`on_close`. If a new scene connects later in the same process, `on_reopen` runs so the app can
open a window again.

| UIScene | GPUI |
|---|---|
| `sceneWillEnterForeground:` | `AppLifecyclePhase::Foreground`, window `Visible`, display link back on, full redraw |
| `sceneDidBecomeActive:` | `AppLifecyclePhase::Active`, window active |
| `sceneWillResignActive:` | `AppLifecyclePhase::Inactive`, window inactive |
| `sceneDidEnterBackground:` | `AppLifecyclePhase::Background`, window `Hidden`, display link paused, `draw` does nothing |
| `applicationDidReceiveMemoryWarning:` | `on_memory_warning` |
| `scene:openURLContexts:` and launch URLs | `on_open_urls` |

## Frames

`GPUIView`'s backing layer is the `CAMetalLayer` GPUI draws into (`MetalRenderer::from_layer`).
A `CADisplayLink` on the main run loop (common modes) asks for frames at up to the screen's
`maximumFramesPerSecond`; Info.plist needs `CADisableMinimumFrameDurationOnPhone` for 120 Hz.
The link is paused whenever a tick neither presented nor asked for another frame, and GPUI's
frame waker restarts it, ticking on the next main-queue turn. Input draws the frame it dirtied
inside the event (at most every 3 ms), so touch-down feedback lands on the next refresh. An idle
window costs no CPU.

## Input

Every direct or pencil touch becomes a `PlatformInput::Touch` with an id that is stable for the
touch's life, coalesced samples on move, the last predicted touch as `predicted_position`, and
force normalized to `0..=1`. GPUI recognizes taps, pans and pinches from these. A trackpad or
mouse click on iPad (`UITouchTypeIndirectPointer`, with `UIApplicationSupportsIndirectInputEvents`)
arrives as mouse down, move and up instead, never also as a touch.

Hardware keys arrive through `pressesBegan`/`pressesEnded` as `KeyDown`/`KeyUp`, and modifier keys
as `ModifiersChanged`. While no GPUI text input is focused the view controller is first
responder, so no software keyboard shows. When GPUI reports `FocusGained` the view becomes first
responder through `UITextInput` (UTF-16 offsets, marked text, dictation); a key GPUI leaves
unhandled then goes on to UIKit's text system. Return and Tab from the software keyboard reach
GPUI as `enter`/`tab` keys first, and Delete as `backspace`, so bindings fire. GPUI's
`TextInputConfiguration` sets autocorrection, capitalization, spell checking and the return key.

## Hooks for a UIKit realizer

`gpui_ios::NativeWindow` is the UIKit side of a GPUI window. Main thread only; get it from
anything that has a window handle, such as `gpui::Window`:

```rust
let native = gpui_ios::NativeWindow::from_window_handle(window).expect("a gpui_ios window");

let root: Retained<UIView> = native.view();                       // add hosted UIKit views here
let controller: Retained<UIViewController> = native.view_controller(); // present from here
let traits: Retained<UITraitCollection> = native.trait_collection();
let insets: gpui::WindowInsets = native.insets();                 // safe area and keyboard, in points

let traits_subscription = native.observe_traits(
    &[gpui_ios::Trait::PreferredContentSizeCategory, gpui_ios::Trait::AccessibilityContrast],
    |traits| { /* feed the theme */ },
);
let insets_subscription = native.observe_insets(|insets| { /* re-layout */ });
// Dropping a Subscription unsubscribes; `detach()` keeps it for the window's life.
```

`observe_traits` uses `registerForTraitChanges:withHandler:` on the root view; nothing polls.
Callbacks never run inside a GPUI update: trait callbacks always run on a later main-queue turn,
and inset callbacks do whenever UIKit reported the change while GPUI was on the stack. Defer GPUI
work from them with `cx.spawn` as usual.

The raw handle is `RawWindowHandle::UiKit` with `ui_view` (the `GPUIView`) and
`ui_view_controller`. The view hosts subviews: UIKit's hit testing sends a touch that lands on a
hosted view to that view, and only touches on GPUI content reach GPUI.

## Not on iOS

These `Platform` and `PlatformWindow` methods are documented no-ops or errors here: quitting,
restarting, hiding, activating, menus and the dock (the realizer maps menus to `UIKeyCommand`),
cursor style, window titles, moving, resizing, minimizing and zooming, file pickers
(`prompt_for_paths`, `prompt_for_new_path`: a `UIDocumentPickerViewController` is the realizer's),
revealing or opening files by path, auxiliary executables, and runtime URL scheme registration
(declare `CFBundleURLTypes` in Info.plist). `prompt` shows a `UIAlertController`.
