//! VoiceOver for GPUI-drawn content: GPUI's AccessKit tree as `UIAccessibilityElement`s.
//!
//! The GPUI view is an accessibility container, not an element. Its elements are the root's
//! filtered children, interleaved in reading order with the hosted UIKit views it carries, so
//! VoiceOver reads a form row's GPUI title, then its UIKit switch. Nested GPUI containers (a list,
//! a group) hold only GPUI nodes. Elements are created lazily, one per node, kept while the node
//! lives, and answer every query from the current tree, so frames follow scrolling without any
//! notification. Layout and screen-change notifications are posted only when what VoiceOver
//! would read changed, never for a move alone.
//!
//! The tree is built only while an assistive technology asks for it: the first query activates
//! GPUI's tree, and VoiceOver and Switch Control both turning off deactivates it, as does a
//! quiet spell with no queries while neither runs (a one-off inspection, a UI test).
//!
//! The root's element array is built once and kept until the tree, the hosted views or the
//! view's layout change: UIKit asks for it once per `accessibilityElementAtIndex:`.

use crate::{guard, window::WindowState};
use accesskit_consumer::{FilterResult, Node, NodeId, Tree, TreeChangeHandler, common_filter};
use block2::RcBlock;
use collections::HashMap;
use gpui::{
    A11yCallbacks,
    accesskit::{Action, ActionRequest, Live, Role, Toggled, TreeUpdate},
};
use objc2::{
    ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::{Retained, Weak as ObjcWeak},
    runtime::{AnyClass, AnyObject, NSObjectProtocol, ProtocolObject},
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{
    NSArray, NSBundle, NSNotification, NSNotificationCenter, NSObject, NSString,
};
use objc2_ui_kit::{
    NSObjectUIAccessibility, NSObjectUIAccessibilityContainer,
    UIAccessibilityAnnouncementNotification, UIAccessibilityContainerType,
    UIAccessibilityConvertFrameToScreenCoordinates, UIAccessibilityElement,
    UIAccessibilityExpandedStatus, UIAccessibilityIsSwitchControlRunning,
    UIAccessibilityIsVoiceOverRunning, UIAccessibilityLayoutChangedNotification,
    UIAccessibilityPostNotification, UIAccessibilityScreenChangedNotification,
    UIAccessibilityScrollDirection, UIAccessibilitySwitchControlStatusDidChangeNotification,
    UIAccessibilityTraitAdjustable, UIAccessibilityTraitAllowsDirectInteraction,
    UIAccessibilityTraitButton, UIAccessibilityTraitHeader, UIAccessibilityTraitImage,
    UIAccessibilityTraitLink, UIAccessibilityTraitNone, UIAccessibilityTraitNotEnabled,
    UIAccessibilityTraitSearchField, UIAccessibilityTraitSelected, UIAccessibilityTraitStaticText,
    UIAccessibilityTraitToggleButton, UIAccessibilityTraitUpdatesFrequently, UIAccessibilityTraits,
    UIAccessibilityVoiceOverStatusDidChangeNotification, UIControl, UIScrollView,
    UIUserInterfaceLayoutDirection, UIView,
};
use std::{
    cell::{Cell, RefCell},
    hash::{Hash, Hasher},
    panic::{AssertUnwindSafe, catch_unwind},
    ptr::NonNull,
    rc::{Rc, Weak},
    time::{Duration, Instant},
};

/// With no assistive technology running, the tree goes after this long without a query.
const QUIET: Duration = Duration::from_secs(30);

/// What GPUI's AccessKit tree means to VoiceOver: a node is a leaf element when it has its own
/// action, value or toggle (its label children are folded into its label), a container when it
/// holds focusable nodes or other containers, and otherwise a leaf.
fn element_filter(node: &Node) -> FilterResult {
    let result = common_filter(node);
    if result != FilterResult::Include {
        return result;
    }
    if has_own_semantics(node) {
        return FilterResult::Include;
    }
    let container = node.filtered_children(&common_filter).any(|child| {
        can_be_focused(&child) || child.filtered_children(&common_filter).next().is_some()
    });
    if container {
        FilterResult::ExcludeNode
    } else {
        FilterResult::Include
    }
}

fn has_own_semantics(node: &Node) -> bool {
    const ACTIONS: [Action; 8] = [
        Action::Click,
        Action::Increment,
        Action::Decrement,
        Action::Expand,
        Action::Collapse,
        Action::SetValue,
        Action::ReplaceSelectedText,
        Action::SetTextSelection,
    ];
    ACTIONS
        .iter()
        .any(|action| node.supports_action(*action, &common_filter))
        || node.toggled().is_some()
        || node.has_value()
        || node.numeric_value().is_some()
}

fn can_be_focused(node: &Node) -> bool {
    node.has_label() || node.has_description() || has_own_semantics(node)
}

/// GPUI's static text carries its words as a value; VoiceOver reads a label.
fn text_role(node: &Node) -> bool {
    matches!(node.role(), Role::Label | Role::Heading | Role::Image)
}

fn label(node: &Node) -> Option<String> {
    node.label()
        .or_else(|| text_role(node).then(|| node.value()).flatten())
        .filter(|label| !label.is_empty())
}

fn value(node: &Node) -> Option<String> {
    if let Some(toggled) = node.toggled() {
        return Some(if toggled == Toggled::False { "0" } else { "1" }.into());
    }
    if text_role(node) && node.label().is_none() {
        return None;
    }
    let value = node
        .value()
        .or_else(|| node.numeric_value().map(format_number))
        .filter(|value| !value.is_empty());
    value.or_else(|| {
        node.is_text_input()
            .then(|| node.placeholder().map(str::to_string))
            .flatten()
    })
}

fn format_number(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        format!("{}", value as i64)
    } else {
        format!("{value}")
    }
}

fn traits(node: &Node) -> UIAccessibilityTraits {
    // SAFETY: the trait constants are immutable UIKit globals.
    unsafe {
        let mut traits = match node.role() {
            Role::Button
            | Role::DefaultButton
            | Role::DisclosureTriangle
            | Role::CheckBox
            | Role::RadioButton
            | Role::Switch
            | Role::MenuItem
            | Role::MenuItemCheckBox
            | Role::MenuItemRadio
            | Role::Tab => UIAccessibilityTraitButton,
            Role::Link => UIAccessibilityTraitLink,
            Role::Image => UIAccessibilityTraitImage,
            Role::Label => UIAccessibilityTraitStaticText,
            Role::Heading => UIAccessibilityTraitHeader,
            Role::Slider | Role::SpinButton => UIAccessibilityTraitAdjustable,
            Role::SearchInput => UIAccessibilityTraitSearchField,
            _ => UIAccessibilityTraitNone,
        };
        if node.supports_increment(&common_filter) || node.supports_decrement(&common_filter) {
            traits |= UIAccessibilityTraitAdjustable;
        }
        if node.is_disabled() {
            traits |= UIAccessibilityTraitNotEnabled;
        }
        if node.toggled().is_some() {
            traits |= UIAccessibilityTraitToggleButton;
        }
        if node.is_selected() == Some(true) {
            traits |= UIAccessibilityTraitSelected;
        }
        if node.role() == Role::ProgressIndicator || node.live() != Live::Off {
            traits |= UIAccessibilityTraitUpdatesFrequently;
        }
        if node.is_touch_transparent() {
            traits |= UIAccessibilityTraitAllowsDirectInteraction;
        }
        traits
    }
}

fn container_type(node: &Node) -> UIAccessibilityContainerType {
    match node.role() {
        Role::Table | Role::Grid | Role::TreeGrid | Role::ListGrid => {
            UIAccessibilityContainerType::DataTable
        }
        Role::List | Role::ListBox | Role::DescriptionList | Role::Tree => {
            UIAccessibilityContainerType::List
        }
        Role::Article
        | Role::Banner
        | Role::Complementary
        | Role::ContentInfo
        | Role::Footer
        | Role::Form
        | Role::Main
        | Role::Navigation
        | Role::Region
        | Role::Search => UIAccessibilityContainerType::Landmark,
        Role::Group | Role::RadioGroup | Role::TabList | Role::Toolbar => {
            UIAccessibilityContainerType::SemanticGroup
        }
        _ => UIAccessibilityContainerType::None,
    }
}

/// What VoiceOver would say about a node, hashed: a change that alters none of this (a move
/// while scrolling) needs no layout notification.
fn spoken_hash(node: &Node) -> u64 {
    let mut hasher = std::hash::DefaultHasher::new();
    node.role().hash(&mut hasher);
    label(node).hash(&mut hasher);
    value(node).hash(&mut hasher);
    traits(node).hash(&mut hasher);
    node.data().is_expanded().hash(&mut hasher);
    element_filter(node).hash(&mut hasher);
    node.filtered_children(&common_filter)
        .map(|child| child.id())
        .for_each(|id| id.hash(&mut hasher));
    hasher.finish()
}

#[derive(Default)]
struct Changes {
    layout: bool,
    removed: Vec<NodeId>,
    announcements: Vec<String>,
}

impl TreeChangeHandler for Changes {
    fn node_added(&mut self, node: &Node) {
        if common_filter(node) != FilterResult::Include {
            return;
        }
        self.layout = true;
        if node.live() != Live::Off
            && let Some(text) = node.value().or_else(|| node.label())
        {
            self.announcements.push(text);
        }
    }

    fn node_updated(&mut self, old: &Node, new: &Node) {
        let (was, is) = (common_filter(old), common_filter(new));
        if was != is {
            self.layout = true;
            return;
        }
        if is != FilterResult::Include {
            return;
        }
        if spoken_hash(old) != spoken_hash(new) {
            self.layout = true;
        }
        if new.live() != Live::Off
            && new.value() != old.value()
            && let Some(text) = new.value()
        {
            self.announcements.push(text);
        }
    }

    fn focus_moved(&mut self, _: Option<&Node>, _: Option<&Node>) {}

    fn node_removed(&mut self, node: &Node) {
        self.removed.push(node.id());
        if common_filter(node) == FilterResult::Include {
            self.layout = true;
        }
    }
}

/// One window's accessibility: GPUI's callbacks, the consumer tree while active, and the
/// elements handed to UIKit.
pub(crate) struct Accessibility {
    window: Weak<WindowState>,
    callbacks: A11yCallbacks,
    tree: RefCell<Option<Tree>>,
    elements: RefCell<HashMap<NodeId, Retained<Element>>>,
    /// The first full tree after activation replaces GPUI's placeholder: VoiceOver should start
    /// over on it.
    awaiting_first_tree: Cell<bool>,
    hosted: Cell<u64>,
    /// The root's elements as last handed to UIKit, until something they depend on changes.
    root: RefCell<Option<Retained<NSArray<NSObject>>>>,
    last_query: Cell<Instant>,
    observers: RefCell<Vec<Retained<ProtocolObject<dyn objc2_foundation::NSObjectProtocol>>>>,
}

impl Accessibility {
    pub(crate) fn new(window: &Rc<WindowState>, callbacks: A11yCallbacks) -> Rc<Self> {
        let this = Rc::new(Self {
            window: Rc::downgrade(window),
            callbacks,
            tree: RefCell::new(None),
            elements: RefCell::new(HashMap::default()),
            awaiting_first_tree: Cell::new(false),
            hosted: Cell::new(0),
            root: RefCell::new(None),
            last_query: Cell::new(Instant::now()),
            observers: RefCell::new(Vec::new()),
        });
        this.observe_status();
        this
    }

    fn observe_status(self: &Rc<Self>) {
        let center = NSNotificationCenter::defaultCenter();
        // SAFETY: reading immutable UIKit constants.
        let names = unsafe {
            [
                UIAccessibilityVoiceOverStatusDidChangeNotification,
                UIAccessibilitySwitchControlStatusDidChangeNotification,
            ]
        };
        let mut observers = Vec::new();
        for name in names {
            let this = Rc::downgrade(self);
            let block = RcBlock::new(move |_: NonNull<NSNotification>| {
                guard(|| {
                    if let Some(this) = this.upgrade()
                        && !UIAccessibilityIsVoiceOverRunning()
                        && !UIAccessibilityIsSwitchControlRunning()
                    {
                        this.deactivate();
                    }
                });
            });
            // SAFETY: UIKit posts these on the main thread and no queue is given, so the block
            // runs there; the token is removed in Drop.
            let token = unsafe {
                center.addObserverForName_object_queue_usingBlock(Some(name), None, None, &block)
            };
            observers.push(token);
        }
        *self.observers.borrow_mut() = observers;
    }

    pub(crate) fn is_active(&self) -> bool {
        self.tree.try_borrow().is_ok_and(|tree| tree.is_some())
    }

    /// An assistive technology asked: build GPUI's tree. GPUI answers with a placeholder root
    /// and draws a full tree on its next frame.
    fn activate(self: &Rc<Self>) {
        self.last_query.set(Instant::now());
        if self.is_active() {
            return;
        }
        let Some(initial) = (self.callbacks.activation)() else {
            return;
        };
        let Some(tree) = build_tree(initial) else {
            return;
        };
        *self.tree.borrow_mut() = Some(tree);
        self.awaiting_first_tree.set(true);
        self.invalidate_root();
        if let Some(window) = self.window.upgrade() {
            window.force_full_frame();
        }
        self.deactivate_when_quiet(QUIET);
    }

    /// Checks after `delay` whether anything still asks; nothing running and no query for
    /// [`QUIET`] turns the tree off.
    fn deactivate_when_quiet(self: &Rc<Self>, delay: Duration) {
        let this = Rc::downgrade(self);
        crate::platform::defer_on_main_after(Some(delay), move |_| {
            let Some(this) = this.upgrade() else { return };
            if !this.is_active() {
                return;
            }
            if UIAccessibilityIsVoiceOverRunning() || UIAccessibilityIsSwitchControlRunning() {
                this.deactivate_when_quiet(QUIET);
                return;
            }
            match QUIET.checked_sub(this.last_query.get().elapsed()) {
                Some(left) if !left.is_zero() => this.deactivate_when_quiet(left),
                _ => this.deactivate(),
            }
        });
    }

    /// The root's elements must be gathered again on the next query.
    pub(crate) fn invalidate_root(&self) {
        self.root.take();
    }

    fn deactivate(&self) {
        let Ok(mut tree) = self.tree.try_borrow_mut() else {
            return;
        };
        if tree.take().is_none() {
            return;
        }
        drop(tree);
        self.invalidate_root();
        self.elements.borrow_mut().clear();
        (self.callbacks.deactivation)();
    }

    pub(crate) fn update(self: &Rc<Self>, update: TreeUpdate) {
        let Ok(mut slot) = self.tree.try_borrow_mut() else {
            return;
        };
        let Some(tree) = slot.as_mut() else {
            return;
        };
        let mut changes = Changes::default();
        let applied = catch_unwind(AssertUnwindSafe(|| {
            tree.update_and_process_changes(update, &mut changes);
        }));
        if applied.is_err() {
            log::error!("accessibility: GPUI sent a tree AccessKit rejects; rebuilding it");
            *slot = None;
            drop(slot);
            self.elements.borrow_mut().clear();
            self.activate();
            return;
        }
        drop(slot);
        self.invalidate_root();
        {
            let mut elements = self.elements.borrow_mut();
            for id in &changes.removed {
                elements.remove(id);
            }
        }
        if self.awaiting_first_tree.replace(false) {
            post(
                // SAFETY: reading an immutable UIKit constant.
                unsafe { UIAccessibilityScreenChangedNotification },
                None,
            );
        } else if changes.layout {
            // SAFETY: reading an immutable UIKit constant.
            post(unsafe { UIAccessibilityLayoutChangedNotification }, None);
        }
        for text in changes.announcements {
            let text = NSString::from_str(&text);
            // SAFETY: reading an immutable UIKit constant; an announcement takes an NSString.
            post(
                unsafe { UIAccessibilityAnnouncementNotification },
                Some(&text),
            );
        }
    }

    /// After a frame that changed hosted UIKit views: posts a layout change if the set of them
    /// VoiceOver can reach changed, so it finds a control that just appeared.
    pub(crate) fn hosted_views_changed(&self, view: &UIView) {
        if !self.is_active() {
            return;
        }
        self.invalidate_root();
        let mut hasher = std::hash::DefaultHasher::new();
        let mut hosted = Vec::new();
        collect_hosted(view, &mut hosted);
        for view in &hosted {
            (Retained::as_ptr(view) as usize).hash(&mut hasher);
        }
        let signature = hasher.finish();
        if self.hosted.replace(signature) != signature {
            // SAFETY: reading an immutable UIKit constant.
            post(unsafe { UIAccessibilityLayoutChangedNotification }, None);
        }
    }

    fn element(self: &Rc<Self>, id: NodeId, mtm: MainThreadMarker) -> Option<Retained<Element>> {
        if let Some(element) = self.elements.borrow().get(&id) {
            return Some(element.clone());
        }
        let window = self.window.upgrade()?;
        let element = Element::new(mtm, Rc::downgrade(self), id, &window.view);
        self.elements.borrow_mut().insert(id, element.clone());
        Some(element)
    }

    fn with_node<R>(&self, id: NodeId, f: impl FnOnce(&Node) -> R) -> Option<R> {
        self.last_query.set(Instant::now());
        let tree = self.tree.try_borrow().ok()?;
        let tree = tree.as_ref()?;
        let node = tree.state().node_by_id(id)?;
        Some(f(&node))
    }

    fn act(&self, id: NodeId, action: Action) -> bool {
        let request = self.with_node(id, |node| {
            let supported = match action {
                Action::Click => node.is_clickable(&common_filter),
                _ => node.supports_action(action, &common_filter),
            };
            supported.then(|| {
                let (target_node, target_tree) = node.locate();
                ActionRequest {
                    action,
                    target_tree,
                    target_node,
                    data: None,
                }
            })
        });
        match request.flatten() {
            Some(request) => {
                (self.callbacks.action)(request);
                true
            }
            None => false,
        }
    }

    /// The root's elements, interleaved with the hosted UIKit views in reading order.
    pub(crate) fn root_elements(self: &Rc<Self>, view: &UIView) -> Retained<NSArray<NSObject>> {
        self.activate();
        if let Some(root) = self.root.borrow().as_ref() {
            return root.clone();
        }
        let root = self.gather_root(view);
        if self.is_active() {
            *self.root.borrow_mut() = Some(root.clone());
        }
        root
    }

    fn gather_root(self: &Rc<Self>, view: &UIView) -> Retained<NSArray<NSObject>> {
        let mtm = MainThreadMarker::from(view);
        let scale = view.contentScaleFactor().max(1.0);
        let mut items: Vec<(CGRect, Retained<NSObject>)> = Vec::new();
        let ids: Vec<(NodeId, CGRect)> = {
            let Ok(tree) = self.tree.try_borrow() else {
                return NSArray::new();
            };
            match tree.as_ref() {
                Some(tree) => tree
                    .state()
                    .root()
                    .filtered_children(&common_filter)
                    .map(|node| (node.id(), local_frame(&node, scale)))
                    .collect(),
                None => Vec::new(),
            }
        };
        for (id, frame) in ids {
            if let Some(element) = self.element(id, mtm) {
                items.push((frame, into_object(element)));
            }
        }
        let mut hosted = Vec::new();
        collect_hosted(view, &mut hosted);
        for hosted in hosted {
            let frame = match hosted.superview() {
                Some(parent) => view.convertRect_fromView(hosted.frame(), Some(&parent)),
                None => hosted.frame(),
            };
            items.push((frame, Retained::into_super(Retained::into_super(hosted))));
        }
        let rtl = view.effectiveUserInterfaceLayoutDirection()
            == UIUserInterfaceLayoutDirection::RightToLeft;
        let order = reading_order(
            &items.iter().map(|(frame, _)| *frame).collect::<Vec<_>>(),
            rtl,
        );
        let objects: Vec<Retained<NSObject>> = order
            .into_iter()
            .map(|index| items[index].1.clone())
            .collect();
        NSArray::from_retained_slice(&objects)
    }
}

impl Drop for Accessibility {
    fn drop(&mut self) {
        let center = NSNotificationCenter::defaultCenter();
        for token in self.observers.take() {
            // SAFETY: the token came from `addObserverForName:object:queue:usingBlock:`.
            unsafe { center.removeObserver(token.as_ref()) };
        }
    }
}

fn build_tree(update: TreeUpdate) -> Option<Tree> {
    catch_unwind(AssertUnwindSafe(|| Tree::new(update, true)))
        .map_err(|_| log::error!("accessibility: GPUI's initial tree was rejected"))
        .ok()
}

fn post(notification: u32, argument: Option<&AnyObject>) {
    // SAFETY: layout and screen changes take nil or an element; announcements take a string.
    unsafe { UIAccessibilityPostNotification(notification, argument) };
}

fn into_object(element: Retained<Element>) -> Retained<NSObject> {
    let element: Retained<UIAccessibilityElement> = Retained::into_super(element);
    Retained::into_super(Retained::into_super(element))
}

/// A node's frame in the GPUI view's coordinates (points). AccessKit bounds are device pixels.
fn local_frame(node: &Node, scale: f64) -> CGRect {
    match node.bounding_box() {
        Some(rect) => CGRect::new(
            CGPoint::new(rect.x0 / scale, rect.y0 / scale),
            CGSize::new(rect.width() / scale, rect.height() / scale),
        ),
        None => CGRect::ZERO,
    }
}

/// The hosted UIKit views VoiceOver should visit, each a whole subtree: a control, a label, a
/// collection view with its cells, a navigation controller's view with its bar and back button.
/// UIKit answers for everything inside them. Only plain wrappers are looked through: `UIView`
/// itself and the app's own views that expose no accessibility of their own (the realizer's
/// clipping and layer containers).
fn collect_hosted(view: &UIView, out: &mut Vec<Retained<UIView>>) {
    let mtm = MainThreadMarker::from(view);
    let main = NSBundle::mainBundle();
    for subview in view.subviews() {
        if subview.isHidden() || subview.alpha() <= 0.01 || subview.accessibilityElementsHidden(mtm)
        {
            continue;
        }
        let class = subview.class();
        let own_class = is_app_class(class, &main);

        let plain = !subview.isAccessibilityElement(mtm)
            && (class == UIView::class()
                || (own_class
                    && !subview.isKindOfClass(UIControl::class())
                    && !subview.isKindOfClass(UIScrollView::class())
                    && subview.accessibilityLabel(mtm).is_none()
                    && subview
                        .accessibilityElements(mtm)
                        .is_none_or(|elements| elements.count() == 0)));
        if plain {
            collect_hosted(&subview, out);
        } else {
            out.push(subview);
        }
    }
}

/// Whether `class` comes from the app's own bundle rather than a system framework, decided once
/// per class: classes are never unloaded.
fn is_app_class(class: &AnyClass, main: &NSBundle) -> bool {
    thread_local! {
        static APP_CLASSES: RefCell<HashMap<usize, bool>> = RefCell::new(HashMap::default());
    }
    let key = std::ptr::from_ref(class) as usize;
    if let Some(known) = APP_CLASSES.with_borrow(|known| known.get(&key).copied()) {
        return known;
    }
    // SAFETY: `class` is the live class of a view, which `bundleForClass:` accepts.
    let own = &*unsafe { NSBundle::bundleForClass(class) } == main;
    APP_CLASSES.with_borrow_mut(|known| known.insert(key, own));
    own
}

/// Indexes of `frames` in reading order: lines from top to bottom, each read from its leading
/// edge. Two frames share a line when they overlap vertically by at least half the taller one,
/// so a row's title and its switch read together while a tall container stands alone.
pub(crate) fn reading_order(frames: &[CGRect], rtl: bool) -> Vec<usize> {
    let mut order: Vec<usize> = (0..frames.len()).collect();
    order.sort_by(|&a, &b| frames[a].origin.y.total_cmp(&frames[b].origin.y));
    let mut lines: Vec<Vec<usize>> = Vec::new();
    for index in order {
        let frame = frames[index];
        let joins = lines.last().is_some_and(|line| {
            let anchor = frames[line[0]];
            let top = frame.origin.y.max(anchor.origin.y);
            let bottom =
                (frame.origin.y + frame.size.height).min(anchor.origin.y + anchor.size.height);
            bottom - top >= 0.5 * frame.size.height.max(anchor.size.height)
        });
        match lines.last_mut() {
            Some(line) if joins => line.push(index),
            _ => lines.push(vec![index]),
        }
    }
    lines
        .into_iter()
        .flat_map(|mut line| {
            line.sort_by(|&a, &b| {
                let (a, b) = (frames[a], frames[b]);
                if rtl {
                    (b.origin.x + b.size.width).total_cmp(&(a.origin.x + a.size.width))
                } else {
                    a.origin.x.total_cmp(&b.origin.x)
                }
            });
            line
        })
        .collect()
}

pub(crate) struct ElementIvars {
    accessibility: Weak<Accessibility>,
    id: NodeId,
    view: ObjcWeak<UIView>,
}

define_class!(
    /// One GPUI AccessKit node. Everything is read from the current tree when UIKit asks.
    // SAFETY: UIAccessibilityElement is meant to be subclassed; this class has no Drop.
    #[unsafe(super(UIAccessibilityElement, objc2_ui_kit::UIResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "GPUIAccessibilityElement"]
    #[ivars = ElementIvars]
    pub(crate) struct Element;

    impl Element {
        #[unsafe(method_id(accessibilityContainer))]
        fn container(&self) -> Option<Retained<AnyObject>> {
            guard(|| self.parent())
        }

        /// The container is computed from the tree; UIKit's stored one would go stale.
        #[unsafe(method(setAccessibilityContainer:))]
        fn set_container(&self, _container: Option<&AnyObject>) {}

        #[unsafe(method(isAccessibilityElement))]
        fn is_element(&self) -> bool {
            guard(|| {
                self.node(|node| element_filter(node) == FilterResult::Include)
                    .unwrap_or(false)
            })
        }

        #[unsafe(method_id(accessibilityLabel))]
        fn label(&self) -> Option<Retained<NSString>> {
            guard(|| self.node(label).flatten().map(|label| NSString::from_str(&label)))
        }

        #[unsafe(method_id(accessibilityValue))]
        fn value(&self) -> Option<Retained<NSString>> {
            guard(|| self.node(value).flatten().map(|value| NSString::from_str(&value)))
        }

        #[unsafe(method_id(accessibilityHint))]
        fn hint(&self) -> Option<Retained<NSString>> {
            guard(|| {
                self.node(|node| node.description())
                    .flatten()
                    .map(|hint| NSString::from_str(&hint))
            })
        }

        #[unsafe(method_id(accessibilityIdentifier))]
        fn identifier(&self) -> Option<Retained<NSString>> {
            guard(|| {
                self.node(|node| node.author_id().map(NSString::from_str))
                    .flatten()
            })
        }

        #[unsafe(method_id(accessibilityLanguage))]
        fn language(&self) -> Option<Retained<NSString>> {
            guard(|| {
                self.node(|node| node.language().map(NSString::from_str))
                    .flatten()
            })
        }

        #[unsafe(method(accessibilityTraits))]
        fn traits(&self) -> UIAccessibilityTraits {
            // SAFETY: reading an immutable UIKit constant.
            guard(|| self.node(traits).unwrap_or(unsafe { UIAccessibilityTraitNone }))
        }

        #[unsafe(method(accessibilityFrame))]
        fn frame(&self) -> CGRect {
            guard(|| {
                let Some(view) = self.ivars().view.load() else {
                    return CGRect::ZERO;
                };
                let scale = view.contentScaleFactor().max(1.0);
                let Some(frame) = self.node(|node| local_frame(node, scale)) else {
                    return CGRect::ZERO;
                };
                UIAccessibilityConvertFrameToScreenCoordinates(frame, &view)
            })
        }

        #[unsafe(method(accessibilityExpandedStatus))]
        fn expanded_status(&self) -> UIAccessibilityExpandedStatus {
            guard(|| match self.node(|node| node.data().is_expanded()).flatten() {
                Some(true) => UIAccessibilityExpandedStatus::Expanded,
                Some(false) => UIAccessibilityExpandedStatus::Collapsed,
                None => UIAccessibilityExpandedStatus::Unsupported,
            })
        }

        #[unsafe(method(accessibilityContainerType))]
        fn container_type(&self) -> UIAccessibilityContainerType {
            guard(|| self.node(container_type).unwrap_or(UIAccessibilityContainerType::None))
        }

        #[unsafe(method_id(accessibilityElements))]
        fn elements(&self) -> Option<Retained<NSArray<NSObject>>> {
            guard(|| self.children())
        }

        /// A double tap: the node's click. Unclickable nodes answer no, and UIKit taps the
        /// activation point, which GPUI receives as a touch.
        #[unsafe(method(accessibilityActivate))]
        fn activate(&self) -> bool {
            guard(|| self.act(Action::Click))
        }

        #[unsafe(method(accessibilityIncrement))]
        fn increment(&self) {
            guard(|| self.act(Action::Increment));
        }

        #[unsafe(method(accessibilityDecrement))]
        fn decrement(&self) {
            guard(|| self.act(Action::Decrement));
        }

        /// UIKit names the direction the scroll bar moves; AccessKit the direction content moves.
        #[unsafe(method(accessibilityScroll:))]
        fn scroll(&self, direction: UIAccessibilityScrollDirection) -> bool {
            let action = match direction {
                UIAccessibilityScrollDirection::Up => Some(Action::ScrollDown),
                UIAccessibilityScrollDirection::Down => Some(Action::ScrollUp),
                UIAccessibilityScrollDirection::Left | UIAccessibilityScrollDirection::Next => {
                    Some(Action::ScrollLeft)
                }
                UIAccessibilityScrollDirection::Right
                | UIAccessibilityScrollDirection::Previous => Some(Action::ScrollRight),
                _ => None,
            };
            guard(|| action.is_some_and(|action| self.act(action)))
        }
    }

    unsafe impl NSObjectProtocol for Element {}
);

impl Element {
    fn new(
        mtm: MainThreadMarker,
        accessibility: Weak<Accessibility>,
        id: NodeId,
        view: &UIView,
    ) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(ElementIvars {
            accessibility,
            id,
            view: ObjcWeak::new(view),
        });
        // SAFETY: `initWithAccessibilityContainer:` is the designated initializer; the view is
        // only the initial container, `accessibilityContainer` reports the real one.
        unsafe { msg_send![super(this), initWithAccessibilityContainer: view] }
    }

    fn node<R>(&self, f: impl FnOnce(&Node) -> R) -> Option<R> {
        self.ivars()
            .accessibility
            .upgrade()?
            .with_node(self.ivars().id, f)
    }

    fn act(&self, action: Action) -> bool {
        self.ivars()
            .accessibility
            .upgrade()
            .is_some_and(|accessibility| accessibility.act(self.ivars().id, action))
    }

    /// The filtered parent's element, or the GPUI view for a child of the root, matching the
    /// arrays the containers return.
    fn parent(&self) -> Option<Retained<AnyObject>> {
        let accessibility = self.ivars().accessibility.upgrade()?;
        let parent = accessibility
            .with_node(self.ivars().id, |node| {
                node.filtered_parent(&common_filter)
                    .filter(|parent| !parent.is_root())
                    .map(|parent| parent.id())
            })
            .flatten();
        match parent {
            Some(parent) => {
                let element = accessibility.element(parent, self.mtm())?;
                Some(Retained::into_super(into_object(element)))
            }
            None => {
                let view = self.ivars().view.load()?;
                Some(Retained::into_super(Retained::into_super(
                    Retained::into_super(view),
                )))
            }
        }
    }

    fn children(&self) -> Option<Retained<NSArray<NSObject>>> {
        let accessibility = self.ivars().accessibility.upgrade()?;
        let ids = accessibility
            .with_node(self.ivars().id, |node| {
                if element_filter(node) == FilterResult::Include {
                    return Vec::new();
                }
                node.filtered_children(&common_filter)
                    .map(|child| child.id())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let objects: Vec<Retained<NSObject>> = ids
            .into_iter()
            .filter_map(|id| accessibility.element(id, self.mtm()))
            .map(into_object)
            .collect();
        Some(NSArray::from_retained_slice(&objects))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f64, y: f64, width: f64, height: f64) -> CGRect {
        CGRect::new(CGPoint::new(x, y), CGSize::new(width, height))
    }

    #[test]
    fn a_rows_title_reads_before_its_switch() {
        let frames = [rect(300., 106., 51., 31.), rect(16., 110., 120., 22.)];
        assert_eq!(reading_order(&frames, false), vec![1, 0]);
    }

    #[test]
    fn rows_read_top_to_bottom() {
        let frames = [rect(16., 200., 100., 44.), rect(16., 100., 100., 44.)];
        assert_eq!(reading_order(&frames, false), vec![1, 0]);
    }

    #[test]
    fn a_tall_container_does_not_swallow_the_rows_beside_it() {
        let frames = [rect(0., 100., 390., 600.), rect(300., 90., 51., 31.)];
        assert_eq!(reading_order(&frames, false), vec![1, 0]);
    }

    #[test]
    fn right_to_left_reads_from_the_right() {
        let frames = [rect(16., 110., 120., 22.), rect(300., 106., 51., 31.)];
        assert_eq!(reading_order(&frames, true), vec![1, 0]);
    }
}
