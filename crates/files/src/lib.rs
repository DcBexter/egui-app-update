//! Folders: measure, walk and remove them. Links are never followed.
//! `measure` and `walk` read several folders at once; `remove` runs on one thread, in walk order.
//! Still std-only: the raw Windows/Linux calls (NTFS table, getdents64, openat2) come in the next step.

use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::UNIX_EPOCH;

pub mod tree;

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

/// How many threads read folders at once. Reading one folder is a few system calls, so more threads
/// than cores only wait on each other.
fn threads() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get().min(8))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Folders still to read, and how many threads are reading one now.
struct Queue {
    dirs: Vec<PathBuf>,
    busy: usize,
}

struct Shared {
    queue: Mutex<Queue>,
    ready: Condvar,
}

impl Shared {
    /// Next folder to read, or None when nothing is left or the walk was stopped.
    fn take(&self, stop: &AtomicBool) -> Option<PathBuf> {
        let mut queue = lock(&self.queue);
        loop {
            if stop.load(Ordering::Relaxed) {
                return None;
            }
            if let Some(dir) = queue.dirs.pop() {
                queue.busy += 1;
                return Some(dir);
            }
            if queue.busy == 0 {
                self.ready.notify_all();
                return None;
            }
            queue = self.ready.wait(queue).unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Hands back a folder that was read, with the folders found in it.
    fn finish(&self, found: &mut Vec<PathBuf>) {
        let mut queue = lock(&self.queue);
        queue.busy -= 1;
        queue.dirs.append(found);
        drop(queue);
        self.ready.notify_all();
    }
}

/// Lists every folder below `folder` and calls `each` for every child, with the state of the thread
/// that sees it. With one thread everything runs on the calling thread, depth first.
/// Returns one state per thread.
fn crawl<S: Send>(
    folder: &Path,
    stop: &AtomicBool,
    threads: usize,
    init: &(dyn Fn() -> S + Sync),
    each: &(dyn Fn(&mut S, &Entry) -> Go + Sync),
) -> Vec<S> {
    if threads <= 1 {
        let mut state = init();
        let mut stack = vec![folder.to_path_buf()];
        while let Some(dir) = stack.pop() {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            list(&dir, stop, &mut state, each, &mut stack);
        }
        return vec![state];
    }
    let shared =
        Shared { queue: Mutex::new(Queue { dirs: vec![folder.to_path_buf()], busy: 0 }), ready: Condvar::new() };
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                scope.spawn(|| {
                    let mut state = init();
                    let mut found = Vec::new();
                    while let Some(dir) = shared.take(stop) {
                        list(&dir, stop, &mut state, each, &mut found);
                        shared.finish(&mut found);
                    }
                    state
                })
            })
            .collect();
        workers.into_iter().map(|w| w.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))).collect()
    })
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
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
    let (on_disk, inode) = allocation(&meta);
    (kind.is_dir(), kind.is_symlink(), meta.len(), on_disk, modified, inode, false)
}

#[cfg(unix)]
fn allocation(meta: &fs::Metadata) -> (u64, Option<(u64, u64, u64)>) {
    use std::os::unix::fs::MetadataExt;
    (meta.blocks() * 512, Some((meta.dev(), meta.ino(), meta.nlink())))
}

#[cfg(not(unix))]
fn allocation(meta: &fs::Metadata) -> (u64, Option<(u64, u64, u64)>) {
    // Std does not expose the allocated size on Windows: round up to the 4 KiB cluster.
    (meta.len().div_ceil(4096) * 4096, None)
}

/// Where removal may happen. Opening it refuses drives, links and the folders of the system and the user.
pub struct Place {
    path: PathBuf,
}

impl Place {
    /// Opens `folder` for removal. The path is resolved once here, and removal works only below that
    /// resolved path. `..` is refused before anything is resolved.
    pub fn open(folder: &Path) -> io::Result<Place> {
        if folder.components().any(|c| matches!(c, Component::ParentDir)) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "parent references are not allowed"));
        }
        let meta = fs::symlink_metadata(folder)?;
        if meta.file_type().is_symlink() || !meta.is_dir() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a plain folder"));
        }
        let path = fs::canonicalize(folder)?;
        // A drive or the Unix root: prefix and root only.
        if path.components().count() <= 2 || is_protected(&path) {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "protected folder"));
        }
        Ok(Place { path })
    }
}

/// Folder text for comparisons: resolved, without the verbatim prefix, lower case on Windows.
fn comparable(path: &Path) -> String {
    let text = path.to_string_lossy().into_owned();
    let text = if cfg!(windows) { text.strip_prefix(r"\\?\").unwrap_or(text.as_str()).to_lowercase() } else { text };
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
/// Files are removed while the walk goes on, so no list of all matches is kept in memory.
pub fn remove(place: &Place, which: &(dyn Fn(&Entry) -> bool + Sync), way: Way, stop: &AtomicBool) -> Gone {
    // One thread: deletion order is the walk order, and the folders come after their files.
    let (mut gone, folders) = crawl(
        &place.path,
        stop,
        1,
        &|| (Gone::default(), Vec::<PathBuf>::new()),
        &|(gone, folders): &mut (Gone, Vec<PathBuf>), entry: &Entry| {
            let path = entry.folder.join(entry.name);
            if entry.lost {
                gone.skipped.push(Skip { path, why: Why::Denied });
            } else if entry.is_link {
                if which(entry) {
                    gone.skipped.push(Skip { path, why: Why::Link });
                }
            } else if entry.is_folder {
                folders.push(path);
                return Go::Into;
            } else if which(entry) {
                remove_one(&path, entry.bytes, way, gone);
            }
            Go::Over
        },
    )
    .pop()
    .unwrap_or_default();
    // Deepest folders first, so a parent is empty when its turn comes.
    for dir in folders.into_iter().rev() {
        if dir != place.path && fs::remove_dir(&dir).is_ok() {
            gone.folders += 1;
        }
    }
    gone
}

fn remove_one(path: &Path, bytes: u64, way: Way, gone: &mut Gone) {
    if fs::symlink_metadata(path).is_ok_and(|m| m.permissions().readonly()) {
        gone.skipped.push(Skip { path: path.to_path_buf(), why: Why::ReadOnly });
        return;
    }
    match delete_file(path, way) {
        Ok(()) => {
            gone.files += 1;
            gone.bytes += bytes;
        }
        Err(e) => gone.skipped.push(Skip { path: path.to_path_buf(), why: why_of(&e) }),
    }
}

fn delete_file(path: &Path, way: Way) -> io::Result<()> {
    match way {
        Way::Bin => trash::delete(path).map_err(|e| io::Error::other(e.to_string())),
        // Plain std call for now. Handle-based, link-safe removal comes with the next step.
        Way::ForGood => fs::remove_file(path),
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
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("files-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("sub/empty")).unwrap();
        fs::write(dir.join("a.log"), b"12345").unwrap();
        fs::write(dir.join("sub/b.log"), b"123").unwrap();
        fs::write(dir.join("sub/keep.txt"), b"1").unwrap();
        dir
    }

    fn no_stop() -> AtomicBool {
        AtomicBool::new(false)
    }

    #[test]
    fn measure_counts_files_and_folders() {
        let dir = scratch("measure");
        let sum = measure(&dir, &no_stop());
        assert_eq!((sum.files, sum.folders, sum.bytes), (3, 2, 9));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn remove_takes_matches_and_empty_folders_but_keeps_place() {
        let dir = scratch("remove");
        let place = Place::open(&dir).unwrap();
        let gone = remove(&place, &|e: &Entry| e.name.to_string_lossy().ends_with(".log"), Way::ForGood, &no_stop());
        assert_eq!((gone.files, gone.bytes), (2, 8));
        assert!(!dir.join("sub/empty").exists());
        assert!(dir.exists());
        assert!(dir.join("sub/keep.txt").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    /// Regression for finding P1: `..` must not let removal leave the folder that was opened.
    #[test]
    fn parent_references_are_refused() {
        let dir = scratch("dotdot");
        let victim = dir.join("sub/keep.txt");
        let through = dir.join("sub/empty/..");
        assert!(Place::open(&through).is_err());
        assert!(victim.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    /// Regression for finding P2: system and user folders are refused, also in other spelling and below.
    #[cfg(windows)]
    #[test]
    fn protected_folders_refused_in_any_spelling() {
        let profile = std::env::var("USERPROFILE").unwrap();
        let upper = PathBuf::from(profile.to_uppercase());
        assert_eq!(Place::open(&upper).err().map(|e| e.kind()), Some(io::ErrorKind::PermissionDenied));
        let system = PathBuf::from(std::env::var("WINDIR").unwrap()).join("System32");
        assert_eq!(Place::open(&system).err().map(|e| e.kind()), Some(io::ErrorKind::PermissionDenied));
        let temp = PathBuf::from(std::env::var("WINDIR").unwrap()).join("Temp");
        assert_eq!(Place::open(&temp).err().map(|e| e.kind()), Some(io::ErrorKind::PermissionDenied));
    }

    #[cfg(unix)]
    #[test]
    fn protected_folders_refused_below_system_trees() {
        for path in ["/usr/lib", "/etc", "/", "/home"] {
            assert!(Place::open(Path::new(path)).is_err(), "{path} must be refused");
        }
    }

    /// Regression for finding P5: an unreadable folder is reported as denied, not silently skipped.
    #[cfg(unix)]
    #[test]
    fn unreadable_folder_is_reported() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("denied");
        let locked = dir.join("sub/empty");
        fs::write(locked.join("hidden.log"), b"12345").unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        let sum = measure(&dir, &no_stop());
        let place = Place::open(&dir).unwrap();
        let gone = remove(&place, &|_: &Entry| true, Way::ForGood, &no_stop());
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        if sum.denied == 0 {
            // Running as root reads everything: nothing to report here.
        } else {
            assert!(gone.skipped.iter().any(|s| s.path.ends_with("empty") && s.why == Why::Denied));
        }
        let _ = fs::remove_dir_all(&dir);
    }

    /// Links are never counted and never followed: the target outside the place survives.
    #[test]
    fn links_are_not_followed() {
        let dir = scratch("links");
        let outside = std::env::temp_dir().join(format!("files-test-outside-{}", std::process::id()));
        let _ = fs::remove_dir_all(&outside);
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("victim.txt"), b"keep me").unwrap();
        // Built with join, not "sub/link": mklink reads a "/" in the name as a switch.
        let link = dir.join("sub").join("link");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        #[cfg(windows)]
        assert!(
            std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(&link)
                .arg(&outside)
                .status()
                .unwrap()
                .success()
        );
        let sum = measure(&dir, &no_stop());
        assert_eq!(sum.files, 3, "the link itself is not counted");
        let place = Place::open(&dir).unwrap();
        let gone = remove(&place, &|_: &Entry| true, Way::ForGood, &no_stop());
        assert!(outside.join("victim.txt").exists(), "the target outside the place must survive");
        assert!(gone.skipped.iter().any(|s| s.why == Why::Link));
        // Remove the junction itself, if it is still there, so the scratch folder can go.
        let _ = fs::remove_dir(&link);
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&outside);
    }

    /// Several threads must count exactly what one thread counts.
    #[test]
    fn parallel_crawl_counts_like_one_thread() {
        let dir = scratch("parallel");
        for i in 0..20 {
            let sub = dir.join(format!("many{i}"));
            fs::create_dir_all(sub.join("inner")).unwrap();
            for j in 0..10 {
                fs::write(sub.join(format!("f{j}.bin")), vec![0u8; 10]).unwrap();
                fs::write(sub.join("inner").join(format!("g{j}.bin")), vec![0u8; 3]).unwrap();
            }
        }
        let count = |threads: usize| {
            let parts = crawl(&dir, &no_stop(), threads, &|| 0u64, &|n: &mut u64, e: &Entry| {
                if !e.is_folder {
                    *n += e.bytes;
                }
                Go::Into
            });
            parts.iter().sum::<u64>()
        };
        assert_eq!(count(1), count(4));
        // The 9 bytes of the shared scratch folder come on top.
        assert_eq!(count(4), 9 + 20 * (10 * 10 + 10 * 3));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn stopped_walk_counts_nothing() {
        let dir = scratch("stopped");
        assert_eq!(measure(&dir, &AtomicBool::new(true)), Sum::default());
        let _ = fs::remove_dir_all(&dir);
    }

    /// Regression for finding P7: 500 levels must not overflow, and the tree agrees with `measure`.
    #[test]
    fn deep_tree_and_totals_agree() {
        let dir = scratch("deep");
        let mut deep = dir.clone();
        for _ in 0..500 {
            deep.push("d");
        }
        fs::create_dir_all(&deep).unwrap();
        fs::write(deep.join("bottom.bin"), vec![0u8; 100]).unwrap();
        let node = tree::build(&dir, 500, &no_stop());
        assert_eq!(node.sum, measure(&dir, &no_stop()));
        assert_eq!(node.sum.bytes, 9 + 100);
        let _ = fs::remove_dir_all(&dir);
    }
}
