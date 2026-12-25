//! Windows: folders are listed and changed through handles. Only the first folder is opened by its path. Every other
//! folder and file is opened relative to the handle of its parent, itself and never what it may point to, so a link
//! swapped in on the way cannot lead a call somewhere else. Paths may have the full 32,767 characters of Windows.
//! What lies deeper, after a long folder was moved into another, has no path any more and is reached by its number
//! (`open_by_number`, `nearby`).
//! Listing takes one call per 64 KiB of entries, which bring size, time, attributes and the kind of link along.

use std::cell::RefCell;
use std::ffi::{OsStr, OsString};
use std::fs::OpenOptions;
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};

use windows_sys::Wdk::Foundation::OBJECT_ATTRIBUTES;
use windows_sys::Wdk::Storage::FileSystem::{
    FILE_BASIC_INFORMATION, FILE_COMPRESSION_INFORMATION, FILE_DIRECTORY_FILE, FILE_FULL_DIR_INFORMATION,
    FILE_ID_INFORMATION, FILE_INFORMATION_CLASS, FILE_INTERNAL_INFORMATION, FILE_NON_DIRECTORY_FILE, FILE_OPEN,
    FILE_OPEN_BY_FILE_ID, FILE_OPEN_FOR_BACKUP_INTENT, FILE_OPEN_NO_RECALL, FILE_OPEN_REPARSE_POINT,
    FILE_RENAME_INFORMATION, FILE_STANDARD_INFORMATION, FILE_SYNCHRONOUS_IO_NONALERT, FileAttributeTagInformation,
    FileBasicInformation, FileCompressionInformation, FileFullDirectoryInformation, FileIdExtdDirectoryInformation,
    FileIdFullDirectoryInformation, FileIdInformation, FileInternalInformation, FileRenameInformation,
    FileStandardInformation, NtCreateFile, NtQueryDirectoryFile, NtQueryInformationFile, NtSetInformationFile,
};
use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_DIR_NOT_EMPTY, ERROR_SHARING_VIOLATION, RtlNtStatusToDosError, STATUS_INVALID_PARAMETER,
    STATUS_NO_MORE_FILES, STATUS_NO_SUCH_FILE, STATUS_SUCCESS, UNICODE_STRING,
};
use windows_sys::Win32::Storage::FileSystem::{
    DELETE, FILE_ATTRIBUTE_COMPRESSED, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_NORMAL,
    FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
    FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_SPARSE_FILE, FILE_ATTRIBUTE_SYSTEM,
    FILE_ATTRIBUTE_TAG_INFO, FILE_BASIC_INFO, FILE_DISPOSITION_FLAG_DELETE,
    FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE, FILE_DISPOSITION_FLAG_POSIX_SEMANTICS, FILE_DISPOSITION_INFO,
    FILE_DISPOSITION_INFO_EX, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_NO_RECALL, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_INFO_BY_HANDLE_CLASS, FILE_LIST_DIRECTORY, FILE_NAME_NORMALIZED, FILE_READ_ATTRIBUTES,
    FILE_REMOTE_PROTOCOL_INFO, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_WRITE_ATTRIBUTES,
    FileBasicInfo, FileDispositionInfo, FileDispositionInfoEx, FileRemoteProtocolInfo, GetFileInformationByHandleEx,
    GetFinalPathNameByHandleW, GetVolumeInformationByHandleW, MAXIMUM_REPARSE_DATA_BUFFER_SIZE, SYNCHRONIZE,
    SetFileInformationByHandle, VOLUME_NAME_DOS, VOLUME_NAME_NONE,
};
use windows_sys::Win32::System::IO::{DeviceIoControl, IO_STATUS_BLOCK};
use windows_sys::Win32::System::Ioctl::FSCTL_GET_REPARSE_POINT;
use windows_sys::Win32::System::SystemServices::{
    IO_REPARSE_TAG_APPEXECLINK, IO_REPARSE_TAG_CLOUD, IO_REPARSE_TAG_CLOUD_MASK, IO_REPARSE_TAG_DEDUP,
    IO_REPARSE_TAG_FILE_PLACEHOLDER, IO_REPARSE_TAG_HSM, IO_REPARSE_TAG_HSM2, IO_REPARSE_TAG_MOUNT_POINT,
    IO_REPARSE_TAG_ONEDRIVE, IO_REPARSE_TAG_PROJFS, IO_REPARSE_TAG_SIS, IO_REPARSE_TAG_STORAGE_SYNC,
    IO_REPARSE_TAG_WCI, IO_REPARSE_TAG_WOF,
};

use crate::{FileId, Info};

/// An open folder.
pub(crate) type Handle = OwnedHandle;

/// A file, open to be asked about and removed.
pub(crate) type File = OwnedHandle;

const LIST: u32 = FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES | SYNCHRONIZE;

/// Folders to be listed. The second only counts for a program that has switched on the right for backups, which nothing
/// here does: then it sees locked folders as well.
const LISTED: u32 = FILE_DIRECTORY_FILE | FILE_OPEN_FOR_BACKUP_INTENT;

/// The volume a listing is on, as far as its files have numbers that tell them apart.
#[derive(Default)]
pub(crate) enum Volume {
    /// FAT and exFAT, or nobody asked.
    #[default]
    Without,
    Ntfs(u64),
    /// ReFS: its numbers have 128 bits.
    Refs(u64),
    /// On another computer. A share may lead to several drives there, with the same numbers for different files.
    Share,
}

impl Volume {
    pub(crate) fn of(handle: &Handle) -> Volume {
        let (mut name, mut serial) = ([0u16; 32], 0);
        let mut remote = FILE_REMOTE_PROTOCOL_INFO::default();
        // SAFETY: the handle is open, both buffers live through the calls and have the sizes passed
        unsafe {
            // Only answered for files of another computer.
            if GetFileInformationByHandleEx(
                handle.as_raw_handle(),
                FileRemoteProtocolInfo,
                (&raw mut remote).cast(),
                size_of::<FILE_REMOTE_PROTOCOL_INFO>() as u32,
            ) != 0
            {
                return Volume::Share;
            }
            GetVolumeInformationByHandleW(
                handle.as_raw_handle(),
                null_mut(),
                0,
                &mut serial,
                null_mut(),
                null_mut(),
                name.as_mut_ptr(),
                name.len() as u32,
            );
        }
        match String::from_utf16_lossy(&name).trim_end_matches('\0') {
            "NTFS" => Volume::Ntfs(serial.into()),
            "ReFS" => Volume::Refs(serial.into()),
            _ => Volume::Without,
        }
    }

    /// The way of listing that brings the numbers along.
    fn class(&self) -> FILE_INFORMATION_CLASS {
        if matches!(self, Volume::Refs(_)) { FileIdExtdDirectoryInformation } else { FileIdFullDirectoryInformation }
    }

    /// What tells a file apart from all others.
    fn file(&self, number: u128, size: i64, written: i64) -> Option<FileId> {
        match self {
            Volume::Ntfs(serial) | Volume::Refs(serial) => Some((*serial, number)),
            Volume::Share => shared_id(number, size, written),
            Volume::Without => None,
        }
    }
}

/// Without knowing the drive: the same number is the same file only with the same size and time. Two names of one file
/// always have them. Zero and all ones stand for no number.
fn shared_id(number: u128, size: i64, written: i64) -> Option<FileId> {
    let known = !matches!(number, 0 | u128::MAX) && number != u64::MAX.into();
    known.then_some(((size as u64).rotate_left(32) ^ written as u64, number))
}

/// Opens a folder by its path, only to be asked about and to start from. A link as the last part is opened itself.
pub(crate) fn open_path(path: &Path) -> io::Result<Handle> {
    open_at(path, FILE_READ_ATTRIBUTES | SYNCHRONIZE)
}

fn open_at(path: &Path, access: u32) -> io::Result<Handle> {
    let file = OpenOptions::new()
        .access_mode(access)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_OPEN_NO_RECALL)
        .open(path)?;
    Ok(OwnedHandle::from(file))
}

/// Opens the folder once more, for listing: every handle has its own position in the listing.
pub(crate) fn reopen(folder: &Handle) -> io::Result<Handle> {
    open_wide(folder, &[], LIST, LISTED)
}

/// Opens a subfolder for listing. If a link took its place, the link itself is opened, which holds nothing.
pub(crate) fn open_folder(parent: &Handle, name: &OsStr) -> io::Result<Handle> {
    open_child(parent, name, LIST, LISTED)
}

/// Opens `name` inside `parent`. Names with a separator or a colon (streams) and `.` or `..` are refused.
fn open_child(parent: &Handle, name: &OsStr, access: u32, options: u32) -> io::Result<Handle> {
    let text: Vec<u16> = name.encode_wide().collect();
    if text.is_empty() || is_dot(&text) || text.iter().any(|c| matches!(c, 0x5c | 0x2f | 0x3a)) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a plain name"));
    }
    match open_wide(parent, &text, access, options) {
        Err(e) if e.kind() == io::ErrorKind::InvalidFilename => open_by_number(parent, &text, access, options),
        opened => opened,
    }
}

/// Opens a child whose whole path is longer than Windows allows. Opened by its number it has none, and what lies in it
/// opens as usual. Only the child itself can neither be moved nor removed like that: see `nearby`.
///
/// A number alone would also lead somewhere else. So the folder is asked once more afterwards whether the child was
/// still in it.
fn open_by_number(parent: &Handle, name: &[u16], access: u32, options: u32) -> io::Result<Handle> {
    let number = number_of(parent, name)?;
    let text = [0, 16, 32, 48].map(|bits| (number >> bits) as u16);
    let child = open_wide(parent, &text, access, options | FILE_OPEN_BY_FILE_ID)?;
    if number_of(parent, name)? == number { Ok(child) } else { Err(io::ErrorKind::NotFound.into()) }
}

/// The number of a child, from the listing of its folder.
fn number_of(parent: &Handle, name: &[u16]) -> io::Result<u64> {
    let mut found = None;
    let class = FileIdFullDirectoryInformation;
    let listed = batches(&reopen(parent)?, &mut vec![0; BUFFER], class, &mut |_, this, rest| {
        if this == name {
            found = Some(rest[9]);
        }
        found.is_none()
    });
    listed.map_err(|(Failed::First(e) | Failed::Later(e))| e)?;
    found.ok_or_else(|| io::ErrorKind::NotFound.into())
}

/// Opens `text` relative to `parent`, or `parent` itself when it is empty. Never follows a link, never fetches
/// anything from a cloud.
fn open_wide(parent: &Handle, text: &[u16], access: u32, options: u32) -> io::Result<Handle> {
    // Not allowed together with FILE_DIRECTORY_FILE. A folder has nothing to fetch when it is only opened.
    let no_recall = if options & FILE_DIRECTORY_FILE == 0 { FILE_OPEN_NO_RECALL } else { 0 };
    let len = u16::try_from(size_of_val(text)).map_err(|_| io::Error::from(io::ErrorKind::InvalidFilename))?;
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
    // SAFETY: everything pointed to lives until the call returns
    let mut open = || unsafe {
        NtCreateFile(
            &mut handle,
            access,
            &attributes,
            &mut io,
            null(),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            FILE_OPEN,
            options | no_recall | FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT,
            null(),
            0,
        )
    };
    let mut status = open();
    // Under load Windows sometimes gives this answer to a call that is fine: measured about once in 100,000 opens on
    // a system drive, never twice in a row. Taken as final, a whole folder would be missing.
    for _ in 0..5 {
        if status != STATUS_INVALID_PARAMETER {
            break;
        }
        status = open();
    }
    if status < 0 {
        return Err(status_error(status));
    }
    // SAFETY: NtCreateFile succeeded, so the handle is new and owned by nobody else
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

fn status_error(status: i32) -> io::Error {
    // SAFETY: only translates a number
    io::Error::from_raw_os_error(unsafe { RtlNtStatusToDosError(status) } as i32)
}

fn query<T>(handle: &Handle, class: FILE_INFORMATION_CLASS, out: &mut T) -> io::Result<()> {
    let mut io = IO_STATUS_BLOCK::default();
    // SAFETY: `out` is one of the plain C structs for these questions, the length is its size
    let status = unsafe {
        NtQueryInformationFile(handle.as_raw_handle(), &mut io, (out as *mut T).cast(), size_of::<T>() as u32, class)
    };
    if status < 0 { Err(status_error(status)) } else { Ok(()) }
}

/// What the handle says about its file or folder right now.
pub(crate) fn info(handle: &Handle) -> io::Result<Info> {
    let mut basic = FILE_BASIC_INFORMATION::default();
    let mut standard = FILE_STANDARD_INFORMATION::default();
    query(handle, FileBasicInformation, &mut basic)?;
    query(handle, FileStandardInformation, &mut standard)?;
    let mut tag = FILE_ATTRIBUTE_TAG_INFO::default();
    if basic.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        query(handle, FileAttributeTagInformation, &mut tag)?;
    }
    let mut info = facts(basic.FileAttributes, tag.ReparseTag, standard.EndOfFile, standard.AllocationSize);
    times(&mut info, [basic.LastWriteTime, basic.CreationTime, basic.ChangeTime]);
    info.mounted = tag.ReparseTag == IO_REPARSE_TAG_MOUNT_POINT && is_mount(handle);
    info.names = standard.NumberOfLinks.into();
    if basic.FileAttributes & PACKED != 0 {
        info.on_disk = packed_size(handle).unwrap_or(info.on_disk);
    }
    Ok(info)
}

/// Tells an open file apart from all others. The names it has share this.
pub(crate) fn id(file: &File) -> Option<FileId> {
    let (mut basic, mut standard) = (FILE_BASIC_INFORMATION::default(), FILE_STANDARD_INFORMATION::default());
    query(file, FileBasicInformation, &mut basic).ok()?;
    query(file, FileStandardInformation, &mut standard).ok()?;
    let mut long = FILE_ID_INFORMATION::default();
    let mut short = FILE_INTERNAL_INFORMATION::default();
    let number = match query(file, FileIdInformation, &mut long) {
        Ok(()) => u128::from_le_bytes(long.FileId.Identifier),
        Err(_) => query(file, FileInternalInformation, &mut short).map(|()| short.IndexNumber as u64).ok()?.into(),
    };
    shared_id(number, standard.EndOfFile, basic.LastWriteTime)
}

/// Attributes and the kind of reparse point, in our words.
fn facts(attributes: u32, tag: u32, bytes: i64, on_disk: i64) -> Info {
    let has = |attribute: u32| attributes & attribute != 0;
    let reparse = has(FILE_ATTRIBUTE_REPARSE_POINT);
    // Bit 29 of the tag: stands for another place (symbolic link, junction). Without a tag nobody knows.
    let link = reparse && (tag == 0 || tag & 0x2000_0000 != 0);
    let remote = has(FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS | FILE_ATTRIBUTE_RECALL_ON_OPEN | FILE_ATTRIBUTE_OFFLINE);
    // Kinds that are plain files of this computer. The last one starts an app from the store.
    let plain = matches!(
        tag,
        IO_REPARSE_TAG_WOF
            | IO_REPARSE_TAG_DEDUP
            | IO_REPARSE_TAG_SIS
            | IO_REPARSE_TAG_WCI
            | IO_REPARSE_TAG_APPEXECLINK
    );
    // Kinds of programs that keep the content elsewhere: clouds have 16 tags, storage programs their own.
    // Numbers without the highest bit are not from Microsoft, and nearly all of them belong to storage programs.
    let kept = tag & 0x8000_0000 == 0
        || tag & !IO_REPARSE_TAG_CLOUD_MASK == IO_REPARSE_TAG_CLOUD
        || matches!(
            tag,
            IO_REPARSE_TAG_ONEDRIVE
                | IO_REPARSE_TAG_HSM
                | IO_REPARSE_TAG_HSM2
                | IO_REPARSE_TAG_STORAGE_SYNC
                | IO_REPARSE_TAG_FILE_PLACEHOLDER
                | IO_REPARSE_TAG_PROJFS
        );
    let cloud = !link && (remote || (reparse && kept));
    Info {
        folder: has(FILE_ATTRIBUTE_DIRECTORY),
        link,
        // Sockets, and what nobody here knows.
        special: reparse && !link && !cloud && !plain,
        cloud,
        remote,
        readonly: has(FILE_ATTRIBUTE_READONLY),
        hidden: has(FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM),
        bytes: bytes.max(0) as u64,
        on_disk: on_disk.max(0) as u64,
        ..Info::default()
    }
}

/// Fills in when the content was written, and the latest time there is.
fn times(info: &mut Info, all: [i64; 3]) {
    // From 100 ns since 1601 to seconds since 1970.
    let seconds = |time: i64| time / 10_000_000 - 11_644_473_600;
    info.modified = seconds(all[0]).max(0);
    info.touched = crate::latest(all.map(seconds));
}

/// Whether a junction stands for a whole drive (`mountvol`) and not for a folder. Unknown counts as yes.
fn is_mount(junction: &Handle) -> bool {
    let mut buf = [0u16; MAXIMUM_REPARSE_DATA_BUFFER_SIZE as usize / 2];
    let mut len = 0;
    // SAFETY: the buffer is writable for the length passed and the handle is open
    let ok = unsafe {
        DeviceIoControl(
            junction.as_raw_handle(),
            FSCTL_GET_REPARSE_POINT,
            null(),
            0,
            buf.as_mut_ptr().cast(),
            size_of_val(&buf) as u32,
            &mut len,
            null_mut(),
        )
    };
    // Tag and length take 8 bytes, where the two names lie another 8, beginning with the target.
    let from = 8 + usize::from(buf[4]) / 2;
    ok == 0 || buf.get(from..from + 11).is_none_or(|target| target.iter().copied().eq(r"\??\Volume{".encode_utf16()))
}

/// The path of an open file or folder as Windows resolves it, without the `\\?\` prefix.
pub(crate) fn real_path(handle: &Handle) -> io::Result<PathBuf> {
    final_path(handle, VOLUME_NAME_DOS).map(|path| PathBuf::from(plain(&path)))
}

/// Whether the folder is the root of a drive, wherever that is mounted.
pub(crate) fn is_root(handle: &Handle) -> io::Result<bool> {
    final_path(handle, VOLUME_NAME_NONE).map(|path| path == [0x5c])
}

/// Whether an open file lies in the recycle bin of its drive.
pub(crate) fn in_bin(handle: &Handle) -> io::Result<bool> {
    let path = final_path(handle, VOLUME_NAME_NONE)?;
    Ok(String::from_utf16_lossy(&path).to_ascii_lowercase().starts_with(r"\$recycle.bin\"))
}

fn final_path(handle: &Handle, volume_name: u32) -> io::Result<Vec<u16>> {
    let mut buf = vec![0u16; 512];
    loop {
        // SAFETY: the buffer is writable for the length passed and the handle is open
        let len = unsafe {
            GetFinalPathNameByHandleW(
                handle.as_raw_handle(),
                buf.as_mut_ptr(),
                buf.len() as u32,
                FILE_NAME_NORMALIZED | volume_name,
            )
        } as usize;
        match len {
            0 => return Err(io::Error::last_os_error()),
            // The length, without the closing NUL.
            fits if fits < buf.len() => {
                buf.truncate(fits);
                return Ok(buf);
            }
            // The size needed, with it.
            needed => buf.resize(needed + 1, 0),
        }
    }
}

/// `\\?\C:\x` as `C:\x` and `\\?\UNC\server\share` as `\\server\share`.
pub(crate) fn plain(path: &[u16]) -> OsString {
    const VERBATIM: [u16; 4] = [0x5c, 0x5c, 0x3f, 0x5c];
    const UNC: [u16; 4] = [0x55, 0x4e, 0x43, 0x5c];
    let Some(rest) = path.strip_prefix(&VERBATIM) else { return OsString::from_wide(path) };
    match rest.strip_prefix(&UNC) {
        Some(share) => OsString::from_wide(&[&VERBATIM[..2], share].concat()),
        None => OsString::from_wide(rest),
    }
}

/// Listing buffer per thread, in units of eight bytes, as the entries want to be aligned.
const BUFFER: usize = (64 << 10) / 8;

thread_local! {
    static BUF: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
}

/// Lists a folder, each child with what Windows says about it (always `Some` here). Goes on as long as `each`
/// returns true.
pub(crate) fn list(
    dir: &Handle,
    volume: &Volume,
    each: &mut dyn FnMut(&OsStr, Option<&Info>) -> bool,
) -> io::Result<()> {
    // Taken out, not borrowed: `each` is the caller's code and may list something itself.
    let mut buf = BUF.take();
    buf.resize(BUFFER, 0);
    let listed = match entries(dir, &mut buf, volume.class(), volume, each) {
        // Not every file system knows this way of listing. Asked without the numbers of the files, all do.
        Err(Failed::First(_)) => entries(dir, &mut buf, FileFullDirectoryInformation, &Volume::Without, each),
        other => other,
    };
    BUF.set(buf);
    listed.map_err(|(Failed::First(e) | Failed::Later(e))| e)
}

/// Before the first entry, or after some were reported.
enum Failed {
    First(io::Error),
    Later(io::Error),
}

/// Lists in one way, in our words.
fn entries(
    dir: &Handle,
    buf: &mut [u64],
    class: FILE_INFORMATION_CLASS,
    volume: &Volume,
    each: &mut dyn FnMut(&OsStr, Option<&Info>) -> bool,
) -> Result<(), Failed> {
    // Reused for every name: most are valid UTF-16 and need no memory of their own.
    let mut text = String::new();
    let mut exact = OsString::new();
    batches(dir, buf, class, &mut |entry, name, rest| {
        let long = class == FileIdExtdDirectoryInformation;
        // The kind of link: in a field of its own, or in place of the size of something links do not have.
        let tag = if long { (rest[8] >> 32) as u32 } else { entry.EaSize };
        let mut info = facts(entry.FileAttributes, tag, entry.EndOfFile, entry.AllocationSize);
        times(&mut info, [entry.LastWriteTime, entry.CreationTime, entry.ChangeTime]);
        let shown = name_of(name, &mut text, &mut exact);
        if !info.folder && !info.link {
            // Of compressed and sparse files the listing does not say what they really take up.
            if entry.FileAttributes & PACKED != 0 {
                info.on_disk = open_child(dir, shown, FILE_READ_ATTRIBUTES | SYNCHRONIZE, FILE_NON_DIRECTORY_FILE)
                    .ok()
                    .and_then(|file| packed_size(&file))
                    .unwrap_or(info.on_disk);
            }
            if class != FileFullDirectoryInformation {
                let high = if long { u128::from(rest[10]) << 64 } else { 0 };
                info.file = volume.file(high | u128::from(rest[9]), entry.EndOfFile, entry.LastWriteTime);
            }
        }
        each(shown, Some(&info))
    })
}

/// One call per batch, until Windows says there is no more. `each` gets every entry with its name and the memory it
/// lies in, and returns whether to go on.
#[allow(clippy::type_complexity)]
fn batches(
    dir: &Handle,
    buf: &mut [u64],
    class: FILE_INFORMATION_CLASS,
    each: &mut dyn FnMut(&FILE_FULL_DIR_INFORMATION, &[u16], &[u64]) -> bool,
) -> Result<(), Failed> {
    let mut first = true;
    loop {
        let mut io = IO_STATUS_BLOCK::default();
        // SAFETY: the buffer is aligned to eight bytes and has the length passed, the handle is open for listing
        let status = unsafe {
            NtQueryDirectoryFile(
                dir.as_raw_handle(),
                null_mut(),
                None,
                null(),
                &mut io,
                buf.as_mut_ptr().cast(),
                size_of_val(buf) as u32,
                class,
                false,
                null(),
                first,
            )
        };
        if status == STATUS_NO_MORE_FILES || (first && status == STATUS_NO_SUCH_FILE) {
            return Ok(());
        }
        let fail = if first { Failed::First } else { Failed::Later };
        if status != STATUS_SUCCESS {
            return Err(fail(status_error(status)));
        }
        first = false;
        let mut rest = buf.get(..io.Information.div_ceil(8)).unwrap_or(buf);
        loop {
            let Some((entry, name, next)) = entry(rest, class) else {
                return Err(Failed::Later(io::ErrorKind::InvalidData.into()));
            };
            if !is_dot(name) && !each(&entry, name, rest) {
                return Ok(());
            }
            match next {
                Some(next) => rest = next,
                None => break,
            }
        }
    }
}

/// The first entry in `rest`, its name, and what follows. `None` when the entry does not fit in there, which no file
/// system should do.
///
/// All ways of listing start alike. Without numbers the name is at byte 68. The short number is at byte 72 and the name
/// at 80. With the long number the kind of link is at byte 68, the number at 72 and the name at 88.
#[allow(clippy::type_complexity)]
fn entry(rest: &[u64], class: FILE_INFORMATION_CLASS) -> Option<(FILE_FULL_DIR_INFORMATION, &[u16], Option<&[u64]>)> {
    const HEAD: usize = size_of::<FILE_FULL_DIR_INFORMATION>();
    let len = size_of_val(rest);
    let name_at = [(FileIdExtdDirectoryInformation, 88), (FileIdFullDirectoryInformation, 80)]
        .into_iter()
        .find_map(|(with_number, at)| (with_number == class).then_some(at))
        .unwrap_or(68);
    if len < HEAD.max(name_at) {
        return None;
    }
    let base = rest.as_ptr().cast::<u8>();
    // SAFETY: `rest` holds at least that many bytes, and the struct is made of numbers, so any bytes are valid
    let entry = unsafe { base.cast::<FILE_FULL_DIR_INFORMATION>().read_unaligned() };
    let name_len = entry.FileNameLength as usize;
    if name_len > len - name_at {
        return None;
    }
    // SAFETY: the name lies in `rest`, as just checked, and both offsets are even
    let name = unsafe { std::slice::from_raw_parts(base.add(name_at).cast::<u16>(), name_len / 2) };
    let next = match entry.NextEntryOffset as usize {
        0 => None,
        offset if offset.is_multiple_of(8) => Some(rest.get(offset / 8..)?),
        _ => return None,
    };
    Some((entry, name, next))
}

/// The name as an `OsStr`. Valid UTF-16 goes through `text`, which keeps its memory. Any other name is kept exactly.
fn name_of<'a>(name: &[u16], text: &'a mut String, exact: &'a mut OsString) -> &'a OsStr {
    // Nearly all names are plain ASCII. Letter by letter they take as long as everything else here, which counts in a
    // folder with hundred thousands of entries: only one thread can list it.
    if name.iter().fold(0, |all, unit| all | unit) < 128 {
        let mut ascii = std::mem::take(text).into_bytes();
        ascii.clear();
        ascii.extend(name.iter().map(|&unit| unit as u8));
        *text = String::from_utf8(ascii).unwrap_or_default();
        return OsStr::new(text.as_str());
    }
    text.clear();
    if char::decode_utf16(name.iter().copied()).all(|c| c.map(|c| text.push(c)).is_ok()) {
        return OsStr::new(text.as_str());
    }
    *exact = OsString::from_wide(name);
    exact.as_os_str()
}

fn is_dot(name: &[u16]) -> bool {
    matches!(name, [0x2e] | [0x2e, 0x2e])
}

/// Files with one of these take up less than they are long.
const PACKED: u32 = FILE_ATTRIBUTE_COMPRESSED | FILE_ATTRIBUTE_SPARSE_FILE;

/// What a compressed or sparse file really takes up. Asking does not fetch anything.
fn packed_size(file: &Handle) -> Option<u64> {
    let mut packed = FILE_COMPRESSION_INFORMATION::default();
    query(file, FileCompressionInformation, &mut packed).ok()?;
    Some(packed.CompressedFileSize.max(0) as u64)
}

/// Opens a file for removal and says what it is now. It is removed through this handle, whatever happens to its name.
pub(crate) fn look(parent: &Handle, name: &OsStr) -> io::Result<(File, Info)> {
    let file = open_child(parent, name, DELETE | FILE_READ_ATTRIBUTES | SYNCHRONIZE, 0)?;
    let info = info(&file)?;
    Ok((file, info))
}

/// The same file, open in a way that lets others move or remove it. As long as it is open, Windows moves none of the
/// folders it lies in, so its path leads there and nowhere else.
pub(crate) fn hold(file: File) -> io::Result<Handle> {
    open_wide(&file, &[], FILE_READ_ATTRIBUTES | SYNCHRONIZE, 0)
}

/// Fails with `InvalidFilename` when that only works `nearby`.
pub(crate) fn delete_file(parent: &Handle, name: &OsStr, file: &File) -> io::Result<()> {
    delete(file).map_err(|e| match e.raw_os_error() {
        // The right to remove it was checked when it was opened. What is left is a program that runs from it.
        Some(code) if code as u32 == ERROR_ACCESS_DENIED => {
            io::Error::from_raw_os_error(ERROR_SHARING_VIOLATION as i32)
        }
        _ => or_beyond_paths(e, parent, name),
    })
}

/// Removes a folder that is empty. Fails with `InvalidFilename` when that only works `nearby`.
pub(crate) fn delete_folder(parent: &Handle, name: &OsStr, folder: Handle) -> io::Result<()> {
    delete_place(folder).map_err(|e| or_beyond_paths(e, parent, name))
}

/// Windows refuses to remove what was opened by its number as "invalid". Says when that was the reason.
fn or_beyond_paths(e: io::Error, parent: &Handle, name: &OsStr) -> io::Error {
    if e.kind() != io::ErrorKind::InvalidInput {
        return e;
    }
    let text: Vec<u16> = name.encode_wide().collect();
    match open_wide(parent, &text, SYNCHRONIZE, 0) {
        Err(long) if long.kind() == io::ErrorKind::InvalidFilename => long,
        _ => e,
    }
}

/// Where paths end, Windows opens and removes only what has a path. So for as long as `work` takes, the folder `name`
/// moves from `parent` into `top`, where the paths in it are short. Nothing in it may be open.
pub(crate) fn nearby(top: &Handle, parent: &Handle, name: &OsStr, work: &mut dyn FnMut(&Handle)) -> io::Result<()> {
    let folder = open_child(parent, name, DELETE | SYNCHRONIZE, FILE_DIRECTORY_FILE)?;
    let mut tries = 0;
    let short = loop {
        let short = OsString::from(format!("~{tries}"));
        match rename(&folder, top, &short) {
            Ok(()) => break short,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && tries < 100 => tries += 1,
            Err(e) => return Err(e),
        }
    };
    let done = open_folder(top, &short).map(|folder| work(&folder));
    rename(&folder, parent, name).and(done)
}

/// Moves what is open for removal into another folder of its drive, under a name nobody has.
fn rename(from: &Handle, to: &Handle, name: &OsStr) -> io::Result<()> {
    const NAME_AT: usize = std::mem::offset_of!(FILE_RENAME_INFORMATION, FileName);
    let text: Vec<u16> = name.encode_wide().collect();
    let bytes = size_of_val(&*text);
    let target = FILE_RENAME_INFORMATION {
        RootDirectory: to.as_raw_handle(),
        FileNameLength: bytes as u32,
        ..Default::default()
    };
    let mut buf = vec![0u64; size_of_val(&target).max(NAME_AT + bytes).div_ceil(8)];
    let mut io = IO_STATUS_BLOCK::default();
    // SAFETY: the buffer is aligned to eight bytes and has room for the struct and for the name in its last field. Its
    // length is passed, and both handles are open
    let status = unsafe {
        buf.as_mut_ptr().cast::<FILE_RENAME_INFORMATION>().write(target);
        buf.as_mut_ptr().cast::<u8>().add(NAME_AT).cast::<u16>().copy_from_nonoverlapping(text.as_ptr(), text.len());
        let len = size_of_val(&*buf) as u32;
        NtSetInformationFile(from.as_raw_handle(), &mut io, buf.as_ptr().cast(), len, FileRenameInformation)
    };
    if status < 0 { Err(status_error(status)) } else { Ok(()) }
}

/// What lies at `path` in the bin goes into `folder` under `name`, if nobody took that name meanwhile.
pub(crate) fn out_of_bin(path: &Path, folder: &Handle, name: &OsStr) -> io::Result<()> {
    let file = open_at(path, DELETE | FILE_READ_ATTRIBUTES | SYNCHRONIZE)?;
    if in_bin(&file)? { rename(&file, folder, name) } else { Err(io::ErrorKind::NotFound.into()) }
}

/// Removes the folder a place stands for, if it is empty.
pub(crate) fn delete_place(place: Handle) -> io::Result<()> {
    let folder = open_wide(&place, &[], DELETE | FILE_READ_ATTRIBUTES | SYNCHRONIZE, FILE_DIRECTORY_FILE)?;
    drop(place);
    delete(&folder)
}

/// Removes what the handle is open on, also when it is read-only. It is gone when the handle is closed.
fn delete(handle: &Handle) -> io::Result<()> {
    // The name goes at once, even while a virus scanner still has the file open. Only then can its folder go too.
    let flags = FILE_DISPOSITION_FLAG_DELETE
        | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS
        | FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE;
    match set(handle, FileDispositionInfoEx, &FILE_DISPOSITION_INFO_EX { Flags: flags }) {
        Err(e) if !matches!(e.raw_os_error().map(|c| c as u32), Some(ERROR_ACCESS_DENIED | ERROR_DIR_NOT_EMPTY)) => {
            // FAT, exFAT and most shares only know the old way, which refuses what is read-only.
            let old = || set(handle, FileDispositionInfo, &FILE_DISPOSITION_INFO { DeleteFile: true });
            old().or_else(|e| without_read_only(handle, &old).unwrap_or(Err(e)))
        }
        done => done,
    }
}

/// Tries once more without the read-only attribute, and puts it back when that fails too: a folder that is not empty
/// needs it for its icon. `None` when there is no such attribute, or it cannot be taken away.
fn without_read_only(handle: &Handle, delete: &dyn Fn() -> io::Result<()>) -> Option<io::Result<()>> {
    let mut basic = FILE_BASIC_INFORMATION::default();
    query(handle, FileBasicInformation, &mut basic).ok()?;
    let before = basic.FileAttributes;
    if before & FILE_ATTRIBUTE_READONLY == 0 {
        return None;
    }
    let change = open_wide(handle, &[], FILE_WRITE_ATTRIBUTES | SYNCHRONIZE, 0).ok()?;
    // Times of zero stay as they are.
    let put =
        |attributes| set(&change, FileBasicInfo, &FILE_BASIC_INFO { FileAttributes: attributes, ..Default::default() });
    put(before & !FILE_ATTRIBUTE_READONLY | FILE_ATTRIBUTE_NORMAL).ok()?;
    Some(delete().inspect_err(|_| _ = put(before)))
}

fn set<T>(handle: &Handle, class: FILE_INFO_BY_HANDLE_CLASS, value: &T) -> io::Result<()> {
    // SAFETY: `value` is the plain C struct of this class, the length is its size, and the handle is open
    let ok = unsafe {
        SetFileInformationByHandle(handle.as_raw_handle(), class, (value as *const T).cast(), size_of::<T>() as u32)
    };
    if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

/// Windows has no limit worth raising.
pub(crate) struct ManyHandles;

pub(crate) fn many_handles() -> ManyHandles {
    ManyHandles
}

#[cfg(test)]
mod tests {
    use super::*;

    /// All ways of listing say the same. The last one is for file systems that do not know the others.
    #[test]
    fn all_ways_of_listing() {
        let dir = open_path(&std::env::temp_dir()).and_then(|dir| reopen(&dir)).unwrap();
        let listed = |class| {
            let mut found = Vec::new();
            let mut buf = vec![0; BUFFER];
            let each = &mut |name: &OsStr, info: Option<&Info>| {
                found.push((name.to_os_string(), info.unwrap().folder));
                true
            };
            assert!(entries(&dir, &mut buf, class, &Volume::default(), each).is_ok());
            found
        };
        // Other tests create and remove folders there meanwhile, so only what is not theirs is compared.
        let stable = |list: Vec<(OsString, bool)>| {
            list.into_iter().filter(|(name, _)| !name.to_string_lossy().starts_with("files-test")).collect::<Vec<_>>()
        };
        for class in [FileIdFullDirectoryInformation, FileIdExtdDirectoryInformation] {
            assert!((0..20).any(|_| stable(listed(class)) == stable(listed(FileFullDirectoryInformation))));
        }
    }

    /// What does not fit into the buffer is refused, not read.
    #[test]
    fn broken_entries() {
        let mut buf = vec![0u64; 12];
        let with_name = |len: u64| len << 32;
        buf[7] = with_name(16);
        assert!(
            entry(&buf, FileIdFullDirectoryInformation)
                .is_some_and(|(_, name, next)| name.len() == 8 && next.is_none())
        );
        assert!(entry(&buf[..9], FileIdFullDirectoryInformation).is_none());
        buf[7] = with_name(18);
        assert!(entry(&buf, FileIdFullDirectoryInformation).is_none());
        buf[7] = with_name(u32::MAX.into());
        assert!(entry(&buf, FileFullDirectoryInformation).is_none());
        buf[7] = 0;
        for next in [4, 104, u32::MAX.into()] {
            buf[0] = next;
            assert!(entry(&buf, FileFullDirectoryInformation).is_none(), "{next}");
        }
    }

    #[test]
    fn kinds_of_reparse_points() {
        let of = |attributes, tag| {
            let info = facts(attributes | FILE_ATTRIBUTE_REPARSE_POINT, tag, 0, 0);
            (info.link, info.cloud, info.remote)
        };
        assert_eq!(of(0, 0xA000_000C), (true, false, false), "symbolic link");
        assert_eq!(of(0, 0xA000_0003), (true, false, false), "junction");
        assert_eq!(of(0, 0), (true, false, false), "unknown");
        assert_eq!(of(0, 0x9000_601A), (false, true, false), "OneDrive, content is here");
        assert_eq!(of(FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, 0x9000_601A), (false, true, true), "OneDrive, it is not");
        assert_eq!(of(0, 0x44), (false, true, false), "a storage program that is not from Microsoft");
        assert_eq!(of(0, IO_REPARSE_TAG_WOF), (false, false, false), "compressed by Windows");
        assert_eq!(of(0, IO_REPARSE_TAG_APPEXECLINK), (false, false, false), "starts an app from the store");
        for (tag, special) in [(0x8000_0023, true), (0x8000_0024, true), (0x8000_7777, true), (0x9000_601A, false)] {
            assert_eq!(facts(FILE_ATTRIBUTE_REPARSE_POINT, tag, 0, 0).special, special, "socket, pipe, unknown, cloud");
        }
    }

    #[test]
    fn paths_without_prefix() {
        let of = |path: &str| plain(&path.encode_utf16().collect::<Vec<_>>());
        assert_eq!(of(r"\\?\C:\x"), r"C:\x");
        assert_eq!(of(r"\\?\UNC\server\share\x"), r"\\server\share\x");
    }
}
