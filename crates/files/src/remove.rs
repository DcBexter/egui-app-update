//! Removing: where it may happen, what goes, and what was left alone.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock, RwLockReadGuard};

use crate::bin::{self, Bin};
use crate::pool::{POOL, Pool, lock, spread, threads};
use crate::{Dir, Entry, FileId, From, Info, open_plain, sys};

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
        Place::open(folder, allowed, true)
    }

    /// The same for what lies directly in the folder, as after `flat`. So it may also be the root of a drive, and
    /// whoever does not want that has to say so in `allowed`.
    pub fn open_flat_if(folder: &Path, allowed: &dyn Fn(&Path) -> bool) -> io::Result<Place> {
        Place::open(folder, allowed, false)
    }

    fn open(folder: &Path, allowed: &dyn Fn(&Path) -> bool, deep: bool) -> io::Result<Place> {
        if folder.components().any(|c| matches!(c, Component::ParentDir)) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "parent references are not allowed"));
        }
        let handle = open_plain(folder)?;
        let real = sys::real_path(&handle)?;
        if deep && (real.parent().is_none() || sys::is_root(&handle)?) || !allowed(&real) {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "protected folder"));
        }
        Ok(Place { handle, real, deep })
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

    /// Puts the folder itself into the recycle bin, in one move and as one entry, with everything in it: also its empty
    /// folders, and links as what they are, never what they lead to.
    ///
    /// Only when `which` accepts every single entry in it, and `remove` would leave none of them alone. Otherwise, and
    /// when the bin does not take the folder (too large, none on this drive, a file in it is open), nothing has changed
    /// and `Stays` gives the place back, for example for `remove`. Nothing is ever removed for good instead.
    ///
    /// `which` is asked about each entry once, and `Entry::last` is not set. What a program puts into the folder after
    /// that goes into the bin as well.
    pub fn into_bin(self, which: &(dyn Fn(&Entry) -> bool + Sync), stop: &AtomicBool) -> Result<Gone, Stays> {
        let stays = |e: io::Error| Some(Skip { path: self.real.clone(), why: why_of(&e) });
        let gone = self.accepted(which, stop).and_then(|gone| self.recycle().map(|()| gone).map_err(stays));
        gone.map_err(|why| Stays { place: self, why })
    }

    /// Looks at everything in the folder and says what will be gone with it. The error is that of `Stays`.
    fn accepted(&self, which: &(dyn Fn(&Entry) -> bool + Sync), stop: &AtomicBool) -> Result<Gone, Option<Skip>> {
        let itself = |why| Some(Skip { path: self.real.clone(), why });
        let failed = |e: io::Error| itself(why_of(&e));
        if let Some(why) = keep(&sys::info(&self.handle).map_err(failed)?) {
            return Err(itself(why));
        }
        let from = From::Open(sys::reopen(&self.handle).map_err(failed)?);
        let root = Dir { path: self.real.clone(), name: OsString::new(), from, id: 0 };
        let _many = sys::many_handles();
        let job = Job { which, way: Way::Bin, stop, deep: self.deep, linked: Mutex::default() };
        let (halt, first) = (AtomicBool::new(false), Mutex::new(None));
        let work = |dir: Dir, gone: &mut Gone, found: &mut Vec<Dir>| {
            if let Err(why) = job.accepts(dir, gone, found) {
                lock(&first).get_or_insert(why);
                halt.store(true, Ordering::Relaxed);
            }
        };
        let parts = spread(&POOL, vec![root], &halt, threads(), &Gone::default, &work);
        match first.into_inner().unwrap_or_else(PoisonError::into_inner) {
            _ if job.stopped() => Err(itself(Why::Stopped)),
            Some(why) => Err(why),
            None => {
                let mut gone = job.total(parts);
                gone.folders += 1;
                Ok(gone)
            }
        }
    }

    /// Moves the folder into the bin, by way of the one it is in.
    fn recycle(&self) -> io::Result<()> {
        let (Some(parent), Some(name), false) =
            (self.real.parent(), self.real.file_name(), sys::is_root(&self.handle)?)
        else {
            return Err(io::ErrorKind::PermissionDenied.into());
        };
        let folder = sys::open_path(parent)?;
        let take = || Bin::open(&folder, parent)?.take(&folder, name, sys::itself(&self.handle)?);
        let done = Mutex::new(Ok(()));
        bin::run(&|_| *lock(&done) = take());
        done.into_inner().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The folder is where it was, see `Place::into_bin`.
pub struct Stays {
    pub place: Place,
    /// What stood in the way. `None` when `which` did not accept something.
    pub why: Option<Skip>,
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
/// reported, not forced, and so is what crosses the 32,767 characters a path may have on Windows. Many programs open
/// files in a way that lets others remove them, and Linux locks nothing: then a file goes although a program has it
/// open. So the caller has to know which programs run.
///
/// Several threads work at once. Each folder is held open while it is worked on, and every file is checked once more
/// right before it goes. `Way::Bin` is for files: folders are empty by then and links hold nothing, so they simply go.
pub fn remove(place: &Place, which: &(dyn Fn(&Entry) -> bool + Sync), way: Way, stop: &AtomicBool) -> Gone {
    let root = match sys::reopen(&place.handle) {
        Ok(root) => root,
        Err(e) => {
            let skipped = vec![Skip { path: place.real.clone(), why: why_of(&e) }];
            return Gone { skipped, ..Gone::default() };
        }
    };
    let _many = sys::many_handles();
    let root = Arc::new(Node {
        handle: RwLock::new(Some(root)),
        path: place.real.clone(),
        name: OsString::new(),
        parent: None,
        wanted: false,
        todo: AtomicUsize::new(1),
    });
    let job = Job { which, way, stop, deep: place.deep, linked: Mutex::default() };
    let work = |work: Work, gone: &mut Gone, found: &mut Vec<Work>| match work {
        Work::Folder(node) => job.folder(node, gone, found),
        Work::Files(node, names) => {
            job.files(&node, &names, gone);
            job.release(node, gone);
        }
    };
    let parts = Mutex::new(Vec::new());
    let run = |pool: &'static Pool| {
        let root = vec![Work::Folder(root.clone())];
        *lock(&parts) = spread(pool, root, stop, threads(), &Gone::default, &work);
    };
    match way {
        Way::Bin => bin::run(&run),
        Way::ForGood => run(&POOL),
    }
    let mut total = job.total(parts.into_inner().unwrap_or_else(PoisonError::into_inner));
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

    /// What all threads did together.
    fn total(&self, parts: Vec<Gone>) -> Gone {
        let mut total = Gone::default();
        for part in parts {
            total.files += part.files;
            total.folders += part.folders;
            total.links += part.links;
            total.bytes += part.bytes;
            total.on_disk += part.on_disk;
            total.skipped.extend(part.skipped);
        }
        for file in lock(&self.linked).values().filter(|file| file.gone >= file.names) {
            total.bytes += file.bytes;
            total.on_disk += file.on_disk;
        }
        total
    }

    /// Asks about everything directly in a folder that is to go as a whole, and counts it as gone. The error is that of
    /// `Stays`, for the first that has to stay.
    fn accepts(&self, dir: Dir, gone: &mut Gone, found: &mut Vec<Dir>) -> Result<(), Option<Skip>> {
        let stays = |name: &OsStr, why| Some(Skip { path: dir.path.join(name), why });
        let failed = |name: &OsStr, e: io::Error| stays(name, why_of(&e));
        let opened = match dir.from {
            From::Open(handle) => Ok(handle),
            From::Parent(parent) => sys::open_folder(&parent, &dir.name),
        };
        let look = opened.and_then(|handle| Ok((sys::info(&handle)?, Arc::new(handle))));
        let (info, handle) = look.map_err(|e| Some(Skip { path: dir.path.clone(), why: why_of(&e) }))?;
        if info.link {
            return Err(Some(Skip { path: dir.path.clone(), why: Why::Link }));
        }
        let mut entry = |name: &OsStr, info: Option<&Info>| {
            if self.stopped() {
                return Err(None);
            }
            let mut info = *info.ok_or_else(|| stays(name, Why::Denied))?;
            let mut linked = None;
            if !info.enters() {
                // The listing of Windows may be old, and does not know everything.
                let (file, now) = sys::look(&handle, name).map_err(|e| failed(name, e))?;
                info = now;
                linked = self.linked(&file, &mut info);
            }
            if !(self.which)(&Entry::new(&dir.path, name, &info)) || info.enters() && !self.deep {
                return Err(None);
            }
            if let Some(why) = keep(&info) {
                return Err(stays(name, why));
            }
            if info.enters() {
                let (path, from) = (dir.path.join(name), From::Parent(handle.clone()));
                found.push(Dir { path, name: name.to_os_string(), from, id: 0 });
            }
            self.count(Ok(()), &dir.path, name, &info, linked, gone);
            Ok(())
        };
        let mut all = Ok(());
        let listed = sys::list(&handle, &sys::Volume::default(), &mut |name, info| {
            all = entry(name, info);
            all.is_ok()
        });
        all.and(listed.map_err(|e| Some(Skip { path: dir.path.clone(), why: why_of(&e) })))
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
                _ => sys::delete_file(folder, name, &file),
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
