//! A toast as iOS's own HUD: a Liquid Glass capsule at the top center, under the Dynamic Island.
//! It is one hosted UIKit view: UIKit draws the glass, the text and the action, and runs the
//! motion, so GPUI draws no frame while it springs in, is dragged or leaves.

use std::cell::{Cell, RefCell};
use std::ptr::NonNull;
use std::rc::Rc;

use block2::RcBlock;
use gpui::{
    AnyElement, App, AsyncWindowContext, ElementId, IntoElement, ParentElement, SharedString,
    Style, Styled, Window, div, px, size,
};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool};
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send, sel};
use objc2_core_foundation::{CGAffineTransform, CGFloat, CGPoint, CGRect, CGSize};
use objc2_foundation::{MainThreadMarker, NSObject, NSString};
use objc2_ui_kit::{
    NSObjectUIAccessibility, UIAction, UIButton, UIButtonConfiguration, UIColor,
    UIContentSizeCategoryAdjusting, UICornerConfiguration, UIEvent, UIFont,
    UIFontDescriptorSymbolicTraits, UIGestureRecognizerState, UIGlassEffect, UIGlassEffectStyle,
    UIImage, UILabel, UIPanGestureRecognizer, UIResponder, UIView, UIViewAnimationOptions,
    UIVisualEffectView,
};

use crate::controls::toast::{ToastCallback, ToastView};
use crate::core::element::NativeElement;
use crate::core::motion::Motion;
use crate::core::theme::{SystemColor, Theme};
use crate::platform::ios::host::{Layer, NativeHost, Slot, defer, hosted_element};
use crate::platform::ios::plan::TextStyle;
use crate::platform::ios::rules::{toast_dismisses, toast_drag};
use crate::platform::ios::system::tokens::{ui_font, ui_system_color};
use crate::platform::ios::uikit::{fitting_size_keyed, guarded};

const MIN_HEIGHT: f64 = 50.;
const PAD: f64 = 20.;
const TRAILING_GAP: f64 = 4.;
const BUTTON: f64 = 44.;
/// Below the Dynamic Island, where the system's own HUDs sit.
const BELOW_ISLAND: f32 = 6.;
const MAX_WIDTH: f32 = 420.;
const SIDE: f32 = 16.;

pub(crate) fn toast(view: ToastView, window: &mut Window, cx: &mut App) -> AnyElement {
    let theme = Theme::global(cx);
    let viewport = window.viewport_size();
    let top = window.fully_visible_bounds().top() + px(BELOW_ISLAND);
    let max_width = (f32::from(viewport.width) - SIDE * 2.).clamp(120., MAX_WIDTH);
    let capsule = ToastCapsule {
        id: view.id.clone(),
        title: view.title.clone(),
        action: view.action.clone(),
        closable: view.closable,
        leaving: view.leaving.is_some(),
        reduced_motion: view.reduced_motion,
        reduced_transparency: theme.reduced_transparency,
        max_width: f64::from(max_width),
        hooks: Hooks {
            on_action: view.on_action,
            on_close: view.on_close,
            on_hover: view.on_hover,
            cx: window.to_async(cx),
        },
    };
    div()
        .absolute()
        .top(top)
        .left_0()
        .right_0()
        .flex()
        .justify_center()
        .child(capsule)
        .into_any_element()
}

#[derive(Clone)]
struct Hooks {
    on_action: ToastCallback,
    on_close: ToastCallback,
    on_hover: Rc<dyn Fn(bool, &mut Window, &mut App)>,
    cx: AsyncWindowContext,
}

struct ToastCapsule {
    id: ElementId,
    title: SharedString,
    action: Option<SharedString>,
    closable: bool,
    leaving: bool,
    reduced_motion: bool,
    reduced_transparency: bool,
    max_width: f64,
    hooks: Hooks,
}

impl NativeElement for ToastCapsule {
    type Host = NativeHost;

    fn layout(&self, _: &mut Window, _: &mut App) -> Style {
        let key = crate::core::value::hash_of((
            &self.title,
            &self.action,
            self.closable,
            self.max_width.to_bits(),
        ));
        let fitting = fitting_size_keyed("NGToast", key, |mtm| {
            let toast = Toast::new(mtm);
            toast.set_content(&self.title, self.action.as_deref(), self.closable);
            toast.arrange(self.max_width, false)
        });
        Style {
            size: size(
                px(fitting.width as f32).into(),
                px(fitting.height as f32).into(),
            ),
            ..Default::default()
        }
    }

    fn paint(&mut self, slot: Slot, _: &mut Window, _: &mut App) {
        let anchor = slot.place(Layer::Above, |mtm, _| Anchor::new(mtm));
        anchor.follow();
        let toast = &anchor.ivars().toast;
        *toast.ivars().hooks.borrow_mut() = Some(self.hooks.clone());
        toast.ivars().reduced_motion.set(self.reduced_motion);
        if !toast.ivars().entered.replace(true) {
            toast.set_content(&self.title, self.action.as_deref(), self.closable);
            toast.set_material(self.reduced_transparency);
            toast.enter();
        }
        if self.leaving && !toast.ivars().left.replace(true) {
            toast.leave(0.);
        }
    }
}

hosted_element!(ToastCapsule);

define_class!(
    /// Where the toast goes, hosted like any control; the toast itself lives on the scene's
    /// window, above every bar, and leaves it with the anchor.
    #[unsafe(super(UIView, UIResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NGToastAnchor"]
    #[ivars = AnchorIvars]
    struct Anchor;

    impl Anchor {
        #[unsafe(method(didMoveToWindow))]
        fn did_move_to_window(&self) {
            guarded(|| (), || self.follow());
        }

        #[unsafe(method(hitTest:withEvent:))]
        fn hit_test(&self, _point: CGPoint, _event: *mut UIEvent) -> *mut UIView {
            std::ptr::null_mut()
        }
    }
);

struct AnchorIvars {
    toast: Retained<Toast>,
}

impl Anchor {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(AnchorIvars {
            toast: Toast::new(mtm),
        });
        // SAFETY: `initWithFrame:` is UIView's designated initializer.
        unsafe { msg_send![super(this), initWithFrame: CGRect::ZERO] }
    }

    /// Puts the toast on the anchor's window, over the anchor; takes it away with the anchor.
    fn follow(&self) {
        let toast = &self.ivars().toast;
        let Some(window) = self.window() else {
            toast.removeFromSuperview();
            return;
        };
        if !toast
            .superview()
            .is_some_and(|parent| std::ptr::eq(&*parent, &**window as &UIView))
        {
            window.addSubview(toast);
        }
        let frame = self.convertRect_toView(self.bounds(), None);
        if toast.frame() != frame {
            toast.setFrame(frame);
        }
    }
}

struct Ivars {
    body: Retained<UIView>,
    glass: Retained<UIVisualEffectView>,
    label: Retained<UILabel>,
    action: RefCell<Option<Retained<UIButton>>>,
    close: RefCell<Option<Retained<UIButton>>>,
    hooks: RefCell<Option<Hooks>>,
    opaque: Cell<bool>,
    reduced_motion: Cell<bool>,
    entered: Cell<bool>,
    left: Cell<bool>,
}

define_class!(
    /// The hosted frame, still; the capsule inside it moves, so the host's frame writes never
    /// meet a transformed view.
    #[unsafe(super(UIView, UIResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NGToast"]
    #[ivars = Ivars]
    struct Toast;

    impl Toast {
        #[unsafe(method(layoutSubviews))]
        fn layout_subviews(&self) {
            guarded(
                || (),
                || {
                    // SAFETY: UIView's own layout pass, which this extends.
                    let _: () = unsafe { msg_send![super(self), layoutSubviews] };
                    self.arrange(self.bounds().size.width, true);
                },
            );
        }

        #[unsafe(method(pan:))]
        fn pan(&self, recognizer: &UIPanGestureRecognizer) {
            guarded(|| (), || self.dragged(recognizer));
        }
    }
);

fn translation(ty: CGFloat) -> CGAffineTransform {
    CGAffineTransform {
        a: 1.,
        b: 0.,
        c: 0.,
        d: 1.,
        tx: 0.,
        ty,
    }
}

impl Toast {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let body = UIView::new(mtm);
        let glass = UIVisualEffectView::initWithEffect(UIVisualEffectView::alloc(mtm), None);
        glass.setCornerConfiguration(&UICornerConfiguration::capsuleConfiguration());
        body.addSubview(&glass);
        let label = UILabel::new(mtm);
        // SAFETY: a font and a colour, which the label copies.
        unsafe {
            label.setFont(Some(&title_font()));
            label.setTextColor(Some(&ui_system_color(SystemColor::Label)));
        }
        label.setAdjustsFontForContentSizeCategory(true);
        label.setNumberOfLines(2);
        glass.contentView().addSubview(&label);
        let this = Self::alloc(mtm).set_ivars(Ivars {
            body,
            glass,
            label,
            action: RefCell::new(None),
            close: RefCell::new(None),
            hooks: RefCell::new(None),
            opaque: Cell::new(false),
            reduced_motion: Cell::new(false),
            entered: Cell::new(false),
            left: Cell::new(false),
        });
        // SAFETY: `initWithFrame:` is UIView's designated initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: CGRect::ZERO] };
        this.addSubview(&this.ivars().body);
        // SAFETY: the recognizer sends `pan:`, which this class implements, to `this`, which it
        // holds weakly as UIKit targets are held.
        let pan = unsafe {
            UIPanGestureRecognizer::initWithTarget_action(
                UIPanGestureRecognizer::alloc(mtm),
                Some(&this as &AnyObject),
                Some(sel!(pan:)),
            )
        };
        this.ivars().body.addGestureRecognizer(&pan);
        this
    }

    fn set_content(&self, title: &str, action: Option<&str>, closable: bool) {
        let mtm = MainThreadMarker::from(self);
        let ivars = self.ivars();
        ivars.label.setText(Some(&NSString::from_str(title)));
        let content = ivars.glass.contentView();
        if let Some(label) = action {
            let configuration = UIButtonConfiguration::plainButtonConfiguration(mtm);
            configuration.setTitle(Some(&NSString::from_str(label)));
            configuration
                .setBaseForegroundColor(Some(&ui_system_color(SystemColor::ControlAccent)));
            let button = UIButton::buttonWithConfiguration_primaryAction(
                &configuration,
                Some(&self.hook_action(mtm, |hooks| hooks.on_action.clone())),
            );
            if let Some(title) = button.titleLabel() {
                // SAFETY: a font, which the label copies.
                unsafe { title.setFont(Some(&title_font())) };
            }
            content.addSubview(&button);
            ivars.action.replace(Some(button));
        }
        if closable {
            let configuration = UIButtonConfiguration::plainButtonConfiguration(mtm);
            configuration
                .setImage(UIImage::systemImageNamed(&NSString::from_str("xmark")).as_deref());
            configuration
                .setBaseForegroundColor(Some(&ui_system_color(SystemColor::SecondaryLabel)));
            let button = UIButton::buttonWithConfiguration_primaryAction(
                &configuration,
                Some(&self.hook_action(mtm, |hooks| hooks.on_close.clone())),
            );
            button.setAccessibilityLabel(Some(&NSString::from_str("Close")), mtm);
            content.addSubview(&button);
            ivars.close.replace(Some(button));
        }
    }

    /// A button's action, reaching the toast's hook a turn later; it holds the toast weakly.
    fn hook_action(
        &self,
        mtm: MainThreadMarker,
        pick: impl Fn(&Hooks) -> ToastCallback + 'static,
    ) -> Retained<UIAction> {
        let toast = objc2::rc::Weak::from(self);
        let block = RcBlock::new(move |_: NonNull<UIAction>| {
            guarded(
                || (),
                || {
                    let Some(toast) = toast.load() else {
                        return;
                    };
                    let Some(hooks) = toast.ivars().hooks.borrow().clone() else {
                        return;
                    };
                    let run = pick(&hooks);
                    defer(&hooks.cx, move |window, cx| run(window, cx));
                },
            )
        });
        // SAFETY: the block is valid for the call, and UIKit copies it into the action.
        unsafe { UIAction::actionWithHandler(RcBlock::as_ptr(&block), mtm) }
    }

    /// Glass over content; under Reduce Transparency an opaque capsule with its own shadow.
    fn set_material(&self, opaque: bool) {
        self.ivars().opaque.set(opaque);
        let body = &self.ivars().body;
        let layer = body.layer();
        if opaque {
            let glass = &self.ivars().glass;
            glass.setBackgroundColor(Some(&UIColor::secondarySystemGroupedBackgroundColor()));
            glass.setClipsToBounds(true);
            layer.setShadowOpacity(0.15);
            layer.setShadowRadius(16.);
            layer.setShadowOffset(CGSize::new(0., 6.));
        }
    }

    fn material(&self) -> Option<Retained<UIGlassEffect>> {
        (!self.ivars().opaque.get()).then(|| {
            UIGlassEffect::effectWithStyle(
                UIGlassEffectStyle::Regular,
                MainThreadMarker::from(self),
            )
        })
    }

    /// Lays the capsule out at most `max_width` wide; its size.
    fn arrange(&self, max_width: f64, apply: bool) -> CGSize {
        let ivars = self.ivars();
        let fit = |view: &UIView| view.sizeThatFits(CGSize::new(max_width, MIN_HEIGHT));
        let action = ivars.action.borrow().as_ref().map(|b| fit(b));
        let close = ivars.close.borrow().is_some();
        let trailing = match (action, close) {
            (None, false) => PAD,
            (action, close) => {
                TRAILING_GAP
                    + action.map_or(0., |size| size.width)
                    + if close { BUTTON } else { 0. }
                    + if close { 2. } else { 8. }
            }
        };
        let room = (max_width - PAD - trailing).max(40.);
        let text = ivars.label.sizeThatFits(CGSize::new(room, CGFloat::MAX));
        let text = CGSize::new(text.width.min(room).ceil(), text.height.ceil());
        let height = (text.height + 28.).max(MIN_HEIGHT);
        let width = PAD + text.width + trailing;
        if apply {
            let bounds = CGRect::new(CGPoint::ZERO, self.bounds().size);
            ivars.body.setBounds(bounds);
            ivars.body.setCenter(CGPoint::new(
                bounds.size.width / 2.,
                bounds.size.height / 2.,
            ));
            ivars.glass.setFrame(bounds);
            let middle = bounds.size.height / 2.;
            ivars.label.setFrame(CGRect::new(
                CGPoint::new(PAD, middle - text.height / 2.),
                text,
            ));
            let mut x = PAD + text.width + TRAILING_GAP;
            if let (Some(button), Some(size)) = (ivars.action.borrow().as_ref(), action) {
                let height = size.height.max(BUTTON);
                button.setFrame(CGRect::new(
                    CGPoint::new(x, middle - height / 2.),
                    CGSize::new(size.width, height),
                ));
                x += size.width;
            }
            if let Some(button) = ivars.close.borrow().as_ref() {
                button.setFrame(CGRect::new(
                    CGPoint::new(x, middle - BUTTON / 2.),
                    CGSize::new(BUTTON, BUTTON),
                ));
            }
        }
        CGSize::new(width.ceil(), height.ceil())
    }

    /// How far up the capsule starts and ends: past the top of the screen.
    fn lift(&self) -> CGFloat {
        let frame = self.frame();
        let above = self.superview().map_or(frame.origin.y, |parent| {
            parent.convertPoint_toView(frame.origin, None).y
        });
        -(above + frame.size.height + 12.)
    }

    fn enter(&self) {
        let ivars = self.ivars();
        let mtm = MainThreadMarker::from(self);
        let content = ivars.glass.contentView();
        ivars.glass.setEffect(None);
        content.setAlpha(0.);
        let reduced = ivars.reduced_motion.get();
        if !reduced {
            ivars.body.setTransform(translation(self.lift()));
        }
        if ivars.opaque.get() {
            ivars.body.setAlpha(0.);
        }
        let body = ivars.body.clone();
        let glass = ivars.glass.clone();
        let effect = self.material();
        let opaque = ivars.opaque.get();
        let animations = RcBlock::new(move || {
            body.setTransform(translation(0.));
            glass.setEffect(effect.as_deref().map(|effect| &**effect));
            glass.contentView().setAlpha(1.);
            if opaque {
                body.setAlpha(1.);
            }
        });
        let (duration, bounce) = if reduced { (0.25, 0.) } else { (0.5, 0.18) };
        UIView::animateWithSpringDuration_bounce_initialSpringVelocity_delay_options_animations_completion(
            duration,
            bounce,
            0.,
            0.,
            UIViewAnimationOptions::AllowUserInteraction,
            &animations,
            None,
            mtm,
        );
    }

    /// Back up where it came from, or a fade under Reduce Motion; `velocity` carries a flick.
    fn leave(&self, velocity: CGFloat) {
        let ivars = self.ivars();
        let mtm = MainThreadMarker::from(self);
        let reduced = ivars.reduced_motion.get();
        let lift = self.lift();
        let body = ivars.body.clone();
        let glass = ivars.glass.clone();
        let opaque = ivars.opaque.get();
        let animations = RcBlock::new(move || {
            if !reduced {
                body.setTransform(translation(lift));
            }
            glass.setEffect(None);
            glass.contentView().setAlpha(0.);
            if opaque {
                body.setAlpha(0.);
            }
        });
        let duration = Motion::APPLE.exit.duration().as_secs_f64();
        let distance = (lift - ivars.body.transform().ty).abs().max(1.);
        UIView::animateWithSpringDuration_bounce_initialSpringVelocity_delay_options_animations_completion(
            duration,
            0.,
            (velocity / distance).abs(),
            0.,
            UIViewAnimationOptions::BeginFromCurrentState,
            &animations,
            None,
            mtm,
        );
    }

    fn dragged(&self, pan: &UIPanGestureRecognizer) {
        let ivars = self.ivars();
        if ivars.left.get() {
            return;
        }
        let height = self.bounds().size.height;
        let dy = pan.translationInView(Some(self)).y;
        let state = pan.state();
        if state == UIGestureRecognizerState::Began {
            self.hover(true);
        } else if state == UIGestureRecognizerState::Changed {
            ivars.body.setTransform(translation(toast_drag(dy, height)));
        } else if state == UIGestureRecognizerState::Ended
            || state == UIGestureRecognizerState::Cancelled
        {
            let velocity = pan.velocityInView(Some(self)).y;
            let offset = toast_drag(dy, height);
            if state == UIGestureRecognizerState::Ended && toast_dismisses(offset, velocity, height)
            {
                ivars.left.set(true);
                self.leave(velocity);
                if let Some(hooks) = ivars.hooks.borrow().clone() {
                    let close = hooks.on_close.clone();
                    defer(&hooks.cx, move |window, cx| close(window, cx));
                }
                return;
            }
            let body = ivars.body.clone();
            let back = RcBlock::new(move || body.setTransform(translation(0.)));
            UIView::animateWithSpringDuration_bounce_initialSpringVelocity_delay_options_animations_completion(
                0.4,
                0.2,
                (velocity / offset.abs().max(1.)).abs(),
                0.,
                UIViewAnimationOptions::AllowUserInteraction,
                &back,
                None::<&block2::DynBlock<dyn Fn(Bool)>>,
                MainThreadMarker::from(self),
            );
            self.hover(false);
        }
    }

    /// A finger on the toast holds its clock, as the pointer does elsewhere.
    fn hover(&self, held: bool) {
        if let Some(hooks) = self.ivars().hooks.borrow().clone() {
            let hover = hooks.on_hover.clone();
            defer(&hooks.cx, move |window, cx| hover(held, window, cx));
        }
    }
}

/// The system HUD's weight: the subheadline style, semibold, following Dynamic Type.
fn title_font() -> Retained<UIFont> {
    let font = ui_font(TextStyle::Subheadline, None, None, false);
    // SAFETY: a font's descriptor, read and not kept.
    unsafe { font.fontDescriptor() }
        .fontDescriptorWithSymbolicTraits(UIFontDescriptorSymbolicTraits::TraitBold)
        .map_or(font.clone(), |bold| {
            UIFont::fontWithDescriptor_size(&bold, 0.)
        })
}
