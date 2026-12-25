//! Reads a drive or folder. Folder by folder (`walk`), only whole NTFS drives with NVMe or a moving head come from their
//! file table (`mft`), and that only when the program has administrator rights already. It never asks for them.

use crate::sys;
pub use crate::sys::{is_admin, is_drive, space, tidy};
use crate::tree::Tree;
use std::path::{Path, PathBuf};
#[cfg(windows)]
use std::sync::atomic::Ordering::Relaxed;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drive {
    /// `C:\`, or the folder where it is mounted.
    pub path: PathBuf,
    pub label: String,
    /// The file system.
    pub system: String,
    pub total: u64,
    pub free: u64,
    /// In or at this computer, not on the network.
    pub local: bool,
}

impl Drive {
    /// Whether administrator rights help: they open folders that are locked otherwise, and the file table.
    pub fn wants_admin(&self) -> bool {
        cfg!(windows) && self.local && self.system == "NTFS"
    }

    /// `System (C:)`, as people know it.
    pub fn name(&self) -> String {
        let path = self.path.display().to_string();
        let letter = path.trim_end_matches('\\');
        if self.label.is_empty() { letter.into() } else { format!("{} ({letter})", self.label) }
    }

    pub fn used(&self) -> u64 {
        self.total.saturating_sub(self.free)
    }
}

/// Seen from outside while it reads.
#[derive(Default)]
pub struct Progress {
    pub files: AtomicU32,
    pub dirs: AtomicU32,
    pub bytes: AtomicU64,
    /// 0..=1000, only known when reading the file table.
    pub done: AtomicU32,
    /// Set this to end it early.
    pub stop: AtomicBool,
}

/// What was read, and how.
#[derive(Clone, Debug)]
pub struct Found {
    pub tree: Tree,
    /// Straight from the file table of the drive instead of folder by folder.
    pub by_table: bool,
    /// Why the file table was tried and did not do, for whoever looks for a fault.
    pub note: Option<String>,
}

/// What reading ends with, and how long it took.
pub type Read = (Result<Found, String>, Duration);

/// Reading in a thread of its own.
pub struct Job {
    pub path: PathBuf,
    pub p: Arc<Progress>,
    pub since: Instant,
    pub rx: mpsc::Receiver<Read>,
}

/// `whole`: the file table may be used. For a folder of a tree that is read again the folders are always enough.
/// `wake` is called when it is over.
pub fn start(path: PathBuf, whole: bool, wake: impl Fn() + Send + 'static) -> Job {
    let (p, since) = (Arc::new(Progress::default()), Instant::now());
    let (tx, rx) = mpsc::channel();
    let job = Job { path: path.clone(), p: p.clone(), since, rx };
    std::thread::spawn(move || {
        let r = scan(&path, whole && is_admin(), &p);
        let _ = tx.send((r, since.elapsed()));
        wake();
    });
    job
}

/// Lists the drives in a thread of its own: at once those at this computer, then again with each on the network that
/// answers. Of those `known` before none vanishes while its answer can still come.
pub fn drives(known: &[Drive], wake: impl Fn() + Send + 'static) -> mpsc::Receiver<Vec<Drive>> {
    let (tx, rx) = mpsc::channel();
    let known = known.to_vec();
    std::thread::spawn(move || {
        add_far(sys::near_drives(), sys::far_drives(), &known, Duration::from_secs(10), |all| {
            let _ = tx.send(all);
            wake();
        });
        drop(tx);
        // whoever asks whether that was all is told so
        wake();
    });
    rx
}

/// `far` gives for each drive on the network its path and the question about it. They come last, always in this order.
fn add_far<F: FnOnce() -> Option<Drive> + Send + 'static>(
    near: Vec<Drive>,
    far: Vec<(PathBuf, F)>,
    known: &[Drive],
    limit: Duration,
    show: impl Fn(Vec<Drive>),
) {
    let (paths, questions): (Vec<PathBuf>, Vec<F>) = far.into_iter().unzip();
    let mut there: Vec<Option<Drive>> = vec![None; paths.len()];
    let list = |there: &[Option<Drive>], known: &[Drive]| {
        let far = there.iter().zip(&paths);
        let far = far.filter_map(|(d, path)| d.as_ref().or_else(|| known.iter().find(|k| k.path == *path)));
        near.iter().chain(far).cloned().collect()
    };
    show(list(&there, known));
    for (at, d) in answers(questions, limit) {
        there[at] = Some(d);
        show(list(&there, known));
    }
    show(list(&there, &[]));
}

/// Asks everything at once and gives the answers as they come, each with its place. A server that is gone holds a question
/// forever, but only its thread.
pub(crate) fn answers<T: Send + 'static>(
    questions: Vec<impl FnOnce() -> Option<T> + Send + 'static>,
    limit: Duration,
) -> impl Iterator<Item = (usize, T)> {
    let (tx, rx) = mpsc::channel();
    for (at, ask) in questions.into_iter().enumerate() {
        let tx = tx.clone();
        std::thread::spawn(move || ask().map(|answer| tx.send((at, answer))));
    }
    let end = Instant::now() + limit;
    std::iter::from_fn(move || rx.recv_timeout(end.saturating_duration_since(Instant::now())).ok())
}

/// Whether the file table is the better way. Measured with administrator rights on a quiet computer, in seconds
/// (`table_or_folders` in `mft`):
///
/// | drive               | files, folders     | table      | folders, first time | folders, again |
/// |---------------------|--------------------|------------|---------------------|----------------|
/// | SATA, table 1.6 GB  | 620,000, 44,000    | 2.8 to 3.7 | 0.9                 | 0.2            |
/// | SATA, table 20 GB   | 3.2 million, 0.5 m | 17 to 20   | 7                   | 5              |
/// | NVMe, table 3.9 GB  | 2.2 million, 0.7 m | 2.6 to 5.6 | 7                   | 5 to 6.5       |
///
/// NVMe reads the long table fast enough, SATA does not. SSDs on USB count as SATA.
///
/// The first time was measured only once on a quiet computer, with the memory of Windows emptied before; earlier runs
/// took 2.2 and 17 seconds on the SATA drives. How full the table is does not decide it: that of the first drive has
/// hardly any gaps where it is read. Both ways find the same, up to 0.1 % of the space.
// ponytail: not measured with a moving head, but there one long read should beat jumping from folder to folder
#[cfg(windows)]
fn by_table(admin: bool, drive: bool, nvme: bool, spins: bool) -> bool {
    admin && drive && (nvme || spins)
}

/// Reads at once, on this thread and others. `admin`: whether the program has administrator rights and the whole of
/// `path` is wanted; without them that only takes longer.
pub fn scan(path: &Path, admin: bool, p: &Progress) -> Result<Found, String> {
    #[cfg(windows)]
    let _may_list_everything = sys::Backup::new();
    let path = &std::path::absolute(path).map_err(|e| crate::text::reason(&e))?;
    // before reading: a folder exchanged meanwhile must not look as if it had always led there
    let real = std::fs::canonicalize(path).ok();
    let mut found = read(path, admin, p)?;
    found.tree.real = real;
    Ok(found)
}

#[cfg(windows)]
fn read(path: &Path, admin: bool, p: &Progress) -> Result<Found, String> {
    let mut note = None;
    if by_table(admin, is_drive(path), sys::nvme(path), sys::spinning(path))
        && let Some(letter) = sys::letter(path)
    {
        match crate::mft::scan(letter, p) {
            Ok(tree) if believable(tree.node(tree.root).alloc, space(path)) => {
                return Ok(Found { tree, by_table: true, note: None });
            }
            Err(e) if p.stop.load(Relaxed) => return Err(e),
            // found too much or too little: then something was read wrongly
            Ok(_) => note = Some("does not match the used space".into()),
            // whatever the table does not give, the folders do
            Err(e) => note = Some(e),
        }
        // the folders are counted from the beginning
        for n in [&p.files, &p.dirs, &p.done] {
            n.store(0, Relaxed);
        }
        p.bytes.store(0, Relaxed);
    }
    crate::walk::folders(path, p).map(|tree| Found { tree, by_table: false, note })
}

#[cfg(target_os = "linux")]
fn read(path: &Path, _: bool, p: &Progress) -> Result<Found, String> {
    crate::walk::folders(path, p).map(|tree| Found { tree, by_table: false, note: None })
}

/// Whether what was found fits what Windows says is used. A tenth and 2 GB are left for what no file names.
#[cfg(windows)]
fn believable(found: u64, space: Option<(u64, u64)>) -> bool {
    space.is_none_or(|(total, free)| {
        let used = total.saturating_sub(free);
        found.abs_diff(used) <= used / 10 + (2 << 30)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rayon::iter::ParallelIterator;

    #[cfg(windows)]
    #[test]
    fn only_believable_sums() {
        const T: u64 = 1 << 40;
        assert!(believable(T / 2, Some((T, T / 2))) && believable(1, None) && believable(0, Some((1 << 30, 1 << 29))));
        assert!(!believable(T / 4, Some((T, T / 2))) && !believable(T, Some((T, T / 2))));
    }

    #[cfg(windows)]
    #[test]
    fn the_kind_of_drive_decides() {
        assert!(by_table(true, true, true, false), "NVMe");
        assert!(by_table(true, true, false, true), "moving head");
        assert!(!by_table(true, true, false, false), "SATA SSD");
        assert!(!by_table(false, true, true, false) && !by_table(true, false, true, false));
    }

    #[test]
    fn drives_on_the_network_come_one_by_one() {
        let drive = |path: &str, free| Drive { path: path.into(), total: 9, free, ..Default::default() };
        let look = |known: &[Drive]| {
            // Y answers late, X not in time, Z at once
            let far = [("X", 60_000), ("Y", 300), ("Z", 0)].map(|(path, wait)| {
                let answer = drive(path, 2);
                (PathBuf::from(path), move || {
                    std::thread::sleep(Duration::from_millis(wait));
                    Some(answer)
                })
            });
            let shown = std::cell::RefCell::new(Vec::new());
            add_far(vec![drive("C", 2)], far.into(), known, Duration::from_secs(1), |all| {
                let all: Vec<String> = all.iter().map(|d| format!("{}{}", d.path.display(), d.free)).collect();
                shown.borrow_mut().push(all.join(" "));
            });
            shown.into_inner()
        };
        assert_eq!(look(&[]), ["C2", "C2 Z2", "C2 Y2 Z2", "C2 Y2 Z2"]);
        // this computer is up to date at once, the others stay until they have answered or the time is over
        let known = [drive("C", 1), drive("X", 1), drive("Y", 1), drive("Z", 1), drive("W", 1)];
        assert_eq!(look(&known), ["C2 X1 Y1 Z1", "C2 X1 Y1 Z2", "C2 X1 Y2 Z2", "C2 Y2 Z2"]);
    }

    #[test]
    fn finds_what_the_standard_library_finds() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        std::fs::create_dir_all(dir.join("viele")).unwrap();
        // more than one buffer holds
        for i in 0..2000 {
            std::fs::write(dir.join("viele").join(format!("{i:0>60}.txt")), "").unwrap();
        }
        std::fs::create_dir_all(dir.join("ä").join("tief")).unwrap();
        std::fs::write(dir.join("ä").join("tief").join("groß.BIN"), vec![1; 10_000]).unwrap();
        std::fs::write(dir.join("klein"), "hallo").unwrap();
        let p = Progress::default();
        let found = scan(dir, false, &p).unwrap();
        let t = found.tree;
        let root = t.node(t.root);
        assert_eq!((found.by_table, root.files, root.dirs, root.size), (false, 2002, 3, 10_005));
        assert_eq!(root.alloc % 4096, 0);
        assert_eq!((p.files.into_inner(), p.dirs.into_inner()), (2002, 3));
        let big = t.files().find_any(|&f| t.name(f) == "groß.BIN").unwrap();
        assert_eq!((t.path_of(big), &t.path), (dir.join("ä").join("tief").join("groß.BIN"), &dir.to_path_buf()));
        let stopped = Progress { stop: true.into(), ..Default::default() };
        assert_eq!(scan(dir, false, &stopped).unwrap_err(), "Abgebrochen.");
        assert!(scan(&dir.join("fehlt"), false, &Progress::default()).is_err());
    }
}
