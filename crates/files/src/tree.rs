//! The whole folder as a tree, for size views. Built on `walk`, so it never follows links.

use std::ffi::OsString;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use crate::{Sum, measure};

/// One folder with its totals and its child folders, largest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub name: OsString,
    pub sum: Sum,
    pub children: Vec<Node>,
}

/// Builds the tree down to `depth` levels. Each level is measured with `measure`.
pub fn build(folder: &Path, depth: u32, stop: &AtomicBool) -> Node {
    let name = folder.file_name().unwrap_or(folder.as_os_str()).to_os_string();
    let sum = measure(folder, stop);
    let mut children = Vec::new();
    if let (true, Ok(read)) = (depth > 0, std::fs::read_dir(folder)) {
        for item in read.flatten() {
            if item.file_type().is_ok_and(|t| t.is_dir()) {
                children.push(build(&item.path(), depth - 1, stop));
            }
        }
    }
    children.sort_by_key(|c| std::cmp::Reverse(c.sum.bytes));
    Node { name, sum, children }
}
