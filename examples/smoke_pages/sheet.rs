//! `NG_SMOKE_PAGE=sheet`: a page that opens a sheet at launch, its header holding Cancel, a
//! title and Save over content GPUI draws. `NG_SMOKE_SHEET=dialog` presents it as the
//! full-screen dialog instead, and `NG_SMOKE_SHEET=page` opens it with a page pushed inside it,
//! with its own Close and Save, whose back arrow the first step taps. The page keeps to the system bars. Save closes the sheet, and
//! only Save logs `smoke: sheet saved`, so a sheet that closes by itself fails the step.

use gpui::{
    App, AppContext, Context, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Window, WindowOptions, div, px,
};
use pelage::core::sidebar::SidebarMetrics;
use pelage::tokens::{SystemColor, accent, system_color};
use pelage::{Detent, SheetHandle, dialog, native_root, present_sheet, sheet, sheet_page};

use super::steps;

const DAYS: [&str; 7] = ["S", "M", "T", "W", "T", "F", "S"];

struct Page;

impl Render for Page {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let metrics = cx
            .try_global::<SidebarMetrics>()
            .cloned()
            .unwrap_or_default();
        native_root(
            div()
                .size_full()
                .bg(system_color(SystemColor::WindowBackground))
                .text_color(system_color(SystemColor::Label))
                .pt(metrics.top)
                .pl(metrics.left + px(16.))
                .pr(metrics.right + px(16.))
                .flex()
                .flex_col()
                .gap(px(16.))
                .child(
                    div()
                        .text_size(px(16.))
                        .text_color(system_color(SystemColor::SecondaryLabel))
                        .child(
                            "A sheet holds a task that belongs to this page. Save keeps its \
                             choices; Cancel, Back or a tap outside it closes it.",
                        ),
                )
                .child("A page under a sheet"),
        )
        .title("Sheets")
    }
}

struct Days {
    on: [bool; 7],
    handle: SheetHandle,
    pushed: bool,
}

impl Days {
    fn new(handle: &SheetHandle, push: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let saved = handle.clone();
        handle.on_primary(cx, move |_, _, cx| {
            log::info!("smoke: sheet saved");
            saved.dismiss(cx);
        });
        if push {
            let handle = handle.clone();
            window.on_next_frame(move |window, cx| {
                let saved = handle.clone();
                // Its own Close and Save, as each step of a flow keeps them.
                let page = sheet_page("Reminder")
                    .subtitle("Every other day")
                    .cancel("Close")
                    .primary("Save", move |_, cx| {
                        log::info!("smoke: sheet saved");
                        saved.dismiss(cx);
                    });
                handle.push_page(page, window, cx, |_, _, _| Reminder);
            });
        }
        Self {
            on: [false, true, false, true, false, false, false],
            handle: handle.clone(),
            pushed: false,
        }
    }
}

/// A page pushed inside the sheet.
struct Reminder;

impl Render for Reminder {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .p(px(16.))
            .text_color(system_color(SystemColor::SecondaryLabel))
            .child("Remind me at 9:00 on the days chosen.")
    }
}

impl Render for Days {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let depth = self.handle.depth();
        if depth > 0 {
            self.pushed = true;
        } else if self.pushed {
            self.pushed = false;
            log::info!("smoke: sheet page popped");
        }
        div()
            .flex()
            .justify_between()
            .p(px(16.))
            .children(DAYS.iter().enumerate().map(|(index, day)| {
                let on = self.on[index];
                div()
                    .id(index)
                    .size(px(40.))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(if on {
                        accent()
                    } else {
                        system_color(SystemColor::SecondarySystemFill)
                    })
                    .text_color(if on {
                        gpui::white()
                    } else {
                        system_color(SystemColor::Label)
                    })
                    .child(*day)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.on[index] = !this.on[index];
                        cx.notify();
                    }))
            }))
    }
}

pub fn open(cx: &mut App) {
    let kind = std::env::var("NG_SMOKE_SHEET").unwrap_or_default();
    let push = kind == "page";
    if push {
        steps::text(1, "Back", "smoke: sheet page popped");
        steps::text(2, "Save", "smoke: sheet saved");
    } else {
        steps::text(1, "Save", "smoke: sheet saved");
    }
    let window = cx
        .open_window(WindowOptions::default(), |_, cx| cx.new(|_| Page))
        .expect("open the sheet page");
    let full = kind == "dialog";
    let _ = window.update(cx, |_, window, cx| {
        let style = if full { dialog() } else { sheet() };
        let style = style
            .title("Repeat")
            .cancel("Cancel")
            .primary("Save")
            .detents([Detent::Fit])
            .on_dismiss(|_| log::info!("smoke: sheet closed"));
        present_sheet(style, window, cx, move |handle, window, cx| {
            Days::new(handle, push, window, cx)
        })
        .detach();
    });
    cx.activate(true);
}
