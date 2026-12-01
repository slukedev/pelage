use crate::config::HostConfig;
use anyhow::Result;
use gpui::{Bounds, DisplayId, Pixels, PlatformDisplay, point, px, size};
use std::time::Duration;
use uuid::Uuid;

/// The display the activity is on, as its last configuration described it: size in dp at the
/// display's density and its current refresh rate.
#[derive(Debug)]
pub(crate) struct AndroidDisplay {
    bounds: Bounds<Pixels>,
    refresh_hz: f32,
}

impl AndroidDisplay {
    pub(crate) fn new(config: &HostConfig) -> Self {
        Self {
            bounds: Bounds::new(
                point(px(0.0), px(0.0)),
                size(
                    px(config.to_dp(config.width_px as f32)),
                    px(config.to_dp(config.height_px as f32)),
                ),
            ),
            refresh_hz: config.refresh_hz,
        }
    }
}

impl PlatformDisplay for AndroidDisplay {
    fn id(&self) -> DisplayId {
        DisplayId::new(1)
    }

    fn uuid(&self) -> Result<Uuid> {
        Ok(Uuid::from_u128(0x6770_7569_616e_6472_6f69_6400_0000_0001))
    }

    fn bounds(&self) -> Bounds<Pixels> {
        self.bounds
    }

    fn refresh_interval(&self) -> Option<Duration> {
        gpui::refresh_interval_from_hz(f64::from(self.refresh_hz))
    }
}
