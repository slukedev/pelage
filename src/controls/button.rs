use std::rc::Rc;

use gpui::{App, ElementId, FontWeight, Length, Pixels, SharedString, Window};

use crate::core::theme::SystemColor;
pub use crate::core::value::CheckState;
use crate::core::value::{ControlSize, NativeHandler, NativeValue, bool_handler};

pub fn native_checkbox(id: impl Into<ElementId>, checked: bool) -> NativeCheckbox {
    NativeCheckbox {
        id: id.into(),
        accessible_label: None,
        state: checked.into(),
        allows_mixed: false,
        title: String::new(),
        control_size: ControlSize::default(),
        enabled: true,
        on_change: None,
    }
}

pub struct NativeCheckbox {
    pub(crate) id: ElementId,
    pub(crate) accessible_label: Option<SharedString>,
    pub(crate) state: CheckState,
    pub(crate) allows_mixed: bool,
    pub(crate) title: String,
    pub(crate) control_size: ControlSize,
    pub(crate) enabled: bool,
    pub(crate) on_change: Option<NativeHandler>,
}

impl NativeCheckbox {
    /// The name assistive technology reads for this control, in place of its title. A form
    /// row gives its own title only to a control that has neither.
    pub fn accessible_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }

    /// Supersedes the `checked` bool; `Mixed` implies [`Self::allows_mixed`].
    pub fn state(mut self, state: CheckState) -> Self {
        self.state = state;
        self.allows_mixed |= state == CheckState::Mixed;
        self
    }

    /// Also decides AppKit's click cycle, so keep it fixed for the control's lifetime.
    pub fn allows_mixed(mut self, allows_mixed: bool) -> Self {
        self.allows_mixed = allows_mixed;
        self
    }

    pub fn control_size(mut self, control_size: ControlSize) -> Self {
        self.control_size = control_size;
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn on_change(
        mut self,
        handler: impl Fn(&CheckState, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(move |value, window, cx| {
            if let NativeValue::Int(raw) = value {
                handler(&CheckState::from_native(raw), window, cx);
            }
        }));
        self
    }
}

/// AppKit groups radios by superview and each hosted view has its own: hold the selection.
pub fn native_radio(id: impl Into<ElementId>, selected: bool) -> NativeRadio {
    NativeRadio {
        id: id.into(),
        accessible_label: None,
        selected,
        title: String::new(),
        control_size: ControlSize::default(),
        enabled: true,
        on_change: None,
    }
}

pub struct NativeRadio {
    pub(crate) id: ElementId,
    pub(crate) accessible_label: Option<SharedString>,
    pub(crate) selected: bool,
    pub(crate) title: String,
    pub(crate) control_size: ControlSize,
    pub(crate) enabled: bool,
    pub(crate) on_change: Option<NativeHandler>,
}

impl NativeRadio {
    /// The name assistive technology reads for this control, in place of its title. A form
    /// row gives its own title only to a control that has neither.
    pub fn accessible_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }

    pub fn control_size(mut self, control_size: ControlSize) -> Self {
        self.control_size = control_size;
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn on_change(mut self, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(bool_handler(handler));
        self
    }
}

#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug, Default)]
pub enum ButtonBezel {
    #[default]
    Automatic,
    Push,
    FlexiblePush,
    SmallSquare,
    Toolbar,
    AccessoryBarAction,
    AccessoryBar,
    Glass,
    Circular,
    HelpButton,
    Badge,
    Disclosure,
    PushDisclosure,
}

pub fn native_button(id: impl Into<ElementId>, title: impl Into<String>) -> NativeButton {
    NativeButton {
        id: id.into(),
        accessible_label: None,
        title: title.into(),
        symbol: None,
        symbol_only: true,
        symbol_leads: false,
        bezel: ButtonBezel::Automatic,
        control_size: ControlSize::default(),
        font_size: None,
        weight: None,
        on: None,
        border_on_hover: false,
        square: None,
        width: None,
        default_button: false,
        enabled: true,
        on_click: None,
    }
}

pub struct NativeButton {
    pub(crate) id: ElementId,
    pub(crate) accessible_label: Option<SharedString>,
    pub(crate) title: String,
    pub(crate) symbol: Option<String>,
    pub(crate) symbol_only: bool,
    /// With a title kept, the symbol comes before it rather than after.
    pub(crate) symbol_leads: bool,
    pub(crate) bezel: ButtonBezel,
    pub(crate) control_size: ControlSize,
    pub(crate) font_size: Option<Pixels>,
    pub(crate) weight: Option<FontWeight>,
    pub(crate) on: Option<bool>,
    pub(crate) border_on_hover: bool,
    pub(crate) square: Option<f32>,
    pub(crate) width: Option<Length>,
    pub(crate) default_button: bool,
    pub(crate) enabled: bool,
    pub(crate) on_click: Option<NativeHandler>,
}

impl NativeButton {
    /// The name assistive technology reads for this control, in place of its title. A form
    /// row gives its own title only to a control that has neither.
    pub fn accessible_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    /// SF Symbol on the face. The title is not drawn but named to assistive technology, unless
    /// [`Self::accessible_label`] is set; leave neither empty, as no name is made from the symbol.
    pub fn symbol(mut self, name: impl Into<String>) -> Self {
        self.symbol = Some(name.into());
        self.symbol_only = true;
        self.symbol_leads = false;
        self
    }

    /// SF Symbol before the title, both drawn: `AdwButtonContent` on Linux, an icon and label
    /// on Windows, `imagePosition` leading on macOS and the configuration's image on iOS.
    pub fn leading_symbol(mut self, name: impl Into<String>) -> Self {
        self.symbol = Some(name.into());
        self.symbol_only = false;
        self.symbol_leads = true;
        self
    }

    /// SF Symbol after the title, both drawn.
    pub fn trailing_symbol(mut self, name: impl Into<String>) -> Self {
        self.symbol = Some(name.into());
        self.symbol_only = false;
        self.symbol_leads = false;
        self
    }

    /// macOS only; ignored elsewhere.
    pub fn bezel_style(mut self, bezel: ButtonBezel) -> Self {
        self.bezel = bezel;
        self
    }

    pub fn control_size(mut self, control_size: ControlSize) -> Self {
        self.control_size = control_size;
        self
    }

    pub fn font_size(mut self, font_size: Pixels) -> Self {
        self.font_size = Some(font_size);
        self
    }

    pub fn weight(mut self, weight: FontWeight) -> Self {
        self.weight = Some(weight);
        self
    }

    /// Push-on-push-off, drawn in this state; a click leaves the state to the next paint.
    pub fn on(mut self, on: bool) -> Self {
        self.on = Some(on);
        self
    }

    /// macOS only; ignored elsewhere.
    pub fn border_on_hover(mut self, border_on_hover: bool) -> Self {
        self.border_on_hover = border_on_hover;
        self
    }

    pub fn square(mut self, side: f32) -> Self {
        self.square = Some(side);
        self
    }

    pub fn width(mut self, width: impl Into<Length>) -> Self {
        self.width = Some(width.into());
        self
    }

    /// Accent-tinted and activated by Return. At most one per window.
    pub fn default_button(mut self, default_button: bool) -> Self {
        self.default_button = default_button;
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn on_click(mut self, handler: impl Fn(&(), &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(move |_, window, cx| handler(&(), window, cx)));
        self
    }
}

#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
pub enum TrackingMode {
    #[default]
    SelectOne,
    /// Any number of segments can be on; `on_change` still reports a single index.
    SelectAny,
    Momentary,
}

#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug, Default)]
pub enum SegmentStyle {
    #[default]
    Automatic,
    Rounded,
    RoundRect,
    TexturedSquare,
    SmallSquare,
    Separated,
    TexturedRounded,
    Capsule,
}

pub fn native_segmented(id: impl Into<ElementId>, selected: usize) -> NativeSegmented {
    NativeSegmented {
        id: id.into(),
        accessible_label: None,
        selected,
        segments: Vec::new(),
        symbols: Vec::new(),
        tracking: TrackingMode::SelectOne,
        style: SegmentStyle::default(),
        control_size: ControlSize::default(),
        selected_bezel: None,
        enabled: true,
        segments_enabled: Vec::new(),
        on_change: None,
    }
}

pub struct NativeSegmented {
    pub(crate) id: ElementId,
    pub(crate) accessible_label: Option<SharedString>,
    pub(crate) selected: usize,
    pub(crate) segments: Vec<String>,
    pub(crate) symbols: Vec<String>,
    pub(crate) tracking: TrackingMode,
    pub(crate) style: SegmentStyle,
    pub(crate) control_size: ControlSize,
    pub(crate) selected_bezel: Option<SystemColor>,
    pub(crate) enabled: bool,
    pub(crate) segments_enabled: Vec<bool>,
    pub(crate) on_change: Option<NativeHandler>,
}

impl NativeSegmented {
    /// The name assistive technology reads for this control. A form row gives its title to a
    /// control without one; an icon-only control needs one.
    pub fn accessible_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    pub fn segments(mut self, segments: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.segments = segments.into_iter().map(Into::into).collect();
        self
    }

    /// SF Symbols on the face; `segments` stay the accessibility names.
    pub fn symbols(mut self, symbols: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.symbols = symbols.into_iter().map(Into::into).collect();
        self
    }

    pub fn tracking_mode(mut self, tracking: TrackingMode) -> Self {
        self.tracking = tracking;
        self
    }

    /// macOS only; ignored elsewhere.
    pub fn style(mut self, style: SegmentStyle) -> Self {
        self.style = style;
        self
    }

    pub fn control_size(mut self, control_size: ControlSize) -> Self {
        self.control_size = control_size;
        self
    }

    /// macOS only; ignored elsewhere.
    pub fn selected_bezel_color(mut self, color: SystemColor) -> Self {
        self.selected_bezel = Some(color);
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn segment_enabled(mut self, segment: usize, enabled: bool) -> Self {
        if self.segments_enabled.len() <= segment {
            self.segments_enabled.resize(segment + 1, true);
        }
        self.segments_enabled[segment] = enabled;
        self
    }

    /// Reports the clicked segment, in `Momentary` too.
    pub fn on_change(mut self, handler: impl Fn(&usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(move |value, window, cx| {
            if let NativeValue::Int(raw) = value {
                if let Ok(index) = usize::try_from(raw) {
                    handler(&index, window, cx);
                }
            }
        }));
        self
    }
}
