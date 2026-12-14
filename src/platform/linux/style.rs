//! The resolved look: Adwaita (or Breeze) tokens applied to the current [`Theme`].

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{BoxShadow, Hsla, Pixels, SharedString, point, px};

use super::desktop::Desktop;
use super::tokens::{self, Rgba, adwaita, breeze};
use crate::core::theme::{Appearance, SystemColor, Theme};

pub(crate) fn hsla(color: Rgba) -> Hsla {
    gpui::rgba(color).into()
}

fn rgba_of(color: Hsla) -> Rgba {
    let c = color.to_rgb();
    let q = |v: f32| (v.clamp(0., 1.) * 255. + 0.5) as u32;
    (q(c.r) << 24) | (q(c.g) << 16) | (q(c.b) << 8) | q(c.a)
}

/// Overlay alphas, each a fraction of the foreground colour (`currentColor`).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Alphas {
    pub border: f32,
    pub dim: f32,
    pub disabled: f32,
    pub strong_disabled: f32,
    pub dimmer: f32,
    pub trough: f32,
    pub trough_hover: f32,
    pub trough_active: f32,
    pub button: f32,
    pub button_hover: f32,
    pub button_active: f32,
    pub button_checked: f32,
    pub button_checked_hover: f32,
    pub button_checked_active: f32,
    pub hover: f32,
    pub active: f32,
    pub selected: f32,
    pub selected_hover: f32,
    pub selected_active: f32,
    pub entry_icon: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Radii {
    pub button: Pixels,
    pub entry: Pixels,
    pub check: Pixels,
    pub menu_item: Pixels,
    pub popover: Pixels,
    pub window: Pixels,
    pub toggle: Pixels,
    pub card: Pixels,
}

/// Breeze's raised button: a solid face with a 1 px outline that turns to the highlight on hover.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct BreezeButton {
    pub face: Hsla,
    pub outline: Hsla,
    pub pressed: Hsla,
    pub checked: Hsla,
    pub default_face: Hsla,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Palette {
    pub dark: bool,
    pub high_contrast: bool,
    pub reduced_motion: bool,
    pub kde: bool,
    pub font_family: SharedString,
    pub font_size: Pixels,
    pub window_bg: Hsla,
    pub fg: Hsla,
    pub view_bg: Hsla,
    pub view_fg: Hsla,
    pub headerbar_bg: Hsla,
    pub headerbar_fg: Hsla,
    pub headerbar_shade: Hsla,
    pub headerbar_backdrop: Hsla,
    pub sidebar_bg: Hsla,
    pub sidebar_backdrop: Hsla,
    pub sidebar_border: Hsla,
    /// What content scrolled under a flat header bar casts, in the window and in the sidebar.
    pub shade: Hsla,
    pub sidebar_shade: Hsla,
    pub card_bg: Hsla,
    pub card_shade: Hsla,
    pub dialog_bg: Hsla,
    pub dialog_fg: Hsla,
    pub window_outline: Hsla,
    pub popover_bg: Hsla,
    pub popover_fg: Hsla,
    pub popover_border: Hsla,
    pub accent_bg: Hsla,
    pub accent_fg: Hsla,
    /// The accent as text and focus rings use it, legible on the window background.
    pub accent: Hsla,
    pub destructive: Hsla,
    pub destructive_bg: Hsla,
    pub destructive_fg: Hsla,
    pub success: Hsla,
    pub warning: Hsla,
    pub error: Hsla,
    pub knob: Hsla,
    pub knob_lit: Hsla,
    pub focus_ring: Hsla,
    pub alpha: Alphas,
    pub radius: Radii,
    pub breeze: Option<BreezeButton>,
}

impl Palette {
    pub fn new(theme: &Theme, desktop: Desktop) -> Self {
        let dark = theme.appearance == Appearance::Dark;
        let hc = theme.high_contrast;
        let scheme = if dark {
            adwaita::dark::SCHEME
        } else {
            adwaita::light::SCHEME
        };
        let accent_bg = rgba_of(theme.accent.opacity(1.));
        let alpha = alphas(hc);
        use adwaita::metrics as m;
        let mut palette = Palette {
            dark,
            high_contrast: hc,
            reduced_motion: theme.reduced_motion,
            kde: desktop.is_kde(),
            font_family: theme.font_family.clone(),
            font_size: theme.font_size,
            window_bg: hsla(scheme.window_bg),
            fg: hsla(scheme.window_fg),
            view_bg: hsla(scheme.view_bg),
            view_fg: hsla(scheme.view_fg),
            headerbar_bg: hsla(scheme.headerbar_bg),
            headerbar_fg: hsla(scheme.headerbar_fg),
            headerbar_shade: hsla(scheme.headerbar_shade),
            headerbar_backdrop: hsla(scheme.headerbar_backdrop),
            sidebar_bg: hsla(scheme.sidebar_bg),
            sidebar_backdrop: hsla(scheme.sidebar_backdrop),
            sidebar_border: hsla(scheme.sidebar_border),
            shade: hsla(scheme.shade),
            sidebar_shade: hsla(scheme.sidebar_shade),
            card_bg: hsla(scheme.card_bg),
            card_shade: if hc {
                hsla(scheme.window_fg).opacity(alpha.border)
            } else {
                hsla(scheme.card_shade)
            },
            dialog_bg: hsla(scheme.dialog_bg),
            dialog_fg: hsla(scheme.dialog_fg),
            window_outline: hsla(adwaita::fixed::WINDOW_OUTLINE),
            popover_bg: hsla(scheme.popover_bg),
            popover_fg: hsla(scheme.popover_fg),
            popover_border: if hc {
                hsla(scheme.window_fg).opacity(alpha.border)
            } else {
                hsla(adwaita::fixed::POPOVER_BORDER)
            },
            accent_bg: hsla(accent_bg),
            accent_fg: hsla(adwaita::accent::DEFAULT.fg),
            accent: hsla(adwaita::standalone(accent_bg, dark)),
            destructive: hsla(scheme.destructive_standalone),
            destructive_bg: hsla(scheme.destructive_bg),
            destructive_fg: hsla(scheme.destructive_fg),
            success: hsla(scheme.success_standalone),
            warning: hsla(scheme.warning_standalone),
            error: hsla(scheme.error_standalone),
            knob: hsla(tokens::color_mix_srgb(
                tokens::rgb(0xffffff),
                adwaita::mix::SLIDER_WHITE,
                scheme.view_bg,
            )),
            knob_lit: hsla(tokens::rgb(0xffffff)),
            focus_ring: hsla(adwaita::standalone(accent_bg, dark)).opacity(if hc {
                adwaita::high_contrast::FOCUS_RING
            } else {
                adwaita::mix::FOCUS_RING
            }),
            alpha,
            radius: Radii {
                button: px(m::BUTTON_RADIUS),
                entry: px(m::ENTRY_RADIUS),
                check: px(m::CHECK_RADIUS),
                menu_item: px(adwaita::metrics::MENU_RADIUS),
                popover: px(m::POPOVER_RADIUS),
                window: px(m::WINDOW_RADIUS),
                toggle: px(m::TOGGLE_RADIUS),
                card: px(m::CARD_RADIUS),
            },
            breeze: None,
        };
        if palette.kde {
            palette.apply_breeze(theme);
        }
        palette
    }

    fn apply_breeze(&mut self, theme: &Theme) {
        let scheme = if self.dark {
            breeze::dark::SCHEME
        } else {
            breeze::light::SCHEME
        };
        let highlight = rgba_of(theme.accent.opacity(1.));
        let window_bg = scheme.window.background_normal;
        let window_fg = scheme.window.foreground_normal;
        let button = scheme.button;
        self.window_bg = hsla(window_bg);
        self.fg = hsla(window_fg);
        self.view_bg = hsla(scheme.view.background_normal);
        self.view_fg = hsla(scheme.view.foreground_normal);
        self.headerbar_bg = hsla(scheme.header.background_normal);
        self.headerbar_fg = hsla(scheme.header.foreground_normal);
        self.headerbar_backdrop = hsla(scheme.header_inactive.background_normal);
        self.headerbar_shade = hsla(breeze::derive::frame_outline(window_bg, window_fg));
        self.sidebar_bg = hsla(scheme.view.background_normal);
        self.sidebar_backdrop = hsla(scheme.view.background_normal);
        self.sidebar_border = hsla(breeze::derive::frame_outline(window_bg, window_fg));
        self.shade = self.sidebar_border;
        self.sidebar_shade = self.sidebar_border;
        self.popover_bg = hsla(scheme.view.background_normal);
        self.popover_fg = hsla(scheme.view.foreground_normal);
        self.popover_border = hsla(breeze::derive::frame_outline(window_bg, window_fg));
        self.card_bg = hsla(scheme.view.background_normal);
        self.card_shade = self.popover_border;
        self.dialog_bg = hsla(window_bg);
        self.dialog_fg = hsla(window_fg);
        self.accent = hsla(highlight);
        self.focus_ring = hsla(highlight);
        self.destructive = hsla(scheme.window.foreground_negative);
        self.success = hsla(scheme.window.foreground_positive);
        self.warning = hsla(scheme.window.foreground_neutral);
        self.error = hsla(scheme.window.foreground_negative);
        let frame = px(breeze::metrics::FRAME_RADIUS);
        self.radius.button = frame;
        self.radius.entry = frame;
        self.radius.toggle = frame;
        self.radius.menu_item = px(breeze::metrics::FRAME_RADIUS - 2.);
        self.radius.popover = frame;
        self.radius.card = frame;
        self.radius.check = px(breeze::metrics::CHECKBOX_RADIUS);
        self.breeze = Some(BreezeButton {
            face: hsla(button.background_normal),
            outline: hsla(breeze::derive::button_outline(
                button.background_normal,
                button.foreground_normal,
            )),
            pressed: hsla(breeze::derive::button_pressed(
                button.background_normal,
                highlight,
            )),
            checked: hsla(breeze::derive::button_checked(
                button.background_normal,
                button.foreground_normal,
            )),
            default_face: hsla(breeze::derive::button_default(
                button.background_normal,
                highlight,
            )),
        });
    }

    /// The foreground at `alpha` times its own opacity: CSS `currentColor alpha%`.
    pub fn fg(&self, alpha: f32) -> Hsla {
        self.fg.opacity(alpha)
    }

    pub fn border(&self) -> Hsla {
        self.fg(self.alpha.border)
    }

    pub fn dim(&self) -> Hsla {
        self.fg(self.alpha.dim)
    }

    pub fn popover_shadow(&self) -> Vec<BoxShadow> {
        vec![
            shadow(0., 1., 5., 1., gpui::black().opacity(0.09)),
            shadow(0., 2., 14., 3., gpui::black().opacity(0.05)),
        ]
    }

    pub fn knob_shadow(&self, ringed: bool) -> Vec<BoxShadow> {
        let mut shadows = vec![shadow(0., 2., 4., 0., hsla(adwaita::fixed::SLIDER_SHADOW))];
        if ringed {
            let ring = if self.high_contrast {
                adwaita::high_contrast::SCALE_SLIDER_BORDER
            } else {
                adwaita::fixed::SCALE_SLIDER_BORDER
            };
            shadows.insert(0, shadow(0., 0., 0., 1., hsla(ring)));
        }
        shadows
    }

    pub fn system_color(&self, color: SystemColor) -> Hsla {
        use SystemColor::*;
        use adwaita::palette as p;
        let named = |colors: [Rgba; 5], i: usize| hsla(colors[i]);
        match color {
            Label | Text | ControlText | HeaderText | SelectedControlText => self.fg,
            SecondaryLabel | PlaceholderText => self.dim(),
            TertiaryLabel => self.fg(0.35),
            QuaternaryLabel | QuinaryLabel => self.fg(0.2),
            DisabledControlText => self.fg(self.alpha.disabled),
            TextBackground | ControlBackground => self.view_bg,
            WindowBackground => self.window_bg,
            UnderPageBackground => self.sidebar_bg,
            Control | SystemFill => self.fg(self.alpha.button),
            SecondarySystemFill => self.fg(self.alpha.hover),
            TertiarySystemFill | QuaternarySystemFill | QuinarySystemFill => self.fg(0.04),
            SelectedTextBackground => self.accent_bg.opacity(0.3),
            UnemphasizedSelectedTextBackground => self.view_fg.opacity(0.1),
            SelectedText => self.view_fg,
            TextInsertionPoint => self.view_fg,
            SelectedControl | SelectedContentBackground => self.accent_bg,
            UnemphasizedSelectedContentBackground => self.fg(self.alpha.selected),
            AlternateSelectedControlText => self.accent_fg,
            Separator | Grid => self.border(),
            Link | ControlAccent | KeyboardFocusIndicator => self.accent,
            FindHighlight => named(p::YELLOW, 2),
            Shadow => gpui::black().opacity(0.25),
            SystemRed => named(p::RED, 2),
            SystemOrange => named(p::ORANGE, 2),
            SystemYellow => named(p::YELLOW, 4),
            SystemGreen => named(p::GREEN, 3),
            SystemMint => named(p::GREEN, 1),
            SystemTeal => hsla(adwaita::accent::TEAL.bg),
            SystemCyan => named(p::BLUE, 1),
            SystemBlue => named(p::BLUE, 2),
            SystemIndigo => named(p::BLUE, 4),
            SystemPurple => named(p::PURPLE, 2),
            SystemPink => hsla(adwaita::accent::PINK.bg),
            SystemBrown => named(p::BROWN, 2),
            SystemGray => named(p::DARK, 0),
        }
    }
}

fn alphas(hc: bool) -> Alphas {
    use adwaita::{high_contrast as h, mix as m};
    Alphas {
        border: if hc { h::BORDER } else { m::BORDER },
        dim: if hc { h::DIM } else { m::DIM },
        disabled: if hc { h::DISABLED } else { m::DISABLED },
        strong_disabled: m::STRONG_DISABLED,
        dimmer: if hc { h::DIMMER } else { m::DIMMER },
        trough: if hc { h::TROUGH } else { m::TROUGH },
        trough_hover: if hc { h::TROUGH_HOVER } else { m::TROUGH_HOVER },
        trough_active: if hc {
            h::TROUGH_ACTIVE
        } else {
            m::TROUGH_ACTIVE
        },
        button: m::BUTTON,
        button_hover: m::BUTTON_HOVER,
        button_active: m::BUTTON_ACTIVE,
        button_checked: m::BUTTON_CHECKED,
        button_checked_hover: m::BUTTON_CHECKED_HOVER,
        button_checked_active: m::BUTTON_CHECKED_ACTIVE,
        hover: m::HOVER,
        active: m::ACTIVE,
        selected: m::SELECTED,
        selected_hover: m::SELECTED_HOVER,
        selected_active: m::SELECTED_ACTIVE,
        entry_icon: if hc {
            h::ENTRY_ICON
        } else {
            adwaita::metrics::ENTRY_ICON_OPACITY
        },
    }
}

pub(crate) fn shadow(x: f32, y: f32, blur: f32, spread: f32, color: Hsla) -> BoxShadow {
    BoxShadow {
        color,
        offset: point(px(x), px(y)),
        blur_radius: px(blur),
        spread_radius: px(spread),
        inset: false,
    }
}

thread_local! {
    static CURRENT: RefCell<Rc<Palette>> =
        RefCell::new(Rc::new(Palette::new(&linux_default_theme(), Desktop::current())));
}

/// The look every composed control draws with; replaced whenever the theme changes.
pub(crate) fn palette() -> Rc<Palette> {
    CURRENT.with(|current| current.borrow().clone())
}

pub(crate) fn refresh(theme: &Theme) {
    let next = Palette::new(theme, Desktop::current());
    CURRENT.with(|current| {
        if **current.borrow() != next {
            *current.borrow_mut() = Rc::new(next);
        }
    });
}

/// Before the portal answers: Light, the desktop's default accent and font.
pub(crate) fn linux_default_theme() -> Theme {
    let kde = Desktop::current().is_kde();
    let locale = super::locale::current();
    let (family, points) = if kde {
        breeze::typography::UI_FONT
    } else {
        (
            adwaita::typography::UI_FONT_FAMILY,
            adwaita::typography::UI_FONT_SIZE_PT,
        )
    };
    let accent = if kde {
        breeze::light::SCHEME.selection.background_normal
    } else {
        adwaita::accent::DEFAULT.bg
    };
    Theme {
        accent: hsla(accent),
        font_family: family.into(),
        font_size: px(adwaita::typography::pt_to_px(points, 96.)),
        clock: locale.clock,
        first_weekday: locale.first_weekday,
        ..Theme::default()
    }
}

/// The colour AppKit would name `color`, resolved for the current Adwaita or Breeze look.
pub fn system_color(color: SystemColor) -> Hsla {
    palette().system_color(color)
}

pub fn accent() -> Hsla {
    palette().accent_bg
}

pub fn window_background() -> Hsla {
    palette().window_bg
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn high_contrast_changes_only_opacities() {
        let theme = linux_default_theme();
        let normal = Palette::new(&theme, Desktop::Gnome);
        let high = Palette::new(
            &Theme {
                high_contrast: true,
                ..theme
            },
            Desktop::Gnome,
        );
        assert_eq!(normal.window_bg, high.window_bg);
        assert_eq!(normal.accent_bg, high.accent_bg);
        assert_eq!(normal.alpha.border, 0.15);
        assert_eq!(high.alpha.border, 0.5);
        assert_eq!(high.alpha.dim, 0.9);
    }

    #[test]
    fn the_default_accent_is_adwaita_blue_with_its_documented_standalone() {
        let theme = linux_default_theme();
        let light = Palette::new(&theme, Desktop::Gnome);
        assert_eq!(rgba_of(light.accent_bg), tokens::rgb(0x3584e4));
        assert_eq!(rgba_of(light.accent), tokens::rgb(0x0461be));
        let dark = Palette::new(
            &Theme {
                appearance: Appearance::Dark,
                ..theme
            },
            Desktop::Gnome,
        );
        assert_eq!(rgba_of(dark.accent), tokens::rgb(0x81d0ff));
        assert_eq!(rgba_of(dark.window_bg), tokens::rgb(0x222226));
    }

    #[test]
    fn every_accent_reproduces_its_documented_standalone_colour() {
        for accent in adwaita::accent::ALL {
            assert_eq!(
                adwaita::standalone(accent.bg, false),
                accent.standalone_light,
                "{}",
                accent.name
            );
            assert_eq!(
                adwaita::standalone(accent.bg, true),
                accent.standalone_dark,
                "{}",
                accent.name
            );
        }
    }

    #[test]
    fn kde_takes_breeze_colours_and_radii() {
        let palette = Palette::new(&linux_default_theme(), Desktop::Kde);
        assert_eq!(rgba_of(palette.window_bg), tokens::rgb(0xeff0f1));
        assert_eq!(palette.radius.button, px(5.));
        assert!(palette.breeze.is_some());
    }
}
