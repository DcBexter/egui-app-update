//! The drives of this computer.

use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Fixed,
    /// Sticks, cards and everything a desktop mounted for its user.
    Removable,
    /// On another computer. Asking about it may take long.
    Network,
}

/// A drive or mount point.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Drive {
    pub root: PathBuf,
    pub kind: Kind,
}

/// All drives that can hold files to clean, sorted by their path. Network drives are listed without asking whether
/// the other computer answers, so this never waits for one. Left out are optical drives, empty card readers and, on
/// Linux, everything that is not a drive (`/proc`, `tmpfs`, images of programs).
///
/// `measure` and `walk` stay on one drive: with `/home` on a drive of its own, `/` does not include it.
#[cfg(windows)]
pub fn drives() -> Vec<Drive> {
    use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
    use windows_sys::Win32::System::Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SetThreadErrorMode};
    use windows_sys::Win32::System::WindowsProgramming::{DRIVE_FIXED, DRIVE_RAMDISK, DRIVE_REMOTE, DRIVE_REMOVABLE};
    // An empty card reader must not make Windows ask for a card.
    // SAFETY: only changes how errors of this thread are shown, and is put back below
    let mut before = 0;
    unsafe { SetThreadErrorMode(SEM_FAILCRITICALERRORS, &mut before) };
    // SAFETY: takes nothing and returns one bit per letter
    let letters = unsafe { GetLogicalDrives() };
    let found = (0..26u8)
        .filter(|n| letters & (1 << n) != 0)
        .filter_map(|n| {
            let root = [u16::from(b'A' + n), b':'.into(), b'\\'.into(), 0];
            // SAFETY: the text ends with NUL
            let kind = match unsafe { GetDriveTypeW(root.as_ptr()) } {
                DRIVE_FIXED | DRIVE_RAMDISK => Kind::Fixed,
                DRIVE_REMOVABLE => Kind::Removable,
                DRIVE_REMOTE => Kind::Network,
                _ => return None,
            };
            let root = PathBuf::from(format!("{}:\\", char::from(b'A' + n)));
            (kind == Kind::Network || root.exists()).then_some(Drive { root, kind })
        })
        .collect();
    // SAFETY: as above
    unsafe { SetThreadErrorMode(before, std::ptr::null_mut()) };
    found
}

/// All drives that can hold files to clean, sorted by their path. Network drives are listed without asking whether
/// the other computer answers, so this never waits for one. Left out are optical drives, empty card readers and, on
/// Linux, everything that is not a drive (`/proc`, `tmpfs`, images of programs).
///
/// `measure` and `walk` stay on one drive: with `/home` on a drive of its own, `/` does not include it.
#[cfg(target_os = "linux")]
pub fn drives() -> Vec<Drive> {
    mounts(&std::fs::read("/proc/self/mounts").unwrap_or_default())
}

#[cfg(target_os = "linux")]
fn mounts(table: &[u8]) -> Vec<Drive> {
    use std::os::unix::ffi::OsStringExt;
    let mut found = vec![Drive { root: "/".into(), kind: Kind::Fixed }];
    for line in table.split(|&b| b == b'\n') {
        let mut fields = line.split(|&b| b == b' ');
        let (Some(source), Some(root), Some(system)) = (fields.next(), fields.next(), fields.next()) else { continue };
        let root = PathBuf::from(std::ffi::OsString::from_vec(unescape(root)));
        let kind = match system {
            b"nfs" | b"nfs4" | b"cifs" | b"smb3" | b"ceph" | b"9p" | b"fuse.sshfs" | b"fuse.rclone" => Kind::Network,
            b"squashfs" | b"iso9660" | b"udf" | b"erofs" => continue,
            _ if !source.starts_with(b"/dev/") && system != b"zfs" => continue,
            _ if root.starts_with("/media") || root.starts_with("/run/media") => Kind::Removable,
            _ => Kind::Fixed,
        };
        // Containers mount single files.
        if kind == Kind::Network || root.is_dir() {
            found.push(Drive { root, kind });
        }
    }
    // Of drives mounted over each other only the last one is seen.
    found.sort_by(|a, b| a.root.cmp(&b.root));
    found.dedup_by(|later, kept| {
        let same = later.root == kept.root;
        if same {
            kept.kind = later.kind;
        }
        same
    });
    found
}

/// The table writes blanks and the like as a backslash and three octal digits.
#[cfg(target_os = "linux")]
fn unescape(text: &[u8]) -> Vec<u8> {
    let mut plain = Vec::with_capacity(text.len());
    let mut rest = text;
    while let Some((&first, more)) = rest.split_first() {
        let octal = more.get(..3).filter(|_| first == b'\\').and_then(|digits| {
            digits.iter().try_fold(0u8, |n, d| {
                matches!(d, b'0'..=b'7').then_some(())?;
                n.checked_mul(8)?.checked_add(d - b'0')
            })
        });
        plain.push(octal.unwrap_or(first));
        rest = if octal.is_some() { &more[3..] } else { more };
    }
    plain
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn mount_table() {
        let table = b"/dev/sda2 / ext4 rw 0 0\nproc /proc proc rw 0 0\n/dev/sda1 /tm\\160 vfat rw 0 0\n\
            tmpfs /run tmpfs rw 0 0\nnas:/x /mnt/my\\040nas nfs4 rw 0 0\n/dev/loop3 /usr squashfs ro 0 0\nbroken\n";
        let of = |root: &str, kind| Drive { root: root.into(), kind };
        assert_eq!(mounts(table), [of("/", Kind::Fixed), of("/mnt/my nas", Kind::Network), of("/tmp", Kind::Fixed)]);
        assert_eq!(unescape(b"a\\0"), b"a\\0");
    }
}
