//! Folders: measure, walk and remove them. Links are never followed, and files kept in a cloud are never fetched.
//!
//! Every folder and file is reached from the open handle of its parent (`sys_windows`, `sys_linux`), so a link
//! swapped in on the way cannot send a call somewhere else, and the length of a path does not matter.

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

use pool::{POOL, lock, spread, threads};

#[cfg_attr(windows, path = "bin_windows.rs")]
#[cfg_attr(target_os = "linux", path = "bin_linux.rs")]
mod bin;
mod drives;
mod pool;
mod remove;
#[cfg_attr(windows, path = "sys_windows.rs")]
#[cfg_attr(target_os = "linux", path = "sys_linux.rs")]
mod sys;
pub mod tree;

pub use drives::{Drive, Kind, drives};
pub use pool::map;
pub use remove::{Gone, Place, Skip, Stays, Way, Why, remove};

/// Totals of a folder.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Sum {
    pub files: u64,
    pub folders: u64,
    /// How long the files are.
    pub bytes: u64,
    /// What they take up on the drive: less than `bytes` for compressed files and for those in a cloud, otherwise a
    /// little more.
    pub on_disk: u64,
    /// When something was last worked on (`Entry::modified`), in seconds since 1970. Zero when nothing says so.
    pub newest: i64,
    /// Entries that could not be read. The folder itself counts too, also when it does not exist.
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

    /// Links are not counted: their target is counted where it lives. Sockets and the like hold nothing.
    fn count(&mut self, entry: &Entry, seen: &HardLinks) {
        if entry.denied {
            self.denied += 1;
        }
        if entry.is_link || entry.special() || entry.lost {
            return;
        }
        if entry.is_folder {
            self.folders += 1;
        } else {
            self.files += 1;
            if seen.first(entry) {
                self.bytes += entry.bytes;
                self.on_disk += entry.on_disk;
            }
        }
        self.newest = self.newest.max(entry.modified);
    }
}

/// Counts everything below `folder`. A file with several names (hard links) counts its bytes once.
/// Set `stop` to end early, with what was counted until then.
pub fn measure(folder: &Path, stop: &AtomicBool) -> Sum {
    let seen = HardLinks::default();
    let parts = crawl(folder, stop, threads(), &Sum::default, &|sum: &mut Sum, entry: &Entry| {
        sum.count(entry, &seen);
        Go::Into
    });
    let mut total = Sum::default();
    parts.iter().for_each(|part| total.add(part));
    total
}

/// One child of a folder, as `walk` and `remove` report it.
pub struct Entry<'a> {
    pub folder: &'a Path,
    pub name: &'a OsStr,
    pub is_folder: bool,
    /// It stands for another place: a symbolic link, a junction, or a folder another drive is mounted on.
    pub is_link: bool,
    /// A cloud or another storage program keeps it (OneDrive and the like). Reading it may download it, and
    /// removing it removes it from the cloud and from every other device. `remove` leaves it alone.
    pub is_cloud: bool,
    /// How long the file is, and what it takes up on the drive.
    pub bytes: u64,
    pub on_disk: u64,
    /// When the content was last written, in seconds since 1970: for "when was this worked on". Unpacked and copied
    /// files bring the time of their original along, so whether something is new is what `touched` says.
    pub modified: i64,
    /// The attributes of this entry could not be read, or it could not be listed.
    pub denied: bool,
    /// Nothing about this entry is known, or it was reported before and could not be opened.
    pub(crate) lost: bool,
    pub(crate) last: bool,
    pub(crate) info: Info,
    /// Numbers of this folder and of the one it is in, for `tree`. A folder's number is larger than its parent's.
    pub(crate) id: u32,
    pub(crate) within: u32,
}

impl<'a> Entry<'a> {
    pub(crate) fn new(folder: &'a Path, name: &'a OsStr, info: &Info) -> Entry<'a> {
        Entry {
            folder,
            name,
            is_folder: info.folder,
            is_link: info.link,
            is_cloud: info.cloud,
            bytes: info.bytes,
            on_disk: info.on_disk,
            modified: info.modified,
            denied: false,
            lost: false,
            last: false,
            info: *info,
            id: 0,
            within: 0,
        }
    }

    /// The latest time known of this entry, in seconds since 1970: written, created, moved or given other rights. For
    /// rules like "older than a day". When no time is known this is `i64::MAX`, so the entry counts as new.
    pub fn touched(&self) -> i64 {
        self.info.touched
    }

    /// The file is protected against writing. `remove` takes it all the same when it is accepted.
    pub fn readonly(&self) -> bool {
        self.info.readonly
    }

    /// Neither file, folder nor link: a socket, a pipe, a device, or a kind only another program knows. It is not
    /// counted, not entered, and never removed.
    pub fn special(&self) -> bool {
        self.info.special
    }

    /// The system keeps it out of sight: hidden or its own on Windows, a name that starts with a dot on Linux.
    pub fn hidden(&self) -> bool {
        self.info.hidden || (cfg!(not(windows)) && self.name.as_encoded_bytes().starts_with(b"."))
    }

    /// The number of this folder, as `within` of everything in it names it. Each is larger than that of the folder it
    /// is in, and none is left out. Zero for everything `walk_with` does not go into by itself.
    pub fn number(&self) -> u32 {
        self.id
    }

    /// The number of the folder this entry is in, zero for the one `walk_with` started from.
    pub fn within(&self) -> u32 {
        self.within
    }

    /// This is not an entry of its own: the folder `within` stands for could not be opened, or not read to its end.
    pub fn unread(&self) -> bool {
        self.lost
    }

    /// What all names of one file have in common (hard links) and other files on its drive do not. `None` when the file
    /// has only this name, or where files have no numbers. On Windows a listing does not say how many names a file has,
    /// so there it is known of nearly every file.
    pub fn file(&self) -> Option<u64> {
        // On NTFS and Linux the first part is the same for the whole drive, so these stay as different as they were.
        // Only the 128 bits of ReFS, and shares, are folded: two of a million files are taken for one once in 37
        // million times.
        let (volume, number) = self.info.file?;
        let high = (number >> 64) as u64;
        Some(number as u64 ^ high.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ volume.wrapping_mul(0xD6E8_FEB8_6659_FD93))
    }

    /// `remove` does not ask about this entry again: when it is accepted now, it goes next. About files and links it
    /// asks twice, the first time while it lists the folder.
    pub fn last(&self) -> bool {
        self.last
    }

    fn lost(folder: &'a Path, name: &'a OsStr, within: u32) -> Entry<'a> {
        Entry { denied: true, lost: true, within, ..Entry::new(folder, name, &Info::default()) }
    }
}

/// Remembers files with several names (hard links), so that their bytes count once. For sums over `walk`, as
/// `measure` does it. May be asked from several threads. FAT and exFAT have no hard links.
pub struct HardLinks {
    /// Split, because on Windows every file has to be asked about: a listing does not say how many names it has.
    seen: [Mutex<HashSet<FileId>>; 64],
}

impl Default for HardLinks {
    fn default() -> Self {
        HardLinks { seen: std::array::from_fn(|_| Mutex::default()) }
    }
}

impl HardLinks {
    /// True unless another name of the same file was asked about before.
    pub fn first(&self, entry: &Entry) -> bool {
        entry.info.file.is_none_or(|file| lock(&self.seen[file.1 as usize % self.seen.len()]).insert(file))
    }
}

/// What `walk` does after a child: go into it, skip it, or stop everything.
pub enum Go {
    Into,
    Over,
    Stop,
}

/// Visits every entry below `folder`, from several threads, in no fixed order. Links are reported but never entered,
/// nor are folders whose content is only in a cloud. An unreadable folder is reported a second time, as `denied`.
pub fn walk(folder: &Path, each: &(dyn Fn(&Entry) -> Go + Sync)) {
    crawl(folder, &AtomicBool::new(false), threads(), &|| (), &|_: &mut (), entry: &Entry| each(entry));
}

/// Like `walk`, for whoever builds something of their own from the entries: every thread keeps a state, begun by `init`,
/// and all of them are returned. A thread reports one folder to its end before the next. `threads` at once, zero for
/// one per core. `stop` ends it early.
///
/// On Windows this also goes into folders that are locked for administrators, as programs for backups do, while the
/// program has switched on the right for that. Nothing else here does, `remove` least of all.
pub fn walk_with<S: Send>(
    folder: &Path,
    stop: &AtomicBool,
    threads: usize,
    init: &(dyn Fn() -> S + Sync),
    each: &(dyn Fn(&mut S, &Entry) -> Go + Sync),
) -> Vec<S> {
    let threads = if threads == 0 { pool::threads() } else { threads };
    crawl_by(sys::open_to_look, folder, stop, threads, init, each)
}

/// Volume and number: what the names of one file have in common.
pub(crate) type FileId = (u64, u128);

/// What the system says about one file or folder.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Info {
    pub folder: bool,
    pub link: bool,
    /// Another drive is mounted here. On Windows a listing does not say so: there it is only a link.
    pub mounted: bool,
    /// See `Entry::special`.
    pub special: bool,
    pub cloud: bool,
    /// The content is not on this computer: listing or reading it would fetch it.
    pub remote: bool,
    pub readonly: bool,
    /// See `Entry::hidden`. On Linux only the name says so.
    pub hidden: bool,
    pub bytes: u64,
    pub on_disk: u64,
    pub modified: i64,
    /// See `Entry::touched`.
    pub touched: i64,
    /// Only in a listing, of a file that has, or on Windows may have, more than one name.
    pub file: Option<FileId>,
    /// How many names the file has. Zero when nobody said.
    pub names: u64,
}

impl Default for Info {
    /// Nothing is known. So the time is unknown too, which must not look old.
    fn default() -> Info {
        Info {
            folder: false,
            link: false,
            mounted: false,
            special: false,
            cloud: false,
            remote: false,
            readonly: false,
            hidden: false,
            bytes: 0,
            on_disk: 0,
            modified: 0,
            touched: i64::MAX,
            file: None,
            names: 0,
        }
    }
}

impl Info {
    /// A folder whose content is part of this one.
    fn enters(&self) -> bool {
        self.folder && !self.link && !self.special
    }
}

/// The latest of these times, in seconds since 1970. File systems give zero for a time they do not know. When they know
/// none, that is not "long ago" but as new as can be.
fn latest(times: impl IntoIterator<Item = i64>) -> i64 {
    times.into_iter().filter(|&time| time > 0).max().unwrap_or(i64::MAX)
}

/// A folder waiting to be read. The root comes open, all others are opened from their parent.
struct Dir {
    path: PathBuf,
    name: OsString,
    from: From,
    id: u32,
}

enum From {
    Open(sys::Handle),
    Parent(Arc<sys::Handle>),
}

/// Lists every folder below `folder` and calls `each` for every child, with the state of the thread that sees it.
/// Returns one state per thread. Folder numbers start with 0 for `folder` itself.
pub(crate) fn crawl<S: Send>(
    folder: &Path,
    stop: &AtomicBool,
    threads: usize,
    init: &(dyn Fn() -> S + Sync),
    each: &(dyn Fn(&mut S, &Entry) -> Go + Sync),
) -> Vec<S> {
    let open: Open = |parent, name| name.map_or_else(|| sys::reopen(parent), |name| sys::open_folder(parent, name));
    crawl_by(open, folder, stop, threads, init, each)
}

/// Opens a subfolder for listing, or without a name the folder itself.
type Open = fn(&sys::Handle, Option<&OsStr>) -> io::Result<sys::Handle>;

/// What all threads of one `crawl` share.
struct Crawl<'a> {
    open: Open,
    volume: sys::Volume,
    ids: AtomicU32,
    stop: &'a AtomicBool,
}

fn crawl_by<S: Send>(
    open: Open,
    folder: &Path,
    stop: &AtomicBool,
    threads: usize,
    init: &(dyn Fn() -> S + Sync),
    each: &(dyn Fn(&mut S, &Entry) -> Go + Sync),
) -> Vec<S> {
    if stop.load(Relaxed) {
        return Vec::new();
    }
    let root = match open_plain(folder).and_then(|root| open(&root, None)) {
        Ok(root) => root,
        Err(_) => {
            let mut state = init();
            let parent = folder.parent().unwrap_or(folder);
            each(&mut state, &Entry::lost(parent, folder.file_name().unwrap_or_default(), 0));
            return vec![state];
        }
    };
    let _many = sys::many_handles();
    let job = Crawl { open, volume: sys::Volume::of(&root), ids: AtomicU32::new(1), stop };
    let root = Dir { path: folder.to_path_buf(), name: OsString::new(), from: From::Open(root), id: 0 };
    spread(&POOL, vec![root], stop, threads, init, &|dir: Dir, state: &mut S, found: &mut Vec<Dir>| {
        read(&job, dir, state, each, found)
    })
}

/// Opens a folder by its path, to start from it. A link as the last part is refused.
pub(crate) fn open_plain(folder: &Path) -> io::Result<sys::Handle> {
    // Without a closing separator: with it, Linux would follow the link before it.
    let handle = sys::open_path(&folder.components().collect::<PathBuf>())?;
    let info = sys::info(&handle)?;
    if info.link || !info.folder {
        return Err(io::Error::new(io::ErrorKind::NotADirectory, "not a plain folder"));
    }
    Ok(handle)
}

/// Lists one folder and reports its children. The folders to go into are added to `found`.
fn read<S>(job: &Crawl, dir: Dir, state: &mut S, each: &(dyn Fn(&mut S, &Entry) -> Go + Sync), found: &mut Vec<Dir>) {
    let opened = match dir.from {
        From::Open(handle) => Ok(handle),
        From::Parent(parent) => (job.open)(&parent, Some(&dir.name)),
    };
    let mut report = |entry: &Entry| {
        let go = each(state, entry);
        if matches!(go, Go::Stop) {
            job.stop.store(true, Relaxed);
        }
        go
    };
    let handle = match opened {
        Ok(handle) => Arc::new(handle),
        Err(_) => {
            // Its parent reported this folder already. Now it is reported as lost, so it is not left out silently.
            report(&Entry::lost(dir.path.parent().unwrap_or(&dir.path), &dir.name, dir.id));
            return;
        }
    };
    let listed = sys::list(&handle, &job.volume, &mut |name, info| {
        if job.stop.load(Relaxed) {
            return false;
        }
        let Some(info) = info else {
            report(&Entry { lost: false, ..Entry::lost(&dir.path, name, dir.id) });
            return true;
        };
        let enter = info.enters();
        let id = if enter { job.ids.fetch_add(1, Relaxed) } else { 0 };
        let go = report(&Entry { id, within: dir.id, ..Entry::new(&dir.path, name, info) });
        if enter && !info.remote && matches!(go, Go::Into) {
            let (path, name) = (dir.path.join(name), name.to_os_string());
            found.push(Dir { path, name, from: From::Parent(handle.clone()), id });
        }
        true
    });
    if listed.is_err() {
        report(&Entry::lost(&dir.path, OsStr::new(""), dir.id));
    }
}

#[cfg(test)]
mod tests;
