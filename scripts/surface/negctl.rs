// Control for the negative arm: neg.rs's probes aimed at paths that DO exist. Must COMPILE.
#![allow(unused_imports)]

use pelage::sidebar::sidebar_item;
use pelage::tokens::WINDOW_BACKGROUND;
use pelage::window_chrome::supports_corner_radius;
use pelage::native_scroll_bars;

fn main() {
    let _ = pelage::tokens::SystemColor::Label
        .try_resolve(pelage::tokens::Appearance::Dark);
}
