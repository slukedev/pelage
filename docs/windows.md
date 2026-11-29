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
| `native_text_field` and kin | `TextBox`, `PasswordBox`, `AutoSuggestBox`, editable `ComboBox` |
| `native_popup` | `ComboBox`; a pull-down is a `DropDownButton` with a `MenuFlyout` |
| `native_context_menu` | `MenuFlyout` at the pointer, with accelerator text |
| `native_color_well`, `native_date_picker`, `native_path_control` | a swatch `Button` opening a `ColorPicker`, `CalendarDatePicker` and `TimePicker`, `BreadcrumbBar` |
| `native_label`, `native_rule`, `native_image` | drawn by GPUI with DirectWrite, Fluent colours and Segoe Fluent Icons; an island each would cost a child window for text GPUI already draws the same |
| menus | a `MenuBar` atop the window content; chords are GPUI key bindings, `cmd` read as Ctrl; View has Show Sidebar |
| `NativeSidebar` | `NavigationView` on the left; collapsing leaves the compact icon rail |
| `window_options()` | Mica on build 22621+, opaque below; content extends into the caption and `native_root` draws the title bar (pane button, title, caption buttons with Snap Layouts); content beside the pane sits on `LayerFillColorDefault`; rounded corners |
| `dialogs` | `IFileOpenDialog` / `IFileSaveDialog` on a dedicated STA thread owned by the window |
| `Theme` | `UISettings` accent, dark mode, animations, transparency and text scale; `AccessibilitySettings` high contrast |

## Checking it runs

`scripts/windows/smoke.ps1 -Exe target/release/examples/fluent_gallery.exe` opens the gallery in
light and dark, follows a live switch between them, clicks a button, a switch, a checkbox and a
sidebar row, and checks the log that each handler fired. It reads back through UI Automation that
a slider ranged 10 to 20 follows the value the app sets, opens and closes the About window, and
closes the gallery with `WM_CLOSE`, expecting exit code 0. The `hello` example of
`crates/winui` runs and closes the same way. CI runs it on `windows-2025` with the
signed bootstrapper from the pinned Foundation NuGet and uploads the screenshots and logs as
`windows-smoke`.

![The gallery in light mode](screenshots/windows-light.png)
![The gallery in dark mode](screenshots/windows-dark.png)

An app that opens its own windows needs an application manifest (Windows 10 `supportedOS`,
PerMonitorV2, Common Controls 6); GPUI embeds one by default. Without it XAML fails fast at
startup.

## Known limits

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
