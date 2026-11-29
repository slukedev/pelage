mod button;
mod composed;
mod menu;
mod pickers;
mod range;
mod text_field;

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui::{App, Window};
use winui::bindings::{Control, UIElement};
use winui::windows_core::{EventRevoker, Interface, Result};

use crate::core::value::{ControlSize, Layer, NativeDispatch, NativeHandler, NativeValue};
use crate::platform::windows::runtime;
use crate::platform::windows::surface::{Events, Slot};
use crate::platform::windows::xaml::{changed, report};

pub(crate) use crate::controls::with_width;
pub(crate) use crate::core::element::{NativeElement, snap_origin};
pub(crate) use crate::platform::windows::surface::{WinHost, measured};
pub(crate) use crate::platform::windows::xaml::text;

pub(crate) use menu::build_menu;

/// A live control, its typed XAML object, what was last written to it and its event subscriptions,
/// which end when the slot retires.
pub(crate) struct Live<X, S> {
    pub(crate) x: X,
    pub(crate) control: Control,
    pub(crate) shadow: RefCell<S>,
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
            _events: events,
        });
        Ok((live, element))
    }
}

/// The value a control shows, as last written or as the user left it.
///
/// An event that reports what was just written is its own echo and is dropped. A user change is
/// pending until its handler has run: until then the app's props still hold the old value, and
/// writing it back would undo the drag or eat the keystroke.
pub(crate) struct Held<V> {
    value: Rc<RefCell<Option<V>>>,
    pending: Rc<Cell<u32>>,
}

impl<V> Clone for Held<V> {
    fn clone(&self) -> Self {
        Self {
            value: self.value.clone(),
            pending: self.pending.clone(),
        }
    }
}

impl<V> Default for Held<V> {
    fn default() -> Self {
        Self {
            value: Rc::default(),
            pending: Rc::default(),
        }
    }
}

impl<V: PartialEq + Clone> Held<V> {
    /// Whether `want` must be written, recording it first so the event the write raises is
    /// recognised.
    pub(crate) fn write(&self, want: V) -> bool {
        self.pending.get() == 0 && changed(&mut self.value.borrow_mut(), want)
    }

    /// Whether `now` is the user's change rather than an echo; the control now shows it.
    pub(crate) fn user(&self, now: V) -> bool {
        let user = changed(&mut self.value.borrow_mut(), now);
        if user {
            self.pending.set(self.pending.get() + 1);
        }
        user
    }

    /// What the control shows after a change made in code that reports nothing.
    pub(crate) fn record(&self, now: V) {
        *self.value.borrow_mut() = Some(now);
    }

    pub(crate) fn forget(&self) {
        self.value.borrow_mut().take();
    }

    pub(crate) fn shows<R>(&self, check: impl FnOnce(Option<&V>) -> R) -> R {
        check(self.value.borrow().as_ref())
    }
}

impl<V: 'static> Held<V> {
    /// The app's handler, wrapped to settle the change it answers even when there is none.
    pub(crate) fn acking(&self, handler: Option<NativeHandler>) -> Option<NativeHandler> {
        let pending = self.pending.clone();
        Some(Rc::new(move |value, window, cx| {
            pending.set(pending.get().saturating_sub(1));
            if let Some(handler) = &handler {
                handler(value, window, cx);
            }
        }))
    }

    pub(crate) fn acking_dispatch(
        &self,
        handler: Option<NativeDispatch>,
    ) -> Option<NativeDispatch> {
        let pending = self.pending.clone();
        Some(Rc::new(move |value, window, cx| {
            pending.set(pending.get().saturating_sub(1));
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

pub(crate) fn fire(events: &Events, key: u64, value: NativeValue) {
    events.fire(key, &value as &dyn Any);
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
