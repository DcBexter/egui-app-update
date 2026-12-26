//! Work spread over threads. They are the same for every call in the program, stay once they were needed and sleep
//! in between: starting some for each folder took time, and what other libraries keep per thread (the graphics driver of
//! NVIDIA, for example) was never given back.
//!
//! Not rayon: whoever waits there for its helpers also waits for those that have not begun, behind the work of
//! everybody else. Here the calling thread always works itself and takes back what nobody has begun. So a call gets
//! done even when all threads are busy, and work may spread more work.

use std::any::Any;
use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// The threads for everything here. Each calling thread works beside them.
///
/// Measured under Windows on 16 cores with 32 threads, together with the calling one, in milliseconds. The first column
/// is how it was before, with 32 new threads for each folder:
///
/// | folder                     | new ones | 8    | 16   | 24   | 32   |
/// |----------------------------|----------|------|------|------|------|
/// | 27,000 entries             | 21.2     | 32.0 | 23.4 | 21.7 | 21.2 |
/// | 4,000 folders, 40 deep     | 23.6     | 39.1 | 25.0 | 22.5 | 21.5 |
/// | the one of the system      | 1429     | 1651 | 1303 | 1404 | 1468 |
pub(crate) static POOL: Pool = Pool::new(23);

/// How many threads work on one call: one per core, at least four because reading waits, at most those of `POOL`.
pub(crate) fn threads() -> usize {
    std::thread::available_parallelism().map_or(4, |n| n.get().clamp(4, POOL.most + 1))
}

/// A lock another thread died with is still good here: nothing is left half done under any of them.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn wait<'a, T>(ready: &Condvar, guard: MutexGuard<'a, T>) -> MutexGuard<'a, T> {
    ready.wait(guard).unwrap_or_else(PoisonError::into_inner)
}

/// Threads that stay, never more than `most`.
pub(crate) struct Pool {
    pub(crate) most: usize,
    state: Mutex<State>,
    /// There is a new call for help.
    called: Condvar,
    /// A thread is done with helping.
    done: Condvar,
}

struct State {
    calls: VecDeque<&'static Crew<'static>>,
    threads: usize,
    /// Threads that help nobody. Some of them may just be on their way to one of the calls.
    idle: usize,
}

/// Those who work on one thing: the calling thread, and whoever of the pool comes to help.
pub(crate) struct Crew<'a> {
    pool: &'static Pool,
    help: &'a (dyn Fn(&Crew) + Sync),
    /// Threads of the pool that are at it. Changed only while the state of the pool is locked.
    helping: AtomicUsize,
    panic: Mutex<Option<Box<dyn Any + Send>>>,
}

impl Crew<'_> {
    /// Asks for `count` threads to run `help`, each once. They come when they are free, so perhaps never.
    pub(crate) fn call(&self, count: usize) {
        self.pool.add(self, count, false);
    }

    /// Returns when no thread helps any more and none will. With `all` those who were called finish first, otherwise
    /// only those who have begun.
    fn settle(&self, all: bool) {
        let mut state = lock(&self.pool.state);
        loop {
            let called = |crew: &&Crew| std::ptr::from_ref(*crew).addr() == std::ptr::from_ref(self).addr();
            if !all {
                state.calls.retain(|crew| !called(crew));
            }
            if self.helping.load(Relaxed) == 0 && !state.calls.iter().any(called) {
                return;
            }
            state = wait(&self.pool.done, state);
        }
    }
}

impl Drop for Crew<'_> {
    /// Also when the calling thread panics: what the others work with lives on its stack.
    fn drop(&mut self) {
        self.settle(false);
    }
}

impl Pool {
    pub(crate) const fn new(most: usize) -> Pool {
        let state = State { calls: VecDeque::new(), threads: 0, idle: 0 };
        Pool { most, state: Mutex::new(state), called: Condvar::new(), done: Condvar::new() }
    }

    /// Runs `lead` on this thread. With the crew it gets, it can call others for `help`, and so can they. Returns when
    /// nobody is at it any more. A panic of a helper is passed on then.
    pub(crate) fn crew<R>(&'static self, help: &(dyn Fn(&Crew) + Sync), lead: impl FnOnce(&Crew) -> R) -> R {
        let crew = Crew { pool: self, help, helping: AtomicUsize::new(0), panic: Mutex::new(None) };
        let result = lead(&crew);
        crew.settle(false);
        if let Some(panic) = lock(&crew.panic).take() {
            resume_unwind(panic);
        }
        result
    }

    /// Runs `work` on another thread than this one, and waits for it. When none is free, on one of its own: whoever
    /// has the others may be waiting for this one.
    #[cfg(windows)]
    pub(crate) fn elsewhere(&'static self, work: &(dyn Fn() + Sync)) {
        let begun = self.crew(&|_| work(), |crew| {
            let begins = self.add(crew, 1, true);
            crew.settle(true);
            begins
        });
        if !begun {
            std::thread::scope(|scope| match std::thread::Builder::new().spawn_scoped(scope, work) {
                Ok(thread) => thread.join().unwrap_or_else(|panic| resume_unwind(panic)),
                Err(_) => work(),
            });
        }
    }

    /// Puts `count` calls on the list, with `now` only if somebody is free for each. False when not.
    fn add(&'static self, crew: &Crew, count: usize, now: bool) -> bool {
        let mut state = lock(&self.state);
        let wanted = state.calls.len() + count;
        while state.idle < wanted && state.threads < self.most {
            // A system that is out of threads gives fewer. That is no reason to give up.
            if std::thread::Builder::new().name("files".into()).spawn(|| self.serve()).is_err() {
                break;
            }
            state.threads += 1;
            state.idle += 1;
        }
        if now && state.idle < wanted {
            return false;
        }
        // SAFETY: only the lifetimes change. `settle` runs before the crew and what it borrows end, also in a panic
        // (`Drop`). It takes the calls off the list and waits for all who took one, under the lock both happen under
        let crew = unsafe { std::mem::transmute::<&Crew<'_>, &'static Crew<'static>>(crew) };
        for _ in 0..count {
            state.calls.push_back(crew);
            self.called.notify_one();
        }
        true
    }

    /// What each thread of the pool does, for ever.
    fn serve(&self) {
        let mut state = lock(&self.state);
        loop {
            let Some(crew) = state.calls.pop_front() else {
                state = wait(&self.called, state);
                continue;
            };
            state.idle -= 1;
            crew.helping.fetch_add(1, Relaxed);
            drop(state);
            if let Err(panic) = catch_unwind(AssertUnwindSafe(|| (crew.help)(crew))) {
                *lock(&crew.panic) = Some(panic);
            }
            state = lock(&self.state);
            state.idle += 1;
            // From here on the crew may be gone as soon as the lock is.
            crew.helping.fetch_sub(1, Relaxed);
            self.done.notify_all();
        }
    }
}

/// Calls `work` for every item, on the threads that everything here shares, and returns the answers in the order of the
/// items. The calling thread works along, and `work` may itself call whatever there is here. A panic in `work` is passed
/// on when the other threads are done.
///
/// For work that takes a while: each item is handed out by itself. Items must not wait for one another, as it is not
/// sure that two of them ever run at once.
pub fn map<'a, T: Sync, R: Send>(items: &'a [T], work: &(dyn Fn(&'a T) -> R + Sync)) -> Vec<R> {
    let (next, done) = (AtomicUsize::new(0), Mutex::new(Vec::with_capacity(items.len())));
    let work = || {
        while let index = next.fetch_add(1, Relaxed)
            && let Some(item) = items.get(index)
        {
            let answer = work(item);
            lock(&done).push((index, answer));
        }
    };
    POOL.crew(&|_| work(), |crew| {
        crew.call(threads().min(items.len()).saturating_sub(1));
        work();
    });
    let mut done = done.into_inner().unwrap_or_else(PoisonError::into_inner);
    done.sort_unstable_by_key(|(index, _)| *index);
    done.into_iter().map(|(_, answer)| answer).collect()
}

/// So long the calling thread works alone. Most folders are read by then, and waking others takes longer.
const ALONE: Duration = Duration::from_micros(300);

/// Items a thread takes from the shared queue at once.
const BATCH: usize = 16;

struct Queue<D> {
    /// Items no thread holds yet.
    items: VecDeque<D>,
    /// How many threads hold items.
    busy: usize,
    /// How many more may be called for help.
    absent: usize,
    /// The calling thread has nothing to do. The others leave then, it waits for them.
    waiting: bool,
    /// A thread gave up. Nobody may wait for it.
    over: bool,
}

impl<D> Queue<D> {
    /// How many could do something if there were more items.
    fn hungry(&self) -> usize {
        self.absent + usize::from(self.waiting)
    }
}

/// What the threads of one `spread` share.
struct Shared<'a, S, D> {
    queue: Mutex<Queue<D>>,
    /// The calling thread may go on.
    ready: Condvar,
    /// Mirrors `Queue::hungry`, so a busy thread sees whether to share its items without taking the lock.
    hungry: AtomicUsize,
    /// States of helpers that left. The next one goes on with it.
    states: Mutex<Vec<S>>,
    stop: &'a AtomicBool,
    work: &'a (dyn Fn(D, &mut S, &mut Vec<D>) + Sync),
}

impl<S, D> Shared<'_, S, D> {
    /// Moves a batch of items into `local`, which is empty. False when there are none and the thread has to go. The
    /// calling thread, `lead`, waits as long as others may still add some.
    fn refill(&self, local: &mut Vec<D>, holding: &mut bool, lead: bool) -> bool {
        let mut queue = lock(&self.queue);
        queue.busy -= usize::from(std::mem::take(holding));
        while queue.items.is_empty() && lead && queue.busy > 0 && !queue.over {
            queue.waiting = true;
            self.hungry.store(queue.hungry(), Relaxed);
            queue = wait(&self.ready, queue);
            queue.waiting = false;
            self.hungry.store(queue.hungry(), Relaxed);
        }
        if queue.items.is_empty() || queue.over || self.stop.load(Relaxed) {
            queue.absent += usize::from(!lead);
            self.hungry.store(queue.hungry(), Relaxed);
            if queue.busy == 0 {
                self.ready.notify_one();
            }
            return false;
        }
        // Whoever comes next should find some too: near the end of a tree there are few, but each may be large.
        let fair = (queue.items.len() / (queue.hungry() + 1)).clamp(1, BATCH);
        // The oldest first: they are nearer to the root, and a long chain of folders below one of them would
        // otherwise be begun last, when nothing is left to do beside it.
        local.extend(queue.items.drain(..fair).rev());
        queue.busy += 1;
        *holding = true;
        true
    }

    /// Gives the older half of a thread's items to others, when some have nothing to do.
    fn share(&self, local: &mut Vec<D>, crew: &Crew) {
        if local.len() < 2 || self.hungry.load(Relaxed) == 0 {
            return;
        }
        let give = local.len() / 2;
        let mut queue = lock(&self.queue);
        queue.items.extend(local.drain(..give));
        let lead = usize::from(queue.waiting);
        if lead > 0 {
            self.ready.notify_one();
        }
        self.call(queue, give - lead, crew);
    }

    /// Calls as many as there may be, at most `count`.
    fn call(&self, mut queue: MutexGuard<Queue<D>>, count: usize, crew: &Crew) {
        let count = count.min(queue.absent);
        queue.absent -= count;
        self.hungry.store(queue.hungry(), Relaxed);
        drop(queue);
        if count > 0 {
            crew.call(count);
        }
    }

    fn run(&self, state: &mut S, crew: &Crew, lead: bool) {
        let _leave = Leave(self);
        let (mut local, mut holding) = (Vec::new(), false);
        loop {
            // When it was stopped, what is left is let go.
            let item = if self.stop.load(Relaxed) { None } else { local.pop() };
            match item {
                Some(item) => {
                    (self.work)(item, state, &mut local);
                    self.share(&mut local, crew);
                }
                None if self.refill(&mut local, &mut holding, lead) => {}
                None => return,
            }
        }
    }
}

/// A thread that panics keeps its items. So nobody may go on waiting for it.
struct Leave<'a, 'b, S, D>(&'a Shared<'b, S, D>);

impl<S, D> Drop for Leave<'_, '_, S, D> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            lock(&self.0.queue).over = true;
            self.0.ready.notify_one();
        }
    }
}

/// Runs `work` on every item and on what `work` adds, newest first: here, with help from `pool` when there is enough to
/// do, on `threads` at most. Each thread has its own state, all of them are returned. Ends early when `stop` is set. A
/// panic in `work` ends all and is passed on.
pub(crate) fn spread<S: Send, D: Send>(
    pool: &'static Pool,
    roots: Vec<D>,
    stop: &AtomicBool,
    threads: usize,
    init: &(dyn Fn() -> S + Sync),
    work: &(dyn Fn(D, &mut S, &mut Vec<D>) + Sync),
) -> Vec<S> {
    let threads = threads.min(pool.most + 1);
    let mut items = roots;
    let mut state = init();
    let started = Instant::now();
    while threads < 2 || items.len() < 2 || started.elapsed() < ALONE {
        if stop.load(Relaxed) {
            return vec![state];
        }
        let Some(item) = items.pop() else { return vec![state] };
        work(item, &mut state, &mut items);
    }
    let count = items.len() - 1;
    let queue = Queue { items: items.into(), busy: 0, absent: threads - 1, waiting: false, over: false };
    let shared = Shared {
        queue: Mutex::new(queue),
        ready: Condvar::new(),
        hungry: AtomicUsize::new(0),
        states: Mutex::default(),
        stop,
        work,
    };
    let help = |crew: &Crew| {
        let state = lock(&shared.states).pop();
        let mut state = state.unwrap_or_else(init);
        shared.run(&mut state, crew, false);
        lock(&shared.states).push(state);
    };
    pool.crew(&help, |crew| {
        shared.call(lock(&shared.queue), count, crew);
        shared.run(&mut state, crew, true);
    });
    let mut states = shared.states.into_inner().unwrap_or_else(PoisonError::into_inner);
    states.push(state);
    states
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use std::sync::mpsc;
    use std::thread::{self, ThreadId};

    static GO: AtomicBool = AtomicBool::new(false);

    /// Fails instead of waiting for ever.
    fn soon(test: impl FnOnce() + Send + 'static) {
        let (done, over) = mpsc::channel();
        let test = thread::spawn(move || {
            test();
            let _ = done.send(());
        });
        if over.recv_timeout(Duration::from_secs(120)) == Err(mpsc::RecvTimeoutError::Timeout) {
            panic!("nobody goes on");
        }
        test.join().unwrap_or_else(|panic| resume_unwind(panic));
    }

    /// A tree of numbers: each below `inner` brings two more. Every one takes a moment, so that others get to help.
    fn count(pool: &'static Pool, inner: usize, each: &(dyn Fn(usize) + Sync)) -> usize {
        let work = |n: usize, seen: &mut usize, found: &mut Vec<usize>| {
            *seen += 1;
            each(n);
            thread::sleep(Duration::from_micros(20));
            if n < inner {
                found.extend([2 * n, 2 * n + 1]);
            }
        };
        spread(pool, vec![1], &GO, 64, &|| 0, &work).iter().sum()
    }

    #[test]
    fn the_same_threads_every_time() {
        static POOL: Pool = Pool::new(3);
        soon(|| {
            let seen = Mutex::new(HashSet::<ThreadId>::new());
            for _ in 0..200 {
                assert_eq!(count(&POOL, 64, &|_| _ = lock(&seen).insert(thread::current().id())), 127);
            }
            let seen = lock(&seen).len();
            assert!((2..=4).contains(&seen), "three and this one, not {seen}");
            let state = lock(&POOL.state);
            assert_eq!((state.threads, state.idle), (3, 3));
        });
    }

    /// More callers than threads, and each piece of work spreads more of it, twice.
    #[test]
    fn work_that_spreads_work() {
        static POOL: Pool = Pool::new(2);
        soon(|| {
            thread::scope(|scope| {
                for _ in 0..8 {
                    scope.spawn(|| {
                        let inner = || count(&POOL, 8, &|_| assert_eq!(count(&POOL, 8, &|_| ()), 15));
                        assert_eq!(count(&POOL, 16, &|_| assert_eq!(inner(), 15)), 31);
                    });
                }
            });
            let state = lock(&POOL.state);
            assert_eq!((state.threads, state.calls.len()), (2, 0));
        });
    }

    /// The only thread there is waits for the one that calls. That one gets everything done all the same.
    #[test]
    fn nobody_has_to_come() {
        static POOL: Pool = Pool::new(1);
        soon(|| {
            let (go, wait) = mpsc::channel();
            let (begun, begins) = mpsc::channel();
            let wait = Mutex::new(wait);
            let help = |_: &Crew| {
                begun.send(()).unwrap();
                lock(&wait).recv().unwrap();
            };
            POOL.crew(&help, |crew| {
                crew.call(1);
                begins.recv().unwrap();
                assert_eq!(count(&POOL, 64, &|_| ()), 127);
                #[cfg(windows)]
                {
                    let (here, there) = (thread::current().id(), Mutex::new(None));
                    POOL.elsewhere(&|| *lock(&there) = Some(thread::current().id()));
                    assert!(lock(&there).is_some_and(|there| there != here));
                }
                go.send(()).unwrap();
            });
        });
    }

    /// Whoever panics, the caller hears of it, and the threads go on with the next call.
    #[test]
    fn panics_reach_the_caller() {
        static POOL: Pool = Pool::new(2);
        soon(|| {
            let here = thread::current().id();
            for of_helper in [true, false] {
                let each = |_| {
                    let helper = thread::current().id() != here;
                    if helper == of_helper {
                        resume_unwind(Box::new("expected"));
                    }
                };
                let result = catch_unwind(|| count(&POOL, usize::MAX / 4, &each));
                assert_eq!(result.unwrap_err().downcast_ref(), Some(&"expected"));
                assert_eq!(count(&POOL, 64, &|_| ()), 127);
            }
            let state = lock(&POOL.state);
            assert_eq!((state.threads, state.idle, state.calls.len()), (2, 2, 0));
        });
    }

    #[test]
    fn map_keeps_the_order() {
        soon(|| {
            let items: Vec<usize> = (0..500).collect();
            let twice = |n: &usize| map(&items[..*n % 9], &|m| m * 2).into_iter().sum::<usize>() + n;
            let expected: Vec<usize> = items.iter().map(|n| (n % 9) * (n % 9).saturating_sub(1) + n).collect();
            assert_eq!(map(&items, &twice), expected);
            assert!(map(&items[..0], &twice).is_empty());
            assert!(
                catch_unwind(|| map(&items, &|n| if *n == 7 {
                    resume_unwind(Box::new(()))
                }))
                .is_err()
            );
            assert_eq!(map(&items, &twice), expected);
        });
    }
}
