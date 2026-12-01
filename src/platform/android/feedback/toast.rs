//! Toasts as Material 3's `Snackbar`: bottom centred above the navigation bar and the keyboard,
//! 16 dp from the edges, 600 dp wide at most, entering and leaving with the motion scheme. The
//! shared queue shows one at a time and times it; a swipe sideways or the close button dismisses
//! it, and its action runs and dismisses it. Timeouts stretch to the user's accessibility
//! "time to take action" when they set one (see `show_toast`).

use std::time::Duration;

use gpui::{
    AnyElement, App, ElementId, IntoElement, ParentElement, SharedString, Style, Styled, Window,
    div, px,
};

use crate::controls::toast::{ToastCallback, ToastView};
use crate::core::element::{NativeElement, hosted_element, snap_origin};
use crate::core::value::{NativeValue, ValueKind};
use crate::platform::android::batch::{Kind, Prop};
use crate::platform::android::host::{NativeHost, Slot, measured};
use crate::platform::android::system::tokens;

const SIDE: f32 = 16.;
const MAX_WIDTH: f32 = 600.;
/// One line of text: Material's 48 dp snackbar.
const FALLBACK_HEIGHT: f32 = 48.;

/// Channels the snackbar reports on.
const ACTION: u64 = 1;
const CLOSE: u64 = 2;

pub(crate) fn toast(view: ToastView, window: &mut Window, _: &mut App) -> AnyElement {
    let bottom = window.viewport_size().height - window.fully_visible_bounds().bottom();
    let width = (window.viewport_size().width - px(SIDE * 2.)).min(px(MAX_WIDTH));
    div()
        .w_full()
        .flex()
        .justify_center()
        .pb(bottom + px(SIDE))
        .child(NativeSnackbar {
            id: view.id,
            width: f32::from(width).max(0.),
            title: view.title,
            action: view.action,
            closable: view.closable,
            leaving: view.leaving.is_some(),
            on_action: Some(view.on_action),
            on_close: Some(view.on_close),
        })
        .into_any_element()
}

/// The time a toast stays, stretched to the user's accessibility timeout when that is longer.
pub(crate) fn toast_timeout(timeout: Duration, has_action: bool) -> Duration {
    tokens::recommended_timeout(timeout, has_action)
}

struct NativeSnackbar {
    id: ElementId,
    width: f32,
    title: SharedString,
    action: Option<SharedString>,
    closable: bool,
    leaving: bool,
    on_action: Option<ToastCallback>,
    on_close: Option<ToastCallback>,
}

impl NativeSnackbar {
    /// What its height depends on, for `Metrics`: width, flags, title and action.
    fn measure_key(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&self.width.to_le_bytes());
        bytes.push(u8::from(self.closable));
        for text in [self.title.as_ref(), self.action.as_deref().unwrap_or("")] {
            bytes.extend_from_slice(&(text.len() as u32).to_le_bytes());
            bytes.extend_from_slice(text.as_bytes());
        }
        bytes
    }
}

impl NativeElement for NativeSnackbar {
    type Host = NativeHost;

    fn layout(&self, window: &mut Window, _: &mut App) -> Style {
        measured(
            window,
            Kind::Snackbar,
            &self.measure_key(),
            (self.width, FALLBACK_HEIGHT),
        )
    }

    fn paint(&mut self, mut slot: Slot, window: &mut Window, _: &mut App) {
        snap_origin(&mut slot, window.scale_factor());
        let node = slot.place::<Self>(Kind::Snackbar);
        slot.host.props(node, |props| {
            props
                .str(Prop::Title, &self.title)
                .opt(Prop::Text, self.action.as_deref(), |p, prop, text| {
                    p.str(prop, text)
                })
                .bool(Prop::Activatable, self.closable)
                .bool(Prop::Leaving, self.leaving);
        });
        let callback = |run: Option<ToastCallback>| -> Option<crate::core::value::NativeHandler> {
            let run = run?;
            Some(std::rc::Rc::new(
                move |_: NativeValue, window: &mut Window, cx: &mut App| run(window, cx),
            ))
        };
        let key = slot.key;
        slot.host.on_change_channel(
            key,
            key ^ ACTION,
            ValueKind::None,
            callback(self.on_action.take()),
        );
        slot.host.on_change_channel(
            key,
            key ^ CLOSE,
            ValueKind::None,
            callback(self.on_close.take()),
        );
    }
}

hosted_element!(NativeSnackbar);
