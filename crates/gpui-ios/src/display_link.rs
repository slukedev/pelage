use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, rc::Retained,
    sel,
};
use objc2_foundation::{NSObject, NSObjectProtocol, NSRunLoop, NSRunLoopCommonModes};
use objc2_quartz_core::{CADisplayLink, CAFrameRateRange};

pub(crate) struct TargetIvars {
    tick: Box<dyn Fn()>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements and this class does not implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "GPUIDisplayLinkTarget"]
    #[ivars = TargetIvars]
    pub(crate) struct DisplayLinkTarget;

    impl DisplayLinkTarget {
        #[unsafe(method(step:))]
        fn step(&self, _link: &CADisplayLink) {
            // A tick can close the window, whose link then releases this target; holding it
            // keeps `tick` alive until it returns.
            let _alive = self.retain();
            crate::guard(|| (self.ivars().tick)());
        }

    }

    unsafe impl NSObjectProtocol for DisplayLinkTarget {}
);

/// A CADisplayLink on the main run loop, created paused. The link retains its target, so the
/// target holds only what `tick` captures (a weak window reference) and `Drop` invalidates the
/// link to release it.
pub(crate) struct DisplayLink {
    link: Retained<CADisplayLink>,
}

impl DisplayLink {
    pub(crate) fn new(mtm: MainThreadMarker, max_fps: f32, tick: Box<dyn Fn()>) -> Self {
        let target = DisplayLinkTarget::alloc(mtm).set_ivars(TargetIvars { tick });
        // SAFETY: NSObject's `init` is the designated initializer.
        let target: Retained<DisplayLinkTarget> = unsafe { msg_send![super(target), init] };
        // SAFETY: `step:` is defined on `target` above and takes the link as its only argument.
        let link = unsafe { CADisplayLink::displayLinkWithTarget_selector(&target, sel!(step:)) };
        link.setPaused(true);
        link.setPreferredFrameRateRange(CAFrameRateRange {
            minimum: 30.0_f32.min(max_fps),
            maximum: max_fps,
            preferred: max_fps,
        });
        // SAFETY: this is the main thread's run loop and common modes keep frames coming while
        // UIKit tracks a touch on a hosted control.
        unsafe { link.addToRunLoop_forMode(&NSRunLoop::mainRunLoop(), NSRunLoopCommonModes) };
        Self { link }
    }

    pub(crate) fn is_running(&self) -> bool {
        !self.link.isPaused()
    }

    pub(crate) fn start(&self) {
        self.link.setPaused(false);
    }

    pub(crate) fn stop(&self) {
        self.link.setPaused(true);
    }
}

impl Drop for DisplayLink {
    fn drop(&mut self) {
        self.link.invalidate();
    }
}
