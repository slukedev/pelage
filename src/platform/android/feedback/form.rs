//! Forms as Android 16's Settings lists them: a hosted `LazyColumn` that scrolls natively, each
//! section a title in the primary colour over a group of rows on Material 3 Expressive's
//! segmented list items (large outer corners, small inner ones, 2 dp gaps), and a footer.
//! Rows are `ListItem`s with a headline, supporting text and their trailing value: a switch
//! (the whole row toggles), the picked item under the title (a tap opens the menu), the text
//! (a tap edits it in a dialog, as Settings does), a chevron for a row that leads somewhere, or
//! the row's own hosted control. Destructive rows are drawn in the error colour.
//!
//! Each section and row is a node of the form's, keyed by the row's id; a row's control is the
//! shared builder's hosted control placed under its row, so it moves with the row natively.
//! Content GPUI draws in a row, rather than a hosted control, does not show there.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

use gpui::{
    AnyElement, App, AvailableSpace, Bounds, ContentMask, Element, ElementId, GlobalElementId,
    InspectorElementId, IntoElement, LayoutId, ParentElement, Pixels, Point, Size, Style, Styled,
    Window, div, px, relative,
};

use crate::controls::form::{Disclosure, FormRow, FormSection, NativeForm, RowKind};
use crate::core::element::ComposedElement;
use crate::core::sidebar::SidebarMetrics;
use crate::core::value::{Layer, NativeHandler, NativeValue, ValueKind};
use crate::platform::android::batch::{Kind, Prop};
use crate::platform::android::host::{NativeHost, NodeRef};
use crate::platform::android::root::has_top_bar;
use crate::platform::android::rules::{RowStyle, swipe_fields};

/// The channel an expander row reports its toggles on; values come on channel 0.
const EXPAND: u64 = 3;
/// The channel a row's swipe actions report on: the action's index, leading ones first.
const SWIPE: u64 = 4;

impl ComposedElement for NativeForm {
    fn render(&mut self, _: &mut Window, _: &mut App) -> AnyElement {
        let list = FormList {
            id: self.id.clone(),
            sections: std::mem::take(&mut self.sections),
        };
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

struct FormList {
    id: ElementId,
    sections: Vec<FormSection>,
}

impl IntoElement for FormList {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

/// A row's hosted control after layout: where GPUI put it, to be placed under its row.
struct Laid {
    element: AnyElement,
}

impl Element for FormList {
    type RequestLayoutState = ();
    type PrepaintState = Vec<Laid>;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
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
        let style = Style {
            size: Size {
                width: relative(1.).into(),
                height: relative(1.).into(),
            },
            flex_grow: 1.,
            flex_shrink: 1.,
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
    ) -> Vec<Laid> {
        // Controls are laid out at their own size, at the form's corner; `paint` moves them
        // under their rows, where Kotlin places them.
        let mut laid = Vec::new();
        for section in &mut self.sections {
            for row in &mut section.rows {
                lay_out(row, bounds.origin, &mut laid, window, cx);
            }
        }
        laid
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        laid: &mut Vec<Laid>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let key = crate::core::value::element_key(id);
        let host = NativeHost::get(window, cx);
        // Up to the window's top, so a top app bar collapsing over the form can give it room.
        // Right under a top app bar, the form's node reaches up to the window's top: the bar
        // collapses over the list as it scrolls, and the list grows into the room it gives up.
        let top = cx
            .try_global::<SidebarMetrics>()
            .map_or(Pixels::ZERO, |metrics| metrics.top);
        let under_bar = has_top_bar() && (bounds.top() - top).abs() < px(1.);
        let (frame, mask) = if under_bar {
            let mask = window.content_mask().bounds;
            (
                Bounds::from_corners(
                    gpui::point(bounds.left(), Pixels::ZERO),
                    bounds.bottom_right(),
                ),
                Bounds::from_corners(gpui::point(mask.left(), Pixels::ZERO), mask.bottom_right()),
            )
        } else {
            (bounds, window.content_mask().bounds)
        };
        let form = host.place::<FormList>(key, Kind::Form, Layer::Above, frame, mask);
        host.props(form, |props| {
            props.opt(
                Prop::Value,
                under_bar.then(|| f64::from(f32::from(bounds.top()))),
                |p, prop, inset| p.f64(prop, inset),
            );
        });
        let mut controls = laid.drain(..);
        let sections = std::mem::take(&mut self.sections);
        for (index, section) in sections.into_iter().enumerate() {
            let section_key = hash(&(key, "section", index));
            let node = host.place_child::<FormSection>(section_key, Kind::FormSection, form);
            host.props(node, |props| {
                props
                    .opt(Prop::Title, section.title.as_deref(), |p, prop, v| {
                        p.str(prop, v)
                    })
                    .opt(
                        Prop::Description,
                        section.description.as_deref(),
                        |p, prop, v| p.str(prop, v),
                    );
            });
            for row in section.rows {
                paint_row(
                    &host,
                    key,
                    node,
                    bounds.origin,
                    row,
                    &mut controls,
                    window,
                    cx,
                );
            }
        }
    }
}

fn hash(value: &impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

fn lay_out(
    row: &mut FormRow,
    origin: Point<Pixels>,
    laid: &mut Vec<Laid>,
    window: &mut Window,
    cx: &mut App,
) {
    match &mut row.kind {
        RowKind::Plain {
            control: Some(control),
            ..
        } => {
            let mut element = std::mem::replace(control, gpui::Empty.into_any_element());
            element.layout_as_root(AvailableSpace::min_size(), window, cx);
            element.prepaint_at(origin, window, cx);
            laid.push(Laid { element });
        }
        RowKind::Expander { rows, .. } => {
            for row in rows {
                lay_out(row, origin, laid, window, cx);
            }
        }
        _ => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_row(
    host: &NativeHost,
    form: u64,
    parent: NodeRef,
    origin: Point<Pixels>,
    row: FormRow,
    controls: &mut impl Iterator<Item = Laid>,
    window: &mut Window,
    cx: &mut App,
) {
    let key = hash(&(form, &row.id));
    let node = host.place_child::<FormRow>(key, Kind::FormRow, parent);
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
    let style = match &kind {
        RowKind::Plain { .. } => RowStyle::Plain,
        RowKind::Switch { .. } => RowStyle::Switch,
        RowKind::Popup { .. } => RowStyle::Popup,
        RowKind::Entry { secure: false, .. } => RowStyle::Entry,
        RowKind::Entry { secure: true, .. } => RowStyle::SecureEntry,
        RowKind::Expander { .. } => RowStyle::Expander,
        RowKind::Button { .. } => RowStyle::Button,
        RowKind::Choice { .. } => RowStyle::Choice,
    };
    host.props(node, |props| {
        props
            .str(Prop::Title, &title)
            .opt(Prop::Subtitle, subtitle.as_deref(), |p, prop, v| {
                p.str(prop, v)
            })
            .opt(Prop::Symbol, icon.as_deref(), |p, prop, v| p.str(prop, v))
            .bool(Prop::Enabled, enabled)
            .bool(Prop::Destructive, destructive)
            .i32(Prop::RowStyle, style as i32)
            .strs(Prop::Swipes, &swipe_fields(&swipe));
    });
    let on = |channel: u64, kind: ValueKind, handler: NativeHandler| {
        host.on_change_channel(key, key ^ channel, kind, Some(handler));
    };
    if !swipe.leading.is_empty() || !swipe.trailing.is_empty() {
        let actions: Vec<_> = swipe
            .leading
            .iter()
            .chain(&swipe.trailing)
            .cloned()
            .collect();
        on(
            SWIPE,
            ValueKind::Int,
            Rc::new(move |value, window, cx| {
                let index = match value {
                    NativeValue::Int(index) => usize::try_from(index).ok(),
                    _ => None,
                };
                if let Some(action) = index.and_then(|index| actions.get(index)) {
                    (action.on_swipe)(window, cx);
                }
            }),
        );
    }
    match kind {
        RowKind::Plain {
            control,
            on_activate,
        } => {
            host.props(node, |props| {
                props.bool(Prop::Activatable, on_activate.is_some());
            });
            if let Some(on_activate) = on_activate {
                on(
                    0,
                    ValueKind::None,
                    Rc::new(move |_, window, cx| on_activate(&(), window, cx)),
                );
            }
            if let Some(mut laid) = control.and_then(|_| controls.next()) {
                // GPUI drawing in a row has nowhere to show: only hosted views are kept.
                let hidden = ContentMask {
                    bounds: Bounds::default(),
                };
                NativeHost::within(node, origin, || {
                    window.with_content_mask(Some(hidden), |window| laid.element.paint(window, cx))
                });
            }
        }
        RowKind::Switch {
            on: value,
            on_change,
        } => {
            host.props(node, |props| {
                props.bool(Prop::On, value);
            });
            on(
                0,
                ValueKind::Bool,
                Rc::new(move |value, window, cx| {
                    if let NativeValue::Bool(on) = value {
                        on_change(&on, window, cx);
                    }
                }),
            );
        }
        RowKind::Popup {
            items,
            selected,
            on_change,
        } => {
            let count = items.len();
            host.props(node, |props| {
                props
                    .strs(Prop::Items, &items)
                    .i32(Prop::SelectedIndex, selected.min(count) as i32);
            });
            on(
                0,
                ValueKind::Int,
                Rc::new(move |value, window, cx| {
                    let index = match value {
                        NativeValue::Int(index) => usize::try_from(index).ok(),
                        _ => None,
                    };
                    if let Some(index) = index.filter(|index| *index < count) {
                        on_change(&index, window, cx);
                    }
                }),
            );
        }
        RowKind::Entry {
            text, on_change, ..
        } => {
            host.props(node, |props| {
                props.str(Prop::Text, &text);
            });
            on(
                0,
                ValueKind::Text,
                Rc::new(move |value, window, cx| {
                    if let NativeValue::Text(text) = value {
                        on_change(&text, window, cx);
                    }
                }),
            );
        }
        RowKind::Expander {
            rows,
            expanded,
            on_expand,
        } => {
            let disclosure = Disclosure::of(&id, expanded, window, cx);
            host.props(node, |props| {
                props.bool(Prop::Expanded, disclosure.open);
            });
            on(
                EXPAND,
                ValueKind::Bool,
                Rc::new(move |value, window, cx| {
                    let NativeValue::Bool(open) = value else {
                        return;
                    };
                    if disclosure.open != open {
                        disclosure.toggle(cx);
                    }
                    if let Some(on_expand) = &on_expand {
                        on_expand(&open, window, cx);
                    }
                    window.refresh();
                }),
            );
            // Disclosed rows stay placed while collapsed, so Kotlin can animate them in and out.
            for row in rows {
                paint_row(host, form, node, origin, row, controls, window, cx);
            }
        }
        RowKind::Button { on_click } => {
            on(
                0,
                ValueKind::None,
                Rc::new(move |_, window, cx| on_click(&(), window, cx)),
            );
        }
        RowKind::Choice { chosen, on_choose } => {
            host.props(node, |props| {
                props.bool(Prop::On, chosen);
            });
            on(
                0,
                ValueKind::None,
                Rc::new(move |_, window, cx| on_choose(&(), window, cx)),
            );
        }
    }
}
