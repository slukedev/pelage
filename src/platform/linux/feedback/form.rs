//! `AdwPreferencesPage` of `AdwPreferencesGroup`s: boxed lists of action, switch, combo, entry,
//! password entry, expander and button rows, in an `AdwClamp` of 600 px.

use std::mem;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, Bounds, ClickEvent, Div, ElementId, Entity, FocusHandle, FontWeight, Hsla,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement, Pixels, Role,
    SharedString, Stateful, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder, px,
};

use super::super::controls::{Focus, ease_out_quad, shape, symbol};
use super::super::glyph::Glyph;
use super::super::popover::{self, Placement};
use super::super::style::{Palette, hsla, palette, shadow};
use super::super::tokens::adwaita::{metrics as m, mix, motion as adw_motion, typography as ty};
use super::super::tokens::rgba_pct;
use crate::controls::form::{Disclosure, FormRow, FormSection, NativeForm, RowHandler, RowKind};
use crate::controls::{native_secure_field, native_switch, native_text_field};
use crate::core::a11y::labelled;
use crate::core::element::ComposedElement;
use crate::core::motion::{Animation, Curve, Easing, Motion, animate};

/// `AdwClamp` defaults: `maximum-size` 600, `tightening-threshold` 400.
const CLAMP_MAX: f32 = 600.;
const CLAMP_THRESHOLD: f32 = 400.;
/// adw-clamp-layout.c: `ADW_EASE_OUT_TAN_CUBIC`.
const EASE_OUT_TAN_CUBIC: f32 = 3.;
/// `list > row { padding: 2px }`.
const ROW_PADDING: f32 = 2.;
/// `row.button > box { min-height: 40px }`.
const BUTTON_ROW_MIN_HEIGHT: f32 = 40.;
/// `_preferences.scss`: `box.single-line { min-height: 34px }`.
const SINGLE_LINE_HEADER: f32 = 34.;
/// adw-entry-row.c: `EMPTY_ANIMATION_DURATION`, `TITLE_SPACING`.
const ENTRY_EMPTY: Duration = adw_motion::ENTRY_ROW_EMPTY;
const TITLE_SPACING: f32 = 3.;
/// `.edit-icon, .indicator { min-width: 24px; padding: 5px }`.
const ENTRY_ICON_BOX: f32 = 34.;
/// `GtkLabel:max-width-chars` of the combo row's value, in average character widths.
const COMBO_VALUE_CHARS: f32 = 20.;
/// The expander arrow's turn: `transition: -gtk-icon-transform 200ms $ease-out-quad`.
const ARROW_TURN: Duration = Duration::from_millis(200);

/// `AdwClamp`'s child width for `available`: the full width up to the threshold, then easing
/// out towards the maximum, reaching it at three times the distance.
pub(crate) fn clamp_width(available: f32) -> f32 {
    let lower = CLAMP_THRESHOLD.clamp(0., CLAMP_MAX);
    let max = lower.max(CLAMP_MAX);
    let upper = lower + EASE_OUT_TAN_CUBIC * (max - lower);
    if available <= lower {
        available.max(0.)
    } else if available >= upper {
        max
    } else {
        let t = (available - lower) / (upper - lower);
        (lower + (max - lower) * adw_motion::ease_out_cubic(t)).floor()
    }
}

impl ComposedElement for NativeForm {
    fn render(&mut self, window: &mut Window, cx: &mut App) -> AnyElement {
        let p = palette();
        let sections = mem::take(&mut self.sections);
        let header = self.header.take();
        let measured = window.use_keyed_state(child_id(&self.id, "clamp"), cx, |_, _| px(0.));
        let available = f32::from(*measured.read(cx));
        let store = measured.clone();
        let page = div()
            .flex()
            .flex_col()
            .flex_none()
            .px(px(m::PREFS_PAGE_MARGIN_X))
            .py(px(m::PREFS_PAGE_MARGIN_Y))
            .gap(px(m::PREFS_GROUP_SPACING))
            .map(|this| {
                if available > 0. {
                    this.w(px(clamp_width(available)))
                } else {
                    this.w_full().max_w(px(CLAMP_MAX))
                }
            })
            .children(header)
            .children(
                sections
                    .into_iter()
                    .enumerate()
                    .map(|(i, section)| group(section, i, &p, window, cx)),
            );
        div()
            .id(self.id.clone())
            .relative()
            .w_full()
            .flex()
            .justify_center()
            .text_color(p.fg)
            .font_family(p.font_family.clone())
            .text_size(p.font_size)
            .line_height(p.font_size * 1.2)
            .child(popover::track_bounds(move |bounds, window, cx| {
                if *store.read(cx) != bounds.size.width {
                    store.update(cx, |width, _| *width = bounds.size.width);
                    window.refresh();
                }
            }))
            .child(page)
            .into_any_element()
    }
}

fn child_id(parent: &ElementId, name: &'static str) -> ElementId {
    ElementId::NamedChild(Arc::new(parent.clone()), name.into())
}

fn group(
    mut section: FormSection,
    index: usize,
    p: &Rc<Palette>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let single_line = section.header_suffix.is_some() && section.description.is_none();
    let has_header =
        section.title.is_some() || section.description.is_some() || section.header_suffix.is_some();
    let header = has_header.then(|| {
        div()
            .flex()
            .items_center()
            .gap(px(m::ROW_SPACING))
            .map(|this| {
                if single_line {
                    this.min_h(px(SINGLE_LINE_HEADER))
                } else {
                    this.mb(px(m::PREFS_GROUP_HEADER_GAP))
                }
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(m::PREFS_GROUP_HEADER_GAP))
                    .when_some(section.title.take(), |this, title| {
                        this.child(
                            div()
                                .font_weight(FontWeight(ty::HEADING.weight.into()))
                                .child(title),
                        )
                    })
                    .when_some(section.description.take(), |this, text| {
                        this.child(
                            div()
                                .text_color(p.dim())
                                .line_height(p.font_size * ty::BODY.line_height.unwrap_or(1.4))
                                .child(text),
                        )
                    }),
            )
            .children(section.header_suffix.take())
    });
    let rows = mem::take(&mut section.rows);
    let mut items = Vec::new();
    for row in rows {
        plan(row, window, cx, &mut items);
    }
    let handles = Rc::new(focus_order(&items));
    let count = items.len();
    let list = (count > 0).then(|| {
        let mut elements = Vec::with_capacity(count);
        for (i, item) in items.into_iter().enumerate() {
            let edge = Edge {
                first: i == 0,
                last: i + 1 == count,
            };
            elements.push(draw(item, edge, &handles, p, window, cx));
        }
        div()
            .id(("ng-form-list", index))
            .flex()
            .flex_col()
            .rounded(p.radius.card)
            .bg(p.card_bg)
            .shadow(card_shadow(p))
            .role(Role::List)
            .children(elements)
    });
    div()
        .flex()
        .flex_col()
        .gap(px(m::PREFS_GROUP_HEADER_GAP))
        .children(header)
        .children(list)
        .into_any_element()
}

pub(crate) fn card_shadow(p: &Palette) -> Vec<gpui::BoxShadow> {
    let ring = if p.high_contrast {
        p.border()
    } else {
        hsla(rgba_pct(0, 0, 6, 3.))
    };
    vec![
        shadow(0., 0., 0., 1., ring),
        shadow(0., 1., 3., 1., hsla(rgba_pct(0, 0, 6, 7.))),
        shadow(0., 2., 6., 2., hsla(rgba_pct(0, 0, 6, 3.))),
    ]
}

/// Where a row sits in its card: the first rounds its top corners, the last its bottom ones
/// and draws no separator.
#[derive(Copy, Clone)]
struct Edge {
    first: bool,
    last: bool,
}

type Activate = Rc<dyn Fn(&mut Window, &mut App)>;

/// One row, its open state read and its focus made, ready to draw.
struct Planned {
    row: FormRow,
    focus: Option<Rc<Focus>>,
    expander: Option<Expander>,
}

struct Expander {
    open: bool,
    toggle: Activate,
    /// The arrow's turn from collapsed (0) to open (1).
    turn: f32,
}

enum Item {
    Row(Planned),
    /// An expander's rows, revealed by height.
    Nested {
        reveal: Entity<Reveal>,
        progress: f32,
        items: Vec<Item>,
    },
}

/// A disclosure's motion: which way it last went, from how far and since when, and how tall its
/// rows were the last time they were drawn.
struct Reveal {
    open: bool,
    from: f32,
    since: Option<Instant>,
    height: Pixels,
}

impl Reveal {
    fn progress(&self, easing: Easing, reduced: bool, window: &Window) -> f32 {
        let to = if self.open { 1. } else { 0. };
        let Some(since) = self.since else {
            return to;
        };
        let animation = Animation {
            easing,
            started: since,
            reduced,
            when_reduced: crate::core::motion::WhenReduced::Jump,
        };
        let t = animate(window, &animation);
        self.from + (to - self.from) * t
    }
}

fn row_focus(row: &ElementId, window: &mut Window, cx: &mut App) -> Rc<Focus> {
    window
        .use_keyed_state(child_id(row, "focus"), cx, |_, cx| Rc::new(Focus::new(cx)))
        .read(cx)
        .clone()
}

fn activatable(row: &FormRow) -> bool {
    match &row.kind {
        RowKind::Plain { on_activate, .. } => on_activate.is_some(),
        RowKind::Entry { .. } => false,
        _ => true,
    }
}

fn plan(mut row: FormRow, window: &mut Window, cx: &mut App, out: &mut Vec<Item>) {
    let focus = activatable(&row).then(|| row_focus(&row.id, window, cx));
    let RowKind::Expander {
        rows,
        expanded,
        on_expand,
    } = &mut row.kind
    else {
        out.push(Item::Row(Planned {
            row,
            focus,
            expander: None,
        }));
        return;
    };
    let nested = mem::take(rows);
    let on_expand = on_expand.take();
    let disclosure = Disclosure::of(&row.id, *expanded, window, cx);
    let open = disclosure.open;
    let reveal = window.use_keyed_state(child_id(&row.id, "reveal"), cx, |_, _| Reveal {
        open,
        from: if open { 1. } else { 0. },
        since: None,
        height: px(0.),
    });
    if reveal.read(cx).open != open {
        let reduced = palette().reduced_motion;
        let now = reveal
            .read(cx)
            .progress(Motion::ADWAITA.standard, reduced, window);
        reveal.update(cx, |reveal, _| {
            reveal.open = open;
            reveal.from = now;
            reveal.since = Some(Instant::now());
        });
    }
    let reduced = palette().reduced_motion;
    let progress = reveal
        .read(cx)
        .progress(Motion::ADWAITA.standard, reduced, window);
    let turn =
        reveal
            .read(cx)
            .progress(Easing::Curve(ease_out_quad(), ARROW_TURN), reduced, window);
    let toggle: Activate = Rc::new(move |window, cx| {
        let open = disclosure.toggle(cx);
        if let Some(handler) = &on_expand {
            handler(&open, window, cx);
        }
        window.refresh();
    });
    out.push(Item::Row(Planned {
        row,
        focus,
        expander: Some(Expander { open, toggle, turn }),
    }));
    if open || progress > 0. {
        let mut items = Vec::new();
        for row in nested {
            plan(row, window, cx, &mut items);
        }
        out.push(Item::Nested {
            reveal,
            progress,
            items,
        });
    }
}

/// The focusable rows of a list in the order Up and Down move through them.
fn focus_order(items: &[Item]) -> Vec<FocusHandle> {
    let mut out = Vec::new();
    for item in items {
        match item {
            Item::Row(planned) => match &planned.focus {
                Some(focus) if planned.row.enabled => out.push(focus.handle.clone()),
                _ => {}
            },
            Item::Nested {
                items, progress, ..
            } => {
                if *progress > 0.5 {
                    out.extend(focus_order(items));
                }
            }
        }
    }
    out
}

fn draw(
    item: Item,
    edge: Edge,
    handles: &Rc<Vec<FocusHandle>>,
    p: &Rc<Palette>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    match item {
        Item::Row(planned) => draw_row(planned, edge, handles, p, window, cx),
        Item::Nested {
            reveal,
            progress,
            items,
        } => {
            let height = reveal.read(cx).height;
            let count = items.len();
            let mut rows = Vec::with_capacity(count);
            for (i, item) in items.into_iter().enumerate() {
                let inner = Edge {
                    first: false,
                    last: edge.last && i + 1 == count,
                };
                rows.push(draw(item, inner, handles, p, window, cx));
            }
            let store = reveal.clone();
            div()
                .flex()
                .flex_col()
                .flex_none()
                .overflow_hidden()
                .h(height * progress.clamp(0., 1.))
                .bg(p.card_shade.opacity(0.5))
                .when(edge.last, |this| this.rounded_b(p.radius.card))
                .child(
                    div()
                        .relative()
                        .flex()
                        .flex_col()
                        .flex_none()
                        .children(rows)
                        .child(popover::track_bounds(move |bounds, window, cx| {
                            if store.read(cx).height != bounds.size.height {
                                store.update(cx, |reveal, _| reveal.height = bounds.size.height);
                                window.refresh();
                            }
                        })),
                )
                .into_any_element()
        }
    }
}

/// The row's outer box: `list > row` padding, the separator under it and rounded card corners.
fn row_shell(id: ElementId, edge: Edge, p: &Palette) -> Stateful<Div> {
    let radius = p.radius.card;
    div()
        .id(id)
        .relative()
        .flex()
        .flex_col()
        .p(px(ROW_PADDING))
        .when(!edge.last, |this| {
            this.border_b_1().border_color(p.card_shade)
        })
        .when(edge.first, |this| this.rounded_t(radius))
        .when(edge.last, |this| this.rounded_b(radius))
}

/// The 2 px ring a focused row draws 1 px inside its edge, rounded where the card is.
fn row_ring(ring: Option<Div>, edge: Edge, p: &Palette) -> Option<Div> {
    let grow = px(m::FOCUS_OFFSET_CARD + m::FOCUS_WIDTH);
    let corner = p.radius.card + grow;
    ring.map(|ring| {
        ring.rounded(px(0.))
            .when(edge.first, |this| this.rounded_t(corner))
            .when(edge.last, |this| this.rounded_b(corner))
    })
}

fn title_box(title: SharedString, subtitle: Option<SharedString>, color: Hsla, p: &Palette) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .justify_center()
        .my(px(m::ROW_TITLE_MARGIN_Y))
        .gap(px(m::ROW_TITLE_SUBTITLE_SPACING))
        .child(div().text_color(color).child(title))
        .when_some(subtitle, |this, subtitle| {
            this.child(
                div()
                    .text_size(p.font_size * ty::SUBTITLE_SCALE)
                    .line_height(p.font_size * ty::SUBTITLE_SCALE * 1.2)
                    .text_color(p.dim())
                    .child(subtitle),
            )
        })
}

fn draw_row(
    planned: Planned,
    edge: Edge,
    handles: &Rc<Vec<FocusHandle>>,
    p: &Rc<Palette>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let Planned {
        row,
        focus,
        expander,
    } = planned;
    let FormRow {
        id,
        title,
        subtitle,
        icon,
        enabled,
        destructive,
        kind,
        swipe: _,
    } = row;
    let title_color = if destructive { p.destructive } else { p.fg };
    let icon = icon.map(|name| {
        div()
            .flex_none()
            .mr(px(m::ROW_SPACING))
            .child(symbol(&name, px(m::ICON_SIZE), p.fg, cx))
    });

    let mut suffix: Option<AnyElement> = None;
    let mut activate: Option<Activate> = None;
    let mut popup: Option<AnyElement> = None;
    let mut open_popup = false;
    let mut toggled = None;
    let mut button_row = false;
    let mut chosen_row = None;
    // A row with no title gives its control the whole width, as a custom `AdwPreferencesRow`.
    let untitled = title.is_empty() && subtitle.is_none();
    match kind {
        RowKind::Entry {
            text,
            secure,
            on_change,
        } => {
            return entry_row(
                EntryRow {
                    id,
                    title,
                    text,
                    secure,
                    on_change,
                    enabled,
                },
                icon,
                edge,
                p,
                window,
                cx,
            );
        }
        RowKind::Plain {
            control,
            on_activate,
        } => {
            let chevron = on_activate
                .is_some()
                .then(|| shape(Glyph::PanEnd, px(m::ICON_SIZE), p.fg));
            suffix = match (control, chevron) {
                (None, None) => None,
                (control, chevron) => Some(
                    div()
                        .flex()
                        .map(|this| {
                            if untitled {
                                this.flex_1().min_w_0()
                            } else {
                                this.flex_none()
                            }
                        })
                        .items_center()
                        .gap(px(m::ROW_SPACING))
                        .children(control.map(|control| labelled(title.clone(), control)))
                        .children(chevron)
                        .into_any_element(),
                ),
            };
            activate = on_activate
                .map(|handler| -> Activate { Rc::new(move |window, cx| handler(&(), window, cx)) });
        }
        RowKind::Switch { on, on_change } => {
            let flip = on_change.clone();
            activate = Some(Rc::new(move |window, cx| flip(&!on, window, cx)));
            toggled = Some(on);
            let mut switch = native_switch("switch", on)
                .enabled(enabled)
                .on_change(move |on, window, cx| on_change(on, window, cx));
            switch.focusable = false;
            suffix = Some(
                div()
                    .flex_none()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(switch)
                    .into_any_element(),
            );
        }
        RowKind::Popup {
            items,
            selected,
            on_change,
        } => {
            let combo = combo(
                &id,
                &items,
                selected,
                on_change,
                focus.clone(),
                p,
                window,
                cx,
            );
            open_popup = combo.open;
            suffix = Some(combo.suffix);
            activate = Some(combo.open_it);
            popup = combo.popover;
        }
        RowKind::Expander { .. } => {
            if let Some(expander) = &expander {
                let turn = expander.turn;
                let open = expander.open;
                let tone = if open && enabled { p.accent } else { p.fg };
                let opacity = mix::DIM + (1. - mix::DIM) * turn;
                suffix = Some(
                    div()
                        .flex_none()
                        .ml(px(3.))
                        .opacity(opacity)
                        .child(
                            super::super::glyph::glyph(
                                Glyph::ExpanderArrow,
                                px(m::ICON_SIZE),
                                tone,
                            )
                            .rotated(0.5 * (1. - turn)),
                        )
                        .into_any_element(),
                );
                activate = Some(expander.toggle.clone());
            }
        }
        RowKind::Button { on_click } => {
            button_row = true;
            activate = Some(Rc::new(move |window, cx| on_click(&(), window, cx)));
        }
        // An `AdwActionRow` with a check suffix, as GNOME Settings lists one choice of several.
        RowKind::Choice { chosen, on_choose } => {
            chosen_row = Some(chosen);
            suffix = chosen.then(|| {
                div()
                    .flex_none()
                    .child(shape(Glyph::Check, px(m::ICON_SIZE), p.fg))
                    .into_any_element()
            });
            activate = Some(Rc::new(move |window, cx| on_choose(&(), window, cx)));
        }
    }

    let activate = activate.filter(|_| enabled);
    let header = if button_row {
        div()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(m::ROW_SPACING))
            .min_h(px(BUTTON_ROW_MIN_HEIGHT))
            .mx(px(m::ROW_HEADER_MARGIN_X))
            .font_weight(FontWeight::BOLD)
            .text_color(if destructive { p.destructive } else { p.fg })
            .children(icon)
            .child(div().min_w_0().truncate().child(title.clone()))
    } else {
        div()
            .flex()
            .items_center()
            .gap(px(m::ROW_SPACING))
            .min_h(px(m::BOXED_ROW_MIN_HEIGHT))
            .mx(px(m::ROW_HEADER_MARGIN_X))
            .children(icon)
            .when(!untitled, |this| {
                this.child(title_box(title.clone(), subtitle, title_color, p))
            })
            .children(suffix)
    }
    .when(!enabled, |this| this.opacity(p.alpha.disabled));

    let hover = p.fg(mix::BOXED_ROW_HOVER);
    let active = p.fg(mix::BOXED_ROW_ACTIVE);
    let ring = focus
        .as_ref()
        .filter(|_| enabled)
        .and_then(|focus| focus.ring(window, p, p.radius.card, m::FOCUS_OFFSET_CARD));
    let ring = row_ring(ring, edge, p);
    let nav = handles.clone();
    row_shell(id, edge, p)
        .aria_label(title)
        .role(match (&expander, toggled, button_row) {
            _ if chosen_row.is_some() => Role::RadioButton,
            (_, Some(_), _) => Role::Switch,
            (_, _, true) => Role::Button,
            (Some(_), _, _) => Role::Button,
            _ if activate.is_some() => Role::Button,
            _ => Role::ListItem,
        })
        .when_some(toggled.or(chosen_row), |this, on| {
            this.aria_toggled(if on {
                gpui::Toggled::True
            } else {
                gpui::Toggled::False
            })
        })
        .when_some(expander.as_ref().map(|e| e.open), |this, open| {
            this.aria_expanded(open)
        })
        .when(open_popup, |this| this.bg(hover))
        .when_some(
            focus.zip(activate),
            |this, (focus, activate): (Rc<Focus>, Activate)| {
                let on_key = activate.clone();
                let handle = focus.handle.clone();
                this.track_focus(&focus.handle.clone().tab_stop(true))
                    .hover(move |style| style.bg(hover))
                    .active(move |style| style.bg(active))
                    .on_click(move |event: &ClickEvent, window, cx| {
                        if !event.is_keyboard() {
                            activate(window, cx);
                        }
                    })
                    .on_key_down(move |event: &KeyDownEvent, window, cx| {
                        let keystroke = &event.keystroke;
                        if keystroke.modifiers.modified() {
                            return;
                        }
                        match keystroke.key.as_str() {
                            "enter" | "space" => {
                                cx.stop_propagation();
                                on_key(window, cx);
                            }
                            key @ ("up" | "down") => {
                                let Some(at) = nav.iter().position(|h| *h == handle) else {
                                    return;
                                };
                                let next = if key == "up" {
                                    at.checked_sub(1)
                                } else {
                                    Some(at + 1)
                                };
                                if let Some(next) = next.and_then(|i| nav.get(i)) {
                                    cx.stop_propagation();
                                    window.focus(next, cx);
                                }
                            }
                            _ => {}
                        }
                    })
            },
        )
        .child(header)
        .children(ring)
        .children(popup)
        .into_any_element()
}

struct Combo {
    open: bool,
    suffix: AnyElement,
    open_it: Activate,
    popover: Option<AnyElement>,
}

struct ComboState {
    open: bool,
    highlight: Option<usize>,
    keyboard: bool,
    arrow: Bounds<Pixels>,
    focus: FocusHandle,
}

fn set_combo(state: &Entity<ComboState>, cx: &mut App, f: impl FnOnce(&mut ComboState)) {
    state.update(cx, |state, cx| {
        f(state);
        cx.notify();
    });
}

/// `AdwComboRow`: the chosen item and a dropdown arrow; the popover lists every item with a
/// check after the chosen one.
#[allow(clippy::too_many_arguments)]
fn combo(
    id: &ElementId,
    items: &[SharedString],
    selected: usize,
    on_change: RowHandler<usize>,
    row_focus: Option<Rc<Focus>>,
    p: &Rc<Palette>,
    window: &mut Window,
    cx: &mut App,
) -> Combo {
    let state = window.use_keyed_state(child_id(id, "combo"), cx, |_, cx| ComboState {
        open: false,
        highlight: None,
        keyboard: false,
        arrow: Bounds::default(),
        focus: cx.focus_handle(),
    });
    let selected = selected.min(items.len().saturating_sub(1));
    let current = items.get(selected).cloned().unwrap_or_default();
    let store = state.clone();
    let suffix = div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(m::ROW_SPACING))
        .child(
            div()
                .max_w(p.font_size * (COMBO_VALUE_CHARS * 0.6))
                .truncate()
                .child(current),
        )
        .child(
            div()
                .relative()
                .flex_none()
                .child(shape(Glyph::PanDown, px(m::DROPDOWN_ARROW), p.fg))
                .child(popover::track_bounds(move |bounds, _, cx| {
                    if store.read(cx).arrow != bounds {
                        store.update(cx, |state, _| state.arrow = bounds);
                    }
                })),
        )
        .into_any_element();
    let opener = state.clone();
    let count = items.len();
    let open_it: Activate = Rc::new(move |window, cx| {
        if count == 0 {
            return;
        }
        let keyboard = window.last_input_was_keyboard();
        let focus = opener.read(cx).focus.clone();
        set_combo(&opener, cx, |state| {
            state.open = true;
            state.highlight = Some(selected);
            state.keyboard = keyboard;
        });
        window.focus(&focus, cx);
    });

    let read = state.read(cx);
    let open = read.open;
    let popover = open.then(|| {
        let highlight = read.highlight;
        let keyboard = read.keyboard;
        let arrow = read.arrow;
        let focus = read.focus.clone();
        let restore = row_focus.map(|f| f.handle.clone());
        let close: Activate = {
            let state = state.clone();
            Rc::new(move |window, cx| {
                set_combo(&state, cx, |state| state.open = false);
                if let Some(restore) = &restore {
                    window.focus(restore, cx);
                }
            })
        };
        let pick: Rc<dyn Fn(usize, &mut Window, &mut App)> = {
            let close = close.clone();
            Rc::new(move |index, window, cx| {
                close(window, cx);
                if index != selected {
                    on_change(&index, window, cx);
                }
            })
        };
        let hover_bg = p.fg(p.alpha.selected);
        let active_bg = p.fg(p.alpha.selected_active);
        let rows = items.iter().enumerate().map(|(i, item)| {
            let pick = pick.clone();
            let hover_state = state.clone();
            div()
                .id(("ng-combo-item", i))
                .role(Role::MenuItemRadio)
                .aria_selected(i == selected)
                .flex()
                .items_center()
                .mx(px(m::MENU_MARGIN))
                .px(px(m::MENU_PADDING))
                .py(px(9.))
                .rounded(p.radius.menu_item)
                .when(highlight == Some(i) && keyboard, |this| this.bg(hover_bg))
                .hover(move |style| style.bg(hover_bg))
                .active(move |style| style.bg(active_bg))
                .on_hover(move |hovered, _, cx| {
                    if *hovered {
                        set_combo(&hover_state, cx, |state| {
                            state.highlight = Some(i);
                            state.keyboard = false;
                        });
                    }
                })
                .on_click(move |_, window, cx| pick(i, window, cx))
                .child(
                    div()
                        .max_w(p.font_size * (COMBO_VALUE_CHARS * 0.6))
                        .truncate()
                        .child(item.clone()),
                )
                .child(
                    div()
                        .flex_none()
                        .opacity(if i == selected { 1. } else { 0. })
                        .child(shape(Glyph::Check, px(m::ICON_SIZE), p.popover_fg)),
                )
        });
        let key_state = state.clone();
        let key_pick = pick.clone();
        let key_close = close.clone();
        let out_close = close.clone();
        let max_height =
            (window.viewport_size().height - px(2. * m::MENU_MARGIN + 48.)).max(px(120.));
        let panel = popover::surface(p)
            .id("ng-combo-popover")
            .track_focus(&focus)
            .role(Role::Menu)
            .min_w(px(m::MENU_MIN_WIDTH))
            .max_h(max_height.min(px(400.)))
            .overflow_y_scroll()
            .py(px(m::MENU_MARGIN))
            .on_mouse_down_out(move |_, window, cx| out_close(window, cx))
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                let key = event.keystroke.key.as_str();
                let at = key_state.read(cx).highlight;
                let last = count.saturating_sub(1);
                let next = match key {
                    "escape" => {
                        cx.stop_propagation();
                        key_close(window, cx);
                        return;
                    }
                    "enter" | "space" => {
                        cx.stop_propagation();
                        if let Some(at) = at {
                            key_pick(at, window, cx);
                        }
                        return;
                    }
                    "up" => at.map_or(last, |i| i.saturating_sub(1)),
                    "down" => at.map_or(0, |i| (i + 1).min(last)),
                    "home" | "pageup" => 0,
                    "end" | "pagedown" => last,
                    _ => return,
                };
                cx.stop_propagation();
                set_combo(&key_state, cx, |state| {
                    state.highlight = Some(next);
                    state.keyboard = true;
                });
            })
            .children(rows);
        popover::float(Placement::Below(arrow), p, panel)
    });
    Combo {
        open,
        suffix,
        open_it,
        popover,
    }
}

struct EntryRow {
    id: ElementId,
    title: SharedString,
    text: SharedString,
    secure: bool,
    on_change: RowHandler<String>,
    enabled: bool,
}

/// Whether the title sits in place of the text (0) or floats above it (1), and since when it
/// has been moving.
struct Floating {
    within: FocusHandle,
    empty: bool,
    from: f32,
    since: Option<Instant>,
}

impl Floating {
    fn progress(&self, reduced: bool, window: &Window) -> f32 {
        let to = if self.empty { 0. } else { 1. };
        let Some(since) = self.since else {
            return to;
        };
        let c = adw_motion::EASE;
        let animation = Animation {
            easing: Easing::Curve(Curve::new(c.0, c.1, c.2, c.3), ENTRY_EMPTY),
            started: since,
            reduced,
            when_reduced: crate::core::motion::WhenReduced::Jump,
        };
        self.from + (to - self.from) * animate(window, &animation)
    }
}

/// `AdwEntryRow` and `AdwPasswordEntryRow`: the title fills the row until it is focused or has
/// text, then shrinks to a caption over it; a pencil marks it editable while it is not.
fn entry_row(
    row: EntryRow,
    icon: Option<Div>,
    edge: Edge,
    p: &Rc<Palette>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let EntryRow {
        id,
        title,
        text,
        secure,
        on_change,
        enabled,
    } = row;
    let state = window.use_keyed_state(child_id(&id, "entry"), cx, |_, cx| Floating {
        within: cx.focus_handle(),
        empty: text.is_empty(),
        from: if text.is_empty() { 0. } else { 1. },
        since: None,
    });
    let within = state.read(cx).within.clone();
    let editing = enabled && within.contains_focused(window, cx);
    let empty = text.is_empty() && !editing;
    if state.read(cx).empty != empty {
        let now = state.read(cx).progress(p.reduced_motion, window);
        state.update(cx, |state, _| {
            state.empty = empty;
            state.from = now;
            state.since = Some(Instant::now());
        });
    }
    let progress = state.read(cx).progress(p.reduced_motion, window);

    let base = f32::from(p.font_size);
    let small = base * ty::SUBTITLE_SCALE;
    let (empty_h, title_h, text_h) = (base * 1.2, small * 1.2, base * 1.2);
    let area = m::BOXED_ROW_MIN_HEIGHT;
    let lerp = |a: f32, b: f32| a + (b - a) * progress;
    let title_top = lerp(
        (area - empty_h) / 2.,
        (area - title_h - text_h - TITLE_SPACING) / 2.,
    );
    let size = lerp(base, small);
    let text_center =
        (area - title_h - text_h - TITLE_SPACING) / 2. + title_h + TITLE_SPACING + text_h / 2.;
    let field_h = m::ENTRY_MIN_HEIGHT;

    let field = if secure {
        native_secure_field("field", &text)
    } else {
        native_text_field("field", &text)
    };
    let mut field = field
        .accessible_label(title.clone())
        .borderless()
        .stretch()
        .enabled(enabled)
        .on_change(move |text, window, cx| on_change(text, window, cx));
    field.focus_ring = false;

    let editable = div()
        .relative()
        .flex_1()
        .min_w_0()
        .h(px(area))
        .child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(px(title_top))
                .text_size(px(size))
                .line_height(px(size * 1.2))
                .text_color(p.dim())
                .truncate()
                .child(title.clone()),
        )
        .child(
            div()
                .absolute()
                .left(px(-2.))
                .right_0()
                .top(px(text_center - field_h / 2.))
                .h(px(field_h))
                .opacity(progress)
                .track_focus(&within)
                .child(field),
        );
    let pencil = (!editing).then(|| {
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(ENTRY_ICON_BOX))
            .ml(px(m::ROW_SPACING))
            .when(!enabled, |this| this.opacity(p.alpha.strong_disabled))
            .child(shape(Glyph::Edit, px(m::ICON_SIZE), p.fg))
    });
    let header = div()
        .flex()
        .items_center()
        .min_h(px(area))
        .mx(px(m::ROW_SPACING))
        .children(icon.map(|icon| icon.ml(px(m::ROW_SPACING))))
        .child(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .px(px(m::ROW_SPACING))
                .child(editable)
                .children(pencil),
        )
        .when(!enabled, |this| this.opacity(p.alpha.disabled));
    let ring = editing
        .then(|| super::super::controls::ring(p.radius.card, m::FOCUS_OFFSET_CARD, p.focus_ring));
    let ring = row_ring(ring, edge, p);
    row_shell(id, edge, p)
        .role(if secure {
            Role::PasswordInput
        } else {
            Role::TextInput
        })
        .aria_label(title)
        .child(header)
        .children(ring)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clamp_follows_the_width_then_eases_to_its_maximum() {
        assert_eq!(clamp_width(320.), 320.);
        assert_eq!(clamp_width(400.), 400.);
        assert_eq!(clamp_width(1000.), 600.);
        assert_eq!(clamp_width(4000.), 600.);
        let mid = clamp_width(700.);
        assert!(mid > 550. && mid < 600., "{mid}");
        let mut last = 0.;
        for w in (0..1200).step_by(10) {
            let c = clamp_width(w as f32);
            assert!(c >= last && c <= w as f32);
            last = c;
        }
    }
}
