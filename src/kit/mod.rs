//! Building your own components, native on every platform without a `cfg`.
//!
//! Two ways, described in `docs/components.md`:
//!
//! - **Composed.** Draw the component with GPUI from the platform's resolved tokens
//!   ([`Design`]): spacing, radii, control heights, text roles, semantic colours, focus ring,
//!   state layers and motion. Track hover, press and focus with [`Control`], move values with
//!   [`Animated`], and name the component for assistive tech with [`accessible_name`], so a
//!   form row's title names it. Linux's own controls are built this way.
//! - **Hosted.** Embed a view you make with the platform's toolkit, an `NSView`, a `UIView` or
//!   a WinUI element, with [`native_view`]. It is laid out, clipped, stacked, focused and
//!   retired like the built-in controls, and draws a composed fallback where nothing is hosted.

mod animated;
mod design;
mod interaction;
mod native_view;

pub use animated::{Animated, Crossfade};
pub use design::{
    Container, Design, DesignStyled, FocusRing, Idiom, Radii, Spacing, StateLayers, TextRole,
    TypeStyle,
};
pub use interaction::{Control, Interaction};
pub use native_view::{NativeView, NoView, PlatformView, ViewEvents, native_view};

pub use crate::core::a11y::{accessible_name, titled_name};
pub use crate::core::motion::{
    Animation, CROSSFADE, Curve, Easing, Frame, Motion, Spring, WhenReduced, animate,
    animate_frame, system_reduces_motion,
};
pub use crate::core::theme::{Appearance, SystemColor};
pub use crate::core::value::{ControlSize, Layer, NativeValue};

/// The WinUI bindings a [`native_view`]'s `create` builds its element from.
#[cfg(target_os = "windows")]
pub use winui;

pub(crate) use design::{Ink, Table};
