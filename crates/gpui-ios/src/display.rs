use anyhow::Result;
use gpui::{Bounds, DisplayId, Pixels, PlatformDisplay, point, px, size};
use objc2::{MainThreadMarker, rc::Retained};
use objc2_ui_kit::UIScreen;
use std::time::Duration;
use uuid::Uuid;

/// The screen a scene is on. An iPhone app sees exactly one; external displays mirror it
/// unless the app adopts an external display scene role, which this platform does not.
#[derive(Debug)]
pub(crate) struct IosDisplay {
    screen: Retained<UIScreen>,
}

impl IosDisplay {
    pub(crate) fn new(screen: Retained<UIScreen>) -> Self {
        Self { screen }
    }

    /// The screen before any scene has connected.
    pub(crate) fn main(mtm: MainThreadMarker) -> Self {
        // Only used before the first scene connects, when no view or scene can name the screen.
        #[allow(deprecated)]
        let screen = UIScreen::mainScreen(mtm);
        Self { screen }
    }

    pub(crate) fn maximum_frames_per_second(&self) -> f32 {
        (self.screen.maximumFramesPerSecond() as f32).max(60.0)
    }
}

impl PlatformDisplay for IosDisplay {
    fn id(&self) -> DisplayId {
        DisplayId::new(1)
    }

    fn uuid(&self) -> Result<Uuid> {
        Ok(Uuid::from_u128(0x6770_7569_696f_7300_0000_0000_0000_0001))
    }

    fn bounds(&self) -> Bounds<Pixels> {
        let frame = self.screen.bounds();
        Bounds::new(
            point(px(frame.origin.x as f32), px(frame.origin.y as f32)),
            size(px(frame.size.width as f32), px(frame.size.height as f32)),
        )
    }

    fn refresh_interval(&self) -> Option<Duration> {
        gpui::refresh_interval_from_hz(self.screen.maximumFramesPerSecond() as f64)
    }
}
