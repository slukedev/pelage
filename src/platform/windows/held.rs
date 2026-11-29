use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// The value a control shows, as last written or as the user left it.
///
/// An event that reports what was just written is its own echo and is dropped, and so is any event
/// raised while code writes to the control ([`Held::quiet`]): XAML clamps a value into a new range
/// and reports that as a change. A user change is pending from the moment it is dispatched until
/// its handler has run: until then the app's props still hold the old value, and writing it back
/// would undo the drag or eat the keystroke. A change nobody receives is never pending.
pub(crate) struct Held<V> {
    value: Rc<RefCell<Option<V>>>,
    pending: Rc<Cell<u32>>,
    writing: Rc<Cell<bool>>,
}

impl<V> Clone for Held<V> {
    fn clone(&self) -> Self {
        Self {
            value: self.value.clone(),
            pending: self.pending.clone(),
            writing: self.writing.clone(),
        }
    }
}

impl<V> Default for Held<V> {
    fn default() -> Self {
        Self {
            value: Rc::default(),
            pending: Rc::default(),
            writing: Rc::default(),
        }
    }
}

impl<V: PartialEq + Clone> Held<V> {
    /// Whether `want` must be written, recording it first so the event the write raises is
    /// recognised. Make the write inside [`Held::quiet`].
    pub(crate) fn write(&self, want: V) -> bool {
        self.pending.get() == 0 && replace(&mut self.value.borrow_mut(), want)
    }

    /// Runs code that writes to the control; what it reports meanwhile is recorded, not the user's.
    pub(crate) fn quiet<R>(&self, write: impl FnOnce() -> R) -> R {
        let outer = self.writing.replace(true);
        let result = write();
        self.writing.set(outer);
        result
    }

    /// Whether `now` is the user's change rather than an echo; the control now shows it.
    pub(crate) fn user(&self, now: V) -> bool {
        if self.writing.get() {
            self.record(now);
            return false;
        }
        replace(&mut self.value.borrow_mut(), now)
    }

    /// The user's change was handed to a handler (`dispatched`), which acknowledges it once run.
    pub(crate) fn sent(&self, dispatched: bool) {
        if dispatched {
            self.pending.set(self.pending.get().saturating_add(1));
        }
    }

    /// A handler ran for a change [`Held::sent`] counted.
    pub(crate) fn ack(&self) {
        self.pending.set(self.pending.get().saturating_sub(1));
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

fn replace<T: PartialEq>(slot: &mut Option<T>, want: T) -> bool {
    if slot.as_ref() == Some(&want) {
        return false;
    }
    *slot = Some(want);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A control whose value XAML clamps into its range, reporting each change synchronously, as a
    /// `RangeBase` does.
    struct Range {
        held: Held<i32>,
        value: i32,
        range: (i32, i32),
        sent: Vec<i32>,
        handler: bool,
    }

    impl Range {
        fn new() -> Self {
            Self {
                held: Held::default(),
                value: 0,
                range: (0, 100),
                sent: Vec::new(),
                handler: false,
            }
        }

        fn set(&mut self, value: i32) {
            let value = value.clamp(self.range.0, self.range.1);
            if value != self.value {
                self.value = value;
                self.changed(value);
            }
        }

        fn changed(&mut self, value: i32) {
            if self.held.user(value) {
                self.sent.push(value);
                self.held.sent(self.handler);
            }
        }

        /// One paint: range first, then the app's value, then the handler is registered.
        fn paint(&mut self, range: (i32, i32), app: i32) {
            let held = self.held.clone();
            held.quiet(|| {
                if self.range != range {
                    held.forget();
                    self.range = range;
                    let clamped = self.value;
                    self.set(clamped);
                }
                if held.write(app) {
                    self.set(app);
                }
            });
            self.handler = true;
        }

        fn drag(&mut self, value: i32) {
            self.set(value);
        }

        fn handled(&mut self) {
            self.held.ack();
        }
    }

    #[test]
    fn a_range_that_clamps_the_value_on_first_paint_is_not_a_user_change() {
        let mut slider = Range::new();
        slider.paint((10, 20), 15);
        assert!(slider.sent.is_empty());
        assert_eq!(slider.value, 15);
        slider.paint((10, 20), 12);
        assert_eq!(
            slider.value, 12,
            "the app's later values still reach the control"
        );
    }

    #[test]
    fn a_change_of_range_in_code_reports_nothing() {
        let mut slider = Range::new();
        slider.paint((0, 100), 80);
        slider.paint((0, 50), 50);
        assert!(slider.sent.is_empty());
        assert_eq!(slider.value, 50);
    }

    #[test]
    fn the_app_value_waits_for_the_handler_of_a_drag() {
        let mut slider = Range::new();
        slider.paint((0, 100), 40);
        slider.drag(60);
        assert_eq!(slider.sent, [60]);
        slider.paint((0, 100), 40);
        assert_eq!(slider.value, 60, "a stale app value does not undo the drag");
        slider.handled();
        slider.paint((0, 100), 60);
        assert_eq!(slider.value, 60);
        slider.paint((0, 100), 30);
        assert_eq!(slider.value, 30);
    }

    #[test]
    fn a_change_with_no_receiver_is_never_pending() {
        let mut slider = Range::new();
        slider.drag(70);
        assert_eq!(slider.sent, [70]);
        slider.paint((0, 100), 10);
        assert_eq!(slider.value, 10);
    }

    #[test]
    fn an_echo_of_a_write_is_dropped() {
        let held = Held::default();
        assert!(held.write(5));
        assert!(!held.user(5));
        assert!(held.user(6));
        assert!(!held.write(6), "the app catching up writes nothing");
    }

    #[test]
    fn quiet_nests() {
        let held: Held<i32> = Held::default();
        held.quiet(|| {
            held.quiet(|| assert!(!held.user(1)));
            assert!(!held.user(2));
        });
        assert!(held.user(3));
        assert_eq!(held.shows(|shown| shown.copied()), Some(3));
    }
}
