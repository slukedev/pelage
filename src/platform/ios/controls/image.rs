use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Cursor;

use gpui::{App, FontWeight, ImageId, Style, Window, px, size};
use image::{ImageFormat, RgbaImage};
use objc2::rc::Retained;
use objc2::{MainThreadOnly, define_class, msg_send};
use objc2_core_foundation::{CGPoint, CGRect};
use objc2_foundation::{MainThreadMarker, NSData, NSObject, NSString};
use objc2_ui_kit::{
    UIEvent, UIImage, UIImageSymbolConfiguration, UIImageView, UIResponder, UIView,
    UIViewContentMode,
};

use crate::controls::image::*;
use crate::core::element::NativeElement;
use crate::core::value::{Symbol, hash_of};
use crate::platform::ios::controls::snap_origin;
use crate::platform::ios::host::{Layer, NativeHost, Slot, hosted_element};
use crate::platform::ios::plan::TextStyle;
use crate::platform::ios::system::color::to_uicolor;
use crate::platform::ios::system::tokens::{ui_font, ui_system_color};
use crate::platform::ios::uikit::fitting_generation;

const RASTERS_KEPT: usize = 256;

thread_local! {
    static RASTERS: RefCell<HashMap<ImageId, Retained<UIImage>>> = RefCell::new(HashMap::new());
    /// By the hash of key and Dynamic Type generation: a symbol's size follows the text size.
    static SYMBOLS: RefCell<(u64, HashMap<u64, Option<Retained<UIImage>>>)> =
        RefCell::new((0, HashMap::new()));
}

impl NativeImage {
    /// What the view shows: its source, its tint and the text size a symbol follows.
    fn fingerprint(&self) -> u64 {
        let source = match &self.source {
            Source::Named(name) => hash_of((0u8, name)),
            Source::Symbol(key) => hash_of((1u8, key)),
            Source::Raster(raster) => hash_of((2u8, raster.image.id)),
        };
        let tint = match self.tint {
            Tint::System(color) => hash_of((0u8, color)),
            Tint::Fixed(color) => {
                hash_of((1u8, [color.h, color.s, color.l, color.a].map(f32::to_bits)))
            }
            Tint::Untinted => hash_of(2u8),
        };
        hash_of((source, tint, fitting_generation()))
    }

    fn image(&self) -> Option<Retained<UIImage>> {
        match &self.source {
            Source::Named(name) => UIImage::imageNamed(&NSString::from_str(name)),
            Source::Symbol(key) => SYMBOLS.with_borrow_mut(|(at, kept)| {
                let generation = fitting_generation();
                if *at != generation {
                    kept.clear();
                    *at = generation;
                }
                kept.entry(hash_of(key))
                    .or_insert_with(|| configured_symbol(key))
                    .clone()
            }),
            Source::Raster(raster) => RASTERS.with_borrow_mut(|kept| {
                if let Some(hit) = kept.get(&raster.image.id) {
                    return Some(hit.clone());
                }
                let image = ui_image(raster)?;
                if kept.len() >= RASTERS_KEPT {
                    kept.clear();
                }
                kept.insert(raster.image.id, image.clone());
                Some(image)
            }),
        }
    }
}

impl NativeElement for NativeImage {
    type Host = NativeHost;

    fn layout(&self, _: &mut Window, _: &mut App) -> Style {
        // SAFETY: a plain property read on the main thread.
        let fitting = self
            .image()
            .map(|image| unsafe { image.size() })
            .unwrap_or_default();
        Style {
            size: size(
                px(fitting.width as f32).into(),
                px(fitting.height as f32).into(),
            ),
            ..Default::default()
        }
    }

    fn paint(&mut self, mut slot: Slot, window: &mut Window, _: &mut App) {
        snap_origin(&mut slot, window.scale_factor());
        let view = slot.place(Layer::Above, |mtm, _| Glyph::new(mtm));
        // A row that only moved, as rows do in a scroll, leaves its image and tint alone.
        if !super::stale(window, &slot, &view, self.fingerprint()) {
            return;
        }
        let image = self.image();
        if view.image() != image {
            view.setImage(image.as_deref());
        }
        let tint = match self.tint {
            Tint::System(color) => Some(ui_system_color(color)),
            Tint::Fixed(color) => Some(to_uicolor(color)),
            Tint::Untinted => None,
        };
        if view.tintColor() != tint {
            // SAFETY: a plain setter on the view this slot owns, on the main thread.
            unsafe { view.setTintColor(tint.as_deref()) };
        }
    }
}

hosted_element!(NativeImage);

/// The symbol at its point size and weight, scaled with Dynamic Type from the nearest style.
fn configured_symbol((name, points, weight): &SymbolKey) -> Option<Retained<UIImage>> {
    let points = px(f32::from_bits(*points));
    let weight = FontWeight(f32::from_bits(*weight));
    let font = ui_font(TextStyle::Body, Some(points), Some(weight), false);
    let configuration = UIImageSymbolConfiguration::configurationWithFont(&font);
    UIImage::systemImageNamed_withConfiguration(&NSString::from_str(name), Some(&configuration))
}

/// GPUI rasters are BGRA; UIKit decodes a PNG of them at the raster's own scale.
fn ui_image(raster: &Symbol) -> Option<Retained<UIImage>> {
    let pixels = raster.image.size(0);
    let (w, h) = (pixels.width.0 as u32, pixels.height.0 as u32);
    let bgra = raster.image.as_bytes(0)?;
    if bgra.len() < (w * h * 4) as usize {
        return None;
    }
    let mut rgba = bgra[..(w * h * 4) as usize].to_vec();
    for pixel in rgba.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let image = RgbaImage::from_raw(w, h, rgba)?;
    let mut png = Cursor::new(Vec::new());
    image.write_to(&mut png, ImageFormat::Png).ok()?;
    let data = NSData::with_bytes(png.get_ref());
    UIImage::imageWithData_scale(&data, f64::from(raster.scale.max(1.)))
}

define_class!(
    #[unsafe(super(UIImageView, UIView, UIResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NGGlyph"]
    struct Glyph;

    impl Glyph {
        #[unsafe(method(hitTest:withEvent:))]
        fn hit_test(&self, _point: CGPoint, _event: *mut UIEvent) -> *mut UIView {
            std::ptr::null_mut()
        }
    }
);

impl Glyph {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        // SAFETY: `initWithFrame:` is UIImageView's designated initializer.
        let this: Retained<Self> =
            unsafe { msg_send![Self::alloc(mtm), initWithFrame: CGRect::default()] };
        this.setContentMode(UIViewContentMode::Center);
        this
    }
}
