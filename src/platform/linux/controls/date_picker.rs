//! A date as GNOME apps show one: a button with the date that opens a `GtkCalendar` popover,
//! or the calendar inline for the graphical style; time rows are spin buttons.
//!
//! Arrows move by day and week, Page Up and Down by month, Home and End to the month's ends,
//! Enter picks. The week starts on the locale's first weekday (Sunday for the territories that
//! use it, else Monday). Month and day names are English.

use gpui::{
    AnyElement, App, Bounds, InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Pixels,
    Role, SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
    px,
};
use jiff::civil::{Date, DateTime, Time, Weekday};
use jiff::tz::{AmbiguousOffset, TimeZone};
use jiff::{Span, Timestamp, ZonedDateTime};

use super::button::{Look, fills};
use super::{BOLD, Disabled, Focus, control_height, keyed, shape, text_base};
use crate::controls::{DateElements, DatePickerStyle, NativeDatePicker, native_stepper};
use crate::core::a11y::accessible_name;
use crate::core::element::{ComposedElement, composed_element};
use crate::platform::linux::controls::FocusStop;
use crate::platform::linux::glyph::Glyph;
use crate::platform::linux::popover::{self, Anchor};
use crate::platform::linux::settings::DesktopSettings;
use crate::platform::linux::style::{Palette, palette};

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// The week's first day for a POSIX locale name such as `en_US.UTF-8`.
pub(crate) fn first_weekday(locale: &str) -> Weekday {
    let territory = locale
        .split(['.', '@'])
        .next()
        .and_then(|name| name.split_once('_'))
        .map(|(_, territory)| territory);
    const SUNDAY: [&str; 21] = [
        "US", "CA", "MX", "BR", "JP", "KR", "TW", "HK", "IL", "PH", "IN", "ZA", "AU", "SA", "PE",
        "CO", "VE", "GT", "HN", "PR", "DO",
    ];
    const SATURDAY: [&str; 8] = ["AE", "AF", "BH", "DZ", "EG", "IQ", "IR", "KW"];
    match territory {
        Some(t) if SUNDAY.contains(&t) => Weekday::Sunday,
        Some(t) if SATURDAY.contains(&t) => Weekday::Saturday,
        _ => Weekday::Monday,
    }
}

/// The week's first day for this process's locale, read from the environment once.
fn locale_first_weekday() -> Weekday {
    static FIRST: std::sync::OnceLock<Weekday> = std::sync::OnceLock::new();
    *FIRST.get_or_init(|| {
        let locale = ["LC_ALL", "LC_TIME", "LANG"]
            .iter()
            .filter_map(|key| std::env::var(key).ok())
            .find(|value| !value.is_empty())
            .unwrap_or_default();
        first_weekday(&locale)
    })
}

/// The six weeks shown for `month`, starting on `first`.
pub(crate) fn grid(month: Date, first: Weekday) -> [Date; 42] {
    let start = month.first_of_month();
    let back = start.weekday().since(first);
    let first_cell = start.saturating_sub(Span::new().days(back));
    std::array::from_fn(|i| first_cell.saturating_add(Span::new().days(i as i64)))
}

/// Where a key moves the highlighted day.
pub(crate) fn move_day(day: Date, key: &str) -> Option<Date> {
    let by = match key {
        "left" => Span::new().days(-1),
        "right" => Span::new().days(1),
        "up" => Span::new().days(-7),
        "down" => Span::new().days(7),
        "pageup" => Span::new().months(-1),
        "pagedown" => Span::new().months(1),
        "home" => return Some(day.first_of_month()),
        "end" => return Some(day.last_of_month()),
        _ => return None,
    };
    day.checked_add(by).ok()
}

fn month_name(date: Date) -> &'static str {
    MONTHS[(date.month() - 1) as usize]
}

fn day_key(day: Date) -> usize {
    (i32::from(day.year()) + 10_000) as usize * 400 + day.day_of_year() as usize
}

fn local_in(seconds: f64, zone: &TimeZone) -> Option<DateTime> {
    if !seconds.is_finite() {
        return None;
    }
    let whole = seconds.floor();
    let nanos = ((seconds - whole) * 1e9) as i32;
    let instant = Timestamp::new(whole as i64, nanos).ok()?;
    Some(zone.to_datetime(instant))
}

/// The earlier of two repeated wall times; none for a time skipped by a forward shift.
fn seconds_in(date: DateTime, zone: &TimeZone) -> Option<f64> {
    let offset = match zone.to_ambiguous_timestamp(date).offset() {
        AmbiguousOffset::Unambiguous { offset } => offset,
        AmbiguousOffset::Fold { before, .. } => before,
        AmbiguousOffset::Gap { .. } => return None,
    };
    let instant = offset.to_timestamp(date).ok()?;
    Some(instant.as_second() as f64 + f64::from(instant.subsec_nanosecond()) / 1e9)
}

fn local(seconds: f64) -> Option<DateTime> {
    local_in(seconds, &TimeZone::system())
}

fn seconds_of(date: DateTime) -> Option<f64> {
    seconds_in(date, &TimeZone::system())
}

pub(crate) fn face(date: DateTime, elements: DateElements, twelve: bool) -> String {
    let day = format!(
        "{} {} {}",
        date.day(),
        &month_name(date.date())[..3],
        date.year()
    );
    let time = |seconds: bool| {
        let (hour, minute, second) = (date.hour(), date.minute(), date.second());
        let clock = if twelve {
            let h = if hour % 12 == 0 { 12 } else { hour % 12 };
            let suffix = if hour < 12 { "AM" } else { "PM" };
            match seconds {
                true => format!("{h}:{minute:02}:{second:02} {suffix}"),
                false => format!("{h}:{minute:02} {suffix}"),
            }
        } else if seconds {
            format!("{hour:02}:{minute:02}:{second:02}")
        } else {
            format!("{hour:02}:{minute:02}")
        };
        clock
    };
    match elements {
        DateElements::Date => day,
        DateElements::YearMonth => format!("{} {}", month_name(date.date()), date.year()),
        DateElements::Time => time(false),
        DateElements::TimeSeconds => time(true),
        DateElements::DateTime => format!("{day}  {}", time(false)),
        DateElements::DateTimeSeconds => format!("{day}  {}", time(true)),
    }
}

struct PickerState {
    focus: Focus,
    anchor: Anchor,
    seconds: f64,
    date: DateTime,
    face: SharedString,
    face_for: (u64, DateElements, bool),
    shown_month: Date,
    highlight: Date,
}

fn anchor(state: &mut PickerState) -> &mut Anchor {
    &mut state.anchor
}

fn today() -> DateTime {
    ZonedDateTime::now().datetime()
}

impl PickerState {
    /// Converts through the local zone only when the app's value or the format changes.
    fn sync(&mut self, seconds: f64, elements: DateElements, twelve: bool) {
        let key = (seconds.to_bits(), elements, twelve);
        if self.face_for == key {
            return;
        }
        let moved = self.face_for.0 != key.0;
        self.face_for = key;
        self.seconds = seconds;
        self.date = local(seconds).unwrap_or_else(today);
        self.face = face(self.date, elements, twelve).into();
        if moved {
            self.shown_month = self.date.date();
            self.highlight = self.date.date();
        }
    }
}

type Change = std::rc::Rc<dyn Fn(&f64, &mut Window, &mut App)>;

struct Month {
    shown: Date,
    selected: Date,
    highlight: Date,
}

/// The same day `months` away, clamped to the end of a shorter month.
pub(crate) fn shift_month(month: Date, months: i32) -> Option<Date> {
    month.checked_add(Span::new().months(months)).ok()
}

fn shift(state: &gpui::Entity<PickerState>, months: i32, cx: &mut App) {
    state.update(cx, |state, cx| {
        if let Some(month) = shift_month(state.shown_month, months) {
            state.shown_month = month;
        }
        cx.notify();
    })
}

fn stepper_arrows(
    id: &'static str,
    label: SharedString,
    state: &gpui::Entity<PickerState>,
    step: i32,
    p: &Palette,
) -> gpui::Div {
    let hover = p.fg(p.alpha.hover);
    let arrow = |i: usize, glyph, by: i32| {
        let target = state.clone();
        div()
            .id((id, i))
            .flex()
            .items_center()
            .justify_center()
            .size(px(28.))
            .rounded(p.radius.button)
            .hover(move |s| s.bg(hover))
            .on_click(move |_, _, cx| shift(&target, by, cx))
            .child(shape(glyph, px(16.), p.fg))
    };
    div()
        .flex()
        .items_center()
        .gap(px(2.))
        .child(arrow(0, Glyph::PanStart, -step))
        .child(
            div()
                .min_w(px(88.))
                .flex()
                .justify_center()
                .font_weight(BOLD)
                .child(label),
        )
        .child(arrow(1, Glyph::PanEnd, step))
}

/// `GtkCalendar`: month and year steppers, the weekday initials and six weeks of days.
fn calendar(
    state: &gpui::Entity<PickerState>,
    month: Month,
    p: &Palette,
    show_days: bool,
    keyboard: bool,
    on_change: Option<Change>,
    close: bool,
) -> AnyElement {
    let Month {
        shown,
        selected,
        highlight,
    } = month;
    let mut body = div().flex().flex_col().gap(px(6.)).child(
        div()
            .flex()
            .justify_between()
            .items_center()
            .gap(px(12.))
            .child(stepper_arrows(
                "ng-cal-month",
                month_name(shown).into(),
                state,
                1,
                p,
            ))
            .child(stepper_arrows(
                "ng-cal-year",
                shown.year().to_string().into(),
                state,
                12,
                p,
            )),
    );
    if show_days {
        let first = locale_first_weekday();
        let mut names = div().flex();
        for i in 0..7 {
            let day = first.to_monday_zero_offset() + i;
            let name = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"][(day % 7) as usize];
            names = names.child(
                div()
                    .w(px(34.))
                    .flex()
                    .justify_center()
                    .text_size(p.font_size / 1.2)
                    .text_color(p.dim())
                    .child(name),
            );
        }
        body = body.child(names);
        let now = today().date();
        for week in grid(shown, first).chunks(7) {
            let mut row = div().flex();
            for &day in week {
                let outside = day.month() != shown.month();
                let is_selected = day == selected;
                let focused = keyboard && day == highlight;
                let pick_state = state.clone();
                let handler = on_change.clone();
                let hover = p.fg(p.alpha.hover);
                row = row.child(
                    div()
                        .id(("ng-cal-day", day_key(day)))
                        .role(Role::Cell)
                        .aria_selected(is_selected)
                        .relative()
                        .w(px(34.))
                        .h(px(32.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(p.radius.button)
                        .when(outside, |this| this.text_color(p.fg(p.alpha.dimmer)))
                        .when(day == now, |this| this.font_weight(BOLD))
                        .when(is_selected, |this| {
                            this.bg(p.accent_bg).text_color(p.accent_fg)
                        })
                        .when(!is_selected, |this| this.hover(move |s| s.bg(hover)))
                        .on_click(move |_, window, cx| {
                            pick(&pick_state, day, close, handler.as_ref(), window, cx)
                        })
                        .child(day.day().to_string())
                        .when(focused, |this| {
                            this.child(super::ring(p.radius.button, -2., p.focus_ring))
                        }),
                );
            }
            body = body.child(row);
        }
    }
    let key_state = state.clone();
    div()
        .id("ng-calendar")
        .on_key_down(move |event: &KeyDownEvent, window, cx| {
            let key = event.keystroke.key.as_str();
            let highlight = key_state.read(cx).highlight;
            if matches!(key, "enter" | "space") {
                cx.stop_propagation();
                pick(&key_state, highlight, close, on_change.as_ref(), window, cx);
                return;
            }
            let Some(next) = move_day(highlight, key) else {
                return;
            };
            cx.stop_propagation();
            key_state.update(cx, |state, cx| {
                state.highlight = next;
                state.shown_month = next;
                cx.notify();
            });
        })
        .child(body)
        .into_any_element()
}

fn pick(
    state: &gpui::Entity<PickerState>,
    day: Date,
    close: bool,
    handler: Option<&Change>,
    window: &mut Window,
    cx: &mut App,
) {
    let time = state.read(cx).date.time();
    let restore = state.read(cx).focus.handle.clone();
    state.update(cx, |state, cx| {
        state.highlight = day;
        state.shown_month = day;
        if close {
            state.anchor.open = false;
        }
        cx.notify();
    });
    if close {
        window.focus(&restore, cx);
    }
    if let (Some(seconds), Some(handler)) = (seconds_of(day.to_datetime(time)), handler) {
        handler(&seconds, window, cx);
    }
}

fn time_row(date: DateTime, seconds: bool, handler: Option<Change>) -> AnyElement {
    let set = move |hour: i8, minute: i8, second: i8| {
        let handler = handler.clone();
        move |window: &mut Window, cx: &mut App| {
            let Ok(time) = Time::new(hour, minute, second, 0) else {
                return;
            };
            if let (Some(seconds), Some(handler)) =
                (seconds_of(date.date().to_datetime(time)), &handler)
            {
                handler(&seconds, window, cx);
            }
        }
    };
    let (h, m, s) = (date.hour(), date.minute(), date.second());
    let hour_set = set.clone();
    let minute_set = set.clone();
    let second_set = set;
    div()
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .child(
            native_stepper("ng-time-hour", f64::from(h))
                .range(0., 23.)
                .wraps(true)
                .on_change(move |v, window, cx| hour_set(*v as i8, m, s)(window, cx)),
        )
        .child(":")
        .child(
            native_stepper("ng-time-minute", f64::from(m))
                .range(0., 59.)
                .wraps(true)
                .on_change(move |v, window, cx| minute_set(h, *v as i8, s)(window, cx)),
        )
        .when(seconds, |this| {
            this.child(":").child(
                native_stepper("ng-time-second", f64::from(s))
                    .range(0., 59.)
                    .wraps(true)
                    .on_change(move |v, window, cx| second_set(h, m, *v as i8)(window, cx)),
            )
        })
        .into_any_element()
}

impl ComposedElement for NativeDatePicker {
    fn render(&mut self, window: &mut Window, cx: &mut App) -> AnyElement {
        let name = accessible_name(self.accessible_label.as_ref());
        let p = palette();
        let twelve = cx
            .try_global::<DesktopSettings>()
            .is_some_and(|settings| settings.clock_12h);
        let now = today();
        let state = keyed(window, cx, |cx| PickerState {
            focus: Focus::new(cx),
            anchor: Anchor::new(cx),
            seconds: f64::NAN,
            date: now,
            face: SharedString::default(),
            face_for: (u64::MAX, DateElements::Date, false),
            shown_month: now.date(),
            highlight: now.date(),
        });
        let (seconds, elements) = (self.seconds, self.elements);
        state.update(cx, |state, _| state.sync(seconds, elements, twelve));
        let has_date = !matches!(elements, DateElements::Time | DateElements::TimeSeconds);
        let has_time = !matches!(elements, DateElements::Date | DateElements::YearMonth);
        let with_seconds = matches!(
            elements,
            DateElements::TimeSeconds | DateElements::DateTimeSeconds
        );
        let enabled = self.enabled;
        let handler = self.on_change.clone().filter(|_| enabled);
        let read = state.read(cx);
        let keyboard =
            read.anchor.focus.contains_focused(window, cx) && window.last_input_was_keyboard();
        let date = read.date;
        let month = Month {
            shown: read.shown_month,
            selected: read.date.date(),
            highlight: read.highlight,
        };

        if self.style == DatePickerStyle::Graphical {
            let focus = read.focus.handle.clone();
            let ring = read.focus.ring(window, &p, p.radius.card, -1.);
            return text_base(div(), &p)
                .id(self.id.clone())
                .focus_stop(&focus, enabled)
                .relative()
                .flex()
                .flex_col()
                .gap(px(8.))
                .p(px(8.))
                .rounded(p.radius.card)
                .bg(p.card_bg)
                .text_color(p.fg)
                .disabled_look(enabled, &p)
                .when(has_date, |this| {
                    this.child(calendar(
                        &state,
                        month,
                        &p,
                        elements != DateElements::YearMonth,
                        focus.is_focused(window) && window.last_input_was_keyboard(),
                        handler.clone(),
                        false,
                    ))
                })
                .when(has_time, |this| {
                    this.child(time_row(date, with_seconds, handler.clone()))
                })
                .children(ring)
                .into_any_element();
        }

        let fill = fills(&p, Look::Raised, false);
        let ring = read.focus.ring(window, &p, p.radius.button, -2.);
        let focus = read.focus.handle.clone();
        let open = read.anchor.open;
        let trigger = read.anchor.trigger;
        let panel_focus = read.anchor.focus.clone();
        let label = read.face.clone();
        let popover = open.then(|| {
            let content = div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .when(has_date, |this| {
                    this.child(calendar(
                        &state,
                        month,
                        &p,
                        elements != DateElements::YearMonth,
                        keyboard,
                        handler.clone(),
                        !has_time,
                    ))
                })
                .when(has_time, |this| {
                    this.child(time_row(date, with_seconds, handler.clone()))
                });
            popover::attached(
                &state,
                anchor,
                trigger,
                &panel_focus,
                focus.clone(),
                &p,
                content,
            )
        });
        let open_state = state.clone();
        let store = state.clone();
        text_base(div(), &p)
            .id(self.id.clone())
            .role(Role::DateTimeInput)
            .aria_expanded(open)
            .map(|this| match &name {
                Some(name) => this.aria_label(name.clone()).aria_value(label.clone()),
                None => this.aria_label(label.clone()),
            })
            .focus_stop(&focus, enabled)
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.))
            .h(control_height(crate::core::value::ControlSize::Regular))
            .px(px(12.))
            .rounded(p.radius.button)
            .bg(if open { fill.active } else { fill.rest })
            .text_color(fill.text)
            .font_features(super::label::TABULAR.clone())
            .when(enabled, |this| {
                this.hover(move |s| s.bg(fill.hover))
                    .active(move |s| s.bg(fill.active))
                    .on_click(move |_, window, cx| {
                        open_state.update(cx, |state, cx| {
                            state.shown_month = state.date.date();
                            state.highlight = state.date.date();
                            state.anchor.show(window, cx);
                            cx.notify();
                        })
                    })
            })
            .disabled_look(enabled, &p)
            .child(shape(
                if has_date {
                    Glyph::Calendar
                } else {
                    Glyph::PanDown
                },
                px(16.),
                fill.text,
            ))
            .child(div().whitespace_nowrap().child(label))
            .child(popover::track_bounds(
                move |bounds: Bounds<Pixels>, _, cx| {
                    store.update(cx, |state, _| state.anchor.trigger = bounds);
                },
            ))
            .children(ring)
            .children(popover)
            .into_any_element()
    }
}

composed_element!(NativeDatePicker);

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    fn new_york() -> TimeZone {
        TimeZone::posix("EST5EDT,M3.2.0,M11.1.0").unwrap()
    }

    #[test]
    fn the_week_starts_where_the_locale_starts_it() {
        assert_eq!(first_weekday("en_US.UTF-8"), Weekday::Sunday);
        assert_eq!(first_weekday("de_DE.UTF-8"), Weekday::Monday);
        assert_eq!(first_weekday("en_GB"), Weekday::Monday);
        assert_eq!(first_weekday("ar_EG.UTF-8@latin"), Weekday::Saturday);
        assert_eq!(first_weekday("C"), Weekday::Monday);
        assert_eq!(first_weekday(""), Weekday::Monday);
    }

    #[test]
    fn the_grid_starts_on_the_first_weekday_on_or_before_the_first() {
        let november = date(2026, 11, 1);
        let monday = grid(november, Weekday::Monday);
        assert_eq!(monday[0], date(2026, 10, 26));
        assert_eq!(monday[6], date(2026, 11, 1));
        let sunday = grid(november, Weekday::Sunday);
        assert_eq!(sunday[0], date(2026, 11, 1));
        assert_eq!(sunday[41], date(2026, 12, 12));
        let saturday = grid(date(2026, 11, 20), Weekday::Saturday);
        assert_eq!(saturday[0], date(2026, 10, 31));
        assert!(
            saturday
                .windows(2)
                .all(|w| w[0].tomorrow().ok() == Some(w[1]))
        );
    }

    #[test]
    fn the_grid_crosses_the_year_and_keeps_leap_days() {
        let december = grid(date(2026, 12, 1), Weekday::Monday);
        assert_eq!(december[0], date(2026, 11, 30));
        assert_eq!(december[41], date(2027, 1, 10));
        let february = grid(date(2028, 2, 1), Weekday::Monday);
        assert!(february.contains(&date(2028, 2, 29)));
        let common = grid(date(2027, 2, 1), Weekday::Monday);
        assert_eq!(common.iter().filter(|d| d.month() == 2).count(), 28);
        let keys: std::collections::HashSet<_> = december.iter().map(|d| day_key(*d)).collect();
        assert_eq!(keys.len(), 42);
    }

    #[test]
    fn keys_move_by_day_week_and_month_and_clamp_short_months() {
        let jan31 = date(2027, 1, 31);
        assert_eq!(move_day(jan31, "right"), Some(date(2027, 2, 1)));
        assert_eq!(move_day(jan31, "up"), Some(date(2027, 1, 24)));
        assert_eq!(move_day(jan31, "pagedown"), Some(date(2027, 2, 28)));
        assert_eq!(move_day(date(2027, 2, 14), "end"), Some(date(2027, 2, 28)));
        assert_eq!(move_day(date(2027, 2, 14), "home"), Some(date(2027, 2, 1)));
        assert_eq!(move_day(jan31, "x"), None);
    }

    #[test]
    fn months_and_years_clamp_to_short_months_and_leap_days() {
        assert_eq!(
            move_day(date(2028, 1, 31), "pagedown"),
            Some(date(2028, 2, 29))
        );
        assert_eq!(
            move_day(date(2028, 3, 31), "pageup"),
            Some(date(2028, 2, 29))
        );
        assert_eq!(move_day(date(2028, 2, 10), "end"), Some(date(2028, 2, 29)));
        assert_eq!(move_day(date(2100, 2, 10), "end"), Some(date(2100, 2, 28)));
        assert_eq!(move_day(date(2000, 2, 10), "end"), Some(date(2000, 2, 29)));
        assert_eq!(shift_month(date(2028, 2, 29), 12), Some(date(2029, 2, 28)));
        assert_eq!(shift_month(date(2028, 2, 29), -48), Some(date(2024, 2, 29)));
        assert_eq!(shift_month(date(2027, 1, 31), 1), Some(date(2027, 2, 28)));
        assert_eq!(shift_month(date(2027, 3, 31), 1), Some(date(2027, 4, 30)));
        assert_eq!(shift_month(date(9999, 12, 1), 1), None);
        assert_eq!(move_day(date(-9999, 1, 1), "left"), None);
    }

    #[test]
    fn december_and_january_meet() {
        assert_eq!(
            move_day(date(2026, 12, 31), "right"),
            Some(date(2027, 1, 1))
        );
        assert_eq!(move_day(date(2027, 1, 1), "left"), Some(date(2026, 12, 31)));
        assert_eq!(move_day(date(2026, 12, 29), "down"), Some(date(2027, 1, 5)));
        assert_eq!(
            move_day(date(2026, 12, 15), "pagedown"),
            Some(date(2027, 1, 15))
        );
        assert_eq!(
            move_day(date(2027, 1, 10), "pageup"),
            Some(date(2026, 12, 10))
        );
        assert_eq!(shift_month(date(2026, 12, 1), 1), Some(date(2027, 1, 1)));
        assert_eq!(shift_month(date(2027, 1, 1), -1), Some(date(2026, 12, 1)));
    }

    #[test]
    fn values_round_trip_through_the_zone_with_fractions() {
        let zone = new_york();
        for seconds in [0.0, 1.5, -1.25, 1_795_000_000.75, -2_208_988_800.0] {
            let wall = local_in(seconds, &zone).unwrap();
            assert_eq!(seconds_in(wall, &zone), Some(seconds));
        }
        assert_eq!(
            local_in(-0.5, &zone),
            Some(date(1969, 12, 31).at(18, 59, 59, 500_000_000))
        );
        assert!(local_in(f64::INFINITY, &zone).is_none());
    }

    #[test]
    fn dst_skips_have_no_value_and_repeats_take_the_earlier() {
        let zone = new_york();
        let skipped = date(2026, 3, 8).at(2, 30, 0, 0);
        assert_eq!(seconds_in(skipped, &zone), None);
        let before = seconds_in(date(2026, 3, 8).at(1, 59, 59, 0), &zone).unwrap();
        let after = seconds_in(date(2026, 3, 8).at(3, 0, 0, 0), &zone).unwrap();
        assert_eq!(after - before, 1.0);

        let repeated = date(2026, 11, 1).at(1, 30, 0, 0);
        let earlier = seconds_in(repeated, &zone).unwrap();
        assert_eq!(earlier, 1_793_511_000.0);
        assert_eq!(local_in(earlier, &zone), Some(repeated));
        assert_eq!(local_in(earlier + 3600.0, &zone), Some(repeated));

        let midnight = seconds_in(date(2026, 11, 1).at(0, 0, 0, 0), &zone).unwrap();
        let next = seconds_in(date(2026, 11, 2).at(0, 0, 0, 0), &zone).unwrap();
        assert_eq!(next - midnight, 25.0 * 3600.0);
    }

    #[test]
    fn the_face_follows_the_elements_and_the_clock_format() {
        let at = date(2026, 11, 29).at(14, 5, 9, 0);
        assert_eq!(face(at, DateElements::Date, false), "29 Nov 2026");
        assert_eq!(face(at, DateElements::Time, false), "14:05");
        assert_eq!(face(at, DateElements::Time, true), "2:05 PM");
        assert_eq!(face(at, DateElements::TimeSeconds, false), "14:05:09");
        assert_eq!(face(at, DateElements::TimeSeconds, true), "2:05:09 PM");
        assert_eq!(face(at, DateElements::YearMonth, false), "November 2026");
        assert_eq!(
            face(at, DateElements::DateTime, false),
            "29 Nov 2026  14:05"
        );
        let midnight = date(2027, 1, 1).at(0, 7, 0, 0);
        assert_eq!(face(midnight, DateElements::Time, true), "12:07 AM");
        let noon = date(2027, 1, 1).at(12, 0, 0, 0);
        assert_eq!(face(noon, DateElements::Time, true), "12:00 PM");
        assert!(local(f64::NAN).is_none());
        assert!(local(1e300).is_none());
    }
}
