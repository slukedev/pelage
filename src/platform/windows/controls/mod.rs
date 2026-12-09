mod banner;
mod button;
mod composed;
mod link;
mod menu;
mod pickers;
mod range;
mod split_button;
mod text_field;
mod text_view;

use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;

use gpui::{App, SharedString, Window};
use winui::bindings::{AutomationProperties, Control, UIElement};
use winui::windows_core::{EventRevoker, Interface, Result};

use crate::core::a11y::titled_name;
use crate::core::value::{ControlSize, Layer, NativeDispatch, NativeHandler, NativeValue};
use crate::platform::windows::runtime;
use crate::platform::windows::surface::{Events, Slot};
use crate::platform::windows::xaml::{changed, report};

pub(crate) use crate::controls::with_width;
pub(crate) use crate::core::element::{NativeElement, snap_origin};
pub(crate) use crate::platform::windows::held::Held;
pub(crate) use crate::platform::windows::surface::{WinHost, measured};
pub(crate) use crate::platform::windows::xaml::text;

pub(crate) use menu::build_menu;

/// A live control, its typed XAML object, what was last written to it and its event subscriptions,
/// which end when the slot retires.
pub(crate) struct Live<X, S> {
    pub(crate) x: X,
    pub(crate) control: Control,
    pub(crate) shadow: RefCell<S>,
    name: RefCell<Option<SharedString>>,
    _events: Vec<EventRevoker>,
}

pub(crate) type Shared<X, S> = Rc<Live<X, S>>;

impl<X: Interface, S: Default> Live<X, S> {
    pub(crate) fn new(x: X, events: Vec<EventRevoker>) -> Result<(Shared<X, S>, UIElement)> {
        let control: Control = x.cast()?;
        let element: UIElement = x.cast()?;
        let live = Rc::new(Self {
            x,
            control,
            shadow: RefCell::new(S::default()),
            name: RefCell::default(),
            _events: events,
        });
        Ok((live, element))
    }
}

impl<X, S> Live<X, S> {
    /// Its UI Automation name: the app's, else its `title`, else its form row's.
    pub(crate) fn sync_name(&self, own: Option<&SharedString>, title: &str) {
        let wanted =
            titled_name(own, title).unwrap_or_else(|| SharedString::from(title.to_owned()));
        if changed(&mut self.name.borrow_mut(), wanted.clone()) {
            report(
                "control.name",
                AutomationProperties::SetName(&self.control, &wanted),
            );
        }
    }
}

impl<V: PartialEq + Clone + 'static> Held<V> {
    /// The app's handler, wrapped to settle the change it answers even when there is none.
    pub(crate) fn acking(&self, handler: Option<NativeHandler>) -> Option<NativeHandler> {
        let held = self.clone();
        Some(Rc::new(move |value, window, cx| {
            held.ack();
            if let Some(handler) = &handler {
                handler(value, window, cx);
            }
        }))
    }

    pub(crate) fn acking_dispatch(
        &self,
        handler: Option<NativeDispatch>,
    ) -> Option<NativeDispatch> {
        let held = self.clone();
        Some(Rc::new(move |value, window, cx| {
            held.ack();
            if let Some(handler) = &handler {
                handler(value, window, cx);
            }
        }))
    }
}

/// Claims the slot's island and its control, made by `make` the first time; `None` while WinUI is
/// unavailable or when the control could not be made.
pub(crate) fn place<T: Clone + 'static>(
    slot: &Slot,
    cx: &App,
    class: &'static str,
    make: impl FnOnce(&Events, u64) -> Result<(T, UIElement)>,
) -> Option<T> {
    if !runtime::ready(cx) {
        return None;
    }
    let key = slot.key;
    let placed =
        slot.host.claim(
            key,
            Layer::Above,
            None,
            slot.bounds,
            slot.mask,
            |surface| match make(surface.events(), key) {
                Ok((typed, element)) => (Some(typed), surface.element(element)),
                Err(error) => {
                    report(class, Err(error));
                    (None, crate::platform::windows::surface::Node::Inert)
                }
            },
        );
    slot.host.record(key);
    placed
}

/// Hands `value` to the slot's handler; `false` when it has none yet.
pub(crate) fn fire(events: &Events, key: u64, value: NativeValue) -> bool {
    events.fire(key, &value as &dyn Any)
}

pub(crate) fn sync_enabled(control: &Control, shadow: &mut Option<bool>, enabled: bool) {
    if changed(shadow, enabled) {
        report("control.enabled", control.SetIsEnabled(enabled));
    }
}

/// Fluent has one control size; the smaller ones step the text down as compact density does.
pub(crate) fn font_size_for(size: ControlSize) -> f64 {
    match size {
        ControlSize::Mini => 11.,
        ControlSize::Small => 12.,
        ControlSize::Regular => 14.,
        ControlSize::Large | ControlSize::ExtraLarge => 16.,
    }
}

pub(crate) fn sync_font_size(control: &Control, shadow: &mut Option<u64>, size: f64) {
    if changed(shadow, size.to_bits()) {
        report("control.font_size", control.SetFontSize(size));
    }
}

/// Runs `paint` with the window's scale, snapped as every hosted control is.
pub(crate) fn snapped<'a>(mut slot: Slot<'a>, window: &Window) -> Slot<'a> {
    snap_origin(&mut slot, window.scale_factor());
    slot
}
