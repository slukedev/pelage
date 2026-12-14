# gpui_ios

GPUI's platform for iOS (iPhone), written for Pelage and modeled on zed's `gpui_macos`.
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
| `applicationDidReceiveMemoryWarning:` | `on_memory_warning`; a window in the background also releases its drawables and path textures (see Memory) |
| `scene:openURLContexts:` and launch URLs | `on_open_urls` |
| `scene:continueUserActivity:` and launch activities (universal links) | `on_open_urls`, the activity's `webpageURL` |

GPUI's `App` has no lifecycle callback, so code outside the platform reads the scene's phase
with `gpui_ios::lifecycle_phase()` and hears each change through `gpui_ios::observe_lifecycle`,
on the main thread (`pelage::system::observe_app_phase` uses it).

## Frames

`GPUIView`'s backing layer is the `CAMetalLayer` GPUI draws into (`MetalRenderer::from_layer`).
A `CADisplayLink` on the main run loop (common modes) asks for frames at up to the screen's
`maximumFramesPerSecond`; Info.plist needs `CADisableMinimumFrameDurationOnPhone` for 120 Hz.
The link is paused whenever a tick neither presented nor asked for another frame, and GPUI's
frame waker restarts it, ticking on the next main-queue turn. Input draws the frame it dirtied
inside the event (at most every 3 ms), so touch-down feedback lands on the next refresh. An idle
window costs no CPU.

Frames present straight from the GPU (`presentDrawable` on the command buffer) and never wait on
the main thread, except a frame in which hosted UIKit views moved, appeared, disappeared or
changed visibility or alpha, or the view resized: that one is presented inside the
CATransaction that carries the UIKit changes (`presentsWithTransaction`, after
`waitUntilScheduled`), so GPUI content and the views over it land on the same refresh. The
realizer marks those frames with `NativeWindow::sync_next_present()`, or with
`NativeWindow::hosted_views_changed()` when views were added, removed, restacked, shown or
hidden, which also has VoiceOver read the hosted views again; frames that only move views never
do. A resize draws its frame inside the layout pass that changed the bounds, so rotation never
shows a stretched frame.

In the background nothing touches Metal: `sceneDidEnterBackground:` stops the display link and
`frame` and `draw` return before GPUI is asked for a frame, so frames requested during or after
the transition wait for the foreground, which draws everything once.

## Memory

UIKit's memory warning reaches `on_memory_warning` on the next main-queue turn. A window whose
scene is in the background also shrinks its drawable to 1x1 right away, which releases the
layer's drawables and the renderer's path textures (about three screens of pixels each); the
first foreground frame restores them. The sprite atlas is not released: gpui_apple exposes no
way to empty it, and GPUI's text and image caches hold tiles in it, so apps drop images they can
reload from `on_memory_warning` and GPUI frees their tiles.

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

UIKit sends `pressesBegan` once for a held key. A key GPUI handled repeats as a held `KeyDown`
(`is_held`) after 400 ms and then every 100 ms, iOS's default Key Repeat values (UIKit exposes no
API for the user's setting), until it is released, another key goes down or the scene resigns.
Keys UIKit's text system types repeat there.

The keyboard inset (`WindowInsets::ime`) follows the keyboard frame by frame. A zero-width view
pinned to `keyboardLayoutGuide` (with `usesBottomSafeArea` off) moves with the keyboard; while
UIKit animates it, each display link tick reads its presentation layer, so GPUI content moves on
the keyboard's own curve and duration, like a UIKit scroll view. The link ticks only while the
keyboard moves relative to the view.

## Accessibility

GPUI's AccessKit tree reaches VoiceOver through `UIAccessibilityElement`s
(`src/accessibility.rs`, using `accesskit_consumer` for the tree). The GPUI view is a container,
never an element. Its elements are the root node's children and the hosted UIKit views,
interleaved in reading order (lines top to bottom, each from its leading edge; frames that
overlap vertically by half the taller one share a line). A hosted view is listed whole, so UIKit
answers for its own cells, bars, back button and parts; only plain wrappers (`UIView` itself and
app views with no accessibility of their own) are looked through. Nested GPUI containers (lists,
groups) list GPUI nodes only.

| AccessKit | UIKit |
|---|---|
| `Button`, `CheckBox`, `Switch`, `RadioButton`, `Tab`, menu items | `button` trait; toggled adds `toggleButton` and a `0`/`1` value |
| `Link`, `Image`, `Heading`, `Label` | `link`, `image`, `header`, `staticText`; text roles read their value as the label |
| `Slider`, `SpinButton`, or any node with Increment/Decrement | `adjustable`; increment and decrement send those actions |
| `SearchInput` | `searchField`; an empty input reads its placeholder |
| disabled, selected | `notEnabled`, `selected` |
| List, table, landmark, group roles | `accessibilityContainerType` |
| Click | `accessibilityActivate`; a node without Click answers no and UIKit taps its center |
| Scroll actions | `accessibilityScroll:` |

Frames are read from the tree whenever VoiceOver asks, so scrolling needs no notification.
After a tree update the view posts `UIAccessibilityScreenChangedNotification` for the first full
tree, `UIAccessibilityLayoutChangedNotification` only when what VoiceOver would say changed
(role, label, value, traits, children; a move alone does not), and announcements for live
regions. A frame that changed hosted views posts a layout change only if the set of hosted views
VoiceOver can reach changed. VoiceOver's two-finger scrub sends GPUI Escape.

The tree is built only while something asks: the first `accessibilityElements` query activates
GPUI's tree (which costs nothing until then), and VoiceOver and Switch Control both turning off
deactivates it. Moving the VoiceOver cursor does not focus GPUI elements, so it never raises the
keyboard; a double tap does what a tap does.

`accesskit_ios` (AccessKit's own iOS adapter) was considered: the release for AccessKit 0.24 lists
the root window node as the view's only element, which leaves no place to interleave hosted UIKit
views in reading order without breaking the `accessibilityContainer` chain VoiceOver navigates by.


## Hooks for a UIKit realizer

`gpui_ios::NativeWindow` is the UIKit side of a GPUI window. Main thread only; get it from
anything that has a window handle, such as `gpui::Window`:

```rust
let native = gpui_ios::NativeWindow::from_window_handle(window).expect("a gpui_ios window");

// Each getter is None once the window has closed.
let root: Option<Retained<UIView>> = native.view();                // add hosted UIKit views here
let controller: Option<Retained<UIViewController>> = native.view_controller(); // present from here
let traits: Option<Retained<UITraitCollection>> = native.trait_collection();
let insets: Option<gpui::WindowInsets> = native.insets();          // safe area and keyboard, in points

let traits_subscription = native.observe_traits(
    &[gpui_ios::Trait::PreferredContentSizeCategory, gpui_ios::Trait::AccessibilityContrast],
    |traits| { /* feed the theme */ },
);
let insets_subscription = native.observe_insets(|insets| { /* re-layout */ });

native.sync_next_present();     // from paint: hosted views moved in this frame
native.hosted_views_changed();  // from paint: hosted views were added, removed or restacked
let enable_paste = native.can_paste(); // hasStrings/hasImages, never prompts
// Dropping a Subscription unsubscribes; `detach()` keeps it for the window's life.
```

`NativeWindow` holds the window weakly, so a callback may capture it without a cycle.
`observe_traits` uses `registerForTraitChanges:withHandler:` on the root view; nothing polls.
`can_paste` asks `hasStrings`/`hasImages`, which never shows iOS's paste permission prompt; the
pasteboard is read only by `read_from_clipboard`, which GPUI calls only when the app pastes.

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
