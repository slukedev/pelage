//! The scene's lifecycle for code outside GPUI's `App`, which has no lifecycle callback of its
//! own: every observer hears each phase the scene reports, on the main thread.

use gpui::AppLifecyclePhase;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use crate::hooks::Subscription;

type Observer = Rc<RefCell<dyn FnMut(AppLifecyclePhase)>>;

thread_local! {
    static PHASE: Cell<Option<AppLifecyclePhase>> = const { Cell::new(None) };
    static NEXT_ID: Cell<u64> = const { Cell::new(0) };
    static OBSERVERS: RefCell<Vec<(u64, Observer)>> = const { RefCell::new(Vec::new()) };
}

/// The phase the scene last reported, or `None` before it has reported one (no scene yet, or a
/// launch in the background for a refresh). Main thread only.
pub fn lifecycle_phase() -> Option<AppLifecyclePhase> {
    PHASE.get()
}

/// Calls `callback` on the main thread with each phase the scene reports, until the returned
/// subscription is dropped. Main thread only.
pub fn observe_lifecycle(callback: impl FnMut(AppLifecyclePhase) + 'static) -> Subscription {
    let id = NEXT_ID.get();
    NEXT_ID.set(id + 1);
    OBSERVERS.with_borrow_mut(|observers| {
        observers.push((id, Rc::new(RefCell::new(callback))));
    });
    Subscription(Some(Box::new(move || {
        let _ = OBSERVERS.try_with(|observers| {
            observers.borrow_mut().retain(|(each, _)| *each != id);
        });
    })))
}

/// Records `phase` and tells every observer; one may subscribe or unsubscribe as it is told.
pub(crate) fn changed(phase: AppLifecyclePhase) {
    PHASE.set(Some(phase));
    let observers: Vec<Observer> =
        OBSERVERS.with_borrow(|observers| observers.iter().map(|(_, each)| each.clone()).collect());
    for observer in observers {
        if let Ok(mut observer) = observer.try_borrow_mut() {
            observer(phase);
        }
    }
}
