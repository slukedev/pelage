//! The pointer stream Kotlin sends through `NativeBridge.nativeTouch`, written by
//! `GpuiSurfaceView` into arrays it reuses so a 120 Hz stream allocates nothing.
//!
//! `samples` holds four floats per entry: x and y in physical pixels, then `a` and `b` (pressure
//! for touches; the vertical and horizontal wheel axes for scrolls). `meta` starts with the tool
//! and the button state, then three longs per entry: pointer id, phase and event time in
//! nanoseconds. Historical samples come first, in time order.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tool {
    Finger,
    Stylus,
    Mouse,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    Down,
    Move,
    Up,
    Cancel,
    Hover,
    Scroll,
    HoverExit,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Sample {
    pub pointer: i64,
    pub phase: Phase,
    pub x: f32,
    pub y: f32,
    pub a: f32,
    pub b: f32,
}

#[derive(Debug, PartialEq)]
pub(crate) struct Batch {
    pub tool: Tool,
    /// `MotionEvent.getButtonState()`.
    pub buttons: i64,
    pub samples: Vec<Sample>,
}

pub(crate) const BUTTON_SECONDARY: i64 = 2;
pub(crate) const BUTTON_TERTIARY: i64 = 4;

/// Reads `count` entries, or `None` when the arrays are too short for them or name an unknown
/// tool or phase.
pub(crate) fn decode(samples: &[f32], meta: &[i64], count: usize) -> Option<Batch> {
    if samples.len() < count.checked_mul(4)? || meta.len() < count.checked_mul(3)?.checked_add(2)? {
        return None;
    }
    let tool = match meta[0] {
        0 => Tool::Finger,
        1 => Tool::Stylus,
        2 => Tool::Mouse,
        _ => return None,
    };
    let samples = (0..count)
        .map(|index| {
            let floats = &samples[index * 4..index * 4 + 4];
            let longs = &meta[2 + index * 3..2 + index * 3 + 3];
            let phase = match longs[1] {
                0 => Phase::Down,
                1 => Phase::Move,
                2 => Phase::Up,
                3 => Phase::Cancel,
                4 => Phase::Hover,
                5 => Phase::Scroll,
                6 => Phase::HoverExit,
                _ => return None,
            };
            let finite = |value: f32| if value.is_finite() { value } else { 0.0 };
            Some(Sample {
                pointer: longs[0],
                phase,
                x: finite(floats[0]),
                y: finite(floats[1]),
                a: finite(floats[2]),
                b: finite(floats[3]),
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Batch {
        tool,
        buttons: meta[1],
        samples,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_a_down_and_a_move() {
        let samples = [10.0, 20.0, 0.5, 0.0, 11.0, 24.0, 0.6, 0.0];
        let meta = [0, 0, 7, 0, 100, 7, 1, 116];
        let batch = decode(&samples, &meta, 2).expect("valid batch");
        let phases: Vec<_> = batch.samples.iter().map(|s| (s.pointer, s.phase)).collect();
        assert_eq!(phases, vec![(7, Phase::Down), (7, Phase::Move)]);
    }

    #[test]
    fn refuses_a_count_larger_than_the_arrays() {
        assert_eq!(decode(&[0.0; 4], &[0, 0, 1, 0, 0], 2), None);
    }

    #[test]
    fn refuses_an_unknown_phase() {
        assert_eq!(decode(&[0.0; 4], &[0, 0, 1, 9, 0], 1), None);
    }

    #[test]
    fn refuses_an_unknown_tool() {
        assert_eq!(decode(&[0.0; 4], &[5, 0, 1, 0, 0], 1), None);
    }

    #[test]
    fn non_finite_coordinates_become_zero() {
        let batch = decode(&[f32::NAN, 3.0, 0.0, 0.0], &[0, 0, 1, 0, 0], 1).expect("valid");
        assert_eq!(batch.samples[0].x, 0.0);
    }

    #[test]
    fn mouse_batches_carry_their_buttons() {
        let batch = decode(&[0.0; 4], &[2, BUTTON_SECONDARY, 1, 0, 0], 1).expect("valid");
        assert_eq!((batch.tool, batch.buttons), (Tool::Mouse, BUTTON_SECONDARY));
    }
}
