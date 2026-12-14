// Positive arm: every public path this crate promises must resolve. Must COMPILE.
#![allow(unused_imports)]

use pelage::{
    ControlSize, Layer, NativeDispatch, NativeHandler, NativeHost, NativeRead, NativeValue, Target,
    ValueKind, element_key, fitting_size, fitting_size_keyed, wire,
};

use pelage::{
    NativeOpacity, NativeRoot, focus_gpui, native_opacity, native_root, window_options,
};

use pelage::{
    MenuCommand, MenuSection, add_menu, extend_menu, install_menus, on_menu_state,
    replace_about_row,
};

use pelage::{
    ButtonBezel, CheckState, LabelAlign, MenuEntry, MenuOrigin, MenuView, native_button,
    native_checkbox, native_color_well, native_context_menu, native_date_picker, native_label,
    native_level, native_path_control, native_popup, native_progress, native_radio, native_rule,
    native_scroll_bars, native_search_field, native_secure_field, native_segmented, native_slider,
    native_spinner, native_stepper, native_switch, native_text_field,
};

use pelage::{
    NativeLink, NativeTabs, NativeTextView, native_link, native_tabs, native_text_view,
};

use pelage::{
    Blending, Material, RawMaterial, ScrollEdgeEffect, glass, glass_container, material,
    scroll_edge_effect,
};

use pelage::sidebar::SidebarRowSize;
use pelage::{
    NativeSidebar, PaneAlign, SidebarExpand, SidebarIcon, SidebarItem, SidebarMetrics,
    SidebarOptions, sidebar_group, sidebar_item, system_template,
};

use pelage::{
    Cursor, ToolbarItem, ToolbarStyle, WindowLevel, chrome_host, cursor_region, native_callout,
    native_rect, native_screen_rect, native_tooltip, native_window_rect, set_corner_radius,
    set_toolbar, window_flags,
};

use pelage::surfaces::SurfaceEdge;
use pelage::{
    NativePopover, NativeSheet, PopoverBehavior, PopoverOptions, ShareItem, SurfaceAnchor,
    native_anchor, present_appkit_sheet, present_popover, present_share_picker,
};

use pelage::tokens::{
    Appearance, FileType, Symbol, SymbolColor, SystemColor, WINDOW_BACKGROUND, accent,
    draw_file_icon, file_icon, srgb, system_color, system_font, window_background,
};

use pelage::{
    Alert, AlertRole, AlertStyle, FormRow, FormSection, NativeForm, Toast, ToastPriority,
    dismiss_toast, form_button_row, form_row, form_section, native_form, present_alert,
    show_toast,
};

use pelage::{
    BarItem, Detent, NativeNavigation, NativePage, NativePages, PageRef, Sheet, SheetError,
    SwipeAction, Tab, TabAccessory, bar_button, bar_group, bar_menu, dismiss_sheet, native_page,
    native_pages, present_sheet, sheet, swipe_action, tab, tab_accessory,
};

use pelage::{
    BannerSeverity, NativeBanner, NativeSplitButton, NativeStatusPage, native_banner,
    native_split_button, native_status_page,
};

fn main() {
    let _ = MenuCommand::checked::<CheckState>;
    let _ = MenuEntry::file_icon;
    let _ = pelage::NativeSegmented::segment_enabled;
    let _ = ToolbarItem::selectable;
    let _ = ToolbarStyle::Preference;
    let _ = NativeSidebar::take_sidebar_resize;
    let _ = |c: pelage::NativeButton| c.accessible_label("Name");
    let _ = |c: pelage::NativeCheckbox| c.accessible_label("Name");
    let _ = |c: pelage::NativeColorWell| c.accessible_label("Name");
    let _ = |c: pelage::NativeDatePicker| c.accessible_label("Name");
    let _ = |c: pelage::NativePopup| c.accessible_label("Name");
    let _ = |c: pelage::NativeRadio| c.accessible_label("Name");
    let _ = |c: pelage::NativeSegmented| c.accessible_label("Name");
    let _ = |c: pelage::NativeSlider| c.accessible_label("Name");
    let _ = |c: pelage::NativeStepper| c.accessible_label("Name");
    let _ = |c: pelage::NativeSwitch| c.accessible_label("Name");
    let _ = |c: pelage::NativeTextField| c.accessible_label("Name");
    let _ = |c: NativeSplitButton| c.accessible_label("Name");
    let _ = |c: NativeBanner| c.severity(BannerSeverity::Warning).revealed(false);
    let _ = |c: NativeStatusPage| c.compact(true);
    let _ = pelage::NativeStepper::SHOWS_VALUE;
}
