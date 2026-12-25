//! Folders: measure, walk and remove them. Links are never followed.
//! First version: single-threaded and std-only. Threads and the raw
//! Windows/Linux paths come in the next step, the signatures stay.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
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

/// Counts everything below `folder`. Hard links count once (Unix only here).
pub fn measure(folder: &Path, stop: &AtomicBool) -> Sum {
    let mut sum = Sum::default();
    let mut seen = HashSet::new();
    walk_each(folder, stop, &mut |entry: &Entry| {
        if entry.is_folder {
            sum.folders += 1;
        } else {
            sum.files += 1;
            if entry.hard_link_seen(&mut seen) {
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
    sum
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
    pub(crate) inode: Option<(u64, u64, u64)>,
    pub(crate) denied: bool,
}

impl Entry<'_> {
    /// True the first time a hard-linked file is seen; later names of it are not counted again.
    fn hard_link_seen(&self, seen: &mut HashSet<(u64, u64)>) -> bool {
        match self.inode {
            Some((dev, ino, links)) if links > 1 => seen.insert((dev, ino)),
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

/// Visits every entry below `folder`, depth first, without recursion on the call stack.
/// Links are reported but never entered.
pub fn walk(folder: &Path, each: &(dyn Fn(&Entry) -> Go + Sync)) {
    walk_each(folder, &AtomicBool::new(false), &mut |e| each(e));
}

fn walk_each(folder: &Path, stop: &AtomicBool, each: &mut dyn FnMut(&Entry) -> Go) {
    let mut stack = vec![folder.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        let Ok(read) = fs::read_dir(&dir) else {
            continue;
        };
        for item in read {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            let Ok(item) = item else { continue };
            let name = item.file_name();
            let (is_folder, is_link, bytes, on_disk, modified, inode, denied) = describe(&item);
            let entry =
                Entry { folder: &dir, name: &name, is_folder, is_link, bytes, on_disk, modified, inode, denied };
            match each(&entry) {
                Go::Stop => {
                    stop.store(true, Ordering::Relaxed);
                    return;
                }
                Go::Into if is_folder && !is_link => stack.push(dir.join(&name)),
                _ => {}
            }
        }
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
    pub fn open(folder: &Path) -> io::Result<Place> {
        let meta = fs::symlink_metadata(folder)?;
        if meta.file_type().is_symlink() || !meta.is_dir() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a plain folder"));
        }
        if folder.parent().is_none_or(|p| p.as_os_str().is_empty()) || is_protected(folder) {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "protected folder"));
        }
        Ok(Place { path: folder.to_path_buf() })
    }
}

fn is_protected(folder: &Path) -> bool {
    let mut refused: Vec<PathBuf> = Vec::new();
    for var in ["USERPROFILE", "HOME", "WINDIR", "SystemRoot", "ProgramFiles", "ProgramData"] {
        if let Some(value) = std::env::var_os(var) {
            refused.push(PathBuf::from(value));
        }
    }
    if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
        for lib in ["Documents", "Pictures", "Music", "Videos", "Desktop", "Downloads"] {
            refused.push(PathBuf::from(&home).join(lib));
        }
    }
    for fixed in ["/usr", "/etc", "/bin", "/sbin", "/lib", "/boot", "/sys", "/proc", "/dev", "/home", "/root"] {
        refused.push(PathBuf::from(fixed));
    }
    refused.iter().any(|r| r == folder)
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
pub fn remove(place: &Place, which: &(dyn Fn(&Entry) -> bool + Sync), way: Way, stop: &AtomicBool) -> Gone {
    let mut gone = Gone::default();
    let mut order: Vec<PathBuf> = Vec::new();
    let mut matches: Vec<(PathBuf, u64)> = Vec::new();
    walk_each(&place.path, stop, &mut |entry: &Entry| {
        if entry.is_folder && !entry.is_link {
            order.push(entry.folder.join(entry.name));
        } else if !entry.is_folder && which(entry) {
            matches.push((entry.folder.join(entry.name), entry.bytes));
        }
        Go::Into
    });
    for (path, bytes) in matches {
        if stop.load(Ordering::Relaxed) {
            gone.skipped.push(Skip { path, why: Why::Stopped });
            continue;
        }
        if fs::symlink_metadata(&path).is_ok_and(|m| m.permissions().readonly()) {
            gone.skipped.push(Skip { path, why: Why::ReadOnly });
            continue;
        }
        match delete_file(&path, way) {
            Ok(()) => {
                gone.files += 1;
                gone.bytes += bytes;
            }
            Err(e) => gone.skipped.push(Skip { path, why: why_of(&e) }),
        }
    }
    // Deepest folders first, so a parent is empty when its turn comes.
    for dir in order.into_iter().rev() {
        if dir != place.path && fs::remove_dir(&dir).is_ok() {
            gone.folders += 1;
        }
    }
    gone
}

fn delete_file(path: &Path, way: Way) -> io::Result<()> {
    match way {
        Way::Bin => trash::delete(path).map_err(|e| io::Error::other(e.to_string())),
        // Plain std call for now. Handle-based, link-safe removal comes with the next step.
        Way::ForGood => fs::remove_file(path),
    }
}

fn why_of(e: &io::Error) -> Why {
    match (e.kind(), e.raw_os_error()) {
        (_, Some(32)) => Why::Locked,
        (io::ErrorKind::PermissionDenied, _) => Why::Denied,
        _ => Why::Failed,
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("files-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("sub/empty")).unwrap();
        fs::write(dir.join("a.log"), b"12345").unwrap();
        fs::write(dir.join("sub/b.log"), b"123").unwrap();
        fs::write(dir.join("sub/keep.txt"), b"1").unwrap();
        dir
    }

    #[test]
    fn measure_counts_files_and_folders() {
        let dir = scratch("measure");
        let sum = measure(&dir, &AtomicBool::new(false));
        assert_eq!((sum.files, sum.folders, sum.bytes), (3, 2, 9));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn remove_takes_matches_and_empty_folders_but_keeps_place() {
        let dir = scratch("remove");
        let place = Place::open(&dir).unwrap();
        let gone = remove(
            &place,
            &|e: &Entry| e.name.to_string_lossy().ends_with(".log"),
            Way::ForGood,
            &AtomicBool::new(false),
        );
        assert_eq!((gone.files, gone.bytes), (2, 8));
        assert!(!dir.join("sub/empty").exists());
        assert!(dir.exists());
        assert!(dir.join("sub/keep.txt").exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
