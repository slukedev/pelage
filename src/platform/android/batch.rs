//! The bytes the Android realizer and its Kotlin library exchange: the frame batch Rust writes once
//! per Choreographer frame (ADR-003, 5.3) and the event buffer Kotlin writes back (5.4).
//!
//! Pure Rust with no JNI types, so its tests run on any host. Kotlin's `bridge/Batch.kt` decodes the
//! batch and `bridge/EventWriter.kt` writes the events; golden files under
//! `android/pelage/src/test/resources/batch-golden/` are checked by both test suites, and the
//! constant tables in `Batch.kt` are generated from this file (see [`kotlin_tables`]). Regenerate
//! goldens and tables with `NG_WRITE_GOLDEN=1 cargo test --lib android::batch` (Rust side) and
//! `NG_WRITE_GOLDEN=1` on the Kotlin unit tests (event goldens).
//!
//! # Conventions
//!
//! Every integer and float is little endian. `str` is `u32` byte length then UTF-8 (strictly
//! valid; Kotlin rejects anything else). Every count is `u32`. `rect` is four `f32` in dp,
//! `x y w h`, finite, `w` and `h` not negative; a frame is relative to the node's parent. `id` is a
//! `u64` node id, never 0; where an id is optional 0 means "none" (the layer root for a parent, the
//! terminus for focus). Bools are one byte, 0 or 1.
//!
//! # Frame batch, Rust to Kotlin
//!
//! Header, 24 bytes:
//!
//! | offset | field | |
//! |---|---|---|
//! | 0 | `u32` magic | `"NGB1"` |
//! | 4 | `u16` version | [`PROTOCOL_VERSION`]; Kotlin rejects any other |
//! | 6 | `u16` flags | bit 0 geometry changed, bit 1 restacked, bit 2 a11y mirror; others 0 |
//! | 8 | `u32` window id | |
//! | 12 | `u32` op count | exactly this many ops follow, and nothing after them |
//! | 16 | `u64` frame sequence | |
//!
//! Ops, a `u8` opcode then its fields:
//!
//! | code | op | fields |
//! |---|---|---|
//! | 0x01 | `NODE` | `id`, `u32` instance, `u16` [`Kind`], `u8` layer (0 above, 1 below), `id?` parent |
//! | 0x02 | `REMOVE` | `id` |
//! | 0x03 | `FRAME` | `id`, `rect` |
//! | 0x04 | `HIDDEN` | `id`, `bool` |
//! | 0x05 | `ALPHA` | `id`, `f32` in 0..=1 |
//! | 0x06 | `PROPS` | `id`, `u32` n, n x (`u16` [`Prop`], `u8` [`PropType`], value) |
//! | 0x07 | `Z` | `u32` n, n x (`id`, finite `f32` z) |
//! | 0x08 | `FOCUS_NEXT` | `id` from, `id?` to |
//! | 0x09 | `SCROLL` | `u32` n, n x (`rect`, `u8` axes: bit 0 horizontal, bit 1 vertical, not 0) |
//! | 0x0A | `A11Y` | `u32` n, n x mirror entry |
//! | 0x0B | `PRESENT` | `u8` mode (0 direct, 1 merge on draw), `i64` transaction token |
//! | 0x0C | `PARENT` | `id`, `id?` parent |
//!
//! Prop values by [`PropType`]: 0 `bool`; 1 `i32`; 2 `i64`; 3 `f32`; 4 `f64`; 5 `str`;
//! 6 string list (`u32` n, n x `str`); 7 ARGB `u32`; 8 menu (`u32` n, n x menu entry);
//! 9 null, no value, resets the prop to its default; 10 `f64` range (start, end);
//! 11 `i32` range (start, end); 12 bool list (`u32` n, n x `bool`). A prop is sent with the type
//! [`Prop::ty`] names, or null.
//!
//! Menu entry: `u8` tag. 0 item: `u8` flags (bit 0 enabled, bit 1 option alternate, bit 2 has
//! dot), `u8` check (0 off, 1 on, 2 mixed), `str` title, `str` symbol (empty for none), `u32` dot
//! ARGB only when bit 2 is set, `str` file icon tag, `str` key equivalent, `u8` modifiers
//! ([`KeyModifier`] bits), `u32` n submenu entries, then those entries. 1 separator. 2 view row
//! (not shown on Android, keeps the depth-first indices menu picks report). Nesting is at most
//! [`MAX_MENU_DEPTH`] levels; deeper submenus are written empty.
//!
//! A11y mirror entry: `u8` tag. 0 GPUI node: `u64` AccessKit id, `rect` in window dp, `u16`
//! [`A11yRole`], `u32` [`A11yState`] bits, `u32` [`A11yAction`] bits, `str` name, `str` value.
//! 1 hosted control: `id`, placed at this point of the reading order.
//!
//! # Events, Kotlin to Rust
//!
//! Header, 16 bytes: `u32` magic `"NGE1"`, `u16` version, `u16` flags (0), `u32` event count,
//! `u32` sequence. Then each event: `u8` [`EventKind`], `u64` node (0 for window level), `u32`
//! instance (the `NODE` instance it was produced under), `u16` channel (0 is the control's
//! primary value), then the payload:
//!
//! | code | kind | payload |
//! |---|---|---|
//! | 0x01 | `BOOL` | `bool` |
//! | 0x02 | `INT` | `i64` |
//! | 0x03 | `NUMBER` | `f64` |
//! | 0x04 | `TEXT` | `str` |
//! | 0x05 | `TAP` | |
//! | 0x06 | `MENU_PICK` | `u32` depth-first row index |
//! | 0x07 | `MENU_CLOSE` | |
//! | 0x08 | `TEXT_EDIT` | `u64` generation, `i32` selection start, `i32` selection end (UTF-16), `str` text |
//! | 0x09 | `SUBMIT` | `str` text |
//! | 0x0A | `CANCEL` | |
//! | 0x0B | `FOCUS` | `bool` gained |
//! | 0x0C | `COMMAND` | `str` command name, e.g. `moveUp:` |
//! | 0x0D | `SIZE` | `f32` width, `f32` height, dp |
//! | 0x0E | `COLOR` | ARGB `u32` |
//! | 0x0F | `A11Y_ACTION` | `u64` AccessKit id, `u32` [`A11yAction`] bit, `str` argument |
//!
//! An event whose node is gone, or whose instance differs from the live node's, is stale and
//! dropped ([`Events::live`]).

#![allow(
    dead_code,
    reason = "the realizer adopts the protocol a control at a time"
)]

use std::collections::HashMap;
use std::fmt;

use gpui::{Bounds, Hsla, Modifiers, Pixels, Rgba};

use crate::core::menu::MenuEntry;
use crate::core::value::{CheckState, Layer, NativeValue};

#[cfg(test)]
mod tests;

/// 2 added the text view, tabs and link kinds and the `Lines` prop; 3 the banner, status page
/// and split button kinds and the `ActionTitle`, `Severity` and `Compact` props.
pub(crate) const PROTOCOL_VERSION: u16 = 4;
pub(crate) const BATCH_MAGIC: u32 = u32::from_le_bytes(*b"NGB1");
pub(crate) const EVENT_MAGIC: u32 = u32::from_le_bytes(*b"NGE1");
pub(crate) const BATCH_HEADER_LEN: usize = 24;
pub(crate) const EVENT_HEADER_LEN: usize = 16;
pub(crate) const MAX_MENU_DEPTH: usize = 16;

/// Declares a wire enum with its value table, so [`kotlin_tables`] can mirror it.
macro_rules! wire_enum {
    ($(#[$meta:meta])* $name:ident: $repr:ty { $($(#[$vmeta:meta])* $variant:ident = $value:literal,)+ }) => {
        $(#[$meta])*
        #[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
        #[repr($repr)]
        pub(crate) enum $name {
            $($(#[$vmeta])* $variant = $value,)+
        }

        impl $name {
            pub(crate) const ALL: &[Self] = &[$(Self::$variant,)+];

            pub(crate) fn from_wire(value: $repr) -> Option<Self> {
                match value {
                    $($value => Some(Self::$variant),)+
                    _ => None,
                }
            }

            fn rust_name(self) -> &'static str {
                match self {
                    $(Self::$variant => stringify!($variant),)+
                }
            }
        }
    };
}

wire_enum! {
    Op: u8 {
        Node = 0x01,
        Remove = 0x02,
        Frame = 0x03,
        Hidden = 0x04,
        Alpha = 0x05,
        Props = 0x06,
        Z = 0x07,
        FocusNext = 0x08,
        Scroll = 0x09,
        A11y = 0x0A,
        Present = 0x0B,
        Parent = 0x0C,
    }
}

wire_enum! {
    /// Header flag bits.
    Flag: u16 {
        Geometry = 1,
        Restacked = 2,
        A11y = 4,
    }
}

wire_enum! {
    PropType: u8 {
        Bool = 0,
        I32 = 1,
        I64 = 2,
        F32 = 3,
        F64 = 4,
        Str = 5,
        StrList = 6,
        Argb = 7,
        Menu = 8,
        Null = 9,
        F64Range = 10,
        I32Range = 11,
        BoolList = 12,
    }
}

wire_enum! {
    /// What a node is: the composable Kotlin puts in its place.
    Kind: u16 {
        /// Clips its children to its frame; the host's per-control clip.
        Clip = 1,
        Button = 2,
        Checkbox = 3,
        Radio = 4,
        Switch = 5,
        Segmented = 6,
        Slider = 7,
        Stepper = 8,
        Progress = 9,
        Spinner = 10,
        Level = 11,
        TextField = 12,
        SecureField = 13,
        SearchField = 14,
        ComboBox = 15,
        Popup = 16,
        ContextMenu = 17,
        ColorWell = 18,
        DatePicker = 19,
        PathControl = 20,
        Label = 21,
        Symbol = 22,
        Raster = 23,
        Rule = 24,
        Form = 25,
        FormSection = 26,
        FormRow = 27,
        /// Space reserved in a native list for a GPUI-drawn element, drawn by a follow frame.
        Slot = 28,
        /// A Material `AlertDialog` in its own window; its frame is unused.
        Alert = 29,
        /// A Material `Snackbar`, entering and leaving with the motion scheme.
        Snackbar = 30,
        /// A flexible top app bar that collapses as content scrolls under it.
        TopAppBar = 31,
        /// A multi-line outlined text field that scrolls past its `Lines`.
        TextView = 32,
        /// Material's primary tab row.
        Tabs = 33,
        /// A text button in the link colour, with the link role.
        Link = 34,
        /// A tonal strip about the whole view, with at most one button; Rust sizes its frame as it
        /// slides open, and Kotlin draws it against the frame's bottom edge.
        Banner = 35,
        /// An empty state filling its frame: a symbol, a title, a description and one action.
        StatusPage = 36,
        /// Material 3 Expressive's split button: a leading action and a trailing menu button.
        SplitButton = 37,
        /// The window's sidebar as a Material list-detail; Kotlin draws it beside or under the page.
        Navigation = 40,
        /// The app's menu commands, as hardware keyboard shortcuts and Meta+/'s list.
        KeyCommands = 41,
        /// Where accessibility comes and goes and the mirror's actions arrive; draws nothing.
        A11yMirror = 42,
        /// File pickers and the colour sheet the app asked for; Kotlin opens each request once.
        Dialogs = 43,
        /// The window's sections as a navigation bar under 600 dp and a navigation rail from there.
        TabBar = 44,
        /// The page's top app bar actions, floating action button or FAB menu, floating toolbar
        /// and search; Kotlin draws each in its place around the page.
        PageChrome = 45,
        /// A modal bottom sheet's scrim, with a hole where GPUI draws the sheet, and its back
        /// gesture.
        Sheet = 46,
    }
}

wire_enum! {
    /// Control props. Each has one wire type ([`Prop::ty`]); null resets it to the default.
    Prop: u16 {
        Enabled = 1,
        AccessibilityLabel = 2,
        /// [`ControlSize`](crate::core::value::ControlSize) ordinal, `Mini` = 0.
        ControlSize = 3,
        Title = 4,
        /// A Material Symbols name, already mapped from SF names.
        Symbol = 5,
        TrailingSymbol = 6,
        /// sp.
        FontSize = 7,
        /// 100 to 900.
        FontWeight = 8,
        /// dp; null for the intrinsic width.
        Width = 9,
        FillWidth = 10,
        /// The M3 button the realizer's rules picked.
        ButtonKind = 11,
        /// A toggle button's state; null when the button is not a toggle.
        On = 12,
        IsDefault = 13,
        /// dp side of a square button.
        Square = 14,
        /// 0 off, 1 on, 2 mixed.
        Checked = 15,
        AllowsMixed = 16,
        /// -1 for none.
        SelectedIndex = 17,
        /// Segment labels, pop-up and combo box items.
        Items = 18,
        Symbols = 19,
        SegmentsEnabled = 20,
        TrackingMode = 21,
        /// Per segment, for `SelectAny`.
        SegmentsSelected = 22,
        /// Slider, stepper, progress fraction, level, date in seconds since the epoch.
        Value = 23,
        Range = 24,
        Ticks = 25,
        SnapToTicks = 26,
        Vertical = 27,
        Increment = 28,
        Wraps = 29,
        Autorepeat = 30,
        Indeterminate = 31,
        LevelStyle = 32,
        WarningValue = 33,
        CriticalValue = 34,
        Editable = 35,
        Text = 36,
        /// Kotlin applies `Text` only when this is newer than the edit it last reported.
        TextGeneration = 37,
        /// UTF-16 offsets; setting it also asks for focus.
        Selection = 38,
        Placeholder = 39,
        IsError = 40,
        Borderless = 41,
        /// The command names the app handles, e.g. `moveUp:`; others keep their default.
        Commands = 42,
        Menu = 43,
        PullDown = 44,
        OpensOnClick = 45,
        MenuOrigin = 46,
        Color = 47,
        Tint = 48,
        SupportsAlpha = 49,
        Style = 50,
        DateElements = 51,
        Titles = 52,
        Emphasized = 53,
        Align = 54,
        Tabular = 55,
        Truncates = 56,
        Untinted = 57,
        /// A decoded bitmap registered through the bridge.
        ImageHandle = 58,
        CornerRadius = 59,
        Subtitle = 60,
        Destructive = 61,
        Description = 62,
        RowStyle = 63,
        Expanded = 64,
        Activatable = 65,
        /// Per button, in display order: `default`, `cancel`, `destructive` or `normal`.
        ButtonRoles = 66,
        /// The display index Back and a tap outside choose; -1 when only Back dismisses.
        CancelIndex = 67,
        /// The node is on its way out: play the exit motion, then wait to be removed.
        Leaving = 68,
        /// Visible lines of a text view, 1 to 40.
        Lines = 69,
        /// The label of a banner's or status page's one button; null for none.
        ActionTitle = 70,
        /// 0 informational, 1 success, 2 warning, 3 error.
        Severity = 71,
        /// The smaller variant, for a pane narrower than the window.
        Compact = 72,
        /// Bumped each time the app asks a menu to open; Kotlin opens it once per new value.
        OpenSerial = 90,
        /// Where a menu opens, x (start) and y (end) in dp from the node's origin.
        Anchor = 91,
        /// Top app bar actions, five fields each: id, title, symbol, enabled and overflow (`1` or
        /// `0`).
        Actions = 92,
        /// Floating toolbar actions, as [`Prop::Actions`].
        Toolbar = 93,
        /// Search results, five fields each: id, title, detail, symbol, group.
        Results = 94,
        /// Recent searches, shown while the query is empty.
        Suggestions = 95,
        /// The floating action button shows; it hides while content scrolls down.
        Shown = 96,
        /// A sheet's start and end edges in dp, where the scrim leaves its hole.
        Cutout = 97,
        /// A sheet's top edge in dp.
        CutoutTop = 98,
        /// A form row's swipe actions, four fields each: side (`leading` or `trailing`), title,
        /// symbol, and tone (`destructive`, an ARGB colour in decimal, or empty).
        Swipes = 99,
    }
}

impl Prop {
    pub(crate) fn ty(self) -> PropType {
        use Prop::*;
        match self {
            Enabled | FillWidth | On | IsDefault | AllowsMixed | SnapToTicks | Vertical | Wraps
            | Autorepeat | Indeterminate | Editable | IsError | Borderless | PullDown
            | OpensOnClick | SupportsAlpha | Emphasized | Tabular | Truncates | Untinted
            | Destructive | Expanded | Activatable | Leaving | Compact | Shown => PropType::Bool,
            ControlSize | FontWeight | ButtonKind | Checked | SelectedIndex | TrackingMode
            | Ticks | LevelStyle | MenuOrigin | Style | DateElements | Align | RowStyle
            | CancelIndex | Lines | Severity => PropType::I32,
            TextGeneration | ImageHandle | OpenSerial => PropType::I64,
            FontSize | Width | Square | CornerRadius => PropType::F32,
            Value | Increment | WarningValue | CriticalValue | CutoutTop => PropType::F64,
            AccessibilityLabel | Title | Symbol | TrailingSymbol | Text | Placeholder
            | Subtitle | Description | ActionTitle => PropType::Str,
            Items | Symbols | Commands | Titles | ButtonRoles | Actions | Toolbar | Results
            | Suggestions | Swipes => PropType::StrList,
            Color | Tint => PropType::Argb,
            Menu => PropType::Menu,
            Range | Anchor | Cutout => PropType::F64Range,
            Selection => PropType::I32Range,
            SegmentsEnabled | SegmentsSelected => PropType::BoolList,
        }
    }
}

wire_enum! {
    PresentMode: u8 {
        Direct = 0,
        MergeOnDraw = 1,
    }
}

wire_enum! {
    ScrollAxis: u8 {
        Horizontal = 1,
        Vertical = 2,
    }
}

wire_enum! {
    MenuTag: u8 {
        Item = 0,
        Separator = 1,
        View = 2,
    }
}

wire_enum! {
    MenuFlag: u8 {
        Enabled = 1,
        Alternate = 2,
        Dot = 4,
    }
}

wire_enum! {
    KeyModifier: u8 {
        Control = 1,
        Alt = 2,
        Shift = 4,
        /// Cmd on a Mac; Ctrl stands for it on Android.
        Platform = 8,
        Function = 16,
    }
}

wire_enum! {
    A11yTag: u8 {
        Node = 0,
        Control = 1,
    }
}

wire_enum! {
    A11yRole: u16 {
        Unknown = 0,
        Button = 1,
        Checkbox = 2,
        Switch = 3,
        RadioButton = 4,
        Slider = 5,
        TextField = 6,
        Image = 7,
        Heading = 8,
        Link = 9,
        Tab = 10,
        ListItem = 11,
        ProgressBar = 12,
        ComboBox = 13,
        Text = 14,
        ScrollView = 15,
        Group = 16,
    }
}

wire_enum! {
    A11yState: u32 {
        Checked = 1,
        Mixed = 2,
        Selected = 4,
        Disabled = 8,
        Focused = 16,
        Expanded = 32,
        Collapsed = 64,
    }
}

wire_enum! {
    A11yAction: u32 {
        Click = 1,
        LongClick = 2,
        Focus = 4,
        ScrollForward = 8,
        ScrollBackward = 16,
        SetText = 32,
        Increment = 64,
        Decrement = 128,
        Expand = 256,
        Collapse = 512,
    }
}

wire_enum! {
    EventKind: u8 {
        Bool = 0x01,
        Int = 0x02,
        Number = 0x03,
        Text = 0x04,
        Tap = 0x05,
        MenuPick = 0x06,
        MenuClose = 0x07,
        TextEdit = 0x08,
        Submit = 0x09,
        Cancel = 0x0A,
        Focus = 0x0B,
        Command = 0x0C,
        Size = 0x0D,
        Color = 0x0E,
        A11yAction = 0x0F,
    }
}

/// A `rect` as the wire writes it.
fn rect_bytes(rect: Bounds<Pixels>) -> [u8; 16] {
    let values = [
        finite(f32::from(rect.origin.x)),
        finite(f32::from(rect.origin.y)),
        finite(f32::from(rect.size.width)).max(0.),
        finite(f32::from(rect.size.height)).max(0.),
    ];
    let mut bytes = [0; 16];
    bytes.copy_from_slice(values.map(f32::to_le_bytes).as_flattened());
    bytes
}

/// Packs bits from flag variants.
pub(crate) fn bits<T: Into<u32>>(flags: impl IntoIterator<Item = T>) -> u32 {
    flags.into_iter().fold(0, |all, flag| all | flag.into())
}

impl From<A11yState> for u32 {
    fn from(state: A11yState) -> u32 {
        state as u32
    }
}

impl From<A11yAction> for u32 {
    fn from(action: A11yAction) -> u32 {
        action as u32
    }
}

/// `0xAARRGGBB`, Android's `@ColorInt`.
pub(crate) fn argb(color: Hsla) -> u32 {
    let rgba = Rgba::from(color);
    let channel = |value: f32| (value.clamp(0., 1.) * 255.).round() as u32;
    channel(rgba.a) << 24 | channel(rgba.r) << 16 | channel(rgba.g) << 8 | channel(rgba.b)
}

pub(crate) fn hsla_from_argb(argb: u32) -> Hsla {
    let channel = |shift: u32| ((argb >> shift) & 0xff) as f32 / 255.;
    Hsla::from(Rgba {
        r: channel(16),
        g: channel(8),
        b: channel(0),
        a: channel(24),
    })
}

/// A GPUI scroll region Kotlin's touch arbitration steals drags for.
#[derive(Copy, Clone, Debug)]
pub(crate) struct ScrollRegion {
    pub bounds: Bounds<Pixels>,
    pub horizontal: bool,
    pub vertical: bool,
}

/// One window's frame batch, reused frame after frame: after the first few frames it no longer
/// allocates. The realizer exposes [`BatchWriter::finish`]'s bytes as one direct `ByteBuffer` and
/// re-exposes it only when the storage moved ([`BatchWriter::storage`]).
pub(crate) struct BatchWriter {
    buf: Vec<u8>,
    window: u32,
    ops: u32,
    flags: u16,
    /// Where this batch already holds a node's `FRAME`, `HIDDEN` or `ALPHA` value. A batch held
    /// back for several frames (until the render thread draws the first of them) then carries
    /// each node's latest geometry once instead of once per frame.
    latest: HashMap<(u64, Op), usize>,
}

impl BatchWriter {
    pub(crate) fn new(window: u32) -> Self {
        let mut writer = Self {
            buf: Vec::with_capacity(4096),
            window,
            ops: 0,
            flags: 0,
            latest: HashMap::new(),
        };
        writer.begin(0);
        writer
    }

    /// Starts frame `sequence`, dropping whatever the last frame wrote.
    pub(crate) fn begin(&mut self, sequence: u64) {
        self.buf.clear();
        self.ops = 0;
        self.flags = 0;
        self.latest.clear();
        self.put_u32(BATCH_MAGIC);
        self.put_u16(PROTOCOL_VERSION);
        self.put_u16(0);
        self.put_u32(self.window);
        self.put_u32(0);
        self.put_u64(sequence);
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.ops == 0
    }

    /// The finished batch, or `None` when the frame changed nothing and Kotlin has nothing to
    /// apply. Stays valid until the next [`BatchWriter::begin`].
    pub(crate) fn finish(&mut self) -> Option<&[u8]> {
        if self.ops == 0 {
            return None;
        }
        self.buf[6..8].copy_from_slice(&self.flags.to_le_bytes());
        self.buf[12..16].copy_from_slice(&self.ops.to_le_bytes());
        Some(&self.buf)
    }

    /// Where the bytes live and how many fit; when this changes the direct buffer must be
    /// re-created.
    pub(crate) fn storage(&self) -> (*const u8, usize) {
        (self.buf.as_ptr(), self.buf.capacity())
    }

    pub(crate) fn node(
        &mut self,
        id: u64,
        instance: u32,
        kind: Kind,
        layer: Layer,
        parent: Option<u64>,
    ) {
        // A node announced again starts from Kotlin's defaults, so values written before it
        // must not take its later ones.
        self.forget(id);
        self.op(Op::Node, id);
        self.put_u32(instance);
        self.put_u16(kind as u16);
        self.put_u8(match layer {
            Layer::Above => 0,
            Layer::Below => 1,
        });
        self.put_id(parent);
        self.flags |= Flag::Geometry as u16;
    }

    pub(crate) fn remove(&mut self, id: u64) {
        self.forget(id);
        self.op(Op::Remove, id);
        self.flags |= Flag::Geometry as u16;
    }

    /// Moves `id` under `parent`, or to its layer's root.
    pub(crate) fn parent(&mut self, id: u64, parent: Option<u64>) {
        self.op(Op::Parent, id);
        self.put_id(parent);
        self.flags |= Flag::Geometry as u16;
    }

    pub(crate) fn frame(&mut self, id: u64, frame: Bounds<Pixels>) {
        self.latest_value(id, Op::Frame, &rect_bytes(frame));
        self.flags |= Flag::Geometry as u16;
    }

    pub(crate) fn hidden(&mut self, id: u64, hidden: bool) {
        self.latest_value(id, Op::Hidden, &[u8::from(hidden)]);
        self.flags |= Flag::Geometry as u16;
    }

    pub(crate) fn alpha(&mut self, id: u64, alpha: f32) {
        let alpha = if alpha.is_nan() {
            1.
        } else {
            alpha.clamp(0., 1.)
        };
        self.latest_value(id, Op::Alpha, &alpha.to_le_bytes());
    }

    /// Writes `op` for `id`, or overwrites the value an earlier one in this batch holds: only
    /// the last value of these ops matters, and none depends on the ops between.
    fn latest_value(&mut self, id: u64, op: Op, value: &[u8]) {
        if let Some(&at) = self.latest.get(&(id, op)) {
            self.buf[at..at + value.len()].copy_from_slice(value);
            return;
        }
        self.op(op, id);
        self.latest.insert((id, op), self.buf.len());
        self.buf.extend_from_slice(value);
    }

    fn forget(&mut self, id: u64) {
        if self.latest.is_empty() {
            return;
        }
        for op in [Op::Frame, Op::Hidden, Op::Alpha] {
            self.latest.remove(&(id, op));
        }
    }

    /// Props for `id`; written when the returned writer drops, and only if it wrote any.
    pub(crate) fn props(&mut self, id: u64) -> PropsWriter<'_> {
        let start = self.buf.len();
        self.op(Op::Props, id);
        self.put_u32(0);
        PropsWriter {
            batch: self,
            start,
            count: 0,
        }
    }

    /// The z of every node that moved in the stacking order; nothing is written for none.
    pub(crate) fn z(&mut self, entries: impl IntoIterator<Item = (u64, f32)>) {
        let start = self.buf.len();
        self.put_u8(Op::Z as u8);
        let count_at = self.reserve_count();
        let mut count = 0u32;
        for (id, z) in entries {
            self.put_id(Some(id));
            self.put_f32(finite(z));
            count += 1;
        }
        if count == 0 {
            self.buf.truncate(start);
            return;
        }
        self.patch_count(count_at, count);
        self.ops += 1;
        self.flags |= Flag::Restacked as u16;
    }

    /// Focus moves from `from` to `to`, or to the terminus that hands it back to GPUI.
    pub(crate) fn focus_next(&mut self, from: u64, to: Option<u64>) {
        self.op(Op::FocusNext, from);
        self.put_id(to);
    }

    /// Replaces every scroll region; an empty list clears them.
    pub(crate) fn scroll_regions(&mut self, regions: impl IntoIterator<Item = ScrollRegion>) {
        self.put_u8(Op::Scroll as u8);
        let count_at = self.reserve_count();
        let mut count = 0u32;
        for region in regions {
            let axes = flag(region.horizontal, ScrollAxis::Horizontal as u8)
                | flag(region.vertical, ScrollAxis::Vertical as u8);
            if axes == 0 {
                continue;
            }
            self.put_rect(region.bounds);
            self.put_u8(axes);
            count += 1;
        }
        self.patch_count(count_at, count);
        self.ops += 1;
    }

    /// Replaces the accessibility mirror; written when the returned writer drops, empty or not.
    pub(crate) fn a11y(&mut self) -> A11yWriter<'_> {
        self.put_u8(Op::A11y as u8);
        let count_at = self.reserve_count();
        A11yWriter {
            batch: self,
            count_at,
            count: 0,
        }
    }

    pub(crate) fn present(&mut self, mode: PresentMode, token: i64) {
        self.put_u8(Op::Present as u8);
        self.put_u8(mode as u8);
        self.put_u64(token as u64);
        self.ops += 1;
    }

    fn op(&mut self, op: Op, id: u64) {
        debug_assert_ne!(id, 0, "node id 0 is reserved");
        self.put_u8(op as u8);
        self.put_u64(id);
        if op != Op::Props {
            self.ops += 1;
        }
    }

    fn reserve_count(&mut self) -> usize {
        let at = self.buf.len();
        self.put_u32(0);
        at
    }

    fn patch_count(&mut self, at: usize, count: u32) {
        self.buf[at..at + 4].copy_from_slice(&count.to_le_bytes());
    }

    fn put_u8(&mut self, value: u8) {
        self.buf.push(value);
    }

    fn put_bool(&mut self, value: bool) {
        self.buf.push(u8::from(value));
    }

    fn put_u16(&mut self, value: u16) {
        self.buf.extend_from_slice(&value.to_le_bytes());
    }

    fn put_u32(&mut self, value: u32) {
        self.buf.extend_from_slice(&value.to_le_bytes());
    }

    fn put_u64(&mut self, value: u64) {
        self.buf.extend_from_slice(&value.to_le_bytes());
    }

    fn put_f32(&mut self, value: f32) {
        self.buf.extend_from_slice(&value.to_le_bytes());
    }

    fn put_f64(&mut self, value: f64) {
        self.buf.extend_from_slice(&value.to_le_bytes());
    }

    fn put_id(&mut self, id: Option<u64>) {
        self.put_u64(id.unwrap_or(0));
    }

    fn put_rect(&mut self, rect: Bounds<Pixels>) {
        self.buf.extend_from_slice(&rect_bytes(rect));
    }

    fn put_str(&mut self, text: &str) {
        let text = clip_str(text);
        self.put_u32(text.len() as u32);
        self.buf.extend_from_slice(text.as_bytes());
    }

    fn put_menu(&mut self, entries: &[MenuEntry], depth: usize, symbol: &dyn Fn(&str) -> &str) {
        let count = if depth > MAX_MENU_DEPTH {
            0
        } else {
            entries.len()
        };
        self.put_u32(clip_count(count));
        for entry in &entries[..count] {
            match entry {
                MenuEntry::Item {
                    title,
                    symbol: entry_symbol,
                    dot,
                    file_icon,
                    enabled,
                    checked,
                    key,
                    alternate,
                    submenu,
                } => {
                    self.put_u8(MenuTag::Item as u8);
                    let flags = flag(*enabled, MenuFlag::Enabled as u8)
                        | flag(*alternate, MenuFlag::Alternate as u8)
                        | flag(dot.is_some(), MenuFlag::Dot as u8);
                    self.put_u8(flags);
                    self.put_u8(match checked {
                        CheckState::Off => 0,
                        CheckState::On => 1,
                        CheckState::Mixed => 2,
                    });
                    self.put_str(title);
                    self.put_str(entry_symbol.as_deref().map(symbol).unwrap_or(""));
                    if let Some((r, g, b)) = dot {
                        self.put_u32(
                            0xff00_0000 | u32::from(*r) << 16 | u32::from(*g) << 8 | u32::from(*b),
                        );
                    }
                    self.put_str(file_icon.as_deref().unwrap_or(""));
                    match key {
                        Some((equivalent, modifiers)) => {
                            self.put_str(equivalent);
                            self.put_u8(modifier_bits(modifiers));
                        }
                        None => {
                            self.put_str("");
                            self.put_u8(0);
                        }
                    }
                    self.put_menu(submenu, depth + 1, symbol);
                }
                MenuEntry::Separator => self.put_u8(MenuTag::Separator as u8),
                MenuEntry::View(_) => self.put_u8(MenuTag::View as u8),
            }
        }
    }
}

fn modifier_bits(modifiers: &Modifiers) -> u8 {
    flag(modifiers.control, KeyModifier::Control as u8)
        | flag(modifiers.alt, KeyModifier::Alt as u8)
        | flag(modifiers.shift, KeyModifier::Shift as u8)
        | flag(modifiers.platform, KeyModifier::Platform as u8)
        | flag(modifiers.function, KeyModifier::Function as u8)
}

fn flag(on: bool, bit: u8) -> u8 {
    if on { bit } else { 0 }
}

fn finite(value: f32) -> f32 {
    if value.is_finite() { value } else { 0. }
}

/// Lengths are `u32` on the wire; nothing real comes near, but a longer string is cut at a char
/// boundary rather than corrupting the batch.
fn clip_str(text: &str) -> &str {
    if text.len() <= u32::MAX as usize {
        return text;
    }
    let mut end = u32::MAX as usize;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

fn clip_count(count: usize) -> u32 {
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// One node's changed props, typed by [`Prop::ty`].
pub(crate) struct PropsWriter<'a> {
    batch: &'a mut BatchWriter,
    start: usize,
    count: u32,
}

impl PropsWriter<'_> {
    fn head(&mut self, prop: Prop, ty: PropType) {
        debug_assert!(
            ty == PropType::Null || prop.ty() == ty,
            "{prop:?} is {:?}, written as {ty:?}",
            prop.ty()
        );
        self.batch.put_u16(prop as u16);
        self.batch.put_u8(ty as u8);
        self.count += 1;
    }

    pub(crate) fn bool(&mut self, prop: Prop, value: bool) -> &mut Self {
        self.head(prop, PropType::Bool);
        self.batch.put_bool(value);
        self
    }

    pub(crate) fn i32(&mut self, prop: Prop, value: i32) -> &mut Self {
        self.head(prop, PropType::I32);
        self.batch.put_u32(value as u32);
        self
    }

    pub(crate) fn i64(&mut self, prop: Prop, value: i64) -> &mut Self {
        self.head(prop, PropType::I64);
        self.batch.put_u64(value as u64);
        self
    }

    pub(crate) fn f32(&mut self, prop: Prop, value: f32) -> &mut Self {
        self.head(prop, PropType::F32);
        self.batch.put_f32(value);
        self
    }

    pub(crate) fn f64(&mut self, prop: Prop, value: f64) -> &mut Self {
        self.head(prop, PropType::F64);
        self.batch.put_f64(value);
        self
    }

    pub(crate) fn str(&mut self, prop: Prop, value: &str) -> &mut Self {
        self.head(prop, PropType::Str);
        self.batch.put_str(value);
        self
    }

    pub(crate) fn strs<S: AsRef<str>>(
        &mut self,
        prop: Prop,
        values: impl IntoIterator<Item = S>,
    ) -> &mut Self {
        self.head(prop, PropType::StrList);
        let count_at = self.batch.reserve_count();
        let mut count = 0u32;
        for value in values {
            self.batch.put_str(value.as_ref());
            count += 1;
        }
        self.batch.patch_count(count_at, count);
        self
    }

    pub(crate) fn argb(&mut self, prop: Prop, value: u32) -> &mut Self {
        self.head(prop, PropType::Argb);
        self.batch.put_u32(value);
        self
    }

    pub(crate) fn color(&mut self, prop: Prop, value: Hsla) -> &mut Self {
        self.argb(prop, argb(value))
    }

    /// `symbol` maps an entry's symbol name to the Material Symbols name Kotlin draws.
    pub(crate) fn menu(
        &mut self,
        prop: Prop,
        entries: &[MenuEntry],
        symbol: &dyn Fn(&str) -> &str,
    ) -> &mut Self {
        self.head(prop, PropType::Menu);
        self.batch.put_menu(entries, 1, symbol);
        self
    }

    pub(crate) fn f64_range(&mut self, prop: Prop, start: f64, end: f64) -> &mut Self {
        self.head(prop, PropType::F64Range);
        self.batch.put_f64(start);
        self.batch.put_f64(end);
        self
    }

    pub(crate) fn i32_range(&mut self, prop: Prop, start: i32, end: i32) -> &mut Self {
        self.head(prop, PropType::I32Range);
        self.batch.put_u32(start as u32);
        self.batch.put_u32(end as u32);
        self
    }

    pub(crate) fn bools(
        &mut self,
        prop: Prop,
        values: impl IntoIterator<Item = bool>,
    ) -> &mut Self {
        self.head(prop, PropType::BoolList);
        let count_at = self.batch.reserve_count();
        let mut count = 0u32;
        for value in values {
            self.batch.put_bool(value);
            count += 1;
        }
        self.batch.patch_count(count_at, count);
        self
    }

    /// Back to the composable's default.
    pub(crate) fn null(&mut self, prop: Prop) -> &mut Self {
        self.head(prop, PropType::Null);
        self
    }
}

impl Drop for PropsWriter<'_> {
    fn drop(&mut self) {
        if self.count == 0 {
            self.batch.buf.truncate(self.start);
            return;
        }
        let count_at = self.start + 1 + 8;
        self.batch.patch_count(count_at, self.count);
        self.batch.ops += 1;
    }
}

/// The accessibility mirror in GPUI's reading order, hosted controls interleaved.
pub(crate) struct A11yWriter<'a> {
    batch: &'a mut BatchWriter,
    count_at: usize,
    count: u32,
}

impl A11yWriter<'_> {
    #[expect(
        clippy::too_many_arguments,
        reason = "one wire record, field for field"
    )]
    pub(crate) fn node(
        &mut self,
        id: u64,
        bounds: Bounds<Pixels>,
        role: A11yRole,
        states: u32,
        actions: u32,
        name: &str,
        value: &str,
    ) -> &mut Self {
        self.batch.put_u8(A11yTag::Node as u8);
        self.batch.put_u64(id);
        self.batch.put_rect(bounds);
        self.batch.put_u16(role as u16);
        self.batch.put_u32(states);
        self.batch.put_u32(actions);
        self.batch.put_str(name);
        self.batch.put_str(value);
        self.count += 1;
        self
    }

    pub(crate) fn control(&mut self, id: u64) -> &mut Self {
        self.batch.put_u8(A11yTag::Control as u8);
        self.batch.put_id(Some(id));
        self.count += 1;
        self
    }
}

impl Drop for A11yWriter<'_> {
    fn drop(&mut self) {
        self.batch.patch_count(self.count_at, self.count);
        self.batch.ops += 1;
        self.batch.flags |= Flag::A11y as u16;
    }
}

/// Why an event buffer was refused. Nothing from a refused buffer is delivered.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct EventError {
    pub offset: usize,
    pub reason: &'static str,
}

impl fmt::Display for EventError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "malformed event buffer at byte {}: {}",
            self.offset, self.reason
        )
    }
}

impl std::error::Error for EventError {}

#[derive(Copy, Clone, PartialEq, Debug)]
pub(crate) enum Payload<'a> {
    Bool(bool),
    Int(i64),
    Number(f64),
    Text(&'a str),
    Tap,
    MenuPick(u32),
    MenuClose,
    TextEdit {
        generation: u64,
        selection: (i32, i32),
        text: &'a str,
    },
    Submit(&'a str),
    Cancel,
    Focus(bool),
    Command(&'a str),
    Size {
        width: f32,
        height: f32,
    },
    Color(u32),
    A11yAction {
        target: u64,
        action: u32,
        argument: &'a str,
    },
}

impl Payload<'_> {
    /// The value a [`Read`](crate::core::host::Read) for this event hands its handler.
    pub(crate) fn value(&self) -> NativeValue {
        match *self {
            Payload::Bool(on) | Payload::Focus(on) => NativeValue::Bool(on),
            Payload::Int(value) => NativeValue::Int(value),
            Payload::MenuPick(index) => NativeValue::Int(i64::from(index)),
            Payload::Color(argb) => NativeValue::Int(i64::from(argb)),
            Payload::Number(value) => NativeValue::Number(value),
            Payload::Text(text)
            | Payload::Submit(text)
            | Payload::Command(text)
            | Payload::TextEdit { text, .. } => NativeValue::Text(text.to_owned()),
            Payload::Tap
            | Payload::MenuClose
            | Payload::Cancel
            | Payload::Size { .. }
            | Payload::A11yAction { .. } => NativeValue::None,
        }
    }
}

#[derive(Copy, Clone, PartialEq, Debug)]
pub(crate) struct ControlEvent<'a> {
    /// 0 for window-level events, such as an action on a mirrored GPUI node.
    pub node: u64,
    pub instance: u32,
    pub channel: u16,
    pub payload: Payload<'a>,
}

/// Checks the whole buffer before yielding anything, so a malformed buffer delivers no event.
pub(crate) fn decode_events(bytes: &[u8]) -> Result<Events<'_>, EventError> {
    let mut cursor = Cursor { bytes, at: 0 };
    if cursor.u32()? != EVENT_MAGIC {
        return Err(cursor.error(0, "bad magic"));
    }
    if cursor.u16()? != PROTOCOL_VERSION {
        return Err(cursor.error(4, "unsupported version"));
    }
    if cursor.u16()? != 0 {
        return Err(cursor.error(6, "unknown flags"));
    }
    let count = cursor.u32()?;
    let sequence = cursor.u32()?;
    for _ in 0..count {
        cursor.event()?;
    }
    if cursor.at != bytes.len() {
        return Err(cursor.error(cursor.at, "trailing bytes"));
    }
    Ok(Events {
        cursor: Cursor {
            bytes,
            at: EVENT_HEADER_LEN,
        },
        remaining: count,
        sequence,
    })
}

/// The events of a buffer [`decode_events`] accepted, in order.
#[derive(Clone)]
pub(crate) struct Events<'a> {
    cursor: Cursor<'a>,
    remaining: u32,
    sequence: u32,
}

impl<'a> Events<'a> {
    pub(crate) fn sequence(&self) -> u32 {
        self.sequence
    }

    /// Drops events for nodes that are gone or were rebuilt since: `instance_of` gives the live
    /// node's instance. Window-level events (node 0) always pass.
    pub(crate) fn live(
        self,
        instance_of: impl Fn(u64) -> Option<u32>,
    ) -> impl Iterator<Item = ControlEvent<'a>> {
        self.filter(move |event| event.node == 0 || instance_of(event.node) == Some(event.instance))
    }
}

impl<'a> Iterator for Events<'a> {
    type Item = ControlEvent<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            return None;
        }
        self.remaining -= 1;
        self.cursor.event().ok()
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.remaining as usize, Some(self.remaining as usize))
    }
}

#[derive(Clone)]
struct Cursor<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Cursor<'a> {
    fn error(&self, offset: usize, reason: &'static str) -> EventError {
        EventError { offset, reason }
    }

    fn take<const N: usize>(&mut self) -> Result<[u8; N], EventError> {
        let end = self
            .at
            .checked_add(N)
            .filter(|end| *end <= self.bytes.len())
            .ok_or(self.error(self.at, "truncated"))?;
        let mut out = [0; N];
        out.copy_from_slice(&self.bytes[self.at..end]);
        self.at = end;
        Ok(out)
    }

    fn u8(&mut self) -> Result<u8, EventError> {
        Ok(self.take::<1>()?[0])
    }

    fn bool(&mut self) -> Result<bool, EventError> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(self.error(self.at - 1, "bool is not 0 or 1")),
        }
    }

    fn u16(&mut self) -> Result<u16, EventError> {
        self.take().map(u16::from_le_bytes)
    }

    fn u32(&mut self) -> Result<u32, EventError> {
        self.take().map(u32::from_le_bytes)
    }

    fn i32(&mut self) -> Result<i32, EventError> {
        self.take().map(i32::from_le_bytes)
    }

    fn u64(&mut self) -> Result<u64, EventError> {
        self.take().map(u64::from_le_bytes)
    }

    fn i64(&mut self) -> Result<i64, EventError> {
        self.take().map(i64::from_le_bytes)
    }

    fn f32(&mut self) -> Result<f32, EventError> {
        self.take().map(f32::from_le_bytes)
    }

    fn f64(&mut self) -> Result<f64, EventError> {
        self.take().map(f64::from_le_bytes)
    }

    fn str(&mut self) -> Result<&'a str, EventError> {
        let start = self.at;
        let len = self.u32()? as usize;
        let end = self
            .at
            .checked_add(len)
            .filter(|end| *end <= self.bytes.len())
            .ok_or(self.error(start, "string runs past the end"))?;
        let text = std::str::from_utf8(&self.bytes[self.at..end])
            .map_err(|_| self.error(start, "string is not UTF-8"))?;
        self.at = end;
        Ok(text)
    }

    fn event(&mut self) -> Result<ControlEvent<'a>, EventError> {
        let start = self.at;
        let kind = EventKind::from_wire(self.u8()?).ok_or(self.error(start, "unknown event"))?;
        let node = self.u64()?;
        let instance = self.u32()?;
        let channel = self.u16()?;
        let payload = match kind {
            EventKind::Bool => Payload::Bool(self.bool()?),
            EventKind::Int => Payload::Int(self.i64()?),
            EventKind::Number => Payload::Number(self.f64()?),
            EventKind::Text => Payload::Text(self.str()?),
            EventKind::Tap => Payload::Tap,
            EventKind::MenuPick => Payload::MenuPick(self.u32()?),
            EventKind::MenuClose => Payload::MenuClose,
            EventKind::TextEdit => Payload::TextEdit {
                generation: self.u64()?,
                selection: (self.i32()?, self.i32()?),
                text: self.str()?,
            },
            EventKind::Submit => Payload::Submit(self.str()?),
            EventKind::Cancel => Payload::Cancel,
            EventKind::Focus => Payload::Focus(self.bool()?),
            EventKind::Command => Payload::Command(self.str()?),
            EventKind::Size => Payload::Size {
                width: self.f32()?,
                height: self.f32()?,
            },
            EventKind::Color => Payload::Color(self.u32()?),
            EventKind::A11yAction => Payload::A11yAction {
                target: self.u64()?,
                action: self.u32()?,
                argument: self.str()?,
            },
        };
        Ok(ControlEvent {
            node,
            instance,
            channel,
            payload,
        })
    }
}

/// `CamelCase` to `SCREAMING_SNAKE`, Kotlin's constant style.
fn screaming(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 4);
    let mut previous: Option<char> = None;
    for c in name.chars() {
        if c.is_ascii_uppercase()
            && previous.is_some_and(|p| p.is_ascii_lowercase() || p.is_ascii_digit())
        {
            out.push('_');
        }
        out.push(c.to_ascii_uppercase());
        previous = Some(c);
    }
    out
}

/// The constant tables `Batch.kt` carries between its generated markers.
pub(crate) fn kotlin_tables() -> String {
    use std::fmt::Write;

    fn object<T: Copy>(
        out: &mut String,
        name: &str,
        all: &[T],
        rust_name: fn(T) -> &'static str,
        value: fn(T) -> u64,
    ) {
        let _ = writeln!(out, "object {name} {{");
        for item in all {
            let _ = writeln!(
                out,
                "    const val {} = {}",
                screaming(rust_name(*item)),
                value(*item)
            );
        }
        let _ = writeln!(out);
        let _ = writeln!(out, "    fun isKnown(value: Int): Boolean =");
        let _ = writeln!(out, "        when (value) {{");
        let values = all
            .iter()
            .map(|item| value(*item).to_string())
            .collect::<Vec<_>>()
            .join(", ");
        let _ = writeln!(out, "            {values} -> true");
        let _ = writeln!(out, "            else -> false");
        let _ = writeln!(out, "        }}");
        let _ = writeln!(out, "}}");
        let _ = writeln!(out);
    }

    let mut out = String::new();
    let _ = writeln!(out, "object Wire {{");
    let _ = writeln!(out, "    const val VERSION = {PROTOCOL_VERSION}");
    let _ = writeln!(out, "    const val BATCH_MAGIC = 0x{BATCH_MAGIC:08x}");
    let _ = writeln!(out, "    const val EVENT_MAGIC = 0x{EVENT_MAGIC:08x}");
    let _ = writeln!(out, "    const val BATCH_HEADER_LEN = {BATCH_HEADER_LEN}");
    let _ = writeln!(out, "    const val EVENT_HEADER_LEN = {EVENT_HEADER_LEN}");
    let _ = writeln!(out, "    const val MAX_MENU_DEPTH = {MAX_MENU_DEPTH}");
    let _ = writeln!(out, "}}");
    let _ = writeln!(out);
    object(&mut out, "Op", Op::ALL, Op::rust_name, |v| v as u64);
    object(&mut out, "Flag", Flag::ALL, Flag::rust_name, |v| v as u64);
    object(
        &mut out,
        "PropType",
        PropType::ALL,
        PropType::rust_name,
        |v| v as u64,
    );
    object(&mut out, "Kind", Kind::ALL, Kind::rust_name, |v| v as u64);
    object(&mut out, "Prop", Prop::ALL, Prop::rust_name, |v| v as u64);
    object(
        &mut out,
        "PresentMode",
        PresentMode::ALL,
        PresentMode::rust_name,
        |v| v as u64,
    );
    object(
        &mut out,
        "ScrollAxis",
        ScrollAxis::ALL,
        ScrollAxis::rust_name,
        |v| v as u64,
    );
    object(&mut out, "MenuTag", MenuTag::ALL, MenuTag::rust_name, |v| {
        v as u64
    });
    object(
        &mut out,
        "MenuFlag",
        MenuFlag::ALL,
        MenuFlag::rust_name,
        |v| v as u64,
    );
    object(
        &mut out,
        "KeyModifier",
        KeyModifier::ALL,
        KeyModifier::rust_name,
        |v| v as u64,
    );
    object(&mut out, "A11yTag", A11yTag::ALL, A11yTag::rust_name, |v| {
        v as u64
    });
    object(
        &mut out,
        "A11yRole",
        A11yRole::ALL,
        A11yRole::rust_name,
        |v| v as u64,
    );
    object(
        &mut out,
        "A11yState",
        A11yState::ALL,
        A11yState::rust_name,
        |v| v as u64,
    );
    object(
        &mut out,
        "A11yAction",
        A11yAction::ALL,
        A11yAction::rust_name,
        |v| v as u64,
    );
    object(
        &mut out,
        "EventKind",
        EventKind::ALL,
        EventKind::rust_name,
        |v| v as u64,
    );

    let _ = writeln!(
        out,
        "/** The wire type each [Prop] is sent with, or -1 for an unknown prop. */"
    );
    let _ = writeln!(out, "fun propTypeOf(prop: Int): Int =");
    let _ = writeln!(out, "    when (prop) {{");
    for prop in Prop::ALL {
        let _ = writeln!(
            out,
            "        Prop.{} -> PropType.{}",
            screaming(prop.rust_name()),
            screaming(prop.ty().rust_name())
        );
    }
    let _ = writeln!(out, "        else -> -1");
    let _ = writeln!(out, "    }}");
    out
}
