use gpui::{Hsla, Rgba};
use objc2::rc::Retained;
use objc2_core_foundation::CGFloat;
use objc2_ui_kit::UIColor;

/// `colorWithRed:` is sRGB on iOS.
pub fn to_uicolor(color: Hsla) -> Retained<UIColor> {
    let rgba = Rgba::from(color);
    UIColor::colorWithRed_green_blue_alpha(
        rgba.r.into(),
        rgba.g.into(),
        rgba.b.into(),
        rgba.a.into(),
    )
}

/// Extended-range components are clamped to sRGB; a pattern colour has none and is `None`.
pub fn from_uicolor(color: &UIColor) -> Option<Hsla> {
    let (mut r, mut g, mut b, mut a): (CGFloat, CGFloat, CGFloat, CGFloat) = (0., 0., 0., 0.);
    // SAFETY: four valid out-pointers to locals; UIKit writes them only when it returns true.
    let converted = unsafe { color.getRed_green_blue_alpha(&mut r, &mut g, &mut b, &mut a) };
    converted.then(|| {
        let unit = |v: CGFloat| v.clamp(0., 1.) as f32;
        Hsla::from(Rgba {
            r: unit(r),
            g: unit(g),
            b: unit(b),
            a: unit(a),
        })
    })
}
