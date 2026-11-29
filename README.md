# NativeGPUI

Real AppKit controls, window chrome, sidebars, menus and macOS 26 liquid glass inside a GPUI window. GPUI owns layout; macOS owns the pixels.

macOS 26 or later, Apple silicon, Rust 1.97 or later. MIT licensed.

## The framework

Controls (`controls`), window chrome and the source-list sidebar (`window_chrome`, `sidebar`), menus (`install_menus`, `add_menu`), materials and liquid glass (`materials`), Quick Look (`quicklook`) and system tokens (`tokens`).

```rust
use gpui::{App, Context, Render, Window, div, prelude::*};
use native_gpui::{install_menus, native_button, native_root, window_options};

struct Hello;

impl Render for Hello {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        native_root(div().size_full().p_5().child(
            native_button("go", "Say hello").on_click(|_, _, _| println!("hello")),
        ))
    }
}

fn main() {
    gpui_platform::application().run(|cx: &mut App| {
        install_menus(cx);
        cx.open_window(window_options(), |_, cx| cx.new(|_| Hello)).unwrap();
        cx.activate(true);
    });
}
```

Run an example with `cargo run --release --example sidebar`. `custom_glass` and `glass_variants` also need `--features private-api` (undocumented material values and private AppKit selectors, off by default).

To depend on it, use the same GPUI revision the framework builds against, and take `gpui_macos` from this repository:

```toml
[dependencies]
native-gpui = { git = "https://github.com/slukedev/NativeGPUI" }
gpui = { git = "https://github.com/zed-industries/zed", rev = "90d8514059561f0e44af0a32e84e1c329cef3232" }
gpui_platform = { git = "https://github.com/zed-industries/zed", rev = "90d8514059561f0e44af0a32e84e1c329cef3232", features = ["font-kit"] }

[patch."https://github.com/zed-industries/zed"]
gpui_macos = { git = "https://github.com/slukedev/NativeGPUI" }
```

`crates/gpui-macos` is zed's `gpui_macos` at that revision plus seven patches, under Apache-2.0.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) to build and send changes, and [SECURITY.md](SECURITY.md) to report a security problem.

## License

MIT; see [LICENSE](LICENSE). `crates/gpui-macos` is Apache-2.0. Not affiliated with or endorsed by Apple.
