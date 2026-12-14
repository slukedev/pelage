//! Reading List: a small, complete app on the shared API. Links to read later, in a sidebar of
//! places, a list and a detail; search, menus and shortcuts, import and export, sharing, an unread
//! badge, and private links kept in the system's secure store. No `cfg`: the same file is the app
//! on macOS, Windows, Linux, iPhone and Android.
//!
//! - The list lives in a file in the app's data folder, written off the UI thread, atomically and
//!   a moment after the last change. Private links are kept in the secure store instead.
//! - Search runs off the UI thread a moment after the last keystroke; a stale answer is dropped.
//! - Desktop windows show the places beside a list and the selected link; a narrow window shows
//!   the list, then the link over it. On a phone the places are the root list that pushes a page.
//!
//! `NG_READING_LIST_DEMO=<count>` fills the list with that many generated links, in memory only:
//! the saved list is neither read nor written. `NG_QUIT_AFTER=<seconds>` quits on its own.

use std::cmp::Ordering;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gpui::{
    AnyElement, App, Bounds, ClipboardItem, Context, Div, Entity, FocusHandle, FontWeight,
    KeyBinding, Render, ScrollHandle, ScrollStrategy, SharedString, Task, UniformListScrollHandle,
    WeakEntity, Window, WindowBounds, WindowHandle, WindowOptions, actions, div, prelude::*, px,
    size, uniform_list,
};
use pelage::dialogs::{self, DialogError, FileFilter, OpenOptions, SaveOptions};
use pelage::sidebar::{NativeSidebar, SidebarItem, SidebarMetrics, SidebarOptions, sidebar_item};
use pelage::system::{
    self, Capability, Notification, NotificationPermission, Os, Secret, SecureStore, ShareItem,
    SystemError,
};
use pelage::tokens::{SystemColor, system_color};
use pelage::{
    Alert, AlertRole, Debounce, FormSection, Haptic, Latest, MenuCommand, MenuEntry, MenuSection,
    Theme, Toast, add_menu, extend_menu, form_button_row, form_row, form_section, haptic,
    install_menus, native_button, native_context_menu, native_form, native_root, native_scroll,
    native_search_field, native_symbol, native_text_field, on_menu_enabled, on_menu_title,
    present_alert, show_toast, spawn_background, tokens, window_options,
};

actions!(
    reading_list,
    [
        NewLink,
        Import,
        Export,
        Find,
        OpenLink,
        ToggleUnread,
        CopyLink,
        ShareLink,
        DeleteLink,
        ShowAll,
        ShowUnread,
        OpenSettings,
        SelectNext,
        SelectPrevious,
    ]
);

const FILE_NAME: &str = "reading-list.tsv";
const PRIVATE_ACCOUNT: &str = "private-links";
const SEARCH_DELAY: Duration = Duration::from_millis(120);
const SAVE_DELAY: Duration = Duration::from_millis(400);
/// Below this content width the list and the link take turns.
const SPLIT_WIDTH: f32 = 640.;
const LINK_SCHEMES: [&str; 2] = ["https", "http"];

// The model.

#[derive(Clone, Debug, PartialEq, Eq)]
struct Link {
    id: u64,
    title: String,
    url: String,
    note: String,
    /// Seconds since the Unix epoch.
    added: u64,
    unread: bool,
    private: bool,
}

impl Link {
    fn new(id: u64, title: String, url: String) -> Self {
        Self {
            id,
            title,
            url,
            note: String::new(),
            added: now(),
            unread: true,
            private: false,
        }
    }

    /// What the list shows: the title, else the site, else a placeholder.
    fn display_title(&self) -> String {
        let title = self.title.trim();
        if !title.is_empty() {
            return title.to_owned();
        }
        host(&self.url).unwrap_or_else(|| "New Link".to_owned())
    }

    fn matches(&self, words: &[String]) -> bool {
        if words.is_empty() {
            return true;
        }
        let haystack = format!("{}\n{}\n{}", self.title, self.url, self.note).to_lowercase();
        words.iter().all(|word| haystack.contains(word.as_str()))
    }
}

type Links = Arc<Vec<Arc<Link>>>;

#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
enum Place {
    #[default]
    All,
    Unread,
    /// Phones only: elsewhere settings have a window of their own.
    Settings,
}

impl Place {
    fn id(self) -> &'static str {
        match self {
            Place::All => "all",
            Place::Unread => "unread",
            Place::Settings => "settings",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Place::All => "All Links",
            Place::Unread => "Unread",
            Place::Settings => "Settings",
        }
    }

    fn named(id: &str) -> Option<Place> {
        [Place::All, Place::Unread, Place::Settings]
            .into_iter()
            .find(|place| place.id() == id)
    }
}

#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
enum Sort {
    #[default]
    Newest,
    Oldest,
    Title,
}

impl Sort {
    const ALL: [Sort; 3] = [Sort::Newest, Sort::Oldest, Sort::Title];

    fn label(self) -> &'static str {
        match self {
            Sort::Newest => "Newest First",
            Sort::Oldest => "Oldest First",
            Sort::Title => "Title",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Sort::Newest => "newest",
            Sort::Oldest => "oldest",
            Sort::Title => "title",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Prefs {
    sort: Sort,
    read_on_open: bool,
    badge: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            sort: Sort::Newest,
            read_on_open: true,
            badge: false,
        }
    }
}

/// Where the list is kept, and whether it may be written.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Storage {
    /// Not read yet.
    Loading,
    File(PathBuf),
    /// Demo links, or a file that could not be read and must not be overwritten.
    Memory,
}

/// Whether private links came back from the secure store, so a save never replaces them with
/// nothing.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
enum Vault {
    Unsupported,
    Loading,
    Ready,
    Unavailable,
}

struct ReadingList {
    links: Links,
    next_id: u64,
    prefs: Prefs,
    storage: Storage,
    vault: Vault,
    vault_saved: Option<String>,

    place: Place,
    query: String,
    shown: Links,
    unread: usize,
    selected: Option<u64>,
    /// In a narrow window: whether the link covers the list.
    open: bool,
    /// The newest link, whose title takes the keyboard when it first shows.
    fresh: Option<u64>,
    search_focus: usize,

    latest: Latest,
    search_debounce: Debounce,
    filtering: Option<Task<()>>,
    save_debounce: Debounce,
    saving: bool,
    /// Changed since the last save began.
    dirty: bool,
    badge_shown: Option<u32>,
    busy: HashSet<Busy>,

    list: UniformListScrollHandle,
    detail_scroll: ScrollHandle,
    focus: FocusHandle,
    sidebar: Option<NativeSidebar>,
    settings_window: Option<WindowHandle<SettingsWindow>>,
    os: Os,
    phone: bool,
}

#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
enum Busy {
    Import,
    Export,
    Share,
    Badge,
}

impl ReadingList {
    fn new(sidebar: Option<NativeSidebar>, cx: &mut Context<Self>) -> Self {
        let host = system::system_info();
        let phone = matches!(host.os, Os::Ios | Os::Android);
        cx.observe_global::<SidebarMetrics>(|_, cx| cx.notify())
            .detach();
        cx.on_app_quit(|this, cx| this.save_before_quit(cx))
            .detach();
        let empty: Links = Arc::default();
        let mut list = Self {
            links: empty.clone(),
            next_id: 1,
            prefs: Prefs::default(),
            storage: Storage::Loading,
            vault: if system::supports(Capability::SecureStorage) {
                Vault::Loading
            } else {
                Vault::Unsupported
            },
            vault_saved: None,
            place: Place::All,
            query: String::new(),
            shown: empty,
            unread: 0,
            selected: None,
            open: false,
            fresh: None,
            search_focus: 0,
            latest: Latest::default(),
            search_debounce: Debounce::new(SEARCH_DELAY),
            filtering: None,
            save_debounce: Debounce::new(SAVE_DELAY),
            saving: false,
            dirty: false,
            badge_shown: None,
            busy: HashSet::new(),
            list: UniformListScrollHandle::new(),
            detail_scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
            sidebar,
            settings_window: None,
            os: host.os,
            phone,
        };
        list.load(cx);
        list
    }

    fn link(&self, id: u64) -> Option<&Arc<Link>> {
        self.links.iter().find(|link| link.id == id)
    }

    fn selected_link(&self) -> Option<&Arc<Link>> {
        self.selected.and_then(|id| self.link(id))
    }

    // Loading and saving.

    fn load(&mut self, cx: &mut Context<Self>) {
        if let Some(count) = demo_count() {
            self.storage = Storage::Memory;
            self.vault = Vault::Unsupported;
            let built = cx
                .background_executor()
                .spawn(async move { demo_links(count) });
            cx.spawn(async move |this, cx| {
                let links = built.await;
                this.update(cx, |this, cx| this.loaded(links, None, cx))
                    .ok();
            })
            .detach();
            return;
        }
        let read = cx.background_executor().spawn(async move {
            let dirs = system::app_dirs().map_err(|error| error.to_string())?;
            let path = dirs.data.join(FILE_NAME);
            match std::fs::read_to_string(&path) {
                Ok(text) => parse(&text, HEADER)
                    .map(|(links, prefs)| (path, links, prefs))
                    .map_err(|error| error.to_owned()),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    Ok((path, Vec::new(), None))
                }
                Err(error) => Err(error.kind().to_string()),
            }
        });
        cx.spawn(async move |this, cx| {
            let read = read.await;
            this.update(cx, |this, cx| match read {
                Ok((path, links, prefs)) => {
                    this.storage = Storage::File(path);
                    this.loaded(links, prefs, cx);
                    this.load_private(cx);
                }
                Err(error) => {
                    log::warn!("reading list: load: {error}");
                    this.storage = Storage::Memory;
                    this.loaded(Vec::new(), None, cx);
                    this.toast(
                        Toast::new("Couldn’t open your reading list. Changes won’t be saved."),
                        cx,
                    );
                }
            })
            .ok();
        })
        .detach();
    }

    fn loaded(&mut self, links: Vec<Link>, prefs: Option<Prefs>, cx: &mut Context<Self>) {
        self.next_id = links.iter().map(|link| link.id).max().unwrap_or(0) + 1;
        self.links = Arc::new(links.into_iter().map(Arc::new).collect());
        if let Some(prefs) = prefs {
            self.prefs = prefs;
        }
        self.refilter(true, cx);
    }

    fn load_private(&mut self, cx: &mut Context<Self>) {
        if self.vault != Vault::Loading {
            return;
        }
        let loaded = SecureStore::for_app().load(PRIVATE_ACCOUNT, cx);
        cx.spawn(async move |this, cx| {
            let loaded = loaded.await;
            this.update(cx, |this, cx| {
                let text = match loaded {
                    Ok(Some(secret)) => secret.expose_str().map(str::to_owned),
                    Ok(None) => Some(String::new()),
                    Err(error) => {
                        log::warn!("reading list: private links: {error}");
                        None
                    }
                };
                let Some(text) = text else {
                    this.vault = Vault::Unavailable;
                    cx.notify();
                    return;
                };
                let private = if text.is_empty() {
                    Vec::new()
                } else {
                    parse(&text, PRIVATE_HEADER)
                        .map(|(links, _)| links)
                        .unwrap_or_default()
                };
                this.vault = Vault::Ready;
                this.vault_saved = Some(text);
                if private.is_empty() {
                    cx.notify();
                    return;
                }
                let links = Arc::make_mut(&mut this.links);
                let known: HashSet<u64> = links.iter().map(|link| link.id).collect();
                for mut link in private {
                    link.private = true;
                    if known.contains(&link.id) {
                        link.id = this.next_id;
                    }
                    this.next_id = this.next_id.max(link.id + 1);
                    links.push(Arc::new(link));
                }
                this.refilter(true, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Something changed: show it now, search again and save shortly.
    fn changed(&mut self, cx: &mut Context<Self>) {
        self.refilter(false, cx);
        self.schedule_save(cx);
        cx.notify();
    }

    fn schedule_save(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.storage, Storage::File(_)) {
            return;
        }
        self.dirty = true;
        let this = cx.entity().downgrade();
        self.save_debounce.call(cx, move |cx| {
            this.update(cx, |this, cx| this.save(cx)).ok();
        });
    }

    /// A change still waiting for its save is written now; quitting waits a moment for it.
    fn save_before_quit(&mut self, cx: &mut Context<Self>) -> Task<()> {
        let Storage::File(path) = self.storage.clone() else {
            return Task::ready(());
        };
        if !self.dirty {
            return Task::ready(());
        }
        self.save_debounce.cancel();
        let links = self.links.clone();
        let prefs = self.prefs;
        cx.background_executor().spawn(async move {
            let public = serialize(
                links.iter().filter(|link| !link.private),
                Some(prefs),
                HEADER,
            );
            if let Err(error) = write_atomically(&path, public.as_bytes()) {
                log::warn!("reading list: save: {error}");
            }
        })
    }

    /// One save at a time: a change during a save is written when it finishes.
    fn save(&mut self, cx: &mut Context<Self>) {
        let Storage::File(path) = self.storage.clone() else {
            return;
        };
        if self.saving || !self.dirty {
            return;
        }
        self.saving = true;
        self.dirty = false;
        let links = self.links.clone();
        let prefs = self.prefs;
        let vault = self.vault == Vault::Ready;
        let written = cx.background_executor().spawn(async move {
            let public = serialize(
                links.iter().filter(|link| !link.private),
                Some(prefs),
                HEADER,
            );
            let written = write_atomically(&path, public.as_bytes());
            let private = vault.then(|| {
                let private: Vec<_> = links.iter().filter(|link| link.private).collect();
                if private.is_empty() {
                    String::new()
                } else {
                    serialize(private.into_iter(), None, PRIVATE_HEADER)
                }
            });
            (written, private)
        });
        cx.spawn(async move |this, cx| {
            let (written, private) = written.await;
            let stored = this.update(cx, |this, cx| {
                let private = private.filter(|text| this.vault_saved.as_ref() != Some(text))?;
                let store = SecureStore::for_app();
                let task = if private.is_empty() {
                    let deleted = store.delete(PRIVATE_ACCOUNT, cx);
                    cx.background_executor()
                        .spawn(async move { deleted.await.map(|_| ()) })
                } else {
                    store.save(PRIVATE_ACCOUNT, Secret::from(private.clone()), cx)
                };
                Some((task, private))
            });
            let stored = match stored {
                Ok(Some((task, text))) => Some(task.await.map(|()| text)),
                Ok(None) => None,
                Err(_) => return,
            };
            this.update(cx, |this, cx| {
                this.saving = false;
                match stored {
                    Some(Ok(text)) => this.vault_saved = Some(text),
                    Some(Err(error)) => {
                        log::warn!("reading list: private links: {error}");
                        this.toast(Toast::new("Couldn’t save private links"), cx);
                    }
                    None => {}
                }
                if let Err(error) = written {
                    log::warn!("reading list: save: {error}");
                    let retry = cx.entity().downgrade();
                    this.toast(
                        Toast::new("Couldn’t save changes").action("Try Again", move |_, cx| {
                            retry
                                .update(cx, |this, cx| {
                                    this.dirty = true;
                                    this.save(cx);
                                })
                                .ok();
                        }),
                        cx,
                    );
                }
                if this.dirty {
                    this.save(cx);
                }
            })
            .ok();
        })
        .detach();
    }

    // Search and places.

    /// Filters and sorts off the UI thread. While typing it waits for a pause; a newer search
    /// makes an older answer stale.
    fn refilter(&mut self, now: bool, cx: &mut Context<Self>) {
        let start = {
            let links = self.links.clone();
            let words: Vec<String> = self
                .query
                .split_whitespace()
                .map(str::to_lowercase)
                .collect();
            let place = self.place;
            let sort = self.prefs.sort;
            let latest = self.latest.clone();
            let this = cx.entity().downgrade();
            move |cx: &App| {
                spawn_background(
                    cx,
                    &latest,
                    move || filter(&links, &words, place, sort),
                    move |(shown, unread), cx| {
                        this.update(cx, |this, cx| {
                            this.filtering = None;
                            this.show(shown, unread, cx);
                        })
                        .ok();
                    },
                )
            }
        };
        if now {
            self.search_debounce.cancel();
            self.filtering = Some(start(cx));
        } else {
            let this = cx.entity().downgrade();
            self.search_debounce.call(cx, move |cx| {
                let task = start(cx);
                this.update(cx, |this, _| this.filtering = Some(task)).ok();
            });
        }
    }

    fn show(&mut self, shown: Vec<Arc<Link>>, unread: usize, cx: &mut Context<Self>) {
        self.shown = Arc::new(shown);
        if self.unread != unread {
            self.unread = unread;
            self.update_sidebar();
        }
        self.push_badge(cx);
        cx.notify();
    }

    fn update_sidebar(&self) {
        let Some(sidebar) = &self.sidebar else {
            return;
        };
        let mut unread = sidebar_item(Place::Unread.id(), Place::Unread.title()).symbol("bookmark");
        if self.unread > 0 {
            unread = unread.badge(self.unread as i64);
        }
        let mut items: Vec<SidebarItem> = vec![
            sidebar_item(Place::All.id(), Place::All.title()).symbol("list.bullet"),
            unread,
        ];
        if self.phone {
            items.push(
                sidebar_item(Place::Settings.id(), Place::Settings.title()).symbol("gearshape"),
            );
        }
        sidebar.update(&items);
        if !self.phone {
            sidebar.set_selected(Some(self.place.id()));
        }
    }

    fn go(&mut self, place: Place, cx: &mut Context<Self>) {
        if self.place == place {
            return;
        }
        self.place = place;
        self.open = false;
        self.list.scroll_to_item(0, ScrollStrategy::Top);
        if let Some(sidebar) = &self.sidebar {
            if sidebar.selected().as_deref() != Some(place.id()) {
                sidebar.set_selected(Some(place.id()));
            }
        }
        if place != Place::Settings {
            self.refilter(true, cx);
        }
        cx.notify();
    }

    fn search(&mut self, query: &str, cx: &mut Context<Self>) {
        if self.query == query {
            return;
        }
        self.query = query.to_owned();
        let cleared = self.query.trim().is_empty();
        self.refilter(cleared, cx);
        cx.notify();
    }

    // Selection.

    fn select(&mut self, id: Option<u64>, cx: &mut Context<Self>) {
        if self.selected != id {
            self.drop_if_blank(self.selected);
            self.selected = id;
            self.detail_scroll.set_offset(Default::default());
        }
        self.open = id.is_some();
        cx.notify();
    }

    /// A link left with neither title nor address was never meant to be kept.
    fn drop_if_blank(&mut self, id: Option<u64>) {
        let Some(id) = id else {
            return;
        };
        let blank = self
            .link(id)
            .is_some_and(|link| link.title.trim().is_empty() && link.url.trim().is_empty());
        if blank {
            Arc::make_mut(&mut self.links).retain(|link| link.id != id);
            Arc::make_mut(&mut self.shown).retain(|link| link.id != id);
            self.dirty = true;
        }
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        if self.shown.is_empty() {
            return;
        }
        let at = self
            .selected
            .and_then(|id| self.shown.iter().position(|link| link.id == id));
        let next = match at {
            Some(at) => at.saturating_add_signed(by).min(self.shown.len() - 1),
            None if by < 0 => self.shown.len() - 1,
            None => 0,
        };
        let id = self.shown[next].id;
        self.select(Some(id), cx);
        // Moving through the list with the keyboard keeps the list in front on a narrow window.
        self.open = false;
        self.list.scroll_to_item(next, ScrollStrategy::Nearest);
    }

    // Editing.

    fn edit(&mut self, id: u64, cx: &mut Context<Self>, change: impl FnOnce(&mut Link)) {
        let links = Arc::make_mut(&mut self.links);
        let Some(link) = links.iter_mut().find(|link| link.id == id) else {
            return;
        };
        change(Arc::make_mut(link));
        let updated = link.clone();
        // The row shows the edit at once; the search catches up when typing pauses.
        if let Some(row) = Arc::make_mut(&mut self.shown)
            .iter_mut()
            .find(|row| row.id == id)
        {
            *row = updated;
        }
        self.changed(cx);
    }

    fn new_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.storage == Storage::Loading {
            return;
        }
        let id = self.next_id;
        self.next_id += 1;
        let link = Arc::new(Link::new(id, String::new(), String::new()));
        Arc::make_mut(&mut self.links).push(link.clone());
        // Shown at the top straight away, wherever the next search would sort it.
        Arc::make_mut(&mut self.shown).insert(0, link);
        if self.place == Place::Settings {
            self.go(Place::All, cx);
        }
        if !self.query.is_empty() {
            self.query.clear();
            self.search_focus += 1;
        }
        self.select(Some(id), cx);
        self.fresh = Some(id);
        self.list.scroll_to_item(0, ScrollStrategy::Top);
        self.changed(cx);
        window.focus(&self.focus, cx);
    }

    fn delete(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.links.iter().position(|link| link.id == id) else {
            return;
        };
        let row = self.shown.iter().position(|link| link.id == id);
        let removed = Arc::make_mut(&mut self.links).remove(at);
        Arc::make_mut(&mut self.shown).retain(|link| link.id != id);
        if self.selected == Some(id) {
            // The next link takes its place, as Mail does; a narrow window goes back to the list.
            let next = row.and_then(|row| {
                self.shown
                    .get(row)
                    .or_else(|| row.checked_sub(1).and_then(|row| self.shown.get(row)))
                    .map(|link| link.id)
            });
            self.selected = if self.wide(window, cx) { next } else { None };
            self.open = false;
        }
        self.changed(cx);
        let blank = removed.title.trim().is_empty() && removed.url.trim().is_empty();
        if blank {
            return;
        }
        let undo = cx.entity().downgrade();
        show_toast(
            Toast::new("Link deleted").action("Undo", move |_, cx| {
                undo.update(cx, |this, cx| this.restore(at, removed.clone(), cx))
                    .ok();
            }),
            window,
            cx,
        );
    }

    fn restore(&mut self, at: usize, link: Arc<Link>, cx: &mut Context<Self>) {
        if self.link(link.id).is_some() {
            return;
        }
        let id = link.id;
        let links = Arc::make_mut(&mut self.links);
        links.insert(at.min(links.len()), link);
        self.selected = Some(id);
        self.refilter(true, cx);
        self.schedule_save(cx);
        cx.notify();
    }

    fn confirm_delete_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.links.is_empty() {
            return;
        }
        let count = self.links.len();
        let alert = Alert::new(if count == 1 {
            "Delete 1 Link?".to_owned()
        } else {
            format!("Delete All {} Links?", grouped(count))
        })
        .message("This can’t be undone.")
        .button("Cancel", AlertRole::Cancel)
        .button("Delete", AlertRole::Destructive);
        let answer = present_alert(alert, window, cx);
        cx.spawn(async move |this, cx| {
            if answer.await != Some(1) {
                return;
            }
            this.update(cx, |this, cx| {
                this.links = Arc::default();
                this.shown = Arc::default();
                this.selected = None;
                this.open = false;
                this.changed(cx);
            })
            .ok();
        })
        .detach();
    }

    // Acting on a link.

    fn open_link(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(link) = self.link(id) else {
            return;
        };
        let Some(url) = openable(&link.url) else {
            show_toast(
                Toast::new("Add a web address to open this link"),
                window,
                cx,
            );
            return;
        };
        let opened = dialogs::open_url_allowing(window, cx, &url, &LINK_SCHEMES);
        if self.prefs.read_on_open && link.unread {
            self.edit(id, cx, |link| link.unread = false);
        }
        cx.spawn_in(window, async move |_, cx| {
            if let Err(error) = opened.await {
                cx.update(|window, cx| failed_dialog(&error, window, cx))
                    .ok();
            }
        })
        .detach();
    }

    fn toggle_unread(&mut self, id: u64, cx: &mut Context<Self>) {
        self.edit(id, cx, |link| link.unread = !link.unread);
    }

    fn copy_link(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(link) = self.link(id) else {
            return;
        };
        let text = openable(&link.url).unwrap_or_else(|| link.url.trim().to_owned());
        if text.is_empty() {
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        show_toast(Toast::new("Link copied"), window, cx);
    }

    fn share_link(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(url) = self.link(id).and_then(|link| openable(&link.url)) else {
            show_toast(
                Toast::new("Add a web address to share this link"),
                window,
                cx,
            );
            return;
        };
        if !self.busy.insert(Busy::Share) {
            return;
        }
        let shared = system::share(vec![ShareItem::Url(url)], window, cx);
        cx.spawn_in(window, async move |this, cx| {
            let shared = shared.await;
            this.update_in(cx, |this, window, cx| {
                this.busy.remove(&Busy::Share);
                if let Err(error) = shared {
                    failed_system("share the link", &error, this.os, window, cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn set_private(&mut self, id: u64, private: bool, cx: &mut Context<Self>) {
        if self.vault == Vault::Ready {
            self.edit(id, cx, |link| link.private = private);
        }
    }

    // Import and export.

    fn import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.storage == Storage::Loading || !self.busy.insert(Busy::Import) {
            return;
        }
        cx.notify();
        let options = OpenOptions::files()
            .title("Import Links")
            .filter(
                FileFilter::new("Text")
                    .pattern("*.txt")
                    .mime_type("text/plain"),
            )
            .filter(
                FileFilter::new("Web Page")
                    .pattern("*.html")
                    .mime_type("text/html"),
            );
        let picked = dialogs::open_files(window, cx, options);
        let background = cx.background_executor().clone();
        cx.spawn_in(window, async move |this, cx| {
            let read = match picked.await {
                Ok(paths) => match paths.into_iter().next() {
                    Some(path) => Some(background.spawn(async move { read_links(&path) }).await),
                    None => None,
                },
                Err(error) => {
                    cx.update(|window, cx| failed_dialog(&error, window, cx))
                        .ok();
                    None
                }
            };
            this.update_in(cx, |this, window, cx| {
                this.busy.remove(&Busy::Import);
                cx.notify();
                match read {
                    Some(Ok(found)) => this.imported(found, window, cx),
                    Some(Err(error)) => {
                        log::warn!("reading list: import: {error}");
                        haptic(Haptic::Error, window, cx);
                        show_toast(Toast::new("Couldn’t read that file"), window, cx);
                    }
                    None => {}
                }
            })
            .ok();
        })
        .detach();
    }

    fn imported(
        &mut self,
        found: Vec<(String, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let known: HashSet<String> = self.links.iter().map(|link| link.url.clone()).collect();
        let fresh: Vec<_> = found
            .into_iter()
            .filter(|(_, url)| !known.contains(url))
            .collect();
        let message = match fresh.len() {
            0 => "No new links in that file".to_owned(),
            1 => "Added 1 link".to_owned(),
            n => format!("Added {} links", grouped(n)),
        };
        let links = Arc::make_mut(&mut self.links);
        for (title, url) in &fresh {
            links.push(Arc::new(Link::new(
                self.next_id,
                title.clone(),
                url.clone(),
            )));
            self.next_id += 1;
        }
        if !fresh.is_empty() {
            self.refilter(true, cx);
            self.schedule_save(cx);
            haptic(Haptic::Success, window, cx);
        }
        // Someone who switched away while the file was read hears about it as a notification.
        if window.is_window_active() || fresh.is_empty() {
            show_toast(Toast::new(message), window, cx);
        } else {
            notify_if_allowed(message, cx);
        }
    }

    fn export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.links.is_empty() || !self.busy.insert(Busy::Export) {
            return;
        }
        cx.notify();
        // Private links stay out of a file the user can share.
        let links = self.links.clone();
        let saved = dialogs::save_file_with(
            window,
            cx,
            SaveOptions::new().name("Reading List.txt").filter(
                FileFilter::new("Text")
                    .pattern("*.txt")
                    .mime_type("text/plain"),
            ),
            move || export_text(links.iter().filter(|link| !link.private)).into_bytes(),
        );
        cx.spawn_in(window, async move |this, cx| {
            let saved = saved.await;
            this.update_in(cx, |this, window, cx| {
                this.busy.remove(&Busy::Export);
                match saved {
                    Ok(Some(_)) => show_toast(Toast::new("Exported"), window, cx),
                    Ok(None) => {}
                    Err(error) => failed_dialog(&error, window, cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    // Settings.

    fn set_prefs(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Prefs)) {
        let before = self.prefs;
        change(&mut self.prefs);
        if self.prefs.sort != before.sort {
            self.refilter(true, cx);
        }
        self.schedule_save(cx);
        cx.notify();
    }

    /// The badge needs permission to notify on Apple's platforms, so turning it on asks first.
    fn set_badge(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !on {
            self.set_prefs(cx, |prefs| prefs.badge = false);
            self.push_badge(cx);
            return;
        }
        if !self.busy.insert(Busy::Badge) {
            return;
        }
        cx.notify();
        let asked = system::request_notification_permission(window, cx);
        cx.spawn_in(window, async move |this, cx| {
            let asked = asked.await;
            this.update_in(cx, |this, window, cx| {
                this.busy.remove(&Busy::Badge);
                match asked {
                    Ok(permission) if permission.allows_posting() => {
                        this.set_prefs(cx, |prefs| prefs.badge = true);
                        this.push_badge(cx);
                    }
                    Ok(_) => {
                        failed_system("show a badge", &SystemError::Denied, this.os, window, cx)
                    }
                    Err(error) => failed_system("show a badge", &error, this.os, window, cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Sets the badge on a later turn: the window may be mid-update now.
    fn push_badge(&mut self, cx: &mut Context<Self>) {
        if !system::supports(Capability::Badge) || self.storage == Storage::Loading {
            return;
        }
        cx.spawn(async move |this, cx| {
            this.update(cx, |this, cx| this.set_badge_now(cx)).ok();
        })
        .detach();
    }

    fn set_badge_now(&mut self, cx: &mut Context<Self>) {
        let want = (self.prefs.badge && self.unread > 0)
            .then(|| self.unread.min(u32::MAX as usize) as u32);
        if self.badge_shown == Some(want.unwrap_or(0)) {
            return;
        }
        let Some(window) = cx.active_window().or_else(|| cx.windows().first().copied()) else {
            return;
        };
        let set = window.update(cx, |_, window, cx| system::set_badge(want, window, cx));
        let Ok(set) = set else {
            return;
        };
        self.badge_shown = Some(want.unwrap_or(0));
        cx.spawn(async move |this, cx| {
            if let Err(error) = set.await {
                log::warn!("reading list: badge: {error}");
                this.update(cx, |this, _| this.badge_shown = None).ok();
            }
        })
        .detach();
    }

    /// A toast in the main window, on a later turn: the window may be mid-update now.
    fn toast(&self, toast: Toast, cx: &mut Context<Self>) {
        cx.spawn(async move |_, cx| {
            cx.update(|cx| {
                let window = cx.active_window().or_else(|| cx.windows().first().copied());
                if let Some(window) = window {
                    window
                        .update(cx, |_, window, cx| show_toast(toast, window, cx))
                        .ok();
                }
            });
        })
        .detach();
    }

    /// A window of their own on the desktop; on a phone, the root list's Settings page.
    fn open_settings(&mut self, cx: &mut Context<Self>) {
        if self.phone {
            self.go(Place::Settings, cx);
            return;
        }
        if let Some(window) = self.settings_window {
            if window
                .update(cx, |_, window, _| window.activate_window())
                .is_ok()
            {
                return;
            }
        }
        // On the next turn: this may run inside the main window's event dispatch.
        cx.spawn(async move |this, cx| {
            let Some(list) = this.upgrade() else {
                return;
            };
            let opened = cx.update(|cx| {
                let options = WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                        None,
                        size(px(560.), px(520.)),
                        cx,
                    ))),
                    window_min_size: Some(size(px(360.), px(320.))),
                    app_id: Some(system::app_info().id),
                    ..window_options()
                };
                cx.open_window(options, |window, cx| {
                    window.set_window_title(settings_title(system::system_info().os));
                    cx.new(|cx| {
                        cx.observe(&list, |_, _, cx| cx.notify()).detach();
                        SettingsWindow {
                            list: list.clone(),
                            scroll: ScrollHandle::new(),
                        }
                    })
                })
            });
            if let Ok(opened) = opened {
                this.update(cx, |this, _| this.settings_window = Some(opened))
                    .ok();
            }
        })
        .detach();
    }

    fn wide(&self, window: &Window, cx: &App) -> bool {
        content_width(window, cx) >= px(SPLIT_WIDTH)
    }
}

/// Posts `message` if notifications are already allowed; it never asks.
fn notify_if_allowed(message: String, cx: &mut App) {
    if !system::supports(Capability::Notifications) {
        return;
    }
    let permission = system::notification_permission(cx);
    cx.spawn(async move |cx| {
        if !permission
            .await
            .is_ok_and(NotificationPermission::allows_posting)
        {
            return;
        }
        let notification = Notification::new("Import Finished").body(message);
        if let Err(error) = cx.update(|cx| system::notify(notification, cx)).await {
            log::warn!("reading list: notify: {error}");
        }
    })
    .detach();
}

fn failed_dialog(error: &DialogError, window: &mut Window, cx: &mut App) {
    log::warn!("reading list: dialog: {error}");
    haptic(Haptic::Error, window, cx);
    let message = match error {
        DialogError::Refused(_) => "Only web links can open".to_owned(),
        _ => "Couldn’t open the file dialog".to_owned(),
    };
    show_toast(Toast::new(message), window, cx);
}

fn failed_system(what: &str, error: &SystemError, os: Os, window: &mut Window, cx: &mut App) {
    log::warn!("reading list: {what}: {error}");
    haptic(Haptic::Error, window, cx);
    let settings = if os == Os::MacOs {
        "System Settings"
    } else {
        "Settings"
    };
    let message = match error {
        SystemError::Denied => format!("Notifications are off. Turn them on in {settings}."),
        _ => format!("Couldn’t {what}"),
    };
    show_toast(Toast::new(message), window, cx);
}

// The window.

impl Render for ReadingList {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::global(cx).clone();
        let inset = cx
            .try_global::<SidebarMetrics>()
            .copied()
            .unwrap_or_default();
        MENU.with(|menu| {
            menu.set(MenuState {
                selected: self.selected_link().is_some(),
                unread: self.selected_link().is_some_and(|link| link.unread),
                any: !self.links.is_empty(),
            })
        });

        let content = if self.place == Place::Settings {
            native_scroll("settings", &self.detail_scroll)
                .child(
                    native_form("settings-form")
                        .sections(settings_sections(self, cx.entity().downgrade())),
                )
                .into_any_element()
        } else if self.storage == Storage::Loading {
            div().into_any_element()
        } else if self.links.is_empty() {
            self.first_run(cx).into_any_element()
        } else if self.wide(window, cx) {
            let width = (content_width(window, cx) * 0.36).clamp(px(280.), px(380.));
            hstack()
                .size_full()
                .items_start()
                .child(
                    self.list_column(cx)
                        .w(width)
                        .flex_none()
                        .h_full()
                        .border_r_1()
                        .border_color(system_color(SystemColor::Separator)),
                )
                .child(self.detail(cx).flex_1().h_full().min_w_0())
                .into_any_element()
        } else if self.open && self.selected_link().is_some() {
            vstack()
                .size_full()
                .child(self.back_bar(cx))
                .child(self.detail(cx).flex_1().min_h_0())
                .into_any_element()
        } else {
            self.list_column(cx).size_full().into_any_element()
        };

        let mut root = native_root(
            div()
                .size_full()
                .pl(inset.left)
                .pt(inset.top)
                .pr(inset.right)
                .pb(inset.bottom)
                .font_family(theme.font_family.clone())
                .text_size(theme.font_size)
                .text_color(system_color(SystemColor::Label))
                .child(content),
        )
        .sidebar_title("Reading List")
        .title(self.place.title());
        if self.os == Os::Linux && self.place != Place::Settings {
            root = root.header_start(self.add_button(cx));
        }
        root
    }
}

impl ReadingList {
    fn find(&mut self, cx: &mut Context<Self>) {
        if self.place == Place::Settings {
            self.go(Place::All, cx);
        }
        self.open = false;
        self.search_focus += 1;
        cx.notify();
    }

    fn add_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        native_button("add", "")
            .symbol("plus")
            .accessible_label("Add Link")
            .enabled(self.storage != Storage::Loading)
            .on_click(cx.listener(|this, _: &(), window, cx| this.new_link(window, cx)))
    }

    /// Nothing saved yet: one line and the one thing to do.
    fn first_run(&self, cx: &mut Context<Self>) -> Div {
        vstack()
            .size_full()
            .items_center()
            .justify_center()
            .gap(px(16.))
            .px(px(24.))
            .child(
                div()
                    .text_size(px(22.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("No Links"),
            )
            .child(
                native_button("first-add", "Add Link")
                    .default_button(true)
                    .on_click(cx.listener(|this, _: &(), window, cx| this.new_link(window, cx))),
            )
    }

    fn list_column(&self, cx: &mut Context<Self>) -> Div {
        let field = native_search_field(("search", self.search_focus), &self.query)
            .placeholder(match self.place {
                Place::Unread => "Search Unread",
                _ => "Search",
            })
            .stretch()
            .on_change(cx.listener(|this, text: &String, _, cx| this.search(text, cx)));
        let field = if self.search_focus > 0 {
            field.editing(self.query.len()..self.query.len())
        } else {
            field
        };
        let bar = hstack()
            .w_full()
            .gap(px(8.))
            .px(px(12.))
            .pt(px(12.))
            .pb(px(8.))
            .child(div().flex_1().min_w_0().child(field))
            .when(self.os != Os::Linux, |bar| bar.child(self.add_button(cx)));

        let body = if self.shown.is_empty() {
            let message = if !self.query.trim().is_empty() {
                "No Results"
            } else if self.place == Place::Unread {
                "No Unread Links"
            } else {
                ""
            };
            vstack()
                .flex_1()
                .items_center()
                .justify_center()
                .px(px(24.))
                .child(
                    div()
                        .text_color(system_color(SystemColor::SecondaryLabel))
                        .child(message),
                )
                .into_any_element()
        } else {
            native_scroll("links-scroll", &self.list.0.borrow().base_handle)
                .container(
                    uniform_list(
                        "links",
                        self.shown.len(),
                        cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                            range
                                .filter_map(|at| this.shown.get(at).cloned())
                                .map(|link| this.row(&link, cx))
                                .collect::<Vec<_>>()
                        }),
                    )
                    .size_full()
                    .pb(px(12.))
                    .track_scroll(&self.list),
                )
                .flex_1()
                .into_any_element()
        };

        // Up and Down move through the list from the search field too; the rest need the list.
        vstack()
            .key_context("ReadingList")
            .on_action(cx.listener(|this, _: &SelectNext, _, cx| this.step(1, cx)))
            .on_action(cx.listener(|this, _: &SelectPrevious, _, cx| this.step(-1, cx)))
            .child(bar)
            .child(
                vstack()
                    .flex_1()
                    .min_h_0()
                    .key_context("LinkList")
                    .track_focus(&self.focus)
                    .child(body),
            )
    }

    fn row(&self, link: &Arc<Link>, cx: &mut Context<Self>) -> AnyElement {
        let id = link.id;
        let selected = self.selected == Some(id);
        let (fg, dim) = if selected {
            let fg = system_color(SystemColor::AlternateSelectedControlText);
            (fg, fg.opacity(0.8))
        } else {
            (
                system_color(SystemColor::Label),
                system_color(SystemColor::SecondaryLabel),
            )
        };
        let title = link.display_title();
        let untitled = link.title.trim().is_empty();
        let site = if untitled { None } else { host(&link.url) };
        let dot = div()
            .w(px(8.))
            .flex_none()
            .h(px(8.))
            .rounded_full()
            .when(link.unread, |dot| {
                dot.bg(if selected {
                    fg
                } else {
                    system_color(SystemColor::ControlAccent)
                })
            });
        let face = div()
            .id(("link", id))
            .w_full()
            .px(px(8.))
            .child(
                hstack()
                    .min_h(px(52.))
                    .py(px(8.))
                    .pl(px(10.))
                    .pr(px(12.))
                    .gap(px(10.))
                    .rounded(px(8.))
                    .text_color(fg)
                    .map(|row| {
                        if selected {
                            row.bg(system_color(SystemColor::SelectedContentBackground))
                        } else {
                            row.hover(|row| row.bg(system_color(SystemColor::QuaternarySystemFill)))
                        }
                    })
                    .child(dot)
                    .child(
                        vstack()
                            .flex_1()
                            .min_w_0()
                            .gap(px(2.))
                            .child(
                                div()
                                    .truncate()
                                    .when(untitled && link.url.trim().is_empty(), |d| {
                                        d.text_color(dim)
                                    })
                                    .child(title),
                            )
                            .children(site.map(|site| {
                                div()
                                    .truncate()
                                    .text_size(px(12.))
                                    .text_color(dim)
                                    .child(site)
                            })),
                    )
                    .when(link.private, |row| {
                        row.child(
                            native_symbol(("private", id), "lock", 12., FontWeight::NORMAL)
                                .ink(dim),
                        )
                    }),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                window.focus(&this.focus, cx);
                this.select(Some(id), cx);
            }));

        let read = if link.unread {
            "Mark as Read"
        } else {
            "Mark as Unread"
        };
        let mut entries = vec![
            MenuEntry::item("Open Link"),
            MenuEntry::item(read),
            MenuEntry::item("Copy Link"),
        ];
        if system::supports(Capability::Share) {
            entries.push(MenuEntry::item("Share…"));
        }
        entries.push(MenuEntry::separator());
        let delete_at = entries.len();
        entries.push(MenuEntry::item("Delete").symbol("trash"));
        native_context_menu(("link-menu", id), face)
            .entries(entries)
            .on_select(
                cx.listener(move |this, picked: &usize, window, cx| match *picked {
                    0 => this.open_link(id, window, cx),
                    1 => this.toggle_unread(id, cx),
                    2 => this.copy_link(id, window, cx),
                    3 if delete_at == 5 => this.share_link(id, window, cx),
                    at if at == delete_at => this.delete(id, window, cx),
                    _ => {}
                }),
            )
            .into_any_element()
    }

    /// A narrow window's way back from a link to the list.
    fn back_bar(&self, cx: &mut Context<Self>) -> Div {
        hstack().px(px(8.)).pt(px(8.)).child(
            native_button("back", self.place.title())
                .symbol("chevron.left")
                .on_click(cx.listener(|this, _: &(), _, cx| {
                    this.open = false;
                    cx.notify();
                })),
        )
    }

    fn detail(&mut self, cx: &mut Context<Self>) -> Div {
        let Some(link) = self.selected_link().cloned() else {
            return vstack().items_center().justify_center().child(
                div()
                    .text_color(system_color(SystemColor::SecondaryLabel))
                    .child("No Link Selected"),
            );
        };
        let id = link.id;
        let mut title = native_text_field(("title", id), &link.title)
            .placeholder("Title")
            .borderless()
            .font_size(22.)
            .stretch()
            .accessible_label("Title")
            .on_change(cx.listener(move |this, text: &String, _, cx| {
                let text = one_line(text);
                this.edit(id, cx, |link| link.title = text);
            }));
        if self.fresh.take() == Some(id) {
            title = title.editing(0..0);
        }
        let openable = openable(&link.url).is_some();

        let fields = form_section()
            .row(form_row(("url", id), "Link").entry(
                link.url.clone(),
                cx.listener(move |this, text: &String, _, cx| {
                    let text = one_line(text);
                    this.edit(id, cx, |link| link.url = text);
                }),
            ))
            .row(form_row(("note", id), "Note").entry(
                link.note.clone(),
                cx.listener(move |this, text: &String, _, cx| {
                    let text = one_line(text);
                    this.edit(id, cx, |link| link.note = text);
                }),
            ));

        let fields = fields.row(form_row(("unread", id), "Unread").switch(
            link.unread,
            cx.listener(move |this, on: &bool, _, cx| {
                let on = *on;
                this.edit(id, cx, |link| link.unread = on);
            }),
        ));
        let mut privacy = None;
        if self.vault != Vault::Unsupported {
            privacy = Some(
                form_section()
                    .title("Privacy")
                    .row(
                        form_row(("private", id), "Private")
                            .enabled(self.vault == Vault::Ready)
                            .switch(
                                link.private,
                                cx.listener(move |this, on: &bool, _, cx| {
                                    this.set_private(id, *on, cx)
                                }),
                            ),
                    )
                    .description(match self.vault {
                        Vault::Unavailable => vault_missing(self.os),
                        _ => vault_description(self.os),
                    }),
            );
        }

        let mut actions = form_section().row(
            form_button_row(
                ("open", id),
                "Open Link",
                cx.listener(move |this, _: &(), window, cx| this.open_link(id, window, cx)),
            )
            .enabled(openable),
        );
        if system::supports(Capability::Share) {
            actions = actions.row(
                form_button_row(
                    ("share", id),
                    "Share Link…",
                    cx.listener(move |this, _: &(), window, cx| this.share_link(id, window, cx)),
                )
                .enabled(openable && !self.busy.contains(&Busy::Share)),
            );
        }
        actions = actions
            .row(
                form_button_row(
                    ("copy", id),
                    "Copy Link",
                    cx.listener(move |this, _: &(), window, cx| this.copy_link(id, window, cx)),
                )
                .enabled(!link.url.trim().is_empty()),
            )
            .row(
                form_button_row(
                    ("delete", id),
                    "Delete Link",
                    cx.listener(move |this, _: &(), window, cx| this.delete(id, window, cx)),
                )
                .destructive(),
            );

        vstack().child(
            native_scroll(("detail", id), &self.detail_scroll)
                .size_full()
                .child(
                    vstack()
                        .w_full()
                        .child(
                            div()
                                .w_full()
                                .max_w(px(600.))
                                .mx_auto()
                                .px(px(12.))
                                .pt(px(20.))
                                .child(title),
                        )
                        .child(
                            native_form(("link-form", id))
                                .section(fields)
                                .sections(privacy)
                                .section(actions),
                        ),
                ),
        )
    }
}

/// Settings, the same rows on a phone's page and in a desktop's window.
fn settings_sections(list: &ReadingList, this: WeakEntity<ReadingList>) -> Vec<FormSection> {
    let on = |run: fn(&mut ReadingList, &mut Window, &mut Context<ReadingList>)| {
        let this = this.clone();
        move |_: &(), window: &mut Window, cx: &mut App| {
            this.update(cx, |list, cx| run(list, window, cx)).ok();
        }
    };
    let sort = {
        let this = this.clone();
        move |picked: &usize, _: &mut Window, cx: &mut App| {
            let sort = Sort::ALL[(*picked).min(Sort::ALL.len() - 1)];
            this.update(cx, |list, cx| list.set_prefs(cx, |prefs| prefs.sort = sort))
                .ok();
        }
    };
    let read_on_open = {
        let this = this.clone();
        move |on: &bool, _: &mut Window, cx: &mut App| {
            let on = *on;
            this.update(cx, |list, cx| {
                list.set_prefs(cx, |prefs| prefs.read_on_open = on)
            })
            .ok();
        }
    };
    let selected = Sort::ALL
        .iter()
        .position(|sort| *sort == list.prefs.sort)
        .unwrap_or(0);
    let mut general = form_section()
        .row(form_row("sort", "Sort").popup(Sort::ALL.map(Sort::label), selected, sort))
        .row(
            form_row("read-on-open", "Mark as Read When Opened")
                .switch(list.prefs.read_on_open, read_on_open),
        );
    if system::supports(Capability::Badge) {
        let this = this.clone();
        general = general.row(
            form_row("badge", "Unread Count on App Icon")
                .enabled(!list.busy.contains(&Busy::Badge))
                .switch(list.prefs.badge, move |on: &bool, window, cx| {
                    let on = *on;
                    this.update(cx, |list, cx| list.set_badge(on, window, cx))
                        .ok();
                }),
        );
    }
    let loading = list.storage == Storage::Loading;
    let data = form_section()
        .title("Links")
        .row(
            form_button_row("import", "Import…", on(ReadingList::import))
                .enabled(!loading && !list.busy.contains(&Busy::Import)),
        )
        .row(
            form_button_row("export", "Export…", on(ReadingList::export))
                .enabled(!list.links.is_empty() && !list.busy.contains(&Busy::Export)),
        )
        .row(
            form_button_row(
                "delete-all",
                "Delete All Links…",
                on(ReadingList::confirm_delete_all),
            )
            .destructive()
            .enabled(!list.links.is_empty()),
        );
    vec![general, data]
}

/// Settings on the desktop: a window of their own, kept in step with the list.
struct SettingsWindow {
    list: Entity<ReadingList>,
    scroll: ScrollHandle,
}

impl Render for SettingsWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::global(cx).clone();
        let weak = self.list.downgrade();
        let sections = settings_sections(self.list.read(cx), weak);
        native_root(
            div()
                .size_full()
                .font_family(theme.font_family.clone())
                .text_size(theme.font_size)
                .text_color(system_color(SystemColor::Label))
                .child(
                    native_scroll("settings", &self.scroll)
                        .child(native_form("settings-form").sections(sections)),
                ),
        )
        .title(settings_title(system::system_info().os))
    }
}

fn settings_title(os: Os) -> &'static str {
    match os {
        Os::Linux => "Preferences",
        _ => "Settings",
    }
}

fn vault_description(os: Os) -> &'static str {
    match os {
        Os::MacOs | Os::Ios => "Private links are kept in the Keychain, not in the list’s file.",
        Os::Windows => "Private links are kept in Credential Manager, not in the list’s file.",
        Os::Android => "Private links are encrypted with a key in Android Keystore.",
        _ => "Private links are kept in your keyring, not in the list’s file.",
    }
}

fn vault_missing(os: Os) -> &'static str {
    match os {
        Os::Linux => "Private links need an unlocked keyring.",
        _ => "Private links aren’t available right now.",
    }
}

/// The window's width beside the sidebar.
fn content_width(window: &Window, cx: &App) -> gpui::Pixels {
    let inset = cx
        .try_global::<SidebarMetrics>()
        .copied()
        .unwrap_or_default();
    window.viewport_size().width - inset.left - inset.right
}

fn hstack() -> Div {
    div().flex().flex_row().items_center()
}

fn vstack() -> Div {
    div().flex().flex_col()
}

// Menus and launch.

#[derive(Copy, Clone, Default)]
struct MenuState {
    selected: bool,
    unread: bool,
    any: bool,
}

thread_local! {
    static MENU: std::cell::Cell<MenuState> = std::cell::Cell::new(MenuState::default());
}

fn main() {
    gpui_platform::application().run(launch);
}

pelage::android_main!(launch);

fn launch(cx: &mut App) {
    let mut info = pelage::app_info!();
    info.id = "dev.sluke.pelage.reading-list".into();
    info.name = "Reading List".into();
    if let Err(error) = system::configure(info) {
        log::warn!("reading list: configure: {error}");
    }
    tokens::init(cx);
    install_menus(cx);
    let os = system::system_info().os;
    extend_menu(
        MenuSection::App,
        [MenuCommand::new(format!("{}…", settings_title(os)), OpenSettings).key("cmd-,")],
    );
    extend_menu(
        MenuSection::File,
        [
            MenuCommand::new("New Link", NewLink).key("cmd-n"),
            MenuCommand::separator(),
            MenuCommand::new("Import…", Import),
            MenuCommand::new("Export…", Export),
        ],
    );
    extend_menu(
        MenuSection::Edit,
        [MenuCommand::new("Find", Find).key("cmd-f")],
    );
    extend_menu(
        MenuSection::View,
        [
            MenuCommand::new(Place::All.title(), ShowAll).key("cmd-1"),
            MenuCommand::new(Place::Unread.title(), ShowUnread).key("cmd-2"),
        ],
    );
    add_menu(
        "Link",
        [
            MenuCommand::new("Open Link", OpenLink).key("cmd-enter"),
            MenuCommand::new("Mark as Read", ToggleUnread).key("cmd-shift-u"),
            MenuCommand::new("Copy Link", CopyLink).key("cmd-shift-c"),
            MenuCommand::new("Share Link…", ShareLink),
            MenuCommand::separator(),
            MenuCommand::new("Delete Link", DeleteLink),
        ],
    );
    on_menu_title(|action| {
        action.as_any().is::<ToggleUnread>().then(|| {
            let unread = MENU.with(|menu| menu.get().unread);
            SharedString::from(if unread {
                "Mark as Read"
            } else {
                "Mark as Unread"
            })
        })
    });
    on_menu_enabled(|action| {
        let state = MENU.with(|menu| menu.get());
        let any = action.as_any();
        if any.is::<OpenLink>()
            || any.is::<ToggleUnread>()
            || any.is::<CopyLink>()
            || any.is::<ShareLink>()
            || any.is::<DeleteLink>()
        {
            state.selected
        } else if any.is::<Export>() {
            state.any
        } else {
            true
        }
    });
    cx.bind_keys([
        KeyBinding::new("down", SelectNext, Some("ReadingList")),
        KeyBinding::new("up", SelectPrevious, Some("ReadingList")),
        KeyBinding::new("enter", OpenLink, Some("LinkList")),
        KeyBinding::new("backspace", DeleteLink, Some("LinkList")),
        KeyBinding::new("delete", DeleteLink, Some("LinkList")),
    ]);

    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1040.), px(700.)),
            cx,
        ))),
        window_min_size: Some(size(px(360.), px(440.))),
        app_id: Some(system::app_info().id),
        ..window_options()
    };
    let opened = cx.open_window(options, |window, cx| {
        window.set_window_title("Reading List");
        let sidebar = NativeSidebar::install(window, cx, SidebarOptions::default());
        let list = cx.new(|cx| ReadingList::new(Some(sidebar.clone()), cx));
        list.read(cx).update_sidebar();
        let weak = list.downgrade();
        sidebar.on_select(move |id, _, cx| {
            let place = id.as_deref().and_then(Place::named);
            weak.update(cx, |list, cx| match place {
                Some(place) => list.go(place, cx),
                // On a phone, Back to the root list.
                None => {
                    list.open = false;
                    cx.notify();
                }
            })
            .ok();
        });
        list
    });
    let Ok(window) = opened else {
        log::error!("reading list: the window did not open");
        cx.quit();
        return;
    };

    on_window(cx, window, |list, window, cx, _: &NewLink| {
        list.new_link(window, cx)
    });
    on_window(cx, window, |list, window, cx, _: &Import| {
        list.import(window, cx)
    });
    on_window(cx, window, |list, window, cx, _: &Export| {
        list.export(window, cx)
    });
    on_window(cx, window, |list, _, cx, _: &ShowAll| {
        list.go(Place::All, cx)
    });
    on_window(cx, window, |list, _, cx, _: &ShowUnread| {
        list.go(Place::Unread, cx)
    });
    on_window(cx, window, |list, _, cx, _: &Find| list.find(cx));
    on_selected(cx, window, |list, id, window, cx, _: &OpenLink| {
        list.open_link(id, window, cx)
    });
    on_selected(cx, window, |list, id, _, cx, _: &ToggleUnread| {
        list.toggle_unread(id, cx)
    });
    on_selected(cx, window, |list, id, window, cx, _: &CopyLink| {
        list.copy_link(id, window, cx)
    });
    on_selected(cx, window, |list, id, window, cx, _: &ShareLink| {
        list.share_link(id, window, cx)
    });
    on_selected(cx, window, |list, id, window, cx, _: &DeleteLink| {
        list.delete(id, window, cx)
    });
    on_window(cx, window, |list, _, cx, _: &OpenSettings| {
        list.open_settings(cx)
    });
    quit_after(cx);
    cx.activate(true);
}

fn on_window<A: gpui::Action + Clone>(
    cx: &mut App,
    window: WindowHandle<ReadingList>,
    run: impl Fn(&mut ReadingList, &mut Window, &mut Context<ReadingList>, &A) + 'static,
) {
    let run = Rc::new(run);
    cx.on_action(move |action: &A, cx| {
        let (run, action) = (run.clone(), action.clone());
        // Deferred: a shortcut pressed in the main window arrives while that window is busy.
        cx.defer(move |cx| {
            window
                .update(cx, |list, window, cx| run(list, window, cx, &action))
                .ok();
        });
    });
}

/// An action on the selected link; nothing without one.
fn on_selected<A: gpui::Action + Clone>(
    cx: &mut App,
    window: WindowHandle<ReadingList>,
    run: impl Fn(&mut ReadingList, u64, &mut Window, &mut Context<ReadingList>, &A) + 'static,
) {
    on_window(cx, window, move |list, window, cx, action: &A| {
        if let Some(id) = list.selected_link().map(|link| link.id) {
            run(list, id, window, cx, action);
        }
    });
}

/// `NG_QUIT_AFTER=<seconds>` quits on its own, for runs that screenshot first.
fn quit_after(cx: &mut App) {
    let Some(seconds) = std::env::var("NG_QUIT_AFTER")
        .ok()
        .and_then(|value| value.trim().parse::<f64>().ok())
        .filter(|seconds| seconds.is_finite() && *seconds >= 0.)
    else {
        return;
    };
    cx.spawn(async move |cx| {
        cx.background_executor()
            .timer(Duration::from_secs_f64(seconds.min(86_400.)))
            .await;
        cx.update(|cx| cx.quit());
    })
    .detach();
}

// The file, search and text: plain functions, tested below.

const HEADER: &str = "reading-list 1";
const PRIVATE_HEADER: &str = "reading-list-private 1";

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// The links in `place` that match every word, sorted, and how many links are unread.
fn filter(
    links: &[Arc<Link>],
    words: &[String],
    place: Place,
    sort: Sort,
) -> (Vec<Arc<Link>>, usize) {
    let unread = links.iter().filter(|link| link.unread).count();
    let mut shown: Vec<Arc<Link>> = links
        .iter()
        .filter(|link| place != Place::Unread || link.unread)
        .filter(|link| link.matches(words))
        .cloned()
        .collect();
    match sort {
        Sort::Newest => shown.sort_by(|a, b| b.added.cmp(&a.added).then(b.id.cmp(&a.id))),
        Sort::Oldest => shown.sort_by(|a, b| a.added.cmp(&b.added).then(a.id.cmp(&b.id))),
        Sort::Title => {
            let mut keyed: Vec<(String, Arc<Link>)> = shown
                .into_iter()
                .map(|link| (link.display_title().to_lowercase(), link))
                .collect();
            keyed.sort_by(|a, b| match a.0.cmp(&b.0) {
                Ordering::Equal => a.1.id.cmp(&b.1.id),
                other => other,
            });
            shown = keyed.into_iter().map(|(_, link)| link).collect();
        }
    }
    (shown, unread)
}

/// One field of a line: tabs, line breaks and backslashes escaped.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c => out.push(c),
        }
    }
    out
}

fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

fn serialize<'a>(
    links: impl Iterator<Item = &'a Arc<Link>>,
    prefs: Option<Prefs>,
    header: &str,
) -> String {
    let mut out = format!("{header}\n");
    if let Some(prefs) = prefs {
        out.push_str(&format!(
            "prefs\t{}\t{}\t{}\n",
            prefs.sort.key(),
            u8::from(prefs.read_on_open),
            u8::from(prefs.badge)
        ));
    }
    for link in links {
        out.push_str(&format!(
            "link\t{}\t{}\t{}\t{}\t{}\t{}\n",
            link.id,
            link.added,
            u8::from(link.unread),
            escape(&link.title),
            escape(&link.url),
            escape(&link.note)
        ));
    }
    out
}

/// Links and settings from a file `serialize` wrote. A line it cannot read is skipped, so one bad
/// line costs one link rather than the list; a file of another kind is an error, and is left as
/// it is.
fn parse(text: &str, header: &str) -> Result<(Vec<Link>, Option<Prefs>), &'static str> {
    let mut lines = text.lines();
    if lines.next().map(str::trim_end) != Some(header) {
        return Err("not a reading list file, or one from a newer version");
    }
    let mut links = Vec::new();
    let mut prefs = None;
    let mut seen = HashSet::new();
    for line in lines {
        let fields: Vec<&str> = line.split('\t').collect();
        match fields.as_slice() {
            ["prefs", sort, read_on_open, badge, ..] => {
                prefs = Some(Prefs {
                    sort: Sort::ALL
                        .into_iter()
                        .find(|known| known.key() == *sort)
                        .unwrap_or_default(),
                    read_on_open: *read_on_open == "1",
                    badge: *badge == "1",
                });
            }
            ["link", id, added, unread, title, url, note, ..] => {
                let (Ok(id), Ok(added)) = (id.parse::<u64>(), added.parse::<u64>()) else {
                    continue;
                };
                if !seen.insert(id) {
                    continue;
                }
                links.push(Link {
                    id,
                    title: unescape(title),
                    url: unescape(url),
                    note: unescape(note),
                    added,
                    unread: *unread == "1",
                    private: false,
                });
            }
            _ => {}
        }
    }
    Ok((links, prefs))
}

/// Writes next to `path` and renames over it, so a crash leaves the old file or the new one,
/// never half of either.
fn write_atomically(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let partial = path.with_extension("tsv.partial");
    let written = (|| {
        let mut file = std::fs::File::create(&partial)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        std::fs::rename(&partial, path)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    written
}

/// Titles and addresses for an export: a title line, its link, a blank line.
fn export_text<'a>(links: impl Iterator<Item = &'a Arc<Link>>) -> String {
    let mut out = String::new();
    for link in links {
        let title = clean_line(&link.title);
        if !title.is_empty() {
            out.push_str(&title);
            out.push('\n');
        }
        out.push_str(&clean_line(&link.url));
        out.push_str("\n\n");
    }
    out
}

/// Every web link in a file, with the line before it as its title when that line is not a link
/// itself; an export reads back as it was written. At most 100,000 links from files up to 16 MB.
fn read_links(path: &Path) -> Result<Vec<(String, String)>, String> {
    const LIMIT: u64 = 16 * 1024 * 1024;
    let size = std::fs::metadata(path)
        .map_err(|error| error.kind().to_string())?
        .len();
    if size > LIMIT {
        return Err("the file is larger than 16 MB".into());
    }
    let bytes = std::fs::read(path).map_err(|error| error.kind().to_string())?;
    Ok(links_in(&String::from_utf8_lossy(&bytes)))
}

fn links_in(text: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    let mut previous = "";
    for line in text.lines() {
        let line = line.trim();
        for word in line.split(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>')) {
            let word = word.trim_end_matches([',', '.', ')', ';']);
            let Some(url) = web_link(word) else {
                continue;
            };
            if !seen.insert(url.clone()) {
                continue;
            }
            let title = if line == word && web_link(previous).is_none() {
                clean_line(previous)
            } else {
                String::new()
            };
            found.push((title.chars().take(500).collect(), url));
            if found.len() >= 100_000 {
                return found;
            }
        }
        if !line.is_empty() {
            previous = line;
        }
    }
    found
}

fn web_link(word: &str) -> Option<String> {
    let lower = word
        .get(..8)
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if !(lower.starts_with("https://") || lower.starts_with("http://")) || word.len() > 8 * 1024 {
        return None;
    }
    url::Url::parse(word)
        .ok()
        .filter(|url| url.host_str().is_some())
        .map(String::from)
}

/// The address to open: as typed when it is a web link, with `https://` in front when it is a
/// bare name like `example.com`.
fn openable(url: &str) -> Option<String> {
    let url = url.trim();
    if url.is_empty() || url.chars().any(char::is_whitespace) {
        return None;
    }
    if let Some(link) = web_link(url) {
        return Some(link);
    }
    if url.contains("://") || !url.contains('.') {
        return None;
    }
    web_link(&format!("https://{url}"))
}

/// The site, without `www.`.
fn host(url: &str) -> Option<String> {
    let link = openable(url)?;
    let parsed = url::Url::parse(&link).ok()?;
    let host = parsed.host_str()?;
    Some(host.strip_prefix("www.").unwrap_or(host).to_owned())
}

/// Text as typed, on one line: control characters become spaces. Not trimmed, so a space typed
/// at the end survives until the next character.
fn one_line(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// One line of text, without control characters or surrounding space.
fn clean_line(text: &str) -> String {
    one_line(text).trim().to_owned()
}

fn grouped(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

fn demo_count() -> Option<usize> {
    std::env::var("NG_READING_LIST_DEMO")
        .ok()
        .and_then(|value| value.trim().parse::<usize>().ok())
        .map(|count| count.min(200_000))
}

/// Generated links on reserved example domains: long titles, other scripts and right-to-left text
/// among them, so every row shape shows.
fn demo_links(count: usize) -> Vec<Link> {
    const TOPICS: [&str; 12] = [
        "Typography",
        "Rust",
        "Gardening",
        "Bread",
        "Cycling",
        "Architecture",
        "Photography",
        "Sleep",
        "Climate",
        "Jazz",
        "Chess",
        "Mountains",
    ];
    const SHAPES: [&str; 8] = [
        "A Short Guide to {}",
        "{} for Beginners",
        "What I Learned From a Year of {}",
        "The Quiet History of {}",
        "{}: Notes From the Field",
        "Why {} Matters More Than You Think, and What Ten Years of Getting It Wrong Taught Me About Patience",
        "{} in Ten Pictures",
        "Ask an Expert: {}",
    ];
    const OTHER: [&str; 6] = [
        "Ελληνική τυπογραφία στην πράξη",
        "日本語の組版について",
        "دليل القراءة البطيئة",
        "מדריך לקריאה איטית",
        "Путеводитель по горам Кавказа",
        "Café, crème brûlée & co.",
    ];
    const SITES: [&str; 4] = [
        "example.com",
        "example.org",
        "example.net",
        "www.example.com",
    ];
    let start = now().saturating_sub(count as u64 * 3_600);
    let mut seed = 0x2545_f491_u32;
    (0..count)
        .map(|i| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let topic = TOPICS[i % TOPICS.len()];
            let title = if seed.is_multiple_of(9) {
                OTHER[(seed as usize / 9) % OTHER.len()].to_owned()
            } else {
                SHAPES[(seed as usize / 3) % SHAPES.len()].replace("{}", topic)
            };
            let site = SITES[(seed as usize >> 4) % SITES.len()];
            let slug: String = topic.to_lowercase();
            Link {
                id: i as u64 + 1,
                title,
                url: format!("https://{site}/{slug}/{}", i + 1),
                note: String::new(),
                added: start + i as u64 * 3_600,
                unread: !seed.is_multiple_of(3),
                private: false,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(id: u64, title: &str, url: &str) -> Arc<Link> {
        Arc::new(Link {
            added: id,
            ..Link::new(id, title.into(), url.into())
        })
    }

    #[test]
    fn a_saved_list_reads_back_as_it_was() {
        let links = [
            link(1, "Tabs\tand\nlines \\ too", "https://example.com/a"),
            Arc::new(Link {
                note: "مرحبا".into(),
                unread: false,
                ..(*link(2, "日本語", "example.org")).clone()
            }),
        ];
        let prefs = Prefs {
            sort: Sort::Title,
            read_on_open: false,
            badge: true,
        };
        let text = serialize(links.iter(), Some(prefs), HEADER);
        let (read, read_prefs) = parse(&text, HEADER).unwrap();
        assert_eq!(read_prefs, Some(prefs));
        let expected: Vec<Link> = links
            .iter()
            .map(|link| Link {
                private: false,
                ..(**link).clone()
            })
            .collect();
        assert_eq!(read, expected);
    }

    #[test]
    fn a_file_of_another_kind_is_refused_and_a_bad_line_is_skipped() {
        assert!(parse("something else\n", HEADER).is_err());
        assert!(parse("", HEADER).is_err());
        let text = format!(
            "{HEADER}\nlink\tx\t1\t1\ta\tb\tc\nlink\t2\t1\t1\tkept\turl\t\nlink\t2\t1\t1\tdup\turl\t\n"
        );
        let (links, prefs) = parse(&text, HEADER).unwrap();
        assert_eq!(prefs, None);
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].title, "kept");
    }

    #[test]
    fn escaping_round_trips_any_text() {
        for text in ["", "\\", "\\t", "a\tb", "\n\r\\n", "trailing\\", "ελληνικά"] {
            assert_eq!(unescape(&escape(text)), text);
            assert!(!escape(text).contains(['\t', '\n', '\r']));
        }
    }

    #[test]
    fn search_needs_every_word_in_any_field_ignoring_case() {
        let links = [
            link(1, "Bread for Beginners", "https://example.com/bread"),
            link(2, "Ελληνική τυπογραφία", "https://example.org/type"),
            Arc::new(Link {
                unread: false,
                ..(*link(3, "Sourdough", "https://example.net/BREAD")).clone()
            }),
        ];
        let words = |query: &str| -> Vec<String> {
            query.split_whitespace().map(str::to_lowercase).collect()
        };
        let ids = |(shown, _): (Vec<Arc<Link>>, usize)| -> Vec<u64> {
            shown.iter().map(|link| link.id).collect()
        };
        assert_eq!(
            ids(filter(&links, &words("bread"), Place::All, Sort::Oldest)),
            [1, 3]
        );
        assert_eq!(
            ids(filter(
                &links,
                &words("BREAD begin"),
                Place::All,
                Sort::Oldest
            )),
            [1]
        );
        assert_eq!(
            ids(filter(
                &links,
                &words("ΤΥΠΟΓΡΑΦΊΑ"),
                Place::All,
                Sort::Oldest
            )),
            [2]
        );
        assert_eq!(
            ids(filter(&links, &[], Place::Unread, Sort::Newest)),
            [2, 1]
        );
        assert_eq!(ids(filter(&links, &[], Place::All, Sort::Title)), [1, 3, 2]);
        assert_eq!(filter(&links, &[], Place::All, Sort::Title).1, 2);
    }

    #[test]
    fn only_web_links_open_and_a_bare_name_gets_https() {
        assert_eq!(
            openable("example.com/a").as_deref(),
            Some("https://example.com/a")
        );
        assert_eq!(
            openable(" https://example.com ").as_deref(),
            Some("https://example.com/")
        );
        assert_eq!(
            openable("http://example.com").as_deref(),
            Some("http://example.com/")
        );
        for refused in [
            "",
            "javascript:alert(1)",
            "file:///etc/passwd",
            "ftp://example.com",
            "two words.com",
            "localhost",
        ] {
            assert_eq!(openable(refused), None, "{refused}");
        }
        assert_eq!(
            host("https://www.example.com/a").as_deref(),
            Some("example.com")
        );
    }

    #[test]
    fn an_export_imports_as_it_was_written() {
        let links = [
            link(1, "First", "https://example.com/1"),
            link(2, "", "https://example.com/2"),
        ];
        let found = links_in(&export_text(links.iter()));
        assert_eq!(
            found,
            [
                ("First".to_owned(), "https://example.com/1".to_owned()),
                (String::new(), "https://example.com/2".to_owned()),
            ]
        );
    }

    #[test]
    fn import_finds_links_in_any_text_once_each() {
        let html = r#"<a href="https://example.com/a">A</a> see https://example.org/b, and javascript:alert(1)
https://example.com/a"#;
        let urls: Vec<String> = links_in(html).into_iter().map(|(_, url)| url).collect();
        assert_eq!(urls, ["https://example.com/a", "https://example.org/b"]);
    }

    #[test]
    fn a_blank_title_shows_the_site_or_a_placeholder() {
        assert_eq!(
            link(1, "  ", "https://www.example.com/x").display_title(),
            "example.com"
        );
        assert_eq!(link(1, "", "").display_title(), "New Link");
        assert_eq!(link(1, " Kept ", "").display_title(), "Kept");
    }

    #[test]
    fn demo_links_are_unique_and_on_example_domains() {
        let links = demo_links(500);
        let ids: HashSet<u64> = links.iter().map(|link| link.id).collect();
        assert_eq!(ids.len(), 500);
        assert!(
            links
                .iter()
                .all(|link| host(&link.url).is_some_and(|host| host.starts_with("example.")))
        );
    }

    #[test]
    fn numbers_group_by_thousands() {
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(1000), "1,000");
        assert_eq!(grouped(1234567), "1,234,567");
    }
}
