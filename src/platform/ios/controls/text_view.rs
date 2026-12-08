//! A text view is a `UITextView` that is its own delegate. UIKit has no placeholder for one, so
//! a label in the placeholder colour sits where the first line starts while the text is empty,
//! as Notes and Mail draw theirs. In a form row the row is its background; elsewhere it wears
//! the fill a field does.

use std::any::Any;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{App, Style, Window, px, relative};
use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{MainThreadMarker, NSObject, NSString};
use objc2_ui_kit::{
    NSObjectUIAccessibility, UIColor, UIContentSizeCategoryAdjusting, UIFont, UILabel, UIResponder,
    UIScrollView, UIScrollViewDelegate, UITextInput, UITextView, UITextViewDelegate, UIView,
};

use crate::controls::NativeTextView;
use crate::controls::text_view::WIDTH;
use crate::core::element::NativeElement;
use crate::core::theme::SystemColor;
use crate::core::value::hash_of;
use crate::platform::ios::controls::{nsstring_is, sync_accessible_label, with_width};
use crate::platform::ios::host::{Layer, NativeHost, NativeValue, Slot, ValueKind, hosted_element};
use crate::platform::ios::plan::TextStyle;
use crate::platform::ios::system::tokens::{ui_font, ui_system_color};
use crate::platform::ios::uikit::{fitting_size_keyed, guard};

/// The corner radius of the fill outside a form row, as a rounded field's.
const RADIUS: f64 = 8.;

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

impl NativeTextView {
    fn font(&self) -> Retained<UIFont> {
        let style: TextStyle = self.control_size.into();
        ui_font(style, self.font_size.map(px), None, false)
    }
}

pub struct ViewIvars {
    key: Cell<u64>,
    send: OnceCell<Rc<dyn Fn(Box<dyn Any>)>>,
    placeholder: OnceCell<Retained<UILabel>>,
}

define_class!(
    #[unsafe(super(UITextView, UIScrollView, UIView, UIResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NGTextView"]
    #[ivars = ViewIvars]
    pub struct TextView;

    unsafe impl NSObjectProtocol for TextView {}
    unsafe impl UIScrollViewDelegate for TextView {}

    unsafe impl UITextViewDelegate for TextView {
        #[unsafe(method(textViewDidChange:))]
        fn text_view_did_change(&self, _: &UITextView) {
            guard(|| {
                self.sync_placeholder();
                let ivars = self.ivars();
                let Some(send) = ivars.send.get() else {
                    return;
                };
                add_pending(ivars.key.get(), 1);
                let text = self.text().to_string();
                // The sender defers the app's handler a turn, out of this UIKit callback.
                send(Box::new(NativeValue::Text(text)));
            });
        }
    }
);

impl TextView {
    fn new(mtm: MainThreadMarker, key: u64, send: Rc<dyn Fn(Box<dyn Any>)>) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(ViewIvars {
            key: Cell::new(key),
            send: OnceCell::from(send),
            placeholder: OnceCell::new(),
        });
        // SAFETY: `initWithFrame:textContainer:` is UITextView's designated initializer, and a
        // nil container asks it to make its own.
        let this: Retained<Self> = unsafe {
            msg_send![
                super(this),
                initWithFrame: CGRect::default(),
                textContainer: Option::<&objc2_ui_kit::NSTextContainer>::None,
            ]
        };
        this.setAdjustsFontForContentSizeCategory(true);
        this.setBackgroundColor(Some(&UIColor::clearColor()));
        // SAFETY: the view is its own delegate, so the unretained reference never dangles.
        unsafe { this.setDelegate(Some(ProtocolObject::from_ref(&*this))) };

        let placeholder = UILabel::new(mtm);
        // SAFETY: a system colour, set on the main thread.
        unsafe { placeholder.setTextColor(Some(&ui_system_color(SystemColor::PlaceholderText))) };
        placeholder.setAdjustsFontForContentSizeCategory(true);
        placeholder.setNumberOfLines(0);
        placeholder.setHidden(true);
        // The view itself names the placeholder to VoiceOver.
        placeholder.setIsAccessibilityElement(false, mtm);
        this.addSubview(&placeholder);
        let _ = this.ivars().placeholder.set(placeholder);
        this
    }

    fn text(&self) -> Retained<NSString> {
        let view: &UITextView = self;
        view.text()
    }

    /// The placeholder shows only while the text is empty, where its first line would be.
    fn sync_placeholder(&self) {
        let Some(placeholder) = self.ivars().placeholder.get() else {
            return;
        };
        let empty = self.text().length() == 0;
        let hidden = !empty || placeholder.text().is_none_or(|text| text.length() == 0);
        if placeholder.isHidden() != hidden {
            placeholder.setHidden(hidden);
        }
        if hidden {
            return;
        }
        let inset = self.textContainerInset();
        let padding = self.textContainer().lineFragmentPadding();
        let width = (self.bounds().size.width - inset.left - inset.right - 2. * padding).max(0.);
        let fits = placeholder.sizeThatFits(CGSize::new(width, f64::MAX));
        placeholder.setFrame(CGRect::new(
            CGPoint::new(inset.left + padding, inset.top),
            CGSize::new(width, fits.height),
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
        let fitting = fitting_size_keyed("NGTextView", hash_of(inputs), |mtm| {
            let probe = UITextView::new(mtm);
            let inset = probe.textContainerInset();
            // SAFETY: a font's line height is a plain property read on the main thread.
            let line = unsafe { self.font().lineHeight() };
            CGSize::new(
                WIDTH.into(),
                (line * f64::from(self.lines) + inset.top + inset.bottom).ceil(),
            )
        });
        let style = Style {
            size: gpui::size(
                px(fitting.width as f32).into(),
                px(fitting.height as f32).into(),
            ),
            ..Default::default()
        };
        with_width(style, self.stretch.then(|| relative(1.).into()))
    }

    fn paint(&mut self, slot: Slot, _: &mut Window, _: &mut App) {
        let key = slot.key;
        let send = slot.host.with_target(|target| target.sender(key));
        let view = slot.place(Layer::Above, |mtm, _| TextView::new(mtm, key, send));

        let font = self.font();
        if !view.font().is_some_and(|held| held == font) {
            view.setFont(Some(&font));
            if let Some(placeholder) = view.ivars().placeholder.get() {
                // SAFETY: a system font, set on the main thread.
                unsafe { placeholder.setFont(Some(&font)) };
            }
        }
        let writable = self.writable();
        if view.isEditable() != writable {
            view.setEditable(writable);
        }
        if view.isSelectable() != self.enabled {
            view.setSelectable(self.enabled);
        }
        let ink = ui_system_color(if self.enabled {
            SystemColor::Label
        } else {
            SystemColor::TertiaryLabel
        });
        if !view.textColor().is_some_and(|held| held == ink) {
            view.setTextColor(Some(&ink));
        }
        let in_row = crate::platform::ios::feedback::in_form_row();
        let fill = if in_row {
            UIColor::clearColor()
        } else {
            ui_system_color(SystemColor::TertiarySystemFill)
        };
        if !view.backgroundColor().is_some_and(|held| held == fill) {
            view.setBackgroundColor(Some(&fill));
            let layer = view.layer();
            layer.setCornerRadius(if in_row { 0. } else { RADIUS });
        }
        sync_accessible_label(&view, self.accessible_label.as_ref(), "");
        if let Some(placeholder) = view.ivars().placeholder.get() {
            let same = placeholder
                .text()
                .map_or(self.placeholder.is_empty(), |have| {
                    nsstring_is(&have, &self.placeholder)
                });
            if !same {
                placeholder.setText(Some(&NSString::from_str(&self.placeholder)));
            }
        }
        // `self.text` lags typing by the pending edits, and marked text is the input method's
        // until it commits: writing over either would eat what the user is typing.
        let composing = view.markedTextRange().is_some();
        if pending(key) == 0 && !composing && !nsstring_is(&view.text(), &self.text) {
            view.setText(Some(&NSString::from_str(&self.text)));
        }
        view.sync_placeholder();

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
    }
}

hosted_element!(NativeTextView);
