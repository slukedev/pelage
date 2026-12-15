use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::ptr::{self, NonNull};
use std::rc::{Rc, Weak};
use std::time::Instant;

use block2::RcBlock;
use gpui::{App, AsyncWindowContext, SharedString, Window};
use objc2::rc::Retained;
use objc2::runtime::{Bool, NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_core_foundation::{CGAffineTransform, CGPoint, CGRect, CGSize};
use objc2_foundation::{MainThreadMarker, NSArray, NSObject, NSString, NSTimeInterval};
use objc2_ui_kit::{
    NSObjectUIAccessibility, UIAccessibilityIsReduceMotionEnabled, UIAction, UIColor, UIEvent,
    UIGestureRecognizer, UIGestureRecognizerDelegate, UIGestureRecognizerState,
    UINavigationController, UINavigationControllerDelegate, UINavigationControllerOperation,
    UINavigationItemLargeTitleDisplayMode, UIPercentDrivenInteractiveTransition, UIRectEdge,
    UIResponder, UIScreenEdgePanGestureRecognizer, UISearchController, UISearchResultsUpdating,
    UITransitionContextFromViewControllerKey, UITransitionContextFromViewKey,
    UITransitionContextToViewControllerKey, UITransitionContextToViewKey,
    UIUserInterfaceLayoutDirection, UIView, UIViewAnimationOptions, UIViewAutoresizing,
    UIViewController, UIViewControllerAnimatedTransitioning, UIViewControllerContextTransitioning,
    UIViewControllerInteractiveTransitioning,
};

use super::list::{self, ListController};
use super::navigator::{Ended, Frame, Navigator, Op, PARALLAX};
use super::outline::{self, Section};
use crate::core::menu::MenuEntry;
use crate::core::sidebar::model::Model;
use crate::core::sidebar::plan::plan_diff;
use crate::core::sidebar::{SidebarDiff, SidebarExpand};
use crate::platform::ios::host::defer;
use crate::platform::ios::uikit::{gpui_controller, gpui_view, guard};

pub(crate) type SelectHandler = Rc<dyn Fn(&Option<SharedString>, &mut Window, &mut App)>;
pub(crate) type ExpandHandler = Rc<dyn Fn(&SidebarExpand, &mut Window, &mut App)>;
pub(crate) type MenuEntries = Rc<dyn Fn(&SharedString) -> Vec<MenuEntry>>;
pub(crate) type SearchHandler = Rc<dyn Fn(&SharedString, &mut Window, &mut App)>;
pub(crate) type MenuPicked = Rc<dyn Fn(&SharedString, usize, &mut Window, &mut App)>;

/// UIKit's dimming of the list as the page covers it.
const DIM: f64 = 0.1;

/// The scrubbed animation's nominal length: only its fraction is ever used.
const NOMINAL: NSTimeInterval = 0.5;

pub(crate) struct Shared {
    pub(super) mtm: MainThreadMarker,
    pub(super) model: RefCell<Model>,
    pub(super) sections: RefCell<Vec<Section>>,
    pub(super) expanded: RefCell<HashMap<u64, bool>>,
    pub(super) expand_groups: Cell<bool>,
    selected: RefCell<Option<SharedString>>,
    navigator: RefCell<Navigator>,
    pub(super) on_select: RefCell<Option<SelectHandler>>,
    pub(super) on_expand: RefCell<Option<ExpandHandler>>,
    pub(super) on_menu: RefCell<Option<(MenuEntries, MenuPicked)>>,
    on_search: RefCell<Option<SearchHandler>>,
    /// The list's search controller and its updater, which UIKit holds only weakly.
    search: OnceCell<(Retained<UISearchController>, Retained<SearchUpdater>)>,
    /// The query the app last heard, so a keystroke that changes nothing is not sent.
    query: RefCell<SharedString>,
    pub(super) cx: AsyncWindowContext,
    views: OnceCell<Views>,
    interaction: RefCell<Option<Retained<UIPercentDrivenInteractiveTransition>>>,
    presented: Cell<bool>,
    reduced: Cell<bool>,
    rtl: bool,
    frame_asked: Cell<bool>,
    root_title: RefCell<Option<SharedString>>,
    content_top: Cell<Option<f32>>,
    modal: Cell<bool>,
    /// The app's own pages are pushed in the content: Back goes to the app first.
    content_back: Cell<bool>,
    on_content_back: RefCell<Option<Rc<dyn Fn(&mut Window, &mut App)>>>,
    /// The list is gone: the content fills the window with no bar and no way back.
    hidden: Cell<bool>,
}

struct Views {
    gpui: Retained<UIView>,
    container: Retained<NavContainer>,
    nav: Retained<UINavigationController>,
    list: Retained<ListController>,
    detail: Retained<UIViewController>,
    _delegate: Retained<NavDelegate>,
    _edge: Retained<UIScreenEdgePanGestureRecognizer>,
    _edge_target: Retained<EdgeTarget>,
}

/// The navigation stack of one window: the list, the bar and the page's place.
#[derive(Clone)]
pub(crate) struct Navigation(pub(super) Rc<Shared>);

impl Navigation {
    pub fn new(window: &mut Window, cx: &mut App, expand_groups: bool) -> Self {
        let mtm = MainThreadMarker::new().expect("gpui runs its windows on the main thread");
        let gpui = gpui_view(window);
        let rtl = gpui.effectiveUserInterfaceLayoutDirection()
            == UIUserInterfaceLayoutDirection::RightToLeft;
        let shared = Rc::new(Shared {
            mtm,
            model: RefCell::new(Model::default()),
            sections: RefCell::new(Vec::new()),
            expanded: RefCell::new(HashMap::new()),
            expand_groups: Cell::new(expand_groups),
            selected: RefCell::new(None),
            navigator: RefCell::new(Navigator::default()),
            on_select: RefCell::new(None),
            on_expand: RefCell::new(None),
            on_menu: RefCell::new(None),
            on_search: RefCell::new(None),
            search: OnceCell::new(),
            query: RefCell::new(SharedString::default()),
            cx: window.to_async(cx),
            views: OnceCell::new(),
            interaction: RefCell::new(None),
            presented: Cell::new(false),
            reduced: Cell::new(false),
            rtl,
            frame_asked: Cell::new(false),
            root_title: RefCell::new(None),
            content_top: Cell::new(None),
            modal: Cell::new(false),
            content_back: Cell::new(false),
            on_content_back: RefCell::new(None),
            hidden: Cell::new(false),
        });
        let views = build(&shared, window, gpui);
        let _ = shared.views.set(views);
        Self(shared)
    }

    fn views(&self) -> &Views {
        self.0.views()
    }

    pub fn update(&self, items: &[crate::core::sidebar::SidebarItem]) -> SidebarDiff {
        let next = Model::build(items);
        let plan = plan_diff(&self.0.model.borrow(), &next);
        let mut diff = SidebarDiff::default();
        let apply = outline::apply_for(plan);
        match &apply {
            outline::Apply::Nothing => diff.unchanged = true,
            outline::Apply::Reconfigure(keys) => diff.reloaded_items = keys.len(),
            outline::Apply::Replace { reconfigure, .. } => {
                diff.full_reloads = 1;
                diff.reloaded_items = reconfigure.len();
            }
        }
        *self.0.sections.borrow_mut() = outline::sections(&next);
        *self.0.model.borrow_mut() = next;
        list::apply(&self.0, &self.views().list, apply);

        let selected = self.0.selected.borrow().clone();
        if let Some(id) = selected {
            let key = self.0.model.borrow().key_for_id(&id);
            match key {
                Some(key) => self.0.retitle(key),
                None => self.set_selected(None),
            }
        }
        diff
    }

    pub fn set_selected(&self, id: Option<&str>) {
        let key = id.and_then(|id| self.0.model.borrow().key_for_id(id));
        let id = key.and_then(|key| self.0.model.borrow().id_for(key));
        *self.0.selected.borrow_mut() = id;
        match key {
            Some(key) => {
                self.0.retitle(key);
                list::select(&self.views().list, key);
                self.0.show(true);
            }
            None => self.0.show(false),
        }
    }

    pub fn selected(&self) -> Option<SharedString> {
        self.0.selected.borrow().clone()
    }

    pub fn set_expanded(&self, id: &str, expanded: bool) {
        let Some(key) = self.0.model.borrow().key_for_id(id) else {
            return;
        };
        self.0.expanded.borrow_mut().insert(key, expanded);
        list::expand(&self.0, &self.views().list, key, expanded);
    }

    pub fn is_expanded(&self, id: &str) -> bool {
        let model = self.0.model.borrow();
        let Some(node) = model.key_for_id(id).and_then(|key| model.node(key)) else {
            return self.0.expand_groups.get();
        };
        self.0.is_expanded(node.key, node.group)
    }

    pub fn set_expand_groups(&self, expand: bool) {
        self.0.expand_groups.set(expand);
        list::apply(
            &self.0,
            &self.views().list,
            outline::Apply::Replace {
                animate: true,
                reconfigure: Vec::new(),
            },
        );
    }

    pub fn scroll_offset(&self) -> f32 {
        let view = self.views().list.collection();
        let offset = view.contentOffset().y + view.adjustedContentInset().top;
        offset as f32
    }

    pub fn scroll_to(&self, offset: f32) {
        let view = self.views().list.collection();
        let top = view.adjustedContentInset().top;
        view.setContentOffset(CGPoint::new(
            view.contentOffset().x,
            f64::from(offset) - top,
        ));
    }

    /// A person asked to go back from the keyboard.
    pub fn back(&self) {
        if self.0.content_goes_back() {
            return;
        }
        let op = self.0.navigator.borrow_mut().back();
        if let Some(op) = op {
            self.0.begin(op);
        }
    }

    /// Pushes the content's page over the list, or pops back to it, as a selection does.
    pub fn show_content(&self, shown: bool) {
        if self.0.hidden.get() {
            return;
        }
        self.0.show(shown);
    }

    pub fn is_showing_content(&self) -> bool {
        self.0.navigator.borrow().is_pushed()
    }

    /// Hides the list and the bar, the content's page filling the window with no way back, as a
    /// first-run welcome does; `false` brings the list's navigation back.
    pub fn set_hidden(&self, hidden: bool) {
        if self.0.hidden.replace(hidden) == hidden {
            return;
        }
        let views = self.views();
        views.nav.setNavigationBarHidden_animated(hidden, false);
        views.detail.navigationItem().setHidesBackButton(hidden);
        if hidden {
            // Straight to the page, without a push: the list never shows.
            self.0.navigator.borrow_mut().restore(true);
            let stack: [&UIViewController; 2] = [views.list.as_ref(), &views.detail];
            views
                .nav
                .setViewControllers_animated(&NSArray::from_slice(&stack), false);
        }
        self.0.ask_frame();
    }

    pub fn is_hidden(&self) -> bool {
        self.0.hidden.get()
    }

    pub fn set_content_back(&self, can_go_back: bool) {
        self.0.content_back.set(can_go_back);
    }

    pub fn on_content_back(&self, handler: Rc<dyn Fn(&mut Window, &mut App)>) {
        *self.0.on_content_back.borrow_mut() = Some(handler);
    }

    pub fn set_root_title(&self, title: Option<SharedString>) {
        if *self.0.root_title.borrow() == title {
            return;
        }
        let item = self.views().list.navigationItem();
        item.setTitle(title.as_deref().map(NSString::from_str).as_deref());
        *self.0.root_title.borrow_mut() = title;
    }

    pub fn on_select(&self, handler: SelectHandler) {
        *self.0.on_select.borrow_mut() = Some(handler);
    }

    pub fn on_menu(&self, entries: MenuEntries, picked: MenuPicked) {
        *self.0.on_menu.borrow_mut() = Some((entries, picked));
    }

    /// Puts a search field in the list's navigation bar the first time, and sends its text to
    /// `handler` a turn after each change; ending the search sends an empty query.
    pub fn on_search(&self, handler: SearchHandler) {
        *self.0.on_search.borrow_mut() = Some(handler);
        let shared = &self.0;
        shared.search.get_or_init(|| {
            let mtm = shared.mtm;
            let search = UISearchController::initWithSearchResultsController(
                UISearchController::alloc(mtm),
                None,
            );
            // The list itself shows the results as the app filters it, as Settings does.
            search.setObscuresBackgroundDuringPresentation(false);
            let updater = SearchUpdater::new(mtm, Rc::downgrade(shared));
            search.setSearchResultsUpdater(Some(ProtocolObject::from_ref(&*updater)));
            let list = &shared.views().list;
            // A pushed page covers the search bar instead of showing under it.
            list.setDefinesPresentationContext(true);
            list.navigationItem().setSearchController(Some(&search));
            (search, updater)
        });
    }

    pub fn on_expand(&self, handler: ExpandHandler) {
        *self.0.on_expand.borrow_mut() = Some(handler);
    }

    pub fn expands_groups(&self) -> bool {
        self.0.expand_groups.get()
    }

    pub fn is_rtl(&self) -> bool {
        self.0.rtl
    }

    /// Where GPUI's page starts below the bar, once a pushed page has measured it.
    pub fn content_top(&self) -> Option<f32> {
        self.0.content_top.get()
    }

    /// Advances the move and scrubs UIKit to it. Returns how far the page has come in, and
    /// whether to cross-fade rather than slide.
    pub fn step(&self, window: &Window) -> (f32, bool) {
        let shared = &self.0;
        shared.presented.set(true);
        shared.frame_asked.set(false);
        let views = self.views();
        if views
            .gpui
            .subviews()
            .lastObject()
            .is_none_or(|last| !ptr::eq(&*last, (*views.container).as_ref()))
        {
            views.gpui.bringSubviewToFront(&views.container);
        }

        let Frame {
            percent,
            end,
            shown,
            moving,
        } = shared.navigator.borrow_mut().frame(Instant::now());
        // Cloned out: finishing or cancelling calls back into the delegate, which sets this slot.
        let interaction = shared.interaction.borrow().clone();
        if let Some(interaction) = interaction {
            if let Some(percent) = percent {
                interaction.updateInteractiveTransition(f64::from(percent));
            }
            match end {
                Some(true) => interaction.finishInteractiveTransition(),
                Some(false) => interaction.cancelInteractiveTransition(),
                None => {}
            }
        }
        if moving {
            window.request_animation_frame();
        }

        let at_root = shared.navigator.borrow().is_root();
        if shared.modal.replace(at_root) != at_root {
            views
                .container
                .setAccessibilityViewIsModal(at_root, shared.mtm);
        }
        if let Some(detail) = views.detail.viewIfLoaded().filter(|d| d.window().is_some()) {
            let top = detail.safeAreaInsets().top as f32;
            if top > 0. {
                shared.content_top.set(Some(top));
            }
        }
        (shown, shared.reduced.get())
    }
}

impl Shared {
    fn views(&self) -> &Views {
        self.views
            .get()
            .expect("the navigation's views are built before it is shared")
    }

    pub(super) fn is_expanded(&self, key: u64, group: bool) -> bool {
        self.expanded
            .borrow()
            .get(&key)
            .copied()
            .unwrap_or(group && self.expand_groups.get())
    }

    /// Back while the app's own pages are pushed: the app pops one a turn later instead of
    /// UIKit popping to the list. `false` when Back is the list's.
    fn content_goes_back(&self) -> bool {
        if !self.content_back.get() {
            return false;
        }
        let Some(handler) = self.on_content_back.borrow().clone() else {
            return false;
        };
        defer(&self.cx, move |window, cx| {
            handler(window, cx);
            window.refresh();
        });
        true
    }

    fn retitle(&self, key: u64) {
        let title = self.model.borrow().node(key).map(|node| node.title.clone());
        let item = self.views().detail.navigationItem();
        item.setTitle(title.as_deref().map(NSString::from_str).as_deref());
    }

    fn show(&self, pushed: bool) {
        if !self.presented.get() {
            self.navigator.borrow_mut().restore(pushed);
            let views = self.views();
            let stack: Vec<&UIViewController> = if pushed {
                vec![views.list.as_ref(), &views.detail]
            } else {
                vec![views.list.as_ref()]
            };
            views
                .nav
                .setViewControllers_animated(&NSArray::from_slice(&stack), false);
            return;
        }
        let op = self.navigator.borrow_mut().want(pushed);
        if let Some(op) = op {
            self.begin(op);
        }
    }

    fn begin(&self, op: Op) {
        self.reduced.set(UIAccessibilityIsReduceMotionEnabled());
        let views = self.views();
        match op {
            Op::Push => views.nav.pushViewController_animated(&views.detail, true),
            Op::Pop => {
                self.end_editing();
                let _ = views.nav.popViewControllerAnimated(true);
            }
        }
        self.ask_frame();
    }

    /// The page is leaving: its fields and GPUI's own text input give up the keyboard as it
    /// starts to go, as UIKit's navigation controller ends editing on the page it pops.
    fn end_editing(&self) {
        self.views().gpui.endEditing(true);
    }

    /// A row was tapped: the page pushes at once, and the app hears of it a turn later.
    pub(super) fn row_selected(self: &Rc<Self>, key: u64) {
        let Some(id) = self.model.borrow().id_for(key) else {
            return;
        };
        *self.selected.borrow_mut() = Some(id.clone());
        self.retitle(key);
        self.show(true);
        let handler = self.on_select.borrow().clone();
        let weak = Rc::downgrade(self);
        defer(&self.cx, move |window, cx| {
            if let Some(handler) = handler {
                handler(&Some(id), window, cx);
            }
            if let Some(shared) = weak.upgrade() {
                shared.frame_asked.set(false);
            }
            window.refresh();
        });
    }

    /// The menu a long press on the row under `key` opens: the app's entries for its id, and a
    /// pick that reaches the app a turn later. `None` for a group or when the app has none.
    pub(super) fn row_menu(&self, key: u64) -> Option<(Vec<MenuEntry>, Rc<dyn Fn(usize)>)> {
        let id = {
            let model = self.model.borrow();
            let node = model.node(key).filter(|node| !node.group)?;
            node.id.clone()
        };
        let (entries, picked) = self.on_menu.borrow().clone()?;
        let entries = entries(&id);
        if entries.is_empty() {
            return None;
        }
        let cx = self.cx.clone();
        let pick: Rc<dyn Fn(usize)> = Rc::new(move |index| {
            let (id, picked) = (id.clone(), picked.clone());
            defer(&cx, move |window, cx| picked(&id, index, window, cx));
        });
        Some((entries, pick))
    }

    fn searched(&self, text: SharedString) {
        if *self.query.borrow() == text {
            return;
        }
        *self.query.borrow_mut() = text.clone();
        let Some(handler) = self.on_search.borrow().clone() else {
            return;
        };
        defer(&self.cx, move |window, cx| handler(&text, window, cx));
    }

    pub(super) fn expansion_changed(&self, key: u64, expanded: bool) {
        self.expanded.borrow_mut().insert(key, expanded);
        let Some(id) = self.model.borrow().id_for(key) else {
            return;
        };
        let Some(handler) = self.on_expand.borrow().clone() else {
            return;
        };
        defer(&self.cx, move |window, cx| {
            handler(&SidebarExpand { id, expanded }, window, cx)
        });
    }

    /// Asks GPUI for a frame from a UIKit callback, once until it draws.
    fn ask_frame(&self) {
        if self.frame_asked.replace(true) {
            return;
        }
        defer(&self.cx, |window, _| window.refresh());
    }

    fn transition_ended(self: &Rc<Self>, completed: bool) {
        *self.interaction.borrow_mut() = None;
        let (ended, next) = self.navigator.borrow_mut().transition_ended(completed);
        let left = ended
            == Some(Ended {
                pushed: false,
                by_person: true,
            });
        if left && self.selected.borrow_mut().take().is_some() {
            let handler = self.on_select.borrow().clone();
            if let Some(handler) = handler {
                defer(&self.cx, move |window, cx| handler(&None, window, cx));
            }
        }
        if let Some(op) = next {
            self.begin(op);
        }
        self.ask_frame();
    }

    fn touch_policy(&self) -> Touches {
        let navigator = self.navigator.borrow();
        if navigator.is_root() {
            Touches::All
        } else if navigator.is_pushed() {
            Touches::Bar
        } else {
            Touches::None
        }
    }

    fn edge_pan(&self, gesture: &UIScreenEdgePanGestureRecognizer) {
        let Some(view) = gesture.view() else {
            return;
        };
        let width = view.bounds().size.width.max(1.);
        let sign = if self.rtl { -1. } else { 1. };
        let progress = (sign * gesture.translationInView(Some(&view)).x / width) as f32;
        let velocity = (sign * gesture.velocityInView(Some(&view)).x / width) as f32;
        let state = gesture.state();
        if state == UIGestureRecognizerState::Began {
            if self.navigator.borrow_mut().drag_began() {
                self.begin(Op::Pop);
            }
        } else if state == UIGestureRecognizerState::Changed {
            self.navigator.borrow_mut().drag_moved(progress, velocity);
        } else if state == UIGestureRecognizerState::Ended {
            let mut navigator = self.navigator.borrow_mut();
            navigator.drag_moved(progress, velocity);
            navigator.drag_ended(false);
        } else if state == UIGestureRecognizerState::Cancelled
            || state == UIGestureRecognizerState::Failed
        {
            self.navigator.borrow_mut().drag_ended(true);
        }
        self.ask_frame();
    }

    fn animate(
        self: &Rc<Self>,
        context: &ProtocolObject<dyn UIViewControllerContextTransitioning>,
    ) {
        let mtm = self.mtm;
        let views = self.views();
        let container = context.containerView();
        // SAFETY: the keys are UIKit's own constants for this context.
        let (from_vc, to_vc, from, to) = unsafe {
            (
                context.viewControllerForKey(UITransitionContextFromViewControllerKey),
                context.viewControllerForKey(UITransitionContextToViewControllerKey),
                context.viewForKey(UITransitionContextFromViewKey),
                context.viewForKey(UITransitionContextToViewKey),
            )
        };
        let (Some(from_vc), Some(to_vc)) = (from_vc, to_vc) else {
            context.completeTransition(true);
            return;
        };
        let from = from.or_else(|| from_vc.view());
        let to = to.or_else(|| to_vc.view());
        let (Some(from), Some(to)) = (from, to) else {
            context.completeTransition(true);
            return;
        };
        let push = ptr::eq(&*to_vc, &*views.detail);
        to.setFrame(context.finalFrameForViewController(&to_vc));
        let list = if push {
            container.addSubview(&to);
            from.clone()
        } else {
            container.insertSubview_belowSubview(&to, &from);
            to.clone()
        };

        let bounds = container.bounds();
        let width = bounds.size.width;
        let reduced = self.reduced.get();
        let rtl = self.rtl;
        let sign = if rtl { -1. } else { 1. };
        let away = translation(-sign * f64::from(PARALLAX) * width);
        let list_bounds = list.bounds();
        let mask_frame = move |shown: f64| {
            let visible = width * (1. - (1. - f64::from(PARALLAX)) * shown);
            let x = if rtl { width - visible } else { 0. };
            CGRect::new(
                CGPoint::new(list_bounds.origin.x + x, list_bounds.origin.y),
                CGSize::new(visible, list_bounds.size.height),
            )
        };
        let height = bounds.size.height;
        let dim_frame = move |shown: f64| {
            let visible = width * (1. - shown);
            let x = if rtl { width - visible } else { 0. };
            CGRect::new(CGPoint::new(x, 0.), CGSize::new(visible, height))
        };

        let mask =
            UIView::initWithFrame(UIView::alloc(mtm), mask_frame(if push { 0. } else { 1. }));
        mask.setBackgroundColor(Some(&UIColor::blackColor()));
        let dim = UIView::initWithFrame(UIView::alloc(mtm), dim_frame(if push { 0. } else { 1. }));
        dim.setBackgroundColor(Some(&UIColor::blackColor()));
        dim.setUserInteractionEnabled(false);
        if reduced {
            list.setAlpha(if push { 1. } else { 0. });
        } else {
            list.setMaskView(Some(&mask));
            container.insertSubview_aboveSubview(&dim, &list);
            dim.setAlpha(if push { 0. } else { DIM });
            list.setTransform(if push { identity() } else { away });
        }

        let animations = {
            let (list, mask, dim) = (list.clone(), mask.clone(), dim.clone());
            RcBlock::new(move || {
                let end = if push { 1. } else { 0. };
                if reduced {
                    list.setAlpha(1. - end);
                } else {
                    list.setTransform(if push { away } else { identity() });
                    mask.setFrame(mask_frame(end));
                    dim.setFrame(dim_frame(end));
                    dim.setAlpha(end * DIM);
                }
            })
        };
        let completion = {
            let weak = Rc::downgrade(self);
            let context = context.retain();
            RcBlock::new(move |_: Bool| {
                guard(|| {
                    list.setMaskView(None);
                    list.setTransform(identity());
                    list.setAlpha(1.);
                    dim.removeFromSuperview();
                    let cancelled = context.transitionWasCancelled();
                    context.completeTransition(!cancelled);
                    if let Some(shared) = weak.upgrade() {
                        shared.transition_ended(!cancelled);
                    }
                })
            })
        };
        UIView::animateWithDuration_delay_options_animations_completion(
            NOMINAL,
            0.,
            UIViewAnimationOptions::CurveLinear,
            &animations,
            Some(&completion),
            mtm,
        );
    }
}

fn identity() -> CGAffineTransform {
    translation(0.)
}

fn translation(x: f64) -> CGAffineTransform {
    CGAffineTransform {
        a: 1.,
        b: 0.,
        c: 0.,
        d: 1.,
        tx: x,
        ty: 0.,
    }
}

enum Touches {
    All,
    Bar,
    None,
}

fn build(shared: &Rc<Shared>, window: &Window, gpui: Retained<UIView>) -> Views {
    let mtm = shared.mtm;
    let weak = Rc::downgrade(shared);

    let list = list::build(shared);
    list.navigationItem()
        .setLargeTitleDisplayMode(UINavigationItemLargeTitleDisplayMode::Always);

    let detail = UIViewController::new(mtm);
    if let Some(view) = detail.view() {
        view.setBackgroundColor(Some(&UIColor::clearColor()));
    }
    detail
        .navigationItem()
        .setLargeTitleDisplayMode(UINavigationItemLargeTitleDisplayMode::Never);
    // Back ends editing before UIKit starts the pop, so the keyboard leaves with the page.
    let back = {
        let weak = weak.clone();
        RcBlock::new(move |_: NonNull<UIAction>| {
            guard(|| {
                if let Some(shared) = weak.upgrade() {
                    if shared.content_goes_back() {
                        return;
                    }
                    shared.end_editing();
                    let _ = shared.views().nav.popViewControllerAnimated(true);
                }
            })
        })
    };
    // SAFETY: the block is valid for the call, and UIKit copies it into the action.
    let back = unsafe { UIAction::actionWithHandler(RcBlock::as_ptr(&back), mtm) };
    detail.navigationItem().setBackAction(Some(&back));

    let nav = UINavigationController::initWithRootViewController(
        UINavigationController::alloc(mtm),
        &list,
    );
    nav.navigationBar().setPrefersLargeTitles(true);
    if let Some(pop) = nav.interactivePopGestureRecognizer() {
        pop.setEnabled(false);
    }
    let delegate = NavDelegate::new(mtm, weak.clone());
    // SAFETY: the delegate is weak in UIKit and kept alive in `Views` as long as `nav`.
    unsafe { nav.setDelegate(Some(ProtocolObject::from_ref(&*delegate))) };

    let container = NavContainer::new(mtm, weak.clone(), gpui.bounds());
    container.setAutoresizingMask(
        UIViewAutoresizing::FlexibleWidth | UIViewAutoresizing::FlexibleHeight,
    );
    let parent = gpui_controller(window);
    parent.addChildViewController(&nav);
    if let Some(view) = nav.view() {
        view.setFrame(container.bounds());
        view.setAutoresizingMask(
            UIViewAutoresizing::FlexibleWidth | UIViewAutoresizing::FlexibleHeight,
        );
        view.setBackgroundColor(Some(&UIColor::clearColor()));
        container.addSubview(&view);
    }
    gpui.addSubview(&container);
    nav.didMoveToParentViewController(Some(&parent));

    let edge_target = EdgeTarget::new(mtm, weak);
    // SAFETY: `pan:` takes the recognizer, and the target outlives it in `Views`.
    let edge = unsafe {
        UIScreenEdgePanGestureRecognizer::initWithTarget_action(
            UIScreenEdgePanGestureRecognizer::alloc(mtm),
            Some(&edge_target),
            Some(sel!(pan:)),
        )
    };
    edge.setEdges(if shared.rtl {
        UIRectEdge::Right
    } else {
        UIRectEdge::Left
    });
    edge.setDelegate(Some(ProtocolObject::from_ref(&*edge_target)));
    gpui.addGestureRecognizer(&edge);

    Views {
        gpui,
        container,
        nav,
        list,
        detail,
        _delegate: delegate,
        _edge: edge,
        _edge_target: edge_target,
    }
}

impl Drop for Views {
    fn drop(&mut self) {
        self.gpui.removeGestureRecognizer(&self._edge);
        self.nav.willMoveToParentViewController(None);
        self.container.removeFromSuperview();
        self.nav.removeFromParentViewController();
    }
}

define_class!(
    /// Reads the search field's text as it changes; the app hears it a turn later.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NGSidebarSearch"]
    #[ivars = Weak<Shared>]
    struct SearchUpdater;

    unsafe impl NSObjectProtocol for SearchUpdater {}

    unsafe impl UISearchResultsUpdating for SearchUpdater {
        #[unsafe(method(updateSearchResultsForSearchController:))]
        fn update(&self, search: &UISearchController) {
            guard(|| {
                let Some(shared) = self.ivars().upgrade() else {
                    return;
                };
                let text = if search.isActive() {
                    search
                        .searchBar()
                        .text()
                        .map(|text| SharedString::from(text.to_string()))
                        .unwrap_or_default()
                } else {
                    SharedString::default()
                };
                shared.searched(text);
            })
        }
    }
);

impl SearchUpdater {
    fn new(mtm: MainThreadMarker, shared: Weak<Shared>) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(shared);
        // SAFETY: NSObject's designated initializer.
        unsafe { msg_send![super(this), init] }
    }
}

define_class!(
    /// Holds the navigation controller over GPUI: at the root list every touch is UIKit's; with a
    /// page pushed only the bar's are, and the rest fall through to GPUI; mid-transition none land.
    #[unsafe(super(UIView, UIResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NGNavigationContainer"]
    #[ivars = Weak<Shared>]
    struct NavContainer;

    impl NavContainer {
        #[unsafe(method(hitTest:withEvent:))]
        fn hit_test(&self, point: CGPoint, event: *mut UIEvent) -> *mut UIView {
            // SAFETY: forwards UIKit's own arguments to the superclass implementation.
            let hit: *mut UIView = unsafe { msg_send![super(self), hitTest: point, withEvent: event] };
            guard(|| {
                let Some(shared) = self.ivars().upgrade() else {
                    return hit;
                };
                // SAFETY: UIKit returned a live view or null.
                let Some(view) = (unsafe { hit.as_ref() }) else {
                    return hit;
                };
                match shared.touch_policy() {
                    Touches::All => hit,
                    Touches::Bar => {
                        let bar = shared.views().nav.navigationBar();
                        if view.isDescendantOfView(&bar) { hit } else { ptr::null_mut() }
                    }
                    Touches::None => ptr::from_ref(self).cast_mut().cast(),
                }
            })
        }
    }
);

impl NavContainer {
    fn new(mtm: MainThreadMarker, shared: Weak<Shared>, frame: CGRect) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(shared);
        // SAFETY: `initWithFrame:` is UIView's designated initializer.
        unsafe { msg_send![super(this), initWithFrame: frame] }
    }
}

define_class!(
    /// The navigation controller's delegate and its push and pop animator.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NGNavigationDelegate"]
    #[ivars = Weak<Shared>]
    struct NavDelegate;

    unsafe impl NSObjectProtocol for NavDelegate {}

    unsafe impl UINavigationControllerDelegate for NavDelegate {
        #[unsafe(method_id(navigationController:animationControllerForOperation:fromViewController:toViewController:))]
        fn animation_controller(
            &self,
            _nav: &UINavigationController,
            operation: UINavigationControllerOperation,
            _from: &UIViewController,
            _to: &UIViewController,
        ) -> Option<Retained<ProtocolObject<dyn UIViewControllerAnimatedTransitioning>>> {
            guard(|| {
                let shared = self.ivars().upgrade()?;
                if operation == UINavigationControllerOperation::Pop {
                    let mut navigator = shared.navigator.borrow_mut();
                    if navigator.is_pushed() {
                        navigator.uikit_popped();
                        drop(navigator);
                        shared.reduced.set(UIAccessibilityIsReduceMotionEnabled());
                        shared.ask_frame();
                    }
                }
                Some(ProtocolObject::from_retained(self.retain()))
            })
        }

        #[unsafe(method_id(navigationController:interactionControllerForAnimationController:))]
        fn interaction_controller(
            &self,
            _nav: &UINavigationController,
            _animator: &ProtocolObject<dyn UIViewControllerAnimatedTransitioning>,
        ) -> Option<Retained<ProtocolObject<dyn UIViewControllerInteractiveTransitioning>>> {
            guard(|| {
                let shared = self.ivars().upgrade()?;
                let interaction = UIPercentDrivenInteractiveTransition::new(shared.mtm);
                *shared.interaction.borrow_mut() = Some(interaction.clone());
                Some(ProtocolObject::from_retained(interaction))
            })
        }
    }

    unsafe impl UIViewControllerAnimatedTransitioning for NavDelegate {
        #[unsafe(method(transitionDuration:))]
        fn transition_duration(
            &self,
            _context: Option<&ProtocolObject<dyn UIViewControllerContextTransitioning>>,
        ) -> NSTimeInterval {
            NOMINAL
        }

        #[unsafe(method(animateTransition:))]
        fn animate_transition(
            &self,
            context: &ProtocolObject<dyn UIViewControllerContextTransitioning>,
        ) {
            guard(|| {
                match self.ivars().upgrade() {
                    Some(shared) => shared.animate(context),
                    None => context.completeTransition(true),
                }
            })
        }
    }
);

impl NavDelegate {
    fn new(mtm: MainThreadMarker, shared: Weak<Shared>) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(shared);
        // SAFETY: NSObject's `init`.
        unsafe { msg_send![super(this), init] }
    }
}

define_class!(
    /// The edge swipe back: tracks the finger and releases with its velocity.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NGNavigationEdge"]
    #[ivars = Weak<Shared>]
    struct EdgeTarget;

    unsafe impl NSObjectProtocol for EdgeTarget {}

    unsafe impl UIGestureRecognizerDelegate for EdgeTarget {
        #[unsafe(method(gestureRecognizerShouldBegin:))]
        fn should_begin(&self, _gesture: &UIGestureRecognizer) -> bool {
            guard(|| {
                let Some(shared) = self.ivars().upgrade() else {
                    return false;
                };
                if shared.hidden.get() || !shared.navigator.borrow().is_pushed() {
                    return false;
                }
                // The edge swipe pops the app's own page first, as its back button does.
                !shared.content_goes_back()
            })
        }
    }

    impl EdgeTarget {
        #[unsafe(method(pan:))]
        fn pan(&self, gesture: &UIScreenEdgePanGestureRecognizer) {
            guard(|| {
                if let Some(shared) = self.ivars().upgrade() {
                    shared.edge_pan(gesture);
                }
            })
        }
    }
);

impl EdgeTarget {
    fn new(mtm: MainThreadMarker, shared: Weak<Shared>) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(shared);
        // SAFETY: NSObject's `init`.
        unsafe { msg_send![super(this), init] }
    }
}
