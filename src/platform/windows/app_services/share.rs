//! The share sheet through `IDataTransferManagerInterop`, and revealing a file through
//! `SHOpenFolderAndSelectItems`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::os::windows::ffi::OsStrExt;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use ::windows::ApplicationModel::DataTransfer::{DataRequestedEventArgs, DataTransferManager};
use ::windows::Foundation::{TypedEventHandler, Uri};
use ::windows::Storage::{IStorageItem, StorageFile};
use ::windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
};
use ::windows::Win32::UI::Shell::Common::ITEMIDLIST;
use ::windows::Win32::UI::Shell::{
    IDataTransferManagerInterop, ILFree, SHOpenFolderAndSelectItems, SHParseDisplayName,
};
use ::windows::core::{AgileReference, HSTRING, Interface, PCWSTR, Ref};
use futures::channel::oneshot;
use futures::future::{Either, select};
use gpui::{App, AppContext, Subscription, Task, Window};
use windows_collections::IIterable;

use super::{os_error, window_hwnd};
use crate::core::system::{RevealRequest, ShareOutcome, ShareRequest, SystemError};
use crate::platform::windows::app_services_rules::{share_content, strip_verbatim};

type Outcome = Result<ShareOutcome, SystemError>;

/// What the `DataRequested` handler puts in the package, made ready off the UI thread.
struct Prepared {
    title: HSTRING,
    text: Option<HSTRING>,
    web_link: Option<Uri>,
    /// `StorageFile` is not `Send`; an agile reference carries each to the UI thread.
    files: Vec<AgileReference<IStorageItem>>,
}

struct Pending {
    content: Prepared,
    done: oneshot::Sender<Outcome>,
}

type Slot = Arc<Mutex<Option<Pending>>>;

/// How long Windows has to ask for the content after the sheet is requested. It asks at once;
/// no request by then means no sheet will show.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// The handler a window's share registered, removed when that share settles, when the window
/// shares again, or when it closes.
struct Registration {
    manager: DataTransferManager,
    token: i64,
    slot: Slot,
}

thread_local! {
    static REGISTRATIONS: RefCell<HashMap<isize, Registration>> = RefCell::new(HashMap::new());
}

fn winrt(context: &str) -> impl FnOnce(::windows::core::Error) -> SystemError + '_ {
    move |error| os_error(context, error.code().0)
}

fn take<T>(slot: &Mutex<Option<T>>) -> Option<T> {
    slot.lock().unwrap_or_else(PoisonError::into_inner).take()
}

/// Removes the window's registration if it is still the one holding `slot`.
fn unregister(key: isize, slot: &Slot) {
    let registration =
        REGISTRATIONS.with_borrow_mut(|registrations| match registrations.get(&key) {
            Some(registration) if Arc::ptr_eq(&registration.slot, slot) => {
                registrations.remove(&key)
            }
            _ => None,
        });
    if let Some(registration) = registration {
        let _ = registration.manager.RemoveDataRequested(registration.token);
    }
}

/// A sheet that was asked for: the answer comes through `receiver`, and `closed` settles it
/// when the window closes before Windows asks for the content.
struct Started {
    key: isize,
    slot: Slot,
    receiver: oneshot::Receiver<Outcome>,
    closed: Subscription,
}

/// Resolves the items and opens the files off the UI thread, then shows the sheet for the
/// window. Windows says when the user picked a target (`ShareCompleted`) and, from Windows 10
/// 2004, when they dismissed the sheet (`ShareCanceled`); if neither comes before Windows lets go
/// of the package, the sheet was shown and the answer is `Shared`. When Windows does not ask for
/// the content within [`REQUEST_TIMEOUT`], or the window closes first, the answer is
/// `Unavailable`.
pub(super) fn share(
    request: ShareRequest,
    window: &Window,
    cx: &App,
) -> Task<Result<ShareOutcome, SystemError>> {
    let handle = window.window_handle();
    let title = crate::system::app_info().name;
    let background = cx.background_executor().clone();
    cx.spawn(async move |cx| {
        let content = background
            .spawn(async move { prepare(request, &title) })
            .await?;
        let Started {
            key,
            slot,
            receiver,
            closed,
        } = cx
            .update_window(handle, |_, window, cx| show(window, content, cx))
            .map_err(|_| SystemError::Unavailable("the window closed".to_owned()))??;
        let timeout = cx.background_executor().timer(REQUEST_TIMEOUT);
        let outcome = match select(receiver, timeout).await {
            Either::Left((outcome, _)) => outcome.unwrap_or(Ok(ShareOutcome::Shared)),
            Either::Right(((), receiver)) => match take(&slot) {
                Some(_) => Err(SystemError::Unavailable(
                    "the share sheet; Windows did not ask for the content".to_owned(),
                )),
                None => receiver.await.unwrap_or(Ok(ShareOutcome::Shared)),
            },
        };
        drop(closed);
        cx.update(|_| unregister(key, &slot));
        outcome
    })
}

fn prepare(request: ShareRequest, title: &str) -> Result<Prepared, SystemError> {
    let content = share_content(request.resolve()?);
    let web_link = content
        .web_link
        .map(|link| Uri::CreateUri(&HSTRING::from(link)).map_err(winrt("Uri")))
        .transpose()?;
    let files = content
        .files
        .iter()
        .map(|path| {
            let wide: Vec<u16> = path.as_os_str().encode_wide().collect();
            StorageFile::GetFileFromPathAsync(&HSTRING::from_wide(&strip_verbatim(&wide)))
                .and_then(|operation| operation.join())
                .and_then(|file| file.cast::<IStorageItem>())
                .and_then(|item| AgileReference::new(&item))
                .map_err(winrt("StorageFile.GetFileFromPathAsync"))
        })
        .collect::<Result<_, _>>()?;
    Ok(Prepared {
        title: HSTRING::from(title),
        text: content.text.map(HSTRING::from),
        web_link,
        files,
    })
}

fn show(window: &Window, content: Prepared, cx: &mut App) -> Result<Started, SystemError> {
    let hwnd = window_hwnd(window)?;
    let interop = ::windows::core::factory::<DataTransferManager, IDataTransferManagerInterop>()
        .map_err(winrt("DataTransferManager"))?;
    // SAFETY: `hwnd` is GPUI's live top-level window on this, its UI, thread.
    let manager: DataTransferManager =
        unsafe { interop.GetForWindow(hwnd) }.map_err(winrt("GetForWindow"))?;
    let key = hwnd.0 as isize;
    if let Some(previous) =
        REGISTRATIONS.with_borrow_mut(|registrations| registrations.remove(&key))
    {
        let _ = previous.manager.RemoveDataRequested(previous.token);
        if let Some(pending) = take(&previous.slot) {
            let _ = pending.done.send(Ok(ShareOutcome::Cancelled));
        }
    }

    let (done, receiver) = oneshot::channel();
    let slot: Slot = Arc::new(Mutex::new(Some(Pending { content, done })));
    let handler_slot = slot.clone();
    let token = manager
        .DataRequested(&TypedEventHandler::new(
            move |_, args: Ref<DataRequestedEventArgs>| {
                if let Some(pending) = take(&handler_slot) {
                    fill(args, pending);
                }
                Ok(())
            },
        ))
        .map_err(winrt("DataTransferManager.DataRequested"))?;
    REGISTRATIONS.with_borrow_mut(|registrations| {
        registrations.insert(
            key,
            Registration {
                manager: manager.clone(),
                token,
                slot: slot.clone(),
            },
        )
    });
    // SAFETY: as for GetForWindow.
    if let Err(error) = unsafe { interop.ShowShareUIForWindow(hwnd) } {
        unregister(key, &slot);
        take(&slot);
        return Err(os_error("ShowShareUIForWindow", error.code().0));
    }
    let window_id = window.window_handle().window_id();
    let closing_slot = slot.clone();
    let closed = cx.on_window_closed(move |_, closed| {
        if closed != window_id {
            return;
        }
        if let Some(pending) = take(&closing_slot) {
            let _ = pending.done.send(Err(SystemError::Unavailable(
                "the window closed".to_owned(),
            )));
        }
        unregister(key, &closing_slot);
    });
    Ok(Started {
        key,
        slot,
        receiver,
        closed,
    })
}

/// Fills the package Windows asked for and listens for how the share ends.
fn fill(args: Ref<DataRequestedEventArgs>, pending: Pending) {
    let Pending { content, done } = pending;
    let done = Arc::new(Mutex::new(Some(done)));
    let finish = |done: &Mutex<Option<oneshot::Sender<Outcome>>>, outcome: Outcome| {
        if let Some(sender) = take(done) {
            let _ = sender.send(outcome);
        }
    };
    let filled = (|| -> ::windows::core::Result<()> {
        let data = args.ok()?.Request()?.Data()?;
        data.Properties()?.SetTitle(&content.title)?;
        if let Some(text) = &content.text {
            data.SetText(text)?;
        }
        if let Some(link) = &content.web_link {
            data.SetWebLink(link)?;
        }
        if !content.files.is_empty() {
            let items = content
                .files
                .iter()
                .map(|file| file.resolve().map(Some))
                .collect::<::windows::core::Result<Vec<_>>>()?;
            data.SetStorageItems(&IIterable::<IStorageItem>::from(items), true)?;
        }
        let completed = done.clone();
        data.ShareCompleted(&TypedEventHandler::new(move |_, _| {
            finish(&completed, Ok(ShareOutcome::Shared));
            Ok(())
        }))?;
        let cancelled = done.clone();
        // Windows 10 2004 and later; before it a dismissed sheet reads as shared.
        let _ = data.ShareCanceled(&TypedEventHandler::new(move |_, _| {
            finish(&cancelled, Ok(ShareOutcome::Cancelled));
            Ok(())
        }));
        Ok(())
    })();
    if let Err(error) = filled {
        finish(&done, Err(os_error("DataRequested", error.code().0)));
    }
}

/// Opens the folder holding the file and selects it, on a thread of its own in a single-threaded
/// apartment, as the shell asks.
pub(super) fn reveal(request: RevealRequest, cx: &App) -> Task<Result<(), SystemError>> {
    cx.background_executor().spawn(async move {
        let path = request.resolve()?;
        let wide: Vec<u16> = path.as_os_str().encode_wide().collect();
        let mut wide = strip_verbatim(&wide);
        wide.push(0);
        let (done, answer) = oneshot::channel();
        std::thread::Builder::new()
            .name("native-gpui reveal".to_owned())
            .spawn(move || {
                let _ = done.send(open_and_select(&wide));
            })
            .map_err(|_| SystemError::Failed("could not start the reveal thread".to_owned()))?;
        answer
            .await
            .unwrap_or_else(|_| Err(SystemError::Failed("the reveal thread stopped".to_owned())))
    })
}

fn open_and_select(path: &[u16]) -> Result<(), SystemError> {
    // SAFETY: this thread is new and joins an apartment once, left below.
    let joined = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
    let result = (|| {
        let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
        // SAFETY: `path` is NUL-terminated and lives through the call, which stores an ID list
        // in `pidl` for the caller to free.
        unsafe { SHParseDisplayName(PCWSTR(path.as_ptr()), None, &mut pidl, 0, None) }
            .map_err(|error| os_error("SHParseDisplayName", error.code().0))?;
        if pidl.is_null() {
            return Err(SystemError::Failed(
                "SHParseDisplayName gave no item".to_owned(),
            ));
        }
        // SAFETY: `pidl` is the full ID list of one item, which the call opens and selects.
        let opened = unsafe { SHOpenFolderAndSelectItems(pidl, None, 0) }
            .map_err(|error| os_error("SHOpenFolderAndSelectItems", error.code().0));
        // SAFETY: `pidl` came from SHParseDisplayName and is freed once.
        unsafe { ILFree(Some(pidl)) };
        opened
    })();
    if joined.is_ok() {
        // SAFETY: balances the successful CoInitializeEx above on the same thread.
        unsafe { CoUninitialize() };
    }
    result
}
