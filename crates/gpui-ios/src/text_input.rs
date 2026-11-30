//! `UITextInput` for GPUI text inputs. Positions are UTF-16 offsets, like GPUI's
//! [`gpui::InputHandler`] and the macOS `NSTextInputClient` bridge.

use crate::window::WindowState;
use gpui::{
    Autocapitalize, Bounds, KeyDownEvent, Keystroke, Pixels, PlatformInput, PlatformInputHandler,
    TextInputAction, TextInputConfiguration, TextInputStateChange, point, px,
};
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::{Retained, Weak as ObjcWeak},
    runtime::ProtocolObject,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSComparisonResult, NSNotFound, NSObject, NSObjectProtocol, NSRange};
use objc2_ui_kit::{
    UIResponder, UIReturnKeyType, UITextAutocapitalizationType, UITextAutocorrectionType,
    UITextInput, UITextInputDelegate, UITextInputStringTokenizer, UITextInputTokenizer,
    UITextLayoutDirection, UITextPosition, UITextRange, UITextSpellCheckingType,
};
use std::{
    cell::{Cell, RefCell},
    ops::Range,
    rc::Rc,
};

define_class!(
    // SAFETY: UITextPosition is meant to be subclassed and this class does not implement Drop.
    #[unsafe(super(UITextPosition, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "GPUITextPosition"]
    #[ivars = usize]
    pub(crate) struct TextPosition;

    unsafe impl NSObjectProtocol for TextPosition {}
);

impl TextPosition {
    pub(crate) fn create(mtm: MainThreadMarker, offset: usize) -> Retained<UITextPosition> {
        let this = Self::alloc(mtm).set_ivars(offset);
        // SAFETY: NSObject's `init` is UITextPosition's designated initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        Retained::into_super(this)
    }
}

define_class!(
    // SAFETY: UITextRange is meant to be subclassed and this class does not implement Drop.
    #[unsafe(super(UITextRange, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "GPUITextRange"]
    #[ivars = Range<usize>]
    pub(crate) struct TextRange;

    impl TextRange {
        #[unsafe(method(isEmpty))]
        fn is_empty(&self) -> bool {
            crate::guard(|| self.ivars().is_empty())
        }

        #[unsafe(method_id(start))]
        fn start(&self) -> Retained<UITextPosition> {
            crate::guard(|| TextPosition::create(self.mtm(), self.ivars().start))
        }

        #[unsafe(method_id(end))]
        fn end(&self) -> Retained<UITextPosition> {
            crate::guard(|| TextPosition::create(self.mtm(), self.ivars().end))
        }
    }

    unsafe impl NSObjectProtocol for TextRange {}
);

impl TextRange {
    /// UIKit may name the ends in either order; the range always runs start to end.
    pub(crate) fn create(mtm: MainThreadMarker, range: Range<usize>) -> Retained<UITextRange> {
        let this = Self::alloc(mtm).set_ivars(ordered(range));
        // SAFETY: NSObject's `init` is UITextRange's designated initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        Retained::into_super(this)
    }
}

/// A position UIKit hands back. UIKit only passes positions this view created, but they are
/// checked anyway: anything else reads as no position.
pub(crate) fn offset(position: &UITextPosition) -> Option<usize> {
    position.downcast_ref::<TextPosition>().map(|p| *p.ivars())
}

pub(crate) fn range(range: &UITextRange) -> Option<Range<usize>> {
    range.downcast_ref::<TextRange>().map(|r| r.ivars().clone())
}

fn ordered(range: Range<usize>) -> Range<usize> {
    range.start.min(range.end)..range.start.max(range.end)
}

/// The selection inside new marked text, or none when UIKit passes `NSNotFound`.
fn marked_selection(selected: NSRange) -> Option<Range<usize>> {
    let start = selected.location;
    (start != NSNotFound as usize).then(|| start..start.saturating_add(selected.length))
}

#[derive(Default)]
pub(crate) struct TextInputSession {
    configuration: RefCell<TextInputConfiguration>,
    /// GPUI has a focused text input, so the view may become first responder.
    pub(crate) active: Cell<bool>,
    /// A hardware key press already went to GPUI as a KeyDown; the text UIKit inserts for it
    /// must not be sent again.
    pub(crate) in_press: Cell<bool>,
    delegate: RefCell<Option<ObjcWeak<ProtocolObject<dyn UITextInputDelegate>>>>,
    tokenizer: RefCell<Option<Retained<UITextInputStringTokenizer>>>,
}

impl TextInputSession {
    pub(crate) fn configuration(&self) -> TextInputConfiguration {
        self.configuration.borrow().clone()
    }

    pub(crate) fn set_delegate(&self, delegate: Option<&ProtocolObject<dyn UITextInputDelegate>>) {
        *self.delegate.borrow_mut() = delegate.map(ObjcWeak::new);
    }

    pub(crate) fn delegate(&self) -> Option<Retained<ProtocolObject<dyn UITextInputDelegate>>> {
        self.delegate.borrow().as_ref().and_then(ObjcWeak::load)
    }

    pub(crate) fn tokenizer(
        &self,
        view: &UIResponder,
        mtm: MainThreadMarker,
    ) -> Retained<ProtocolObject<dyn UITextInputTokenizer>> {
        if let Some(tokenizer) = self.tokenizer.borrow().clone() {
            return ProtocolObject::from_retained(tokenizer);
        }
        // Built outside the borrow: the initializer may ask the view about its text.
        // SAFETY: `view` adopts UITextInput, as the initializer requires.
        let tokenizer = unsafe {
            UITextInputStringTokenizer::initWithTextInput(
                UITextInputStringTokenizer::alloc(mtm),
                view,
            )
        };
        *self.tokenizer.borrow_mut() = Some(tokenizer.clone());
        ProtocolObject::from_retained(tokenizer)
    }
}

/// Runs `f` with GPUI's input handler, outside the window's slot so GPUI can replace it.
pub(crate) fn with_handler<R>(
    window: &WindowState,
    f: impl FnOnce(&mut PlatformInputHandler) -> R,
) -> Option<R> {
    let mut handler = window.input_handler.borrow_mut().take()?;
    let result = f(&mut handler);
    let mut slot = window.input_handler.borrow_mut();
    if slot.is_none() {
        *slot = Some(handler);
    }
    Some(result)
}

pub(crate) fn configure(window: &Rc<WindowState>, configuration: TextInputConfiguration) {
    if window.text.configuration.replace(configuration.clone()) == configuration {
        return;
    }
    let view = ObjcWeak::from_retained(&window.view);
    crate::platform::defer_on_main(move |_| {
        if let Some(view) = view.load()
            && view.isFirstResponder()
        {
            view.reloadInputViews();
        }
    });
}

/// First-responder changes run on the next main-queue turn: UIKit asks the new responder
/// about its text and posts keyboard notifications synchronously, and GPUI is mid-frame here.
fn set_first_responder(window: &Rc<WindowState>, text: bool) {
    log::debug!("first responder for text: {text}");
    let window = Rc::downgrade(window);
    crate::platform::defer_on_main(move |_| {
        let Some(window) = window.upgrade() else {
            return;
        };
        if text && window.text.active.get() {
            if !window.view.isFirstResponder() {
                window.view.becomeFirstResponder();
            }
        } else {
            if window.view.isFirstResponder() {
                window.view.resignFirstResponder();
            }
            if !window.controller.isFirstResponder() {
                window.controller.becomeFirstResponder();
            }
        }
    });
}

pub(crate) fn show_keyboard(window: &Rc<WindowState>) {
    set_first_responder(window, true);
}

pub(crate) fn hide_keyboard(window: &Rc<WindowState>) {
    set_first_responder(window, false);
}

pub(crate) fn state_changed(window: &Rc<WindowState>, change: TextInputStateChange) {
    log::debug!("text input {change:?}");
    match change {
        TextInputStateChange::FocusGained => {
            window.text.active.set(true);
            set_first_responder(window, true);
        }
        TextInputStateChange::FocusLost => {
            window.text.active.set(false);
            set_first_responder(window, false);
        }
        TextInputStateChange::SelectionChanged | TextInputStateChange::ContentChanged => {
            let text = change == TextInputStateChange::ContentChanged;
            let window = Rc::downgrade(window);
            crate::platform::defer_on_main(move |_| {
                let Some(window) = window.upgrade() else {
                    return;
                };
                let Some(delegate) = window.text.delegate() else {
                    return;
                };
                let input: &ProtocolObject<dyn UITextInput> =
                    ProtocolObject::from_ref(&*window.view);
                if text {
                    delegate.textWillChange(Some(input));
                    delegate.textDidChange(Some(input));
                } else {
                    delegate.selectionWillChange(Some(input));
                    delegate.selectionDidChange(Some(input));
                }
            });
        }
    }
}

fn length(window: &WindowState) -> usize {
    with_handler(window, |handler| handler.text_length_utf16())
        .flatten()
        .unwrap_or(0)
}

pub(crate) fn has_text(window: &WindowState) -> bool {
    length(window) > 0
}

fn synthesize_key(window: &Rc<WindowState>, key: &str, key_char: Option<&str>) -> bool {
    if window.text.in_press.get() {
        return false;
    }
    let handled = !window.propagates(PlatformInput::KeyDown(KeyDownEvent {
        keystroke: Keystroke {
            modifiers: Default::default(),
            key: key.to_string(),
            key_char: key_char.map(str::to_string),
        },
        is_held: false,
        prefer_character_input: false,
    }));

    if handled {
        window.input_frame();
    }
    handled
}

/// Text from the software keyboard, dictation, or a hardware key UIKit typed for us. Return
/// and tab first go to GPUI as keys so bindings such as "confirm" fire.
pub(crate) fn insert_text(window: &Rc<WindowState>, text: &str) {
    let key = match text {
        "\n" => Some("enter"),
        "\t" => Some("tab"),
        _ => None,
    };
    if let Some(key) = key
        && synthesize_key(window, key, Some(text))
    {
        return;
    }
    with_handler(window, |handler| handler.replace_text_in_range(None, text));
    window.input_frame();
}

pub(crate) fn delete_backward(window: &Rc<WindowState>) {
    if synthesize_key(window, "backspace", None) {
        return;
    }
    with_handler(window, |handler| {
        let Some(selection) = handler.selected_text_range(false) else {
            return;
        };
        let range = selection.range;
        let range = if range.is_empty() {
            let start = range.start.saturating_sub(2);
            let before = handler
                .text_for_range(start..range.start, &mut None)
                .unwrap_or_default();
            let width = before.chars().last().map_or(0, char::len_utf16);
            range.start.saturating_sub(width)..range.start
        } else {
            range
        };
        if !range.is_empty() {
            handler.replace_text_in_range(Some(range), "");
        }
    });
    window.input_frame();
}

pub(crate) fn set_marked_text(window: &Rc<WindowState>, text: &str, selected: NSRange) {
    let selected = marked_selection(selected);
    with_handler(window, |handler| {
        handler.replace_and_mark_text_in_range(None, text, selected);
    });

    window.input_frame();
}

pub(crate) fn unmark_text(window: &Rc<WindowState>) {
    with_handler(window, PlatformInputHandler::unmark_text);
    window.input_frame();
}

pub(crate) fn selected_range(window: &WindowState) -> Option<Range<usize>> {
    with_handler(window, |handler| handler.selected_text_range(false))
        .flatten()
        .map(|selection| selection.range)
}

pub(crate) fn set_selected_range(window: &Rc<WindowState>, range: Range<usize>) {
    with_handler(window, |handler| handler.set_selected_text_range(range));
    window.input_frame();
}

pub(crate) fn marked_range(window: &WindowState) -> Option<Range<usize>> {
    with_handler(window, PlatformInputHandler::marked_text_range).flatten()
}

pub(crate) fn text_in_range(window: &WindowState, range: Range<usize>) -> Option<String> {
    with_handler(window, |handler| handler.text_for_range(range, &mut None)).flatten()
}

pub(crate) fn replace_range(window: &Rc<WindowState>, range: Range<usize>, text: &str) {
    with_handler(window, |handler| {
        handler.replace_text_in_range(Some(range), text)
    });
    window.input_frame();
}

pub(crate) fn end_of_document(window: &WindowState) -> usize {
    length(window)
}

pub(crate) fn position_from(window: &WindowState, from: usize, delta: isize) -> Option<usize> {
    let target = from.checked_add_signed(delta)?;
    (target <= length(window)).then_some(target)
}

pub(crate) fn position_in_direction(
    window: &WindowState,
    from: usize,
    direction: UITextLayoutDirection,
    offset: isize,
) -> Option<usize> {
    match direction {
        UITextLayoutDirection::Right => position_from(window, from, offset),
        UITextLayoutDirection::Left => position_from(window, from, offset.checked_neg()?),
        // Lines are GPUI's layout; up and down arrows reach GPUI as keys instead.
        _ => None,
    }
}

pub(crate) fn compare(a: usize, b: usize) -> NSComparisonResult {
    match a.cmp(&b) {
        std::cmp::Ordering::Less => NSComparisonResult::Ascending,
        std::cmp::Ordering::Equal => NSComparisonResult::Same,
        std::cmp::Ordering::Greater => NSComparisonResult::Descending,
    }
}

fn to_rect(bounds: Bounds<Pixels>) -> CGRect {
    CGRect::new(
        CGPoint::new(
            bounds.origin.x.as_f32() as f64,
            bounds.origin.y.as_f32() as f64,
        ),
        CGSize::new(
            bounds.size.width.as_f32() as f64,
            bounds.size.height.as_f32() as f64,
        ),
    )
}

pub(crate) fn first_rect(window: &WindowState, range: Range<usize>) -> CGRect {
    with_handler(window, |handler| handler.bounds_for_range(range))
        .flatten()
        .map(to_rect)
        .unwrap_or_default()
}

pub(crate) fn caret_rect(window: &WindowState, at: usize) -> CGRect {
    let mut rect = first_rect(window, at..at);
    rect.size.width = 2.0;
    rect
}

pub(crate) fn closest_position(window: &WindowState, at: CGPoint) -> Option<usize> {
    let at = point(px(at.x as f32), px(at.y as f32));
    with_handler(window, |handler| handler.character_index_for_point(at)).flatten()
}

pub(crate) fn autocorrection(configuration: &TextInputConfiguration) -> UITextAutocorrectionType {
    if configuration.autocorrect {
        UITextAutocorrectionType::Yes
    } else {
        UITextAutocorrectionType::No
    }
}

pub(crate) fn spell_checking(configuration: &TextInputConfiguration) -> UITextSpellCheckingType {
    if configuration.suggestions {
        UITextSpellCheckingType::Yes
    } else {
        UITextSpellCheckingType::No
    }
}

pub(crate) fn autocapitalization(
    configuration: &TextInputConfiguration,
) -> UITextAutocapitalizationType {
    match configuration.autocapitalize {
        Autocapitalize::None => UITextAutocapitalizationType::None,
        Autocapitalize::Words => UITextAutocapitalizationType::Words,
        Autocapitalize::Sentences => UITextAutocapitalizationType::Sentences,
        Autocapitalize::Characters => UITextAutocapitalizationType::AllCharacters,
    }
}

pub(crate) fn return_key(configuration: &TextInputConfiguration) -> UIReturnKeyType {
    match configuration.input_action {
        TextInputAction::Unspecified | TextInputAction::Enter => UIReturnKeyType::Default,
        TextInputAction::Done => UIReturnKeyType::Done,
        TextInputAction::Go => UIReturnKeyType::Go,
        TextInputAction::Next => UIReturnKeyType::Next,
        TextInputAction::Previous => UIReturnKeyType::Default,
        TextInputAction::Search => UIReturnKeyType::Search,
        TextInputAction::Send => UIReturnKeyType::Send,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_range_named_end_first_runs_start_to_end() {
        assert_eq!(ordered(Range { start: 7, end: 3 }), 3..7);
    }

    #[test]
    fn an_ordered_range_is_unchanged() {
        assert_eq!(ordered(2..5), 2..5);
    }

    #[test]
    fn marked_text_without_a_selection_passes_none() {
        assert_eq!(marked_selection(NSRange::new(NSNotFound as usize, 0)), None);
    }

    #[test]
    fn marked_text_selection_is_a_utf16_range() {
        assert_eq!(marked_selection(NSRange::new(2, 3)), Some(2..5));
    }
}
