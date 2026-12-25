//! All files and folders of a drive in flat arrays: one record of 56 bytes per entry, all names in one block. That keeps
//! millions of entries small and lets every step after reading run in parallel.

use rayon::prelude::*;
use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::path::{Component, MAIN_SEPARATOR_STR, Path, PathBuf};

pub const NONE: u32 = u32::MAX;

pub const DIR: u8 = 1;
/// A further name of a file whose space is counted at another name already.
pub const LINK: u8 = 2;
/// Junction, symbolic link or mount point: never entered.
pub const JUNCTION: u8 = 4;
/// Deleted, or not reachable from the root.
pub const GONE: u8 = 8;
/// Hidden, or of the system.
pub const HIDDEN: u8 = 16;
/// The system did not let us look into this.
pub const DENIED: u8 = 32;
/// A cloud keeps it (OneDrive and the like): deleting it here deletes it everywhere.
pub const CLOUD: u8 = 64;
/// The file has several names. They form a ring by way of `Node::kids`.
const SHARED: u8 = 128;

#[derive(Clone, Copy, Debug, Default)]
pub struct Node {
    pub size: u64,
    /// What it takes up on the drive.
    pub alloc: u64,
    pub(crate) name: u32,
    pub parent: u32,
    /// Of a folder: where its entries begin in `Tree::kids`. Of a `SHARED` file: the node with its next name.
    pub(crate) kids: u32,
    pub(crate) kid_count: u32,
    /// Files and folders below, at every depth.
    pub files: u32,
    pub dirs: u32,
    /// Seconds since 1970. A folder has the newest time of what is in it.
    pub mtime: u32,
    /// Place in `Tree::exts`.
    pub ext: u32,
    pub(crate) name_len: u16,
    pub flags: u8,
}

impl Node {
    pub fn is_dir(&self) -> bool {
        self.flags & DIR != 0
    }

    /// One of the constants of this module, or several: then one is enough.
    pub fn is(&self, flag: u8) -> bool {
        self.flags & flag != 0
    }
}

/// What a scanner collects. `parent` is whatever the scanner puts there until `Tree::build`.
#[derive(Default)]
pub(crate) struct Part {
    pub nodes: Vec<Node>,
    names: Vec<u8>,
}

impl Part {
    pub fn add(&mut self, name: &OsStr, node: Node) {
        let (name, name_len) = self.push(name);
        self.nodes.push(Node { name, name_len, ..node });
    }

    #[cfg(windows)]
    pub fn set_name(&mut self, at: usize, name: &OsStr) {
        let (start, len) = self.push(name);
        (self.nodes[at].name, self.nodes[at].name_len) = (start, len);
    }

    /// Only whole names get into the block, `Tree::os_name` depends on it. No file system has one longer than 64 KB, but
    /// a server could say so.
    fn push(&mut self, name: &OsStr) -> (u32, u16) {
        let bytes = name.as_encoded_bytes();
        match (u32::try_from(self.names.len()), u16::try_from(bytes.len())) {
            (Ok(start), Ok(len)) => {
                self.names.extend_from_slice(bytes);
                (start, len)
            }
            _ => (0, 0),
        }
    }
}

/// Files with one ending.
#[derive(Clone, Debug, Default)]
pub struct Ext {
    /// Lower case with its dot; empty for files without one.
    pub name: String,
    pub size: u64,
    pub alloc: u64,
    pub files: u32,
}

/// What was read. Entries are known by their number, which stays the same as long as the tree lives.
#[derive(Clone, Debug, Default)]
pub struct Tree {
    nodes: Vec<Node>,
    names: Vec<u8>,
    kids: Vec<u32>,
    pub exts: Vec<Ext>,
    pub root: u32,
    /// The path of the root, e.g. `C:\` or `D:\Fotos`.
    pub path: PathBuf,
    /// Where that led when it was read, past all links; `None` where the system does not say.
    pub real: Option<PathBuf>,
}

/// More than 4 billion entries, or as many bytes in their names.
#[derive(Debug)]
pub(crate) struct TooMany;

impl std::fmt::Display for TooMany {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(crate::text::t("Das sind zu viele Einträge.", "These are too many entries."))
    }
}

impl Tree {
    /// Links up what a scanner found: `parent` of every node is an index into `part.nodes`, or `NONE`.
    pub(crate) fn build(part: Part, root: u32, path: PathBuf) -> Tree {
        let Part { mut nodes, names } = part;
        // children side by side: count, sum up, fill in
        for n in &mut nodes {
            n.kid_count = 0;
            n.flags |= GONE;
        }
        for i in 0..nodes.len() {
            let p = nodes[i].parent;
            if p != NONE && i as u32 != root {
                nodes[p as usize].kid_count += 1;
            }
        }
        let mut sum = 0;
        for n in nodes.iter_mut().filter(|n| n.is_dir()) {
            n.kids = sum;
            sum += n.kid_count;
            n.kid_count = 0;
        }
        let mut kids = vec![0u32; sum as usize];
        for i in 0..nodes.len() {
            let p = nodes[i].parent;
            if p != NONE && i as u32 != root {
                let p = &mut nodes[p as usize];
                kids[(p.kids + p.kid_count) as usize] = i as u32;
                p.kid_count += 1;
            }
        }
        let mut t = Tree { nodes, names, kids, exts: Vec::new(), root, path, real: None };
        t.nodes[root as usize].parent = NONE;
        t.sum_up();
        t.sort_kids();
        t.find_exts();
        t
    }

    /// Adds up all folders from the bottom. Only what the root leads to counts, everything else stays `GONE`.
    fn sum_up(&mut self) {
        let mut order = Vec::new();
        order.push(self.root);
        self.nodes[self.root as usize].flags &= !GONE;
        let mut i = 0;
        while i < order.len() {
            let n = self.nodes[order[i] as usize];
            for &k in &self.kids[n.kids as usize..(n.kids + n.kid_count) as usize] {
                let kid = &mut self.nodes[k as usize];
                kid.flags &= !GONE;
                if kid.is_dir() && kid.kid_count > 0 {
                    order.push(k);
                }
            }
            i += 1;
        }
        // a folder is complete once all below it are: later in the order means deeper
        for &d in order.iter().rev() {
            let mut n = self.nodes[d as usize];
            for &k in &self.kids[n.kids as usize..(n.kids + n.kid_count) as usize] {
                let k = &self.nodes[k as usize];
                n.size = n.size.saturating_add(k.size);
                n.alloc = n.alloc.saturating_add(k.alloc);
                n.files += k.files + !k.is_dir() as u32;
                n.dirs += k.dirs + k.is_dir() as u32;
                n.mtime = n.mtime.max(k.mtime);
            }
            self.nodes[d as usize] = n;
        }
    }

    /// The largest first.
    fn sort_kids(&mut self) {
        let mut lists = Vec::new();
        let mut rest = &mut self.kids[..];
        for n in self.nodes.iter().filter(|n| n.is_dir()) {
            let (own, tail) = rest.split_at_mut(n.kid_count as usize);
            rest = tail;
            if own.len() > 1 {
                lists.push(own);
            }
        }
        let nodes = &self.nodes;
        lists.into_par_iter().with_min_len(64).for_each(|l| {
            l.sort_unstable_by_key(|&k| {
                let n = &nodes[k as usize];
                (std::cmp::Reverse((n.alloc, n.size)), k)
            })
        });
    }

    fn find_exts(&mut self) {
        const STEP: usize = 1 << 16;
        // each piece numbers its own endings; afterwards the numbers are brought together
        let pieces: Vec<_> = self.nodes.par_chunks(STEP).map(|chunk| endings_of(chunk, &self.names)).collect();
        let mut all: HashMap<String, u32> = HashMap::new();
        let mut exts: Vec<Ext> = Vec::new();
        let maps: Vec<Vec<u32>> = pieces
            .iter()
            .map(|(list, _)| {
                let id = |e: &&[u8]| {
                    *all.entry(String::from_utf8_lossy(e).to_lowercase()).or_insert_with_key(|name| {
                        exts.push(Ext { name: name.clone(), ..Default::default() });
                        exts.len() as u32 - 1
                    })
                };
                list.iter().map(id).collect()
            })
            .collect();
        let sums: Vec<HashMap<u32, (u64, u64, u32)>> = self
            .nodes
            .par_chunks_mut(STEP)
            .zip(pieces.par_iter().map(|p| &p.1).zip(&maps))
            .map(|(chunk, (ids, map))| number_endings(chunk, ids, map))
            .collect();
        for (id, s) in sums.into_iter().flatten() {
            let e = &mut exts[id as usize];
            e.size = e.size.saturating_add(s.0);
            e.alloc = e.alloc.saturating_add(s.1);
            e.files += s.2;
        }
        self.exts = exts;
    }

    /// `id` must be from this tree, as with everything that takes one.
    pub fn node(&self, id: u32) -> &Node {
        &self.nodes[id as usize]
    }

    /// How many numbers there are, also of entries that are `GONE`.
    #[allow(clippy::len_without_is_empty)] // there is always a root
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// The entries of a folder, the largest first.
    pub fn kids(&self, id: u32) -> &[u32] {
        let n = self.node(id);
        if n.is_dir() { &self.kids[n.kids as usize..(n.kids + n.kid_count) as usize] } else { &[] }
    }

    /// As `OsStr::as_encoded_bytes` gives it.
    pub fn name_bytes(&self, id: u32) -> &[u8] {
        let n = self.node(id);
        &self.names[n.name as usize..][..n.name_len as usize]
    }

    pub fn os_name(&self, id: u32) -> &OsStr {
        // SAFETY: `Part::push` put whole names from `as_encoded_bytes` there, in this very program, and `Node::name` and
        // `name_len` are only ever set to where one of them lies
        unsafe { OsStr::from_encoded_bytes_unchecked(self.name_bytes(id)) }
    }

    /// The name for people; of the root its path.
    pub fn name(&self, id: u32) -> Cow<'_, str> {
        if id == self.root { self.path.to_string_lossy() } else { String::from_utf8_lossy(self.name_bytes(id)) }
    }

    /// An entry and the folders it lies in, up to the root.
    pub fn up(&self, id: u32) -> impl Iterator<Item = u32> + '_ {
        std::iter::successors(Some(id), |&i| Some(self.node(i).parent).filter(|&p| p != NONE))
    }

    /// The folders above an entry, the root first.
    pub fn above(&self, id: u32) -> Vec<u32> {
        let mut c: Vec<u32> = self.up(id).skip(1).collect();
        c.reverse();
        c
    }

    pub fn path_of(&self, id: u32) -> PathBuf {
        let mut path = OsString::from(&self.path);
        for p in self.above(id).into_iter().chain([id]).skip(1) {
            if !path.as_encoded_bytes().ends_with(MAIN_SEPARATOR_STR.as_bytes()) {
                path.push(MAIN_SEPARATOR_STR);
            }
            path.push(self.os_name(p));
        }
        path.into()
    }

    /// The entries with these paths, `None` for those that are not (or no longer) in the tree. Windows does not tell
    /// large and small letters apart, so neither does this there.
    pub fn find(&self, paths: &[PathBuf]) -> Vec<Option<u32>> {
        // each folder on the way is only searched once, however many paths lead through it
        let mut names: HashMap<u32, HashMap<Cow<'_, [u8]>, u32>> = HashMap::new();
        let fold = |name: &[u8]| {
            if cfg!(windows) { String::from_utf8_lossy(name).to_lowercase().into_bytes() } else { name.to_vec() }
        };
        let start = Path::new(&self.path);
        let mut one = |path: &PathBuf| {
            let mut rest = path.components();
            for part in start.components() {
                let same = rest.next()?;
                if fold(same.as_os_str().as_encoded_bytes()) != fold(part.as_os_str().as_encoded_bytes()) {
                    return None;
                }
            }
            // `X:` is written without, but the paths in it are not
            let mut rest = rest.filter(|part| *part != Component::RootDir);
            rest.try_fold(self.root, |dir, part| {
                let list = names.entry(dir).or_insert_with(|| {
                    self.kids(dir).iter().map(|&k| (Cow::Owned(fold(self.name_bytes(k))), k)).collect()
                });
                list.get(&*fold(part.as_os_str().as_encoded_bytes())).copied()
            })
        };
        paths.iter().map(&mut one).collect()
    }

    /// An entry and all below it.
    pub fn below(&self, id: u32) -> impl Iterator<Item = u32> + '_ {
        let mut stack = vec![id];
        std::iter::from_fn(move || {
            let next = stack.pop()?;
            stack.extend_from_slice(self.kids(next));
            Some(next)
        })
    }

    /// The other names of a file, as far as they were read and are still there.
    pub fn other_names(&self, id: u32) -> impl Iterator<Item = u32> + '_ {
        let next = move |i: u32| Some(self.node(i)).filter(|n| n.is(SHARED)).map(|n| n.kids).filter(|&n| n != id);
        std::iter::successors(next(id), move |&i| next(i)).filter(|&i| !self.node(i).is(GONE))
    }

    /// All files that can be reached, in no order.
    pub(crate) fn files(&self) -> impl ParallelIterator<Item = u32> + '_ {
        self.nodes.par_iter().enumerate().filter(|(_, n)| n.flags & (DIR | GONE) == 0).map(|(i, _)| i as u32)
    }

    fn each_below(&mut self, id: u32, f: &mut impl FnMut(u32, &mut Node, &mut Vec<Ext>)) {
        let mut stack = vec![id];
        while let Some(i) = stack.pop() {
            stack.extend_from_slice(self.kids(i));
            f(i, &mut self.nodes[i as usize], &mut self.exts);
        }
    }

    /// Takes entries with all below them out of the tree, after they were deleted. All at once: the lists of the folders
    /// above are put in order only a single time, however many entries went. When a file has another name that stays,
    /// its space is counted there from now on.
    pub fn remove(&mut self, ids: &[u32]) {
        let mut touched = HashSet::new();
        let mut counted = Vec::new();
        for &id in ids {
            if id == self.root || self.node(id).is(GONE) {
                continue;
            }
            self.each_below(id, &mut |i, n, exts| {
                if n.flags & (SHARED | LINK | GONE) == SHARED {
                    counted.push(i);
                }
                drop_node(n, exts);
            });
            let n = *self.node(id);
            for a in self.above(id) {
                let p = &mut self.nodes[a as usize];
                p.size = p.size.saturating_sub(n.size);
                p.alloc = p.alloc.saturating_sub(n.alloc);
                p.files -= n.files + !n.is_dir() as u32;
                p.dirs -= n.dirs + n.is_dir() as u32;
                touched.insert(a);
            }
        }
        for from in counted {
            let Some(heir) = self.other_names(from).next() else { continue };
            let alloc = self.node(from).alloc;
            let n = &mut self.nodes[heir as usize];
            (n.alloc, n.flags) = (alloc, n.flags & !LINK);
            if let Some(e) = self.exts.get_mut(n.ext as usize) {
                e.alloc = e.alloc.saturating_add(alloc);
            }
            for a in self.above(heir) {
                let p = &mut self.nodes[a as usize];
                p.alloc = p.alloc.saturating_add(alloc);
                touched.insert(a);
            }
        }
        self.tidy_lists(touched);
    }

    /// Leaves out what is gone from the lists of these folders and puts the largest first again.
    fn tidy_lists(&mut self, folders: impl IntoIterator<Item = u32>) {
        for f in folders {
            let mut list: Vec<u32> = self.kids(f).iter().copied().filter(|&k| !self.node(k).is(GONE)).collect();
            list.sort_by_key(|&k| std::cmp::Reverse((self.node(k).alloc, self.node(k).size)));
            let n = &mut self.nodes[f as usize];
            n.kid_count = list.len() as u32;
            self.kids[n.kids as usize..][..list.len()].copy_from_slice(&list);
        }
    }

    /// Puts a fresh scan of folder `id` in the place of what was in it. False when that is too much for one tree, which
    /// then stays as it was.
    ///
    /// A file with one name in this folder and another outside counts in both from then on: which files outside it is
    /// one with, only reading everything tells.
    // ponytail: the old records stay as `GONE` until everything is read anew; compact them if someone reads one huge
    // folder again and again
    pub fn replace(&mut self, id: u32, new: Tree) -> bool {
        let fits = |a: usize, b: usize| a.checked_add(b).is_some_and(|sum| sum < NONE as usize - 1);
        if !fits(self.nodes.len(), new.nodes.len()) || !fits(self.names.len(), new.names.len()) {
            return false;
        }
        let old = *self.node(id);
        for k in self.kids(id).to_vec() {
            self.each_below(k, &mut |_, n, exts| drop_node(n, exts));
        }
        let (first, names, kids) = (self.nodes.len() as u32, self.names.len() as u32, self.kids.len() as u32);
        let mut known: HashMap<String, u32> =
            self.exts.iter().enumerate().map(|(i, e)| (e.name.clone(), i as u32)).collect();
        let map: Vec<u32> = new
            .exts
            .into_iter()
            .map(|e| {
                let at = *known.entry(e.name.clone()).or_insert_with(|| {
                    self.exts.push(Ext { name: e.name.clone(), ..Default::default() });
                    self.exts.len() as u32 - 1
                });
                let have = &mut self.exts[at as usize];
                have.size = have.size.saturating_add(e.size);
                have.alloc = have.alloc.saturating_add(e.alloc);
                have.files += e.files;
                at
            })
            .collect();
        self.names.extend_from_slice(&new.names);
        self.kids.extend(new.kids.iter().map(|k| k + first));
        self.nodes.extend(new.nodes.iter().map(|n| Node {
            name: n.name + names,
            kids: match n.flags & (DIR | SHARED) {
                0 => 0,
                SHARED => n.kids + first,
                _ => n.kids + kids,
            },
            parent: match n.parent {
                NONE => NONE,
                p if p == new.root => id,
                p => p + first,
            },
            ext: if n.ext == NONE { NONE } else { map[n.ext as usize] },
            ..*n
        }));
        let root = self.nodes[(first + new.root) as usize];
        self.nodes[(first + new.root) as usize].flags |= GONE;
        let n = &mut self.nodes[id as usize];
        *n = Node { name: old.name, name_len: old.name_len, parent: old.parent, ext: old.ext, ..root };
        n.flags |= old.flags & (HIDDEN | CLOUD);
        for a in self.above(id) {
            let p = &mut self.nodes[a as usize];
            p.size = p.size.saturating_sub(old.size).saturating_add(root.size);
            p.alloc = p.alloc.saturating_sub(old.alloc).saturating_add(root.alloc);
            p.files = p.files - old.files + root.files;
            p.dirs = p.dirs - old.dirs + root.dirs;
            p.mtime = p.mtime.max(root.mtime);
        }
        self.tidy_lists(self.up(id).collect::<Vec<_>>());
        true
    }
}

/// The endings in this piece, and for each node which of them it has.
fn endings_of<'a>(chunk: &[Node], names: &'a [u8]) -> (Vec<&'a [u8]>, Vec<u32>) {
    let mut known: HashMap<&[u8], u32> = HashMap::new();
    let (mut list, mut ids) = (Vec::new(), Vec::with_capacity(chunk.len()));
    for n in chunk {
        if n.is_dir() || n.is(GONE) {
            ids.push(NONE);
            continue;
        }
        let e = ending(&names[n.name as usize..][..n.name_len as usize]);
        ids.push(*known.entry(e).or_insert_with(|| {
            list.push(e);
            list.len() as u32 - 1
        }));
    }
    (list, ids)
}

/// Gives the nodes the final numbers of their endings and adds up size, allocated bytes and files of each.
fn number_endings(chunk: &mut [Node], ids: &[u32], map: &[u32]) -> HashMap<u32, (u64, u64, u32)> {
    let mut sums: HashMap<u32, (u64, u64, u32)> = HashMap::new();
    for (n, &id) in chunk.iter_mut().zip(ids) {
        n.ext = map.get(id as usize).copied().unwrap_or(NONE);
        if n.ext != NONE {
            let s = sums.entry(n.ext).or_default();
            *s = (s.0.saturating_add(n.size), s.1.saturating_add(n.alloc), s.2 + 1);
        }
    }
    sums
}

fn drop_node(n: &mut Node, exts: &mut [Ext]) {
    // it may have been deleted before the folder it lay in
    if !n.is(GONE) && n.ext != NONE {
        let e = &mut exts[n.ext as usize];
        (e.size, e.alloc, e.files) = (e.size.saturating_sub(n.size), e.alloc.saturating_sub(n.alloc), e.files - 1);
    }
    n.flags |= GONE;
}

/// The ending of a file name with its dot. `.gitignore` has none.
fn ending(name: &[u8]) -> &[u8] {
    match name.iter().rposition(|&b| b == b'.') {
        Some(at @ 1..) if at + 1 < name.len() => &name[at..],
        _ => &[],
    }
}

/// Puts parts one behind the other. `parent` stays as it is.
pub(crate) fn gather(parts: Vec<Part>) -> Result<Part, TooMany> {
    let sum = |len: fn(&Part) -> usize| parts.iter().map(len).fold(0, usize::saturating_add);
    let (count, bytes) = (sum(|p| p.nodes.len()), sum(|p| p.names.len()));
    if count >= NONE as usize - 1 || bytes >= NONE as usize {
        return Err(TooMany);
    }
    let (mut nodes, mut names) = (Vec::with_capacity(count), Vec::with_capacity(bytes));
    // One part after the other, so that no two are in memory twice. The new memory is touched for the first time here,
    // which takes longer than copying: so all threads do it.
    for mut p in parts {
        let start = names.len() as u32;
        let moved = p.nodes.into_par_iter().with_min_len(1 << 12);
        nodes.par_extend(moved.map(|n| Node { name: n.name + start, ..n }));
        names.append(&mut p.names);
    }
    Ok(Part { nodes, names })
}

/// Files with several names: of each only one counts what it takes up. `ids` has for every file that may be one of
/// these what all its names have in common, and its node, whose `parent` must be right already.
///
/// The one that counts is the nearest to the root, and of several the first by its path. So the sizes of the folders are
/// the same each time, whichever thread was where when.
pub(crate) fn join_names(part: &mut Part, root: u32, mut ids: Vec<(u64, u32)>) {
    let Part { nodes, names: text } = part;
    ids.par_sort_unstable();
    for names in ids.chunk_by_mut(|a, b| a.0 == b.0).filter(|names| names.len() > 1) {
        names.sort_unstable_by(|a, b| by_place(nodes, text, root, a.1, b.1));
        // Windows brings the size in a folder up to date only for the name by which a file was opened
        let alloc = names.iter().map(|&(_, at)| nodes[at as usize].alloc).max().unwrap_or(0);
        for (i, &(_, at)) in names.iter().enumerate() {
            let n = &mut nodes[at as usize];
            n.kids = names[(i + 1) % names.len()].1;
            n.flags = (n.flags & !LINK) | SHARED | if i > 0 { LINK } else { 0 };
            n.alloc = if i > 0 { 0 } else { alloc };
        }
    }
}

/// Which of two entries is nearer to the root, or has the first path when both are equally deep.
fn by_place(nodes: &[Node], text: &[u8], root: u32, a: u32, b: u32) -> Ordering {
    // a broken file table can hold folders that no root leads to, or that lie in each other
    let deep = |id: u32| {
        let up = std::iter::successors(Some(id), |&i| nodes.get(i as usize).map(|n| n.parent));
        up.take(1 << 16).position(|i| i == root).unwrap_or(usize::MAX)
    };
    let (mut x, mut y) = (a, b);
    match deep(a).cmp(&deep(b)) {
        Ordering::Equal if deep(a) == usize::MAX => return a.cmp(&b),
        Ordering::Equal => {}
        nearer => return nearer,
    }
    while nodes[x as usize].parent != nodes[y as usize].parent {
        (x, y) = (nodes[x as usize].parent, nodes[y as usize].parent);
    }
    let name = |id: u32| {
        let n = &nodes[id as usize];
        &text[n.name as usize..][..n.name_len as usize]
    };
    name(x).cmp(name(y)).then(a.cmp(&b))
}

/// Makes a tree without a drive, for tests and invented data.
///
/// ```
/// use space::tree::{Builder, Kind};
/// let mut b = Builder::new("D:\\");
/// let photos = b.add(0, "Fotos", Kind::Folder, 0);
/// b.add(photos, "meer.jpg", Kind::File(4_000_000), 1_790_000_000);
/// let tree = b.build();
/// assert_eq!((tree.node(photos).files, tree.name(photos)), (1, "Fotos".into()));
/// ```
pub struct Builder {
    part: Part,
    path: PathBuf,
}

pub enum Kind {
    Folder,
    /// So many bytes.
    File(u64),
}

impl Builder {
    /// The root has the number 0.
    pub fn new(path: impl Into<PathBuf>) -> Builder {
        let mut part = Part::default();
        part.add(OsStr::new(""), Node { parent: NONE, ext: NONE, flags: DIR, ..Default::default() });
        Builder { part, path: path.into() }
    }

    /// Returns the number the entry has in the tree. `mtime` in seconds since 1970.
    ///
    /// # Panics
    /// When `parent` is not a folder of this tree.
    pub fn add(&mut self, parent: u32, name: &str, kind: Kind, mtime: u32) -> u32 {
        assert!(self.part.nodes[parent as usize].is_dir(), "{parent} is not a folder");
        let node = match kind {
            Kind::Folder => Node { parent, mtime, flags: DIR, ..Default::default() },
            Kind::File(size) => Node { parent, mtime, size, alloc: size, ..Default::default() },
        };
        self.part.add(OsStr::new(name), node);
        self.part.nodes.len() as u32 - 1
    }

    /// Sets some of the constants of this module.
    pub fn flag(&mut self, id: u32, flags: u8) {
        self.part.nodes[id as usize].flags |= flags & (HIDDEN | DENIED | CLOUD | JUNCTION);
    }

    pub fn build(self) -> Tree {
        Tree::build(self.part, 0, self.path)
    }
}

#[cfg(test)]
impl Tree {
    pub fn empty(&mut self, id: u32) {
        self.nodes[id as usize].alloc = 0;
    }
}

/// `a/b` with the separators of this system.
pub fn native(path: &str) -> String {
    path.replace('/', MAIN_SEPARATOR_STR)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A whole drive.
    pub const TOP: &str = if cfg!(windows) { "C:\\" } else { "/" };

    /// `a/b` on it, as the system writes it.
    pub fn on_top(rest: &str) -> PathBuf {
        format!("{TOP}{}", native(rest)).into()
    }

    /// root ─ a (x.TXT 10, sub ─ y.txt 5), b.bin 20
    pub fn sample() -> Tree {
        let mut b = Builder::new(TOP);
        let a = b.add(0, "a", Kind::Folder, 0);
        b.add(0, "b.bin", Kind::File(20), 20);
        b.add(a, "x.TXT", Kind::File(10), 10);
        let sub = b.add(a, "sub", Kind::Folder, 0);
        b.add(sub, "y.txt", Kind::File(5), 5);
        // what no folder leads to
        b.part.add(OsStr::new("lost"), Node { parent: NONE, size: 99, alloc: 99, ..Default::default() });
        b.build()
    }

    fn sums(t: &Tree, id: u32) -> (u64, u32, u32) {
        let n = t.node(id);
        (n.alloc, n.files, n.dirs)
    }

    #[test]
    fn a_record_stays_small() {
        assert_eq!(size_of::<Node>(), 56);
    }

    #[test]
    fn sums_order_and_endings() {
        let t = sample();
        assert_eq!(sums(&t, 0), (35, 3, 2));
        assert_eq!(sums(&t, 1), (15, 2, 1));
        assert_eq!(t.node(0).mtime, 20);
        assert_eq!(t.kids(0), [2, 1]);
        assert_eq!(t.path_of(5), on_top("a/sub/y.txt"));
        let txt = t.exts.iter().find(|e| e.name == ".txt").unwrap();
        assert_eq!((txt.alloc, txt.files), (15, 2));
        assert_eq!(t.files().count(), 3);
        assert_eq!((ending(b".gitignore"), ending(b"a."), ending(b"a.b.c")), (&b""[..], &b""[..], &b".c"[..]));
    }

    #[test]
    fn paths_lead_back_to_their_entry() {
        let t = sample();
        let ask = |path: PathBuf| t.find(&[path])[0];
        assert_eq!((ask(TOP.into()), ask(on_top("a/sub/y.txt")), ask(on_top("a/"))), (Some(0), Some(5), Some(1)));
        assert_eq!((ask(on_top("a/y.txt")), ask("anderswo".into()), ask(on_top("b.bin/x"))), (None, None, None));
        assert_eq!(ask(on_top("A/X.txt")), if cfg!(windows) { Some(3) } else { None });
        let mut gone = sample();
        gone.remove(&[4]);
        assert_eq!(gone.find(&[on_top("a/sub"), on_top("a")]), [None, Some(1)]);
    }

    #[test]
    fn deleting_updates_everything_above() {
        let mut t = sample();
        t.remove(&[4]);
        assert_eq!(sums(&t, 0), (30, 2, 1));
        assert_eq!(t.kids(1), [3]);
        t.remove(&[2, 2]);
        assert_eq!((sums(&t, 0), t.kids(0)), ((10, 1, 1), &[1][..]));
        t.remove(&[2]);
        assert_eq!(sums(&t, 0), (10, 1, 1));
        assert_eq!(t.exts.iter().map(|e| e.files).sum::<u32>(), 1);
        // a file, then the folder it lay in, and the other way round
        for ids in [[5, 1], [1, 5]] {
            let mut t = sample();
            t.remove(&ids);
            assert_eq!((sums(&t, 0), t.kids(0)), ((20, 1, 0), &[2][..]));
            assert_eq!(t.exts.iter().map(|e| e.files).sum::<u32>(), 1);
        }
    }

    /// Three names of one file in the root, `a` and `b`, in this order: whatever goes, what is left takes up the space.
    #[test]
    fn the_last_name_of_a_file_keeps_its_space() {
        let make = || {
            let mut b = Builder::new(TOP);
            let dirs = [b.add(0, "a", Kind::Folder, 0), b.add(0, "b", Kind::Folder, 0), 0];
            let names = dirs.map(|d| b.add(d, "eins.bin", Kind::File(100), 0));
            join_names(&mut b.part, 0, names.iter().rev().map(|&n| (7, n)).chain([(8, 0)]).collect());
            (b.build(), dirs, names)
        };
        let (t, dirs, names) = make();
        assert_eq!((sums(&t, 0).0, t.node(0).size), (100, 300));
        assert_eq!(names.map(|n| t.node(n).is(LINK)), [true, true, false]);
        for order in [[0, 1, 2], [2, 1, 0], [1, 0, 2], [0, 2, 1]] {
            let (mut t, ..) = make();
            for (gone, i) in order.into_iter().enumerate() {
                assert_eq!((sums(&t, 0).0, t.exts[0].alloc), (100, 100), "{order:?}, {gone}");
                // with its folder, where it has one of its own
                t.remove(&[if i < 2 { dirs[i] } else { names[i] }]);
            }
            assert_eq!((sums(&t, 0), t.exts[0].alloc), ((0, 0, 0), 0), "{order:?}");
        }
        let (mut t, ..) = make();
        t.remove(&dirs[..2]);
        assert_eq!((sums(&t, 0), t.node(names[2]).is(LINK)), ((100, 1, 0), false));
        // moved into another tree they still know each other
        let mut outer = sample();
        assert!(outer.replace(4, make().0));
        let find = |t: &Tree, path: &str| t.find(&[on_top(path)])[0].unwrap();
        assert_eq!(sums(&outer, 0).0, 130);
        let first = find(&outer, "a/sub/a");
        outer.remove(&[first]);
        assert_eq!((sums(&outer, 0).0, outer.node(find(&outer, "a/sub/eins.bin")).alloc), (130, 100));
    }

    /// In whatever order the threads found them.
    #[test]
    fn the_name_that_counts_is_always_the_same() {
        let count = |turn: usize| {
            let mut b = Builder::new(TOP);
            let mut names = Vec::new();
            let mut places = ["z", "b/a", "a/z", "a/b/c"];
            places.rotate_left(turn);
            for place in places {
                let dir = place.split('/').fold(0, |at, part| b.add(at, part, Kind::Folder, 0));
                names.push((7, b.add(dir, "x", Kind::File(100), 0)));
            }
            // one that nothing leads to is no place for the space, and folders within each other do not stop it
            names.push((7, b.add(names[0].1 - 1, "x", Kind::File(100), 0)));
            let ring = [b.add(0, "ring", Kind::Folder, 0), b.add(0, "ring", Kind::Folder, 0)];
            (b.part.nodes[ring[0] as usize].parent, b.part.nodes[ring[1] as usize].parent) = (ring[1], ring[0]);
            b.part.nodes[names[4].1 as usize].parent = ring[0];
            join_names(&mut b.part, 0, names);
            let mut t = b.build();
            // which one counts, and which one once that is gone
            [(); 4].map(|()| {
                let at = t.files().find_any(|&i| !t.node(i).is(LINK)).unwrap();
                let path = t.path_of(at);
                t.remove(&[at]);
                path
            })
        };
        let want = ["z/x", "a/z/x", "b/a/x", "a/b/c/x"].map(on_top);
        for turn in 0..4 {
            assert_eq!(count(turn), want, "{turn}");
        }
    }

    #[test]
    fn a_folder_can_be_read_again() {
        let mut t = sample();
        let mut b = Builder::new(on_top("a"));
        b.add(0, "new.bin", Kind::File(100), 0);
        assert!(t.replace(1, b.build()));
        assert_eq!(sums(&t, 0), (120, 2, 1));
        assert_eq!(t.kids(0), [1, 2]);
        assert_eq!(t.path_of(t.kids(1)[0]), on_top("a/new.bin"));
        assert_eq!(t.exts.iter().find(|e| e.name == ".bin").unwrap().alloc, 120);
        assert_eq!(t.files().count(), 2);
        // everything
        t.replace(t.root, sample());
        assert_eq!((sums(&t, 0), t.files().count()), ((35, 3, 2), 3));
        assert_eq!(t.path_of(t.kids(0)[0]), on_top("b.bin"));
    }

    #[test]
    fn broken_names_lead_back_to_their_file() {
        #[cfg(windows)]
        let odd: OsString = std::os::windows::ffi::OsStringExt::from_wide(&[b'a' as u16, 0xD800, 0xE9, 0xD83D, 0xDE00]);
        #[cfg(not(windows))]
        let odd: OsString = std::os::unix::ffi::OsStringExt::from_vec(b"a\xFF\xC3\xA9".to_vec());
        let mut b = Builder::new(TOP);
        b.part.add(&odd, Node { parent: 0, ..Default::default() });
        // longer than any name can be, but a server may say so
        b.part.add(OsStr::new(&"ä".repeat(40_000)), Node { parent: 0, ..Default::default() });
        let t = b.build();
        assert_eq!((t.os_name(1), t.path_of(1)), (&*odd, Path::new(TOP).join(&odd)));
        assert_eq!((t.name(2), t.find(&[t.path_of(1)])), ("".into(), vec![Some(1)]));
    }

    #[test]
    fn parts_become_one() {
        let part = |names: &[&str]| {
            let mut p = Part::default();
            names.iter().for_each(|n| p.add(OsStr::new(n), Node { parent: 0, ..Default::default() }));
            p
        };
        let mut all = gather(vec![part(&["", "a"]), part(&[]), part(&["bc", "d"])]).unwrap();
        all.nodes[0].flags = DIR;
        let t = Tree::build(all, 0, TOP.into());
        assert_eq!([1, 2, 3].map(|i| t.name(i).into_owned()), ["a", "bc", "d"]);
    }
}
