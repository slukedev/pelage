//! `NG_SMOKE_PAGE=sheet`: a page that opens a sheet at launch, its header holding Cancel, a
//! title and Save over content GPUI draws. `NG_SMOKE_SHEET=dialog` presents it as the
//! full-screen dialog instead. Save closes it.

use gpui::{
    App, AppContext, Context, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Window, WindowOptions, div, px,
};
use pelage::tokens::{SystemColor, accent, system_color};
use pelage::{Detent, SheetHandle, dialog, native_root, present_sheet, sheet};

use super::steps;

const DAYS: [&str; 7] = ["S", "M", "T", "W", "T", "F", "S"];

struct Page;

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        native_root(div().size_full().p(px(24.)).child("A page under a sheet"))
    }
}

struct Days {
    on: [bool; 7],
}

impl Days {
    fn new(handle: &SheetHandle, cx: &mut Context<Self>) -> Self {
        let saved = handle.clone();
        handle.on_primary(cx, move |_, _, cx| {
            log::info!("smoke: sheet saved");
            saved.dismiss(cx);
        });
        Self {
            on: [false, true, false, true, false, false, false],
        }
    }
}

impl Render for Days {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
    steps::text(1, "Save", "smoke: sheet closed");
    let window = cx
        .open_window(WindowOptions::default(), |_, cx| cx.new(|_| Page))
        .expect("open the sheet page");
    let full = std::env::var("NG_SMOKE_SHEET").as_deref() == Ok("dialog");
    let _ = window.update(cx, |_, window, cx| {
        let style = if full { dialog() } else { sheet() };
        let style = style
            .title("Repeat")
            .cancel("Cancel")
            .primary("Save")
            .detents([Detent::Fit])
            .on_dismiss(|_| log::info!("smoke: sheet closed"));
        present_sheet(style, window, cx, |handle, _, cx| Days::new(handle, cx)).detach();
    });
    cx.activate(true);
}
