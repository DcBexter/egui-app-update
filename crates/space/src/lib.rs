//! What takes up the space on a drive: reads drives and folders, keeps them as a tree, searches it, finds duplicates and
//! draws it as a map of tiles. Only data, nothing here opens a window, and nothing deletes: [`Action`] says what a person
//! asked for, and the program does it. The views are `space-window` and `space-terminal`, both on a [`Session`].
//!
//! ```no_run
//! let found = space::scan::scan("D:\\".as_ref(), space::scan::is_admin(), &Default::default())?;
//! let query = space::search::Query::new("*.mp4");
//! let largest = space::search::files(&found.tree, &query, None, Default::default(), 20);
//! for id in largest.ids {
//!     println!("{}  {}", space::text::bytes(found.tree.node(id).alloc), found.tree.path_of(id).display());
//! }
//! # Ok::<(), String>(())
//! ```

pub mod dups;
pub mod map;
#[cfg(windows)]
mod mft;
pub mod scan;
pub mod search;
mod session;
#[cfg_attr(windows, path = "sys_windows.rs")]
#[cfg_attr(target_os = "linux", path = "sys_linux.rs")]
mod sys;
pub mod text;
pub mod tree;
mod walk;

pub use files::Way;
pub use session::*;
