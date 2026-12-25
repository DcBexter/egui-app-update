//! Reads folder by folder, by way of `files`, with as many threads as the processor has.

use crate::scan::Progress;
use crate::sys;
use crate::text::{reason, t};
use crate::tree::{self, CLOUD, DENIED, DIR, HIDDEN, JUNCTION, NONE, Node, Part, Tree};
use files::{Entry, Go};
use rayon::prelude::*;
use std::path::Path;
use std::sync::atomic::Ordering::Relaxed;

/// What one thread has collected.
struct Local<'a> {
    p: &'a Progress,
    /// `parent` is the number `files` gave the folder.
    part: Part,
    /// The numbers of the folders in `part`, and their places there.
    folders: Vec<(u32, u32)>,
    /// What the names of one file have in common, and their places in `part`.
    names: Vec<(u64, u32)>,
    denied: Vec<u32>,
    /// Since the last look: files, folders, bytes.
    new: (u32, u32, u64),
    within: u32,
}

impl Local<'_> {
    /// Once per folder: with every file the threads would wait for each other.
    fn show(&mut self) {
        let (files, dirs, bytes) = std::mem::take(&mut self.new);
        self.p.files.fetch_add(files, Relaxed);
        self.p.dirs.fetch_add(dirs, Relaxed);
        self.p.bytes.fetch_add(bytes, Relaxed);
    }

    fn add(&mut self, e: &Entry) -> Go {
        if e.within() != self.within {
            self.show();
            self.within = e.within();
        }
        if e.unread() {
            self.denied.push(e.within());
            return Go::Over;
        }
        let at = self.part.nodes.len() as u32;
        let mut n =
            Node { parent: e.within(), mtime: e.modified.clamp(0, u32::MAX.into()) as u32, ..Default::default() };
        for (is, flag) in [(e.hidden(), HIDDEN), (e.is_link, JUNCTION), (e.is_cloud, CLOUD), (e.denied, DENIED)] {
            n.flags |= if is { flag } else { 0 };
        }
        let mut go = Go::Into;
        if e.is_folder {
            n.flags |= DIR;
            self.new.1 += 1;
            if skipped(e) {
                n.flags |= JUNCTION;
                go = Go::Over;
            } else if e.number() != 0 {
                self.folders.push((e.number(), at));
            }
        } else {
            (n.size, n.alloc) = (e.bytes, e.on_disk);
            // Tiny files lie within the file table of NTFS and take up nothing of their own. Everything else is made of
            // whole sectors.
            // ponytail: one of 505 to 512 bytes looks like a sector
            if n.alloc < 4096 && !n.alloc.is_multiple_of(512) {
                n.alloc = 0;
            }
            self.new.0 += 1;
            self.new.2 = self.new.2.saturating_add(n.alloc);
            if let Some(file) = e.file() {
                self.names.push((file, at));
            }
        }
        self.part.add(e.name, n);
        go
    }
}

/// Snapshots show the same files again.
#[cfg(target_os = "linux")]
fn skipped(e: &Entry) -> bool {
    sys::is_snapshots(Path::new(e.name))
}

#[cfg(windows)]
fn skipped(_: &Entry) -> bool {
    false
}

pub fn folders(path: &Path, p: &Progress) -> Result<Tree, String> {
    let tree = one_drive(path, p)?;
    #[cfg(target_os = "linux")]
    let tree = with_subvolumes(tree, path, p)?;
    Ok(tree)
}

/// Adds what `files` takes for other drives, but is only another part of this one.
#[cfg(target_os = "linux")]
fn with_subvolumes(mut tree: Tree, path: &Path, p: &Progress) -> Result<Tree, String> {
    for dir in sys::same_drive(sys::mounts().unwrap_or_default(), path) {
        let Some(id) = tree.find(std::slice::from_ref(&dir))[0] else { continue };
        match one_drive(&dir, p) {
            Ok(part) => tree.replace(id, part).then_some(()).ok_or_else(|| tree::TooMany.to_string())?,
            Err(e) if p.stop.load(Relaxed) => return Err(e),
            // stays what it is for `files`
            Err(_) => {}
        }
    }
    Ok(tree)
}

fn one_drive(path: &Path, p: &Progress) -> Result<Tree, String> {
    // says why it does not work; `files` only says that it did not. A link as the root is followed, but only here
    let real = path.canonicalize();
    let at = if path.is_symlink() { real.as_deref().map_err(reason)? } else { path };
    let long = sys::long_path(at);
    if !long.metadata().map_err(|e| reason(&e))?.is_dir() {
        return Err(reason(&std::io::ErrorKind::NotADirectory.into()));
    }
    std::fs::read_dir(&long).map_err(|e| reason(&e))?;
    let threads = if sys::spinning(path) { 4 } else { threads() };
    let init = || Local {
        p,
        part: Part::default(),
        folders: Vec::new(),
        names: Vec::new(),
        denied: Vec::new(),
        new: (0, 0, 0),
        within: 0,
    };
    let locals = files::walk_with(&long, &p.stop, threads, &init, &|local, entry| local.add(entry));
    if p.stop.load(Relaxed) {
        return Err(t("Abgebrochen.", "Stopped.").into());
    }
    join(locals, file_table(path), path)
}

/// Opening folders goes through locks of Windows that all threads share. Measured on 16 cores with 32 threads, in
/// seconds, in turns:
///
/// | folder                                | 32 threads | 16 threads |
/// |---------------------------------------|------------|------------|
/// | 2.4 million files, 340,000 folders    | 6.8        | 4.4        |
/// | 560,000 files in 39,000 folders       | 0.23       | 0.27       |
///
/// So more only helps where a few folders hold very many files, and there it is a matter of hundredths.
// ponytail: not measured under Linux, there it stays one for each core
#[cfg(windows)]
fn threads() -> usize {
    std::thread::available_parallelism().map_or(4, |n| n.get().clamp(4, 16))
}

#[cfg(target_os = "linux")]
fn threads() -> usize {
    0
}

/// Windows lists the file table nowhere, but tells its size, often several GB.
#[cfg(windows)]
fn file_table(path: &Path) -> Option<u64> {
    let letter = sys::letter(path).filter(|_| sys::is_drive(path))?;
    std::fs::metadata(format!("{letter}:\\$MFT")).ok().map(|m| m.len())
}

#[cfg(target_os = "linux")]
fn file_table(_: &Path) -> Option<u64> {
    None
}

/// Brings together what the threads found: numbers of folders become places in the tree.
fn join(locals: Vec<Local>, file_table: Option<u64>, path: &Path) -> Result<Tree, String> {
    let mut root = Part::default();
    root.add(std::ffi::OsStr::new(""), Node { parent: NONE, ext: NONE, flags: DIR, ..Default::default() });
    let (mut parts, mut names, mut denied) = (vec![root], Vec::new(), Vec::new());
    // every folder has a number, the root 0, and none is left out
    let mut place = vec![NONE; 1 + locals.iter().map(|l| l.folders.len()).sum::<usize>()];
    place[0] = 0;
    names.reserve_exact(locals.iter().map(|l| l.names.len()).sum());
    let mut start = 1;
    for mut l in locals {
        l.show();
        for (number, at) in l.folders {
            // those `skipped` have a number as well
            if place.len() <= number as usize {
                place.resize(number as usize + 1, NONE);
            }
            place[number as usize] = start + at;
        }
        names.extend(l.names.into_iter().map(|(file, at)| (file, start + at)));
        denied.append(&mut l.denied);
        start = start.saturating_add(l.part.nodes.len() as u32);
        parts.push(l.part);
    }
    if let Some(size) = file_table {
        let mut last = Part::default();
        last.add(std::ffi::OsStr::new("$MFT"), Node { size, alloc: size, flags: HIDDEN, ..Default::default() });
        parts.push(last);
    }
    let mut all = tree::gather(parts).map_err(|e| e.to_string())?;
    let at = |number: u32| place.get(number as usize).copied().unwrap_or(NONE);
    all.nodes[1..].par_iter_mut().for_each(|n| n.parent = at(n.parent));
    for d in denied.into_iter().map(at).filter(|&d| d != NONE) {
        all.nodes[d as usize].flags |= DENIED;
    }
    tree::join_names(&mut all, 0, names);
    Ok(Tree::build(all, 0, path.into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::LINK;

    #[test]
    fn links_count_once_and_are_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        std::fs::create_dir_all(dir.join("a")).unwrap();
        std::fs::write(dir.join("a/eins"), vec![1; 100_000]).unwrap();
        std::fs::write(dir.join("a/anders"), vec![1; 100_000]).unwrap();
        std::fs::hard_link(dir.join("a/eins"), dir.join("zwei")).unwrap();
        #[cfg(windows)]
        assert!(
            std::process::Command::new("cmd")
                .args(["/c", "mklink", "/J"])
                .args([dir.join("zeiger"), dir.join("a")])
                .output()
                .unwrap()
                .status
                .success()
        );
        #[cfg(not(windows))]
        std::os::unix::fs::symlink(dir.join("a"), dir.join("zeiger")).unwrap();
        let mut t = folders(dir, &Default::default()).unwrap();
        let root = *t.node(t.root);
        assert_eq!(root.files + root.dirs, 5);
        assert!((200_000..300_000).contains(&root.alloc), "{}", root.alloc);
        assert_eq!(t.files().filter(|&i| t.node(i).is(LINK)).count(), 1);
        let ids: Vec<u32> = t.find(&["zeiger", "a", "zwei"].map(|name| dir.join(name))).into_iter().flatten().collect();
        assert!(t.node(ids[0]).is(JUNCTION) && t.kids(ids[0]).is_empty());
        // whichever of the two counted: without its folder the other one does
        t.remove(&[ids[1]]);
        assert!((100_000..150_000).contains(&t.node(t.root).alloc) && !t.node(ids[2]).is(LINK));
    }

    /// Read again and again with all threads, each folder has the same size, although each file has a name in every one.
    #[test]
    fn folders_have_the_same_size_each_time() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        for i in 0..40 {
            std::fs::create_dir_all(dir.join(format!("{i:02}/tief"))).unwrap();
        }
        for file in 0..20 {
            let first = dir.join(format!("39/tief/{file}"));
            std::fs::write(&first, vec![1; 9_000]).unwrap();
            for i in 0..39 {
                std::fs::hard_link(&first, dir.join(format!("{i:02}/tief/{file}"))).unwrap();
            }
        }
        let read = || {
            let t = folders(dir, &Default::default()).unwrap();
            let sizes: Vec<_> = t.kids(t.root).iter().map(|&k| (t.name(k).into_owned(), t.node(k).alloc)).collect();
            assert!(sizes[0].0 == "00" && sizes[0].1 >= 20 * 9_000 && sizes[1].1 == 0, "{sizes:?}");
        };
        (0..10).for_each(|_| read());
    }

    #[test]
    fn only_folders() {
        let not = |path: &str| folders(Path::new(path), &Progress::default()).err().unwrap();
        assert_eq!(not(&std::env::current_exe().unwrap().display().to_string()), "Das ist kein Ordner.");
        assert_eq!(not(&tree::native("/gibt es nicht")), "Das gibt es nicht (mehr).");
    }

    /// Administrators read it all the same, as programs for backups do. Everyone else sees that it is locked.
    #[cfg(windows)]
    #[test]
    fn a_locked_folder_needs_administrator_rights() {
        let dir = tempfile::tempdir().unwrap();
        let locked = dir.path().join("zu");
        std::fs::create_dir_all(locked.join("tief")).unwrap();
        std::fs::write(locked.join("tief/x"), "x").unwrap();
        let rights = |args: &[&str]| {
            let done = std::process::Command::new("icacls").arg(&locked).args(args).output().unwrap();
            assert!(done.status.success());
        };
        rights(&["/deny", "*S-1-1-0:(OI)(CI)(RX)"]);
        let found = crate::scan::scan(dir.path(), false, &Default::default());
        // cleaning up at the same time is not to profit from that: what is locked stays
        let _on = sys::Backup::new();
        let place = files::Place::open_if(dir.path(), &|_| true).unwrap();
        let gone = files::remove(&place, &|_| true, files::Way::ForGood, &Default::default());
        rights(&["/remove:d", "*S-1-1-0"]);
        assert_eq!(gone.skipped.iter().map(|s| s.why).collect::<Vec<_>>(), [files::Why::Denied]);
        assert!(locked.join("tief/x").exists());
        let t = found.unwrap().tree;
        let zu = t.node(t.find(&[t.path.join("zu")])[0].unwrap());
        assert_eq!((zu.files, zu.is(DENIED)), if sys::is_admin() { (1, false) } else { (0, true) });
    }

    /// The name is reported a second time when the folder cannot be read; that must not become an entry.
    #[cfg(unix)]
    #[test]
    fn a_locked_folder_is_there_once() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let locked = dir.path().join("zu");
        std::fs::create_dir(&locked).unwrap();
        std::fs::write(locked.join("x"), "x").unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o0)).unwrap();
        let t = folders(dir.path(), &Default::default()).unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
        let root = t.node(t.root);
        // the administrator reads it all the same
        assert!(root.dirs == 1 && t.node(t.kids(t.root)[0]).is(DENIED) != sys::is_admin());
        assert_eq!(root.files, sys::is_admin() as u32);
    }
}
