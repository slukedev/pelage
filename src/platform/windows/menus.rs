//! The shared menu API as a WinUI `MenuBar` along the top of each window's content, as Notepad and
//! Paint have it.
//!
//! Rows are data until a window paints its bar. A row's chord is a GPUI key binding, so it works
//! wherever GPUI has the keyboard; while an island has it, the message filter matches the chord
//! instead. Enabled, checked and title callbacks run as each row is about to show.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use ::windows::Win32::UI::Input::KeyboardAndMouse::{VK_CONTROL, VK_MENU, VK_RMENU, VK_SHIFT};
use ::windows::Win32::UI::WindowsAndMessaging::{
    GA_ROOT, GetAncestor, MSG, WM_KEYDOWN, WM_SYSKEYDOWN,
};
use gpui::{
    Action, App, AsyncApp, ElementId, KeyBinding, Pixels, SharedString, Style, Window, px,
    relative, size,
};
use winui::bindings::{
    Control, FocusState, FrameworkElement, MenuBar, MenuBarItem, MenuFlyoutItem,
    MenuFlyoutItemBase, MenuFlyoutSeparator, MenuFlyoutSubItem, TextBox, ToggleMenuFlyoutItem,
    UIElement,
};
use winui::windows_collections::IVector;
use winui::windows_core::{Interface, Result, Weak};

use crate::core::menu::{Fill, MenuCommand, MenuSection, TextCommand};
use crate::core::value::CheckState;
use crate::platform::windows::accel::Accelerator;
use crate::platform::windows::controls::{Live, NativeElement, Shared, place};
use crate::platform::windows::sidebar::NativeSidebar;
use crate::platform::windows::surface::{Slot, WinHost, key_held, measured, surface_for};
use crate::platform::windows::xaml::{changed, contain, report};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stock {
    Exit,
    Text(TextCommand),
}

struct Row {
    title: String,
    accelerator: Option<Accelerator>,
    action: Option<Box<dyn Action>>,
    stock: Option<Stock>,
    checked: CheckState,
    rows: Vec<Rc<Row>>,
    fill: Option<Rc<Fill>>,
    separator: bool,
}

impl Row {
    /// `None` for rows Windows has no place for: AppKit selectors, Option alternates, view rows.
    fn from_command(command: MenuCommand) -> Option<Rc<Self>> {
        if command.selector.is_some() || command.alternate || command.option_only {
            return None;
        }
        if command.view.is_some() {
            return None;
        }
        let separator = command.action.is_none()
            && command.rows.is_empty()
            && command.fill.is_none()
            && command.title.is_empty();
        Some(Rc::new(Self {
            title: command.title,
            accelerator: command.chord.as_deref().and_then(Accelerator::parse),
            action: command.action,
            stock: command.text.map(Stock::Text),
            checked: command.checked,
            rows: rows(command.rows),
            fill: command.fill,
            separator,
        }))
    }

    fn stock(title: &str, stock: Stock, label: &str) -> Rc<Self> {
        Rc::new(Self {
            title: title.into(),
            accelerator: Accelerator::parse(label).or_else(|| {
                Some(Accelerator {
                    binding: String::new(),
                    label: label.into(),
                    vk: None,
                    ctrl: false,
                    alt: false,
                    shift: false,
                })
            }),
            action: None,
            stock: Some(stock),
            checked: CheckState::Off,
            rows: Vec::new(),
            fill: None,
            separator: false,
        })
    }

    fn separator() -> Rc<Self> {
        Rc::new(Self {
            title: String::new(),
            accelerator: None,
            action: None,
            stock: None,
            checked: CheckState::Off,
            rows: Vec::new(),
            fill: None,
            separator: true,
        })
    }
}

fn rows(commands: impl IntoIterator<Item = MenuCommand>) -> Vec<Rc<Row>> {
    commands.into_iter().filter_map(Row::from_command).collect()
}

struct Menu {
    title: String,
    section: Option<MenuSection>,
    rows: Vec<Rc<Row>>,
}

#[derive(Default)]
struct Bar {
    menus: Vec<Menu>,
    generation: u64,
    bound: HashSet<(String, String)>,
    unbound: bool,
}

type StateCheck = Rc<dyn Fn(&dyn Action) -> Option<CheckState>>;
type EnabledCheck = Rc<dyn Fn(&dyn Action) -> bool>;
type TitleCheck = Rc<dyn Fn(&dyn Action) -> Option<SharedString>>;

thread_local! {
    static BAR: RefCell<Bar> = RefCell::new(Bar::default());
    static STATE: RefCell<Option<StateCheck>> = const { RefCell::new(None) };
    static ENABLED: RefCell<Option<EnabledCheck>> = const { RefCell::new(None) };
    static TITLE: RefCell<Option<TitleCheck>> = const { RefCell::new(None) };
    static EDITING: RefCell<Option<Weak<TextBox>>> = const { RefCell::new(None) };
    static BAR_HEIGHT: std::cell::Cell<Pixels> = const { std::cell::Cell::new(Pixels::ZERO) };
}

/// How much of the window's top the menu bar takes; the sidebar starts below it.
pub(crate) fn bar_height() -> Pixels {
    BAR_HEIGHT.get()
}

fn changed_bar(edit: impl FnOnce(&mut Bar)) {
    BAR.with_borrow_mut(|bar| {
        edit(bar);
        bar.generation += 1;
        bar.unbound = true;
    });
}

fn section_title(section: MenuSection) -> &'static str {
    match section {
        MenuSection::App | MenuSection::File => "File",
        MenuSection::Edit => "Edit",
        MenuSection::View | MenuSection::Window => "View",
        MenuSection::Help => "Help",
    }
}

fn stock_edit() -> Vec<Rc<Row>> {
    let text =
        |command: TextCommand, label| Row::stock(command.title(), Stock::Text(command), label);
    vec![
        text(TextCommand::Undo, "Ctrl+Z"),
        text(TextCommand::Redo, "Ctrl+Y"),
        Row::separator(),
        text(TextCommand::Cut, "Ctrl+X"),
        text(TextCommand::Copy, "Ctrl+C"),
        text(TextCommand::Paste, "Ctrl+V"),
        Row::separator(),
        text(TextCommand::SelectAll, "Ctrl+A"),
    ]
}

/// File, Edit, View and Help, with Exit, the text editing rows and Show Sidebar. Call it once at
/// startup.
pub fn install_menus(cx: &mut App) {
    let mut first = false;
    changed_bar(|bar| {
        if bar.menus.iter().any(|menu| menu.section.is_some()) {
            return;
        }
        first = true;
        let menu = |section: MenuSection, rows| Menu {
            title: section_title(section).into(),
            section: Some(section),
            rows,
        };
        let exit = Row::stock("Exit", Stock::Exit, "Alt+F4");
        let mut stock = vec![
            menu(MenuSection::File, vec![exit]),
            menu(MenuSection::Edit, stock_edit()),
            menu(
                MenuSection::View,
                rows([MenuCommand::new("Show Sidebar", ToggleSidebar)]),
            ),
            menu(MenuSection::Help, Vec::new()),
        ];
        stock.append(&mut bar.menus);
        bar.menus = stock;
    });
    if first {
        cx.on_action(|_: &ToggleSidebar, cx| {
            if let Some(window) = cx.active_window() {
                window
                    .update(cx, |_, window, cx| {
                        if let Some(sidebar) = NativeSidebar::get(window, cx) {
                            sidebar.toggle();
                        }
                    })
                    .ok();
            }
        });
    }
}

gpui::actions!(native_gpui, [ToggleSidebar]);

pub fn add_menu(title: &str, commands: impl IntoIterator<Item = MenuCommand>) {
    let rows = rows(commands);
    changed_bar(|bar| {
        let help = bar
            .menus
            .iter()
            .position(|menu| menu.section == Some(MenuSection::Help))
            .unwrap_or(bar.menus.len());
        bar.menus.insert(
            help,
            Menu {
                title: title.into(),
                section: None,
                rows,
            },
        );
    });
}

pub fn set_menu(title: &str, commands: impl IntoIterator<Item = MenuCommand>) {
    let rows = rows(commands);
    changed_bar(|bar| {
        if let Some(menu) = bar.menus.iter_mut().find(|menu| menu.title == title) {
            menu.rows = rows;
        }
    });
}

pub fn prepend_menu(section: MenuSection, commands: impl IntoIterator<Item = MenuCommand>) {
    rows_into(section, commands, true);
}

pub fn extend_menu(section: MenuSection, commands: impl IntoIterator<Item = MenuCommand>) {
    rows_into(section, commands, false);
}

fn rows_into(section: MenuSection, commands: impl IntoIterator<Item = MenuCommand>, first: bool) {
    let mut rows = rows(commands);
    let title = section_title(section);
    changed_bar(|bar| {
        let Some(menu) = bar.menus.iter_mut().find(|menu| menu.title == title) else {
            return;
        };
        // Exit stays last in File, as it is in every Windows app.
        let end = match menu.rows.last() {
            Some(last) if last.stock == Some(Stock::Exit) => menu.rows.len() - 1,
            _ => menu.rows.len(),
        };
        let at = if first { 0 } else { end };
        if !first && section == MenuSection::File && end > 0 && !rows.is_empty() {
            rows.push(Row::separator());
        }
        menu.rows.splice(at..at, rows);
    });
}

/// Puts `commands` where `install_menus` put the stock Undo through Select All rows.
pub fn replace_edit_rows(commands: impl IntoIterator<Item = MenuCommand>) {
    let rows = rows(commands);
    changed_bar(|bar| {
        if let Some(menu) = bar
            .menus
            .iter_mut()
            .find(|menu| menu.section == Some(MenuSection::Edit))
        {
            menu.rows
                .retain(|row| !matches!(row.stock, Some(Stock::Text(_))) && !row.separator);
            menu.rows.splice(0..0, rows);
        }
    });
}

/// An About row at the top of Help, where Windows apps keep it.
pub fn replace_about_row(action: impl Action) {
    let name = std::env::current_exe()
        .ok()
        .and_then(|exe| {
            exe.file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
        })
        .unwrap_or_default();
    let title = if name.is_empty() {
        "About".to_owned()
    } else {
        format!("About {name}")
    };
    let Some(row) = Row::from_command(MenuCommand::new(title, action)) else {
        return;
    };
    changed_bar(|bar| {
        if let Some(menu) = bar
            .menus
            .iter_mut()
            .find(|menu| menu.section == Some(MenuSection::Help))
        {
            menu.rows.retain(|row| !row.title.starts_with("About"));
            menu.rows.insert(0, row);
        }
    });
}

/// Each `Some` is that row's state, checked as its menu opens.
pub fn on_menu_state<S: Into<CheckState>>(check: impl Fn(&dyn Action) -> Option<S> + 'static) {
    STATE.set(Some(Rc::new(move |action| check(action).map(Into::into))));
    changed_bar(|_| {});
}

/// Rows it answers `false` for are disabled; the rest stay enabled.
pub fn on_menu_enabled(check: impl Fn(&dyn Action) -> bool + 'static) {
    ENABLED.set(Some(Rc::new(check)));
}

/// Rows it names take that title each time their menu opens.
pub fn on_menu_title(title: impl Fn(&dyn Action) -> Option<SharedString> + 'static) {
    TITLE.set(Some(Rc::new(title)));
}

fn each_row(rows: &[Rc<Row>], visit: &mut impl FnMut(&Row)) {
    for row in rows {
        visit(row);
        each_row(&row.rows, visit);
    }
}

/// Binds new chords as GPUI keys; runs each frame from `native_root`, which has the `App`.
pub(crate) fn flush(cx: &mut App) {
    let bindings = BAR.with_borrow_mut(|bar| {
        if !std::mem::take(&mut bar.unbound) {
            return Vec::new();
        }
        let mut fresh = Vec::new();
        let Bar { menus, bound, .. } = bar;
        // The first row with a chord keeps it, as the message filter matches it.
        let mut owners: HashMap<String, String> = HashMap::new();
        for menu in menus.iter() {
            each_row(&menu.rows, &mut |row| {
                let (Some(accelerator), Some(action)) = (&row.accelerator, &row.action) else {
                    return;
                };
                if accelerator.binding.is_empty() {
                    return;
                }
                let owner = owners
                    .entry(accelerator.binding.clone())
                    .or_insert_with(|| action.name().to_owned());
                if owner != action.name() {
                    log::warn!(
                        "native-gpui: {} is {owner}'s chord on Windows; {} goes without it",
                        accelerator.label,
                        action.name()
                    );
                    return;
                }
                let id = (accelerator.binding.clone(), action.name().to_owned());
                if bound.insert(id) {
                    fresh.push((accelerator.binding.clone(), action.boxed_clone()));
                }
            });
        }
        fresh
    });
    if bindings.is_empty() {
        return;
    }
    let mapper = cx.keyboard_mapper().clone();
    let bindings = bindings.into_iter().filter_map(|(chord, action)| {
        KeyBinding::load(&chord, action, None, false, None, mapper.as_ref()).ok()
    });
    cx.bind_keys(bindings.collect::<Vec<_>>());
}

/// While an island has the keyboard, a menu chord runs its row. Text rows are left to the text
/// control, which edits natively.
pub(crate) fn intercept(msg: &MSG, app: &AsyncApp) -> bool {
    if msg.message != WM_KEYDOWN && msg.message != WM_SYSKEYDOWN {
        return false;
    }
    // SAFETY: GetAncestor only reads the window tree; a stale handle yields null.
    let root = unsafe { GetAncestor(msg.hwnd, GA_ROOT) };
    if root == msg.hwnd || surface_for(root.0 as isize).is_none() {
        return false;
    }
    let (ctrl, alt, shift) = (key_held(VK_CONTROL), key_held(VK_MENU), key_held(VK_SHIFT));
    // AltGr arrives as Ctrl with the right Alt: it types a character, never a chord.
    if (!ctrl && !alt) || key_held(VK_RMENU) {
        return false;
    }
    let Ok(vk) = u16::try_from(msg.wParam.0) else {
        return false;
    };
    let action = BAR.with_borrow(|bar| {
        let mut found = None;
        for menu in &bar.menus {
            each_row(&menu.rows, &mut |row| {
                let matches = row
                    .accelerator
                    .as_ref()
                    .is_some_and(|accelerator| accelerator.matches(vk, ctrl, alt, shift));
                if found.is_none() && matches && row.stock.is_none() {
                    found = row.action.as_ref().map(|action| action.boxed_clone());
                }
            });
        }
        found
    });
    let Some(action) = action else {
        return false;
    };
    let enabled = ENABLED.with_borrow(Clone::clone);
    if enabled.is_some_and(|enabled| !enabled(&*action)) {
        return false;
    }
    app.spawn(async move |cx: &mut AsyncApp| {
        cx.update(|cx| cx.dispatch_action(&*action));
    })
    .detach();
    true
}

/// A text box took focus: the Edit rows act on it until GPUI takes the keyboard back.
pub(crate) fn editing(text: Option<&TextBox>) {
    EDITING.set(text.and_then(|text| text.downgrade().ok()));
}

pub(crate) fn left_text() {
    EDITING.set(None);
}

fn edited() -> Option<TextBox> {
    EDITING.with_borrow(|weak| weak.as_ref().and_then(Weak::upgrade))
}

fn text_allows(text: &TextBox, command: TextCommand) -> bool {
    let selected = text.SelectionLength().is_ok_and(|length| length > 0);
    match command {
        TextCommand::Undo => text.CanUndo().unwrap_or(false),
        TextCommand::Redo => text.CanRedo().unwrap_or(false),
        TextCommand::Cut | TextCommand::Copy => selected,
        TextCommand::Paste | TextCommand::SelectAll => true,
    }
}

fn run_text(text: &TextBox, command: TextCommand) -> Result<()> {
    match command {
        TextCommand::Undo => text.Undo()?,
        TextCommand::Redo => text.Redo()?,
        TextCommand::Cut => text.CutSelectionToClipboard()?,
        TextCommand::Copy => text.CopySelectionToClipboard()?,
        TextCommand::Paste => text.PasteFromClipboard()?,
        TextCommand::SelectAll => text.SelectAll()?,
    }
    text.cast::<UIElement>()?.Focus(FocusState::Programmatic)?;
    Ok(())
}

fn perform(row: &Row, cx: &AsyncApp) {
    let text = match row.stock {
        Some(Stock::Text(command)) => Some(command),
        _ => None,
    };
    if let (Some(command), Some(field)) = (text, edited()) {
        report("menu.text", run_text(&field, command));
        return;
    }
    let quit = row.stock == Some(Stock::Exit);
    let action = row.action.as_ref().map(|action| action.boxed_clone());
    cx.spawn(async move |cx: &mut AsyncApp| {
        cx.update(|cx| {
            if quit {
                cx.quit();
            } else if let Some(action) = action {
                cx.dispatch_action(&*action);
            }
        });
    })
    .detach();
}

/// Brings a row up to date just before it shows.
fn refresh(row: &Row, item: &MenuFlyoutItemBase) {
    let result = (|| -> Result<()> {
        let control: Control = item.cast()?;
        if let Some(Stock::Text(command)) = row.stock {
            let allowed = match edited() {
                Some(text) => text_allows(&text, command),
                None => row.action.is_some(),
            };
            return control.SetIsEnabled(allowed);
        }
        let Some(action) = &row.action else {
            return Ok(());
        };
        let enabled = ENABLED
            .with_borrow(Option::clone)
            .is_none_or(|enabled| enabled(&**action));
        control.SetIsEnabled(enabled)?;
        if let Some(state) = STATE
            .with_borrow(Option::clone)
            .and_then(|state| state(&**action))
        {
            if let Ok(toggle) = item.cast::<ToggleMenuFlyoutItem>() {
                toggle.SetIsChecked(state != CheckState::Off)?;
            }
        }
        if let Some(title) = TITLE
            .with_borrow(Option::clone)
            .and_then(|title| title(&**action))
        {
            if let Ok(item) = item.cast::<MenuFlyoutItem>() {
                item.SetText(&title)?;
            } else if let Ok(sub) = item.cast::<MenuFlyoutSubItem>() {
                sub.SetText(&title)?;
            }
        }
        Ok(())
    })();
    report("menu.refresh", result);
}

fn build_rows(
    items: &IVector<MenuFlyoutItemBase>,
    entries: &[Rc<Row>],
    cx: &AsyncApp,
) -> Result<()> {
    for row in entries {
        if row.separator {
            items.Append(&MenuFlyoutSeparator::new()?.cast::<MenuFlyoutItemBase>()?)?;
            continue;
        }
        let item: MenuFlyoutItemBase = if !row.rows.is_empty() || row.fill.is_some() {
            let sub = MenuFlyoutSubItem::new()?;
            sub.SetText(&row.title)?;
            build_rows(&sub.Items()?, &row.rows, cx)?;
            if let Some(fill) = row.fill.clone() {
                let cx = cx.clone();
                // A filled submenu is built afresh each time it is about to show.
                sub.cast::<FrameworkElement>()?
                    .Loaded(move |sender, _| {
                        contain("menus.Loaded", || {
                            let Some(sub) = sender
                                .as_ref()
                                .and_then(|s| s.cast::<MenuFlyoutSubItem>().ok())
                            else {
                                return;
                            };
                            let result = sub.Items().and_then(|items| {
                                items.Clear()?;
                                build_rows(&items, &rows(fill()), &cx)
                            });
                            report("menu.fill", result);
                        })
                    })?
                    .into_token();
            }
            sub.cast()?
        } else {
            let stated = row.checked != CheckState::Off
                || row.action.as_ref().is_some_and(|action| {
                    STATE
                        .with_borrow(Option::clone)
                        .and_then(|state| state(&**action))
                        .is_some()
                });
            let item = if stated {
                let toggle = ToggleMenuFlyoutItem::new()?;
                toggle.SetIsChecked(row.checked != CheckState::Off)?;
                toggle.cast::<MenuFlyoutItem>()?
            } else {
                MenuFlyoutItem::new()?
            };
            item.SetText(&row.title)?;
            if let Some(accelerator) = &row.accelerator {
                item.SetKeyboardAcceleratorTextOverride(&accelerator.label)?;
            }
            let (clicked, cx_) = (row.clone(), cx.clone());
            item.Click(move |_, _| contain("menus.Click", || perform(&clicked, &cx_)))?
                .into_token();
            item.cast()?
        };
        let shown = row.clone();
        // The sender, not a captured item: the item owns this handler.
        item.cast::<FrameworkElement>()?
            .Loaded(move |sender, _| {
                contain("menus.Loaded", || {
                    if let Some(item) = sender
                        .as_ref()
                        .and_then(|s| s.cast::<MenuFlyoutItemBase>().ok())
                    {
                        refresh(&shown, &item);
                    }
                })
            })?
            .into_token();
        items.Append(&item)?;
    }
    Ok(())
}

fn visible(bar: &Bar) -> bool {
    bar.menus.iter().any(|menu| !menu.rows.is_empty())
}

/// The bar `native_root` puts above the content; nothing until a menu has rows.
pub(crate) struct NativeMenuBar {
    id: ElementId,
}

pub(crate) fn menu_bar() -> NativeMenuBar {
    NativeMenuBar {
        id: "native-gpui-menu-bar".into(),
    }
}

#[derive(Default)]
struct BarShadow {
    generation: Option<u64>,
}

#[derive(Clone)]
struct BarLive(Shared<MenuBar, BarShadow>);

impl NativeElement for NativeMenuBar {
    type Host = WinHost;

    fn layout(&self, window: &mut Window, cx: &mut App) -> Style {
        if !BAR.with_borrow(visible) {
            return Style::default();
        }
        let fitted = measured(window, cx, "MenuBar", (), (0., 40.), || {
            let bar = MenuBar::new()?;
            let item = MenuBarItem::new()?;
            item.SetTitle("File")?;
            bar.Items()?.Append(&item)?;
            bar.cast()
        });
        Style {
            size: size(relative(1.).into(), fitted.size.height),
            min_size: size(px(0.).into(), fitted.size.height),
            ..Default::default()
        }
    }

    fn paint(&mut self, slot: Slot, _: &mut Window, cx: &mut App) {
        let shown = BAR.with_borrow(visible);
        BAR_HEIGHT.set(if shown {
            slot.bounds.size.height
        } else {
            Pixels::ZERO
        });
        if !shown {
            return;
        }
        let Some(BarLive(live)) = place(&slot, cx, "MenuBar", |_, _| {
            let bar = MenuBar::new()?;
            let (live, element) = Live::new(bar, Vec::new())?;
            Ok((BarLive(live), element))
        }) else {
            return;
        };
        let generation = BAR.with_borrow(|bar| bar.generation);
        if !changed(&mut live.shadow.borrow_mut().generation, generation) {
            return;
        }
        let async_cx = cx.to_async();
        let result = (|| -> Result<()> {
            let items = live.x.Items()?;
            items.Clear()?;
            BAR.with_borrow(|bar| -> Result<()> {
                for menu in bar.menus.iter().filter(|menu| !menu.rows.is_empty()) {
                    let item = MenuBarItem::new()?;
                    item.SetTitle(&menu.title)?;
                    build_rows(&item.Items()?, &menu.rows, &async_cx)?;
                    items.Append(&item)?;
                }
                Ok(())
            })
        })();
        report("menu_bar.build", result);
    }
}

crate::core::element::hosted_element!(NativeMenuBar);
