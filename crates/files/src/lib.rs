//! Folders: measure, walk and remove them. Links are never followed.
//! Windows and Linux reach every folder and file from the handle of its parent (see `sys_windows` and
//! `sys_linux`), so a link swapped in below a folder cannot send a call somewhere else. Removal runs on several
//! threads; a folder is deleted only after everything in it is gone.

use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

pub mod tree;

#[cfg(windows)]
mod sys_windows;
#[cfg(windows)]
use sys_windows as sys;
#[cfg(windows)]
use sys_windows::{Pending as Dir, read as read_folder, root as root_of};
#[cfg(target_os = "linux")]
mod sys_linux;
#[cfg(target_os = "linux")]
use sys_linux as sys;
#[cfg(all(unix, not(target_os = "linux")))]
compile_error!("files: removal needs Windows or Linux");
#[cfg(unix)]
use path_read::{Dir, read as read_folder, root as root_of};

/// Totals of a folder. `denied` counts entries that could not be read.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Sum {
    pub files: u64,
    pub folders: u64,
    pub bytes: u64,
    pub on_disk: u64,
    pub newest: i64,
    pub denied: u32,
}

impl Sum {
    fn add(&mut self, other: &Sum) {
        self.files += other.files;
        self.folders += other.folders;
        self.bytes += other.bytes;
        self.on_disk += other.on_disk;
        self.newest = self.newest.max(other.newest);
        self.denied += other.denied;
    }
}

/// Counts everything below `folder`. Hard links count once (Unix only here).
/// Links are not counted: their target is counted where it lives.
pub fn measure(folder: &Path, stop: &AtomicBool) -> Sum {
    let seen = Mutex::new(HashSet::new());
    let parts = crawl(folder, stop, threads(), &Sum::default, &|sum: &mut Sum, entry: &Entry| {
        if entry.lost {
            sum.denied += 1;
            return Go::Over;
        }
        if entry.is_link {
            return Go::Over;
        }
        if entry.is_folder {
            sum.folders += 1;
        } else {
            sum.files += 1;
            if entry.hard_link_seen(&seen) {
                sum.bytes += entry.bytes;
                sum.on_disk += entry.on_disk;
            }
        }
        sum.newest = sum.newest.max(entry.modified);
        if entry.denied {
            sum.denied += 1;
        }
        Go::Into
    });
    let mut total = Sum::default();
    for part in &parts {
        total.add(part);
    }
    total
}

/// One child of a folder, as `walk` reports it.
pub struct Entry<'a> {
    pub folder: &'a Path,
    pub name: &'a OsStr,
    pub is_folder: bool,
    pub is_link: bool,
    pub bytes: u64,
    pub on_disk: u64,
    pub modified: i64,
    /// The attributes of this entry could not be read, or it could not be listed.
    pub denied: bool,
    /// Nothing about this entry could be read. It is only reported as denied.
    pub(crate) lost: bool,
    pub(crate) inode: Option<(u64, u64, u64)>,
}

impl Entry<'_> {
    /// True the first time a hard-linked file is seen; later names of it are not counted again.
    /// Only files with more than one link take the lock.
    fn hard_link_seen(&self, seen: &Mutex<HashSet<(u64, u64)>>) -> bool {
        match self.inode {
            Some((dev, ino, links)) if links > 1 => lock(seen).insert((dev, ino)),
            _ => true,
        }
    }
}

/// What `walk` does after a child: go into it, skip it, or stop everything.
pub enum Go {
    Into,
    Over,
    Stop,
}

/// Visits every entry below `folder`, from several threads, in no fixed order.
/// Links are reported but never entered. Nothing here recurses on the call stack.
pub fn walk(folder: &Path, each: &(dyn Fn(&Entry) -> Go + Sync)) {
    crawl(folder, &AtomicBool::new(false), threads(), &|| (), &|_: &mut (), entry: &Entry| each(entry));
}

/// How many threads read or delete folders at once. As in Platzwart: at least four, at most 64, one per core.
fn threads() -> usize {
    std::thread::available_parallelism().map_or(4, |n| n.get().clamp(4, 64))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the system says about one child: kind, size and time. Links are reported as links, never entered.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Info {
    pub folder: bool,
    pub link: bool,
    pub readonly: bool,
    pub bytes: u64,
    pub on_disk: u64,
    pub modified: i64,
}

/// Work shared between threads: items no thread holds yet, how many threads hold work, and how many sleep.
struct Queue<D> {
    items: Vec<D>,
    busy: usize,
    waiting: usize,
}

struct Shared<D> {
    queue: Mutex<Queue<D>>,
    ready: Condvar,
    /// Mirrors `Queue::waiting`, so a busy thread can see whether to share its work without taking the lock.
    waiting_now: AtomicUsize,
}

/// Items a thread takes from the shared queue at once.
const BATCH: usize = 16;

impl<D> Shared<D> {
    /// Moves a batch of items into `local`. Waits while others may still add work. False when no work can come.
    fn refill(&self, local: &mut Vec<D>, stop: &AtomicBool) -> bool {
        let mut queue = lock(&self.queue);
        loop {
            if stop.load(Ordering::Relaxed) {
                self.ready.notify_all();
                return false;
            }
            if !queue.items.is_empty() {
                let from = queue.items.len().saturating_sub(BATCH);
                local.extend(queue.items.drain(from..));
                queue.busy += 1;
                return true;
            }
            if queue.busy == 0 {
                self.ready.notify_all();
                return false;
            }
            queue.waiting += 1;
            self.waiting_now.store(queue.waiting, Ordering::Relaxed);
            queue = self.ready.wait(queue).unwrap_or_else(PoisonError::into_inner);
            queue.waiting -= 1;
            self.waiting_now.store(queue.waiting, Ordering::Relaxed);
        }
    }

    /// The calling thread has no work left and no longer counts as busy.
    fn idle(&self) {
        let mut queue = lock(&self.queue);
        queue.busy -= 1;
        if queue.busy == 0 && queue.items.is_empty() {
            self.ready.notify_all();
        }
    }

    /// Gives the older half of a thread's items to the others, when some of them sleep.
    fn share(&self, local: &mut Vec<D>) {
        if local.len() < 2 || self.waiting_now.load(Ordering::Relaxed) == 0 {
            return;
        }
        let mut queue = lock(&self.queue);
        let give = local.len() / 2;
        queue.items.extend(local.drain(..give));
        for _ in 0..give.min(queue.waiting) {
            self.ready.notify_one();
        }
    }
}

/// Runs `work` on every item and on what `work` finds, on `threads` threads. Each thread has its own state, which
/// is returned. Each thread works depth first on its own items and shares some of them. With one thread everything
/// runs on the calling thread, depth first.
fn spread<S: Send, D: Send>(
    roots: Vec<D>,
    stop: &AtomicBool,
    threads: usize,
    init: &(dyn Fn() -> S + Sync),
    work: &(dyn Fn(D, &mut S, &mut Vec<D>) + Sync),
) -> Vec<S> {
    if threads <= 1 {
        let mut state = init();
        let mut stack = roots;
        while let Some(item) = stack.pop() {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            work(item, &mut state, &mut stack);
        }
        return vec![state];
    }
    let shared = Shared {
        queue: Mutex::new(Queue { items: roots, busy: 0, waiting: 0 }),
        ready: Condvar::new(),
        waiting_now: AtomicUsize::new(0),
    };
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                scope.spawn(|| {
                    let mut state = init();
                    let mut local = Vec::new();
                    let mut found = Vec::new();
                    let mut holding = false;
                    loop {
                        if stop.load(Ordering::Relaxed) {
                            break;
                        }
                        if let Some(item) = local.pop() {
                            work(item, &mut state, &mut found);
                            local.append(&mut found);
                            shared.share(&mut local);
                            continue;
                        }
                        if holding {
                            shared.idle();
                        }
                        if !shared.refill(&mut local, stop) {
                            break;
                        }
                        holding = true;
                    }
                    state
                })
            })
            .collect();
        workers.into_iter().map(|w| w.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))).collect()
    })
}

/// Lists every folder below `folder` and calls `each` for every child, with the state of the thread
/// that sees it. Returns one state per thread.
fn crawl<S: Send>(
    folder: &Path,
    stop: &AtomicBool,
    threads: usize,
    init: &(dyn Fn() -> S + Sync),
    each: &(dyn Fn(&mut S, &Entry) -> Go + Sync),
) -> Vec<S> {
    spread(vec![root_of(folder)], stop, threads, init, &|dir: Dir, state: &mut S, found: &mut Vec<Dir>| {
        read_folder(dir, stop, state, each, found)
    })
}

/// Lists a folder by its path. Used on Unix for `measure` and `walk`: `std` resolves the path for each call.
#[cfg(unix)]
mod path_read {
    use super::*;

    pub(crate) type Dir = PathBuf;

    pub(crate) fn root(folder: &Path) -> Dir {
        folder.to_path_buf()
    }

    pub(crate) fn read<S>(
        dir: Dir,
        stop: &AtomicBool,
        state: &mut S,
        each: &(dyn Fn(&mut S, &Entry) -> Go + Sync),
        found: &mut Vec<Dir>,
    ) {
        list(&dir, stop, state, each, found);
    }

    /// Reads one folder and reports its children. Folders found are added to `found`.
    fn list<S>(
        dir: &Path,
        stop: &AtomicBool,
        state: &mut S,
        each: &(dyn Fn(&mut S, &Entry) -> Go + Sync),
        found: &mut Vec<PathBuf>,
    ) {
        let read = match fs::read_dir(dir) {
            Ok(read) => read,
            Err(_) => {
                // The parent reported this folder already. Report it again as lost, so it is not silent.
                let (parent, name) = match dir.parent() {
                    Some(parent) => (parent, dir.file_name().unwrap_or(OsStr::new(""))),
                    None => (dir, OsStr::new("")),
                };
                each(state, &lost(parent, name));
                return;
            }
        };
        for item in read {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            let Ok(item) = item else {
                each(state, &lost(dir, OsStr::new("")));
                continue;
            };
            let name = item.file_name();
            let (is_folder, is_link, bytes, on_disk, modified, inode, denied) = describe(&item);
            let entry = Entry {
                folder: dir,
                name: &name,
                is_folder,
                is_link,
                bytes,
                on_disk,
                modified,
                denied,
                lost: false,
                inode,
            };
            match each(state, &entry) {
                Go::Stop => {
                    stop.store(true, Ordering::Relaxed);
                    return;
                }
                Go::Into if is_folder && !is_link => found.push(dir.join(&name)),
                _ => {}
            }
        }
    }

    /// What `walk` reports for one child: folder, link, bytes, on disk, modified, inode, denied.
    type Facts = (bool, bool, u64, u64, i64, Option<(u64, u64, u64)>, bool);

    /// Reads what `walk` reports for one child. `DirEntry::metadata` does not follow links.
    fn describe(item: &fs::DirEntry) -> Facts {
        let Ok(kind) = item.file_type() else {
            return (false, false, 0, 0, 0, None, true);
        };
        let Ok(meta) = item.metadata() else {
            return (kind.is_dir(), kind.is_symlink(), 0, 0, 0, None, true);
        };
        let modified = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
        let (on_disk, inode) = allocation(&meta);
        (kind.is_dir(), kind.is_symlink(), meta.len(), on_disk, modified, inode, false)
    }

    #[cfg(unix)]
    fn allocation(meta: &fs::Metadata) -> (u64, Option<(u64, u64, u64)>) {
        use std::os::unix::fs::MetadataExt;
        (meta.blocks() * 512, Some((meta.dev(), meta.ino(), meta.nlink())))
    }
}
/// The name of a child that could not be read, reported as denied.
fn lost<'a>(folder: &'a Path, name: &'a OsStr) -> Entry<'a> {
    Entry {
        folder,
        name,
        is_folder: false,
        is_link: false,
        bytes: 0,
        on_disk: 0,
        modified: 0,
        denied: true,
        lost: true,
        inode: None,
    }
}

/// Where removal may happen. Opening it refuses drives, links and the folders of the system and the user.
/// The folder stays open as long as the place lives, and removal works from that handle.
pub struct Place {
    handle: sys::Handle,
    real: PathBuf,
}

impl Place {
    /// Opens `folder` for removal. A link in the middle of the path is followed once, here: ask `real` where that
    /// led to. The last part must be a folder itself. `..` is refused before anything is resolved.
    pub fn open(folder: &Path) -> io::Result<Place> {
        if folder.components().any(|c| matches!(c, Component::ParentDir)) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "parent references are not allowed"));
        }
        let handle = sys::open_place(folder)?;
        let info = sys::info(&handle)?;
        if info.link || !info.folder {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a plain folder"));
        }
        let real = sys::real_path(&handle)?;
        // A drive or the Unix root: prefix and root only.
        if real.components().count() <= 2 || is_protected(&real) {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "protected folder"));
        }
        Ok(Place { handle, real })
    }

    /// Where the folder really is, as the system names the opened handle: no link anywhere in it, and on Windows
    /// without the `\\?\` prefix. It differs from the path given to `open` when a link was on the way.
    pub fn real(&self) -> &Path {
        &self.real
    }
}

/// Folder text for comparisons: resolved, without the verbatim prefix, lower case on Windows.
fn comparable(path: &Path) -> String {
    let text = path.to_string_lossy().into_owned();
    let text = match (cfg!(windows), text.strip_prefix(r"\\?\UNC\")) {
        (true, Some(share)) => format!(r"\\{share}").to_lowercase(),
        (true, None) => text.strip_prefix(r"\\?\").unwrap_or(text.as_str()).to_lowercase(),
        (false, _) => text,
    };
    let separators: &[char] = if cfg!(windows) { &['\\', '/'] } else { &['/'] };
    text.trim_end_matches(separators).to_string()
}

fn resolved(value: std::ffi::OsString) -> String {
    comparable(&fs::canonicalize(&value).unwrap_or_else(|_| PathBuf::from(value)))
}

/// True if `folder` is `root` or lies below it. `root` must be comparable text.
fn below(folder: &str, root: &str) -> bool {
    !root.is_empty() && folder.starts_with(root) && folder[root.len()..].starts_with(['\\', '/'])
}

/// The user's own places. Only the folder itself is refused: its contents (AppData, caches) are fair game.
/// The libraries (Documents, Pictures …) are refused with everything below them.
fn is_protected(folder: &Path) -> bool {
    let here = comparable(folder);
    let mut exact: Vec<String> = Vec::new();
    let mut whole: Vec<String> = Vec::new();
    for var in ["USERPROFILE", "HOME", "ProgramData"] {
        if let Some(value) = std::env::var_os(var) {
            exact.push(resolved(value));
        }
    }
    if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
        let home = PathBuf::from(home);
        for lib in ["Documents", "Pictures", "Music", "Videos", "Desktop", "Downloads"] {
            whole.push(resolved(home.join(lib).into_os_string()));
        }
    }
    for var in ["WINDIR", "SystemRoot", "ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"] {
        if let Some(value) = std::env::var_os(var) {
            whole.push(resolved(value));
        }
    }
    for fixed in ["/usr", "/etc", "/bin", "/sbin", "/lib", "/lib64", "/boot", "/sys", "/proc", "/dev"] {
        whole.push(comparable(Path::new(fixed)));
    }
    // The homes of all users are not refused as a whole: caches below a user's home are the point.
    for fixed in ["/home", "/root"] {
        exact.push(comparable(Path::new(fixed)));
    }
    exact.contains(&here) || whole.iter().any(|root| *root == here || below(&here, root))
}

/// How a file leaves the disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    Bin,
    ForGood,
}

/// Why something was left alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    ReadOnly,
    Locked,
    Denied,
    /// A link: it is never followed and never removed here.
    Link,
    Failed,
    Stopped,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skip {
    pub path: PathBuf,
    pub why: Why,
}

/// Result of `remove`.
#[derive(Debug, Default)]
pub struct Gone {
    pub files: u64,
    pub folders: u64,
    pub bytes: u64,
    pub skipped: Vec<Skip>,
}

/// Removes the files below `place` that `which` accepts, then the folders that became empty.
/// The folder `place` itself stays. Read-only and locked files are reported, not forced.
/// Several threads work on different folders. Each folder is held open while it is worked on, and every
/// change goes through that handle, never through a full path again.
pub fn remove(place: &Place, which: &(dyn Fn(&Entry) -> bool + Sync), way: Way, stop: &AtomicBool) -> Gone {
    let mut total = Gone::default();
    let Ok(root) = sys::reopen(&place.handle) else {
        total.skipped.push(Skip { path: place.real.clone(), why: Why::Denied });
        return total;
    };
    let root = Arc::new(Node {
        handle: root,
        path: place.real.clone(),
        name: OsString::new(),
        parent: None,
        todo: AtomicUsize::new(1),
    });
    let parts = spread(
        vec![root],
        stop,
        threads(),
        &Gone::default,
        &|node: Arc<Node>, gone: &mut Gone, found: &mut Vec<Arc<Node>>| sweep(node, which, way, stop, gone, found),
    );
    for part in parts {
        total.files += part.files;
        total.folders += part.folders;
        total.bytes += part.bytes;
        total.skipped.extend(part.skipped);
    }
    total
}

/// A folder during removal. It is deleted when `todo` falls to zero: its listing is done and every subfolder
/// below it is gone. The parent is kept alive by this node, so its handle is open until then.
struct Node {
    handle: sys::Handle,
    path: PathBuf,
    name: OsString,
    parent: Option<Arc<Node>>,
    /// One for the listing of this folder, one for each subfolder not yet deleted.
    todo: AtomicUsize,
}

/// Empties one folder: removes the files that `which` takes, hands the subfolders on, and lets go of the folder.
fn sweep(
    node: Arc<Node>,
    which: &(dyn Fn(&Entry) -> bool + Sync),
    way: Way,
    stop: &AtomicBool,
    gone: &mut Gone,
    found: &mut Vec<Arc<Node>>,
) {
    let mut names = Vec::new();
    if !sys::names(&node.handle, &mut |name: &OsStr| names.push(name.to_os_string())) {
        gone.skipped.push(Skip { path: node.path.clone(), why: Why::Denied });
    }
    for name in &names {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let path = node.path.join(name);
        let child = match sys::open_entry(&node.handle, name) {
            Ok(child) => child,
            Err(e) => {
                gone.skipped.push(Skip { path, why: why_of(&e) });
                continue;
            }
        };
        let Ok(info) = sys::info(&child) else {
            gone.skipped.push(Skip { path, why: Why::Failed });
            continue;
        };
        if info.link {
            if which(&entry_of(&node.path, name, &info)) {
                gone.skipped.push(Skip { path, why: Why::Link });
            }
            continue;
        }
        if info.folder {
            match sys::listable(child) {
                Ok(handle) => {
                    node.todo.fetch_add(1, Ordering::AcqRel);
                    found.push(Arc::new(Node {
                        handle,
                        path,
                        name: name.clone(),
                        parent: Some(node.clone()),
                        todo: AtomicUsize::new(1),
                    }));
                }
                Err(e) => gone.skipped.push(Skip { path, why: why_of(&e) }),
            }
            continue;
        }
        // The file is checked again on the handle just opened, not on what the listing said.
        if !which(&entry_of(&node.path, name, &info)) {
            continue;
        }
        if info.readonly {
            gone.skipped.push(Skip { path, why: Why::ReadOnly });
            continue;
        }
        let done = match way {
            Way::ForGood => sys::delete(&node.handle, name, &child, false),
            // Known gap: the recycle bin takes a path, so this one step still goes through the full path.
            Way::Bin => trash::delete(&path).map_err(|e| io::Error::other(e.to_string())),
        };
        match done {
            Ok(()) => {
                gone.files += 1;
                gone.bytes += info.bytes;
            }
            Err(e) => gone.skipped.push(Skip { path, why: why_of(&e) }),
        }
    }
    release(node, stop, gone);
}

/// Marks one part of a folder done. The last part removes the folder, then its parent is looked at the same way.
fn release(mut node: Arc<Node>, stop: &AtomicBool, gone: &mut Gone) {
    while node.todo.fetch_sub(1, Ordering::AcqRel) == 1 {
        let Some(parent) = node.parent.clone() else { return };
        if !stop.load(Ordering::Relaxed) {
            match sys::delete(&parent.handle, &node.name, &node.handle, true) {
                Ok(()) => gone.folders += 1,
                Err(e) => gone.skipped.push(Skip { path: node.path.clone(), why: why_of(&e) }),
            }
        }
        node = parent;
    }
}

fn entry_of<'a>(folder: &'a Path, name: &'a OsStr, info: &Info) -> Entry<'a> {
    Entry {
        folder,
        name,
        is_folder: info.folder,
        is_link: info.link,
        bytes: info.bytes,
        on_disk: info.on_disk,
        modified: info.modified,
        denied: false,
        lost: false,
        inode: None,
    }
}

fn why_of(e: &io::Error) -> Why {
    // 32 is ERROR_SHARING_VIOLATION on Windows. On Unix it is EPIPE and means nothing here.
    if cfg!(windows) && e.raw_os_error() == Some(32) {
        return Why::Locked;
    }
    if e.kind() == io::ErrorKind::PermissionDenied { Why::Denied } else { Why::Failed }
}

/// A drive or mount point.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Drive {
    pub root: PathBuf,
}

/// Drives to offer. First version: the Unix root or the Windows letters that exist.
pub fn drives() -> Vec<Drive> {
    if cfg!(windows) {
        ('A'..='Z')
            .map(|c| PathBuf::from(format!("{c}:\\")))
            .filter(|p| p.exists())
            .map(|root| Drive { root })
            .collect()
    } else {
        vec![Drive { root: PathBuf::from("/") }]
    }
}

/// Used by `tree`: every folder's own totals, from one walk, then moved up into its parent.
pub(crate) fn sums_by_folder(
    folder: &Path,
    stop: &AtomicBool,
) -> (HashMap<PathBuf, Sum>, HashMap<PathBuf, Vec<PathBuf>>) {
    type Parts = (HashMap<PathBuf, Sum>, HashMap<PathBuf, Vec<PathBuf>>, Vec<PathBuf>);
    // One thread, so a child is always listed after its parent.
    let (mut own, kids, order) = crawl(
        folder,
        stop,
        1,
        &|| -> Parts { (HashMap::new(), HashMap::new(), vec![folder.to_path_buf()]) },
        &|(own, kids, order): &mut Parts, e: &Entry| {
            if !own.contains_key(e.folder) {
                own.insert(e.folder.to_path_buf(), Sum::default());
            }
            let sum = own.get_mut(e.folder).expect("inserted above");
            if e.lost {
                sum.denied += 1;
                return Go::Over;
            }
            if e.is_link {
                return Go::Over;
            }
            sum.newest = sum.newest.max(e.modified);
            if e.denied {
                sum.denied += 1;
            }
            if e.is_folder {
                sum.folders += 1;
                let path = e.folder.join(e.name);
                kids.entry(e.folder.to_path_buf()).or_default().push(path.clone());
                order.push(path);
                return Go::Into;
            }
            sum.files += 1;
            sum.bytes += e.bytes;
            sum.on_disk += e.on_disk;
            Go::Over
        },
    )
    .pop()
    .unwrap_or_default();
    // A child is always listed after its parent, so going backwards moves every total up once it is complete.
    for dir in order.iter().rev().filter(|dir| dir.as_path() != folder) {
        let Some(total) = own.get(dir).copied() else { continue };
        if let Some(parent) = dir.parent() {
            if !own.contains_key(parent) {
                own.insert(parent.to_path_buf(), Sum::default());
            }
            if let Some(sum) = own.get_mut(parent) {
                sum.add(&total);
            }
        }
    }
    (own, kids)
}

#[cfg(test)]
mod tests;
