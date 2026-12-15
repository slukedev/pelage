//! Control builders: the props and setters every platform shares. Each platform realizes them.
//! A setter documented "macOS only" is accepted everywhere and ignored where it has no meaning.

// Read only by realizers; a target without one leaves them unused.
#![cfg_attr(
    not(any(target_os = "macos", target_os = "windows", target_os = "linux")),
    allow(dead_code)
)]

pub(crate) mod alert;
pub(crate) mod banner;
pub(crate) mod button;
pub(crate) mod form;
pub(crate) mod haptics;
pub(crate) mod image;
pub(crate) mod label;
pub(crate) mod link;
pub(crate) mod menu;
pub(crate) mod navigation;
pub(crate) mod page_search;
pub(crate) mod progress;
pub(crate) mod rule;
pub(crate) mod scroll;
pub(crate) mod scroller;
pub(crate) mod sheet;
pub(crate) mod slider;
pub(crate) mod small;
pub(crate) mod split_button;
pub(crate) mod status_page;
pub(crate) mod switch;
pub(crate) mod tabs;
pub(crate) mod text_field;
pub(crate) mod text_view;
pub(crate) mod toast;

use gpui::{Length, Style};

pub use alert::{Alert, AlertRole, AlertStyle, present_alert};
pub use banner::{BannerSeverity, NativeBanner, native_banner};
pub use button::{
    ButtonBezel, CheckState, NativeButton, NativeCheckbox, NativeRadio, NativeSegmented,
    SegmentStyle, TrackingMode, native_button, native_checkbox, native_radio, native_segmented,
};
pub use form::{
    FormRow, FormSection, NativeForm, SwipeAction, form_button_row, form_row, form_section,
    native_form, swipe_action,
};
pub use haptics::{Haptic, haptic, prepare_haptic};
pub use image::{NativeImage, native_image, native_raster, native_symbol};
pub use label::{LabelAlign, NativeLabel, native_label};
pub use link::{NativeLink, native_link};
pub use menu::{
    MenuEntry, MenuOrigin, MenuView, NativeContextMenu, NativeMenuButton, NativePopup,
    native_context_menu, native_menu_button, native_popup, native_titled_menu_button,
};
pub use navigation::{
    BarItem, NativePage, NativePages, PageRef, Tab, TabAccessory, bar_button, bar_group, bar_menu,
    native_page, native_pages, tab, tab_accessory,
};
pub use page_search::{PageSearch, SearchResult, page_search, search_result};
pub use progress::{
    LevelStyle, NativeLevel, NativeProgress, NativeSpinner, native_level, native_progress,
    native_spinner,
};
pub use rule::{NativeRule, native_rule};
pub use scroll::{NativeScroll, native_scroll};
pub use scroller::{NativeScrollBars, native_scroll_bars};
pub use sheet::{
    Detent, Sheet, SheetError, SheetHandle, SheetMetrics, SheetPage, SheetStyle, dialog,
    dismiss_sheet, present_sheet, sheet, sheet_page,
};
pub use slider::{NativeSlider, native_slider};
pub use small::{
    ColorWellStyle, DateElements, DatePickerStyle, NativeColorWell, NativeDatePicker,
    NativePathControl, NativeStepper, PathStyle, native_color_well, native_date_picker,
    native_path_control, native_stepper,
};
pub use split_button::{NativeSplitButton, native_split_button};
pub use status_page::{NativeStatusPage, native_status_page};
pub use switch::{NativeSwitch, native_switch};
pub use tabs::{NativeTabs, native_tabs};
pub use text_field::{
    NativeTextField, native_combo_box, native_search_field, native_secure_field, native_text_field,
};
pub use text_view::{NativeTextView, native_text_view};
pub use toast::{Toast, ToastPriority, dismiss_toast, show_toast};

#[cfg_attr(target_os = "linux", allow(dead_code))]
pub(crate) fn with_width(mut style: Style, width: Option<Length>) -> Style {
    if let Some(width) = width {
        style.size.width = width;
    }
    style
}
