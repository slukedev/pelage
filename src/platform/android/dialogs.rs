//! Android's file pickers, links and colour sheet.
//!
//! Files go through the Storage Access Framework only (no storage permission is ever asked
//! for): `OpenDocument`, `OpenMultipleDocuments` and `CreateDocument`. Kotlin opens each picked
//! document through `ContentResolver` and hands Rust its file descriptor, never a path another
//! app chose; Rust takes the descriptor and returns `/proc/self/fd/<n>`, a path the app reads
//! and writes with `std::fs`. The newest 32 picks stay open, as iOS keeps a picked file's
//! security scope; older ones are closed. A document with no seekable descriptor (some cloud
//! providers) is copied into the app's cache first and that copy's path is returned.
//!
//! Folders have no path an app can reach without broad storage access, which this framework
//! does not ask for, so picking one answers [`DialogError::Unavailable`].
//!
//! A request is written into the window's dialogs node on the next frame; Kotlin launches the
//! picker once per request and answers with one event. Links open in a Custom Tab.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::os::fd::{FromRawFd, OwnedFd};
use std::path::PathBuf;
use std::rc::Rc;

use futures_channel::oneshot;
use gpui::{App, AppContext, Hsla, Task, Window};

use crate::core::dialogs::{DialogError, OpenOptions, SaveOptions};
use crate::core::value::{NativeDispatch, hash_of};
use crate::platform::android::batch::{Kind, Prop, hsla_from_argb};
use crate::platform::android::host::{EventPayload, NativeEvent, NativeHost, NativeRead};
use crate::platform::android::picks::{Answer, Picked, parse, sanitize_name, types};

/// How many picked documents stay open.
const KEPT: usize = 32;

/// What Kotlin opens, by the `Style` prop.
const OPEN_ONE: i32 = 0;
const OPEN_MANY: i32 = 1;
const SAVE: i32 = 2;
const COLOR: i32 = 3;

struct Request {
    serial: i64,
    style: i32,
    types: Vec<String>,
    name: String,
    answer: oneshot::Sender<Answer>,
}

#[derive(Default)]
struct Dialogs {
    serial: i64,
    request: Option<Request>,
    wired: bool,
}

thread_local! {
    static DIALOGS: RefCell<HashMap<u64, Dialogs>> = RefCell::new(HashMap::new());
    /// The newest picks' descriptors, oldest first.
    static KEPT_FDS: RefCell<VecDeque<OwnedFd>> = const { RefCell::new(VecDeque::new()) };
}

fn node_key() -> u64 {
    hash_of("native-gpui.android.dialogs")
}

/// Queues a request for `window`, replacing (and cancelling) one still waiting, and asks GPUI
/// for the frame that writes it.
fn ask(
    window: &Window,
    cx: &App,
    style: i32,
    types: Vec<String>,
    name: String,
) -> oneshot::Receiver<Answer> {
    let (sender, receiver) = oneshot::channel();
    let id = window.window_handle().window_id().as_u64();
    DIALOGS.with_borrow_mut(|all| {
        let dialogs = all.entry(id).or_default();
        dialogs.serial += 1;
        if let Some(old) = dialogs.request.take() {
            let _ = old.answer.send(Ok(Vec::new()));
        }
        dialogs.request = Some(Request {
            serial: dialogs.serial,
            style,
            types,
            name,
            answer: sender,
        });
    });
    let handle = window.window_handle();
    cx.spawn(async move |cx| {
        let _ = cx.update_window(handle, |_, window, _| window.refresh());
    })
    .detach();
    receiver
}

pub(crate) fn open_files(
    window: &Window,
    cx: &App,
    options: OpenOptions,
) -> Task<Result<Vec<PathBuf>, DialogError>> {
    if options.directories {
        return Task::ready(Err(DialogError::Unavailable(
            "folders: Android gives apps no path to a picked folder".into(),
        )));
    }
    let style = if options.multiple {
        OPEN_MANY
    } else {
        OPEN_ONE
    };
    let answer = ask(window, cx, style, types(&options.filters), String::new());
    cx.foreground_executor().spawn(async move {
        let picked = answer.await.unwrap_or_else(|_| Ok(Vec::new()))?;
        Ok(picked
            .into_iter()
            .filter_map(|picked| match picked {
                Picked::Path(path) => Some(path),
                Picked::Color(_) => None,
            })
            .collect())
    })
}

pub(crate) fn save_file(
    window: &Window,
    cx: &App,
    options: SaveOptions,
) -> Task<Result<Option<PathBuf>, DialogError>> {
    let name = options
        .name
        .as_deref()
        .map(sanitize_name)
        .unwrap_or_default();
    let answer = ask(window, cx, SAVE, types(&options.filters), name);
    cx.foreground_executor().spawn(async move {
        let picked = answer.await.unwrap_or_else(|_| Ok(Vec::new()))?;
        Ok(picked.into_iter().find_map(|picked| match picked {
            Picked::Path(path) => Some(path),
            Picked::Color(_) => None,
        }))
    })
}

/// `url` already passed the app's scheme list; Android then refuses the schemes no app may
/// open from here (`intent:`, `file:`, `content:`, `javascript:`), parses it once more, and
/// opens web links in a Custom Tab.
pub(crate) fn open_url(_: &Window, _: &App, url: &str) -> Task<Result<(), DialogError>> {
    let scheme = url.split(':').next().unwrap_or_default();
    if gpui_android::open_url_allowing(url, &[scheme]) {
        Task::ready(Ok(()))
    } else {
        Task::ready(Err(DialogError::Failed("no app opened the link".into())))
    }
}

/// A Material colour sheet; `None` when it is dismissed.
pub(crate) fn pick_color(window: &Window, cx: &App) -> Task<Result<Option<Hsla>, DialogError>> {
    let answer = ask(window, cx, COLOR, Vec::new(), String::new());
    cx.foreground_executor().spawn(async move {
        let picked = answer.await.unwrap_or_else(|_| Ok(Vec::new()))?;
        Ok(picked.into_iter().find_map(|picked| match picked {
            Picked::Color(argb) => Some(hsla_from_argb(argb)),
            Picked::Path(_) => None,
        }))
    })
}

/// Writes `window`'s waiting request into its dialogs node, and routes Kotlin's answer.
pub(crate) fn sync(window: &mut Window, cx: &mut App) {
    let id = window.window_handle().window_id().as_u64();
    let state = DIALOGS.with_borrow_mut(|all| {
        let dialogs = all.get_mut(&id)?;
        let wire = !std::mem::replace(&mut dialogs.wired, true);
        let request = dialogs
            .request
            .as_ref()
            .map(|r| (r.serial, r.style, r.types.clone(), r.name.clone()));
        Some((wire, request))
    });
    let Some((wire, request)) = state else {
        return;
    };
    let host = NativeHost::get(window, cx);
    let key = node_key();
    let node = host.window_node(key, Kind::Dialogs);
    if wire {
        let read: NativeRead =
            Rc::new(|event: &NativeEvent| Box::new(event.clone()) as Box<dyn std::any::Any>);
        let answered: NativeDispatch = Rc::new(move |value, _, _| {
            let Ok(event) = value.downcast::<NativeEvent>() else {
                return;
            };
            if let EventPayload::Text(text) = event.payload {
                answer(id, &text);
            }
        });
        host.on_event_channel(key, key, read, Some(answered));
    }
    if let Some((serial, style, types, name)) = request {
        host.props(node, |props| {
            props
                .i32(Prop::Style, style)
                .strs(Prop::Items, &types)
                .str(Prop::Title, &name)
                .i64(Prop::OpenSerial, serial);
        });
    }
}

/// Kotlin's answer: the request's serial on the first line, then one line per pick. A serial
/// that is not the waiting request's is stale and ignored.
fn answer(window: u64, text: &str) {
    let mut lines = text.lines();
    let Some(serial) = lines.next().and_then(|line| line.parse::<i64>().ok()) else {
        return;
    };
    let request = DIALOGS.with_borrow_mut(|all| {
        let dialogs = all.get_mut(&window)?;
        if dialogs.request.as_ref()?.serial != serial {
            return None;
        }
        dialogs.request.take()
    });
    let picks: Vec<&str> = lines.collect();
    let answer = parse(&picks, &mut |fd| keep(fd));
    match request {
        Some(request) => {
            let _ = request.answer.send(answer);
        }
        // A stale answer's descriptors still close.
        None => drop(answer),
    }
}

/// Takes ownership of descriptor `fd` from Kotlin (which detached it) and returns its path,
/// closing the oldest kept pick beyond [`KEPT`]. A descriptor that is not open, or is one of the
/// standard streams, is refused.
fn keep(fd: i32) -> Option<PathBuf> {
    if fd <= 2 {
        return None;
    }
    let path = PathBuf::from(format!("/proc/self/fd/{fd}"));
    std::fs::symlink_metadata(&path).ok()?;
    // SAFETY: Kotlin detached this descriptor from its ParcelFileDescriptor and sent it here
    // once; nothing else in the process owns or closes it.
    let owned = unsafe { OwnedFd::from_raw_fd(fd) };
    KEPT_FDS.with_borrow_mut(|kept| {
        kept.push_back(owned);
        while kept.len() > KEPT {
            kept.pop_front();
        }
    });
    Some(path)
}
