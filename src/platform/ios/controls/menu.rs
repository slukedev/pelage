//! `UIMenu`s from [`MenuEntry`] rows: pop-ups and pull-downs as buttons whose menu is their
//! primary action, and context menus over GPUI content.

use std::any::Any;
use std::ptr::NonNull;
use std::rc::Rc;

use block2::RcBlock;
use gpui::{
    App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, IntoElement, LayoutId,
    Pixels, Style, Window,
};
use objc2::rc::Retained;
use objc2_foundation::{MainThreadMarker, NSArray, NSString};
use objc2_ui_kit::{
    UIAction, UIButton, UIButtonConfiguration, UIButtonConfigurationIndicator, UIColor,
    UIControlContentHorizontalAlignment, UIImage, UIImageRenderingMode, UIMenu, UIMenuElement,
    UIMenuElementAttributes, UIMenuElementState, UIMenuOptions,
};

use crate::controls::menu::*;
use crate::core::a11y;
use crate::core::element::NativeElement;
use crate::core::theme::SystemColor;
use crate::core::value::{CheckState, element_key, hash_of};
use crate::platform::ios::controls::{
    measured, snap_origin, symbol_image, sync_accessible_label, sync_enabled, with_width,
};
use crate::platform::ios::form_layout::Placement;
use crate::platform::ios::host::{Layer, NativeDispatch, NativeHost, Slot, hosted_element};
use crate::platform::ios::plan::{TextStyle, min_touch_height};
use crate::platform::ios::system::tokens::ui_system_color;
use crate::platform::ios::uikit::guard;

pub(crate) type Pick = Rc<dyn Fn(usize)>;

/// `entries` as menu elements, each row reporting its depth-first index, separators and
/// submenu rows counted as `NSMenu` counts them. Separators split the rows into inline groups.
pub(crate) fn menu_elements(
    mtm: MainThreadMarker,
    entries: &[MenuEntry],
    first: usize,
    pick: &Pick,
) -> Retained<NSArray<UIMenuElement>> {
    let mut next = first;
    elements(mtm, entries, &mut next, pick)
}

fn elements(
    mtm: MainThreadMarker,
    entries: &[MenuEntry],
    next: &mut usize,
    pick: &Pick,
) -> Retained<NSArray<UIMenuElement>> {
    let mut groups: Vec<Vec<Retained<UIMenuElement>>> = vec![Vec::new()];
    for entry in entries {
        let index = *next;
        *next += 1;
        match entry {
            MenuEntry::Separator => groups.push(Vec::new()),
            // A caller-built view row: UIKit menus hold actions only.
            MenuEntry::View(_) => {}
            MenuEntry::Item {
                title,
                symbol,
                dot,
                enabled,
                checked,
                alternate,
                submenu,
                ..
            } => {
                let image = match (symbol, dot) {
                    (Some(name), _) => symbol_image(name, TextStyle::Body),
                    (None, Some((r, g, b))) => dot_image(*r, *g, *b),
                    (None, None) => None,
                };
                let title = NSString::from_str(title);
                let element: Retained<UIMenuElement> = if !submenu.is_empty() {
                    let children = elements(mtm, submenu, next, pick);
                    Retained::into_super(UIMenu::menuWithTitle_image_identifier_options_children(
                        &title,
                        image.as_deref(),
                        None,
                        UIMenuOptions::empty(),
                        &children,
                        mtm,
                    ))
                } else if *alternate {
                    // ⌥ alternates have no key to hold on a touch screen.
                    continue;
                } else {
                    let pick = pick.clone();
                    let block = RcBlock::new(move |_: NonNull<UIAction>| {
                        guard(|| pick(index));
                    });
                    // SAFETY: the block is valid for the call, and UIKit copies it.
                    let action = unsafe {
                        UIAction::actionWithTitle_image_identifier_handler(
                            &title,
                            image.as_deref(),
                            None,
                            RcBlock::as_ptr(&block),
                            mtm,
                        )
                    };
                    action.setState(match checked {
                        CheckState::Off => UIMenuElementState::Off,
                        CheckState::On => UIMenuElementState::On,
                        CheckState::Mixed => UIMenuElementState::Mixed,
                    });
                    if !enabled {
                        action.setAttributes(UIMenuElementAttributes::Disabled);
                    }
                    Retained::into_super(action)
                };
                groups.last_mut().expect("always one group").push(element);
            }
        }
    }
    groups.retain(|group| !group.is_empty());
    if groups.len() == 1 {
        return NSArray::from_retained_slice(&groups.pop().expect("one group"));
    }
    let inline: Vec<Retained<UIMenuElement>> = groups
        .into_iter()
        .map(|group| {
            Retained::into_super(UIMenu::menuWithTitle_image_identifier_options_children(
                &NSString::new(),
                None,
                None,
                UIMenuOptions::DisplayInline,
                &NSArray::from_retained_slice(&group),
                mtm,
            ))
        })
        .collect();
    NSArray::from_retained_slice(&inline)
}

fn dot_image(r: u8, g: u8, b: u8) -> Option<Retained<UIImage>> {
    let color = UIColor::colorWithRed_green_blue_alpha(
        f64::from(r) / 255.,
        f64::from(g) / 255.,
        f64::from(b) / 255.,
        1.,
    );
    symbol_image("circle.fill", TextStyle::Body).map(|image| {
        image.imageWithTintColor_renderingMode(&color, UIImageRenderingMode::AlwaysOriginal)
    })
}

/// A pop-up in a form row ends its chevrons at the row's margin, as Settings' choices do.
pub(crate) fn flush_sides(configuration: &UIButtonConfiguration) {
    let mut insets = configuration.contentInsets();
    insets.leading = 0.;
    insets.trailing = 0.;
    configuration.setContentInsets(insets);
}

/// A pop-up wider than its face keeps the face where a form row's value goes.
pub(crate) fn align_in_row(button: &UIButton, placement: Placement) {
    let alignment = if placement == Placement::Trailing {
        UIControlContentHorizontalAlignment::Trailing
    } else {
        UIControlContentHorizontalAlignment::Leading
    };
    if button.contentHorizontalAlignment() != alignment {
        button.setContentHorizontalAlignment(alignment);
    }
}

fn entry_title(entries: &[MenuEntry], at: usize) -> &str {
    match entries.get(at) {
        Some(MenuEntry::Item { title, .. }) => title,
        _ => "",
    }
}

/// Sends a chosen index to the slot's handler, which pop-ups read as `isize`.
fn index_pick(slot: &Slot) -> Pick {
    let send = slot.host.with_target(|target| target.sender(slot.key));
    Rc::new(move |index| send(Box::new(index as isize) as Box<dyn Any>))
}

impl NativePopup {
    /// The rows a pull-down offers start after its face, entry 0.
    fn first_row(&self) -> usize {
        usize::from(self.pull_down)
    }

    fn face_title(&self) -> &str {
        if self.pull_down {
            entry_title(&self.entries, 0)
        } else {
            entry_title(&self.entries, self.selected)
        }
    }

    /// In a form row the value is secondary text with chevrons, as Settings shows a choice;
    /// elsewhere it is the tint's, or a tinted face when asked for one. The font is the
    /// control size's Dynamic Type style: `font_size` is not applied on iOS.
    fn configuration(&self, mtm: MainThreadMarker) -> Retained<UIButtonConfiguration> {
        let configuration = if self.tinted {
            UIButtonConfiguration::tintedButtonConfiguration(mtm)
        } else {
            UIButtonConfiguration::plainButtonConfiguration(mtm)
        };
        configuration.setTitle(Some(&NSString::from_str(self.face_title())));
        configuration.setIndicator(UIButtonConfigurationIndicator::Popup);
        let in_row = crate::platform::ios::feedback::in_form_row();
        if in_row && !self.tinted {
            flush_sides(&configuration);
        }
        if (a11y::has_offer() || in_row) && !self.tinted {
            configuration
                .setBaseForegroundColor(Some(&ui_system_color(SystemColor::SecondaryLabel)));
        }
        configuration
    }

    fn checked_entries(&self) -> Vec<MenuEntry> {
        if self.pull_down {
            return self.entries.clone();
        }
        self.entries
            .iter()
            .enumerate()
            .map(|(at, entry)| match entry {
                MenuEntry::Item { .. } => entry.clone().checked(at == self.selected),
                other => other.clone(),
            })
            .collect()
    }
}

impl NativeElement for NativePopup {
    type Host = NativeHost;

    fn layout(&self, _: &mut Window, _: &mut App) -> Style {
        let inputs = (
            self.face_title(),
            self.tinted,
            self.pull_down,
            self.control_size,
            crate::platform::ios::feedback::in_form_row(),
        );
        let style = measured(
            "UIButton.popup",
            inputs,
            min_touch_height(self.control_size),
            |mtm| {
                UIButton::buttonWithConfiguration_primaryAction(&self.configuration(mtm), None)
                    .intrinsicContentSize()
            },
        );
        with_width(style, self.width)
    }

    fn paint(&mut self, mut slot: Slot, window: &mut Window, _: &mut App) {
        snap_origin(&mut slot, window.scale_factor());
        let button = slot.place(Layer::Above, |mtm, _| {
            let button =
                UIButton::buttonWithConfiguration_primaryAction(&self.configuration(mtm), None);
            button.setShowsMenuAsPrimaryAction(true);
            button
        });
        let entries = self.checked_entries();
        let inputs = (
            &entries,
            self.selected,
            self.pull_down,
            self.tinted,
            a11y::has_offer(),
        );
        if super::stale(window, &slot, &button, hash_of(inputs)) {
            let mtm = MainThreadMarker::from(&*button);
            button.setConfiguration(Some(&self.configuration(mtm)));
            // A pull-down's face stays put; a pop-up's shows the row chosen.
            button.setChangesSelectionAsPrimaryAction(!self.pull_down);
            let first = self.first_row();
            let rows = entries.get(first..).unwrap_or_default();
            let children = menu_elements(mtm, rows, first, &index_pick(&slot));
            button.setMenu(Some(&UIMenu::menuWithChildren(&children, mtm)));
        }
        if let Some(placement) = crate::platform::ios::feedback::form_row_placement() {
            align_in_row(&button, placement);
        }
        sync_enabled(&button, self.enabled);
        sync_accessible_label(&button, self.accessible_label.as_ref(), "");
        slot.on_event(none_read(), self.on_change.take());
    }
}

hosted_element!(NativePopup);

fn none_read() -> crate::platform::ios::host::NativeRead {
    Rc::new(|_| Box::new(()))
}

/// The child, and for a menu that opens on a tap, a clear button over it whose menu is its
/// primary action; otherwise a long press opens it, as `context_menu` shows it.
impl Element for NativeContextMenu {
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
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.prepaint(window, cx);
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
        self.child.paint(window, cx);
        let Some(id) = id else {
            return;
        };
        if !self.on_click {
            return self.paint_region(id, bounds, window, cx);
        }
        let entries = match &self.build {
            Some(build) => build(bounds.origin, window, cx),
            None => std::mem::take(&mut self.entries),
        };
        let host = NativeHost::get(window, cx);
        let key = element_key(Some(id));
        let mask = window.content_mask().bounds;
        let button = host.place(key, Layer::Above, bounds, mask, |mtm, _| {
            let button = UIButton::buttonWithConfiguration_primaryAction(
                &UIButtonConfiguration::plainButtonConfiguration(mtm),
                None,
            );
            button.setShowsMenuAsPrimaryAction(true);
            button
        });
        let held = window.with_element_state::<u64, _>(id, |held, _| {
            let wanted = hash_of(&entries);
            (held != Some(wanted) || button.menu().is_none(), wanted)
        });
        if held {
            let mtm = MainThreadMarker::from(&*button);
            let send = host.with_target(|target| target.sender(key));
            let pick: Pick = Rc::new(move |index| send(Box::new(index) as Box<dyn Any>));
            let children = menu_elements(mtm, &entries, 0, &pick);
            button.setMenu(Some(&UIMenu::menuWithChildren(&children, mtm)));
        }
        let picked = self.on_select.take().map(|handler| -> NativeDispatch {
            Rc::new(move |value, window, cx| {
                if let Ok(index) = value.downcast::<usize>() {
                    handler(&index, window, cx);
                }
            })
        });
        host.on_event(key, none_read(), picked);
    }
}

impl NativeContextMenu {
    /// A long press over the child opens the menu, with the system's lift.
    fn paint_region(
        &mut self,
        id: &GlobalElementId,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let entries = match &self.build {
            Some(build) => build(bounds.origin, window, cx),
            None => std::mem::take(&mut self.entries),
        };
        let host = NativeHost::get(window, cx);
        let key = element_key(Some(id));
        let send = host.with_target(|target| target.sender(key));
        let pick: Pick = Rc::new(move |index| send(Box::new(index) as Box<dyn Any>));
        let async_cx = window.to_async(cx);
        let closed = self.on_close.take().map(|handler| -> Rc<dyn Fn()> {
            Rc::new(move || {
                let handler = handler.clone();
                crate::platform::ios::host::defer(&async_cx, move |window, cx| handler(window, cx));
            })
        });
        crate::platform::ios::context_menu::region(
            key,
            bounds,
            crate::platform::ios::context_menu::RegionMenu {
                entries,
                pick,
                closed,
            },
            window,
            cx,
        );
        let picked = self.on_select.take().map(|handler| -> NativeDispatch {
            Rc::new(move |value, window, cx| {
                if let Ok(index) = value.downcast::<usize>() {
                    handler(&index, window, cx);
                }
            })
        });
        host.on_event(key, none_read(), picked);
    }
}

impl IntoElement for NativeContextMenu {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}
