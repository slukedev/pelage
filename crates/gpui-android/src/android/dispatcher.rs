//! GPUI's executors on Android. Main-thread work runs from an eventfd registered on the UI
//! thread's `ALooper`, so it interleaves with input and Choreographer messages; background work
//! runs on a small worker pool; timers wait on their own thread.

use crate::queue::PriorityQueue;
use gpui::{PlatformDispatcher, Priority, RunnableVariant};
use ndk::looper::{FdEvent, ThreadLooper};
use parking_lot::{Condvar, Mutex};
use std::{
    cmp::Ordering,
    collections::BinaryHeap,
    os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd},
    sync::Arc,
    thread::{self, ThreadId},
    time::{Duration, Instant},
};

/// How long one looper callback may run main-thread tasks before yielding to input and frames.
const MAIN_BUDGET: Duration = Duration::from_millis(4);

pub(crate) struct AndroidDispatcher {
    main: Arc<MainQueue>,
    background: Arc<WorkQueue>,
    timers: Arc<TimerQueue>,
    main_thread: ThreadId,
}

struct MainQueue {
    runnables: Mutex<PriorityQueue<RunnableVariant>>,
    wake: OwnedFd,
}

impl MainQueue {
    fn signal(&self) {
        let one: u64 = 1;
        // SAFETY: `wake` is an open eventfd and the buffer is the 8 bytes eventfd expects.
        // A full counter (EAGAIN) still leaves the fd readable, which is all that matters.
        unsafe {
            libc::write(
                self.wake.as_raw_fd(),
                (&raw const one).cast(),
                std::mem::size_of::<u64>(),
            );
        }
    }

    fn drain_signal(&self) {
        let mut count: u64 = 0;
        // SAFETY: as in `signal`; the fd is non-blocking, so an empty counter returns EAGAIN.
        unsafe {
            libc::read(
                self.wake.as_raw_fd(),
                (&raw mut count).cast(),
                std::mem::size_of::<u64>(),
            );
        }
    }

    /// Runs queued tasks for at most [`MAIN_BUDGET`], then signals itself again if any remain so
    /// the looper serves other messages first.
    fn run(&self) {
        self.drain_signal();
        let deadline = Instant::now() + MAIN_BUDGET;
        loop {
            let next = self.runnables.lock().pop();
            let Some(runnable) = next else {
                return;
            };
            crate::android::guard(|| {
                runnable.run();
            });
            if Instant::now() >= deadline {
                if !self.runnables.lock().is_empty() {
                    self.signal();
                }
                return;
            }
        }
    }
}

#[derive(Default)]
struct WorkQueue {
    runnables: Mutex<PriorityQueue<RunnableVariant>>,
    ready: Condvar,
}

struct Timer {
    due: Instant,
    order: u64,
    runnable: RunnableVariant,
}

impl PartialEq for Timer {
    fn eq(&self, other: &Self) -> bool {
        self.due == other.due && self.order == other.order
    }
}

impl Eq for Timer {}

impl PartialOrd for Timer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Timer {
    /// Reversed, so the max-heap yields the earliest deadline first.
    fn cmp(&self, other: &Self) -> Ordering {
        (other.due, other.order).cmp(&(self.due, self.order))
    }
}

#[derive(Default)]
struct TimerQueue {
    state: Mutex<TimerState>,
    changed: Condvar,
}

#[derive(Default)]
struct TimerState {
    heap: BinaryHeap<Timer>,
    next_order: u64,
}

impl AndroidDispatcher {
    /// Creates the executors' threads and registers the main queue on the calling thread's
    /// looper. Must be called on the UI thread.
    pub(crate) fn new() -> anyhow::Result<Self> {
        let looper = ThreadLooper::for_thread()
            .ok_or_else(|| anyhow::anyhow!("the UI thread has no ALooper"))?;
        // SAFETY: eventfd takes no pointers; a negative result is checked below.
        let fd = unsafe { libc::eventfd(0, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK) };
        if fd < 0 {
            anyhow::bail!("eventfd failed: {}", std::io::Error::last_os_error());
        }
        // SAFETY: `fd` was just created and is owned by nothing else.
        let wake = unsafe { OwnedFd::from_raw_fd(fd) };
        let main = Arc::new(MainQueue {
            runnables: Mutex::default(),
            wake,
        });
        let queue = main.clone();
        // The callback lives as long as the process: the queue's eventfd is never closed while
        // registered because the callback itself holds the queue.
        looper
            .add_fd_with_callback(main.wake.as_fd(), FdEvent::INPUT, move |_, _| {
                queue.run();
                true
            })
            .map_err(|_| anyhow::anyhow!("ALooper_addFd failed"))?;

        let background = Arc::new(WorkQueue::default());
        let workers = thread::available_parallelism()
            .map_or(2, |count| count.get().saturating_sub(1))
            .max(2);
        for index in 0..workers {
            let queue = background.clone();
            thread::Builder::new()
                .name(format!("gpui-worker-{index}"))
                .spawn(move || worker(&queue))?;
        }

        let timers = Arc::new(TimerQueue::default());
        let queue = timers.clone();
        thread::Builder::new()
            .name("gpui-timer".into())
            .spawn(move || timer_thread(&queue))?;

        Ok(Self {
            main,
            background,
            timers,
            main_thread: thread::current().id(),
        })
    }
}

fn worker(queue: &WorkQueue) {
    loop {
        let runnable = {
            let mut runnables = queue.runnables.lock();
            loop {
                if let Some(runnable) = runnables.pop() {
                    break runnable;
                }
                queue.ready.wait(&mut runnables);
            }
        };
        crate::android::guard(|| {
            runnable.run();
        });
    }
}

fn timer_thread(queue: &TimerQueue) {
    let mut state = queue.state.lock();
    loop {
        let now = Instant::now();
        match state.heap.peek().map(|timer| timer.due) {
            Some(due) if due <= now => {
                let Some(timer) = state.heap.pop() else {
                    continue;
                };
                drop(state);
                crate::android::guard(|| {
                    timer.runnable.run();
                });
                state = queue.state.lock();
            }
            Some(due) => {
                queue.changed.wait_until(&mut state, due);
            }
            None => queue.changed.wait(&mut state),
        }
    }
}

impl PlatformDispatcher for AndroidDispatcher {
    fn is_main_thread(&self) -> bool {
        thread::current().id() == self.main_thread
    }

    fn dispatch(&self, runnable: RunnableVariant, priority: Priority) {
        self.background.runnables.lock().push(priority, runnable);
        self.background.ready.notify_one();
    }

    fn dispatch_on_main_thread(&self, runnable: RunnableVariant, priority: Priority) {
        self.main.runnables.lock().push(priority, runnable);
        self.main.signal();
    }

    fn dispatch_after(&self, duration: Duration, runnable: RunnableVariant) {
        let mut state = self.timers.state.lock();
        let order = state.next_order;
        state.next_order += 1;
        state.heap.push(Timer {
            due: Instant::now() + duration,
            order,
            runnable,
        });
        drop(state);
        self.timers.changed.notify_one();
    }

    /// Audio threads may raise their own priority on Android; `SCHED_FIFO` is not available to
    /// apps, so the thread gets `THREAD_PRIORITY_URGENT_AUDIO`.
    fn spawn_realtime(&self, f: Box<dyn FnOnce() + Send>) {
        let spawned = thread::Builder::new()
            .name("gpui-realtime".into())
            .spawn(move || {
                // SAFETY: gettid has no preconditions; setpriority on our own thread id.
                let result = unsafe {
                    let tid = libc::gettid();
                    libc::setpriority(libc::PRIO_PROCESS, tid as libc::id_t, -19)
                };
                if result != 0 {
                    log::warn!("could not raise the realtime thread's priority");
                }
                f();
            });
        if let Err(error) = spawned {
            log::error!("could not spawn a realtime thread: {error}");
        }
    }
}
