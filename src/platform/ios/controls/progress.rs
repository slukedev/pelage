use std::f64::consts::{FRAC_PI_2, TAU};

use gpui::{App, Style, Window, px, size};
use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{MainThreadMarker, NSObject};
use objc2_quartz_core::{CAShapeLayer, kCALineCapRound};
use objc2_ui_kit::{
    NSObjectUIAccessibility, UIActivityIndicatorView, UIActivityIndicatorViewStyle, UIBezierPath,
    UIColor, UIEvent, UIImageView, UILayoutConstraintAxis, UIProgressView, UIProgressViewStyle,
    UIResponder, UIStackView, UIStackViewAlignment, UIStackViewDistribution, UITraitEnvironment,
    UIView,
};

use crate::controls::progress::*;
use crate::core::element::NativeElement;
use crate::core::theme::SystemColor;
use crate::core::value::ControlSize;
use crate::platform::ios::controls::{axis, fitting_size_of, measured, snap_origin, symbol_image};
use crate::platform::ios::host::{Layer, NativeHost, Slot, hosted_element};
use crate::platform::ios::plan::level_tint;
use crate::platform::ios::plan::{TextStyle, min_touch_height};
use crate::platform::ios::rules::{Star, star, star_count};
use crate::platform::ios::system::tokens::ui_system_color;

fn bar(mtm: MainThreadMarker) -> Retained<UIProgressView> {
    UIProgressView::initWithProgressViewStyle(
        UIProgressView::alloc(mtm),
        UIProgressViewStyle::Default,
    )
}

fn bar_height() -> f32 {
    let fitting = fitting_size_of("UIProgressView", (), |mtm| bar(mtm).intrinsicContentSize());
    (fitting.height as f32).max(1.)
}

fn spinner(mtm: MainThreadMarker) -> Retained<UIActivityIndicatorView> {
    let spinner = UIActivityIndicatorView::initWithActivityIndicatorStyle(
        UIActivityIndicatorView::alloc(mtm),
        UIActivityIndicatorViewStyle::Medium,
    );
    spinner.setHidesWhenStopped(true);
    spinner.startAnimating();
    spinner
}

/// A bar while the fraction is known; an indeterminate one is the system's spinner, as iOS has
/// no indeterminate bar.
impl NativeElement for NativeProgress {
    type Host = NativeHost;

    fn layout(&self, _: &mut Window, _: &mut App) -> Style {
        let height = if self.indeterminate {
            fitting_size_of("UIActivityIndicatorView", (), |mtm| {
                spinner(mtm).intrinsicContentSize()
            })
            .height as f32
        } else {
            bar_height()
        };
        Style {
            size: size(self.width, px(height).into()),
            ..Default::default()
        }
    }

    fn paint(&mut self, mut slot: Slot, window: &mut Window, _: &mut App) {
        snap_origin(&mut slot, window.scale_factor());
        if self.indeterminate {
            let spinner = slot.place(Layer::Above, |mtm, _| spinner(mtm));
            if !spinner.isAnimating() {
                spinner.startAnimating();
            }
            return;
        }
        let bar = slot.place(Layer::Above, |mtm, _| bar(mtm));
        let wanted = self.fraction.clamp(0., 1.) as f32;
        if bar.progress() != wanted {
            bar.setProgress(wanted);
        }
    }
}

hosted_element!(NativeProgress);

/// The medium spinner at every control size, as iOS draws one size inline. A known fraction
/// draws a ring that fills instead, in the accent colour.
impl NativeElement for NativeSpinner {
    type Host = NativeHost;

    fn layout(&self, _: &mut Window, _: &mut App) -> Style {
        measured("UIActivityIndicatorView", (), 0., |mtm| {
            spinner(mtm).intrinsicContentSize()
        })
    }

    fn paint(&mut self, mut slot: Slot, window: &mut Window, _: &mut App) {
        snap_origin(&mut slot, window.scale_factor());
        match self.done() {
            None => {
                let spinner = slot.place(Layer::Above, |mtm, _| spinner(mtm));
                if !spinner.isAnimating() {
                    spinner.startAnimating();
                }
            }
            Some(done) => {
                let ring = slot.place(Layer::Above, |mtm, _| Ring::new(mtm));
                ring.sync(
                    f64::from(done),
                    slot.bounds
                        .size
                        .width
                        .to_f64()
                        .min(slot.bounds.size.height.to_f64()),
                );
            }
        }
    }
}

hosted_element!(NativeSpinner);

pub struct RingLayers {
    track: Retained<CAShapeLayer>,
    fill: Retained<CAShapeLayer>,
}

define_class!(
    #[unsafe(super(UIView, UIResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NGRing"]
    #[ivars = RingLayers]
    struct Ring;

    impl Ring {
        #[unsafe(method(hitTest:withEvent:))]
        fn hit_test(&self, _point: CGPoint, _event: *mut UIEvent) -> *mut UIView {
            std::ptr::null_mut()
        }
    }
);

impl Ring {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let layers = RingLayers {
            track: CAShapeLayer::new(),
            fill: CAShapeLayer::new(),
        };
        let this = Self::alloc(mtm).set_ivars(layers);
        // SAFETY: `initWithFrame:` is UIView's designated initializer.
        let this: Retained<Self> =
            unsafe { msg_send![super(this), initWithFrame: CGRect::default()] };
        let layer = this.layer();
        for shape in [&this.ivars().track, &this.ivars().fill] {
            shape.setFillColor(None);
            shape.setLineWidth(2.5);
            // SAFETY: Core Animation's constant line-cap name.
            shape.setLineCap(unsafe { kCALineCapRound });
            layer.addSublayer(shape);
        }
        this
    }

    /// Colours are resolved here, in paint, which runs again whenever the theme changes.
    fn sync(&self, done: f64, side: f64) {
        let traits = self.traitCollection();
        let resolved = |color: Retained<UIColor>| {
            // SAFETY: `CGColor` of a colour already resolved for these traits.
            unsafe { color.resolvedColorWithTraitCollection(&traits).CGColor() }
        };
        let radius = (side / 2. - 2.).max(1.);
        let center = CGPoint::new(side / 2., side / 2.);
        let path = UIBezierPath::bezierPathWithArcCenter_radius_startAngle_endAngle_clockwise(
            center,
            radius,
            -FRAC_PI_2,
            TAU - FRAC_PI_2,
            true,
        )
        .CGPath();
        let RingLayers { track, fill } = self.ivars();
        track.setPath(Some(&path));
        fill.setPath(Some(&path));
        track.setStrokeColor(Some(&resolved(ui_system_color(
            SystemColor::TertiarySystemFill,
        ))));
        fill.setStrokeColor(Some(&resolved(ui_system_color(SystemColor::ControlAccent))));
        fill.setStrokeEnd(done);
    }
}

/// A rating as SF Symbol stars, to the half star; every other style as a bar tinted green, yellow
/// or red by the warning and critical values, iOS having no level indicator. An editable level
/// is read-only.
impl NativeElement for NativeLevel {
    type Host = NativeHost;

    fn layout(&self, _: &mut Window, _: &mut App) -> Style {
        if self.style == LevelStyle::Rating {
            let star = star_size();
            let count = star_count(self.min, self.max) as f64;
            return Style {
                size: size(
                    px((star.width * count + STAR_GAP * (count - 1.)) as f32).into(),
                    px((star.height as f32).max(min_touch_height(ControlSize::default()))).into(),
                ),
                ..Default::default()
            };
        }
        Style {
            size: size(
                self.width.unwrap_or_else(|| axis(0.)),
                px(bar_height()).into(),
            ),
            ..Default::default()
        }
    }

    fn paint(&mut self, mut slot: Slot, window: &mut Window, _: &mut App) {
        snap_origin(&mut slot, window.scale_factor());
        if self.style == LevelStyle::Rating {
            return self.paint_stars(slot, window);
        }
        let bar = slot.place(Layer::Above, |mtm, _| bar(mtm));
        let span = self.max - self.min;
        let fraction = if span > 0. {
            ((self.value - self.min) / span).clamp(0., 1.)
        } else {
            0.
        } as f32;
        if bar.progress() != fraction {
            bar.setProgress(fraction);
        }
        let tint = level_tint(self.value, self.warning, self.critical);
        if super::stale(window, &slot, &bar, tint) {
            bar.setProgressTintColor(Some(&ui_system_color(tint)));
        }
        bar.setAlpha(if self.enabled { 1. } else { 0.5 });
    }
}

hosted_element!(NativeLevel);

const STAR_GAP: f64 = 2.;

fn star_size() -> CGSize {
    fitting_size_of("NGRatingStar", (), |_| {
        symbol_image(Star::Full.symbol(), TextStyle::Body).map_or(CGSize::new(20., 20.), |image| {
            // SAFETY: the size of an image just made, read once.
            unsafe { image.size() }
        })
    })
}

impl NativeLevel {
    fn paint_stars(&self, slot: Slot, window: &mut Window) {
        let count = star_count(self.min, self.max);
        let stack = slot.place(Layer::Above, |mtm, _| {
            let stack = UIStackView::new(mtm);
            stack.setAxis(UILayoutConstraintAxis::Horizontal);
            stack.setSpacing(STAR_GAP);
            stack.setAlignment(UIStackViewAlignment::Center);
            stack.setDistribution(UIStackViewDistribution::EqualSpacing);
            stack.setIsAccessibilityElement(true, mtm);
            stack
        });
        let value = (self.value * 2.).round() / 2.;
        if !super::stale(
            window,
            &slot,
            &stack,
            (count, value.to_bits(), self.min.to_bits(), self.enabled),
        ) {
            return;
        }
        let mtm = MainThreadMarker::from(&*stack);
        for view in stack.arrangedSubviews().iter() {
            view.removeFromSuperview();
        }
        let tint = ui_system_color(if self.enabled {
            SystemColor::SystemOrange
        } else {
            SystemColor::TertiaryLabel
        });
        for index in 0..count {
            let image = symbol_image(star(self.value, self.min, index).symbol(), TextStyle::Body);
            let view = UIImageView::initWithImage(UIImageView::alloc(mtm), image.as_deref());
            // SAFETY: a colour, which the view copies.
            unsafe { view.setTintColor(Some(&tint)) };
            stack.addArrangedSubview(&view);
        }
        let label = format!("{} of {}", value - self.min, count);
        stack.setAccessibilityLabel(Some(&objc2_foundation::NSString::from_str(&label)), mtm);
    }
}
