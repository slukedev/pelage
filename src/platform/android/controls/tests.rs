//! Prop writing and event routing for every Android control, through the real host and batch:
//! a first frame sends each prop, a steady frame sends nothing, a change sends only itself, and
//! a value Kotlin reported that the app refused is sent back.

use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;

use gpui::{Bounds, Pixels, bounds, point, px, size};

use super::*;
use crate::controls::{
    ButtonBezel, CheckState, ColorWellStyle, LevelStyle, MenuEntry, TrackingMode, native_button,
    native_checkbox, native_color_well, native_combo_box, native_date_picker, native_label,
    native_level, native_link, native_path_control, native_popup, native_progress, native_radio,
    native_rule, native_search_field, native_secure_field, native_segmented, native_slider,
    native_spinner, native_stepper, native_symbol, native_tabs, native_text_field,
    native_text_view,
};
use crate::core::host::Dispatch;
use crate::core::theme::SystemColor;
use crate::core::value::{Layer, NativeValue, ValueKind};
use crate::platform::android::batch::{EVENT_MAGIC, EventKind, Kind, PROTOCOL_VERSION};
use crate::platform::android::host::{ComposeSurface, NativeEvent, NativeHost, NodeRef, Shared};

struct Fixture {
    host: NativeHost,
    shared: Rc<Shared>,
}

fn fixture() -> Fixture {
    let dispatch = Rc::new(Dispatch::<NativeEvent>::default());
    let shared = Rc::new(Shared::new(7, Rc::downgrade(&dispatch)));
    let host = NativeHost::from_surface(ComposeSurface::for_tests(shared.clone()), dispatch);
    Fixture { host, shared }
}

fn at() -> Bounds<Pixels> {
    bounds(point(px(10.), px(20.)), size(px(200.), px(48.)))
}

impl Fixture {
    /// One frame of one control at key 1: its props as `id=value` lines, in write order.
    fn frame(&self, kind: Kind, write: impl FnOnce(&mut Props<'_>)) -> Vec<String> {
        let node = self.node(kind);
        self.host.props(node, write);
        self.host.commit();
        self.host.finish_frame();
        let mut tree = self.shared.tree.borrow_mut();
        tree.take_batch()
            .map(|(bytes, _)| props_of(bytes))
            .unwrap_or_default()
    }

    fn node(&self, kind: Kind) -> NodeRef {
        self.host.place::<()>(1, kind, Layer::Above, at(), at())
    }

    fn deliver(
        &self,
        kind: Kind,
        channel: u16,
        event: EventKind,
        payload: &[u8],
    ) -> Vec<Box<dyn Any>> {
        let node = self.node(kind);
        self.host.commit();
        let (id, instance) = {
            let tree = self.shared.tree.borrow();
            let id = node.id();
            (id, tree.instance_of(id).unwrap())
        };
        let mut out = Vec::new();
        let mut holds = Vec::new();
        self.shared.deliver(
            &event_bytes(id, instance, channel, event, payload),
            &mut |_, value, held| {
                out.push(value);
                holds.extend(held);
            },
        );
        // The handler counts as run before the next frame.
        for held in holds {
            assert!(self.shared.release(held));
        }
        out
    }
}

fn event_bytes(node: u64, instance: u32, channel: u16, kind: EventKind, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&EVENT_MAGIC.to_le_bytes());
    out.extend_from_slice(&PROTOCOL_VERSION.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes());
    out.push(kind as u8);
    out.extend_from_slice(&node.to_le_bytes());
    out.extend_from_slice(&instance.to_le_bytes());
    out.extend_from_slice(&channel.to_le_bytes());
    out.extend_from_slice(payload);
    out
}

fn str_bytes(text: &str) -> Vec<u8> {
    let mut out = (text.len() as u32).to_le_bytes().to_vec();
    out.extend_from_slice(text.as_bytes());
    out
}

fn text_edit(generation: u64, text: &str) -> Vec<u8> {
    let mut out = generation.to_le_bytes().to_vec();
    let end = text.encode_utf16().count() as i32;
    out.extend_from_slice(&end.to_le_bytes());
    out.extend_from_slice(&end.to_le_bytes());
    out.extend_from_slice(&str_bytes(text));
    out
}

/// The PROPS ops of a batch as `prop=value` strings; other ops are skipped.
fn props_of(bytes: &[u8]) -> Vec<String> {
    let mut r = Reader { bytes, at: 24 };
    let count = u32::from_le_bytes(bytes[12..16].try_into().unwrap());
    let mut out = Vec::new();
    for _ in 0..count {
        match r.u8() {
            0x01 => r.skip(8 + 4 + 2 + 1 + 8),
            0x02 => r.skip(8),
            0x03 => r.skip(8 + 16),
            0x04 => r.skip(9),
            0x05 => r.skip(12),
            0x06 => {
                r.skip(8);
                for _ in 0..r.u32() {
                    let prop = r.u16();
                    let value = r.value();
                    out.push(format!("{prop}={value}"));
                }
            }
            0x07 => {
                let n = r.u32() as usize;
                r.skip(n * 12);
            }
            0x08 | 0x0C => r.skip(16),
            0x09 => {
                let n = r.u32() as usize;
                r.skip(n * 17);
            }
            op => panic!("op {op:#x} not expected here"),
        }
    }
    assert_eq!(r.at, bytes.len());
    out
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> &[u8] {
        self.at += n;
        &self.bytes[self.at - n..self.at]
    }
    fn skip(&mut self, n: usize) {
        self.at += n;
    }
    fn u8(&mut self) -> u8 {
        self.take(1)[0]
    }
    fn u16(&mut self) -> u16 {
        u16::from_le_bytes(self.take(2).try_into().unwrap())
    }
    fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.take(4).try_into().unwrap())
    }
    fn u64(&mut self) -> u64 {
        u64::from_le_bytes(self.take(8).try_into().unwrap())
    }
    fn str(&mut self) -> String {
        let n = self.u32() as usize;
        String::from_utf8(self.take(n).to_vec()).unwrap()
    }
    fn menu(&mut self) -> String {
        let n = self.u32();
        let mut rows = Vec::new();
        for _ in 0..n {
            match self.u8() {
                0 => {
                    let flags = self.u8();
                    let _check = self.u8();
                    let title = self.str();
                    let symbol = self.str();
                    if flags & 4 != 0 {
                        self.skip(4);
                    }
                    let _icon = self.str();
                    let _key = self.str();
                    self.skip(1);
                    let sub = self.menu();
                    rows.push(if symbol.is_empty() {
                        format!("{title}{sub}")
                    } else {
                        format!("{title}({symbol}){sub}")
                    });
                }
                1 => rows.push("-".into()),
                _ => rows.push("view".into()),
            }
        }
        if rows.is_empty() {
            String::new()
        } else {
            format!("[{}]", rows.join(","))
        }
    }
    fn value(&mut self) -> String {
        match self.u8() {
            0 => (self.u8() == 1).to_string(),
            1 => (self.u32() as i32).to_string(),
            2 => (self.u64() as i64).to_string(),
            3 => f32::from_bits(self.u32()).to_string(),
            4 => f64::from_bits(self.u64()).to_string(),
            5 => format!("{:?}", self.str()),
            6 => {
                let n = self.u32();
                let items: Vec<String> = (0..n).map(|_| self.str()).collect();
                format!("{items:?}")
            }
            7 => format!("#{:08x}", self.u32()),
            8 => self.menu(),
            9 => "null".into(),
            10 => {
                let (a, b) = (f64::from_bits(self.u64()), f64::from_bits(self.u64()));
                format!("{a}..{b}")
            }
            11 => {
                let (a, b) = (self.u32() as i32, self.u32() as i32);
                format!("{a}..{b}")
            }
            12 => {
                let n = self.u32();
                let items: Vec<bool> = (0..n).map(|_| self.u8() == 1).collect();
                format!("{items:?}")
            }
            ty => panic!("prop type {ty}"),
        }
    }
}

fn p(prop: Prop, value: &str) -> String {
    format!("{}={value}", prop as u16)
}

#[test]
fn a_button_sends_its_face_once_and_then_only_what_changed() {
    let f = fixture();
    let button = native_button("b", "Save").default_button(true);
    let first = f.frame(Kind::Button, |props| button::write(&button, None, props));
    assert_eq!(
        first,
        [
            p(Prop::ButtonKind, "0"),
            p(Prop::Title, "\"Save\""),
            p(Prop::ControlSize, "2"),
            p(Prop::IsDefault, "true"),
            p(Prop::FillWidth, "false"),
            p(Prop::Enabled, "true"),
        ]
    );
    assert!(
        f.frame(Kind::Button, |props| button::write(&button, None, props))
            .is_empty()
    );
    let disabled = native_button("b", "Save")
        .default_button(true)
        .enabled(false);
    assert_eq!(
        f.frame(Kind::Button, |props| button::write(&disabled, None, props)),
        [p(Prop::Enabled, "false")]
    );
}

#[test]
fn a_symbol_only_button_is_an_icon_button_named_by_its_title() {
    let f = fixture();
    let button = native_button("b", "Delete")
        .symbol("trash")
        .bezel_style(ButtonBezel::Toolbar);
    let first = f.frame(Kind::Button, |props| {
        button::write(&button, Some("Delete"), props)
    });
    assert!(first.contains(&p(
        Prop::ButtonKind,
        &(rules::ButtonKind::Icon as i32).to_string()
    )));
    assert!(first.contains(&p(Prop::Symbol, "\"delete\"")));
    assert!(first.contains(&p(Prop::AccessibilityLabel, "\"Delete\"")));
    assert_eq!(button::face(&button).title, "");
}

#[test]
fn a_toggle_button_reports_its_state_and_a_refused_toggle_turns_back() {
    let f = fixture();
    let button = native_button("b", "Bold").on(false);
    f.frame(Kind::Button, |props| button::write(&button, None, props));
    f.deliver(Kind::Button, 0, EventKind::Bool, &[1]);
    assert_eq!(
        f.frame(Kind::Button, |props| button::write(&button, None, props)),
        [p(Prop::On, "false")]
    );
}

#[test]
fn a_mixed_checkbox_is_two_and_reports_mixed_as_appkit_does() {
    let f = fixture();
    let checkbox = native_checkbox("c", false)
        .title("Sync")
        .state(CheckState::Mixed);
    let first = f.frame(Kind::Checkbox, |props| {
        toggles::write_checkbox(&checkbox, None, props)
    });
    assert_eq!(
        first,
        [
            p(Prop::Checked, "2"),
            p(Prop::AllowsMixed, "true"),
            p(Prop::Title, "\"Sync\""),
            p(Prop::Enabled, "true"),
        ]
    );
    assert_eq!(
        toggles::checkbox_value(NativeValue::Int(2)),
        NativeValue::Int(-1)
    );
    // The user checked it; the app agreed: nothing goes back.
    f.deliver(Kind::Checkbox, 0, EventKind::Int, &1i64.to_le_bytes());
    let on = native_checkbox("c", true).title("Sync").allows_mixed(true);
    assert!(
        f.frame(Kind::Checkbox, |props| toggles::write_checkbox(
            &on, None, props
        ))
        .is_empty()
    );
}

#[test]
fn a_radio_sends_selection_and_title() {
    let f = fixture();
    let radio = native_radio("r", true).title("Small");
    assert_eq!(
        f.frame(Kind::Radio, |props| toggles::write_radio(
            &radio, None, props
        )),
        [
            p(Prop::On, "true"),
            p(Prop::Title, "\"Small\""),
            p(Prop::Enabled, "true"),
        ]
    );
}

#[test]
fn a_segmented_control_sends_segments_symbols_and_mode() {
    let f = fixture();
    let segmented = native_segmented("s", 1)
        .segments(["Day", "Week", "Month"])
        .symbols(["sun.max", "calendar", "star.fill"])
        .tracking_mode(TrackingMode::SelectAny)
        .segment_enabled(2, false);
    let first = f.frame(Kind::Segmented, |props| {
        toggles::write_segmented(&segmented, None, props)
    });
    assert_eq!(
        first,
        [
            p(Prop::Items, "[\"Day\", \"Week\", \"Month\"]"),
            p(
                Prop::Symbols,
                "[\"light_mode\", \"calendar_today\", \"star-fill\"]"
            ),
            p(Prop::SelectedIndex, "1"),
            p(Prop::TrackingMode, "1"),
            p(Prop::SegmentsEnabled, "[true, true, false]"),
            p(Prop::Enabled, "true"),
        ]
    );
    // A pick the app refuses goes back on the next frame.
    f.deliver(Kind::Segmented, 0, EventKind::Int, &2i64.to_le_bytes());
    assert_eq!(
        f.frame(Kind::Segmented, |props| toggles::write_segmented(
            &segmented, None, props
        )),
        [p(Prop::SelectedIndex, "1")]
    );
}

#[test]
fn a_slider_drag_the_app_follows_writes_nothing_back() {
    let f = fixture();
    let slider = native_slider("s", 0.25)
        .range(0., 1.)
        .ticks(5)
        .snap_to_ticks(true);
    let first = f.frame(Kind::Slider, |props| slider::write(&slider, None, props));
    assert_eq!(
        first,
        [
            p(Prop::Range, "0..1"),
            p(Prop::Value, "0.25"),
            p(Prop::Ticks, "5"),
            p(Prop::SnapToTicks, "true"),
            p(Prop::Vertical, "false"),
            p(Prop::Enabled, "true"),
        ]
    );
    let values = f.deliver(Kind::Slider, 0, EventKind::Number, &0.5f64.to_le_bytes());
    assert_eq!(values.len(), 0, "no handler was routed");
    let moved = native_slider("s", 0.5)
        .range(0., 1.)
        .ticks(5)
        .snap_to_ticks(true);
    assert!(
        f.frame(Kind::Slider, |props| slider::write(&moved, None, props))
            .is_empty()
    );
}

#[test]
fn a_stepper_sends_its_range_step_and_repeat() {
    let f = fixture();
    let stepper = native_stepper("s", 3.)
        .range(0., 10.)
        .increment(0.5)
        .wraps(true);
    assert_eq!(
        f.frame(Kind::Stepper, |props| small::write_stepper(
            &stepper, None, props
        )),
        [
            p(Prop::Range, "0..10"),
            p(Prop::Value, "3"),
            p(Prop::Increment, "0.5"),
            p(Prop::Wraps, "true"),
            p(Prop::Autorepeat, "true"),
            p(Prop::Enabled, "true"),
        ]
    );
}

#[test]
fn progress_spinner_and_level_send_safe_values() {
    let f = fixture();
    let progress = native_progress("p", f64::NAN);
    assert_eq!(
        f.frame(Kind::Progress, |props| progress::write_progress(
            &progress, props
        )),
        [
            p(Prop::Value, "0"),
            p(Prop::Indeterminate, "false"),
            p(Prop::ControlSize, "2"),
        ]
    );
    let g = fixture();
    let spinner = native_spinner("s");
    assert_eq!(
        g.frame(Kind::Spinner, |props| progress::write_spinner(
            &spinner, props
        )),
        [p(Prop::Indeterminate, "true"), p(Prop::ControlSize, "2")]
    );
    let filling = native_spinner("s").fraction(Some(0.5));
    assert_eq!(
        g.frame(Kind::Spinner, |props| progress::write_spinner(
            &filling, props
        )),
        [p(Prop::Value, "0.5"), p(Prop::Indeterminate, "false")]
    );
    let h = fixture();
    let level = native_level("l", 3.)
        .style(LevelStyle::ContinuousCapacity)
        .range(0., 10.)
        .warning_value(6.)
        .critical_value(8.);
    assert_eq!(
        h.frame(Kind::Level, |props| progress::write_level(&level, props)),
        [
            p(Prop::Range, "0..10"),
            p(Prop::Value, "3"),
            p(Prop::LevelStyle, "1"),
            p(Prop::WarningValue, "6"),
            p(Prop::CriticalValue, "8"),
            p(Prop::Editable, "false"),
            p(Prop::Enabled, "true"),
        ]
    );
    assert_eq!(progress::star_count(0., 5.), 5);
    assert_eq!(progress::star_count(1., 1.), 1);
    assert_eq!(progress::star_count(0., f64::MAX), 10);
}

#[test]
fn a_field_sends_its_text_with_the_generation_it_last_saw() {
    let f = fixture();
    let field = native_text_field("t", "hi").placeholder("Name");
    let first = f.frame(Kind::TextField, |props| {
        text_field::write(&field, None, props)
    });
    assert_eq!(first[0], p(Prop::TextGeneration, "0"));
    assert_eq!(first[1], p(Prop::Text, "\"hi\""));
    assert!(first.contains(&p(Prop::Placeholder, "\"Name\"")));

    // The user typed; the app took the text as it is: nothing goes back.
    f.deliver(
        Kind::TextField,
        0,
        EventKind::TextEdit,
        &text_edit(4, "hit"),
    );
    let typed = native_text_field("t", "hit").placeholder("Name");
    assert!(
        f.frame(Kind::TextField, |props| text_field::write(
            &typed, None, props
        ))
        .is_empty()
    );

    // The app rewrote it: the text goes back tagged with the edit it answers.
    f.deliver(
        Kind::TextField,
        0,
        EventKind::TextEdit,
        &text_edit(5, "hitt"),
    );
    let rewritten = native_text_field("t", "HITT").placeholder("Name");
    assert_eq!(
        f.frame(Kind::TextField, |props| text_field::write(
            &rewritten, None, props
        )),
        [p(Prop::TextGeneration, "5"), p(Prop::Text, "\"HITT\"")]
    );
}

#[test]
fn a_frame_painted_before_the_edit_handler_ran_does_not_send_the_older_text() {
    let f = fixture();
    let field = |text: &str| native_text_field("t", text);
    f.frame(Kind::TextField, |props| {
        text_field::write(&field("hel"), None, props)
    });
    f.host
        .on_change(1, ValueKind::Text, Some(Rc::new(|_, _, _| {})));
    let node = f.node(Kind::TextField);
    f.host.commit();
    let (id, instance) = {
        let tree = f.shared.tree.borrow();
        (node.id(), tree.instance_of(node.id()).unwrap())
    };

    // Kotlin shows "hell" and reported it; the app's deferred handler has not run yet.
    let mut holds = Vec::new();
    f.shared.deliver(
        &event_bytes(id, instance, 0, EventKind::TextEdit, &text_edit(4, "hell")),
        &mut |_, _, held| holds.extend(held),
    );
    // The app still says "hel": sent tagged 4, Kotlin would take it over "hell" and the next
    // key would make "helo".
    assert!(
        f.frame(Kind::TextField, |props| text_field::write(
            &field("hel"),
            None,
            props
        ))
        .is_empty()
    );

    // The handler ran and took "hell": still nothing to send.
    for held in holds {
        assert!(f.shared.release(held));
    }
    assert!(
        f.frame(Kind::TextField, |props| text_field::write(
            &field("hell"),
            None,
            props
        ))
        .is_empty()
    );
}

#[test]
fn each_field_kind_is_its_own_node_kind() {
    assert_eq!(
        text_field::kind(&native_text_field("t", "")),
        Kind::TextField
    );
    assert_eq!(
        text_field::kind(&native_secure_field("t", "")),
        Kind::SecureField
    );
    assert_eq!(
        text_field::kind(&native_search_field("t", "")),
        Kind::SearchField
    );
    assert_eq!(text_field::kind(&native_combo_box("t", "")), Kind::ComboBox);
}

#[test]
fn an_editing_range_selects_in_utf16_and_commands_are_listed() {
    let f = fixture();
    let field = native_combo_box("t", "a😀b")
        .items(["One", "Two"])
        .editing(1..3)
        .on_command(&["moveUp:", "moveDown:"], |_, _, _, _| {});
    let first = f.frame(Kind::ComboBox, |props| {
        text_field::write(&field, None, props)
    });
    assert!(first.contains(&p(Prop::Items, "[\"One\", \"Two\"]")));
    assert!(first.contains(&p(Prop::Selection, "1..4")));
    assert!(first.contains(&p(Prop::Commands, "[\"moveUp:\", \"moveDown:\"]")));
}

#[test]
fn field_events_reach_their_handlers_by_channel() {
    let f = fixture();
    let seen = Rc::new(RefCell::new(Vec::new()));
    for (channel, name) in [
        (0u16, "change"),
        (text_field::SUBMIT, "submit"),
        (text_field::CANCEL, "cancel"),
    ] {
        let seen = seen.clone();
        f.host.on_change_channel(
            1,
            1 ^ u64::from(channel),
            ValueKind::Text,
            Some(Rc::new(move |value, _, _| {
                seen.borrow_mut().push((name, value));
            })),
        );
    }
    f.host.on_event_channel(
        1,
        1 ^ u64::from(text_field::COMMAND),
        text_field::command_read(),
        None,
    );
    let values = f.deliver(
        Kind::TextField,
        text_field::SUBMIT,
        EventKind::Submit,
        &str_bytes("go"),
    );
    assert_eq!(values.len(), 1);
    assert_eq!(
        *values[0].downcast_ref::<NativeValue>().unwrap(),
        NativeValue::Text("go".into())
    );
    let read = text_field::command_read();
    let event = NativeEvent {
        node: 1,
        channel: text_field::COMMAND,
        payload: crate::platform::android::host::EventPayload::Command("moveUp:\nline\ntwo".into()),
    };
    let both = read(&event).downcast::<(String, String)>().unwrap();
    assert_eq!(*both, ("moveUp:".to_owned(), "line\ntwo".to_owned()));
}

#[test]
fn a_popup_sends_its_menu_with_material_symbols_and_reports_picks() {
    let f = fixture();
    let popup = native_popup("p", 2).entries([
        MenuEntry::item("Rename").symbol("pencil"),
        MenuEntry::separator(),
        MenuEntry::item("Move").submenu(vec![MenuEntry::item("Inbox"), MenuEntry::item("Archive")]),
    ]);
    let first = f.frame(Kind::Popup, |props| popup::write(&popup, None, props));
    assert_eq!(
        first[0],
        p(Prop::Menu, "[Rename(edit),-,Move[Inbox,Archive]]")
    );
    assert!(first.contains(&p(Prop::SelectedIndex, "2")));
    assert_eq!(popup::face(&popup), "Move");
    let inbox = native_popup("p", 3).entries(popup.entries.clone());
    assert_eq!(popup::face(&inbox), "Inbox");

    let read = popup::pick_read();
    let event = NativeEvent {
        node: 1,
        channel: 0,
        payload: crate::platform::android::host::EventPayload::MenuPick(4),
    };
    assert_eq!(*read(&event).downcast::<isize>().unwrap(), 4);

    // A pick the app follows writes nothing back.
    f.deliver(Kind::Popup, 0, EventKind::MenuPick, &3u32.to_le_bytes());
    assert!(
        f.frame(Kind::Popup, |props| popup::write(&inbox, None, props))
            .is_empty()
    );
}

#[test]
fn date_and_colour_controls_send_their_values() {
    let f = fixture();
    let picker = native_date_picker("d", 86_400.);
    assert_eq!(
        f.frame(Kind::DatePicker, |props| small::write_date_picker(
            &picker, None, props
        )),
        [
            p(Prop::Value, "86400"),
            p(Prop::Style, "0"),
            p(Prop::DateElements, "3"),
            p(Prop::Enabled, "true"),
        ]
    );
    let g = fixture();
    let well = native_color_well("c", gpui::rgb(0xff0000).into()).style(ColorWellStyle::Minimal);
    assert_eq!(
        g.frame(Kind::ColorWell, |props| small::write_color_well(
            &well, None, props
        )),
        [
            p(Prop::Color, "#ffff0000"),
            p(Prop::Style, "1"),
            p(Prop::SupportsAlpha, "true"),
            p(Prop::Enabled, "true"),
        ]
    );
    let read = small::color_read();
    let event = NativeEvent {
        node: 1,
        channel: 0,
        payload: crate::platform::android::host::EventPayload::Color(0xff00ff00),
    };
    let color = read(&event).downcast::<gpui::Hsla>().unwrap();
    assert_eq!(crate::platform::android::batch::argb(*color), 0xff00ff00);
}

#[test]
fn a_path_lists_its_components_leaf_first() {
    let control = native_path_control("p", "/Users/luke/Notes");
    let parts = small::path_components(&control);
    assert_eq!(
        parts,
        [
            ("Notes".to_owned(), "/Users/luke/Notes".to_owned()),
            ("luke".to_owned(), "/Users/luke".to_owned()),
            ("Users".to_owned(), "/Users".to_owned()),
            ("/".to_owned(), "/".to_owned()),
        ]
    );
    let titled = native_path_control("p", "/a/b").titles(vec!["Home".into(), "Docs".into()]);
    assert_eq!(
        small::path_components(&titled),
        [
            ("Docs".to_owned(), "/a/b".to_owned()),
            ("Home".to_owned(), "/a/b".to_owned()),
        ]
    );
}

#[test]
fn labels_symbols_and_rules_send_scheme_roles() {
    let f = fixture();
    let label = native_label("l", "Hello").color(SystemColor::SecondaryLabel);
    let first = f.frame(Kind::Label, |props| label::write(&label, props));
    assert!(first.contains(&p(Prop::Title, "\"Hello\"")));
    assert!(first.contains(&p(
        Prop::Style,
        &(colors::Role::OnSurfaceVariant as i32 | 100 << 8).to_string()
    )));

    // A hue has no role: its fixed pair replaces the role, once.
    let orange = native_label("l", "Hello").color(SystemColor::SystemOrange);
    assert_eq!(
        f.frame(Kind::Label, |props| label::write(&orange, props)),
        [
            p(Prop::Style, "null"),
            p(Prop::Color, "#ff8b5000"),
            p(Prop::Tint, "#ffffb77c"),
        ]
    );

    let g = fixture();
    let symbol = native_symbol("s", "star.fill", 20., gpui::FontWeight::BOLD);
    let first = g.frame(Kind::Symbol, |props| image::write(&symbol, props));
    assert!(first.contains(&p(Prop::Symbol, "\"star-fill\"")));
    assert!(first.contains(&p(Prop::FontSize, "20")));
    assert!(first.contains(&p(Prop::FontWeight, "700")));

    let h = fixture();
    let rule = native_rule("r").corner_radius(1.);
    assert_eq!(
        h.frame(Kind::Rule, |props| rule::write(&rule, props)),
        [
            p(
                Prop::Style,
                &(colors::Role::OutlineVariant as i32 | 100 << 8).to_string()
            ),
            p(Prop::CornerRadius, "1"),
        ]
    );
}
/// Kotlin mirrors the button kinds by value; a renumbering on one side fails here.
#[test]
fn kotlin_mirrors_the_button_kinds() {
    use rules::ButtonKind::*;
    let kotlin = include_str!(
        "../../../../android/pelage/src/main/kotlin/dev/sluke/pelage/controls/Support.kt"
    );
    for (name, kind) in [
        ("FILLED", Filled),
        ("TONAL", Tonal),
        ("OUTLINED", Outlined),
        ("TEXT", Text),
        ("ICON", Icon),
        ("FILLED_ICON", FilledIcon),
        ("TONAL_ICON", TonalIcon),
        ("OUTLINED_ICON", OutlinedIcon),
        ("CHIP", Chip),
        ("DISCLOSURE", Disclosure),
        ("PUSH_DISCLOSURE", PushDisclosure),
        ("HELP", Help),
    ] {
        // Line by line: a Windows checkout ends lines with CRLF.
        let line = format!("const val {name} = {}", kind as i32);
        assert!(
            kotlin.lines().any(|l| l.trim() == line),
            "Support.kt lacks `{line}`"
        );
    }
}

#[test]
fn a_banner_sends_its_text_tone_and_button_and_drops_a_removed_button() {
    use crate::controls::{BannerSeverity, native_banner};
    let f = fixture();
    let banner = native_banner("b", "No Internet Connection")
        .button("Retry")
        .suggested(true)
        .severity(BannerSeverity::Warning);
    assert_eq!(
        f.frame(Kind::Banner, |props| components::write_banner(
            &banner, props
        )),
        [
            p(Prop::Title, "\"No Internet Connection\""),
            p(Prop::ActionTitle, "\"Retry\""),
            p(Prop::IsDefault, "true"),
            p(Prop::Severity, "2"),
        ]
    );
    assert!(
        f.frame(Kind::Banner, |props| components::write_banner(
            &banner, props
        ))
        .is_empty()
    );
    let plain = native_banner("b", "No Internet Connection")
        .suggested(true)
        .severity(BannerSeverity::Warning);
    assert_eq!(
        f.frame(Kind::Banner, |props| components::write_banner(
            &plain, props
        )),
        [p(Prop::ActionTitle, "null")]
    );
}

#[test]
fn a_banner_is_measured_at_the_whole_width_it_was_given() {
    use crate::controls::native_banner;
    let banner = native_banner("b", "Offline").button("Retry");
    assert_eq!(
        components::banner_key(&banner, 359.6),
        fields(&["360", "Offline", "Retry"])
    );
    assert_eq!(
        components::banner_key(&native_banner("b", "Offline"), -4.),
        fields(&["0", "Offline", ""])
    );
}

#[test]
fn a_status_page_maps_its_symbol_and_leaves_out_what_it_lacks() {
    use crate::controls::native_status_page;
    let f = fixture();
    let page = native_status_page("s", "No Results Found")
        .symbol("magnifyingglass")
        .compact(true);
    assert_eq!(
        f.frame(Kind::StatusPage, |props| {
            components::write_status_page(&page, props)
        }),
        [
            p(Prop::Title, "\"No Results Found\""),
            p(Prop::Symbol, "\"search\""),
            p(Prop::Compact, "true"),
        ]
    );
}

#[test]
fn a_split_button_reports_its_face_and_its_rows_apart() {
    use crate::controls::native_split_button;
    use crate::controls::split_button::FACE_CLICK;
    use crate::platform::android::host::EventPayload;
    let f = fixture();
    let split = native_split_button("s", "Export")
        .entries([
            MenuEntry::item("PDF"),
            MenuEntry::separator(),
            MenuEntry::item("Image").submenu([MenuEntry::item("PNG")]),
        ])
        .enabled(false);
    let first = f.frame(Kind::SplitButton, |props| {
        components::write_split_button(&split, Some("Export"), props)
    });
    assert_eq!(
        first,
        [
            p(Prop::Title, "\"Export\""),
            p(Prop::Menu, "[PDF,-,Image[PNG]]"),
            p(Prop::IsDefault, "false"),
            p(Prop::ControlSize, "2"),
            p(Prop::Enabled, "false"),
            p(Prop::AccessibilityLabel, "\"Export\""),
        ]
    );
    let read = components::split_read();
    let event = |payload| NativeEvent {
        node: 1,
        channel: 0,
        payload,
    };
    assert_eq!(
        *read(&event(EventPayload::Tap)).downcast::<isize>().unwrap(),
        FACE_CLICK
    );
    assert_eq!(
        *read(&event(EventPayload::MenuPick(3)))
            .downcast::<isize>()
            .unwrap(),
        3
    );
    assert!(
        *read(&event(EventPayload::Cancel))
            .downcast::<isize>()
            .unwrap()
            < FACE_CLICK
    );
}

#[test]
fn a_text_view_sends_its_lines_and_keeps_typing_it_has_not_answered() {
    let f = fixture();
    let view = native_text_view("v", "Hello")
        .placeholder("Write a note")
        .lines(6)
        .stretch();
    let first = f.frame(Kind::TextView, |props| text_view::write(&view, None, props));
    assert_eq!(
        first,
        [
            p(Prop::TextGeneration, "0"),
            p(Prop::Text, "\"Hello\""),
            p(Prop::Placeholder, "\"Write a note\""),
            p(Prop::Lines, "6"),
            p(Prop::FillWidth, "true"),
            p(Prop::Editable, "true"),
            p(Prop::ControlSize, "2"),
            p(Prop::IsError, "false"),
            p(Prop::Enabled, "true"),
        ]
    );
    // Kotlin shows the typed line; the app answering with it sends nothing back.
    f.deliver(
        Kind::TextView,
        0,
        EventKind::TextEdit,
        &text_edit(1, "Hello\nWorld"),
    );
    let typed = native_text_view("v", "Hello\nWorld")
        .placeholder("Write a note")
        .lines(6)
        .stretch();
    assert!(
        f.frame(Kind::TextView, |props| text_view::write(
            &typed, None, props
        ))
        .is_empty()
    );
}

#[test]
fn a_text_view_measures_by_size_font_and_lines() {
    let view = native_text_view("v", "").lines(3);
    assert_eq!(text_view::measure_key(&view), b"2\x1f\x1f3");
}

#[test]
fn tabs_send_titles_symbols_and_selection_and_a_refused_pick_goes_back() {
    let f = fixture();
    let tabs = native_tabs("t", 0)
        .tabs(["Note", "Links"])
        .symbols(["doc.text", "link"])
        .tab_enabled(1, false);
    let first = f.frame(Kind::Tabs, |props| tabs::write_tabs(&tabs, None, props));
    assert_eq!(first[0], p(Prop::Items, "[\"Note\", \"Links\"]"));
    assert_eq!(first[2], p(Prop::SelectedIndex, "0"));
    assert_eq!(first[3], p(Prop::SegmentsEnabled, "[true, false]"));
    assert_eq!(first[4], p(Prop::Enabled, "true"));
    f.deliver(Kind::Tabs, 0, EventKind::Int, &1i64.to_le_bytes());
    assert_eq!(
        f.frame(Kind::Tabs, |props| tabs::write_tabs(&tabs, None, props)),
        [p(Prop::SelectedIndex, "0")]
    );
}

#[test]
fn a_link_sends_its_title_size_and_state() {
    let f = fixture();
    let link = native_link("l", "Privacy Policy").enabled(false);
    assert_eq!(
        f.frame(Kind::Link, |props| tabs::write_link(&link, None, props)),
        [
            p(Prop::Title, "\"Privacy Policy\""),
            p(Prop::ControlSize, "2"),
            p(Prop::Enabled, "false"),
        ]
    );
    assert_eq!(tabs::link_measure_key(&link), b"Privacy Policy\x1f2");
}
