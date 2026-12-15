use std::rc::Rc;

use gpui::{App, FontWeight, Style, Window, px, size};
use objc2::AllocAnyThread;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_foundation::{MainThreadMarker, NSAttributedString, NSDictionary, NSString};
use objc2_ui_kit::{
    NSDirectionalRectEdge, NSFontAttributeName, NSObjectUIAccessibility, UIAccessibilityTraitLink,
    UIButton, UIButtonConfiguration, UIButtonConfigurationCornerStyle, UIButtonConfigurationSize,
    UIColor, UIControlEvents, UIImageRenderingMode, UISegmentedControl, UISwitch,
};

use crate::controls::NativeLink;
use crate::controls::button::*;
use crate::core::a11y;
use crate::core::element::NativeElement;
use crate::core::theme::SystemColor;
use crate::core::value::ControlSize;
use crate::platform::ios::controls::{
    measured, place_control, snap_origin, symbol_image, sync_accessible_label, sync_enabled,
    with_width,
};
use crate::platform::ios::host::{
    NativeDispatch, NativeHost, NativeRead, NativeValue, Slot, ValueKind, hosted_element,
};
use crate::platform::ios::plan::{
    ButtonSize, ButtonStyle, CheckFace, TextStyle, button_style, check_face, check_symbol,
    min_touch_height, touch_height,
};
use crate::platform::ios::system::tokens::{ui_font, ui_system_color};
use crate::platform::ios::uikit::fitting_generation;

#[derive(Copy, Clone, PartialEq, Hash)]
enum Ink {
    System(SystemColor),
    /// Drawn but unseen, so the face keeps its width.
    Clear,
}

/// What a button's face is made of; equal faces need no new configuration.
#[derive(Clone, PartialEq, Hash)]
struct Face {
    style: ButtonStyle,
    title: String,
    symbol: Option<String>,
    symbol_only: bool,
    /// The symbol after the title, as a pop-up's chevrons and a list's checkmark sit.
    trailing: bool,
    size: ButtonSize,
    text: TextStyle,
    font_size: Option<u32>,
    weight: Option<u32>,
    /// The image keeps its own colours: a checkmark that is accent when on, gray when off.
    tint: Option<Ink>,
    foreground: Option<SystemColor>,
    /// A fixed-size title is scaled once, so a new text size needs a new face.
    text_size: u64,
    /// Text in a form row ends at the row's margin, as a row's value does.
    flush: bool,
}

impl Face {
    fn new(style: ButtonStyle, title: &str, size: ControlSize) -> Self {
        Self {
            style,
            title: title.to_owned(),
            symbol: None,
            symbol_only: false,
            trailing: true,
            size: size.into(),
            text: size.into(),
            font_size: None,
            weight: None,
            tint: None,
            foreground: None,
            text_size: fitting_generation(),
            flush: false,
        }
    }

    fn configuration(&self, mtm: MainThreadMarker) -> Retained<UIButtonConfiguration> {
        let configuration = match self.style {
            ButtonStyle::Plain => UIButtonConfiguration::plainButtonConfiguration(mtm),
            ButtonStyle::Tinted => UIButtonConfiguration::tintedButtonConfiguration(mtm),
            ButtonStyle::Glass => UIButtonConfiguration::glassButtonConfiguration(mtm),
            ButtonStyle::ProminentGlass => {
                UIButtonConfiguration::prominentGlassButtonConfiguration(mtm)
            }
        };
        configuration.setButtonSize(match self.size {
            ButtonSize::Mini => UIButtonConfigurationSize::Mini,
            ButtonSize::Small => UIButtonConfigurationSize::Small,
            ButtonSize::Medium => UIButtonConfigurationSize::Medium,
            ButtonSize::Large => UIButtonConfigurationSize::Large,
        });
        if self.style != ButtonStyle::Plain {
            configuration.setCornerStyle(UIButtonConfigurationCornerStyle::Capsule);
        }
        let shows_title = !(self.symbol.is_some() && self.symbol_only);
        if shows_title {
            let font_size = self.font_size.map(|bits| px(f32::from_bits(bits)));
            let weight = self.weight.map(|bits| FontWeight(f32::from_bits(bits)));
            if font_size.is_some() || weight.is_some() {
                let font = ui_font(self.text, font_size, weight, false);
                configuration.setAttributedTitle(Some(&attributed(&self.title, &font)));
            } else {
                configuration.setTitle(Some(&NSString::from_str(&self.title)));
            }
        }
        if let Some(name) = &self.symbol {
            let image = symbol_image(name, self.text).map(|image| {
                let ink = match self.tint {
                    Some(Ink::System(color)) => ui_system_color(color),
                    Some(Ink::Clear) => UIColor::clearColor(),
                    None => return image,
                };
                image.imageWithTintColor_renderingMode(&ink, UIImageRenderingMode::AlwaysOriginal)
            });
            configuration.setImage(image.as_deref());
            configuration.setImagePlacement(if self.trailing {
                NSDirectionalRectEdge::Trailing
            } else {
                NSDirectionalRectEdge::Leading
            });
            configuration.setImagePadding(if self.trailing { 6. } else { 10. });
        }
        if let Some(foreground) = self.foreground {
            configuration.setBaseForegroundColor(Some(&ui_system_color(foreground)));
        }
        if self.flush {
            super::menu::flush_sides(&configuration);
        }
        configuration
    }

    fn button(&self, mtm: MainThreadMarker) -> Retained<UIButton> {
        UIButton::buttonWithConfiguration_primaryAction(&self.configuration(mtm), None)
    }

    /// Writes the face only when it changed, so UIKit lays the button out again only then.
    fn sync(&self, button: &UIButton, window: &mut Window, slot: &Slot) {
        if super::stale(window, slot, button, self) {
            button.setConfiguration(Some(&self.configuration(MainThreadMarker::from(button))));
        }
    }

    fn layout(&self, class: &'static str, control_size: ControlSize) -> Style {
        measured(class, self, touch_height(self.style, control_size), |mtm| {
            self.button(mtm).intrinsicContentSize()
        })
    }
}

fn attributed(text: &str, font: &objc2_ui_kit::UIFont) -> Retained<NSAttributedString> {
    // SAFETY: UIKit's constant attribute key, set before any code runs.
    let key = unsafe { NSFontAttributeName };
    let value: &AnyObject = font.as_ref();
    let attributes = NSDictionary::from_slices(&[key], &[value]);
    // SAFETY: the dictionary maps the font key to a UIFont, as UIKit expects.
    unsafe {
        NSAttributedString::initWithString_attributes(
            NSAttributedString::alloc(),
            &NSString::from_str(text),
            Some(&attributes),
        )
    }
}

impl NativeButton {
    fn face(&self) -> Face {
        let mut face = Face::new(
            button_style(
                self.bezel,
                self.default_button,
                self.on,
                a11y::has_offer() || crate::platform::ios::feedback::in_form_row(),
            ),
            &self.title,
            self.control_size,
        );
        face.symbol.clone_from(&self.symbol);
        face.symbol_only = self.symbol_only;
        face.trailing = !self.symbol_leads;
        face.font_size = self.font_size.map(|size| f32::from(size).to_bits());
        face.weight = self.weight.map(|weight| weight.0.to_bits());
        face.flush =
            face.style == ButtonStyle::Plain && crate::platform::ios::feedback::in_form_row();
        face
    }
}

impl NativeElement for NativeButton {
    type Host = NativeHost;

    fn layout(&self, _: &mut Window, _: &mut App) -> Style {
        if let Some(side) = self.square {
            let side = side.max(min_touch_height(self.control_size));
            return Style {
                size: size(px(side).into(), px(side).into()),
                ..Default::default()
            };
        }
        with_width(
            self.face().layout("UIButton", self.control_size),
            self.width,
        )
    }

    fn paint(&mut self, mut slot: Slot, window: &mut Window, _: &mut App) {
        snap_origin(&mut slot, window.scale_factor());
        let face = self.face();
        let button = place_control(&slot, UIControlEvents::PrimaryActionTriggered, |mtm| {
            face.button(mtm)
        });
        face.sync(&button, window, &slot);
        if let Some(on) = self.on {
            if button.isSelected() != on {
                button.setSelected(on);
            }
        }
        sync_enabled(&button, self.enabled);
        sync_accessible_label(&button, self.accessible_label.as_ref(), visible_title(self));
        slot.on_change(ValueKind::None, self.on_click.take());
    }
}

hosted_element!(NativeButton);

/// A symbol-only button shows no title, so its title names it instead.
fn visible_title(button: &NativeButton) -> &str {
    if button.symbol.is_some() && button.symbol_only {
        ""
    } else {
        &button.title
    }
}

impl NativeCheckbox {
    fn face(&self) -> CheckFace {
        check_face(a11y::has_offer(), self.state)
    }

    fn checkmark(&self) -> Face {
        let mut face = Face::new(ButtonStyle::Plain, &self.title, self.control_size);
        face.symbol = Some(check_symbol(self.state).into());
        face.trailing = false;
        face.foreground = Some(SystemColor::Label);
        face.tint = Some(Ink::System(match self.state {
            CheckState::Off => SystemColor::TertiaryLabel,
            CheckState::On | CheckState::Mixed => SystemColor::ControlAccent,
        }));
        face
    }
}

/// A form row's checkbox is a switch, as in Settings; elsewhere, and while mixed, a checkmark
/// circle that toggles, as Reminders draws a task. iOS has no checkbox of its own.
impl NativeElement for NativeCheckbox {
    type Host = NativeHost;

    fn layout(&self, _: &mut Window, _: &mut App) -> Style {
        match self.face() {
            CheckFace::Switch => measured("UISwitch", (), 0., |mtm| {
                UISwitch::new(mtm).intrinsicContentSize()
            }),
            CheckFace::Checkmark => self.checkmark().layout("UIButton.check", self.control_size),
        }
    }

    fn paint(&mut self, slot: Slot, window: &mut Window, _: &mut App) {
        match self.face() {
            CheckFace::Switch => {
                let switch = place_control(&slot, UIControlEvents::ValueChanged, UISwitch::new);
                let on = self.state == CheckState::On;
                if switch.isOn() != on {
                    switch.setOn_animated(on, true);
                }
                sync_enabled(&switch, self.enabled);
                // A switch shows no title, so the checkbox's names it.
                let title = (!self.title.trim().is_empty()).then(|| self.title.clone().into());
                let own = self.accessible_label.clone().or(title);
                sync_accessible_label(&switch, own.as_ref(), "");
            }
            CheckFace::Checkmark => {
                let face = self.checkmark();
                let button = place_control(&slot, UIControlEvents::PrimaryActionTriggered, |mtm| {
                    let button = face.button(mtm);
                    button.setChangesSelectionAsPrimaryAction(true);
                    button
                });
                face.sync(&button, window, &slot);
                let selected = self.state == CheckState::On;
                if button.isSelected() != selected {
                    button.setSelected(selected);
                }
                sync_enabled(&button, self.enabled);
                sync_accessible_label(&button, self.accessible_label.as_ref(), &self.title);
            }
        }
        slot.on_change(ValueKind::Int, self.on_change.take());
    }
}

hosted_element!(NativeCheckbox);

impl NativeRadio {
    fn face(&self) -> Face {
        let mut face = Face::new(ButtonStyle::Plain, &self.title, self.control_size);
        face.symbol = Some("checkmark".into());
        face.foreground = Some(SystemColor::Label);
        // A clear checkmark keeps the width the same whether or not this one is chosen.
        face.tint = Some(if self.selected {
            Ink::System(SystemColor::ControlAccent)
        } else {
            Ink::Clear
        });
        face
    }
}

/// A choice in a list, its checkmark trailing when chosen, as iOS marks the picked row of a
/// list. A tap always chooses; a radio is never unchosen by its own tap.
impl NativeElement for NativeRadio {
    type Host = NativeHost;

    fn layout(&self, _: &mut Window, _: &mut App) -> Style {
        self.face().layout("UIButton.radio", self.control_size)
    }

    fn paint(&mut self, slot: Slot, window: &mut Window, _: &mut App) {
        let face = self.face();
        let button = place_control(&slot, UIControlEvents::PrimaryActionTriggered, |mtm| {
            face.button(mtm)
        });
        face.sync(&button, window, &slot);
        if button.isSelected() != self.selected {
            button.setSelected(self.selected);
        }
        sync_enabled(&button, self.enabled);
        sync_accessible_label(&button, self.accessible_label.as_ref(), &self.title);
        let chosen = self.on_change.take().map(|handler| -> NativeDispatch {
            Rc::new(move |_, window, cx| handler(NativeValue::Bool(true), window, cx))
        });
        slot.on_event(always_none(), chosen);
    }
}

hosted_element!(NativeRadio);

fn always_none() -> NativeRead {
    thread_local! {
        static READ: NativeRead = Rc::new(|_| Box::new(NativeValue::None));
    }
    READ.with(Rc::clone)
}

#[derive(Hash)]
struct Segments<'a> {
    segments: &'a [String],
    symbols: &'a [String],
    momentary: bool,
}

impl NativeElement for NativeSegmented {
    type Host = NativeHost;

    fn layout(&self, _: &mut Window, _: &mut App) -> Style {
        if self.tracking == TrackingMode::SelectAny {
            return super::toggles::layout(self);
        }
        let inputs = (&self.segments, &self.symbols);
        measured("UISegmentedControl", inputs, 0., |mtm| {
            let control = UISegmentedControl::new(mtm);
            fill_segments(&control, &self.segments, &self.symbols);
            control.intrinsicContentSize()
        })
    }

    fn paint(&mut self, mut slot: Slot, window: &mut Window, _: &mut App) {
        snap_origin(&mut slot, window.scale_factor());
        if self.tracking == TrackingMode::SelectAny {
            super::toggles::paint(self, slot, window);
            return;
        }
        let control = place_control(
            &slot,
            UIControlEvents::ValueChanged,
            UISegmentedControl::new,
        );
        // A momentary control reports each tap and keeps no selection.
        let momentary = self.tracking == TrackingMode::Momentary;
        let segments = Segments {
            segments: &self.segments,
            symbols: &self.symbols,
            momentary,
        };
        if super::stale(window, &slot, &control, &segments) {
            fill_segments(&control, &self.segments, &self.symbols);
            control.setMomentary(momentary);
        }
        if !momentary {
            let wanted = if self.selected < self.segments.len().max(self.symbols.len()) {
                self.selected as isize
            } else {
                -1
            };
            if control.selectedSegmentIndex() != wanted {
                control.setSelectedSegmentIndex(wanted);
            }
        }
        sync_enabled(&control, self.enabled);
        sync_accessible_label(&control, self.accessible_label.as_ref(), "");
        for segment in 0..control.numberOfSegments() {
            let wanted = self.segments_enabled.get(segment) != Some(&false);
            if control.isEnabledForSegmentAtIndex(segment) != wanted {
                control.setEnabled_forSegmentAtIndex(wanted, segment);
            }
        }
        slot.on_change(ValueKind::Int, self.on_change.take());
    }
}

hosted_element!(NativeSegmented);

pub(in crate::platform::ios::controls) fn fill_segments(
    control: &UISegmentedControl,
    segments: &[String],
    symbols: &[String],
) {
    control.removeAllSegments();
    let count = segments.len().max(symbols.len());
    for index in 0..count {
        let label = segments.get(index).map_or("", String::as_str);
        let symbol = symbols.get(index).filter(|name| !name.is_empty());
        let image = symbol.and_then(|name| symbol_image(name, TextStyle::Subheadline));
        match image {
            Some(image) => {
                let label = NSString::from_str(label);
                // SAFETY: UIImage takes an accessibility label, as every NSObject does, and this
                // one names the symbol segment to VoiceOver.
                let _: () = unsafe { objc2::msg_send![&*image, setAccessibilityLabel: &*label] };
                control.insertSegmentWithImage_atIndex_animated(Some(&image), index, false);
            }
            None => control.insertSegmentWithTitle_atIndex_animated(
                Some(&NSString::from_str(label)),
                index,
                false,
            ),
        }
    }
}

impl NativeLink {
    fn face(&self) -> Face {
        let mut face = Face::new(ButtonStyle::Plain, &self.title, self.control_size);
        face.foreground = Some(SystemColor::Link);
        face.flush = crate::platform::ios::feedback::in_form_row();
        face
    }
}

/// A link is a plain button in the link colour with the link trait, as "Learn More" is drawn.
impl NativeElement for NativeLink {
    type Host = NativeHost;

    fn layout(&self, _: &mut Window, _: &mut App) -> Style {
        self.face().layout("UIButton", self.control_size)
    }

    fn paint(&mut self, mut slot: Slot, window: &mut Window, _: &mut App) {
        snap_origin(&mut slot, window.scale_factor());
        let face = self.face();
        let button = place_control(&slot, UIControlEvents::PrimaryActionTriggered, |mtm| {
            let button = face.button(mtm);
            // SAFETY: UIKit's constant trait, set before any code runs.
            let link = unsafe { UIAccessibilityTraitLink };
            button.setAccessibilityTraits(link, mtm);
            button
        });
        face.sync(&button, window, &slot);
        sync_enabled(&button, self.enabled);
        sync_accessible_label(&button, self.accessible_label.as_ref(), &self.title);
        slot.on_change(ValueKind::None, self.activation());
    }
}

hosted_element!(NativeLink);
