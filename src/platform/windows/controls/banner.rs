//! A banner as an inline WinUI `InfoBar`: the severity's colour and icon, the title, and the
//! button as its action button. It cannot be closed from its own close button; the app hides it.

use gpui::{App, Pixels, Style, Window, px, relative, size};
use winui::bindings::{
    Button, ButtonBase, ContentControl, FrameworkElement, InfoBar, InfoBarSeverity, UIElement,
};
use winui::windows_core::{EventRevoker, Interface, Result};

use super::button::accent_style;
use crate::controls::{BannerSeverity, NativeBanner};
use crate::core::value::{NativeValue, ValueKind};
use crate::platform::windows::controls::{
    Live, NativeElement, Shared, WinHost, fire, measured, place, text,
};
use crate::platform::windows::surface::Slot;
use crate::platform::windows::xaml::{changed, contain, report};

#[derive(Default)]
struct BannerShadow {
    title: Option<String>,
    severity: Option<BannerSeverity>,
    button: Option<Option<(String, bool)>>,
    clicked: Option<EventRevoker>,
}

#[derive(Clone)]
struct Bar(Shared<InfoBar, BannerShadow>);

fn severity(severity: BannerSeverity) -> InfoBarSeverity {
    match severity {
        BannerSeverity::Informational => InfoBarSeverity::Informational,
        BannerSeverity::Success => InfoBarSeverity::Success,
        BannerSeverity::Warning => InfoBarSeverity::Warning,
        BannerSeverity::Error => InfoBarSeverity::Error,
    }
}

fn info_bar() -> Result<InfoBar> {
    let bar = InfoBar::new()?;
    bar.SetIsClosable(false)?;
    bar.SetIsOpen(true)?;
    Ok(bar)
}

fn action_button(label: &str, suggested: bool) -> Result<Button> {
    let button = Button::new()?;
    button.cast::<ContentControl>()?.SetContent(&text(label)?)?;
    if suggested {
        button
            .cast::<FrameworkElement>()?
            .SetStyle(accent_style().as_ref())?;
    }
    Ok(button)
}

/// The width the banner was last painted at, so its height can be measured for that width: an
/// `InfoBar` moves its button under the title when both no longer fit on one line.
fn last_width(banner: &NativeBanner, window: &mut Window, cx: &mut App) -> gpui::Entity<Pixels> {
    window.use_keyed_state((banner.id.clone(), "width"), cx, |_, _| px(0.))
}

impl NativeElement for NativeBanner {
    type Host = WinHost;

    fn layout(&self, window: &mut Window, cx: &mut App) -> Style {
        if !self.revealed {
            return Style {
                size: size(relative(1.).into(), px(0.).into()),
                ..Default::default()
            };
        }
        let width = f32::from(*last_width(self, window, cx).read(cx)).round();
        let inputs = (&self.title, &self.button, self.suggested, width.to_bits());
        let fallback = (width, if self.button.is_some() { 64. } else { 48. });
        let fitted = measured(window, cx, "InfoBar", inputs, fallback, || {
            let bar = info_bar()?;
            bar.SetTitle(&self.title)?;
            if let Some(label) = &self.button {
                bar.SetActionButton(&action_button(label, self.suggested)?)?;
            }
            if width > 0. {
                bar.cast::<FrameworkElement>()?.SetWidth(f64::from(width))?;
            }
            bar.cast()
        });
        Style {
            size: size(relative(1.).into(), fitted.size.height),
            ..Default::default()
        }
    }

    fn paint(&mut self, slot: Slot, window: &mut Window, cx: &mut App) {
        if !self.revealed {
            return;
        }
        let slot = crate::platform::windows::controls::snapped(slot, window);
        let width = last_width(self, window, cx);
        if *width.read(cx) != slot.bounds.size.width {
            width.update(cx, |width, _| *width = slot.bounds.size.width);
            window.refresh();
        }
        let Some(Bar(live)) = place(&slot, cx, "InfoBar", |_, _| {
            let bar = info_bar()?;
            let (live, element): (_, UIElement) = Live::new(bar, Vec::new())?;
            Ok((Bar(live), element))
        }) else {
            return;
        };
        let shadow = &mut *live.shadow.borrow_mut();
        if changed(&mut shadow.title, self.title.to_string()) {
            report("banner.title", live.x.SetTitle(&self.title));
        }
        if changed(&mut shadow.severity, self.severity) {
            report(
                "banner.severity",
                live.x.SetSeverity(severity(self.severity)),
            );
        }
        let button = self
            .button
            .as_ref()
            .map(|label| (label.to_string(), self.suggested));
        if changed(&mut shadow.button, button.clone()) {
            shadow.clicked = None;
            let result = match &button {
                Some((label, suggested)) => {
                    let events = slot.host.inspect(|surface, _| surface.events().clone());
                    let key = slot.key;
                    action_button(label, *suggested).and_then(|action| {
                        shadow.clicked =
                            Some(action.cast::<ButtonBase>()?.Click(move |_, _| {
                                contain("banner.action", || {
                                    fire(&events, key, NativeValue::None);
                                })
                            })?);
                        live.x.SetActionButton(&action)
                    })
                }
                None => live.x.SetActionButton(None::<&ButtonBase>),
            };
            report("banner.action", result);
        }
        live.sync_name(None, &self.title);
        slot.on_change(ValueKind::None, self.on_button.clone());
    }
}

crate::core::element::hosted_element!(NativeBanner);
