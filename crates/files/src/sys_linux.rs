//! Linux: every folder and file is reached from the handle of its parent with `openat2`. The kernel refuses to leave
//! that folder (RESOLVE_BENEATH), to follow a link (RESOLVE_NO_SYMLINKS), to cross a mount point (RESOLVE_NO_XDEV)
//! and to use magic links such as /proc/self/fd. Deleting goes through `unlinkat` on the held parent.
//! Needs Linux 5.6 or later (openat2); the target is glibc 2.34 with kernel 5.14, see linux.md.

use std::ffi::{CStr, CString, OsStr};
use std::fs::{self, OpenOptions};
use std::io;
use std::mem::MaybeUninit;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use crate::Info;

/// A folder or file that is open. Folders are open for listing, files as `O_PATH` handles.
pub(crate) type Handle = OwnedFd;

const RESOLVE_NO_XDEV: u64 = 0x01;
const RESOLVE_NO_MAGICLINKS: u64 = 0x02;
const RESOLVE_NO_SYMLINKS: u64 = 0x04;
const RESOLVE_BENEATH: u64 = 0x08;
/// Every open below a held folder stays in it, follows no link and crosses no mount point.
const CONFINED: u64 = RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS | RESOLVE_NO_XDEV | RESOLVE_NO_MAGICLINKS;

/// `struct open_how` of `openat2(2)`.
#[repr(C)]
struct OpenHow {
    flags: u64,
    mode: u64,
    resolve: u64,
}

/// The name of one child as a C string. Names that are not one plain component are refused.
fn child_name(name: &OsStr) -> io::Result<CString> {
    let bytes = name.as_bytes();
    if bytes.is_empty() || bytes == b"." || bytes == b".." || bytes.contains(&b'/') {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a plain name"));
    }
    CString::new(bytes).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "name with NUL"))
}

/// Opens `path` relative to `dir`, confined as described above.
fn openat2(dir: RawFd, path: &CStr, flags: i32) -> io::Result<OwnedFd> {
    let how = OpenHow { flags: flags as u64, mode: 0, resolve: CONFINED };
    // SAFETY: `path` is NUL-terminated and lives through the call; `how` has the size passed. The returned descriptor
    // is new and owned by nobody else.
    let fd = unsafe {
        libc::syscall(
            libc::SYS_openat2,
            dir as libc::c_long,
            path.as_ptr() as libc::c_long,
            &how as *const OpenHow as libc::c_long,
            size_of::<OpenHow>() as libc::c_long,
        )
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a successful openat2 returns a new descriptor
    Ok(unsafe { OwnedFd::from_raw_fd(fd as RawFd) })
}

/// The place of a removal, opened by its path. The last part is not followed when it is a link.
pub(crate) fn open_place(path: &Path) -> io::Result<Handle> {
    let file = OpenOptions::new().read(true).custom_flags(libc::O_PATH | libc::O_NOFOLLOW).open(path)?;
    Ok(OwnedFd::from(file))
}

/// Opens the folder of `place` once more, for listing: every descriptor has its own position in the listing.
pub(crate) fn reopen(place: &Handle) -> io::Result<Handle> {
    openat2(place.as_raw_fd(), c".", libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
}

/// The path of an open file or folder as the kernel resolves it. Refused when it no longer leads there: the kernel
/// then names a removed folder with an ending of its own.
pub(crate) fn real_path(handle: &Handle) -> io::Result<PathBuf> {
    let path = fs::read_link(format!("/proc/self/fd/{}", handle.as_raw_fd()))?;
    let (there, here) = (fs::symlink_metadata(&path)?, fs::File::from(handle.try_clone()?).metadata()?);
    if (there.dev(), there.ino()) == (here.dev(), here.ino()) {
        Ok(path)
    } else {
        Err(io::Error::from(io::ErrorKind::NotFound))
    }
}

/// Opens one child of `parent` without following it. A link is opened itself and then reported as one.
pub(crate) fn open_entry(parent: &Handle, name: &OsStr) -> io::Result<Handle> {
    let name = child_name(name)?;
    openat2(parent.as_raw_fd(), &name, libc::O_PATH | libc::O_NOFOLLOW | libc::O_CLOEXEC)
}

/// Turns the handle of a folder from `open_entry` into one that can be listed: the folder is opened again through
/// its own handle, confined the same way. A file or link cannot be listed and gets an error.
pub(crate) fn listable(handle: Handle) -> io::Result<Handle> {
    reopen(&handle)
}

/// What the handle says about its file or folder right now. `fstat` on an `O_PATH` handle does not follow links.
pub(crate) fn info(handle: &Handle) -> io::Result<Info> {
    let mut stat = MaybeUninit::<libc::stat>::uninit();
    // SAFETY: fstat writes the whole struct when it succeeds; the descriptor is open
    if unsafe { libc::fstat(handle.as_raw_fd(), stat.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: fstat succeeded, so the struct is initialised
    let stat = unsafe { stat.assume_init() };
    let kind = stat.st_mode & libc::S_IFMT;
    Ok(Info {
        folder: kind == libc::S_IFDIR,
        link: kind == libc::S_IFLNK,
        readonly: stat.st_mode & 0o222 == 0,
        bytes: stat.st_size.max(0) as u64,
        on_disk: stat.st_blocks.max(0) as u64 * 512,
        modified: stat.st_mtime.max(0),
    })
}

/// Lists the names in a folder. A copy of the descriptor is read, so the handle keeps its place.
/// False when the folder cannot be read.
pub(crate) fn names(dir: &Handle, each: &mut dyn FnMut(&OsStr)) -> bool {
    // SAFETY: F_DUPFD_CLOEXEC returns a new descriptor or -1
    let copy = unsafe { libc::fcntl(dir.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 0) };
    if copy < 0 {
        return false;
    }
    // SAFETY: `copy` is a directory descriptor; fdopendir takes it over, closedir closes it
    let stream = unsafe { libc::fdopendir(copy) };
    if stream.is_null() {
        // SAFETY: fdopendir failed, so `copy` is still ours to close
        unsafe { libc::close(copy) };
        return false;
    }
    loop {
        // SAFETY: the stream is open until closedir below
        let entry = unsafe { libc::readdir(stream) };
        if entry.is_null() {
            break;
        }
        // SAFETY: readdir returned a live entry whose name is NUL-terminated
        let name = unsafe { CStr::from_ptr((*entry).d_name.as_ptr()) }.to_bytes();
        if name != b"." && name != b".." {
            each(OsStr::from_bytes(name));
        }
    }
    // SAFETY: the stream is open and not used after this
    unsafe { libc::closedir(stream) };
    true
}

/// Deletes the child `name` of `parent`. The name is resolved in the held folder only; a folder goes only when empty.
pub(crate) fn delete(parent: &Handle, name: &OsStr, _child: &Handle, folder: bool) -> io::Result<()> {
    let name = child_name(name)?;
    let flags = if folder { libc::AT_REMOVEDIR } else { 0 };
    // SAFETY: `name` is NUL-terminated and lives through the call; the parent descriptor is open
    if unsafe { libc::unlinkat(parent.as_raw_fd(), name.as_ptr(), flags) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}
