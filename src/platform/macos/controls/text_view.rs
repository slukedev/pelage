//! A text view is an `NSTextView` in a bezeled `NSScrollView`, set up as Apple's "Putting an
//! NSTextView Object in an NSScrollView" describes: the text wraps at the view's width and the
//! view grows down inside the scroll view. The scroll view is the one the host places; it hands
//! focus to the text view and stands in for it as the sender of each change.

use std::cell::{Cell, OnceCell};
use std::ptr;
use std::rc::Rc;

use gpui::{App, Style, Window, relative};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAccessibility, NSAutoresizingMaskOptions, NSBorderType, NSColor, NSFont, NSLayoutManager,
    NSResponder, NSScrollView, NSTextDelegate, NSTextField, NSTextView, NSTextViewDelegate, NSView,
};
use objc2_foundation::{
    MainThreadMarker, NSNotification, NSObject, NSPoint, NSRect, NSSize, NSString,
};

use crate::controls::NativeTextView;
use crate::controls::text_view::WIDTH;
use crate::core::element::NativeElement;
use crate::platform::macos::controls::{measured, nsstring_is, sync_accessible_label, with_width};
use crate::platform::macos::host::{
    ControlSize, Layer, NativeHost, Slot, Target, ValueKind, hosted_element,
};

/// Space between the text and the bezel, in points.
const INSET: NSSize = NSSize {
    width: 2.,
    height: 4.,
};
/// The bezel's width on each side.
const BEZEL: f64 = 1.;

fn font_for(size: ControlSize, points: Option<f32>) -> Retained<NSFont> {
    let points = points.map_or_else(
        || NSFont::systemFontSizeForControlSize(size.into()),
        f64::from,
    );
    NSFont::systemFontOfSize(points)
}

pub struct ScrollIvars {
    key: Cell<isize>,
    /// Edits sent but not yet answered by the app's `text`; while any are out, `text` is stale.
    pending: Cell<isize>,
    target: OnceCell<Retained<Target>>,
    text: OnceCell<Retained<NSTextView>>,
    placeholder: OnceCell<Retained<NSTextField>>,
}

define_class!(
    #[unsafe(super(NSScrollView, NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NGTextViewScroll"]
    #[ivars = ScrollIvars]
    pub struct TextScroll;

    impl TextScroll {
        /// The key `ngAction:` routes by.
        #[unsafe(method(tag))]
        fn tag(&self) -> isize {
            self.ivars().key.get()
        }

        /// What `ValueKind::Text` reads from the sender.
        #[unsafe(method_id(stringValue))]
        fn string_value(&self) -> Retained<NSString> {
            self.text().string()
        }

        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

        #[unsafe(method(becomeFirstResponder))]
        fn become_first_responder(&self) -> bool {
            // `makeFirstResponder:` assigns after this returns and would overwrite a nested call.
            // SAFETY: `ngHandOff` is this class's own method and takes no argument.
            unsafe {
                let _: () = msg_send![
                    self,
                    performSelector: sel!(ngHandOff),
                    withObject: ptr::null::<AnyObject>(),
                    afterDelay: 0.0,
                ];
            }
            true
        }

        #[unsafe(method(ngHandOff))]
        fn hand_off(&self) {
            let Some(window) = self.window() else {
                return;
            };
            let holding = window.firstResponder().is_some_and(|responder| {
                ptr::eq(Retained::as_ptr(&responder).cast::<TextScroll>(), self)
            });
            if holding {
                window.makeFirstResponder(Some(self.text()));
            }
        }

        /// Control-Tab leaves from the text view, so it shares the host's next key view.
        #[unsafe(method(setNextKeyView:))]
        fn set_next_key_view(&self, next: Option<&NSView>) {
            // SAFETY: the views are retained by the host and AppKit drops the unretained link
            // itself when either is deallocated.
            unsafe {
                let _: () = msg_send![super(self), setNextKeyView: next];
                self.text().setNextKeyView(next);
            }
        }
    }

    unsafe impl NSObjectProtocol for TextScroll {}

    unsafe impl NSTextDelegate for TextScroll {
        #[unsafe(method(textDidChange:))]
        fn text_did_change(&self, _: &NSNotification) {
            let ivars = self.ivars();
            self.sync_placeholder();
            let Some(target) = ivars.target.get() else {
                return;
            };
            ivars.pending.set(ivars.pending.get() + 1);
            // `ngAction:` defers the app's handler a turn, out of this AppKit callback.
            let sender: *const Self = self;
            // SAFETY: `ngAction:` takes any object with `tag` and `stringValue`, which this has.
            let _: () = unsafe { msg_send![&**target, ngAction: sender.cast_mut().cast::<AnyObject>()] };
        }
    }

    unsafe impl NSTextViewDelegate for TextScroll {}
);

impl TextScroll {
    fn new(mtm: MainThreadMarker, target: &Target, key: u64) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(ScrollIvars {
            key: Cell::new(key as isize),
            pending: Cell::new(0),
            target: OnceCell::from(target.retain()),
            text: OnceCell::new(),
            placeholder: OnceCell::new(),
        });
        // SAFETY: `initWithFrame:` is NSScrollView's designated initializer.
        let this: Retained<Self> = unsafe {
            msg_send![super(this), initWithFrame: NSRect::new(NSPoint::ZERO, NSSize::new(WIDTH.into(), 80.))]
        };
        this.setBorderType(NSBorderType::BezelBorder);
        this.setHasVerticalScroller(true);
        this.setHasHorizontalScroller(false);
        this.setAutohidesScrollers(true);

        let content = this.contentSize();
        let text =
            NSTextView::initWithFrame(NSTextView::alloc(mtm), NSRect::new(NSPoint::ZERO, content));
        text.setMinSize(NSSize::new(0., content.height));
        text.setMaxSize(NSSize::new(f64::MAX, f64::MAX));
        text.setVerticallyResizable(true);
        text.setHorizontallyResizable(false);
        text.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
        // SAFETY: a text view made with `initWithFrame:` owns its container.
        if let Some(container) = unsafe { text.textContainer() } {
            container.setWidthTracksTextView(true);
            container.setSize(NSSize::new(content.width, f64::MAX));
        }
        text.setTextContainerInset(INSET);
        text.setRichText(false);
        text.setImportsGraphics(false);
        text.setAllowsUndo(true);
        text.setUsesFontPanel(false);
        // The scroll view owns the text view as its document view, so the delegate, which
        // AppKit holds unretained, outlives every call made to it.
        text.setDelegate(Some(ProtocolObject::from_ref(&*this)));
        this.setDocumentView(Some(&text));

        let placeholder = NSTextField::labelWithString(&NSString::new(), mtm);
        placeholder.setTextColor(Some(&NSColor::placeholderTextColor()));
        placeholder.setHidden(true);
        text.addSubview(&placeholder);

        let ivars = this.ivars();
        let _ = ivars.text.set(text);
        let _ = ivars.placeholder.set(placeholder);
        this
    }

    fn text(&self) -> &NSTextView {
        self.ivars()
            .text
            .get()
            .expect("a text scroll view makes its text view in `new`")
    }

    fn pending(&self) -> isize {
        self.ivars().pending.get()
    }

    fn acked(&self) {
        let pending = &self.ivars().pending;
        pending.set((pending.get() - 1).max(0));
    }

    /// The placeholder shows only while the text is empty, where its first line would be.
    fn sync_placeholder(&self) {
        let Some(placeholder) = self.ivars().placeholder.get() else {
            return;
        };
        let text = self.text();
        let hidden = text.string().length() != 0 || placeholder.stringValue().length() == 0;
        if placeholder.isHidden() != hidden {
            placeholder.setHidden(hidden);
        }
        if hidden {
            return;
        }
        // SAFETY: as in `new`, the text view owns its container.
        let padding =
            unsafe { text.textContainer() }.map_or(0., |container| container.lineFragmentPadding());
        let inset = text.textContainerInset();
        let size = placeholder.fittingSize();
        let width = (text.bounds().size.width - 2. * (inset.width + padding)).max(0.);
        placeholder.setFrame(NSRect::new(
            NSPoint::new(inset.width + padding, inset.height),
            NSSize::new(width, size.height),
        ));
    }
}

impl NativeElement for NativeTextView {
    type Host = NativeHost;

    fn layout(&self, _: &mut Window, _: &mut App) -> Style {
        let inputs = (
            self.lines,
            self.control_size,
            self.font_size.map(f32::to_bits),
        );
        let style = measured("NGTextViewScroll", inputs, |_| {
            let font = font_for(self.control_size, self.font_size);
            let line = NSLayoutManager::new().defaultLineHeightForFont(&font);
            let height = line * f64::from(self.lines) + 2. * (INSET.height + BEZEL);
            NSSize::new(WIDTH.into(), height.ceil())
        });
        with_width(style, self.stretch.then(|| relative(1.).into()))
    }

    fn paint(&mut self, slot: Slot, _: &mut Window, _: &mut App) {
        let key = slot.key;
        let scroll = slot.place(Layer::Above, |mtm, target| {
            TextScroll::new(mtm, target, key)
        });
        let text = scroll.text();

        let font = font_for(self.control_size, self.font_size);
        if text
            .font()
            .is_none_or(|have| have.pointSize() != font.pointSize())
        {
            text.setFont(Some(&font));
            if let Some(placeholder) = scroll.ivars().placeholder.get() {
                placeholder.setFont(Some(&font));
            }
        }
        let writable = self.writable();
        if text.isEditable() != writable {
            text.setEditable(writable);
        }
        if text.isSelectable() != self.enabled {
            text.setSelectable(self.enabled);
        }
        let ink = if self.enabled {
            NSColor::textColor()
        } else {
            NSColor::disabledControlTextColor()
        };
        if text.textColor().as_ref() != Some(&ink) {
            text.setTextColor(Some(&ink));
        }
        sync_accessible_label(text, self.accessible_label.as_ref(), "");

        if let Some(placeholder) = scroll.ivars().placeholder.get() {
            if !nsstring_is(&placeholder.stringValue(), &self.placeholder) {
                placeholder.setStringValue(&NSString::from_str(&self.placeholder));
            }
            text.setAccessibilityPlaceholderValue(
                (!self.placeholder.is_empty())
                    .then(|| NSString::from_str(&self.placeholder))
                    .as_deref(),
            );
        }
        // `self.text` lags typing by the pending edits; writing it back would eat keystrokes.
        if scroll.pending() == 0 && !nsstring_is(&text.string(), &self.text) {
            text.setString(&NSString::from_str(&self.text));
        }
        scroll.sync_placeholder();

        let acked = scroll.retain();
        let user = self.on_change.take();
        slot.on_change(
            ValueKind::Text,
            Some(Rc::new(move |value, window, cx| {
                acked.acked();
                if let Some(user) = &user {
                    user(value, window, cx);
                }
            })),
        );
    }
}

hosted_element!(NativeTextView);
