//! Long-press context menus over GPUI content: one `UIContextMenuInteraction` on the window's
//! GPUI view, and a hosted, touch-transparent region view for every element with a menu. The
//! system lifts a snapshot of the region and shows the native `UIMenu` beside it.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ptr::NonNull;
use std::rc::Rc;

use block2::RcBlock;
use gpui::{App, Bounds, Pixels, Window};
use objc2::rc::{Retained, Weak as ObjcWeak};
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send};
use objc2_core_foundation::{CGPoint, CGRect};
use objc2_foundation::{MainThreadMarker, NSArray, NSCopying, NSObject, NSString};
use objc2_ui_kit::{
    UIBezierPath, UIContextMenuConfiguration, UIContextMenuInteraction,
    UIContextMenuInteractionAnimating, UIContextMenuInteractionDelegate, UIEdgeInsets, UIEvent,
    UIInteraction, UIMenu, UIMenuElement, UIPreviewParameters, UIPreviewTarget, UIResponder,
    UITargetedPreview, UIView,
};

use crate::core::menu::MenuEntry;
use crate::core::value::hash_of;
use crate::platform::ios::controls::menu::{Pick, menu_elements};
use crate::platform::ios::host::{Layer, NativeHost};
use crate::platform::ios::uikit::{gpui_view, guard};

/// What a region's menu shows and whom it tells.
struct RegionMenu {
    entries: Vec<MenuEntry>,
    pick: Pick,
    closed: Rc<dyn Fn()>,
}

/// Xored into an element's host key: the channel its menu reports closing on.
pub(crate) const CLOSE_CHANNEL: u64 = 0x6c6f_7365_636c_6f73;

/// Marks `bounds` as opening a menu of `entries` on a long press; `key` is the element's host
/// key. A pick is sent to the handler under `key`, closing to the one under
/// `key ^ CLOSE_CHANNEL`. The menu is rebuilt only when its entries change: a region that
/// follows a scroll only moves.
pub(crate) fn region(
    key: u64,
    bounds: Bounds<Pixels>,
    entries: Vec<MenuEntry>,
    window: &mut Window,
    cx: &mut App,
) {
    install(window);
    let host = NativeHost::get(window, cx);
    let mask = window.content_mask().bounds;
    let view = host.place(key, Layer::Above, bounds, mask, |mtm, _| Region::new(mtm));
    let wanted = hash_of(&entries);
    let ivars = view.ivars();
    if ivars.menu.borrow().is_some() && ivars.entries.get() == wanted {
        return;
    }
    ivars.entries.set(wanted);
    let (send, close) =
        host.with_target(|target| (target.sender(key), target.sender(key ^ CLOSE_CHANNEL)));
    let pick: Pick = Rc::new(move |index| send(Box::new(index) as Box<dyn Any>));
    let closed: Rc<dyn Fn()> = Rc::new(move || close(Box::new(()) as Box<dyn Any>));
    ivars.menu.replace(Some(Rc::new(RegionMenu {
        entries,
        pick,
        closed,
    })));
}

/// A GPUI view's interaction delegate, which the interaction holds only weakly.
struct Installed {
    view: ObjcWeak<UIView>,
    _delegate: Retained<Delegate>,
}

impl Installed {
    fn is_on(&self, key: usize) -> bool {
        self.view
            .load()
            .is_some_and(|view| std::ptr::from_ref::<UIView>(&view) as usize == key)
    }
}

thread_local! {
    /// By view address, each checked against its weak view: a freed view's address can come
    /// back as another window's.
    static INSTALLED: RefCell<HashMap<usize, Installed>> = RefCell::new(HashMap::new());
}

fn install(window: &Window) {
    let view = gpui_view(window);
    let key = std::ptr::from_ref::<UIView>(&view) as usize;
    if INSTALLED.with_borrow(|installed| installed.get(&key).is_some_and(|i| i.is_on(key))) {
        return;
    }
    // Delegates of views that have gone, with their windows.
    let gone: Vec<Installed> = INSTALLED.with_borrow_mut(|installed| {
        let dead: Vec<usize> = installed
            .iter()
            .filter(|(at, held)| !held.is_on(**at))
            .map(|(at, _)| *at)
            .collect();
        dead.iter().filter_map(|at| installed.remove(at)).collect()
    });
    drop(gone);
    let mtm = MainThreadMarker::from(&*view);
    let delegate = Delegate::new(mtm);
    let interaction = UIContextMenuInteraction::initWithDelegate(
        UIContextMenuInteraction::alloc(mtm),
        ProtocolObject::from_ref(&*delegate),
    );
    view.addInteraction(ProtocolObject::from_ref(&*interaction));
    let installed = Installed {
        view: ObjcWeak::from_retained(&view),
        _delegate: delegate,
    };
    INSTALLED.with_borrow_mut(|held| held.insert(key, installed));
}

struct RegionIvars {
    menu: RefCell<Option<Rc<RegionMenu>>>,
    /// The hash of the entries `menu` was built from.
    entries: Cell<u64>,
}

define_class!(
    #[unsafe(super(UIView, UIResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NGMenuRegion"]
    #[ivars = RegionIvars]
    struct Region;

    impl Region {
        #[unsafe(method(hitTest:withEvent:))]
        fn hit_test(&self, _point: CGPoint, _event: *mut UIEvent) -> *mut UIView {
            std::ptr::null_mut()
        }
    }
);

impl Region {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(RegionIvars {
            menu: RefCell::new(None),
            entries: Cell::new(0),
        });
        // SAFETY: `initWithFrame:` is UIView's designated initializer.
        unsafe { msg_send![super(this), initWithFrame: CGRect::ZERO] }
    }
}

/// The frontmost visible region under `point`, in `root`'s coordinates.
fn region_at(root: &UIView, point: CGPoint) -> Option<Retained<Region>> {
    let mut found = None;
    visit(root, root, point, &mut found);
    found
}

fn visit(root: &UIView, view: &UIView, point: CGPoint, found: &mut Option<Retained<Region>>) {
    for child in view.subviews().iter() {
        if child.isHidden() || child.alpha() <= 0.01 {
            continue;
        }
        if let Some(region) = child.downcast_ref::<Region>() {
            let frame = region.convertRect_toView(region.bounds(), Some(root));
            if frame.contains(point) {
                *found = Some(objc2::Message::retain(region));
            }
        }
        visit(root, &child, point, found);
    }
}

trait Contains {
    fn contains(&self, point: CGPoint) -> bool;
}

impl Contains for CGRect {
    fn contains(&self, point: CGPoint) -> bool {
        point.x >= self.origin.x
            && point.y >= self.origin.y
            && point.x < self.origin.x + self.size.width
            && point.y < self.origin.y + self.size.height
    }
}

struct DelegateIvars {
    open: RefCell<Option<ObjcWeak<Region>>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NGContextMenuDelegate"]
    #[ivars = DelegateIvars]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl UIContextMenuInteractionDelegate for Delegate {
        #[unsafe(method_id(contextMenuInteraction:configurationForMenuAtLocation:))]
        fn configuration(
            &self,
            interaction: &UIContextMenuInteraction,
            location: CGPoint,
        ) -> Option<Retained<UIContextMenuConfiguration>> {
            guard(|| self.configure(interaction, location))
        }

        #[unsafe(method_id(contextMenuInteraction:configuration:highlightPreviewForItemWithIdentifier:))]
        fn highlight(
            &self,
            interaction: &UIContextMenuInteraction,
            _configuration: &UIContextMenuConfiguration,
            _identifier: &ProtocolObject<dyn NSCopying>,
        ) -> Option<Retained<UITargetedPreview>> {
            guard(|| self.preview(interaction))
        }

        #[unsafe(method(contextMenuInteraction:willEndForConfiguration:animator:))]
        fn will_end(
            &self,
            _interaction: &UIContextMenuInteraction,
            _configuration: &UIContextMenuConfiguration,
            _animator: Option<&ProtocolObject<dyn UIContextMenuInteractionAnimating>>,
        ) {
            guard(|| {
                let region = self.ivars().open.take().and_then(|weak| weak.load());
                let closed = region
                    .and_then(|region| region.ivars().menu.borrow().clone())
                    .map(|menu| menu.closed.clone());
                if let Some(closed) = closed {
                    closed();
                }
            })
        }
    }
);

impl Delegate {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(DelegateIvars {
            open: RefCell::new(None),
        });
        // SAFETY: NSObject's designated initializer.
        unsafe { msg_send![super(this), init] }
    }

    fn configure(
        &self,
        interaction: &UIContextMenuInteraction,
        location: CGPoint,
    ) -> Option<Retained<UIContextMenuConfiguration>> {
        let root = interaction.view()?;
        let region = region_at(&root, location)?;
        let menu = region.ivars().menu.borrow().clone()?;
        if menu.entries.is_empty() {
            return None;
        }
        self.ivars()
            .open
            .replace(Some(ObjcWeak::from_retained(&region)));
        let mtm = MainThreadMarker::from(self);
        let provider = RcBlock::new(move |_: NonNull<NSArray<UIMenuElement>>| -> *mut UIMenu {
            guard(|| {
                let children = menu_elements(mtm, &menu.entries, 0, &menu.pick);
                Retained::autorelease_return(UIMenu::menuWithChildren(&children, mtm))
            })
        });
        let identifier = NSString::from_str("ng.region");
        // SAFETY: no preview controller, so the system lifts the targeted preview; the action
        // provider block returns an autoreleased menu, as UIKit expects, and is copied by it.
        Some(unsafe {
            UIContextMenuConfiguration::configurationWithIdentifier_previewProvider_actionProvider(
                Some(ProtocolObject::from_ref(&*identifier)),
                std::ptr::null_mut(),
                RcBlock::as_ptr(&provider),
                mtm,
            )
        })
    }

    /// A snapshot of the region's pixels, lifted from where they are drawn.
    fn preview(
        &self,
        interaction: &UIContextMenuInteraction,
    ) -> Option<Retained<UITargetedPreview>> {
        let root = interaction.view()?;
        let region = self.ivars().open.borrow().as_ref()?.load()?;
        let frame = region.convertRect_toView(region.bounds(), Some(&root));
        let snapshot = root.resizableSnapshotViewFromRect_afterScreenUpdates_withCapInsets(
            frame,
            false,
            UIEdgeInsets {
                top: 0.,
                left: 0.,
                bottom: 0.,
                right: 0.,
            },
        )?;
        let mtm = MainThreadMarker::from(self);
        let parameters = UIPreviewParameters::init(UIPreviewParameters::alloc(mtm));
        let bounds = CGRect::new(CGPoint::ZERO, frame.size);
        parameters.setVisiblePath(Some(&UIBezierPath::bezierPathWithRoundedRect_cornerRadius(
            bounds, 12.,
        )));
        let center = CGPoint::new(
            frame.origin.x + frame.size.width / 2.,
            frame.origin.y + frame.size.height / 2.,
        );
        let target =
            UIPreviewTarget::initWithContainer_center(UIPreviewTarget::alloc(mtm), &root, center);
        Some(UITargetedPreview::initWithView_parameters_target(
            UITargetedPreview::alloc(mtm),
            &snapshot,
            &parameters,
            &target,
        ))
    }
}
