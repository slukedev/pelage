//! `NG_SMOKE_PAGE=feedback`: a page that asks before it discards a draft (an alert with a
//! cancel and a destructive button) and archives one with an Undo snackbar, under a large top
//! app bar. Colours come from the system's tokens, so on Android they are the wallpaper's.

use gpui::{
    App, AppContext, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, Render,
    SharedString, StatefulInteractiveElement, Styled, Window, WindowOptions, canvas, div,
    prelude::FluentBuilder, px,
};
use native_gpui::core::sidebar::SidebarMetrics;
use native_gpui::tokens::{SystemColor, system_color};
use native_gpui::{
    Alert, AlertRole, Haptic, Toast, haptic, native_root, present_alert, show_toast,
};

use super::steps;

struct Feedback {
    last: SharedString,
}

impl Feedback {
    fn discard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        haptic(Haptic::Medium, window, cx);
        let alert = Alert::new("Discard this draft?")
            .message("The draft and its two attachments will be deleted from this device.")
            .button("Cancel", AlertRole::Cancel)
            .button("Discard", AlertRole::Destructive);
        let answer = present_alert(alert, window, cx);
        log::info!("smoke: alert presented");
        cx.spawn(async move |this, cx| {
            let chosen = answer.await;
            log::info!(
                "smoke: alert chose {}",
                chosen.map_or("none".to_string(), |i| i.to_string())
            );
            let _ = this.update(cx, |this, cx| {
                this.last = match chosen {
                    Some(1) => "Draft discarded".into(),
                    _ => "Draft kept".into(),
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn archive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        haptic(Haptic::Light, window, cx);
        let this = cx.entity().downgrade();
        show_toast(
            // Material keeps a snackbar with an action up for ten seconds.
            Toast::new("Draft archived")
                .timeout(Some(std::time::Duration::from_secs(10)))
                .action("Undo", move |_, cx| {
                    log::info!("smoke: snackbar undo");
                    let _ = this.update(cx, |this, cx| {
                        this.last = "Draft restored".into();
                        cx.notify();
                    });
                }),
            window,
            cx,
        );
        log::info!("smoke: snackbar shown");
    }
}

fn button(
    id: &'static str,
    label: &'static str,
    step: u32,
    expect: &'static str,
    destructive: bool,
) -> gpui::Stateful<gpui::Div> {
    let (bg, fg) = if destructive {
        (
            // On Android the error colour with the surface for its text, as `onError` reads.
            system_color(SystemColor::SystemRed),
            system_color(SystemColor::WindowBackground),
        )
    } else {
        (
            system_color(SystemColor::SelectedControl),
            system_color(SystemColor::SelectedControlText),
        )
    };
    div()
        .id(id)
        .relative()
        .h(px(48.))
        .px(px(24.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(bg)
        .text_color(fg)
        .font_weight(FontWeight::MEDIUM)
        .active(|style| style.opacity(0.88))
        .child(label)
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| steps::tap(step, bounds, window.scale_factor(), expect),
            )
            .absolute()
            .inset_0(),
        )
}

impl Render for Feedback {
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
                            "Alerts ask before something is lost. Snackbars report what just \
                             happened and offer to undo it.",
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .child(
                            button(
                                "discard",
                                "Discard draft",
                                1,
                                "smoke: alert presented",
                                true,
                            )
                            .on_click(cx.listener(|this, _, window, cx| this.discard(window, cx))),
                        )
                        .child(
                            button(
                                "archive",
                                "Archive draft",
                                3,
                                "smoke: snackbar shown",
                                false,
                            )
                            .on_click(cx.listener(|this, _, window, cx| this.archive(window, cx))),
                        ),
                )
                .when(!self.last.is_empty(), |page| {
                    page.child(
                        div()
                            .text_size(px(14.))
                            .text_color(system_color(SystemColor::SecondaryLabel))
                            .child(self.last.clone()),
                    )
                }),
        )
        .title("Feedback")
    }
}

pub fn open(cx: &mut App) {
    steps::text(2, "Discard", "smoke: alert chose 1");
    steps::text(4, "Undo", "smoke: snackbar undo");
    cx.open_window(WindowOptions::default(), |_, cx| {
        cx.new(|cx| {
            cx.observe_global::<SidebarMetrics>(|_, cx| cx.notify())
                .detach();
            Feedback {
                last: SharedString::default(),
            }
        })
    })
    .expect("open the feedback page");
    cx.activate(true);
}
