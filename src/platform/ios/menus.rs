//! The app's menu commands as `UIKeyCommand`s on each window's view controller: a hardware
//! keyboard runs them, and holding Command lists them. iPhone shows no menu bar.
//!
//! Rows are data until a window paints; `sync` then gives its view controller the current
//! commands, once per change. The enabled, state and title callbacks run as UIKit validates a
//! command, before it runs or is listed. Stock Edit rows reach UIKit's own text views through
//! the responder chain, and GPUI's text through the row's action. Escape ends editing in a hosted
//! text field.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::CStr;
use std::rc::Rc;

use gpui::{Action, App, AsyncWindowContext, SharedString, Window};
use objc2::rc::Retained;
use objc2::runtime::NSObjectProtocol;
use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, Sel};
use objc2::{ClassType, Message, msg_send, sel};
use objc2_foundation::{NSNumber, NSString};
use objc2_ui_kit::{
    UIKeyCommand, UIKeyInputDelete, UIKeyInputDownArrow, UIKeyInputEnd, UIKeyInputEscape,
    UIKeyInputHome, UIKeyInputLeftArrow, UIKeyInputPageDown, UIKeyInputPageUp,
    UIKeyInputRightArrow, UIKeyInputUpArrow, UIKeyModifierFlags, UIMenuElementAttributes,
    UIMenuElementState, UITextField, UITextView, UIView, UIViewController,
};

use crate::core::menu::{MenuCommand, MenuSection, TextCommand};
use crate::core::value::CheckState;
use crate::platform::ios::host::defer;
use crate::platform::ios::rules::{KeyInput, KeyModifiers, key_command, text_selector};
use crate::platform::ios::uikit::guarded;

struct Row {
    title: String,
    chord: Option<(KeyInput, KeyModifiers)>,
    action: Option<Box<dyn Action>>,
    text: Option<TextCommand>,
    checked: CheckState,
}

struct Menu {
    title: String,
    section: Option<MenuSection>,
    rows: Vec<Rc<Row>>,
}

type StateCheck = Rc<dyn Fn(&dyn Action) -> Option<CheckState>>;
type EnabledCheck = Rc<dyn Fn(&dyn Action) -> bool>;
type TitleCheck = Rc<dyn Fn(&dyn Action) -> Option<SharedString>>;

struct Installed {
    generation: u64,
    commands: Vec<Retained<UIKeyCommand>>,
    cx: AsyncWindowContext,
}

thread_local! {
    static MENUS: RefCell<Vec<Menu>> = const { RefCell::new(Vec::new()) };
    static GENERATION: Cell<u64> = const { Cell::new(1) };
    /// The rows behind the commands last installed, by the index each command carries.
    static ROWS: RefCell<Vec<Rc<Row>>> = const { RefCell::new(Vec::new()) };
    static STATE: RefCell<Option<StateCheck>> = const { RefCell::new(None) };
    static ENABLED: RefCell<Option<EnabledCheck>> = const { RefCell::new(None) };
    static TITLE: RefCell<Option<TitleCheck>> = const { RefCell::new(None) };
    static INSTALLED: RefCell<HashMap<usize, Installed>> = RefCell::new(HashMap::new());
}

fn changed(edit: impl FnOnce(&mut Vec<Menu>)) {
    MENUS.with_borrow_mut(edit);
    GENERATION.set(GENERATION.get() + 1);
}

fn rows(commands: impl IntoIterator<Item = MenuCommand>) -> Vec<Rc<Row>> {
    let mut out = Vec::new();
    for command in commands {
        flatten(command, &mut out);
    }
    out
}

/// Submenus flatten: a key command has no place to nest.
fn flatten(command: MenuCommand, out: &mut Vec<Rc<Row>>) {
    if command.selector.is_some() || command.alternate || command.option_only {
        return;
    }
    for row in command.rows {
        flatten(row, out);
    }
    if command.title.is_empty() || (command.action.is_none() && command.text.is_none()) {
        return;
    }
    out.push(Rc::new(Row {
        title: command.title,
        chord: command.chord.as_deref().and_then(key_command),
        action: command.action,
        text: command.text,
        checked: command.checked,
    }));
}

/// The Edit rows, which UIKit's text views answer on their own; a row the app replaces them
/// with adds its action for GPUI's text.
pub fn install_menus(_: &mut App) {
    changed(|menus| {
        if menus.iter().any(|menu| menu.section.is_some()) {
            return;
        }
        let mut stock: Vec<Menu> = [
            MenuSection::App,
            MenuSection::File,
            MenuSection::Edit,
            MenuSection::View,
            MenuSection::Window,
            MenuSection::Help,
        ]
        .into_iter()
        .map(|section| Menu {
            title: format!("{section:?}"),
            section: Some(section),
            rows: Vec::new(),
        })
        .collect();
        stock.append(menus);
        *menus = stock;
    });
}

pub fn add_menu(title: &str, commands: impl IntoIterator<Item = MenuCommand>) {
    let rows = rows(commands);
    changed(|menus| {
        menus.push(Menu {
            title: title.into(),
            section: None,
            rows,
        })
    });
}

pub fn set_menu(title: &str, commands: impl IntoIterator<Item = MenuCommand>) {
    let rows = rows(commands);
    changed(|menus| {
        if let Some(menu) = menus.iter_mut().find(|menu| menu.title == title) {
            menu.rows = rows;
        }
    });
}

pub fn prepend_menu(section: MenuSection, commands: impl IntoIterator<Item = MenuCommand>) {
    let rows = rows(commands);
    changed(|menus| {
        if let Some(menu) = menus.iter_mut().find(|m| m.section == Some(section)) {
            menu.rows.splice(0..0, rows);
        }
    });
}

pub fn extend_menu(section: MenuSection, commands: impl IntoIterator<Item = MenuCommand>) {
    let rows = rows(commands);
    changed(|menus| {
        if let Some(menu) = menus.iter_mut().find(|m| m.section == Some(section)) {
            menu.rows.extend(rows);
        }
    });
}

pub fn replace_edit_rows(commands: impl IntoIterator<Item = MenuCommand>) {
    let rows = rows(commands);
    changed(|menus| {
        if let Some(menu) = menus
            .iter_mut()
            .find(|m| m.section == Some(MenuSection::Edit))
        {
            menu.rows = rows;
        }
    });
}

/// iOS apps have no About row; ignored.
pub fn replace_about_row(_: impl Action) {}

pub fn on_menu_state<S: Into<CheckState>>(check: impl Fn(&dyn Action) -> Option<S> + 'static) {
    STATE.set(Some(Rc::new(move |action| check(action).map(Into::into))));
}

pub fn on_menu_enabled(check: impl Fn(&dyn Action) -> bool + 'static) {
    ENABLED.set(Some(Rc::new(check)));
}

pub fn on_menu_title(title: impl Fn(&dyn Action) -> Option<SharedString> + 'static) {
    TITLE.set(Some(Rc::new(title)));
}

fn perform_sel() -> Sel {
    sel!(ngPerformMenuCommand:)
}

fn escape_sel() -> Sel {
    sel!(ngEndEditing:)
}

/// Gives the window's view controller the current commands; `native_root` calls it each frame,
/// and it does nothing until the rows change.
pub(crate) fn sync(window: &mut Window, cx: &mut App) {
    let Some(native) = gpui_ios::NativeWindow::from_window_handle(window) else {
        return;
    };
    let controller = native.view_controller();
    let key = std::ptr::from_ref::<UIViewController>(&controller) as usize;
    let generation = GENERATION.get();
    let current = INSTALLED.with_borrow(|installed| {
        installed
            .get(&key)
            .is_some_and(|held| held.generation == generation)
    });
    if current {
        return;
    }
    if !teach(&controller) {
        return;
    }
    let flat: Vec<Rc<Row>> = MENUS.with_borrow(|menus| {
        menus
            .iter()
            .flat_map(|menu| menu.rows.iter().cloned())
            .collect()
    });
    let mut commands = Vec::new();
    for (index, row) in flat.iter().enumerate() {
        let Some((input, modifiers)) = &row.chord else {
            continue;
        };
        let selector = match row.text.and_then(text_selector) {
            Some(name) => Sel::register(&std::ffi::CString::new(name).unwrap_or_default()),
            None => perform_sel(),
        };
        commands.push(command(
            &row.title,
            selector,
            input,
            *modifiers,
            Some(index),
        ));
    }
    commands.push(command(
        "",
        escape_sel(),
        &KeyInput::Escape,
        KeyModifiers::default(),
        None,
    ));
    INSTALLED.with_borrow_mut(|installed| {
        if let Some(old) = installed.remove(&key) {
            for command in &old.commands {
                controller.removeKeyCommand(command);
            }
        }
        for command in &commands {
            controller.addKeyCommand(command);
        }
        installed.insert(
            key,
            Installed {
                generation,
                commands,
                cx: window.to_async(cx),
            },
        );
    });
    ROWS.set(flat);
}

fn command(
    title: &str,
    action: Sel,
    input: &KeyInput,
    modifiers: KeyModifiers,
    index: Option<usize>,
) -> Retained<UIKeyCommand> {
    let input = match input {
        KeyInput::Text(text) => NSString::from_str(text),
        named => {
            // SAFETY: UIKit's constant key names.
            let constant: &NSString = unsafe {
                match named {
                    KeyInput::Escape => UIKeyInputEscape,
                    KeyInput::Delete => UIKeyInputDelete,
                    KeyInput::Up => UIKeyInputUpArrow,
                    KeyInput::Down => UIKeyInputDownArrow,
                    KeyInput::Left => UIKeyInputLeftArrow,
                    KeyInput::Right => UIKeyInputRightArrow,
                    KeyInput::Home => UIKeyInputHome,
                    KeyInput::End => UIKeyInputEnd,
                    KeyInput::PageUp => UIKeyInputPageUp,
                    KeyInput::PageDown => UIKeyInputPageDown,
                    KeyInput::Function(n) => {
                        return function_key(title, action, *n, modifiers, index);
                    }
                    KeyInput::Text(_) => unreachable!("matched above"),
                }
            };
            NSString::from_str(&constant.to_string())
        }
    };
    let mtm = objc2::MainThreadMarker::new().expect("key commands are made on the main thread");
    let property = index.map(NSNumber::new_usize);
    // SAFETY: a title, an action selector the view controller answers (see `teach`), a key and
    // a property list number, all of which UIKit copies.
    let command = unsafe {
        UIKeyCommand::commandWithTitle_image_action_input_modifierFlags_propertyList(
            &NSString::from_str(title),
            None,
            action,
            &input,
            flags(modifiers),
            property.as_deref().map(|n| n as &AnyObject),
            mtm,
        )
    };
    if !title.is_empty() {
        command.setDiscoverabilityTitle(Some(&NSString::from_str(title)));
    }
    command
}

fn function_key(
    title: &str,
    action: Sel,
    n: u8,
    modifiers: KeyModifiers,
    index: Option<usize>,
) -> Retained<UIKeyCommand> {
    let name = NSString::from_str(&format!("UIKeyInputF{n}"));
    // UIKit's function key names are the constants' own names.
    command(
        title,
        action,
        &KeyInput::Text(name.to_string()),
        modifiers,
        index,
    )
}

fn flags(modifiers: KeyModifiers) -> UIKeyModifierFlags {
    let mut flags = UIKeyModifierFlags::empty();
    if modifiers.command {
        flags |= UIKeyModifierFlags::Command;
    }
    if modifiers.shift {
        flags |= UIKeyModifierFlags::Shift;
    }
    if modifiers.option {
        flags |= UIKeyModifierFlags::Alternate;
    }
    if modifiers.control {
        flags |= UIKeyModifierFlags::Control;
    }
    flags
}

/// The window's view controller learns the actions its key commands send. It is gpui_ios's
/// class, which answers none of them itself; the methods are added once, at runtime, through
/// the public Objective-C runtime.
fn teach(controller: &UIViewController) -> bool {
    thread_local! {
        static TAUGHT: Cell<Option<&'static AnyClass>> = const { Cell::new(None) };
    }
    let class = controller.class();
    if let Some(taught) = TAUGHT.get() {
        return std::ptr::eq(taught, class);
    }
    type Action = unsafe extern "C-unwind" fn(&AnyObject, Sel, *mut AnyObject);
    type Validate = unsafe extern "C-unwind" fn(&AnyObject, Sel, Sel, *mut AnyObject) -> Bool;
    let perform: Action = perform;
    let escape: Action = end_editing;
    let validate: Action = validate;
    let can: Validate = can_perform;
    let mut methods: Vec<(Sel, Imp, &CStr)> = vec![
        // SAFETY (all four): each function has exactly the C signature its type string states.
        (
            perform_sel(),
            unsafe { std::mem::transmute::<Action, Imp>(perform) },
            c"v@:@",
        ),
        (
            escape_sel(),
            unsafe { std::mem::transmute::<Action, Imp>(escape) },
            c"v@:@",
        ),
        (
            sel!(validateCommand:),
            unsafe { std::mem::transmute::<Action, Imp>(validate) },
            c"v@:@",
        ),
        (
            sel!(canPerformAction:withSender:),
            unsafe { std::mem::transmute::<Validate, Imp>(can) },
            c"B@::@",
        ),
    ];
    for text in ["cut:", "copy:", "paste:", "selectAll:"] {
        let selector = Sel::register(&std::ffi::CString::new(text).unwrap_or_default());
        // SAFETY: as above.
        methods.push((
            selector,
            unsafe { std::mem::transmute::<Action, Imp>(perform) },
            c"v@:@",
        ));
    }
    for (selector, imp, types) in methods {
        // SAFETY: `class` is a live class; `class_addMethod` only adds where the class itself has
        // no such method, so nothing of gpui_ios's is replaced.
        unsafe {
            objc2::ffi::class_addMethod(
                std::ptr::from_ref(class).cast_mut(),
                selector,
                imp,
                types.as_ptr(),
            );
        }
    }
    TAUGHT.set(Some(class));
    true
}

fn row_of(sender: *mut AnyObject) -> Option<Rc<Row>> {
    // SAFETY: UIKit sends the key command, or nil.
    let command = unsafe { sender.as_ref() }?.downcast_ref::<UIKeyCommand>()?;
    let index = command
        .propertyList()?
        .downcast::<NSNumber>()
        .ok()?
        .as_usize();
    ROWS.with_borrow(|rows| rows.get(index).cloned())
}

fn enabled(row: &Row) -> bool {
    let Some(action) = &row.action else {
        return row.text.is_some();
    };
    ENABLED
        .with_borrow(Clone::clone)
        .is_none_or(|check| check(action.as_ref()))
}

/// A UIKit text view or field with the keyboard, inside `view`.
fn editing_text(view: &UIView) -> Option<Retained<UIView>> {
    if view.isFirstResponder()
        && (view.isKindOfClass(UITextField::class()) || view.isKindOfClass(UITextView::class()))
    {
        return Some(view.retain());
    }
    view.subviews()
        .iter()
        .find_map(|child| editing_text(&child))
}

fn controller_view(this: &AnyObject) -> Option<Retained<UIView>> {
    this.downcast_ref::<UIViewController>()?.viewIfLoaded()
}

unsafe extern "C-unwind" fn perform(this: &AnyObject, _: Sel, sender: *mut AnyObject) {
    guarded(
        || (),
        || {
            let Some(row) = row_of(sender) else {
                return;
            };
            if matches!(row.text, Some(TextCommand::Undo | TextCommand::Redo)) {
                if let Some(text) = controller_view(this).and_then(|view| editing_text(&view)) {
                    if let Some(undo) = text.undoManager() {
                        if row.text == Some(TextCommand::Undo) {
                            undo.undo();
                        } else {
                            undo.redo();
                        }
                    }
                    return;
                }
            }
            let Some(action) = row.action.as_ref().map(|action| action.boxed_clone()) else {
                return;
            };
            let key = std::ptr::from_ref(this) as usize;
            let cx = INSTALLED.with_borrow(|installed| installed.get(&key).map(|i| i.cx.clone()));
            if let Some(cx) = cx {
                defer(&cx, move |window, cx| window.dispatch_action(action, cx));
            }
        },
    )
}

unsafe extern "C-unwind" fn end_editing(this: &AnyObject, _: Sel, _: *mut AnyObject) {
    guarded(
        || (),
        || {
            if let Some(text) = controller_view(this).and_then(|view| editing_text(&view)) {
                text.endEditing(true);
            }
        },
    )
}

unsafe extern "C-unwind" fn validate(_: &AnyObject, _: Sel, sender: *mut AnyObject) {
    guarded(
        || (),
        || {
            // SAFETY: UIKit validates a command it is about to list or run.
            let Some(command) =
                unsafe { sender.as_ref() }.and_then(|s| s.downcast_ref::<UIKeyCommand>())
            else {
                return;
            };
            let Some(row) = row_of(sender) else {
                return;
            };
            let Some(action) = &row.action else {
                return;
            };
            if let Some(title) = TITLE
                .with_borrow(Clone::clone)
                .and_then(|f| f(action.as_ref()))
            {
                command.setTitle(&NSString::from_str(&title));
            }
            let state = STATE
                .with_borrow(Clone::clone)
                .and_then(|f| f(action.as_ref()))
                .unwrap_or(row.checked);
            command.setState(match state {
                CheckState::Off => UIMenuElementState::Off,
                CheckState::On => UIMenuElementState::On,
                CheckState::Mixed => UIMenuElementState::Mixed,
            });
            if !enabled(&row) {
                command.setAttributes(UIMenuElementAttributes::Disabled);
            }
        },
    )
}

/// Escape is the text field's only while one has the keyboard; elsewhere it stays GPUI's.
/// Every other action is answered as UIViewController answers it.
unsafe extern "C-unwind" fn can_perform(
    this: &AnyObject,
    _: Sel,
    action: Sel,
    sender: *mut AnyObject,
) -> Bool {
    guarded(
        || Bool::NO,
        || {
            if action == escape_sel() {
                return Bool::new(
                    controller_view(this)
                        .and_then(|v| editing_text(&v))
                        .is_some(),
                );
            }
            if action == perform_sel() || text_action(action) {
                return Bool::new(row_of(sender).is_some_and(|row| enabled(&row)));
            }
            let Some(superclass) = this.class().superclass() else {
                return Bool::NO;
            };
            // SAFETY: the superclass's own `canPerformAction:withSender:`, with UIKit's arguments.
            unsafe {
                msg_send![super(this, superclass), canPerformAction: action, withSender: sender]
            }
        },
    )
}

fn text_action(action: Sel) -> bool {
    ["cut:", "copy:", "paste:", "selectAll:"]
        .iter()
        .any(|name| action.name().to_bytes() == name.as_bytes())
}
