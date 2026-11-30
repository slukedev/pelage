//! A segmented control that tracks any number of segments: iOS's segmented control selects one
//! at most, so on iOS it is a capsule of toggle buttons, as the system Format panel groups Bold,
//! Italic and Underline: flush segments a point apart, a chosen one filled with the tint and its
//! glyph white. Each button keeps its own selected state, which VoiceOver reads.

use std::any::Any;
use std::ptr::NonNull;
use std::rc::Rc;

use block2::RcBlock;
use gpui::{Style, Window};
use objc2::rc::Retained;
use objc2_foundation::{MainThreadMarker, NSString};
use objc2_quartz_core::kCACornerCurveContinuous;
use objc2_ui_kit::{
    NSObjectUIAccessibility, UIAction, UIButton, UIButtonConfiguration, UIColor, UIControlEvents,
    UISegmentedControl, UIStackView, UIStackViewDistribution, UIView,
};

use crate::controls::button::NativeSegmented;
use crate::platform::ios::controls::{measured, symbol_image, sync_accessible_label};
use crate::platform::ios::host::{Layer, NativeValue, Slot, ValueKind};
use crate::platform::ios::plan::TextStyle;
use crate::platform::ios::uikit::guard;

use super::button::fill_segments;

/// The size of the segmented control the same segments would make, so a row of toggles and a
/// row of segments beside it match, and taller where a large text size makes a glyph taller.
pub(super) fn layout(segmented: &NativeSegmented) -> Style {
    let inputs = (&segmented.segments, &segmented.symbols);
    measured("UISegmentedControl.toggles", inputs, 0., |mtm| {
        let control = UISegmentedControl::new(mtm);
        fill_segments(&control, &segmented.segments, &segmented.symbols);
        let mut size = control.intrinsicContentSize();
        let count = segmented.segments.len().max(segmented.symbols.len());
        for index in 0..count {
            let configuration = face(mtm, segmented, index);
            let button = UIButton::buttonWithConfiguration_primaryAction(&configuration, None);
            size.height = size.height.max(button.intrinsicContentSize().height);
        }
        size
    })
}

pub(super) fn paint(segmented: &mut NativeSegmented, slot: Slot, window: &mut Window) {
    let count = segmented.segments.len().max(segmented.symbols.len());
    let send = slot.host.with_target(|target| target.sender(slot.key));
    let group = slot.place(Layer::Above, |mtm, _| {
        let group = UIStackView::new(mtm);
        group.setDistribution(UIStackViewDistribution::FillEqually);
        group.setSpacing(1.);
        group.setClipsToBounds(true);
        group.layer().setCornerCurve(
            // SAFETY: Core Animation's constant, set once by the framework before any code runs.
            unsafe { kCACornerCurveContinuous },
        );
        group.setLayoutMarginsRelativeArrangement(true);
        group.setShouldGroupAccessibilityChildren(true, mtm);
        group
    });
    if super::stale(
        window,
        &slot,
        &group,
        (&segmented.segments, &segmented.symbols),
    ) {
        let mtm = MainThreadMarker::from(&*group);
        let pinned = group.arrangedSubviews().count() == 0;
        for old in group.arrangedSubviews().iter() {
            old.removeFromSuperview();
        }
        for index in 0..count {
            let button = toggle(mtm, segmented, index, &send);
            // As AppKit pins a written selection on: the app's starting state.
            button.setSelected(pinned && index == segmented.selected);
            group.addArrangedSubview(&button);
        }
    }
    let height = group.bounds().size.height;
    let layer = group.layer();
    if layer.cornerRadius() != height / 2. {
        layer.setCornerRadius(height / 2.);
    }
    for (index, view) in group.arrangedSubviews().iter().enumerate() {
        if let Some(button) = view.downcast_ref::<UIButton>() {
            let enabled =
                segmented.enabled && segmented.segments_enabled.get(index) != Some(&false);
            if button.isEnabled() != enabled {
                button.setEnabled(enabled);
            }
        }
    }
    sync_accessible_label(&group, segmented.accessible_label.as_ref(), "");
    slot.on_change(ValueKind::Int, segmented.on_change.take());
}

fn toggle(
    mtm: MainThreadMarker,
    segmented: &NativeSegmented,
    index: usize,
    send: &Rc<dyn Fn(Box<dyn Any>)>,
) -> Retained<UIButton> {
    let label = segmented.segments.get(index).map_or("", String::as_str);
    let configuration = face(mtm, segmented, index);
    let send = send.clone();
    let block = RcBlock::new(move |_: NonNull<UIAction>| {
        guard(|| send(Box::new(NativeValue::Int(index as i64)) as Box<dyn Any>));
    });
    // SAFETY: the block is valid for the call, and UIKit copies it into the action.
    let action = unsafe { UIAction::actionWithHandler(RcBlock::as_ptr(&block), mtm) };
    let button = UIButton::buttonWithConfiguration_primaryAction(&configuration, None);
    button.addAction_forControlEvents(&action, UIControlEvents::PrimaryActionTriggered);
    button.setChangesSelectionAsPrimaryAction(true);
    let update = RcBlock::new(|button: NonNull<UIButton>| {
        guard(|| {
            // SAFETY: UIKit passes the live button whose state changed.
            let button = unsafe { button.as_ref() };
            restyle(button);
        })
    });
    // SAFETY: UIKit copies the block, which captures nothing.
    unsafe { button.setConfigurationUpdateHandler(RcBlock::as_ptr(&update)) };
    let view: &UIView = &button;
    view.setAccessibilityLabel(Some(&NSString::from_str(label)), mtm);
    button
}

/// A segment's glyph or title, before its state colors it.
fn face(
    mtm: MainThreadMarker,
    segmented: &NativeSegmented,
    index: usize,
) -> Retained<UIButtonConfiguration> {
    let label = segmented.segments.get(index).map_or("", String::as_str);
    let configuration = UIButtonConfiguration::plainButtonConfiguration(mtm);
    configuration.background().setCornerRadius(0.);
    match segmented
        .symbols
        .get(index)
        .filter(|name| !name.is_empty())
        .and_then(|name| symbol_image(name, TextStyle::Subheadline))
    {
        Some(image) => configuration.setImage(Some(&image)),
        None => configuration.setTitle(Some(&NSString::from_str(label))),
    }
    configuration
}

/// The Format panel's segment for the button's state: the tint behind a white glyph when chosen,
/// the fill and the label color otherwise.
fn restyle(button: &UIButton) {
    let Some(configuration) = button.configuration() else {
        return;
    };
    let (fill, glyph) = match (button.isSelected(), button.isEnabled()) {
        (true, true) => (
            button.tintColor().unwrap_or_else(UIColor::systemBlueColor),
            UIColor::whiteColor(),
        ),
        (true, false) => (UIColor::tertiaryLabelColor(), UIColor::whiteColor()),
        (false, true) => (UIColor::tertiarySystemFillColor(), UIColor::labelColor()),
        (false, false) => (
            UIColor::tertiarySystemFillColor(),
            UIColor::tertiaryLabelColor(),
        ),
    };
    let background = configuration.background();
    background.setBackgroundColor(Some(&fill));
    background.setCornerRadius(0.);
    configuration.setBackground(&background);
    configuration.setBaseForegroundColor(Some(&glyph));
    button.setConfiguration(Some(&configuration));
}
