//! Linux: every folder and file is reached from the handle of its parent. Folders are opened with `openat2`: the
//! kernel refuses to leave the parent, to follow a link and to cross into another mount. Files are looked at and
//! removed by their name in the open folder (`statx`, `unlinkat`), which follows nothing either.
//! Needs Linux 5.8 (mount points in `statx`), see linux.md of The Cleaner: the target is 5.14.

use std::ffi::{CStr, CString, OsStr};
use std::fs::{self, OpenOptions};
use std::io;
use std::mem::MaybeUninit;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Once;

use crate::Info;

/// An open folder.
pub(crate) type Handle = OwnedFd;

/// Linux removes a file by its name in the open folder. There is no removing by handle.
pub(crate) type File = ();

/// Files are told apart by what `statx` says, so nothing has to be known about the drive.
#[derive(Default)]
pub(crate) struct Volume(());

impl Volume {
    pub(crate) fn of(_: &Handle) -> Volume {
        Volume(())
    }
}

/// Opens a folder by its path, only to be asked about and to start from. A link as the last part is not followed.
pub(crate) fn open_path(path: &Path) -> io::Result<Handle> {
    let file = OpenOptions::new().read(true).custom_flags(libc::O_PATH | libc::O_NOFOLLOW).open(path)?;
    Ok(OwnedFd::from(file))
}

/// Opens the folder once more, for listing: every descriptor has its own position in the listing.
pub(crate) fn reopen(folder: &Handle) -> io::Result<Handle> {
    open_below(folder, c".", libc::O_RDONLY | libc::O_DIRECTORY)
}

/// Opens a subfolder for listing. A link or another drive that took its place is refused.
pub(crate) fn open_folder(parent: &Handle, name: &OsStr) -> io::Result<Handle> {
    open_below(parent, &child_name(name)?, libc::O_RDONLY | libc::O_DIRECTORY)
}

/// Opens `path` relative to `dir`. It stays in `dir`, follows no link and crosses no mount point.
fn open_below(dir: &Handle, path: &CStr, flags: i32) -> io::Result<Handle> {
    // SAFETY: a plain C struct of numbers, for which zero is valid. It has no public constructor
    let mut how: libc::open_how = unsafe { std::mem::zeroed() };
    how.flags = (flags | libc::O_NOFOLLOW | libc::O_CLOEXEC) as u64;
    how.resolve =
        libc::RESOLVE_BENEATH | libc::RESOLVE_NO_SYMLINKS | libc::RESOLVE_NO_XDEV | libc::RESOLVE_NO_MAGICLINKS;
    // SAFETY: `path` ends with NUL and lives through the call, as does `how`, whose size is passed
    let fd = unsafe {
        libc::syscall(libc::SYS_openat2, dir.as_raw_fd(), path.as_ptr(), &raw const how, size_of::<libc::open_how>())
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: openat2 succeeded, so the descriptor is new and owned by nobody else
    Ok(unsafe { OwnedFd::from_raw_fd(fd as RawFd) })
}

/// The name of one child as a C string. Names that are not one plain component are refused.
fn child_name(name: &OsStr) -> io::Result<CString> {
    let bytes = name.as_bytes();
    if matches!(bytes, b"" | b"." | b"..") || bytes.contains(&b'/') {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a plain name"));
    }
    Ok(CString::new(bytes)?)
}

/// What the kernel says about `name` in `dir`, or about `dir` itself when the name is empty. Links are not followed,
/// and nothing is mounted by asking.
fn ask(dir: RawFd, name: &CStr) -> io::Result<libc::statx> {
    let flags = libc::AT_SYMLINK_NOFOLLOW | libc::AT_NO_AUTOMOUNT | libc::AT_EMPTY_PATH;
    let mut found = MaybeUninit::<libc::statx>::uninit();
    // SAFETY: `name` ends with NUL, and statx writes the whole struct when it succeeds
    unsafe {
        if libc::statx(dir, name.as_ptr(), flags, libc::STATX_BASIC_STATS, found.as_mut_ptr()) != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(found.assume_init())
    }
}

fn file_id(found: &libc::statx) -> (u64, u64) {
    (u64::from(found.stx_dev_major) << 32 | u64::from(found.stx_dev_minor), found.stx_ino)
}

fn info_of(found: &libc::statx) -> Info {
    let kind = u32::from(found.stx_mode) & libc::S_IFMT;
    let folder = kind == libc::S_IFDIR;
    Info {
        folder,
        link: kind == libc::S_IFLNK,
        special: !matches!(kind, libc::S_IFDIR | libc::S_IFREG | libc::S_IFLNK),
        cloud: false,
        remote: false,
        readonly: found.stx_mode & 0o222 == 0,
        bytes: found.stx_size,
        on_disk: found.stx_blocks * 512,
        modified: found.stx_mtime.tv_sec.max(0),
        touched: found.stx_mtime.tv_sec.max(found.stx_ctime.tv_sec),
        file: (!folder && found.stx_nlink > 1).then(|| file_id(found)),
        names: found.stx_nlink.into(),
        ..Info::default()
    }
}

/// The same for a child. Another drive mounted there stands for another place, as a link does.
fn child_info(dir: RawFd, name: &CStr) -> io::Result<Info> {
    let found = ask(dir, name)?;
    let mounted = is_mount(&found);
    let info = info_of(&found);
    Ok(Info { link: info.link || mounted, mounted, ..info })
}

fn is_mount(found: &libc::statx) -> bool {
    found.stx_attributes & libc::STATX_ATTR_MOUNT_ROOT as u64 != 0
}

/// Whether the folder is the root of a drive, wherever that is mounted.
pub(crate) fn is_root(handle: &Handle) -> io::Result<bool> {
    ask(handle.as_raw_fd(), c"").map(|found| is_mount(&found))
}

pub(crate) fn info(handle: &Handle) -> io::Result<Info> {
    ask(handle.as_raw_fd(), c"").map(|found| info_of(&found))
}

/// The path of an open folder as the kernel resolves it. Refused when it does not lead there, as for a folder that
/// was removed: the kernel then names it with an ending of its own.
pub(crate) fn real_path(handle: &Handle) -> io::Result<PathBuf> {
    let path = fs::read_link(format!("/proc/self/fd/{}", handle.as_raw_fd()))?;
    let there = ask(libc::AT_FDCWD, &CString::new(path.as_os_str().as_bytes())?)?;
    if file_id(&there) == file_id(&ask(handle.as_raw_fd(), c"")?) {
        Ok(path)
    } else {
        Err(io::ErrorKind::NotFound.into())
    }
}

/// An open listing, closed at the end.
struct Stream(*mut libc::DIR);

impl Drop for Stream {
    fn drop(&mut self) {
        // SAFETY: the stream was opened by fdopendir and is not used again
        unsafe { libc::closedir(self.0) };
    }
}

/// Lists a folder, each child with what the kernel says about it, or with `None` when it says nothing. Goes on as
/// long as `each` returns true.
pub(crate) fn list(dir: &Handle, _: &Volume, each: &mut dyn FnMut(&OsStr, Option<&Info>) -> bool) -> io::Result<()> {
    use std::os::fd::IntoRawFd;
    let copy = dir.try_clone()?;
    // SAFETY: the descriptor is open. When this succeeds, it belongs to the stream
    let stream = unsafe { libc::fdopendir(copy.as_raw_fd()) };
    if stream.is_null() {
        return Err(io::Error::last_os_error());
    }
    let _ = copy.into_raw_fd();
    let stream = Stream(stream);
    loop {
        // SAFETY: the place of errno is valid for this thread. readdir reports an error only there
        unsafe { *libc::__errno_location() = 0 };
        // SAFETY: the stream is open
        let entry = unsafe { libc::readdir64(stream.0) };
        if entry.is_null() {
            let error = io::Error::last_os_error();
            return if error.raw_os_error() == Some(0) { Ok(()) } else { Err(error) };
        }
        // SAFETY: the entry is valid until the next readdir, and its name ends with NUL
        let name = unsafe { CStr::from_ptr((&raw const (*entry).d_name).cast()) };
        if name == c"." || name == c".." {
            continue;
        }
        let info = match child_info(dir.as_raw_fd(), name) {
            // Gone since the kernel put it on the list.
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            other => other.ok(),
        };
        if !each(OsStr::from_bytes(name.to_bytes()), info.as_ref()) {
            return Ok(());
        }
    }
}

/// A file as it is now, right before it is removed.
pub(crate) fn look(parent: &Handle, name: &OsStr) -> io::Result<(File, Info)> {
    child_info(parent.as_raw_fd(), &child_name(name)?).map(|info| ((), info))
}

/// Where the file is now, by its handle.
pub(crate) fn path_of(parent: &Handle, name: &OsStr, _: File) -> io::Result<PathBuf> {
    real_path(&open_below(parent, &child_name(name)?, libc::O_PATH)?)
}

pub(crate) fn delete_file(parent: &Handle, name: &OsStr, _: File) -> io::Result<()> {
    unlink(parent, name, 0)
}

/// Removes a folder that is empty.
pub(crate) fn delete_folder(parent: &Handle, name: &OsStr, _: Handle) -> io::Result<()> {
    unlink(parent, name, libc::AT_REMOVEDIR)
}

fn unlink(parent: &Handle, name: &OsStr, flags: i32) -> io::Result<()> {
    let name = child_name(name)?;
    // SAFETY: `name` ends with NUL and lives through the call, the folder is open
    if unsafe { libc::unlinkat(parent.as_raw_fd(), name.as_ptr(), flags) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// Removes the folder a place stands for, if it is empty: from its parent, by the name it has now.
pub(crate) fn delete_place(place: Handle) -> io::Result<()> {
    let path = real_path(&place)?;
    let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(io::ErrorKind::PermissionDenied.into());
    };
    let parent = open_path(parent)?;
    if file_id(&ask(parent.as_raw_fd(), &child_name(name)?)?) != file_id(&ask(place.as_raw_fd(), c"")?) {
        return Err(io::Error::other("moved meanwhile"));
    }
    delete_folder(&parent, name, place)
}

/// Removal holds a folder open for every level. Many systems allow a program 1024 handles and more on request, so
/// that old programs keep working. Asked for once, as the runtime of Go does.
pub(crate) fn allow_many_handles() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let mut limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
        // SAFETY: both calls get a valid struct. When they fail, the limit stays as it is
        unsafe {
            if libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) == 0 && limit.rlim_cur < limit.rlim_max {
                limit.rlim_cur = limit.rlim_max;
                libc::setrlimit(libc::RLIMIT_NOFILE, &limit);
            }
        }
    });
}
