//! Finds files with the same content: first by size, then by their beginning, at last by all of it.

use crate::sys::{long_path, spinning};
use crate::tree::{CLOUD, JUNCTION, LINK, Tree};
use rayon::prelude::*;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, mpsc};

const HEAD: u64 = 64 << 10;

#[derive(Default)]
pub struct Progress {
    pub read: AtomicU64,
    pub total: AtomicU64,
    /// Set this to end it early. What was found until then does not count.
    pub stop: AtomicBool,
}

/// Files that are all the same.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub size: u64,
    pub ids: Vec<u32>,
}

impl Group {
    /// What deleting all but one would bring.
    pub fn spare(&self) -> u64 {
        self.size.saturating_mul((self.ids.len() as u64).saturating_sub(1))
    }

    /// The files that can go when the newest one stays.
    pub fn all_but_newest(&self, tree: &Tree) -> impl Iterator<Item = u32> + '_ {
        let keep = self.ids.iter().copied().max_by_key(|&i| (tree.node(i).mtime, std::cmp::Reverse(i)));
        self.ids.iter().copied().filter(move |&i| Some(i) != keep)
    }
}

/// Searching in a thread of its own.
pub struct Job {
    pub p: Arc<Progress>,
    pub rx: mpsc::Receiver<Vec<Group>>,
}

type File = (u32, PathBuf);

/// Looks at files of `at_least` so many bytes, and calls `wake` when it is over. Has threads of its own: a window sorts and
/// draws with those all share, and would stand still until the search is over.
pub fn start(tree: Arc<Tree>, at_least: u64, wake: impl Fn() + Send + 'static) -> Job {
    let p = Arc::new(Progress::default());
    let (tx, rx) = mpsc::channel();
    let job = Job { p: p.clone(), rx };
    std::thread::spawn(move || {
        // a drive with a moving head reads one file after the other
        let threads = if spinning(&tree.path) { 1 } else { 0 };
        let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build();
        let work = || {
            let todo = same_size(&tree, at_least);
            // deleting in the meantime would have to copy the tree
            drop(tree);
            find(todo, &p)
        };
        let _ = tx.send(pool.map_or_else(|_| Vec::new(), |pool| pool.install(work)));
        wake();
    });
    job
}

fn same_size(tree: &Tree, at_least: u64) -> Vec<(u64, Vec<File>)> {
    // Further names of the same file take up nothing, a link is not the file it leads to, and what is not all on this
    // computer would have to be downloaded.
    let mut list: Vec<u32> = tree
        .files()
        .filter(|&i| {
            let n = tree.node(i);
            let here = if n.is(CLOUD) { n.alloc >= n.size } else { n.alloc > 0 || n.size < 4096 };
            n.size >= at_least.max(1) && !n.is(LINK | JUNCTION) && here
        })
        .collect();
    list.par_sort_unstable_by_key(|&i| (tree.node(i).size, i));
    let same = list.chunk_by(|&a, &b| tree.node(a).size == tree.node(b).size).filter(|g| g.len() > 1);
    same.map(|g| (tree.node(g[0]).size, g.iter().map(|&i| (i, tree.path_of(i))).collect())).collect()
}

fn find(todo: Vec<(u64, Vec<File>)>, p: &Progress) -> Vec<Group> {
    let sum = |v: &[(u64, Vec<File>)], most: u64| {
        v.iter().map(|(s, f)| s.min(&most).saturating_mul(f.len() as u64)).fold(0, u64::saturating_add)
    };
    p.total.store(sum(&todo, HEAD), Relaxed);
    let close = split(todo, HEAD, p);
    let (done, open): (Vec<_>, Vec<_>) = close.into_iter().partition(|g| g.0 <= HEAD);
    p.total.fetch_add(sum(&open, u64::MAX), Relaxed);
    let all = done.into_iter().chain(split(open, u64::MAX, p));
    let mut all: Vec<Group> = all.map(|(size, f)| Group { size, ids: f.into_iter().map(|f| f.0).collect() }).collect();
    all.sort_by_key(|g| (std::cmp::Reverse(g.spare()), g.ids[0]));
    all
}

/// Divides each group by the first `most` bytes of its files. Files that cannot be read drop out.
fn split(todo: Vec<(u64, Vec<File>)>, most: u64, p: &Progress) -> Vec<(u64, Vec<File>)> {
    todo.into_par_iter()
        .flat_map_iter(|(size, files)| {
            let sums: Vec<_> = files.par_iter().map(|f| sum_of(&f.1, most, p)).collect();
            let mut by: HashMap<[u8; 32], Vec<File>> = HashMap::new();
            for (f, s) in files.into_iter().zip(sums) {
                if let Some((s, len)) = s
                    && len == size.min(most)
                {
                    by.entry(s).or_default().push(f);
                }
            }
            by.into_values().filter(|v| v.len() > 1).map(move |v| (size, v))
        })
        .collect()
}

fn sum_of(path: &Path, most: u64, p: &Progress) -> Option<([u8; 32], u64)> {
    if p.stop.load(Relaxed) {
        return None;
    }
    let mut f = std::fs::File::open(long_path(path)).ok()?.take(most);
    let mut h = blake3::Hasher::new();
    let mut buf = vec![0; HEAD as usize];
    let mut len = 0;
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            return Some((*h.finalize().as_bytes(), len));
        }
        if p.stop.load(Relaxed) {
            return None;
        }
        h.update(&buf[..n]);
        len += n as u64;
        p.read.fetch_add(n as u64, Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::{Builder, Kind};

    #[test]
    fn only_the_same_content_counts() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        std::fs::create_dir_all(dir.join("b")).unwrap();
        let big = vec![7u8; 200_000];
        let mut other = big.clone();
        other[199_999] = 8;
        for (name, data) in [("eins", &big), ("b/zwei", &big), ("anders", &other), ("b/drei", &big)] {
            std::fs::write(dir.join(name), data).unwrap();
        }
        std::fs::write(dir.join("k1"), "gleich").unwrap();
        std::fs::write(dir.join("k2"), "gleich").unwrap();
        let t = Arc::new(crate::scan::scan(dir, false, &Default::default()).unwrap().tree);
        // the threads all share are busy, and the search does not need them
        let hold = Arc::new(std::sync::Mutex::new(()));
        let held = hold.lock().unwrap();
        for _ in 0..rayon::current_num_threads() {
            let hold = hold.clone();
            rayon::spawn(move || drop(hold.lock()));
        }
        let job = start(t.clone(), 1, || {});
        let found = job.rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
        drop(held);
        assert_eq!(found.iter().map(|g| (g.size, g.ids.len())).collect::<Vec<_>>(), [(200_000, 3), (6, 2)]);
        assert_eq!(found[0].spare(), 400_000);
        assert_eq!(job.p.read.load(Relaxed), job.p.total.load(Relaxed));
        assert_eq!(start(t, 1000, || {}).rx.recv().unwrap().len(), 1);
    }

    /// Opening them would fetch them.
    #[test]
    fn what_lies_in_a_cloud_is_not_opened() {
        let mut b = Builder::new("X:");
        let ids = ["a", "b", "c", "d"].map(|name| b.add(0, name, Kind::File(100), 0));
        ids[..2].iter().for_each(|&i| b.flag(i, CLOUD));
        let mut t = b.build();
        let names = |t: &Tree| same_size(t, 1).iter().map(|g| g.1.len()).collect::<Vec<_>>();
        assert_eq!(names(&t), [4]);
        t.empty(ids[0]);
        t.empty(ids[2]);
        assert_eq!(names(&t), [3], "a small file in the file table takes up nothing and is here all the same");
    }
}
