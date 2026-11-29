//! Breeze 6.8.3, KColorScheme and Kirigami.

use super::*;

/// One KDE color group (subset of a .colors section).
#[derive(Clone, Copy, Debug)]
pub struct Group {
    pub background_normal: Rgba,
    pub background_alternate: Rgba,
    pub foreground_normal: Rgba,
    pub foreground_inactive: Rgba,
    pub foreground_active: Rgba,
    pub foreground_link: Rgba,
    pub foreground_visited: Rgba,
    pub foreground_negative: Rgba,
    pub foreground_neutral: Rgba,
    pub foreground_positive: Rgba,
    pub decoration_focus: Rgba,
    pub decoration_hover: Rgba,
}

#[derive(Clone, Copy, Debug)]
pub struct Scheme {
    pub window: Group,
    pub view: Group,
    pub button: Group,
    pub selection: Group,
    pub tooltip: Group,
    pub header: Group,
    pub header_inactive: Group,
    pub complementary: Group,
    pub wm_active_bg: Rgba,
    pub wm_active_fg: Rgba,
    pub wm_inactive_bg: Rgba,
    pub wm_inactive_fg: Rgba,
}

#[allow(clippy::too_many_arguments)]
const fn g(
    bn: u32,
    ba: u32,
    fnor: u32,
    fi: u32,
    fa: u32,
    fl: u32,
    fv: u32,
    fneg: u32,
    fneu: u32,
    fpos: u32,
) -> Group {
    Group {
        background_normal: rgb(bn),
        background_alternate: rgb(ba),
        foreground_normal: rgb(fnor),
        foreground_inactive: rgb(fi),
        foreground_active: rgb(fa),
        foreground_link: rgb(fl),
        foreground_visited: rgb(fv),
        foreground_negative: rgb(fneg),
        foreground_neutral: rgb(fneu),
        foreground_positive: rgb(fpos),
        decoration_focus: rgb(0x3daee9),
        decoration_hover: rgb(0x3daee9),
    }
}

/// colors/BreezeLight.colors (v6.8.3).
pub mod light {
    use super::super::rgb;
    use super::{Scheme, g};
    pub const SCHEME: Scheme = Scheme {
        button: g(
            0xfcfcfc, 0xa3d4fa, 0x232629, 0x707d8a, 0x3daee9, 0x2980b9, 0x9b59b6, 0xda4453,
            0xf67400, 0x27ae60,
        ),
        complementary: g(
            0x2a2e32, 0x1b1e20, 0xfcfcfc, 0xa1a9b1, 0x3daee9, 0x1d99f3, 0x9b59b6, 0xda4453,
            0xf67400, 0x27ae60,
        ),
        header: g(
            0xdee0e2, 0xeff0f1, 0x232629, 0x707d8a, 0x3daee9, 0x2980b9, 0x9b59b6, 0xda4453,
            0xf67400, 0x27ae60,
        ),
        header_inactive: g(
            0xeff0f1, 0xe3e5e7, 0x232629, 0x707d8a, 0x3daee9, 0x2980b9, 0x9b59b6, 0xda4453,
            0xf67400, 0x27ae60,
        ),
        selection: g(
            0x3daee9, 0xa3d4fa, 0xffffff, 0x707d8a, 0xffffff, 0xfdbc4b, 0x9b59b6, 0xb03745,
            0xc65c00, 0x176839,
        ),
        tooltip: g(
            0xf7f7f7, 0xeff0f1, 0x232629, 0x707d8a, 0x3daee9, 0x2980b9, 0x9b59b6, 0xda4453,
            0xf67400, 0x27ae60,
        ),
        view: g(
            0xffffff, 0xf7f7f7, 0x232629, 0x707d8a, 0x3daee9, 0x2980b9, 0x9b59b6, 0xda4453,
            0xf67400, 0x27ae60,
        ),
        window: g(
            0xeff0f1, 0xe3e5e7, 0x232629, 0x707d8a, 0x3daee9, 0x2980b9, 0x9b59b6, 0xda4453,
            0xf67400, 0x27ae60,
        ),
        wm_active_bg: rgb(0xe3e5e7),
        wm_active_fg: rgb(0x232629),
        wm_inactive_bg: rgb(0xeff0f1),
        wm_inactive_fg: rgb(0x707d8a),
    };
}

/// colors/BreezeDark.colors (v6.8.3).
pub mod dark {
    use super::super::rgb;
    use super::{Scheme, g};
    pub const SCHEME: Scheme = Scheme {
        button: g(
            0x292c30, 0x1e5774, 0xfcfcfc, 0xa1a9b1, 0x3daee9, 0x1d99f3, 0x9b59b6, 0xda4453,
            0xf67400, 0x27ae60,
        ),
        complementary: g(
            0x202326, 0x1e5774, 0xfcfcfc, 0xa1a9b1, 0x3daee9, 0x1d99f3, 0x9b59b6, 0xda4453,
            0xf67400, 0x27ae60,
        ),
        header: g(
            0x292c30, 0x202326, 0xfcfcfc, 0xa1a9b1, 0x3daee9, 0x1d99f3, 0x9b59b6, 0xda4453,
            0xf67400, 0x27ae60,
        ),
        header_inactive: g(
            0x202326, 0x292c30, 0xfcfcfc, 0xa1a9b1, 0x3daee9, 0x1d99f3, 0x9b59b6, 0xda4453,
            0xf67400, 0x27ae60,
        ),
        selection: g(
            0x3daee9, 0x1e5774, 0xfcfcfc, 0xa1a9b1, 0xfcfcfc, 0xfdbc4b, 0x9b59b6, 0xb03745,
            0xc65c00, 0x176839,
        ),
        tooltip: g(
            0x292c30, 0x202326, 0xfcfcfc, 0xa1a9b1, 0x3daee9, 0x1d99f3, 0x9b59b6, 0xda4453,
            0xf67400, 0x27ae60,
        ),
        view: g(
            0x141618, 0x1d1f22, 0xfcfcfc, 0xa1a9b1, 0x3daee9, 0x1d99f3, 0x9b59b6, 0xda4453,
            0xf67400, 0x27ae60,
        ),
        window: g(
            0x202326, 0x292c30, 0xfcfcfc, 0xa1a9b1, 0x3daee9, 0x1d99f3, 0x9b59b6, 0xda4453,
            0xf67400, 0x27ae60,
        ),
        wm_active_bg: rgb(0x272c31),
        wm_active_fg: rgb(0xfcfcfc),
        wm_inactive_bg: rgb(0x202428),
        wm_inactive_fg: rgb(0xa1a9b1),
    };
}

/// Derived Breeze colors (kstyle/breezehelper.cpp).
pub mod derive {
    use super::super::{Rgba, kde_mix, with_alpha};
    /// KColorScheme::frameContrast() default (kcolorscheme.cpp:529-539).
    pub const FRAME_CONTRAST: f32 = 0.2;
    /// Metrics::Blend_Value.
    pub const BLEND: f32 = 0.3;
    /// Frame / separator outline: mix(window_bg, window_fg, 0.2).
    pub fn frame_outline(window_bg: Rgba, window_fg: Rgba) -> Rgba {
        kde_mix(window_bg, window_fg, FRAME_CONTRAST)
    }
    /// Button outline at rest: mix(button_bg, button_fg, 0.2).
    pub fn button_outline(button_bg: Rgba, button_fg: Rgba) -> Rgba {
        kde_mix(button_bg, button_fg, FRAME_CONTRAST)
    }
    /// Pressed raised button bg: mix(button_bg, highlight, 0.3).
    pub fn button_pressed(button_bg: Rgba, highlight: Rgba) -> Rgba {
        kde_mix(button_bg, highlight, BLEND)
    }
    /// Checked raised button bg: mix(button_bg, button_fg, 0.125).
    pub fn button_checked(button_bg: Rgba, button_fg: Rgba) -> Rgba {
        kde_mix(button_bg, button_fg, 0.125)
    }
    /// Default button bg: mix(button_bg, highlight, 0.2).
    pub fn button_default(button_bg: Rgba, highlight: Rgba) -> Rgba {
        kde_mix(button_bg, highlight, 0.2)
    }
    /// Flat button pressed: highlight at 30% alpha; flat checked: button_fg at 12.5%.
    pub fn flat_pressed(highlight: Rgba) -> Rgba {
        with_alpha(highlight, BLEND)
    }
    pub fn flat_checked(button_fg: Rgba) -> Rgba {
        with_alpha(button_fg, 0.125)
    }
    /// Unchecked checkbox/radio outline: mix(window_bg, window_fg, 0.6).
    pub fn check_outline(window_bg: Rgba, window_fg: Rgba) -> Rgba {
        kde_mix(window_bg, window_fg, 0.6)
    }
    /// Hover / focus outline = View DecorationHover / DecorationFocus
    /// (#3daee9 in both stock schemes); hovered/focused/pressed button
    /// outline = Selection BackgroundNormal (highlight).
    pub const SHADOW_ALPHA: f32 = 0.125;
}

pub mod metrics {
    // kstyle/breezemetrics.h (v6.8.3 == master).
    pub const FRAME_WIDTH: f32 = 2.0;
    pub const FRAME_RADIUS: f32 = 5.0;
    /// Painted radius for a 1px stroke: 5 - 0.5 (breezehelper.h:345-348).
    pub const FRAME_RADIUS_STROKED: f32 = 4.5;
    pub const PEN_WIDTH: f32 = 1.001;
    pub const LAYOUT_TOP_LEVEL_MARGIN: f32 = 10.0;
    pub const LAYOUT_CHILD_MARGIN: f32 = 6.0;
    pub const LAYOUT_SPACING: f32 = 6.0;
    pub const LINE_EDIT_FRAME_WIDTH: f32 = 6.0;
    pub const BUTTON_MIN_WIDTH: f32 = 80.0;
    pub const BUTTON_MARGIN: f32 = 6.0;
    pub const BUTTON_ITEM_SPACING: f32 = 4.0;
    pub const TOOL_BUTTON_MARGIN: f32 = 6.0;
    pub const MENU_BUTTON_INDICATOR: f32 = 20.0;
    pub const COMBO_FRAME_WIDTH: f32 = 6.0;
    pub const SPIN_ARROW_BUTTON_WIDTH: f32 = 20.0;
    pub const CHECKBOX_SIZE: f32 = 20.0;
    pub const CHECKBOX_RADIUS: f32 = 4.0;
    pub const CHECKBOX_ITEM_SPACING: f32 = 4.0;
    pub const MENU_ITEM_MARGIN: f32 = 4.0;
    pub const MENU_ITEM_MARGIN_HEIGHT: f32 = 4.0;
    pub const MENU_ITEM_SPACING: f32 = 2.0;
    pub const MENU_ITEM_TEXT_LEFT_MARGIN: f32 = 8.0;
    pub const MENU_ITEM_ACCEL_SPACE: f32 = 16.0;
    pub const SCROLLBAR_SLIDER_WIDTH: f32 = 8.0;
    pub const SCROLLBAR_EXTEND: f32 = 21.0;
    pub const SCROLLBAR_MIN_SLIDER: f32 = 20.0;
    pub const PROGRESS_THICKNESS: f32 = 6.0;
    pub const SLIDER_GROOVE: f32 = 6.0;
    pub const SLIDER_HANDLE: f32 = 20.0;
    pub const SLIDER_TICK_LENGTH: f32 = 8.0;
    pub const TAB_MIN_HEIGHT: f32 = 30.0;
    pub const TAB_MIN_WIDTH: f32 = 80.0;
    pub const TOOLTIP_FRAME_WIDTH: f32 = 3.0;
    pub const FOCUS_FRAME_MARGIN: f32 = 2.0;
    /// Push button height = text line height + 2*6 (margin) + 2*2 (frame).
    pub fn button_height(line_height: f32) -> f32 {
        line_height + 2.0 * BUTTON_MARGIN + 2.0 * FRAME_WIDTH
    }
    /// QLineEdit height = text line height + 2*6.
    pub fn line_edit_height(line_height: f32) -> f32 {
        line_height + 2.0 * LINE_EDIT_FRAME_WIDTH
    }
    /// Kirigami base Units defaults (kirigami src/platform/units.cpp:36-46);
    /// the Plasma platform theme may override these from the font.
    pub const KIRIGAMI_GRID_UNIT: f32 = 18.0;
    pub const KIRIGAMI_SMALL_SPACING: f32 = 4.0;
    pub const KIRIGAMI_MEDIUM_SPACING: f32 = 6.0;
    pub const KIRIGAMI_LARGE_SPACING: f32 = 8.0;
    pub const KIRIGAMI_CORNER_RADIUS: f32 = 5.0;
}

pub mod typography {
    /// plasma-workspace kcms/fonts/fontssettings.kcfg.
    pub const UI_FONT: (&str, f32) = ("Noto Sans", 10.0);
    pub const FIXED_FONT: (&str, f32) = ("Hack", 10.0);
    pub const SMALL_FONT: (&str, f32) = ("Noto Sans", 8.0);
    /// 10pt at 96 dpi.
    pub const UI_FONT_SIZE_PX: f32 = 10.0 * 96.0 / 72.0; // 13.333
}

pub mod motion {
    use std::time::Duration;
    /// breeze.kcfg AnimationsDuration default; scaled by kdeglobals
    /// `[KDE] AnimationDurationFactor` (x100 ms, 0 disables).
    pub const ANIMATION: Duration = Duration::from_millis(100);
    pub const PROGRESS_BUSY_STEP: Duration = Duration::from_millis(800);
    pub const KIRIGAMI_VERY_SHORT: Duration = Duration::from_millis(50);
    pub const KIRIGAMI_SHORT: Duration = Duration::from_millis(100);
    pub const KIRIGAMI_LONG: Duration = Duration::from_millis(200);
    pub const KIRIGAMI_VERY_LONG: Duration = Duration::from_millis(400);
}
