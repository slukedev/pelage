use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui::{App, FontWeight, SharedString, Style, Window, relative};
use winui::bindings::{
    AutoSuggestBox, AutoSuggestionBoxTextChangeReason, ComboBox, Control, FocusState,
    FrameworkElement, ItemsControl, KeyRoutedEventArgs, PasswordBox, Selector, Symbol, SymbolIcon,
    TextAlignment, TextBox, Thickness, UIElement, VirtualKey,
};
use winui::windows_core::{EventRevoker, IInspectable, Interface, Ref, Result};

use crate::controls::label::LabelAlign;
use crate::controls::text_field::*;
use crate::core::value::{NativeValue, ValueKind, hash_of};
use crate::platform::windows::controls::{
    Held, Live, NativeElement, Shared, WinHost, fire, font_size_for, measured, place, sync_enabled,
    sync_font_size, text, with_width,
};
use crate::platform::windows::fallback::labelled;
use crate::platform::windows::menus;
use crate::platform::windows::surface::{Events, Slot, key_held, pass};
use crate::platform::windows::xaml::{changed, contain, read_text, report, weight};

fn channel(key: u64, name: &str) -> u64 {
    hash_of((key, name))
}

impl Kind {
    fn class(self) -> &'static str {
        match self {
            Kind::Plain => "TextBox",
            Kind::Secure => "PasswordBox",
            Kind::Search => "AutoSuggestBox",
            Kind::Combo => "ComboBox",
        }
    }
}

const FIELD_WIDTH: f64 = 160.;

/// One field of any kind: the XAML object it is, and how to read and write its text.
#[derive(Clone)]
enum Field {
    Plain(TextBox),
    Secure(PasswordBox),
    Search(AutoSuggestBox),
    Combo(ComboBox),
}

impl Field {
    fn kind(&self) -> Kind {
        match self {
            Self::Plain(_) => Kind::Plain,
            Self::Secure(_) => Kind::Secure,
            Self::Search(_) => Kind::Search,
            Self::Combo(_) => Kind::Combo,
        }
    }

    fn of(kind: Kind, sender: &IInspectable) -> Option<Self> {
        Some(match kind {
            Kind::Plain => Self::Plain(sender.cast().ok()?),
            Kind::Secure => Self::Secure(sender.cast().ok()?),
            Kind::Search => Self::Search(sender.cast().ok()?),
            Kind::Combo => Self::Combo(sender.cast().ok()?),
        })
    }

    fn make(kind: Kind) -> Result<Self> {
        Ok(match kind {
            Kind::Plain => Self::Plain(TextBox::new()?),
            Kind::Secure => Self::Secure(PasswordBox::new()?),
            Kind::Search => {
                let search = AutoSuggestBox::new()?;
                search.SetQueryIcon(&SymbolIcon::CreateInstanceWithSymbol(Symbol::Find)?)?;
                Self::Search(search)
            }
            Kind::Combo => {
                let combo = ComboBox::new()?;
                combo.SetIsEditable(true)?;
                Self::Combo(combo)
            }
        })
    }

    fn inspectable(&self) -> IInspectable {
        match self {
            Self::Plain(x) => x.clone().into(),
            Self::Secure(x) => x.clone().into(),
            Self::Search(x) => x.clone().into(),
            Self::Combo(x) => x.clone().into(),
        }
    }

    fn text(&self) -> Result<String> {
        match self {
            Self::Plain(x) => x.Text(),
            Self::Secure(x) => x.Password(),
            Self::Search(x) => x.Text(),
            Self::Combo(x) => x.Text(),
        }
    }

    fn set_text(&self, value: &str) -> Result<()> {
        match self {
            Self::Plain(x) => x.SetText(value),
            Self::Secure(x) => x.SetPassword(value),
            Self::Search(x) => x.SetText(value),
            Self::Combo(x) => {
                // An item with that text is selected, so the box shows it as chosen.
                let items = x.cast::<ItemsControl>()?.Items()?;
                let row = (0..items.Size()?).find(|&row| {
                    items
                        .GetAt(row)
                        .ok()
                        .as_ref()
                        .and_then(read_text)
                        .as_deref()
                        == Some(value)
                });
                if let Some(row) = row {
                    x.cast::<Selector>()?.SetSelectedIndex(row as i32)?;
                }
                x.SetText(value)
            }
        }
    }

    fn set_placeholder(&self, value: &str) -> Result<()> {
        match self {
            Self::Plain(x) => x.SetPlaceholderText(value),
            Self::Secure(x) => x.SetPlaceholderText(value),
            Self::Search(x) => x.SetPlaceholderText(value),
            Self::Combo(x) => x.SetPlaceholderText(value),
        }
    }
}

#[derive(Default)]
struct FieldShadow {
    placeholder: Option<SharedString>,
    items: Option<Vec<SharedString>>,
    font: Option<u64>,
    weight: Option<u16>,
    align: Option<LabelAlign>,
    borderless: Option<bool>,
    enabled: Option<bool>,
    edited: bool,
}

#[derive(Clone)]
struct FieldLive(
    Shared<IInspectable, FieldShadow>,
    Field,
    Held<String>,
    Rc<Commands>,
);

/// The commands the app takes over, kept current by paint and read by the key handler.
#[derive(Default)]
struct Commands(RefCell<&'static [&'static str]>, Cell<bool>);

/// The macOS command a key stands for while typing, as `on_command` names them.
fn command_for(key: VirtualKey, shift: bool, at_end: bool) -> Option<&'static str> {
    Some(match key {
        VirtualKey::Up => "moveUp:",
        VirtualKey::Down => "moveDown:",
        VirtualKey::Tab if shift => "insertBacktab:",
        VirtualKey::Tab => "insertTab:",
        VirtualKey::Escape => "cancelOperation:",
        VirtualKey::Enter => "insertNewline:",
        VirtualKey::Right if at_end => "moveRight:",
        _ => return None,
    })
}

fn caret_at_end(field: &Field) -> bool {
    match field {
        Field::Plain(text) => {
            let length = text.Text().map(|t| t.encode_utf16().count()).unwrap_or(0);
            text.SelectionStart()
                .is_ok_and(|start| start as usize >= length)
                && text.SelectionLength().is_ok_and(|selected| selected == 0)
        }
        _ => true,
    }
}

/// Handlers find their field through the sender: a field owns its handlers, so a handler holding
/// the field would keep both alive forever.
fn wire(
    field: &Field,
    events: &Events,
    key: u64,
    held: &Held<String>,
    commands: &Rc<Commands>,
) -> Result<Vec<EventRevoker>> {
    let kind = field.kind();
    let mut revokers = Vec::new();
    let changed_text = {
        let (events, held) = (events.clone(), held.clone());
        Rc::new(move |field: Option<Field>| {
            let Some(now) = field.and_then(|field| field.text().ok()) else {
                return;
            };
            let was_empty = held.shows(|shown| shown.is_none_or(String::is_empty));
            if !held.user(now.clone()) {
                return;
            }
            // A search field's clear button empties it; macOS reports that as a submit too.
            if kind == Kind::Search && now.is_empty() && !was_empty {
                fire(
                    &events,
                    channel(key, "submit"),
                    NativeValue::Text(String::new()),
                );
            }
            held.sent(fire(&events, key, NativeValue::Text(now)));
        })
    };
    let of = move |sender: Option<&IInspectable>| sender.and_then(|sender| Field::of(kind, sender));
    match field {
        Field::Plain(x) => {
            let changed_text = changed_text.clone();
            revokers.push(x.TextChanged(move |sender, _| changed_text(of(sender.as_ref())))?);
        }
        Field::Secure(x) => {
            let changed_text = changed_text.clone();
            revokers.push(x.PasswordChanged(move |sender, _| changed_text(of(sender.as_ref())))?);
        }
        Field::Search(x) => {
            let changed_text = changed_text.clone();
            revokers.push(x.TextChanged(move |sender, args| {
                contain("text_field.TextChanged", || {
                    let typed = args
                        .as_ref()
                        .and_then(|args| args.Reason().ok())
                        .is_none_or(|reason| {
                            reason == AutoSuggestionBoxTextChangeReason::UserInput
                        });
                    if typed {
                        changed_text(sender.as_ref().cloned().map(Field::Search));
                    }
                })
            })?);
            let events = events.clone();
            revokers.push(x.QuerySubmitted(move |_, args| {
                contain("text_field.QuerySubmitted", || {
                    if let Some(query) = args.as_ref().and_then(|args| args.QueryText().ok()) {
                        fire(&events, channel(key, "submit"), NativeValue::Text(query));
                    }
                })
            })?);
        }
        Field::Combo(x) => {
            let changed_text = changed_text.clone();
            revokers.push(x.TextSubmitted(move |sender, _| {
                contain("text_field.TextSubmitted", || {
                    changed_text(sender.as_ref().cloned().map(Field::Combo))
                })
            })?);
            let (events, held) = (events.clone(), held.clone());
            revokers.push(x.cast::<Selector>()?.SelectionChanged(move |sender, _| {
                contain("text_field.SelectionChanged", || {
                    let picked = sender
                        .as_ref()
                        .and_then(|sender| sender.cast::<Selector>().ok())
                        .and_then(|selector| selector.SelectedItem().ok())
                        .and_then(|item| read_text(&item));
                    if let Some(picked) = picked {
                        if held.user(picked.clone()) {
                            held.sent(fire(&events, key, NativeValue::Text(picked)));
                        }
                    }
                })
            })?);
        }
    }

    let element: UIElement = field.inspectable().cast()?;
    let (events, commands) = (events.clone(), commands.clone());
    // Previewed: a text box takes arrows and Tab for itself before a bubbling handler sees them.
    revokers.push(
        element.PreviewKeyDown(move |sender, args: Ref<KeyRoutedEventArgs>| {
            contain("text_field.PreviewKeyDown", || {
                let (Some(field), Some(args)) = (of(sender.as_ref()), args.as_ref()) else {
                    return;
                };
                let (Ok(pressed), Ok(current)) = (args.Key(), field.text()) else {
                    return;
                };
                let command = command_for(
                    pressed,
                    key_held(::windows::Win32::UI::Input::KeyboardAndMouse::VK_SHIFT),
                    caret_at_end(&field),
                );
                if let Some(command) = command.filter(|name| commands.0.borrow().contains(name)) {
                    report("field.handled", args.SetHandled(true));
                    events.fire(channel(key, "command"), &(command.to_owned(), current));
                    return;
                }
                match pressed {
                    VirtualKey::Enter if kind != Kind::Search => {
                        fire(&events, channel(key, "submit"), NativeValue::Text(current));
                    }
                    VirtualKey::Escape if commands.1.get() => {
                        report("field.handled", args.SetHandled(true));
                        fire(&events, channel(key, "cancel"), NativeValue::Text(current));
                    }
                    _ => {}
                }
            })
        })?,
    );
    if kind == Kind::Plain {
        revokers.push(element.GotFocus(move |sender, _| {
            contain("text_field.GotFocus", || {
                if let Some(Field::Plain(text)) = of(sender.as_ref()) {
                    menus::editing(Some(&text));
                }
            })
        })?);
    }
    Ok(revokers)
}

impl NativeElement for NativeTextField {
    type Host = WinHost;

    fn layout(&self, window: &mut Window, cx: &mut App) -> Style {
        let font = self
            .font_size
            .map_or_else(|| font_size_for(self.control_size), f64::from);
        let kind = self.kind;
        let fitted = measured(
            window,
            cx,
            kind.class(),
            font.to_bits(),
            labelled("", font as f32, FIELD_WIDTH as f32),
            || {
                let field = Field::make(kind)?;
                field.inspectable().cast::<Control>()?.SetFontSize(font)?;
                // Room for a few words, as the field would have had without a measure.
                field
                    .inspectable()
                    .cast::<FrameworkElement>()?
                    .SetMinWidth(FIELD_WIDTH)?;
                field.inspectable().cast()
            },
        );
        with_width(fitted, self.stretch.then(|| relative(1.).into()))
    }

    fn paint(&mut self, slot: Slot, window: &mut Window, cx: &mut App) {
        let slot = super::snapped(slot, window);
        let kind = self.kind;
        let Some(FieldLive(live, field, held, commands)) =
            place(&slot, cx, kind.class(), |events, key| {
                let field = Field::make(kind)?;
                let held = Held::default();
                let commands = Rc::new(Commands::default());
                let mut revokers = wire(&field, events, key, &held, &commands)?;
                if let Field::Combo(combo) = &field {
                    // An editable ComboBox drops text written before its template applied.
                    let shown: Held<String> = held.clone();
                    let loaded = combo.cast::<FrameworkElement>()?.Loaded(move |sender, _| {
                        contain("text_field.Loaded", || {
                            let combo = sender.as_ref().and_then(|s| s.cast::<ComboBox>().ok());
                            if let (Some(combo), Some(text)) = (combo, shown.shows(|t| t.cloned()))
                            {
                                report("combo.text", combo.SetText(&text));
                            }
                        })
                    })?;
                    revokers.push(loaded);
                }
                let (live, element) = Live::new(field.inspectable(), revokers)?;
                Ok((FieldLive(live, field, held, commands), element))
            })
        else {
            return;
        };
        *commands.0.borrow_mut() = if self.on_command.is_some() {
            self.commands
        } else {
            &[]
        };
        commands.1.set(self.on_cancel.is_some());

        let shadow = &mut *live.shadow.borrow_mut();
        if changed(&mut shadow.placeholder, self.placeholder.clone()) {
            report(
                "field.placeholder",
                field.set_placeholder(&self.placeholder),
            );
        }
        if let Field::Combo(combo) = &field {
            if changed(&mut shadow.items, self.items.clone()) {
                let result = (|| -> Result<()> {
                    let items = combo.cast::<winui::bindings::ItemsControl>()?.Items()?;
                    items.Clear()?;
                    for item in &self.items {
                        items.Append(&text(item)?)?;
                    }
                    Ok(())
                })();
                report("combo.items", result);
            }
        }
        let font = self
            .font_size
            .map_or_else(|| font_size_for(self.control_size), f64::from);
        sync_font_size(&live.control, &mut shadow.font, font);
        let face = weight(self.weight.unwrap_or(FontWeight::NORMAL));
        if changed(&mut shadow.weight, face.weight) {
            report("field.weight", live.control.SetFontWeight(face));
        }
        // Only TextBox aligns its text; Segoe UI's digits are already of one width.
        if let Field::Plain(text_box) = &field {
            if changed(&mut shadow.align, self.align) {
                let align = match self.align {
                    LabelAlign::Natural | LabelAlign::Left => TextAlignment::Start,
                    LabelAlign::Center => TextAlignment::Center,
                    LabelAlign::Right => TextAlignment::End,
                };
                report("field.align", text_box.SetTextAlignment(align));
            }
        }
        if changed(&mut shadow.borderless, self.borderless) {
            let width = if self.borderless { 0. } else { 1. };
            let result = live.control.SetBorderThickness(Thickness {
                left: width,
                top: width,
                right: width,
                bottom: 1.,
            });
            report("field.border", result);
        }
        // The app's text lags typing until each change's handler ran; see `Held`.
        if held.write(self.text.to_string()) {
            report("field.text", held.quiet(|| field.set_text(&self.text)));
        }
        sync_enabled(&live.control, &mut shadow.enabled, self.enabled);
        live.sync_name(self.accessible_label.as_ref(), "");

        let host = &slot.host;
        slot.on_change(ValueKind::Text, held.acking(self.on_change.take()));
        host.on_change_channel(
            slot.key,
            channel(slot.key, "submit"),
            ValueKind::Text,
            self.on_submit.take(),
        );
        host.on_change_channel(
            slot.key,
            channel(slot.key, "cancel"),
            ValueKind::Text,
            self.on_cancel.take(),
        );
        host.on_event_channel(
            slot.key,
            channel(slot.key, "command"),
            pass::<(String, String)>(),
            self.on_command.take(),
        );

        if let Some(selected) = &self.editing {
            if !shadow.edited {
                shadow.edited = true;
                let result = (|| -> Result<()> {
                    let element: UIElement = field.inspectable().cast()?;
                    element.Focus(FocusState::Programmatic)?;
                    if let Field::Plain(text_box) = &field {
                        // `editing` counts chars; XAML selections count UTF-16 units.
                        let units = |chars: usize| {
                            self.text
                                .chars()
                                .take(chars)
                                .map(char::len_utf16)
                                .sum::<usize>() as i32
                        };
                        let (start, end) = (units(selected.start), units(selected.end));
                        text_box.Select(start, (end - start).max(0))?;
                    }
                    Ok(())
                })();
                report("field.editing", result);
            }
        }
    }
}

crate::core::element::hosted_element!(NativeTextField);
