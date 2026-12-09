use std::ptr::{self, NonNull};
use std::rc::{Rc, Weak};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{ClassType, DefinedClass, MainThreadOnly, define_class, msg_send};
use objc2_core_foundation::CGPoint;
use objc2_foundation::{
    NSArray, NSIndexPath, NSInteger, NSNumber, NSObject, NSObjectProtocol, NSString,
};
use objc2_ui_kit::{
    NSCollectionLayoutEnvironment, NSCollectionLayoutSection, NSDiffableDataSourceSectionSnapshot,
    NSDiffableDataSourceSnapshot, UICellAccessory, UICellAccessoryDisclosureIndicator,
    UICellAccessoryLabel, UICellAccessoryOutlineDisclosure, UICellAccessoryOutlineDisclosureStyle,
    UICollectionLayoutListAppearance, UICollectionLayoutListConfiguration,
    UICollectionLayoutListHeaderMode, UICollectionView, UICollectionViewCell,
    UICollectionViewCellRegistration, UICollectionViewCompositionalLayout,
    UICollectionViewController, UICollectionViewDelegate, UICollectionViewDiffableDataSource,
    UICollectionViewListCell, UICollectionViewScrollPosition, UIColor, UIContentConfiguration,
    UIContextMenuConfiguration, UIImage, UIMenu, UIMenuElement, UIResponder, UIScrollViewDelegate,
    UIViewController,
};

use super::controller::Shared;
use super::outline::Apply;
use crate::core::sidebar::SidebarIcon;
use crate::platform::ios::controls::menu::menu_elements;
use crate::platform::ios::system::tokens::ui_system_color;
use crate::platform::ios::uikit::guard;

type Source = UICollectionViewDiffableDataSource<NSNumber, NSNumber>;

pub(crate) struct ListIvars {
    shared: Weak<Shared>,
    source: std::cell::OnceCell<Retained<Source>>,
    registration: std::cell::OnceCell<Retained<UICollectionViewCellRegistration>>,
}

define_class!(
    /// The root list: an inset-grouped `UICollectionView` list whose selection pushes, and which
    /// clears that selection as it comes back into view, as UIKit lists do.
    #[unsafe(super(UICollectionViewController, UIViewController, UIResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NGNavigationList"]
    #[ivars = ListIvars]
    pub(crate) struct ListController;

    unsafe impl NSObjectProtocol for ListController {}

    unsafe impl UIScrollViewDelegate for ListController {}

    unsafe impl UICollectionViewDelegate for ListController {
        #[unsafe(method(collectionView:shouldSelectItemAtIndexPath:))]
        fn should_select(&self, _view: &UICollectionView, path: &NSIndexPath) -> bool {
            guard(|| {
                let Some((shared, key)) = self.item_at(path) else {
                    return false;
                };
                let model = shared.model.borrow();
                model.node(key).is_some_and(|node| !node.group)
            })
        }

        #[unsafe(method_id(collectionView:contextMenuConfigurationForItemsAtIndexPaths:point:))]
        fn context_menu(
            &self,
            _view: &UICollectionView,
            paths: &NSArray<NSIndexPath>,
            _point: CGPoint,
        ) -> Option<Retained<UIContextMenuConfiguration>> {
            guard(|| self.row_menu(paths))
        }

        #[unsafe(method(collectionView:didSelectItemAtIndexPath:))]
        fn did_select(&self, _view: &UICollectionView, path: &NSIndexPath) {
            guard(|| {
                if let Some((shared, key)) = self.item_at(path) {
                    shared.row_selected(key);
                }
            })
        }
    }
);

impl ListController {
    pub(crate) fn collection(&self) -> Retained<UICollectionView> {
        self.collectionView()
            .expect("a collection view controller always has its collection view")
    }

    fn source(&self) -> &Source {
        self.ivars()
            .source
            .get()
            .expect("the data source is set while the list is built")
    }

    /// A row's menu, lifted with the row as Mail and Files lift theirs; groups have none.
    fn row_menu(
        &self,
        paths: &NSArray<NSIndexPath>,
    ) -> Option<Retained<UIContextMenuConfiguration>> {
        if paths.count() != 1 {
            return None;
        }
        let (shared, key) = self.item_at(&paths.objectAtIndex(0))?;
        let (entries, pick) = shared.row_menu(key)?;
        let mtm = self.mtm();
        let provider = RcBlock::new(move |_: NonNull<NSArray<UIMenuElement>>| -> *mut UIMenu {
            guard(|| {
                let children = menu_elements(mtm, &entries, 0, &pick);
                Retained::autorelease_return(UIMenu::menuWithChildren(&children, mtm))
            })
        });
        // SAFETY: no preview controller, so UIKit lifts the cell itself; the action provider
        // returns an autoreleased menu, as UIKit expects, and UIKit copies the block.
        Some(unsafe {
            UIContextMenuConfiguration::configurationWithIdentifier_previewProvider_actionProvider(
                None,
                ptr::null_mut(),
                RcBlock::as_ptr(&provider),
                mtm,
            )
        })
    }

    fn item_at(&self, path: &NSIndexPath) -> Option<(Rc<Shared>, u64)> {
        let shared = self.ivars().shared.upgrade()?;
        let item = self.source().itemIdentifierForIndexPath(path)?;
        Some((shared, item.as_u64()))
    }
}

pub(super) fn build(shared: &Rc<Shared>) -> Retained<ListController> {
    let mtm = shared.mtm;
    let weak = Rc::downgrade(shared);

    let provider = {
        let weak = weak.clone();
        RcBlock::new(
            move |index: NSInteger,
                  environment: NonNull<ProtocolObject<dyn NSCollectionLayoutEnvironment>>|
                  -> *mut NSCollectionLayoutSection {
                let headed = weak.upgrade().is_some_and(|shared| {
                    shared
                        .sections
                        .try_borrow()
                        .ok()
                        .and_then(|sections| {
                            usize::try_from(index)
                                .ok()
                                .and_then(|i| sections.get(i).map(|s| s.header.is_some()))
                        })
                        .unwrap_or(false)
                });
                let configuration = UICollectionLayoutListConfiguration::initWithAppearance(
                    UICollectionLayoutListConfiguration::alloc(mtm),
                    UICollectionLayoutListAppearance::InsetGrouped,
                );
                configuration.setHeaderMode(if headed {
                    UICollectionLayoutListHeaderMode::FirstItemInSection
                } else {
                    UICollectionLayoutListHeaderMode::None
                });
                // SAFETY: UIKit passes a live layout environment for the call.
                let environment = unsafe { environment.as_ref() };
                let section =
                    NSCollectionLayoutSection::sectionWithListConfiguration_layoutEnvironment(
                        &configuration,
                        environment,
                    );
                Retained::autorelease_return(section)
            },
        )
    };
    // SAFETY: the provider block returns an autoreleased section for every index.
    let layout = unsafe {
        UICollectionViewCompositionalLayout::initWithSectionProvider(
            UICollectionViewCompositionalLayout::alloc(mtm),
            RcBlock::as_ptr(&provider),
        )
    };

    let this = ListController::alloc(mtm).set_ivars(ListIvars {
        shared: weak.clone(),
        source: Default::default(),
        registration: Default::default(),
    });
    // SAFETY: `initWithCollectionViewLayout:` is UICollectionViewController's initializer.
    let list: Retained<ListController> =
        unsafe { msg_send![super(this), initWithCollectionViewLayout: &*layout] };
    list.setClearsSelectionOnViewWillAppear(true);

    let configure = {
        let weak = weak.clone();
        RcBlock::new(
            move |cell: NonNull<UICollectionViewCell>,
                  _: NonNull<NSIndexPath>,
                  item: NonNull<AnyObject>| {
                guard(|| {
                    let Some(shared) = weak.upgrade() else {
                        return;
                    };
                    // SAFETY: UIKit passes the live cell and identifier being configured.
                    let (cell, item) = unsafe { (cell.as_ref(), item.as_ref()) };
                    let (Some(cell), Some(item)) = (
                        cell.downcast_ref::<UICollectionViewListCell>(),
                        item.downcast_ref::<NSNumber>(),
                    ) else {
                        return;
                    };
                    configure_cell(&shared, cell, item.as_u64());
                })
            },
        )
    };
    // SAFETY: list cells are what the handler configures, and the block outlives the call.
    let registration = unsafe {
        UICollectionViewCellRegistration::registrationWithCellClass_configurationHandler(
            UICollectionViewListCell::class(),
            RcBlock::as_ptr(&configure),
            mtm,
        )
    };

    let cell_provider = {
        let registration = registration.clone();
        RcBlock::new(
            move |view: NonNull<UICollectionView>,
                  path: NonNull<NSIndexPath>,
                  item: NonNull<AnyObject>|
                  -> *mut UICollectionViewCell {
                // SAFETY: UIKit passes its live collection view, index path and identifier.
                let (view, path, item) = unsafe { (view.as_ref(), path.as_ref(), item.as_ref()) };
                // SAFETY: the registration was made for this collection view's list cells.
                let cell = unsafe {
                    view.dequeueConfiguredReusableCellWithRegistration_forIndexPath_item(
                        &registration,
                        path,
                        item,
                    )
                };
                Retained::autorelease_return(cell)
            },
        )
    };
    let collection = list.collection();
    // SAFETY: the cell provider returns an autoreleased cell from this collection view.
    let source: Retained<Source> = unsafe {
        UICollectionViewDiffableDataSource::initWithCollectionView_cellProvider(
            Source::alloc(mtm),
            &collection,
            RcBlock::as_ptr(&cell_provider),
        )
    };

    let handlers = source.sectionSnapshotHandlers();
    let will = |expanded: bool| {
        let weak = weak.clone();
        RcBlock::new(move |item: NonNull<NSNumber>| {
            guard(|| {
                // SAFETY: UIKit passes the live identifier of the row expanding or collapsing.
                let key = unsafe { item.as_ref() }.as_u64();
                if let Some(shared) = weak.upgrade() {
                    shared.expansion_changed(key, expanded);
                }
            })
        })
    };
    handlers.setWillExpandItemHandler(Some(&will(true)));
    handlers.setWillCollapseItemHandler(Some(&will(false)));
    source.setSectionSnapshotHandlers(&handlers);

    let _ = list.ivars().source.set(source);
    let _ = list.ivars().registration.set(registration);
    list
}

fn configure_cell(shared: &Shared, cell: &UICollectionViewListCell, key: u64) {
    let mtm = shared.mtm;
    let model = shared.model.borrow();
    let Some(node) = model.node(key) else {
        return;
    };
    let content = cell.defaultContentConfiguration();
    content.setText(Some(&NSString::from_str(&node.title)));
    let icon = node
        .icon
        .as_ref()
        .filter(|_| !node.group)
        .and_then(|icon| icon_image(icon, node.muted));
    if let Some((image, tint)) = icon {
        content.setImage(Some(&image));
        content.imageProperties().setTintColor(Some(&tint));
    }
    cell.setContentConfiguration(Some(
        ProtocolObject::<dyn UIContentConfiguration>::from_ref(&*content),
    ));

    let mut accessories: Vec<Retained<UICellAccessory>> = Vec::new();
    if let Some(badge) = node.badge {
        let label = UICellAccessoryLabel::initWithText(
            UICellAccessoryLabel::alloc(mtm),
            &NSString::from_str(&badge.to_string()),
        );
        accessories.push(Retained::into_super(label));
    }
    if node.group || !node.children.is_empty() {
        let disclosure = UICellAccessoryOutlineDisclosure::new(mtm);
        disclosure.setStyle(if node.group {
            UICellAccessoryOutlineDisclosureStyle::Header
        } else {
            UICellAccessoryOutlineDisclosureStyle::Cell
        });
        accessories.push(Retained::into_super(disclosure));
    } else {
        accessories.push(Retained::into_super(
            UICellAccessoryDisclosureIndicator::new(mtm),
        ));
    }
    cell.setAccessories(&NSArray::from_retained_slice(&accessories));
}

fn icon_image(icon: &SidebarIcon, muted: bool) -> Option<(Retained<UIImage>, Retained<UIColor>)> {
    let symbol = |name: &str| UIImage::systemImageNamed(&NSString::from_str(name));
    let tint = || {
        if muted {
            UIColor::secondaryLabelColor()
        } else {
            UIColor::tintColor()
        }
    };
    match icon {
        SidebarIcon::Symbol(name) | SidebarIcon::SymbolOrResource(name, _) => {
            Some((symbol(name)?, tint()))
        }
        SidebarIcon::TintedSymbol(name, color) => Some((symbol(name)?, ui_system_color(*color))),
        SidebarIcon::Dot(Some((r, g, b))) => Some((
            symbol("circle.fill")?,
            UIColor::colorWithRed_green_blue_alpha(
                f64::from(*r) / 255.,
                f64::from(*g) / 255.,
                f64::from(*b) / 255.,
                1.,
            ),
        )),
        SidebarIcon::Dot(None) => Some((symbol("circle.fill")?, UIColor::secondaryLabelColor())),
        SidebarIcon::Dots | SidebarIcon::SystemResource(_) => None,
    }
}

fn number(key: u64) -> Retained<NSNumber> {
    NSNumber::new_u64(key)
}

fn numbers(keys: impl IntoIterator<Item = u64>) -> Retained<NSArray<NSNumber>> {
    let keys: Vec<Retained<NSNumber>> = keys.into_iter().map(number).collect();
    NSArray::from_retained_slice(&keys)
}

pub(super) fn apply(shared: &Shared, list: &ListController, apply: Apply) {
    let source = list.source();
    let reconfigure = match apply {
        Apply::Nothing => return,
        Apply::Reconfigure(keys) => keys,
        Apply::Replace {
            animate,
            reconfigure,
        } => {
            replace(shared, source, animate);
            reconfigure
        }
    };
    if reconfigure.is_empty() {
        return;
    }
    let snapshot = source.snapshot();
    let present = reconfigure.into_iter().filter(|&key| {
        snapshot.indexOfItemIdentifier(&number(key)) != objc2_foundation::NSNotFound
    });
    snapshot.reconfigureItemsWithIdentifiers(&numbers(present));
    source.applySnapshot_animatingDifferences(&snapshot, true);
}

fn replace(shared: &Shared, source: &Source, animate: bool) {
    let sections = shared.sections.borrow().clone();
    let wanted: Vec<u64> = sections.iter().map(|section| section.id).collect();
    let current: Vec<u64> = source
        .snapshot()
        .sectionIdentifiers()
        .iter()
        .map(|id| id.as_u64())
        .collect();
    let animate = animate && current == wanted;
    if current != wanted {
        let snapshot = NSDiffableDataSourceSnapshot::<NSNumber, NSNumber>::new();
        snapshot.appendSectionsWithIdentifiers(&numbers(wanted.iter().copied()));
        source.applySnapshotUsingReloadData(&snapshot);
    }
    let model = shared.model.borrow();
    for section in &sections {
        let snapshot = NSDiffableDataSourceSectionSnapshot::<NSNumber>::new();
        if let Some(header) = section.header {
            snapshot.appendItems_intoParentItem(&numbers([header]), None);
        }
        for &(key, parent) in &section.rows {
            snapshot.appendItems_intoParentItem(&numbers([key]), parent.map(number).as_deref());
        }
        let parents = section
            .header
            .into_iter()
            .chain(section.rows.iter().map(|&(key, _)| key))
            .filter_map(|key| model.node(key))
            .filter(|node| !node.children.is_empty());
        let (mut open, mut shut) = (Vec::new(), Vec::new());
        for node in parents {
            if shared.is_expanded(node.key, node.group) {
                open.push(node.key);
            } else {
                shut.push(node.key);
            }
        }
        snapshot.expandItems(&numbers(open));
        snapshot.collapseItems(&numbers(shut));
        source.applySnapshot_toSection_animatingDifferences(
            &snapshot,
            &number(section.id),
            animate,
        );
    }
}

pub(super) fn expand(shared: &Shared, list: &ListController, key: u64, expanded: bool) {
    let source = list.source();
    let section = shared
        .sections
        .borrow()
        .iter()
        .find(|section| {
            section.header == Some(key) || section.rows.iter().any(|&(row, _)| row == key)
        })
        .map(|section| section.id);
    let Some(section) = section else {
        return;
    };
    let section = number(section);
    let snapshot = source.snapshotForSection(&section);
    if expanded {
        snapshot.expandItems(&numbers([key]));
    } else {
        snapshot.collapseItems(&numbers([key]));
    }
    source.applySnapshot_toSection_animatingDifferences(&snapshot, &section, true);
}

/// Shows `key` selected without telling anyone, so coming back fades its highlight as UIKit does.
pub(super) fn select(list: &ListController, key: u64) {
    let Some(path) = list.source().indexPathForItemIdentifier(&number(key)) else {
        return;
    };
    let view = list.collection();
    let already = view.indexPathsForSelectedItems().is_some_and(|paths| {
        paths
            .iter()
            .any(|selected| ptr::eq(&*selected, &*path) || *selected == *path)
    });
    if !already {
        view.selectItemAtIndexPath_animated_scrollPosition(
            Some(&path),
            false,
            UICollectionViewScrollPosition::None,
        );
    }
}
