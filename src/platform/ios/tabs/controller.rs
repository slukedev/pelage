//! The UIKit side of [`NativeNavigation`](super::NativeNavigation): a `UITabBarController` hosted
//! over GPUI's view, each tab a `UINavigationController` of clear page controllers that GPUI
//! draws under. Pushes and pops are interactive transitions scrubbed from GPUI's frame, so the
//! bar and the GPUI-drawn pages land in one commit.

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
use objc2_core_foundation::{CGPoint, CGRect};
use objc2_foundation::{MainThreadMarker, NSArray, NSObject, NSString, NSTimeInterval};
use objc2_ui_kit::{
    NSDirectionalRectEdge, NSObjectUIAccessibility, UIAccessibilityIsReduceMotionEnabled, UIAction,
    UIColor, UIContentSizeCategoryAdjusting, UIEvent, UIFont, UIFontTextStyle, UIGestureRecognizer,
    UIGestureRecognizerDelegate, UIGestureRecognizerState, UIImageView, UILabel,
    UILayoutConstraintAxis, UINavigationController, UINavigationControllerDelegate,
    UINavigationControllerOperation, UIPercentDrivenInteractiveTransition, UIRectEdge, UIResponder,
    UIScreenEdgePanGestureRecognizer, UIScrollView, UISearchController, UISearchResultsUpdating,
    UISearchTab, UIStackView, UIStackViewAlignment, UITab, UITabAccessory, UITabBarController,
    UITabBarControllerDelegate, UITabBarMinimizeBehavior, UITapGestureRecognizer,
    UITransitionContextToViewControllerKey, UITransitionContextToViewKey,
    UIUserInterfaceLayoutDirection, UIView, UIViewAnimationOptions, UIViewAutoresizing,
    UIViewController, UIViewControllerAnimatedTransitioning, UIViewControllerContextTransitioning,
    UIViewControllerInteractiveTransitioning,
};

use super::bar::BarState;
use crate::controls::navigation::{Action, PageBar, Tab, TabAccessory};
use crate::platform::ios::controls::symbol_image;
use crate::platform::ios::host::defer;
use crate::platform::ios::navigation::navigator::{Frame, Op};
use crate::platform::ios::navigation::stack::{Begin, StackNavigator, Visible};
use crate::platform::ios::plan::TextStyle;
use crate::platform::ios::uikit::{gpui_controller, gpui_view, guard};

pub(crate) type TabHandler = Rc<dyn Fn(&SharedString, &mut Window, &mut App)>;
pub(crate) type StackHandler = Rc<dyn Fn(&SharedString, &[SharedString], &mut Window, &mut App)>;
pub(crate) type SearchHandler = Rc<dyn Fn(&SharedString, &mut Window, &mut App)>;

/// The scrubbed animation's nominal length: only its fraction is ever used.
const NOMINAL: NSTimeInterval = 0.5;

/// One tab: its UIKit objects, its pages and where its stack is going.
pub(crate) struct TabState {
    pub(crate) tab: RefCell<Tab>,
    uitab: RefCell<Retained<UITab>>,
    pub(super) nav: Retained<UINavigationController>,
    pages: RefCell<HashMap<SharedString, Retained<UIViewController>>>,
    pub(super) navigator: RefCell<StackNavigator<SharedString>>,
    pub(super) bars: RefCell<HashMap<SharedString, BarState>>,
    /// The tallest bar each page has had: content starts below its expanded large title.
    tops: RefCell<HashMap<SharedString, f32>>,
    interaction: RefCell<Option<Retained<UIPercentDrivenInteractiveTransition>>>,
    _delegate: Retained<NavDelegate>,
}

pub(crate) struct Shared {
    pub(super) mtm: MainThreadMarker,
    pub(super) cx: AsyncWindowContext,
    rtl: bool,
    tabs: RefCell<Vec<Rc<TabState>>>,
    selected: RefCell<Option<SharedString>>,
    on_select: RefCell<Option<TabHandler>>,
    on_stack: RefCell<Option<StackHandler>>,
    on_search: RefCell<Option<SearchHandler>>,
    query: RefCell<SharedString>,
    search: OnceCell<(Retained<UISearchController>, Retained<SearchUpdater>)>,
    accessory: RefCell<Option<AccessoryViews>>,
    accessory_tap: Rc<RefCell<Option<Action>>>,
    minimizes: Cell<bool>,
    reduced: Cell<bool>,
    frame_asked: Cell<bool>,
    insets: Cell<Option<(f32, f32)>>,
    views: OnceCell<Views>,
}

struct AccessoryViews {
    looks: (SharedString, SharedString, Option<SharedString>),
    _accessory: Retained<UITabAccessory>,
    _target: Retained<TapTarget>,
    _tap: Retained<UITapGestureRecognizer>,
}

struct Views {
    gpui: Retained<UIView>,
    container: Retained<TabsContainer>,
    tabs: Retained<UITabBarController>,
    _delegate: Retained<TabsDelegate>,
    edge: Retained<UIScreenEdgePanGestureRecognizer>,
    _edge_target: Retained<EdgeTarget>,
}

impl Shared {
    pub(crate) fn new(window: &mut Window, cx: &mut App) -> Rc<Self> {
        let mtm = MainThreadMarker::new().expect("gpui runs its windows on the main thread");
        let gpui = gpui_view(window);
        let rtl = gpui.effectiveUserInterfaceLayoutDirection()
            == UIUserInterfaceLayoutDirection::RightToLeft;
        let shared = Rc::new(Self {
            mtm,
            cx: window.to_async(cx),
            rtl,
            tabs: RefCell::new(Vec::new()),
            selected: RefCell::new(None),
            on_select: RefCell::new(None),
            on_stack: RefCell::new(None),
            on_search: RefCell::new(None),
            query: RefCell::new(SharedString::default()),
            search: OnceCell::new(),
            accessory: RefCell::new(None),
            accessory_tap: Rc::new(RefCell::new(None)),
            minimizes: Cell::new(true),
            reduced: Cell::new(false),
            frame_asked: Cell::new(false),
            insets: Cell::new(None),
            views: OnceCell::new(),
        });
        let views = build(&shared, window, gpui);
        let _ = shared.views.set(views);
        shared
    }

    fn views(&self) -> &Views {
        self.views
            .get()
            .expect("the tab views are built before they are shared")
    }

    pub(crate) fn is_rtl(&self) -> bool {
        self.rtl
    }

    pub(crate) fn tab(&self, id: &str) -> Option<Rc<TabState>> {
        self.tabs
            .borrow()
            .iter()
            .find(|state| state.tab.borrow().id.as_ref() == id)
            .cloned()
    }

    fn selected_state(&self) -> Option<Rc<TabState>> {
        let selected = self.selected.borrow().clone()?;
        self.tab(&selected)
    }

    pub(crate) fn selected(&self) -> Option<SharedString> {
        self.selected.borrow().clone()
    }

    pub(crate) fn set_tabs(self: &Rc<Self>, tabs: &[Tab]) {
        let old = self.tabs.borrow().clone();
        let same_shape = old.len() == tabs.len()
            && old.iter().zip(tabs).all(|(state, tab)| {
                let held = state.tab.borrow();
                held.id == tab.id && held.search == tab.search
            });
        if same_shape {
            for (state, tab) in old.iter().zip(tabs) {
                if *state.tab.borrow() != *tab {
                    let uitab = state.uitab.borrow().clone();
                    configure_tab(&uitab, tab);
                    *state.tab.borrow_mut() = tab.clone();
                }
            }
            return;
        }
        let next: Vec<Rc<TabState>> = tabs
            .iter()
            .map(
                |tab| match old.iter().find(|state| state.tab.borrow().id == tab.id) {
                    Some(state) if state.tab.borrow().search == tab.search => {
                        configure_tab(&state.uitab.borrow(), tab);
                        *state.tab.borrow_mut() = tab.clone();
                        state.clone()
                    }
                    _ => self.make_tab(tab),
                },
            )
            .collect();
        *self.tabs.borrow_mut() = next.clone();
        let uitabs: Vec<Retained<UITab>> = next
            .iter()
            .map(|state| state.uitab.borrow().clone())
            .collect();
        let refs: Vec<&UITab> = uitabs.iter().map(|tab| &**tab).collect();
        self.views()
            .tabs
            .setTabs_animated(&NSArray::from_slice(&refs), false);

        let selected = self.selected.borrow().clone();
        let keep = selected.filter(|id| next.iter().any(|state| state.tab.borrow().id == *id));
        let id = keep.or_else(|| next.first().map(|state| state.tab.borrow().id.clone()));
        if let Some(id) = id {
            self.select(&id);
        }
    }

    fn make_tab(self: &Rc<Self>, tab: &Tab) -> Rc<TabState> {
        let mtm = self.mtm;
        let root = page_controller(mtm, self, &tab.id, true);
        let nav = UINavigationController::initWithRootViewController(
            UINavigationController::alloc(mtm),
            &root,
        );
        nav.navigationBar().setPrefersLargeTitles(true);
        if let Some(pop) = nav.interactivePopGestureRecognizer() {
            pop.setEnabled(false);
        }
        if let Some(view) = nav.view() {
            view.setBackgroundColor(Some(&UIColor::clearColor()));
        }
        let delegate = NavDelegate::new(mtm, Rc::downgrade(self), tab.id.clone());
        // SAFETY: the delegate is weak in UIKit and kept alive in the tab's state as long as `nav`.
        unsafe { nav.setDelegate(Some(ProtocolObject::from_ref(&*delegate))) };

        let provider = {
            let nav = nav.clone();
            RcBlock::new(move |_: NonNull<UITab>| -> NonNull<UIViewController> {
                NonNull::from(&**nav).cast()
            })
        };
        let title = NSString::from_str(&tab.title);
        let image = symbol_image(&tab.symbol, TextStyle::Body);
        let identifier = NSString::from_str(&tab.id);
        let uitab: Retained<UITab> = if tab.search {
            // SAFETY: the provider returns the tab's navigation controller, kept alive in its
            // state for as long as UIKit holds the tab.
            let search = unsafe {
                UISearchTab::initWithTitle_image_identifier_viewControllerProvider(
                    UISearchTab::alloc(mtm),
                    &title,
                    image.as_deref(),
                    &identifier,
                    Some(&provider),
                )
            };
            search.setAutomaticallyActivatesSearch(true);
            self.attach_search(&root);
            Retained::into_super(search)
        } else {
            // SAFETY: as above.
            unsafe {
                UITab::initWithTitle_image_identifier_viewControllerProvider(
                    UITab::alloc(mtm),
                    &title,
                    image.as_deref(),
                    &identifier,
                    Some(&provider),
                )
            }
        };
        configure_tab(&uitab, tab);
        let mut pages = HashMap::new();
        pages.insert(tab.id.clone(), root);
        Rc::new(TabState {
            tab: RefCell::new(tab.clone()),
            uitab: RefCell::new(uitab),
            nav,
            pages: RefCell::new(pages),
            navigator: RefCell::new(StackNavigator::new(tab.id.clone())),
            bars: RefCell::new(HashMap::new()),
            tops: RefCell::new(HashMap::new()),
            interaction: RefCell::new(None),
            _delegate: delegate,
        })
    }

    fn attach_search(self: &Rc<Self>, root: &UIViewController) {
        let (search, _) = self.search.get_or_init(|| {
            let search = UISearchController::initWithSearchResultsController(
                UISearchController::alloc(self.mtm),
                None,
            );
            // GPUI draws the results on the page itself, as the app filters it.
            search.setObscuresBackgroundDuringPresentation(false);
            let updater = SearchUpdater::new(self.mtm, Rc::downgrade(self));
            search.setSearchResultsUpdater(Some(ProtocolObject::from_ref(&*updater)));
            (search, updater)
        });
        root.setDefinesPresentationContext(true);
        root.navigationItem().setSearchController(Some(search));
    }

    pub(crate) fn select(&self, id: &str) {
        let Some(state) = self.tab(id) else {
            return;
        };
        *self.selected.borrow_mut() = Some(state.tab.borrow().id.clone());
        let uitab = state.uitab.borrow().clone();
        let tabs = &self.views().tabs;
        let current = tabs.selectedTab();
        if current.is_none_or(|current| !ptr::eq(&*current, &*uitab)) {
            tabs.setSelectedTab(Some(&uitab));
        }
        self.ask_frame();
    }

    fn tab_selected(&self, uitab: &UITab) {
        let id = SharedString::from(uitab.identifier().to_string());
        if self.selected.borrow().as_ref() == Some(&id) {
            return;
        }
        self.views().gpui.endEditing(true);
        *self.selected.borrow_mut() = Some(id.clone());
        let handler = self.on_select.borrow().clone();
        defer(&self.cx, move |window, cx| {
            if let Some(handler) = handler {
                handler(&id, window, cx);
            }
            window.refresh();
        });
    }

    pub(crate) fn on_select(&self, handler: TabHandler) {
        *self.on_select.borrow_mut() = Some(handler);
    }

    pub(crate) fn on_stack(&self, handler: StackHandler) {
        *self.on_stack.borrow_mut() = Some(handler);
    }

    pub(crate) fn on_search(&self, handler: SearchHandler) {
        *self.on_search.borrow_mut() = Some(handler);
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

    /// The app's stack for `tab`, root first. Runs at once or after the running transition.
    pub(crate) fn want(self: &Rc<Self>, tab: &str, stack: Vec<SharedString>) {
        let Some(state) = self.tab(tab) else {
            return;
        };
        let on_screen = state
            .nav
            .viewIfLoaded()
            .is_some_and(|view| view.window().is_some());
        if !on_screen && state.navigator.borrow().is_rest() {
            // Nothing to watch move: a tab not yet shown takes its stack at once.
            state.navigator.borrow_mut().restore(stack.clone());
            self.begin(&state, Begin::Replace(stack));
            return;
        }
        let begin = state.navigator.borrow_mut().want(stack);
        if let Some(begin) = begin {
            self.begin(&state, begin);
        }
    }

    pub(crate) fn stack(&self, tab: &str) -> Vec<SharedString> {
        self.tab(tab)
            .map(|state| state.navigator.borrow().wanted().to_vec())
            .unwrap_or_default()
    }

    /// A person asked to go back on the selected tab, from the keyboard or the back button.
    pub(crate) fn back(self: &Rc<Self>) {
        if let Some(state) = self.selected_state() {
            self.back_on(&state);
        }
    }

    fn back_on(self: &Rc<Self>, state: &Rc<TabState>) {
        let begin = state.navigator.borrow_mut().back();
        if let Some(begin) = begin {
            self.begin(state, begin);
        }
    }

    fn begin(self: &Rc<Self>, state: &Rc<TabState>, begin: Begin<SharedString>) {
        let (stack, animated) = match begin {
            Begin::Animate { op, to } => {
                if op == Op::Pop {
                    self.views().gpui.endEditing(true);
                }
                (to, true)
            }
            Begin::Replace(to) => (to, false),
        };
        self.reduced.set(UIAccessibilityIsReduceMotionEnabled());
        let tab = state.tab.borrow().id.clone();
        let controllers: Vec<Retained<UIViewController>> = stack
            .iter()
            .map(|key| self.page(state, &tab, key))
            .collect();
        let refs: Vec<&UIViewController> = controllers.iter().map(|vc| &**vc).collect();
        state
            .nav
            .setViewControllers_animated(&NSArray::from_slice(&refs), animated);
        if !animated {
            self.prune(state);
        }
        self.ask_frame();
    }

    pub(super) fn page(
        self: &Rc<Self>,
        state: &TabState,
        tab: &SharedString,
        key: &SharedString,
    ) -> Retained<UIViewController> {
        if let Some(page) = state.pages.borrow().get(key) {
            return page.clone();
        }
        let page = page_controller(self.mtm, self, tab, false);
        state.pages.borrow_mut().insert(key.clone(), page.clone());
        page
    }

    pub(super) fn page_if_any(
        &self,
        state: &TabState,
        key: &SharedString,
    ) -> Option<Retained<UIViewController>> {
        state.pages.borrow().get(key).cloned()
    }

    /// Lets go of pages no longer in the stack, and their bars.
    fn prune(&self, state: &TabState) {
        let stack = state.navigator.borrow().current().to_vec();
        state
            .pages
            .borrow_mut()
            .retain(|key, _| stack.contains(key));
        state.bars.borrow_mut().retain(|key, _| stack.contains(key));
        state.tops.borrow_mut().retain(|key, _| stack.contains(key));
    }

    fn key_of(state: &TabState, controller: &UIViewController) -> Option<SharedString> {
        state
            .pages
            .borrow()
            .iter()
            .find(|(_, page)| ptr::eq(&***page, controller))
            .map(|(key, _)| key.clone())
    }

    /// Asks GPUI for a frame from a UIKit callback, once until it draws.
    fn ask_frame(&self) {
        if self.frame_asked.replace(true) {
            return;
        }
        defer(&self.cx, |window, _| window.refresh());
    }

    fn transition_ended(self: &Rc<Self>, tab: &SharedString, completed: bool) {
        let Some(state) = self.tab(tab) else {
            return;
        };
        *state.interaction.borrow_mut() = None;
        let (ended, next) = state.navigator.borrow_mut().transition_ended(completed);
        self.prune(&state);
        if let Some(ended) = ended.filter(|ended| ended.by_person) {
            let handler = self.on_stack.borrow().clone();
            if let Some(handler) = handler {
                let tab = tab.clone();
                let pages = ended.stack[1..].to_vec();
                defer(&self.cx, move |window, cx| {
                    handler(&tab, &pages, window, cx)
                });
            }
        }
        if let Some(next) = next {
            self.begin(&state, next);
        }
        self.ask_frame();
    }

    /// Advances every tab's move and scrubs UIKit to it. Returns the selected tab's pages and
    /// whether to cross-fade rather than slide.
    pub(crate) fn step(
        &self,
        window: &Window,
    ) -> Option<(SharedString, Visible<SharedString>, bool)> {
        self.frame_asked.set(false);
        let views = self.views();
        if views
            .gpui
            .subviews()
            .lastObject()
            .is_none_or(|last| !ptr::eq(&*last, (*views.container).as_ref()))
        {
            views.gpui.bringSubviewToFront(&views.container);
        }
        let now = Instant::now();
        let tabs = self.tabs.borrow().clone();
        for state in &tabs {
            let Frame {
                percent,
                end,
                moving,
                ..
            } = state.navigator.borrow_mut().frame(now);
            // Cloned out: finishing or cancelling calls back into the delegate.
            let interaction = state.interaction.borrow().clone();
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
        }
        let state = self.selected_state()?;
        let visible = state.navigator.borrow().visible();
        self.measure(&state, &visible.top);
        let tab = state.tab.borrow().id.clone();
        Some((tab, visible, self.reduced.get()))
    }

    /// Reads the top page's insets: the bar above and the tab bar below.
    fn measure(&self, state: &TabState, key: &SharedString) {
        let Some(view) = self
            .page_if_any(state, key)
            .and_then(|page| page.viewIfLoaded())
            .filter(|view| view.window().is_some())
        else {
            return;
        };
        let insets = view.safeAreaInsets();
        let top = {
            let mut tops = state.tops.borrow_mut();
            let top = tops.entry(key.clone()).or_insert(0.);
            *top = top.max(insets.top as f32);
            *top
        };
        self.insets.set(Some((top, insets.bottom as f32)));
    }

    /// Where content starts below the bar and ends above the tab bar.
    pub(crate) fn insets(&self) -> Option<(f32, f32)> {
        self.insets.get()
    }

    /// A large title changed: the page measures its tallest bar again.
    pub(super) fn forget_top(&self, state: &TabState, key: &SharedString) {
        state.tops.borrow_mut().remove(key);
    }

    pub(crate) fn set_minimizes(&self, minimizes: bool) {
        if self.minimizes.replace(minimizes) == minimizes {
            return;
        }
        self.views()
            .tabs
            .setTabBarMinimizeBehavior(minimize_behavior(minimizes));
    }

    /// The scroll view a page's content scrolls with: the bar's large title collapses and the
    /// tab bar minimizes as it moves.
    pub(crate) fn page_scrolls(&self, tab: &str, key: &str, scroll: &UIScrollView) {
        let Some(state) = self.tab(tab) else {
            return;
        };
        let Some(page) = self.page_if_any(&state, &SharedString::from(key.to_owned())) else {
            return;
        };
        let held = page.contentScrollViewForEdge(NSDirectionalRectEdge::Top);
        if held.is_none_or(|held| !ptr::eq(&*held, scroll)) {
            page.setContentScrollView_forEdge(
                Some(scroll),
                NSDirectionalRectEdge::Top | NSDirectionalRectEdge::Bottom,
            );
        }
        diag_dump(&page, scroll);
    }

    pub(crate) fn set_accessory(&self, accessory: Option<&TabAccessory>) {
        *self.accessory_tap.borrow_mut() = accessory.and_then(|accessory| accessory.on_tap.clone());
        let looks = accessory.map(TabAccessory::looks);
        let held = self
            .accessory
            .borrow()
            .as_ref()
            .map(|views| views.looks.clone());
        if held == looks {
            return;
        }
        let tabs = &self.views().tabs;
        let Some(looks) = looks else {
            *self.accessory.borrow_mut() = None;
            tabs.setBottomAccessory_animated(None, true);
            return;
        };
        let views = accessory_views(self.mtm, &self.cx, &self.accessory_tap, looks);
        tabs.setBottomAccessory_animated(Some(&views._accessory), held.is_none());
        *self.accessory.borrow_mut() = Some(views);
    }

    fn touch_policy(&self) -> Touches {
        match self.selected_state() {
            Some(state) if !state.navigator.borrow().is_rest() => Touches::None,
            Some(state) => {
                let top = state.navigator.borrow().current().last().cloned();
                Touches::Through(top.and_then(|key| self.page_if_any(&state, &key)))
            }
            None => Touches::Through(None),
        }
    }

    fn edge_pan(self: &Rc<Self>, gesture: &UIScreenEdgePanGestureRecognizer) {
        let Some(state) = self.selected_state() else {
            return;
        };
        let Some(view) = gesture.view() else {
            return;
        };
        let width = view.bounds().size.width.max(1.);
        let sign = if self.rtl { -1. } else { 1. };
        let progress = (sign * gesture.translationInView(Some(&view)).x / width) as f32;
        let velocity = (sign * gesture.velocityInView(Some(&view)).x / width) as f32;
        let gesture_state = gesture.state();
        if gesture_state == UIGestureRecognizerState::Began {
            let began = state.navigator.borrow_mut().drag_began();
            if began {
                self.views().gpui.endEditing(true);
                self.reduced.set(UIAccessibilityIsReduceMotionEnabled());
                let _ = state.nav.popViewControllerAnimated(true);
            }
        } else if gesture_state == UIGestureRecognizerState::Changed {
            state.navigator.borrow_mut().drag_moved(progress, velocity);
        } else if gesture_state == UIGestureRecognizerState::Ended {
            let mut navigator = state.navigator.borrow_mut();
            navigator.drag_moved(progress, velocity);
            navigator.drag_ended(false);
        } else if gesture_state == UIGestureRecognizerState::Cancelled
            || gesture_state == UIGestureRecognizerState::Failed
        {
            state.navigator.borrow_mut().drag_ended(true);
        }
        self.ask_frame();
    }

    fn can_swipe_back(&self) -> bool {
        self.selected_state()
            .is_some_and(|state| state.navigator.borrow().can_go_back())
    }

    pub(super) fn apply_bar(self: &Rc<Self>, tab: &str, key: &str, bar: &PageBar) {
        let Some(state) = self.tab(tab) else {
            return;
        };
        let key = SharedString::from(key.to_owned());
        let Some(page) = self.page_if_any(&state, &key) else {
            return;
        };
        super::bar::apply(self, &state, &key, &page, bar);
    }
}

fn minimize_behavior(minimizes: bool) -> UITabBarMinimizeBehavior {
    if minimizes {
        UITabBarMinimizeBehavior::OnScrollDown
    } else {
        UITabBarMinimizeBehavior::Never
    }
}

fn configure_tab(uitab: &UITab, tab: &Tab) {
    uitab.setTitle(&NSString::from_str(&tab.title));
    uitab.setImage(symbol_image(&tab.symbol, TextStyle::Body).as_deref());
    uitab.setBadgeValue(tab.badge.as_deref().map(NSString::from_str).as_deref());
}

/// A clear page GPUI draws under, its back button ending editing before the pop begins.
fn page_controller(
    mtm: MainThreadMarker,
    shared: &Rc<Shared>,
    tab: &SharedString,
    root: bool,
) -> Retained<UIViewController> {
    let page = PageController::new(mtm, Rc::downgrade(shared)).into_super();
    if let Some(view) = page.view() {
        view.setBackgroundColor(Some(&UIColor::clearColor()));
    }
    if root {
        return page;
    }
    let back = {
        let weak = Rc::downgrade(shared);
        let tab = tab.clone();
        RcBlock::new(move |_: NonNull<UIAction>| {
            guard(|| {
                let Some(shared) = weak.upgrade() else {
                    return;
                };
                if let Some(state) = shared.tab(&tab) {
                    shared.back_on(&state);
                }
            })
        })
    };
    // SAFETY: the block is valid for the call, and UIKit copies it into the action.
    let back = unsafe { UIAction::actionWithHandler(RcBlock::as_ptr(&back), mtm) };
    page.navigationItem().setBackAction(Some(&back));
    page
}

fn accessory_views(
    mtm: MainThreadMarker,
    cx: &AsyncWindowContext,
    tap: &Rc<RefCell<Option<Action>>>,
    looks: (SharedString, SharedString, Option<SharedString>),
) -> AccessoryViews {
    let (symbol, title, subtitle) = &looks;
    let icon = UIImageView::initWithImage(
        UIImageView::alloc(mtm),
        symbol_image(symbol, TextStyle::Body).as_deref(),
    );
    icon.setContentHuggingPriority_forAxis(750., UILayoutConstraintAxis::Horizontal);
    let label = |text: &str, style: &UIFontTextStyle, grey: bool| {
        let label = UILabel::new(mtm);
        label.setText(Some(&NSString::from_str(text)));
        // SAFETY: a font and a color, which the label copies.
        unsafe {
            label.setFont(Some(&UIFont::preferredFontForTextStyle(style)));
            if grey {
                label.setTextColor(Some(&UIColor::secondaryLabelColor()));
            }
        }
        label.setAdjustsFontForContentSizeCategory(true);
        label
    };
    // SAFETY: UIKit's text style constants are valid for the process.
    let (headline, footnote) = unsafe {
        (
            objc2_ui_kit::UIFontTextStyleSubheadline,
            objc2_ui_kit::UIFontTextStyleFootnote,
        )
    };
    let mut lines: Vec<Retained<UIView>> =
        vec![Retained::into_super(label(title, headline, false))];
    if let Some(subtitle) = subtitle {
        lines.push(Retained::into_super(label(subtitle, footnote, true)));
    }
    let line_refs: Vec<&UIView> = lines.iter().map(|view| &**view).collect();
    let text = UIStackView::initWithArrangedSubviews(
        UIStackView::alloc(mtm),
        &NSArray::from_slice(&line_refs),
    );
    text.setAxis(UILayoutConstraintAxis::Vertical);
    let row_views: [&UIView; 2] = [&icon, &text];
    let row = UIStackView::initWithArrangedSubviews(
        UIStackView::alloc(mtm),
        &NSArray::from_slice(&row_views),
    );
    row.setAxis(UILayoutConstraintAxis::Horizontal);
    row.setAlignment(UIStackViewAlignment::Center);
    row.setSpacing(12.);
    row.setLayoutMargins(objc2_ui_kit::UIEdgeInsets {
        top: 0.,
        left: 16.,
        bottom: 0.,
        right: 16.,
    });
    row.setLayoutMarginsRelativeArrangement(true);
    row.setAccessibilityLabel(
        Some(&NSString::from_str(&match subtitle {
            Some(subtitle) => format!("{title}, {subtitle}"),
            None => title.to_string(),
        })),
        mtm,
    );
    let target = TapTarget::new(mtm, cx.clone(), tap.clone());
    // SAFETY: `tap:` takes the recognizer, and the target outlives it in `AccessoryViews`.
    let recognizer = unsafe {
        UITapGestureRecognizer::initWithTarget_action(
            UITapGestureRecognizer::alloc(mtm),
            Some(&target),
            Some(sel!(tap:)),
        )
    };
    row.addGestureRecognizer(&recognizer);
    let accessory = UITabAccessory::initWithContentView(UITabAccessory::alloc(mtm), &row);
    AccessoryViews {
        looks,
        _accessory: accessory,
        _target: target,
        _tap: recognizer,
    }
}

enum Touches {
    /// Touches on the top page's clear view fall through to GPUI; the bars keep theirs.
    Through(Option<Retained<UIViewController>>),
    /// Mid-transition no touch lands.
    None,
}

fn build(shared: &Rc<Shared>, window: &Window, gpui: Retained<UIView>) -> Views {
    let mtm = shared.mtm;
    let weak = Rc::downgrade(shared);
    let tabs = UITabBarController::new(mtm);
    tabs.setTabBarMinimizeBehavior(minimize_behavior(true));
    let delegate = TabsDelegate::new(mtm, weak.clone());
    tabs.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));

    let container = TabsContainer::new(mtm, weak.clone(), gpui.bounds());
    container.setAutoresizingMask(
        UIViewAutoresizing::FlexibleWidth | UIViewAutoresizing::FlexibleHeight,
    );
    let parent = gpui_controller(window);
    parent.addChildViewController(&tabs);
    if let Some(view) = tabs.view() {
        view.setFrame(container.bounds());
        view.setAutoresizingMask(
            UIViewAutoresizing::FlexibleWidth | UIViewAutoresizing::FlexibleHeight,
        );
        view.setBackgroundColor(Some(&UIColor::clearColor()));
        container.addSubview(&view);
    }
    gpui.addSubview(&container);
    tabs.didMoveToParentViewController(Some(&parent));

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
        tabs,
        _delegate: delegate,
        edge,
        _edge_target: edge_target,
    }
}

impl Drop for Views {
    fn drop(&mut self) {
        self.gpui.removeGestureRecognizer(&self.edge);
        self.tabs.willMoveToParentViewController(None);
        self.container.removeFromSuperview();
        self.tabs.removeFromParentViewController();
    }
}

fn animate(
    shared: &Rc<Shared>,
    tab: &SharedString,
    context: &ProtocolObject<dyn UIViewControllerContextTransitioning>,
) {
    let container = context.containerView();
    // SAFETY: the keys are UIKit's own constants for this context.
    let (to_vc, to) = unsafe {
        (
            context.viewControllerForKey(UITransitionContextToViewControllerKey),
            context.viewForKey(UITransitionContextToViewKey),
        )
    };
    let Some(to_vc) = to_vc else {
        context.completeTransition(true);
        return;
    };
    let Some(to) = to.or_else(|| to_vc.view()) else {
        context.completeTransition(true);
        return;
    };
    to.setFrame(context.finalFrameForViewController(&to_vc));
    container.addSubview(&to);
    // The pages are clear: GPUI draws them. UIKit needs a running animation to scrub the bar's.
    to.setAlpha(0.);
    let animations = {
        let to = to.clone();
        RcBlock::new(move || to.setAlpha(1.))
    };
    let completion = {
        let weak = Rc::downgrade(shared);
        let tab = tab.clone();
        let context = context.retain();
        RcBlock::new(move |_: Bool| {
            guard(|| {
                to.setAlpha(1.);
                let cancelled = context.transitionWasCancelled();
                context.completeTransition(!cancelled);
                if let Some(shared) = weak.upgrade() {
                    shared.transition_ended(&tab, !cancelled);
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
        shared.mtm,
    );
}

define_class!(
    /// Reads the search tab's field as it changes; the app hears it a turn later.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NGTabsSearch"]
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
    /// Holds the tab bar controller over GPUI: touches on a page's clear view fall through to
    /// GPUI, the bars and the accessory keep theirs, and mid-transition none land.
    #[unsafe(super(UIView, UIResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NGTabsContainer"]
    #[ivars = Weak<Shared>]
    struct TabsContainer;

    impl TabsContainer {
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
                    Touches::None => ptr::from_ref(self).cast_mut().cast(),
                    Touches::Through(page) => {
                        let page = page.and_then(|page| page.viewIfLoaded());
                        let falls = ptr::eq(view, (**self).as_ref())
                            || page.is_some_and(|page| {
                                ptr::eq(view, &*page) || page.isDescendantOfView(view)
                            });
                        if falls { ptr::null_mut() } else { hit }
                    }
                }
            })
        }
    }
);

impl TabsContainer {
    fn new(mtm: MainThreadMarker, shared: Weak<Shared>, frame: CGRect) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(shared);
        // SAFETY: `initWithFrame:` is UIView's designated initializer.
        unsafe { msg_send![super(this), initWithFrame: frame] }
    }
}

define_class!(
    /// A clear page GPUI draws under. Its safe area grows once its bar is laid out, often after
    /// GPUI's last frame, so it asks for another and content starts below the bar.
    #[unsafe(super(UIViewController, UIResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NGTabsPage"]
    #[ivars = Weak<Shared>]
    struct PageController;

    impl PageController {
        #[unsafe(method(viewSafeAreaInsetsDidChange))]
        fn safe_area_changed(&self) {
            // SAFETY: UIKit requires overrides to call the superclass implementation.
            let () = unsafe { msg_send![super(self), viewSafeAreaInsetsDidChange] };
            self.ask_frame();
        }
    }
);

impl PageController {
    fn new(mtm: MainThreadMarker, shared: Weak<Shared>) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(shared);
        // SAFETY: UIViewController's `init` calls its designated initializer with no nib.
        unsafe { msg_send![super(this), init] }
    }

    fn ask_frame(&self) {
        guard(|| {
            if let Some(shared) = self.ivars().upgrade() {
                shared.ask_frame();
            }
        })
    }
}

define_class!(
    /// Hears the person pick a tab.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NGTabsDelegate"]
    #[ivars = Weak<Shared>]
    struct TabsDelegate;

    unsafe impl NSObjectProtocol for TabsDelegate {}

    unsafe impl UITabBarControllerDelegate for TabsDelegate {
        #[unsafe(method(tabBarController:didSelectTab:previousTab:))]
        fn did_select(
            &self,
            _tabs: &UITabBarController,
            selected: &UITab,
            _previous: Option<&UITab>,
        ) {
            guard(|| {
                if let Some(shared) = self.ivars().upgrade() {
                    shared.tab_selected(selected);
                }
            })
        }
    }
);

impl TabsDelegate {
    fn new(mtm: MainThreadMarker, shared: Weak<Shared>) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(shared);
        // SAFETY: NSObject's `init`.
        unsafe { msg_send![super(this), init] }
    }
}

struct NavIvars {
    shared: Weak<Shared>,
    tab: SharedString,
}

define_class!(
    /// A tab's navigation controller delegate and its push and pop animator.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NGTabsNavigationDelegate"]
    #[ivars = NavIvars]
    struct NavDelegate;

    unsafe impl NSObjectProtocol for NavDelegate {}

    unsafe impl UINavigationControllerDelegate for NavDelegate {
        #[unsafe(method_id(navigationController:animationControllerForOperation:fromViewController:toViewController:))]
        fn animation_controller(
            &self,
            _nav: &UINavigationController,
            operation: UINavigationControllerOperation,
            _from: &UIViewController,
            to: &UIViewController,
        ) -> Option<Retained<ProtocolObject<dyn UIViewControllerAnimatedTransitioning>>> {
            guard(|| {
                let ivars = self.ivars();
                let shared = ivars.shared.upgrade()?;
                let state = shared.tab(&ivars.tab)?;
                if operation == UINavigationControllerOperation::Pop
                    && state.navigator.borrow().is_rest()
                {
                    // UIKit popped on its own: the back button's menu of earlier pages.
                    if let Some(key) = Shared::key_of(&state, to) {
                        state.navigator.borrow_mut().uikit_popped(&key);
                        shared.views().gpui.endEditing(true);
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
        ) -> Option<Retained<ProtocolObject<dyn UIViewControllerInteractiveTransitioning>>>
        {
            guard(|| {
                let ivars = self.ivars();
                let shared = ivars.shared.upgrade()?;
                let state = shared.tab(&ivars.tab)?;
                let interaction = UIPercentDrivenInteractiveTransition::new(shared.mtm);
                *state.interaction.borrow_mut() = Some(interaction.clone());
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
                let ivars = self.ivars();
                match ivars.shared.upgrade() {
                    Some(shared) => animate(&shared, &ivars.tab, context),
                    None => context.completeTransition(true),
                }
            })
        }
    }
);

impl NavDelegate {
    fn new(mtm: MainThreadMarker, shared: Weak<Shared>, tab: SharedString) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(NavIvars { shared, tab });
        // SAFETY: NSObject's `init`.
        unsafe { msg_send![super(this), init] }
    }
}

define_class!(
    /// The edge swipe back on the selected tab: tracks the finger and releases with its velocity.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NGTabsEdge"]
    #[ivars = Weak<Shared>]
    struct EdgeTarget;

    unsafe impl NSObjectProtocol for EdgeTarget {}

    unsafe impl UIGestureRecognizerDelegate for EdgeTarget {
        #[unsafe(method(gestureRecognizerShouldBegin:))]
        fn should_begin(&self, _gesture: &UIGestureRecognizer) -> bool {
            guard(|| {
                self.ivars()
                    .upgrade()
                    .is_some_and(|shared| shared.can_swipe_back())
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

struct TapIvars {
    cx: AsyncWindowContext,
    tap: Rc<RefCell<Option<Action>>>,
}

define_class!(
    /// The accessory's tap: the app's latest handler, a turn later.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NGTabsAccessoryTap"]
    #[ivars = TapIvars]
    struct TapTarget;

    unsafe impl NSObjectProtocol for TapTarget {}

    impl TapTarget {
        #[unsafe(method(tap:))]
        fn tap(&self, _gesture: &UITapGestureRecognizer) {
            guard(|| {
                let ivars = self.ivars();
                let Some(handler) = ivars.tap.borrow().clone() else {
                    return;
                };
                defer(&ivars.cx, move |window, cx| handler(window, cx));
            })
        }
    }
);

impl TapTarget {
    fn new(
        mtm: MainThreadMarker,
        cx: AsyncWindowContext,
        tap: Rc<RefCell<Option<Action>>>,
    ) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(TapIvars { cx, tap });
        // SAFETY: NSObject's `init`.
        unsafe { msg_send![super(this), init] }
    }
}

// DIAG: temporary, removed before merge.
fn diag_dump(page: &UIViewController, scroll: &UIScrollView) {
    thread_local! {
        static ARMED: Cell<bool> = const { Cell::new(false) };
    }
    if std::env::var_os("PELAGE_IOS_DIAG").is_none() || ARMED.replace(true) {
        return;
    }
    if std::env::var_os("PELAGE_IOS_EDGE").is_some() {
        if let Some(nav) = page.navigationController() {
            let bar = nav.navigationBar();
            let interaction =
                objc2_ui_kit::UIScrollEdgeElementContainerInteraction::new(page.mtm());
            interaction.setScrollView(Some(scroll));
            interaction.setEdge(UIRectEdge::Top);
            bar.addInteraction(ProtocolObject::from_ref(&*interaction));
            eprintln!("DIAG added edge interaction to {:p}", &*bar);
        }
    }
    if std::env::var_os("PELAGE_IOS_REPARENT").is_some() {
        if let Some(view) = page.view() {
            view.addSubview(scroll);
            eprintln!("DIAG moved the list into the page view {:p}", &*view);
        }
    }
    let page = page.retain();
    let scroll = scroll.retain();
    let block =
        RcBlock::new(move |_: NonNull<objc2_foundation::NSTimer>| diag_print(&page, &scroll));
    // SAFETY: a main-thread timer whose block runs on the main thread.
    let _ = unsafe {
        objc2_foundation::NSTimer::scheduledTimerWithTimeInterval_repeats_block(4., false, &block)
    };
}

fn diag_print(page: &UIViewController, scroll: &UIScrollView) {
    let top = page.contentScrollViewForEdge(NSDirectionalRectEdge::Top);
    let bottom = page.contentScrollViewForEdge(NSDirectionalRectEdge::Bottom);
    eprintln!(
        "DIAG scroll={:p} top={:?} bottom={:?} frame={:?} inset={:?} adjusted={:?} offset={:?} topfx hidden={} style={:?} bottomfx hidden={} style={:?}",
        scroll,
        top.as_ref().map(|v| &**v as *const UIScrollView),
        bottom.as_ref().map(|v| &**v as *const UIScrollView),
        scroll.frame(),
        scroll.contentInset(),
        scroll.adjustedContentInset(),
        scroll.contentOffset(),
        scroll.topEdgeEffect().isHidden(),
        scroll.topEdgeEffect().style(),
        scroll.bottomEdgeEffect().isHidden(),
        scroll.bottomEdgeEffect().style(),
    );
    if let Some(window) = scroll.window() {
        // SAFETY: a debugging method every UIView answers with an NSString.
        let text: Retained<NSString> = unsafe { msg_send![&*window, recursiveDescription] };
        for line in text.to_string().lines() {
            eprintln!("DIAG {line}");
        }
    }
}
