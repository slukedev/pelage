//! `pelage::kit` on Android: Material's tokens from the scheme Kotlin reports. Controls
//! are Compose nodes in Kotlin, with no view object on the Rust side, so a `native_view` draws
//! its fallback here.

use crate::core::theme::Theme;
use crate::kit::Design;

pub(crate) fn design(theme: &Theme) -> Design {
    super::design::material_design(theme)
}
