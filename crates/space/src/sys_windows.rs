//! What Windows says about drives, rights and times.

use crate::scan::Drive;
use std::ffi::{OsStr, OsString};
use std::fs::{File, OpenOptions};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Component, Path, PathBuf, Prefix};
use std::ptr::{null, null_mut};
use std::sync::{Mutex, PoisonError};
use windows_sys::Win32::Foundation::{
    ERROR_IO_PENDING, ERROR_NOT_ALL_ASSIGNED, ERROR_SUCCESS, FILETIME, GetLastError, SYSTEMTIME,
};
use windows_sys::Win32::Security::{
    AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_BACKUP_NAME, SE_PRIVILEGE_ENABLED,
    TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows_sys::Win32::Storage::FileSystem::{
    BusTypeNvme, GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
};
use windows_sys::Win32::System::IO::{DeviceIoControl, GetOverlappedResult, OVERLAPPED};
use windows_sys::Win32::System::Ioctl::{
    DEVICE_SEEK_PENALTY_DESCRIPTOR, IOCTL_STORAGE_QUERY_PROPERTY, PropertyStandardQuery, STORAGE_DEVICE_DESCRIPTOR,
    STORAGE_PROPERTY_ID, STORAGE_PROPERTY_QUERY, StorageDeviceProperty, StorageDeviceSeekPenaltyProperty,
};
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTimeEx};
use windows_sys::Win32::UI::Shell::IsUserAnAdmin;

/// The letter of the drive a path is on, unless it is on the network without one.
pub fn letter(path: &Path) -> Option<char> {
    match path.components().next()? {
        Component::Prefix(p) => match p.kind() {
            Prefix::Disk(l) | Prefix::VerbatimDisk(l) => Some(l.to_ascii_uppercase() as char),
            _ => None,
        },
        _ => None,
    }
}

/// Whether the path is that of a whole drive, as `C:\`.
pub fn is_drive(path: &Path) -> bool {
    letter(path).is_some() && path.components().skip(1).all(|c| c == Component::RootDir)
}

/// A path as a person or another program gives it, the way the rest wants it: whole, without links and short names
/// (`C:\PROGRA~1`), so that what must not be deleted is recognized.
pub fn tidy(path: &str) -> PathBuf {
    let path = path.trim().trim_matches('"').replace('/', "\\");
    if let Some(letter) = letter(Path::new(&path)).filter(|_| is_drive(Path::new(&path))) {
        return format!("{letter}:\\").into();
    }
    let full = std::fs::canonicalize(&path).ok().and_then(|p| p.to_str()?.strip_prefix(r"\\?\").map(PathBuf::from));
    // what lies on the network keeps its letter
    full.filter(|p| letter(p).is_some()).unwrap_or_else(|| path.trim_end_matches('\\').into())
}

/// The path as Windows takes it without its limit of 260 characters.
pub fn long_path(path: &Path) -> PathBuf {
    let s = path.as_os_str().as_encoded_bytes();
    let mut long = OsString::from(r"\\?\");
    if s.starts_with(br"\\?\") || !path.is_absolute() {
        return path.into();
    } else if s.starts_with(br"\\") {
        long.push(r"UNC\");
        long.push(OsString::from_wide(&path.as_os_str().encode_wide().skip(2).collect::<Vec<_>>()));
    } else {
        long.push(path);
    }
    long.into()
}

fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}

/// From the time of Windows (100 ns since 1601) to seconds since 1970.
pub fn seconds(filetime: i64) -> u32 {
    (filetime / 10_000_000 - 11_644_473_600).clamp(0, u32::MAX as i64) as u32
}

/// Year, month and day where this computer stands, from seconds since 1970.
pub fn local_date(seconds: u32) -> (i32, u32, u32) {
    let since_1601 = (seconds as u64 + 11_644_473_600) * 10_000_000;
    let at = FILETIME { dwLowDateTime: since_1601 as u32, dwHighDateTime: (since_1601 >> 32) as u32 };
    let (mut utc, mut here) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    // SAFETY: all four live through the calls; without a time zone it is that of this computer
    unsafe {
        FileTimeToSystemTime(&at, &mut utc);
        SystemTimeToTzSpecificLocalTimeEx(null(), &utc, &mut here);
    }
    (here.wYear.into(), here.wMonth.into(), here.wDay.into())
}

/// `f` may be opened for overlapped reading, but nothing else may be going on with it. `I` and `O` are structs of
/// Windows for just this question, made of numbers only.
pub fn ioctl<I, O>(f: &File, code: u32, input: &I, output: &mut O) -> std::io::Result<u32> {
    let (mut n, mut o) = (0, OVERLAPPED::default());
    // SAFETY: the pointers come from references, with the sizes of what they point to, and the end is waited for
    let ok = unsafe {
        let ok = DeviceIoControl(
            f.as_raw_handle(),
            code,
            (input as *const I).cast(),
            size_of::<I>() as u32,
            (output as *mut O).cast(),
            size_of::<O>() as u32,
            &mut n,
            &mut o,
        );
        if ok == 0 && GetLastError() == ERROR_IO_PENDING {
            GetOverlappedResult(f.as_raw_handle(), &o, &mut n, 1)
        } else {
            ok
        }
    };
    if ok == 0 { Err(std::io::Error::last_os_error()) } else { Ok(n) }
}

/// The drive a path lies on, open only for questions about it, which takes no rights.
fn drive_of(path: &Path) -> Option<File> {
    OpenOptions::new().access_mode(0).open(format!(r"\\.\{}:", letter(path)?)).ok()
}

fn about<O>(volume: &File, what: STORAGE_PROPERTY_ID, answer: &mut O) -> bool {
    let q = STORAGE_PROPERTY_QUERY { PropertyId: what, QueryType: PropertyStandardQuery, ..Default::default() };
    ioctl(volume, IOCTL_STORAGE_QUERY_PROPERTY, &q, answer).is_ok()
}

/// Whether the drive has a head that must move: there, parallel reading only makes it slower.
pub fn spins(volume: &File) -> bool {
    let mut d = DEVICE_SEEK_PENALTY_DESCRIPTOR::default();
    about(volume, StorageDeviceSeekPenaltyProperty, &mut d) && d.IncursSeekPenalty
}

/// The same for the drive a path lies on.
pub fn spinning(path: &Path) -> bool {
    drive_of(path).is_some_and(|v| spins(&v))
}

/// Whether the drive a path lies on is an NVMe SSD, which reads several GB per second.
pub fn nvme(path: &Path) -> bool {
    let mut d = STORAGE_DEVICE_DESCRIPTOR::default();
    drive_of(path).is_some_and(|v| about(&v, StorageDeviceProperty, &mut d)) && d.BusType == BusTypeNvme
}

pub fn is_admin() -> bool {
    // SAFETY: takes nothing and only returns yes or no
    unsafe { IsUserAnAdmin() != 0 }
}

/// How many of these there are, and whether the first one has switched it on.
static BACKUP: Mutex<(usize, bool)> = Mutex::new((0, false));

/// As long as one of these lives, the program may list folders that are locked even for administrators, as programs for
/// backups do. Without administrator rights nothing changes. Afterwards it is as before: the rest of the program is not
/// to read what it may not.
pub struct Backup(());

impl Backup {
    pub fn new() -> Backup {
        let mut now = BACKUP.lock().unwrap_or_else(PoisonError::into_inner);
        now.0 += 1;
        if now.0 == 1 {
            now.1 = switch_backup(true);
        }
        Backup(())
    }
}

impl Drop for Backup {
    fn drop(&mut self) {
        let mut now = BACKUP.lock().unwrap_or_else(PoisonError::into_inner);
        now.0 -= 1;
        if now.0 == 0 && now.1 {
            switch_backup(false);
        }
    }
}

/// True when that changed something.
fn switch_backup(on: bool) -> bool {
    let mut token = null_mut();
    let mut new = TOKEN_PRIVILEGES {
        PrivilegeCount: 1,
        Privileges: [LUID_AND_ATTRIBUTES {
            Luid: Default::default(),
            Attributes: if on { SE_PRIVILEGE_ENABLED } else { 0 },
        }],
    };
    let (mut before, mut len) = (TOKEN_PRIVILEGES::default(), 0);
    // SAFETY: the name is a constant of Windows, everything else lives through the calls; the handle is owned
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let token = OwnedHandle::from_raw_handle(token);
        if LookupPrivilegeValueW(null(), SE_BACKUP_NAME, &mut new.Privileges[0].Luid) == 0 {
            return false;
        }
        let size = size_of::<TOKEN_PRIVILEGES>() as u32;
        AdjustTokenPrivileges(token.as_raw_handle(), 0, &new, size, &mut before, &mut len) != 0
            && GetLastError() != ERROR_NOT_ALL_ASSIGNED
            // lists only what is different now
            && before.PrivilegeCount == 1
    }
}

/// Total and free bytes of the drive a path lies on.
pub fn space(path: &Path) -> Option<(u64, u64)> {
    let (mut total, mut free) = (0, 0);
    // SAFETY: the text ends with 0, the numbers live through the call
    let ok = unsafe { GetDiskFreeSpaceExW(wide(path).as_ptr(), null_mut(), &mut total, &mut free) };
    (ok != 0).then_some((total, free))
}

/// The kind of a network drive, as `GetDriveTypeW` calls it.
const NETWORK: u32 = 4;

/// What Windows says about the drive or share with this root, which ends with a backslash.
fn drive(path: PathBuf, root: &str) -> Option<Drive> {
    let (total, free) = space(Path::new(root))?;
    let root = wide(root);
    let (mut label, mut system) = ([0u16; 261], [0u16; 64]);
    // SAFETY: all texts end with 0, all buffers have the lengths given
    let kind = unsafe {
        let none = null_mut();
        GetVolumeInformationW(root.as_ptr(), label.as_mut_ptr(), 261, none, none, none, system.as_mut_ptr(), 64);
        GetDriveTypeW(root.as_ptr())
    };
    let text = |b: &[u16]| String::from_utf16_lossy(b.split(|&c| c == 0).next().unwrap_or_default());
    (total > 0).then(|| Drive { path, label: text(&label), system: text(&system), total, free, local: kind != NETWORK })
}

/// The letters in use, one bit for each, and of these either those on the network or the others.
fn letters(network: bool) -> (u32, Vec<char>) {
    // SAFETY: takes nothing and returns one bit for each letter
    let bits = unsafe { GetLogicalDrives() };
    // SAFETY: the text ends with 0
    let far = |c: &char| unsafe { GetDriveTypeW(wide(format!("{c}:\\")).as_ptr()) } == NETWORK;
    let there = (0..26u8).filter(|i| bits >> i & 1 == 1).map(|i| (b'A' + i) as char);
    (bits, there.filter(|c| far(c) == network).collect())
}

/// The drives at this computer.
pub fn near_drives() -> Vec<Drive> {
    letters(false).1.into_iter().map(|c| format!("{c}:\\")).filter_map(|root| drive((&root).into(), &root)).collect()
}

/// The drives on the network by their letters, each with the question about it, which can take long.
pub fn far_drives() -> Vec<(PathBuf, impl FnOnce() -> Option<Drive> + Send + 'static)> {
    let (bits, there) = letters(true);
    let mut far: Vec<(char, String)> = there.into_iter().map(|c| (c, format!("{c}:\\"))).collect();
    // Windows keeps the letters of network drives for each logon, and administrator rights are a logon of their own
    if is_admin() {
        far.extend(saved_shares(bits));
        far.sort();
    }
    let ask = |letter: char, path: String| {
        let root = format!("{}\\", path.trim_end_matches('\\'));
        let mut d = drive(path.into(), &root)?;
        if !is_drive(&d.path) {
            // the letter is what people know, but only the path works here
            d.label = format!("{letter}: {}", d.label).trim_end().into();
        }
        Some(d)
    };
    far.into_iter().map(|(letter, path)| (PathBuf::from(&path), move || ask(letter, path))).collect()
}

/// The network drives this person has set up to come back at each logon, without the letters in `known`.
fn saved_shares(known: u32) -> Vec<(char, String)> {
    let one = |i: u32| {
        let letter = (b'A' + i as u8) as char;
        let mut path = [0u16; 1024];
        let mut len = size_of_val(&path) as u32;
        // SAFETY: the texts end with 0, the buffer has the length given
        let r = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                wide(format!("Network\\{letter}")).as_ptr(),
                wide("RemotePath").as_ptr(),
                RRF_RT_REG_SZ,
                null_mut(),
                path.as_mut_ptr().cast(),
                &mut len,
            )
        };
        let path = String::from_utf16_lossy(path.split(|&c| c == 0).next()?);
        (r == ERROR_SUCCESS && path.starts_with(r"\\")).then(|| (letter, path.trim_end_matches('\\').to_string()))
    };
    (0..26).filter(|i| known >> i & 1 == 0).filter_map(one).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_drive_is_there() {
        let all = near_drives();
        // what is read goes by the path that `tidy` makes, and by that a drive must still be found among these
        assert!(all.iter().all(|d| d.local && tidy(d.path.to_str().unwrap()) == d.path));
        let c = all.iter().find(|d| std::env::var("SystemDrive").is_ok_and(|s| d.path.starts_with(s + "\\"))).unwrap();
        assert!(c.local && c.total > c.free && !c.system.is_empty());
    }

    #[test]
    fn saved_shares_only_for_free_letters() {
        assert!(saved_shares(u32::MAX).is_empty());
        assert!(saved_shares(0).iter().all(|(_, p)| p.starts_with(r"\\") && !p.ends_with('\\')));
    }

    #[test]
    fn paths_from_outside() {
        let drive = |path: &str| is_drive(Path::new(path));
        assert!(drive("C:\\") && drive("d:") && !drive("C:\\Windows") && !drive("\\\\a") && !drive(""));
        assert_eq!([tidy("c:"), tidy(" \"D:/a b/\" "), tidy("d:\\")], ["C:\\", "D:\\a b", "D:\\"].map(PathBuf::from));
        let windows = std::env::var("SystemRoot").unwrap();
        assert!(tidy(&format!(r"{windows}\System32\..")).to_str().unwrap().eq_ignore_ascii_case(&windows));
        for path in [windows + r"\System32\..", r"\\nas\daten\".into(), r"C:\gibt es nicht\".into()] {
            let once = tidy(&path);
            assert_eq!(tidy(once.to_str().unwrap()), once);
        }
        for (path, long) in
            [(r"\\nas\x", r"\\?\UNC\nas\x"), (r"C:\a.", r"\\?\C:\a."), (r"\\?\C:\a", r"\\?\C:\a"), ("a", "a")]
        {
            assert_eq!(long_path(Path::new(path)), Path::new(long));
        }
    }

    #[test]
    fn the_right_for_backups_is_given_back() {
        let first = Backup::new();
        let second = Backup::new();
        drop(first);
        drop(second);
        // other tests read as well, and need it meanwhile
        loop {
            let now = BACKUP.lock().unwrap();
            if now.0 == 0 {
                // switching it off finds nothing to change
                return assert!(!switch_backup(false));
            }
            drop(now);
            std::thread::yield_now();
        }
    }
}
