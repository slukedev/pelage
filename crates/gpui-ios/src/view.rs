use crate::{events, guard, text_input as text, window::WindowState};
use gpui::TouchPhase;
use objc2::{
    ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{AnyClass, AnyObject, ProtocolObject},
};
use objc2_core_foundation::{CGPoint, CGRect};
use objc2_foundation::{
    NSArray, NSComparisonResult, NSDictionary, NSInteger, NSObject, NSObjectProtocol, NSRange,
    NSSet, NSString,
};
use objc2_quartz_core::CAMetalLayer;
use objc2_ui_kit::{
    NSWritingDirection, UIEvent, UIKeyInput, UIKeyboardType, UIPress, UIPressesEvent, UIResponder,
    UIReturnKeyType, UITextAutocapitalizationType, UITextAutocorrectionType, UITextInput,
    UITextInputDelegate, UITextInputTokenizer, UITextInputTraits, UITextLayoutDirection,
    UITextPosition, UITextRange, UITextSelectionRect, UITextSmartDashesType,
    UITextSmartInsertDeleteType, UITextSmartQuotesType, UITextSpellCheckingType,
    UITextStorageDirection, UITouch, UIView, UIViewController,
};
use std::{
    cell::RefCell,
    rc::{Rc, Weak},
};

#[derive(Default)]
pub(crate) struct WindowRef(RefCell<Weak<WindowState>>);

impl WindowRef {
    fn new(window: Weak<WindowState>) -> Self {
        Self(RefCell::new(window))
    }

    pub(crate) fn get(&self) -> Option<Rc<WindowState>> {
        self.0.borrow().upgrade()
    }

    pub(crate) fn clear(&self) {
        *self.0.borrow_mut() = Weak::new();
    }
}

define_class!(
    /// The GPUI window's root view. Its backing layer is the CAMetalLayer GPUI draws into, and
    /// it hosts UIKit subviews: UIKit's own hit testing sends a touch on a hosted view to that
    /// view, so only touches on GPUI content arrive here.
    // SAFETY: UIView supports subclassing; this class does not implement Drop.
    #[unsafe(super(UIView, UIResponder, objc2_foundation::NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "GPUIView"]
    #[ivars = WindowRef]
    pub(crate) struct GPUIView;

    impl GPUIView {
        #[unsafe(method(layerClass))]
        fn layer_class() -> &'static AnyClass {
            CAMetalLayer::class()
        }

        #[unsafe(method(layoutSubviews))]
        fn layout_subviews(&self) {
            // SAFETY: calling the superclass implementation of the overridden method.
            let _: () = unsafe { msg_send![super(self), layoutSubviews] };
            guard(|| {
                if let Some(window) = self.state() {
                    let accessibility = window.accessibility.borrow().clone();
                    if let Some(accessibility) = accessibility {
                        accessibility.invalidate_root();
                    }
                    let resized = window.update_geometry();
                    window.keyboard_layout_changed();
                    if resized {
                        window.layout_frame();
                    }
                }
            });
        }

        #[unsafe(method(safeAreaInsetsDidChange))]
        fn safe_area_insets_did_change(&self) {
            // SAFETY: calling the superclass implementation of the overridden method.
            let _: () = unsafe { msg_send![super(self), safeAreaInsetsDidChange] };
            guard(|| {
                if let Some(window) = self.state() {
                    window.update_safe_area();
                }
            });
        }

        #[unsafe(method(didMoveToWindow))]
        fn did_move_to_window(&self) {
            // SAFETY: calling the superclass implementation of the overridden method.
            let _: () = unsafe { msg_send![super(self), didMoveToWindow] };
            guard(|| {
                if let Some(window) = self.state() {
                    window.update_geometry();
                    window.update_safe_area();
                    window.presented_moved(self.window().is_some());
                }
            });
        }

        #[unsafe(method(canBecomeFirstResponder))]
        fn can_become_first_responder(&self) -> bool {
            guard(|| self.state().is_some_and(|window| window.text.active.get()))
        }

        /// A container for VoiceOver, never an element itself.
        #[unsafe(method(isAccessibilityElement))]
        fn is_accessibility_element(&self) -> bool {
            false
        }

        /// GPUI's nodes and the hosted UIKit views, in reading order. Asking activates GPUI's
        /// accessibility tree.
        #[unsafe(method_id(accessibilityElements))]
        fn accessibility_elements(&self) -> Option<Retained<NSArray<NSObject>>> {
            let accessibility = guard(|| {
                self.state()
                    .and_then(|window| window.accessibility.borrow().clone())
            });
            match accessibility {
                Some(accessibility) => Some(guard(|| accessibility.root_elements(self))),
                // SAFETY: calling the superclass implementation of the overridden getter.
                None => unsafe { msg_send![super(self), accessibilityElements] },
            }
        }

        /// The two-finger scrub: GPUI gets Escape, which dismisses what it shows.
        #[unsafe(method(accessibilityPerformEscape))]
        fn accessibility_perform_escape(&self) -> bool {
            guard(|| self.state().is_some_and(|window| events::escape(&window)))
        }

        #[unsafe(method(touchesBegan:withEvent:))]
        fn touches_began(&self, touches: &NSSet<UITouch>, event: Option<&UIEvent>) {
            self.touches(touches, event, TouchPhase::Started);
        }

        #[unsafe(method(touchesMoved:withEvent:))]
        fn touches_moved(&self, touches: &NSSet<UITouch>, event: Option<&UIEvent>) {
            self.touches(touches, event, TouchPhase::Moved);
        }

        #[unsafe(method(touchesEnded:withEvent:))]
        fn touches_ended(&self, touches: &NSSet<UITouch>, event: Option<&UIEvent>) {
            self.touches(touches, event, TouchPhase::Ended);
        }

        #[unsafe(method(touchesCancelled:withEvent:))]
        fn touches_cancelled(&self, touches: &NSSet<UITouch>, event: Option<&UIEvent>) {
            self.touches(touches, event, TouchPhase::Cancelled);
        }

        #[unsafe(method(pressesBegan:withEvent:))]
        fn presses_began(&self, presses: &NSSet<UIPress>, event: Option<&UIPressesEvent>) {
            if !guard(|| self.presses(presses, true)) {
                self.forward_presses(presses, event, true);
            }
        }

        #[unsafe(method(pressesEnded:withEvent:))]
        fn presses_ended(&self, presses: &NSSet<UIPress>, event: Option<&UIPressesEvent>) {
            if !guard(|| self.presses(presses, false)) {
                self.forward_presses(presses, event, false);
            }
        }

        #[unsafe(method(pressesCancelled:withEvent:))]
        fn presses_cancelled(&self, presses: &NSSet<UIPress>, event: Option<&UIPressesEvent>) {
            guard(|| self.presses(presses, false));
            // SAFETY: calling the superclass implementation of the overridden method.
            let _: () = unsafe { msg_send![super(self), pressesCancelled: presses, withEvent: event] };
        }
    }

    unsafe impl NSObjectProtocol for GPUIView {}

    unsafe impl UITextInputTraits for GPUIView {
        #[unsafe(method(autocorrectionType))]
        fn autocorrection_type(&self) -> UITextAutocorrectionType {
            text::autocorrection(&self.configuration())
        }

        #[unsafe(method(autocapitalizationType))]
        fn autocapitalization_type(&self) -> UITextAutocapitalizationType {
            text::autocapitalization(&self.configuration())
        }

        #[unsafe(method(spellCheckingType))]
        fn spell_checking_type(&self) -> UITextSpellCheckingType {
            text::spell_checking(&self.configuration())
        }

        #[unsafe(method(smartQuotesType))]
        fn smart_quotes_type(&self) -> UITextSmartQuotesType {
            if self.configuration().autocorrect {
                UITextSmartQuotesType::Default
            } else {
                UITextSmartQuotesType::No
            }
        }

        #[unsafe(method(smartDashesType))]
        fn smart_dashes_type(&self) -> UITextSmartDashesType {
            if self.configuration().autocorrect {
                UITextSmartDashesType::Default
            } else {
                UITextSmartDashesType::No
            }
        }

        #[unsafe(method(smartInsertDeleteType))]
        fn smart_insert_delete_type(&self) -> UITextSmartInsertDeleteType {
            UITextSmartInsertDeleteType::No
        }

        #[unsafe(method(keyboardType))]
        fn keyboard_type(&self) -> UIKeyboardType {
            UIKeyboardType::Default
        }

        #[unsafe(method(returnKeyType))]
        fn return_key_type(&self) -> UIReturnKeyType {
            text::return_key(&self.configuration())
        }
    }

    unsafe impl UIKeyInput for GPUIView {
        #[unsafe(method(hasText))]
        fn has_text(&self) -> bool {
            guard(|| self.state().is_some_and(|window| text::has_text(&window)))
        }

        #[unsafe(method(insertText:))]
        fn insert_text(&self, string: &NSString) {
            let string = string.to_string();
            guard(|| {
                if let Some(window) = self.state() {
                    text::insert_text(&window, &string);
                }
            });
        }

        #[unsafe(method(deleteBackward))]
        fn delete_backward(&self) {
            guard(|| {
                if let Some(window) = self.state() {
                    text::delete_backward(&window);
                }
            });
        }
    }

    unsafe impl UITextInput for GPUIView {
        #[unsafe(method_id(textInRange:))]
        fn text_in_range(&self, range: &UITextRange) -> Option<Retained<NSString>> {
            guard(|| {
                let window = self.state()?;
                let range = text::range(range)?;
                text::text_in_range(&window, range).map(|text| NSString::from_str(&text))
            })
        }

        #[unsafe(method(replaceRange:withText:))]
        fn replace_range(&self, range: &UITextRange, string: &NSString) {
            let string = string.to_string();
            guard(|| {
                if let (Some(window), Some(range)) = (self.state(), text::range(range)) {
                    text::replace_range(&window, range, &string);
                }
            });
        }

        #[unsafe(method_id(selectedTextRange))]
        fn selected_text_range(&self) -> Option<Retained<UITextRange>> {
            guard(|| {
                let range = text::selected_range(&*self.state()?)?;
                Some(text::TextRange::create(self.mtm(), range))
            })
        }

        #[unsafe(method(setSelectedTextRange:))]
        fn set_selected_text_range(&self, range: Option<&UITextRange>) {
            guard(|| {
                if let (Some(window), Some(range)) = (self.state(), range.and_then(text::range)) {
                    text::set_selected_range(&window, range);
                }
            });
        }

        #[unsafe(method_id(markedTextRange))]
        fn marked_text_range(&self) -> Option<Retained<UITextRange>> {
            guard(|| {
                let range = text::marked_range(&*self.state()?)?;
                Some(text::TextRange::create(self.mtm(), range))
            })
        }

        #[unsafe(method_id(markedTextStyle))]
        fn marked_text_style(&self) -> Option<Retained<NSDictionary<NSString, AnyObject>>> {
            None
        }

        #[unsafe(method(setMarkedTextStyle:))]
        fn set_marked_text_style(&self, _style: Option<&NSDictionary<NSString, AnyObject>>) {}

        #[unsafe(method(setMarkedText:selectedRange:))]
        fn set_marked_text(&self, marked: Option<&NSString>, selected: NSRange) {
            let marked = marked.map(|marked| marked.to_string()).unwrap_or_default();
            guard(|| {
                if let Some(window) = self.state() {
                    text::set_marked_text(&window, &marked, selected);
                }
            });
        }

        #[unsafe(method(unmarkText))]
        fn unmark_text(&self) {
            guard(|| {
                if let Some(window) = self.state() {
                    text::unmark_text(&window);
                }
            });
        }

        #[unsafe(method_id(beginningOfDocument))]
        fn beginning_of_document(&self) -> Retained<UITextPosition> {
            guard(|| text::TextPosition::create(self.mtm(), 0))
        }

        #[unsafe(method_id(endOfDocument))]
        fn end_of_document(&self) -> Retained<UITextPosition> {
            guard(|| {
                let end = self.state().map_or(0, |window| text::end_of_document(&window));
                text::TextPosition::create(self.mtm(), end)
            })
        }

        #[unsafe(method_id(textRangeFromPosition:toPosition:))]
        fn text_range_from(
            &self,
            from: &UITextPosition,
            to: &UITextPosition,
        ) -> Option<Retained<UITextRange>> {
            guard(|| {
                let (from, to) = (text::offset(from)?, text::offset(to)?);
                Some(text::TextRange::create(self.mtm(), from..to))
            })
        }

        #[unsafe(method_id(positionFromPosition:offset:))]
        fn position_from(
            &self,
            position: &UITextPosition,
            offset: NSInteger,
        ) -> Option<Retained<UITextPosition>> {
            guard(|| {
                let target = text::position_from(&*self.state()?, text::offset(position)?, offset)?;
                Some(text::TextPosition::create(self.mtm(), target))
            })
        }

        #[unsafe(method_id(positionFromPosition:inDirection:offset:))]
        fn position_in_direction(
            &self,
            position: &UITextPosition,
            direction: UITextLayoutDirection,
            offset: NSInteger,
        ) -> Option<Retained<UITextPosition>> {
            guard(|| {
                let from = text::offset(position)?;
                let target = text::position_in_direction(&*self.state()?, from, direction, offset)?;
                Some(text::TextPosition::create(self.mtm(), target))
            })
        }

        #[unsafe(method(comparePosition:toPosition:))]
        fn compare_position(&self, a: &UITextPosition, b: &UITextPosition) -> NSComparisonResult {
            guard(|| text::compare(text::offset(a).unwrap_or(0), text::offset(b).unwrap_or(0)))
        }

        #[unsafe(method(offsetFromPosition:toPosition:))]
        fn offset_from(&self, from: &UITextPosition, to: &UITextPosition) -> NSInteger {
            guard(|| {
                let from = text::offset(from).unwrap_or(0) as NSInteger;
                let to = text::offset(to).unwrap_or(0) as NSInteger;
                to.saturating_sub(from)
            })
        }

        #[unsafe(method_id(inputDelegate))]
        fn input_delegate(&self) -> Option<Retained<ProtocolObject<dyn UITextInputDelegate>>> {
            guard(|| self.state().and_then(|window| window.text.delegate()))
        }

        #[unsafe(method(setInputDelegate:))]
        fn set_input_delegate(&self, delegate: Option<&ProtocolObject<dyn UITextInputDelegate>>) {
            guard(|| {
                if let Some(window) = self.state() {
                    window.text.set_delegate(delegate);
                }
            });
        }

        #[unsafe(method_id(tokenizer))]
        fn tokenizer(&self) -> Retained<ProtocolObject<dyn UITextInputTokenizer>> {
            guard(|| {
                let responder: &UIResponder = self;
                match self.state() {
                    Some(window) => window.text.tokenizer(responder, self.mtm()),
                    None => text::TextInputSession::default().tokenizer(responder, self.mtm()),
                }
            })
        }

        #[unsafe(method_id(positionWithinRange:farthestInDirection:))]
        fn position_within_range(
            &self,
            range: &UITextRange,
            direction: UITextLayoutDirection,
        ) -> Option<Retained<UITextPosition>> {
            guard(|| {
                let range = text::range(range)?;
                let at = match direction {
                    UITextLayoutDirection::Left | UITextLayoutDirection::Up => range.start,
                    _ => range.end,
                };
                Some(text::TextPosition::create(self.mtm(), at))
            })
        }

        #[unsafe(method_id(characterRangeByExtendingPosition:inDirection:))]
        fn character_range_by_extending(
            &self,
            position: &UITextPosition,
            direction: UITextLayoutDirection,
        ) -> Option<Retained<UITextRange>> {
            guard(|| {
                let at = text::offset(position)?;
                let end = self.state().map_or(at, |window| text::end_of_document(&window));
                let range = match direction {
                    UITextLayoutDirection::Left | UITextLayoutDirection::Up => {
                        at.saturating_sub(1)..at
                    }
                    _ => at..(at + 1).min(end.max(at)),
                };
                Some(text::TextRange::create(self.mtm(), range))
            })
        }

        #[unsafe(method(baseWritingDirectionForPosition:inDirection:))]
        fn base_writing_direction(
            &self,
            _position: &UITextPosition,
            _direction: UITextStorageDirection,
        ) -> NSWritingDirection {
            NSWritingDirection::Natural
        }

        #[unsafe(method(setBaseWritingDirection:forRange:))]
        fn set_base_writing_direction(&self, _direction: NSWritingDirection, _range: &UITextRange) {}

        #[unsafe(method(firstRectForRange:))]
        fn first_rect_for_range(&self, range: &UITextRange) -> CGRect {
            guard(|| match (self.state(), text::range(range)) {
                (Some(window), Some(range)) => text::first_rect(&window, range),
                _ => CGRect::default(),
            })
        }

        #[unsafe(method(caretRectForPosition:))]
        fn caret_rect_for_position(&self, position: &UITextPosition) -> CGRect {
            guard(|| match (self.state(), text::offset(position)) {
                (Some(window), Some(at)) => text::caret_rect(&window, at),
                _ => CGRect::default(),
            })
        }

        #[unsafe(method_id(selectionRectsForRange:))]
        fn selection_rects_for_range(
            &self,
            _range: &UITextRange,
        ) -> Retained<NSArray<UITextSelectionRect>> {
            guard(NSArray::new)
        }

        #[unsafe(method_id(closestPositionToPoint:))]
        fn closest_position_to_point(&self, at: CGPoint) -> Option<Retained<UITextPosition>> {
            guard(|| {
                let index = text::closest_position(&*self.state()?, at)?;
                Some(text::TextPosition::create(self.mtm(), index))
            })
        }

        #[unsafe(method_id(closestPositionToPoint:withinRange:))]
        fn closest_position_within_range(
            &self,
            at: CGPoint,
            range: &UITextRange,
        ) -> Option<Retained<UITextPosition>> {
            guard(|| {
                let range = text::range(range)?;
                let index = text::closest_position(&*self.state()?, at)?;
                let index = index.clamp(range.start, range.end);
                Some(text::TextPosition::create(self.mtm(), index))
            })
        }

        #[unsafe(method_id(characterRangeAtPoint:))]
        fn character_range_at_point(&self, at: CGPoint) -> Option<Retained<UITextRange>> {
            guard(|| {
                let window = self.state()?;
                let index = text::closest_position(&window, at)?;
                let end = (index + 1).min(text::end_of_document(&window).max(index));
                Some(text::TextRange::create(self.mtm(), index..end))
            })
        }
    }
);

impl GPUIView {
    pub(crate) fn new(
        mtm: MainThreadMarker,
        window: Weak<WindowState>,
        frame: CGRect,
    ) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(WindowRef::new(window));
        // SAFETY: `initWithFrame:` is UIView's designated initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
        this.setMultipleTouchEnabled(true);
        this.setOpaque(true);
        this
    }

    pub(crate) fn state(&self) -> Option<Rc<WindowState>> {
        self.ivars().get()
    }

    fn configuration(&self) -> gpui::TextInputConfiguration {
        guard(|| {
            self.state()
                .map(|window| window.text.configuration())
                .unwrap_or_default()
        })
    }

    fn touches(&self, touches: &NSSet<UITouch>, event: Option<&UIEvent>, phase: TouchPhase) {
        guard(|| {
            if let Some(window) = self.state() {
                events::handle_touches(&window, self, touches, event, phase);
            }
        });
    }

    /// While this view is first responder, a key GPUI leaves unhandled goes on to UIKit's text
    /// system, which types it through `insertText:` and friends without a second KeyDown.
    fn presses(&self, presses: &NSSet<UIPress>, down: bool) -> bool {
        let Some(window) = self.state() else {
            return false;
        };
        events::handle_presses(&window, presses, down, self.mtm())
    }

    fn forward_presses(
        &self,
        presses: &NSSet<UIPress>,
        event: Option<&UIPressesEvent>,
        down: bool,
    ) {
        let window = self.state();
        if let Some(window) = &window {
            window.text.in_press.set(true);
        }
        // SAFETY: calling the superclass implementation of the overridden method.
        unsafe {
            if down {
                let _: () = msg_send![super(self), pressesBegan: presses, withEvent: event];
            } else {
                let _: () = msg_send![super(self), pressesEnded: presses, withEvent: event];
            }
        }
        if let Some(window) = &window {
            window.text.in_press.set(false);
        }
    }
}

define_class!(
    /// Hosts the GPUIView as the scene's root and takes hardware keys while no GPUI text input
    /// is focused (the view becomes first responder only for text, which shows the keyboard).
    // SAFETY: UIViewController supports subclassing; this class does not implement Drop.
    #[unsafe(super(UIViewController, UIResponder, objc2_foundation::NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "GPUIViewController"]
    #[ivars = (WindowRef, Retained<GPUIView>)]
    pub(crate) struct GPUIViewController;

    impl GPUIViewController {
        #[unsafe(method(loadView))]
        fn load_view(&self) {
            let view: &UIView = &self.ivars().1;
            self.setView(Some(view));
        }

        #[unsafe(method(viewDidAppear:))]
        fn view_did_appear(&self, animated: bool) {
            // SAFETY: calling the superclass implementation of the overridden method.
            let _: () = unsafe { msg_send![super(self), viewDidAppear: animated] };
            guard(|| {
                let text_active = self
                    .ivars()
                    .0
                    .get()
                    .is_some_and(|window| window.text.active.get());
                if !text_active {
                    self.becomeFirstResponder();
                }
            });
        }

        #[unsafe(method(canBecomeFirstResponder))]
        fn can_become_first_responder(&self) -> bool {
            true
        }

        #[unsafe(method(pressesBegan:withEvent:))]
        fn presses_began(&self, presses: &NSSet<UIPress>, event: Option<&UIPressesEvent>) {
            if !guard(|| self.presses(presses, true)) {
                // SAFETY: calling the superclass implementation of the overridden method.
                let _: () = unsafe { msg_send![super(self), pressesBegan: presses, withEvent: event] };
            }
        }

        #[unsafe(method(pressesEnded:withEvent:))]
        fn presses_ended(&self, presses: &NSSet<UIPress>, event: Option<&UIPressesEvent>) {
            if !guard(|| self.presses(presses, false)) {
                // SAFETY: calling the superclass implementation of the overridden method.
                let _: () = unsafe { msg_send![super(self), pressesEnded: presses, withEvent: event] };
            }
        }

        #[unsafe(method(pressesCancelled:withEvent:))]
        fn presses_cancelled(&self, presses: &NSSet<UIPress>, event: Option<&UIPressesEvent>) {
            guard(|| self.presses(presses, false));
            // SAFETY: calling the superclass implementation of the overridden method.
            let _: () = unsafe { msg_send![super(self), pressesCancelled: presses, withEvent: event] };
        }
    }

    unsafe impl NSObjectProtocol for GPUIViewController {}
);

impl GPUIViewController {
    pub(crate) fn new(
        mtm: MainThreadMarker,
        window: Weak<WindowState>,
        view: &Retained<GPUIView>,
    ) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars((WindowRef::new(window), view.clone()));
        // SAFETY: `initWithNibName:bundle:` is UIViewController's designated initializer; nil
        // for both loads no nib, and `loadView` supplies the view.
        unsafe {
            msg_send![
                super(this),
                initWithNibName: Option::<&NSString>::None,
                bundle: Option::<&objc2_foundation::NSBundle>::None
            ]
        }
    }

    pub(crate) fn clear(&self) {
        self.ivars().0.clear();
    }

    fn presses(&self, presses: &NSSet<UIPress>, down: bool) -> bool {
        let Some(window) = self.ivars().0.get() else {
            return false;
        };
        events::handle_presses(&window, presses, down, self.mtm())
    }
}
