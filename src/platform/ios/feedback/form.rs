//! Forms as Settings is built: a hosted `UICollectionView` with an inset-grouped list layout,
//! `UIListContentConfiguration` rows and grouped header and footer views, fed by a diffable data
//! source that changes only what changed. It scrolls itself; inside a `native_scroll` it takes
//! the page's scrolling and the scroll around it yields.
//!
//! Each row's control is the shared builder's hosted UIKit control, realized inside a container
//! view of the row's own that the row's cell lays out as Settings lays out a value: trailing at
//! the cell's layout margin, under the title at accessibility sizes, across a row without a
//! title. A control is keyed by its row, never by a reused cell, and moves with the cell natively.
//!
//! A row whose control is GPUI drawing rather than hosted views keeps UIKit's own cell and
//! background; the cell is masked clear over the control's frame, and GPUI draws the card's fill
//! and the content there, at the cell's live frame. While such a row is on screen the list draws
//! GPUI inside its own scroll callbacks, so the drawing moves in the same transaction as the cell.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ptr::NonNull;
use std::rc::{Rc, Weak};

use block2::RcBlock;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AsyncWindowContext, AvailableSpace, Bounds, ContentMask, Element, ElementId,
    GlobalElementId, Hsla, InspectorElementId, InteractiveElement, IntoElement, LayoutId,
    ParentElement, Pixels, Point, SharedString, Style, Styled, Window, div, fill, px, relative,
    size,
};
use objc2::rc::{Allocated, Retained, Weak as ObjcWeak};
use objc2::runtime::{AnyObject, Bool, NSObjectProtocol, ProtocolObject};
use objc2::{ClassType, DefinedClass, MainThreadOnly, define_class, msg_send, sel};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{MainThreadMarker, NSArray, NSIndexPath, NSObject, NSString};
use objc2_ui_kit::{
    NSDiffableDataSourceSnapshot, NSDirectionalEdgeInsets, NSIndexPathUIKitAdditions,
    NSObjectUIAccessibility, UIAccessibilityExpandedStatus, UIAccessibilityTraitSelected,
    UICellAccessory, UICellAccessoryCheckmark, UICellAccessoryCustomView,
    UICellAccessoryDisclosureIndicator, UICellAccessoryOutlineDisclosure,
    UICellAccessoryOutlineDisclosureStyle, UICellAccessoryPlacement, UICellConfigurationState,
    UICollectionElementKindSectionFooter, UICollectionElementKindSectionHeader,
    UICollectionLayoutListAppearance, UICollectionLayoutListConfiguration,
    UICollectionLayoutListFooterMode, UICollectionLayoutListHeaderMode, UICollectionReusableView,
    UICollectionView, UICollectionViewCell, UICollectionViewCompositionalLayout,
    UICollectionViewDelegate, UICollectionViewDiffableDataSource, UICollectionViewLayoutAttributes,
    UICollectionViewListCell, UICollectionViewScrollPosition, UIColor,
    UIContentSizeCategoryIsAccessibilityCategory, UIContextualAction, UIContextualActionStyle,
    UIGestureRecognizer, UIGestureRecognizerDelegate, UIImage, UIListContentConfiguration,
    UIResponder, UIScrollView, UIScrollViewContentInsetAdjustmentBehavior, UIScrollViewDelegate,
    UISwipeActionsConfiguration, UITapGestureRecognizer, UITextField, UITraitCollection,
    UITraitEnvironment, UIUserInterfaceLayoutDirection, UIView,
};

use crate::controls::form::{
    Disclosure, FormRow, FormSection, NativeForm, RowHandler, RowKind, SwipeAction, Swipes,
};
use crate::controls::{native_popup, native_secure_field, native_switch, native_text_field};
use crate::core::element::ComposedElement;
use crate::core::theme::SystemColor;
use crate::core::value::{element_key, hash_of};
use crate::platform::ios::form_layout::{self, Margins, Placement};
use crate::platform::ios::host::{Layer, NativeHost, defer};
use crate::platform::ios::system::color::{from_uicolor, to_uicolor};
use crate::platform::ios::system::tokens::ui_system_color;
use crate::platform::ios::uikit::{fitting_size_keyed, gpui_view, guard};

thread_local! {
    static IN_ROW: Cell<Option<Placement>> = const { Cell::new(None) };
}

/// Whether a control is being realized inside a form row, where a button is plain tinted text.
pub(crate) fn in_form_row() -> bool {
    IN_ROW.get().is_some()
}

/// Where the form row a control is being realized in places it, if it is in one.
pub(crate) fn form_row_placement() -> Option<Placement> {
    IN_ROW.get()
}

fn in_row<R>(placement: Placement, run: impl FnOnce() -> R) -> R {
    let previous = IN_ROW.replace(Some(placement));
    let result = run();
    IN_ROW.set(previous);
    result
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
    /// A choice row's state: the chosen one shows UIKit's checkmark.
    chosen: Option<bool>,
    /// An expander's state, which its outline disclosure shows.
    expanded: Option<bool>,
    activate: Option<Activate>,
    swipe: Swipes,
}

/// How a row's control is laid into its cell this frame.
#[derive(Copy, Clone, PartialEq)]
struct Laid {
    size: (f64, f64),
    placement: Placement,
    /// GPUI draws it: the cell is clear over its frame.
    drawn: bool,
}

impl Row {
    fn look(&self, control: Option<Laid>) -> u64 {
        hash_of((
            &self.title,
            &self.subtitle,
            &self.icon,
            self.tone,
            self.enabled,
            self.depth,
            self.disclosure,
            self.chosen,
            self.expanded,
            self.activate.is_some(),
            control.map(|laid| {
                (
                    laid.size.0.to_bits(),
                    laid.size.1.to_bits(),
                    laid.placement,
                    laid.drawn,
                )
            }),
        ))
    }
}

struct SectionLook {
    id: String,
    title: Option<SharedString>,
    footer: Option<SharedString>,
    rows: Vec<String>,
}

/// What the cells report back to GPUI as they lay out.
#[derive(Default)]
struct Metrics {
    /// A row's width between its layout margins.
    room: Cell<f64>,
    cx: RefCell<Option<AsyncWindowContext>>,
}

impl Metrics {
    fn report_room(&self, room: f64) {
        if (self.room.replace(room) - room).abs() > 0.5 {
            if let Some(cx) = self.cx.borrow().as_ref() {
                defer(cx, |window, _| window.refresh());
            }
        }
    }
}

/// A form's rows, sections and controls, shared by the GPUI element and UIKit's callbacks.
#[derive(Default)]
struct Model {
    sections: Vec<SectionLook>,
    rows: HashMap<String, Row>,
    /// Each row's control container and how it is laid, by row id: a reused cell takes the
    /// container of the row it now shows.
    containers: HashMap<String, (Retained<UIView>, Laid)>,
    suffixes: HashMap<String, Retained<UIView>>,
    looks: HashMap<String, u64>,
    section_looks: Vec<u64>,
    cx: Option<AsyncWindowContext>,
    native: Option<gpui_ios::NativeWindow>,
    /// Rows whose control painted no hosted view last frame: GPUI draws them.
    drawn: HashSet<String>,
    /// What UIKit was last handed, hashed.
    digest: Option<u64>,
    /// Where each row's control lay within its room last frame.
    offsets: HashMap<String, Point<Pixels>>,
    /// The row the app last asked to scroll to, once it has.
    scrolled: Option<String>,
}

/// Everything about `sections` that UIKit shows, so an unchanged frame is skipped whole.
fn form_digest(sections: &[Prepared], laid: &HashMap<String, Laid>) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for prepared in sections {
        prepared.id.hash(&mut hasher);
        prepared.section.title.hash(&mut hasher);
        prepared.section.description.hash(&mut hasher);
        for (id, row) in &prepared.rows {
            id.hash(&mut hasher);
            row.look(laid.get(id).copied()).hash(&mut hasher);
        }
    }
    // A map's order changes from frame to frame: the headers are summed, not chained.
    let headers =
        laid.iter()
            .filter(|(id, _)| id.ends_with("/header"))
            .fold(0u64, |sum, (id, laid)| {
                sum.wrapping_add(hash_of((id, laid.size.0.to_bits(), laid.size.1.to_bits())))
            });
    headers.hash(&mut hasher);
    hasher.finish()
}

impl ComposedElement for NativeForm {
    fn render(&mut self, window: &mut Window, cx: &mut App) -> AnyElement {
        let mut list = FormList {
            id: self.id.clone(),
            sections: Vec::new(),
            controls: Vec::new(),
            scroll_to: self.scroll_to.take().map(|row| row.to_string()),
        };
        let mut seen = HashSet::new();
        let accessibility = accessibility_size(&gpui_view(window).traitCollection());
        for (index, mut section) in std::mem::take(&mut self.sections).into_iter().enumerate() {
            let id = format!("section-{index}");
            let mut rows = Vec::new();
            for row in std::mem::take(&mut section.rows) {
                flatten(
                    row,
                    0,
                    accessibility,
                    &mut seen,
                    &mut rows,
                    &mut list.controls,
                    window,
                    cx,
                );
            }
            if let Some(suffix) = section.header_suffix.take() {
                list.controls.push(Control {
                    key: format!("{id}/header"),
                    element: suffix,
                    title: SharedString::default(),
                    header: true,
                    extent: Rc::default(),
                    placement: Placement::Trailing,
                    origin: Point::default(),
                    size: gpui::Size::default(),
                    hole: None,
                    offset: Point::default(),
                });
            }
            list.sections.push(Prepared { id, section, rows });
        }
        match self.header.take() {
            Some(header) => div()
                .size_full()
                .flex()
                .flex_col()
                .child(div().flex_none().child(header))
                .child(list)
                .into_any_element(),
            None => list.into_any_element(),
        }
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
    /// The row's title, which the control's room leaves space for.
    title: SharedString,
    /// A section header's suffix, which sits beside the header's own title.
    header: bool,
    /// Where the control itself lies in its room, once laid out.
    extent: Rc<Cell<Bounds<Pixels>>>,
    placement: Placement,
    origin: Point<Pixels>,
    size: gpui::Size<Pixels>,
    /// Its container's frame in the window, while GPUI draws it.
    hole: Option<Bounds<Pixels>>,
    /// Where the control lies from `origin`: the container starts there.
    offset: Point<Pixels>,
}

#[allow(clippy::too_many_arguments)]
fn flatten(
    row: FormRow,
    depth: usize,
    accessibility: bool,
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
        swipe,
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
    let mut control: Option<AnyElement> = None;
    let mut activate: Option<Activate> = None;
    let mut disclosure = false;
    let mut chosen = None;
    let mut outline = None;
    let mut disclosed = Vec::new();
    match kind {
        RowKind::Plain {
            control: element,
            on_activate,
        } => {
            control = element;
            if let Some(handler) = on_activate {
                activate = Some(Rc::new(move |window, cx| handler(&(), window, cx)));
                disclosure = true;
            }
        }
        RowKind::Switch { on, on_change } => {
            control = Some(
                native_switch("switch", on)
                    .enabled(enabled)
                    .accessible_label(title.clone())
                    .on_change(move |on, window, cx| on_change(on, window, cx))
                    .into_any_element(),
            );
        }
        RowKind::Popup {
            items,
            selected,
            on_change,
        } => {
            control = Some(
                native_popup("popup", selected)
                    .items(items.iter().map(|item| item.to_string()))
                    .enabled(enabled)
                    .accessible_label(title.clone())
                    .on_change(move |index, window, cx| on_change(index, window, cx))
                    .into_any_element(),
            );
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
            control = Some(
                field
                    .placeholder(title.clone())
                    .borderless()
                    .stretch()
                    .enabled(enabled)
                    .on_change(move |text, window, cx| on_change(text, window, cx))
                    .into_any_element(),
            );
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
            outline = Some(state.open);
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
        RowKind::Choice {
            chosen: state,
            on_choose,
        } => {
            chosen = Some(state);
            activate = Some(Rc::new(move |window, cx| on_choose(&(), window, cx)));
        }
    }
    if let Some(element) = control {
        let placement = form_layout::placement(!title.is_empty(), accessibility);
        let extent = Rc::new(Cell::new(Bounds::default()));
        controls.push(Control {
            key: key.clone(),
            // Laid out across the row's room: a control of its own size keeps it, anything else
            // (a field, a composed row) takes the room, except under a stacked title, where a
            // composed row hugs its content from the leading edge. The cell then places what
            // it took.
            element: div()
                .id(ElementId::Name(key.clone().into()))
                .w_full()
                .flex()
                .flex_col()
                .when(placement == Placement::Stacked, |column| {
                    column.items_start()
                })
                .child(Extent {
                    child: element,
                    bounds: extent.clone(),
                })
                .into_any_element(),
            extent,
            title: title.clone(),
            header: false,
            placement,
            origin: Point::default(),
            size: gpui::Size::default(),
            hole: None,
            offset: Point::default(),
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
            chosen,
            expanded: outline,
            activate: activate.filter(|_| enabled),
            swipe: if enabled { swipe } else { Swipes::default() },
        },
    ));
    for row in disclosed {
        flatten(
            row,
            depth + 1,
            accessibility,
            seen,
            out,
            controls,
            window,
            cx,
        );
    }
}

/// Records where its child is laid out, and is otherwise its child.
struct Extent {
    child: AnyElement,
    bounds: Rc<Cell<Bounds<Pixels>>>,
}

impl IntoElement for Extent {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for Extent {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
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
        self.bounds.set(bounds);
        self.child.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}

struct FormList {
    id: ElementId,
    sections: Vec<Prepared>,
    controls: Vec<Control>,
    scroll_to: Option<String>,
}

impl IntoElement for FormList {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

/// What the element keeps between frames: where it started, and the list it realized.
#[derive(Default)]
struct Held {
    top: Pixels,
    list: Option<Retained<List>>,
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
            window.with_element_state::<Held, _>(id, |held, _| {
                let held = held.unwrap_or_default();
                (held.top, held)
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
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let list = id.and_then(|id| {
            window.with_element_state::<Held, _>(id, |held, _| {
                let held = held.unwrap_or_default();
                (held.list.clone(), held)
            })
        });
        let reported = list
            .as_ref()
            .map_or(0., |list| list.ivars().metrics.room.get());
        let inside = if reported > 0. {
            reported
        } else {
            f64::from(bounds.size.width) - ROW_MARGINS
        };
        window.with_content_mask(Some(ContentMask::default()), |window| {
            for control in &mut self.controls {
                let room = (!control.header).then(|| {
                    px(
                        form_layout::room(control.placement, inside, title_width(&control.title))
                            as f32,
                    )
                });
                control.hole = list
                    .as_ref()
                    .and_then(|list| list.live_frame(&control.key, window));
                let offset = list
                    .as_ref()
                    .and_then(|list| {
                        list.ivars()
                            .model
                            .borrow()
                            .offsets
                            .get(&control.key)
                            .copied()
                    })
                    .unwrap_or_default();
                control.origin = control
                    .hole
                    .map(|hole| hole.origin - offset)
                    .unwrap_or_default();
                let width = room.map_or(AvailableSpace::MaxContent, AvailableSpace::Definite);
                in_row(control.placement, || {
                    control.size = control.element.layout_as_root(
                        gpui::size(width, AvailableSpace::MinContent),
                        window,
                        cx,
                    );
                    control.element.prepaint_at(control.origin, window, cx);
                });
                if !control.header {
                    let extent = control.extent.get();
                    control.offset = extent.origin - control.origin;
                    control.size = extent.size;
                }
            }
        });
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
        let host = NativeHost::get(window, cx);
        // The list runs to the window's bottom edge, under the home indicator, as a page's list
        // does: its own content insets keep the last row clear of it, not a clip.
        let mut mask = window.content_mask().bounds;
        mask.size.height = mask
            .size
            .height
            .max(window.viewport_size().height - mask.origin.y);
        // A page's list runs under its bars and scrolls its rows under them, inside the page's
        // view, where the bars give it their scroll edge effect.
        let outermost = !crate::platform::ios::scroll::is_nested();
        let under = outermost
            .then(|| crate::platform::ios::tabs::under_bars(window, cx, bounds))
            .flatten();
        let frame = under.map_or(bounds, |under| under.frame);
        let mask = mask.union(&frame);
        let page = outermost
            .then(|| crate::platform::ios::tabs::page_view(window, cx))
            .flatten();
        let place = || {
            host.place(element_key(id), Layer::Above, frame, mask, |mtm, _| {
                List::new(mtm)
            })
        };
        let list = match page {
            Some(page) => {
                let origin = page.convertPoint_toView(CGPoint::ZERO, Some(&gpui_view(window)));
                let origin = gpui::point(px(origin.x as f32), px(origin.y as f32));
                let mut placed = None;
                NativeHost::within(&page, origin, || placed = Some(place()));
                placed.expect("within runs its closure")
            }
            None => place(),
        };
        list.sync_under_bars(under.map(|under| (under.top, under.bottom)));
        list.sync_keyboard(crate::core::scroll::keyboard_inset(
            frame.intersect(&mask).bottom().to_f64(),
            window.fully_visible_bounds().bottom().to_f64(),
            list.safeAreaInsets().bottom,
        ));
        if let Some(id) = id {
            let top = bounds.origin.y;
            let moved = window.with_element_state::<Held, _>(id, |held, _| {
                let moved = held.as_ref().is_none_or(|held| held.top != top);
                (
                    moved,
                    Held {
                        top,
                        list: Some(list.clone()),
                    },
                )
            });
            if moved {
                redraw(window, cx);
            }
        }
        if !crate::platform::ios::scroll::is_nested() {
            crate::platform::ios::tabs::page_scrolls(window, cx, &list);
        }
        crate::platform::ios::scroll::yield_to_inner();
        let model = list.ivars().model.clone();
        {
            let mut model = model.borrow_mut();
            model.cx = Some(window.to_async(cx));
            if model.native.is_none() {
                model.native = gpui_ios::NativeWindow::from_window_handle(window);
            }
        }
        list.ivars().metrics.cx.replace(Some(window.to_async(cx)));
        let mtm = MainThreadMarker::from(&*list);

        let drawn_before = model.borrow().drawn.clone();
        let colors = (!drawn_before.is_empty()).then(|| list.fills());
        // In a sheet the list shows the sheet's one surface, which its root paints, so the
        // header and anything GPUI draws above the list match the page behind the cards.
        let in_sheet = crate::controls::sheet::is_sheet_window(window);
        list.set_clear(colors.is_some() || in_sheet);
        if let Some((page, _)) = colors.filter(|_| !in_sheet) {
            window.paint_quad(fill(frame, page));
        }

        // Controls first, so every cell UIKit configures finds its row's container ready.
        let mut laid = HashMap::new();
        let mut drawn = HashSet::new();
        let mut drew_any = false;
        for control in &mut self.controls {
            let header = control.header;
            let container = {
                let mut model = model.borrow_mut();
                if header {
                    model
                        .suffixes
                        .entry(control.key.clone())
                        .or_insert_with(|| container_view(mtm))
                        .clone()
                } else {
                    model
                        .containers
                        .entry(control.key.clone())
                        .or_insert_with(|| {
                            (
                                container_view(mtm),
                                Laid {
                                    size: (0., 0.),
                                    placement: Placement::Trailing,
                                    drawn: false,
                                },
                            )
                        })
                        .0
                        .clone()
                }
            };
            let size = CGSize::new(
                f64::from(control.size.width).ceil(),
                f64::from(control.size.height).ceil(),
            );
            // The cell places the container; only its size is the row's to set.
            let mut frame = container.frame();
            if frame.size != size {
                frame.size = size;
                container.setFrame(frame);
            }
            let was_drawn = drawn_before.contains(&control.key);
            let shown = was_drawn && container.window().is_some();
            let at = control.origin + control.offset;
            // The container's own frame, on the pixel grid the cell's fill is cut on.
            let hole = control
                .hole
                .unwrap_or(Bounds {
                    origin: at,
                    size: control.size,
                })
                .intersect(&bounds);
            let content = if shown {
                if let Some((_, card)) = colors {
                    window.paint_quad(fill(hole, card));
                }
                // GPUI cannot draw past the mask around the list (a scroll's safe area): there
                // the cell keeps its own fill.
                let drawable = hole
                    .intersect(&window.content_mask().bounds)
                    .intersect(&window.fully_visible_bounds());
                cut_hole(&container, drawable, &gpui_view(window));
                drew_any = true;
                ContentMask { bounds: hole }
            } else {
                ContentMask::default()
            };
            let placed = window.with_content_mask(Some(content), |window| {
                in_row(control.placement, || {
                    NativeHost::within(&container, at, || control.element.paint(window, cx))
                })
            });
            let rect = |bounds: Bounds<Pixels>| {
                (
                    f64::from(bounds.origin.x),
                    f64::from(bounds.origin.y),
                    f64::from(bounds.size.width),
                    f64::from(bounds.size.height),
                )
            };
            let extent = Bounds {
                origin: Point::default(),
                size: control.size,
            };
            let is_drawn = !header && !form_layout::covers(placed.map(rect), rect(extent));
            if is_drawn {
                drawn.insert(control.key.clone());
            }
            if is_drawn != was_drawn {
                redraw(window, cx);
            }
            laid.insert(
                control.key.clone(),
                Laid {
                    size: (size.width, size.height),
                    placement: control.placement,
                    drawn: is_drawn,
                },
            );
        }
        {
            let mut model = model.borrow_mut();
            model.drawn = drawn;
            model.offsets = self
                .controls
                .iter()
                .map(|control| (control.key.clone(), control.offset))
                .collect();
            if drew_any {
                if let Some(native) = &model.native {
                    native.sync_next_present();
                }
            }
        }
        list.apply(std::mem::take(&mut self.sections), laid);
        // Under a page's bars, only once the list clears them, or the row would land under them.
        let settled = under.is_some() || !crate::platform::ios::tabs::is_installed(window, cx);
        if let Some(row) = self.scroll_to.take().filter(|_| settled) {
            list.ask_scroll_to(row);
        }
    }
}

/// Opens the fill of the cell holding `container` over `hole`, in GPUI's view.
fn cut_hole(container: &UIView, hole: Bounds<Pixels>, root: &UIView) {
    let Some(content) = container.superview() else {
        return;
    };
    let Some(cell) = content
        .superview()
        .and_then(|cell| cell.downcast::<FormCell>().ok())
    else {
        return;
    };
    let rect = CGRect::new(
        CGPoint::new(hole.origin.x.into(), hole.origin.y.into()),
        CGSize::new(
            f64::from(hole.size.width).max(0.),
            f64::from(hole.size.height).max(0.),
        ),
    );
    cell.set_hole(Some(content.convertRect_fromView(rect, Some(root))));
}

/// Asks for another frame from paint, where `Window::refresh` does nothing.
fn redraw(window: &Window, cx: &App) {
    defer(&window.to_async(cx), |window, _| window.refresh());
}

fn accessibility_size(traits: &UITraitCollection) -> bool {
    // SAFETY: reading a trait collection's content size category, a UIKit string constant.
    let category = unsafe { traits.preferredContentSizeCategory() };
    UIContentSizeCategoryIsAccessibilityCategory(&category)
}

/// How wide UIKit sets `title` in a row, measured once per title and text size.
fn title_width(title: &str) -> f64 {
    if title.is_empty() {
        return 0.;
    }
    fitting_size_keyed("NGFormTitle", hash_of(title), |mtm| {
        let label = objc2_ui_kit::UILabel::new(mtm);
        // SAFETY: the body font, which the label copies.
        unsafe {
            label.setFont(Some(&objc2_ui_kit::UIFont::preferredFontForTextStyle(
                objc2_ui_kit::UIFontTextStyleBody,
            )))
        };
        label.setText(Some(&NSString::from_str(title)));
        label.sizeThatFits(CGSize::new(f64::MAX, f64::MAX))
    })
    .width
    .ceil()
}

fn container_view(mtm: MainThreadMarker) -> Retained<UIView> {
    UIView::initWithFrame(UIView::alloc(mtm), CGRect::ZERO)
}

/// Settings' resolved colors under `traits`: the page behind the cards, and a card.
fn resolved(color: Retained<UIColor>, traits: &UITraitCollection) -> Hsla {
    from_uicolor(&color.resolvedColorWithTraitCollection(traits)).unwrap_or_default()
}

struct ListIvars {
    model: Rc<RefCell<Model>>,
    metrics: Rc<Metrics>,
    source: RefCell<Option<Retained<UICollectionViewDiffableDataSource<NSString, NSString>>>>,
    clear: Cell<bool>,
    tap: OnceCell<Retained<TapAway>>,
    /// The insets that clear a page's bars while the list runs under them.
    under: Cell<Option<(f64, f64)>>,
    /// A row to scroll to after the next layout pass, and how many passes it may still take.
    scroll_to: RefCell<Option<(String, u8)>>,
}

/// Layout passes a scroll to a row may take to land as the rows above it size themselves.
const SCROLL_PASSES: u8 = 4;

define_class!(
    /// A tap in the list outside the field being edited ends editing, as a tap on another row
    /// or a control does in Settings. It watches alongside every other gesture and cancels none.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NGFormTapAway"]
    #[ivars = ObjcWeak<UIView>]
    struct TapAway;

    unsafe impl NSObjectProtocol for TapAway {}

    unsafe impl UIGestureRecognizerDelegate for TapAway {
        #[unsafe(method(gestureRecognizer:shouldRecognizeSimultaneouslyWithGestureRecognizer:))]
        fn simultaneous(&self, _: &UIGestureRecognizer, _: &UIGestureRecognizer) -> bool {
            true
        }
    }

    impl TapAway {
        #[unsafe(method(tapped:))]
        fn tapped(&self, gesture: &UIGestureRecognizer) {
            guard(|| {
                let Some(list) = self.ivars().load() else {
                    return;
                };
                let point = gesture.locationInView(Some(&list));
                let mut hit = list.hitTest_withEvent(point, None);
                while let Some(view) = hit {
                    if view.isKindOfClass(UITextField::class()) {
                        return;
                    }
                    if std::ptr::eq(&*view, &*list) {
                        break;
                    }
                    hit = view.superview();
                }
                list.endEditing(true);
            })
        }
    }
);

impl TapAway {
    fn install(list: &UIView) -> Retained<Self> {
        let mtm = MainThreadMarker::from(list);
        let this =
            Self::alloc(mtm).set_ivars(ObjcWeak::from_retained(&objc2::Message::retain(list)));
        // SAFETY: NSObject's `init`.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        // SAFETY: the target answers `tapped:`, and the list keeps it alive in its ivars.
        let tap = unsafe {
            UITapGestureRecognizer::initWithTarget_action(
                UITapGestureRecognizer::alloc(mtm),
                Some(&this),
                Some(sel!(tapped:)),
            )
        };
        tap.setCancelsTouchesInView(false);
        tap.setDelegate(Some(ProtocolObject::from_ref(&*this)));
        list.addGestureRecognizer(&tap);
        this
    }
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

    impl List {
        #[unsafe(method(layoutSubviews))]
        fn layout_subviews(&self) {
            // SAFETY: UIKit's own layout pass runs first, as overrides of it must.
            let _: () = unsafe { msg_send![super(self), layoutSubviews] };
            guard(|| self.land_scroll());
        }
    }

    unsafe impl UIScrollViewDelegate for List {
        #[unsafe(method(scrollViewDidScroll:))]
        fn did_scroll(&self, _: &UIScrollView) {
            guard(|| self.follow());
        }
    }

    unsafe impl UICollectionViewDelegate for List {
        #[unsafe(method(collectionView:shouldHighlightItemAtIndexPath:))]
        fn should_highlight(&self, _: &UICollectionView, path: &NSIndexPath) -> bool {
            guard(|| {
                self.row_at(path, |row| row.activate.is_some())
                    .unwrap_or(false)
            })
        }

        #[unsafe(method(collectionView:didSelectItemAtIndexPath:))]
        fn did_select(&self, view: &UICollectionView, path: &NSIndexPath) {
            guard(|| {
                view.deselectItemAtIndexPath_animated(path, true);
                let activate = self.row_at(path, |row| row.activate.clone()).flatten();
                let cx = self.ivars().model.borrow().cx.clone();
                if let (Some(activate), Some(cx)) = (activate, cx) {
                    defer(&cx, move |window, cx| activate(window, cx));
                }
            })
        }
    }
);

type SwipeProvider = RcBlock<dyn Fn(NonNull<NSIndexPath>) -> *mut UISwipeActionsConfiguration>;

/// The swipe actions of the row at an index path, read when the person starts the swipe.
fn swipe_provider(slot: &Rc<OnceCell<ObjcWeak<List>>>, leading: bool) -> SwipeProvider {
    let slot = slot.clone();
    RcBlock::new(
        move |path: NonNull<NSIndexPath>| -> *mut UISwipeActionsConfiguration {
            guard(|| {
                let Some(list) = slot.get().and_then(ObjcWeak::load) else {
                    return std::ptr::null_mut();
                };
                // SAFETY: UIKit passes a live index path for the call.
                let path = unsafe { path.as_ref() };
                let actions = list
                    .row_at(path, |row| {
                        if leading {
                            row.swipe.leading.clone()
                        } else {
                            row.swipe.trailing.clone()
                        }
                    })
                    .unwrap_or_default();
                let cx = list.ivars().model.borrow().cx.clone();
                let Some(cx) = cx.filter(|_| !actions.is_empty()) else {
                    return std::ptr::null_mut();
                };
                let mtm = MainThreadMarker::from(&*list);
                let actions: Vec<Retained<UIContextualAction>> = actions
                    .into_iter()
                    .map(|action| contextual_action(mtm, &cx, action))
                    .collect();
                let refs: Vec<&UIContextualAction> =
                    actions.iter().map(|action| &**action).collect();
                let configuration = UISwipeActionsConfiguration::configurationWithActions(
                    &NSArray::from_slice(&refs),
                    mtm,
                );
                // Destructive work is never a full swipe away.
                configuration.setPerformsFirstActionWithFullSwipe(false);
                Retained::autorelease_return(configuration)
            })
        },
    )
}

fn contextual_action(
    mtm: MainThreadMarker,
    cx: &AsyncWindowContext,
    action: SwipeAction,
) -> Retained<UIContextualAction> {
    let style = if action.destructive {
        UIContextualActionStyle::Destructive
    } else {
        UIContextualActionStyle::Normal
    };
    let handler = {
        let (cx, on_swipe) = (cx.clone(), action.on_swipe.clone());
        RcBlock::new(
            move |_: NonNull<UIContextualAction>,
                  _: NonNull<UIView>,
                  done: NonNull<block2::DynBlock<dyn Fn(Bool)>>| {
                guard(|| {
                    // SAFETY: UIKit's completion block, live for the call.
                    unsafe { done.as_ref() }.call((Bool::YES,));
                    let on_swipe = on_swipe.clone();
                    defer(&cx, move |window, cx| on_swipe(window, cx));
                })
            },
        )
    };
    // SAFETY: the block is valid for the call, and UIKit copies it into the action.
    let made = unsafe {
        UIContextualAction::contextualActionWithStyle_title_handler(
            style,
            Some(&NSString::from_str(&action.title)),
            RcBlock::as_ptr(&handler),
            mtm,
        )
    };
    if let Some(symbol) = &action.symbol {
        made.setImage(UIImage::systemImageNamed(&NSString::from_str(symbol)).as_deref());
    }
    if let Some(tint) = action.tint {
        made.setBackgroundColor(Some(&to_uicolor(tint)));
    }
    made
}

const ROW: &str = "row";
const CARD_MARGIN: f64 = 20.;
/// Marks a control container laid straight into a cell's content view.
const HOSTED: isize = 0x4E47;
/// The inset-grouped list's card margins and a cell's layout margins, both sides: the room a
/// row has until its cells report their own.
const ROW_MARGINS: f64 = 2. * (20. + 16.);
const HEADER: &str = "header";
const FOOTER: &str = "footer";

impl List {
    /// Keeps the rows clear of the keyboard, as a list in a view controller is kept: the
    /// keyboard's overlap is added under the content, and a field being edited scrolls up over
    /// it as the keyboard rises.
    fn sync_keyboard(&self, keyboard: f64) {
        let floor = self.ivars().under.get().map_or(0., |(_, bottom)| bottom);
        let bottom = keyboard.max(floor);
        let mut inset = self.contentInset();
        if (inset.bottom - bottom).abs() < 0.5 {
            return;
        }
        let rising = bottom > inset.bottom && keyboard > floor;
        inset.bottom = bottom;
        self.setContentInset(inset);
        let mut indicator = self.verticalScrollIndicatorInsets();
        indicator.bottom = bottom;
        self.setVerticalScrollIndicatorInsets(indicator);
        if rising {
            if let Some(field) = editing_in(self) {
                crate::platform::ios::uikit::reveal(&field);
            }
        }
    }
    /// Puts `row` at the top of what shows, once per row asked for. The scroll waits for UIKit's
    /// own layout pass: rows size themselves only as they come into view, so it repeats until
    /// the sizes above the row stop moving it.
    fn ask_scroll_to(&self, row: String) {
        if self.ivars().model.borrow().scrolled.as_ref() == Some(&row) {
            return;
        }
        self.ivars().model.borrow_mut().scrolled = Some(row.clone());
        self.ivars().scroll_to.replace(Some((row, SCROLL_PASSES)));
        self.setNeedsLayout();
    }

    /// Runs after UIKit lays the list out, while a scroll asked for is still landing.
    fn land_scroll(&self) {
        let Some((row, passes)) = self.ivars().scroll_to.take() else {
            return;
        };
        let Some(source) = self.ivars().source.borrow().clone() else {
            return;
        };
        let Some(path) = source.indexPathForItemIdentifier(&NSString::from_str(&row)) else {
            return;
        };
        let before = self.contentOffset();
        self.scrollToItemAtIndexPath_atScrollPosition_animated(
            &path,
            UICollectionViewScrollPosition::Top,
            false,
        );
        let moved = (self.contentOffset().y - before.y).abs() > 0.5;
        if moved && passes > 1 {
            self.ivars().scroll_to.replace(Some((row, passes - 1)));
            self.setNeedsLayout();
        }
    }

    /// Under a page's bars the list keeps clear of them itself, as UIKit's automatic insets
    /// would inside the page: the bar watches this list's offset to fold its large title.
    fn sync_under_bars(&self, under: Option<(f64, f64)>) {
        let was = self.ivars().under.replace(under);
        if was == under {
            return;
        }
        let old_top = self.adjustedContentInset().top;
        self.setContentInsetAdjustmentBehavior(if under.is_some() {
            UIScrollViewContentInsetAdjustmentBehavior::Never
        } else {
            UIScrollViewContentInsetAdjustmentBehavior::Automatic
        });
        let top = under.map_or(0., |(top, _)| top);
        let mut inset = self.contentInset();
        inset.top = top;
        inset.bottom = under.map_or(0., |(_, bottom)| bottom);
        self.setContentInset(inset);
        let mut indicator = self.verticalScrollIndicatorInsets();
        indicator.top = top;
        indicator.bottom = inset.bottom;
        self.setVerticalScrollIndicatorInsets(indicator);
        let mut offset = self.contentOffset();
        if let Some(rest) =
            crate::platform::ios::navigation::under_bars::rest_offset(offset.y, old_top, top)
        {
            offset.y = rest;
            self.setContentOffset(offset);
        }
    }

    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let configuration = UICollectionLayoutListConfiguration::initWithAppearance(
            UICollectionLayoutListConfiguration::alloc(mtm),
            UICollectionLayoutListAppearance::InsetGrouped,
        );
        configuration.setHeaderMode(UICollectionLayoutListHeaderMode::Supplementary);
        configuration.setFooterMode(UICollectionLayoutListFooterMode::Supplementary);
        // The page color is a background view, so a list with GPUI-drawn rows can hide it.
        configuration.setBackgroundColor(Some(&UIColor::clearColor()));
        let slot: Rc<OnceCell<ObjcWeak<List>>> = Rc::new(OnceCell::new());
        let (leading, trailing) = (swipe_provider(&slot, true), swipe_provider(&slot, false));
        // SAFETY: the blocks are valid for the calls, and UIKit copies them.
        unsafe {
            configuration.setLeadingSwipeActionsConfigurationProvider(RcBlock::as_ptr(&leading));
            configuration.setTrailingSwipeActionsConfigurationProvider(RcBlock::as_ptr(&trailing));
        }
        let layout =
            UICollectionViewCompositionalLayout::layoutWithListConfiguration(&configuration);
        let this = Self::alloc(mtm).set_ivars(ListIvars {
            model: Rc::new(RefCell::new(Model::default())),
            metrics: Rc::new(Metrics::default()),
            source: RefCell::new(None),
            clear: Cell::new(false),
            tap: OnceCell::new(),
            under: Cell::new(None),
            scroll_to: RefCell::new(None),
        });
        // SAFETY: UICollectionView's designated initializer, with a list layout.
        let this: Retained<Self> = unsafe {
            msg_send![super(this), initWithFrame: CGRect::ZERO, collectionViewLayout: &*layout]
        };
        let _ = slot.set(ObjcWeak::from_retained(&this));
        // SAFETY: registering UIKit's own list cell class, and its subclass for rows, under
        // fixed identifiers.
        unsafe {
            this.registerClass_forCellWithReuseIdentifier(
                Some(FormCell::class()),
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
        let page = UIView::initWithFrame(UIView::alloc(mtm), CGRect::ZERO);
        page.setBackgroundColor(Some(&UIColor::systemGroupedBackgroundColor()));
        this.setBackgroundView(Some(&page));
        this.setBackgroundColor(Some(&UIColor::clearColor()));
        this.setScrollsToTop(true);
        // Settings keeps its cards 20 pt from the screen's edges, where a bare list would use 16.
        let mut margins = this.directionalLayoutMargins();
        margins.leading = CARD_MARGIN;
        margins.trailing = CARD_MARGIN;
        this.setDirectionalLayoutMargins(margins);
        this.setKeyboardDismissMode(objc2_ui_kit::UIScrollViewKeyboardDismissMode::Interactive);
        // SAFETY: the list is its own delegate and outlives being one.
        unsafe { this.setDelegate(Some(ProtocolObject::from_ref(&*this))) };
        let _ = this.ivars().tap.set(TapAway::install(&this));

        let model = Rc::downgrade(&this.ivars().model);
        let metrics = Rc::downgrade(&this.ivars().metrics);
        let cells = RcBlock::new(
            move |view: NonNull<UICollectionView>,
                  path: NonNull<NSIndexPath>,
                  item: NonNull<AnyObject>| {
                guard(|| {
                    // SAFETY: UIKit passes its live collection view, index path and item.
                    let (view, path, item) =
                        unsafe { (view.as_ref(), path.as_ref(), item.as_ref()) };
                    let cell = view.dequeueReusableCellWithReuseIdentifier_forIndexPath(
                        &NSString::from_str(ROW),
                        path,
                    );
                    if let (Some(model), Some(id), Some(form_cell)) = (
                        model.upgrade(),
                        item.downcast_ref::<NSString>(),
                        cell.downcast_ref::<FormCell>(),
                    ) {
                        configure_row(form_cell, &model.borrow(), &id.to_string(), &metrics);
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
                guard(|| {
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

    /// Where GPUI draws the row's control: its container's frame in GPUI's view, while the row
    /// is GPUI's to draw and its cell is on screen.
    fn live_frame(&self, key: &str, window: &Window) -> Option<Bounds<Pixels>> {
        let model = self.ivars().model.borrow();
        if !model.drawn.contains(key) {
            return None;
        }
        let (container, _) = model.containers.get(key)?;
        container.window()?;
        let frame = container.convertRect_toView(container.bounds(), Some(&gpui_view(window)));
        Some(Bounds {
            origin: gpui::point(px(frame.origin.x as f32), px(frame.origin.y as f32)),
            size: gpui::size(px(frame.size.width as f32), px(frame.size.height as f32)),
        })
    }

    /// The page and card colors, resolved as the list resolves its own.
    fn fills(&self) -> (Hsla, Hsla) {
        let traits = self.traitCollection();
        (
            resolved(UIColor::systemGroupedBackgroundColor(), &traits),
            resolved(UIColor::secondarySystemGroupedBackgroundColor(), &traits),
        )
    }

    /// A list with GPUI-drawn rows shows GPUI through its own background, which GPUI paints.
    fn set_clear(&self, clear: bool) {
        if self.ivars().clear.replace(clear) == clear {
            return;
        }
        if let Some(page) = self.backgroundView() {
            page.setHidden(clear);
        }
    }

    /// The list scrolled: GPUI-drawn rows follow their cells in this same transaction.
    fn follow(&self) {
        let (cx, native) = {
            let model = self.ivars().model.borrow();
            if model.drawn.is_empty() {
                return;
            }
            (model.cx.clone(), model.native.clone())
        };
        let Some(mut cx) = cx else {
            return;
        };
        if cx.update(|window, _| window.refresh()).is_ok() {
            if let Some(native) = native {
                native.draw_now();
            }
        } else {
            defer(&cx, |window, _| window.refresh());
        }
    }

    /// Hands UIKit the new rows: a new snapshot when rows or sections come or go, otherwise
    /// only the rows and sections whose look changed are configured again.
    fn apply(&self, sections: Vec<Prepared>, laid: HashMap<String, Laid>) {
        let mut model = self.ivars().model.borrow_mut();
        // Most frames change nothing UIKit shows: the rows' handlers are new, nothing else.
        let digest = form_digest(&sections, &laid);
        if model.digest == Some(digest) {
            model.rows = sections
                .into_iter()
                .flat_map(|prepared| prepared.rows)
                .collect();
            return;
        }
        model.digest = Some(digest);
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
                looks.insert(id.clone(), row.look(laid.get(&id).copied()));
                ids.push(id.clone());
                rows.insert(id, row);
            }
            let header = laid
                .get(&format!("{}/header", prepared.id))
                .map(|laid| (laid.size.0.to_bits(), laid.size.1.to_bits()));
            section_looks.push(hash_of((
                &prepared.section.title,
                &prepared.section.description,
                header,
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
        for (id, held) in containers.iter_mut() {
            if let Some(laid) = laid.get(id) {
                held.1 = *laid;
            }
        }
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

/// The control a cell lays out, and how.
struct Hosted {
    container: Retained<UIView>,
    laid: Laid,
    /// The margin under a stacked row's title, before the control's room was added to it.
    text_bottom: f64,
    metrics: Weak<Metrics>,
}

#[derive(Default)]
struct CellIvars {
    hosted: RefCell<Option<Hosted>>,
    /// The card's fill around a GPUI-drawn control, while the row has one.
    fill: RefCell<Option<Retained<UIView>>>,
    /// An expander row's state, reported in the cell's configuration state so its outline
    /// disclosure points down while open.
    expanded: Cell<Option<bool>>,
}

define_class!(
    /// A list cell that lays its row's control out as UIKit lays out a value.
    #[unsafe(super(
        UICollectionViewListCell,
        UICollectionViewCell,
        UICollectionReusableView,
        UIView,
        UIResponder,
        NSObject
    ))]
    #[thread_kind = MainThreadOnly]
    #[name = "NGFormCell"]
    #[ivars = CellIvars]
    struct FormCell;

    impl FormCell {
        /// UIKit makes reused cells itself, through this initializer.
        #[unsafe(method_id(initWithFrame:))]
        fn init_with_frame(this: Allocated<Self>, frame: CGRect) -> Retained<Self> {
            let this = this.set_ivars(CellIvars::default());
            // SAFETY: UICollectionViewCell's designated initializer, with UIKit's own frame.
            unsafe { msg_send![super(this), initWithFrame: frame] }
        }

        #[unsafe(method_id(configurationState))]
        fn configuration_state(&self) -> Retained<UICellConfigurationState> {
            // SAFETY: UIKit's own state for the cell, which overrides may add to.
            let state: Retained<UICellConfigurationState> =
                unsafe { msg_send![super(self), configurationState] };
            if let Some(expanded) = self.ivars().expanded.get() {
                state.setExpanded(expanded);
            }
            state
        }

        #[unsafe(method(layoutSubviews))]
        fn layout_subviews(&self) {
            // SAFETY: UIKit's own layout pass runs first, as overrides of it must.
            let _: () = unsafe { msg_send![super(self), layoutSubviews] };
            guard(|| self.lay_control());
        }

        #[unsafe(method_id(preferredLayoutAttributesFittingAttributes:))]
        fn preferred_attributes(
            &self,
            attributes: &UICollectionViewLayoutAttributes,
        ) -> Retained<UICollectionViewLayoutAttributes> {
            // SAFETY: forwards UIKit's own argument to the superclass, which returns attributes.
            let fitted: Retained<UICollectionViewLayoutAttributes> = unsafe {
                msg_send![super(self), preferredLayoutAttributesFittingAttributes: attributes]
            };
            guard(|| {
                    if let Some(hosted) = self.ivars().hosted.borrow().as_ref() {
                        let mut size = fitted.size();
                        let height = form_layout::row_height(
                            hosted.laid.placement,
                            size.height,
                            hosted.laid.size.1,
                        );
                        if height > size.height {
                            size.height = height.ceil();
                            fitted.setSize(size);
                        }
                    }
                },
            );
            fitted
        }
    }
);

impl FormCell {
    fn lay_control(&self) {
        let held = self.ivars().hosted.borrow();
        let Some(hosted) = held.as_ref() else {
            return;
        };
        let content = self.contentView();
        if !hosted
            .container
            .superview()
            .is_some_and(|parent| std::ptr::eq(&*parent, &*content))
        {
            return;
        }
        let insets: NSDirectionalEdgeInsets = self.directionalLayoutMargins();
        let margins = Margins {
            top: insets.top,
            leading: insets.leading,
            bottom: insets.bottom,
            trailing: insets.trailing,
        };
        let bounds = content.bounds();
        let right_to_left = self.effectiveUserInterfaceLayoutDirection()
            == UIUserInterfaceLayoutDirection::RightToLeft;
        let frame = form_layout::control_frame(
            hosted.laid.placement,
            (bounds.size.width, bounds.size.height),
            margins,
            hosted.laid.size,
            hosted.text_bottom,
            right_to_left,
        );
        let frame = form_layout::snap(frame, self.contentScaleFactor());
        let rect = CGRect::new(
            CGPoint::new(frame.x, frame.y),
            CGSize::new(frame.width, frame.height),
        );
        if hosted.container.frame() != rect {
            hosted.container.setFrame(rect);
        }
        if let Some(metrics) = hosted.metrics.upgrade() {
            metrics.report_room(bounds.size.width - margins.leading - margins.trailing);
        }
        let hole = hosted.laid.drawn.then_some(rect);
        drop(held);
        self.set_hole(hole);
    }

    /// Opens the card's fill over `hole` (in the content view's coordinates), so GPUI shows
    /// through under the row's content.
    fn set_hole(&self, hole: Option<CGRect>) {
        let Some(hole) = hole else {
            return;
        };
        let Some(fill) = self.ivars().fill.borrow().clone() else {
            return;
        };
        let local = self.contentView().convertRect_toView(hole, Some(&fill));
        let bounds = fill.bounds();
        let strips = form_layout::hole(
            form_layout::Frame {
                x: local.origin.x,
                y: local.origin.y,
                width: local.size.width,
                height: local.size.height,
            },
            (bounds.size.width, bounds.size.height),
        );
        for (view, strip) in fill.subviews().iter().zip(strips) {
            let frame = CGRect::new(
                CGPoint::new(strip.x, strip.y),
                CGSize::new(strip.width, strip.height),
            );
            if view.frame() != frame {
                view.setFrame(frame);
            }
        }
    }

    /// UIKit's own background for the row, its fill made of four strips around the GPUI-drawn
    /// control when there is one, so the card keeps UIKit's corners and grouping.
    fn set_background(&self, drawn: bool) {
        let mtm = MainThreadMarker::from(self);
        let had = self.ivars().fill.borrow().is_some();
        if drawn == had {
            return;
        }
        let background = self.defaultBackgroundConfiguration();
        if drawn {
            let fill = UIView::initWithFrame(UIView::alloc(mtm), CGRect::ZERO);
            for _ in 0..4 {
                let strip = UIView::initWithFrame(UIView::alloc(mtm), CGRect::ZERO);
                strip.setBackgroundColor(Some(&UIColor::secondarySystemGroupedBackgroundColor()));
                fill.addSubview(&strip);
            }
            background.setBackgroundColor(Some(&UIColor::clearColor()));
            background.setCustomView(Some(&fill));
            self.ivars().fill.replace(Some(fill));
        } else {
            self.ivars().fill.replace(None);
        }
        self.setBackgroundConfiguration(Some(&background));
    }
}

/// The view being edited among the list's visible rows.
fn editing_in(list: &List) -> Option<Retained<UIView>> {
    fn find(view: &UIView, depth: usize) -> Option<Retained<UIView>> {
        if view.isFirstResponder() {
            return Some(objc2::Message::retain(view));
        }
        if depth == 0 {
            return None;
        }
        view.subviews()
            .iter()
            .find_map(|child| find(&child, depth - 1))
    }
    list.visibleCells()
        .iter()
        .find_map(|cell| find(&cell.contentView(), 4))
}

fn configure_row(cell: &FormCell, model: &Model, id: &str, metrics: &Weak<Metrics>) {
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
        if view.tag() == HOSTED {
            view.removeFromSuperview();
        }
    }
    let hosted = model.containers.get(id).map(|(container, laid)| {
        let text_bottom = content.directionalLayoutMargins().bottom;
        if laid.placement == Placement::Stacked {
            let mut margins = content.directionalLayoutMargins();
            margins.bottom = form_layout::stacked_bottom(text_bottom, laid.size.1);
            content.setDirectionalLayoutMargins(margins);
        }
        Hosted {
            container: container.clone(),
            laid: *laid,
            text_bottom,
            metrics: metrics.clone(),
        }
    });
    let whole = row.title.is_empty() && row.icon.is_none();
    if whole {
        cell.setContentConfiguration(None);
    } else {
        cell.setContentConfiguration(Some(ProtocolObject::from_ref(&*content)));
    }
    if let Some(hosted) = &hosted {
        hosted.container.setTag(HOSTED);
        cell.contentView().addSubview(&hosted.container);
    }
    cell.set_background(hosted.as_ref().is_some_and(|hosted| hosted.laid.drawn));
    cell.ivars().hosted.replace(hosted);
    cell.setNeedsLayout();
    cell.setIndentationLevel(row.depth as isize);
    let mut accessories: Vec<Retained<UICellAccessory>> = Vec::new();
    if row.disclosure {
        accessories.push(Retained::into_super(
            UICellAccessoryDisclosureIndicator::init(UICellAccessoryDisclosureIndicator::alloc(
                mtm,
            )),
        ));
    }
    // Settings' choice lists: a checkmark on the chosen row, read as selected.
    if row.chosen == Some(true) {
        accessories.push(Retained::into_super(UICellAccessoryCheckmark::init(
            UICellAccessoryCheckmark::alloc(mtm),
        )));
    }
    // SAFETY: UIKit's constant trait, set before any code runs.
    let selected = unsafe { UIAccessibilityTraitSelected };
    let view: &UIView = cell;
    let traits = view.accessibilityTraits(mtm);
    let wanted = if row.chosen == Some(true) {
        traits | selected
    } else {
        traits & !selected
    };
    if wanted != traits {
        view.setAccessibilityTraits(wanted, mtm);
    }
    let was = cell.ivars().expanded.replace(row.expanded);
    if let Some(open) = row.expanded {
        accessories.push(outline_disclosure(
            mtm,
            row.activate.clone(),
            model.cx.clone(),
        ));
        let view: &UIView = cell;
        view.setAccessibilityExpandedStatus(
            if open {
                UIAccessibilityExpandedStatus::Expanded
            } else {
                UIAccessibilityExpandedStatus::Collapsed
            },
            mtm,
        );
    } else if was.is_some() {
        let view: &UIView = cell;
        view.setAccessibilityExpandedStatus(UIAccessibilityExpandedStatus::Unsupported, mtm);
    }
    cell.setAccessories(&NSArray::from_retained_slice(&accessories));
    if was != row.expanded {
        cell.setNeedsUpdateConfiguration();
    }
}

/// UIKit's outline chevron, which points down while its cell's state is expanded. A tap on it
/// opens or closes the row, as a tap on the row does.
fn outline_disclosure(
    mtm: MainThreadMarker,
    activate: Option<Activate>,
    cx: Option<AsyncWindowContext>,
) -> Retained<UICellAccessory> {
    let accessory = UICellAccessoryOutlineDisclosure::new(mtm);
    accessory.setStyle(UICellAccessoryOutlineDisclosureStyle::Cell);
    let handler = RcBlock::new(move || {
        guard(|| {
            if let (Some(activate), Some(cx)) = (activate.clone(), cx.as_ref()) {
                defer(cx, move |window, cx| activate(window, cx));
            }
        })
    });
    accessory.setActionHandler(Some(&handler));
    Retained::into_super(accessory)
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
