//! The activity's state as Kotlin reports it through `NativeBridge.nativeConfig`: one record of
//! little-endian 32-bit words, written by `ConfigWriter.kt` in the same order. The first word is
//! the layout version; a record of another version or length is refused, so a stale AAR and a
//! new library never misread each other.

pub(crate) const CONFIG_VERSION: u32 = 1;
const WORDS: usize = 23;
pub(crate) const CONFIG_BYTES: usize = WORDS * 4;

/// Insets in physical pixels, as `WindowInsets` reports them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct EdgesPx {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct HostConfig {
    /// `DisplayMetrics.density`: physical pixels per dp, GPUI's scale factor.
    pub density: f32,
    pub font_scale: f32,
    /// The surface's parent view, in physical pixels.
    pub width_px: i32,
    pub height_px: i32,
    /// `systemBars() | displayCutout()`.
    pub safe_area: EdgesPx,
    /// `ime()`.
    pub ime: EdgesPx,
    pub night: bool,
    pub refresh_hz: f32,
    pub max_refresh_hz: f32,
    pub touch_slop_px: f32,
    pub double_tap_ms: u32,
    pub long_press_ms: u32,
    pub min_fling_px_per_s: f32,
    pub scroll_friction: f32,
    pub xdpi: f32,
    pub sdk_int: i32,
}

impl Default for HostConfig {
    fn default() -> Self {
        Self {
            density: 1.0,
            font_scale: 1.0,
            width_px: 0,
            height_px: 0,
            safe_area: EdgesPx::default(),
            ime: EdgesPx::default(),
            night: false,
            refresh_hz: 60.0,
            max_refresh_hz: 60.0,
            touch_slop_px: 8.0,
            double_tap_ms: 300,
            long_press_ms: 400,
            min_fling_px_per_s: 50.0,
            scroll_friction: 0.015,
            xdpi: 160.0,
            sdk_int: 31,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ConfigError {
    Length(usize),
    Version(u32),
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Length(length) => {
                write!(f, "config record is {length} bytes, not {CONFIG_BYTES}")
            }
            Self::Version(version) => {
                write!(
                    f,
                    "config record version {version}, expected {CONFIG_VERSION}"
                )
            }
        }
    }
}

impl HostConfig {
    pub(crate) fn decode(bytes: &[u8]) -> Result<Self, ConfigError> {
        if bytes.len() < CONFIG_BYTES {
            return Err(ConfigError::Length(bytes.len()));
        }
        let word = |index: usize| -> [u8; 4] {
            let start = index * 4;
            [
                bytes[start],
                bytes[start + 1],
                bytes[start + 2],
                bytes[start + 3],
            ]
        };
        let u = |index| u32::from_le_bytes(word(index));
        let i = |index| i32::from_le_bytes(word(index));
        let f = |index| sanitize(f32::from_le_bytes(word(index)));
        let version = u(0);
        if version != CONFIG_VERSION {
            return Err(ConfigError::Version(version));
        }
        let edges = |first: usize| EdgesPx {
            top: f(first).max(0.0),
            right: f(first + 1).max(0.0),
            bottom: f(first + 2).max(0.0),
            left: f(first + 3).max(0.0),
        };
        let defaults = Self::default();
        let positive = |value: f32, fallback: f32| if value > 0.0 { value } else { fallback };
        Ok(Self {
            density: positive(f(1), defaults.density),
            font_scale: positive(f(2), defaults.font_scale),
            width_px: i(3).max(0),
            height_px: i(4).max(0),
            safe_area: edges(5),
            ime: edges(9),
            night: u(13) != 0,
            refresh_hz: positive(f(14), defaults.refresh_hz),
            max_refresh_hz: positive(f(15), defaults.max_refresh_hz).max(positive(f(14), 0.0)),
            touch_slop_px: positive(f(16), defaults.touch_slop_px),
            double_tap_ms: u(17).clamp(1, 2000),
            long_press_ms: u(18).clamp(1, 5000),
            min_fling_px_per_s: positive(f(19), defaults.min_fling_px_per_s),
            scroll_friction: positive(f(20), defaults.scroll_friction),
            xdpi: positive(f(21), defaults.xdpi),
            sdk_int: i(22),
        })
    }

    /// Physical pixels to GPUI pixels (dp).
    pub(crate) fn to_dp(&self, px: f32) -> f32 {
        px / self.density
    }
}

/// NaN and infinities from a misbehaving writer become zero, which every reader treats as unset.
fn sanitize(value: f32) -> f32 {
    if value.is_finite() { value } else { 0.0 }
}

#[cfg(test)]
pub(crate) fn encode(config: &HostConfig) -> Vec<u8> {
    let mut out = Vec::with_capacity(CONFIG_BYTES);
    let mut u = |value: u32| out.extend_from_slice(&value.to_le_bytes());
    u(CONFIG_VERSION);
    u(config.density.to_bits());
    u(config.font_scale.to_bits());
    u(config.width_px as u32);
    u(config.height_px as u32);
    for edges in [config.safe_area, config.ime] {
        for value in [edges.top, edges.right, edges.bottom, edges.left] {
            u(value.to_bits());
        }
    }
    u(config.night as u32);
    u(config.refresh_hz.to_bits());
    u(config.max_refresh_hz.to_bits());
    u(config.touch_slop_px.to_bits());
    u(config.double_tap_ms);
    u(config.long_press_ms);
    u(config.min_fling_px_per_s.to_bits());
    u(config.scroll_friction.to_bits());
    u(config.xdpi.to_bits());
    u(config.sdk_int as u32);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> HostConfig {
        HostConfig {
            density: 2.75,
            font_scale: 1.15,
            width_px: 1080,
            height_px: 2400,
            safe_area: EdgesPx {
                top: 136.0,
                right: 0.0,
                bottom: 66.0,
                left: 0.0,
            },
            ime: EdgesPx {
                bottom: 900.0,
                ..EdgesPx::default()
            },
            night: true,
            refresh_hz: 120.0,
            max_refresh_hz: 120.0,
            touch_slop_px: 22.0,
            double_tap_ms: 300,
            long_press_ms: 400,
            min_fling_px_per_s: 137.5,
            scroll_friction: 0.015,
            xdpi: 420.0,
            sdk_int: 36,
        }
    }

    #[test]
    fn decode_reads_every_field_kotlin_writes() {
        assert_eq!(HostConfig::decode(&encode(&sample())), Ok(sample()));
    }

    #[test]
    fn decode_refuses_a_short_record() {
        let bytes = encode(&sample());
        assert_eq!(
            HostConfig::decode(&bytes[..bytes.len() - 4]),
            Err(ConfigError::Length(CONFIG_BYTES - 4))
        );
    }

    #[test]
    fn decode_refuses_another_version() {
        let mut bytes = encode(&sample());
        bytes[0] = 9;
        assert_eq!(HostConfig::decode(&bytes), Err(ConfigError::Version(9)));
    }

    #[test]
    fn decode_replaces_a_nan_density_with_the_default() {
        let mut config = sample();
        config.density = f32::NAN;
        assert_eq!(
            HostConfig::decode(&encode(&config)).map(|c| c.density),
            Ok(1.0)
        );
    }

    #[test]
    fn decode_clamps_negative_insets_to_zero() {
        let mut config = sample();
        config.safe_area.top = -5.0;
        let decoded = HostConfig::decode(&encode(&config)).expect("valid record");
        assert_eq!(decoded.safe_area.top, 0.0);
    }

    #[test]
    fn max_refresh_is_never_below_the_current_rate() {
        let mut config = sample();
        config.max_refresh_hz = 60.0;
        let decoded = HostConfig::decode(&encode(&config)).expect("valid record");
        assert_eq!(decoded.max_refresh_hz, 120.0);
    }
}
