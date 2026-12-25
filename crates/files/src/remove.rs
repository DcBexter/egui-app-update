//! Removing: where it may happen, what goes, and what was left alone.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, RwLock, RwLockReadGuard};

use crate::pool::{Start, lock, spread, threads};
use crate::{Entry, Info, open_plain, sys};

/// Where removal may happen. The folder stays open as long as the place lives, and removal works from that handle.
pub struct Place {
    handle: sys::Handle,
    real: PathBuf,
    deep: bool,
}

impl Place {
    /// Opens `folder` for removal. A link in the middle of the path is followed once, here: ask `real` where that
    /// led to. The last part must be a folder itself. Refused are `..`, drives, and the folders of the system and
    /// the user.
    pub fn open(folder: &Path) -> io::Result<Place> {
        Place::open_if(folder, &|real| !is_protected(real))
    }

    /// As `open`, but the caller decides which folders are protected. `allowed` gets the real place. `..`, links and
    /// drives are refused all the same.
    pub fn open_if(folder: &Path, allowed: &dyn Fn(&Path) -> bool) -> io::Result<Place> {
        if folder.components().any(|c| matches!(c, Component::ParentDir)) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "parent references are not allowed"));
        }
        let handle = open_plain(folder)?;
        let real = sys::real_path(&handle)?;
        if real.parent().is_none() || !allowed(&real) {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "protected folder"));
        }
        Ok(Place { handle, real, deep: true })
    }

    /// Only what lies directly in the folder: `remove` does not look into its subfolders.
    pub fn flat(self) -> Place {
        Place { deep: false, ..self }
    }

    /// Where the folder really is, as the system names the opened handle: no link anywhere in it, and on Windows
    /// without the `\\?\` prefix. It differs from the path given to `open` when a link was on the way.
    pub fn real(&self) -> &Path {
        &self.real
    }

    /// Removes the folder itself, for good and only when it is empty.
    pub fn remove_empty(self) -> io::Result<()> {
        sys::delete_place(self.handle)
    }
}

/// Folder text for comparisons: without the verbatim prefix and without case on Windows.
fn comparable(path: &Path) -> String {
    let text = path.to_string_lossy();
    if !cfg!(windows) {
        return text.trim_end_matches('/').to_string();
    }
    let text = match text.strip_prefix(r"\\?\UNC\") {
        Some(share) => format!(r"\\{share}"),
        None => text.strip_prefix(r"\\?\").unwrap_or(&text).to_string(),
    };
    text.replace('/', r"\").trim_end_matches('\\').to_lowercase()
}

/// The folders `Place::open` refuses, looked up once. Of `exact` only the folder itself is refused: what is in it
/// (AppData, caches) is the point. Of `whole` everything below is refused too.
struct Protected {
    exact: Vec<String>,
    whole: Vec<String>,
}

fn protected() -> &'static Protected {
    static KNOWN: OnceLock<Protected> = OnceLock::new();
    KNOWN.get_or_init(|| {
        let text = |path: PathBuf| comparable(&std::fs::canonicalize(&path).unwrap_or(path));
        let vars = |names: &[&str]| -> Vec<PathBuf> {
            names.iter().filter_map(std::env::var_os).filter(|v| !v.is_empty()).map(PathBuf::from).collect()
        };
        let homes = vars(&["USERPROFILE", "HOME"]);
        let libraries = ["Documents", "Pictures", "Music", "Videos", "Desktop", "Downloads"];
        let mut whole = vars(&["WINDIR", "SystemRoot", "ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"]);
        whole.extend(homes.iter().flat_map(|home| libraries.map(|library| home.join(library))));
        let mut exact = homes;
        exact.extend(vars(&["ProgramData"]));
        if cfg!(unix) {
            let system = ["/usr", "/etc", "/bin", "/sbin", "/lib", "/lib64", "/boot", "/sys", "/proc", "/dev"];
            whole.extend(system.map(PathBuf::from));
        }
        Protected { exact: exact.into_iter().map(text).collect(), whole: whole.into_iter().map(text).collect() }
    })
}

fn is_protected(folder: &Path) -> bool {
    let here = comparable(folder);
    let below = |root: &String| here.strip_prefix(root.as_str()).is_some_and(|rest| rest.starts_with(['\\', '/']));
    let known = protected();
    // Drives, and on Linux everything directly below the root.
    folder.components().count() <= 2
        || known.exact.contains(&here)
        || known.whole.iter().any(|root| *root == here || below(root))
}

/// How a file leaves the disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// Into the recycle bin. Where there is none (network drives), the file stays and is reported.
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
    /// Kept by a cloud: removing it here would remove it everywhere.
    Cloud,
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
    /// Bytes of the files that are gone. A file with several names (hard links) counts once all of them are.
    pub bytes: u64,
    pub skipped: Vec<Skip>,
}

impl Gone {
    fn skip(&mut self, folder: &Path, name: &OsStr, why: Why) {
        self.skipped.push(Skip { path: folder.join(name), why });
    }

    /// What is no longer there needs no removal, and a folder that is not empty is meant to stay.
    fn failed(&mut self, folder: &Path, name: &OsStr, error: &io::Error) {
        if !matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::DirectoryNotEmpty) {
            self.skip(folder, name, why_of(error));
        }
    }
}

/// Removes what `which` accepts below `place`: files, and folders that are empty by then. A folder is asked about
/// before its content is removed. When it is not accepted it stays, and the files in it are asked about all the same.
/// The folder `place` itself stays.
///
/// Read-only and locked files, links and cloud files are reported, not forced. Several threads work at once. Each
/// folder is held open while it is worked on, and every file is checked once more right before it goes. `Way::Bin` is
/// for files: folders are empty by then, so they simply go.
pub fn remove(place: &Place, which: &(dyn Fn(&Entry) -> bool + Sync), way: Way, stop: &AtomicBool) -> Gone {
    let mut total = Gone::default();
    let root = match sys::reopen(&place.handle) {
        Ok(root) => root,
        Err(e) => {
            total.skipped.push(Skip { path: place.real.clone(), why: why_of(&e) });
            return total;
        }
    };
    sys::allow_many_handles();
    let root = Node {
        handle: RwLock::new(Some(root)),
        path: place.real.clone(),
        name: OsString::new(),
        parent: None,
        wanted: false,
        todo: AtomicUsize::new(1),
    };
    let job = Job { which, way, stop, deep: place.deep, linked: Mutex::default() };
    // The recycle bin of Windows needs COM on each thread, in a kind the caller's thread may not have.
    let start = if way == Way::Bin { Start::Elsewhere } else { Start::Here };
    let work = |work: Work, gone: &mut Gone, found: &mut Vec<Work>| match work {
        Work::Folder(node) => job.folder(node, gone, found),
        Work::Files(node, names) => {
            job.files(&node, &names, gone);
            job.release(node, gone);
        }
    };
    for part in spread(vec![Work::Folder(Arc::new(root))], stop, threads(), start, &Gone::default, &work) {
        total.files += part.files;
        total.folders += part.folders;
        total.bytes += part.bytes;
        total.skipped.extend(part.skipped);
    }
    let linked = job.linked.into_inner().unwrap_or_else(PoisonError::into_inner);
    total.bytes += linked.values().filter(|file| file.gone >= file.names).map(|file| file.bytes).sum::<u64>();
    if stop.load(Ordering::Relaxed) {
        total.skipped.push(Skip { path: place.real.clone(), why: Why::Stopped });
    }
    total
}

/// A folder during removal. Its handle is opened when its turn comes and stays open until everything in it is done,
/// so the number of open handles follows the depth of the tree and not its width.
struct Node {
    handle: RwLock<Option<sys::Handle>>,
    path: PathBuf,
    name: OsString,
    parent: Option<Arc<Node>>,
    /// The caller wants the folder itself to go.
    wanted: bool,
    /// One for the listing of this folder, one for each part of its files and for each subfolder.
    todo: AtomicUsize,
}

impl Node {
    fn open(&self) -> RwLockReadGuard<'_, Option<sys::Handle>> {
        self.handle.read().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for Node {
    /// One after the other: dropped by themselves, the parents of a very deep folder would overflow the stack.
    fn drop(&mut self) {
        let mut next = self.parent.take();
        while let Some(mut node) = next.and_then(Arc::into_inner) {
            next = node.parent.take();
        }
    }
}

enum Work {
    Folder(Arc<Node>),
    /// Some of the files of a folder.
    Files(Arc<Node>, Vec<OsString>),
}

/// So many files of one folder go to one thread at a time.
const PART: usize = 128;

/// A file with several names, some of them removed.
struct Linked {
    names: u64,
    gone: u64,
    bytes: u64,
}

struct Job<'a> {
    which: &'a (dyn Fn(&Entry) -> bool + Sync),
    way: Way,
    stop: &'a AtomicBool,
    deep: bool,
    linked: Mutex<HashMap<(u64, u64), Linked>>,
}

impl Job<'_> {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// Opens a folder and lists it. Its files go, its subfolders are left for later in `found`.
    fn folder(&self, node: Arc<Node>, gone: &mut Gone, found: &mut Vec<Work>) {
        if let Err(why) = self.enter(&node) {
            if let Some((parent, why)) = node.parent.as_ref().zip(why) {
                gone.skip(&parent.path, &node.name, why);
            }
            return self.release(node, gone);
        }
        let mut names = Vec::new();
        let listed = match &*node.open() {
            Some(handle) => sys::list(handle, &sys::Volume::default(), &mut |name, info| {
                match info {
                    None => gone.skip(&node.path, name, Why::Denied),
                    Some(info) if info.folder && !info.link => found.extend(self.below(&node, name, info, gone)),
                    Some(info) => {
                        if (self.which)(&Entry::new(&node.path, name, info)) {
                            match keep(info) {
                                Some(why) => gone.skip(&node.path, name, why),
                                None => names.push(name.to_os_string()),
                            }
                        }
                    }
                }
                !self.stopped()
            }),
            None => Ok(()),
        };
        if let Err(e) = listed {
            gone.skipped.push(Skip { path: node.path.clone(), why: why_of(&e) });
        }
        if names.len() <= PART {
            self.files(&node, &names, gone);
        } else {
            while !names.is_empty() {
                node.todo.fetch_add(1, Ordering::Relaxed);
                let part = names.split_off(names.len().saturating_sub(PART));
                found.push(Work::Files(node.clone(), part));
            }
        }
        self.release(node, gone);
    }

    /// A subfolder that is looked into, if it is.
    fn below(&self, node: &Arc<Node>, name: &OsStr, info: &Info, gone: &mut Gone) -> Option<Work> {
        if !self.deep {
            return None;
        }
        let wanted = (self.which)(&Entry::new(&node.path, name, info));
        if wanted && info.cloud {
            gone.skip(&node.path, name, Why::Cloud);
        }
        if info.remote {
            return None;
        }
        node.todo.fetch_add(1, Ordering::Relaxed);
        Some(Work::Folder(Arc::new(Node {
            handle: RwLock::new(None),
            path: node.path.join(name),
            name: name.to_os_string(),
            parent: Some(node.clone()),
            wanted: wanted && !info.cloud,
            todo: AtomicUsize::new(1),
        })))
    }

    /// Opens the folder from its parent. The error says why it is left alone, `None` that it is gone.
    fn enter(&self, node: &Node) -> Result<(), Option<Why>> {
        let Some(parent) = &node.parent else { return Ok(()) };
        let opened = match &*parent.open() {
            Some(parent) => sys::open_folder(parent, &node.name),
            None => return Err(None),
        };
        let look = opened.and_then(|handle| Ok((sys::info(&handle)?, handle)));
        let (info, handle) = look.map_err(|e| (e.kind() != io::ErrorKind::NotFound).then(|| why_of(&e)))?;
        // Something else may have taken its place since it was listed.
        if info.link {
            return Err(Some(Why::Link));
        }
        *node.handle.write().unwrap_or_else(PoisonError::into_inner) = Some(handle);
        Ok(())
    }

    /// Removes files of one folder. Each is looked at again right before, on the handle it is removed with.
    fn files(&self, node: &Node, names: &[OsString], gone: &mut Gone) {
        let guard = node.open();
        let Some(folder) = &*guard else { return };
        for name in names {
            if self.stopped() {
                return;
            }
            let (file, info) = match sys::look(folder, name) {
                Ok(found) => found,
                Err(e) => {
                    gone.failed(&node.path, name, &e);
                    continue;
                }
            };
            if info.folder || !(self.which)(&Entry::new(&node.path, name, &info)) {
                continue;
            }
            if let Some(why) = keep(&info) {
                gone.skip(&node.path, name, why);
                continue;
            }
            let done = match self.way {
                Way::ForGood => sys::delete_file(folder, name, file),
                Way::Bin => recycle(&node.path.join(name), folder, name, file),
            };
            match done {
                Ok(()) => {
                    gone.files += 1;
                    match info.file.filter(|_| info.names > 1) {
                        Some(id) => {
                            let mut linked = lock(&self.linked);
                            let file = linked.entry(id).or_insert(Linked { names: 0, gone: 0, bytes: info.bytes });
                            file.names = file.names.max(info.names);
                            file.gone += 1;
                        }
                        None => gone.bytes += info.bytes,
                    }
                }
                Err(e) => gone.failed(&node.path, name, &e),
            }
        }
    }

    /// Marks one part of a folder done. After the last one the folder goes, if it is wanted and empty, and then its
    /// parent is looked at the same way.
    fn release(&self, mut node: Arc<Node>, gone: &mut Gone) {
        while node.todo.fetch_sub(1, Ordering::AcqRel) == 1 {
            // Closed here, not when the last thread lets go of the node: an open folder keeps its parent from going.
            let handle = node.handle.write().unwrap_or_else(PoisonError::into_inner).take();
            let Some(parent) = node.parent.clone() else { return };
            if let (Some(handle), Some(from), true) = (handle, &*parent.open(), node.wanted && !self.stopped()) {
                match sys::delete_folder(from, &node.name, handle) {
                    Ok(()) => gone.folders += 1,
                    Err(e) => gone.failed(&parent.path, &node.name, &e),
                }
            }
            node = parent;
        }
    }
}

/// Why a file stays although the caller wants it gone.
fn keep(info: &Info) -> Option<Why> {
    if info.link {
        Some(Why::Link)
    } else if info.cloud {
        Some(Why::Cloud)
    } else if info.readonly {
        Some(Why::ReadOnly)
    } else {
        None
    }
}

/// The recycle bin takes nothing but a path. So the system is asked right before where the file just checked is now:
/// when any folder on the way was moved or exchanged, that is another path, and the file stays.
fn recycle(path: &Path, folder: &sys::Handle, name: &OsStr, file: sys::File) -> io::Result<()> {
    if sys::path_of(folder, name, file)?.as_os_str() != path.as_os_str() {
        return Err(io::Error::other("moved meanwhile"));
    }
    trash::delete(path).map_err(|e| match e {
        // COPYENGINE_E_SHARING_VIOLATION_SRC, COPYENGINE_E_ACCESS_DENIED_SRC, COPYENGINE_E_REQUIRES_ELEVATION
        trash::Error::Os { code, .. } if code as u32 == 0x8027_0027 => io::ErrorKind::ResourceBusy.into(),
        trash::Error::Os { code, .. } if matches!(code as u32, 0x8027_0021 | 0x8027_0002) => {
            io::ErrorKind::PermissionDenied.into()
        }
        #[cfg(target_os = "linux")]
        trash::Error::FileSystem { source, .. } => source,
        other => io::Error::other(other.to_string()),
    })
}

fn why_of(e: &io::Error) -> Why {
    // ERROR_SHARING_VIOLATION, ERROR_LOCK_VIOLATION, ERROR_DELETE_PENDING. On Linux these numbers mean other things.
    if cfg!(windows) && matches!(e.raw_os_error(), Some(32 | 33 | 303)) {
        return Why::Locked;
    }
    match e.kind() {
        io::ErrorKind::ResourceBusy | io::ErrorKind::ExecutableFileBusy => Why::Locked,
        io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => Why::Denied,
        _ => Why::Failed,
    }
}
