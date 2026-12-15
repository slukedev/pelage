use std::rc::Rc;

use gpui::{App, Style, Window, px, size};
use winui::bindings::{
    Application, AutomationProperties, Button, ButtonBase, CheckBox, ContentControl,
    FrameworkElement, Orientation, RadioButton, SelectorBar, SelectorBarItem, StackPanel,
    Style as XamlStyle, TextBlock, ToggleButton, ToolTipService, UIElement,
};
use winui::windows_collections::IMap;
use winui::windows_core::{IInspectable, Interface, Result};

use crate::controls::button::*;
use crate::core::value::{CheckState, NativeValue};
use crate::platform::windows::controls::{
    Held, Live, NativeElement, Shared, WinHost, fire, font_size_for, measured, place, sync_enabled,
    sync_font_size, text, with_width,
};
use crate::platform::windows::fallback::{labelled, text_width};
use crate::platform::windows::surface::Slot;
use crate::platform::windows::xaml::{changed, contain, report, symbol_icon, weight};

/// The text, the icon or both a button shows: an icon-only face keeps its title as the
/// accessible name and tooltip.
pub(super) fn face(
    title: &str,
    symbol: Option<&str>,
    only: bool,
    leads: bool,
    size: f64,
) -> Result<IInspectable> {
    let icon = symbol.and_then(|name| symbol_icon(name, size + 2.));
    match icon {
        None => text(title),
        Some(icon) if only || title.is_empty() => icon.cast(),
        Some(icon) => {
            let row = StackPanel::new()?;
            row.SetOrientation(Orientation::Horizontal)?;
            row.SetSpacing(8.)?;
            let label = TextBlock::new()?;
            label.SetText(title)?;
            let children = row.cast::<winui::bindings::Panel>()?.Children()?;
            if leads {
                children.Append(&icon)?;
                children.Append(&label)?;
            } else {
                children.Append(&label)?;
                children.Append(&icon)?;
            }
            row.cast()
        }
    }
}

pub(super) fn accent_style() -> Option<XamlStyle> {
    let resources = Application::Current().ok()?.Resources().ok()?;
    let map: IMap<IInspectable, IInspectable> = resources.cast().ok()?;
    map.Lookup(&text("AccentButtonStyle").ok()?)
        .ok()?
        .cast()
        .ok()
}

#[derive(Default)]
struct ButtonShadow {
    face: Option<(String, Option<String>, bool, bool, u64)>,
    font: Option<u64>,
    weight: Option<u16>,
    accent: Option<bool>,
    enabled: Option<bool>,
}

#[derive(Clone)]
struct Push(Shared<Button, ButtonShadow>);

#[derive(Clone)]
struct Toggle(Shared<ToggleButton, ButtonShadow>, Held<bool>);

impl NativeButton {
    fn text_size(&self) -> f64 {
        self.font_size.map_or_else(
            || font_size_for(self.control_size),
            |size| f64::from(f32::from(size)),
        )
    }

    fn sync(&self, control: &winui::bindings::Control, shadow: &mut ButtonShadow) {
        let size = self.text_size();
        let wanted = (
            self.title.clone(),
            self.symbol.clone(),
            self.symbol_only,
            self.symbol_leads,
            size.to_bits(),
        );
        if changed(&mut shadow.face, wanted) {
            let result = (|| -> Result<()> {
                let content = face(
                    &self.title,
                    self.symbol.as_deref(),
                    self.symbol_only,
                    self.symbol_leads,
                    size,
                )?;
                control.cast::<ContentControl>()?.SetContent(&content)?;
                let element: UIElement = control.cast()?;
                let tip = (self.symbol.is_some() && self.symbol_only && !self.title.is_empty())
                    .then(|| text(&self.title))
                    .transpose()?;
                ToolTipService::SetToolTip(&element, tip.as_ref())
            })();
            report("button.face", result);
        }
        sync_font_size(control, &mut shadow.font, size);
        let bold = weight(self.weight.unwrap_or(gpui::FontWeight::NORMAL));
        if changed(&mut shadow.weight, bold.weight) {
            report("button.weight", control.SetFontWeight(bold));
        }
        if changed(&mut shadow.accent, self.default_button) {
            let style = self.default_button.then(accent_style).flatten();
            let result = control
                .cast::<FrameworkElement>()
                .and_then(|element| element.SetStyle(style.as_ref()));
            report("button.style", result);
        }
        sync_enabled(control, &mut shadow.enabled, self.enabled);
    }
}

impl NativeElement for NativeButton {
    type Host = WinHost;

    fn layout(&self, window: &mut Window, cx: &mut App) -> Style {
        if let Some(side) = self.square {
            return Style {
                size: size(px(side).into(), px(side).into()),
                ..Default::default()
            };
        }
        let size_ = self.text_size();
        let inputs = (
            &self.title,
            &self.symbol,
            self.symbol_only,
            self.symbol_leads,
            size_.to_bits(),
            self.weight.map(|w| w.0.to_bits()),
        );
        let shown = if self.symbol.is_some() && self.symbol_only {
            ""
        } else {
            &self.title
        };
        let fallback = labelled(
            shown,
            size_ as f32,
            if shown.is_empty() { 32. } else { 24. },
        );
        let fitted = measured(window, cx, "Button", inputs, fallback, || {
            let button = Button::new()?;
            let content = face(
                &self.title,
                self.symbol.as_deref(),
                self.symbol_only,
                self.symbol_leads,
                size_,
            )?;
            button.cast::<ContentControl>()?.SetContent(&content)?;
            button
                .cast::<winui::bindings::Control>()?
                .SetFontSize(size_)?;
            button.cast()
        });
        with_width(fitted, self.width)
    }

    fn paint(&mut self, slot: Slot, window: &mut Window, cx: &mut App) {
        let slot = super::snapped(slot, window);
        let handler = self.on_click.take();
        match self.on {
            None => {
                let Some(Push(live)) = place(&slot, cx, "Button", |events, key| {
                    let button = Button::new()?;
                    let events = events.clone();
                    let click = button.cast::<ButtonBase>()?.Click(move |_, _| {
                        contain("button.Click", || {
                            fire(&events, key, NativeValue::None);
                        })
                    })?;
                    let (live, element) = Live::new(button, vec![click])?;
                    Ok((Push(live), element))
                }) else {
                    return;
                };
                self.sync(&live.control, &mut live.shadow.borrow_mut());
                live.sync_name(self.accessible_label.as_ref(), &self.title);
                slot.on_change(crate::core::value::ValueKind::None, handler);
            }
            Some(on) => {
                let Some(Toggle(live, held)) = place(&slot, cx, "ToggleButton", |events, key| {
                    let button = ToggleButton::new()?;
                    let held = Held::default();
                    let events = events.clone();
                    let user = held.clone();
                    let click = button.cast::<ButtonBase>()?.Click(move |sender, _| {
                        contain("button.Click", || {
                            let now = sender
                                .as_ref()
                                .and_then(|sender| sender.cast::<ToggleButton>().ok())
                                .and_then(|toggle| toggle.IsChecked().ok())
                                .unwrap_or(false);
                            user.user(now);
                            user.sent(fire(&events, key, NativeValue::None));
                        })
                    })?;
                    let (live, element) = Live::new(button, vec![click])?;
                    Ok((Toggle(live, held), element))
                }) else {
                    return;
                };
                self.sync(&live.control, &mut live.shadow.borrow_mut());
                live.sync_name(self.accessible_label.as_ref(), &self.title);
                if held.write(on) {
                    let result = held.quiet(|| live.x.SetIsChecked(Some(on)));
                    report("toggle.checked", result);
                }
                slot.on_change(crate::core::value::ValueKind::None, held.acking(handler));
            }
        }
    }
}

crate::core::element::hosted_element!(NativeButton);

/// A null `IsChecked` is the mixed state, and comes back as an error.
fn read_check(sender: &CheckBox) -> CheckState {
    match sender
        .cast::<ToggleButton>()
        .and_then(|toggle| toggle.IsChecked())
    {
        Ok(true) => CheckState::On,
        Ok(false) => CheckState::Off,
        Err(_) => CheckState::Mixed,
    }
}

fn raw(state: CheckState) -> i64 {
    match state {
        CheckState::Mixed => -1,
        CheckState::Off => 0,
        CheckState::On => 1,
    }
}

#[derive(Default)]
struct TitledShadow {
    title: Option<String>,
    font: Option<u64>,
    three_state: Option<bool>,
    enabled: Option<bool>,
}

fn sync_title(live_control: &winui::bindings::Control, shadow: &mut Option<String>, title: &str) {
    if changed(shadow, title.to_owned()) {
        let result = text(title)
            .and_then(|content| live_control.cast::<ContentControl>()?.SetContent(&content));
        report("titled.content", result);
    }
}

/// Fluent's check box and radio button keep 120 epx however short their title; a row of them
/// sits as tight as its gap, as on macOS.
fn unpadded(control: &winui::bindings::Control) -> Result<()> {
    control
        .cast::<winui::bindings::FrameworkElement>()?
        .SetMinWidth(0.)
}

fn titled_layout(
    window: &mut Window,
    cx: &mut App,
    class: &'static str,
    title: &str,
    size: crate::core::value::ControlSize,
    make: impl FnOnce() -> Result<winui::bindings::Control>,
) -> Style {
    let font = font_size_for(size);
    measured(
        window,
        cx,
        class,
        (title, font.to_bits()),
        labelled(title, font as f32, 28.),
        || {
            let control = make()?;
            unpadded(&control)?;
            control.SetFontSize(font)?;
            control
                .cast::<ContentControl>()?
                .SetContent(&text(title)?)?;
            control.cast()
        },
    )
}

#[derive(Clone)]
struct Check(Shared<CheckBox, TitledShadow>, Held<CheckState>);

impl NativeElement for NativeCheckbox {
    type Host = WinHost;

    fn layout(&self, window: &mut Window, cx: &mut App) -> Style {
        titled_layout(
            window,
            cx,
            "CheckBox",
            &self.title,
            self.control_size,
            || CheckBox::new()?.cast(),
        )
    }

    fn paint(&mut self, slot: Slot, window: &mut Window, cx: &mut App) {
        let slot = super::snapped(slot, window);
        let Some(Check(live, held)) = place(&slot, cx, "CheckBox", |events, key| {
            let checkbox = CheckBox::new()?;
            unpadded(&checkbox.cast()?)?;
            let held = Held::default();
            let toggle: ToggleButton = checkbox.cast()?;
            let changed_handler = |held: &Held<CheckState>| {
                let events = events.clone();
                let held = held.clone();
                move |sender: winui::windows_core::Ref<IInspectable>,
                      _: winui::windows_core::Ref<winui::bindings::RoutedEventArgs>| {
                    contain("checkbox.changed", || {
                        let Some(checkbox) =
                            sender.as_ref().and_then(|s| s.cast::<CheckBox>().ok())
                        else {
                            return;
                        };
                        let state = read_check(&checkbox);
                        if held.user(state) {
                            held.sent(fire(&events, key, NativeValue::Int(raw(state))));
                        }
                    })
                }
            };
            let revokers = vec![
                toggle.Checked(changed_handler(&held))?,
                toggle.Unchecked(changed_handler(&held))?,
                toggle.Indeterminate(changed_handler(&held))?,
            ];
            let (live, element) = Live::new(checkbox, revokers)?;
            Ok((Check(live, held), element))
        }) else {
            return;
        };
        let shadow = &mut *live.shadow.borrow_mut();
        // Before the state: a two-state box refuses the mixed state.
        if changed(&mut shadow.three_state, self.allows_mixed) {
            let result = live
                .x
                .cast::<ToggleButton>()
                .and_then(|toggle| toggle.SetIsThreeState(self.allows_mixed));
            report("checkbox.three_state", result);
        }
        if held.write(self.state) {
            let checked = match self.state {
                CheckState::Mixed => None,
                state => Some(state == CheckState::On),
            };
            let result = held.quiet(|| {
                live.x
                    .cast::<ToggleButton>()
                    .and_then(|toggle| toggle.SetIsChecked(checked))
            });
            report("checkbox.state", result);
        }
        sync_title(&live.control, &mut shadow.title, &self.title);
        sync_font_size(
            &live.control,
            &mut shadow.font,
            font_size_for(self.control_size),
        );
        sync_enabled(&live.control, &mut shadow.enabled, self.enabled);
        live.sync_name(self.accessible_label.as_ref(), &self.title);
        slot.on_change(
            crate::core::value::ValueKind::Int,
            held.acking(self.on_change.take()),
        );
    }
}

crate::core::element::hosted_element!(NativeCheckbox);

#[derive(Clone)]
struct Radio(Shared<RadioButton, TitledShadow>, Held<bool>);

impl NativeElement for NativeRadio {
    type Host = WinHost;

    fn layout(&self, window: &mut Window, cx: &mut App) -> Style {
        titled_layout(
            window,
            cx,
            "RadioButton",
            &self.title,
            self.control_size,
            || RadioButton::new()?.cast(),
        )
    }

    fn paint(&mut self, slot: Slot, window: &mut Window, cx: &mut App) {
        let slot = super::snapped(slot, window);
        let Some(Radio(live, held)) = place(&slot, cx, "RadioButton", |events, key| {
            let radio = RadioButton::new()?;
            unpadded(&radio.cast()?)?;
            // Islands share no group; the app holds the selection, so keep each radio alone.
            radio.SetGroupName(&format!("ng-{key:x}"))?;
            let held = Held::default();
            let user = held.clone();
            let events = events.clone();
            let checked = radio.cast::<ToggleButton>()?.Checked(move |_, _| {
                contain("button.Checked", || {
                    if user.user(true) {
                        user.sent(fire(&events, key, NativeValue::Bool(true)));
                    }
                })
            })?;
            let (live, element) = Live::new(radio, vec![checked])?;
            Ok((Radio(live, held), element))
        }) else {
            return;
        };
        if held.write(self.selected) {
            let result = held.quiet(|| {
                live.x
                    .cast::<ToggleButton>()
                    .and_then(|toggle| toggle.SetIsChecked(Some(self.selected)))
            });
            report("radio.state", result);
        }
        let shadow = &mut *live.shadow.borrow_mut();
        sync_title(&live.control, &mut shadow.title, &self.title);
        sync_font_size(
            &live.control,
            &mut shadow.font,
            font_size_for(self.control_size),
        );
        sync_enabled(&live.control, &mut shadow.enabled, self.enabled);
        live.sync_name(self.accessible_label.as_ref(), &self.title);
        slot.on_change(
            crate::core::value::ValueKind::Bool,
            held.acking(self.on_change.take()),
        );
    }
}

crate::core::element::hosted_element!(NativeRadio);

#[derive(Default)]
struct SegmentShadow {
    segments: Option<(Vec<String>, Vec<String>)>,
    enabled: Option<bool>,
    segments_enabled: Option<Vec<bool>>,
}

#[derive(Clone)]
struct Segments(
    Shared<SelectorBar, SegmentShadow>,
    Held<Option<usize>>,
    Rc<std::cell::Cell<TrackingMode>>,
);

fn selected_index(bar: &SelectorBar) -> Option<usize> {
    let item = bar.SelectedItem().ok()?;
    let mut index = 0;
    bar.Items()
        .ok()?
        .IndexOf(&item, &mut index)
        .ok()?
        .then_some(index as usize)
}

fn fill_segments(bar: &SelectorBar, segments: &[String], symbols: &[String]) -> Result<()> {
    let items = bar.Items()?;
    items.Clear()?;
    for index in 0..segments.len().max(symbols.len()) {
        let label = segments.get(index).map_or("", String::as_str);
        let item = SelectorBarItem::new()?;
        let icon = symbols.get(index).and_then(|name| symbol_icon(name, 16.));
        match icon {
            Some(icon) => {
                item.SetIcon(&icon)?;
                AutomationProperties::SetName(&item.cast::<UIElement>()?, label)?;
            }
            None => item.SetText(label)?,
        }
        items.Append(&item)?;
    }
    Ok(())
}

impl NativeElement for NativeSegmented {
    type Host = WinHost;

    fn layout(&self, window: &mut Window, cx: &mut App) -> Style {
        let inputs = (&self.segments, &self.symbols);
        let all: String = self.segments.join("    ");
        let fallback = labelled(&all, 14., 24. * self.segments.len().max(1) as f32);
        // The bar realizes its items lazily and measures the last ones by estimate, short.
        let least: f32 = (0..self.segments.len().max(self.symbols.len()))
            .map(|index| match self.segments.get(index) {
                Some(label) if self.symbols.get(index).is_none() => text_width(label, 14.) + 24.,
                _ => 40.,
            })
            .sum();
        measured(window, cx, "SelectorBar", inputs, fallback, || {
            let bar = SelectorBar::new()?;
            fill_segments(&bar, &self.segments, &self.symbols)?;
            bar.cast::<FrameworkElement>()?
                .SetMinWidth(f64::from(least))?;
            bar.cast()
        })
    }

    fn paint(&mut self, slot: Slot, window: &mut Window, cx: &mut App) {
        let slot = super::snapped(slot, window);
        let Some(Segments(live, held, tracking)) =
            place(&slot, cx, "SelectorBar", |events, key| {
                let bar = SelectorBar::new()?;
                let held = Held::default();
                let tracking = Rc::new(std::cell::Cell::new(TrackingMode::SelectOne));
                let (user, mode, events) = (held.clone(), tracking.clone(), events.clone());
                let changed = bar.SelectionChanged(move |sender, _| {
                    contain("button.SelectionChanged", || {
                        let Some(bar) = sender.as_ref() else {
                            return;
                        };
                        let picked = selected_index(bar);
                        if !user.user(picked) {
                            return;
                        }
                        if let Some(index) = picked {
                            user.sent(fire(&events, key, NativeValue::Int(index as i64)));
                        }
                        // A momentary segment shows no selection once it reported.
                        if mode.get() == TrackingMode::Momentary && picked.is_some() {
                            user.record(None);
                            report("segments.clear", user.quiet(|| bar.SetSelectedItem(None)));
                        }
                    })
                })?;
                let (live, element) = Live::new(bar, vec![changed])?;
                Ok((Segments(live, held, tracking), element))
            })
        else {
            return;
        };
        tracking.set(self.tracking);
        let shadow = &mut *live.shadow.borrow_mut();
        let wanted = (self.segments.clone(), self.symbols.clone());
        if changed(&mut shadow.segments, wanted) {
            report(
                "segments.fill",
                held.quiet(|| fill_segments(&live.x, &self.segments, &self.symbols)),
            );
            held.forget();
            shadow.segments_enabled = None;
        }
        if self.tracking == TrackingMode::SelectOne {
            let wanted = (self.selected < self.segments.len().max(self.symbols.len()))
                .then_some(self.selected);
            if held.write(wanted) {
                let result = held.quiet(|| -> Result<()> {
                    match wanted {
                        Some(index) => {
                            let item = live.x.Items()?.GetAt(index as u32)?;
                            live.x.SetSelectedItem(&item)
                        }
                        None => live.x.SetSelectedItem(None),
                    }
                });
                report("segments.select", result);
            }
        }
        if changed(&mut shadow.segments_enabled, self.segments_enabled.clone()) {
            let result = (|| -> Result<()> {
                let items = live.x.Items()?;
                for index in 0..items.Size()? {
                    let on = self.segments_enabled.get(index as usize) != Some(&false);
                    items
                        .GetAt(index)?
                        .cast::<winui::bindings::Control>()?
                        .SetIsEnabled(on)?;
                }
                Ok(())
            })();
            report("segments.enabled", result);
        }
        sync_enabled(&live.control, &mut shadow.enabled, self.enabled);
        live.sync_name(self.accessible_label.as_ref(), "");
        slot.on_change(
            crate::core::value::ValueKind::Int,
            held.acking(self.on_change.take()),
        );
    }
}

crate::core::element::hosted_element!(NativeSegmented);
