//! The whole folder as a tree, for size views. Built on one `walk`, so it never follows links.

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use crate::{Sum, sums_by_folder};

/// One folder with its totals and its child folders, largest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub name: OsString,
    pub sum: Sum,
    pub children: Vec<Node>,
}

/// Builds the tree down to `depth` levels. The whole folder is walked once, not once per level.
/// Recursion goes only as deep as `depth`, which the caller chooses.
pub fn build(folder: &Path, depth: u32, stop: &AtomicBool) -> Node {
    let (sums, kids) = sums_by_folder(folder, stop);
    node(folder, depth, &sums, &kids)
}

fn node(path: &Path, depth: u32, sums: &HashMap<PathBuf, Sum>, kids: &HashMap<PathBuf, Vec<PathBuf>>) -> Node {
    let name = path.file_name().unwrap_or(path.as_os_str()).to_os_string();
    let sum = sums.get(path).copied().unwrap_or_default();
    let mut children: Vec<Node> = match (depth, kids.get(path)) {
        (0, _) | (_, None) => Vec::new(),
        (_, Some(list)) => list.iter().map(|child| node(child, depth - 1, sums, kids)).collect(),
    };
    children.sort_by_key(|c| std::cmp::Reverse(c.sum.bytes));
    Node { name, sum, children }
}
