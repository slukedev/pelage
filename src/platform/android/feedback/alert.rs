//! Alerts as Material 3's `AlertDialog`, one at a time per window: a second waits for the first
//! to close. The dialog is a node the root places each frame, so it rides the same batch as the
//! controls; a window moved to a new activity sends it again, and a window that closes drops it
//! and answers `None`.

use std::collections::{HashMap, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

use futures_channel::oneshot;
use gpui::{App, Bounds, Global, Task, Window, WindowId};

use crate::controls::alert::{Alert, AlertStyle};
use crate::core::value::{Layer, NativeValue, ValueKind};
use crate::platform::android::batch::{Kind, Prop};
use crate::platform::android::host::NativeHost;
use crate::platform::android::rules::{alert_cancel_display, alert_order, alert_role_name};

/// The channel Back and a tap outside report on; the chosen button comes on channel 0.
const DISMISS: u64 = 1;

struct Pending {
    alert: Alert,
    answer: oneshot::Sender<Option<usize>>,
}

struct Shown {
    serial: u64,
    pending: Pending,
}

#[derive(Default)]
struct WindowAlerts {
    shown: Option<Shown>,
    waiting: VecDeque<Pending>,
}

#[derive(Default)]
struct Alerts {
    windows: HashMap<WindowId, WindowAlerts>,
    serial: u64,
    hooked: bool,
}

impl Global for Alerts {}

pub(crate) fn present_alert(
    alert: Alert,
    window: &mut Window,
    cx: &mut App,
) -> Task<Option<usize>> {
    let (answer, answered) = oneshot::channel();
    let id = window.window_handle().window_id();
    let alerts = cx.default_global::<Alerts>();
    if !std::mem::replace(&mut alerts.hooked, true) {
        // The window's queue goes with it, and every sender in it answers `None`.
        cx.on_window_closed(|cx, closed| {
            if cx.has_global::<Alerts>() {
                cx.global_mut::<Alerts>().windows.remove(&closed);
            }
        })
        .detach();
    }
    let alerts = cx.global_mut::<Alerts>();
    let serial = alerts.serial + 1;
    let queue = alerts.windows.entry(id).or_default();
    let pending = Pending { alert, answer };
    if queue.shown.is_none() {
        queue.shown = Some(Shown { serial, pending });
        alerts.serial = serial;
    } else {
        queue.waiting.push_back(pending);
    }
    window.refresh();
    cx.foreground_executor()
        .spawn(async move { answered.await.ok().flatten() })
}

/// Places the window's shown alert, if any; called by `native_root` every frame.
pub(crate) fn paint(window: &mut Window, cx: &mut App) {
    let id = window.window_handle().window_id();
    let Some((serial, alert)) = cx.try_global::<Alerts>().and_then(|alerts| {
        let shown = alerts.windows.get(&id)?.shown.as_ref()?;
        Some((shown.serial, shown.pending.alert.clone()))
    }) else {
        return;
    };
    let key = key(serial);
    let buttons = alert.resolved_buttons();
    let roles: Vec<_> = buttons.iter().map(|(_, role)| *role).collect();
    let order = alert_order(&roles);
    let labels: Vec<&str> = order.iter().map(|i| buttons[*i].0.as_ref()).collect();
    let role_names: Vec<&str> = order.iter().map(|i| alert_role_name(roles[*i])).collect();
    let cancel = alert_cancel_display(&roles, &order);
    let bounds = Bounds::new(gpui::Point::default(), window.viewport_size());
    let host = NativeHost::get(window, cx);
    let node = host.place::<Alert>(key, Kind::Alert, Layer::Above, bounds, bounds);
    host.props(node, |props| {
        props
            .str(Prop::Title, &alert.title)
            .opt(
                Prop::Description,
                alert.message.as_deref(),
                |p, prop, text| p.str(prop, text),
            )
            .strs(Prop::Items, &labels)
            .strs(Prop::ButtonRoles, &role_names)
            .i32(Prop::CancelIndex, cancel.map_or(-1, |at| at as i32))
            .i32(
                Prop::Style,
                match alert.style {
                    AlertStyle::Informational => 0,
                    AlertStyle::Warning => 1,
                    AlertStyle::Critical => 2,
                },
            );
    });
    let order = Rc::new(order);
    let keys = alert.keys();
    host.on_change_channel(
        key,
        key,
        ValueKind::Int,
        Some(Rc::new(move |value, window, cx| {
            let chosen = match value {
                NativeValue::Int(at) => usize::try_from(at)
                    .ok()
                    .and_then(|at| order.get(at).copied()),
                _ => None,
            };
            resolve(serial, chosen, window, cx);
        })),
    );
    host.on_change_channel(
        key,
        key ^ DISMISS,
        ValueKind::None,
        Some(Rc::new(move |_, window, cx| {
            resolve(serial, keys.cancel, window, cx)
        })),
    );
}

fn key(serial: u64) -> u64 {
    let mut hasher = DefaultHasher::new();
    ("ng-alert", serial).hash(&mut hasher);
    hasher.finish()
}

/// Answers alert `serial` if it is still the one shown, and shows the next waiting.
fn resolve(serial: u64, chosen: Option<usize>, window: &mut Window, cx: &mut App) {
    let id = window.window_handle().window_id();
    if !cx.has_global::<Alerts>() {
        return;
    }
    let alerts = cx.global_mut::<Alerts>();
    let next_serial = alerts.serial + 1;
    let Some(queue) = alerts.windows.get_mut(&id) else {
        return;
    };
    if queue
        .shown
        .as_ref()
        .is_none_or(|shown| shown.serial != serial)
    {
        return;
    }
    let shown = queue.shown.take().expect("checked above");
    let _ = shown.pending.answer.send(chosen);
    if let Some(pending) = queue.waiting.pop_front() {
        queue.shown = Some(Shown {
            serial: next_serial,
            pending,
        });
        alerts.serial = next_serial;
    }
    window.refresh();
}
