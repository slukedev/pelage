//! libadwaita 1.9.4 and GTK 4.22.5.

use super::*;

/// Standalone ("text on neutral bg") color from a *-bg-color:
/// light: oklab(from bg min(l, 0.5) a b); dark: oklab(from bg max(l, 0.85) a b),
/// then each sRGB channel clamped to 0..1 (adw_rgba_to_standalone,
/// src/adw-accent-color.c:130-157).
pub fn standalone(bg: Rgba, dark: bool) -> Rgba {
    let c = split(bg);
    let (mut l, a, b) = srgb_to_oklab(c[0], c[1], c[2]);
    l = if dark { l.max(0.85) } else { l.min(0.5) };
    let (r, g, bb) = oklab_to_srgb(l, a, b);
    join([r, g, bb, c[3]])
}

/// GNOME palette (src/stylesheet/_palette.scss).
pub mod palette {
    use super::super::rgb;
    use super::Rgba;
    pub const BLUE: [Rgba; 5] = [
        rgb(0x99c1f1),
        rgb(0x62a0ea),
        rgb(0x3584e4),
        rgb(0x1c71d8),
        rgb(0x1a5fb4),
    ];
    pub const GREEN: [Rgba; 5] = [
        rgb(0x8ff0a4),
        rgb(0x57e389),
        rgb(0x33d17a),
        rgb(0x2ec27e),
        rgb(0x26a269),
    ];
    pub const YELLOW: [Rgba; 5] = [
        rgb(0xf9f06b),
        rgb(0xf8e45c),
        rgb(0xf6d32d),
        rgb(0xf5c211),
        rgb(0xe5a50a),
    ];
    pub const ORANGE: [Rgba; 5] = [
        rgb(0xffbe6f),
        rgb(0xffa348),
        rgb(0xff7800),
        rgb(0xe66100),
        rgb(0xc64600),
    ];
    pub const RED: [Rgba; 5] = [
        rgb(0xf66151),
        rgb(0xed333b),
        rgb(0xe01b24),
        rgb(0xc01c28),
        rgb(0xa51d2d),
    ];
    pub const PURPLE: [Rgba; 5] = [
        rgb(0xdc8add),
        rgb(0xc061cb),
        rgb(0x9141ac),
        rgb(0x813d9c),
        rgb(0x613583),
    ];
    pub const BROWN: [Rgba; 5] = [
        rgb(0xcdab8f),
        rgb(0xb5835a),
        rgb(0x986a44),
        rgb(0x865e3c),
        rgb(0x63452c),
    ];
    pub const LIGHT: [Rgba; 5] = [
        rgb(0xffffff),
        rgb(0xf6f5f4),
        rgb(0xdeddda),
        rgb(0xc0bfbc),
        rgb(0x9a9996),
    ];
    pub const DARK: [Rgba; 5] = [
        rgb(0x77767b),
        rgb(0x5e5c64),
        rgb(0x3d3846),
        rgb(0x241f31),
        rgb(0x000000),
    ];
}

/// System accent colors (src/adw-accent-color.c:52-79). fg is always white
/// (src/adw-style-manager.c:174). Standalone values are the gamut-mapped
/// results listed in doc/css-variables.md:132-230.
pub mod accent {
    use super::super::rgb;
    use super::Rgba;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Accent {
        pub name: &'static str,
        pub bg: Rgba,
        pub fg: Rgba,
        pub standalone_light: Rgba,
        pub standalone_dark: Rgba,
    }

    const fn a(name: &'static str, bg: u32, sl: u32, sd: u32) -> Accent {
        Accent {
            name,
            bg: rgb(bg),
            fg: rgb(0xffffff),
            standalone_light: rgb(sl),
            standalone_dark: rgb(sd),
        }
    }

    pub const BLUE: Accent = a("blue", 0x3584e4, 0x0461be, 0x81d0ff);
    pub const TEAL: Accent = a("teal", 0x2190a4, 0x007184, 0x7bdff4);
    pub const GREEN: Accent = a("green", 0x3a944a, 0x15772e, 0x8de698);
    pub const YELLOW: Accent = a("yellow", 0xc88800, 0x905300, 0xffc057);
    pub const ORANGE: Accent = a("orange", 0xed5b00, 0xb62200, 0xff9c5b);
    pub const RED: Accent = a("red", 0xe62d42, 0xc00023, 0xff888c);
    pub const PINK: Accent = a("pink", 0xd56199, 0xa2326c, 0xffa0d8);
    pub const PURPLE: Accent = a("purple", 0x9141ac, 0x8939a4, 0xfba7ff);
    pub const SLATE: Accent = a("slate", 0x6f8396, 0x526678, 0xbbd1e5);
    /// Default when no system preference is available.
    pub const DEFAULT: Accent = BLUE;
    /// Order matches the AdwAccentColor enum and the
    /// org.gnome.desktop.interface accent-color / portal `accent-color`.
    pub const ALL: [Accent; 9] = [BLUE, TEAL, GREEN, YELLOW, ORANGE, RED, PINK, PURPLE, SLATE];
}

/// One color scheme. "standalone" fields are precomputed for the default
/// palette; recompute with `standalone()` for custom bg colors.
#[derive(Clone, Copy, Debug)]
pub struct Scheme {
    pub window_bg: Rgba,
    pub window_fg: Rgba,
    pub view_bg: Rgba,
    pub view_fg: Rgba,
    pub headerbar_bg: Rgba,
    pub headerbar_fg: Rgba,
    /// Used through `color-mix(headerbar_border 15%)` (50% in HC).
    pub headerbar_border: Rgba,
    pub headerbar_backdrop: Rgba,
    pub headerbar_shade: Rgba,
    pub headerbar_darker_shade: Rgba,
    pub sidebar_bg: Rgba,
    pub sidebar_fg: Rgba,
    pub sidebar_backdrop: Rgba,
    pub sidebar_shade: Rgba,
    pub sidebar_border: Rgba,
    pub secondary_sidebar_bg: Rgba,
    pub secondary_sidebar_fg: Rgba,
    pub secondary_sidebar_backdrop: Rgba,
    pub secondary_sidebar_shade: Rgba,
    pub secondary_sidebar_border: Rgba,
    pub card_bg: Rgba,
    pub card_fg: Rgba,
    pub card_shade: Rgba,
    pub dialog_bg: Rgba,
    pub dialog_fg: Rgba,
    pub popover_bg: Rgba,
    pub popover_fg: Rgba,
    pub popover_shade: Rgba,
    pub thumbnail_bg: Rgba,
    pub thumbnail_fg: Rgba,
    pub shade: Rgba,
    pub scrollbar_outline: Rgba,
    pub active_toggle_bg: Rgba,
    pub active_toggle_fg: Rgba,
    pub overview_bg: Rgba,
    pub overview_fg: Rgba,
    pub destructive_bg: Rgba,
    pub destructive_fg: Rgba,
    pub destructive_standalone: Rgba,
    pub success_bg: Rgba,
    pub success_fg: Rgba,
    pub success_standalone: Rgba,
    pub warning_bg: Rgba,
    pub warning_fg: Rgba,
    pub warning_standalone: Rgba,
    pub error_bg: Rgba,
    pub error_fg: Rgba,
    pub error_standalone: Rgba,
    /// Oklab L clamp for standalone colors: light = min(l, 0.5),
    /// dark = max(l, 0.85).
    pub standalone_l_limit: f32,
    pub is_dark: bool,
}

/// Light scheme (src/stylesheet/_colors.scss:11-80, 238-243).
pub mod light {
    use super::super::{rgb, rgba_pct};
    use super::Scheme;
    const FG: u32 = rgba_pct(0, 0, 6, 80.0);
    pub const SCHEME: Scheme = Scheme {
        window_bg: rgb(0xfafafb),
        window_fg: FG,
        view_bg: rgb(0xffffff),
        view_fg: FG,
        headerbar_bg: rgb(0xffffff),
        headerbar_fg: FG,
        headerbar_border: FG,
        headerbar_backdrop: rgb(0xfafafb),
        headerbar_shade: rgba_pct(0, 0, 6, 12.0),
        headerbar_darker_shade: rgba_pct(0, 0, 6, 12.0),
        sidebar_bg: rgb(0xebebed),
        sidebar_fg: FG,
        sidebar_backdrop: rgb(0xf2f2f4),
        sidebar_shade: rgba_pct(0, 0, 6, 7.0),
        sidebar_border: rgba_pct(0, 0, 6, 7.0),
        secondary_sidebar_bg: rgb(0xf3f3f5),
        secondary_sidebar_fg: FG,
        secondary_sidebar_backdrop: rgb(0xf6f6fa),
        secondary_sidebar_shade: rgba_pct(0, 0, 6, 7.0),
        secondary_sidebar_border: rgba_pct(0, 0, 6, 7.0),
        card_bg: rgb(0xffffff),
        card_fg: FG,
        card_shade: rgba_pct(0, 0, 6, 7.0),
        dialog_bg: rgb(0xfafafb),
        dialog_fg: FG,
        popover_bg: rgb(0xffffff),
        popover_fg: FG,
        popover_shade: rgba_pct(0, 0, 6, 7.0),
        thumbnail_bg: rgb(0xffffff),
        thumbnail_fg: FG,
        shade: rgba_pct(0, 0, 6, 7.0),
        scrollbar_outline: rgb(0xffffff),
        active_toggle_bg: rgb(0xffffff),
        active_toggle_fg: FG,
        overview_bg: rgb(0xf3f3f5),
        overview_fg: FG,
        destructive_bg: rgb(0xe01b24), // red_3
        destructive_fg: rgb(0xffffff),
        destructive_standalone: rgb(0xc30000),
        success_bg: rgb(0x2ec27e), // green_4
        success_fg: rgb(0xffffff),
        success_standalone: rgb(0x007c3d),
        warning_bg: rgb(0xe5a50a), // yellow_5
        warning_fg: rgba_pct(0, 0, 0, 80.0),
        warning_standalone: rgb(0x905400),
        error_bg: rgb(0xe01b24), // red_3
        error_fg: rgb(0xffffff),
        error_standalone: rgb(0xc30000),
        standalone_l_limit: 0.5,
        is_dark: false,
    };
}

/// Dark scheme (src/stylesheet/_colors.scss:82-143, 245-253).
pub mod dark {
    use super::super::{rgb, rgba_pct};
    use super::Scheme;
    const W: u32 = 0xffffffff;
    pub const SCHEME: Scheme = Scheme {
        window_bg: rgb(0x222226),
        window_fg: W,
        view_bg: rgb(0x1d1d20),
        view_fg: W,
        headerbar_bg: rgb(0x2e2e32),
        headerbar_fg: W,
        headerbar_border: W,
        headerbar_backdrop: rgb(0x222226), // = @window_bg_color
        headerbar_shade: rgba_pct(0, 0, 6, 36.0),
        headerbar_darker_shade: rgba_pct(0, 0, 12, 90.0),
        sidebar_bg: rgb(0x2e2e32),
        sidebar_fg: W,
        sidebar_backdrop: rgb(0x28282c),
        sidebar_shade: rgba_pct(0, 0, 6, 25.0),
        sidebar_border: rgba_pct(0, 0, 6, 36.0),
        secondary_sidebar_bg: rgb(0x28282c),
        secondary_sidebar_fg: W,
        secondary_sidebar_backdrop: rgb(0x252529),
        secondary_sidebar_shade: rgba_pct(0, 0, 6, 25.0),
        secondary_sidebar_border: rgba_pct(0, 0, 6, 36.0),
        card_bg: rgba_pct(255, 255, 255, 8.0),
        card_fg: W,
        card_shade: rgba_pct(0, 0, 6, 36.0),
        dialog_bg: rgb(0x36363a),
        dialog_fg: W,
        popover_bg: rgb(0x36363a),
        popover_fg: W,
        popover_shade: rgba_pct(0, 0, 6, 25.0),
        thumbnail_bg: rgb(0x39393d),
        thumbnail_fg: W,
        shade: rgba_pct(0, 0, 6, 25.0),
        scrollbar_outline: rgba_pct(0, 0, 12, 95.0),
        active_toggle_bg: rgba_pct(255, 255, 255, 20.0),
        active_toggle_fg: W,
        overview_bg: rgb(0x28282c),
        overview_fg: W,
        destructive_bg: rgb(0xc01c28), // red_4
        destructive_fg: W,
        destructive_standalone: rgb(0xff938c),
        success_bg: rgb(0x26a269), // green_5
        success_fg: W,
        success_standalone: rgb(0x78e9ab),
        warning_bg: rgb(0xcd9309),
        warning_fg: rgba_pct(0, 0, 0, 80.0),
        warning_standalone: rgb(0xffc252),
        error_bg: rgb(0xc01c28), // red_4
        error_fg: W,
        error_standalone: rgb(0xff938c),
        standalone_l_limit: 0.85,
        is_dark: true,
    };
}

/// Opacities and currentColor overlay fractions shared by light and dark
/// (src/stylesheet/_colors.scss:257-321, widgets/_buttons.scss:1-15).
pub mod mix {
    /// --border-opacity: borders are currentColor at this alpha.
    pub const BORDER: f32 = 0.15;
    /// Focus ring = accent_color (standalone) at this alpha.
    pub const FOCUS_RING: f32 = 0.50;
    /// --dim-opacity (.dimmed labels, subtitles, placeholders).
    pub const DIM: f32 = 0.55;
    /// --disabled-opacity (whole widget opacity filter).
    pub const DISABLED: f32 = 0.50;
    /// Flat buttons/labels in toolbars when disabled and not checked.
    pub const STRONG_DISABLED: f32 = 0.30;
    /// $dimmer_opacity (menu arrows, caps-lock icon, menu radio border).
    pub const DIMMER: f32 = 0.30;

    // Raised ("normal") buttons, entries bg, toggle-group bg.
    pub const BUTTON: f32 = 0.10;
    pub const BUTTON_HOVER: f32 = 0.15;
    pub const BUTTON_ACTIVE: f32 = 0.30;
    pub const BUTTON_CHECKED: f32 = 0.30;
    pub const BUTTON_CHECKED_HOVER: f32 = 0.35;
    pub const BUTTON_CHECKED_ACTIVE: f32 = 0.40;

    // .destructive-action (currentColor = destructive standalone color).
    pub const DESTRUCTIVE: f32 = 0.15;
    pub const DESTRUCTIVE_HOVER: f32 = 0.20;
    pub const DESTRUCTIVE_ACTIVE: f32 = 0.35;
    pub const DESTRUCTIVE_CHECKED: f32 = 0.35;
    pub const DESTRUCTIVE_CHECKED_HOVER: f32 = 0.40;
    pub const DESTRUCTIVE_CHECKED_ACTIVE: f32 = 0.45;

    // Flat buttons, sidebar rows, menu items, toggles.
    pub const HOVER: f32 = 0.07;
    pub const ACTIVE: f32 = 0.16;
    pub const SELECTED: f32 = 0.10;
    pub const SELECTED_HOVER: f32 = 0.13;
    pub const SELECTED_ACTIVE: f32 = 0.19;

    // Rows inside .view / listview / cards.
    pub const VIEW_HOVER: f32 = 0.04;
    pub const VIEW_ACTIVE: f32 = 0.08;
    /// Boxed-list / .card.activatable rows: hover 3%, active 8%; rows are
    /// separated by a 1px card_shade line (widgets/_lists.scss:343-365).
    pub const BOXED_ROW_HOVER: f32 = 0.03;
    pub const BOXED_ROW_ACTIVE: f32 = 0.08;
    /// Fractions of accent_bg (not currentColor).
    pub const VIEW_SELECTED_ACCENT: f32 = 0.25;
    pub const VIEW_SELECTED_HOVER_ACCENT: f32 = 0.32;
    pub const VIEW_SELECTED_ACTIVE_ACCENT: f32 = 0.39;

    // Troughs: switch, scale, progress bar, check/radio ring.
    pub const TROUGH: f32 = 0.15;
    pub const TROUGH_HOVER: f32 = 0.20;
    pub const TROUGH_ACTIVE: f32 = 0.25;

    /// Overlays on accent-filled controls (suggested button, checked
    /// switch/check, scale highlight): hover = currentColor (accent_fg) 10%
    /// as background-image; active = rgb(0 0 6 / 20%).
    pub const ACCENT_FILL_HOVER: f32 = 0.10;
    pub const ACCENT_FILL_ACTIVE_BLACK: f32 = 0.20;
    /// .suggested-action / .opaque checked overlays (rgb(0 0 6 / x)).
    pub const OPAQUE_CHECKED_BLACK: f32 = 0.15;
    pub const OPAQUE_CHECKED_HOVER_BLACK: f32 = 0.05;
    pub const OPAQUE_CHECKED_ACTIVE_BLACK: f32 = 0.30;
    /// .opaque bg = color-mix(window_bg 85%, window_fg).
    pub const OPAQUE_BUTTON_WINDOW_BG: f32 = 0.85;

    /// Text selection: view_fg 10% when unfocused, accent_bg 30% focused
    /// (src/stylesheet/_common.scss:63-70).
    pub const TEXT_SELECTION_UNFOCUSED_FG: f32 = 0.10;
    pub const TEXT_SELECTION_FOCUSED_ACCENT: f32 = 0.30;

    /// Link visited = mix(accent_color 80%, view_fg).
    pub const LINK_VISITED_ACCENT: f32 = 0.80;

    /// Switch/scale knob idle color = mix(white 80%, view_bg); hover/checked = white.
    pub const SLIDER_WHITE: f32 = 0.80;
}

/// Fixed non-scheme colors (src/stylesheet/_colors.scss:288-304,
/// widgets/_tooltip.scss, widgets/_popovers.scss, widgets/_window.scss).
pub mod fixed {
    use super::super::{rgb, rgba_pct};
    use super::Rgba;
    pub const OSD_FG: Rgba = rgba_pct(255, 255, 255, 90.0);
    pub const OSD_BG: Rgba = rgba_pct(0, 0, 0, 70.0);
    pub const OSD_BUTTON_BG: Rgba = rgba_pct(0, 0, 0, 65.0);
    pub const TOAST_BG: Rgba = rgb(0x505053);
    pub const TOAST_FG: Rgba = rgb(0xffffff);
    pub const TOOLTIP_BG: Rgba = rgba_pct(0, 0, 6, 80.0);
    pub const TOOLTIP_FG: Rgba = rgb(0xffffff);
    pub const TOOLTIP_BORDER: Rgba = rgba_pct(255, 255, 255, 10.0);
    pub const POPOVER_BORDER: Rgba = rgba_pct(0, 0, 0, 14.0);
    pub const WINDOW_OUTLINE: Rgba = rgba_pct(255, 255, 255, 7.0);
    pub const SLIDER_SHADOW: Rgba = rgba_pct(0, 0, 6, 20.0);
    pub const SCALE_SLIDER_BORDER: Rgba = rgba_pct(0, 0, 6, 10.0);
}

/// High contrast (prefers-contrast: more). libadwaita 1.9 has no separate
/// HC palette: base colors stay the light/dark values, only these change
/// (src/stylesheet/_colors.scss:257-329 and per-widget @media blocks).
pub mod high_contrast {
    use super::super::rgba_pct;
    use super::Rgba;
    pub const BORDER: f32 = 0.50;
    pub const FOCUS_RING: f32 = 0.80;
    pub const DIM: f32 = 0.90;
    pub const DISABLED: f32 = 0.40;
    pub const DIMMER: f32 = 0.80;
    pub const TROUGH: f32 = 0.30;
    pub const TROUGH_HOVER: f32 = 0.40;
    pub const TROUGH_ACTIVE: f32 = 0.50;
    pub const WINDOW_OUTLINE: Rgba = rgba_pct(255, 255, 255, 30.0);
    pub const WINDOW_EDGE_BLACK: Rgba = rgba_pct(0, 0, 0, 80.0);
    pub const SCALE_SLIDER_BORDER: Rgba = rgba_pct(0, 0, 6, 35.0);
    /// Unchecked check/radio hover ring and active fill.
    pub const CHECK_HOVER_RING: f32 = 0.60;
    pub const SPIN_BUTTON_DIVIDER: f32 = 0.50;
    pub const ENTRY_ICON: f32 = 0.85;
    pub const ENTRY_ICON_ACTIVE: f32 = 0.90;
    /// In HC, raised buttons, entries, flat-button hover/active/checked,
    /// sidebar rows, menu items, toggle groups and cards gain an
    /// `inset 0 0 0 1px border_color` (currentColor at BORDER).
    pub const ADDS_1PX_BORDER: bool = true;
}

pub mod metrics {
    // General radii (src/stylesheet/_common.scss:8-17).
    pub const BUTTON_RADIUS: f32 = 9.0;
    pub const CARD_RADIUS: f32 = 12.0;
    pub const MENU_RADIUS: f32 = 9.0;
    pub const MENU_MARGIN: f32 = 6.0;
    pub const MENU_PADDING: f32 = 12.0;
    pub const POPOVER_RADIUS: f32 = 15.0;
    pub const DIALOG_RADIUS: f32 = 15.0;
    /// --window-radius; 0 when maximized, fullscreen or tiled (any edge).
    pub const WINDOW_RADIUS: f32 = 15.0;
    pub const PILL_RADIUS: f32 = 9999.0;

    // Buttons (widgets/_buttons.scss).
    pub const BUTTON_MIN_HEIGHT: f32 = 24.0; // content box
    pub const BUTTON_MIN_WIDTH: f32 = 16.0;
    pub const BUTTON_PAD_Y: f32 = 5.0;
    pub const BUTTON_PAD_X: f32 = 10.0;
    /// Derived: 24 + 5 + 5.
    pub const BUTTON_HEIGHT: f32 = 34.0;
    pub const TEXT_BUTTON_PAD_X: f32 = 17.0;
    pub const IMAGE_BUTTON_MIN_WIDTH: f32 = 24.0;
    pub const IMAGE_BUTTON_PAD_X: f32 = 5.0; // => 34x34
    pub const IMAGE_TEXT_BUTTON_PAD_X: f32 = 9.0;
    pub const IMAGE_TEXT_SPACING: f32 = 4.0;
    pub const IMAGE_TEXT_LABEL_PAD_X: f32 = 2.0;
    pub const ARROW_BUTTON_PAD_X: f32 = 9.0;
    pub const CIRCULAR_SIZE: f32 = 34.0;
    pub const PILL_PAD_Y: f32 = 10.0;
    pub const PILL_PAD_X: f32 = 32.0;
    /// Derived: 24 + 10 + 10.
    pub const PILL_HEIGHT: f32 = 44.0;
    pub const OSD_BUTTON_MIN: f32 = 32.0;
    pub const ICON_SIZE: f32 = 16.0;
    pub const LARGE_ICON_SIZE: f32 = 32.0;

    // Entries (widgets/_entries.scss).
    pub const ENTRY_MIN_HEIGHT: f32 = 34.0;
    pub const ENTRY_PAD_X: f32 = 9.0;
    pub const ENTRY_RADIUS: f32 = 9.0;
    pub const ENTRY_SPACING: f32 = 6.0;
    pub const ENTRY_ICON_OPACITY: f32 = 0.70;
    pub const ENTRY_ICON_MARGIN: f32 = 6.0;
    pub const ENTRY_PROGRESS_HEIGHT: f32 = 2.0;

    // Spin button (widgets/_spin-button.scss).
    pub const SPIN_TEXT_MIN_WIDTH: f32 = 28.0;
    pub const SPIN_TEXT_PAD: f32 = 6.0;
    pub const SPIN_BUTTON_MIN_WIDTH: f32 = 22.0; // + 5px padding each side
    pub const SPIN_BUTTON_DIVIDER_ALPHA: f32 = 0.10; // currentColor, 1px
    pub const SPIN_VERTICAL_TEXT_MIN: f32 = 30.0;

    // Switch (widgets/_switch.scss; size rule gtk/gtkswitch.c:345-357).
    pub const SWITCH_RADIUS: f32 = 14.0;
    pub const SWITCH_PADDING: f32 = 3.0;
    pub const SWITCH_THUMB: f32 = 20.0;
    /// Derived: 2*20 + 2*3.
    pub const SWITCH_WIDTH: f32 = 46.0;
    /// Derived: 20 + 2*3.
    pub const SWITCH_HEIGHT: f32 = 26.0;
    pub const SWITCH_THUMB_SHADOW_Y: f32 = 2.0;
    pub const SWITCH_THUMB_SHADOW_BLUR: f32 = 4.0;

    // Check / radio (widgets/_checks.scss).
    pub const CHECK_ICON: f32 = 14.0;
    pub const CHECK_PADDING: f32 = 3.0;
    /// Derived: 14 + 2*3.
    pub const CHECK_SIZE: f32 = 20.0;
    pub const CHECK_RADIUS: f32 = 6.0;
    pub const CHECK_RING_WIDTH: f32 = 2.0; // inset box-shadow
    pub const CHECKBUTTON_PADDING: f32 = 3.0;
    pub const CHECKBUTTON_TEXT_PADDING: f32 = 4.0;
    pub const CHECKBUTTON_SPACING: f32 = 4.0;
    pub const CHECKBUTTON_RADIUS: f32 = 9.0;
    /// Checkmark: assets/check-symbolic.svg, 14x14 viewBox, path
    /// translated by (-401, -339) so it sits in the 14x14 box.
    pub const CHECKMARK_SVG_PATH: &str = "M13.145 2.9a1.25 1.25 0 0 0-1.766.092l-5.68 6.305-2.881-2.909a1.25 1.25 0 0 0-1.766 1.77l4.743 4.768 7.442-8.262a1.25 1.25 0 0 0-.092-1.764z";
    /// Radio dot: assets/bullet-symbolic.svg, circle r=4 centred in 14x14.
    pub const RADIO_DOT_RADIUS: f32 = 4.0;
    /// Indeterminate dash: 12x4 pill (x 1..13, y 5..9) in 14x14.
    pub const DASH_W: f32 = 12.0;
    pub const DASH_H: f32 = 4.0;

    // Scale / slider (widgets/_scale.scss, gtk/gtkrange.c:1419-1456).
    pub const SCALE_PADDING: f32 = 12.0;
    pub const SCALE_MIN: f32 = 10.0;
    pub const SCALE_KNOB: f32 = 20.0;
    pub const SCALE_KNOB_MARGIN: f32 = -8.0;
    /// Derived: 20 + 2*(-8).
    pub const SCALE_TROUGH_THICKNESS: f32 = 4.0;
    pub const SCALE_TROUGH_RADIUS: f32 = 99.0;
    pub const SCALE_MARK_LENGTH: f32 = 6.0;
    pub const SCALE_MARK_WIDTH: f32 = 1.0;
    pub const SCALE_MARK_DISTANCE: f32 = 6.0;
    pub const SCALE_VALUE_MARGIN: f32 = 9.0;

    // Progress bar (widgets/_progress-bar.scss).
    pub const PROGRESS_HEIGHT: f32 = 8.0;
    pub const PROGRESS_MIN_WIDTH: f32 = 150.0;
    pub const PROGRESS_RADIUS: f32 = 99.0;
    pub const PROGRESS_OSD_HEIGHT: f32 = 2.0;

    // AdwSpinner (src/adw-spinner.c:14-15, adw-spinner-paintable.c:18-31).
    pub const SPINNER_MIN_SIZE: f32 = 16.0;
    pub const SPINNER_MAX_SIZE: f32 = 64.0;
    pub const SPINNER_MIN_RADIUS: f32 = 8.0;
    pub const SPINNER_MAX_RADIUS: f32 = 32.0;
    pub const SPINNER_SMALL_WIDTH: f32 = 2.5;
    pub const SPINNER_LARGE_WIDTH: f32 = 7.0;
    pub const SPINNER_TRACK_OPACITY: f32 = 0.15;
    pub const SPINNER_START_ANGLE: f32 = core::f32::consts::PI * 0.35;
    pub const SPINNER_MIN_ARC: f32 = core::f32::consts::PI * 0.015;
    pub const SPINNER_MAX_ARC: f32 = core::f32::consts::PI * 0.9;
    /// radius = min(floor(min(w,h)/2), 32); width = lerp(2.5, 7, (r-8)/24).
    pub fn spinner_stroke_width(w: f32, h: f32) -> (f32, f32) {
        let r = (w.min(h) / 2.0).floor().min(SPINNER_MAX_RADIUS);
        let t = (r - SPINNER_MIN_RADIUS) / (SPINNER_MAX_RADIUS - SPINNER_MIN_RADIUS);
        (r, SPINNER_SMALL_WIDTH * (1.0 - t) + SPINNER_LARGE_WIDTH * t)
    }

    // Dropdown (widgets/_dropdowns.scss): a button + 16px pan-down arrow.
    pub const DROPDOWN_ARROW: f32 = 16.0;
    pub const DROPDOWN_SPACING: f32 = 6.0;
    pub const DROPDOWN_POPOVER_PAD_TOP: f32 = 6.0;

    // Toggle group (widgets/_toggle-group.scss).
    pub const TOGGLE_GROUP_PADDING: f32 = 3.0;
    pub const TOGGLE_GROUP_RADIUS: f32 = 9.0;
    pub const TOGGLE_RADIUS: f32 = 6.0; // 9 - 3
    pub const TOGGLE_MIN_WIDTH: f32 = 34.0;
    pub const TOGGLE_MIN_HEIGHT: f32 = 28.0; // 34 - 2*3 => group 34
    pub const TOGGLE_TEXT_PAD_X: f32 = 8.0; // 11 - 3
    pub const TOGGLE_TEXT_MIN_WIDTH: f32 = 24.0; // 18 + 2*3
    pub const TOGGLE_SEPARATOR_MARGIN_Y: f32 = 3.0; // 6 - 3
    pub const TOGGLE_GROUP_ROUND_RADIUS: f32 = 17.0;
    pub const TOGGLE_ROUND_RADIUS: f32 = 14.0;

    // Linked (widgets/_linked.scss): inner radii 0, -1px overlap.
    pub const LINKED_OVERLAP: f32 = -1.0;

    // Header bar (widgets/_header-bar.scss).
    pub const HEADERBAR_MIN_HEIGHT: f32 = 47.0;
    /// As a window titlebar (shade drawn outside as shadow).
    pub const HEADERBAR_TITLEBAR_MIN_HEIGHT: f32 = 46.0;
    pub const HEADERBAR_PAD_TOP: f32 = 6.0;
    pub const HEADERBAR_PAD_X: f32 = 7.0;
    pub const HEADERBAR_PAD_BOTTOM: f32 = 7.0; // 6 as window titlebar
    pub const HEADERBAR_SPACING: f32 = 6.0;
    pub const HEADERBAR_TITLE_PAD_X: f32 = 12.0;
    pub const HEADERBAR_BACKDROP_CONTENT_OPACITY: f32 = 0.5;
    pub const WINDOW_CONTROL_SPACING: f32 = 3.0;
    pub const WINDOW_CONTROL_MIN_WIDTH: f32 = 24.0;
    pub const WINDOW_CONTROL_PAD: f32 = 5.0;
    pub const WINDOW_CONTROL_CIRCLE_PAD: f32 = 4.0; // 16px icon => 24px circle

    // Popover (widgets/_popovers.scss; gtk/gtkpopover.c:162-163).
    pub const POPOVER_PADDING: f32 = 8.0;
    pub const POPOVER_BORDER: f32 = 1.0;
    pub const POPOVER_ARROW_HEIGHT: f32 = 12.0;
    pub const POPOVER_ARROW_BASE: f32 = 24.0;

    // Menus (widgets/_menus.scss).
    pub const MENU_MIN_WIDTH: f32 = 120.0;
    pub const MENU_ITEM_MIN_HEIGHT: f32 = 32.0;
    pub const MENU_ITEM_MIN_WIDTH: f32 = 40.0;
    pub const MENU_ITEM_PAD_X: f32 = 12.0;
    pub const MENU_BOX_PADDING: f32 = 6.0;
    pub const MENU_SEPARATOR_MARGIN_Y: f32 = 6.0;
    pub const MENU_ACCEL_MARGIN: f32 = 12.0;

    // Tooltip (widgets/_tooltip.scss).
    pub const TOOLTIP_PAD_Y: f32 = 6.0;
    pub const TOOLTIP_PAD_X: f32 = 10.0;
    pub const TOOLTIP_RADIUS: f32 = 9.0;
    pub const TOOLTIP_SPACING: f32 = 6.0;

    // Focus ring (_drawing.scss:138-154; gtk/gtkcssboxesimplprivate.h:486-499).
    pub const FOCUS_WIDTH: f32 = 2.0;
    /// Default inset ring (buttons, checks, entries): offset = -width.
    pub const FOCUS_OFFSET_INSET: f32 = -2.0;
    /// Outer ring (switch, suggested/opaque buttons, osd buttons).
    pub const FOCUS_OFFSET_OUTER: f32 = 1.0;
    /// Scale knob and toggle-group toggles.
    pub const FOCUS_OFFSET_FLUSH: f32 = 0.0;
    /// Cards and button.card.
    pub const FOCUS_OFFSET_CARD: f32 = -1.0;
    /// Outer edge of ring = border box grown by d = offset + width; each
    /// non-zero corner radius grows by d. Ring is `width` thick inward.
    pub const fn focus_ring_outer_radius(widget_radius: f32, offset: f32) -> f32 {
        if widget_radius > 0.0 {
            widget_radius + offset + FOCUS_WIDTH
        } else {
            0.0
        }
    }

    // Sidebars (widgets/_sidebars.scss).
    pub const SIDEBAR_ROW_MIN_HEIGHT: f32 = 36.0;
    pub const SIDEBAR_ROW_PAD_X: f32 = 8.0; // .navigation-sidebar row
    pub const ADW_SIDEBAR_ROW_PAD_Y: f32 = 3.0; // AdwSidebar row > box
    pub const ADW_SIDEBAR_ROW_PAD_X: f32 = 14.0;
    pub const ADW_SIDEBAR_ROW_SPACING: f32 = 12.0;
    pub const SIDEBAR_ROW_MARGIN_X: f32 = 6.0;
    pub const SIDEBAR_ROW_MARGIN_BOTTOM: f32 = 2.0;
    pub const SIDEBAR_ROW_RADIUS: f32 = 9.0;
    pub const SIDEBAR_LIST_PAD_TOP: f32 = 6.0;
    pub const SIDEBAR_LIST_PAD_BOTTOM: f32 = 4.0;
    pub const SIDEBAR_HEADER_MARGIN: f32 = 12.0;
    pub const SIDEBAR_SEPARATOR_MARGIN: f32 = 6.0;
    pub const SIDEBAR_BORDER: f32 = 1.0;

    // Lists and cards (widgets/_lists.scss, _misc.scss, _preferences.scss).
    pub const BOXED_ROW_MIN_HEIGHT: f32 = 50.0;
    pub const ROW_HEADER_MARGIN_X: f32 = 12.0;
    pub const ROW_TITLE_MARGIN_Y: f32 = 6.0;
    pub const ROW_TITLE_SUBTITLE_SPACING: f32 = 3.0;
    pub const ROW_SPACING: f32 = 6.0;
    pub const RICH_LIST_ROW_MIN_HEIGHT: f32 = 32.0;
    pub const PREFS_PAGE_MARGIN_Y: f32 = 24.0;
    pub const PREFS_PAGE_MARGIN_X: f32 = 12.0;
    pub const PREFS_GROUP_SPACING: f32 = 24.0;
    pub const PREFS_GROUP_HEADER_GAP: f32 = 6.0;

    /// Spacing values that recur in the stylesheet (border-spacing /
    /// margins). Not an official named scale (no HIG page defines one).
    pub const SPACING: [f32; 6] = [3.0, 6.0, 12.0, 18.0, 24.0, 36.0];
    pub const SEPARATOR: f32 = 1.0;

    /// HIG minimum supported window sizes (hig source/guidelines/adaptive.rst:27).
    pub const MIN_DESKTOP_WINDOW: (f32, f32) = (1024.0, 600.0);
    pub const MIN_MOBILE_WINDOW: (f32, f32) = (360.0, 294.0);
}

pub mod typography {
    /// org.gnome.desktop.interface font-name default (gsettings-desktop-schemas
    /// and GTK fallback gdk/wayland/gdksettings-wayland.c:272).
    pub const UI_FONT_FAMILY: &str = "Adwaita Sans";
    pub const UI_FONT_SIZE_PT: f32 = 11.0;
    pub const DOCUMENT_FONT: (&str, f32) = ("Adwaita Sans", 12.0);
    pub const MONOSPACE_FONT: (&str, f32) = ("Adwaita Mono", 11.0);
    /// GTK: px = pt * dpi / 72, dpi = gtk-xft-dpi / 1024 (default 96,
    /// times text-scaling-factor).
    pub const fn pt_to_px(pt: f32, dpi: f32) -> f32 {
        pt * dpi / 72.0
    }
    /// 11pt at 96 dpi.
    pub const UI_FONT_SIZE_PX: f32 = 11.0 * 96.0 / 72.0; // 14.6667
    /// GTK `font-size: smaller` divides by 1.2 (gtk/gtkcssenumvalue.c:276).
    pub const SMALLER: f32 = 1.0 / 1.2;

    #[derive(Clone, Copy, Debug)]
    pub struct TextStyle {
        pub scale: f32,
        pub weight: u16,
        pub line_height: Option<f32>,
    }
    pub const BODY: TextStyle = TextStyle {
        scale: 1.0,
        weight: 400,
        line_height: Some(1.4),
    };
    pub const HEADING: TextStyle = TextStyle {
        scale: 1.0,
        weight: 700,
        line_height: None,
    };
    pub const TITLE_1: TextStyle = TextStyle {
        scale: 1.81,
        weight: 800,
        line_height: None,
    };
    pub const TITLE_2: TextStyle = TextStyle {
        scale: 1.36,
        weight: 800,
        line_height: None,
    };
    pub const TITLE_3: TextStyle = TextStyle {
        scale: 1.36,
        weight: 700,
        line_height: None,
    };
    pub const TITLE_4: TextStyle = TextStyle {
        scale: 1.18,
        weight: 700,
        line_height: None,
    };
    pub const CAPTION: TextStyle = TextStyle {
        scale: 0.82,
        weight: 400,
        line_height: Some(1.4),
    };
    pub const CAPTION_HEADING: TextStyle = TextStyle {
        scale: 0.82,
        weight: 700,
        line_height: None,
    };
    /// Buttons, toggles, header bar titles, menu titles.
    pub const BUTTON_WEIGHT: u16 = 700;
    /// Row subtitles, header bar subtitles: smaller + dimmed.
    pub const SUBTITLE_SCALE: f32 = SMALLER;
    /// `.numeric` => font-variant-numeric: tabular-nums (OpenType `tnum`).
    pub const NUMERIC_FEATURE: &str = "tnum";

    // Settings portal (org.freedesktop.portal.Desktop,
    // /org/freedesktop/portal/desktop, org.freedesktop.portal.Settings).
    pub const PORTAL_BUS: &str = "org.freedesktop.portal.Desktop";
    pub const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
    pub const PORTAL_IFACE: &str = "org.freedesktop.portal.Settings";
    pub const NS_GNOME_INTERFACE: &str = "org.gnome.desktop.interface";
    pub const KEY_FONT: &str = "font-name"; // "s", Pango description
    pub const KEY_DOCUMENT_FONT: &str = "document-font-name";
    pub const KEY_MONOSPACE_FONT: &str = "monospace-font-name";
    pub const KEY_TEXT_SCALING: &str = "text-scaling-factor"; // "d"
    pub const NS_APPEARANCE: &str = "org.freedesktop.appearance";
    pub const KEY_COLOR_SCHEME: &str = "color-scheme"; // u: 0 none,1 dark,2 light
    pub const KEY_ACCENT: &str = "accent-color"; // (ddd) sRGB
    pub const KEY_CONTRAST: &str = "contrast"; // u: 0 none, 1 high
    pub const KEY_REDUCED_MOTION: &str = "reduced-motion"; // u: 0 none, 1 reduce
}

pub mod motion {
    use std::time::Duration;

    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct CubicBezier(pub f32, pub f32, pub f32, pub f32);
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Transition {
        pub duration: Duration,
        pub easing: CubicBezier,
    }
    /// AdwSpringParams: damping = damping_ratio * 2 * sqrt(mass * stiffness).
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Spring {
        pub damping_ratio: f32,
        pub mass: f32,
        pub stiffness: f32,
    }

    pub const EASE_OUT_QUAD: CubicBezier = CubicBezier(0.25, 0.46, 0.45, 0.94);
    /// CSS `ease` / ADW_EASE.
    pub const EASE: CubicBezier = CubicBezier(0.25, 0.1, 0.25, 1.0);
    pub const EASE_IN: CubicBezier = CubicBezier(0.42, 0.0, 1.0, 1.0);
    pub const EASE_OUT: CubicBezier = CubicBezier(0.0, 0.0, 0.58, 1.0);
    pub const EASE_IN_OUT: CubicBezier = CubicBezier(0.42, 0.0, 0.58, 1.0);
    /// ADW_EASE_OUT_CUBIC, AdwTimedAnimation default: 1 - (1-t)^3.
    pub fn ease_out_cubic(t: f32) -> f32 {
        let p = t - 1.0;
        p * p * p + 1.0
    }

    /// Button / entry / check / scale background + box-shadow.
    pub const BUTTON: Transition = Transition {
        duration: Duration::from_millis(200),
        easing: EASE_OUT_QUAD,
    };
    /// Focus ring outline color/width/offset (starts 4px further out).
    pub const FOCUS: Transition = Transition {
        duration: Duration::from_millis(200),
        easing: EASE_OUT_QUAD,
    };
    pub const FOCUS_START_EXTRA_OFFSET: f32 = 4.0;
    /// Toggle-group color/background/box-shadow and separator fade.
    pub const TOGGLE: Transition = Transition {
        duration: Duration::from_millis(200),
        easing: EASE_OUT_QUAD,
    };
    /// Backdrop (window unfocused) changes: 200ms CSS `ease-out`.
    pub const BACKDROP: Transition = Transition {
        duration: Duration::from_millis(200),
        easing: EASE_OUT,
    };
    /// GtkSwitch knob slide: 100ms ease-out-cubic (gtk/gtkswitch.c:186,202).
    pub const SWITCH_SLIDE: Duration = Duration::from_millis(100);
    /// Popover open/close: GTK 4 popovers are not animated.
    pub const POPOVER_OPEN: Duration = Duration::ZERO;
    pub const TOOLTIP_HOVER_DELAY: Duration = Duration::from_millis(500);
    pub const TOOLTIP_BROWSE_DELAY: Duration = Duration::from_millis(60);
    pub const TOOLTIP_BROWSE_DISABLE: Duration = Duration::from_millis(500);
    /// Spinner: one revolution per 1200ms, linear, ignores enable-animations.
    pub const SPINNER_REVOLUTION: Duration = Duration::from_millis(1200);
    /// Old GtkSpinner icon: 1s linear rotate.
    pub const GTK_SPINNER_REVOLUTION: Duration = Duration::from_millis(1000);
    pub const TOAST_SHOW: Duration = Duration::from_millis(300); // ease
    pub const TOAST_HIDE: Duration = Duration::from_millis(300); // ease
    pub const TAB_OPEN_CLOSE: Duration = Duration::from_millis(200);
    pub const ENTRY_ROW_EMPTY: Duration = Duration::from_millis(150); // ease
    /// Style manager disables transitions for this long on theme switch.
    pub const THEME_SWITCH_FREEZE: Duration = Duration::from_millis(250);

    /// AdwNavigationView push/pop (and collapsed AdwNavigationSplitView).
    pub const NAVIGATION_VIEW: Spring = Spring {
        damping_ratio: 1.0,
        mass: 1.0,
        stiffness: 1000.0,
    };
    /// AdwOverlaySplitView sidebar show/hide (also Carousel default, Flap, Leaflet).
    pub const OVERLAY_SPLIT_VIEW: Spring = Spring {
        damping_ratio: 1.0,
        mass: 0.5,
        stiffness: 500.0,
    };
    /// AdwBottomSheet open/close; damping 1.0 under reduced motion.
    pub const BOTTOM_SHEET: Spring = Spring {
        damping_ratio: 0.8,
        mass: 1.0,
        stiffness: 400.0,
    };
    pub const BOTTOM_SHEET_BAR_REVEAL: Duration = Duration::from_millis(250);
    /// AdwDialog floating sheet open/close (clamped on close); reduced
    /// motion => damping 1.0 and a fade instead of a scale/slide.
    pub const DIALOG: Spring = Spring {
        damping_ratio: 0.62,
        mass: 1.0,
        stiffness: 500.0,
    };
    /// AdwSpringAnimation default epsilon.
    pub const SPRING_EPSILON: f32 = 0.001;
    /// Swipe tracker animation duration bounds.
    pub const SWIPE_MIN: Duration = Duration::from_millis(100);
    pub const SWIPE_MAX: Duration = Duration::from_millis(400);

    /// Reduced motion:
    /// * gtk-enable-animations (org.gnome.desktop.interface enable-animations,
    ///   default true) false => every AdwAnimation jumps to its end value;
    ///   CSS transitions are also disabled by GTK.
    /// * gtk-interface-reduced-motion (portal org.freedesktop.appearance
    ///   reduced-motion = 1) => NavigationView, Dialog and TabOverview
    ///   crossfade instead of sliding; BottomSheet springs become critically damped.
    pub const HONOR_ENABLE_ANIMATIONS: bool = true;
}
