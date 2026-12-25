//! The whole folder as a tree, for size views.

use std::ffi::OsString;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use crate::pool::threads;
use crate::{Entry, Go, HardLinks, Sum, crawl};

/// One folder with its totals and its child folders, largest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub name: OsString,
    pub sum: Sum,
    pub children: Vec<Node>,
}

/// Deeper folders only count in the totals. A `Node` lies in its parent, and a tree of any depth would overflow the
/// stack when it is dropped.
const DEEPEST: u32 = 1000;

/// What a thread has found: folders with their numbers, and what lies directly in a folder.
#[derive(Default)]
struct Part {
    folders: Vec<(u32, u32, OsString)>,
    sums: Vec<(u32, Sum)>,
}

/// Builds the tree down to `depth` levels, at most 1000. The whole folder is walked once and counted as by
/// `measure`, whatever the depth.
pub fn build(folder: &Path, depth: u32, stop: &AtomicBool) -> Node {
    let seen = HardLinks::default();
    let parts = crawl(folder, stop, threads(), &Part::default, &|part: &mut Part, entry: &Entry| {
        // A thread reads one folder to its end before the next one.
        if part.sums.last().is_none_or(|(id, _)| *id != entry.within) {
            part.sums.push((entry.within, Sum::default()));
        }
        if let Some((_, sum)) = part.sums.last_mut() {
            sum.count(entry, &seen);
        }
        if entry.id != 0 {
            part.folders.push((entry.id, entry.within, entry.name.to_os_string()));
        }
        Go::Into
    });
    let count = 1 + parts.iter().map(|part| part.folders.len()).sum::<usize>();
    let name = folder.file_name().unwrap_or(folder.as_os_str()).to_os_string();
    // Every number up to `count` was given to one folder, each larger than that of its parent.
    let mut nodes: Vec<Node> =
        (0..count).map(|_| Node { name: OsString::new(), sum: Sum::default(), children: Vec::new() }).collect();
    let mut parents = vec![0u32; count];
    nodes[0].name = name;
    for part in parts {
        for (id, parent, name) in part.folders {
            nodes[id as usize].name = name;
            parents[id as usize] = parent;
        }
        for (id, sum) in part.sums {
            nodes[id as usize].sum.add(&sum);
        }
    }
    let mut levels = vec![0u32; count];
    for id in 1..count {
        levels[id] = levels[parents[id] as usize].saturating_add(1);
    }
    // From the back every folder is complete before it goes to its parent.
    while nodes.len() > 1 {
        let Some(mut node) = nodes.pop() else { break };
        let id = nodes.len();
        node.children.sort_by(|a, b| b.sum.bytes.cmp(&a.sum.bytes).then_with(|| a.name.cmp(&b.name)));
        let parent = &mut nodes[parents[id] as usize];
        parent.sum.add(&node.sum);
        if levels[id] <= depth.min(DEEPEST) {
            parent.children.push(node);
        }
    }
    let mut root = nodes.swap_remove(0);
    root.children.sort_by(|a, b| b.sum.bytes.cmp(&a.sum.bytes).then_with(|| a.name.cmp(&b.name)));
    root
}
