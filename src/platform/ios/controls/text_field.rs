use std::any::Any;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{App, SharedString, Style, Window, px, relative};
use objc2::rc::{Retained, Weak};
use objc2::{MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_core_foundation::CGRect;
use objc2_foundation::{MainThreadMarker, NSObject, NSString};
use objc2_ui_kit::{
    UIButton, UIButtonConfiguration, UIButtonConfigurationIndicator,
    UIContentSizeCategoryAdjusting, UIControl, UIControlEvents, UIMenu, UIResponder,
    UIReturnKeyType, UISearchTextField, UITextBorderStyle, UITextContentTypePassword, UITextField,
    UITextFieldViewMode, UITextInput, UITextInputTraits, UIView,
};

use crate::controls::text_field::*;
use crate::core::element::NativeElement;
use crate::core::menu::MenuEntry;
use crate::core::theme::SystemColor;
use crate::core::value::hash_of;
use crate::platform::ios::controls::menu::menu_elements;
use crate::platform::ios::controls::{
    measured, nsstring_is, symbol_image, sync_accessible_label, sync_enabled, with_width,
};
use crate::platform::ios::host::{
    Layer, NativeHost, NativeValue, Slot, Target, ValueKind, hosted_element, next_field,
};
use crate::platform::ios::plan::{TextStyle, min_touch_height};
use crate::platform::ios::rules::combo_choices;
use crate::platform::ios::system::tokens::{ui_font, ui_system_color};
use crate::platform::ios::uikit::{fitting_size_keyed, send_forwarded};

const CHANGE_CHANNEL: u64 = 0;

const SUBMIT_CHANNEL: u64 = 0x9e37_79b9_7f4a_7c15;

thread_local! {
    /// Edits UIKit has reported that the app has not yet painted back, by slot key.
    static PENDING: RefCell<HashMap<u64, isize>> = RefCell::new(HashMap::new());
}

fn pending(key: u64) -> isize {
    PENDING.with_borrow(|pending| pending.get(&key).copied().unwrap_or(0))
}

fn add_pending(key: u64, by: isize) {
    PENDING.with_borrow_mut(|pending| {
        let count = pending.entry(key).or_insert(0);
        *count = (*count + by).max(0);
        if *count == 0 {
            pending.remove(&key);
        }
    });
}

impl Kind {
    fn class(self) -> &'static str {
        match self {
            Kind::Plain => "UITextField",
            Kind::Secure => "UITextField.secure",
            Kind::Search => "UISearchTextField",
            Kind::Combo => "UITextField.combo",
        }
    }
}

impl NativeTextField {
    fn style(&self) -> TextStyle {
        self.control_size.into()
    }

    fn font(&self) -> Retained<objc2_ui_kit::UIFont> {
        ui_font(self.style(), self.font_size.map(px), None, false)
    }

    /// Bordered fields keep UIKit's own height; a borderless one is a row's whole touch area.
    fn min_height(&self) -> f32 {
        if self.borderless {
            min_touch_height(self.control_size)
        } else {
            0.
        }
    }
}

impl NativeElement for NativeTextField {
    type Host = NativeHost;

    fn layout(&self, _: &mut Window, _: &mut App) -> Style {
        if self.is_choice() {
            let style = measured(
                "UIButton.choice",
                (&self.text, self.control_size),
                min_touch_height(self.control_size),
                |mtm| {
                    UIButton::buttonWithConfiguration_primaryAction(
                        &self.choice_configuration(mtm),
                        None,
                    )
                    .intrinsicContentSize()
                },
            );
            return with_width(style, self.stretch.then(|| relative(1.).into()));
        }
        let inputs = (
            self.kind.class(),
            self.control_size,
            self.font_size.map(f32::to_bits),
            self.borderless,
        );
        let fitting = fitting_size_keyed(self.kind.class(), hash_of(inputs), |mtm| {
            let field = make(mtm, self.kind);
            field.setFont(Some(&self.font()));
            field.setBorderStyle(border(self.borderless));
            field.setPlaceholder(Some(&NSString::from_str("Ag")));
            field.intrinsicContentSize()
        });
        let style = Style {
            size: gpui::size(
                px((fitting.width as f32).max(96.)).into(),
                px((fitting.height as f32).max(self.min_height())).into(),
            ),
            ..Default::default()
        };
        with_width(style, self.stretch.then(|| relative(1.).into()))
    }

    fn paint(&mut self, slot: Slot, window: &mut Window, _: &mut App) {
        if self.is_choice() {
            self.paint_choice(slot, window);
            return;
        }
        let key = slot.key;
        let kind = self.kind;
        let field: Retained<UITextField> = match kind {
            Kind::Search => slot
                .place(Layer::Above, |mtm, target| {
                    let field = UISearchTextField::new(mtm);
                    configure(&field, target, key);
                    // SAFETY: `setReturnKeyType:` takes one `UIReturnKeyType`, an `NSInteger`.
                    unsafe {
                        send_forwarded(&field, sel!(setReturnKeyType:), UIReturnKeyType::Search.0);
                    }
                    field
                })
                .into_super(),
            // Its own class, so a field that turns secure is a new view: UIKit's secure entry
            // also changes the keyboard, the content type and copying, set once here.
            Kind::Secure => slot
                .place(Layer::Above, |mtm, target| {
                    let field = SecureField::new(mtm);
                    configure(&field, target, key);
                    field.setSecureTextEntry(true);
                    // SAFETY: `setTextContentType:` takes one `NSString *`; the password type
                    // is UIKit's constant, set before any code runs.
                    unsafe {
                        let password: *const NSString = UITextContentTypePassword;
                        send_forwarded(&field, sel!(setTextContentType:), password);
                    }
                    field
                })
                .into_super(),
            Kind::Plain | Kind::Combo => slot.place(Layer::Above, |mtm, target| {
                let field = UITextField::new(mtm);
                configure(&field, target, key);
                field.setClearButtonMode(UITextFieldViewMode::WhileEditing);
                field
            }),
        };
        if kind == Kind::Combo {
            sync_items(&field, &self.items, &slot, window);
        }
        let font = self.font();
        let font_changed = !field.font().is_some_and(|held| held == font);
        if font_changed {
            field.setFont(Some(&font));
        }
        let wanted_border = border(self.borderless);
        if field.borderStyle() != wanted_border {
            field.setBorderStyle(wanted_border);
        }
        // A field beside a form row's title reads as the row's value, trailing, as Settings
        // shows a name; under the title at accessibility sizes it starts where the title does.
        let trailing = crate::platform::ios::feedback::form_row_placement()
            == Some(crate::platform::ios::form_layout::Placement::Trailing);
        let alignment = if self.borderless && trailing {
            objc2_ui_kit::NSTextAlignment::Right
        } else {
            objc2_ui_kit::NSTextAlignment::Natural
        };
        if field.textAlignment() != alignment {
            field.setTextAlignment(alignment);
        }
        sync_enabled(&field, self.enabled);
        sync_accessible_label(&field, self.accessible_label.as_ref(), "");
        let placeholder_matches = field
            .placeholder()
            .map_or(self.placeholder.is_empty(), |have| {
                nsstring_is(&have, &self.placeholder)
            });
        // A placeholder keeps the font it was set with: a new text size sets it again.
        if !placeholder_matches || font_changed {
            field.setPlaceholder(Some(&NSString::from_str(&self.placeholder)));
        }
        // `self.text` lags typing by the pending edits, and marked text is the input method's
        // until it commits: writing over either would eat what the user is typing.
        let want_text: &str = &self.text;
        let composing = field.markedTextRange().is_some();
        if pending(key) == 0
            && !composing
            && !field
                .text()
                .is_some_and(|have| nsstring_is(&have, want_text))
        {
            field.setText(Some(&NSString::from_str(want_text)));
        }

        let user = self.on_change.take();
        slot.on_change(
            ValueKind::Text,
            Some(Rc::new(move |value, window, cx| {
                add_pending(key, -1);
                if let Some(user) = &user {
                    user(value, window, cx);
                }
            })),
        );
        let host = &slot.host;
        host.on_change_channel(
            key,
            key ^ SUBMIT_CHANNEL,
            ValueKind::Text,
            self.on_submit.take(),
        );
        // Escape and editing commands come from a hardware keyboard's key commands, which hosted
        // fields do not take yet.
        let _ = (self.on_cancel.take(), self.on_command.take());

        if let Some(selected) = &self.editing {
            begin_editing(&field, want_text, selected);
        }
    }
}

hosted_element!(NativeTextField);

impl NativeTextField {
    /// In a form row a combo box is Settings' pop-up: the value in secondary text with the
    /// up and down chevrons, its items in a menu.
    fn is_choice(&self) -> bool {
        self.kind == Kind::Combo && crate::platform::ios::feedback::in_form_row()
    }

    fn choice_configuration(&self, mtm: MainThreadMarker) -> Retained<UIButtonConfiguration> {
        let configuration = UIButtonConfiguration::plainButtonConfiguration(mtm);
        configuration.setTitle(Some(&NSString::from_str(&self.text)));
        configuration.setIndicator(UIButtonConfigurationIndicator::Popup);
        configuration.setBaseForegroundColor(Some(&ui_system_color(SystemColor::SecondaryLabel)));
        crate::platform::ios::controls::menu::flush_sides(&configuration);
        configuration
    }

    fn paint_choice(&mut self, slot: Slot, window: &mut Window) {
        let button = slot.place(Layer::Above, |mtm, _| {
            let button = UIButton::buttonWithConfiguration_primaryAction(
                &self.choice_configuration(mtm),
                None,
            );
            button.setShowsMenuAsPrimaryAction(true);
            button.setChangesSelectionAsPrimaryAction(true);
            button
        });
        if let Some(placement) = crate::platform::ios::feedback::form_row_placement() {
            crate::platform::ios::controls::menu::align_in_row(&button, placement);
        }
        if super::stale(window, &slot, &button, (&self.text, &self.items)) {
            let mtm = MainThreadMarker::from(&*button);
            button.setConfiguration(Some(&self.choice_configuration(mtm)));
            let items: Vec<&str> = self.items.iter().map(SharedString::as_ref).collect();
            let choices = combo_choices(&items, &self.text);
            let mut entries: Vec<MenuEntry> = choices
                .rows
                .iter()
                .enumerate()
                .map(|(at, row)| MenuEntry::item(*row).checked(choices.checked == Some(at)))
                .collect();
            if choices.current_apart {
                entries.insert(1, MenuEntry::Separator);
            }
            let texts: Rc<[String]> = entries
                .iter()
                .map(|entry| match entry {
                    MenuEntry::Item { title, .. } => title.clone(),
                    _ => String::new(),
                })
                .collect();
            let send = slot.host.with_target(|target| target.sender(slot.key));
            let pick: Rc<dyn Fn(usize)> = Rc::new(move |index| {
                if let Some(text) = texts.get(index) {
                    send(Box::new(NativeValue::Text(text.clone())) as Box<dyn Any>);
                }
            });
            let children = menu_elements(mtm, &entries, 0, &pick);
            button.setMenu(Some(&UIMenu::menuWithChildren(&children, mtm)));
        }
        sync_enabled(&button, self.enabled);
        sync_accessible_label(&button, self.accessible_label.as_ref(), "");
        slot.on_change(ValueKind::Text, self.on_change.take());
        let _ = (
            self.on_submit.take(),
            self.on_cancel.take(),
            self.on_command.take(),
        );
    }
}

fn make(mtm: MainThreadMarker, kind: Kind) -> Retained<UITextField> {
    match kind {
        Kind::Search => UISearchTextField::new(mtm).into_super(),
        Kind::Secure => SecureField::new(mtm).into_super(),
        Kind::Plain | Kind::Combo => UITextField::new(mtm),
    }
}

define_class!(
    #[unsafe(super(UITextField, UIControl, UIView, UIResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NGSecureField"]
    struct SecureField;
);

impl SecureField {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        // SAFETY: `initWithFrame:` is UITextField's designated initializer.
        unsafe { msg_send![Self::alloc(mtm), initWithFrame: CGRect::default()] }
    }
}

fn border(borderless: bool) -> UITextBorderStyle {
    if borderless {
        UITextBorderStyle::None
    } else {
        UITextBorderStyle::RoundedRect
    }
}

/// Each edit and Return report on their own channel; Return then moves to the next field in
/// focus order, or puts the keyboard away at the last.
fn configure(field: &UITextField, target: &Target, key: u64) {
    let mtm = MainThreadMarker::from(field);
    field.setTag(key as isize);
    field.setAdjustsFontForContentSizeCategory(true);
    let changed = target.action_with(mtm, CHANGE_CHANNEL, move |_| add_pending(key, 1));
    field.addAction_forControlEvents(&changed, UIControlEvents::EditingChanged);
    let submitted = target.action_with(mtm, SUBMIT_CHANNEL, |view: &UIView| {
        match next_field(view) {
            Some(next) => {
                next.becomeFirstResponder();
            }
            None => {
                view.resignFirstResponder();
            }
        }
    });
    field.addAction_forControlEvents(&submitted, UIControlEvents::PrimaryActionTriggered);
}

/// A combo box's list: a chevron at the field's end whose menu fills the field.
fn sync_items(field: &UITextField, items: &[SharedString], slot: &Slot, window: &mut Window) {
    let mtm = MainThreadMarker::from(field);
    let button = match field
        .rightView()
        .and_then(|view| view.downcast::<UIButton>().ok())
    {
        Some(button) => button,
        None => {
            let configuration = UIButtonConfiguration::plainButtonConfiguration(mtm);
            configuration.setImage(symbol_image("chevron.down", TextStyle::Footnote).as_deref());
            let button = UIButton::buttonWithConfiguration_primaryAction(&configuration, None);
            button.setShowsMenuAsPrimaryAction(true);
            // Its own size: left unsized, the field stretches the symbol to its height.
            button.sizeToFit();
            field.setRightView(Some(&button));
            field.setRightViewMode(UITextFieldViewMode::Always);
            button
        }
    };
    if !super::stale(window, slot, &button, items) {
        return;
    }
    let entries: Vec<MenuEntry> = items
        .iter()
        .map(|item| MenuEntry::item(item.to_string()))
        .collect();
    let texts: Rc<[SharedString]> = items.into();
    let send = slot.host.with_target(|target| target.sender(slot.key));
    let weak = Weak::from_retained(&field.retain());
    let key = slot.key;
    let pick: Rc<dyn Fn(usize)> = Rc::new(move |index| {
        let Some(text) = texts.get(index) else {
            return;
        };
        if let Some(field) = weak.load() {
            field.setText(Some(&NSString::from_str(text)));
        }
        add_pending(key, 1);
        send(Box::new(NativeValue::Text(text.to_string())) as Box<dyn Any>);
    });
    let children = menu_elements(mtm, &entries, 0, &pick);
    button.setMenu(Some(&UIMenu::menuWithChildren(&children, mtm)));
}

/// Takes the keyboard once, with `selected`'s characters selected.
fn begin_editing(field: &UITextField, text: &str, selected: &std::ops::Range<usize>) {
    if field.isFirstResponder() || field.window().is_none() {
        return;
    }
    if !field.becomeFirstResponder() {
        return;
    }
    // `editing` counts chars; UIKit offsets count UTF-16 units.
    let units =
        |chars: usize| text.chars().take(chars).map(char::len_utf16).sum::<usize>() as isize;
    let start = field.beginningOfDocument();
    let from = field.positionFromPosition_offset(&start, units(selected.start));
    let to = field.positionFromPosition_offset(&start, units(selected.end));
    if let (Some(from), Some(to)) = (from, to) {
        if let Some(range) = field.textRangeFromPosition_toPosition(&from, &to) {
            field.setSelectedTextRange(Some(&range));
        }
    }
}
