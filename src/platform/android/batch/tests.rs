use std::path::PathBuf;

use gpui::{Bounds, Modifiers, Pixels, bounds, point, px, size};

use super::*;

fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
    bounds(point(px(x), px(y)), size(px(w), px(h)))
}

fn golden_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("android/pelage/src/test/resources/batch-golden")
}

fn writing_goldens() -> bool {
    std::env::var_os("NG_WRITE_GOLDEN").is_some_and(|value| value == "1")
}

/// Writes the golden under `NG_WRITE_GOLDEN=1`, otherwise fails if it drifted.
fn check_golden(name: &str, bytes: &[u8]) {
    let path = golden_dir().join(name);
    if writing_goldens() {
        std::fs::create_dir_all(golden_dir()).unwrap();
        std::fs::write(&path, bytes).unwrap();
        return;
    }
    let stored = std::fs::read(&path)
        .unwrap_or_else(|_| panic!("{} is missing; run with NG_WRITE_GOLDEN=1", path.display()));
    assert!(
        stored == bytes,
        "{} drifted from the encoder; rerun with NG_WRITE_GOLDEN=1 and update Kotlin's tests",
        path.display()
    );
}

fn read_golden(name: &str) -> Vec<u8> {
    let path = golden_dir().join(name);
    std::fs::read(&path).unwrap_or_else(|_| {
        panic!(
            "{} is missing; Kotlin's BatchTest writes it under NG_WRITE_GOLDEN=1",
            path.display()
        )
    })
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap())
}

fn material(name: &str) -> &str {
    match name {
        "trash" => "delete",
        other => other,
    }
}

// The scenarios below are mirrored line for line by Kotlin's BatchTest expectations.

fn frame_basic() -> Vec<u8> {
    let mut batch = BatchWriter::new(7);
    batch.begin(42);
    batch.node(1, 1, Kind::Clip, Layer::Above, None);
    batch.node(2, 3, Kind::Button, Layer::Above, Some(1));
    batch.frame(1, rect(10., 20., 300., 44.));
    batch.frame(2, rect(0., 0., 120.5, 40.));
    batch.hidden(2, false);
    batch.alpha(2, 0.5);
    batch
        .props(2)
        .str(Prop::Title, "Save")
        .bool(Prop::Enabled, true);
    batch.z([(1, 0.), (2, 1.)]);
    batch.focus_next(2, None);
    batch.parent(2, None);
    batch.node(3, 9, Kind::Label, Layer::Below, None);
    batch.remove(3);
    batch.present(PresentMode::MergeOnDraw, -5);
    batch.finish().unwrap().to_vec()
}

fn props_all_types() -> Vec<u8> {
    let mut batch = BatchWriter::new(1);
    batch.begin(2);
    batch
        .props(10)
        .bool(Prop::Enabled, false)
        .i32(Prop::SelectedIndex, -1)
        .i64(Prop::TextGeneration, 1 << 40)
        .f32(Prop::FontSize, 17.5)
        .f64(Prop::Value, 0.25)
        .str(Prop::Text, "hello")
        .strs(Prop::Items, ["One", "Two", ""])
        .argb(Prop::Color, 0x80ff_0000)
        .menu(Prop::Menu, &[MenuEntry::item("Open")], &material)
        .null(Prop::Width)
        .f64_range(Prop::Range, -1., 1.)
        .i32_range(Prop::Selection, 2, 5)
        .bools(Prop::SegmentsEnabled, [true, false, true]);
    batch.finish().unwrap().to_vec()
}

fn menu_nested() -> Vec<u8> {
    let deep = MenuEntry::item("Deep").checked(CheckState::Mixed);
    let entries = [
        MenuEntry::item("Rename")
            .symbol("pencil")
            .key("r", Modifiers::command()),
        MenuEntry::separator(),
        MenuEntry::item("Delete").symbol("trash").disabled(),
        MenuEntry::item("Tag")
            .dot((0x12, 0x34, 0x56))
            .checked(true)
            .option_alternate(),
        MenuEntry::item("More").submenu([
            MenuEntry::item("Inner"),
            MenuEntry::item("Nested").submenu([deep]),
        ]),
        MenuEntry::item("File").file_icon(crate::core::value::FileType::Extension("zip")),
    ];
    let mut batch = BatchWriter::new(1);
    batch.begin(3);
    batch.props(11).menu(Prop::Menu, &entries, &material);
    batch.finish().unwrap().to_vec()
}

fn a11y_scroll() -> Vec<u8> {
    let mut batch = BatchWriter::new(1);
    batch.begin(4);
    batch.scroll_regions([
        ScrollRegion {
            bounds: rect(0., 100., 400., 600.),
            horizontal: false,
            vertical: true,
        },
        ScrollRegion {
            bounds: rect(0., 0., 400., 80.),
            horizontal: true,
            vertical: true,
        },
    ]);
    batch
        .a11y()
        .node(
            900,
            rect(16., 120., 200., 24.),
            A11yRole::Heading,
            0,
            0,
            "Account",
            "",
        )
        .control(2)
        .node(
            901,
            rect(16., 160., 368., 48.),
            A11yRole::Button,
            bits([A11yState::Selected, A11yState::Focused]),
            bits([A11yAction::Click, A11yAction::LongClick]),
            "Sign out",
            "now",
        );
    batch.finish().unwrap().to_vec()
}

fn unicode() -> Vec<u8> {
    let mut batch = BatchWriter::new(1);
    batch.begin(5);
    batch
        .props(12)
        .str(Prop::Text, "naïve café, 日本語, 👩‍👩‍👧, e\u{301}")
        .str(Prop::Placeholder, "")
        .strs(Prop::Items, ["𝄞", "Ωmega"]);
    batch.finish().unwrap().to_vec()
}

#[test]
fn batch_goldens_match_the_encoder() {
    check_golden("frame-basic.bin", &frame_basic());
    check_golden("props-all-types.bin", &props_all_types());
    check_golden("menu-nested.bin", &menu_nested());
    check_golden("a11y-scroll.bin", &a11y_scroll());
    check_golden("unicode.bin", &unicode());
}

#[test]
fn header_carries_magic_version_window_sequence_and_op_count() {
    let bytes = frame_basic();
    assert_eq!(
        (
            &bytes[0..4],
            u16_at(&bytes, 4),
            u32_at(&bytes, 8),
            u32_at(&bytes, 12),
            u64::from_le_bytes(bytes[16..24].try_into().unwrap()),
        ),
        (&b"NGB1"[..], PROTOCOL_VERSION, 7, 13, 42)
    );
}

#[test]
fn header_flags_record_geometry_restack_and_a11y() {
    let flags = |bytes: &[u8]| u16_at(bytes, 6);
    assert_eq!(
        (
            flags(&frame_basic()),
            flags(&props_all_types()),
            flags(&a11y_scroll())
        ),
        (
            Flag::Geometry as u16 | Flag::Restacked as u16,
            0,
            Flag::A11y as u16
        )
    );
}

#[test]
fn frame_with_no_ops_finishes_empty() {
    let mut batch = BatchWriter::new(1);
    batch.begin(1);
    batch.props(5);
    batch.z([]);
    assert!(batch.finish().is_none());
}

#[test]
fn props_writer_with_no_props_leaves_no_bytes() {
    let mut batch = BatchWriter::new(1);
    batch.begin(1);
    batch.props(5);
    batch.remove(5);
    assert_eq!(batch.finish().unwrap().len(), BATCH_HEADER_LEN + 9);
}

#[test]
fn begin_discards_the_previous_frame() {
    let mut batch = BatchWriter::new(7);
    batch.begin(1);
    batch.remove(9);
    batch.begin(42);
    batch.node(1, 1, Kind::Clip, Layer::Above, None);
    let first = batch.finish().unwrap().to_vec();
    let mut fresh = BatchWriter::new(7);
    fresh.begin(42);
    fresh.node(1, 1, Kind::Clip, Layer::Above, None);
    assert_eq!(first, fresh.finish().unwrap());
}

#[test]
fn steady_frames_reuse_the_same_storage() {
    let mut batch = BatchWriter::new(1);
    let frame = |batch: &mut BatchWriter, sequence| {
        batch.begin(sequence);
        for id in 1..200 {
            batch.frame(id, rect(id as f32, 0., 10., 10.));
            batch.props(id).str(Prop::Title, "A title that repeats");
        }
        batch.finish().map(<[u8]>::len)
    };
    frame(&mut batch, 1);
    let warm = batch.storage();
    for sequence in 2..50 {
        frame(&mut batch, sequence);
    }
    assert_eq!(batch.storage(), warm);
}

#[test]
fn non_finite_geometry_is_written_as_zero_and_sizes_never_negative() {
    let mut batch = BatchWriter::new(1);
    batch.begin(1);
    batch.frame(1, rect(f32::NAN, f32::INFINITY, -3., 4.));
    let bytes = batch.finish().unwrap();
    let floats: Vec<f32> = (0..4)
        .map(|i| f32::from_le_bytes(bytes[33 + i * 4..37 + i * 4].try_into().unwrap()))
        .collect();
    assert_eq!(floats, [0., 0., 0., 4.]);
}

#[test]
fn alpha_is_clamped_and_nan_is_opaque() {
    let mut batch = BatchWriter::new(1);
    batch.begin(1);
    batch.alpha(1, 3.);
    batch.alpha(2, f32::NAN);
    batch.alpha(3, -1.);
    let bytes = batch.finish().unwrap();
    let alpha = |at: usize| f32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    let stride = 1 + 8 + 4;
    let first = BATCH_HEADER_LEN + 9;
    assert_eq!(
        [
            alpha(first),
            alpha(first + stride),
            alpha(first + 2 * stride)
        ],
        [1., 1., 0.]
    );
}

#[test]
fn scroll_regions_without_an_axis_are_skipped() {
    let mut batch = BatchWriter::new(1);
    batch.begin(1);
    batch.scroll_regions([ScrollRegion {
        bounds: rect(0., 0., 1., 1.),
        horizontal: false,
        vertical: false,
    }]);
    let bytes = batch.finish().unwrap();
    assert_eq!(u32_at(bytes, BATCH_HEADER_LEN + 1), 0);
}

#[test]
fn submenus_past_the_depth_limit_are_written_empty() {
    let mut entry = MenuEntry::item("leaf");
    for _ in 0..MAX_MENU_DEPTH + 4 {
        entry = MenuEntry::item("level").submenu([entry]);
    }
    let mut batch = BatchWriter::new(1);
    batch.begin(1);
    batch.props(1).menu(Prop::Menu, &[entry], &material);
    let bytes = batch.finish().unwrap().to_vec();
    // Each level is: tag, flags, check, title(4 + 5), symbol(4), file icon(4), key(4), mods, count.
    let level = 3 + 9 + 4 + 4 + 4 + 1 + 4;
    let menu_start = BATCH_HEADER_LEN + 1 + 8 + 4 + 2 + 1;
    let expected = menu_start + 4 + MAX_MENU_DEPTH * level;
    assert_eq!(bytes.len(), expected);
}

#[test]
fn menu_symbols_are_mapped_and_dots_are_opaque() {
    let bytes = menu_nested();
    let find = |needle: &[u8]| bytes.windows(needle.len()).any(|w| w == needle);
    assert!(find(b"delete") && !find(b"trash") && find(&0xff12_3456u32.to_le_bytes()));
}

#[test]
fn every_prop_has_a_distinct_id() {
    let mut ids: Vec<u16> = Prop::ALL.iter().map(|p| *p as u16).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), Prop::ALL.len());
}

#[test]
fn wire_values_round_trip_through_from_wire() {
    assert!(
        Prop::ALL
            .iter()
            .all(|p| Prop::from_wire(*p as u16) == Some(*p))
            && Kind::ALL
                .iter()
                .all(|k| Kind::from_wire(*k as u16) == Some(*k))
            && EventKind::ALL
                .iter()
                .all(|k| EventKind::from_wire(*k as u8) == Some(*k))
    );
}

#[test]
fn argb_round_trips_8_bit_colors() {
    let original = 0x80ff_4020;
    assert_eq!(argb(hsla_from_argb(original)), original);
}

#[test]
fn kotlin_names_are_screaming_snake_case() {
    assert_eq!(
        [
            screaming("A11yAction"),
            screaming("F64Range"),
            screaming("FocusNext"),
            screaming("Z")
        ],
        ["A11Y_ACTION", "F64_RANGE", "FOCUS_NEXT", "Z"]
    );
}

const BEGIN_MARKER: &str = "// BEGIN GENERATED";
const END_MARKER: &str = "// END GENERATED";

#[test]
fn kotlin_tables_in_batch_kt_are_current() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("android/pelage/src/main/kotlin/dev/sluke/pelage/bridge/Batch.kt");
    let source = std::fs::read_to_string(&path)
        .unwrap()
        .replace("\r\n", "\n");
    let begin = source
        .find(BEGIN_MARKER)
        .expect("Batch.kt lost its BEGIN GENERATED marker");
    let body_start = begin + source[begin..].find('\n').unwrap() + 1;
    let end = source
        .find(END_MARKER)
        .expect("Batch.kt lost its END GENERATED marker");
    let tables = kotlin_tables();
    if writing_goldens() {
        let updated = format!("{}{}{}", &source[..body_start], tables, &source[end..]);
        std::fs::write(&path, updated).unwrap();
        return;
    }
    assert!(
        source[body_start..end] == tables,
        "Batch.kt's generated tables are stale; rerun with NG_WRITE_GOLDEN=1"
    );
}

// Events: Kotlin's EventWriter writes these goldens; Rust must read them back exactly.

fn expected_all_kinds() -> Vec<ControlEvent<'static>> {
    let event = |node, instance, channel, payload| ControlEvent {
        node,
        instance,
        channel,
        payload,
    };
    vec![
        event(5, 1, 0, Payload::Bool(true)),
        event(5, 1, 0, Payload::Int(-7_000_000_000)),
        event(6, 2, 0, Payload::Number(0.75)),
        event(7, 3, 0, Payload::Text("combo")),
        event(8, 4, 0, Payload::Tap),
        event(9, 5, 0, Payload::MenuPick(3)),
        event(9, 5, 1, Payload::MenuClose),
        event(
            10,
            6,
            0,
            Payload::TextEdit {
                generation: 12,
                selection: (1, 4),
                text: "draft",
            },
        ),
        event(10, 6, 1, Payload::Submit("draft")),
        event(10, 6, 2, Payload::Cancel),
        event(10, 6, 3, Payload::Focus(false)),
        event(10, 6, 4, Payload::Command("moveUp:")),
        event(
            11,
            7,
            0,
            Payload::Size {
                width: 52.,
                height: 32.,
            },
        ),
        event(12, 8, 0, Payload::Color(0xff33_6699)),
        event(
            0,
            0,
            0,
            Payload::A11yAction {
                target: 901,
                action: A11yAction::SetText as u32,
                argument: "typed",
            },
        ),
    ]
}

/// The encoder Kotlin's EventWriter implements, here only to pin the goldens from both sides.
fn encode_events(events: &[ControlEvent<'_>], sequence: u32) -> Vec<u8> {
    let mut out = Vec::new();
    let str = |out: &mut Vec<u8>, text: &str| {
        out.extend_from_slice(&(text.len() as u32).to_le_bytes());
        out.extend_from_slice(text.as_bytes());
    };
    out.extend_from_slice(&EVENT_MAGIC.to_le_bytes());
    out.extend_from_slice(&PROTOCOL_VERSION.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(events.len() as u32).to_le_bytes());
    out.extend_from_slice(&sequence.to_le_bytes());
    for event in events {
        let kind = match event.payload {
            Payload::Bool(_) => EventKind::Bool,
            Payload::Int(_) => EventKind::Int,
            Payload::Number(_) => EventKind::Number,
            Payload::Text(_) => EventKind::Text,
            Payload::Tap => EventKind::Tap,
            Payload::MenuPick(_) => EventKind::MenuPick,
            Payload::MenuClose => EventKind::MenuClose,
            Payload::TextEdit { .. } => EventKind::TextEdit,
            Payload::Submit(_) => EventKind::Submit,
            Payload::Cancel => EventKind::Cancel,
            Payload::Focus(_) => EventKind::Focus,
            Payload::Command(_) => EventKind::Command,
            Payload::Size { .. } => EventKind::Size,
            Payload::Color(_) => EventKind::Color,
            Payload::A11yAction { .. } => EventKind::A11yAction,
        };
        out.push(kind as u8);
        out.extend_from_slice(&event.node.to_le_bytes());
        out.extend_from_slice(&event.instance.to_le_bytes());
        out.extend_from_slice(&event.channel.to_le_bytes());
        match event.payload {
            Payload::Bool(on) | Payload::Focus(on) => out.push(u8::from(on)),
            Payload::Int(value) => out.extend_from_slice(&value.to_le_bytes()),
            Payload::Number(value) => out.extend_from_slice(&value.to_le_bytes()),
            Payload::Text(text) | Payload::Submit(text) | Payload::Command(text) => {
                str(&mut out, text)
            }
            Payload::Tap | Payload::MenuClose | Payload::Cancel => {}
            Payload::MenuPick(index) => out.extend_from_slice(&index.to_le_bytes()),
            Payload::TextEdit {
                generation,
                selection,
                text,
            } => {
                out.extend_from_slice(&generation.to_le_bytes());
                out.extend_from_slice(&selection.0.to_le_bytes());
                out.extend_from_slice(&selection.1.to_le_bytes());
                str(&mut out, text);
            }
            Payload::Size { width, height } => {
                out.extend_from_slice(&width.to_le_bytes());
                out.extend_from_slice(&height.to_le_bytes());
            }
            Payload::Color(argb) => out.extend_from_slice(&argb.to_le_bytes()),
            Payload::A11yAction {
                target,
                action,
                argument,
            } => {
                out.extend_from_slice(&target.to_le_bytes());
                out.extend_from_slice(&action.to_le_bytes());
                str(&mut out, argument);
            }
        }
    }
    out
}

fn expected_unicode() -> Vec<ControlEvent<'static>> {
    vec![
        ControlEvent {
            node: 20,
            instance: 1,
            channel: 0,
            payload: Payload::Text("日本語 👩‍👩‍👧 e\u{301}"),
        },
        // Kotlin wrote an unpaired surrogate; UTF-8 has none, so it arrives as U+FFFD.
        ControlEvent {
            node: 20,
            instance: 1,
            channel: 0,
            payload: Payload::Text("a\u{fffd}b"),
        },
        ControlEvent {
            node: 20,
            instance: 1,
            channel: 0,
            payload: Payload::Text(""),
        },
    ]
}

#[test]
fn kotlin_all_kinds_golden_decodes_to_every_event() {
    let bytes = read_golden("events-all-kinds.bin");
    let events: Vec<_> = decode_events(&bytes).unwrap().collect();
    assert_eq!(events, expected_all_kinds());
}

#[test]
fn kotlin_all_kinds_golden_is_byte_identical_to_the_reference_encoding() {
    assert_eq!(
        read_golden("events-all-kinds.bin"),
        encode_events(&expected_all_kinds(), 1)
    );
}

#[test]
fn kotlin_unicode_golden_decodes_text_intact() {
    let bytes = read_golden("events-unicode.bin");
    let events: Vec<_> = decode_events(&bytes).unwrap().collect();
    assert_eq!(events, expected_unicode());
}

#[test]
fn empty_event_buffer_yields_nothing() {
    let bytes = encode_events(&[], 9);
    let events = decode_events(&bytes).unwrap();
    assert_eq!((events.sequence(), events.count()), (9, 0));
}

#[test]
fn stale_events_for_removed_or_rebuilt_nodes_are_dropped() {
    let bytes = encode_events(&expected_all_kinds(), 1);
    // Node 5 rebuilt (instance 2 now), node 6 removed, the rest live at the instance they sent.
    let live = |node: u64| match node {
        5 => Some(2),
        6 => None,
        7 => Some(3),
        8 => Some(4),
        9 => Some(5),
        10 => Some(6),
        11 => Some(7),
        12 => Some(8),
        _ => None,
    };
    let nodes: Vec<u64> = decode_events(&bytes)
        .unwrap()
        .live(live)
        .map(|event| event.node)
        .collect();
    assert_eq!(nodes, [7, 8, 9, 9, 10, 10, 10, 10, 10, 11, 12, 0]);
}

#[test]
fn payload_values_match_the_native_value_kinds() {
    assert_eq!(
        [
            Payload::Bool(true).value(),
            Payload::MenuPick(2).value(),
            Payload::Number(1.5).value(),
            Payload::Submit("go").value(),
            Payload::Tap.value(),
        ],
        [
            NativeValue::Bool(true),
            NativeValue::Int(2),
            NativeValue::Number(1.5),
            NativeValue::Text("go".into()),
            NativeValue::None,
        ]
    );
}

fn reason(bytes: &[u8]) -> &'static str {
    match decode_events(bytes) {
        Ok(_) => "accepted",
        Err(error) => error.reason,
    }
}

#[test]
fn events_with_wrong_magic_are_refused() {
    let mut bytes = encode_events(&expected_all_kinds(), 1);
    bytes[0] = b'X';
    assert_eq!(reason(&bytes), "bad magic");
}

#[test]
fn events_from_another_protocol_version_are_refused() {
    let mut bytes = encode_events(&expected_all_kinds(), 1);
    bytes[4..6].copy_from_slice(&(PROTOCOL_VERSION + 1).to_le_bytes());
    assert_eq!(reason(&bytes), "unsupported version");
}

#[test]
fn events_with_trailing_bytes_are_refused() {
    let mut bytes = encode_events(&expected_all_kinds(), 1);
    bytes.push(0);
    assert_eq!(reason(&bytes), "trailing bytes");
}

#[test]
fn events_with_invalid_utf8_are_refused() {
    let mut bytes = encode_events(&expected_unicode()[..1], 1);
    let last = bytes.len() - 1;
    bytes[last] = 0xff;
    assert_eq!(reason(&bytes), "string is not UTF-8");
}

#[test]
fn events_with_a_bool_other_than_0_or_1_are_refused() {
    let mut bytes = encode_events(&expected_all_kinds()[..1], 1);
    let last = bytes.len() - 1;
    bytes[last] = 2;
    assert_eq!(reason(&bytes), "bool is not 0 or 1");
}

#[test]
fn events_with_a_string_longer_than_the_buffer_are_refused() {
    let mut bytes = encode_events(&expected_unicode()[2..], 1);
    let len_at = bytes.len() - 4;
    bytes[len_at..].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(reason(&bytes), "string runs past the end");
}

/// xorshift, so the fuzz cases are the same on every run.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

#[test]
fn mangled_event_buffers_never_panic() {
    let original = encode_events(&expected_all_kinds(), 1);
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    for _ in 0..20_000 {
        let mut bytes = original.clone();
        if rng.below(2) == 0 {
            bytes.truncate(rng.below(original.len()));
        } else {
            for _ in 0..=rng.below(4) {
                let at = rng.below(bytes.len());
                bytes[at] ^= 1 << rng.below(8);
            }
        }
        if let Ok(events) = decode_events(&bytes) {
            let expected = events.size_hint().0;
            assert_eq!(events.count(), expected);
        }
    }
}

#[test]
fn every_truncation_of_an_event_buffer_is_refused() {
    let original = encode_events(&expected_all_kinds(), 1);
    assert!((0..original.len()).all(|len| decode_events(&original[..len]).is_err()));
}

#[test]
fn a_held_batch_keeps_each_nodes_latest_geometry_once() {
    let mut batch = BatchWriter::new(1);
    batch.begin(1);
    batch.node(1, 1, Kind::Button, Layer::Above, None);
    for y in 0..5 {
        batch.frame(1, rect(0., y as f32, 10., 10.));
        batch.hidden(1, y % 2 == 0);
        batch.alpha(1, y as f32 / 10.);
    }
    let mut expected = BatchWriter::new(1);
    expected.begin(1);
    expected.node(1, 1, Kind::Button, Layer::Above, None);
    expected.frame(1, rect(0., 4., 10., 10.));
    expected.hidden(1, true);
    expected.alpha(1, 0.4);
    assert_eq!(batch.finish().unwrap(), expected.finish().unwrap());
}

#[test]
fn a_node_announced_again_takes_the_values_written_after_it() {
    let mut batch = BatchWriter::new(1);
    batch.begin(1);
    batch.frame(1, rect(0., 0., 10., 10.));
    batch.node(1, 1, Kind::Button, Layer::Above, None);
    batch.frame(1, rect(0., 5., 10., 10.));
    assert_eq!(u32_at(batch.finish().unwrap(), 12), 3);

    batch.begin(2);
    batch.frame(1, rect(0., 7., 10., 10.));
    assert_eq!(
        u32_at(batch.finish().unwrap(), 12),
        1,
        "a new batch starts over"
    );
}
