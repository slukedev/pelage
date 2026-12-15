# Custom components

`pelage::kit` is for components the built-in controls do not cover. There are two ways
to build one, and neither needs a `cfg` in your app code:

- **Composed.** Draw it with GPUI, using the platform's own tokens. Linux's built-in controls
  are made this way. Use it for most components.
- **Hosted.** Put a view you make with the platform's toolkit into the window: an `NSView` on
  macOS, a `UIView` on iOS, a WinUI element on Windows. Use it when the platform already has the
  view you want, such as a map or a web view.

`examples/custom_components.rs` builds a star rating, a tag input and a selectable stat card
with the composed kit. Run it with `cargo run --example custom_components`.

## Composed

`Design::current(cx)` returns the tokens of the platform the app runs on, resolved for the
current appearance, contrast and text size:

| Field or method | What it holds |
| --- | --- |
| `spacing` | `inline`, `related`, `content`, `section` and `margin` gaps |
| `radius` | `control`, `small`, `container` and `overlay` corner radii |
| `control_height(size)` | a button's or field's height at each `ControlSize` |
| `text(role)` | size, weight and line height for `LargeTitle` down to `Caption` |
| `color(c)`, `accent()` | a `SystemColor` or the accent, as the built-in controls resolve it |
| `focus_ring` | the ring's width, offset and colour (two colours on Windows) |
| `state` | overlay opacity for hover, press and selection |
| `container` | a card's fill, border, shadow and radius |
| `motion` | the platform's `standard`, `quick` and `exit` easings |
| `min_target` | the smallest comfortable hit target |
| `disabled_opacity` | how far a disabled control fades |
| `reduced_motion`, `high_contrast` | the user's accessibility settings |

`Control` tracks hover, press and keyboard focus for one component. Make one at the top of the
render, attach it to the element that takes input, and draw from what `interaction()` reports.
Feedback lands in the same frame as the input, and a disabled control is skipped by Tab.

```rust
use std::rc::Rc;

use gpui::{App, ClickEvent, Role, SharedString, Toggled, Window, div, prelude::*};
use pelage::kit::{Control, ControlSize, Design, DesignStyled, SystemColor, TextRole};

/// A button that stays on once clicked, like a Follow button.
#[derive(IntoElement)]
pub struct FollowButton {
    pub id: SharedString,
    pub on: bool,
    pub enabled: bool,
    pub on_toggle: Rc<dyn Fn(bool, &mut Window, &mut App)>,
}

impl RenderOnce for FollowButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let design = Design::current(cx);
        let control = Control::new(self.id.clone(), self.enabled, window, cx);
        let state = control.interaction(window, cx);
        let radius = design.radius.control;
        let (face, ink) = if self.on {
            (design.accent(), design.color(SystemColor::SelectedControlText))
        } else {
            (design.color(SystemColor::SecondarySystemFill), design.color(SystemColor::Label))
        };
        let (on, on_toggle) = (self.on, self.on_toggle.clone());

        control
            .attach(div().id(self.id.clone()), cx)
            .relative()
            .h(design.control_height(ControlSize::Regular))
            .px(design.spacing.content)
            .flex()
            .items_center()
            .rounded(radius)
            .bg(face)
            .text_role(&design, TextRole::Body)
            .text_color(ink)
            .role(Role::Button)
            .aria_toggled(if on { Toggled::True } else { Toggled::False })
            .when(!self.enabled, |this| this.opacity(design.disabled_opacity))
            .on_click(move |_: &ClickEvent, window, cx| on_toggle(!on, window, cx))
            .child(if on { "Following" } else { "Follow" })
            // The hover and press overlay, then the focus ring on top.
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .rounded(radius)
                    .bg(design.state_fill(ink, state)),
            )
            .children(control.focus_ring(&design, radius, window, cx))
    }
}
```

`on_click` also fires for Space and Enter while the component has focus. For other keys, add
`on_key_down` to the same element.

More pieces:

- `Animated` moves a number toward each new target with the platform's motion. Keep one in
  `window.use_keyed_state` and call `set` every render. It asks for frames only while it moves,
  at the display's rate, and never while idle. Under Reduce Motion it arrives at once and
  `crossfade` fades the change in over `CROSSFADE` (150 ms): draw the old value at
  `1 - amount` under the new one at `amount`.
- `Design::animation(easing)` starts an `Animation` for `animate` that respects Reduce Motion.
  Reduce Motion follows the system live: an animation made with `Animation::new` crossfades
  while the system asks for it, even one made before the setting changed. `animate_frame`
  gives the progress and the crossfade; multiply what the change shows by `crossfade`.
  `jump_when_reduced` lands without a fade, for motion that only moves what is already shown.
- `Theme::clock` and `Theme::first_weekday` are the user's 12 or 24 hour clock and the first
  day of their week, followed live on every platform. Lay out times and calendars with them.
- `accessible_name(own)` returns your label, or the row's title when the component sits in a
  `form_row` and has no label of its own. Pass the result to `aria_label`.
- `DesignStyled` adds `text_role` and `container` to any GPUI element.

On iOS and Android, a `native_form` row shows only built-in controls. Put a composed component
in your own layout there, as the example does.

## Hosted

`native_view(id, props)` hosts a view you make. It is laid out by GPUI, clipped to its
scroll view, stacked in paint order, placed in the Tab order and removed when a frame no longer
renders it, like the built-in controls.

- `create` makes the view, once per id, on the UI thread.
- `update` applies `props` right after `create`, and again only when `props` change, so
  `props` must be `PartialEq + Clone`.
- `fallback` draws `props` with the composed kit wherever no view is hosted: on Linux, on
  Android, and on any platform you did not give a `create` for.
- `on_event` receives what the view sends through `ViewEvents::emit`. The handler runs a turn
  after the platform callback, never inside it, so it can update app state freely.
- A platform view does not measure itself. Give it a size; it fills its parent by default.

Only the closures name platform types, so the `cfg` stays around them:

```rust
use gpui::{App, IntoElement, ParentElement, SharedString, Styled, div, px};
use pelage::kit::{Design, DesignStyled, SystemColor, TextRole, native_view};

/// The build the app runs, in the system's text view where one is hosted, so it selects and
/// copies as system text does.
fn build_label(build: SharedString, cx: &App) -> impl IntoElement {
    let design = Design::current(cx);
    let view = native_view("build", build).h(px(22.)).fallback(move |build: &SharedString| {
        div()
            .text_role(&design, TextRole::Caption)
            .text_color(design.color(SystemColor::SecondaryLabel))
            .child(build.clone())
    });

    #[cfg(target_os = "macos")]
    let view = {
        use objc2_app_kit::NSTextField;
        use objc2_foundation::{MainThreadMarker, NSString};
        view.create(|build, _| {
            let mtm = MainThreadMarker::new().expect("views are made on the main thread");
            let label = NSTextField::labelWithString(&NSString::from_str(build), mtm);
            label.setSelectable(true);
            label.into_super().into_super()
        })
        .update(|view, build| {
            if let Some(label) = view.downcast_ref::<NSTextField>() {
                label.setStringValue(&NSString::from_str(build));
            }
        })
    };

    #[cfg(target_os = "windows")]
    let view = {
        use pelage::kit::winui::bindings::{TextBlock, UIElement};
        use pelage::kit::winui::windows_core::Interface;
        view.create(|build, _| {
            let label = TextBlock::new().expect("a TextBlock");
            let _ = label.SetIsTextSelectionEnabled(true);
            let _ = label.SetText(build);
            label.cast::<UIElement>().expect("a TextBlock is a UIElement")
        })
        .update(|view, build| {
            if let Ok(label) = view.cast::<TextBlock>() {
                let _ = label.SetText(build);
            }
        })
    };

    view
}
```

On Windows, the WinUI bindings are re-exported as `pelage::kit::winui`, and a view only
shows once the Windows App SDK runtime has loaded.

### Limits

- **Android** draws the fallback. Its controls are Compose nodes that Kotlin builds from a
  versioned batch protocol, so an app-made view would need its own registry on the Kotlin side.
- **Linux** draws the fallback. Every Linux control is composed, so the composed kit is the
  native way to build one there.
- The view you return is the one placed in the Tab order. Return the focusable view itself,
  not a container around it.
- `Layer::Below` puts the view under GPUI's content. It then receives no input.
