//! Removing: where it may happen, what goes, and what was left alone.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock, RwLockReadGuard};

use crate::bin::{self, Bin};
use crate::pool::{Start, lock, spread, threads};
use crate::{Entry, FileId, Info, open_plain, sys};

/// Where removal may happen. The folder stays open as long as the place lives, and removal works from that handle.
pub struct Place {
    handle: sys::Handle,
    real: PathBuf,
    deep: bool,
}

impl Place {
    /// Opens `folder` for removal. A link in the middle of the path is followed once, here. `allowed` gets the real
    /// place, where that led to, and decides whether anything may go there: which folders belong to the system or
    /// hold what the user made is up to the program, nothing here knows them.
    ///
    /// Refused whatever `allowed` says are `..`, a link as the last part, and the root of a drive, also of one that is
    /// mounted in a folder.
    pub fn open_if(folder: &Path, allowed: &dyn Fn(&Path) -> bool) -> io::Result<Place> {
        if folder.components().any(|c| matches!(c, Component::ParentDir)) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "parent references are not allowed"));
        }
        let handle = open_plain(folder)?;
        let real = sys::real_path(&handle)?;
        if real.parent().is_none() || sys::is_root(&handle)? || !allowed(&real) {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "protected folder"));
        }
        Ok(Place { handle, real, deep: true })
    }

    /// Only what lies directly in the folder: `remove` does not look into its subfolders.
    pub fn flat(self) -> Place {
        Place { deep: false, ..self }
    }

    /// Where the folder really is, as the system names the opened handle: no link anywhere in it, and on Windows
    /// without the `\\?\` prefix. It differs from the path given to `open_if` when a link was on the way.
    pub fn real(&self) -> &Path {
        &self.real
    }

    /// Removes the folder itself, for good and only when it is empty.
    pub fn remove_empty(self) -> io::Result<()> {
        sys::delete_place(self.handle)
    }
}

/// How a file leaves the disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// Into the recycle bin. Where there is none (network drives), the file stays and is reported. So does one whose
    /// path has more than 259 characters on Windows: its bin does not take longer ones.
    Bin,
    ForGood,
}

/// Why something was left alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// The drive is protected against writing. A file that only says so of itself goes.
    ReadOnly,
    Locked,
    Denied,
    /// Another drive is mounted here, or a link took the place of a folder meanwhile. Other links go when they are
    /// accepted, and only they, never what they lead to.
    Link,
    /// Kept by a cloud: removing it here would remove it everywhere.
    Cloud,
    /// See `Entry::special`.
    Special,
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
    /// Links, whatever they led to.
    pub links: u64,
    /// How long the files were, and what they took up on the drive. A file with several names (hard links) counts once
    /// all of them are gone. What went into the recycle bin counts too, although it takes up its place until the bin
    /// is emptied.
    pub bytes: u64,
    pub on_disk: u64,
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
/// Files that say they are read-only go, and of an accepted link only the link. Locked files and cloud files are
/// reported, not forced. Many programs open files in a way that lets others remove them, and Linux locks nothing: then
/// a file goes although a program has it open. So the caller has to know which programs run.
///
/// Several threads work at once. Each folder is held open while it is worked on, and every file is checked once more
/// right before it goes. `Way::Bin` is for files: folders are empty by then and links hold nothing, so they simply go.
pub fn remove(place: &Place, which: &(dyn Fn(&Entry) -> bool + Sync), way: Way, stop: &AtomicBool) -> Gone {
    let mut total = Gone::default();
    let root = match sys::reopen(&place.handle) {
        Ok(root) => root,
        Err(e) => {
            total.skipped.push(Skip { path: place.real.clone(), why: why_of(&e) });
            return total;
        }
    };
    let _many = sys::many_handles();
    let root = Node {
        handle: RwLock::new(Some(root)),
        path: place.real.clone(),
        name: OsString::new(),
        parent: None,
        wanted: false,
        todo: AtomicUsize::new(1),
        late: Mutex::default(),
    };
    let job = Job { which, way, stop, deep: place.deep, linked: Mutex::default() };
    // The recycle bin of Windows needs COM on each thread, in a kind the caller's thread may not have.
    let (start, threads) = match way {
        Way::Bin => (Start::Elsewhere, threads().min(bin::THREADS)),
        Way::ForGood => (Start::Here, threads()),
    };
    let _ready = (way == Way::Bin).then(bin::ready);
    let work = |work: Work, gone: &mut Gone, found: &mut Vec<Work>| match work {
        Work::Folder(node) => job.folder(node, gone, found),
        Work::Files(node, names) => {
            job.files(&node, &names, gone);
            job.release(node, gone);
        }
    };
    for part in spread(vec![Work::Folder(Arc::new(root))], stop, threads, start, &Gone::default, &work) {
        total.files += part.files;
        total.folders += part.folders;
        total.links += part.links;
        total.bytes += part.bytes;
        total.on_disk += part.on_disk;
        total.skipped.extend(part.skipped);
    }
    let linked = job.linked.into_inner().unwrap_or_else(PoisonError::into_inner);
    for file in linked.values().filter(|file| file.gone >= file.names) {
        total.bytes += file.bytes;
        total.on_disk += file.on_disk;
    }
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
    /// What lies in here, or one folder deeper, and can only be removed once nothing else in here is open.
    late: Mutex<Vec<Late>>,
}

/// Accepted and looked at, but `sys` can only remove it `nearby`.
struct Late {
    /// The folder it is in, when that is not the node itself.
    under: Option<OsString>,
    name: OsString,
    info: Info,
    file: Option<FileId>,
    linked: Option<FileId>,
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

/// A file with several names, seen before any of them was removed.
struct Linked {
    names: u64,
    gone: u64,
    bytes: u64,
    on_disk: u64,
    /// When a name goes, the system says the file was touched. That was us, so the time from before counts.
    touched: i64,
}

struct Job<'a> {
    which: &'a (dyn Fn(&Entry) -> bool + Sync),
    way: Way,
    stop: &'a AtomicBool,
    deep: bool,
    linked: Mutex<HashMap<FileId, Linked>>,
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
                    Some(info) if info.enters() => found.extend(self.below(&node, name, info, gone)),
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
        let wanted = (self.which)(&Entry { last: true, ..Entry::new(&node.path, name, info) });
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
            late: Mutex::default(),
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
        let mut bin = None;
        for name in names {
            if self.stopped() {
                return;
            }
            let (file, mut info) = match sys::look(folder, name) {
                Ok(found) => found,
                Err(e) => {
                    gone.failed(&node.path, name, &e);
                    continue;
                }
            };
            let linked = self.linked(&file, &mut info);
            if info.enters() || !(self.which)(&Entry { last: true, ..Entry::new(&node.path, name, &info) }) {
                continue;
            }
            if let Some(why) = keep(&info) {
                gone.skip(&node.path, name, why);
                continue;
            }
            let done = match self.way {
                Way::Bin if !info.link => match bin.get_or_insert_with(|| Bin::open(folder, &node.path)) {
                    Ok(bin) => bin.take(folder, name, file),
                    Err(e) => {
                        gone.skip(&node.path, name, why_of(e));
                        continue;
                    }
                },
                _ => match sys::delete_file(folder, name, &file) {
                    Err(e) if e.kind() == io::ErrorKind::InvalidFilename => {
                        let (under, name, file) = (Some(node.name.clone()), name.clone(), sys::id(&file));
                        match &node.parent {
                            Some(above) => lock(&above.late).push(Late { under, name, info, file, linked }),
                            None => gone.failed(&node.path, &name, &e),
                        }
                        continue;
                    }
                    done => done,
                },
            };
            self.count(done, &node.path, name, &info, linked, gone);
        }
    }

    /// What became of something that was to go.
    fn count(
        &self,
        done: io::Result<()>,
        folder: &Path,
        name: &OsStr,
        info: &Info,
        linked: Option<FileId>,
        gone: &mut Gone,
    ) {
        match done {
            Err(e) => gone.failed(folder, name, &e),
            Ok(()) if info.link => gone.links += 1,
            Ok(()) if info.folder => gone.folders += 1,
            Ok(()) => {
                gone.files += 1;
                if linked.and_then(|id| lock(&self.linked).get_mut(&id).map(|file| file.gone += 1)).is_none() {
                    gone.bytes += info.bytes;
                    gone.on_disk += info.on_disk;
                }
            }
        }
    }

    /// Removes what was left for later in a folder of which nothing is open any more. Not even the folder that holds it
    /// could be moved back to where paths end, so it is always the one above that moves.
    fn late(&self, node: &Node, gone: &mut Gone) {
        let late = std::mem::take(&mut *lock(&node.late));
        if late.is_empty() || self.stopped() {
            return;
        }
        let mut top = node;
        while let Some(parent) = &top.parent {
            top = parent;
        }
        let mut left = &*late;
        let mut work = |folder: &sys::Handle| {
            left = &[];
            for Late { under, name, info, file, linked } in &late {
                let path = under.as_ref().map_or(node.path.clone(), |under| node.path.join(under));
                let done = match under {
                    Some(under) => sys::open_folder(folder, under).and_then(|folder| delete_same(&folder, name, *file)),
                    None => delete_same(folder, name, *file),
                };
                self.count(done, &path, name, info, *linked, gone);
            }
        };
        let done = match (&*top.open(), node.parent.as_ref().map(|parent| parent.open()).as_deref()) {
            (Some(top), Some(Some(parent))) => sys::nearby(top, parent, &node.name, &mut work),
            _ => Err(io::ErrorKind::InvalidFilename.into()),
        };
        if let Err(e) = done {
            let not_back = left.is_empty().then(|| node.path.clone());
            let paths = left.iter().map(|one| node.path.join(one.under.as_deref().unwrap_or_default()).join(&one.name));
            gone.skipped.extend(not_back.into_iter().chain(paths).map(|path| Skip { path, why: why_of(&e) }));
        }
    }

    /// Remembers a file with several names, and finds it again when a name of it is all that is left.
    fn linked(&self, file: &sys::File, info: &mut Info) -> Option<FileId> {
        let mut linked = lock(&self.linked);
        if info.names < 2 && linked.is_empty() {
            return None;
        }
        let id = sys::id(file)?;
        if info.names > 1 {
            let Info { names, bytes, on_disk, touched, .. } = *info;
            linked.entry(id).or_insert(Linked { names, gone: 0, bytes, on_disk, touched });
        }
        linked.get(&id).map(|file| {
            info.touched = info.touched.min(file.touched);
            id
        })
    }

    /// Marks one part of a folder done. After the last one the folder goes, if it is wanted and empty, and then its
    /// parent is looked at the same way.
    fn release(&self, mut node: Arc<Node>, gone: &mut Gone) {
        while node.todo.fetch_sub(1, Ordering::AcqRel) == 1 {
            // Closed here, not when the last thread lets go of the node: an open folder keeps its parent from going.
            let handle = node.handle.write().unwrap_or_else(PoisonError::into_inner).take();
            self.late(&node, gone);
            let Some(parent) = node.parent.clone() else { return };
            if let (Some(handle), Some(from), true) = (handle, &*parent.open(), node.wanted && !self.stopped()) {
                match sys::delete_folder(from, &node.name, handle) {
                    Ok(()) => gone.folders += 1,
                    Err(e) => {
                        // It waits, or what is still in it does.
                        let above = match e.kind() {
                            io::ErrorKind::InvalidFilename => {
                                parent.parent.as_ref().map(|above| (above, Some(&parent.name)))
                            }
                            io::ErrorKind::DirectoryNotEmpty => {
                                let inside =
                                    lock(&parent.late).iter().any(|one| one.under.as_ref() == Some(&node.name));
                                inside.then_some((&parent, None))
                            }
                            _ => None,
                        };
                        match above.map(|above| (above, sys::look(from, &node.name))) {
                            Some(((above, under), Ok((folder, info)))) => {
                                let file = sys::id(&folder);
                                let (under, name) = (under.cloned(), node.name.clone());
                                lock(&above.late).push(Late { under, name, info, file, linked: None });
                            }
                            _ => gone.failed(&parent.path, &node.name, &e),
                        }
                    }
                }
            }
            node = parent;
        }
    }
}

/// Removes `name` only if it is still the file or folder that was looked at.
fn delete_same(folder: &sys::Handle, name: &OsStr, before: Option<FileId>) -> io::Result<()> {
    let (file, _) = sys::look(folder, name)?;
    // Only the number: the size and time of a folder change when something in it goes.
    if sys::id(&file).map(|id| id.1) == before.map(|id| id.1) {
        sys::delete_file(folder, name, &file)
    } else {
        Err(io::Error::other("exchanged meanwhile"))
    }
}

/// Why a file stays although the caller wants it gone.
fn keep(info: &Info) -> Option<Why> {
    if info.mounted {
        Some(Why::Link)
    } else if info.special {
        Some(Why::Special)
    } else if info.cloud {
        Some(Why::Cloud)
    } else {
        None
    }
}

fn why_of(e: &io::Error) -> Why {
    // ERROR_SHARING_VIOLATION, ERROR_LOCK_VIOLATION, ERROR_DELETE_PENDING. On Linux these numbers mean other things.
    if cfg!(windows) && matches!(e.raw_os_error(), Some(32 | 33 | 303)) {
        return Why::Locked;
    }
    match e.kind() {
        io::ErrorKind::ResourceBusy | io::ErrorKind::ExecutableFileBusy => Why::Locked,
        io::ErrorKind::PermissionDenied => Why::Denied,
        io::ErrorKind::ReadOnlyFilesystem => Why::ReadOnly,
        _ => Why::Failed,
    }
}
