//! The first window's renderer, made off the UI thread. Choosing the adapter, creating the device
//! and compiling the pipelines takes hundreds of milliseconds (472 ms on the CI emulator), which
//! would freeze the activity's first frames and its input. As soon as the first surface exists a
//! worker builds the renderer on it; GPUI launches once it is ready, and the first window takes it,
//! so the first frame GPUI shows is already the app's.

use super::{host::Surface, render::Owned};
use gpui_wgpu::{WgpuContext, WgpuSurfaceConfig};
use std::{
    sync::atomic::{AtomicU64, Ordering},
    thread::JoinHandle,
    time::{Duration, Instant},
};

/// A renderer made on the worker, with the device context it shares.
pub(crate) struct Prewarmed {
    pub(crate) owned: Owned,
    pub(crate) context: WgpuContext,
    pub(crate) surface: usize,
    pub(crate) size: (i32, i32),
    pub(crate) took: Duration,
}

/// Carries a [`Prewarmed`] from the worker to the UI thread.
pub(crate) struct Handoff(anyhow::Result<Prewarmed>);

// SAFETY: every wgpu object in the renderer and context is Send. The one thing that is not is the
// renderer's `Rc<RefCell<Option<WgpuContext>>>`, which the worker created for this renderer and
// whose every clone travels inside `owned`, so after the move no other thread holds a reference
// to that `Rc` and its count is never touched from two threads.
unsafe impl Send for Handoff {}

pub(crate) enum Prewarm {
    Idle,
    Running {
        surface: usize,
        /// Which start this is. A surface's address can be reused by the next one, so the
        /// worker's wake names its run by this, never by the address.
        run: u64,
        thread: JoinHandle<Handoff>,
    },
    Ready(Box<Prewarmed>),
    /// The worker failed; the window makes its renderer on the UI thread as before.
    Failed,
}

impl Prewarm {
    pub(crate) fn is_running(&self) -> bool {
        matches!(self, Self::Running { .. })
    }

    /// Starts the worker on `surface` and returns its run, or `None` when none started. `done`
    /// runs on the worker when it finishes; it must only wake the UI thread, which then calls
    /// [`Prewarm::finish_run`] with the run.
    pub(crate) fn start(
        &mut self,
        surface: &Surface,
        config: WgpuSurfaceConfig,
        done: impl FnOnce() + Send + 'static,
    ) -> Option<u64> {
        if !matches!(self, Self::Idle) {
            return None;
        }
        static RUNS: AtomicU64 = AtomicU64::new(1);
        let run = RUNS.fetch_add(1, Ordering::Relaxed);
        let key = surface.0.ptr().as_ptr() as usize;
        let surface = surface.clone();
        let size = (config.size.width.0, config.size.height.0);
        let spawned = std::thread::Builder::new()
            .name("gpui-renderer".into())
            .spawn(move || {
                let started = Instant::now();
                let made = build(&surface, config).map(|(owned, context)| Prewarmed {
                    owned,
                    context,
                    surface: key,
                    size,
                    took: started.elapsed(),
                });
                done();
                Handoff(made)
            });
        *self = match spawned {
            Ok(thread) => Self::Running {
                surface: key,
                run,
                thread,
            },
            Err(error) => {
                log::error!("could not start the renderer thread: {error}");
                Self::Failed
            }
        };
        self.is_running().then_some(run)
    }

    /// Collects the worker's result. Blocks only if the worker is still running, which happens
    /// when the surface is going away under it.
    pub(crate) fn finish(&mut self) {
        let Self::Running { thread, .. } = std::mem::replace(self, Self::Failed) else {
            return;
        };
        *self = match thread.join() {
            Ok(Handoff(Ok(prewarmed))) => {
                log::info!(
                    "renderer ready in {} ms, made off the UI thread",
                    prewarmed.took.as_millis()
                );
                Self::Ready(Box::new(prewarmed))
            }
            Ok(Handoff(Err(error))) => {
                log::error!("the renderer could not be made off the UI thread: {error:#}");
                Self::Failed
            }
            Err(_) => {
                log::error!("the renderer thread panicked");
                Self::Failed
            }
        };
    }

    /// The prewarmed renderer, if it was made on `surface`. A stale one is dropped.
    pub(crate) fn take(&mut self, surface: &Surface) -> Option<Prewarmed> {
        if self.is_running() {
            self.finish();
        }
        match std::mem::replace(self, Self::Failed) {
            Self::Ready(prewarmed) if prewarmed.surface == surface.0.ptr().as_ptr() as usize => {
                Some(*prewarmed)
            }
            _ => None,
        }
    }

    /// Collects the result of `run`, whose worker has signalled it is done and is only
    /// returning. A wake from a run [`Prewarm::surface_lost`] already collected leaves its
    /// successor alone, even one on a surface at the same address.
    pub(crate) fn finish_run(&mut self, run: u64) {
        if matches!(self, Self::Running { run: on, .. } if *on == run) {
            self.finish();
        }
    }

    /// The surface is being destroyed. A worker still making a renderer on it is waited for,
    /// and what it made is dropped with what was already made, all before `surfaceDestroyed`
    /// returns: Android forbids touching the native window after that, and the worker connects
    /// a swapchain to it.
    pub(crate) fn surface_lost(&mut self, surface: usize) {
        let on_surface = match self {
            Self::Running { surface: on, .. } => *on == surface,
            Self::Ready(prewarmed) => prewarmed.surface == surface,
            _ => false,
        };
        if on_surface {
            // A failure here may be the surface's going; the next surface tries again.
            self.finish();
            *self = Self::Idle;
        }
    }
}

fn build(surface: &Surface, config: WgpuSurfaceConfig) -> anyhow::Result<(Owned, WgpuContext)> {
    let size = (config.size.width.0, config.size.height.0);
    let owned = Owned::build(None, surface, size)?;
    let context = owned
        .context()
        .ok_or_else(|| anyhow::anyhow!("the renderer made no GPU context"))?;
    Ok((owned, context))
}
