# iOS

Interactive controls are real UIKit views hosted over GPUI's view, as macOS hosts AppKit's. GPUI
draws everything else with Metal through `crates/gpui-ios`. iPhone only, iOS 26 and later.

## Requirements

- Rust 1.97 or later with both iOS targets:

  ```sh
  rustup target add aarch64-apple-ios-sim aarch64-apple-ios
  ```

- Xcode 26 or later on an Apple silicon Mac, for the iOS 26 SDK, `simctl` and `codesign`.
- `IPHONEOS_DEPLOYMENT_TARGET=26.0` in the environment of every iOS build. `scripts/ios/bundle.sh`
  sets it.

## Patching

Take `gpui_platform` from this repository as well as the vendored platform crates. Zed's
`gpui_platform` has no iOS branch; ours returns `gpui_ios::IosPlatform` there:

```toml
[patch."https://github.com/zed-industries/zed"]
gpui_macos = { git = "https://github.com/slukedev/pelage" }
gpui_windows = { git = "https://github.com/slukedev/pelage" }
gpui_linux = { git = "https://github.com/slukedev/pelage" }
gpui_platform = { git = "https://github.com/slukedev/pelage" }
```

`gpui_platform`'s `font-kit` feature turns on CoreText text for iOS too. Nothing else changes in
the app: `gpui_platform::application().run(..)` starts UIKit, and the first window it opens fills
the scene.

## Bundling

iOS runs only an `.app` bundle. `scripts/ios/bundle.sh` builds an example and wraps it:

```sh
scripts/ios/bundle.sh gallery              # simulator, debug, signed ad hoc
scripts/ios/bundle.sh gallery --release
scripts/ios/bundle.sh gallery --binary path/to/exe   # bundle an executable built elsewhere
```

It prints the bundle's path. The bundle ID is `dev.sluke.pelage.<example>`;
`IOS_BUNDLE_ID_PREFIX` replaces the prefix. The Info.plist keys an app of your own needs, and why:

| Key | Value | Why |
|---|---|---|
| `UIApplicationSceneManifest` | `UIApplicationSupportsMultipleScenes` false | `gpui_ios` runs on the scene lifecycle; its app delegate supplies the scene delegate, so the manifest names none |
| `UILaunchScreen` | empty dictionary | Without a launch screen iOS runs the app letterboxed at an old screen size |
| `UIDeviceFamily` | `[1]` | iPhone only |
| `MinimumOSVersion` | `26.0` | The deployment target the crates are built for |
| `UISupportedInterfaceOrientations` | portrait, landscape left and right | Upside down is not offered on iPhone |
| `UIRequiresFullScreen` | false | |
| `CADisableMinimumFrameDurationOnPhone` | true | Lets the display link run at 120 Hz on ProMotion iPhones; without it iOS caps it at 60 |
| `UIApplicationSupportsIndirectInputEvents` | true | A pointer click arrives as a mouse event, not a touch |
| `LSRequiresIPhoneOS`, `CFBundle*`, `DTPlatformName` | | Required for any iOS app |

Debug simulator builds also get the `get-task-allow` entitlement, so `lldb`, `leaks` and `sample`
can attach.

## Running on the simulator

```sh
IOS_SIMULATOR_UDID=<udid> scripts/ios/run.sh gallery
```

`run.sh` bundles for the simulator, boots it headless if it is shut down (no Simulator window),
installs and launches the app, and prints its process id. Without a udid it uses the booted
simulator. Pass options to `bundle.sh` after `--`, for example `-- --release`. Variables named
`SIMCTL_CHILD_<NAME>` reach the app as `<NAME>`: `SIMCTL_CHILD_NG_GALLERY_PAGE=Dialogs` opens the
gallery on a page.

`scripts/ios/smoke.sh <example> <udid> <out-dir> [seconds]` launches an example, screenshots it
once it has drawn and held still (`scripts/ios/screen.py` reads each shot), and fails if it died,
panicked, drew nothing or never settled within the seconds given; CI runs it on a fresh simulator. `SMOKE_NAME` names a second
capture of one example, and `SIMCTL_CHILD_<NAME>` variables reach the app as `<NAME>`.

## Running on a device

A device needs your own team's signature. Pass three things, all from your account:

- `IOS_SIGN_IDENTITY`: your Apple Development certificate, as
  `security find-identity -v -p codesigning` lists it.
- `IOS_PROVISIONING_PROFILE`: the path to a development profile from that team that includes the
  device and covers the bundle ID (an explicit ID or a wildcard).
- `IOS_BUNDLE_ID_PREFIX`: a prefix your team owns, such as `com.example.pelage`. The default
  prefix belongs to another team.

```sh
IOS_SIGN_IDENTITY="Apple Development: Your Name (ABCDE12345)" \
IOS_PROVISIONING_PROFILE=~/Downloads/Pelage.mobileprovision \
IOS_BUNDLE_ID_PREFIX=com.example.pelage \
  scripts/ios/bundle.sh gallery --device --release
xcrun devicectl device install app --device <device> <printed .app path>
xcrun devicectl device process launch --device <device> com.example.pelage.gallery
```

`bundle.sh` embeds the profile, signs with the entitlements in it and stops if the profile does
not cover the bundle ID. Nothing in the repository names a team.

## What is native

| Shared API | iOS |
|---|---|
| `native_button` | `UIButton` with a `UIButton.Configuration`: tinted by default, plain in a form row and for toolbar-style bezels, `glass()` for `ButtonBezel::Glass` and `prominentGlass()` when it is also the default button; `.on(true)` is tinted |
| `native_checkbox` | iOS has no checkbox: a `UISwitch` in a form row, as Settings does; elsewhere, and while mixed, a checkmark circle that toggles, as Reminders draws a task |
| `native_radio` | A list row with a trailing checkmark when chosen |
| `native_switch` | `UISwitch` |
| `native_segmented` | `UISegmentedControl` |
| `native_slider`, `native_stepper` | `UISlider` (UIKit's ticks, with their detent haptic), `UIStepper` |
| `native_progress`, `native_spinner`, `native_level` | `UIProgressView`; an indeterminate bar is a `UIActivityIndicatorView`; a rating is SF Symbol stars, other levels a tinted bar |
| `native_text_field` and kin | `UITextField`, secure, `UISearchTextField`; a combo box has a chevron whose menu fills the field, and in a form row it is the row's trailing value, still editable, with the pop-up indicator's menu after it. `font_design(Rounded)` is SF Pro Rounded through `UIFontDescriptorSystemDesignRounded`, and `monospaced_digits` is `monospacedDigitSystemFont`, both still scaled by Dynamic Type |
| `native_text_view`, `native_tabs`, `native_link` | `UITextView` with a placeholder label, filled as a field outside a form row; a `UISegmentedControl` (a tab bar is the app's navigation); a plain button in the link colour with the link trait |
| `native_popup` | `UIButton` whose `UIMenu` is its primary action, the value as secondary text with chevrons in a form row. `native_menu_button` is the same `UIButton` with only its symbol image, and `native_titled_menu_button` with its title and the pop-up indicator; a submenu is a child `UIMenu` |
| `native_context_menu` | `UIContextMenuInteraction`: a long press lifts the content and shows the `UIMenu` |
| `native_color_well`, `native_date_picker`, `native_path_control` | `UIColorWell`, `UIDatePicker` (compact, or inline for `Graphical`), and the leaf on a button whose menu lists its ancestors |
| `native_label`, `native_image`, `native_rule` | `UILabel`, `UIImageView` with SF Symbols at the text style's size, a view in the separator colour |
| `native_scroll` | A real `UIScrollView` moves GPUI's content: see below. `on_refresh` gives it a `UIRefreshControl` |
| menus | `UIKeyCommand`s on each window's view controller; holding Command on a hardware keyboard lists them. iPhone shows no menu bar |
| `NativeSidebar` | Push navigation: a `UINavigationController` whose root is a `UICollectionView` inset-grouped list; selecting a row pushes its page, Back pops it. `on_menu` is a row's long-press `UIMenu`, lifted with the row; `on_search` puts a `UISearchController` in the list's navigation bar. `show_content` pushes or pops the page from code, `set_hidden` shows the page alone with no bar, and `set_content_back` routes Back and the edge swipe to the app's own pages first |
| `window_options()` | The scene, full screen and edge to edge; content keeps to the safe area and the keyboard through `WindowInsets` |
| `dialogs` | `UIDocumentPickerViewController` to open and save, `UIColorPickerViewController`, links through `UIApplication` |
| `present_alert` | `UIAlertController`: an alert, or an action sheet when the only choices are a loss or Cancel. One at a time; Return and Escape answer as on the other platforms |
| `show_toast` | A `UIGlassEffect` capsule at the top center, under the Dynamic Island; a swipe up dismisses it |
| `native_form` | A `UICollectionView` list in the inset-grouped style, with `UIListContentConfiguration` cells, hosted controls as accessories, and real section headers and footers. At accessibility text sizes a row's title stacks over its control |
| `NativeNavigation`, `native_pages` | A `UITabBarController` of `UITab`s (a `UISearchTab` for `tab(..).search()`), each a `UINavigationController` of clear pages that GPUI draws under. The tab bar minimizes on scroll; `set_accessory` is its bottom accessory. Pushes, pops, the back button, its menu of earlier pages and the edge swipe are UIKit's |
| `native_page` | The page's `UINavigationItem`: title, large title, `UIBarButtonItem`s (an SF Symbol, or a `UIMenu` for `bar_menu`), a `bar_group` sharing one glass capsule, and the primary action in the prominent style |
| `present_sheet` | The GPUI window's view controller as a page sheet: `UISheetPresentationController` detents (medium, large, a fixed height, or `Fit`, the content's own height) and the grabber; with a title or buttons, inside a `UINavigationController` whose bar holds Cancel and the primary action (`.prominent`). A swipe down closes it unless it is not `dismissible`; while the content has edits it is `modalInPresentation` and the swipe asks the content instead. `dialog()` is the page sheet at its full height without a grabber. The sheet always sits in a `UINavigationController`: `SheetHandle::push_page` pushes a page (its own GPUI window's view controller) with the system back button and edge swipe, the bar showing a subtitle (`set_subtitle`) where iOS has one, and `set_cancel(.., done: true)` is the system Done item, trailing with `Sheet::done_trailing`. A page's own `SheetPage::cancel` is a Close item beside the back button (`leftItemsSupplementBackButton`) and its `primary` the prominent confirm item; `SheetPage::done_trailing` puts its Done on the right instead, `SheetPage::can_pop(false)` hides the back button (`setHidesBackButton:animated:`, which also stops the edge swipe), and `replace_top_page` sets the bar again in place |
| `FormRow::choice` | A row with `UICellAccessory.checkmark` when chosen and no disclosure indicator, selected for VoiceOver |
| `FormRow::leading_swipe`, `trailing_swipe` | `UIContextualAction`s from the list's swipe action providers; a full swipe never runs one |
| `Theme` | Trait changes (appearance, contrast, Dynamic Type) and the Reduce Motion and Reduce Transparency notifications, fed in only when a value changes |

## Platform notes

- **iPhone only.** `UIDeviceFamily` is `[1]`. One scene, one visible window: the newest GPUI
  window is the scene's root, and a sheet's window is presented over it. There is no sidebar
  column at any width.
- **iOS 26 minimum.** A newer API is used only where the running system answers to it.
- **Platform-only props compile and do what fits.** `bezel_style` picks a button style as in the
  table. `control_size` on a switch, `vertical` on a slider and `font_size` on a pop-up are
  ignored. macOS-only modules (materials, Quick Look, Services, window tabs, window chrome) do not
  exist on iOS, as on Windows and Linux.
- **`native_scroll`.** Its `UIScrollView` is empty and clear; its pan gesture recognizer sits on
  the GPUI view, so a pan that starts on GPUI's pixels or on a hosted control scrolls. Tracking,
  deceleration, the rubber band, the bounce, the status bar tap and the indicators are UIKit's.
  GPUI draws the content at UIKit's offset. On other platforms the same call is a GPUI scroll
  view under the platform's scroll bars.
- **Pull to refresh.** `native_scroll(..).on_refresh(..)` puts UIKit's `UIRefreshControl` in
  the scroll view, its spinner in the gap the rubber band opens. The handler runs a turn after
  the pull; pass `.refreshing(true)` until the work is done. The spinner keeps going until the
  handler has run, then follows `refreshing`, so a handler that never sets it stops the spinner
  on the next frame. The content moves down with the spinner and back up with UIKit's own
  animation. Other platforms have no pull to refresh and ignore both; give the same action a
  Refresh command there.
- **Sidebar search and row menus.** `NativeSidebar::on_search` adds a search field to the root
  list's navigation bar, where iOS places it: the app filters its items and calls `update`, and
  the list itself shows the results. Ending the search sends an empty query. `on_menu` opens a
  row's `UIMenu` on a long press, with the system lifting the row; group headers have none.
  `on_search` is ignored elsewhere; on macOS a toolbar search field (`ToolbarItem::search`) is
  where Mail and Notes keep theirs.
- **Tabs and pages.** `NativeNavigation::install` puts a `UITabBarController` over GPUI's view,
  as a child of its view controller. The app owns the state: `set_tabs`, `set_selected_tab` and
  `set_stack` (a tab's pages over its root, by key). A change to the top page pushes or pops; a
  change only under it is made without a transition. Every transition is an interactive one
  scrubbed from GPUI's frame by the same spring as the sidebar's, so the bar's title and buttons,
  the page sliding in and the one under it (moved back a third, dimmed) land in one commit, and
  Reduce Motion cross-fades. `native_pages` asks the app for the pages to draw: the top one, and
  the one under it while they move. A page's touches fall through to GPUI; the bars, the tab bar
  and the accessory keep theirs, and none land mid-transition. A person's pop (the back button,
  its long-press menu, the edge swipe, Command-[ or Escape) reaches `on_stack` a turn later.
  `on_select_tab` hears the person pick a tab. Content starts below the page's bar (the expanded
  large title) and ends above the tab bar, published as `SidebarMetrics`. The outermost
  `native_scroll` or `native_form` on a page is the page's content scroll view, which collapses
  the large title and minimizes the tab bar as it scrolls. A `native_form` that starts at the
  content's top (or ends at its bottom) runs under the bar (or the tab bar) as a UIKit page's
  list does: its content insets keep the rows clear of the bars at rest, it scrolls them under
  the bars' edge effect, and `NativeForm::scroll_to` opens it partway down, once UIKit has sized
  its rows. That list is hosted in the page's own view, since UIKit gives the bars' scroll edge
  effect only to a content scroll view inside its page. A `native_scroll`
  still stops at the bars. The search tab's root page carries a
  `UISearchController`, its text sent to `on_search`. Elsewhere the tabs are the window's
  `NativeSidebar` and only the top page is drawn; bar items, the accessory and minimizing are
  ignored there, so put those actions in the platform's toolbar.
- **Sheets.** `present_sheet` opens a GPUI window of kind `Dialog`. `gpui_ios` never makes such a
  window the scene's root: it draws while its view is on screen, and dropping it dismisses its
  controller. The sheet is presented from the frontmost controller over the asking window, so a
  sheet can open over a sheet only when the app asks for it. The task resolves once the window is
  gone, whether by `dismiss_sheet`, `SheetHandle::dismiss`, Cancel, a swipe down or Escape. The
  content keeps above the keyboard: its bottom inset follows the keyboard's frame. macOS attaches
  the window as a sheet to the main window, its title on the content's margin and its buttons
  along the bottom; Windows, Linux and Android draw the sheet in the asking window.
- **Swipe actions.** `FormRow::leading_swipe` and `trailing_swipe` take `swipe_action`s: a title,
  an optional SF Symbol and tint, and `destructive` for red. Handlers run a turn after the tap.
  Play `Haptic::Success` from a Complete action's handler, as Reminders does. Other platforms
  ignore them; give the same actions a context menu there.
- **Haptics.** `haptic(Haptic::..)` plays through a `UIFeedbackGenerator` attached to the view;
  `prepare_haptic` wakes the engine when a touch begins, so the haptic plays without delay. Both
  are no-ops on other platforms.
- **VoiceOver.** GPUI's AccessKit tree becomes `UIAccessibilityElement`s, interleaved with the
  hosted UIKit views in reading order. The tree is built only while VoiceOver or Switch Control
  asks for it. A form row's title names its control.
- **Hardware keyboard.** Keys reach GPUI as key events, with iOS's default repeat. Menu chords
  are `UIKeyCommand`s. Text input goes through `UITextInput`, so marked text, IME and dictation
  work.
- **Frames.** A `CADisplayLink` runs at up to the screen's maximum rate and stops when nothing is
  dirty. In the background nothing touches Metal.
- **Files.** A picked file stays where it is: its security scope is opened and held for the app,
  the newest 32 at a time.

### Saving a file

Use `save_file_with`. It takes the bytes as a closure that runs on the background executor,
writes them to a file of their own in the app's `tmp`, exports a copy where the user picks
(`UIDocumentPickerViewController(forExporting:asCopy:)`), and deletes the staged file whatever
the answer:

```rust
let task = pelage::dialogs::save_file_with(
    window,
    cx,
    SaveOptions::new().name("Notes.txt"),
    move || text.into_bytes(),
);
```

On iOS the closure runs before the picker shows, since the picker exports an existing file. On
the desktop platforms it runs only after the user picks a path.

`save_file` still works: the picker moves an empty placeholder to where the user puts it and
answers its path, whose security scope stays open for the app to write. Prefer `save_file_with`.

## App services

`pelage::system` uses `UNUserNotificationCenter` for notifications and the badge,
`UIActivityViewController` for sharing, `idleTimerDisabled` to keep the screen on and the
Keychain for `SecureStore`. `notify` answers `Denied` until the user has allowed notifications,
so call `request_notification_permission` first; the badge also needs the user's badge setting.
One share sheet shows at a time. Reveal in file manager and launch at login are `Unsupported`,
and `request_attention` does nothing. See [system.md](system.md).

## Known limits

- No iPad. No multiple windows or scenes, no sidebar column, no Stage Manager sizes.
- Tabs never become a sidebar (`UITabBarController.Mode.tabSidebar` is iPad's).
- A sheet's content is one GPUI window; a page pushed inside a sheet is the app's own drawing,
  not a navigation controller of its own.
- The Intel simulator (`x86_64-apple-ios`) is not built or tested.
- Device builds compile in CI but run only when someone signs one; CI smokes the simulator.
- A memory warning in the background releases drawables and path textures, not the sprite
  atlas: `gpui_apple` has no way to empty it.
- Key repeat uses iOS's default timing; UIKit does not expose the user's setting.
- `native_scroll_bars` places nothing: iOS shows indicators only while content moves.
- iOS has no checkbox, level indicator, path control, vertical slider or date picker with
  seconds; the table says what stands in for each.
- No `UIActivityViewController` share sheet yet.
- Under VoiceOver, GPUI elements are only as complete as GPUI's AccessKit tree.

## Checking it runs

`scripts/check.sh` on a Mac with both rustup targets also builds the simulator examples and the
device library and runs clippy for the simulator. CI's `ios` job adds the docs, then boots a fresh
iPhone simulator, runs `scripts/ios/smoke.sh` for the gallery and for the tabs (plain, scrolled
partway and with the New Item sheet) and uploads the screenshots and logs as `ios-smoke`.
