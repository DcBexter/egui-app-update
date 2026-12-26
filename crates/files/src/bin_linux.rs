//! The trash of Linux desktops, by the specification of freedesktop.org: the file moves into `files`, and a note in
//! `info` says where it was. Everything goes through open folders, so nothing depends on a path staying what it was.
//!
//! A file never leaves its drive: copying it would lose its owner and its times, and take long. So it goes into the
//! trash of the user when that is on the same drive, otherwise into the one at the root of its drive. Where neither
//! can be had, it stays.

use std::ffi::{CStr, CString, OsStr};
use std::fmt::Write as _;
use std::fs::{self, File as StdFile};
use std::io::{self, Write as _};
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::pool::{POOL, Pool};
use crate::sys::{self, File, Handle, ask, child_name, file_id, open_below};

/// Runs what puts files into the bin. Any thread can do that, and moving within a drive is quick.
pub(crate) fn run(work: &(dyn Fn(&'static Pool) + Sync)) {
    work(&POOL);
}

/// The way from one folder into the trash of its drive.
pub(crate) struct Bin {
    files: Handle,
    info: Handle,
    /// The folder, as the notes name it: from the root of the drive, or in full in the trash of the user.
    folder: PathBuf,
}

impl Bin {
    /// `path` is where the folder is.
    pub(crate) fn open(folder: &Handle, path: &Path) -> io::Result<Bin> {
        let here = drive(folder)?;
        let bin = Bin::of_user(&here, path).or_else(|_| {
            let root = path.ancestors().find(|p| {
                CString::new(p.as_os_str().as_bytes())
                    .is_ok_and(|p| ask(libc::AT_FDCWD, &p).is_ok_and(|found| sys::is_mount(&found)))
            });
            let root = root.ok_or_else(|| io::Error::other("no root"))?;
            let top = sys::open_path(root)?;
            if drive(&top)? != here {
                return Err(io::Error::other("another drive"));
            }
            Bin::at_root(&top, path.strip_prefix(root).unwrap_or(path))
        });
        // The files are there, whatever is missing here.
        bin.map_err(|e| if e.kind() == io::ErrorKind::NotFound { io::Error::other(e) } else { e })
    }

    fn of_user(here: &Drive, path: &Path) -> io::Result<Bin> {
        let own = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
        let home = || Some(std::env::home_dir()?.join(".local/share"));
        // An empty variable would lead to wherever the program was started.
        let full = |data: &PathBuf| data.is_absolute();
        let data = own.filter(full).or_else(|| home().filter(full)).ok_or(io::ErrorKind::NotFound)?;
        fs::create_dir_all(&data)?;
        // Links on the way are the user's own doing. The trash itself must be a folder.
        let data = StdFile::open(data)?.into();
        if drive(&data)? != *here {
            return Err(io::Error::other("another drive"));
        }
        Bin::inside(&own_folder(&data, c"Trash")?, path)
    }

    /// Everybody can create something at the root of some drives. So the trash there has to be a folder, not a link,
    /// and belong to the user.
    fn at_root(top: &Handle, path: &Path) -> io::Result<Bin> {
        // SAFETY: only returns a number
        let user = unsafe { libc::geteuid() };
        let shared = ask(top.as_raw_fd(), c".Trash").and_then(|found| {
            // Without the sticky bit others could exchange the folders in it.
            if u32::from(found.stx_mode) & libc::S_ISVTX == 0 {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            let shared = open_below(top, c".Trash", libc::O_RDONLY | libc::O_DIRECTORY)?;
            own_folder(&shared, &CString::new(user.to_string())?)
        });
        let trash = shared.or_else(|_| own_folder(top, &CString::new(format!(".Trash-{user}"))?))?;
        Bin::inside(&trash, path)
    }

    fn inside(trash: &Handle, folder: &Path) -> io::Result<Bin> {
        let (files, info) = (own_folder(trash, c"files")?, own_folder(trash, c"info")?);
        Ok(Bin { files, info, folder: folder.to_path_buf() })
    }

    /// Moves a file of `folder` into the trash, or a folder with all that is in it. `file` is the one that was checked.
    pub(crate) fn take(&self, folder: &Handle, name: &OsStr, file: File) -> io::Result<()> {
        let from = child_name(name)?;
        // Held open, because on FAT a file keeps its number only as long as somebody knows it.
        let held = open_below(folder, &from, libc::O_PATH)?;
        if file_id(&ask(held.as_raw_fd(), c"")?) != file {
            return Err(io::Error::other("exchanged meanwhile"));
        }
        let (to, note) = self.note(name)?;
        let moved = rename(folder, &from, &self.files, &to).and_then(|()| {
            let there = file_id(&ask(self.files.as_raw_fd(), &to)?);
            if there == file_id(&ask(held.as_raw_fd(), c"")?) {
                return Ok(());
            }
            // Somebody put another file under this name at the last moment.
            rename(&self.files, &to, folder, &from)?;
            Err(io::Error::other("exchanged meanwhile"))
        });
        if moved.is_err() {
            let _ = sys::unlink(&self.info, OsStr::from_bytes(note.to_bytes()), 0);
        }
        moved
    }

    /// Writes where the file was, and so reserves a name in the trash. Returns it and the name of the note.
    fn note(&self, name: &OsStr) -> io::Result<(CString, CString)> {
        let text = format!(
            "[Trash Info]\nPath={}\nDeletionDate={}\n",
            encoded(self.folder.join(name).as_os_str().as_bytes()),
            now()
        );
        let short: String = name.to_string_lossy().chars().take(40).collect();
        let mut to = child_name(name)?;
        for _ in 0..100 {
            let note = [to.to_bytes(), b".trashinfo"].concat();
            let note = CString::new(note)?;
            let flags = libc::O_CREAT | libc::O_EXCL | libc::O_WRONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
            // SAFETY: `note` ends with NUL and lives through the call, the folder is open
            let fd = unsafe { libc::openat(self.info.as_raw_fd(), note.as_ptr(), flags, 0o600) };
            let error = match fd {
                0.. => {
                    // SAFETY: openat succeeded, so the descriptor is new and owned by nobody else
                    let written = unsafe { StdFile::from_raw_fd(fd) }.write_all(text.as_bytes());
                    // A file without a note may be left from another program. Its name is not free either.
                    if written.is_ok() && ask(self.files.as_raw_fd(), &to).is_err() {
                        return Ok((to, note));
                    }
                    let _ = sys::unlink(&self.info, OsStr::from_bytes(note.to_bytes()), 0);
                    written.err()
                }
                _ => Some(io::Error::last_os_error()),
            };
            // Taken, or together with the ending too long: another name does it.
            match error {
                Some(e) if !matches!(e.kind(), io::ErrorKind::AlreadyExists | io::ErrorKind::InvalidFilename) => {
                    return Err(if e.kind() == io::ErrorKind::NotFound { io::Error::other(e) } else { e });
                }
                _ => {}
            }
            let unique = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_nanos());
            to = CString::new(format!("{short}.{unique:x}"))?;
        }
        Err(io::ErrorKind::AlreadyExists.into())
    }
}

/// Moves a file to a name nobody has.
fn rename(from: &Handle, name: &CStr, to: &Handle, new: &CStr) -> io::Result<()> {
    let (from, to): (RawFd, RawFd) = (from.as_raw_fd(), to.as_raw_fd());
    // SAFETY: both names end with NUL and live through the call, both folders are open
    let done = |flags| match unsafe { libc::renameat2(from, name.as_ptr(), to, new.as_ptr(), flags) } {
        0 => Ok(()),
        _ => Err(io::Error::last_os_error()),
    };
    match done(libc::RENAME_NOREPLACE) {
        // NFS and some others cannot promise that. The note reserved the name, and nothing had it just now.
        Err(e) if e.raw_os_error() == Some(libc::EINVAL) && ask(to, new).is_err() => done(0),
        moved => moved,
    }
}

/// Opens a folder inside `dir`, and creates it if it is missing. It has to belong to the user and be no link.
fn own_folder(dir: &Handle, name: &CStr) -> io::Result<Handle> {
    // SAFETY: `name` ends with NUL and lives through the call. Whether this works shows when it is opened
    unsafe { libc::mkdirat(dir.as_raw_fd(), name.as_ptr(), 0o700) };
    let folder = open_below(dir, name, libc::O_RDONLY | libc::O_DIRECTORY)?;
    // SAFETY: only returns a number
    if ask(folder.as_raw_fd(), c"")?.stx_uid == unsafe { libc::geteuid() } {
        Ok(folder)
    } else {
        Err(io::ErrorKind::PermissionDenied.into())
    }
}

/// Mount and file system. Only when both are the same can a file be moved.
type Drive = (u64, u64);

fn drive(folder: &Handle) -> io::Result<Drive> {
    ask(folder.as_raw_fd(), c"").map(|found| (found.stx_mnt_id, file_id(&found).0))
}

/// As in the address of a web page, but with the separators of the path.
fn encoded(path: &[u8]) -> String {
    let mut text = String::with_capacity(path.len());
    for &byte in path {
        match byte {
            b'/' | b'-' | b'_' | b'.' | b'~' | b'0'..=b'9' | b'A'..=b'Z' | b'a'..=b'z' => text.push(char::from(byte)),
            _ => _ = write!(text, "%{byte:02X}"),
        }
    }
    text
}

/// The local time, as the specification wants it.
fn now() -> String {
    // SAFETY: a plain C struct of numbers and a pointer, for which zero is valid. Both calls get valid memory
    let t = unsafe {
        let mut t: libc::tm = std::mem::zeroed();
        let seconds = libc::time(std::ptr::null_mut());
        libc::localtime_r(&seconds, &mut t);
        t
    };
    let (year, month) = (t.tm_year + 1900, t.tm_mon + 1);
    format!("{year:04}-{month:02}-{:02}T{:02}:{:02}:{:02}", t.tm_mday, t.tm_hour, t.tm_min, t.tm_sec)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Scratch(PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn scratch(name: &str) -> (Scratch, Handle) {
        let dir = std::env::temp_dir().join(format!("files-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("home")).unwrap();
        let top = sys::reopen(&sys::open_path(&dir).unwrap()).unwrap();
        (Scratch(dir), top)
    }

    fn trash_name() -> String {
        // SAFETY: only returns a number
        format!(".Trash-{}", unsafe { libc::geteuid() })
    }

    /// Files with one name from everywhere, a name too long for its note, and one with every kind of character.
    #[test]
    fn files_and_notes() {
        let (dir, top) = scratch("trash");
        let bin = Bin::at_root(&top, Path::new("a b")).unwrap();
        let long = "ä".repeat(125);
        for (round, name) in ["same", "same", "same", &long, "100% ä\n"].iter().enumerate() {
            fs::write(dir.0.join(name), round.to_string()).unwrap();
            let (file, _) = sys::look(&top, OsStr::new(name)).unwrap();
            bin.take(&top, OsStr::new(name), file).unwrap();
            assert!(!dir.0.join(name).exists());
        }
        let trash = dir.0.join(trash_name());
        let mut contents = Vec::new();
        for file in fs::read_dir(trash.join("files")).unwrap() {
            let file = file.unwrap();
            let name = file.file_name().into_string().unwrap();
            let note = fs::read_to_string(trash.join("info").join(format!("{name}.trashinfo"))).unwrap();
            let path = note.strip_prefix("[Trash Info]\nPath=a%20b/").unwrap().split('\n').next().unwrap().to_string();
            assert_eq!(note.lines().last().unwrap().len(), "DeletionDate=2026-12-25T12:00:00".len());
            contents.push((fs::read_to_string(file.path()).unwrap(), path));
        }
        contents.sort();
        let expected = ["same", "same", "same", &"%C3%A4".repeat(125), "100%25%20%C3%A4%0A"];
        assert_eq!(contents.iter().map(|(_, path)| path.as_str()).collect::<Vec<_>>(), expected);
        assert_eq!(fs::read_dir(trash.join("info")).unwrap().count(), 5);
    }

    /// A stick may come with a trash that leads into the start folder of the user.
    #[test]
    fn a_planted_trash_is_refused() {
        let (dir, top) = scratch("planted");
        let trash = dir.0.join(trash_name());
        std::os::unix::fs::symlink(dir.0.join("home"), &trash).unwrap();
        assert!(Bin::at_root(&top, Path::new("x")).is_err());
        fs::remove_file(&trash).unwrap();
        fs::create_dir(&trash).unwrap();
        std::os::unix::fs::symlink(dir.0.join("home"), trash.join("files")).unwrap();
        assert!(Bin::at_root(&top, Path::new("x")).is_err());
        assert_eq!(fs::read_dir(dir.0.join("home")).unwrap().count(), 0);
    }

    /// Another file took the name after the check: it goes back, and no note stays.
    #[test]
    fn exchanged_files_stay() {
        let (dir, top) = scratch("exchanged");
        let bin = Bin::at_root(&top, Path::new("")).unwrap();
        fs::write(dir.0.join("old"), b"old").unwrap();
        fs::write(dir.0.join("new"), b"new").unwrap();
        let (old, _) = sys::look(&top, OsStr::new("old")).unwrap();
        fs::rename(dir.0.join("new"), dir.0.join("old")).unwrap();
        assert!(bin.take(&top, OsStr::new("old"), old).is_err());
        assert_eq!(fs::read(dir.0.join("old")).unwrap(), b"new");
        let trash = dir.0.join(trash_name());
        assert_eq!(fs::read_dir(trash.join("files")).unwrap().count(), 0);
        assert_eq!(fs::read_dir(trash.join("info")).unwrap().count(), 0);
    }
}
