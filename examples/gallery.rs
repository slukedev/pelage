//! The gallery: every control family in realistic use, from one codebase on macOS, Windows and
//! Linux. It is also the template to copy: no `cfg`, only the shared API.
//!
//! `NG_GALLERY_PAGE=<page>` opens a page at launch (on iPhone, pushed over the list, with Back),
//! `NG_QUIT_AFTER=<seconds>` quits on its own,
//! and each handler logs one `gallery:` line at info level, so a smoke test can see it fire.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use gpui::{
    AnyElement, App, Bounds, ClipboardItem, Context, Div, FontFeatures, FontWeight, Hsla, Render,
    Rgba, ScrollHandle, SharedString, Task, UniformListScrollHandle, Window, WindowBounds,
    WindowHandle, WindowOptions, actions, div, prelude::*, px, relative, size, uniform_list,
};
use pelage::dialogs::{self, DialogError, OpenOptions, SaveOptions};
use pelage::sidebar::{
    NativeSidebar, SidebarItem, SidebarMetrics, SidebarOptions, SidebarRowSize, sidebar_group,
    sidebar_item,
};
use pelage::tokens::{Appearance, SystemColor, accent, system_color, window_background};
use pelage::{
    Alert, AlertRole, Animation, ControlSize, DateElements, Debounce, Easing, FormRow, FormSection,
    LabelAlign, Latest, LevelStyle, MenuCommand, MenuEntry, MenuOrigin, MenuSection, Motion,
    NativeScroll, NativeStepper, NativeTabs, NativeTextView, Spring, Theme, Toast, TrackingMode,
    animate, extend_menu, form_button_row, form_row, form_section, install_menus, native_button,
    native_color_well, native_combo_box, native_context_menu, native_date_picker, native_form,
    native_label, native_level, native_link, native_progress, native_root, native_scroll,
    native_search_field, native_segmented, native_slider, native_spinner, native_stepper,
    native_symbol, native_tabs, native_text_field, native_text_view, present_alert,
    replace_about_row, show_toast, spawn_background, tokens, window_options,
};

actions!(gallery, [About, Open, Save]);

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
enum Page {
    Controls,
    Text,
    Notes,
    Pickers,
    Menus,
    Lists,
    Dialogs,
    Motion,
    Theme,
}

impl Page {
    const ALL: [Page; 9] = [
        Page::Controls,
        Page::Text,
        Page::Notes,
        Page::Pickers,
        Page::Menus,
        Page::Lists,
        Page::Dialogs,
        Page::Motion,
        Page::Theme,
    ];

    fn title(self) -> &'static str {
        match self {
            Page::Controls => "Controls",
            Page::Text => "Text",
            Page::Notes => "Notes",
            Page::Pickers => "Pickers",
            Page::Menus => "Menus",
            Page::Lists => "Lists",
            Page::Dialogs => "Dialogs",
            Page::Motion => "Motion",
            Page::Theme => "Theme",
        }
    }

    fn symbol(self) -> &'static str {
        match self {
            Page::Controls => "square.grid.2x2",
            Page::Text => "pencil",
            Page::Notes => "doc.text",
            Page::Pickers => "calendar",
            Page::Menus => "ellipsis.circle",
            Page::Lists => "list.bullet",
            Page::Dialogs => "folder",
            Page::Motion => "play.fill",
            Page::Theme => "sun.max",
        }
    }

    fn named(name: &str) -> Option<Page> {
        Page::ALL
            .into_iter()
            .find(|page| page.title().eq_ignore_ascii_case(name.trim()))
    }
}

const SOUNDS: [&str; 3] = ["Messages", "Reminders", "Calls"];
const DELIVERY: [&str; 3] = ["Instantly", "Hourly", "Daily"];
const SIZES: [&str; 3] = ["Small", "Medium", "Large"];
const REPEAT: [&str; 5] = ["Never", "Daily", "Weekly", "Monthly", "Yearly"];
const ALERTS: [&str; 4] = [
    "None",
    "At time of event",
    "5 minutes before",
    "1 hour before",
];
const STYLES: [(&str, &str); 3] = [
    ("Bold", "bold"),
    ("Italic", "italic"),
    ("Underline", "underline"),
];
const ALIGNS: [(&str, &str); 3] = [
    ("Left", "text.alignleft"),
    ("Center", "text.aligncenter"),
    ("Right", "text.alignright"),
];
const TAGS: [(&str, SystemColor); 4] = [
    ("Red", SystemColor::SystemRed),
    ("Orange", SystemColor::SystemOrange),
    ("Green", SystemColor::SystemGreen),
    ("Blue", SystemColor::SystemBlue),
];
const NAMED_COLORS: [(&str, SystemColor); 13] = [
    ("Red", SystemColor::SystemRed),
    ("Orange", SystemColor::SystemOrange),
    ("Yellow", SystemColor::SystemYellow),
    ("Green", SystemColor::SystemGreen),
    ("Mint", SystemColor::SystemMint),
    ("Teal", SystemColor::SystemTeal),
    ("Cyan", SystemColor::SystemCyan),
    ("Blue", SystemColor::SystemBlue),
    ("Indigo", SystemColor::SystemIndigo),
    ("Purple", SystemColor::SystemPurple),
    ("Pink", SystemColor::SystemPink),
    ("Brown", SystemColor::SystemBrown),
    ("Gray", SystemColor::SystemGray),
];
const LINK_SCHEMES: [&str; 2] = ["https", "mailto"];
const NOTE_TABS: [&str; 3] = ["Note", "Links", "States"];

#[derive(Clone, PartialEq)]
struct Settings {
    notifications: bool,
    sounds: [bool; 3],
    volume: f64,
    delivery: usize,
    row_size: usize,
    interval: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            notifications: true,
            sounds: [true, false, true],
            volume: 0.6,
            delivery: 0,
            row_size: 1,
            interval: 15.,
        }
    }
}

struct Editor {
    styles: [bool; 3],
    align: usize,
    size: String,
    headline: String,
    name: String,
    email: String,
    password: String,
}

struct Event {
    seconds: f64,
    repeat: usize,
    alert: usize,
    color: Hsla,
    location: PathBuf,
}

#[derive(Clone)]
struct Tile {
    id: usize,
    name: String,
    folder: bool,
    tag: Option<usize>,
}

#[derive(Clone)]
struct Item {
    name: String,
    kind: Kind,
    bytes: u64,
}

#[derive(Copy, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Folder,
    Document,
    Image,
    Audio,
}

impl Kind {
    fn symbol(self) -> &'static str {
        match self {
            Kind::Document => "doc.text",
            Kind::Image => "photo",
            Kind::Audio => "music.note",
            Kind::Folder => "folder",
        }
    }
}

/// One lane: a puck moving with one of the platform's easings, from where it was.
struct Lane {
    name: &'static str,
    easing: Easing,
    from: f32,
    to: f32,
    animation: Option<Animation>,
}

impl Lane {
    /// Where the puck is drawn this frame, asking for the next while it moves. Paint only.
    fn at(&self, window: &Window) -> f32 {
        match &self.animation {
            Some(animation) => self.between(animate(window, animation)),
            None => self.to,
        }
    }

    /// Where the puck is now, outside paint: a tap mid-flight starts from there.
    fn now(&self) -> f32 {
        match &self.animation {
            Some(animation) => self.between(animation.progress(Instant::now())),
            None => self.to,
        }
    }

    fn between(&self, progress: f32) -> f32 {
        self.from + (self.to - self.from) * progress
    }
}

struct Gallery {
    page: Page,
    sidebar: Option<NativeSidebar>,
    scroll: ScrollHandle,

    settings: Settings,
    backup: Option<f64>,
    backed_up: bool,
    backup_task: Option<Task<()>>,

    editor: Editor,
    event: Event,

    tiles: Vec<Tile>,
    next_tile: usize,
    by_kind: bool,
    picked_tile: Option<usize>,

    items: Arc<Vec<Item>>,
    folded: Arc<Vec<String>>,
    shown: Vec<usize>,
    query: String,
    selected: Option<usize>,
    latest: Latest,
    debounce: Debounce,
    filtering: Option<Task<()>>,
    list: UniformListScrollHandle,
    refresh: Option<Task<()>>,

    opened: Vec<PathBuf>,
    saved_to: Option<PathBuf>,
    url: String,
    url_refused: bool,
    drafts: usize,

    lanes: Vec<Lane>,
    reduce_motion: bool,

    notes_tab: usize,
    note: String,
    links_followed: usize,
}

impl Gallery {
    fn new(page: Page) -> Self {
        let (items, folded) = listed_items();
        let motion = Motion::native();
        let mut easings = [motion.quick, motion.standard];
        easings.sort_by_key(Easing::duration);
        let lanes = [
            ("Quick", easings[0]),
            ("Smooth", easings[1]),
            ("Bouncy", Easing::Spring(Spring::new(0.6, 0.55))),
        ]
        .into_iter()
        .map(|(name, easing)| Lane {
            name,
            easing,
            from: 0.,
            to: 0.,
            animation: None,
        })
        .collect();
        Self {
            page,
            sidebar: None,
            scroll: ScrollHandle::new(),
            settings: Settings::default(),
            backup: None,
            backed_up: false,
            backup_task: None,
            editor: Editor {
                styles: [true, false, false],
                align: 0,
                size: "24".into(),
                headline: "Native everywhere".into(),
                name: "Ada Lovelace".into(),
                email: String::new(),
                password: String::new(),
            },
            event: Event {
                seconds: today_at(9, 30),
                repeat: 2,
                alert: 3,
                color: system_color(SystemColor::SystemPurple),
                location: std::env::home_dir()
                    .map(|home| home.join("Documents"))
                    .unwrap_or_else(|| PathBuf::from("Documents")),
            },
            tiles: [
                ("Projects", true, Some(3)),
                ("Invoices", true, None),
                ("Roadmap.pdf", false, Some(0)),
                ("Meeting Notes.txt", false, None),
                ("Household Budget.ods", false, Some(2)),
                ("Holiday Photos", true, None),
            ]
            .into_iter()
            .enumerate()
            .map(|(id, (name, folder, tag))| Tile {
                id,
                name: name.into(),
                folder,
                tag,
            })
            .collect(),
            next_tile: 6,
            by_kind: false,
            picked_tile: None,
            shown: (0..items.len()).collect(),
            items,
            folded,
            query: String::new(),
            selected: None,
            latest: Latest::default(),
            debounce: Debounce::new(Duration::from_millis(80)),
            filtering: None,
            list: UniformListScrollHandle::new(),
            refresh: None,
            opened: Vec::new(),
            saved_to: None,
            url: "https://github.com/slukedev/pelage".into(),
            url_refused: false,
            drafts: 1,
            lanes,
            reduce_motion: false,
            notes_tab: 0,
            note: "Pick up the prints on Friday.\nCall the framer about the oak frame.".into(),
            links_followed: 0,
        }
    }

    fn show(&mut self, page: Page, cx: &mut Context<Self>) {
        if self.page != page {
            note(format_args!("page {}", page.title()));
            self.page = page;
            self.scroll.set_offset(Default::default());
            cx.notify();
        }
    }

    fn set_row_size(&mut self, index: usize) {
        self.settings.row_size = index;
        if let Some(sidebar) = &self.sidebar {
            sidebar.set_row_size(
                [
                    SidebarRowSize::Small,
                    SidebarRowSize::Medium,
                    SidebarRowSize::Large,
                ][index.min(2)],
            );
        }
    }

    fn toggle_backup(&mut self, cx: &mut Context<Self>) {
        if self.backup_task.take().is_some() {
            note("backup stopped");
            self.backup = None;
            cx.notify();
            return;
        }
        note("backup started");
        self.backup = Some(0.);
        self.backed_up = false;
        const PREPARE: u32 = 12;
        const STEPS: u32 = 60;
        self.backup_task = Some(cx.spawn(async move |this, cx| {
            for step in 1..=STEPS {
                cx.background_executor()
                    .timer(Duration::from_millis(40))
                    .await;
                let done = step == STEPS;
                let alive = this.update(cx, |this, cx| {
                    this.backup = (!done).then(|| {
                        f64::from(step.saturating_sub(PREPARE)) / f64::from(STEPS - PREPARE)
                    });
                    if done {
                        note("backup finished");
                        this.backed_up = true;
                        this.backup_task = None;
                    }
                    cx.notify();
                });
                if alive.is_err() {
                    return;
                }
            }
        }));
        cx.notify();
    }

    /// Reads the list again off the UI thread; the pull's spinner shows until it is back.
    fn refresh_items(&mut self, cx: &mut Context<Self>) {
        if self.refresh.is_some() {
            return;
        }
        let read = cx.background_executor().spawn(async { listed_items() });
        self.refresh = Some(cx.spawn(async move |this, cx| {
            let (items, folded) = read.await;
            this.update(cx, |this, cx| {
                this.shown = matches(&folded, &this.query);
                this.items = items;
                this.folded = folded;
                this.refresh = None;
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn search(&mut self, query: &str, cx: &mut Context<Self>) {
        if self.query == query {
            return;
        }
        self.query = query.to_owned();
        let typed = Instant::now();
        let start = {
            let query = self.query.clone();
            let folded = self.folded.clone();
            let latest = self.latest.clone();
            let this = cx.entity().downgrade();
            move |cx: &App| {
                spawn_background(
                    cx,
                    &latest,
                    move || {
                        let started = Instant::now();
                        let hits = matches(&folded, &query);
                        (query, hits, started.elapsed())
                    },
                    move |(query, hits, took), cx| {
                        note(format_args!(
                            "filter {query:?} -> {} rows in {:.2} ms, {:.1} ms after typing",
                            hits.len(),
                            took.as_secs_f64() * 1e3,
                            typed.elapsed().as_secs_f64() * 1e3
                        ));
                        this.update(cx, |this, cx| {
                            this.shown = hits;
                            this.filtering = None;
                            this.list.scroll_to_item(0, gpui::ScrollStrategy::Top);
                            cx.notify();
                        })
                        .ok();
                    },
                )
            }
        };
        if self.query.trim().is_empty() {
            self.debounce.cancel();
            self.filtering = Some(start(cx));
        } else {
            let this = cx.entity().downgrade();
            self.debounce.call(cx, move |cx| {
                let task = start(cx);
                this.update(cx, |this, _| this.filtering = Some(task)).ok();
            });
        }
        cx.notify();
    }

    fn delete_item(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(item) = self.items.get(index) else {
            return;
        };
        note(format_args!("delete {}", item.name));
        Arc::make_mut(&mut self.items).remove(index);
        Arc::make_mut(&mut self.folded).remove(index);
        self.shown.retain(|&shown| shown != index);
        for shown in &mut self.shown {
            if *shown > index {
                *shown -= 1;
            }
        }
        self.selected = None;
        cx.notify();
    }

    fn open_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        note("open");
        let picked = dialogs::open_files(window, cx, OpenOptions::files().multiple());
        cx.spawn_in(window, async move |this, cx| {
            let picked = picked.await;
            this.update_in(cx, |this, window, cx| {
                match picked {
                    Ok(paths) => {
                        note(format_args!("opened {} files", paths.len()));
                        if !paths.is_empty() {
                            this.opened = paths;
                        }
                    }
                    Err(error) => failed(&error, window, cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn choose_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        note("choose folder");
        let options = OpenOptions::directory().folder(self.event.location.clone());
        let picked = dialogs::open_files(window, cx, options);
        cx.spawn_in(window, async move |this, cx| {
            let picked = picked.await;
            this.update_in(cx, |this, window, cx| {
                match picked {
                    Ok(paths) => {
                        if let Some(path) = paths.into_iter().next() {
                            note(format_args!("folder -> {}", path.display()));
                            this.event.location = path;
                        }
                    }
                    Err(error) => failed(&error, window, cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn save_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        note("save");
        let text = format!("{}\n", self.editor.headline);
        let saved = dialogs::save_file_with(
            window,
            cx,
            SaveOptions::new().name("Gallery.txt"),
            move || text.into_bytes(),
        );
        cx.spawn_in(window, async move |this, cx| {
            let answer = saved.await;
            note(format_args!(
                "save -> {}",
                if matches!(answer, Ok(Some(_))) {
                    "saved"
                } else {
                    "none"
                }
            ));
            this.update_in(cx, |this, window, cx| {
                match answer {
                    Ok(Some(path)) => this.saved_to = Some(path),
                    Ok(None) => {}
                    Err(error) => failed(&error, window, cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn open_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        note(format_args!("open link {:?}", self.url));
        let opened = dialogs::open_url_allowing(window, cx, &self.url, &LINK_SCHEMES);
        cx.spawn_in(window, async move |this, cx| {
            let opened = opened.await;
            this.update_in(cx, |this, window, cx| {
                this.url_refused = matches!(opened, Err(DialogError::Refused(_)));
                match opened {
                    Ok(()) => {}
                    Err(DialogError::Refused(_)) => {
                        note("link refused");
                        show_toast(Toast::new("Only web links can open"), window, cx);
                    }
                    Err(error) => failed(&error, window, cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn delete_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let alert = Alert::new("Delete Draft?")
            .message("It cannot be recovered.")
            .button("Cancel", AlertRole::Cancel)
            .button("Delete", AlertRole::Destructive);
        let answer = present_alert(alert, window, cx);
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            note(format_args!("alert Delete Draft -> {answer:?}"));
            if answer != Some(1) {
                return;
            }
            this.update_in(cx, |this, window, cx| {
                this.drafts = this.drafts.saturating_sub(1);
                let undo = cx.entity().downgrade();
                show_toast(
                    Toast::new("Draft deleted").action("Undo", move |_, cx| {
                        note("undo");
                        undo.update(cx, |this, cx| {
                            this.drafts += 1;
                            cx.notify();
                        })
                        .ok();
                    }),
                    window,
                    cx,
                );
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn close_document(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let alert = Alert::new("Save Changes?")
            .message("Changes to “Roadmap.pdf” are lost unless you save them.")
            .button("Cancel", AlertRole::Cancel)
            .button("Discard Changes", AlertRole::Destructive)
            .button("Save", AlertRole::Default);
        let answer = present_alert(alert, window, cx);
        cx.spawn(async move |_, _| {
            note(format_args!("alert Save Changes -> {:?}", answer.await));
        })
        .detach();
    }

    fn play(&mut self, cx: &mut Context<Self>) {
        let reduced = self.reduce_motion || Theme::global(cx).reduced_motion;
        for lane in &mut self.lanes {
            lane.from = lane.now();
            lane.to = if lane.to < 0.5 { 1. } else { 0. };
            lane.animation = Some(Animation::new(lane.easing, reduced));
        }
        note(format_args!(
            "motion -> {}",
            if self.lanes[0].to > 0.5 {
                "end"
            } else {
                "start"
            }
        ));
        cx.notify();
    }
}

fn failed(error: &DialogError, window: &mut Window, cx: &mut App) {
    note(format_args!("dialog failed: {error}"));
    show_toast(Toast::new(error.to_string()), window, cx);
}

impl Render for Gallery {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::global(cx).clone();
        let inset = cx
            .try_global::<SidebarMetrics>()
            .copied()
            .unwrap_or_default();
        let page = match self.page {
            Page::Controls => self.controls(cx).into_any_element(),
            Page::Text => self.text(cx).into_any_element(),
            Page::Notes => self.notes(cx).into_any_element(),
            Page::Pickers => self.pickers(cx).into_any_element(),
            Page::Menus => self.menus(cx).into_any_element(),
            Page::Lists => self.lists(cx).into_any_element(),
            Page::Dialogs => self.dialogs(cx).into_any_element(),
            Page::Motion => self.motion(window, cx).into_any_element(),
            Page::Theme => self.theme(&theme).into_any_element(),
        };
        let page = if self.page == Page::Lists {
            page
        } else {
            scrolled(&self.scroll, page).into_any_element()
        };
        native_root(
            div()
                .size_full()
                .pl(inset.left)
                .pt(inset.top)
                .pr(inset.right)
                .pb(inset.bottom)
                .font_family(theme.font_family.clone())
                .text_size(theme.font_size)
                .text_color(system_color(SystemColor::Label))
                .child(page),
        )
        .sidebar_title("Gallery")
        .title(self.page.title())
    }
}

// Pages.

impl Gallery {
    fn controls(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let s = &self.settings;
        let on = s.notifications;
        let changed = *s != Settings::default();

        let sounds = SOUNDS
            .iter()
            .enumerate()
            .map(|(i, name)| {
                form_row(("sound", i), *name).enabled(on).switch(
                    s.sounds[i],
                    cx.listener(move |this, on: &bool, _, cx| {
                        note(format_args!(
                            "check {} -> {}",
                            SOUNDS[i],
                            if *on { "On" } else { "Off" }
                        ));
                        this.settings.sounds[i] = *on;
                        cx.notify();
                    }),
                )
            })
            .collect();

        let notifications = form_section()
            .title("Notifications")
            .row(form_row("notifications", "Notifications").switch(
                on,
                cx.listener(|this, on: &bool, _, cx| {
                    note(format_args!("switch Notifications -> {on}"));
                    this.settings.notifications = *on;
                    cx.notify();
                }),
            ))
            .row(
                form_row("sounds", "Sounds")
                    .enabled(on)
                    .expander(sounds, true)
                    .on_expand(|open: &bool, _, _| note(format_args!("expand Sounds -> {open}"))),
            )
            .row(
                form_row("volume", "Volume").enabled(on).control(
                    div().w(px(180.)).child(
                        native_slider("volume", s.volume)
                            .enabled(on)
                            .on_change(cx.listener(|this, value: &f64, _, cx| {
                                note(format_args!("slider Volume -> {value:.2}"));
                                this.settings.volume = *value;
                                cx.notify();
                            })),
                    ),
                ),
            )
            .row(form_row("delivery", "Delivery").enabled(on).popup(
                DELIVERY,
                s.delivery,
                cx.listener(|this, index: &usize, _, cx| {
                    note(format_args!("popup Delivery -> {}", DELIVERY[*index % 3]));
                    this.settings.delivery = *index;
                    cx.notify();
                }),
            ));

        let general = form_section()
            .title("General")
            .row(
                form_row("row-size", "Sidebar").control(
                    native_segmented("row-size", s.row_size)
                        .segments(SIZES)
                        .on_change(cx.listener(|this, index: &usize, _, cx| {
                            note(format_args!("segment Sidebar -> {}", SIZES[*index % 3]));
                            this.set_row_size(*index);
                            cx.notify();
                        })),
                ),
            )
            .row(
                form_row("interval", "Sync Interval")
                    .subtitle("Minutes")
                    .control(
                        hstack()
                            .justify_end()
                            .gap(px(12.))
                            .when(!NativeStepper::SHOWS_VALUE, |row| {
                                row.child(secondary(tabular(format!("{}", s.interval))))
                            })
                            .child(
                                native_stepper("interval", s.interval)
                                    .range(1., 120.)
                                    .increment(5.)
                                    .on_change(cx.listener(|this, value: &f64, _, cx| {
                                        note(format_args!("stepper Sync Interval -> {value}"));
                                        this.settings.interval = value.round();
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .row(
                form_row("storage", "Storage").control(
                    hstack()
                        .justify_end()
                        .gap(px(12.))
                        .child(secondary(tabular("74 of 128 GB")))
                        .child(
                            native_level("storage", 74.)
                                .width(px(96.))
                                .style(LevelStyle::ContinuousCapacity)
                                .range(0., 128.)
                                .warning_value(96.)
                                .critical_value(120.),
                        ),
                ),
            );

        let status = match (self.backup, self.backed_up) {
            (Some(0.), _) => hstack()
                .justify_end()
                .gap(px(8.))
                .child(native_spinner("backup-spinner").control_size(ControlSize::Small))
                .child("Preparing")
                .into_any_element(),
            (Some(fraction), _) => div()
                .w(px(120.))
                .child(native_progress("backup-progress", fraction))
                .into_any_element(),
            (None, true) => hstack()
                .justify_end()
                .text_color(system_color(SystemColor::SecondaryLabel))
                .child("Just now")
                .into_any_element(),
            (None, false) => hstack()
                .justify_end()
                .text_color(system_color(SystemColor::SecondaryLabel))
                .child("Never")
                .into_any_element(),
        };
        let backup = form_section()
            .title("Backup")
            .row(form_row("last-backup", "Last Backup").control(status))
            .row(form_button_row(
                "backup",
                if self.backup.is_some() {
                    "Stop"
                } else {
                    "Back Up"
                },
                cx.listener(|this, _: &(), _, cx| this.toggle_backup(cx)),
            ));

        native_form("controls")
            .section(notifications)
            .section(general)
            .section(backup)
            .sections(changed.then(|| {
                form_section().row(
                    form_button_row(
                        "reset",
                        "Reset",
                        cx.listener(|this, _: &(), _, cx| {
                            note("reset");
                            this.settings = Settings::default();
                            this.set_row_size(this.settings.row_size);
                            cx.notify();
                        }),
                    )
                    .destructive(),
                )
            }))
    }

    fn text(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let e = &self.editor;
        let size = e
            .size
            .trim()
            .parse::<f32>()
            .ok()
            .filter(|size| size.is_finite())
            .map_or(24., |size| size.clamp(9., 72.));

        let entry = |id: &'static str, title: &'static str, text: &str| {
            form_row(id, title).entry(
                text.to_owned(),
                cx.listener(move |this, text: &String, _, cx| {
                    let slot = match id {
                        "headline" => &mut this.editor.headline,
                        "name" => &mut this.editor.name,
                        _ => &mut this.editor.email,
                    };
                    slot.clone_from(text);
                    cx.notify();
                }),
            )
        };

        let preview = div()
            .w_full()
            .min_h(px(88.))
            .py(px(12.))
            .flex()
            .flex_col()
            .justify_center()
            .text_size(px(size))
            .line_height(relative(1.2))
            .when(e.styles[0], |d| d.font_weight(FontWeight::BOLD))
            .when(e.styles[1], |d| d.italic())
            .when(e.styles[2], |d| d.underline())
            .map(|d| match e.align {
                1 => d.text_center(),
                2 => d.text_right(),
                _ => d.text_left(),
            })
            .child(if e.headline.trim().is_empty() {
                SharedString::from(" ")
            } else {
                SharedString::from(e.headline.clone())
            });

        let headline = form_section()
            .title("Headline")
            .row(entry("headline", "Headline", &e.headline))
            .row(
                form_row("style", "Style").control(
                    native_segmented("style", 0)
                        .segments(STYLES.map(|(name, _)| name))
                        .symbols(STYLES.map(|(_, symbol)| symbol))
                        .tracking_mode(TrackingMode::SelectAny)
                        .on_change(cx.listener(|this, index: &usize, _, cx| {
                            let i = *index % 3;
                            this.editor.styles[i] = !this.editor.styles[i];
                            note(format_args!(
                                "toggle {} -> {}",
                                STYLES[i].0, this.editor.styles[i]
                            ));
                            cx.notify();
                        })),
                ),
            )
            .row(
                form_row("align", "Alignment").control(
                    native_segmented("align", e.align)
                        .segments(ALIGNS.map(|(name, _)| name))
                        .symbols(ALIGNS.map(|(_, symbol)| symbol))
                        .on_change(cx.listener(|this, index: &usize, _, cx| {
                            note(format_args!("segment Align -> {}", ALIGNS[*index % 3].0));
                            this.editor.align = *index;
                            cx.notify();
                        })),
                ),
            )
            .row(
                form_row("size", "Size").control(
                    div().w(px(88.)).child(
                        native_combo_box("size", &e.size)
                            .items(["13", "17", "24", "32", "48"])
                            .stretch()
                            .on_change(cx.listener(|this, text: &String, _, cx| {
                                note(format_args!("combo Size -> {text}"));
                                this.editor.size.clone_from(text);
                                cx.notify();
                            })),
                    ),
                ),
            )
            .row(form_row("preview", "").control(preview));

        let account = form_section()
            .title("Account")
            .row(entry("name", "Name", &e.name))
            .row(entry("email", "Email", &e.email))
            .row(form_row("password", "Password").secure_entry(
                e.password.clone(),
                cx.listener(|this, text: &String, _, cx| {
                    this.editor.password.clone_from(text);
                    cx.notify();
                }),
            ));

        let form = native_form("text").section(account).section(headline);
        if std::env::var("NG_GALLERY_LONG_FORM").is_ok_and(|value| value == "1") {
            form.sections(long_form())
        } else {
            form
        }
    }

    fn notes(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let tabs = native_tabs("note-tabs", self.notes_tab)
            .tabs(NOTE_TABS)
            .accessible_label("Sections")
            .on_change(cx.listener(|this, index: &usize, _, cx| {
                let index = (*index).min(NOTE_TABS.len() - 1);
                note(format_args!("tab {}", NOTE_TABS[index]));
                this.notes_tab = index;
                cx.notify();
            }));
        let tabs = hstack().w_full().justify_center().pt(px(16.)).child(tabs);

        let pane =
            match self.notes_tab {
                0 => {
                    let words = self.note.split_whitespace().count();
                    column()
                        .child(
                            native_text_view("note", &self.note)
                                .accessible_label("Note")
                                .placeholder("Write a note")
                                .lines(6)
                                .stretch()
                                .on_change(cx.listener(|this, text: &String, _, cx| {
                                    this.note.clone_from(text);
                                    cx.notify();
                                })),
                        )
                        .child(secondary(match words {
                            1 => "1 word".to_string(),
                            words => format!("{words} words"),
                        }))
                        .into_any_element()
                }
                1 => native_form("links")
                    .section(
                        form_section()
                            .title("Links")
                            .row(
                                form_row("project", "Website").control(
                                    hstack().justify_end().child(
                                        native_link("project", "Project Page")
                                            .url("https://github.com/slukedev/pelage")
                                            .on_click(|_, _, _| {
                                                note(format_args!("link Project Page"))
                                            }),
                                    ),
                                ),
                            )
                            .row(
                                form_row("count", "Followed").control(
                                    hstack()
                                        .justify_end()
                                        .gap(px(12.))
                                        .child(secondary(self.links_followed.to_string()))
                                        .child(native_link("count", "Count Again").on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.links_followed += 1;
                                                note(format_args!("link Count Again"));
                                                cx.notify();
                                            }),
                                        )),
                                ),
                            )
                            .row(form_row("unavailable", "Disabled").control(
                                hstack().justify_end().child(
                                    native_link("unavailable", "Unavailable").enabled(false),
                                ),
                            )),
                    )
                    .into_any_element(),
                _ => {
                    let view = |caption: &'static str, view: NativeTextView| {
                        vstack()
                            .gap(px(6.))
                            .child(secondary(caption))
                            .child(view.accessible_label(caption).lines(2).stretch())
                    };
                    let tab_row = |caption: &'static str, tabs: NativeTabs| {
                        hstack()
                            .justify_between()
                            .gap(px(12.))
                            .child(secondary(caption))
                            .child(tabs.tabs(["Day", "Week", "Month"]))
                    };
                    column()
                        .gap(px(18.))
                        .child(view(
                            "Read Only",
                            native_text_view("read-only", "Text that can be selected and copied")
                                .editable(false),
                        ))
                        .child(view(
                            "Disabled",
                            native_text_view("disabled-view", "Text that cannot be changed")
                                .enabled(false),
                        ))
                        .child(view(
                            "Error",
                            native_text_view("error-view", "Text marked as wrong").error(true),
                        ))
                        .child(view(
                            "Empty",
                            native_text_view("empty-view", "").placeholder("Nothing written yet"),
                        ))
                        .child(tab_row(
                            "Small",
                            native_tabs("tab-states", 0)
                                .tab_enabled(2, false)
                                .control_size(ControlSize::Small),
                        ))
                        .child(tab_row(
                            "Disabled",
                            native_tabs("tabs-off", 1).enabled(false),
                        ))
                        .into_any_element()
                }
            };

        vstack().w_full().child(tabs).child(pane)
    }

    fn pickers(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let e = &self.event;
        let date = |id: &'static str, elements| {
            native_date_picker(id, e.seconds)
                .elements(elements)
                .on_change(cx.listener(move |this, seconds: &f64, _, cx| {
                    note(format_args!("date {id} -> {seconds:.0}"));
                    this.event.seconds = *seconds;
                    cx.notify();
                }))
        };

        let when = form_section()
            .title("Event")
            .row(form_row("date", "Date").control(date("date", DateElements::Date)))
            .row(form_row("time", "Time").control(date("time", DateElements::Time)))
            .row(form_row("repeat", "Repeat").popup(
                REPEAT,
                e.repeat,
                cx.listener(|this, index: &usize, _, cx| {
                    note(format_args!("popup Repeat -> {}", REPEAT[*index % 5]));
                    this.event.repeat = *index;
                    cx.notify();
                }),
            ))
            .row(form_row("alert", "Alert").popup(
                ALERTS,
                e.alert,
                cx.listener(|this, index: &usize, _, cx| {
                    note(format_args!("popup Alert -> {}", ALERTS[*index % 4]));
                    this.event.alert = *index;
                    cx.notify();
                }),
            ));

        let details = form_section()
            .title("Details")
            .row(
                form_row("color", "Color").control(
                    native_color_well("color", e.color)
                        .supports_alpha(false)
                        .on_change(cx.listener(|this, color: &Hsla, _, cx| {
                            note(format_args!("color -> {}", hex(*color)));
                            this.event.color = *color;
                            cx.notify();
                        })),
                ),
            )
            .row(
                form_row("location", "Location")
                    .subtitle(home_relative(&e.location))
                    .control(native_button("choose", "Choose…").on_click(
                        cx.listener(|this, _, window, cx| this.choose_folder(window, cx)),
                    )),
            );

        native_form("pickers").section(when).section(details)
    }

    fn menus(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut tiles = self.tiles.clone();
        tiles.sort_by(|a, b| {
            let name = a.name.to_lowercase().cmp(&b.name.to_lowercase());
            if self.by_kind {
                b.folder.cmp(&a.folder).then(name)
            } else {
                name
            }
        });

        let new = native_context_menu("new", native_button("new-button", "New").symbol("plus"))
            .opens_on_click()
            .origin(MenuOrigin::ElementTopLeft)
            .entries([MenuEntry::item("File"), MenuEntry::item("Folder")])
            .on_select(cx.listener(|this, index: &usize, _, cx| {
                let folder = *index == 1;
                note(format_args!(
                    "new {}",
                    if folder { "folder" } else { "file" }
                ));
                let id = this.next_tile;
                this.next_tile += 1;
                this.tiles.push(Tile {
                    id,
                    name: if folder {
                        format!("New Folder {id}")
                    } else {
                        format!("Untitled {id}.txt")
                    },
                    folder,
                    tag: None,
                });
                this.picked_tile = Some(id);
                cx.notify();
            }));

        let by_kind = self.by_kind;
        let sort = native_context_menu(
            "sort",
            native_button("sort-button", "Sort").symbol("ellipsis"),
        )
        .opens_on_click()
        .origin(MenuOrigin::ElementTopLeft)
        .entries([
            MenuEntry::item("Sort by Name").checked(!by_kind),
            MenuEntry::item("Folders First").checked(by_kind),
        ])
        .on_select(cx.listener(|this, index: &usize, _, cx| {
            note(format_args!(
                "sort -> {}",
                if *index == 1 { "Kind" } else { "Name" }
            ));
            this.by_kind = *index == 1;
            cx.notify();
        }));

        let grid = if tiles.is_empty() {
            div()
                .h(px(160.))
                .flex()
                .items_center()
                .justify_center()
                .child(secondary("No Files"))
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_wrap()
                .gap(px(6.))
                .children(tiles.into_iter().map(|tile| self.tile(tile, cx)))
                .into_any_element()
        };

        column()
            .child(
                hstack()
                    .min_h(px(34.))
                    .gap(px(6.))
                    .child(div().flex_1().font_weight(FontWeight::BOLD).child("Files"))
                    .child(div().flex_none().min_w(px(34.)).min_h(px(34.)).child(new))
                    .child(div().flex_none().min_w(px(34.)).min_h(px(34.)).child(sort)),
            )
            .child(grid)
    }

    fn tile(&self, tile: Tile, cx: &mut Context<Self>) -> impl IntoElement {
        let id = tile.id;
        let picked = self.picked_tile == Some(id);
        let mut entries = vec![
            MenuEntry::item("Open"),
            MenuEntry::item("Duplicate"),
            MenuEntry::separator(),
        ];
        let tags = TAGS
            .iter()
            .enumerate()
            .map(|(i, (name, color))| {
                MenuEntry::item(*name)
                    .dot(rgb8(system_color(*color)))
                    .checked(tile.tag == Some(i))
            })
            .chain([MenuEntry::separator(), MenuEntry::item("None")]);
        entries.push(MenuEntry::item("Tag").submenu(tags));
        entries.push(MenuEntry::separator());
        entries.push(MenuEntry::item("Move to Trash").symbol("trash"));

        let face = vstack()
            .id(("tile-face", id))
            .w_full()
            .min_h(px(120.))
            .p(px(8.))
            .items_center()
            .gap(px(6.))
            .rounded(px(12.))
            .map(|d| {
                if picked {
                    d.bg(system_color(SystemColor::SelectedContentBackground).opacity(0.25))
                } else {
                    d.hover(|d| d.bg(system_color(SystemColor::QuaternarySystemFill)))
                }
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.picked_tile = Some(id);
                cx.notify();
            }))
            .child(
                native_symbol(
                    ("tile-icon", id),
                    if tile.folder { "folder" } else { "doc.text" },
                    40.,
                    FontWeight::NORMAL,
                )
                .tint(if tile.folder {
                    SystemColor::ControlAccent
                } else {
                    SystemColor::SecondaryLabel
                }),
            )
            .child(
                div()
                    .w_full()
                    .text_center()
                    .line_height(relative(1.25))
                    .child(tile.name.clone()),
            )
            .when_some(tile.tag, |d, tag| {
                d.child(
                    div()
                        .size(px(8.))
                        .flex_none()
                        .rounded_full()
                        .bg(system_color(TAGS[tag % TAGS.len()].1)),
                )
            });

        let menu = native_context_menu(("tile", id), face)
            .entries(entries)
            .on_select(cx.listener(move |this, index: &usize, _, cx| {
                let Some(at) = this.tiles.iter().position(|t| t.id == id) else {
                    return;
                };
                let name = this.tiles[at].name.clone();
                // Rows by depth-first index: Open, Duplicate, -, Tag, its 4 tags, -, None, -, Trash.
                match *index {
                    0 => note(format_args!("open {name}")),
                    1 => {
                        note(format_args!("duplicate {name}"));
                        let mut copy = this.tiles[at].clone();
                        copy.id = this.next_tile;
                        copy.name = format!("{name} Copy");
                        this.next_tile += 1;
                        this.tiles.insert(at + 1, copy);
                    }
                    4..=7 => {
                        note(format_args!("tag {name} -> {}", TAGS[*index - 4].0));
                        this.tiles[at].tag = Some(*index - 4);
                    }
                    9 => this.tiles[at].tag = None,
                    11 => {
                        note(format_args!("trash {name}"));
                        this.tiles.remove(at);
                    }
                    _ => {}
                }
                cx.notify();
            }));
        // At least the tile's size: a name in large text makes it taller rather than spill.
        div().flex_none().w(px(112.)).min_h(px(120.)).child(menu)
    }

    fn lists(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let total = self.items.len();
        let count = (!self.query.trim().is_empty())
            .then(|| format!("{} of {}", grouped(self.shown.len()), grouped(total)));
        let bar = hstack()
            .w_full()
            .max_w(px(600.))
            .mx_auto()
            .gap(px(12.))
            .px(px(12.))
            .pt(px(24.))
            .pb(px(12.))
            .child(
                div().flex_1().child(
                    native_search_field("search", &self.query)
                        .placeholder("Search Files")
                        .stretch()
                        .on_change(cx.listener(|this, text: &String, _, cx| {
                            this.search(text, cx);
                        })),
                ),
            )
            .children(count.map(tabular));

        let body = if self.shown.is_empty() {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .child(secondary("No Results"))
                .into_any_element()
        } else {
            let this = cx.entity().downgrade();
            native_scroll("files-scroll", &self.list.0.borrow().base_handle)
                .on_refresh(move |_, cx| {
                    this.update(cx, |this, cx| this.refresh_items(cx)).ok();
                })
                .refreshing(self.refresh.is_some())
                .container(
                    uniform_list(
                        "files",
                        self.shown.len(),
                        cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                            range
                                .filter_map(|at| this.shown.get(at).copied())
                                .map(|index| this.file_row(index, cx))
                                .collect::<Vec<_>>()
                        }),
                    )
                    .size_full()
                    .pb(px(24.))
                    .track_scroll(&self.list),
                )
                .flex_1()
                .into_any_element()
        };

        vstack().size_full().child(bar).child(body)
    }

    fn file_row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let item = &self.items[index];
        let selected = self.selected == Some(index);
        let (fg, dim) = if selected {
            let fg = system_color(SystemColor::AlternateSelectedControlText);
            (fg, fg.opacity(0.8))
        } else {
            (
                system_color(SystemColor::Label),
                system_color(SystemColor::SecondaryLabel),
            )
        };
        let name = item.name.clone();
        let face = div()
            .id(("file", index))
            .w_full()
            .max_w(px(600.))
            .mx_auto()
            .px(px(12.))
            .child(
                hstack()
                    .min_h(px(40.))
                    .py(px(6.))
                    .px(px(12.))
                    .gap(px(12.))
                    .rounded(px(9.))
                    .text_color(fg)
                    .map(|d| {
                        if selected {
                            d.bg(system_color(SystemColor::SelectedContentBackground))
                        } else {
                            d.hover(|d| d.bg(system_color(SystemColor::QuaternarySystemFill)))
                        }
                    })
                    .child(
                        native_symbol(
                            ("file-icon", index),
                            item.kind.symbol(),
                            16.,
                            FontWeight::NORMAL,
                        )
                        .ink(if selected { fg } else { dim }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(relative(0.5))
                            .truncate()
                            .child(item.name.clone()),
                    )
                    .child(div().min_w_0().truncate().child(tabular(match item.kind {
                        Kind::Folder => format!("{} items", item.bytes),
                        _ => file_size(item.bytes),
                    }))),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.selected = Some(index);
                cx.notify();
            }));

        native_context_menu(("file-menu", index), face)
            .entries([
                MenuEntry::item("Open"),
                MenuEntry::item("Copy Name"),
                MenuEntry::separator(),
                MenuEntry::item("Delete").symbol("trash"),
            ])
            .on_select(
                cx.listener(move |this, picked: &usize, _, cx| match picked {
                    0 => note(format_args!("open {name}")),
                    1 => {
                        note(format_args!("copy {name}"));
                        cx.write_to_clipboard(ClipboardItem::new_string(name.clone()));
                    }
                    3 => this.delete_item(index, cx),
                    _ => {}
                }),
            )
            .into_any_element()
    }

    fn dialogs(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let opened = match self.opened.as_slice() {
            [] => "None".to_string(),
            [one] => file_name(one),
            many => format!("{} files", many.len()),
        };
        let saved = self
            .saved_to
            .as_deref()
            .map_or_else(|| "None".to_string(), file_name);

        let files = form_section()
            .title("Files")
            .row(
                form_row("document", "Document").control(
                    hstack()
                        .gap(px(12.))
                        .child(
                            hstack().flex_1().min_w_0().justify_end().child(
                                native_label("opened", &opened)
                                    .align(LabelAlign::Right)
                                    .color(SystemColor::SecondaryLabel)
                                    .truncates(true),
                            ),
                        )
                        .child(native_button("open", "Open…").on_click(
                            cx.listener(|this, _, window, cx| this.open_files(window, cx)),
                        )),
                ),
            )
            .row(
                form_row("export", "Export").control(
                    hstack()
                        .gap(px(12.))
                        .child(
                            hstack().flex_1().min_w_0().justify_end().child(
                                native_label("saved", &saved)
                                    .align(LabelAlign::Right)
                                    .color(SystemColor::SecondaryLabel)
                                    .truncates(true),
                            ),
                        )
                        .child(native_button("save", "Save…").on_click(
                            cx.listener(|this, _, window, cx| this.save_file(window, cx)),
                        )),
                ),
            );

        let link = form_section().title("Link").row(
            form_row("link", "").control(
                hstack()
                    .w_full()
                    .gap(px(8.))
                    .child(
                        div().flex_1().min_w_0().child(
                            native_text_field("url", &self.url)
                                .placeholder("https://")
                                .error(self.url_refused)
                                .stretch()
                                .on_change(cx.listener(|this, text: &String, _, cx| {
                                    this.url.clone_from(text);
                                    this.url_refused = false;
                                    cx.notify();
                                }))
                                .on_submit(cx.listener(|this, _: &String, window, cx| {
                                    this.open_link(window, cx)
                                })),
                        ),
                    )
                    .child(
                        native_button("open-link", "Open")
                            .enabled(!self.url.trim().is_empty())
                            .on_click(
                                cx.listener(|this, _, window, cx| this.open_link(window, cx)),
                            ),
                    ),
            ),
        );

        let drafts = self.drafts;
        let alerts = form_section()
            .title("Alerts")
            .row(
                form_button_row(
                    "delete-draft",
                    "Delete Draft…",
                    cx.listener(|this, _: &(), window, cx| this.delete_draft(window, cx)),
                )
                .enabled(drafts > 0),
            )
            .row(form_button_row(
                "close-document",
                "Close Document…",
                cx.listener(|this, _: &(), window, cx| this.close_document(window, cx)),
            ));

        native_form("dialogs")
            .section(files)
            .section(link)
            .section(alerts)
    }

    fn motion(&mut self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let puck = px(24.);
        let rows: Vec<FormRow> =
            self.lanes
                .iter()
                .enumerate()
                .map(|(i, lane)| {
                    let at = lane.at(window);
                    form_row(("lane", i), lane.name).control(
                        hstack()
                            .gap(px(12.))
                            .child(
                                div()
                                    .w(px(160.))
                                    .flex_none()
                                    .h(puck)
                                    .relative()
                                    .child(
                                        div()
                                            .absolute()
                                            .top(puck / 2. - px(2.))
                                            .left_0()
                                            .right_0()
                                            .h(px(4.))
                                            .rounded_full()
                                            .bg(system_color(SystemColor::SystemFill)),
                                    )
                                    .child(
                                        div().absolute().inset_0().mr(puck).child(
                                            div()
                                                .absolute()
                                                .top_0()
                                                .left(relative(at))
                                                .size(puck)
                                                .rounded_full()
                                                .bg(accent()),
                                        ),
                                    ),
                            )
                            .child(div().min_w(px(44.)).flex().justify_end().child(tabular(
                                format!("{:.2} s", lane.easing.duration().as_secs_f32()),
                            ))),
                    )
                })
                .collect();
        let now = Instant::now();
        for lane in &mut self.lanes {
            if lane
                .animation
                .is_some_and(|animation| animation.is_done(now))
            {
                lane.animation = None;
            }
        }

        let sidebar = self.sidebar.clone();
        let feel = form_section()
            .title("Feel")
            .header_suffix(
                native_button("play", "Play")
                    .default_button(true)
                    .on_click(cx.listener(|this, _, _, cx| this.play(cx))),
            )
            .rows(rows)
            .row(form_row("reduce", "Reduce Motion").switch(
                self.reduce_motion,
                cx.listener(|this, on: &bool, _, cx| {
                    note(format_args!("switch Reduce Motion -> {on}"));
                    this.reduce_motion = *on;
                    cx.notify();
                }),
            ));
        let live = form_section()
            .title("In Use")
            .row(form_button_row(
                "show-toast",
                "Show Toast",
                |_: &(), window, cx| {
                    note("toast");
                    show_toast(Toast::new("Backup finished"), window, cx);
                },
            ))
            .row(form_button_row(
                "show-alert",
                "Show Alert…",
                cx.listener(|this, _: &(), window, cx| this.delete_draft(window, cx)),
            ))
            .row(form_button_row(
                "unheard-alert",
                "Show Unheard Alert…",
                |_: &(), window, cx| {
                    note("alert unheard");
                    drop(present_alert(Alert::new("Unheard Alert"), window, cx));
                },
            ))
            .row(form_button_row(
                "toggle-sidebar",
                "Toggle Sidebar",
                move |_: &(), window, _| {
                    note("toggle sidebar");
                    if let Some(sidebar) = &sidebar {
                        sidebar.toggle();
                    }
                    window.refresh();
                },
            ));

        native_form("motion").section(feel).section(live)
    }

    fn theme(&self, theme: &Theme) -> impl IntoElement {
        let flag = |on: bool, yes: &'static str, no: &'static str| if on { yes } else { no };
        // The platform's private name for its system font, such as `.AppleSystemUIFont`, is
        // not one a person would recognize.
        let family = if theme.font_family.starts_with('.') {
            "System"
        } else {
            theme.font_family.as_ref()
        };
        let system = form_section()
            .title("System")
            .row(
                form_row("appearance", "Appearance").control(value(match theme.appearance {
                    Appearance::Light => "Light",
                    Appearance::Dark => "Dark",
                })),
            )
            .row(
                form_row("accent", "Accent").control(
                    hstack()
                        .justify_end()
                        .gap(px(8.))
                        .child(swatch(theme.accent))
                        .child(value(nearest_name(theme.accent))),
                ),
            )
            .row(form_row("contrast", "Contrast").control(value(flag(
                theme.high_contrast,
                "High",
                "Standard",
            ))))
            .row(form_row("motion", "Motion").control(value(flag(
                theme.reduced_motion,
                "Reduced",
                "Full",
            ))))
            .row(form_row("transparency", "Transparency").control(value(flag(
                theme.reduced_transparency,
                "Reduced",
                "Full",
            ))))
            .row(form_row("font", "Font").control(value(format!(
                "{family} {:.0} pt",
                f32::from(theme.font_size)
            ))));

        let colors = form_section().title("Colors").row(
            form_row("colors", "").control(
                div()
                    .w_full()
                    .py(px(12.))
                    .flex()
                    .flex_wrap()
                    .gap(px(12.))
                    .children(NAMED_COLORS.iter().map(|(name, color)| {
                        vstack()
                            .w(px(56.))
                            .items_center()
                            .gap(px(4.))
                            .child(swatch(system_color(*color)).size(px(28.)))
                            .child(div().text_size(px(12.)).child(*name))
                    })),
            ),
        );

        let text = form_section()
            .title("Text")
            .row(form_row("label", "Label"))
            .row(
                form_row("secondary", "Secondary")
                    .control(hstack().justify_end().child(secondary("Secondary label"))),
            )
            .row(
                form_row("tertiary", "Tertiary").control(
                    hstack().justify_end().child(
                        div()
                            .text_color(system_color(SystemColor::TertiaryLabel))
                            .child("Tertiary label"),
                    ),
                ),
            )
            .row(
                form_row("link-color", "Link").control(
                    hstack().justify_end().child(
                        div()
                            .text_color(system_color(SystemColor::Link))
                            .child("example.org"),
                    ),
                ),
            );

        native_form("theme")
            .section(system)
            .section(colors)
            .section(text)
    }
}

// Layout pieces shared by the pages.

fn hstack() -> Div {
    div().flex().flex_row().items_center()
}

fn vstack() -> Div {
    div().flex().flex_col()
}

/// A page that is not a form, on the same insets as one.
fn column() -> Div {
    vstack()
        .w_full()
        .max_w(px(600.))
        .mx_auto()
        .px(px(12.))
        .py(px(24.))
        .gap(px(12.))
}

fn scrolled(handle: &ScrollHandle, page: AnyElement) -> NativeScroll {
    native_scroll("page", handle).child(page)
}

/// A row's value, trailing in secondary text as Settings shows one.
fn value(text: impl Into<SharedString>) -> Div {
    hstack()
        .justify_end()
        .child(secondary(text.into()).min_w_0().truncate())
}

fn secondary(child: impl IntoElement) -> Div {
    div()
        .text_color(system_color(SystemColor::SecondaryLabel))
        .child(child)
}

fn tabular(text: impl Into<SharedString>) -> Div {
    div()
        .font_features(FontFeatures(Arc::new(vec![("tnum".into(), 1)])))
        .child(text.into())
}

fn swatch(color: Hsla) -> Div {
    let edge = if window_background().l < 0.5 {
        gpui::white().opacity(0.15)
    } else {
        gpui::black().opacity(0.15)
    };
    div()
        .size(px(18.))
        .flex_none()
        .rounded_full()
        .bg(color)
        .border_1()
        .border_color(edge)
}

/// The system color closest to `color`, by name.
fn nearest_name(color: Hsla) -> &'static str {
    let Rgba { r, g, b, .. } = color.into();
    NAMED_COLORS
        .iter()
        .map(|(name, named)| {
            let n: Rgba = system_color(*named).into();
            let d = (n.r - r).powi(2) + (n.g - g).powi(2) + (n.b - b).powi(2);
            (d, *name)
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map_or("Custom", |(_, name)| name)
}

fn home_relative(path: &Path) -> String {
    match std::env::home_dir().and_then(|home| path.strip_prefix(&home).ok().map(Path::to_owned)) {
        Some(rest) if rest.as_os_str().is_empty() => "~".into(),
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

// Data and formatting.

/// The sample files, folders first, each name once, and their names folded for filtering.
fn listed_items() -> (Arc<Vec<Item>>, Arc<Vec<String>>) {
    let mut items = sample_items(1000);
    let mut seen = std::collections::HashSet::new();
    items.retain(|item| seen.insert(item.name.to_lowercase()));
    items.sort_by(|a, b| {
        (a.kind != Kind::Folder)
            .cmp(&(b.kind != Kind::Folder))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    let folded = items.iter().map(|item| item.name.to_lowercase()).collect();
    (Arc::new(items), Arc::new(folded))
}

fn sample_items(count: usize) -> Vec<Item> {
    const TOPICS: [&str; 16] = [
        "Annual",
        "Brand",
        "Client",
        "Design",
        "Garden",
        "Holiday",
        "Kitchen",
        "Launch",
        "Marketing",
        "Ocean",
        "Product",
        "Quarterly",
        "Research",
        "Summer",
        "Team",
        "Wedding",
    ];
    const DOCUMENTS: [&str; 6] = ["Report", "Notes", "Budget", "Plan", "Invoice", "Proposal"];
    const DOCUMENT_TYPES: [&str; 4] = ["pdf", "odt", "ods", "txt"];
    const FOLDERS: [&str; 6] = [
        "Archive", "Drafts", "Exports", "Photos", "Sketches", "Assets",
    ];
    const SONGS: [&str; 6] = ["Morning", "Evening", "Rain", "Waves", "Lullaby", "Overture"];
    let mut seed = 0x9e37_79b9_u32;
    (0..count)
        .map(|i| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let topic = TOPICS[i % TOPICS.len()];
            let pick = |list: &[&'static str]| list[(seed as usize / 7) % list.len()];
            let kind = [Kind::Document, Kind::Image, Kind::Audio, Kind::Folder][seed as usize % 4];
            let year = 2014 + seed % 12;
            let name = match kind {
                Kind::Document => format!(
                    "{topic} {} {year}.{}",
                    pick(&DOCUMENTS),
                    DOCUMENT_TYPES[(seed as usize >> 3) % DOCUMENT_TYPES.len()]
                ),
                Kind::Image => format!("IMG_{:04}.jpg", seed % 10_000),
                Kind::Audio => format!("{topic} {}.flac", pick(&SONGS)),
                Kind::Folder => format!("{topic} {} {year}", pick(&FOLDERS)),
            };
            let bytes = match kind {
                Kind::Folder => u64::from(seed % 48 + 1),
                _ => u64::from(seed % 40_000_000) + 2_000,
            };
            Item { name, kind, bytes }
        })
        .collect()
}

/// Indices of the names containing every word of `query`, case folded.
fn matches(folded: &[String], query: &str) -> Vec<usize> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    folded
        .iter()
        .enumerate()
        .filter(|(_, name)| words.iter().all(|word| name.contains(word.as_str())))
        .map(|(i, _)| i)
        .collect()
}

fn file_size(bytes: u64) -> String {
    let bytes = bytes as f64;
    match bytes {
        b if b >= 1e9 => format!("{:.1} GB", b / 1e9),
        b if b >= 1e6 => format!("{:.1} MB", b / 1e6),
        b => format!("{:.0} KB", (b / 1e3).max(1.)),
    }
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

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

fn rgb8(color: Hsla) -> (u8, u8, u8) {
    let Rgba { r, g, b, .. } = color.into();
    let byte = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    (byte(r), byte(g), byte(b))
}

fn hex(color: Hsla) -> String {
    let (r, g, b) = rgb8(color);
    format!("#{r:02X}{g:02X}{b:02X}")
}

/// Today at this local-agnostic hour, in seconds since the epoch.
fn today_at(hour: u64, minute: u64) -> f64 {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    (now - now % 86_400 + hour * 3600 + minute * 60) as f64
}

// App, menus and the plumbing for smoke tests.

fn main() {
    init_log();
    gpui_platform::application().run(launch);
}

// On Android the activity's library calls `launch`; logging goes to logcat there.
pelage::android_main!(launch);

fn launch(cx: &mut App) {
    let page = std::env::var("NG_GALLERY_PAGE")
        .ok()
        .and_then(|name| Page::named(&name))
        .unwrap_or(Page::Controls);
    tokens::init(cx);
    install_menus(cx);
    extend_menu(
        MenuSection::File,
        [
            MenuCommand::new("Open…", Open).key("cmd-o"),
            MenuCommand::new("Save…", Save).key("cmd-s"),
        ],
    );
    replace_about_row(About);

    let bounds = Bounds::centered(None, size(px(1000.), px(720.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        ..window_options()
    };
    let Ok(window) = cx.open_window(options, move |window, cx| {
        window.set_window_title("Gallery");
        let sidebar = NativeSidebar::install(window, cx, SidebarOptions::default());
        sidebar.update(&sidebar_items());
        sidebar.set_selected(Some(page.title()));
        let gallery = cx.new(|_| Gallery {
            sidebar: Some(sidebar.clone()),
            ..Gallery::new(page)
        });
        let weak = gallery.downgrade();
        sidebar.on_select(move |id, _, cx| {
            let Some(page) = id.as_deref().and_then(Page::named) else {
                return;
            };
            weak.update(cx, |gallery, cx| gallery.show(page, cx)).ok();
        });
        sidebar.on_menu(
            |_| {
                vec![
                    MenuEntry::item("Open"),
                    MenuEntry::item("Copy Name").symbol("doc.on.doc"),
                ]
            },
            {
                let sidebar = sidebar.clone();
                let gallery = gallery.downgrade();
                move |id, index, _, cx| match (index, Page::named(id)) {
                    (0, Some(page)) => {
                        sidebar.set_selected(Some(id));
                        gallery
                            .update(cx, |gallery, cx| gallery.show(page, cx))
                            .ok();
                    }
                    _ => cx.write_to_clipboard(gpui::ClipboardItem::new_string(id.to_string())),
                }
            },
        );
        sidebar.on_search({
            let sidebar = sidebar.clone();
            move |query, _, _| {
                sidebar.update(&pages_matching(query));
            }
        });
        gallery
    }) else {
        log::error!("the gallery window did not open");
        cx.quit();
        return;
    };

    on_window(cx, window, |gallery: &mut Gallery, window, cx, _: &Open| {
        gallery.open_files(window, cx)
    });
    on_window(cx, window, |gallery: &mut Gallery, window, cx, _: &Save| {
        gallery.save_file(window, cx)
    });
    cx.on_action(|_: &About, cx| open_about(cx));
    quit_after(cx);
    cx.activate(true);
}

/// `NG_GALLERY_LONG_FORM=1` adds this to the Text page: enough rows of every kind to fling
/// through, each control named for its row so a control in the wrong row shows.
fn long_form() -> Vec<FormSection> {
    (1..=8)
        .map(|group| {
            form_section()
                .title(format!("Group {group}"))
                .rows((1..=8).map(move |at| {
                    let n = (group - 1) * 8 + at;
                    let id = ("long", n);
                    match n % 4 {
                        0 => form_row(id, format!("Switch {n}")).switch(n % 3 == 0, |_, _, _| {}),
                        1 => form_row(id, format!("Choice {n}")).popup(
                            ["One", "Two", "Three"],
                            n % 3,
                            |_, _, _| {},
                        ),
                        2 => form_row(id, format!("Field {n}"))
                            .entry(format!("Value {n}"), |_, _, _| {}),
                        _ => form_row(id, format!("Segments {n}"))
                            .control(native_segmented(id, n % 3).segments(["A", "B", "C"])),
                    }
                }))
        })
        .collect()
}

/// The rows whose page title holds every word of `query`; all of them for an empty one.
fn pages_matching(query: &str) -> Vec<SidebarItem> {
    if query.trim().is_empty() {
        return sidebar_items();
    }
    let titles: Vec<String> = Page::ALL
        .iter()
        .map(|page| page.title().to_lowercase())
        .collect();
    let hits = matches(&titles, query);
    Page::ALL
        .iter()
        .enumerate()
        .filter(|(at, _)| hits.contains(at))
        .map(|(_, page)| sidebar_item(page.title(), page.title()).symbol(page.symbol()))
        .collect()
}

/// One row per page. For screenshots, `NG_GALLERY_GROUPS=1` puts them under a group and
/// `NG_GALLERY_LONG_TITLES=1` repeats each title until it runs out of room.
fn sidebar_items() -> Vec<SidebarItem> {
    let flag = |name| std::env::var(name).is_ok_and(|value| value == "1");
    let long = flag("NG_GALLERY_LONG_TITLES");
    let rows = Page::ALL.map(|page| {
        let title = if long {
            [page.title(); 6].join(" ")
        } else {
            page.title().to_owned()
        };
        sidebar_item(page.title(), title).symbol(page.symbol())
    });
    if flag("NG_GALLERY_GROUPS") {
        vec![sidebar_group("gallery", "Gallery").children(rows)]
    } else {
        rows.into()
    }
}

fn on_window<A: gpui::Action>(
    cx: &mut App,
    window: WindowHandle<Gallery>,
    run: impl Fn(&mut Gallery, &mut Window, &mut Context<Gallery>, &A) + 'static,
) {
    cx.on_action(move |action: &A, cx| {
        window
            .update(cx, |gallery, window, cx| run(gallery, window, cx, action))
            .ok();
    });
}

struct AboutView;

impl Render for AboutView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::global(cx);
        native_root(
            vstack()
                .size_full()
                .items_center()
                .justify_center()
                .gap(px(6.))
                .font_family(theme.font_family.clone())
                .text_size(theme.font_size)
                .text_color(system_color(SystemColor::Label))
                .child(
                    native_symbol("about-icon", "square.grid.2x2", 48., FontWeight::NORMAL)
                        .tint(SystemColor::ControlAccent),
                )
                .child(
                    div()
                        .pt(px(8.))
                        .text_size(px(20.))
                        .font_weight(FontWeight::BOLD)
                        .child("Gallery"),
                )
                .child(secondary(tabular(env!("CARGO_PKG_VERSION"))))
                .child(
                    div()
                        .pt(px(12.))
                        .child(
                            native_button("about-web", "Website").on_click(|_, window, cx| {
                                note("open website");
                                dialogs::open_url(window, cx, "https://github.com/slukedev/pelage")
                                    .detach();
                            }),
                        ),
                ),
        )
    }
}

fn open_about(cx: &mut App) {
    note("about");
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(360.), px(300.)),
            cx,
        ))),
        is_resizable: false,
        ..window_options()
    };
    cx.open_window(options, |window, cx| {
        window.set_window_title("About Gallery");
        cx.new(|_| AboutView)
    })
    .ok();
}

fn note(what: impl std::fmt::Display) {
    log::info!(target: "gallery", "{what}");
}

/// `NG_QUIT_AFTER=<seconds>` quits on its own, for CI runs that screenshot first.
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

/// Records at `RUST_LOG`'s level (`info` by default for the gallery's own lines) to stderr.
struct Stderr(log::LevelFilter);

impl log::Log for Stderr {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= self.0
            || (metadata.target() == "gallery" && metadata.level() <= log::Level::Info)
    }

    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            eprintln!("{} {}: {}", record.level(), record.target(), record.args());
        }
    }

    fn flush(&self) {}
}

fn init_log() {
    let level = std::env::var("RUST_LOG")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(log::LevelFilter::Warn);
    if log::set_boxed_logger(Box::new(Stderr(level))).is_ok() {
        log::set_max_level(level.max(log::LevelFilter::Info));
    }
}

// Smoke targets the CI drives on every platform; keep their labels and log lines stable:
// - the "Back Up" button row on Controls logs `gallery: backup started`;
// - the "Notifications" switch row on Controls logs `gallery: switch Notifications -> <bool>`;
// - the "Reminders" switch under Sounds on Controls logs `gallery: check Reminders -> On|Off`;
// - the sidebar row "Text" logs `gallery: page Text`.
// - on Motion, "Show Unheard Alert…" presents "Unheard Alert" and drops its task: Escape must
//   still close it and give the window back.
