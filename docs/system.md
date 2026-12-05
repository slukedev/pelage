# App services

`native_gpui::system` is one API for what an app needs from the system around it:
notifications, the app badge, sharing, revealing a file, launch at login, keeping the display
awake, asking for attention, secure storage, the app's folders, and who the app is and what it
runs on. App code needs no `cfg`.

```rust
use native_gpui::system::{self, Capability, Notification, Secret, SecureStore};

system::configure(native_gpui::app_info!())?;             // once, at launch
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
  `Denied` when the user or a policy said no, `Failed` for anything else. Error messages never
  hold a secret, an account name or notification text.
- Calls that can block return a `gpui::Task` and run on GPUI's background executor, or finish
  through the OS's own callback. UI (the permission prompt, share sheets) is shown from the UI
  thread. `keep_awake` and `request_attention` are synchronous and never block.
- `request_attention` returns nothing and does nothing on phones. It is the only call that can
  do nothing without saying so.

## Identity

Call `configure(app_info!())` once at launch, before any other call here. `app_info!()` reads
the crate's `CARGO_PKG_NAME` and `CARGO_PKG_VERSION`, overridden by `NATIVE_GPUI_APP_ID`,
`NATIVE_GPUI_APP_NAME`, `NATIVE_GPUI_APP_VERSION` and `NATIVE_GPUI_APP_BUILD`, which
`native-gpui-app`'s build helper sets from `NativeApp.toml` ([app.md](app.md)). Without an id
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
| Account | 1 to 256 bytes, no control characters |
| Secret | At most 64 KiB; may be empty |

Shared links are parsed before any platform sees them, so a malformed link is `InvalidInput`
everywhere, and the link shared is its standard form (`HTTPS://Example.COM` becomes
`https://example.com/`). `file`, `content`, `intent`, `android-app`, `javascript`, `data` and
`vbscript` links are refused even when the app's own list names them; share a file as
`ShareItem::File`, which gets the checks below.

Shared and revealed paths are resolved (symbolic links and `..`) off the UI thread before they
reach the OS, and the resolved path is what is shared. A file can still change between then and
when the receiving app reads it.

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
- No file manager to reveal in and no login items; `request_attention` does nothing.
- Without `configure`, `app_info()` reads the bundle as on macOS.

### Windows

- Notifications need the Windows App Runtime (see [windows.md](windows.md)); without it they
  answer `Unavailable`. An unpackaged app is registered with Windows the first time it posts,
  for the current user. Windows does not deliver notifications to an elevated process.
- Every notification is in one toast group, so `thread` has no effect. A body that would make
  the toast larger than Windows allows is cut and ends with an ellipsis.
- A click on a notification while the app runs brings its front window forward. A click after
  the app quit starts it again with `----AppNotificationActivated:` on its command line, and it
  opens as usual; which notification was clicked is not reported. Under MSIX this needs the
  toast activator that `native-gpui-app` declares ([app.md](app.md)).
- The badge is an overlay icon on the taskbar button, up to 99, then `99+`.
- `share` answers `Cancelled` when the user dismisses the sheet only on Windows 10 2004 and
  later; before that a dismissed sheet reads as `Shared`. When Windows does not ask for the
  content within 30 seconds, or the window closes first, it answers `Unavailable`.
- Launch at login is the `Run` key for an unpackaged app and the package's startup task under
  MSIX (`native-gpui-app` declares one, [app.md](app.md)). One the user turned off in Task
  Manager reads `RequiresApproval`: only the user can turn it back on. Under MSIX, a policy that
  holds the task in the other state answers `Denied`.
- Credential Manager holds at most 2,560 bytes per credential, so a larger secret is split
  across numbered credentials under a random generation, with the secret's SHA-256 in the
  first. Calls for one account run one at a time across the app's processes in a session. A
  reader gets the old secret, the new one or `Failed`, never a mix.

### Linux

- `share` is `Unsupported`: Linux has no system share sheet.
- Notifications go through the Notification portal or a notification server. A sandboxed app
  tries the portal first, an unsandboxed one the server. Neither has a subtitle, so it is the
  body's first line, and the thread is dropped.
- A notification server numbers notifications itself, so the library maps each id to the
  server's number in memory, for the 256 most recent ids. After the app restarts, or once an id
  falls out of those 256, posting it again shows a second notification and withdrawing it does
  nothing. Posts and withdrawals to a server run one at a time. The portal keeps the app's ids
  and has none of these limits.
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
  secrets over the bus in the clear. A locked keyring asks the user to unlock it. In a sandbox
  with the Secret portal, items go to the app's own keyring file, encrypted with a key from the
  portal. The session uses `dh-ietf1024-sha256-aes128-cbc-pkcs7`, whose 1024-bit
  Diffie-Hellman group the Secret Service specification fixes. Calls run one at a time and
  share one session, opened again after a call fails.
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
  `native-gpui-app` generates one from the app's icon ([app.md](app.md)).
- The subtitle is the notification's sub text in its header.
- Android does not report a dismissed share sheet, so `share` answers `Shared` once the sheet
  shows. Shared files are copied into `cache/native-gpui-share/`, which only the library's
  `FileProvider` serves, by a read grant to the app the user picks, so the app may change or
  delete its own file once shared. Copies stay an hour, for apps that read them late (a mail
  draft), and are removed by a later share or the next launch.
- `SecureStore` encrypts with AES-256-GCM under one Android Keystore key, into files in
  `no_backup/`, so secrets are never backed up. A secret whose key is gone or permanently
  invalidated, or whose file no longer decrypts, is deleted and loads as `None`. Any other
  Keystore failure answers `Unavailable` and deletes nothing.
- No badge (launchers draw one from notifications), no file manager to reveal in and no login
  items; `request_attention` does nothing.

More on Android in [android.md](android.md#system-services).

## Not covered

- No callback when the user clicks a notification, and which one was clicked is not reported.
  On macOS, iOS, Windows and Android a click brings the app forward, starting it if it is not
  running; on Linux what a click does is up to the desktop. To act on a click, keep the state
  in the app and show it when the app becomes active.
- No call withdraws every notification at once, and none opens the system's notification
  settings. Withdraw by the ids `notify` answered.
