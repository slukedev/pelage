use std::any::Any;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{App, SharedString, Style, Window, px, relative};
use objc2::rc::{Retained, Weak};
use objc2::{MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_core_foundation::CGRect;
use objc2_foundation::{MainThreadMarker, NSObject, NSSet, NSString};
use objc2_ui_kit::{
    NSObjectUIAccessibility, UIButton, UIButtonConfiguration, UIButtonConfigurationIndicator,
    UIContentSizeCategoryAdjusting, UIControl, UIControlEvents, UIKeyboardHIDUsage, UIMenu,
    UIPress, UIPressesEvent, UIResponder, UIReturnKeyType, UISearchTextField, UITextBorderStyle,
    UITextContentTypePassword, UITextField, UITextFieldViewMode, UITextInput, UITextInputTraits,
    UIView,
};

use crate::controls::text_field::*;
use crate::core::element::NativeElement;
use crate::core::menu::MenuEntry;
use crate::core::theme::SystemColor;
use crate::core::value::{FontDesign, hash_of};
use crate::platform::ios::controls::menu::menu_elements;
use crate::platform::ios::controls::{
    nsstring_is, symbol_image, sync_accessible_label, sync_enabled, with_width,
};
use crate::platform::ios::host::{
    Layer, NativeHost, NativeValue, Slot, Target, ValueKind, hosted_element, next_field,
};
use crate::platform::ios::plan::{TextStyle, min_touch_height};
use crate::platform::ios::system::tokens::{ui_font, ui_system_color};
use crate::platform::ios::uikit::{fitting_size_keyed, guard, send_forwarded};

const CHANGE_CHANNEL: u64 = 0;

const SUBMIT_CHANNEL: u64 = 0x9e37_79b9_7f4a_7c15;

const BEGAN_CHANNEL: u64 = 0x6265_6761_6e65_6469;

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
        let font = ui_font(
            self.style(),
            self.font_size.map(px),
            self.weight,
            self.tabular,
        );
        if self.design != FontDesign::Rounded {
            return font;
        }
        // SAFETY: UIKit's constant design name, set before any code runs, and a plain property
        // read on the main thread.
        let (rounded, descriptor) = unsafe {
            (
                objc2_ui_kit::UIFontDescriptorSystemDesignRounded,
                font.fontDescriptor(),
            )
        };
        descriptor
            .fontDescriptorWithDesign(rounded)
            .map(|descriptor| objc2_ui_kit::UIFont::fontWithDescriptor_size(&descriptor, 0.))
            .unwrap_or(font)
    }

    /// In a form row a combo box is the row's value, as any field there is: no border, trailing.
    fn drawn_borderless(&self) -> bool {
        self.borderless || self.kind == Kind::Combo && crate::platform::ios::feedback::in_form_row()
    }

    /// Bordered fields keep UIKit's own height; a borderless one is a row's whole touch area.
    fn min_height(&self) -> f32 {
        if self.drawn_borderless() {
            min_touch_height(self.control_size)
        } else {
            0.
        }
    }
}

impl NativeElement for NativeTextField {
    type Host = NativeHost;

    fn layout(&self, _: &mut Window, _: &mut App) -> Style {
        let inputs = (
            self.kind.class(),
            self.control_size,
            self.font_size.map(f32::to_bits),
            self.drawn_borderless(),
            self.weight.map(|weight| weight.0.to_bits()),
            self.design,
            self.tabular,
        );
        let fitting = fitting_size_keyed(self.kind.class(), hash_of(inputs), |mtm| {
            let field = make(mtm, self.kind);
            field.setFont(Some(&self.font()));
            field.setBorderStyle(border(self.drawn_borderless()));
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
            Kind::Plain | Kind::Combo => slot
                .place(Layer::Above, |mtm, target| {
                    let field = Field::new(mtm);
                    configure(&field, target, key);
                    field.setClearButtonMode(UITextFieldViewMode::WhileEditing);
                    field
                })
                .into_super(),
        };
        if kind == Kind::Combo {
            sync_items(&field, &self.items, &self.text, &slot, window);
        }
        let font = self.font();
        let font_changed = !field.font().is_some_and(|held| held == font);
        if font_changed {
            field.setFont(Some(&font));
        }
        let wanted_border = border(self.drawn_borderless());
        if field.borderStyle() != wanted_border {
            field.setBorderStyle(wanted_border);
        }
        // A field beside a form row's title reads as the row's value, trailing, as Settings
        // shows a name; under the title at accessibility sizes it starts where the title does.
        let trailing = crate::platform::ios::feedback::form_row_placement()
            == Some(crate::platform::ios::form_layout::Placement::Trailing);
        let alignment = if self.drawn_borderless() && trailing {
            objc2_ui_kit::NSTextAlignment::Right
        } else {
            self.align.into()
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

fn make(mtm: MainThreadMarker, kind: Kind) -> Retained<UITextField> {
    match kind {
        Kind::Search => UISearchTextField::new(mtm).into_super(),
        Kind::Secure => SecureField::new(mtm).into_super(),
        Kind::Plain | Kind::Combo => Field::new(mtm).into_super(),
    }
}

/// Escape on a hardware keyboard ends editing, as it does in UIKit's own forms.
fn escape_ends_editing(field: &UITextField, presses: &NSSet<UIPress>) -> bool {
    let mtm = MainThreadMarker::from(field);
    let escape = presses.iter().any(|press| {
        press
            .key(mtm)
            .is_some_and(|key| key.keyCode() == UIKeyboardHIDUsage::KeyboardEscape)
    });
    if escape && field.isFirstResponder() {
        field.resignFirstResponder();
    }
    escape
}

define_class!(
    #[unsafe(super(UITextField, UIControl, UIView, UIResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NGField"]
    struct Field;

    impl Field {
        #[unsafe(method(pressesBegan:withEvent:))]
        fn presses_began(&self, presses: &NSSet<UIPress>, event: Option<&UIPressesEvent>) {
            if !guard(|| escape_ends_editing(self, presses)) {
                // SAFETY: the superclass implementation of the overridden method.
                let _: () = unsafe { msg_send![super(self), pressesBegan: presses, withEvent: event] };
            }
        }
    }
);

impl Field {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        // SAFETY: `initWithFrame:` is UITextField's designated initializer.
        unsafe { msg_send![Self::alloc(mtm), initWithFrame: CGRect::default()] }
    }
}

define_class!(
    #[unsafe(super(UITextField, UIControl, UIView, UIResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NGSecureField"]
    struct SecureField;

    impl SecureField {
        #[unsafe(method(pressesBegan:withEvent:))]
        fn presses_began(&self, presses: &NSSet<UIPress>, event: Option<&UIPressesEvent>) {
            if !guard(|| escape_ends_editing(self, presses)) {
                // SAFETY: the superclass implementation of the overridden method.
                let _: () = unsafe { msg_send![super(self), pressesBegan: presses, withEvent: event] };
            }
        }
    }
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
        // A field that has gone from the screen cannot take the keyboard: Return then ends
        // editing, as it does at the last field.
        let moved = next_field(view)
            .filter(|next| next.window().is_some() && !next.isHidden())
            .is_some_and(|next| next.becomeFirstResponder());
        if !moved {
            view.resignFirstResponder();
        }
    });
    field.addAction_forControlEvents(&submitted, UIControlEvents::PrimaryActionTriggered);
    let began = target.action_with(mtm, BEGAN_CHANNEL, |view: &UIView| {
        crate::platform::ios::uikit::reveal(view);
    });
    field.addAction_forControlEvents(&began, UIControlEvents::EditingDidBegin);
}

/// A combo box's list: a chevron after the field whose menu fills it, checking the item it
/// holds. In a form row it is the pop-up indicator a menu value wears, as iOS pairs a typed
/// value with a menu.
fn sync_items(
    field: &UITextField,
    items: &[SharedString],
    text: &str,
    slot: &Slot,
    window: &mut Window,
) {
    let mtm = MainThreadMarker::from(field);
    let button = match field
        .rightView()
        .and_then(|view| view.downcast::<UIButton>().ok())
    {
        Some(button) => button,
        None => {
            let in_row = crate::platform::ios::feedback::in_form_row();
            let configuration = UIButtonConfiguration::plainButtonConfiguration(mtm);
            if in_row {
                configuration.setIndicator(UIButtonConfigurationIndicator::Popup);
                configuration
                    .setBaseForegroundColor(Some(&ui_system_color(SystemColor::SecondaryLabel)));
                let mut insets = configuration.contentInsets();
                insets.leading = 4.;
                insets.trailing = 0.;
                configuration.setContentInsets(insets);
            } else {
                configuration
                    .setImage(symbol_image("chevron.down", TextStyle::Footnote).as_deref());
            }
            let button = UIButton::buttonWithConfiguration_primaryAction(&configuration, None);
            button.setShowsMenuAsPrimaryAction(true);
            let view: &UIView = &button;
            view.setAccessibilityLabel(Some(&NSString::from_str("Choices")), mtm);
            // Its own size: left unsized, the field stretches the symbol to its height.
            button.sizeToFit();
            field.setRightView(Some(&button));
            field.setRightViewMode(UITextFieldViewMode::Always);
            button
        }
    };
    if !super::stale(window, slot, &button, (items, text)) {
        return;
    }
    let entries: Vec<MenuEntry> = items
        .iter()
        .map(|item| MenuEntry::item(item.to_string()).checked(item.as_ref() == text))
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
