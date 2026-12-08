//! A text view is a `TextBox` that accepts Return and wraps, which scrolls inside itself once
//! its text outgrows the lines it was given.

use gpui::{App, SharedString, Style, Window, relative};
use winui::bindings::{FrameworkElement, TextBox, TextWrapping};
use winui::windows_core::{Interface, Result};

use crate::controls::NativeTextView;
use crate::controls::text_view::{WIDTH, unix_lines};
use crate::core::value::{NativeValue, ValueKind};
use crate::platform::windows::controls::{
    Held, Live, NativeElement, Shared, WinHost, fire, font_size_for, measured, place, sync_enabled,
    sync_font_size, with_width,
};
use crate::platform::windows::surface::Slot;
use crate::platform::windows::xaml::{changed, contain, report};

/// Fluent's text box padding and border above and below the text, in epx.
const CHROME_HEIGHT: f32 = 12.;

#[derive(Default)]
struct ViewShadow {
    placeholder: Option<SharedString>,
    font: Option<u64>,
    read_only: Option<bool>,
    enabled: Option<bool>,
}

#[derive(Clone)]
struct ViewLive(Shared<TextBox, ViewShadow>, Held<String>);

fn make() -> Result<TextBox> {
    let text = TextBox::new()?;
    text.SetAcceptsReturn(true)?;
    text.SetTextWrapping(TextWrapping::Wrap)?;
    Ok(text)
}

impl NativeTextView {
    fn text_size(&self) -> f64 {
        self.font_size
            .map_or_else(|| font_size_for(self.control_size), f64::from)
    }
}

impl NativeElement for NativeTextView {
    type Host = WinHost;

    fn layout(&self, window: &mut Window, cx: &mut App) -> Style {
        let font = self.text_size();
        let lines = self.lines;
        // Fluent's body line is 20 epx at 14.
        let fallback = (
            WIDTH,
            (font as f32 * 20. / 14.) * lines as f32 + CHROME_HEIGHT,
        );
        let fitted = measured(
            window,
            cx,
            "TextBox.multiline",
            (font.to_bits(), lines),
            fallback,
            || {
                let text = make()?;
                text.cast::<winui::bindings::Control>()?.SetFontSize(font)?;
                // As many lines as it shows: the measure is their height.
                text.SetText(&vec!["Ag"; lines as usize].join("\r"))?;
                text.cast::<FrameworkElement>()?
                    .SetWidth(f64::from(WIDTH))?;
                text.cast()
            },
        );
        with_width(fitted, self.stretch.then(|| relative(1.).into()))
    }

    fn paint(&mut self, slot: Slot, window: &mut Window, cx: &mut App) {
        let slot = super::snapped(slot, window);
        let Some(ViewLive(live, held)) = place(&slot, cx, "TextBox.multiline", |events, key| {
            let text = make()?;
            let held = Held::default();
            let (events, user) = (events.clone(), held.clone());
            // The handler finds its box through the sender: one holding the box would keep both
            // alive forever.
            let changed_text = text.TextChanged(move |sender, _| {
                contain("text_view.TextChanged", || {
                    let now = sender
                        .as_ref()
                        .and_then(|sender| sender.cast::<TextBox>().ok())
                        .and_then(|text| text.Text().ok());
                    let Some(now) = now else {
                        return;
                    };
                    let now = unix_lines(&now).into_owned();
                    if user.user(now.clone()) {
                        user.sent(fire(&events, key, NativeValue::Text(now)));
                    }
                })
            })?;
            let (live, element) = Live::new(text, vec![changed_text])?;
            Ok((ViewLive(live, held), element))
        }) else {
            return;
        };

        let shadow = &mut *live.shadow.borrow_mut();
        if changed(&mut shadow.placeholder, self.placeholder.clone()) {
            report(
                "text_view.placeholder",
                live.x.SetPlaceholderText(&self.placeholder),
            );
        }
        sync_font_size(&live.control, &mut shadow.font, self.text_size());
        if changed(&mut shadow.read_only, !self.writable()) {
            report(
                "text_view.read_only",
                live.x.SetIsReadOnly(!self.writable()),
            );
        }
        // The app's text lags typing until each change's handler ran; see `Held`.
        if held.write(self.text.to_string()) {
            report("text_view.text", held.quiet(|| live.x.SetText(&self.text)));
        }
        sync_enabled(&live.control, &mut shadow.enabled, self.enabled);
        live.sync_name(self.accessible_label.as_ref(), "");
        slot.on_change(ValueKind::Text, held.acking(self.on_change.take()));
    }
}

crate::core::element::hosted_element!(NativeTextView);
