//! What Linux says about drives, rights and times.

use crate::scan::{self, Drive};
use std::collections::BTreeSet;
use std::ffi::{CString, OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

/// Where drives are mounted that have answered.
static ROOTS: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

const NETWORK: [&str; 8] = ["nfs", "nfs4", "cifs", "smb3", "fuse.sshfs", "fuse.rclone", "9p", "davfs"];
/// What lies on a device, but is a part of the system or of a program.
const SYSTEM: [&str; 6] = ["/boot", "/efi", "/snap", "/var", "/usr", "/etc"];

#[derive(Clone, Debug, PartialEq)]
pub struct Mount {
    pub dir: PathBuf,
    /// The device, or what stands for it.
    pub source: String,
    pub system: String,
}

/// The kernel writes blanks, tabs, line ends and backslashes as `\040`.
fn unescape(b: &[u8]) -> Vec<u8> {
    let (mut out, mut i) = (Vec::new(), 0);
    while i < b.len() {
        let code = b.get(i + 1..i + 4).filter(|d| b[i] == b'\\' && d.iter().all(|c| (b'0'..=b'7').contains(c)));
        out.push(code.map_or(b[i], |d| d.iter().fold(0, |v: u8, c| v.wrapping_mul(8).wrapping_add(c - b'0'))));
        i += if code.is_some() { 4 } else { 1 };
    }
    out
}

/// Names of folders may be any bytes, not only text.
fn parse(mountinfo: &[u8]) -> Vec<Mount> {
    let mut out: Vec<Mount> = Vec::new();
    for line in mountinfo.split(|&b| b == b'\n') {
        // id parent major:minor root folder options [more] - system source options
        let mut words = line.split(|&b| b == b' ');
        let dir = words.nth(4);
        let mut tail = words.skip_while(|w| *w != b"-").skip(1);
        let (Some(dir), Some(system), Some(source)) = (dir, tail.next(), tail.next()) else { continue };
        let dir = PathBuf::from(OsString::from_vec(unescape(dir)));
        // a later one on the same folder hides the first
        out.retain(|m| m.dir != dir);
        let source = String::from_utf8_lossy(&unescape(source)).into_owned();
        out.push(Mount { dir, source, system: String::from_utf8_lossy(system).into_owned() });
    }
    out
}

/// All that is mounted, or `None` when that cannot be found out.
pub fn mounts() -> Option<Vec<Mount>> {
    std::fs::read("/proc/self/mountinfo").ok().map(|b| parse(&b))
}

/// Folders below `root` on another file system that belong to this drive all the same: the subvolumes of btrfs, each of
/// which is mounted by itself. Snapshots do not, they show the same files again. Those on the way come first.
pub fn same_drive(all: Vec<Mount>, root: &Path) -> Vec<PathBuf> {
    let deepest = all.iter().filter(|m| root.starts_with(&m.dir)).max_by_key(|m| m.dir.as_os_str().len());
    let Some(source) = deepest.filter(|m| m.system == "btrfs").map(|m| m.source.clone()) else { return Vec::new() };
    let below = |m: &Mount| m.source == source && m.dir != root && m.dir.starts_with(root) && !is_snapshots(&m.dir);
    let mut found: Vec<PathBuf> = all.into_iter().filter(below).map(|m| m.dir).collect();
    found.sort();
    found
}

/// Where snapper keeps them.
pub fn is_snapshots(dir: &Path) -> bool {
    dir.ends_with(".snapshots")
}

/// The mounts that are drives for a person, each device once.
fn for_people(all: Vec<Mount>) -> Vec<Mount> {
    let mut out: Vec<Mount> = Vec::new();
    for m in all {
        let device = m.source.starts_with("/dev/") && m.system != "squashfs" || m.system == "zfs";
        let hidden = SYSTEM.iter().any(|s| m.dir.starts_with(s))
            || m.dir.starts_with("/run") && !m.dir.starts_with("/run/media")
            || m.dir.starts_with("/mnt/wslg");
        let wanted = m.dir == Path::new("/") || (device || NETWORK.contains(&&*m.system)) && !hidden;
        if wanted {
            match out.iter_mut().find(|o| o.source == m.source && device) {
                // the same device a second time: the shorter way is the drive itself
                Some(o) if m.dir.as_os_str().len() < o.dir.as_os_str().len() => *o = m,
                Some(_) => {}
                None => out.push(m),
            }
        }
    }
    out.sort_by(|a, b| a.dir.cmp(&b.dir));
    out
}

/// Total and free bytes of the drive a path lies on.
pub fn space(path: &Path) -> Option<(u64, u64)> {
    let path = CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: zeros are a valid value of this struct of numbers
    let mut v: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: the text ends with 0, the struct lives through the call
    if unsafe { libc::statvfs(path.as_ptr(), &mut v) } != 0 {
        return None;
    }
    let free = v.f_bavail.saturating_mul(v.f_frsize);
    // what is kept for the administrator counts neither as used nor as free, as in `df`
    Some((v.f_blocks.saturating_sub(v.f_bfree).saturating_mul(v.f_frsize).saturating_add(free), free))
}

/// Year, month and day where this computer stands, from seconds since 1970.
pub fn local_date(seconds: u32) -> (i32, u32, u32) {
    // SAFETY: zeros are a valid value of this struct of numbers, it and the time live through the call
    let here = unsafe {
        let mut here: libc::tm = std::mem::zeroed();
        libc::localtime_r(&seconds.into(), &mut here);
        here
    };
    (here.tm_year + 1900, here.tm_mon as u32 + 1, here.tm_mday as u32)
}

/// Whether the drive a path lies on has a head that must move: there, much parallel reading only makes it slower.
pub fn spinning(path: &Path) -> bool {
    let Ok(dev) = path.metadata().map(|m| m.dev()) else { return false };
    let at = format!("/sys/dev/block/{}:{}", libc::major(dev), libc::minor(dev));
    // a partition has no queue of its own, but the drive above it
    ["queue", "../queue"].iter().any(|q| std::fs::read(format!("{at}/{q}/rotational")).is_ok_and(|b| b == b"1\n"))
}

/// The name a person gave the file system on a device.
fn label(source: &str) -> Option<String> {
    let device = std::fs::canonicalize(source).ok()?;
    let mut all = std::fs::read_dir("/dev/disk/by-label").ok()?.flatten();
    let hit = all.find(|e| std::fs::canonicalize(e.path()).is_ok_and(|d| d == device))?;
    // blanks are written as `\x20`
    Some(hit.file_name().to_string_lossy().replace("\\x20", " "))
}

impl Mount {
    fn is_far(&self) -> bool {
        NETWORK.contains(&&*self.system)
    }

    fn drive(self) -> Option<Drive> {
        let (total, free) = space(&self.dir)?;
        let local = !self.is_far();
        let top = self.dir == Path::new("/");
        let label = label(&self.source).unwrap_or_else(|| if top { "System".into() } else { String::new() });
        (total > 0).then_some(Drive { path: self.dir, label, system: self.system, total, free, local })
    }
}

/// The drives at this computer.
pub fn near_drives() -> Vec<Drive> {
    near(for_people(mounts().unwrap_or_default()), &ROOTS)
}

fn near(all: Vec<Mount>, roots: &Mutex<BTreeSet<PathBuf>>) -> Vec<Drive> {
    let there: Vec<PathBuf> = all.iter().map(|m| m.dir.clone()).collect();
    let questions = all.into_iter().filter(|m| !m.is_far()).map(|m| || m.drive()).collect();
    let mut found: Vec<_> = scan::answers(questions, Duration::from_secs(3)).collect();
    found.sort_by_key(|f| f.0);
    let found: Vec<Drive> = found.into_iter().map(|f| f.1).collect();
    let mut roots = roots.lock().unwrap_or_else(PoisonError::into_inner);
    // those on the network stay known for as long as they are mounted
    roots.retain(|r| there.contains(r));
    roots.extend(found.iter().map(|d| d.path.clone()));
    found
}

/// The drives on the network by their paths, each with the question about it, which can take forever.
pub fn far_drives() -> Vec<(PathBuf, impl FnOnce() -> Option<Drive> + Send + 'static)> {
    let far = for_people(mounts().unwrap_or_default()).into_iter().filter(Mount::is_far);
    let ask = |m: Mount| {
        let d = m.drive()?;
        ROOTS.lock().unwrap_or_else(PoisonError::into_inner).insert(d.path.clone());
        Some(d)
    };
    far.map(|m| (m.dir.clone(), move || ask(m))).collect()
}

/// Whether the path is that of a whole drive. Those besides `/` are known once `drives` has listed them.
pub fn is_drive(path: &Path) -> bool {
    path == Path::new("/") || ROOTS.lock().unwrap_or_else(PoisonError::into_inner).contains(path)
}

/// A path as a person or another program gives it, the way the rest wants it: whole and without links, so that what must
/// not be deleted is recognized.
pub fn tidy(path: &str) -> PathBuf {
    std::fs::canonicalize(OsStr::new(path)).unwrap_or_else(|_| path.into())
}

/// Linux has no limit that must be got around, as Windows does.
pub fn long_path(path: &Path) -> PathBuf {
    path.into()
}

pub fn is_admin() -> bool {
    // SAFETY: takes nothing and only returns a number
    unsafe { libc::geteuid() == 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_drive_is_there() {
        let all = near_drives();
        // what is read goes by the path that `tidy` makes, and by that a drive must still be found among these
        assert!(all.iter().all(|d| tidy(d.path.to_str().unwrap()) == d.path));
        let root = all.iter().find(|d| d.path == Path::new("/")).unwrap();
        assert!(root.total >= root.free && !root.system.is_empty());
        assert!(is_drive(Path::new("/")) && !is_drive(Path::new("/usr")));
    }

    #[test]
    fn a_drive_is_known_before_the_network_answers() {
        let mount = |dir: &str, system: &str| Mount { dir: dir.into(), source: "x".into(), system: system.into() };
        // one on the network that has answered before, and one that is no longer mounted
        let roots = Mutex::new(["/tmp", "/weg"].map(PathBuf::from).into());
        let found = near(vec![mount("/usr", "ext4"), mount("/tmp", "nfs4")], &roots);
        assert_eq!(found.iter().map(|d| &*d.path).collect::<Vec<_>>(), [Path::new("/usr")]);
        assert_eq!(roots.into_inner().unwrap(), ["/tmp", "/usr"].map(PathBuf::from).into());
    }

    #[test]
    fn drives_for_people() {
        let text = br"22 1 8:2 /@ / rw shared:1 - btrfs /dev/sda2 rw
23 22 8:2 /@home /home rw shared:2 - btrfs /dev/sda2 rw
24 22 0:5 / /proc rw - proc proc rw
25 22 8:1 / /boot/efi rw - vfat /dev/sda1 rw
26 22 7:0 / /snap/core/1 ro - squashfs /dev/loop0 ro
27 22 8:17 / /run/media/ich/Alte\040Fotos rw - ext4 /dev/sdb1 rw
28 22 0:50 / /mnt/nas rw - nfs4 nas:/daten rw
29 22 0:51 / /run/user/1000 rw - tmpfs tmpfs rw";
        let found: Vec<_> = for_people(parse(text)).into_iter().map(|m| m.dir).collect();
        assert_eq!(found, ["/", "/mnt/nas", "/run/media/ich/Alte Fotos"].map(PathBuf::from));
    }

    #[test]
    fn a_mount_whose_name_is_no_text() {
        let text =
            b"22 1 8:2 / / rw shared:1 - ext4 /dev/sda2 rw\n23 22 8:3 / /mnt/\xFF\\040a rw - vfat /dev/sdb1 rw\n";
        let odd = OsStr::from_bytes(b"/mnt/\xFF a");
        assert_eq!(parse(text).iter().map(|m| m.dir.as_os_str()).collect::<Vec<_>>(), [OsStr::new("/"), odd]);
    }

    #[test]
    fn subvolumes_belong_to_the_drive() {
        let m = |dir: &str, source: &str, system: &str| Mount {
            dir: dir.into(),
            source: source.into(),
            system: system.into(),
        };
        let all = || {
            vec![
                m("/", "/dev/sda2", "btrfs"),
                m("/home/x", "/dev/sda2", "btrfs"),
                m("/home", "/dev/sda2", "btrfs"),
                m("/.snapshots", "/dev/sda2", "btrfs"),
                m("/daten", "/dev/sdb1", "ext4"),
            ]
        };
        assert_eq!(same_drive(all(), Path::new("/")), ["/home", "/home/x"].map(PathBuf::from));
        assert_eq!(same_drive(all(), Path::new("/home")), ["/home/x"].map(PathBuf::from));
        assert!(same_drive(all(), Path::new("/daten/x")).is_empty());
    }
}
