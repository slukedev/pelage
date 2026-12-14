//! A split button as WinUI's `SplitButton`: the face runs the action, the chevron opens a
//! `MenuFlyout` of the entries, numbered depth-first as every menu here is.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{App, Style, Window};
use winui::bindings::{ContentControl, FlyoutBase, MenuFlyout, SplitButton};
use winui::windows_core::{Interface, Result};

use super::button::face;
use crate::controls::NativeSplitButton;
use crate::controls::split_button::FACE_CLICK;
use crate::core::menu::MenuEntry;
use crate::platform::windows::controls::{
    Live, NativeElement, Shared, WinHost, build_menu, font_size_for, measured, place, sync_enabled,
    sync_font_size,
};
use crate::platform::windows::fallback::labelled;
use crate::platform::windows::surface::{Slot, pass};
use crate::platform::windows::xaml::{changed, contain, report};

/// The chevron half and its gap, past the face's own width.
const CHEVRON_WIDTH: f32 = 36.;

#[derive(Default)]
struct SplitShadow {
    face: Option<(String, Option<String>, u64)>,
    font: Option<u64>,
    entries: Option<Vec<MenuEntry>>,
    enabled: Option<bool>,
}

#[derive(Clone)]
struct Split(Shared<SplitButton, SplitShadow>);

impl NativeSplitButton {
    fn text_size(&self) -> f64 {
        font_size_for(self.control_size)
    }
}

impl NativeElement for NativeSplitButton {
    type Host = WinHost;

    fn layout(&self, window: &mut Window, cx: &mut App) -> Style {
        let size_ = self.text_size();
        let inputs = (&self.title, &self.symbol, size_.to_bits());
        let shown = if self.symbol.is_some() && self.title.is_empty() {
            ""
        } else {
            self.title.as_str()
        };
        let (width, height) = labelled(shown, size_ as f32, 24.);
        let fallback = (width + CHEVRON_WIDTH, height);
        measured(window, cx, "SplitButton", inputs, fallback, || {
            let button = SplitButton::new()?;
            let content = face(&self.title, self.symbol.as_deref(), false, false, size_)?;
            button.cast::<ContentControl>()?.SetContent(&content)?;
            button
                .cast::<winui::bindings::Control>()?
                .SetFontSize(size_)?;
            button.cast()
        })
    }

    fn paint(&mut self, slot: Slot, window: &mut Window, cx: &mut App) {
        let slot = super::snapped(slot, window);
        let Some(Split(live)) = place(&slot, cx, "SplitButton", |events, key| {
            let button = SplitButton::new()?;
            let events = events.clone();
            let click = button.Click(move |_, _| {
                contain("split_button.Click", || {
                    events.fire(key, &FACE_CLICK);
                })
            })?;
            let (live, element) = Live::new(button, vec![click])?;
            Ok((Split(live), element))
        }) else {
            return;
        };
        let shadow = &mut *live.shadow.borrow_mut();
        let size_ = self.text_size();
        let wanted = (self.title.clone(), self.symbol.clone(), size_.to_bits());
        if changed(&mut shadow.face, wanted) {
            let result = face(&self.title, self.symbol.as_deref(), false, false, size_)
                .and_then(|content| live.x.cast::<ContentControl>()?.SetContent(&content));
            report("split_button.face", result);
        }
        sync_font_size(&live.control, &mut shadow.font, size_);
        if changed(&mut shadow.entries, self.entries.clone()) {
            let events = slot.host.inspect(|surface, _| surface.events().clone());
            let key = slot.key;
            let result = (|| -> Result<()> {
                let flyout = MenuFlyout::new()?;
                let pick: Rc<dyn Fn(usize)> = Rc::new(move |index| {
                    events.fire(key, &(index as isize));
                });
                build_menu(&flyout.Items()?, &self.entries, &Cell::new(0), &pick)?;
                live.x.SetFlyout(&flyout.cast::<FlyoutBase>()?)
            })();
            report("split_button.menu", result);
        }
        sync_enabled(&live.control, &mut shadow.enabled, self.enabled);
        live.sync_name(self.accessible_label.as_ref(), &self.title);
        slot.on_event(pass::<isize>(), self.route());
    }
}

crate::core::element::hosted_element!(NativeSplitButton);
