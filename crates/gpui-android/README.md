# gpui_android

GPUI's platform for Android phones, foldables and tablets, written for Pelage and modeled on
`crates/gpui-ios`. Rendering and text come from zed's `gpui_wgpu` at the same revision as every
other GPUI crate here (`90d8514059561f0e44af0a32e84e1c329cef3232`). Apps get it through
`gpui_platform::application()`: the vendored `crates/gpui-platform` returns `AndroidPlatform` on
Android. Licensed under Apache-2.0 (`LICENSE-APACHE`). minSdk 31.

## Lifecycle

Android owns the process and the UI thread's loop. The app's library is loaded by
`PelageActivity` (the Kotlin library in `android/pelage`), and its `JNI_OnLoad`, written
by `pelage::android_main!(launch)`, calls [`on_load`], which registers
`NativeBridge`'s native methods with `RegisterNatives`. The first activity's `nativeStart` builds
the app with `Application::run_embedded`; `Platform::run` returns at once and GPUI's launch
callback runs when that activity's surface exists and the system's primary font family is
loaded, so the first window draws text in its first frame.

One activity shows the newest open GPUI window, full screen and edge to edge. A later activity
(the task was recreated while the process lived) reattaches it; one that finishes for good
closes the windows (`on_should_close`, whose answer is ignored, then `on_close`), and the next
activity calls `on_reopen`.

| Activity | GPUI |
|---|---|
| `onStart` | `AppLifecyclePhase::Foreground`, window `Visible`, full redraw |
| `onResume` / `onPause` | `Active` / `Inactive`, window active or not |
| `onStop` | `Background`, window `Hidden`, frame rate vote withdrawn |
| `onTrimMemory` at `TRIM_MEMORY_UI_HIDDEN` or above | `on_memory_warning` |
| `onDestroy` while finishing | windows close |
| `onConfigurationChanged` | insets, density, display and appearance updated in place |

GPUI's `App` has no lifecycle callback, so [`lifecycle_phase`] and [`observe_lifecycle`] give
the current activity's phase to code outside the platform (`pelage::system::observe_app_phase`
uses them).

## Threads

GPUI's main thread is the UI thread. Main-thread tasks are queued in the dispatcher's own
priority queue (`gpui::queue` is not compiled for Android) and run from an eventfd registered on
the UI thread's `ALooper`, at most 4 ms per looper turn, so input and Choreographer messages
interleave with them. Background tasks run on `max(2, cores - 1)` `gpui-worker-N` threads,
timers on `gpui-timer`, and `spawn_realtime` threads at `THREAD_PRIORITY_URGENT_AUDIO`.

## Frames

Each GPUI window draws with `gpui_wgpu` into the activity's `SurfaceView`
(`RawWindowHandle::AndroidNdk`): Vulkan where it works, GL otherwise, Mailbox where the surface
offers it. The renderer lives on the window's own render thread (`src/android/render.rs`): GPUI
paints the scene on the UI thread and hands over a copy, and the render thread acquires, encodes
and presents. One frame draws and one waits at most; a newer frame replaces the waiting one, so
the UI thread never waits on the GPU or SurfaceFlinger and input is handled within a frame
however slow presenting is. With nothing to draw the thread sleeps.

`surfaceChanged` creates or resizes the swapchain on the render thread (`replace_surface` after a
destroy keeps the device and atlas), and `surfaceDestroyed` waits for the render thread to drop
it (`unconfigure_surface`) before returning. A lost device is recovered on the render thread
before its next frame.

Hosted controls follow the pixels: the control layer's batch goes to Kotlin once the render thread
has drawn the frame it started in, on the vsync after. Controls trail GPUI's pixels by up to one
vsync rather than leading them by however long presenting takes; held batches over 100 ms are
logged.

Frames come from `Choreographer` and only on request: GPUI's invalidation, input, insets and
configuration changes ask Kotlin's `FrameDriver` for one callback. After a frame that presented,
one more frame is asked for to see whether GPUI is still animating; a frame that draws nothing
stops the loop, so an idle window costs no CPU. While a pointer is down or GPUI has presented two
frames in a row, the surface votes for the display's top refresh rate
(`Surface.setFrameRate`, plus `REQUESTED_FRAME_RATE_CATEGORY_HIGH` on API 35+); at rest the vote is
withdrawn so the display can drop to its idle rate. GPUI animates by frame time, so motion is the
same at 60, 90 and 120 Hz.

## Input

Every finger and stylus sample becomes a `PlatformInput::Touch` with an id stable for the
pointer's life, historical samples first, and pressure as force; GPUI's gesture arena recognizes
taps, pans, flings (Android's `FrictionSpline` with the device's `ViewConfiguration` friction,
slop, timeouts and fling threshold) and pinches. A mouse is mouse down, move and up with hover,
right and middle buttons, double clicks and wheel scrolling. Hardware keys arrive as `KeyDown`
and `KeyUp` with Android's own repeat; modifier keys as `ModifiersChanged`. Keys GPUI leaves
unhandled, and Back, go on to the system.

Insets are `systemBars() | displayCutout()` as `safe_area` and `ime()` as `ime`, in dp, updated
every frame of the keyboard's animation. The appearance is the configuration's night mode.

## Text

`gpui_wgpu`'s cosmic-text system without fontdb's own scan, which skips Android's fonts. The
files in `/system/fonts` and `/product/fonts` are memory-mapped (never copied) and parsed on the
background executor in one batch, Roboto first, while another worker makes the first window's
renderer. GPUI launches when both are done, so the UI thread never takes the text system's lock
while fonts load and never shapes against a list that is still growing. Glyphs are grayscale at
device density.

## Clipboard and links

The clipboard is `ClipboardManager`, read only when GPUI pastes. `open_url` opens `http`, `https`
and `mailto` links; `open_url_allowing` takes the app's own list. `intent:`, `android-app:`,
`file:`, `content:` and `javascript:` are refused whatever the list says, and Kotlin parses the
link again with `Uri.parse` and opens it only if both agree, through an `ACTION_VIEW` intent in
the browsable category (`ACTION_SENDTO` for `mailto`). No component is ever set from a link.

## JNI

Kotlin holds each activity as a handle, an index and a generation into a table, never a pointer;
a stale or forged handle resolves to nothing. Every native method runs inside a guard that logs
a panic and aborts (unwinding into ART is undefined), checks that it runs on the UI thread, and
turns JNI errors into log lines with any Java exception described and cleared. The activity is
held as a global reference until its `onDestroy`; its callbacks are resolved once to method IDs.
`NativeBridge.PROTOCOL_VERSION` must equal the Rust side's, or `nativeInit` refuses to start.

## Not yet on Android

GPUI-drawn text editors' `InputConnection` and the soft keyboard, accessibility (GPUI's tree is
never activated, so it costs nothing until the AccessKit adapter lands), credentials, thermal
state, keep-screen-on, cursor icons, file pickers (the realizer's Storage Access Framework
pickers) and `on_open_urls`. `prompt` returns `None`, so GPUI draws its own prompt; the
realizer's `present_alert` is Material's `AlertDialog`.
