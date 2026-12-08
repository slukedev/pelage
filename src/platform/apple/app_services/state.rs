//! What macOS and iOS share of the system state: `NSProcessInfo` for Low Power Mode and the
//! thermal state, each read again on its change notification, and an `NWPathMonitor` for the
//! network. The notifications and the monitor call back on queues of their own; the blocks only
//! read plain values and send them on, and a panic in one stops at the block's edge.

use std::ffi::{c_char, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr::NonNull;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject};
use objc2_foundation::{
    NSNotification, NSNotificationCenter, NSNotificationName, NSProcessInfo,
    NSProcessInfoPowerStateDidChangeNotification, NSProcessInfoThermalStateDidChangeNotification,
};

use super::state_rules::{network_state, thermal_state};
use crate::core::system::{PowerState, StateUpdate};
use crate::system::StateUpdates;

#[link(name = "Network", kind = "framework")]
unsafe extern "C" {
    fn nw_path_monitor_create() -> *mut c_void;
    fn nw_path_monitor_set_queue(monitor: *mut c_void, queue: *mut c_void);
    fn nw_path_monitor_set_update_handler(
        monitor: *mut c_void,
        handler: &block2::DynBlock<dyn Fn(*mut c_void)>,
    );
    fn nw_path_monitor_start(monitor: *mut c_void);
    fn nw_path_monitor_cancel(monitor: *mut c_void);
    fn nw_path_get_status(path: *mut c_void) -> i32;
    fn nw_path_is_expensive(path: *mut c_void) -> bool;
    fn nw_path_is_constrained(path: *mut c_void) -> bool;
    fn nw_release(object: *mut c_void);
}

unsafe extern "C" {
    fn dispatch_queue_create(label: *const c_char, attributes: *const c_void) -> *mut c_void;
    fn dispatch_release(object: *mut c_void);
}

fn low_power() -> StateUpdate {
    let enabled = NSProcessInfo::processInfo().isLowPowerModeEnabled();
    StateUpdate::Power(PowerState::new(Some(enabled), None))
}

fn thermal() -> StateUpdate {
    StateUpdate::Thermal(thermal_state(NSProcessInfo::processInfo().thermalState().0))
}

/// The observers and the path monitor; dropping them stops every report.
pub(crate) struct Watching {
    observers: Vec<Retained<ProtocolObject<dyn NSObjectProtocol>>>,
    monitor: *mut c_void,
    queue: *mut c_void,
}

impl Drop for Watching {
    fn drop(&mut self) {
        let center = NSNotificationCenter::defaultCenter();
        for observer in &self.observers {
            // SAFETY: each observer came from this center's addObserverForName.
            unsafe { center.removeObserver(AsRef::<AnyObject>::as_ref(&**observer)) };
        }
        // SAFETY: the monitor and queue were created in `watch` and are released once; a
        // cancelled monitor calls its handler no more.
        unsafe {
            nw_path_monitor_cancel(self.monitor);
            nw_release(self.monitor);
            dispatch_release(self.queue);
        }
    }
}

fn observe(
    name: &NSNotificationName,
    updates: &StateUpdates,
    read: fn() -> StateUpdate,
) -> Retained<ProtocolObject<dyn NSObjectProtocol>> {
    let updates = updates.clone();
    let block = RcBlock::new(move |_: NonNull<NSNotification>| {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            let _ = updates.unbounded_send(read());
        }));
    });
    // SAFETY: no object filter and no queue, so the block runs where the notification is
    // posted; it only reads NSProcessInfo, which is thread-safe, and sends.
    unsafe {
        NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
            Some(name),
            None,
            None,
            &block,
        )
    }
}

/// Starts watching and sends the current state at once.
pub(crate) fn watch(updates: StateUpdates) -> Watching {
    let _ = updates.unbounded_send(low_power());
    let _ = updates.unbounded_send(thermal());
    // SAFETY: the extern statics are constant notification names set by Foundation.
    let (power_name, thermal_name) = unsafe {
        (
            NSProcessInfoPowerStateDidChangeNotification,
            NSProcessInfoThermalStateDidChangeNotification,
        )
    };
    let observers = vec![
        observe(power_name, &updates, low_power),
        observe(thermal_name, &updates, thermal),
    ];
    let paths = updates;
    let handler = RcBlock::new(move |path: *mut c_void| {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            if path.is_null() {
                return;
            }
            // SAFETY: `path` is the live nw_path_t the monitor passes for the call.
            let state = unsafe {
                network_state(
                    nw_path_get_status(path),
                    nw_path_is_expensive(path),
                    nw_path_is_constrained(path),
                )
            };
            let _ = paths.unbounded_send(StateUpdate::Network(state));
        }));
    });
    // SAFETY: a serial queue and a monitor of our own, released by `Watching`; the handler is
    // copied by the monitor before the call returns, and the monitor answers on the queue.
    let (monitor, queue) = unsafe {
        let queue = dispatch_queue_create(c"dev.sluke.pelage.path".as_ptr(), std::ptr::null());
        let monitor = nw_path_monitor_create();
        nw_path_monitor_set_queue(monitor, queue);
        nw_path_monitor_set_update_handler(monitor, &handler);
        nw_path_monitor_start(monitor);
        (monitor, queue)
    };
    Watching {
        observers,
        monitor,
        queue,
    }
}
