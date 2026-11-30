use std::cell::{Cell, RefCell};

use windows::Win32::UI::WindowsAndMessaging::MSG;

type MessageFilter = Box<dyn FnMut(&MSG) -> bool>;

thread_local! {
    static FILTER: RefCell<Option<MessageFilter>> = const { RefCell::new(None) };
    static GENERATION: Cell<u64> = const { Cell::new(0) };
}

/// Sets the filter that the message loops on this thread offer every message to before GPUI
/// translates and dispatches it, and returns the previous one. Returning `true` means the filter
/// handled the message, which is then neither translated nor dispatched.
///
/// Call it on the thread that runs the application. A message pumped while the filter is running
/// skips it.
pub fn set_message_filter(filter: MessageFilter) -> Option<MessageFilter> {
    replace(Some(filter))
}

/// Removes the filter set with [`set_message_filter`] on this thread and returns it.
pub fn clear_message_filter() -> Option<MessageFilter> {
    replace(None)
}

fn replace(filter: Option<MessageFilter>) -> Option<MessageFilter> {
    GENERATION.set(GENERATION.get().wrapping_add(1));
    FILTER.replace(filter)
}

/// The filter is taken out while it runs, so it can set or clear itself and pump messages.
pub(crate) fn filter_message(msg: &MSG) -> bool {
    let Some(mut filter) = FILTER.take() else {
        return false;
    };
    let generation = GENERATION.get();
    let handled = filter(msg);
    if GENERATION.get() == generation {
        FILTER.set(Some(filter));
    }
    handled
}
