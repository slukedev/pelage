//! A completion fill driven by `use_keyed_state` and `Animated` inside a view's `render`, the way
//! an app writes it: rows in a scroll view, each with a check that fills when clicked, held for a
//! moment and then removed. Every render prints the time and each filling check's value, so a
//! run shows whether frames keep coming while the value moves and stop once it lands.
//!
//! `scripts/linux/animated_fill.sh` clicks the first check under Xvfb and fails when the fill
//! drew too few frames, never moved or kept drawing after it ended.
//!
//! The row must keep rendering until its fill has shown: keyed state lives only while its key is
//! drawn, so a row that a data reload removes mid-move takes its fill with it. Hold such reloads
//! until the move ends, as `complete` here holds the row.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, Bounds, Context, Render, ScrollHandle, Window, WindowBounds, div, prelude::*,
    px, size,
};
use pelage::kit::{Animated, Animation, Control, Easing, Spring};
use pelage::{MenuEntry, Theme, native_context_menu, native_root, native_scroll, tokens};

/// Adwaita's critically damped spring, as an app's check uses on Linux.
const MOVE: Easing = Easing::Spring(Spring::new(0.2, 1.));
const HOLD: Duration = Duration::from_millis(450);

struct Probe {
    rows: Vec<&'static str>,
    completing: HashMap<&'static str, Instant>,
    hidden: HashSet<&'static str>,
    scroll: ScrollHandle,
    opened: Instant,
}

impl Probe {
    fn complete(&mut self, row: &'static str, cx: &mut Context<Self>) {
        if self.completing.contains_key(row) || self.hidden.contains(row) {
            return;
        }
        println!("click {} ms {row}", self.opened.elapsed().as_millis());
        self.completing.insert(row, Instant::now());
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(HOLD).await;
            let _ = this.update(cx, |this, cx| {
                this.completing.remove(row);
                this.hidden.insert(row);
                println!("hidden {} ms {row}", this.opened.elapsed().as_millis());
                cx.notify();
            });
        })
        .detach();
    }

    fn row(&self, row: &'static str, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let reduced = Theme::global(cx).reduced_motion;
        let completing = self.completing.get(row).copied();
        let fill = window.use_keyed_state(format!("done-{row}"), cx, |_, _| Animated::new(0.));
        let target = if completing.is_some() { 1. } else { 0. };
        fill.update(cx, |fill, _| fill.set(target, MOVE, reduced));
        let value = fill.read(cx).value(window);
        if let Some(started) = completing {
            println!(
                "render {:>5} ms {row} value {value:.3}",
                self.opened.elapsed().as_millis()
            );
            if started.elapsed() > Duration::from_millis(100) && value == 0. {
                println!(
                    "stuck: {row} has not moved {:?} after the click",
                    started.elapsed()
                );
            }
        }
        let this = cx.entity().downgrade();
        let id = format!("check-{row}");
        let control = Control::new(id.clone(), true, window, cx);
        let check = control
            .attach(div().id(id), cx)
            .flex_none()
            .size(px(44.))
            .flex()
            .items_center()
            .justify_center()
            .on_click(move |_, _, cx| {
                let _ = this.update(cx, |this, cx| this.complete(row, cx));
            })
            .child(
                div()
                    .relative()
                    .size(px(20.))
                    .rounded_full()
                    .border_2()
                    .border_color(gpui::black())
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .rounded_full()
                            .bg(Theme::global(cx).accent)
                            .opacity(value),
                    ),
            );
        let line = div()
            .id(format!("row-{row}"))
            .w_full()
            .h(px(44.))
            .flex()
            .items_center()
            .child(check)
            .child(row);
        native_context_menu(format!("menu-{row}"), line)
            .entries([MenuEntry::item("Mark as Done")])
            .into_any_element()
    }
}

impl Render for Probe {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        println!("frame {:>5} ms", self.opened.elapsed().as_millis());
        let shown: Vec<_> = self
            .rows
            .iter()
            .copied()
            .filter(|row| !self.hidden.contains(row))
            .collect();
        let rows: Vec<_> = shown
            .into_iter()
            .map(|row| self.row(row, window, cx))
            .collect();
        let list = div().flex().flex_col().children(rows);
        let page = div()
            .size_full()
            .bg(tokens::window_background())
            .child(native_scroll("rows", &self.scroll).child(list));
        native_root(page).header_bar(false)
    }
}

fn main() {
    gpui_platform::application().run(|cx: &mut App| {
        tokens::init(cx);
        let bounds = Bounds::centered(None, size(px(240.), px(200.)), cx);
        let window = cx
            .open_window(
                gpui::WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                |_, cx| {
                    cx.new(|_| Probe {
                        rows: vec!["First", "Second", "Third"],
                        completing: HashMap::new(),
                        hidden: HashSet::new(),
                        scroll: ScrollHandle::new(),
                        opened: Instant::now(),
                    })
                },
            )
            .expect("open the probe window");
        let duration = Animation::new(MOVE, false).easing.duration();
        println!("move lasts {} ms", duration.as_millis());
        // With `ANIMATED_FILL_CLICK=0` the probe completes the first row itself.
        if std::env::var_os("ANIMATED_FILL_CLICK").is_some_and(|v| v == "0") {
            cx.spawn(async move |cx| {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let _ = window.update(cx, |probe, _, cx| probe.complete("First", cx));
            })
            .detach();
        }
        cx.spawn(async move |cx| {
            cx.background_executor().timer(Duration::from_secs(6)).await;
            println!("quit");
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
}
