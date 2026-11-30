//! Forms as Settings is built: a hosted `UICollectionView` with an inset-grouped list layout,
//! `UIListContentConfiguration` rows and grouped header and footer views, fed by a diffable data
//! source that changes only what changed. It scrolls itself; inside a `native_scroll` it takes
//! the page's scrolling and the scroll around it yields.
//!
//! Each row's control is still the shared builder's hosted UIKit control, realized inside a
//! container view of the row's own, which the row's cell carries as its trailing accessory: a
//! control is keyed by its row, never by a reused cell, and moves with the cell natively.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ptr::NonNull;
use std::rc::Rc;

use block2::RcBlock;
use gpui::{
    AnyElement, App, AsyncWindowContext, AvailableSpace, Bounds, ContentMask, Element, ElementId,
    GlobalElementId, InspectorElementId, InteractiveElement, IntoElement, LayoutId, ParentElement,
    Pixels, Point, SharedString, Style, Styled, Window, div, prelude::FluentBuilder, px, relative,
    size,
};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject};
use objc2::{ClassType, DefinedClass, MainThreadOnly, define_class, msg_send};
use objc2_core_foundation::{CGRect, CGSize};
use objc2_foundation::{MainThreadMarker, NSArray, NSIndexPath, NSObject, NSString};
use objc2_ui_kit::{
    NSDiffableDataSourceSnapshot, NSIndexPathUIKitAdditions, UICellAccessory,
    UICellAccessoryCustomView, UICellAccessoryDisclosureIndicator, UICellAccessoryPlacement,
    UICollectionElementKindSectionFooter, UICollectionElementKindSectionHeader,
    UICollectionLayoutListAppearance, UICollectionLayoutListConfiguration,
    UICollectionLayoutListFooterMode, UICollectionLayoutListHeaderMode, UICollectionView,
    UICollectionViewCompositionalLayout, UICollectionViewDelegate,
    UICollectionViewDiffableDataSource, UICollectionViewListCell, UIImage,
    UIListContentConfiguration, UIResponder, UIScrollViewDelegate, UIView,
};

use crate::controls::form::{Disclosure, FormRow, FormSection, NativeForm, RowHandler, RowKind};
use crate::controls::{native_popup, native_secure_field, native_switch, native_text_field};
use crate::core::element::ComposedElement;
use crate::core::theme::SystemColor;
use crate::core::value::{element_key, hash_of};
use crate::platform::ios::host::{Layer, NativeHost, defer};
use crate::platform::ios::system::tokens::ui_system_color;
use crate::platform::ios::uikit::guarded;

thread_local! {
    static IN_ROW: Cell<bool> = const { Cell::new(false) };
}

/// Whether a control is being realized inside a form row, where a button is plain tinted text.
pub(crate) fn in_form_row() -> bool {
    IN_ROW.get()
}

type Activate = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(Copy, Clone, PartialEq, Eq, Hash)]
enum Tone {
    Label,
    Action,
    Destructive,
}

/// What a cell shows, read by UIKit whenever it configures one.
struct Row {
    title: SharedString,
    subtitle: Option<SharedString>,
    icon: Option<SharedString>,
    tone: Tone,
    enabled: bool,
    depth: usize,
    disclosure: bool,
    activate: Option<Activate>,
}

impl Row {
    fn look(&self, control: Option<(f64, f64)>) -> u64 {
        hash_of((
            &self.title,
            &self.subtitle,
            &self.icon,
            self.tone,
            self.enabled,
            self.depth,
            self.disclosure,
            self.activate.is_some(),
            control.map(|(w, h)| (w.to_bits(), h.to_bits())),
        ))
    }
}

struct SectionLook {
    id: String,
    title: Option<SharedString>,
    footer: Option<SharedString>,
    rows: Vec<String>,
}

/// A form's rows, sections and controls, shared by the GPUI element and UIKit's callbacks.
#[derive(Default)]
struct Model {
    sections: Vec<SectionLook>,
    rows: HashMap<String, Row>,
    /// Each row's control container and its size, by row id: a reused cell takes the
    /// container of the row it now shows.
    containers: HashMap<String, (Retained<UIView>, Cell<(f64, f64)>)>,
    suffixes: HashMap<String, Retained<UIView>>,
    looks: HashMap<String, u64>,
    section_looks: Vec<u64>,
    cx: Option<AsyncWindowContext>,
}

impl ComposedElement for NativeForm {
    fn render(&mut self, window: &mut Window, cx: &mut App) -> AnyElement {
        let mut list = FormList {
            id: self.id.clone(),
            sections: Vec::new(),
            controls: Vec::new(),
        };
        let mut seen = HashSet::new();
        for (index, mut section) in std::mem::take(&mut self.sections).into_iter().enumerate() {
            let id = format!("section-{index}");
            let mut rows = Vec::new();
            for row in std::mem::take(&mut section.rows) {
                flatten(row, 0, &mut seen, &mut rows, &mut list.controls, window, cx);
            }
            if let Some(suffix) = section.header_suffix.take() {
                list.controls.push(Control {
                    key: format!("{id}/header"),
                    element: suffix,
                    width: None,
                    title: SharedString::default(),
                    origin: Point::default(),
                    size: gpui::Size::default(),
                });
            }
            list.sections.push(Prepared { id, section, rows });
        }
        list.into_any_element()
    }
}

struct Prepared {
    id: String,
    section: FormSection,
    rows: Vec<(String, Row)>,
}

/// A row's control, laid out by GPUI and realized in its row's container.
struct Control {
    key: String,
    element: AnyElement,
    /// A field takes this share of the row; other controls their own size.
    width: Option<f32>,
    /// The row's title, which the control's share of the row leaves room for.
    title: SharedString,
    origin: Point<Pixels>,
    size: gpui::Size<Pixels>,
}

fn flatten(
    row: FormRow,
    depth: usize,
    seen: &mut HashSet<String>,
    out: &mut Vec<(String, Row)>,
    controls: &mut Vec<Control>,
    window: &mut Window,
    cx: &mut App,
) {
    let FormRow {
        id,
        title,
        subtitle,
        icon,
        enabled,
        destructive,
        kind,
    } = row;
    // Diffable data sources raise on a repeated identifier: a repeat gets a suffix.
    let mut key = id.to_string();
    while !seen.insert(key.clone()) {
        key.push('\'');
    }
    let mut tone = if destructive {
        Tone::Destructive
    } else {
        Tone::Label
    };
    let mut control: Option<(AnyElement, Option<f32>)> = None;
    let mut activate: Option<Activate> = None;
    let mut disclosure = false;
    let mut disclosed = Vec::new();
    match kind {
        RowKind::Plain {
            control: element,
            on_activate,
        } => {
            // A composed control gets a definite share of the row to lay its parts out in.
            let share = Some(if title.is_empty() { 1. } else { 0.6 });
            control = element.map(|element| (element, share));
            if let Some(handler) = on_activate {
                activate = Some(Rc::new(move |window, cx| handler(&(), window, cx)));
                disclosure = true;
            }
        }
        RowKind::Switch { on, on_change } => {
            control = Some((
                native_switch("switch", on)
                    .enabled(enabled)
                    .accessible_label(title.clone())
                    .on_change(move |on, window, cx| on_change(on, window, cx))
                    .into_any_element(),
                None,
            ));
        }
        RowKind::Popup {
            items,
            selected,
            on_change,
        } => {
            control = Some((
                native_popup("popup", selected)
                    .items(items.iter().map(|item| item.to_string()))
                    .enabled(enabled)
                    .accessible_label(title.clone())
                    .on_change(move |index, window, cx| on_change(index, window, cx))
                    .into_any_element(),
                None,
            ));
        }
        RowKind::Entry {
            text,
            secure,
            on_change,
        } => {
            let field = if secure {
                native_secure_field("field", &text)
            } else {
                native_text_field("field", &text)
            };
            control = Some((
                field
                    .placeholder(title.clone())
                    .borderless()
                    .stretch()
                    .enabled(enabled)
                    .on_change(move |text, window, cx| on_change(text, window, cx))
                    .into_any_element(),
                Some(0.55),
            ));
        }
        RowKind::Expander {
            rows,
            expanded,
            on_expand,
        } => {
            let state = Disclosure::of(&id, expanded, window, cx);
            if state.open {
                disclosed = rows;
            }
            disclosure = true;
            activate = Some(Rc::new(move |window, cx| {
                let open = state.toggle(cx);
                if let Some(handler) = &on_expand {
                    handler(&open, window, cx);
                }
                window.refresh();
            }));
        }
        RowKind::Button { on_click } => {
            if !destructive {
                tone = Tone::Action;
            }
            let on_click: RowHandler<()> = on_click;
            activate = Some(Rc::new(move |window, cx| on_click(&(), window, cx)));
        }
    }
    if let Some((element, width)) = control {
        controls.push(Control {
            key: key.clone(),
            element: div()
                .id(ElementId::Name(key.clone().into()))
                .when(width.is_some(), |this| this.w_full())
                .child(element)
                .into_any_element(),
            width,
            title: title.clone(),
            origin: Point::default(),
            size: gpui::Size::default(),
        });
    }
    out.push((
        key,
        Row {
            title,
            subtitle,
            icon,
            tone,
            enabled,
            depth,
            disclosure,
            activate: activate.filter(|_| enabled),
        },
    ));
    for row in disclosed {
        flatten(row, depth + 1, seen, out, controls, window, cx);
    }
}

struct FormList {
    id: ElementId,
    sections: Vec<Prepared>,
    controls: Vec<Control>,
}

impl IntoElement for FormList {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

/// The list fills what is left of the window below where it starts, so a page scroll around it
/// has nothing to scroll: the list scrolls instead.
impl Element for FormList {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let viewport = window.viewport_size().height;
        let top = id.map_or(px(0.), |id| {
            window.with_element_state::<Pixels, _>(id, |top, _| {
                let top = top.unwrap_or_default();
                (top, top)
            })
        });
        let style = Style {
            size: size(relative(1.).into(), (viewport - top).max(px(0.)).into()),
            ..Default::default()
        };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let width = bounds.size.width;
        IN_ROW.set(true);
        window.with_content_mask(Some(ContentMask::default()), |window| {
            for control in &mut self.controls {
                // A composed control takes the row's width inside its margins, less its title.
                let inside = width - px(ROW_MARGINS);
                let available = match control.width {
                    Some(_) if control.title.is_empty() => AvailableSpace::Definite(inside),
                    Some(_) => AvailableSpace::Definite(
                        (inside - title_width(&control.title)).max(px(80.)),
                    ),
                    None => AvailableSpace::MaxContent,
                };
                control.size = control.element.layout_as_root(
                    gpui::size(available, AvailableSpace::MinContent),
                    window,
                    cx,
                );
                control.element.prepaint_at(control.origin, window, cx);
            }
        });
        IN_ROW.set(false);
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(id) = id {
            let top = bounds.origin.y;
            let moved =
                window.with_element_state::<Pixels, _>(id, |held, _| (held != Some(top), top));
            if moved {
                window.refresh();
            }
        }
        crate::platform::ios::scroll::yield_to_inner();
        let host = NativeHost::get(window, cx);
        let mask = window.content_mask().bounds;
        let list = host.place(element_key(id), Layer::Above, bounds, mask, |mtm, _| {
            List::new(mtm)
        });
        let model = list.ivars().model.clone();
        model.borrow_mut().cx = Some(window.to_async(cx));
        let mtm = MainThreadMarker::from(&*list);

        // Controls first, so every cell UIKit configures finds its row's container ready.
        let mut sizes = HashMap::new();
        IN_ROW.set(true);
        window.with_content_mask(Some(ContentMask::default()), |window| {
            for control in &mut self.controls {
                let container = {
                    let mut model = model.borrow_mut();
                    if control.key.ends_with("/header") {
                        model
                            .suffixes
                            .entry(control.key.clone())
                            .or_insert_with(|| container_view(mtm))
                            .clone()
                    } else {
                        model
                            .containers
                            .entry(control.key.clone())
                            .or_insert_with(|| (container_view(mtm), Cell::new((0., 0.))))
                            .0
                            .clone()
                    }
                };
                let laid = Bounds {
                    origin: control.origin,
                    size: control.size,
                };
                let size = CGSize::new(
                    f64::from(laid.size.width).ceil(),
                    f64::from(laid.size.height).ceil(),
                );
                // The cell places the container; only its size is the row's to set.
                let mut frame = container.frame();
                if frame.size != size {
                    frame.size = size;
                    container.setFrame(frame);
                }
                sizes.insert(control.key.clone(), (size.width, size.height));
                NativeHost::within(&container, control.origin, || {
                    control.element.paint(window, cx)
                });
            }
        });
        IN_ROW.set(false);
        list.apply(std::mem::take(&mut self.sections), sizes);
    }
}

/// How wide UIKit sets `title` in a row, with the gap it keeps before an accessory.
fn title_width(title: &str) -> Pixels {
    if title.is_empty() {
        return px(0.);
    }
    let Some(mtm) = MainThreadMarker::new() else {
        return px(0.);
    };
    let label = objc2_ui_kit::UILabel::new(mtm);
    // SAFETY: the body font, which the label copies.
    unsafe {
        label.setFont(Some(&objc2_ui_kit::UIFont::preferredFontForTextStyle(
            objc2_ui_kit::UIFontTextStyleBody,
        )))
    };
    label.setText(Some(&NSString::from_str(title)));
    let fits = label.sizeThatFits(CGSize::new(f64::MAX, f64::MAX));
    px(fits.width.ceil() as f32 + 16.)
}

fn container_view(mtm: MainThreadMarker) -> Retained<UIView> {
    UIView::initWithFrame(UIView::alloc(mtm), CGRect::ZERO)
}

struct ListIvars {
    model: Rc<RefCell<Model>>,
    source: RefCell<Option<Retained<UICollectionViewDiffableDataSource<NSString, NSString>>>>,
}

define_class!(
    #[unsafe(super(
        UICollectionView,
        objc2_ui_kit::UIScrollView,
        UIView,
        UIResponder,
        NSObject
    ))]
    #[thread_kind = MainThreadOnly]
    #[name = "NGFormList"]
    #[ivars = ListIvars]
    struct List;

    unsafe impl NSObjectProtocol for List {}

    unsafe impl UIScrollViewDelegate for List {}

    unsafe impl UICollectionViewDelegate for List {
        #[unsafe(method(collectionView:shouldHighlightItemAtIndexPath:))]
        fn should_highlight(&self, _: &UICollectionView, path: &NSIndexPath) -> bool {
            guarded(
                || false,
                || {
                    self.row_at(path, |row| row.activate.is_some())
                        .unwrap_or(false)
                },
            )
        }

        #[unsafe(method(collectionView:didSelectItemAtIndexPath:))]
        fn did_select(&self, view: &UICollectionView, path: &NSIndexPath) {
            guarded(
                || (),
                || {
                    view.deselectItemAtIndexPath_animated(path, true);
                    let activate = self.row_at(path, |row| row.activate.clone()).flatten();
                    let cx = self.ivars().model.borrow().cx.clone();
                    if let (Some(activate), Some(cx)) = (activate, cx) {
                        defer(&cx, move |window, cx| activate(window, cx));
                    }
                },
            )
        }
    }
);

const ROW: &str = "row";
/// Marks a control container laid straight into a cell's content view.
const WHOLE_ROW: isize = 0x4E47;
/// The inset-grouped list's card margins and a cell's layout margins, both sides.
const ROW_MARGINS: f32 = 2. * (16. + 20.);
const HEADER: &str = "header";
const FOOTER: &str = "footer";

impl List {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let configuration = UICollectionLayoutListConfiguration::initWithAppearance(
            UICollectionLayoutListConfiguration::alloc(mtm),
            UICollectionLayoutListAppearance::InsetGrouped,
        );
        configuration.setHeaderMode(UICollectionLayoutListHeaderMode::Supplementary);
        configuration.setFooterMode(UICollectionLayoutListFooterMode::Supplementary);
        let layout =
            UICollectionViewCompositionalLayout::layoutWithListConfiguration(&configuration);
        let this = Self::alloc(mtm).set_ivars(ListIvars {
            model: Rc::new(RefCell::new(Model::default())),
            source: RefCell::new(None),
        });
        // SAFETY: UICollectionView's designated initializer, with a list layout.
        let this: Retained<Self> = unsafe {
            msg_send![super(this), initWithFrame: CGRect::ZERO, collectionViewLayout: &*layout]
        };
        // SAFETY: registering UIKit's own list cell class under fixed identifiers.
        unsafe {
            this.registerClass_forCellWithReuseIdentifier(
                Some(UICollectionViewListCell::class()),
                &NSString::from_str(ROW),
            );
            for (kind, name) in [
                (UICollectionElementKindSectionHeader, HEADER),
                (UICollectionElementKindSectionFooter, FOOTER),
            ] {
                this.registerClass_forSupplementaryViewOfKind_withReuseIdentifier(
                    Some(UICollectionViewListCell::class()),
                    kind,
                    &NSString::from_str(name),
                );
            }
        }
        this.setScrollsToTop(true);
        this.setKeyboardDismissMode(objc2_ui_kit::UIScrollViewKeyboardDismissMode::Interactive);
        // SAFETY: the list is its own delegate and outlives being one.
        unsafe { this.setDelegate(Some(ProtocolObject::from_ref(&*this))) };

        let model = Rc::downgrade(&this.ivars().model);
        let cells = RcBlock::new(
            move |view: NonNull<UICollectionView>,
                  path: NonNull<NSIndexPath>,
                  item: NonNull<AnyObject>| {
                guarded(std::ptr::null_mut, || {
                    // SAFETY: UIKit passes its live collection view, index path and item.
                    let (view, path, item) =
                        unsafe { (view.as_ref(), path.as_ref(), item.as_ref()) };
                    let cell = view.dequeueReusableCellWithReuseIdentifier_forIndexPath(
                        &NSString::from_str(ROW),
                        path,
                    );
                    if let (Some(model), Some(id), Some(list_cell)) = (
                        model.upgrade(),
                        item.downcast_ref::<NSString>(),
                        cell.downcast_ref::<UICollectionViewListCell>(),
                    ) {
                        configure_row(list_cell, &model.borrow(), &id.to_string());
                    }
                    Retained::autorelease_return(cell)
                })
            },
        );
        // SAFETY: the provider returns a dequeued cell, autoreleased as UIKit expects.
        let source = unsafe {
            UICollectionViewDiffableDataSource::<NSString, NSString>::initWithCollectionView_cellProvider(
                UICollectionViewDiffableDataSource::alloc(mtm),
                &this,
                RcBlock::as_ptr(&cells),
            )
        };
        let model = Rc::downgrade(&this.ivars().model);
        let supplementary = RcBlock::new(
            move |view: NonNull<UICollectionView>,
                  kind: NonNull<NSString>,
                  path: NonNull<NSIndexPath>| {
                guarded(std::ptr::null_mut, || {
                    // SAFETY: UIKit passes its live collection view, the kind and an index path.
                    let (view, kind, path) =
                        unsafe { (view.as_ref(), kind.as_ref(), path.as_ref()) };
                    // SAFETY: comparing with UIKit's constant kind.
                    let header =
                        kind.isEqualToString(unsafe { UICollectionElementKindSectionHeader });
                    let supplementary = view
                        .dequeueReusableSupplementaryViewOfKind_withReuseIdentifier_forIndexPath(
                            kind,
                            &NSString::from_str(if header { HEADER } else { FOOTER }),
                            path,
                        );
                    if let (Some(model), Some(cell)) = (
                        model.upgrade(),
                        supplementary.downcast_ref::<UICollectionViewListCell>(),
                    ) {
                        configure_supplementary(
                            cell,
                            &model.borrow(),
                            path.section() as usize,
                            header,
                        );
                    }
                    Retained::autorelease_return(supplementary)
                })
            },
        );
        // SAFETY: the provider returns a dequeued view, autoreleased as UIKit expects.
        unsafe { source.setSupplementaryViewProvider(RcBlock::as_ptr(&supplementary)) };
        this.ivars().source.replace(Some(source));
        this
    }

    fn row_at<R>(&self, path: &NSIndexPath, read: impl FnOnce(&Row) -> R) -> Option<R> {
        let source = self.ivars().source.borrow();
        let id = source.as_ref()?.itemIdentifierForIndexPath(path)?;
        let model = self.ivars().model.borrow();
        model.rows.get(&id.to_string()).map(read)
    }

    /// Hands UIKit the new rows: a new snapshot when rows or sections come or go, otherwise
    /// only the rows and sections whose look changed are configured again.
    fn apply(&self, sections: Vec<Prepared>, sizes: HashMap<String, (f64, f64)>) {
        let mut model = self.ivars().model.borrow_mut();
        let structure = |sections: &[SectionLook]| {
            sections
                .iter()
                .map(|s| (s.id.clone(), s.rows.clone()))
                .collect::<Vec<_>>()
        };
        let before = structure(&model.sections);
        let mut rows = HashMap::new();
        let mut looks = HashMap::new();
        let mut section_looks = Vec::new();
        let mut new_sections = Vec::new();
        for prepared in sections {
            let mut ids = Vec::new();
            for (id, row) in prepared.rows {
                looks.insert(id.clone(), row.look(sizes.get(&id).copied()));
                ids.push(id.clone());
                rows.insert(id, row);
            }
            let header_size = sizes.get(&format!("{}/header", prepared.id)).copied();
            section_looks.push(hash_of((
                &prepared.section.title,
                &prepared.section.description,
                header_size.map(|(w, h)| (w.to_bits(), h.to_bits())),
            )));
            new_sections.push(SectionLook {
                id: prepared.id,
                title: prepared.section.title,
                footer: prepared.section.description,
                rows: ids,
            });
        }
        let changed_rows: Vec<String> = looks
            .iter()
            .filter(|(id, look)| model.looks.get(*id) != Some(look))
            .map(|(id, _)| id.clone())
            .collect();
        let changed_sections: Vec<String> = section_looks
            .iter()
            .enumerate()
            .filter(|(at, look)| model.section_looks.get(*at) != Some(look))
            .filter_map(|(at, _)| new_sections.get(at).map(|s| s.id.clone()))
            .collect();
        let after = structure(&new_sections);
        model.rows = rows;
        model.looks = looks;
        model.section_looks = section_looks;
        model.sections = new_sections;
        let Model {
            containers, rows, ..
        } = &mut *model;
        containers.retain(|id, _| rows.contains_key(id));
        drop(model);
        let Some(source) = self.ivars().source.borrow().clone() else {
            return;
        };
        let strings = |ids: &[String]| {
            let ids: Vec<Retained<NSString>> =
                ids.iter().map(|id| NSString::from_str(id)).collect();
            NSArray::from_retained_slice(&ids)
        };
        if before != after {
            let snapshot = NSDiffableDataSourceSnapshot::<NSString, NSString>::new();
            for (section, ids) in &after {
                let section = NSString::from_str(section);
                snapshot.appendSectionsWithIdentifiers(&NSArray::from_retained_slice(
                    std::slice::from_ref(&section),
                ));
                snapshot
                    .appendItemsWithIdentifiers_intoSectionWithIdentifier(&strings(ids), &section);
            }
            let first = before.is_empty();
            source.applySnapshot_animatingDifferences(&snapshot, !first);
            if !first && !changed_rows.is_empty() {
                self.reconfigure(&source, &changed_rows, &[]);
            }
        } else if !changed_rows.is_empty() || !changed_sections.is_empty() {
            self.reconfigure(&source, &changed_rows, &changed_sections);
        }
    }

    fn reconfigure(
        &self,
        source: &UICollectionViewDiffableDataSource<NSString, NSString>,
        rows: &[String],
        sections: &[String],
    ) {
        let snapshot = source.snapshot();
        let present = |id: &String| {
            snapshot.indexOfItemIdentifier(&NSString::from_str(id)) != objc2_foundation::NSNotFound
        };
        let rows: Vec<Retained<NSString>> = rows
            .iter()
            .filter(|id| present(id))
            .map(|id| NSString::from_str(id))
            .collect();
        if !rows.is_empty() {
            snapshot.reconfigureItemsWithIdentifiers(&NSArray::from_retained_slice(&rows));
        }
        if !sections.is_empty() {
            let sections: Vec<Retained<NSString>> =
                sections.iter().map(|id| NSString::from_str(id)).collect();
            snapshot.reloadSectionsWithIdentifiers(&NSArray::from_retained_slice(&sections));
        }
        source.applySnapshot_animatingDifferences(&snapshot, false);
    }
}

fn configure_row(cell: &UICollectionViewListCell, model: &Model, id: &str) {
    let mtm = MainThreadMarker::from(cell);
    let Some(row) = model.rows.get(id) else {
        return;
    };
    let content = UIListContentConfiguration::cellConfiguration(mtm);
    content.setText(Some(&NSString::from_str(&row.title)));
    content.setSecondaryText(row.subtitle.as_deref().map(NSString::from_str).as_deref());
    let color = match (row.enabled, row.tone) {
        (false, _) => SystemColor::TertiaryLabel,
        (true, Tone::Label) => SystemColor::Label,
        (true, Tone::Action) => SystemColor::ControlAccent,
        (true, Tone::Destructive) => SystemColor::SystemRed,
    };
    content.textProperties().setColor(&ui_system_color(color));
    if let Some(icon) = &row.icon {
        content.setImage(UIImage::systemImageNamed(&NSString::from_str(icon)).as_deref());
        content
            .imageProperties()
            .setTintColor(Some(&ui_system_color(if row.enabled {
                SystemColor::ControlAccent
            } else {
                SystemColor::TertiaryLabel
            })));
    }
    // A container a reused cell held for another row goes back to that row.
    for view in cell.contentView().subviews().iter() {
        if view.tag() == WHOLE_ROW {
            view.removeFromSuperview();
        }
    }
    let whole = row.title.is_empty() && row.icon.is_none();
    if whole {
        cell.setContentConfiguration(None);
    } else {
        cell.setContentConfiguration(Some(ProtocolObject::from_ref(&*content)));
    }
    // The row's control sits in the content view: across the row when it has no title, else
    // at the trailing margin, centered on the row, as Settings places a row's control.
    if let Some((container, _)) = model.containers.get(id) {
        let content = cell.contentView();
        let margins = content.layoutMargins();
        let bounds = content.bounds();
        let size = container.frame().size;
        let width = if whole {
            bounds.size.width - margins.left - margins.right
        } else {
            size.width
        };
        let x = if whole {
            margins.left
        } else {
            bounds.size.width - margins.right - width
        };
        container.setTag(WHOLE_ROW);
        container.setFrame(CGRect::new(
            objc2_core_foundation::CGPoint::new(x, (bounds.size.height - size.height) / 2.),
            CGSize::new(width, size.height),
        ));
        let sides = if whole {
            objc2_ui_kit::UIViewAutoresizing::FlexibleWidth
        } else {
            objc2_ui_kit::UIViewAutoresizing::FlexibleLeftMargin
        };
        container.setAutoresizingMask(
            sides
                | objc2_ui_kit::UIViewAutoresizing::FlexibleTopMargin
                | objc2_ui_kit::UIViewAutoresizing::FlexibleBottomMargin,
        );
        content.addSubview(container);
    }
    cell.setIndentationLevel(row.depth as isize);
    let mut accessories: Vec<Retained<UICellAccessory>> = Vec::new();
    if row.disclosure {
        accessories.push(Retained::into_super(
            UICellAccessoryDisclosureIndicator::init(UICellAccessoryDisclosureIndicator::alloc(
                mtm,
            )),
        ));
    }
    cell.setAccessories(&NSArray::from_retained_slice(&accessories));
}

fn custom_accessory(container: &UIView) -> Retained<UICellAccessory> {
    let mtm = MainThreadMarker::from(container);
    let accessory = UICellAccessoryCustomView::initWithCustomView_placement(
        UICellAccessoryCustomView::alloc(mtm),
        container,
        UICellAccessoryPlacement::Trailing,
    );
    accessory.setMaintainsFixedSize(true);
    Retained::into_super(accessory)
}

fn configure_supplementary(
    cell: &UICollectionViewListCell,
    model: &Model,
    section: usize,
    header: bool,
) {
    let mtm = MainThreadMarker::from(cell);
    let Some(look) = model.sections.get(section) else {
        return;
    };
    let content = if header {
        UIListContentConfiguration::headerConfiguration(mtm)
    } else {
        UIListContentConfiguration::footerConfiguration(mtm)
    };
    let text = if header { &look.title } else { &look.footer };
    content.setText(text.as_deref().map(NSString::from_str).as_deref());
    cell.setContentConfiguration(Some(ProtocolObject::from_ref(&*content)));
    let mut accessories: Vec<Retained<UICellAccessory>> = Vec::new();
    if header {
        if let Some(suffix) = model.suffixes.get(&format!("{}/header", look.id)) {
            accessories.push(custom_accessory(suffix));
        }
    }
    cell.setAccessories(&NSArray::from_retained_slice(&accessories));
}
