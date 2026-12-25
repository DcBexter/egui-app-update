//! Work that finds more work, spread over threads. Used to read folders and to remove them.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// How many threads work at once: one per core, at least four because reading waits, at most 64.
pub(crate) fn threads() -> usize {
    std::thread::available_parallelism().map_or(4, |n| n.get().clamp(4, 64))
}

/// A lock another thread died with is still good here: nothing is left half done under any of them.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Where the first items are worked on.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Start {
    /// On the calling thread, which gets help only when there is enough to do.
    Here,
    /// Never on the calling thread.
    Elsewhere,
}

/// So long the calling thread works alone. Most folders are read by then, and starting threads takes longer.
const ALONE: Duration = Duration::from_micros(300);

/// Items a thread takes from the shared queue at once.
const BATCH: usize = 16;

struct Queue<D> {
    /// Items no thread holds yet.
    items: VecDeque<D>,
    /// How many threads hold items.
    busy: usize,
    waiting: usize,
    /// Everything is done, or a thread gave up. Nobody may wait any more.
    over: bool,
}

struct Shared<D> {
    queue: Mutex<Queue<D>>,
    ready: Condvar,
    /// Mirrors `Queue::waiting`, so a busy thread sees whether to share its items without taking the lock.
    waiting: AtomicUsize,
}

impl<D> Shared<D> {
    /// Moves a batch of items into `local`. Waits while others may still add some. False when no more will come.
    fn refill(&self, local: &mut Vec<D>) -> bool {
        let mut queue = lock(&self.queue);
        loop {
            if queue.over || (queue.items.is_empty() && queue.busy == 0) {
                return false;
            }
            if !queue.items.is_empty() {
                // Whoever still waits should find some too: near the end of a tree there are few, but each may be large.
                let fair = (queue.items.len() / (queue.waiting + 1)).clamp(1, BATCH);
                // The oldest first: they are nearer to the root, and a long chain of folders below one of them would
                // otherwise be begun last, when nothing is left to do beside it.
                local.extend(queue.items.drain(..fair).rev());
                queue.busy += 1;
                return true;
            }
            queue.waiting += 1;
            self.waiting.store(queue.waiting, Relaxed);
            queue = self.ready.wait(queue).unwrap_or_else(PoisonError::into_inner);
            queue.waiting -= 1;
            self.waiting.store(queue.waiting, Relaxed);
        }
    }

    /// Gives the older half of a thread's items to the others, when some of them wait.
    fn share(&self, local: &mut Vec<D>) {
        if local.len() < 2 || self.waiting.load(Relaxed) == 0 {
            return;
        }
        let give = local.len() / 2;
        let mut queue = lock(&self.queue);
        queue.items.extend(local.drain(..give));
        for _ in 0..give.min(queue.waiting) {
            self.ready.notify_one();
        }
    }
}

/// A thread leaves only when all is done, when it was stopped, or when it panics. In every case nobody may go on
/// waiting for it.
struct Leave<'a, D>(&'a Shared<D>);

impl<D> Drop for Leave<'_, D> {
    fn drop(&mut self) {
        lock(&self.0.queue).over = true;
        self.0.ready.notify_all();
    }
}

fn worker<S, D>(
    shared: &Shared<D>,
    stop: &AtomicBool,
    mut state: S,
    work: &(dyn Fn(D, &mut S, &mut Vec<D>) + Sync),
) -> S {
    let _leave = Leave(shared);
    let mut local = Vec::new();
    let mut holding = false;
    while !stop.load(Relaxed) {
        let Some(item) = local.pop() else {
            if std::mem::take(&mut holding) {
                lock(&shared.queue).busy -= 1;
            }
            if !shared.refill(&mut local) {
                break;
            }
            holding = true;
            continue;
        };
        work(item, &mut state, &mut local);
        shared.share(&mut local);
    }
    state
}

/// Runs `work` on every item and on what `work` adds, newest first. Each thread has its own state, all of them are
/// returned. Ends early when `stop` is set. A panic in `work` ends all threads and is passed on.
pub(crate) fn spread<S: Send, D: Send>(
    roots: Vec<D>,
    stop: &AtomicBool,
    threads: usize,
    start: Start,
    init: &(dyn Fn() -> S + Sync),
    work: &(dyn Fn(D, &mut S, &mut Vec<D>) + Sync),
) -> Vec<S> {
    let mut items = roots;
    let mut here = None;
    if start == Start::Here {
        let mut state = init();
        let started = Instant::now();
        while threads < 2 || items.len() < 2 || started.elapsed() < ALONE {
            if stop.load(Relaxed) {
                return vec![state];
            }
            let Some(item) = items.pop() else { return vec![state] };
            work(item, &mut state, &mut items);
        }
        here = Some(state);
    }
    let shared = Shared {
        queue: Mutex::new(Queue { items: items.into(), busy: 0, waiting: 0, over: false }),
        ready: Condvar::new(),
        waiting: AtomicUsize::new(0),
    };
    std::thread::scope(|scope| {
        let more = threads - usize::from(here.is_some());
        // A system that is out of threads gives fewer. That is no reason to give up.
        let workers: Vec<_> = (0..more)
            .map_while(|_| std::thread::Builder::new().spawn_scoped(scope, || worker(&shared, stop, init(), work)).ok())
            .collect();
        if here.is_none() && workers.is_empty() {
            here = Some(init());
        }
        let mut states: Vec<S> = here.map(|state| worker(&shared, stop, state, work)).into_iter().collect();
        for one in workers {
            states.push(one.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)));
        }
        states
    })
}
