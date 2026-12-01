//! The accessibility mirror (design 3.6, stage 2): while an accessibility service is on, GPUI's
//! AccessKit tree is written into the frame batch as invisible Compose semantics nodes, with the
//! hosted controls placed among them in reading order, so TalkBack, Switch Access and
//! uiautomator see GPUI's text and the native controls as one tree. Actions on a mirrored node
//! go back to GPUI as AccessKit action requests.
//!
//! A mirror rather than `accesskit_android` on the surface view: that adapter is a second
//! accessibility provider beside Compose's, so TalkBack would read all of GPUI and then all of
//! the controls, never a row's label and then its switch.

use gpui::accesskit::{Action, Node, Role, Toggled};
use gpui::{Bounds, Pixels};

use crate::platform::android::batch::{A11yAction, A11yRole, A11yState, bits};

/// Event channels on the mirror's window node.
pub(crate) const ACTIVE: u16 = 0;
pub(crate) const ACTION: u16 = 1;

/// One mirrored GPUI node, in the batch's terms.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct A11yEntry {
    pub id: u64,
    /// dp, window coordinates.
    pub bounds: Bounds<Pixels>,
    pub role: A11yRole,
    pub states: u32,
    pub actions: u32,
    pub name: String,
    pub value: String,
}

/// What the mirror lists, in order: GPUI's nodes and the hosted controls among them.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Item {
    Node(A11yEntry),
    Control(u64),
}

pub(crate) fn role(role: Role) -> A11yRole {
    match role {
        Role::Button | Role::DefaultButton | Role::MenuItem => A11yRole::Button,
        Role::CheckBox | Role::MenuItemCheckBox => A11yRole::Checkbox,
        Role::Switch => A11yRole::Switch,
        Role::RadioButton | Role::MenuItemRadio => A11yRole::RadioButton,
        Role::Slider | Role::SpinButton => A11yRole::Slider,
        Role::TextInput
        | Role::MultilineTextInput
        | Role::SearchInput
        | Role::PasswordInput
        | Role::EmailInput
        | Role::NumberInput
        | Role::PhoneNumberInput
        | Role::UrlInput => A11yRole::TextField,
        Role::Image => A11yRole::Image,
        Role::Heading => A11yRole::Heading,
        Role::Link => A11yRole::Link,
        Role::Tab => A11yRole::Tab,
        Role::ListItem | Role::TreeItem | Role::Row => A11yRole::ListItem,
        Role::ProgressIndicator | Role::Meter => A11yRole::ProgressBar,
        Role::ComboBox | Role::EditableComboBox => A11yRole::ComboBox,
        Role::Label | Role::Paragraph | Role::Caption | Role::Note => A11yRole::Text,
        Role::ScrollView => A11yRole::ScrollView,
        Role::Group | Role::List | Role::Tree | Role::Section => A11yRole::Group,
        _ => A11yRole::Unknown,
    }
}

const ACTIONS: [(Action, A11yAction); 9] = [
    (Action::Click, A11yAction::Click),
    (Action::Focus, A11yAction::Focus),
    (Action::ScrollDown, A11yAction::ScrollForward),
    (Action::ScrollUp, A11yAction::ScrollBackward),
    (Action::SetValue, A11yAction::SetText),
    (Action::Increment, A11yAction::Increment),
    (Action::Decrement, A11yAction::Decrement),
    (Action::Expand, A11yAction::Expand),
    (Action::Collapse, A11yAction::Collapse),
];

/// The AccessKit action for the batch's action bit, as Kotlin reports it.
pub(crate) fn action(bit: u32) -> Option<Action> {
    ACTIONS
        .iter()
        .find(|(_, ours)| *ours as u32 == bit)
        .map(|(theirs, _)| *theirs)
}

pub(crate) fn entry(id: u64, bounds: Bounds<Pixels>, node: &Node, focused: bool) -> A11yEntry {
    let mut states = Vec::new();
    match node.toggled() {
        Some(Toggled::True) => states.push(A11yState::Checked),
        Some(Toggled::Mixed) => states.push(A11yState::Mixed),
        _ => {}
    }
    if node.is_selected() == Some(true) {
        states.push(A11yState::Selected);
    }
    if node.is_disabled() {
        states.push(A11yState::Disabled);
    }
    if focused {
        states.push(A11yState::Focused);
    }
    match node.is_expanded() {
        Some(true) => states.push(A11yState::Expanded),
        Some(false) => states.push(A11yState::Collapsed),
        None => {}
    }
    let actions = ACTIONS
        .iter()
        .filter(|(theirs, _)| node.supports_action(*theirs))
        .map(|(_, ours)| *ours);
    let label = node.label().unwrap_or_default();
    let value = node.value().unwrap_or_default();
    // GPUI's text elements carry their text as the value; that is what a reader says.
    let (name, value) = if label.is_empty() && node.role() == Role::Label {
        (value, "")
    } else {
        (label, value)
    };
    A11yEntry {
        id,
        bounds,
        role: role(node.role()),
        states: bits(states),
        actions: bits(actions),
        name: name.to_owned(),
        value: value.to_owned(),
    }
}

/// GPUI's nodes in their order, each hosted control placed before the first node that starts
/// below its middle: a row's label is read, then its switch, then the next row.
pub(crate) fn interleave(
    nodes: Vec<A11yEntry>,
    mut controls: Vec<(u64, Bounds<Pixels>)>,
) -> Vec<Item> {
    controls.sort_by(|(_, a), (_, b)| {
        (a.top(), a.left())
            .partial_cmp(&(b.top(), b.left()))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut out = Vec::with_capacity(nodes.len() + controls.len());
    let mut pending = controls.into_iter().peekable();
    for node in nodes {
        while let Some((id, _)) =
            pending.next_if(|(_, bounds)| node.bounds.top() > bounds.center().y)
        {
            out.push(Item::Control(id));
        }
        out.push(Item::Node(node));
    }
    out.extend(pending.map(|(id, _)| Item::Control(id)));
    out
}

/// Makes the window's mirror node, once, and routes its events: a service coming or going, and
/// actions on GPUI's nodes.
#[cfg(target_os = "android")]
pub(crate) fn sync(window: &mut gpui::Window, cx: &mut gpui::App) {
    use std::any::Any;
    use std::cell::RefCell;
    use std::collections::HashSet;
    use std::rc::Rc;

    use crate::core::value::{NativeDispatch, hash_of};
    use crate::platform::android::batch::Kind;
    use crate::platform::android::host::{EventPayload, NativeEvent, NativeHost, NativeRead};

    thread_local! {
        static WIRED: RefCell<HashSet<u64>> = RefCell::new(HashSet::new());
    }
    let window_id = window.window_handle().window_id().as_u64();
    if WIRED.with_borrow(|wired| wired.contains(&window_id)) {
        return;
    }
    let Some(native) = gpui_android::NativeWindow::for_window(window.window_handle()) else {
        return;
    };
    WIRED.with_borrow_mut(|wired| wired.insert(window_id));
    let host = NativeHost::get(window, cx);
    let key = hash_of("native-gpui.android.a11y");
    host.window_node(key, Kind::A11yMirror);
    let read: NativeRead = Rc::new(|event: &NativeEvent| Box::new(event.clone()) as Box<dyn Any>);
    let held = native.clone();
    let active: NativeDispatch = Rc::new(move |value, _, _| {
        let Ok(event) = value.downcast::<NativeEvent>() else {
            return;
        };
        if let EventPayload::Bool(on) = event.payload {
            held.set_a11y_active(on);
        }
    });
    host.on_event_channel(key, key ^ u64::from(ACTIVE), read.clone(), Some(active));
    let acted: NativeDispatch = Rc::new(move |value, _, _| {
        let Ok(event) = value.downcast::<NativeEvent>() else {
            return;
        };
        let EventPayload::A11yAction {
            target,
            action: bit,
            argument,
        } = event.payload
        else {
            return;
        };
        if let Some(action) = action(bit) {
            native.a11y_action(target, action, (!argument.is_empty()).then_some(argument));
        }
    });
    host.on_event_channel(key, key ^ u64::from(ACTION), read, Some(acted));
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, px, size};

    fn rect(y: f32, h: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(0.), px(y)), size(px(100.), px(h)))
    }

    fn text(id: u64, y: f32, name: &str) -> A11yEntry {
        let mut node = Node::new(Role::Label);
        node.set_value(name.to_owned());
        entry(id, rect(y, 20.), &node, false)
    }

    #[test]
    fn a_label_reads_its_text_as_its_name() {
        let entry = text(1, 0., "Inbox");
        assert_eq!(entry.name, "Inbox");
        assert_eq!(entry.value, "");
        assert_eq!(entry.role, A11yRole::Text);
    }

    #[test]
    fn states_and_actions_follow_the_node() {
        let mut node = Node::new(Role::Switch);
        node.set_label("Wi-Fi".to_owned());
        node.set_toggled(Toggled::True);
        node.add_action(Action::Click);
        let entry = entry(2, rect(0., 48.), &node, true);
        assert_eq!(
            entry.states,
            A11yState::Checked as u32 | A11yState::Focused as u32
        );
        assert_eq!(entry.actions, A11yAction::Click as u32);
        assert_eq!(action(A11yAction::Click as u32), Some(Action::Click));
        assert_eq!(action(0), None);
    }

    #[test]
    fn a_control_reads_after_the_label_on_its_row_and_before_the_next_row() {
        let order = interleave(
            vec![
                text(1, 0., "Title"),
                text(2, 60., "Wi-Fi"),
                text(3, 120., "Bluetooth"),
            ],
            vec![(20, rect(130., 30.)), (10, rect(62., 30.))],
        );
        let ids: Vec<u64> = order
            .iter()
            .map(|item| match item {
                Item::Node(entry) => entry.id,
                Item::Control(id) => *id,
            })
            .collect();
        assert_eq!(ids, [1, 2, 10, 3, 20]);
    }
}
