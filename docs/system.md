# App services

`pelage::system` is one API for what an app needs from the system around it:
notifications and what the user does with them, the app badge, sharing, revealing a file,
launch at login, keeping the display awake, asking for attention, secure storage, opening links
in the browser, the app's own link schemes, links and files the system opens the app with, one
instance per user, the app's folders, who the app is and what it runs on, the clipboard, dropped
and dragged files, a tray item, taskbar progress, the power, network and thermal state, whether
the app is in front, and background refresh. App code needs no `cfg`.

```rust
use pelage::system::{self, Capability, Notification, Secret, SecureStore};

system::configure(pelage::app_info!())?;             // once, at launch
if system::supports(Capability::Share) { /* show the Share row */ }
let posted = system::notify(Notification::new("Backup done").body("12 notes saved."), cx);
let saved = SecureStore::for_app().save("sync", Secret::from(token), cx);
```

`examples/app_services.rs` shows every call in a settings window.

## The rules every call follows

- Every input is checked before anything reaches the OS. A bad one is
  `SystemError::InvalidInput` on every platform, and nothing is sent.
- A call the platform cannot make is `Unsupported`, and `supports(capability)` says so up front,
  without I/O and without asking the user. A supported call can still fail at run time:
  `Unavailable` when something it needs is missing now (an app bundle, a portal, a runtime),
  `Denied` when the user or a policy said no, `Locked` when the secure store opens only once the
  user unlocks it, `Failed` for anything else. Error messages never hold a secret, an account
  name or notification text.
- Calls that can block return a `gpui::Task` and run on GPUI's background executor, or finish
  through the OS's own callback. UI (the permission prompt, share sheets) is shown from the UI
  thread. `keep_awake` and `request_attention` are synchronous and never block.
- Callbacks from the platform (links, the app's phase, the network, background refresh) reach
  the app on the UI thread, through the same channels as everything else here.
- `request_attention` returns nothing and does nothing on phones. It is the only call that can
  do nothing without saying so.

## Identity

Call `configure(app_info!())` once at launch, before any other call here. `app_info!()` reads
the crate's `CARGO_PKG_NAME` and `CARGO_PKG_VERSION`, overridden by `PELAGE_APP_ID`,
`PELAGE_APP_NAME`, `PELAGE_APP_VERSION` and `PELAGE_APP_BUILD`, which
`pelage-app`'s build helper sets from `NativeApp.toml` ([app.md](app.md)). Without an id
the macro makes `app.<package name>`; set a real reverse-DNS id before shipping.

Without `configure`, `app_info()` asks the OS: the bundle on macOS and iOS, the package on
Android and on Windows under MSIX, `FLATPAK_ID` inside Flatpak. Without that it uses the
executable's name, `app.<name>`, and logs that once at debug level. The id names the app's
folders, the default `SecureStore` service, the Windows `Run` value and the Linux autostart
entry, so an app that is not configured shares all of them with any other app of the same
executable name. Configure a real id, or let the build helper set one, before shipping.

## What each call uses

| Call | macOS | iOS | Windows | Linux | Android |
|---|---|---|---|---|---|
| Notifications | `UNUserNotificationCenter` | `UNUserNotificationCenter` | Windows App SDK `AppNotificationManager` | Notification portal or `org.freedesktop.Notifications` | `NotificationManagerCompat`, one channel |
| `set_badge` | `NSDockTile` badge label | `UNUserNotificationCenter.setBadgeCount` | Taskbar overlay icon (`ITaskbarList3`) | `com.canonical.Unity.LauncherEntry` signal | Unsupported |
| `share` | `NSSharingServicePicker` | `UIActivityViewController` | `DataTransferManager` | Unsupported | `ACTION_SEND` chooser, files through a `FileProvider` |
| `reveal_in_file_manager` | `NSWorkspace.activateFileViewerSelectingURLs` | Unsupported | `SHOpenFolderAndSelectItems` | `org.freedesktop.FileManager1.ShowItems`, else the OpenURI portal's `OpenDirectory` | Unsupported |
| Launch at login | `SMAppService.mainAppService` | Unsupported | `Run` key under `HKEY_CURRENT_USER`; the package's `StartupTask` under MSIX | XDG autostart entry; the Background portal in a sandbox | Unsupported |
| `keep_awake` | `IOPMAssertion` (display sleep) | `idleTimerDisabled` | `PowerSetRequest` (display and system) | Inhibit portal (`Idle`), else `org.freedesktop.ScreenSaver.Inhibit` | `FLAG_KEEP_SCREEN_ON` |
| `request_attention` | `NSApp.requestUserAttention` | Does nothing | `FlashWindowEx` | X11 urgency hint | Does nothing |
| `SecureStore` | Keychain | Keychain | Credential Manager | Secret Service; the Secret portal's keyring file in a sandbox | AES-GCM with an Android Keystore key |
| Clipboard text and links | GPUI (`NSPasteboard`); a sensitive copy adds `org.nspasteboard.ConcealedType` | GPUI (`UIPasteboard`); a sensitive copy is local only | GPUI; a sensitive copy is kept out of clipboard history, cloud clipboard and monitors | GPUI (X11 selection or Wayland data device) | `ClipboardManager` through `AppServices`, `EXTRA_IS_SENSITIVE` when sensitive |
| Clipboard images and files | PNG through GPUI; files as file URLs | PNG through GPUI; no files | PNG through GPUI; files as `CF_HDROP` | Unsupported | Unsupported |
| `clipboard_change_count` | `NSPasteboard.changeCount` | `UIPasteboard.changeCount` | `GetClipboardSequenceNumber` | Unsupported | Unsupported |
| `show_tray` | `NSStatusItem` with an `NSMenu` | Unsupported | `Shell_NotifyIconW` with a popup menu | `StatusNotifierItem` and `com.canonical.dbusmenu` | Unsupported |
| `set_taskbar_progress` | A bar on the `NSDockTile` | Unsupported | `ITaskbarList3::SetProgressState` and `SetProgressValue` | `com.canonical.Unity.LauncherEntry` `progress` | Unsupported |
| System state | `NSProcessInfo` low power and thermal notifications, `NWPathMonitor`, the power source notification | `NSProcessInfo` notifications, `NWPathMonitor` | `PowerManager` and `NetworkInformation` events | NetworkMonitor and PowerProfileMonitor portals, UPower `OnBattery` | The network only: `ConnectivityManager`'s default network callback and Data Saver |
| App phase | `NSApplication` active, hidden and occlusion notifications | The scene's `sceneDidBecomeActive`, `sceneWillResignActive`, `sceneDidEnterBackground` | The windows' focus and visibility, as GPUI sees them | Same as Windows | The activity's `onResume`, `onPause`, `onStop` |
| Background refresh | `NSBackgroundActivityScheduler`, while the app runs | `BGAppRefreshTask` | Unsupported | Unsupported | WorkManager periodic work |
| `open_url` | `NSWorkspace.openURL` | `UIApplication.open` | `ShellExecuteW` | OpenURI portal, else `xdg-open` | Custom Tab for web links, else `ACTION_VIEW` |
| `register_url_schemes` | The bundle's `CFBundleURLTypes` (does nothing) | Same as macOS | `HKEY_CURRENT_USER\Software\Classes`; the package's protocol under MSIX | A hidden desktop entry and `mimeapps.list`; the package's entry when installed | The manifest's intent filters (does nothing) |
| Notification actions | `UNNotificationCategory` with `UNNotificationAction` and `UNTextInputNotificationAction` | Same as macOS | Toast `<actions>`, a reply as an `<input>` | Portal `buttons`, server `actions`; a reply is a plain button | `NotificationCompat.Action`, a reply with `RemoteInput` |
| Clicks (`on_activation`) | `UNUserNotificationCenterDelegate` | Same as macOS | `AppNotificationManager.NotificationInvoked`, and the activation arguments of a process a click started | Portal or server `ActionInvoked` | The intent the activity is started or resumed with |
| `withdraw_all_notifications` | `removeAllDeliveredNotifications` and pending | Same as macOS | `AppNotificationManager.RemoveAllAsync` | Each id still known, withdrawn one by one | `NotificationManagerCompat.cancelAll` |
| `open_notification_settings` | `x-apple.systempreferences:` Notifications pane, the app selected | `UIApplicationOpenNotificationSettingsURLString` | `ms-settings:notifications` | Unsupported | `ACTION_APP_NOTIFICATION_SETTINGS` |
| Links and files | `application:openURLs:` and universal links through `open_urls` | `scene:openURLContexts:` and universal links through `open_urls` | The command line, through `single_instance` | The command line and `org.freedesktop.Application.Open`, through `single_instance` | `VIEW` intents |
| `SystemInfo::device_name` | `SCDynamicStoreCopyComputerName` | `UIDevice.name` (generic without the user-assigned device name entitlement) | `GetComputerNameExW` (`ComputerNamePhysicalDnsHostname`) | `/etc/machine-info`'s `PRETTY_HOSTNAME`, else the static hostname | `Settings.Global.DEVICE_NAME`, else `Build.MODEL` |
| `single_instance` | The system's (does nothing) | The system's (does nothing) | A named pipe for the user and session | The app id's name on the session bus | The system's (does nothing) |

`app_dirs()` gives four folders named by the app id, created on first use, owner-only on Unix.
A folder that is a symbolic link or a file is an error, never followed.

| | config | data | cache | logs |
|---|---|---|---|---|
| macOS | `~/Library/Application Support/<id>` | same as config | `~/Library/Caches/<id>` | `~/Library/Logs/<id>` |
| iOS | `Library/Application Support` | same | `Library/Caches` | `Library/Logs` |
| Windows | `%APPDATA%\<id>\config` | `%APPDATA%\<id>\data` | `%LOCALAPPDATA%\<id>\cache` | `%LOCALAPPDATA%\<id>\logs` |
| Linux | `$XDG_CONFIG_HOME/<id>` | `$XDG_DATA_HOME/<id>` | `$XDG_CACHE_HOME/<id>` | `$XDG_STATE_HOME/<id>` |
| Android | `files/config` | `files/data` | `cache` | `no_backup/logs` |

## Limits

| Input | Rule |
|---|---|
| Notification title | Not blank, at most 256 bytes, one line |
| Subtitle | At most 256 bytes, one line |
| Body | At most 4096 bytes; line breaks and tabs allowed |
| Notification id and thread | `[A-Za-z0-9._-]`, 1 to 64 characters. Without an id one is generated |
| Badge | `None` and `Some(0)` clear it; counts above 99,999 show 99,999 (Windows shows up to 99, then `99+`) |
| Share | 1 to 32 items. Text at most 64 KiB; links at most 8 KiB with `http`, `https` or `mailto` (`share_allowing` takes the app's own list) that parse as URLs; files must exist and be regular files |
| Reveal | An absolute path that exists |
| `keep_awake` reason | One line, at most 128 bytes |
| `SecureStore` service | Reverse DNS, like an app id |
| `SecureStore::for_app_variant` | 1 to 32 ASCII letters, digits and `-`, starting with a letter; the service is `<app id>.<variant>` |
| Account | 1 to 256 bytes, no control characters |
| Secret | At most 64 KiB; may be empty |
| Clipboard text | Not empty, at most 16 MiB, no NUL |
| Clipboard link | At most 8 KiB, one line, parses as a URL; the schemes `share` refuses are refused here too; the standard form is written |
| Clipboard and dragged files | 1 to 1,024 absolute paths that exist; resolved off the UI thread |
| Clipboard PNG | At most 64 MiB, a valid PNG header, at most 16,384 pixels a side |
| Tray icon | A PNG of at most 1 MiB and 512 pixels a side |
| Tray tooltip | One line, at most 128 bytes |
| Tray menu | At most 64 items. Action ids `[A-Za-z0-9._-]`, 1 to 64 characters, unique; titles one line, 1 to 128 bytes. Leading, trailing and repeated separators are dropped |
| Taskbar progress | A fraction, clamped to 0 to 1; NaN is refused |
| Notification actions | At most 3, ids unique, at most one reply |
| Action id | Like a notification id, and not `default` |
| Action title and reply placeholder | Not blank (the title), at most 64 bytes, one line |
| Reply text the app gets | At most 4096 bytes, control characters other than line breaks and tabs removed |
| `open_url` | At most 8 KiB, parses as a URL, `http`, `https` or `mailto` (`open_url_allowing` takes the app's own list); `file`, `content`, `intent`, `android-app`, `javascript`, `data` and `vbscript` are always refused; the standard form is opened |
| `register_url_schemes` | 1 to 16 unique schemes, as `NativeApp.toml`'s `[urls] schemes` ([app.md](app.md)) |
| Refresh interval | 15 minutes (Android's floor) to 7 days |
| Links the app is opened with | At most 8 KiB, parse as URLs; `javascript`, `data`, `vbscript`, `intent`, `android-app` and `content` links are dropped, `file` links arrive as paths |
| Paths the app is opened with | Absolute, no `..`, at most 4096 bytes |
| Activations waiting for `on_activation` | The 64 most recent |

Shared links are parsed before any platform sees them, so a malformed link is `InvalidInput`
everywhere, and the link shared is its standard form (`HTTPS://Example.COM` becomes
`https://example.com/`). `file`, `content`, `intent`, `android-app`, `javascript`, `data` and
`vbscript` links are refused even when the app's own list names them; share a file as
`ShareItem::File`, which gets the checks below.

Shared and revealed paths are resolved (symbolic links and `..`) off the UI thread before they
reach the OS, and the resolved path is what is shared. A file can still change between then and
when the receiving app reads it.

## Secure storage

```rust
let store = if cfg!(debug_assertions) {
    SecureStore::for_app_variant("development")? // <app id>.development
} else {
    SecureStore::for_app()
};
match store.load("session", cx).await {
    Ok(Some(token)) => { /* signed in */ }
    Ok(None) => { /* never saved, or deleted */ }
    Err(SystemError::Locked) => { /* try again once the user unlocks */ }
    Err(error) => { /* the store failed */ }
}
```

- A missing item loads as `None`, never an error. `Locked` means the store could not be opened
  until the user unlocks it: the iOS and macOS Keychain before the first unlock after a restart,
  a locked Linux keyring the user did not unlock when asked, Android before the first unlock
  (direct boot). Nothing was read or changed, so try again later. Windows has no such state.
- `for_app_variant` keeps a second set of secrets beside the app's own, under
  `<app id>.<variant>`: production and development accounts, say, without one overwriting the
  other. `SecureStore::new` takes any reverse-DNS service.
- A `SecureStore` is `Send + Sync`. `save_blocking`, `load_blocking` and `delete_blocking` do
  the same work on the calling thread, for code that runs on a thread of its own, such as a sync
  engine. They check their input first, as the async calls do. Never call them on the UI thread:
  a locked Linux keyring waits up to two minutes for the user, and Android answers `Failed` on
  the main thread.

```rust
let store = SecureStore::for_app();
std::thread::spawn(move || match store.load_blocking("session") {
    Ok(Some(token)) => { /* sign in */ }
    Ok(None) => { /* signed out */ }
    Err(error) => { /* try again later */ }
});
```

## Clipboard, drag and drop

```rust
use pelage::system::{self, ClipboardContent, ClipboardOptions};

// A one-time code: kept out of clipboard history and previews where the platform allows.
system::write_clipboard(ClipboardContent::Text(code), ClipboardOptions::new().sensitive(true), cx)
    .detach();
let pasted = system::read_clipboard(cx); // Task<Result<Option<ClipboardContent>>>
```

- `read_clipboard` reads once, when called, and never in the background, so an iOS app shows
  the paste prompt only for a paste the user asked for. What it finds is sorted off the UI
  thread: files that still exist, else an image converted to PNG, else text, which is a `Url`
  when it is exactly one `http`, `https` or `mailto` link.
- `ClipboardContent`'s `Debug` prints the kind and size, never the contents, and nothing here
  logs them.
- `sensitive` is a hint. macOS adds the concealed type password managers use; iOS keeps the
  copy off Universal Clipboard; Windows keeps it out of clipboard history, cloud clipboard and
  clipboard monitors; Android 13 and later hide it in the copy confirmation. Linux has no such
  flag, so a sensitive copy is plain text there.
- `clipboard_change_count` is a number that moves on with every change, so an app can check for
  a change cheaply (when its window gains focus, say) without reading the clipboard.
- Dropped files arrive as GPUI's `ExternalPaths`; `dropped_files` resolves them off the UI
  thread by the rules `share` uses, skipping ones that no longer exist.
- `file_drag_payload` resolves paths for GPUI's `external_drag_payload`, to drag files out of a
  view. GPUI starts that drag on macOS and on Wayland; elsewhere it does nothing.

## Tray and taskbar

```rust
use pelage::system::{self, Tray, TrayEvent, TrayIcon, TrayMenuItem};

let tray = Tray::new(TrayIcon::png(include_bytes!("tray.png").as_slice()).template(true))
    .tooltip("Sync")
    .menu([TrayMenuItem::action("open", "Open"), TrayMenuItem::separator(),
           TrayMenuItem::action("quit", "Quit")]);
let shown = system::show_tray(tray, cx, |event, cx| match event {
    TrayEvent::Action(id) if id == "quit" => cx.quit(),
    _ => {}
});
```

- The tray item stays while the `TrayItem` the task answers lives; drop it to remove the item.
  `TrayItem::update` changes the icon, tooltip and menu in place.
- `TrayEvent::Activated` is a primary click (or the Enter key on Windows), and the menu shows on
  a secondary click. On macOS a click shows the menu, as menu bar items do, so an item with a
  menu never sends `Activated` there. Events reach the callback on the UI thread.
- A template icon is drawn by macOS in the menu bar's colour; other platforms show it as is.
- Linux shows the item when a `StatusNotifierWatcher` runs (KDE, and GNOME with the AppIndicator
  extension), and registers again when one starts later. One tray item per app.
- `set_taskbar_progress` takes `TaskbarProgress::Hidden`, `Indeterminate`, or `Normal`,
  `Paused` or `Error` with a fraction. Only Windows draws the indeterminate, paused and error
  styles; macOS and Linux show the fraction, and nothing for `Indeterminate`.

## System state

```rust
let _watch = system::observe_system_state(cx, |state, cx| {
    if state.power.low_power_mode == Some(true) { /* skip the background refresh */ }
});
```

- `system_state(cx)` answers the last state seen; `observe_system_state` calls back on each
  change. Both start watching the first time either is called, and nothing polls: each platform
  reports changes as they happen.
- Every field is optional or has an `Unknown` value: a platform that cannot tell leaves it so.
  `Reachability::Limited` means a network is up but the internet may not be reachable through
  it (a captive portal, or a path that needs a connection first).
- `expensive` is a metered, cellular or roaming connection; `constrained` is Low Data Mode or
  Windows' background data restriction.
- The thermal state exists on macOS and iOS only.
### The network and the app's phase

```rust
let _network = system::observe_network(cx, |network, cx| {
    if network.reachability == Reachability::Online { /* sync what waited */ }
});
let _phase = system::observe_app_phase(cx, |phase, cx| match phase {
    AppPhase::Active => { /* sync now */ }
    AppPhase::Background => { /* save, stop timers */ }
    _ => {}
});
```

- `observe_network` calls back only when the network part of the state changes.
- `AppPhase` is `Active` (in front and taking input), `Inactive` (visible, not taking input: a
  system sheet on a phone, another app's window in front on a desktop) or `Background` (not
  visible; a phone may end the process). `app_phase(cx)` answers the last one seen;
  `Capability::Lifecycle` says whether the platform reports it.
- Windows and Linux have no app phase of their own: it comes from the app's windows. Active
  when one has focus, inactive when one can be seen, background when every window is
  minimized, hidden or closed (or covered, where the system says so). A desktop app keeps
  running in the background, so it is a hint, not a warning.

### The clock and the week

```rust
let _week = system::observe_time_conventions(cx, |time, cx| {
    // Lay out the calendar from time.first_weekday; format times with time.clock.
});
```

- `time_conventions(cx)` answers the user's `ClockFormat` (12 or 24 hour) and first `Weekday`;
  `Theme::clock` and `Theme::first_weekday` hold the same values, so a view that reads the theme
  redraws when they change.
- macOS and iOS read the locale with the user's own choices (`NSCurrentLocaleDidChange`);
  Windows the user locale's `LOCALE_STIMEFORMAT` and `LOCALE_IFIRSTDAYOFWEEK` again on
  `WM_SETTINGCHANGE` for `intl`; Linux GNOME's `clock-format` from the Settings portal, else the
  `LC_TIME` locale through glibc, else CLDR's table for the region; Android
  `DateFormat.is24HourFormat` and `LocalePreferences.getFirstDayOfWeek`, read again on a
  configuration change or a change to the 12/24 hour setting.

## Window frames

```rust
let options = pelage::window_state::restore("main", WindowOptions::default(), cx);
cx.open_window(options, |window, cx| cx.new(|cx| {
    pelage::window_state::remember("main", window, cx).detach();
    Main
}));
```

- `restore` reads `window-state/<id>` from the app's config folder and sets the options' bounds
  and display; `remember` saves half a second after the window stops moving or resizing;
  `save` writes now. Saving runs on the background executor; `restore` reads its few bytes at
  once, so call it at launch.
- The frame keeps the windowed bounds, maximized or full screen, and the display's id. A
  display that is gone puts the window on the one it overlaps most, else the main one; a window
  larger than its display shrinks into the visible area.
- Wayland places windows itself, so only the size and state come back there. iOS and Android
  own their windows: `restore` changes nothing and `save` is `Unsupported`.

## Background refresh

```rust
fn main() {
    system::configure(pelage::app_info!()).expect("a valid app id");
    // Before GPUI: iOS takes the handler only while the app launches.
    system::register_background_refresh(|run| {
        std::thread::spawn(move || {
            let synced = sync_quickly(|| run.is_expired());
            run.finish(synced);
        });
    })
    .ok();
    // ...
}
// At launch, each time:
system::schedule_background_refresh(RefreshSchedule::every(Duration::from_secs(3600)))?;
```

The system decides when a refresh runs: no sooner than the interval after the last, later or
not at all when the device is busy, low on battery or the app is rarely used. The handler gets a
`BackgroundRun` on the main thread, with or without a window or GPUI. Do the work elsewhere and
call `finish`; dropping the run reports failure. `is_expired` turns true when the system takes
the time back: stop soon. `RefreshSchedule::needs_network(true)` (the default) holds the run
until a network is connected on Android; elsewhere check `system_state` yourself.

- iOS: a `BGAppRefreshTask` under `<app id>.refresh`, about 30 seconds a run. Declare
  `[background] refresh = true` in `NativeApp.toml`, which lists the identifier in
  `BGTaskSchedulerPermittedIdentifiers` and adds the `fetch` background mode ([app.md](app.md)).
  The interval is kept in the app's user defaults, so each run asks for the next even when the
  app was launched only for it. Background App Refresh off in Settings answers `Unavailable`.
- macOS: `NSBackgroundActivityScheduler`, which picks a moment when the Mac is idle, on power
  where it can, while the app runs. Schedule at every launch. Each run finishes the activity;
  it is never deferred.
- Android: WorkManager periodic work named `<app id>.refresh`, kept across launches and
  reboots. A run reaches the handler while the app's process runs Pelage. When Android starts
  the process only for the work, the library is not loaded, so the run is reported done with
  nothing done and the next comes at the next interval. A run Android stops early is expired.
- Windows and Linux: `Unsupported`. A desktop app keeps running while it is open (a tray item
  can keep it open with no window), so it refreshes on its own timer, with `observe_app_phase`
  and `observe_network` to decide when.

## Links

`open_url(url, cx)` opens a link in the app the user chose for it, the browser for web links,
without a window: `dialogs::open_url` is the same with a window to present over. It answers
once the system took the link.

An app's own scheme (`bureau://`) and https links (universal links, App Links) reach it through
`on_activation` as `Activation::OpenUrls`, at a cold launch and while it runs:

- Declare them in `NativeApp.toml`: `[urls] schemes = ["bureau"]` and, for https,
  `links = ["https://example.com/open/"]` ([app.md](app.md)). `pelage-app` writes
  `CFBundleURLTypes`, the associated domains entitlement (`applinks:`), the MSIX protocol, the
  desktop entry's `MimeType` and Android intent filters (`autoVerify` for https).
- The site vouches for the app: `/.well-known/apple-app-site-association` with the app's team
  and bundle id, and `/.well-known/assetlinks.json` with its package name and signing
  certificate's SHA-256. Neither is generated: they name signing details only the developer has.
- At launch, call `register_url_schemes(&["bureau"], cx)`. It does nothing where a package
  declared the schemes, and registers them for an unpackaged build on Windows (the registry)
  and Linux (a hidden desktop entry), so `cargo run` builds open links too.
- Call `single_instance()` in `main` on Windows and Linux, so a link opened while the app runs
  reaches the running instance (a named pipe, or `org.freedesktop.Application` on D-Bus) and
  the second process exits. macOS, iOS and Android always deliver to the running app.
- A link's text came from another app: parse it, and check its scheme and host before acting.

## Activation

`on_activation` calls its handler on the UI thread for each thing outside the app that asks it
to act: a click on one of its notifications or a notification's button, with what the user
typed in a reply field (`Activation::Notification`); links and files the system opens the app
with (`OpenUrls`, `OpenFiles`); and the app launched again (`Reopen`). Call it in the launch
callback. What arrives before, such as the click that started the app, waits for it.

```rust
fn main() {
    system::configure(pelage::app_info!()).expect("a valid app id");
    if system::single_instance() == Ok(Instance::Forwarded) {
        return; // the running instance has this launch's links and files
    }
    let app = gpui_platform::application();
    app.on_open_urls(system::open_urls); // macOS and iOS
    app.run(|cx| {
        system::on_activation(cx, |activation, cx| { /* route it */ }).detach();
        // open windows
    });
}
```

A notification gets buttons with `Notification::action`: `NotificationAction::button`,
`destructive` (red where the platform has a style for it) and `reply`, a text field where the
platform has one (`Capability::NotificationReplies`). Every action brings the app forward.

Everything an activation carries comes from another process and is checked as untrusted:
notification ids follow the id rules and, on a notification server, must be ones this process
posted; links and paths follow the limits above. A link's scheme can still be any the app did
not declare: check it before acting on it. When the app was not in front, `on_activation`
brings its front window forward first where the platform did not (a second launch, a Linux
notification server).

The URL schemes and file types the system opens the app for come from `NativeApp.toml`;
`pelage-app` declares them in `Info.plist`, the MSIX manifest, the desktop entry and the
Android manifest ([app.md](app.md)).

## Permissions

Only notifications ask. `notification_permission` reads the state without asking;
`request_notification_permission` asks when the user has not decided, and answers at once when
they have. `NotificationPermission::allows_posting` is true for `Granted` and `Provisional`,
the two states `notify` can post in.

- macOS and iOS: the system prompt, once. `Provisional` means notifications go quietly to
  Notification Center.
- Android 13 and later: the `POST_NOTIFICATIONS` prompt. `notification_permission` answers
  `NotDetermined` until the user has been asked. One prompt at a time: a second
  `request_notification_permission` while the prompt is up answers `Unavailable`, where macOS
  and iOS answer both.
- Windows: there is no prompt. Notifications are on unless the user or a policy turned them off.
- Linux: there is no prompt or query. The answer is `Granted` whenever a notification service
  answers, even if the user muted the app.

## Platform notes

### macOS

- Notifications and launch at login need the app to run from its `.app` bundle. From a bare
  executable (`cargo run`) they answer `Unavailable` instead of letting `UNUserNotificationCenter`
  or `SMAppService` abort the process. The badge, sharing and the rest work without a bundle.
- Notifications show while the app is in front, unless the app set its own notification center
  delegate.
- Registering for launch at login can answer `RequiresApproval` until the user allows the app
  under Login Items in System Settings.
- `SecureStore` uses the data protection keychain, as iOS does, when the app is signed with an
  application identifier or keychain access group entitlement. An unsigned or ad hoc signed build
  falls back to the login keychain, which is also encrypted and stays on the Mac. Items saved in
  one are not seen by the other, so a secret saved during development is not there in the signed
  app. The login keychain may ask the user for access, for example after a rebuild.
- The login keychain sets no accessibility class: its items are readable while that keychain is
  unlocked, normally while the user is logged in, not "after first unlock, this device only".
  It keeps apps of the same user apart only by each item's access list, so saving over an item
  deletes it and adds it again, with an access list that trusts only this app, rather than
  writing into an item another app may have made. If the add then fails, the old value is gone.
- Clicks reach `on_activation` through the notification center's delegate, which the library
  sets when `on_activation` is first called unless the app set its own. Actions are registered
  as categories named after their set (`ng.` and a hash); registering replaces categories the
  app set itself.
- Links and files the app is opened with reach `on_activation` only through `open_urls`, passed
  to `Application::on_open_urls` before `run`. Universal links arrive the same way, from
  `application:continueUserActivity:restorationHandler:`. Associated domains on macOS need a
  provisioning profile that allows them, so a Developer ID build must be signed with one.
- A locked keychain answers `Locked` (`errSecInteractionNotAllowed`), as on iOS before the first
  unlock.
- Without `configure`, `app_info()` reads the bundle's `Info.plist`. The name is
  `CFBundleDisplayName`, else `CFBundleName`, else `CFBundleExecutable`, else the id's last part.
  The version is `CFBundleShortVersionString`, else `CFBundleVersion`, else `0.0.0`. The build
  is `CFBundleVersion`, except when it already stands in as the version. iOS reads it the same
  way.

### iOS

- `notify` answers `Denied` until the user has allowed notifications: call
  `request_notification_permission` first. Provisional permission is enough.
- The badge needs notification permission and the user's badge setting; clearing it always
  works.
- One share sheet at a time; a second `share` while one is up answers `Unavailable`.
- Clicks, actions and replies come through the notification center's delegate, as on macOS.
  Links reach `on_activation` through `open_urls`, universal links too (`scene:continueUserActivity:`
  and the activities a cold launch connects with).
- `SecureStore` answers `Locked` while the device has not been unlocked since it started; the
  items are readable after first unlock.
- The app's phase follows the scene; with no scene yet (a launch for a background refresh) the
  app is in the background.
- No file manager to reveal in and no login items; `request_attention` does nothing.
- Without `configure`, `app_info()` reads the bundle as on macOS.
- `read_clipboard` shows iOS's paste prompt unless the user pasted; call it only for a paste.
  `on_battery` stays `None`: iOS has no public power source API.

### Windows

- Notifications need the Windows App Runtime (see [windows.md](windows.md)); without it they
  answer `Unavailable`. An unpackaged app is registered with Windows the first time it posts,
  for the current user. Windows does not deliver notifications to an elevated process.
- Every notification is in one toast group, so `thread` has no effect. A body that would make
  the toast larger than Windows allows is cut and ends with an ellipsis.
- A click on a notification or a button while the app runs brings its front window forward and
  reaches `on_activation`. A click after the app quit starts it again with
  `----AppNotificationActivated:` on its command line, which `single_instance` skips, and the
  click reaches `on_activation` once it is called. Under MSIX this needs the toast activator
  that `pelage-app` declares ([app.md](app.md)). A destructive button is red; a reply is a
  text box with its button beside it.
- `single_instance` creates `\\.\pipe\pelage.<id>.<user SID>.<session>`, which only the
  user can open and no other machine can reach. A second launch checks the first runs in its
  session, lets it take the foreground, writes its links and files, and exits; the first checks
  the second is in its session and parses what it wrote as untrusted.
- `open_notification_settings` opens the Notifications page of Settings, where the app is one in
  the list.
- The badge is an overlay icon on the taskbar button, up to 99, then `99+`.
- `share` answers `Cancelled` when the user dismisses the sheet only on Windows 10 2004 and
  later; before that a dismissed sheet reads as `Shared`. When Windows does not ask for the
  content within 30 seconds, or the window closes first, it answers `Unavailable`.
- Launch at login is the `Run` key for an unpackaged app and the package's startup task under
  MSIX (`pelage-app` declares one, [app.md](app.md)). One the user turned off in Task
  Manager reads `RequiresApproval`: only the user can turn it back on. Under MSIX, a policy that
  holds the task in the other state answers `Denied`.
- Credential Manager has no lock of its own: it opens with the user's session. A missing logon
  session answers `Unavailable`, never `Locked`.
- `register_url_schemes` writes `HKEY_CURRENT_USER\Software\Classes\<scheme>` (`URL Protocol`, an
  icon, and `shell\open\command` starting the executable with the link) for an unpackaged app;
  under MSIX the package's `windows.protocol` extension does it. `open_url` calls
  `ShellExecuteW` off the UI thread.
- Credential Manager holds at most 2,560 bytes per credential, so a larger secret is split
  across numbered credentials under a random generation, with the secret's SHA-256 in the
  first. Calls for one account run one at a time across the app's processes in a session. A
  reader gets the old secret, the new one or `Failed`, never a mix.

### Linux

- `share` is `Unsupported`: Linux has no system share sheet.
- A click counts only from the service that owns the portal's or the server's name right then,
  so another client on the bus cannot fake one. The portal reports the app's own id; a server
  reports its number, which must map to an id this process posted, so a click on a server's
  notification posted before the app restarted is ignored.
- There is no reply field: a reply action is a plain button and the response has no text. There
  is no notification settings page to open. A click after the app quit starts nothing unless
  the desktop entry is `DBusActivatable`.
- `single_instance` owns the app id as a name on the session bus (a part that starts with a
  digit gets `_` in front) and serves `org.freedesktop.Application` at its path, so a
  `DBusActivatable` desktop entry and a second launch both reach the first instance: `Open` for
  links and files, `Activate` otherwise. Without a session bus every launch is its own
  instance, and `single_instance` answers `Unavailable` after delivering its own command line.
- Notifications go through the Notification portal or a notification server. A sandboxed app
  tries the portal first, an unsandboxed one the server. Neither has a subtitle, so it is the
  body's first line, and the thread is dropped.
- A notification server numbers notifications itself, so the library maps each id to the
  server's number in memory, for the 256 most recent ids. After the app restarts, or once an id
  falls out of those 256, posting it again shows a second notification and withdrawing it does
  nothing. Posts and withdrawals to a server run one at a time. The portal keeps the app's ids
  and has none of these limits.
- The clipboard holds text only: GPUI writes nothing else on X11 or Wayland, and offers only
  text on Wayland.
- Taskbar progress is a `LauncherEntry` signal, like the badge; docks such as Plank and Dash to
  Dock draw it.
- The network state comes from the NetworkMonitor portal and the low power mode from the
  PowerProfileMonitor portal, so both need `xdg-desktop-portal`; on battery comes from UPower on
  the system bus.
- The badge is a signal on the session bus. The dock decides whether to show it, and finds the
  app by its desktop entry, `<id>.desktop` (the Flatpak id in Flatpak).
- `reveal_in_file_manager` asks the OpenURI portal only when the file manager answers with an
  error or is missing. A file manager that does not answer within 5 s is taken to be starting
  and the call answers `Ok`, as it still shows the item. The portal gets an `O_PATH` handle, so
  a pipe or device is never opened.
- `keep_awake` returns its guard before the desktop answers: the inhibition is requested in the
  background. When neither the Inhibit portal nor `org.freedesktop.ScreenSaver` inhibits, the
  guard holds nothing and a warning is logged that names the service, not the reason.
- `request_attention` sets the X11 urgency hint. On Wayland it does nothing.
- Launch at login writes `$XDG_CONFIG_HOME/autostart/<id>.desktop` for an unsandboxed app, with
  the executable's resolved path quoted and escaped for the `Exec` key. From an AppImage it
  starts the AppImage, `$APPIMAGE`, but only when the executable runs from inside `$APPDIR`: an
  app started from another AppImage inherits both variables. In Flatpak or Snap it asks the
  Background portal, which cannot be queried: `launch_at_login` answers its last reply, kept in
  the app's config folder.
- `SecureStore` talks to the Secret Service (GNOME Keyring, KWallet, KeePassXC) over an
  encrypted session. A service that offers only plain sessions is refused, as it would send
  secrets over the bus in the clear. A locked keyring asks the user to unlock it; if they
  dismiss the prompt, or the keyring stays locked, the call answers `Locked`. In a sandbox
  with the Secret portal, items go to the app's own keyring file, encrypted with a key from the
  portal. The session uses `dh-ietf1024-sha256-aes128-cbc-pkcs7`, whose 1024-bit
  Diffie-Hellman group the Secret Service specification fixes. Calls run one at a time and
  share one session, opened again after a call fails.
- `open_url` asks the OpenURI portal; outside a sandbox, without a portal, it runs `xdg-open`,
  which answers `Ok` if it is still running after 5 s. `register_url_schemes` writes
  `$XDG_DATA_HOME/applications/<id>.desktop` (hidden, `Exec=<executable> %u`, or the AppImage)
  and puts it first for each `x-scheme-handler/<scheme>` under `[Added Associations]` in
  `$XDG_CONFIG_HOME/mimeapps.list`, keeping every other line. It does nothing in a sandbox or
  when `<id>.desktop` is already installed in `$XDG_DATA_DIRS`.
- Each D-Bus call times out after 5 s, and a request that can show a prompt after 2 minutes, so
  every task ends.

### Android

- The library's manifest declares `POST_NOTIFICATIONS`, so notifications work without manifest
  edits; Android asks only when the app calls `request_notification_permission`. An app that
  never notifies removes it:
  `<uses-permission android:name="android.permission.POST_NOTIFICATIONS" tools:node="remove" />`.
  `notify`, `notification_permission` and `request_notification_permission` then answer
  `Unavailable` on Android 13 and later.
- Notifications of one thread form a group with a silent summary, which goes when the last of
  them is withdrawn.
- The notification's small icon is the drawable `ic_stat_notify`. The library's is a bell; an
  app replaces it with its own of that name, a white glyph on transparency.
  `pelage-app` generates one from the app's icon ([app.md](app.md)).
- The subtitle is the notification's sub text in its header.
- Android does not report a dismissed share sheet, so `share` answers `Shared` once the sheet
  shows. Shared files are copied into `cache/pelage-share/`, which only the library's
  `FileProvider` serves, by a read grant to the app the user picks, so the app may change or
  delete its own file once shared. Copies stay an hour, for apps that read them late (a mail
  draft), and are removed by a later share or the next launch.
- `SecureStore` encrypts with AES-256-GCM under one Android Keystore key, into files in
  `no_backup/`, so secrets are never backed up. From boot until the user first unlocks (direct
  boot), it answers `Locked`. A secret whose key is gone or permanently
  invalidated, or whose file no longer decrypts, is deleted and loads as `None`. Any other
  Keystore failure answers `Unavailable` and deletes nothing.
- Clipboard text goes through `AppServices`, as GPUI's own write cannot mark it sensitive.
  Images and files on the clipboard, and change counts are not wired yet.
- The system state is the network alone: `ConnectivityManager`'s default network (online once
  Android validated it, limited before, offline when it is lost), metered or roaming as
  expensive, Data Saver as constrained. The library declares `ACCESS_NETWORK_STATE`, which
  Android grants at install. Power and thermal state are not reported.
- A tap on a notification or a button opens the app's launcher activity with the notification's
  tag, the action, and a key made for this install and kept outside backups. The activity is
  exported, so an intent without that key is ignored. The tap's `PendingIntent` is immutable,
  except a reply's, which the system must fill in; its component is explicit, so it cannot be
  sent elsewhere. A reply removes its notification, as Android expects.
- Links come from the `VIEW` intents the activity is started or resumed with; `content`, `file`,
  `intent` and similar links are dropped. App Links (`autoVerify` intent filters for https)
  open the app only once Android verified the site's `assetlinks.json`; before that they open
  in the browser. Declare `android:launchMode="singleTask"`, as
  `android/sample` does ([android.md](android.md)), so a link reaches the running activity.
- `withdraw_all_notifications` removes the app's notifications and their thread summaries.
- No badge (launchers draw one from notifications), no file manager to reveal in and no login
  items; `request_attention` does nothing.

More on Android in [android.md](android.md#system-services).

## Not covered

- No background refresh on Windows and Linux, and none on Android while the process runs
  without Pelage loaded.
- No quick actions (dock menu, jump list, home screen shortcuts) yet, and no text dragged into
  or out of a view: GPUI carries only files.
- Linux has no reply field and no settings page, and a click after the app quit starts it only
  through a `DBusActivatable` desktop entry.
- Actions are buttons that open the app; none runs in the background without bringing it forward.
