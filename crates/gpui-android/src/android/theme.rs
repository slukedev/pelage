//! The system theme as Kotlin's `ThemeWriter` reports it: one opaque record (light or dark, the
//! dynamic colour scheme, contrast, animation scale, font scale, accessibility timeouts) that
//! the realizer decodes. Kept here because it can arrive before GPUI starts.

use std::{cell::RefCell, rc::Rc};

/// Far more than a record needs; a larger one is refused rather than copied.
const MAX_RECORD: usize = 4096;

type Observer = Rc<dyn Fn(&[u8])>;

thread_local! {
    static RECORD: RefCell<Option<Rc<[u8]>>> = const { RefCell::new(None) };
    static OBSERVER: RefCell<Option<Observer>> = const { RefCell::new(None) };
}

/// The latest record Kotlin sent, if any. Main thread only.
pub fn theme_record() -> Option<Rc<[u8]>> {
    RECORD.with_borrow(Clone::clone)
}

/// Calls `observer` with every record that differs from the one before, from inside the JNI
/// call that delivered it: the observer must only schedule work, never call into GPUI.
pub fn observe_theme(observer: impl Fn(&[u8]) + 'static) {
    OBSERVER.with_borrow_mut(|slot| *slot = Some(Rc::new(observer)));
}

pub(crate) fn deliver(bytes: &[u8]) {
    if bytes.len() > MAX_RECORD {
        log::error!("nativeTheme: a {} byte record is too large", bytes.len());
        return;
    }
    let changed = RECORD.with_borrow_mut(|record| {
        if record.as_deref() == Some(bytes) {
            return false;
        }
        *record = Some(Rc::from(bytes));
        true
    });
    if !changed {
        return;
    }
    let observer = OBSERVER.with_borrow(Clone::clone);
    if let Some(observer) = observer {
        observer(bytes);
    }
}
