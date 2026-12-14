//! The activity's lifecycle for code outside GPUI's `App`, which has no lifecycle callback of
//! its own.

use gpui::AppLifecyclePhase;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

type Observer = Rc<dyn Fn(AppLifecyclePhase)>;

thread_local! {
    static PHASE: Cell<Option<AppLifecyclePhase>> = const { Cell::new(None) };
    static OBSERVER: RefCell<Option<Observer>> = const { RefCell::new(None) };
}

/// The phase the current activity last reported, or `None` before one has. Main thread only.
pub fn lifecycle_phase() -> Option<AppLifecyclePhase> {
    PHASE.get()
}

/// Calls `observer` with each phase the current activity reports, replacing an earlier observer,
/// from inside the JNI call that delivered it: the observer must only schedule work, never call
/// into GPUI. `None` stops observing. Main thread only.
pub fn observe_lifecycle(observer: Option<Box<dyn Fn(AppLifecyclePhase)>>) {
    OBSERVER.with_borrow_mut(|slot| *slot = observer.map(Rc::from));
}

pub(crate) fn changed(phase: AppLifecyclePhase) {
    PHASE.set(Some(phase));
    let observer = OBSERVER.with_borrow(Clone::clone);
    if let Some(observer) = observer {
        observer(phase);
    }
}
