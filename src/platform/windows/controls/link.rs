//! A link is a `HyperlinkButton`; tabs are the `SelectorBar` the segmented control already is,
//! which is what Fluent offers for switching a page's views.

use gpui::{App, Style, Window};
use winui::bindings::{ButtonBase, ContentControl, HyperlinkButton};
use winui::windows_core::{Interface, Result};

use crate::controls::{NativeLink, NativeTabs};
use crate::core::value::{NativeValue, ValueKind};
use crate::platform::windows::controls::{
    Live, NativeElement, Shared, WinHost, fire, font_size_for, measured, place, sync_enabled,
    sync_font_size, text,
};
use crate::platform::windows::fallback::labelled;
use crate::platform::windows::surface::Slot;
use crate::platform::windows::xaml::{changed, contain, report};

#[derive(Default)]
struct LinkShadow {
    title: Option<String>,
    font: Option<u64>,
    enabled: Option<bool>,
}

#[derive(Clone)]
struct LinkLive(Shared<HyperlinkButton, LinkShadow>);

impl NativeElement for NativeLink {
    type Host = WinHost;

    fn layout(&self, window: &mut Window, cx: &mut App) -> Style {
        let size = font_size_for(self.control_size);
        let fallback = labelled(&self.title, size as f32, 22.);
        measured(
            window,
            cx,
            "HyperlinkButton",
            (&self.title, size.to_bits()),
            fallback,
            || {
                let link = HyperlinkButton::new()?;
                link.cast::<ContentControl>()?
                    .SetContent(&text(&self.title)?)?;
                link.cast::<winui::bindings::Control>()?.SetFontSize(size)?;
                link.cast()
            },
        )
    }

    fn paint(&mut self, slot: Slot, window: &mut Window, cx: &mut App) {
        let slot = super::snapped(slot, window);
        let Some(LinkLive(live)) = place(&slot, cx, "HyperlinkButton", |events, key| {
            let link = HyperlinkButton::new()?;
            let events = events.clone();
            let click = link.cast::<ButtonBase>()?.Click(move |_, _| {
                contain("link.Click", || {
                    fire(&events, key, NativeValue::None);
                })
            })?;
            let (live, element) = Live::new(link, vec![click])?;
            Ok((LinkLive(live), element))
        }) else {
            return;
        };
        let shadow = &mut *live.shadow.borrow_mut();
        if changed(&mut shadow.title, self.title.clone()) {
            let result = (|| -> Result<()> {
                live.x
                    .cast::<ContentControl>()?
                    .SetContent(&text(&self.title)?)
            })();
            report("link.title", result);
        }
        sync_font_size(
            &live.control,
            &mut shadow.font,
            font_size_for(self.control_size),
        );
        sync_enabled(&live.control, &mut shadow.enabled, self.enabled);
        live.sync_name(self.accessible_label.as_ref(), &self.title);
        slot.on_change(ValueKind::None, self.activation());
    }
}

crate::core::element::hosted_element!(NativeLink);

impl NativeElement for NativeTabs {
    type Host = WinHost;

    fn layout(&self, window: &mut Window, cx: &mut App) -> Style {
        self.segmented().layout(window, cx)
    }

    fn paint(&mut self, slot: Slot, window: &mut Window, cx: &mut App) {
        self.as_segmented().paint(slot, window, cx);
    }
}

crate::core::element::hosted_element!(NativeTabs);
