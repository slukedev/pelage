//! Each window's GPU work runs on its own thread. GPUI builds the scene on the UI thread and
//! hands a copy here; this thread acquires the swapchain image, encodes and presents. On a slow
//! GPU or a busy SurfaceFlinger those calls block for seconds (2.5 s per present on the CI
//! emulator), and on the UI thread that held every touch and key until the present returned.
//!
//! Back-pressure: one frame drawing and one pending at most. A newer frame replaces the pending
//! one, which is never drawn; the UI thread never waits for a frame. Surface changes are
//! commands the UI thread waits for, so `surfaceDestroyed` returns only once nothing here uses
//! the native window. With no work the thread sleeps on a condvar.
//!
//! The renderer, its `Rc` device context and everything else not `Send` live only here. What
//! crosses threads is the scene copy, the surface (an `ANativeWindow` reference) and the
//! atlas, whose state is behind a mutex and whose uploads this thread flushes before drawing.

use super::host::Surface;
use gpui::{DevicePixels, GpuSpecs, Scene, Size};
use gpui_wgpu::{GpuContext, WgpuAtlas, WgpuContext, WgpuRenderer};
use parking_lot::{Condvar, Mutex};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::Arc,
    thread::JoinHandle,
    time::{Duration, Instant},
};

/// A frame GPUI produced that the render thread has not drawn this long after is logged as
/// stalled; the smoke fails on the line.
const STALLED: Duration = Duration::from_secs(3);

/// A present this long is logged from the render thread.
const SLOW_PRESENT: Duration = Duration::from_millis(100);

/// A renderer with the device context it was made with.
pub(crate) struct Owned {
    pub(crate) renderer: WgpuRenderer,
    pub(crate) gpu: GpuContext,
}

/// Carries an [`Owned`] to the thread that will be its only user.
pub(crate) struct Moving(pub(crate) Owned);

// SAFETY: every wgpu object in the renderer is Send. What is not is the `Rc<RefCell<..>>` device
// context, and every clone of that `Rc` is inside this value: the renderer's own and `gpu`. Both
// were made for this renderer alone and travel together, so after the move no other thread
// holds a reference to that `Rc` and its count and cell are only ever touched from one thread.
unsafe impl Send for Moving {}

impl Owned {
    /// A renderer on `surface` sharing `context`'s device, or a new device when there is none.
    pub(crate) fn build(
        context: Option<WgpuContext>,
        surface: &Surface,
        size: (i32, i32),
    ) -> anyhow::Result<Self> {
        let gpu: GpuContext = Rc::new(RefCell::new(context));
        let renderer = WgpuRenderer::new(
            gpu.clone(),
            surface,
            super::window::surface_config(size.0, size.1),
            None,
        )?;
        Ok(Self { renderer, gpu })
    }

    pub(crate) fn context(&self) -> Option<WgpuContext> {
        self.gpu.borrow().clone()
    }
}

enum Command {
    Replace(Surface, (i32, i32)),
    Unconfigure,
    Destroy,
}

/// A scene copy owned by whichever thread holds it.
#[derive(Default)]
struct Copied(Scene);

// SAFETY: a `Scene` is plain data apart from its bounds tree's search stack, `NonNull`s into the
// tree's own nodes used as scratch inside one call. A copy here never fills that tree, and the
// scene is moved between threads, never shared, so nothing it points at is reachable from two.
unsafe impl Send for Copied {}

struct Frame {
    seq: u64,
    scene: Copied,
    size: (i32, i32),
}

#[derive(Default)]
struct Slot {
    pending: Option<Frame>,
    command: Option<Command>,
    answer: Option<anyhow::Result<()>>,
    /// Cleared scenes to fill next, so a frame copies into storage that already has capacity.
    spare: Vec<Copied>,
    /// The newest frame drawn or dropped.
    done: u64,
    report: Report,
}

/// What the render thread learned since the UI thread last asked.
#[derive(Default, Clone, Copy)]
pub(crate) struct Report {
    /// Frames the swapchain did not take, in a row.
    pub(crate) unpresented: u32,
    /// The renderer wants a full redraw (its atlas or surface was remade).
    pub(crate) needs_redraw: bool,
    /// The slowest present since the last report.
    pub(crate) slowest: Duration,
}

struct Shared {
    slot: Mutex<Slot>,
    work: Condvar,
    answered: Condvar,
    /// Wakes the UI thread after a frame is done. Must only post, never run GPUI.
    wake: Box<dyn Fn() + Send + Sync>,
}

/// The UI thread's handle on one window's render thread.
pub(crate) struct RenderThread {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    atlas: Arc<WgpuAtlas>,
    specs: Option<GpuSpecs>,
    context: Option<WgpuContext>,
    seq: u64,
    /// The oldest frame produced since the render thread last caught up, and when.
    waiting: Option<(u64, Instant)>,
    /// The newest frame already logged as stalled.
    reported: u64,
}

impl RenderThread {
    /// Starts the thread with a renderer made by `make`, which runs there. Waits for it, as GPUI
    /// needs the atlas before the window's first frame.
    pub(crate) fn start(
        make: impl FnOnce() -> anyhow::Result<Moving> + Send + 'static,
        surface: Surface,
        size: (i32, i32),
        wake: impl Fn() + Send + Sync + 'static,
    ) -> anyhow::Result<Self> {
        let shared = Arc::new(Shared {
            slot: Mutex::new(Slot::default()),
            work: Condvar::new(),
            answered: Condvar::new(),
            wake: Box::new(wake),
        });
        let (sender, receiver) = std::sync::mpsc::sync_channel(1);
        let thread_shared = shared.clone();
        let thread = std::thread::Builder::new()
            .name("gpui-render".into())
            .spawn(move || {
                let owned = match make() {
                    Ok(Moving(owned)) => owned,
                    Err(error) => {
                        let _ = sender.send(Err(error));
                        return;
                    }
                };
                let info = (
                    owned.renderer.sprite_atlas().clone(),
                    owned.renderer.gpu_specs(),
                    owned.context(),
                );
                if sender.send(Ok(info)).is_err() {
                    return;
                }
                // A panic here would leave the window frozen and its control batch held for a
                // frame that never draws, while the app still took input. Abort as every other
                // callback does.
                super::guard(|| run(owned, surface, size, &thread_shared));
            })?;
        let (atlas, specs, context) = receiver
            .recv()
            .map_err(|_| anyhow::anyhow!("the render thread panicked"))??;
        Ok(Self {
            shared,
            thread: Some(thread),
            atlas,
            specs,
            context,
            seq: 0,
            waiting: None,
            reported: 0,
        })
    }

    pub(crate) fn atlas(&self) -> &Arc<WgpuAtlas> {
        &self.atlas
    }

    pub(crate) fn gpu_specs(&self) -> Option<GpuSpecs> {
        self.specs.clone()
    }

    /// The device context the renderer was made with, to share with later windows.
    pub(crate) fn context(&self) -> Option<WgpuContext> {
        self.context.clone()
    }

    /// Queues `scene` for drawing at `size` and returns its sequence number. Never waits on the
    /// GPU: a frame still pending is replaced.
    pub(crate) fn submit(&mut self, scene: &Scene, size: (i32, i32)) -> u64 {
        self.check_stalled();
        self.seq += 1;
        self.waiting.get_or_insert((self.seq, Instant::now()));
        let mut copy = self.shared.slot.lock().spare.pop().unwrap_or_default();
        copy_scene(scene, &mut copy.0);
        let frame = Frame {
            seq: self.seq,
            scene: copy,
            size,
        };
        let mut slot = self.shared.slot.lock();
        if let Some(replaced) = slot.pending.replace(frame) {
            recycle(&mut slot.spare, replaced.scene);
        }
        drop(slot);
        self.shared.work.notify_one();
        self.seq
    }

    /// Logs a frame GPUI produced that the render thread has not drawn in [`STALLED`]: drawing
    /// has stopped even though frames keep coming.
    pub(crate) fn check_stalled(&mut self) {
        let Some((seq, since)) = self.waiting else {
            return;
        };
        let done = self.done();
        if done >= seq {
            self.waiting = (done < self.seq).then(|| (done + 1, Instant::now()));
            return;
        }
        if since.elapsed() >= STALLED && self.reported < seq {
            self.reported = seq;
            log::warn!(
                "render: frame {seq} not presented after {} ms ({} produced, {done} drawn)",
                since.elapsed().as_millis(),
                self.seq
            );
        }
    }

    /// The newest frame the render thread drew, or dropped with its surface. A frame replaced
    /// by a newer one counts once the newer one is drawn.
    pub(crate) fn done(&self) -> u64 {
        self.shared.slot.lock().done
    }

    /// Whether the last report asks for another frame.
    pub(crate) fn wants_frame(&self) -> bool {
        let slot = self.shared.slot.lock();
        slot.report.needs_redraw || slot.report.unpresented > 0
    }

    pub(crate) fn take_report(&self) -> Report {
        std::mem::take(&mut self.shared.slot.lock().report)
    }

    /// Configures the renderer on a new surface. Waits until the thread has.
    pub(crate) fn replace_surface(
        &self,
        surface: &Surface,
        size: (i32, i32),
    ) -> anyhow::Result<()> {
        self.command(Command::Replace(surface.clone(), size))
    }

    /// Drops the swapchain, and any frame meant for it. Returns once the render thread no
    /// longer uses the native window.
    pub(crate) fn unconfigure(&self) {
        if let Err(error) = self.command(Command::Unconfigure) {
            log::error!("could not release the surface: {error:#}");
        }
    }

    fn command(&self, command: Command) -> anyhow::Result<()> {
        let mut slot = self.shared.slot.lock();
        if self.thread.is_none() {
            anyhow::bail!("the render thread is gone");
        }
        if let Some(dropped) = slot.pending.take() {
            slot.done = slot.done.max(dropped.seq);
            recycle(&mut slot.spare, dropped.scene);
        }
        slot.answer = None;
        slot.command = Some(command);
        self.shared.work.notify_one();
        loop {
            if let Some(answer) = slot.answer.take() {
                return answer;
            }
            if self
                .thread
                .as_ref()
                .is_some_and(|thread| thread.is_finished())
            {
                anyhow::bail!("the render thread ended");
            }
            self.shared
                .answered
                .wait_for(&mut slot, Duration::from_millis(250));
        }
    }
}

impl Drop for RenderThread {
    fn drop(&mut self) {
        let _ = self.command(Command::Destroy);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn recycle(spare: &mut Vec<Copied>, mut scene: Copied) {
    if spare.len() < 2 {
        scene.0.clear();
        spare.push(scene);
    }
}

/// Copies what the renderer reads: its batches come from these lists alone.
fn copy_scene(from: &Scene, to: &mut Scene) {
    to.clear();
    to.shadows.extend_from_slice(&from.shadows);
    to.quads.extend_from_slice(&from.quads);
    to.paths.extend_from_slice(&from.paths);
    to.underlines.extend_from_slice(&from.underlines);
    to.monochrome_sprites
        .extend_from_slice(&from.monochrome_sprites);
    to.subpixel_sprites
        .extend_from_slice(&from.subpixel_sprites);
    to.polychrome_sprites
        .extend_from_slice(&from.polychrome_sprites);
    to.surfaces.extend_from_slice(&from.surfaces);
}

/// The render thread: commands first, then the newest frame, then sleep.
fn run(mut owned: Owned, surface: Surface, mut size: (i32, i32), shared: &Shared) {
    let mut surface = Some(surface);
    let started = Instant::now();
    let mut first = true;
    loop {
        let mut slot = shared.slot.lock();
        while slot.command.is_none() && slot.pending.is_none() {
            shared.work.wait(&mut slot);
        }
        if let Some(command) = slot.command.take() {
            drop(slot);
            let destroy = matches!(command, Command::Destroy);
            let answer = match command {
                Command::Replace(next, next_size) => {
                    let result = replace(&mut owned, &next, next_size);
                    if result.is_ok() {
                        size = next_size;
                        surface = Some(next);
                    }
                    result
                }
                Command::Unconfigure => {
                    owned.renderer.unconfigure_surface();
                    surface = None;
                    Ok(())
                }
                Command::Destroy => {
                    owned.renderer.destroy();
                    surface = None;
                    Ok(())
                }
            };
            shared.slot.lock().answer = Some(answer);
            shared.answered.notify_all();
            if destroy {
                return;
            }
            continue;
        }
        let Some(frame) = slot.pending.take() else {
            continue;
        };
        drop(slot);
        let mut report = Report::default();
        if owned.renderer.device_lost() {
            recover(&mut owned, surface.as_ref(), &mut report);
        }
        if frame.size != size {
            size = frame.size;
            owned
                .renderer
                .update_drawable_size(Size::new(DevicePixels(size.0), DevicePixels(size.1)));
        }
        let drawing = Instant::now();
        let presented = owned.renderer.draw(&frame.scene.0);
        let took = drawing.elapsed();
        if presented && std::mem::take(&mut first) {
            log::info!(
                "render: first frame presented {} ms after the window opened",
                started.elapsed().as_millis()
            );
        }
        if took >= SLOW_PRESENT {
            log::info!("slow present: {} ms on the render thread", took.as_millis());
        }
        report.needs_redraw |= owned.renderer.needs_redraw();
        let mut slot = shared.slot.lock();
        slot.done = slot.done.max(frame.seq);
        recycle(&mut slot.spare, frame.scene);
        let merged = &mut slot.report;
        merged.unpresented = if presented {
            0
        } else {
            merged.unpresented.saturating_add(1)
        };
        merged.needs_redraw |= report.needs_redraw;
        merged.slowest = merged.slowest.max(took);
        drop(slot);
        (shared.wake)();
    }
}

fn replace(owned: &mut Owned, surface: &Surface, size: (i32, i32)) -> anyhow::Result<()> {
    let instance = owned
        .gpu
        .borrow()
        .as_ref()
        .map(|context| context.instance.clone())
        .ok_or_else(|| anyhow::anyhow!("no GPU context"))?;
    owned.renderer.replace_surface(
        surface,
        super::window::surface_config(size.0, size.1),
        &instance,
    )
}

fn recover(owned: &mut Owned, surface: Option<&Surface>, report: &mut Report) {
    let Some(surface) = surface else {
        return;
    };
    match owned.renderer.recover(surface) {
        Ok(()) => report.needs_redraw = true,
        Err(error) => {
            // Asks for another frame, which tries again.
            report.needs_redraw = true;
            log::error!("GPU device lost and not recovered yet: {error:#}");
        }
    }
}
