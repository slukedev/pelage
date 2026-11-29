//! The gallery: every control family in realistic use, from one codebase on macOS, Windows and
//! Linux. It is also the template to copy: no `cfg`, only the shared API.
//!
//! `NG_GALLERY_PAGE=<page>` opens a page at launch, `NG_QUIT_AFTER=<seconds>` quits on its own,
//! and each handler logs one `gallery:` line at info level, so a smoke test can see it fire.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use gpui::{
    AnyElement, App, Bounds, ClipboardItem, Context, Div, FontFeatures, FontWeight, Hsla, Render,
    Rgba, ScrollHandle, SharedString, Stateful, Task, UniformListScrollHandle, Window,
    WindowBounds, WindowHandle, WindowOptions, actions, div, prelude::*, px, relative, size,
    uniform_list,
};
use native_gpui::dialogs::{self, DialogError, OpenOptions, SaveOptions};
use native_gpui::sidebar::{
    NativeSidebar, SidebarMetrics, SidebarOptions, SidebarRowSize, sidebar_item,
};
use native_gpui::tokens::{Appearance, SystemColor, accent, system_color, window_background};
use native_gpui::{
    Animation, CheckState, ControlSize, DateElements, Debounce, Easing, Latest, LevelStyle,
    MenuCommand, MenuEntry, MenuOrigin, MenuSection, Motion, Spring, Theme, animate, extend_menu,
    install_menus, native_button, native_checkbox, native_color_well, native_combo_box,
    native_context_menu, native_date_picker, native_level, native_path_control, native_popup,
    native_progress, native_radio, native_root, native_scroll_bars, native_search_field,
    native_secure_field, native_segmented, native_slider, native_spinner, native_stepper,
    native_switch, native_symbol, native_text_field, replace_about_row, spawn_background, tokens,
    window_options,
};

actions!(gallery, [About, Open, Save]);

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
enum Page {
    Controls,
    Text,
    Pickers,
    Menus,
    Lists,
    Dialogs,
    Motion,
    Theme,
}

impl Page {
    const ALL: [Page; 8] = [
        Page::Controls,
        Page::Text,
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
const ALERTS: [&str; 4] = ["None", "At Time", "5 Minutes Before", "1 Hour Before"];
const TAGS: [(&str, SystemColor); 4] = [
    ("Red", SystemColor::SystemRed),
    ("Orange", SystemColor::SystemOrange),
    ("Green", SystemColor::SystemGreen),
    ("Blue", SystemColor::SystemBlue),
];
const LINK_SCHEMES: [&str; 2] = ["https", "mailto"];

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
    bold: bool,
    italic: bool,
    underline: bool,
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
    location: String,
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

#[derive(Copy, Clone)]
enum Kind {
    Document,
    Image,
    Audio,
    Folder,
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

/// One spring lane: where the puck is heading from, and since when.
struct Lane {
    name: &'static str,
    easing: Easing,
    from: f32,
    to: f32,
    animation: Option<Animation>,
}

impl Lane {
    fn at(&self, window: &Window) -> f32 {
        match &self.animation {
            Some(animation) => {
                let progress = animate(window, animation);
                self.from + (self.to - self.from) * progress
            }
            None => self.to,
        }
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

    items: Arc<Vec<Item>>,
    folded: Arc<Vec<String>>,
    shown: Vec<usize>,
    query: String,
    selected: Option<usize>,
    latest: Latest,
    debounce: Debounce,
    filtering: Option<Task<()>>,
    list: UniformListScrollHandle,

    opened: Vec<PathBuf>,
    files_error: Option<String>,
    saved_to: Option<PathBuf>,
    url: String,
    link: Option<Result<(), String>>,

    lanes: Vec<Lane>,
}

impl Gallery {
    fn new(page: Page) -> Self {
        let items = Arc::new(sample_items(1000));
        let folded = Arc::new(items.iter().map(|item| item.name.to_lowercase()).collect());
        let motion = Motion::native();
        let lane = |name, easing| Lane {
            name,
            easing,
            from: 0.,
            to: 0.,
            animation: None,
        };
        Self {
            page,
            sidebar: None,
            scroll: ScrollHandle::new(),
            settings: Settings::default(),
            backup: None,
            backed_up: false,
            backup_task: None,
            editor: Editor {
                bold: true,
                italic: false,
                underline: false,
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
                    .map(|home| home.join("Documents").display().to_string())
                    .unwrap_or_else(|| "Documents".into()),
            },
            tiles: [
                ("Projects", true, Some(3)),
                ("Invoices", true, None),
                ("Roadmap.pdf", false, Some(0)),
                ("Notes.txt", false, None),
                ("Budget.ods", false, Some(2)),
                ("Photos", true, None),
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
            shown: (0..items.len()).collect(),
            items,
            folded,
            query: String::new(),
            selected: None,
            latest: Latest::default(),
            debounce: Debounce::new(Duration::from_millis(80)),
            filtering: None,
            list: UniformListScrollHandle::new(),
            opened: Vec::new(),
            files_error: None,
            saved_to: None,
            url: "https://github.com/slukedev/NativeGPUI".into(),
            link: None,
            lanes: vec![
                lane("Standard", motion.standard),
                lane("Quick", motion.quick),
                lane("Bouncy", Easing::Spring(Spring::new(0.6, 0.55))),
            ],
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
        cx.spawn(async move |this, cx| {
            let picked = picked.await;
            this.update(cx, |this, cx| {
                match picked {
                    Ok(paths) => {
                        note(format_args!("opened {} files", paths.len()));
                        this.files_error = None;
                        if !paths.is_empty() {
                            this.opened = paths;
                        }
                    }
                    Err(error) => this.files_error = Some(error.to_string()),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn save_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        note("save");
        let picked = dialogs::save_file(window, cx, SaveOptions::new().name("Gallery.txt"));
        let text = format!("{}\n", self.editor.headline);
        cx.spawn(async move |this, cx| {
            let path = match picked.await {
                Ok(Some(path)) => path,
                Ok(None) => return,
                Err(error) => {
                    this.update(cx, |this, cx| {
                        this.files_error = Some(error.to_string());
                        cx.notify();
                    })
                    .ok();
                    return;
                }
            };
            let target = path.clone();
            let written = cx
                .background_executor()
                .spawn(async move { std::fs::write(&target, text) })
                .await;
            this.update(cx, |this, cx| {
                match written {
                    Ok(()) => {
                        note(format_args!("saved {}", path.display()));
                        this.files_error = None;
                        this.saved_to = Some(path);
                    }
                    Err(error) => this.files_error = Some(error.to_string()),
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
        cx.spawn(async move |this, cx| {
            let opened = opened.await;
            this.update(cx, |this, cx| {
                this.link = Some(opened.map_err(|error| match error {
                    DialogError::Refused(_) => "Only https and mailto links open".into(),
                    other => other.to_string(),
                }));
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn play(&mut self, window: &Window, cx: &mut Context<Self>) {
        let reduced = Theme::global(cx).reduced_motion;
        for lane in &mut self.lanes {
            lane.from = lane.at(window);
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
        .title("Gallery")
        .subtitle(self.page.title())
        .header_start(
            native_button("header-open", "Open")
                .on_click(cx.listener(|this, _, window, cx| this.open_files(window, cx))),
        )
    }
}

// Pages.

impl Gallery {
    fn controls(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let s = &self.settings;
        let on = s.notifications;
        let all = match s.sounds.iter().filter(|on| **on).count() {
            0 => CheckState::Off,
            3 => CheckState::On,
            _ => CheckState::Mixed,
        };
        let changed = *s != Settings::default();

        let notifications =
            card([
                row("Allow Notifications").child(native_switch("notifications", on).on_change(
                    cx.listener(|this, on: &bool, _, cx| {
                        note(format_args!("switch Notifications -> {on}"));
                        this.settings.notifications = *on;
                        cx.notify();
                    }),
                )),
                row("Sounds").child(
                    hstack()
                        .flex_wrap()
                        .gap(px(16.))
                        .child(
                            native_checkbox("sound-all", false)
                                .state(all)
                                .title("All")
                                .enabled(on)
                                .on_change(cx.listener(|this, state: &CheckState, _, cx| {
                                    note(format_args!("check All -> {state:?}"));
                                    this.settings.sounds = [*state != CheckState::Off; 3];
                                    cx.notify();
                                })),
                        )
                        .children(SOUNDS.iter().enumerate().map(|(i, title)| {
                            native_checkbox(("sound", i), s.sounds[i])
                                .title(*title)
                                .enabled(on)
                                .on_change(cx.listener(move |this, state: &CheckState, _, cx| {
                                    note(format_args!("check {} -> {state:?}", SOUNDS[i]));
                                    this.settings.sounds[i] = *state == CheckState::On;
                                    cx.notify();
                                }))
                        })),
                ),
                row("Volume").child(
                    div().w(px(220.)).child(
                        native_slider("volume", s.volume)
                            .enabled(on)
                            .on_change(cx.listener(|this, value: &f64, _, cx| {
                                note(format_args!("slider Volume -> {value:.2}"));
                                this.settings.volume = *value;
                                cx.notify();
                            })),
                    ),
                ),
                row("Delivery").child(hstack().gap(px(16.)).children(
                    DELIVERY.iter().enumerate().map(|(i, title)| {
                        native_radio(("delivery", i), s.delivery == i)
                            .title(*title)
                            .enabled(on)
                            .on_change(cx.listener(move |this, _: &bool, _, cx| {
                                note(format_args!("radio Delivery -> {}", DELIVERY[i]));
                                this.settings.delivery = i;
                                cx.notify();
                            }))
                    }),
                )),
            ]);

        let sync = card([
            row("Sidebar").child(
                native_segmented("row-size", s.row_size)
                    .segments(SIZES)
                    .on_change(cx.listener(|this, index: &usize, _, cx| {
                        note(format_args!("segment Sidebar -> {}", SIZES[*index % 3]));
                        this.set_row_size(*index);
                        cx.notify();
                    })),
            ),
            row("Sync Minutes").child(
                native_stepper("interval", s.interval)
                    .range(1., 120.)
                    .increment(5.)
                    .on_change(cx.listener(|this, value: &f64, _, cx| {
                        note(format_args!("stepper Sync Minutes -> {value}"));
                        this.settings.interval = value.round();
                        cx.notify();
                    })),
            ),
            row("Storage").child(
                hstack()
                    .gap(px(12.))
                    .child(secondary(tabular("74 of 128 GB")))
                    .child(
                        div().w(px(140.)).child(
                            native_level("storage", 74.)
                                .width(px(140.))
                                .style(LevelStyle::ContinuousCapacity)
                                .range(0., 128.)
                                .warning_value(96.)
                                .critical_value(120.),
                        ),
                    ),
            ),
            row("Backup").child(
                hstack()
                    .gap(px(12.))
                    .child(match (self.backup, self.backed_up) {
                        (Some(0.), _) => hstack()
                            .gap(px(8.))
                            .child(
                                native_spinner("backup-spinner").control_size(ControlSize::Small),
                            )
                            .child(secondary("Preparing"))
                            .into_any_element(),
                        (Some(fraction), _) => div()
                            .w(px(140.))
                            .child(native_progress("backup-progress", fraction))
                            .into_any_element(),
                        (None, true) => secondary("Up to Date").into_any_element(),
                        (None, false) => secondary("Never").into_any_element(),
                    })
                    .child(
                        native_button(
                            "backup",
                            if self.backup.is_some() {
                                "Stop"
                            } else {
                                "Back Up"
                            },
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_backup(cx))),
                    ),
            ),
        ]);

        column()
            .child(group("Notifications", notifications))
            .child(group("General", sync))
            .child(
                hstack().justify_end().child(
                    native_button("reset", "Reset")
                        .enabled(changed)
                        .on_click(cx.listener(|this, _, _, cx| {
                            note("reset");
                            this.settings = Settings::default();
                            this.set_row_size(this.settings.row_size);
                            cx.notify();
                        })),
                ),
            )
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

        let toggle = |id: &'static str, title: &'static str, on: bool, set: fn(&mut Editor)| {
            native_button(id, title)
                .on(on)
                .on_click(cx.listener(move |this, _, _, cx| {
                    set(&mut this.editor);
                    note(format_args!("toggle {title}"));
                    cx.notify();
                }))
        };

        let toolbar = hstack()
            .flex_wrap()
            .gap(px(8.))
            .child(toggle("bold", "Bold", e.bold, |e| e.bold = !e.bold))
            .child(toggle("italic", "Italic", e.italic, |e| {
                e.italic = !e.italic
            }))
            .child(toggle("underline", "Underline", e.underline, |e| {
                e.underline = !e.underline
            }))
            .child(div().w(px(8.)))
            .child(
                native_segmented("align", e.align)
                    .segments(["Left", "Center", "Right"])
                    .on_change(cx.listener(|this, index: &usize, _, cx| {
                        note(format_args!("segment Align -> {index}"));
                        this.editor.align = *index;
                        cx.notify();
                    })),
            )
            .child(
                div().w(px(96.)).child(
                    native_combo_box("size", &e.size)
                        .items(["13", "17", "24", "32", "48"])
                        .stretch()
                        .on_change(cx.listener(|this, text: &String, _, cx| {
                            note(format_args!("combo Size -> {text}"));
                            this.editor.size.clone_from(text);
                            cx.notify();
                        })),
                ),
            );

        let preview = div()
            .w_full()
            .min_h(px(96.))
            .px(px(20.))
            .py(px(16.))
            .flex()
            .flex_col()
            .justify_center()
            .text_size(px(size))
            .line_height(relative(1.2))
            .when(e.bold, |d| d.font_weight(FontWeight::BOLD))
            .when(e.italic, |d| d.italic())
            .when(e.underline, |d| d.underline())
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

        let field = |id: &'static str, text: &str| {
            native_text_field(id, text)
                .stretch()
                .on_change(cx.listener(move |this, text: &String, _, cx| {
                    let slot = match id {
                        "headline" => &mut this.editor.headline,
                        "name" => &mut this.editor.name,
                        _ => &mut this.editor.email,
                    };
                    slot.clone_from(text);
                    cx.notify();
                }))
                .on_submit(move |text: &String, _, _| note(format_args!("submit {id} {text:?}")))
        };

        let account = card([
            row("Name").child(
                div()
                    .w(px(260.))
                    .child(field("name", &e.name).placeholder("Full Name")),
            ),
            row("Email").child(
                div()
                    .w(px(260.))
                    .child(field("email", &e.email).placeholder("name@example.com")),
            ),
            row("Password").child(
                div().w(px(260.)).child(
                    native_secure_field("password", &e.password)
                        .placeholder("Required")
                        .stretch()
                        .on_change(cx.listener(|this, text: &String, _, cx| {
                            this.editor.password.clone_from(text);
                            cx.notify();
                        })),
                ),
            ),
        ]);

        column()
            .child(group(
                "Headline",
                vstack()
                    .gap(px(12.))
                    .child(toolbar)
                    .child(field("headline", &e.headline).placeholder("Headline"))
                    .child(surface().child(preview)),
            ))
            .child(group("Account", account))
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

        let when = card([
            row("Date").child(date("date", DateElements::Date)),
            row("Time").child(date("time", DateElements::Time)),
            row("Repeat").child(native_popup("repeat", e.repeat).items(REPEAT).on_change(
                cx.listener(|this, index: &usize, _, cx| {
                    note(format_args!("popup Repeat -> {}", REPEAT[*index % 5]));
                    this.event.repeat = *index;
                    cx.notify();
                }),
            )),
            row("Alert").child(
                native_popup("alert", e.alert)
                    .entries([
                        MenuEntry::item(ALERTS[0]),
                        MenuEntry::separator(),
                        MenuEntry::item(ALERTS[1]),
                        MenuEntry::item(ALERTS[2]),
                        MenuEntry::item(ALERTS[3]),
                    ])
                    .on_change(cx.listener(|this, index: &usize, _, cx| {
                        note(format_args!("popup Alert -> {index}"));
                        this.event.alert = *index;
                        cx.notify();
                    })),
            ),
        ]);

        let look = card([
            row("Color").child(
                native_color_well("color", e.color)
                    .supports_alpha(false)
                    .on_change(cx.listener(|this, color: &Hsla, _, cx| {
                        note(format_args!("color -> {}", hex(*color)));
                        this.event.color = *color;
                        cx.notify();
                    })),
            ),
            row("Location").child(div().w(px(320.)).child(
                native_path_control("location", e.location.clone()).on_click(cx.listener(
                    |this, path: &String, _, cx| {
                        note(format_args!("path -> {path}"));
                        this.event.location.clone_from(path);
                        cx.notify();
                    },
                )),
            )),
        ]);

        column()
            .child(group("Event", when))
            .child(group("Details", look))
    }

    fn menus(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut tiles = self.tiles.clone();
        if self.by_kind {
            tiles.sort_by_key(|tile| !tile.folder);
        } else {
            tiles.sort_by_key(|tile| tile.name.to_lowercase());
        }

        let new = native_popup("new", 0)
            .pull_down(true)
            .items(["New", "File", "Folder"])
            .on_change(cx.listener(|this, index: &usize, _, cx| {
                let folder = *index == 2;
                note(format_args!(
                    "new {}",
                    if folder { "folder" } else { "file" }
                ));
                let id = this.next_tile;
                this.next_tile += 1;
                this.tiles.push(Tile {
                    id,
                    name: if folder {
                        format!("Folder {id}")
                    } else {
                        format!("Untitled {id}.txt")
                    },
                    folder,
                    tag: None,
                });
                cx.notify();
            }));

        let by_kind = self.by_kind;
        let sort = native_context_menu(
            "sort",
            native_button("sort-button", "Sort").symbol("ellipsis.circle"),
        )
        .opens_on_click()
        .origin(MenuOrigin::ElementTopLeft)
        .entries([
            MenuEntry::item("Name").checked(!by_kind),
            MenuEntry::item("Kind").checked(by_kind),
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
            surface()
                .h(px(160.))
                .flex()
                .items_center()
                .justify_center()
                .child(secondary("No Items"))
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_wrap()
                .gap(px(12.))
                .children(tiles.into_iter().map(|tile| self.tile(tile, cx)))
                .into_any_element()
        };

        column().child(group_with(
            "Files",
            hstack().gap(px(8.)).child(new).child(sort),
            grid,
        ))
    }

    fn tile(&self, tile: Tile, cx: &mut Context<Self>) -> impl IntoElement {
        let id = tile.id;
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
            .w(px(120.))
            .h(px(104.))
            .items_center()
            .justify_center()
            .gap(px(8.))
            .rounded(px(12.))
            .bg(card_fill())
            .child(
                native_symbol(
                    ("tile-icon", id),
                    if tile.folder { "folder" } else { "doc.text" },
                    28.,
                    FontWeight::NORMAL,
                )
                .tint(if tile.folder {
                    SystemColor::ControlAccent
                } else {
                    SystemColor::SecondaryLabel
                }),
            )
            .child(
                hstack()
                    .max_w(px(104.))
                    .gap(px(6.))
                    .when_some(tile.tag, |d, tag| {
                        d.child(
                            div()
                                .size(px(8.))
                                .flex_none()
                                .rounded_full()
                                .bg(system_color(TAGS[tag % TAGS.len()].1)),
                        )
                    })
                    .child(div().truncate().child(tile.name.clone())),
            );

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
        div().w(px(120.)).h(px(104.)).child(menu)
    }

    fn lists(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let total = self.items.len();
        let count = if self.query.trim().is_empty() {
            format!("{} Files", grouped(total))
        } else {
            format!("{} of {}", grouped(self.shown.len()), grouped(total))
        };
        let bar = hstack()
            .gap(px(12.))
            .px(px(24.))
            .pt(px(20.))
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
            .child(
                div()
                    .min_w(px(96.))
                    .flex()
                    .justify_end()
                    .child(secondary(tabular(count))),
            );

        let body = if self.shown.is_empty() {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .child(secondary("No Results"))
                .into_any_element()
        } else {
            div()
                .relative()
                .flex_1()
                .child(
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
                    .pb(px(12.))
                    .track_scroll(&self.list),
                )
                .child(div().absolute().inset_0().child(
                    native_scroll_bars("files-bars").vertical(&self.list.0.borrow().base_handle),
                ))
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
            .mx(px(12.))
            .h(px(40.))
            .px(px(12.))
            .flex()
            .items_center()
            .gap(px(12.))
            .rounded(px(8.))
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
            .child(div().flex_1().min_w_0().truncate().child(item.name.clone()))
            .child(
                div()
                    .flex_none()
                    .text_color(dim)
                    .child(tabular(match item.kind {
                        Kind::Folder => format!("{} items", item.bytes),
                        _ => file_size(item.bytes),
                    })),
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
            many => format!("{} Files", many.len()),
        };
        let saved = self
            .saved_to
            .as_deref()
            .map_or_else(|| "None".to_string(), file_name);

        let files = card([
            row("Document").child(
                hstack().gap(px(12.)).child(secondary(opened)).child(
                    native_button("open", "Open…")
                        .on_click(cx.listener(|this, _, window, cx| this.open_files(window, cx))),
                ),
            ),
            row("Export").child(
                hstack().gap(px(12.)).child(secondary(saved)).child(
                    native_button("save", "Save…")
                        .on_click(cx.listener(|this, _, window, cx| this.save_file(window, cx))),
                ),
            ),
        ]);

        let status = match &self.link {
            Some(Err(error)) => Some(failure(error.clone())),
            Some(Ok(())) => Some(secondary("Opened").px(px(4.))),
            None => None,
        };
        let link = card([row("Link").child(
            hstack()
                .gap(px(8.))
                .child(
                    div().w(px(300.)).child(
                        native_text_field("url", &self.url)
                            .placeholder("https://")
                            .stretch()
                            .on_change(cx.listener(|this, text: &String, _, cx| {
                                this.url.clone_from(text);
                                this.link = None;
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
                        .on_click(cx.listener(|this, _, window, cx| this.open_link(window, cx))),
                ),
        )]);

        column()
            .child(
                vstack()
                    .gap(px(8.))
                    .child(group("Files", files))
                    .children(self.files_error.clone().map(failure)),
            )
            .child(
                vstack()
                    .gap(px(8.))
                    .child(group("Web", link))
                    .children(status),
            )
    }

    fn motion(&mut self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let puck = px(28.);
        let lanes: Vec<Div> = self
            .lanes
            .iter()
            .map(|lane| {
                let at = lane.at(window);
                hstack()
                    .min_h(px(52.))
                    .px(px(16.))
                    .gap(px(16.))
                    .child(div().w(px(80.)).flex_none().child(lane.name))
                    .child(
                        div()
                            .flex_1()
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
                                        .rounded(px(8.))
                                        .bg(accent()),
                                ),
                            ),
                    )
                    .child(
                        div()
                            .w(px(64.))
                            .flex()
                            .justify_end()
                            .child(secondary(tabular(format!(
                                "{:.2} s",
                                lane.easing.duration().as_secs_f32()
                            )))),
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

        column().child(group_with(
            "Springs",
            native_button("play", "Play")
                .default_button(true)
                .on_click(cx.listener(|this, _, window, cx| this.play(window, cx))),
            card(lanes),
        ))
    }

    fn theme(&self, theme: &Theme) -> impl IntoElement {
        let motion = match Motion::native() {
            m if m == Motion::APPLE => "Apple",
            m if m == Motion::FLUENT => "Fluent",
            _ => "Adwaita",
        };
        let flag = |on: bool, yes: &'static str, no: &'static str| if on { yes } else { no };
        let readout = card([
            row("Appearance").child(secondary(match theme.appearance {
                Appearance::Light => "Light",
                Appearance::Dark => "Dark",
            })),
            row("Accent").child(
                hstack()
                    .gap(px(8.))
                    .child(secondary(tabular(hex(theme.accent))))
                    .child(swatch(theme.accent)),
            ),
            row("Contrast").child(secondary(flag(theme.high_contrast, "High", "Standard"))),
            row("Motion").child(secondary(flag(theme.reduced_motion, "Reduced", "Full"))),
            row("Transparency").child(secondary(flag(
                theme.reduced_transparency,
                "Reduced",
                "Full",
            ))),
            row("Font").child(secondary(tabular(format!(
                "{} {:.0} px",
                theme.font_family,
                f32::from(theme.font_size)
            )))),
            row("Springs").child(secondary(motion)),
        ]);

        let colors = surface().p(px(16.)).child(
            hstack().flex_wrap().gap(px(10.)).children(
                [
                    SystemColor::SystemRed,
                    SystemColor::SystemOrange,
                    SystemColor::SystemYellow,
                    SystemColor::SystemGreen,
                    SystemColor::SystemMint,
                    SystemColor::SystemTeal,
                    SystemColor::SystemCyan,
                    SystemColor::SystemBlue,
                    SystemColor::SystemIndigo,
                    SystemColor::SystemPurple,
                    SystemColor::SystemPink,
                    SystemColor::SystemBrown,
                    SystemColor::SystemGray,
                ]
                .into_iter()
                .map(|color| swatch(system_color(color)).size(px(28.))),
            ),
        );

        let text = surface().p(px(16.)).child(
            vstack()
                .gap(px(4.))
                .child("Label")
                .child(secondary("Secondary Label"))
                .child(
                    div()
                        .text_color(system_color(SystemColor::TertiaryLabel))
                        .child("Tertiary Label"),
                )
                .child(
                    div()
                        .text_color(system_color(SystemColor::Link))
                        .child("Link"),
                ),
        );

        column()
            .child(group("System", readout))
            .child(group("Colors", colors))
            .child(group("Text", text))
    }
}

// Layout pieces shared by the pages.

fn hstack() -> Div {
    div().flex().flex_row().items_center()
}

fn vstack() -> Div {
    div().flex().flex_col()
}

fn column() -> Div {
    vstack()
        .w_full()
        .max_w(px(680.))
        .mx_auto()
        .px(px(24.))
        .py(px(24.))
        .gap(px(28.))
}

fn scrolled(handle: &ScrollHandle, page: AnyElement) -> Stateful<Div> {
    div()
        .id("page")
        .relative()
        .size_full()
        .child(
            div()
                .id("page-scroll")
                .size_full()
                .overflow_y_scroll()
                .track_scroll(handle)
                .child(page),
        )
        .child(
            div()
                .absolute()
                .inset_0()
                .child(native_scroll_bars("page-bars").vertical(handle)),
        )
}

fn dark() -> bool {
    window_background().l < 0.5
}

/// A grouped list's fill: white over the window when light, a lighter veil of it when dark.
fn card_fill() -> Hsla {
    if dark() {
        system_color(SystemColor::QuaternarySystemFill)
    } else {
        system_color(SystemColor::ControlBackground)
    }
}

fn surface() -> Div {
    let light = !dark();
    div()
        .rounded(px(12.))
        .bg(card_fill())
        .border_1()
        .border_color(system_color(SystemColor::Separator).opacity(if light { 0.6 } else { 0.4 }))
        .overflow_hidden()
}

fn card(rows: impl IntoIterator<Item = Div>) -> Div {
    let separator = system_color(SystemColor::Separator);
    surface().children(
        rows.into_iter()
            .enumerate()
            .map(move |(i, row)| row.when(i > 0, |row| row.border_t_1().border_color(separator))),
    )
}

/// A title and its control; in a narrow window the control wraps under the title.
fn row(title: &'static str) -> Div {
    hstack()
        .flex_wrap()
        .min_h(px(52.))
        .px(px(16.))
        .py(px(8.))
        .gap_x(px(16.))
        .gap_y(px(8.))
        .justify_between()
        .child(div().flex_none().child(title))
}

fn group(title: &'static str, body: impl IntoElement) -> Div {
    group_with(title, div(), body)
}

fn group_with(title: &'static str, accessory: impl IntoElement, body: impl IntoElement) -> Div {
    vstack()
        .gap(px(10.))
        .child(
            hstack()
                .min_h(px(28.))
                .justify_between()
                .pl(px(4.))
                .child(div().font_weight(FontWeight::BOLD).child(title))
                .child(accessory),
        )
        .child(body)
}

fn secondary(child: impl IntoElement) -> Div {
    div()
        .text_color(system_color(SystemColor::SecondaryLabel))
        .child(child)
}

fn failure(text: impl Into<SharedString>) -> Div {
    div()
        .px(px(4.))
        .text_color(system_color(SystemColor::SystemRed))
        .child(text.into())
}

fn tabular(text: impl Into<SharedString>) -> Div {
    div()
        .font_features(FontFeatures(Arc::new(vec![("tnum".into(), 1)])))
        .child(text.into())
}

fn swatch(color: Hsla) -> Div {
    div()
        .size(px(18.))
        .flex_none()
        .rounded_full()
        .bg(color)
        .border_1()
        .border_color(system_color(SystemColor::Separator))
}

// Data and formatting.

fn sample_items(count: usize) -> Vec<Item> {
    const FIRST: [&str; 16] = [
        "Annual",
        "Brand",
        "Client",
        "Design",
        "Draft",
        "Final",
        "Garden",
        "Holiday",
        "Kitchen",
        "Launch",
        "Meeting",
        "Ocean",
        "Project",
        "Quarterly",
        "Summer",
        "Team",
    ];
    const SECOND: [&str; 12] = [
        "Report",
        "Notes",
        "Budget",
        "Sketches",
        "Plan",
        "Photos",
        "Mix",
        "Review",
        "Invoice",
        "Slides",
        "Recording",
        "Archive",
    ];
    let mut seed = 0x9e37_79b9_u32;
    (0..count)
        .map(|i| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let first = FIRST[i % FIRST.len()];
            let second = SECOND[(i / FIRST.len() + i) % SECOND.len()];
            let kind = [Kind::Document, Kind::Image, Kind::Audio, Kind::Folder][seed as usize % 4];
            let name = match kind {
                Kind::Document => format!("{first} {second} {}.pdf", 2014 + seed % 13),
                Kind::Image => format!("IMG_{:04}.jpg", seed % 10_000),
                Kind::Audio => format!("{first} {second}.flac"),
                Kind::Folder => format!("{first} {second}"),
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
    let page = std::env::var("NG_GALLERY_PAGE")
        .ok()
        .and_then(|name| Page::named(&name))
        .unwrap_or(Page::Controls);
    gpui_platform::application().run(move |cx: &mut App| {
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
            sidebar.update(
                &Page::ALL
                    .map(|page| sidebar_item(page.title(), page.title()).symbol(page.symbol())),
            );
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
    });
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
                                dialogs::open_url(
                                    window,
                                    cx,
                                    "https://github.com/slukedev/NativeGPUI",
                                )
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
