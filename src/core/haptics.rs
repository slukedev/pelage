//! Touch feedback: what happened, in the terms the system's haptics use.

/// Played on hardware that has haptics, iPhone and Android phones; nothing elsewhere. Native
/// controls that give their own, as a switch flipping or a slider crossing a tick, need none
/// added. On Android `Warning` and `Error` play the same rejection effect.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
pub enum Haptic {
    /// A selection moved: a picker's value ticking past, a tab changing.
    Selection,
    /// A light object landed: a small item snapping into place.
    Light,
    Medium,
    /// A heavy object landed: something large dropped or a limit hit.
    Heavy,
    /// A task finished as the user wanted.
    Success,
    /// A task needs attention before it can finish.
    Warning,
    /// A task failed.
    Error,
}
