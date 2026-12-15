# Linux

Linux has no way to embed GTK 4 widgets in another toolkit's window, so Pelage draws every
control with GPUI to libadwaita 1.9's spec (GNOME 50), with Breeze 6.8's deltas on KDE, and
reaches the desktop through xdg-desktop-portal. Values and sources are in
`src/platform/linux/tokens/`.

## Setup

```rust
gpui_platform::application().run(|cx| {
    pelage::tokens::init(cx);     // theme feed: portal settings into `Theme`
    pelage::install_menus(cx);    // primary menu, Ctrl+Q, Ctrl+W, F9
    cx.open_window(pelage::window_options(), |window, cx| { /* ... */ });
});
```

Wrap the window's content in `native_root(..)`. It draws the decorations, the header bar
(`.title`, `.subtitle`, `.sidebar_title`, `.header_start`, `.header_end`, Linux only), the
sidebar, sets the system font and handles Tab, Shift+Tab and Return for the default button.

The header bar is `AdwHeaderBar`: the title in bold with the subtitle under it, as
`AdwWindowTitle`, centered on the bar while the controls beside it leave room, and pushed away
from the wider side, then ellipsized, once they do not, as `GtkCenterBox` lays it out. Beside a
sidebar the bar splits: `.sidebar_title` heads the sidebar's half and the primary menu sits at its
end; the content's half has the title, the subtitle and the app's controls. The root publishes
`SidebarMetrics` with `chrome` set to the frame, the header bar and the sidebar beside the
content, so `content_size` is the room the content really has.

`pelage` depends on `gpui_linux` with `x11` and `wayland`, so an app gets both windowing
backends without naming them.

## What is native

| Area | Linux |
|---|---|
| Controls | GPUI-drawn `GtkButton`, check and radio, `AdwToggleGroup`, `GtkSwitch`, `GtkScale`, `GtkSpinButton`, `GtkEntry` (password, search, combo), `GtkTextView` with an overlay scroll indicator, `AdwInlineViewSwitcher` tabs, `button.link`, dropdown, popover menus, `GtkMenuButton` with an icon (`native_menu_button`, flat in a header bar and raised in content, its submenus `GtkPopoverMenu`'s sliding pages, whose title keeps clear of the back arrow) or a label and `pan-down` (`native_titled_menu_button`), `GtkProgressBar`, `AdwSpinner`, `GtkLevelBar`, overlay scroll bars, Nautilus path bar, `GtkCalendar` popover, color palette |
| Text | Real editing on GPUI's input handler: IME composition, clipboard and primary selection, word movement, undo, password peek. A field's `text_align` sets `GtkEntry`'s `xalign`, `font_weight` its weight, and `monospaced_digits` turns on `tnum`. `focus_ring(false)` drops the focus ring, for a large borderless entry whose caret shows the focus |
| Window | Client-side decorations with an Adwaita header bar on GNOME (`button-layout` decides the controls); server-side on KDE |
| Menus | One primary menu at the header bar's end; About last; chords bound with Ctrl for ⌘; Show Sidebar (F9) in a window with a sidebar |
| Sidebar | `AdwNavigationSplitView`-style pane: neutral selection, sections, badges, disclosure, drag to resize, rows dragged onto rows or between their siblings, file drops. A window narrower than the sidebar's minimum plus the content's (`content_min_thickness`, 360 px unless set) collapses as `AdwNavigationSplitView` does: the sidebar becomes a page, and a selection pushes the content over it with a back button (Alt+Left and the mouse's back button too). `show_content` is `show-content`: it pushes or pops from code, and a row picked on a wide window keeps the content in front once it narrows. `set_hidden` drops the sidebar and its toggle for a full-window first run, and `set_content_back` makes that back button pop the app's own page first |
| Dialogs | `pelage::dialogs`: FileChooser, OpenURI (`http`, `https`, `mailto` only), Screenshot `PickColor` |
| Alerts | `AdwAlertDialog`: a floating sheet over the dimmed window, 300 to 372 px wide (600 when the window is 360 px tall or less), responses side by side or stacked when they do not fit. Cancel reads first and the default response last, as suggested; destructive responses are red. Focus starts on the default response and stays in the dialog; Escape answers Cancel, arrows and Tab move between responses |
| Sheets | `AdwDialog`: a floating sheet over the dimmed window, or a bottom sheet across a window 450 px wide or less, opening on libadwaita's dialog and bottom sheet springs (a 150 ms crossfade under reduced motion). Its header bar holds Cancel at the start, the bold title and the suggested primary action at the end; a drag down on a bottom sheet's header closes it. Escape answers Cancel, and focus stays in the dialog. A subtitle sits under the title as `AdwWindowTitle` sets it. `push_page` slides a page in as `AdwNavigationView` inside the dialog does, on its spring, dimming the page under it; the header bar then holds the back button and the page's title, with the page's own `cancel` after the back button and its `primary` at the end, and the back button, Alt+Left and the mouse's back button pop it. A fixed `Sheet::height` gives up what a short window lacks, and the content clips to it |
| Toasts | `AdwToast` in an `AdwToastOverlay`: a 46 px pill 24 px above the bottom, at least 426 px wide with a button, always with Dismiss. The shared queue times it and pauses while hovered |
| Banners | `AdwBanner`: the title (bold, three lines at most) centered in the window colour mixed 30% with `#7d7d83` (15% in a backdrop window, content at half opacity), its button beside the title or under it once the two no longer fit, as `adw-banner.c` decides. It slides down and up over 250 ms as `GtkRevealer` does |
| Status pages | `AdwStatusPage`: a dimmed 128 px symbolic icon, the title in Title 1, the description and a suggested pill button, in an `AdwClamp` that scrolls when the view is short; `compact` is the `.compact` page (96 px icon, Title 2) |
| Split buttons | `AdwSplitButton`: the face and a 16 px arrow linked into one button, raised or suggested; the arrow opens a popover menu below it. Each half is a Tab stop, and Up or Down on the arrow opens the menu |
| Forms | `AdwPreferencesPage` of `AdwPreferencesGroup` boxed lists in an `AdwClamp` (600, easing from 400), with `.header(..)` above the groups at the clamp's width: action, switch, combo (popover with a check), entry and password entry (floating title), expander (revealer and turning arrow), button rows, and choice rows (`FormRow::choice`: `object-select-symbolic` on the chosen one, read as a radio button). Rows are 50 px plus `list > row` padding, separated by `card_shade`; Up and Down move between a list's rows, Space and Enter activate |
| Icons | Symbolic icons from the user's icon theme by freedesktop name; SF Symbol names used by the API are mapped. The controls' own glyphs (check, arrows, window controls, search, clear, more, weather-clear) are drawn in code. A mapped symbol an older theme lacks tries an older name (`flag` falls back to Adwaita 43's `emoji-flags`), then a glyph of Pelage's own (`flag`, `tag`, `mail-inbox`), so none draws blank on Debian 12. An app's own icons work before they are installed with `pelage::icons::register(name, svg, cx)`, and a registered name wins over the theme; `pelage-app` installs `[icon] symbols` into hicolor for packages |

## Desktop detection

`XDG_CURRENT_DESKTOP` is read once. A `KDE` entry selects Breeze colours, 5 px radii, Noto Sans
10, regular-weight buttons and server-side decorations. `GNOME` and anything else get Adwaita.

## Portal settings

Read once with `ReadAll`, then followed through `SettingChanged`, on the background executor.
Every value is validated on the UI thread; unknown enums and malformed values are ignored.

| Setting | xdg-desktop-portal | Without it |
|---|---|---|
| `org.freedesktop.appearance color-scheme` | any with the appearance namespace | Light |
| `accent-color` | 1.17+ | Adwaita blue, Breeze highlight on KDE |
| `contrast` | backend dependent | `org.gnome.desktop.a11y.interface high-contrast`, else off |
| `reduced-motion` | 1.21+ | `enable-animations`, else motion on |
| `org.gnome.desktop.interface` `font-name`, `text-scaling-factor`, `clock-format`, `icon-theme` | any | Adwaita Sans 11 (stand-ins: Cantarell, Inter, Noto Sans), 1.0, 24 h, Adwaita |
| `org.gnome.desktop.wm.preferences button-layout` | any | `:close` on GNOME, GPUI's default elsewhere |
| `org.kde.kdeglobals.General font` | KDE portal | Noto Sans 10 |

No portal at all: Light, Adwaita blue, no crash. An accent component outside 0..1 means "no
accent", as the portal spec says.

## Motion

Time-based, at the display's rate, nothing ticks while idle: the switch slides in 100 ms
(ease-out-cubic), focus rings ease in over 200 ms, a collapsed sidebar's pages slide on `AdwNavigationView`'s
spring (the page underneath dims) and crossfade over 150 ms under reduced motion, popovers open instantly as GTK 4's do. Alerts open on the dialog spring
(damping 0.62, stiffness 500) from 80% scale and close on it clamped; toasts rise over 300 ms
(500 ms when replacing one) and leave over 300 ms, fading and shrinking to 95%; expander rows
reveal over 250 ms and turn their arrow over 200 ms; entry row titles float over 150 ms. With reduced motion every
other transition lands at once; the spinner keeps turning, as `AdwSpinner` does. The pulsing bar and
spinner ask for frames only while on screen.

## App services

`pelage::system` reaches the desktop over the session bus. Notifications go through the
Notification portal or a notification server; there is no permission to ask for, so the answer
is `Granted` whenever one answers, and the subtitle becomes the body's first line. `share` is
`Unsupported`. The badge is a Unity `LauncherEntry` signal that the dock may show or not.
`request_attention` sets the X11 urgency hint and does nothing on Wayland. `keep_awake` asks
in the background and logs a warning when the desktop refuses. Launch at login writes an XDG
autostart entry, or asks the Background portal in Flatpak and Snap. `SecureStore` uses the
Secret Service over an encrypted session and refuses one that offers only plain sessions. See
[system.md](system.md).

## Graphics

GPUI draws through wgpu: Vulkan first, then OpenGL through EGL. Lavapipe, Mesa's software
Vulkan, is enough for CI and machines without a GPU. The oldest Mesa it is checked on is 22.3, stock Debian 12, with
lavapipe under Xvfb in a Debian 12 container.

On an X server without DRI3 (Xvfb, Xvnc, xrdp, `ssh -X`), windows use an opaque visual and the
server's decorations. Mesa's software Vulkan before 24.1 presents there at a fixed depth of 24,
which a 32-bit window rejects, so a transparent visual would leave the window black
(`crates/gpui-linux/patches/0001`). A run with `RUST_LOG=info` says which visual it took.

## Known limits

- Tested only on X11 under Xvfb with lavapipe and a fake Settings portal (CI and
  `scripts/linux/`). Not yet run on a real GNOME or KDE session, nor under Wayland.
- Wayland dialogs open unparented: GPUI does not expose an xdg-foreign handle. X11 passes the XID.
- Month and weekday names are English. The date picker's weeks start on `Theme::first_weekday`
  (the `LC_TIME` locale through glibc, else CLDR's table for the region) and its times follow
  `Theme::clock` (GNOME's `clock-format`, else the locale).
- Dragging a row shows its title beside the pointer rather than a picture of the row.
- Hover and press colours change at once rather than over libadwaita's 200 ms.
- The scale knob stays round when marks show (libadwaita turns it into a pointer).
- `MenuView` rows and macOS-only setters are ignored.
- Accessibility: roles, labels and states are set through GPUI's AccessKit tree, and a control
  in a form row takes the row's title as its label; it is only as complete as GPUI's Linux
  AccessKit bridge. GPUI has no announcement call, so a toast is a
  polite live region with the alert role, as `AdwToastWidget` is; whether a screen reader speaks
  it depends on that bridge.
- A toast's clock pauses while it is hovered, not while one of its buttons has keyboard focus.
- Entry rows report every change as typed; there is no apply button. Their subtitle is not shown,
  as `AdwEntryRow` has none.
- `AlertStyle` changes nothing: libadwaita alerts have no tone.

## Testing

`cargo test --lib` covers token maths, portal validation, the text model, slider and stepper
maths, sidebar and menu keyboard navigation. `probes/linux_click.sh` clicks and types into
`probes/linux_click.rs` under Xvfb and checks each handler fired; `scripts/linux/smoke.sh`
screenshots the gallery in light and dark (`docs/screenshots/linux-{light,dark}.png`).
