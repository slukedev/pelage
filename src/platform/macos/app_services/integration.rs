//! The clipboard additions, the status item, Dock tile progress and the system state on macOS.
//!
//! - Secrets copied to the clipboard also carry `org.nspasteboard.ConcealedType`, which
//!   clipboard managers read as "do not keep"; files go on the pasteboard as file URLs.
//! - The status item is an `NSStatusItem` whose button shows the icon (a template when asked)
//!   and whose `NSMenu` sends each choice to a target object of ours. Without a menu, a click on
//!   the button sends [`TrayEvent::Activated`].
//! - Progress is a bar drawn over the app's icon in the Dock tile's content view.
//! - The system state adds the power source to what macOS and iOS share, from IOKit's power
//!   source notification.
//!
//! Everything here runs on the main thread, where GPUI calls in. The target's actions only send
//! events on a channel.

use std::cell::RefCell;
use std::ffi::{c_char, c_int, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};

use block2::RcBlock;
use gpui::{App, Task, Window};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject};
use objc2::{AnyThread, DefinedClass, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSControlStateValueOff, NSControlStateValueOn, NSImage, NSImageView, NSMenu,
    NSMenuItem, NSPasteboard, NSPasteboardTypeString, NSPasteboardWriting, NSProgressIndicator,
    NSProgressIndicatorStyle, NSStatusBar, NSStatusItem, NSVariableStatusItemLength, NSView,
};
use objc2_core_foundation::{CFRetained, CFString, CFType};
use objc2_foundation::{
    MainThreadMarker, NSArray, NSData, NSObject, NSPoint, NSRect, NSSize, NSString, NSURL,
};

use super::main_thread;
use crate::core::system::{
    ClipboardContent, ClipboardWrite, PowerState, StateUpdate, SystemError, TaskbarProgress, Tray,
    TrayEvent, TrayMenuItem,
};
use crate::platform::apple::app_services::state::{self as shared, Watching};
use crate::platform::apple::app_services::state_rules::on_battery;
use crate::platform::macos::appkit::guarded;
use crate::system::{PlatformTray, StateUpdates, StateWatch, TrayEvents};

/// The type clipboard managers read as "this is a secret": nspasteboard.org's convention,
/// honoured by Maccy, Paste, Alfred, 1Password and others.
const CONCEALED_TYPE: &str = "org.nspasteboard.ConcealedType";
/// The status item's icon height, in points: the menu bar's 22 points less its margins.
const STATUS_ICON_POINTS: f64 = 18.0;

pub(crate) fn write_clipboard(write: ClipboardWrite, cx: &App) -> Result<(), SystemError> {
    let sensitive = write.options().is_sensitive();
    let pasteboard = NSPasteboard::generalPasteboard();
    match write.into_content() {
        ClipboardContent::Files(paths) => {
            let urls: Vec<Retained<ProtocolObject<dyn NSPasteboardWriting>>> = paths
                .iter()
                .map(|path| {
                    let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
                    ProtocolObject::from_retained(url)
                })
                .collect();
            pasteboard.clearContents();
            if pasteboard.writeObjects(&NSArray::from_retained_slice(&urls)) {
                Ok(())
            } else {
                Err(SystemError::Failed(
                    "the pasteboard refused the files".into(),
                ))
            }
        }
        ClipboardContent::Text(text) | ClipboardContent::Url(text) if sensitive => {
            pasteboard.clearContents();
            // SAFETY: the extern static is a constant pasteboard type set by AppKit.
            let string_type = unsafe { NSPasteboardTypeString };
            let written = pasteboard
                .setData_forType(Some(&NSData::with_bytes(text.as_bytes())), string_type)
                && pasteboard
                    .setData_forType(Some(&NSData::new()), &NSString::from_str(CONCEALED_TYPE));
            if written {
                Ok(())
            } else {
                Err(SystemError::Failed(
                    "the pasteboard refused the text".into(),
                ))
            }
        }
        content => crate::system::write_with_gpui(content, cx),
    }
}

pub(crate) fn clipboard_change_count() -> Result<u64, SystemError> {
    let count = NSPasteboard::generalPasteboard().changeCount();
    Ok(count as u64)
}

struct TargetIvars {
    events: TrayEvents,
    /// Each menu row's action id by its tag, `None` for a separator.
    actions: RefCell<Vec<Option<String>>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NGTrayTarget"]
    #[ivars = TargetIvars]
    struct TrayTarget;

    impl TrayTarget {
        #[unsafe(method(ngTrayItem:))]
        fn chose(&self, sender: *mut NSMenuItem) {
            guarded(|| (), || {
                // SAFETY: AppKit passes the chosen live menu item, or nil.
                let Some(item) = (unsafe { sender.as_ref() }) else {
                    return;
                };
                let id = usize::try_from(item.tag())
                    .ok()
                    .and_then(|tag| self.ivars().actions.borrow().get(tag).cloned().flatten());
                if let Some(id) = id {
                    let _ = self.ivars().events.unbounded_send(TrayEvent::Action(id));
                }
            });
        }

        #[unsafe(method(ngTrayClick:))]
        fn clicked(&self, _sender: *mut AnyObject) {
            guarded(|| (), || {
                let _ = self.ivars().events.unbounded_send(TrayEvent::Activated);
            });
        }
    }

    unsafe impl NSObjectProtocol for TrayTarget {}
);

impl TrayTarget {
    fn new(events: TrayEvents, mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(TargetIvars {
            events,
            actions: RefCell::new(Vec::new()),
        });
        // SAFETY: NSObject's designated initializer on a freshly allocated instance.
        unsafe { msg_send![super(this), init] }
    }
}

struct MacTray {
    item: Retained<NSStatusItem>,
    target: Retained<TrayTarget>,
}

/// The icon as an `NSImage` sized for the menu bar, keeping its aspect ratio.
fn status_image(tray: &Tray) -> Result<Retained<NSImage>, SystemError> {
    let data = NSData::with_bytes(tray.icon().png_bytes());
    let image = NSImage::initWithData(NSImage::alloc(), &data).ok_or(SystemError::InvalidInput(
        "the tray icon is not a valid PNG",
    ))?;
    let size = image.size();
    if size.height > 0.0 {
        let scale = STATUS_ICON_POINTS / size.height;
        image.setSize(NSSize::new(size.width * scale, STATUS_ICON_POINTS));
    }
    image.setTemplate(tray.icon().is_template());
    Ok(image)
}

fn apply(
    tray: &Tray,
    item: &NSStatusItem,
    target: &TrayTarget,
    mtm: MainThreadMarker,
) -> Result<(), SystemError> {
    let image = status_image(tray)?;
    let button = item
        .button(mtm)
        .ok_or_else(|| SystemError::Unavailable("the status item's button".into()))?;
    button.setImage(Some(&image));
    let tooltip = tray.tooltip_text();
    button.setToolTip(
        (!tooltip.is_empty())
            .then(|| NSString::from_str(tooltip))
            .as_deref(),
    );
    // VoiceOver reads the image's description when the button has no title.
    if !tooltip.is_empty() {
        image.setAccessibilityDescription(Some(&NSString::from_str(tooltip)));
    }

    let rows = tray.menu_items();
    *target.ivars().actions.borrow_mut() = rows
        .iter()
        .map(|row| match row {
            TrayMenuItem::Action { id, .. } => Some(id.clone()),
            _ => None,
        })
        .collect();
    if rows.is_empty() {
        item.setMenu(None);
        // SAFETY: the target lives as long as the status item, and answers this selector.
        unsafe {
            button.setTarget(Some(target));
            button.setAction(Some(sel!(ngTrayClick:)));
        }
        return Ok(());
    }
    let menu = NSMenu::new(mtm);
    menu.setAutoenablesItems(false);
    for (index, row) in rows.iter().enumerate() {
        let entry = match row {
            TrayMenuItem::Action {
                title,
                enabled,
                checked,
                ..
            } => {
                // SAFETY: the selector is one the target implements; the key is empty.
                let entry = unsafe {
                    NSMenuItem::initWithTitle_action_keyEquivalent(
                        NSMenuItem::alloc(mtm),
                        &NSString::from_str(title),
                        Some(sel!(ngTrayItem:)),
                        &NSString::new(),
                    )
                };
                // SAFETY: the target outlives the menu, which the status item holds.
                unsafe { entry.setTarget(Some(target)) };
                entry.setTag(index as isize);
                entry.setEnabled(*enabled);
                entry.setState(if *checked {
                    NSControlStateValueOn
                } else {
                    NSControlStateValueOff
                });
                entry
            }
            _ => NSMenuItem::separatorItem(mtm),
        };
        menu.addItem(&entry);
    }
    item.setMenu(Some(&menu));
    Ok(())
}

pub(crate) fn show_tray(
    tray: Tray,
    events: TrayEvents,
    _: &App,
) -> Task<Result<Box<dyn PlatformTray>, SystemError>> {
    Task::ready(main_thread().and_then(|mtm| {
        let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
        let target = TrayTarget::new(events, mtm);
        if let Err(error) = apply(&tray, &item, &target, mtm) {
            NSStatusBar::systemStatusBar().removeStatusItem(&item);
            return Err(error);
        }
        Ok(Box::new(MacTray { item, target }) as Box<dyn PlatformTray>)
    }))
}

impl PlatformTray for MacTray {
    fn update(&self, tray: Tray, _: &App) -> Task<Result<(), SystemError>> {
        Task::ready(main_thread().and_then(|mtm| apply(&tray, &self.item, &self.target, mtm)))
    }
}

impl Drop for MacTray {
    fn drop(&mut self) {
        NSStatusBar::systemStatusBar().removeStatusItem(&self.item);
    }
}

/// The Dock tile shows the app's icon with a bar along its bottom while progress is shown. The
/// tile is a picture, redrawn only on `display`, so indeterminate progress, which would need
/// animation, shows nothing, as hidden does.
pub(crate) fn set_taskbar_progress(
    progress: TaskbarProgress,
    _: &Window,
    _: &App,
) -> Task<Result<(), SystemError>> {
    Task::ready(main_thread().map(|mtm| {
        let app = NSApplication::sharedApplication(mtm);
        let tile = app.dockTile();
        let Some(fraction) = progress.fraction() else {
            tile.setContentView(None);
            tile.display();
            return;
        };
        let size = tile.size();
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), size);
        let content = NSView::initWithFrame(NSView::alloc(mtm), frame);
        if let Some(icon) = app.applicationIconImage() {
            let image = NSImageView::imageViewWithImage(&icon, mtm);
            image.setFrame(frame);
            content.addSubview(&image);
        }
        let bar_frame = NSRect::new(
            NSPoint::new(size.width * 0.1, size.height * 0.08),
            NSSize::new(size.width * 0.8, size.height * 0.12),
        );
        let bar = NSProgressIndicator::initWithFrame(NSProgressIndicator::alloc(mtm), bar_frame);
        bar.setStyle(NSProgressIndicatorStyle::Bar);
        bar.setIndeterminate(false);
        bar.setMinValue(0.0);
        bar.setMaxValue(1.0);
        bar.setDoubleValue(fraction);
        content.addSubview(&bar);
        tile.setContentView(Some(&content));
        tile.display();
    }))
}

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOPSCopyPowerSourcesInfo() -> *mut CFType;
    fn IOPSGetProvidingPowerSourceType(snapshot: *const CFType) -> *const CFString;
}

unsafe extern "C" {
    fn notify_register_dispatch(
        name: *const c_char,
        token: *mut c_int,
        queue: *mut c_void,
        handler: &block2::DynBlock<dyn Fn(c_int)>,
    ) -> u32;
    fn notify_cancel(token: c_int) -> u32;
    fn dispatch_get_global_queue(identifier: isize, flags: usize) -> *mut c_void;
}

/// `kIOPSNotifyPowerSource`: posted when the Mac switches between battery and mains power.
const POWER_SOURCE_NOTIFICATION: &std::ffi::CStr = c"com.apple.system.powersources.source";

fn power_source() -> StateUpdate {
    // SAFETY: the snapshot is a +1 CFTypeRef released by `CFRetained`; the type string follows
    // the get rule and is read while the snapshot lives.
    let source = unsafe {
        let snapshot = IOPSCopyPowerSourcesInfo();
        let Some(snapshot) = std::ptr::NonNull::new(snapshot) else {
            return StateUpdate::Power(PowerState::default());
        };
        let snapshot = CFRetained::from_raw(snapshot);
        IOPSGetProvidingPowerSourceType(&*snapshot)
            .as_ref()
            .map(|source| source.to_string())
    };
    StateUpdate::Power(PowerState::new(
        None,
        source.as_deref().and_then(on_battery),
    ))
}

struct MacWatching {
    _shared: Watching,
    token: Option<c_int>,
}

impl Drop for MacWatching {
    fn drop(&mut self) {
        if let Some(token) = self.token {
            // SAFETY: `token` came from notify_register_dispatch and is cancelled once.
            unsafe { notify_cancel(token) };
        }
    }
}

pub(crate) fn watch_system_state(
    updates: StateUpdates,
    cx: &App,
) -> Result<StateWatch, SystemError> {
    let shared = shared::watch(updates.clone());
    let sources = updates.clone();
    let handler = RcBlock::new(move |_: c_int| {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            let _ = sources.unbounded_send(power_source());
        }));
    });
    let mut token: c_int = 0;
    // SAFETY: a static NUL-terminated name, a valid out pointer, a global queue that is never
    // released, and a block notify copies.
    let status = unsafe {
        notify_register_dispatch(
            POWER_SOURCE_NOTIFICATION.as_ptr(),
            &mut token,
            dispatch_get_global_queue(0, 0),
            &handler,
        )
    };
    // The first reading asks IOKit, so it is made off the main thread.
    cx.background_executor()
        .spawn(async move {
            let _ = updates.unbounded_send(power_source());
        })
        .detach();
    Ok(Box::new(MacWatching {
        _shared: shared,
        token: (status == 0).then_some(token),
    }))
}
