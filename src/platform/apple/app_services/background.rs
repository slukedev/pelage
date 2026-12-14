//! What macOS and iOS share of background refresh: the hop to the main queue that every run
//! takes before it reaches the app's handler.

use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};

#[repr(C)]
struct DispatchQueue {
    _private: [u8; 0],
}

unsafe extern "C" {
    static _dispatch_main_q: DispatchQueue;
    fn dispatch_async_f(
        queue: *const DispatchQueue,
        context: *mut c_void,
        work: extern "C" fn(*mut c_void),
    );
}

type Work = Box<dyn FnOnce() + Send>;

extern "C" fn run_work(context: *mut c_void) {
    // SAFETY: `context` is the box `on_main` leaked, and the queue calls this once with it.
    let work = unsafe { Box::from_raw(context.cast::<Work>()) };
    let _ = catch_unwind(AssertUnwindSafe(work));
}

/// Runs `work` on the main thread, through the main dispatch queue, which runs before GPUI
/// does and with no window.
pub(crate) fn on_main(work: impl FnOnce() + Send + 'static) {
    let work: Box<Work> = Box::new(Box::new(work));
    // SAFETY: the main queue is a static that lives as long as the process; the context is
    // taken back once by `run_work`.
    unsafe {
        dispatch_async_f(
            std::ptr::addr_of!(_dispatch_main_q),
            Box::into_raw(work).cast(),
            run_work,
        );
    }
}
