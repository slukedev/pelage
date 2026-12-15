//! Alerts as WinUI's `ContentDialog`, toasts as an `InfoBar`, forms as Settings cards.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use ::windows::Win32::UI::Input::KeyboardAndMouse::VK_RETURN;
use futures::channel::oneshot;
use gpui::{
    AnyElement, App, BoxShadow, ElementId, FocusHandle, FontWeight, Hsla, InteractiveElement,
    IntoElement, ParentElement, Role, SharedString, StatefulInteractiveElement, Style, Styled,
    Task, Window, div, point, prelude::FluentBuilder, px,
};
use winui::bindings::{
    AutomationNotificationKind, AutomationNotificationProcessing, Button, ButtonBase,
    ContentControl, ContentDialog, ContentDialogButton, ContentDialogResult, FrameworkElement,
    FrameworkElementAutomationPeer, InfoBar, InfoBarSeverity, PointerRoutedEventArgs,
    Style as XamlStyle, TextBlock, TextWrapping, UIElement,
};
use winui::windows_collections::IMap;
use winui::windows_core::{EventRevoker, IInspectable, Interface, Result};

use crate::controls::alert::Alert;
use crate::controls::form::{Disclosure, FormRow, FormSection, NativeForm, RowKind};
use crate::controls::toast::ToastView;
use crate::controls::{native_popup, native_secure_field, native_switch, native_text_field};
use crate::core::a11y::labelled;
use crate::core::element::ComposedElement;
use crate::core::motion::{Animation, Easing, Motion, animate, animate_frame};
use crate::core::theme::Theme;
use crate::core::value::{NativeHandler, NativeValue, ValueKind};
use crate::platform::interim;
use crate::platform::windows::alert_slots::{DialogResult, DialogSlots};
use crate::platform::windows::controls::{
    Live, NativeElement, Shared, WinHost, fire, measured, place,
};
use crate::platform::windows::focus::{Direction, Stop};
use crate::platform::windows::glyphs::fluent_glyph;
use crate::platform::windows::palette::{argb, token};
use crate::platform::windows::root::native_opacity;
use crate::platform::windows::surface::{self, Slot};
use crate::platform::windows::titlebar::glyph_font;
use crate::platform::windows::xaml::{changed, contain, element_theme, report, text};

/// A `ContentDialog` on an overlay island over the content, which takes the window's input
/// while it is up. `ContentDialog` has three buttons; an alert with more shows the default, the
/// cancel and the next one in order, and logs the rest as left out. Without WinUI it is GPUI's
/// prompt.
pub(crate) fn present_alert(
    alert: Alert,
    window: &mut Window,
    cx: &mut App,
) -> Task<Option<usize>> {
    let Some(host) = surface::host(window, cx) else {
        return prompt(alert, window, cx);
    };
    let shared = host.inspect(|surface, _| surface.shared().clone());
    let roles: Vec<_> = alert
        .resolved_buttons()
        .iter()
        .map(|(_, role)| *role)
        .collect();
    let slots = DialogSlots::of(&roles);
    if slots.left_out > 0 {
        log::warn!(
            "pelage: ContentDialog shows three buttons; {} of {:?}'s are left out",
            slots.left_out,
            alert.title
        );
    }
    let dialog = match dialog(&alert, &slots) {
        Ok(dialog) => dialog,
        Err(error) => {
            report("alert.dialog", Err(error));
            return prompt(alert, window, cx);
        }
    };
    let overlay = match shared.open_overlay() {
        Ok(overlay) => overlay,
        Err(error) => {
            report("alert.overlay", Err(error));
            return prompt(alert, window, cx);
        }
    };
    if let Some(appearance) = shared.appearance() {
        let themed = dialog
            .cast::<FrameworkElement>()
            .and_then(|dialog| dialog.SetRequestedTheme(element_theme(appearance)));
        report("alert.theme", themed);
    }

    // XAML gives the overlay a root once its content has loaded; a window closed first drops it.
    let (loaded, ready) = oneshot::channel::<()>();
    let loaded = Rc::new(RefCell::new(Some(loaded)));
    let on_loaded = {
        let loaded = loaded.clone();
        overlay.root.Loaded(move |_, _| {
            contain("alert.Loaded", || {
                if let Some(loaded) = loaded.borrow_mut().take() {
                    let _ = loaded.send(());
                }
            })
        })
    };
    let on_loaded = match on_loaded {
        Ok(on_loaded) => on_loaded,
        Err(error) => {
            report("alert.loaded", Err(error));
            shared.close_overlay(&overlay);
            return prompt(alert, window, cx);
        }
    };
    let forced = Rc::new(Cell::new(None::<DialogResult>));
    overlay.on_key({
        let (forced, dialog) = (forced.clone(), dialog.clone());
        move |key| {
            if key == VK_RETURN {
                if slots.accent {
                    forced.set(Some(DialogResult::Primary));
                } else if !slots.safe_default {
                    return;
                }
            }
            // Hidden in code, the dialog answers None: Close's answer, as Escape's should be.
            report("alert.key", dialog.Hide());
        }
    });
    let closed = Rc::new(Cell::new(false));
    overlay.on_teardown({
        let (closed, dialog) = (closed.clone(), dialog.clone());
        move || {
            closed.set(true);
            loaded.borrow_mut().take();
            report("alert.hide", dialog.Hide());
        }
    });

    // Detached, so the overlay closes with its dialog even when the caller drops the answer.
    let (answered, answer) = oneshot::channel();
    cx.spawn(async move |cx| {
        let _on_loaded = on_loaded;
        let open = Open {
            shared,
            overlay,
            dialog,
            shown: Cell::new(false),
        };
        let shown = async {
            ready.await.ok()?;
            let root = open
                .overlay
                .root
                .cast::<UIElement>()
                .and_then(|root| root.XamlRoot())
                .ok()?;
            let shown = open
                .dialog
                .cast::<UIElement>()
                .and_then(|element| element.SetXamlRoot(&root))
                .and_then(|_| open.dialog.ShowAsync());
            let operation = shown
                .map_err(|error| report("alert.show", Err(error)))
                .ok()?;
            open.shown.set(true);
            // The dialog opens a tick after ShowAsync, and focuses its first button then.
            open.overlay.take_focus();
            for wait in [50, 250] {
                cx.background_executor()
                    .timer(Duration::from_millis(wait))
                    .await;
                open.overlay.take_focus();
            }
            let result = operation.await.ok();
            open.shown.set(false);
            result
        };
        let result = shown.await;
        drop(open);
        if closed.get() {
            return;
        }
        let result = result.map(|result| match (forced.get(), result) {
            (Some(forced), _) => forced,
            (None, ContentDialogResult::Primary) => DialogResult::Primary,
            (None, ContentDialogResult::Secondary) => DialogResult::Secondary,
            _ => DialogResult::None,
        });
        let _ = answered.send(result.and_then(|result| slots.answer(result)));
    })
    .detach();
    cx.spawn(async move |_| answer.await.ok().flatten())
}

/// An alert's dialog on its overlay: dropped, however its task ends, it hides the dialog and
/// closes the overlay, which would otherwise hold the window's keyboard and cover its content.
struct Open {
    shared: Rc<surface::Shared>,
    overlay: Rc<surface::Overlay>,
    dialog: ContentDialog,
    shown: Cell<bool>,
}

impl Drop for Open {
    fn drop(&mut self) {
        if self.shown.get() {
            report("alert.hide", self.dialog.Hide());
        }
        self.shared.close_overlay(&self.overlay);
    }
}

/// GPUI's prompt in place of the dialog; the gallery smoke fails on this line.
fn prompt(alert: Alert, window: &mut Window, cx: &mut App) -> Task<Option<usize>> {
    log::warn!(
        "pelage: {:?} is GPUI's prompt, not a ContentDialog",
        alert.title
    );
    interim::present_alert(alert, window, cx)
}

fn dialog(alert: &Alert, slots: &DialogSlots) -> Result<ContentDialog> {
    let dialog = ContentDialog::new()?;
    // Made in code, a dialog keeps WinUI 2's template unless given WinUI 3's style.
    if let Some(style) = resource::<XamlStyle>("DefaultContentDialogStyle") {
        dialog.cast::<FrameworkElement>()?.SetStyle(&style)?;
    }
    dialog.SetTitle(&text(&alert.title)?)?;
    if let Some(message) = &alert.message {
        let body = TextBlock::new()?;
        body.SetText(message)?;
        body.SetTextWrapping(TextWrapping::Wrap)?;
        dialog.cast::<ContentControl>()?.SetContent(&body)?;
    }
    let buttons = alert.resolved_buttons();
    let label = |index: Option<usize>| {
        index
            .and_then(|index| buttons.get(index))
            .map(|(label, _)| label.to_string())
    };
    if let Some(primary) = label(slots.primary) {
        dialog.SetPrimaryButtonText(&primary)?;
    }
    if let Some(secondary) = label(slots.secondary) {
        dialog.SetSecondaryButtonText(&secondary)?;
    }
    if let Some(close) = label(slots.close) {
        dialog.SetCloseButtonText(&close)?;
    }
    dialog.SetDefaultButton(if slots.accent {
        ContentDialogButton::Primary
    } else if slots.safe_default {
        ContentDialogButton::Close
    } else {
        ContentDialogButton::None
    })?;
    Ok(dialog)
}

fn resource<T: Interface>(key: &str) -> Option<T> {
    let resources = winui::bindings::Application::Current()
        .ok()?
        .Resources()
        .ok()?;
    let map: IMap<IInspectable, IInspectable> = resources.cast().ok()?;
    map.Lookup(&text(key).ok()?).ok()?.cast().ok()
}

/// The `InfoBar` raises its own UI Automation notification as it loads.
pub(crate) fn announce(_: &SharedString, _: &mut Window, _: &mut App) {}

/// The toast's widest, as Fluent's teaching tips and info bars keep to.
const TOAST_MAX_WIDTH: f32 = 560.;
const TOAST_RISE: f32 = 24.;

pub(crate) fn toast(view: ToastView, window: &mut Window, cx: &mut App) -> AnyElement {
    let motion = Motion::native();
    let (opacity, lift) = match view.leaving {
        // Under Reduce Motion it stays in place and crossfades.
        Some(since) => {
            let mut exit = Animation::new(motion.exit, view.reduced_motion);
            exit.started = since;
            let frame = animate_frame(window, &exit);
            (1. - frame.progress * frame.crossfade, 0.)
        }
        None => {
            let mut enter = Animation::new(motion.standard, view.reduced_motion);
            enter.started = view.entered;
            let frame = animate_frame(window, &enter);
            let progress = frame.progress.clamp(0., 1.);
            (progress * frame.crossfade, 1. - progress)
        }
    };
    let (on_action, on_close, on_hover) = (view.on_action, view.on_close, view.on_hover);
    let handler: NativeHandler = Rc::new(move |value, window, cx| match value {
        NativeValue::Int(ACTION) => on_action(window, cx),
        NativeValue::Int(CLOSE) => on_close(window, cx),
        NativeValue::Int(ENTERED) => on_hover(true, window, cx),
        NativeValue::Int(EXITED) => on_hover(false, window, cx),
        _ => {}
    });
    // The InfoBar's fill is translucent, made to sit in a page; afloat it needs a flyout's.
    let backing = token(0xFFF9_F9F9, 0xFF2C_2C2C, Theme::global(cx).appearance);
    native_opacity(
        opacity.clamp(0., 1.),
        div()
            .mb(px(TOAST_RISE) - px(TOAST_RISE) * lift)
            .rounded(px(RADIUS))
            .bg(backing)
            .shadow(vec![BoxShadow {
                color: argb(0x2400_0000),
                offset: point(px(0.), px(8.)),
                blur_radius: px(16.),
                spread_radius: px(0.),
                inset: false,
            }])
            .child(ToastBar {
                id: view.id,
                title: view.title,
                action: view.action,
                closable: view.closable,
                handler: Some(handler),
            }),
    )
    .into_any_element()
}

const ACTION: i64 = 0;
const CLOSE: i64 = 1;
const ENTERED: i64 = 2;
const EXITED: i64 = 3;

pub(crate) struct ToastBar {
    id: ElementId,
    title: SharedString,
    action: Option<SharedString>,
    closable: bool,
    handler: Option<NativeHandler>,
}

#[derive(Default)]
struct BarShadow {
    title: Option<SharedString>,
    action: Option<Option<SharedString>>,
    closable: Option<bool>,
    clicked: Option<EventRevoker>,
}

#[derive(Clone)]
struct Bar(Shared<InfoBar, BarShadow>);

fn info_bar() -> Result<InfoBar> {
    let bar = InfoBar::new()?;
    bar.SetSeverity(InfoBarSeverity::Informational)?;
    bar.SetIsOpen(true)?;
    bar.cast::<FrameworkElement>()?
        .SetMaxWidth(f64::from(TOAST_MAX_WIDTH))?;
    Ok(bar)
}

fn action_button(label: &str, click: impl Fn() + 'static) -> Result<(Button, EventRevoker)> {
    let button = Button::new()?;
    button.cast::<ContentControl>()?.SetContent(&text(label)?)?;
    let clicked = button
        .cast::<ButtonBase>()?
        .Click(move |_, _| contain("toast.action", &click))?;
    Ok((button, clicked))
}

impl ToastBar {
    fn sync(&self, bar: &InfoBar, shadow: &mut BarShadow, fire_action: impl Fn() + 'static) {
        if changed(&mut shadow.title, self.title.clone()) {
            report("toast.title", bar.SetTitle(&self.title));
        }
        if changed(&mut shadow.closable, self.closable) {
            report("toast.closable", bar.SetIsClosable(self.closable));
        }
        if changed(&mut shadow.action, self.action.clone()) {
            shadow.clicked = None;
            let result = match &self.action {
                Some(label) => action_button(label, fire_action).and_then(|(button, clicked)| {
                    shadow.clicked = Some(clicked);
                    bar.SetActionButton(&button)
                }),
                None => bar.SetActionButton(None::<&ButtonBase>),
            };
            report("toast.action", result);
        }
    }
}

impl NativeElement for ToastBar {
    type Host = WinHost;

    fn layout(&self, window: &mut Window, cx: &mut App) -> Style {
        let inputs = (&self.title, &self.action, self.closable);
        let fallback = (
            (self.title.len() as f32 * 7. + 120.).min(TOAST_MAX_WIDTH),
            48.,
        );
        measured(window, cx, "InfoBar", inputs, fallback, || {
            let bar = info_bar()?;
            bar.SetTitle(&self.title)?;
            bar.SetIsClosable(self.closable)?;
            if let Some(label) = &self.action {
                bar.SetActionButton(&action_button(label, || {})?.0)?;
            }
            bar.cast()
        })
    }

    fn paint(&mut self, slot: Slot, window: &mut Window, cx: &mut App) {
        let slot = crate::platform::windows::controls::snapped(slot, window);
        let title = self.title.clone();
        let Some(Bar(live)) = place(&slot, cx, "InfoBar", |events, key| {
            let bar = info_bar()?;
            let element: UIElement = bar.cast()?;
            let pointer = |code: i64| {
                let events = events.clone();
                move |_: winui::windows_core::Ref<IInspectable>,
                      _: winui::windows_core::Ref<PointerRoutedEventArgs>| {
                    contain("toast.pointer", || {
                        fire(&events, key, NativeValue::Int(code));
                    })
                }
            };
            let close = {
                let events = events.clone();
                bar.CloseButtonClick(move |_, _| {
                    contain("toast.close", || {
                        fire(&events, key, NativeValue::Int(CLOSE));
                    })
                })?
            };
            let entered = element.PointerEntered(pointer(ENTERED))?;
            let exited = element.PointerExited(pointer(EXITED))?;
            let loaded = {
                let title = title.clone();
                bar.cast::<FrameworkElement>()?.Loaded(move |sender, _| {
                    contain("toast.announce", || {
                        let Some(element) =
                            sender.as_ref().and_then(|s| s.cast::<UIElement>().ok())
                        else {
                            return;
                        };
                        let raised = FrameworkElementAutomationPeer::CreatePeerForElement(&element)
                            .and_then(|peer| {
                                peer.RaiseNotificationEvent(
                                    AutomationNotificationKind::Other,
                                    AutomationNotificationProcessing::ImportantMostRecent,
                                    &title,
                                    "PelageToast",
                                )
                            });
                        report("toast.announce", raised);
                    })
                })?
            };
            let (live, element) = Live::new(bar, vec![close, entered, exited, loaded])?;
            Ok((Bar(live), element))
        }) else {
            return;
        };
        let events = slot.host.inspect(|surface, _| surface.events().clone());
        let key = slot.key;
        self.sync(&live.x, &mut live.shadow.borrow_mut(), move || {
            fire(&events, key, NativeValue::Int(ACTION));
        });
        slot.on_change(ValueKind::Int, self.handler.take());
    }
}

crate::core::element::hosted_element!(ToastBar);

/// Fluent's theme resources a Settings card is drawn with, Light then Dark.
struct Ink {
    text: Hsla,
    secondary: Hsla,
    disabled: Hsla,
    card: Hsla,
    card_hover: Hsla,
    card_pressed: Hsla,
    card_disabled: Hsla,
    stroke: Hsla,
    expanded: Hsla,
    critical: Hsla,
    focus_outer: Hsla,
    focus_inner: Hsla,
}

fn ink(cx: &App) -> Ink {
    let appearance = Theme::global(cx).appearance;
    let pick = |light, dark| token(light, dark, appearance);
    // Opaque: each is Fluent's translucent fill as it composes over the content layer, since
    // GPUI's translucent fills stacked over Mica come out darker than DWM composes them.
    Ink {
        text: pick(0xE400_0000, 0xFFFF_FFFF),
        secondary: pick(0x9E00_0000, 0xC5FF_FFFF),
        disabled: pick(0x5C00_0000, 0x5DFF_FFFF),
        card: pick(0xFFFD_FDFD, 0xFF2F_2F2F),
        card_hover: pick(0xFFF9_F9F9, 0xFF33_3333),
        card_pressed: pick(0xFFF9_F9F9, 0xFF2C_2C2C),
        card_disabled: pick(0xFFF9_F9F9, 0xFF2D_2D2D),
        stroke: pick(0xFFE5_E5E5, 0xFF1D_1D1D),
        expanded: pick(0xFFF7_F7F7, 0xFF2C_2C2C),
        critical: pick(0xFFC4_2B1C, 0xFFFF_99A4),
        focus_outer: pick(0xE400_0000, 0xFFFF_FFFF),
        focus_inner: pick(0xB3FF_FFFF, 0xB300_0000),
    }
}

const CARD_MIN_HEIGHT: f32 = 68.;
const ITEM_MIN_HEIGHT: f32 = 52.;
const CARD_SPACING: f32 = 4.;
const RADIUS: f32 = 4.;
const CHEVRON_RIGHT: &str = "\u{E974}";
const CHECK_MARK: &str = "\u{E73E}";
const CHEVRON_DOWN: &str = "\u{E70D}";
const CHEVRON_UP: &str = "\u{E70E}";

/// The Windows 11 Settings page, as the Community Toolkit's `SettingsCard` and `SettingsExpander`
/// draw it, up to 1000 epx wide inside a NavigationView page's 36 epx margins.
impl ComposedElement for NativeForm {
    fn render(&mut self, window: &mut Window, cx: &mut App) -> AnyElement {
        let ink = Rc::new(ink(cx));
        let sections = std::mem::take(&mut self.sections);
        // In a dialog the cards keep to its content margins rather than a page's.
        let sheet = super::sheet::in_sheet();
        let header = self.header.take();
        div()
            .w_full()
            .flex()
            .justify_center()
            .child(
                div()
                    .w_full()
                    .max_w(px(1000.))
                    .when(!sheet, |this| this.px(px(36.)).pt(px(24.)).pb(px(36.)))
                    .flex()
                    .flex_col()
                    .children(header.map(|header| div().pb(px(30.)).child(header)))
                    .children(sections.into_iter().enumerate().map(|(index, section)| {
                        render_section(section, index == 0, &ink, window, cx)
                    })),
            )
            .into_any_element()
    }
}

fn render_section(
    mut section: FormSection,
    first: bool,
    ink: &Rc<Ink>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let rows = std::mem::take(&mut section.rows);
    let has_header = section.title.is_some() || section.header_suffix.is_some();
    div()
        .flex()
        .flex_col()
        .when(!first, |this| this.pt(px(30.)))
        .when(has_header || section.description.is_some(), |this| {
            this.child(
                div()
                    .flex()
                    .items_end()
                    .gap(px(8.))
                    .pb(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .when_some(section.title.take(), |this, title| {
                                this.child(
                                    div()
                                        .text_color(ink.text)
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(title),
                                )
                            })
                            .when_some(section.description.take(), |this, text| {
                                this.child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(ink.secondary)
                                        .child(text),
                                )
                            }),
                    )
                    .children(section.header_suffix.take()),
            )
        })
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(CARD_SPACING))
                .children(rows.into_iter().map(|row| card(row, ink, window, cx))),
        )
        .into_any_element()
}

type Activate = Rc<dyn Fn(&mut Window, &mut App)>;

/// What a row puts at its trailing edge and does when the card is clicked.
struct Parts {
    trailing: Option<AnyElement>,
    activate: Option<Activate>,
    /// The glyph at the trailing edge: a chevron, or a choice's checkmark.
    chevron: Option<&'static str>,
    expanded: Option<bool>,
    /// A choice row's state: a radio button for UI Automation, checked when chosen.
    chosen: Option<bool>,
}

impl Parts {
    fn clickable(&self) -> bool {
        self.chevron.is_some() || self.chosen.is_some()
    }
}

/// An expander nested in an expander's rows is drawn as a plain row: Settings nests one level.
fn parts(kind: RowKind, enabled: bool) -> Parts {
    let mut parts = Parts {
        trailing: None,
        activate: None,
        chevron: None,
        expanded: None,
        chosen: None,
    };
    match kind {
        RowKind::Plain {
            control,
            on_activate,
        } => {
            parts.trailing = control;
            if let Some(handler) = on_activate {
                parts.activate = Some(Rc::new(move |window, cx| handler(&(), window, cx)));
                parts.chevron = Some(CHEVRON_RIGHT);
            }
        }
        RowKind::Switch { on, on_change } => {
            let flip = on_change.clone();
            parts.activate = Some(Rc::new(move |window, cx| flip(&!on, window, cx)));
            parts.trailing = Some(
                native_switch("switch", on)
                    .enabled(enabled)
                    .on_change(move |on, window, cx| on_change(on, window, cx))
                    .into_any_element(),
            );
        }
        RowKind::Popup {
            items,
            selected,
            on_change,
        } => {
            parts.trailing = Some(
                native_popup("popup", selected)
                    .items(items.iter().map(|item| item.to_string()))
                    .enabled(enabled)
                    .on_change(move |index, window, cx| on_change(index, window, cx))
                    .into_any_element(),
            );
        }
        RowKind::Entry {
            text,
            secure,
            on_change,
        } => {
            let field = if secure {
                native_secure_field("field", &text)
            } else {
                native_text_field("field", &text)
            };
            // As wide as Settings makes it, narrowing before the label does in a small card.
            parts.trailing = Some(
                div()
                    .flex_1()
                    .min_w(px(96.))
                    .max_w(px(240.))
                    .child(
                        field
                            .stretch()
                            .enabled(enabled)
                            .on_change(move |text, window, cx| on_change(text, window, cx)),
                    )
                    .into_any_element(),
            );
        }
        RowKind::Expander { .. } => {}
        RowKind::Button { on_click } => {
            parts.activate = Some(Rc::new(move |window, cx| on_click(&(), window, cx)));
            parts.chevron = Some(CHEVRON_RIGHT);
        }
        RowKind::Choice { chosen, on_choose } => {
            parts.activate = Some(Rc::new(move |window, cx| on_choose(&(), window, cx)));
            parts.chevron = chosen.then_some(CHECK_MARK);
            parts.chosen = Some(chosen);
        }
    }
    parts
}

fn header(
    title: SharedString,
    subtitle: Option<SharedString>,
    icon: Option<SharedString>,
    color: Hsla,
    ink: &Ink,
) -> impl IntoElement {
    let glyph = icon.as_deref().and_then(fluent_glyph);
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .items_center()
        .when_some(glyph, |this, glyph| {
            this.child(
                div()
                    .flex_none()
                    .w(px(20.))
                    .ml(px(2.))
                    .mr(px(20.))
                    .font_family(glyph_font())
                    .text_size(px(20.))
                    .text_color(color)
                    .child(glyph.to_string()),
            )
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(div().text_color(color).child(title))
                .when_some(subtitle, |this, subtitle| {
                    this.child(
                        div()
                            .text_size(px(12.))
                            .text_color(ink.secondary)
                            .child(subtitle),
                    )
                }),
        )
}

fn card(row: FormRow, ink: &Rc<Ink>, window: &mut Window, cx: &mut App) -> AnyElement {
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
    if let RowKind::Expander {
        rows,
        expanded,
        on_expand,
    } = kind
    {
        return expander(
            Header {
                id,
                title,
                subtitle,
                icon,
                enabled,
            },
            rows,
            expanded,
            on_expand,
            ink,
            window,
            cx,
        );
    }
    let parts = parts(kind, enabled);
    let color = match (enabled, destructive) {
        (false, _) => ink.disabled,
        (true, true) => ink.critical,
        (true, false) => ink.text,
    };
    surface_row(
        &id.clone(),
        div()
            .id(id)
            .min_h(px(CARD_MIN_HEIGHT))
            .px(px(16.))
            .py(px(16.))
            .rounded(px(RADIUS))
            .border_1()
            .border_color(ink.stroke)
            .bg(if enabled { ink.card } else { ink.card_disabled }),
        header(title.clone(), subtitle, icon, color, ink),
        title,
        parts,
        enabled,
        ink,
        window,
        cx,
    )
}

/// A card's surface: hover and press where it is clickable, and its name and role for UI
/// Automation. A switch card leaves the toggling to its `ToggleSwitch`, which UIA already sees.
/// A card that leads somewhere is a Tab stop between the islands around it; GPUI clicks it on
/// Space or Enter, and keyboard focus draws Fluent's focus visual around it.
#[allow(clippy::too_many_arguments)]
fn surface_row(
    id: &ElementId,
    base: gpui::Stateful<gpui::Div>,
    header: impl IntoElement,
    label: SharedString,
    parts: Parts,
    enabled: bool,
    ink: &Ink,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let clickable = parts.clickable();
    let activate = parts.activate.filter(|_| enabled);
    let stop = (activate.is_some() && clickable).then(|| CardStop::of(id, window, cx));
    let (hover, pressed) = (ink.card_hover, ink.card_pressed);
    let role = if parts.chosen.is_some() {
        Role::RadioButton
    } else if parts.chevron.is_some() {
        Role::Button
    } else {
        Role::ListItem
    };
    let trailing = parts
        .trailing
        .map(|control| labelled(label.clone(), control).into_any_element());
    base.aria_label(label)
        .role(role)
        .when_some(parts.expanded, |this, open| this.aria_expanded(open))
        .when_some(parts.chosen, |this, chosen| {
            this.aria_toggled(if chosen {
                gpui::Toggled::True
            } else {
                gpui::Toggled::False
            })
        })
        .flex()
        .items_center()
        .gap(px(16.))
        .when_some(activate, |this, activate| {
            this.cursor_pointer()
                .hover(move |style| style.bg(hover))
                .active(move |style| style.bg(pressed))
                .on_click(move |_, window, cx| activate(window, cx))
        })
        .when_some(stop, |this, stop| stop.apply(this, ink, window))
        .child(header)
        .children(trailing)
        .when_some(parts.chevron, |this, chevron| {
            this.child(
                div()
                    .flex_none()
                    .ml(px(-2.))
                    .font_family(glyph_font())
                    .text_size(px(13.))
                    .text_color(if enabled { ink.text } else { ink.disabled })
                    .child(chevron),
            )
        })
        .into_any_element()
}

/// A card's place in the keyboard's Tab order.
struct CardStop {
    focus: FocusHandle,
    keyboard: Rc<Cell<bool>>,
    index: Rc<Cell<usize>>,
}

impl CardStop {
    fn of(id: &ElementId, window: &mut Window, cx: &mut App) -> Self {
        let key = ElementId::NamedChild(std::sync::Arc::new(id.clone()), "stop".into());
        let state = window.use_keyed_state(key, cx, |_, cx| {
            (cx.focus_handle(), Rc::new(Cell::new(false)))
        });
        let (focus, keyboard) = state.read(cx).clone();
        Self {
            focus,
            keyboard,
            index: Rc::new(Cell::new(0)),
        }
    }

    fn apply(
        self,
        card: gpui::Stateful<gpui::Div>,
        ink: &Ink,
        window: &Window,
    ) -> gpui::Stateful<gpui::Div> {
        let visible = self.keyboard.get() && self.focus.is_focused(window);
        let (outer, inner) = (ink.focus_outer, ink.focus_inner);
        let (focus, keyboard, index) = (
            self.focus.clone(),
            self.keyboard.clone(),
            self.index.clone(),
        );
        let pointer = self.keyboard.clone();
        card.relative()
            .track_focus(&self.focus)
            .on_mouse_down(gpui::MouseButton::Left, move |_, _, _| pointer.set(false))
            .on_key_down(move |event, window, cx| {
                let keys = &event.keystroke;
                match keys.key.as_str() {
                    "tab" if !keys.modifiers.control && !keys.modifiers.alt => {
                        cx.stop_propagation();
                        let direction = if keys.modifiers.shift {
                            Direction::Backward
                        } else {
                            Direction::Forward
                        };
                        let host = WinHost::get(window, cx);
                        let shared = host.inspect(|surface, _| surface.shared().clone());
                        if !matches!(
                            shared.step_focus(Stop::Card(index.get()), direction),
                            Some(Stop::Card(_))
                        ) {
                            window.blur(cx);
                        }
                    }
                    _ => {}
                }
            })
            .child(
                gpui::canvas(
                    |_, _, _| {},
                    move |_, _, window, cx| {
                        self.index
                            .set(surface::add_card(window, cx, focus, keyboard));
                    },
                )
                .absolute()
                .size_0(),
            )
            .when(visible, |this| {
                this.child(
                    div()
                        .absolute()
                        .top(px(-3.))
                        .left(px(-3.))
                        .right(px(-3.))
                        .bottom(px(-3.))
                        .rounded(px(RADIUS + 3.))
                        .border_2()
                        .border_color(outer)
                        .child(
                            div()
                                .size_full()
                                .rounded(px(RADIUS + 1.))
                                .border_1()
                                .border_color(inner),
                        ),
                )
            })
    }
}

struct Header {
    id: ElementId,
    title: SharedString,
    subtitle: Option<SharedString>,
    icon: Option<SharedString>,
    enabled: bool,
}

/// A `SettingsExpander`: its header card, and under it the rows it discloses, sliding open over
/// 333 ms on Fluent's decelerate spline and closing over 167 ms.
fn expander(
    header_row: Header,
    rows: Vec<FormRow>,
    expanded: bool,
    on_expand: Option<crate::controls::form::RowHandler<bool>>,
    ink: &Rc<Ink>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let Header {
        id,
        title,
        subtitle,
        icon,
        enabled,
    } = header_row;
    let disclosure = Disclosure::of(&id, expanded, window, cx);
    let open = disclosure.open;
    let since_key = ElementId::NamedChild(std::sync::Arc::new(id.clone()), "since".into());
    let since = window.use_keyed_state(since_key, cx, |_, _| None::<(Instant, bool)>);
    let reduced = Theme::global(cx).reduced_motion;
    let progress = match *since.read(cx) {
        Some((started, toward)) if toward == open => {
            let easing = if open {
                Easing::Curve(
                    crate::core::motion::Curve::new(0., 0., 0., 1.),
                    std::time::Duration::from_millis(333),
                )
            } else {
                Motion::native().quick
            };
            let mut animation = Animation::new(easing, reduced).jump_when_reduced();
            animation.started = started;
            animate(window, &animation)
        }
        _ => 1.,
    };
    let reveal = if open { progress } else { 1. - progress };
    let activate: Activate = {
        let since = since.clone();
        Rc::new(move |window, cx| {
            let now_open = disclosure.toggle(cx);
            since.update(cx, |since, _| *since = Some((Instant::now(), now_open)));
            if let Some(handler) = &on_expand {
                handler(&now_open, window, cx);
            }
            window.refresh();
        })
    };
    let color = if enabled { ink.text } else { ink.disabled };
    let shows = reveal > 0.;
    let estimate = rows.len() as f32 * (ITEM_MIN_HEIGHT + 1.) + 16.;
    let items: Vec<AnyElement> = if shows {
        rows.into_iter()
            .map(|row| item(row, ink, window, cx))
            .collect()
    } else {
        Vec::new()
    };
    let parts = Parts {
        trailing: None,
        activate: Some(activate),
        chevron: Some(if open { CHEVRON_UP } else { CHEVRON_DOWN }),
        expanded: Some(open),
        chosen: None,
    };
    let header_card = surface_row(
        &id,
        div()
            .id(id.clone())
            .min_h(px(CARD_MIN_HEIGHT))
            .pl(px(16.))
            .pr(px(16.))
            .py(px(16.))
            .when(!shows, |this| this.rounded(px(RADIUS)))
            .when(shows, |this| this.rounded_t(px(RADIUS)))
            .bg(if enabled { ink.card } else { ink.card_disabled }),
        header(title.clone(), subtitle, icon, color, ink),
        title,
        parts,
        enabled,
        ink,
        window,
        cx,
    );
    div()
        .flex()
        .flex_col()
        .rounded(px(RADIUS))
        .border_1()
        .border_color(ink.stroke)
        .child(header_card)
        .when(shows, |this| {
            this.child(
                div()
                    .overflow_hidden()
                    .rounded_b(px(RADIUS))
                    .bg(ink.expanded)
                    .when(reveal < 1., |this| this.max_h(px(estimate * reveal)))
                    .flex()
                    .flex_col()
                    .children(items),
            )
        })
        .into_any_element()
}

/// A row inside an expander: inset past the header's icon, a line above it.
fn item(row: FormRow, ink: &Rc<Ink>, window: &mut Window, cx: &mut App) -> AnyElement {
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
    let parts = parts(kind, enabled);
    let color = match (enabled, destructive) {
        (false, _) => ink.disabled,
        (true, true) => ink.critical,
        (true, false) => ink.text,
    };
    let clickable = parts.clickable();
    surface_row(
        &id.clone(),
        div()
            .id(id)
            .min_h(px(ITEM_MIN_HEIGHT))
            .pl(px(58.))
            .pr(px(if clickable { 16. } else { 44. }))
            .py(px(8.))
            .border_t_1()
            .border_color(ink.stroke),
        header(title.clone(), subtitle, icon, color, ink),
        title,
        parts,
        enabled,
        ink,
        window,
        cx,
    )
}
