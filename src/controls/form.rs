use std::rc::Rc;

use std::sync::Arc;

use gpui::{AnyElement, App, ElementId, Entity, Hsla, IntoElement, SharedString, Window};

use crate::core::element::composed_element;

pub(crate) type RowHandler<V> = Rc<dyn Fn(&V, &mut Window, &mut App)>;

/// A settings page: titled sections of rows, each a label and the control it sets. The rows are
/// drawn by GPUI and the controls in them stay native.
///
/// - macOS: System Settings' grouped form, about 640 px wide at most.
/// - Windows: Settings cards, as WinUI's `SettingsCard`, 1000 px wide at most.
/// - Linux: `AdwPreferencesGroup` boxed lists in an `AdwClamp` of 600 px.
/// - iOS: a `UICollectionView` inset-grouped list, as Settings is built, with each row's control
///   inside its cell. It scrolls itself and fills the window below where it starts; inside a
///   [`native_scroll`](crate::native_scroll) it takes the scrolling and the scroll yields.
///   Content GPUI draws in a row, rather than a native control, does not show there.
/// - Android: Android 16 Settings' grouped list, a native `LazyColumn` of Material 3 Expressive
///   segmented list items; text and choices are edited in dialogs, as Settings does. The same
///   holds for content GPUI draws in a row.
pub fn native_form(id: impl Into<ElementId>) -> NativeForm {
    NativeForm {
        id: id.into(),
        header: None,
        sections: Vec::new(),
        scroll_to: None,
    }
}

pub struct NativeForm {
    pub(crate) id: ElementId,
    pub(crate) header: Option<AnyElement>,
    pub(crate) sections: Vec<FormSection>,
    #[cfg_attr(not(target_os = "ios"), allow(dead_code))]
    pub(crate) scroll_to: Option<ElementId>,
}

impl NativeForm {
    /// Content above the first section, at the form's own width and margins, so it lines up with
    /// the rows under it however the platform narrows the form (GNOME's `AdwClamp`, the 640 px
    /// column on macOS, Windows' 1000 px one). On iOS and Android, whose forms are native lists
    /// that scroll themselves, it sits above the list and stays put while the list scrolls.
    pub fn header(mut self, element: impl IntoElement) -> Self {
        self.header = Some(element.into_any_element());
        self
    }

    pub fn section(mut self, section: FormSection) -> Self {
        self.sections.push(section);
        self
    }

    pub fn sections(mut self, sections: impl IntoIterator<Item = FormSection>) -> Self {
        self.sections.extend(sections);
        self
    }

    /// Scrolls the list once to the row with this id, just below the bar: a page that opens
    /// partway down. iOS only; other platforms ignore it.
    pub fn scroll_to(mut self, row: impl Into<ElementId>) -> Self {
        self.scroll_to = Some(row.into());
        self
    }
}

composed_element!(NativeForm);

/// A group of rows under an optional title.
pub fn form_section() -> FormSection {
    FormSection {
        title: None,
        description: None,
        header_suffix: None,
        rows: Vec::new(),
    }
}

pub struct FormSection {
    pub(crate) title: Option<SharedString>,
    pub(crate) description: Option<SharedString>,
    pub(crate) header_suffix: Option<AnyElement>,
    pub(crate) rows: Vec<FormRow>,
}

impl FormSection {
    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Under the title on Linux and Windows; under the rows on macOS, as System Settings puts it.
    pub fn description(mut self, text: impl Into<SharedString>) -> Self {
        self.description = Some(text.into());
        self
    }

    /// A control at the header's trailing edge, such as an Add button.
    pub fn header_suffix(mut self, element: impl IntoElement) -> Self {
        self.header_suffix = Some(element.into_any_element());
        self
    }

    pub fn row(mut self, row: FormRow) -> Self {
        self.rows.push(row);
        self
    }

    pub fn rows(mut self, rows: impl IntoIterator<Item = FormRow>) -> Self {
        self.rows.extend(rows);
        self
    }
}

/// A row with a title and, at its trailing edge, whatever it is given: a control, a switch, a
/// pop-up, a field, or rows of its own to disclose.
pub fn form_row(id: impl Into<ElementId>, title: impl Into<SharedString>) -> FormRow {
    FormRow {
        id: id.into(),
        title: title.into(),
        subtitle: None,
        icon: None,
        enabled: true,
        destructive: false,
        kind: RowKind::Plain {
            control: None,
            on_activate: None,
        },
        swipe: Swipes::default(),
    }
}

/// A row that is one button, its label centred: `AdwButtonRow` on Linux, a plain button row in
/// the form elsewhere.
pub fn form_button_row(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on: impl Fn(&(), &mut Window, &mut App) + 'static,
) -> FormRow {
    let mut row = form_row(id, label);
    row.kind = RowKind::Button {
        on_click: Rc::new(on),
    };
    row
}

pub struct FormRow {
    pub(crate) id: ElementId,
    pub(crate) title: SharedString,
    pub(crate) subtitle: Option<SharedString>,
    pub(crate) icon: Option<SharedString>,
    pub(crate) enabled: bool,
    pub(crate) destructive: bool,
    pub(crate) kind: RowKind,
    pub(crate) swipe: Swipes,
}

/// A button revealed by swiping a row: `UIContextualAction` on iOS; on Android a
/// `SwipeToDismissBox` that springs back and offers the side's actions to tap.
#[derive(Clone)]
#[cfg_attr(not(any(target_os = "ios", target_os = "android")), allow(dead_code))]
pub struct SwipeAction {
    pub(crate) title: SharedString,
    pub(crate) symbol: Option<SharedString>,
    pub(crate) destructive: bool,
    pub(crate) tint: Option<Hsla>,
    pub(crate) on_swipe: Rc<dyn Fn(&mut Window, &mut App)>,
}

/// A swipe action titled with a verb: Complete, Delete, More.
pub fn swipe_action(
    title: impl Into<SharedString>,
    on_swipe: impl Fn(&mut Window, &mut App) + 'static,
) -> SwipeAction {
    SwipeAction {
        title: title.into(),
        symbol: None,
        destructive: false,
        tint: None,
        on_swipe: Rc::new(on_swipe),
    }
}

impl SwipeAction {
    /// Shown instead of the title, which VoiceOver still reads.
    pub fn symbol(mut self, symbol: impl Into<SharedString>) -> Self {
        self.symbol = Some(symbol.into());
        self
    }

    /// Red, for an action that removes the row.
    pub fn destructive(mut self) -> Self {
        self.destructive = true;
        self
    }

    /// The button's fill: green for Complete, as Mail and Reminders use. Grey otherwise.
    pub fn tint(mut self, tint: impl Into<Hsla>) -> Self {
        self.tint = Some(tint.into());
        self
    }
}

#[derive(Clone, Default)]
pub(crate) struct Swipes {
    pub(crate) leading: Vec<SwipeAction>,
    pub(crate) trailing: Vec<SwipeAction>,
}

pub(crate) enum RowKind {
    Plain {
        control: Option<AnyElement>,
        on_activate: Option<RowHandler<()>>,
    },
    Switch {
        on: bool,
        on_change: RowHandler<bool>,
    },
    Popup {
        items: Vec<SharedString>,
        selected: usize,
        on_change: RowHandler<usize>,
    },
    Entry {
        text: SharedString,
        secure: bool,
        on_change: RowHandler<String>,
    },
    Expander {
        rows: Vec<FormRow>,
        expanded: bool,
        on_expand: Option<RowHandler<bool>>,
    },
    Button {
        on_click: RowHandler<()>,
    },
    Choice {
        chosen: bool,
        on_choose: RowHandler<()>,
    },
}

impl FormRow {
    /// A second line under the title. Blank text is no subtitle, so the row keeps one line.
    pub fn subtitle(mut self, text: impl Into<SharedString>) -> Self {
        let text = text.into();
        self.subtitle = (!text.trim().is_empty()).then_some(text);
        self
    }

    /// An SF Symbol name, as [`native_symbol`](crate::native_symbol) takes; each platform draws
    /// its own equivalent.
    pub fn icon(mut self, symbol: impl Into<SharedString>) -> Self {
        self.icon = Some(symbol.into());
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// iOS and Android: an action revealed by swiping the row from its leading edge, such as
    /// Complete. A full swipe never runs one; the person taps it.
    pub fn leading_swipe(mut self, action: SwipeAction) -> Self {
        self.swipe.leading.push(action);
        self
    }

    /// iOS and Android: an action revealed by swiping the row from its trailing edge, outermost
    /// first, such as Delete then More.
    pub fn trailing_swipe(mut self, action: SwipeAction) -> Self {
        self.swipe.trailing.push(action);
        self
    }

    /// Draws the title in the platform's destructive tone: for a button row such as Delete.
    pub fn destructive(mut self) -> Self {
        self.destructive = true;
        self
    }

    /// The row's trailing control, any element. Replaces a switch, pop-up, field or expander.
    pub fn control(mut self, control: impl IntoElement) -> Self {
        let on_activate = match self.kind {
            RowKind::Plain { on_activate, .. } => on_activate,
            _ => None,
        };
        self.kind = RowKind::Plain {
            control: Some(control.into_any_element()),
            on_activate,
        };
        self
    }

    /// Makes the whole row a button that leads somewhere, marked with a chevron.
    pub fn on_activate(mut self, handler: impl Fn(&(), &mut Window, &mut App) + 'static) -> Self {
        let control = match self.kind {
            RowKind::Plain { control, .. } => control,
            _ => None,
        };
        self.kind = RowKind::Plain {
            control,
            on_activate: Some(Rc::new(handler)),
        };
        self
    }

    /// Makes the row one choice of its section's, as a page of options such as Repeat lists
    /// them: a click anywhere on it chooses it, the chosen row shows the platform's checkmark,
    /// and no row shows a chevron, as none leads anywhere. Replaces a trailing control.
    pub fn choice(
        mut self,
        chosen: bool,
        on_choose: impl Fn(&(), &mut Window, &mut App) + 'static,
    ) -> Self {
        self.kind = RowKind::Choice {
            chosen,
            on_choose: Rc::new(on_choose),
        };
        self
    }

    /// A switch at the trailing edge; a click anywhere on the row flips it.
    pub fn switch(
        mut self,
        on: bool,
        on_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.kind = RowKind::Switch {
            on,
            on_change: Rc::new(on_change),
        };
        self
    }

    /// A pop-up of `items` with `selected` chosen; a click anywhere on the row opens it.
    pub fn popup(
        mut self,
        items: impl IntoIterator<Item = impl Into<SharedString>>,
        selected: usize,
        on_change: impl Fn(&usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.kind = RowKind::Popup {
            items: items.into_iter().map(Into::into).collect(),
            selected,
            on_change: Rc::new(on_change),
        };
        self
    }

    /// A text field whose title labels it. `text` must be the state `on_change` writes.
    pub fn entry(
        self,
        text: impl Into<SharedString>,
        on_change: impl Fn(&String, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.text_entry(text.into(), false, Rc::new(on_change))
    }

    /// As [`Self::entry`], its text hidden.
    pub fn secure_entry(
        self,
        text: impl Into<SharedString>,
        on_change: impl Fn(&String, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.text_entry(text.into(), true, Rc::new(on_change))
    }

    fn text_entry(
        mut self,
        text: SharedString,
        secure: bool,
        on_change: RowHandler<String>,
    ) -> Self {
        self.kind = RowKind::Entry {
            text,
            secure,
            on_change,
        };
        self
    }

    /// Rows disclosed under this one. `expanded` is where it starts; a new value from the app
    /// moves it, and the user's toggles are reported through [`Self::on_expand`].
    pub fn expander(mut self, rows: Vec<FormRow>, expanded: bool) -> Self {
        self.kind = RowKind::Expander {
            rows,
            expanded,
            on_expand: None,
        };
        self
    }

    /// An expander row's toggles; ignored on any other row.
    pub fn on_expand(mut self, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        if let RowKind::Expander { on_expand, .. } = &mut self.kind {
            *on_expand = Some(Rc::new(handler));
        }
        self
    }
}

/// An expander's open state: the user's last toggle, until the app passes a new `expanded`.
pub(crate) struct Disclosure {
    pub open: bool,
    state: Entity<(bool, bool)>,
}

impl Disclosure {
    pub fn of(row: &ElementId, expanded: bool, window: &mut Window, cx: &mut App) -> Self {
        let key = ElementId::NamedChild(Arc::new(row.clone()), "disclosure".into());
        let state = window.use_keyed_state(key, cx, |_, _| (expanded, expanded));
        let (open, seen) = *state.read(cx);
        let open = if seen == expanded { open } else { expanded };
        state.update(cx, |state, _| *state = (open, expanded));
        Self { open, state }
    }

    /// Flips it and answers the new state.
    pub fn toggle(&self, cx: &mut App) -> bool {
        self.state.update(cx, |state, _| {
            state.0 = !state.0;
            state.0
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blank_subtitle_is_no_subtitle() {
        assert_eq!(form_row("a", "A").subtitle("").subtitle, None);
        assert_eq!(form_row("a", "A").subtitle("  ").subtitle, None);
        assert_eq!(
            form_row("a", "A").subtitle("Never").subtitle.as_deref(),
            Some("Never")
        );
    }
}
