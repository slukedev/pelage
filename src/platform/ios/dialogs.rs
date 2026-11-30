//! iOS dialogs: the Files picker for open and save, the system colour picker, and links through
//! `UIApplication`. Every dialog answers exactly once; a dismissal is an empty answer.
//!
//! Picked files stay where they are: their security scope is opened for the app and held, the
//! most recent [`HELD_SCOPES`] at a time, so the app can read and write them by path.
//!
//! Saving has two forms. [`save_file_with`] writes the app's bytes to a file of their own in the
//! app's `tmp` off the main thread, exports a copy of it wherever the user picks, and deletes it.
//! [`save_file`] predates it and keeps its behaviour: it exports an empty placeholder, moved to
//! where the user puts it, and answers its new path for the app to write within that file's
//! held security scope.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use block2::RcBlock;
use futures_channel::oneshot;
use gpui::{App, Hsla, Rgba, Task, Window};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool, NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadOnly, Message, define_class, msg_send};
use objc2_foundation::{MainThreadMarker, NSArray, NSDictionary, NSObject, NSString, NSURL};
use objc2_ui_kit::{
    UIAdaptivePresentationControllerDelegate, UIApplication, UIColor, UIColorPickerViewController,
    UIColorPickerViewControllerDelegate, UIDocumentPickerDelegate, UIDocumentPickerViewController,
    UIPresentationController, UIViewController,
};

use crate::core::dialogs::{DialogError, OpenOptions, SaveOptions};
use crate::platform::ios::feedback::presenter;
use crate::platform::ios::rules::{TypeQuery, save_name, staging, type_queries};
use crate::platform::ios::uikit::{gpui_view, guarded};

/// Picked files whose security scope stays open, newest last; the oldest closes beyond this.
const HELD_SCOPES: usize = 32;

thread_local! {
    static SCOPES: RefCell<VecDeque<Retained<NSURL>>> = const { RefCell::new(VecDeque::new()) };
    /// Each dialog's delegate, which UIKit holds weakly, kept until the dialog answers.
    static LIVE: RefCell<Vec<Retained<Delegate>>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn open_files(
    window: &Window,
    cx: &App,
    options: OpenOptions,
) -> Task<Result<Vec<PathBuf>, DialogError>> {
    let Some(mtm) = MainThreadMarker::new() else {
        return Task::ready(Ok(Vec::new()));
    };
    let types = if options.directories {
        vec![ut_type("public.folder", None)]
    } else {
        let queries = type_queries(&options.filters);
        let named: Vec<_> = queries.iter().filter_map(content_type).collect();
        if named.is_empty() {
            vec![ut_type("public.item", None)]
        } else {
            named.into_iter().map(Some).collect()
        }
    };
    let types: Vec<Retained<AnyObject>> = types.into_iter().flatten().collect();
    if types.is_empty() {
        return Task::ready(Err(DialogError::Unavailable(
            "UniformTypeIdentifiers".into(),
        )));
    }
    let types = NSArray::from_retained_slice(&types);
    // SAFETY: `initForOpeningContentTypes:asCopy:` takes an array of `UTType` and a BOOL.
    let picker: Retained<UIDocumentPickerViewController> = unsafe {
        msg_send![
            UIDocumentPickerViewController::alloc(mtm),
            initForOpeningContentTypes: &*types,
            asCopy: false
        ]
    };
    picker.setAllowsMultipleSelection(options.multiple);
    let picked = present_picker(window, &picker, mtm);
    cx.spawn(async move |_| Ok(picked.await.unwrap_or_default()))
}

pub(crate) fn save_file(
    window: &Window,
    cx: &App,
    options: SaveOptions,
) -> Task<Result<Option<PathBuf>, DialogError>> {
    let name = save_name(options.name.as_deref());
    let staging = std::env::temp_dir().join(format!("ng-save-{}", std::process::id()));
    let placeholder = staging.join(&name);
    let handle = window.window_handle();
    let background = cx.background_executor().clone();
    cx.spawn(async move |cx| {
        let made = {
            let placeholder = placeholder.clone();
            background
                .spawn(async move {
                    std::fs::create_dir_all(placeholder.parent().unwrap_or(&placeholder))?;
                    std::fs::File::create(&placeholder).map(drop)
                })
                .await
        };
        if let Err(error) = made {
            return Err(DialogError::Failed(error.kind().to_string()));
        }
        let picked = handle
            .update(cx, |_, window, _| {
                let mtm = MainThreadMarker::new()?;
                let url =
                    NSURL::fileURLWithPath(&NSString::from_str(&placeholder.to_string_lossy()));
                let urls = NSArray::from_retained_slice(&[url]);
                // The file moves to where the user puts it, and its path there comes back.
                let picker = UIDocumentPickerViewController::initForExportingURLs_asCopy(
                    UIDocumentPickerViewController::alloc(mtm),
                    &urls,
                    false,
                );
                Some(present_picker(window, &picker, mtm))
            })
            .ok()
            .flatten();
        let saved = match picked {
            Some(picked) => picked.await.unwrap_or_default().into_iter().next(),
            None => None,
        };
        // Moved away, or never wanted: either way nothing of it is left behind.
        background
            .spawn(async move {
                let _ = std::fs::remove_file(&placeholder);
                let _ = std::fs::remove_dir(&staging);
            })
            .await;
        Ok(saved)
    })
}

/// Saves so far in this process, so each stages in a folder of its own.
static SAVES: AtomicU64 = AtomicU64::new(0);

pub(crate) fn save_file_with(
    window: &Window,
    cx: &App,
    options: SaveOptions,
    contents: Box<dyn FnOnce() -> Vec<u8> + Send>,
) -> Task<Result<Option<PathBuf>, DialogError>> {
    let save = SAVES.fetch_add(1, Ordering::Relaxed);
    let (folder, file) = staging(
        &std::env::temp_dir(),
        std::process::id(),
        save,
        options.name.as_deref(),
    );
    let handle = window.window_handle();
    let background = cx.background_executor().clone();
    cx.spawn(async move |cx| {
        let written = {
            let (folder, file) = (folder.clone(), file.clone());
            background
                .spawn(async move {
                    std::fs::create_dir_all(&folder)?;
                    std::fs::write(&file, contents())
                })
                .await
        };
        let saved = match written {
            Ok(()) => {
                let picked = handle
                    .update(cx, |_, window, _| {
                        let mtm = MainThreadMarker::new()?;
                        let url =
                            NSURL::fileURLWithPath(&NSString::from_str(&file.to_string_lossy()));
                        let urls = NSArray::from_retained_slice(&[url]);
                        let picker = UIDocumentPickerViewController::initForExportingURLs_asCopy(
                            UIDocumentPickerViewController::alloc(mtm),
                            &urls,
                            true,
                        );
                        Some(present_picker(window, &picker, mtm))
                    })
                    .ok()
                    .flatten();
                match picked {
                    Some(picked) => Ok(picked.await.unwrap_or_default().into_iter().next()),
                    None => Ok(None),
                }
            }
            Err(error) => Err(DialogError::Failed(error.to_string())),
        };
        background
            .spawn(async move {
                let _ = std::fs::remove_file(&file);
                let _ = std::fs::remove_dir(&folder);
            })
            .await;
        saved
    })
}

/// `url` has passed the scheme allowlist; UIKit must read the same scheme from it.
pub(crate) fn open_url(_: &Window, cx: &App, url: &str) -> Task<Result<(), DialogError>> {
    let Some(mtm) = MainThreadMarker::new() else {
        return Task::ready(Err(DialogError::Failed("not on the main thread".into())));
    };
    let Some(parsed) = NSURL::URLWithString(&NSString::from_str(url)) else {
        return Task::ready(Err(DialogError::Refused("not a link".into())));
    };
    let expected = url
        .split_once(':')
        .map(|(scheme, _)| scheme.to_ascii_lowercase());
    let actual = parsed
        .scheme()
        .map(|scheme| scheme.to_string().to_ascii_lowercase());
    if expected.is_none() || expected != actual {
        return Task::ready(Err(DialogError::Refused("not a link".into())));
    }
    let (sender, receiver) = oneshot::channel();
    let sender = Cell::new(Some(sender));
    let done = RcBlock::new(move |opened: Bool| {
        if let Some(sender) = sender.take() {
            let _ = sender.send(opened.as_bool());
        }
    });
    let options = NSDictionary::new();
    // SAFETY: an empty options dictionary and a completion block taking the BOOL UIKit passes.
    unsafe {
        UIApplication::sharedApplication(mtm).openURL_options_completionHandler(
            &parsed,
            &options,
            Some(&done),
        );
    }
    cx.spawn(async move |_| match receiver.await {
        Ok(true) => Ok(()),
        _ => Err(DialogError::Failed("no app opened the link".into())),
    })
}

pub(crate) fn pick_color(window: &Window, cx: &App) -> Task<Result<Option<Hsla>, DialogError>> {
    let Some(mtm) = MainThreadMarker::new() else {
        return Task::ready(Ok(None));
    };
    let Some(presenter) = presenter(&gpui_view(window)) else {
        return Task::ready(Ok(None));
    };
    let (sender, receiver) = oneshot::channel();
    let delegate = Delegate::new(mtm, Answer::Color(Cell::new(Some(sender))));
    let picker = UIColorPickerViewController::new(mtm);
    picker.setSupportsAlpha(false);
    picker.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    watch_dismissal(&picker, &delegate);
    LIVE.with_borrow_mut(|live| live.push(delegate));
    presenter.presentViewController_animated_completion(&picker, true, None);
    cx.spawn(async move |_| Ok(receiver.await.ok().flatten()))
}

fn present_picker(
    window: &Window,
    picker: &UIDocumentPickerViewController,
    mtm: MainThreadMarker,
) -> oneshot::Receiver<Vec<PathBuf>> {
    let (sender, receiver) = oneshot::channel();
    let Some(presenter) = presenter(&gpui_view(window)) else {
        return receiver;
    };
    let delegate = Delegate::new(mtm, Answer::Files(Cell::new(Some(sender))));
    picker.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    picker.setShouldShowFileExtensions(true);
    watch_dismissal(picker, &delegate);
    LIVE.with_borrow_mut(|live| live.push(delegate));
    presenter.presentViewController_animated_completion(picker, true, None);
    receiver
}

/// A swipe down dismisses a sheet without its own delegate hearing of it.
fn watch_dismissal(controller: &UIViewController, delegate: &Delegate) {
    if let Some(presentation) = controller.presentationController() {
        // SAFETY: the delegate outlives the presentation: `LIVE` holds it until it answers.
        unsafe { presentation.setDelegate(Some(ProtocolObject::from_ref(delegate))) };
    }
}

/// `query` as a `UTType`, looked up by name: UIKit's picker takes them, and this crate does not
/// link UniformTypeIdentifiers' bindings.
fn content_type(query: &TypeQuery) -> Option<Retained<AnyObject>> {
    let class = AnyClass::get(c"UTType")?;
    let tag = match query {
        TypeQuery::Extension(extension) => NSString::from_str(extension),
        TypeQuery::Mime(mime) => NSString::from_str(mime),
    };
    // SAFETY: `UTType`'s class constructors take an `NSString` and return a type or nil.
    unsafe {
        match query {
            TypeQuery::Extension(_) => msg_send![class, typeWithFilenameExtension: &*tag],
            TypeQuery::Mime(_) => msg_send![class, typeWithMIMEType: &*tag],
        }
    }
}

fn ut_type(identifier: &str, _: Option<()>) -> Option<Retained<AnyObject>> {
    let class = AnyClass::get(c"UTType")?;
    let identifier = NSString::from_str(identifier);
    // SAFETY: `typeWithIdentifier:` takes an `NSString` and returns a type or nil.
    unsafe { msg_send![class, typeWithIdentifier: &*identifier] }
}

/// Opens `url`'s security scope and holds it; its path, if it is a file URL with one.
fn hold(url: &NSURL) -> Option<PathBuf> {
    if !url.isFileURL() {
        return None;
    }
    let path = url.path()?.to_string();
    if !path.starts_with('/') {
        return None;
    }
    // SAFETY: a file URL UIKit handed over for this app; the scope is closed in `release`.
    if unsafe { url.startAccessingSecurityScopedResource() } {
        SCOPES.with_borrow_mut(|scopes| {
            scopes.push_back(url.retain());
            while scopes.len() > HELD_SCOPES {
                if let Some(oldest) = scopes.pop_front() {
                    // SAFETY: this URL's scope was opened above, once.
                    unsafe { oldest.stopAccessingSecurityScopedResource() };
                }
            }
        });
    }
    Some(PathBuf::from(path))
}

enum Answer {
    Files(Cell<Option<oneshot::Sender<Vec<PathBuf>>>>),
    Color(Cell<Option<oneshot::Sender<Option<Hsla>>>>),
}

struct Ivars {
    answer: Answer,
    color: Cell<Option<Hsla>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NGDialogDelegate"]
    #[ivars = Ivars]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl UIDocumentPickerDelegate for Delegate {
        #[unsafe(method(documentPicker:didPickDocumentsAtURLs:))]
        fn did_pick(&self, _: &UIDocumentPickerViewController, urls: &NSArray<NSURL>) {
            guarded(
                || (),
                || {
                    let paths = urls.iter().filter_map(|url| hold(&url)).collect();
                    self.files(paths);
                },
            );
        }

        #[unsafe(method(documentPickerWasCancelled:))]
        fn cancelled(&self, _: &UIDocumentPickerViewController) {
            guarded(|| (), || self.files(Vec::new()));
        }
    }

    unsafe impl UIColorPickerViewControllerDelegate for Delegate {
        #[unsafe(method(colorPickerViewController:didSelectColor:continuously:))]
        fn did_select(&self, _: &UIColorPickerViewController, color: &UIColor, _: bool) {
            guarded(|| (), || self.ivars().color.set(hsla(color)));
        }

        #[unsafe(method(colorPickerViewControllerDidFinish:))]
        fn finished(&self, _: &UIColorPickerViewController) {
            guarded(|| (), || self.color(self.ivars().color.get()));
        }
    }

    unsafe impl UIAdaptivePresentationControllerDelegate for Delegate {
        #[unsafe(method(presentationControllerDidDismiss:))]
        fn dismissed(&self, _: &UIPresentationController) {
            guarded(
                || (),
                || match &self.ivars().answer {
                    Answer::Files(_) => self.files(Vec::new()),
                    Answer::Color(_) => self.color(self.ivars().color.get()),
                },
            );
        }
    }
);

impl Delegate {
    fn new(mtm: MainThreadMarker, answer: Answer) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars {
            answer,
            color: Cell::new(None),
        });
        // SAFETY: NSObject's designated initializer.
        unsafe { msg_send![super(this), init] }
    }

    fn files(&self, paths: Vec<PathBuf>) {
        if let Answer::Files(sender) = &self.ivars().answer {
            if let Some(sender) = sender.take() {
                let _ = sender.send(paths);
            }
        }
        self.release_self();
    }

    fn color(&self, color: Option<Hsla>) {
        if let Answer::Color(sender) = &self.ivars().answer {
            if let Some(sender) = sender.take() {
                let _ = sender.send(color);
            }
        }
        self.release_self();
    }

    fn release_self(&self) {
        let me = std::ptr::from_ref(self);
        // Dropped after the borrow ends: the delegate may be the last reference to itself.
        let gone = LIVE.with_borrow_mut(|live| {
            live.iter()
                .position(|held| std::ptr::eq(&**held, me))
                .map(|at| live.swap_remove(at))
        });
        drop(gone);
    }
}

fn hsla(color: &UIColor) -> Option<Hsla> {
    let (mut r, mut g, mut b, mut a) = (0., 0., 0., 0.);
    // SAFETY: four valid out-pointers, as `getRed:green:blue:alpha:` writes.
    let ok = unsafe { color.getRed_green_blue_alpha(&mut r, &mut g, &mut b, &mut a) };
    ok.then(|| {
        Rgba {
            r: r.clamp(0., 1.) as f32,
            g: g.clamp(0., 1.) as f32,
            b: b.clamp(0., 1.) as f32,
            a: a.clamp(0., 1.) as f32,
        }
        .into()
    })
}
