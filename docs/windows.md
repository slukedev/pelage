# Windows

Interactive controls are real WinUI 3 controls, each in its own XAML island (a child window of
GPUI's) over the GPUI window. GPUI draws everything else. Windows 10 1809 and later; Mica and
rounded corners need Windows 11.

## Shipping an app

Framework-dependent is the default:

1. Put `Microsoft.WindowsAppRuntime.Bootstrap.dll` next to the exe. It is in the
   `Microsoft.WindowsAppSDK.Foundation` 2.7.0 NuGet package, `runtimes/win-<arch>/native`.
2. Install the Windows App Runtime 2.7 with the app, from
   `https://aka.ms/windowsappsdk/2.7/latest/windowsappruntimeinstall-<x64|arm64|x86>.exe`
   (`winui::RUNTIME_INSTALLER_URL`). A packaged (MSIX) app declares the framework dependency
   instead and needs no bootstrapper.

Self-contained: build with `--features self-contained`, ship the files of
`Microsoft.WindowsAppRuntime.2.msix` next to the exe, and embed a manifest that registers their
activatable classes. Nothing has to be installed.

Without the runtime, the app still runs: each control keeps its place in the layout and draws
nothing, and the log says once what to install.

## What is native

| Shared API | Windows |
|---|---|
| `native_button` | `Button`; `.on(..)` a `ToggleButton`; `default_button` the accent style; SF Symbol names map to Segoe Fluent Icons glyphs |
| `native_checkbox`, `native_radio`, `native_switch` | `CheckBox` (three-state for mixed), `RadioButton`, `ToggleSwitch` without On/Off text |
| `native_segmented` | `SelectorBar` |
| `native_slider`, `native_stepper` | `Slider` with ticks and snapping, `NumberBox` with inline spin buttons |
| `native_progress`, `native_spinner`, `native_level` | `ProgressBar`, `ProgressRing`, `RatingControl` or a paused/error `ProgressBar` |
| `native_text_field` and kin | `TextBox`, `PasswordBox`, `AutoSuggestBox`, editable `ComboBox`. `font_weight` sets `FontWeight` on each; `text_align` sets a `TextBox`'s `TextAlignment` (the others have none) |
| `native_text_view`, `native_tabs`, `native_link` | `TextBox` with `AcceptsReturn` and wrapping, `SelectorBar`, `HyperlinkButton` |
| `native_popup` | `ComboBox`; a pull-down is a `DropDownButton` with a `MenuFlyout`, `native_menu_button` one with a `FontIcon` for its face and `native_titled_menu_button` one with its title; a submenu is a `MenuFlyoutSubItem` |
| `native_context_menu` | `MenuFlyout` at the pointer, with accelerator text |
| `native_color_well`, `native_date_picker`, `native_path_control` | a swatch `Button` opening a `ColorPicker`, `CalendarDatePicker` and `TimePicker`, `BreadcrumbBar` |
| `native_label`, `native_rule`, `native_image` | drawn by GPUI with DirectWrite, Fluent colours and Segoe Fluent Icons; an island each would cost a child window for text GPUI already draws the same |
| menus | a `MenuBar` atop the window content; chords are GPUI key bindings, `cmd` read as Ctrl; View has Show Sidebar |
| `NativeSidebar` | `NavigationView` on the left; collapsing leaves the compact icon rail. `set_hidden` hides the pane, rail and all; `show_content` and the content back do nothing, since the pane sits beside the content |
| `window_options()` | Mica on build 22621+, opaque below; content extends into the caption and `native_root` draws the title bar (pane button, title, caption buttons with Snap Layouts); content beside the pane sits on `LayerFillColorDefault`; rounded corners |
| `dialogs` | `IFileOpenDialog` / `IFileSaveDialog` on a dedicated STA thread owned by the window |
| `present_alert` | `ContentDialog` on an overlay island over the content, with WinUI 3's style and its smoke layer; the title bar dims to match, caption buttons left live. Escape answers Cancel, Return the default button |
| `present_sheet` | `ContentDialog` drawn by GPUI, since XAML cannot host GPUI's content: centered over the 30% smoke, 320 to 548 px wide and at most 756 px tall, the title in the Subtitle style, then the content on the layer, then a command area with the primary action (the accent `Button`) and Cancel at equal widths. It opens in 250 ms and closes in 167 ms, Fluent's timing. The page's islands under the dialog are hidden and the rest dim with the smoke; Escape answers Cancel and Enter the primary action. `push_page` slides a page in as a `Frame` navigates, with a back arrow beside the page's title; Alt+Left and the Browser Back key pop it, and the primary action belongs to the root page unless the page has its own (`SheetPage::primary`, `cancel`) |
| `show_toast` | `InfoBar` floating bottom center on a flyout's fill, with its action and close buttons; it raises its own UIA notification |
| `native_banner` | An inline `InfoBar` in the severity's colours and icon, its button as the action button (`AccentButtonStyle` when suggested), measured at the width it was last laid out in, since its button moves under the title when both do not fit. It has no close button; the app hides it |
| `native_status_page` | WinUI has none: Fluent's empty state drawn by GPUI, a 48 px Segoe Fluent Icons glyph over the title in the Subtitle style, the description in secondary text, and an accent `Button` |
| `native_split_button` | `SplitButton` with a `MenuFlyout` of the entries. Fluent has no accent split button, so `suggested` is ignored |
| `native_form` | Settings cards and expanders, as the Community Toolkit's `SettingsCard` and `SettingsExpander`, drawn by GPUI around WinUI controls. A card that leads somewhere is a Tab stop between the islands around it, clicked by Space or Enter, with Fluent's two-stroke focus visual under keyboard focus only. A choice row (`FormRow::choice`) shows the Segoe Fluent checkmark when chosen in place of the chevron |
| `accessible_label` | `AutomationProperties.Name`; a form row's title names its control |
| `Theme` | `UISettings` accent, dark mode, animations, transparency and text scale; `AccessibilitySettings` high contrast |

## Checking it runs

`scripts/windows/gallery.ps1 -Exe target/release/examples/gallery.exe` opens every gallery page
in light and dark and screenshots it, clicks a switch, a checkbox and a button row, Tabs from
GPUI's content through the pane, the menu bar, islands and cards until Enter opens an expander
and Space presses a button row, and opens an alert and a toast, checking the log each time.
`scripts/windows/smoke.ps1 -Exe target/release/examples/fluent_gallery.exe` follows a live
theme switch, reads a slider back through UI Automation, answers alerts by click and by Escape,
opens and closes a second window and closes the gallery with `WM_CLOSE`, expecting exit code 0.
CI runs both on `windows-2025` with the signed bootstrapper from the pinned Foundation NuGet and
uploads screenshots and logs as `windows-smoke`.

![The gallery in light mode](screenshots/windows-light.png)
![The gallery in dark mode](screenshots/windows-dark.png)

An app that opens its own windows needs an application manifest (Windows 10 `supportedOS`,
PerMonitorV2, Common Controls 6); GPUI embeds one by default. Without it XAML fails fast at
startup.

## App services

`pelage::system` posts notifications through the Windows App SDK's `AppNotificationManager`,
so they need the runtime above; an unpackaged app is registered with Windows the first time it
posts, and an elevated process gets none. All notifications share one toast group, so `thread`
has no effect; a click brings the app's front window forward. Under MSIX the package declares a
toast activator, which `pelage-app` generates. The badge is a taskbar overlay icon. `share` answers `Cancelled` for a dismissed
sheet only on Windows 10 2004 and later, and `Unavailable` when Windows never asks for the
content or the window closes. Launch at login is the `Run` key, or the package's
startup task under MSIX; one the user turned off in Task Manager reads `RequiresApproval`.
`SecureStore` uses Credential Manager and splits secrets over 2,560 bytes across several
credentials. See [system.md](system.md).

## Known limits

- Mica is unverified: the CI runner renders in software, where DWM draws no backdrop; the
  screenshots show the opaque fallback.
- GPUI can log `RefCell already borrowed` when a window is removed: Windows reports focus and
  activation changes at once while GPUI is still in the update that removed it, and GPUI drops
  those events. It is harmless. The islands of a removed window close a turn later to keep it
  from happening; no app change is needed.
- A card scrolled out of view still takes Tab focus without scrolling into view.
- Each hosted control is a child window: dozens are fine, thousands are not. Lists of rows
  belong in GPUI.
- `Layer::Below` cannot go under GPUI's content on Windows; it stacks below other islands.
- Radios in separate islands do not move between each other with the arrow keys; the app
  already holds their selection.
- A default button is styled but Return does not press it; Windows has no window-wide default.
- `TimePicker` has no seconds; `DateElements::TimeSeconds` shows minutes.
- Option-key alternates, AppKit selector rows and view rows in menus are left out.
- Labels drawn by GPUI use Fluent's palette in high contrast too, not the system's contrast
  colours.
- Scroll bars are GPUI's; `native_scroll_bars` reserves its area and draws nothing.
- The sidebar has no drag reordering, file drops or eject buttons; an inspector is GPUI's to
  draw in the space `SidebarMetrics::right` reserves.
