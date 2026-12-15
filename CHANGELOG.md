# Changelog

Notable changes to Pelage. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). No version is released yet; this log starts after macOS, iOS, Windows and Linux were merged, and the git history has everything before it.

## [Unreleased]

### Added

- Android 12 (API 31) and later: GPUI on Vulkan with a GL fallback, interactive controls as Material 3 Expressive composables in the `android/pelage` Kotlin library, navigation with predictive back, the theme and accessibility tree mirrored into Compose ([#1](https://github.com/slukedev/pelage/pull/1)).
- `pelage::system` on every platform: notifications and their permission, the app badge, sharing, revealing a file, launch at login, keep awake, request attention, secure storage, app folders, and app and system info ([#2](https://github.com/slukedev/pelage/pull/2)).
- `pelage-app`, which reads `NativeApp.toml` and writes each platform's icons and packaging files ([#2](https://github.com/slukedev/pelage/pull/2)).
- The `app_services` example, a settings window for `pelage::system`.
- `pelage::system::open_url` and `open_url_allowing` open a link without a window, with the same scheme rules as sharing.
- `register_url_schemes` registers the app's link schemes for an unpackaged build: the registry on Windows, a hidden desktop entry and `mimeapps.list` on Linux. Universal links reach `on_activation` on macOS and iOS (`gpui_macos` patch 0010, `gpui_ios`), and `pelage-app` writes `[urls] links` as associated domains entitlements and Android App Links with `autoVerify`.
- `app_phase` and `observe_app_phase` report whether the app is active, inactive or in the background; `observe_network` calls back when the network changes. Android now reports the network state.
- `register_background_refresh`, `schedule_background_refresh` and `cancel_background_refresh`: `BGAppRefreshTask` on iOS, `NSBackgroundActivityScheduler` on macOS, WorkManager on Android. `pelage-app`'s `[background] refresh` declares the iOS task. `Capability::Lifecycle` and `Capability::BackgroundRefresh` say where they work.
- `SystemError::Locked` for a keychain, keyring or Android credential storage that opens only once the user unlocks it, and `SecureStore::for_app_variant` for a second store beside the app's own (production and development, say).
- CI: clippy on macOS, the packaging crate's tests on macOS and Windows, a macOS gallery smoke with light and dark screenshots, actionlint and zizmor for the workflows, and a check that every git dependency is pinned to a commit.
- A release workflow: a version tag runs CI, builds `pelage-app` for Linux, macOS and Windows, and drafts a GitHub release with SHA-256 sums and build provenance.
- Dependabot for GitHub Actions, Cargo and Gradle, weekly and grouped.
- `NativeNavigation`, `native_pages` and `native_page`: tabs with their own stacks of pages and a bar per page. iOS realizes them as a `UITabBarController` of `UINavigationController`s with a search tab, a bottom accessory, bar buttons, menus and a prominent primary action; elsewhere the tabs are the sidebar. The `tabs` example shows them, smoked on macOS and the iOS simulator.
- `present_sheet` and `dismiss_sheet`: a GPUI view as a page sheet with detents on iOS and a window sheet on macOS. `gpui_ios` presents `Dialog` windows instead of making them the scene's root.
- CI smokes the `tabs` sheet on Linux (wide and as a bottom sheet) and Windows (`scripts/windows/sheet.ps1`), and Android's `NG_SMOKE_PAGE=sheet`. `scripts/linux/shot.sh` takes `SHOT_WINDOW_SIZE` to resize the window before its shot.
- Swipe actions on iOS form rows: `FormRow::leading_swipe`, `trailing_swipe` and `swipe_action`.
- `NativeForm::scroll_to`: a form that opens partway down (iOS only).
- Android: `NativeNavigation` as Material 3 Expressive's navigation bar and navigation rail, pages pushed and popped with Material's shared axis motion and a predictive back preview, and each `native_page` bar as top app bar actions, a floating action button or FAB menu, a floating toolbar (`NativePage::toolbar`) and a search bar with its search view (`NativePage::search`, `page_search`). `present_sheet` is a modal bottom sheet dragged between its detents, and form rows take swipe actions. The `sections` example shows them.
- `pelage::icons::register`: an app's own symbolic icons by name, drawn on Linux without installing them; a registered name wins over the icon theme. `pelage-app` installs `[icon] symbols` (`<name>-symbolic.svg`) into hicolor's `symbolic/apps`.
- `Theme::clock` (`ClockFormat`) and `Theme::first_weekday` (`Weekday`), followed live: the locale and the user's own settings on macOS and iOS, the user locale on Windows, GNOME's `clock-format` with the locale behind it on Linux, and `DateFormat.is24HourFormat` and the regional first day on Android. `pelage::system::time_conventions` and `observe_time_conventions` answer and follow them. The Linux date picker starts its weeks there.
- `pelage::window_state`: `restore`, `save` and `remember` keep a window's size, position, display and maximized or full screen state between launches, clamped to the displays there are now.
- Reduce Motion as a crossfade: `Animation::new` and `Animated` land at once and fade over `CROSSFADE` (150 ms) while the system asks for reduced motion, following the setting live; `Animation::jump_when_reduced` keeps the old jump, `Animation::crossfade`, `animate_frame` and `Animated::crossfade` give the fade.

- `SidebarMetrics::content_size` and `SidebarMetrics::chrome`: the room the app's content really has. Linux publishes the window frame, the header bar and the sidebar beside the content as `chrome`, and Windows its title and menu bars, so layouts that switch at a width do so at the right one.
- Linux: a window too narrow for the sidebar and the content collapses as `AdwNavigationSplitView` does. The sidebar becomes a page of its own, and a selection pushes the content over it on `AdwNavigationView`'s spring, with a back button, Alt+Left and the mouse's back button. `content_min_thickness` sets the content's narrowest width (360 px unless set).
- `SidebarItem::draggable` and `NativeSidebar::on_drop_row`: a row dragged onto a row that accepts drops, on macOS (with `SidebarOptions::draggable_rows`) and Linux. Linux rows also reorder within their parent (`on_reorder`) and take file drops (`on_drop_paths`).
- `NativeRoot::sidebar_title` heads the Linux sidebar's own header bar.
- `NativeForm::header`: content above the first section at the form's own width, so it lines up with the rows under it.
- `native_menu_button(id, symbol)`: a button showing only a symbol that opens a menu, as each platform draws one (`NSPopUpButton` pulling down with an image, `UIButton` showing its menu, `GtkMenuButton`, `DropDownButton`, Material's `IconButton` and `DropdownMenu`). A pull-down `native_popup` whose entry 0 is a symbol without a title draws the same face.
- `NativeButton::leading_symbol`: a symbol before a title that stays drawn, as `AdwButtonContent` on Linux, an icon and label on Windows, `ImageLeading` on macOS, the configuration's leading image on iOS and a leading icon on Android.
- `NativeTextField::text_align`, `font_weight`, `font_design` and `monospaced_digits`, for an amount typed large and centered. `FontDesign::Rounded` is SF Pro Rounded on macOS and iOS; the other platforms have no rounded system face and keep theirs. Windows aligns only a plain field's text, and Segoe UI's digits are already of one width.
- Navigation inside sheets: `SheetHandle::push_page` with `sheet_page(title).subtitle(..)`, `pop_page`, `pop_to_root` and `depth`. A pushed page shows its title and a back button in the sheet's bar: a `UINavigationController` push on iOS, and elsewhere the sheet's own stack with the platform's motion (`AdwNavigationView`'s slide in an `AdwDialog`, a Frame's slide in a `ContentDialog`, Material's shared axis with predictive back in the bottom sheet, a slide on macOS), a crossfade under Reduce Motion. Alt+Left, Command-[, Android's back gesture and iOS's edge swipe pop it.
- Sheets after they open: `Sheet::subtitle` and `SheetHandle::set_subtitle`, `set_primary` for the primary button's label, and `Sheet::done` and `set_cancel(label, done, ..)` for a cancel button that reads Done and closes without asking. `SheetHandle::metrics()` (`SheetMetrics`) is the content's width and the room it has inside the sheet. A macOS sheet without a primary action centers its title.
- `NativeSidebar::show_content`, `is_showing_content`, `set_hidden`, `is_hidden`, `set_content_back` and `on_content_back`: show the content page from code where the sidebar collapses (Linux, iPhone, Android), keep it in front when a window narrows after a row is picked, hide the sidebar for a full-window first run, and let the root's back button pop the app's own pages first.
- `native_menu_button` takes submenus on every platform (an `NSMenu` submenu, a child `UIMenu`, a `GtkPopoverMenu` page, a `MenuFlyoutSubItem`, a submenu in place on Android); `on_select` reports depth-first indices as `NativeContextMenu` does.
- `SecureStore` is `Send + Sync`, with `save_blocking`, `load_blocking` and `delete_blocking` for code on a thread of its own, such as a sync engine.
- `SystemInfo::device_name`: the name the user gave the device (the computer name on macOS and Windows, `PRETTY_HOSTNAME` on Linux, `UIDevice.name` on iOS, the device name setting on Android), or `None`.
- `native_titled_menu_button(id, title)`: a button with its title that opens a menu ("Tomorrow ▾"), as `NSPopUpButton` pulling down, a `UIButton` with the pop-up indicator, a `DropDownButton`, a `GtkMenuButton` with a label and Material's `OutlinedButton`.
- `FormRow::choice(chosen, on_choose)`: a row of a pick list with the platform's checkmark on the chosen one and no chevron. The `tabs` example's Repeat page uses it, and its sheet has a Due titled menu button.
- `SheetPage::cancel`, `done`, `primary` and `primary_enabled`, with `SheetHandle::set_page_primary_enabled`: a pushed page keeps its own Close and action, as each step of a flow does.
- `Sheet::done_trailing`: iOS's Done on the bar's trailing side, as Settings puts it.
- `NativeTextField::focus_ring(false)`: no Adwaita focus ring around a large borderless entry.
- CI screenshots a page pushed in the `tabs` sheet (`NG_TABS_SHEET_PAGE=1`) on macOS, iOS, Windows and Linux and in Android's sheet smoke (`NG_SMOKE_SHEET=page`), and on Linux a header bar menu button's submenu and a collapsed sidebar shown on its content page (`linux_showcase` with `SHOWCASE_SHOW_CONTENT`). `scripts/linux/shot.sh` takes `SHOT_CLICKS`.
- `SheetHandle::replace_top_page` changes the top pushed page's bar in place, `SheetPage::done_trailing` puts a page's Done on iOS's trailing side as `Sheet::done_trailing` does the root's, and `SheetPage::can_pop(false)` takes a page's back button and back key away, so a flow's last step can turn into its result. The `tabs` example shows it with `NG_TABS_SHEET_PAGE=closed`.

### Changed

- `present_sheet` is a form sheet on every platform. Its builder gets a `SheetHandle`, which sets the title, enables the primary button, marks edits and closes the sheet; `Sheet` takes `title`, `cancel`, `primary`, `primary_enabled`, `width`, `height` and `on_dismiss`, and `Detent::Fit` rests at the content's height. `dialog()` presents a long form full height. macOS sizes the sheet to its content with the title on the margin and the buttons along the bottom; iOS adds a navigation bar with Cancel and the primary action, keeps the content above the keyboard and blocks a swipe down while there are edits; Windows draws a `ContentDialog`; Linux an adaptive `AdwDialog`, floating or a bottom sheet; Android adds a header and a full-screen dialog. `SheetError::Unsupported` is gone.
- Linux: `native_root`'s `.title` is always the content's title, with `.subtitle` under it as `AdwWindowTitle` draws them; with a sidebar it no longer moves to the sidebar's bar, which takes `.sidebar_title`. The overlay sidebar below 400 px is gone, replaced by the collapsed navigation above.

- macOS: the AppKit window sheet is `present_appkit_sheet`, so `present_sheet` is the cross-platform one.
- Linux: pop-ups and menu buttons in a header bar draw flat, as Adwaita draws its header bar buttons; in content they stay raised.
- An iOS sheet always sits in a `UINavigationController`, its bar hidden when the sheet has no title or buttons.
- `rust-toolchain.toml` pins Rust 1.97, and every crate declares `rust-version = "1.97"`.
- Linux desktop entries the library writes leave a plain executable path unquoted in `Exec`, since `xdg-open`'s own launcher does not unquote.

### Fixed

- Linux: a page pushed in a sheet shows back alone at the start, as `AdwNavigationView` does, with its Close at the end of the header bar (a close button, or Done with `SheetPage::done`) instead of beside the back button.
- `FormRow::subtitle` with blank text is no subtitle, so the row keeps one centered line at its standard height instead of an empty second line.
- Linux: a submenu's title keeps clear of its back arrow, as `GtkPopoverMenu` lays it out.
- Linux: content under a fixed `Sheet::height` gets that height, shrunk to fit a shorter window, and clips to it.
- iOS: a page's `native_form` runs under its bar and the tab bar and scrolls its rows under them, folding the large title, as a UIKit page's list does, with the bars' scroll edge effect over the rows. `NativeForm::scroll_to` lands once UIKit has sized the rows, so none is drawn squashed.
- iOS: a tab's page content starts below its bar and large title and ends above the tab bar, even when UIKit lays the bar out after GPUI's last frame. The tabs smoke captures the page alone and with the sheet, and the iOS smoke waits for a drawn, settled screen and fails on a blank one.
- Linux: a header bar's title no longer runs under the controls beside it. It stays centered while there is room, moves away from the wider side when there is not, and ellipsizes last, as `GtkCenterBox` does.
- Linux: `native_context_menu` takes its child's size instead of filling its parent, as on the other platforms, so a row keeps its height in a list.
- Android: a render thread panic aborts instead of freezing the window, the startup renderer never touches a destroyed surface, and a swapchain that keeps refusing frames is redrawn only four times.
- Android: a frame painted before an edit's handler runs no longer undoes the edit, and hidden controls stay composed, so a scroll never rebuilds them.
- An inverted stepper, level or slider range no longer crashes a TalkBack adjust.
- Windows: notifications are withdrawn by tag and group, and a share Windows never asks for still settles.
- Linux: notification posts and secure storage calls run one at a time, and reveal goes through the portal with an `O_PATH` handle.
- `NativeApp.toml`'s `[app] long_description`: paragraphs for AppStream's `<description>`, apart from the one-line `description` its summary and the desktop entry use.
- `pelage-app` follows `version.workspace = true` to the workspace's `[workspace.package] version`, and takes `--version` for an app whose version lives elsewhere.
- Linux: `flag`, `tag` and `tray` symbols draw on icon themes that lack them, such as Adwaita 43 on Debian 12: an older theme name first, then a glyph of Pelage's own. `view-more` and `weather-clear` are drawn in code, so they show without any theme. A test checks every mapped symbol against Adwaita 43's names.
- Linux: windows draw on an X server without DRI3 (Xvfb, Xvnc, xrdp, `ssh -X`) with Mesa's software Vulkan before 24.1, as on stock Debian 12, instead of staying black. GPUI's `gpui_linux` is now vendored in `crates/gpui-linux`, whose patch 0001 takes an opaque visual there; apps add `gpui_linux` to their `[patch]` list. The `linux_showcase` example logs at `RUST_LOG`'s level.

### Security

- Shared links are parsed in core and refused for the `file`, `content`, `intent`, `android-app`, `javascript`, `data` and `vbscript` schemes on every platform.
- Large Windows secrets are written in random chunk generations with a SHA-256 check under a cross-process lock.
- `pelage-app` keeps every output directory inside its root and accepts only `#fragment` references in a Linux SVG icon.
- Android release builds log where a panic happened, never its message, and Gradle verifies every artifact against a SHA-256 sum.
- `serde_json` moves to 1.0.157, past RUSTSEC-2026-0649, RUSTSEC-2026-0650 and RUSTSEC-2026-0659.
- `cargo deny` allows git sources only from zed and the forks zed's pinned revision uses, and allows one `gpui` version.

[Unreleased]: https://github.com/slukedev/pelage/commits/main
