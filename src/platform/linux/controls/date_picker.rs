//! A date as GNOME apps show one: a button with the date that opens a `GtkCalendar` popover,
//! or the calendar inline for the graphical style; time rows are spin buttons.
//!
//! Arrows move by day and week, Page Up and Down by month, Home and End to the month's ends,
//! Enter picks. The week starts on the locale's first weekday (Sunday for the territories that
//! use it, else Monday). Month and day names are English.

use chrono::{
    DateTime, Datelike, Days, Local, Months, NaiveDate, NaiveDateTime, NaiveTime, TimeZone,
    Timelike, Weekday,
};
use gpui::{
    AnyElement, App, Bounds, InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Pixels,
    Role, SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
    px,
};

use super::button::{Look, fills};
use super::{BOLD, Disabled, Focus, control_height, keyed, shape, text_base};
use crate::controls::{DateElements, DatePickerStyle, NativeDatePicker, native_stepper};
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
        Some(t) if SUNDAY.contains(&t) => Weekday::Sun,
        Some(t) if SATURDAY.contains(&t) => Weekday::Sat,
        _ => Weekday::Mon,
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
pub(crate) fn grid(month: NaiveDate, first: Weekday) -> [NaiveDate; 42] {
    let start = month.with_day(1).unwrap_or(month);
    let back = (7 + start.weekday().num_days_from_monday() - first.num_days_from_monday()) % 7;
    let first_cell = start - Days::new(u64::from(back));
    std::array::from_fn(|i| first_cell + Days::new(i as u64))
}

/// Where a key moves the highlighted day.
pub(crate) fn move_day(day: NaiveDate, key: &str) -> Option<NaiveDate> {
    match key {
        "left" => day.checked_sub_days(Days::new(1)),
        "right" => day.checked_add_days(Days::new(1)),
        "up" => day.checked_sub_days(Days::new(7)),
        "down" => day.checked_add_days(Days::new(7)),
        "pageup" => day.checked_sub_months(Months::new(1)),
        "pagedown" => day.checked_add_months(Months::new(1)),
        "home" => day.with_day(1),
        "end" => (day.with_day(1)? + Months::new(1)).pred_opt(),
        _ => None,
    }
}

fn local(seconds: f64) -> Option<DateTime<Local>> {
    if !seconds.is_finite() {
        return None;
    }
    let whole = seconds.floor();
    let nanos = ((seconds - whole) * 1e9) as u32;
    Local.timestamp_opt(whole as i64, nanos).single()
}

fn seconds_of(date: NaiveDateTime) -> Option<f64> {
    Local
        .from_local_datetime(&date)
        .earliest()
        .map(|d| d.timestamp() as f64 + f64::from(d.timestamp_subsec_nanos()) / 1e9)
}

pub(crate) fn face(date: NaiveDateTime, elements: DateElements, twelve: bool) -> String {
    let day = format!(
        "{} {} {}",
        date.day(),
        &MONTHS[date.month0() as usize][..3],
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
        DateElements::YearMonth => format!("{} {}", MONTHS[date.month0() as usize], date.year()),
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
    date: NaiveDateTime,
    face: SharedString,
    face_for: (u64, DateElements, bool),
    shown_month: NaiveDate,
    highlight: NaiveDate,
}

fn anchor(state: &mut PickerState) -> &mut Anchor {
    &mut state.anchor
}

fn today() -> NaiveDateTime {
    Local::now().naive_local()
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
        self.date = local(seconds).map_or_else(today, |d| d.naive_local());
        self.face = face(self.date, elements, twelve).into();
        if moved {
            self.shown_month = self.date.date();
            self.highlight = self.date.date();
        }
    }
}

type Change = std::rc::Rc<dyn Fn(&f64, &mut Window, &mut App)>;

struct Month {
    shown: NaiveDate,
    selected: NaiveDate,
    highlight: NaiveDate,
}

fn shift(state: &gpui::Entity<PickerState>, months: i32, cx: &mut App) {
    state.update(cx, |state, cx| {
        let moved = if months >= 0 {
            state
                .shown_month
                .checked_add_months(Months::new(months as u32))
        } else {
            state
                .shown_month
                .checked_sub_months(Months::new(months.unsigned_abs()))
        };
        if let Some(month) = moved {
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
                MONTHS[shown.month0() as usize].into(),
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
            let day = first.num_days_from_monday() + i;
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
                        .id(("ng-cal-day", day.num_days_from_ce() as usize))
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
    day: NaiveDate,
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
    if let (Some(seconds), Some(handler)) = (seconds_of(day.and_time(time)), handler) {
        handler(&seconds, window, cx);
    }
}

fn time_row(date: NaiveDateTime, seconds: bool, handler: Option<Change>) -> AnyElement {
    let set = move |hour: u32, minute: u32, second: u32| {
        let handler = handler.clone();
        move |window: &mut Window, cx: &mut App| {
            let Some(time) = NaiveTime::from_hms_opt(hour, minute, second) else {
                return;
            };
            if let (Some(seconds), Some(handler)) =
                (seconds_of(date.date().and_time(time)), &handler)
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
                .on_change(move |v, window, cx| hour_set(*v as u32, m, s)(window, cx)),
        )
        .child(":")
        .child(
            native_stepper("ng-time-minute", f64::from(m))
                .range(0., 59.)
                .wraps(true)
                .on_change(move |v, window, cx| minute_set(h, *v as u32, s)(window, cx)),
        )
        .when(seconds, |this| {
            this.child(":").child(
                native_stepper("ng-time-second", f64::from(s))
                    .range(0., 59.)
                    .wraps(true)
                    .on_change(move |v, window, cx| second_set(h, m, *v as u32)(window, cx)),
            )
        })
        .into_any_element()
}

impl ComposedElement for NativeDatePicker {
    fn render(&mut self, window: &mut Window, cx: &mut App) -> AnyElement {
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
            .aria_label(label.clone())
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

    fn date(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    #[test]
    fn the_week_starts_where_the_locale_starts_it() {
        assert_eq!(first_weekday("en_US.UTF-8"), Weekday::Sun);
        assert_eq!(first_weekday("de_DE.UTF-8"), Weekday::Mon);
        assert_eq!(first_weekday("en_GB"), Weekday::Mon);
        assert_eq!(first_weekday("ar_EG.UTF-8@latin"), Weekday::Sat);
        assert_eq!(first_weekday("C"), Weekday::Mon);
        assert_eq!(first_weekday(""), Weekday::Mon);
    }

    #[test]
    fn the_grid_starts_on_the_first_weekday_on_or_before_the_first() {
        let november = date(2026, 11, 1);
        let monday = grid(november, Weekday::Mon);
        assert_eq!(monday[0], date(2026, 10, 26));
        assert_eq!(monday[6], date(2026, 11, 1));
        let sunday = grid(november, Weekday::Sun);
        assert_eq!(sunday[0], date(2026, 11, 1));
        assert_eq!(sunday[41], date(2026, 12, 12));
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
    fn the_face_follows_the_elements_and_the_clock_format() {
        let at = date(2026, 11, 29).and_hms_opt(14, 5, 9).unwrap();
        assert_eq!(face(at, DateElements::Date, false), "29 Nov 2026");
        assert_eq!(face(at, DateElements::Time, false), "14:05");
        assert_eq!(face(at, DateElements::Time, true), "2:05 PM");
        assert_eq!(face(at, DateElements::TimeSeconds, false), "14:05:09");
        assert_eq!(face(at, DateElements::YearMonth, false), "November 2026");
        assert!(local(f64::NAN).is_none());
        assert!(local(1e300).is_none());
    }
}
