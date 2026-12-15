//! The system's look on iOS: semantic colours resolved against the current traits, Dynamic Type,
//! and the accessibility settings, published into [`Theme`](crate::Theme) only when they change.

use std::cell::RefCell;
use std::ptr::NonNull;
use std::sync::RwLock;

use block2::{RcBlock, StackBlock};
use gpui::{App, AsyncApp, FontWeight, Hsla, Pixels, px};
use objc2::msg_send;
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyClass, AnyObject, NSObjectProtocol, ProtocolObject};
use objc2_foundation::{MainThreadMarker, NSArray, NSNotification, NSNotificationCenter, NSString};
use objc2_ui_kit::{
    UIAccessibilityContrast, UIAccessibilityDarkerSystemColorsStatusDidChangeNotification,
    UIAccessibilityIsReduceMotionEnabled, UIAccessibilityIsReduceTransparencyEnabled,
    UIAccessibilityReduceMotionStatusDidChangeNotification,
    UIAccessibilityReduceTransparencyStatusDidChangeNotification, UIColor,
    UIContentSizeCategoryDidChangeNotification, UIFont, UIFontMetrics, UIFontTextStyle,
    UIFontTextStyleBody, UIFontTextStyleFootnote, UIFontTextStyleSubheadline,
    UIFontTextStyleTitle2, UIFontTextStyleTitle3, UIFontWeight, UIFontWeightBlack,
    UIFontWeightBold, UIFontWeightHeavy, UIFontWeightLight, UIFontWeightMedium,
    UIFontWeightRegular, UIFontWeightSemibold, UIFontWeightThin, UIFontWeightUltraLight,
    UITraitCollection, UITraitEnvironment, UIUserInterfaceStyle, UIView,
};

use crate::core::theme;
pub use crate::core::theme::{Appearance, SystemColor};
use crate::platform::ios::plan::{TextStyle, UiColor, ui_color};
use crate::platform::ios::system::color::from_uicolor;
use crate::platform::ios::uikit::{forget_fitting_sizes, guard};

/// The resolved palette, by `SystemColor` index: written on the main thread when the traits
/// change, read from anywhere.
static PALETTE: RwLock<Option<Palette>> = RwLock::new(None);

#[derive(Clone)]
struct Palette {
    appearance: Appearance,
    colors: Vec<Hsla>,
}

fn fallback(color: SystemColor) -> Hsla {
    match ui_color(color) {
        UiColor::Background | UiColor::GroupedBackground | UiColor::White => gpui::white(),
        _ => gpui::black(),
    }
}

thread_local! {
    /// The GPUI view whose traits stand for the app's: on iPhone, the one window scene.
    static OBSERVED: RefCell<Option<Weak<UIView>>> = const { RefCell::new(None) };
    static REGISTRATIONS: RefCell<Vec<Retained<AnyObject>>> = const { RefCell::new(Vec::new()) };
    static TOKENS: RefCell<Vec<Retained<ProtocolObject<dyn NSObjectProtocol>>>> =
        const { RefCell::new(Vec::new()) };
}

/// The UIKit colour for `color`, unresolved: a hosted view resolves it against its own traits.
pub fn ui_system_color(color: SystemColor) -> Retained<UIColor> {
    match ui_color(color) {
        UiColor::Label => UIColor::labelColor(),
        UiColor::SecondaryLabel => UIColor::secondaryLabelColor(),
        UiColor::TertiaryLabel => UIColor::tertiaryLabelColor(),
        UiColor::QuaternaryLabel => UIColor::quaternaryLabelColor(),
        UiColor::Placeholder => UIColor::placeholderTextColor(),
        UiColor::Background => UIColor::systemBackgroundColor(),
        UiColor::GroupedBackground => UIColor::systemGroupedBackgroundColor(),
        UiColor::SecondaryGroupedBackground => UIColor::secondarySystemGroupedBackgroundColor(),
        UiColor::SecondaryBackground => UIColor::secondarySystemBackgroundColor(),
        UiColor::Separator => UIColor::separatorColor(),
        UiColor::OpaqueSeparator => UIColor::opaqueSeparatorColor(),
        UiColor::Link => UIColor::linkColor(),
        UiColor::Tint(alpha) if alpha >= 1. => UIColor::tintColor(),
        UiColor::Tint(alpha) => UIColor::tintColor().colorWithAlphaComponent(alpha.into()),
        UiColor::White => UIColor::whiteColor(),
        UiColor::Black => UIColor::blackColor(),
        UiColor::Fill => UIColor::systemFillColor(),
        UiColor::SecondaryFill => UIColor::secondarySystemFillColor(),
        UiColor::TertiaryFill => UIColor::tertiarySystemFillColor(),
        UiColor::QuaternaryFill => UIColor::quaternarySystemFillColor(),
        UiColor::Red => UIColor::systemRedColor(),
        UiColor::Orange => UIColor::systemOrangeColor(),
        UiColor::Yellow => UIColor::systemYellowColor(),
        UiColor::Green => UIColor::systemGreenColor(),
        UiColor::Mint => UIColor::systemMintColor(),
        UiColor::Teal => UIColor::systemTealColor(),
        UiColor::Cyan => UIColor::systemCyanColor(),
        UiColor::Blue => UIColor::systemBlueColor(),
        UiColor::Indigo => UIColor::systemIndigoColor(),
        UiColor::Purple => UIColor::systemPurpleColor(),
        UiColor::Pink => UIColor::systemPinkColor(),
        UiColor::Brown => UIColor::systemBrownColor(),
        UiColor::Gray => UIColor::systemGrayColor(),
    }
}

fn observed() -> Option<Retained<UIView>> {
    OBSERVED.with_borrow(|view| view.as_ref().and_then(Weak::load))
}

fn current_traits() -> Retained<UITraitCollection> {
    match observed() {
        Some(view) => view.traitCollection(),
        // SAFETY: read on the main thread, which every caller of this module's UIKit side is on.
        None => unsafe { UITraitCollection::currentTraitCollection() },
    }
}

/// The tint the app's controls draw with, before any is resolved for a trait.
fn tint(view: Option<&UIView>) -> Retained<UIColor> {
    view.and_then(UIView::tintColor)
        .unwrap_or_else(UIColor::systemBlueColor)
}

fn appearance_of(traits: &UITraitCollection) -> Appearance {
    // SAFETY: a plain property read on the main thread.
    if unsafe { traits.userInterfaceStyle() } == UIUserInterfaceStyle::Dark {
        Appearance::Dark
    } else {
        Appearance::Light
    }
}

fn resolve(color: SystemColor, traits: &UITraitCollection, tint: &UIColor) -> Hsla {
    let dynamic = match ui_color(color) {
        UiColor::Tint(alpha) => tint.colorWithAlphaComponent(alpha.into()),
        _ => ui_system_color(color),
    };
    from_uicolor(&dynamic.resolvedColorWithTraitCollection(traits))
        .unwrap_or_else(|| fallback(color))
}

fn refresh_palette() {
    let traits = current_traits();
    let view = observed();
    let tint = tint(view.as_deref());
    let colors = SystemColor::ALL
        .iter()
        .map(|color| resolve(*color, &traits, &tint))
        .collect();
    let palette = Palette {
        appearance: appearance_of(&traits),
        colors,
    };
    if let Ok(mut slot) = PALETTE.write() {
        *slot = Some(palette);
    }
}

/// `color` as the current traits draw it.
pub fn system_color(color: SystemColor) -> Hsla {
    PALETTE
        .read()
        .ok()
        .and_then(|palette| palette.as_ref().map(|p| p.colors[color as usize]))
        .unwrap_or_else(|| fallback(color))
}

pub fn accent() -> Hsla {
    system_color(SystemColor::ControlAccent)
}

pub fn window_background() -> Hsla {
    system_color(SystemColor::WindowBackground)
}

/// Off the main thread, the appearance the main thread last resolved.
pub fn current_appearance() -> Appearance {
    PALETTE
        .read()
        .ok()
        .and_then(|palette| palette.as_ref().map(|p| p.appearance))
        .unwrap_or(Appearance::Light)
}

pub const fn system_font_family() -> &'static str {
    ".AppleSystemUIFont"
}

pub(crate) fn text_style(style: TextStyle) -> &'static UIFontTextStyle {
    // SAFETY: UIKit's constant style names, set before any code runs.
    unsafe {
        match style {
            TextStyle::Footnote => UIFontTextStyleFootnote,
            TextStyle::Subheadline => UIFontTextStyleSubheadline,
            TextStyle::Body => UIFontTextStyleBody,
            TextStyle::Title3 => UIFontTextStyleTitle3,
            TextStyle::Title2 => UIFontTextStyleTitle2,
        }
    }
}

pub fn ui_font_weight(weight: FontWeight) -> UIFontWeight {
    // SAFETY: UIKit's constant weights, set before any code runs.
    let table: [(f32, UIFontWeight); 9] = unsafe {
        [
            (100.0, UIFontWeightUltraLight),
            (200.0, UIFontWeightThin),
            (300.0, UIFontWeightLight),
            (400.0, UIFontWeightRegular),
            (500.0, UIFontWeightMedium),
            (600.0, UIFontWeightSemibold),
            (700.0, UIFontWeightBold),
            (800.0, UIFontWeightHeavy),
            (900.0, UIFontWeightBlack),
        ]
    };
    table
        .into_iter()
        .min_by(|a, b| (a.0 - weight.0).abs().total_cmp(&(b.0 - weight.0).abs()))
        .expect("weight table is never empty")
        .1
}

/// A system font that follows Dynamic Type: the style's own font, or `size` and `weight`
/// scaled with the style nearest that size.
pub fn ui_font(
    style: TextStyle,
    size: Option<Pixels>,
    weight: Option<FontWeight>,
    tabular: bool,
) -> Retained<UIFont> {
    let style = size.map_or(style, |size| TextStyle::nearest(f32::from(size)));
    let uikit_style = text_style(style);
    if size.is_none() && weight.is_none() && !tabular {
        return UIFont::preferredFontForTextStyle(uikit_style);
    }
    let points = size.map_or(style.base_size(), f32::from).into();
    let weight = ui_font_weight(weight.unwrap_or(FontWeight::NORMAL));
    let fixed = if tabular {
        UIFont::monospacedDigitSystemFontOfSize_weight(points, weight)
    } else {
        UIFont::systemFontOfSize_weight(points, weight)
    };
    UIFontMetrics::metricsForTextStyle(uikit_style).scaledFontForFont(&fixed)
}

/// The body text size at the current Dynamic Type setting, GPUI's text size on iOS.
pub fn system_font_size() -> Pixels {
    let traits = current_traits();
    let font = UIFont::preferredFontForTextStyle_compatibleWithTraitCollection(
        text_style(TextStyle::Body),
        Some(&traits),
    );
    // SAFETY: a plain property read on the main thread.
    px(unsafe { font.pointSize() } as f32)
}

fn feed_theme(cx: &mut App) {
    if MainThreadMarker::new().is_none() {
        return;
    }
    let traits = current_traits();
    let appearance = appearance_of(&traits);
    // SAFETY: a plain property read on the main thread.
    let high_contrast = unsafe { traits.accessibilityContrast() } == UIAccessibilityContrast::High;
    let accent = accent();
    let font_size = system_font_size();
    let (clock, first_weekday) = crate::platform::apple::locale::read();
    theme::feed(cx, |theme| {
        theme.appearance = appearance;
        theme.accent = accent;
        theme.high_contrast = high_contrast;
        theme.reduced_motion = UIAccessibilityIsReduceMotionEnabled();
        theme.reduced_transparency = UIAccessibilityIsReduceTransparencyEnabled();
        theme.font_family = system_font_family().into();
        theme.font_size = font_size;
        theme.clock = clock;
        theme.first_weekday = first_weekday;
    });
}

/// Something that colours or sizes text changed: drop what was measured and resolved, then
/// publish, a turn later, as UIKit calls back while GPUI may hold its `App`.
fn changed(cx: &AsyncApp) {
    forget_fitting_sizes();
    refresh_palette();
    // Bold Text changes no theme field, so the windows are refreshed whether or not it did.
    cx.spawn(async move |cx| {
        cx.update(|cx| {
            feed_theme(cx);
            cx.refresh_windows();
        })
    })
    .detach();
}

/// Publishes the system's look into [`Theme`](crate::Theme) now and on every change. Hosting a
/// control starts it too; call it at startup so GPUI-drawn content is right from the first frame.
pub fn init(cx: &mut App) {
    crate::platform::ios::dialogs::sweep_stale_saves(cx.background_executor());
    refresh_palette();
    feed_theme(cx);
    if TOKENS.with_borrow(|tokens| !tokens.is_empty()) {
        return;
    }
    let center = NSNotificationCenter::defaultCenter();
    // SAFETY: UIKit's constant notification names, set before any code runs.
    let names = unsafe {
        [
            UIAccessibilityReduceMotionStatusDidChangeNotification,
            UIAccessibilityReduceTransparencyStatusDidChangeNotification,
            UIAccessibilityDarkerSystemColorsStatusDidChangeNotification,
            UIContentSizeCategoryDidChangeNotification,
        ]
    };
    let locale = NSString::from_str(crate::platform::apple::locale::CHANGED);
    let names = names.into_iter().chain([&*locale]);
    let tokens = names.map(|name| {
        let cx = cx.to_async();
        let block = StackBlock::new(move |_: NonNull<NSNotification>| {
            guard(|| changed(&cx));
        })
        .copy();
        // SAFETY: the block captures only owned values and the token is kept for as long as it
        // may run; UIKit posts these on the main thread.
        unsafe { center.addObserverForName_object_queue_usingBlock(Some(name), None, None, &block) }
    });
    TOKENS.with_borrow_mut(|kept| kept.extend(tokens));
}

/// The traits that change a colour, a size or a weight of text.
const OBSERVED_TRAITS: [&std::ffi::CStr; 4] = [
    c"UITraitUserInterfaceStyle",
    c"UITraitAccessibilityContrast",
    c"UITraitPreferredContentSizeCategory",
    c"UITraitLegibilityWeight",
];

/// Follows `view`'s traits: its scene's appearance, contrast, text size and Bold Text.
pub(crate) fn observe(view: &UIView, cx: &mut App) {
    if observed().is_some_and(|held| std::ptr::eq(&*held, view)) {
        return;
    }
    OBSERVED.set(Some(Weak::from(view)));
    let classes: Vec<&AnyClass> = OBSERVED_TRAITS
        .iter()
        .filter_map(|name| AnyClass::get(name))
        .collect();
    if !classes.is_empty() {
        let traits = NSArray::from_slice(&classes);
        let async_cx = cx.to_async();
        let handler = RcBlock::new(
            move |_: NonNull<AnyObject>, _: NonNull<UITraitCollection>| {
                guard(|| changed(&async_cx));
            },
        );
        // SAFETY: `registerForTraitChanges:withHandler:` takes an array of trait classes and a
        // block of this signature; UIKit copies the block and calls it on the main thread. The
        // registration is kept so the observation lives as long as the app.
        let registration: Option<Retained<AnyObject>> =
            unsafe { msg_send![view, registerForTraitChanges: &*traits, withHandler: &*handler] };
        if let Some(registration) = registration {
            REGISTRATIONS.with_borrow_mut(|kept| kept.push(registration));
        }
    }
    refresh_palette();
    cx.spawn(async move |cx| cx.update(feed_theme)).detach();
}
