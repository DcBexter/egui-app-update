//! Windows: folders are listed and changed through handles. Only the root is opened by its full path. Every other
//! folder and file is opened relative to the handle of its parent with NtCreateFile and never follows a reparse point
//! (junction, symlink), so a link swapped in below a folder cannot lead the call somewhere else.
//! Listing takes one NtQueryDirectoryFile call per 64 KiB batch, which carries size, time and attributes too.

use std::cell::RefCell;
use std::ffi::{OsStr, OsString};
use std::fs::OpenOptions;
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use windows_sys::Wdk::Foundation::OBJECT_ATTRIBUTES;
use windows_sys::Wdk::Storage::FileSystem::{
    FILE_BASIC_INFORMATION, FILE_COMPRESSION_INFORMATION, FILE_DIRECTORY_FILE, FILE_ID_FULL_DIR_INFORMATION,
    FILE_INFORMATION_CLASS, FILE_NON_DIRECTORY_FILE, FILE_OPEN, FILE_OPEN_REPARSE_POINT, FILE_STANDARD_INFORMATION,
    FILE_SYNCHRONOUS_IO_NONALERT, FileBasicInformation, FileCompressionInformation, FileIdFullDirectoryInformation,
    FileStandardInformation, NtCreateFile, NtQueryDirectoryFile, NtQueryInformationFile,
};
use windows_sys::Win32::Foundation::{
    STATUS_ACCESS_DENIED, STATUS_DIRECTORY_NOT_EMPTY, STATUS_NO_MORE_FILES, STATUS_NO_SUCH_FILE,
    STATUS_OBJECT_NAME_NOT_FOUND, STATUS_OBJECT_PATH_NOT_FOUND, STATUS_SHARING_VIOLATION, STATUS_SUCCESS,
    UNICODE_STRING,
};
use windows_sys::Win32::Storage::FileSystem::{
    DELETE, FILE_ATTRIBUTE_COMPRESSED, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_ATTRIBUTE_SPARSE_FILE, FILE_DISPOSITION_FLAG_DELETE, FILE_DISPOSITION_INFO_EX, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_LIST_DIRECTORY, FILE_NAME_NORMALIZED, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE,
    FILE_SHARE_READ, FILE_SHARE_WRITE, FileDispositionInfoEx, GetFinalPathNameByHandleW, SYNCHRONIZE,
    SetFileInformationByHandle, VOLUME_NAME_DOS,
};
use windows_sys::Win32::System::IO::IO_STATUS_BLOCK;

use crate::{Entry, Go, Info, lost};

/// A folder or file that is open.
pub(crate) type Handle = OwnedHandle;

/// Listing buffer per thread. Eight-byte aligned, as the entries want it.
const BUFFER: usize = 64 << 10;

thread_local! {
    static BUF: RefCell<Vec<u64>> = RefCell::new(vec![0; BUFFER / 8]);
}

/// A folder waiting to be read by `measure` or `walk`: its path, its name, and the handle of its parent.
/// The root has no parent and is opened by its path.
pub(crate) struct Pending {
    path: PathBuf,
    name: OsString,
    parent: Option<Arc<OwnedHandle>>,
}

pub(crate) fn root(folder: &Path) -> Pending {
    Pending { path: folder.to_path_buf(), name: OsString::new(), parent: None }
}

/// Lists one folder for `measure` and `walk`, and reports every child with what the listing says about it.
/// Folders that are not links go on to `found`. A folder that cannot be opened is reported as lost.
pub(crate) fn read<S>(
    item: Pending,
    stop: &AtomicBool,
    state: &mut S,
    each: &(dyn Fn(&mut S, &Entry) -> Go + Sync),
    found: &mut Vec<Pending>,
) {
    let opened = match &item.parent {
        Some(parent) => {
            open_at(parent, &item.name, FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES | SYNCHRONIZE, FILE_DIRECTORY_FILE)
        }
        None => open_root(&item.path),
    };
    let dir = match opened {
        Ok(dir) => Arc::new(dir),
        Err(_) => {
            let (folder, name) = match item.path.parent() {
                Some(parent) => (parent, item.path.file_name().unwrap_or(OsStr::new(""))),
                None => (item.path.as_path(), OsStr::new("")),
            };
            each(state, &lost(folder, name));
            return;
        }
    };
    // One text buffer per folder, reused for every name in it: most names are plain UTF-16 and need no allocation.
    let mut text = String::new();
    let mut exact = OsString::new();
    let complete = BUF.with_borrow_mut(|buf| {
        listing(&dir, buf, |e, name| {
            if stop.load(Relaxed) || is_dot(name) {
                return;
            }
            let shown = name_of(name, &mut text, &mut exact);
            let attrs = e.FileAttributes;
            let is_folder = attrs & FILE_ATTRIBUTE_DIRECTORY != 0;
            let is_link = attrs & FILE_ATTRIBUTE_REPARSE_POINT != 0;
            let mut on_disk = e.AllocationSize.max(0) as u64;
            // Compressed and sparse files: the listing does not say what they really take up.
            if !is_folder && !is_link && attrs & (FILE_ATTRIBUTE_COMPRESSED | FILE_ATTRIBUTE_SPARSE_FILE) != 0 {
                on_disk = packed_size(&dir, shown).unwrap_or(on_disk);
            }
            let entry = Entry {
                folder: &item.path,
                name: shown,
                is_folder,
                is_link,
                bytes: e.EndOfFile.max(0) as u64,
                on_disk,
                modified: unix_seconds(e.LastWriteTime),
                denied: false,
                lost: false,
                inode: None,
            };
            match each(state, &entry) {
                Go::Stop => stop.store(true, Relaxed),
                Go::Into if is_folder && !is_link => found.push(Pending {
                    path: item.path.join(shown),
                    name: shown.to_os_string(),
                    parent: Some(dir.clone()),
                }),
                _ => {}
            }
        })
    });
    if !complete {
        each(state, &lost(&item.path, OsStr::new("")));
    }
}

/// Lists the names of one folder. False when the folder cannot be read at all.
pub(crate) fn names(dir: &Handle, each: &mut dyn FnMut(&OsStr)) -> bool {
    BUF.with_borrow_mut(|buf| {
        listing(dir, buf, |_, name| {
            if !is_dot(name) {
                each(OsString::from_wide(name).as_os_str());
            }
        })
    })
}

/// A folder opened by its path. The last part of the path is not followed when it is a link.
fn open_root(path: &Path) -> io::Result<Handle> {
    open_path(path, FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES | SYNCHRONIZE)
}

/// The place of a removal, opened by its path, only to be asked about and to start from.
pub(crate) fn open_place(path: &Path) -> io::Result<Handle> {
    open_path(path, FILE_READ_ATTRIBUTES | SYNCHRONIZE)
}

fn open_path(path: &Path, access: u32) -> io::Result<Handle> {
    let file = OpenOptions::new()
        .access_mode(access)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    Ok(OwnedHandle::from(file))
}

/// Opens the folder of `place` once more, for listing: every handle has its own position in the listing.
pub(crate) fn reopen(place: &Handle) -> io::Result<Handle> {
    open_wide(place, &[], FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES | SYNCHRONIZE, FILE_DIRECTORY_FILE)
}

/// The path of an open file or folder as Windows resolves it, without the `\\?\` prefix.
pub(crate) fn real_path(handle: &Handle) -> io::Result<PathBuf> {
    let mut buf = vec![0u16; 512];
    loop {
        // SAFETY: the buffer is writable for the length passed and the handle is open
        let len = unsafe {
            GetFinalPathNameByHandleW(
                handle.as_raw_handle(),
                buf.as_mut_ptr(),
                buf.len() as u32,
                FILE_NAME_NORMALIZED | VOLUME_NAME_DOS,
            )
        } as usize;
        if len == 0 {
            return Err(io::Error::last_os_error());
        }
        // Too small: `len` is the size needed, with the closing NUL. Otherwise it is the length without it.
        if len >= buf.len() {
            buf.resize(len + 1, 0);
            continue;
        }
        return Ok(PathBuf::from(plain(&buf[..len])));
    }
}

/// `\\?\C:\x` as `C:\x` and `\\?\UNC\server\share` as `\\server\share`.
fn plain(path: &[u16]) -> OsString {
    const VERBATIM: [u16; 4] = [0x5c, 0x5c, 0x3f, 0x5c];
    const UNC: [u16; 4] = [0x55, 0x4e, 0x43, 0x5c];
    let Some(rest) = path.strip_prefix(&VERBATIM) else { return OsString::from_wide(path) };
    match rest.strip_prefix(&UNC) {
        Some(share) => OsString::from_wide(&[&VERBATIM[..2], share].concat()),
        None => OsString::from_wide(rest),
    }
}

/// Opens one child of `parent` for removal. Links are opened themselves, never their target. The handle can be
/// listed and deleted through.
pub(crate) fn open_entry(parent: &Handle, name: &OsStr) -> io::Result<Handle> {
    open_at(parent, name, DELETE | FILE_READ_ATTRIBUTES | FILE_LIST_DIRECTORY | SYNCHRONIZE, 0)
}

/// On Windows the handle from `open_entry` lists as it is.
pub(crate) fn listable(handle: Handle) -> io::Result<Handle> {
    Ok(handle)
}

/// What the handle says about its file or folder right now.
pub(crate) fn info(handle: &Handle) -> io::Result<Info> {
    let mut basic = FILE_BASIC_INFORMATION::default();
    let mut standard = FILE_STANDARD_INFORMATION::default();
    query(handle, FileBasicInformation, &mut basic)?;
    query(handle, FileStandardInformation, &mut standard)?;
    let attrs = basic.FileAttributes;
    Ok(Info {
        folder: attrs & FILE_ATTRIBUTE_DIRECTORY != 0,
        link: attrs & FILE_ATTRIBUTE_REPARSE_POINT != 0,
        readonly: attrs & FILE_ATTRIBUTE_READONLY != 0,
        bytes: standard.EndOfFile.max(0) as u64,
        on_disk: standard.AllocationSize.max(0) as u64,
        modified: unix_seconds(basic.LastWriteTime),
    })
}

/// Deletes the object that `child` is open on. The name is not used again: the handle is the only way in.
/// A folder goes only when it is empty.
pub(crate) fn delete(_parent: &Handle, _name: &OsStr, child: &Handle, _folder: bool) -> io::Result<()> {
    let disposition = FILE_DISPOSITION_INFO_EX { Flags: FILE_DISPOSITION_FLAG_DELETE };
    // SAFETY: the struct lives through the call and the size passed is its size; the handle is open
    let ok = unsafe {
        SetFileInformationByHandle(
            child.as_raw_handle(),
            FileDispositionInfoEx,
            (&raw const disposition).cast(),
            size_of::<FILE_DISPOSITION_INFO_EX>() as u32,
        )
    };
    if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

/// Opens `name` inside `parent` without following it. Names with a separator, a colon (streams) or as `.`/`..`
/// are refused before anything is asked of the system.
fn open_at(parent: &Handle, name: &OsStr, access: u32, options: u32) -> io::Result<Handle> {
    let text: Vec<u16> = name.encode_wide().collect();
    if name.is_empty() || name == "." || name == ".." || name.encode_wide().any(|c| matches!(c, 0x5c | 0x2f | 0x3a)) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a plain name"));
    }
    open_wide(parent, &text, access, options)
}

/// Opens `text` relative to `parent`. Empty text opens `parent` itself again.
fn open_wide(parent: &Handle, text: &[u16], access: u32, options: u32) -> io::Result<Handle> {
    let len = u16::try_from(size_of_val(text)).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
    let object_name = UNICODE_STRING { Length: len, MaximumLength: len, Buffer: text.as_ptr().cast_mut() };
    let attributes = OBJECT_ATTRIBUTES {
        Length: size_of::<OBJECT_ATTRIBUTES>() as u32,
        RootDirectory: parent.as_raw_handle(),
        ObjectName: &object_name,
        // Exactly the name that was listed: names that differ only in case are possible.
        Attributes: 0,
        SecurityDescriptor: null(),
        SecurityQualityOfService: null(),
    };
    let (mut handle, mut io) = (null_mut(), IO_STATUS_BLOCK::default());
    let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
    // SAFETY: everything pointed to lives until the call returns; the handle is owned from here on when it is valid
    let status = unsafe {
        NtCreateFile(
            &mut handle,
            access,
            &attributes,
            &mut io,
            null(),
            0,
            share,
            FILE_OPEN,
            options | FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT,
            null(),
            0,
        )
    };
    if status < 0 {
        return Err(status_error(status));
    }
    // SAFETY: NtCreateFile succeeded, so the handle is new and owned by nobody else
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

/// What a compressed or sparse file really takes up, read through the handle of its parent.
fn packed_size(dir: &Handle, name: &OsStr) -> Option<u64> {
    let file = open_at(dir, name, FILE_READ_ATTRIBUTES, FILE_NON_DIRECTORY_FILE).ok()?;
    let mut packed = FILE_COMPRESSION_INFORMATION::default();
    query(&file, FileCompressionInformation, &mut packed).ok()?;
    Some(packed.CompressedFileSize.max(0) as u64)
}

fn query<T>(handle: &Handle, class: FILE_INFORMATION_CLASS, out: &mut T) -> io::Result<()> {
    let mut io = IO_STATUS_BLOCK::default();
    // SAFETY: `out` is a plain C struct, the length is its size, and it lives through the call
    let status = unsafe {
        NtQueryInformationFile(handle.as_raw_handle(), &mut io, (out as *mut T).cast(), size_of::<T>() as u32, class)
    };
    if status < 0 { Err(status_error(status)) } else { Ok(()) }
}

/// The Win32 error that `why_of` reads, for the few NTSTATUS values that removal tells apart.
fn status_error(status: i32) -> io::Error {
    let code = match status {
        STATUS_SHARING_VIOLATION => 32,
        STATUS_ACCESS_DENIED => 5,
        STATUS_OBJECT_NAME_NOT_FOUND | STATUS_OBJECT_PATH_NOT_FOUND | STATUS_NO_SUCH_FILE => 2,
        STATUS_DIRECTORY_NOT_EMPTY => 145,
        _ => 1,
    };
    io::Error::from_raw_os_error(code)
}

/// Lists `dir` in batches, one NtQueryDirectoryFile call each, until Windows says there is no more.
/// Returns false when the folder cannot be read at all.
fn listing(dir: &Handle, buf: &mut [u64], mut each: impl FnMut(&FILE_ID_FULL_DIR_INFORMATION, &[u16])) -> bool {
    let len = size_of_val(buf) as u32;
    let mut first = true;
    loop {
        let mut io = IO_STATUS_BLOCK::default();
        // SAFETY: `buf` is aligned to eight bytes and `len` bytes long; the handle is open
        let status = unsafe {
            NtQueryDirectoryFile(
                dir.as_raw_handle(),
                null_mut(),
                None,
                null(),
                &mut io,
                buf.as_mut_ptr().cast(),
                len,
                FileIdFullDirectoryInformation,
                false,
                null(),
                false,
            )
        };
        if status != STATUS_SUCCESS || io.Information == 0 {
            return !first || status == STATUS_NO_MORE_FILES || status == STATUS_NO_SUCH_FILE;
        }
        first = false;
        let base = buf.as_ptr().cast::<u8>();
        let mut at = 0;
        loop {
            // SAFETY: NtQueryDirectoryFile filled the buffer with a chain of such entries, each followed by its name
            let (e, name) = unsafe {
                let e = &*base.add(at).cast::<FILE_ID_FULL_DIR_INFORMATION>();
                let name =
                    std::slice::from_raw_parts((&raw const e.FileName).cast::<u16>(), e.FileNameLength as usize / 2);
                (e, name)
            };
            each(e, name);
            if e.NextEntryOffset == 0 {
                break;
            }
            at += e.NextEntryOffset as usize;
        }
    }
}

/// The name as an `OsStr`. Plain UTF-16 goes through `text`, which keeps its capacity. A name with unpaired
/// surrogates is kept exactly, in `exact`.
fn name_of<'a>(name: &[u16], text: &'a mut String, exact: &'a mut OsString) -> &'a OsStr {
    text.clear();
    if char::decode_utf16(name.iter().copied()).all(|c| c.map(|c| text.push(c)).is_ok()) {
        return OsStr::new(text.as_str());
    }
    *exact = OsString::from_wide(name);
    exact.as_os_str()
}

fn is_dot(name: &[u16]) -> bool {
    name == [b'.' as u16] || name == [b'.' as u16, b'.' as u16]
}

/// From the time of Windows (100 ns since 1601) to seconds since 1970, never below zero.
fn unix_seconds(filetime: i64) -> i64 {
    (filetime / 10_000_000 - 11_644_473_600).max(0)
}
