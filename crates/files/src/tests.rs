//! The tests work only in folders of their own below the temp folder. `FILES_TEST_PLACES` names more folders, on
//! drives of another kind (FAT32, exFAT, a share), separated as in `PATH`. With `FILES_SYSTEM_TESTS=1` they also use
//! the real recycle bin and register a cloud folder. The CI sets both.

use std::fs;
use std::sync::atomic::AtomicUsize;

use super::*;

/// A folder of its own, removed at the end: a.log (5 bytes), sub/b.log (3), sub/keep.txt (1), sub/empty/.
struct Scratch(PathBuf);

impl std::ops::Deref for Scratch {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn scratch_in(base: &Path) -> Scratch {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let dir = base.join(format!("files-test-{}-{}", std::process::id(), COUNT.fetch_add(1, Relaxed)));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("sub/empty")).unwrap();
    fs::write(dir.join("a.log"), b"12345").unwrap();
    fs::write(dir.join("sub/b.log"), b"123").unwrap();
    fs::write(dir.join("sub/keep.txt"), b"1").unwrap();
    Scratch(dir)
}

fn scratch() -> Scratch {
    scratch_in(&std::env::temp_dir())
}

/// The temp folder and the drives of another kind.
fn places() -> Vec<PathBuf> {
    let more = std::env::var_os("FILES_TEST_PLACES").unwrap_or_default();
    let more = std::env::split_paths(&more).filter(|p| !p.as_os_str().is_empty()).collect::<Vec<_>>();
    std::iter::once(std::env::temp_dir()).chain(more).collect()
}

fn system_tests() -> bool {
    std::env::var_os("FILES_SYSTEM_TESTS").is_some_and(|v| v == "1")
}

static GO: AtomicBool = AtomicBool::new(false);

fn is_log(e: &Entry) -> bool {
    e.name.to_string_lossy().ends_with(".log")
}

/// Removes for good whatever `which` takes.
fn clean(dir: &Path, which: &(dyn Fn(&Entry) -> bool + Sync)) -> Gone {
    remove(&open(dir), which, Way::ForGood, &GO)
}

fn open(dir: &Path) -> Place {
    Place::open_if(dir, &|_| true).unwrap()
}

/// Points `link` at `target`: a junction on Windows (needs no rights), a symlink on Linux.
fn point_at(link: &Path, target: &Path) -> bool {
    #[cfg(unix)]
    return std::os::unix::fs::symlink(target, link).is_ok();
    // The path is put together by its parts: mklink reads a "/" as a switch.
    #[cfg(windows)]
    return std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(link.components().collect::<PathBuf>())
        .arg(target.components().collect::<PathBuf>())
        .output()
        .is_ok_and(|out| out.status.success());
}

/// Removes only the link, never what is behind it.
fn unlink(link: &Path) {
    let _ = fs::remove_dir(link);
    let _ = fs::remove_file(link);
}

/// A file from an archive has an old time and is new all the same.
#[test]
fn unpacked_files_are_new() {
    let dir = scratch();
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(1000 * 24 * 60 * 60);
    fs::File::options().write(true).open(dir.join("a.log")).unwrap().set_modified(old).unwrap();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    let day = now - 24 * 60 * 60;
    let gone = clean(&dir, &|e| {
        assert!(e.name != "a.log" || e.modified < day);
        e.touched() < day
    });
    assert_eq!((gone.files, gone.folders, gone.skipped.len()), (0, 0, 0));
    assert_eq!(Info::default().touched, i64::MAX, "an unknown time is not an old one");
    assert_eq!((latest([0, 0]), latest([0, 5, 3])), (i64::MAX, 5), "zero stands for an unknown time");
}

/// Sockets and pipes are told apart, not counted and not removed.
#[test]
fn special_files_stay() {
    let dir = scratch();
    let sum = measure(&dir, &GO);
    #[cfg(unix)]
    let _socket = std::os::unix::net::UnixListener::bind(dir.join("socket")).unwrap();
    #[cfg(windows)]
    let _socket = windows_socket(&dir.join("socket"));
    assert_eq!(Sum { newest: sum.newest, ..measure(&dir, &GO) }, sum);
    let gone = clean(&dir, &|e| {
        assert_eq!(e.special(), e.name == "socket");
        true
    });
    assert_eq!((gone.files, gone.folders), (3, 2));
    assert_eq!(gone.skipped.iter().map(|s| s.why).collect::<Vec<_>>(), [Why::Special]);
    assert!(fs::symlink_metadata(dir.join("socket")).is_ok());
}

/// Listens on a socket in the file system, as `std` does on Linux.
#[cfg(windows)]
fn windows_socket(path: &Path) -> std::os::windows::io::OwnedSocket {
    use std::os::windows::io::{AsRawSocket, FromRawSocket, OwnedSocket};
    use windows_sys::Win32::Networking::WinSock::{AF_UNIX, SOCK_STREAM, SOCKADDR_UN, bind, socket};
    // This starts the network of Windows for the program.
    drop(std::net::UdpSocket::bind("127.0.0.1:0"));
    let mut address = SOCKADDR_UN { sun_family: AF_UNIX, sun_path: [0; 108] };
    let text = path.to_str().unwrap();
    assert!(text.len() < 108);
    address.sun_path.iter_mut().zip(text.bytes()).for_each(|(to, from)| *to = from as _);
    // SAFETY: the address lives through the call, its size is passed, and the socket is new and owned by nobody else
    unsafe {
        let socket = OwnedSocket::from_raw_socket(socket(AF_UNIX.into(), SOCK_STREAM, 0) as u64);
        let done = bind(socket.as_raw_socket() as usize, (&raw const address).cast(), size_of_val(&address) as i32);
        assert_eq!(done, 0, "{}", io::Error::last_os_error());
        socket
    }
}

/// Every file is asked about for the last time exactly once, so that a caller can count along.
#[test]
fn the_last_question_is_marked() {
    let dir = scratch();
    let last = AtomicUsize::new(0);
    let gone = clean(&dir, &|e| {
        last.fetch_add(usize::from(e.last()), Relaxed);
        true
    });
    assert_eq!((last.into_inner(), gone.files, gone.folders), (5, 3, 2));
}

/// Counting, removing by name, read-only files, folders, and the place itself, on every kind of drive there is.
#[test]
fn every_kind_of_drive() {
    for base in places() {
        let dir = scratch_in(&base);
        let sum = measure(&dir, &GO);
        assert_eq!((sum.files, sum.folders, sum.bytes, sum.denied), (3, 2, 9, 0), "{base:?}");
        assert!(sum.newest > 1_700_000_000, "{base:?}");

        let gone = clean(&dir, &|e| e.is_folder || is_log(e));
        assert_eq!((gone.files, gone.folders, gone.bytes), (2, 1, 8), "{base:?}: {:?}", gone.skipped);
        assert_eq!(gone.skipped, [], "a folder that is not empty is not worth a word");
        assert!(dir.join("sub/keep.txt").exists() && !dir.join("sub/empty").exists());
        let refused = open(&dir).remove_empty().unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::DirectoryNotEmpty, "{base:?}");

        let kept = dir.join("sub").join("keep.txt");
        read_only(&kept, true);
        read_only(&dir.join("sub"), cfg!(windows));
        let said = AtomicBool::new(false);
        let gone = clean(&dir, &|e| {
            said.fetch_or(e.readonly() && !e.is_folder, Relaxed);
            true
        });
        assert!(said.into_inner(), "{base:?}");
        assert_eq!((gone.files, gone.folders, gone.skipped.len()), (1, 1, 0), "{base:?}: {:?}", gone.skipped);

        // A folder that is not empty keeps its attribute: with it goes its icon.
        fs::create_dir(dir.join("sub")).unwrap();
        fs::write(&kept, b"1").unwrap();
        read_only(&dir.join("sub"), cfg!(windows));
        let gone = clean(&dir, &|e| e.is_folder);
        assert_eq!((gone.folders, gone.skipped.len()), (0, 0), "{base:?}");
        assert_eq!(fs::metadata(dir.join("sub")).unwrap().permissions().readonly(), cfg!(windows), "{base:?}");
        assert_eq!(clean(&dir, &|_| true).folders, 1, "{base:?}");

        // More than one part of files, and names of every length.
        for n in 0..300 {
            fs::write(dir.join(format!("{n}-{}", "x".repeat(n % 200))), [0; 10]).unwrap();
        }
        assert_eq!(measure(&dir, &GO).bytes, 3000);
        let gone = clean(&dir, &|_| true);
        assert_eq!((gone.files, gone.folders, gone.bytes), (300, 0, 3000), "{base:?}: {:?}", gone.skipped);
        open(&dir).remove_empty().unwrap();
        assert!(!dir.exists(), "{base:?}");
    }
}

fn read_only(file: &Path, on: bool) {
    let mut rights = fs::metadata(file).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    rights.set_readonly(on);
    fs::set_permissions(file, rights).unwrap();
}

/// A folder goes only when the caller takes it. What is in it is decided on its own.
#[test]
fn folders_stay_unless_accepted() {
    let dir = scratch();
    let gone = clean(&dir, &|e| !e.is_folder);
    assert_eq!((gone.files, gone.folders), (3, 0));
    assert!(dir.join("sub/empty").is_dir());
    let gone = clean(&dir, &|e| e.is_folder && e.name == "empty");
    assert_eq!((gone.folders, gone.skipped.len()), (1, 0));
    assert!(dir.join("sub").is_dir());
}

#[test]
fn flat_leaves_subfolders_alone() {
    let dir = scratch();
    let asked = Mutex::new(Vec::new());
    let gone = remove(
        &open(&dir).flat(),
        &|e| {
            asked.lock().unwrap().push(e.name.to_os_string());
            true
        },
        Way::ForGood,
        &GO,
    );
    assert_eq!((gone.files, gone.folders), (1, 0));
    assert!(asked.lock().unwrap().iter().all(|name| name == "a.log"));
    assert!(dir.join("sub/b.log").exists());
}

/// Regression for finding P1: `..` must not let removal leave the folder that was opened.
#[test]
fn parent_references_are_refused() {
    let dir = scratch();
    assert!(Place::open_if(&dir.join("sub/empty/.."), &|_| true).is_err());
}

#[test]
fn drives_are_never_a_place() {
    let root = std::env::temp_dir().ancestors().last().unwrap().to_path_buf();
    assert!(Place::open_if(&root, &|_| true).is_err());
    #[cfg(unix)]
    for base in places().iter().skip(1) {
        assert!(Place::open_if(base, &|_| true).is_err(), "{base:?} is mounted in a folder");
    }
    // For the files directly in it, it is one, when the caller says so.
    let flat = Place::open_flat_if(&root, &|real| real.parent().is_none()).unwrap();
    let gone = remove(&flat, &|e| !e.is_folder && e.name == "files-test-nothing", Way::ForGood, &GO);
    assert_eq!((gone.files, gone.skipped.len()), (0, 0));
    assert!(flat.into_bin(&|_| false, &GO).is_err());
    for base in places().iter().skip(1) {
        let file = base.join(format!("files-test-{}-top.log", std::process::id()));
        for way in [Way::ForGood, Way::Bin] {
            fs::write(&file, b"12").unwrap();
            let gone = remove(
                &Place::open_flat_if(base, &|_| true).unwrap(),
                &|e| *e.name == *file.file_name().unwrap(),
                way,
                &GO,
            );
            let stays = u64::from(file.exists());
            assert_eq!((gone.files, gone.skipped.len() as u64), (1 - stays, stays), "{base:?} {way:?}");
            assert!(stays == 0 || way == Way::Bin && base.to_string_lossy().starts_with(r"\\"), "{base:?} {way:?}");
        }
        let _ = fs::remove_file(&file);
        let place = Place::open_flat_if(base, &|_| true).unwrap();
        for (note, entry) in in_bin(&place.real().join(file.file_name().unwrap())) {
            fs::remove_file(note).unwrap();
            fs::remove_file(entry).unwrap();
        }
    }
    let dir = scratch();
    assert!(Place::open_if(&dir, &|_| false).is_err());
    assert!(Place::open_flat_if(&dir, &|_| false).is_err());
    assert!(Place::open_if(&dir.join("a.log"), &|_| true).is_err(), "a file is no place");
}

/// Takes the right to list a folder from everybody, and gives it back.
fn lock_up(folder: &Path, on: bool) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(folder, fs::Permissions::from_mode(if on { 0 } else { 0o755 })).unwrap();
    }
    #[cfg(windows)]
    {
        let what = if on { "/deny" } else { "/remove:d" };
        let whom = if on { "*S-1-1-0:(RD)" } else { "*S-1-1-0" };
        let folder = folder.components().collect::<PathBuf>();
        assert!(std::process::Command::new("icacls").arg(folder).args([what, whom]).output().unwrap().status.success());
    }
}

/// Something mounted in a folder is another place, as a link is: it stays, and so does everything on it. Needs the
/// rights of an administrator, so only with `FILES_SYSTEM_TESTS=1`.
#[test]
fn mounted_drives_stay() {
    if !system_tests() {
        return;
    }
    // Windows mounts whole drives, Linux here a folder of the same drive and one of another.
    for base in places().into_iter().filter(|base| cfg!(unix) || base.components().count() == 2) {
        let (dir, there) = (scratch(), scratch_in(&base));
        let point = dir.join("sub").join("empty");
        let undo = mount(&base, &there, &point);
        let inside = Place::open_if(&point.join(""), &|_| true).is_ok();
        // What was mounted after the folder was listed is not entered either.
        let sub = sys::reopen(&open_plain(&dir.join("sub")).unwrap()).unwrap();
        let mut seen = 0;
        if let Ok(point) = sys::open_folder(&sub, OsStr::new("empty")) {
            let _ = sys::list(&point, &sys::Volume::default(), &mut |_, _| {
                seen += 1;
                true
            });
        }
        drop(sub);
        let sum = measure(&dir, &GO);
        let gone = clean(&dir, &|_| true);
        run(undo);
        assert!(!inside && seen == 0, "{base:?}");
        assert_eq!((sum.files, sum.folders, sum.denied), (3, 1, 0), "{base:?}");
        assert_eq!((gone.files, gone.folders, gone.links), (3, 0, 0), "{base:?}");
        assert_eq!(gone.skipped.iter().map(|s| s.why).collect::<Vec<_>>(), [Why::Link], "{base:?}");
        assert_eq!(measure(&there, &GO).files, 3, "{base:?}");
    }
}

/// Mounts `there`, or on Windows its whole drive, and returns the command that undoes it.
fn mount(drive: &Path, there: &Path, point: &Path) -> std::process::Command {
    let mut undo;
    if cfg!(windows) {
        let mut ask = std::process::Command::new("mountvol");
        ask.arg(drive).arg("/L");
        let volume = run(ask);
        let mut mount = std::process::Command::new("mountvol");
        mount.arg(point).arg(volume.trim());
        run(mount);
        undo = std::process::Command::new("mountvol");
        undo.arg(point).arg("/D");
    } else {
        let mut mount = std::process::Command::new("sudo");
        mount.args(["-n", "mount", "--bind"]).arg(there).arg(point);
        run(mount);
        undo = std::process::Command::new("sudo");
        undo.args(["-n", "umount"]).arg(point);
    }
    undo
}

fn run(mut command: std::process::Command) -> String {
    let done = command.output().unwrap();
    assert!(done.status.success(), "{done:?}");
    String::from_utf8_lossy(&done.stdout).into_owned()
}

/// Regression for finding P5: an unreadable folder is reported as denied, not silently skipped.
#[test]
fn unreadable_folder_is_reported() {
    let dir = scratch();
    let locked = dir.join("sub/empty");
    fs::write(locked.join("hidden.log"), b"12345").unwrap();
    lock_up(&locked, true);
    // Under Windows an administrator with the right for backups can list it as well. That changes nothing here.
    let as_root = cfg!(unix) && fs::read_dir(&locked).is_ok();
    let sum = measure(&dir, &GO);
    let tree = tree::build(&dir, 9, &GO);
    let alone = measure(&locked, &GO);
    let gone = clean(&dir, &|_| true);
    lock_up(&locked, false);
    if as_root {
        return;
    }
    assert_eq!((sum.denied, sum.files, sum.folders), (1, 3, 2));
    assert_eq!(tree.sum, sum);
    assert_eq!(alone, Sum { denied: 1, ..Sum::default() });
    assert_eq!(gone.skipped.len(), 1, "{:?}", gone.skipped);
    assert!(gone.skipped[0].path.ends_with("empty") && gone.skipped[0].why == Why::Denied);
    assert!(locked.join("hidden.log").exists());
}

/// A file another program holds is reported, but only when it was meant to go at all.
#[cfg(windows)]
#[test]
fn held_files_are_locked() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = scratch();
    let hold = |name: &str| fs::OpenOptions::new().read(true).share_mode(0).open(dir.join(name)).unwrap();
    let _held = [hold("a.log"), hold("sub/keep.txt")];
    let gone = clean(&dir, &|e| e.is_folder || is_log(e));
    assert_eq!(gone.files, 1);
    assert_eq!(gone.skipped.iter().map(|s| s.why).collect::<Vec<_>>(), [Why::Locked], "{:?}", gone.skipped);

    // A program that runs may be renamed, but not removed.
    let program = dir.join("sub").join("sleeps.exe");
    fs::copy(Path::new(&std::env::var_os("WINDIR").unwrap()).join("System32/PING.EXE"), &program).unwrap();
    let mut runs = std::process::Command::new(&program);
    let mut runs = runs.args(["-n", "30", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
    let gone = clean(&dir, &|e| e.name == "sleeps.exe");
    runs.kill().unwrap();
    runs.wait().unwrap();
    assert_eq!(gone.skipped.iter().map(|s| s.why).collect::<Vec<_>>(), [Why::Locked], "{:?}", gone.skipped);
}

/// A program that reads a file with all sharing allowed (a virus scanner) does not keep its folder.
#[cfg(windows)]
#[test]
fn files_being_read_go_with_their_folder() {
    let dir = scratch();
    let _reads = fs::File::open(dir.join("sub").join("b.log")).unwrap();
    let mut rights = fs::metadata(dir.join("sub")).unwrap().permissions();
    // On a folder this means nothing.
    rights.set_readonly(true);
    fs::set_permissions(dir.join("sub"), rights).unwrap();
    let gone = clean(&dir, &|_| true);
    assert_eq!((gone.files, gone.folders, gone.skipped.len()), (3, 2, 0), "{:?}", gone.skipped);
}

/// Names that Windows programs cannot open by path, and names that are not text.
#[test]
fn strange_names() {
    let dir = scratch();
    #[cfg(windows)]
    let names: Vec<OsString> = {
        use std::os::windows::ffi::OsStringExt;
        let broken = OsString::from_wide(&[0x61, 0xd800, 0x62]);
        [vec![broken], ["dot.", "blank ", "NUL", "con.txt", "ä\u{1f600}"].map(OsString::from).to_vec()].concat()
    };
    #[cfg(unix)]
    let names: Vec<OsString> = {
        use std::os::unix::ffi::OsStringExt;
        let broken = OsString::from_vec(vec![b'a', 0xff, 0xfe]);
        [vec![broken], ["back\\slash", " ", "new\nline", "*", "ä\u{1f600}"].map(OsString::from).to_vec()].concat()
    };
    // Verbatim on Windows, so that these names are taken as they are.
    let real = fs::canonicalize(&*dir).unwrap();
    for name in &names {
        fs::write(real.join(name), b"1").unwrap();
        fs::create_dir(real.join("sub").join(name)).unwrap();
        fs::write(real.join("sub").join(name).join(name), b"1").unwrap();
    }
    let seen = Mutex::new(HashSet::new());
    walk(&dir, &|e| {
        seen.lock().unwrap().insert(e.name.to_os_string());
        Go::Into
    });
    let seen = seen.into_inner().unwrap();
    assert!(names.iter().all(|name| seen.contains(name)), "{seen:?}");
    assert_eq!(measure(&dir, &GO).files, 3 + 12);
    let gone = clean(&dir, &|_| true);
    assert_eq!((gone.files, gone.folders, gone.skipped.len()), (15, 8, 0), "{:?}", gone.skipped);
}

/// Hangs `levels` folders below each other, each with a file whose name is as long: two halves, the second one moved
/// into the first as `joint`. Says where that is, and where it came from.
fn deep(dir: &Path, name: &str, levels: usize, joint: &str) -> (PathBuf, PathBuf) {
    let real = fs::canonicalize(dir).unwrap();
    let half = |root: &str| {
        let mut path = real.join(root);
        fs::create_dir(&path).unwrap();
        for _ in 0..levels / 2 {
            fs::write(path.join("g".repeat(name.len())), b"").unwrap();
            path.push(name);
            fs::create_dir(&path).unwrap();
        }
        fs::write(path.join("f"), [0; 50]).unwrap();
        path
    };
    let top = half("top");
    half("other");
    let (joint, other) = (top.join(joint), real.join("other"));
    fs::rename(&other, &joint).unwrap();
    (joint, other)
}

/// Regression for finding P7: no depth may overflow the stack, use up the handles or stay on the disk.
#[test]
fn deeper_and_longer_than_any_path() {
    // Windows takes 32,767 characters. Linux takes 4,096 at once and has no limit below an open folder.
    let long = "n".repeat(200);
    for (name, levels) in if cfg!(windows) { [("d", 2000), (&*long, 160)] } else { [("d", 3800), (&*long, 36)] } {
        let dir = scratch();
        deep(&dir, name, levels, "o");
        let sum = measure(&dir, &GO);
        let levels = levels as u64;
        assert_eq!((sum.files, sum.folders, sum.bytes, sum.denied), (5 + levels, 4 + levels, 109, 0));
        let tree = tree::build(&dir, u32::MAX, &GO);
        assert_eq!(tree.sum, sum);
        let mut depth = 0;
        let mut node = &tree;
        while let Some(child) = node.children.first() {
            (node, depth) = (child, depth + 1);
        }
        assert_eq!(depth, (levels as usize + 2).min(1000));

        // Stopped at the bottom, everything above is let go of at once.
        let stop = AtomicBool::new(false);
        let at_bottom = |e: &Entry| {
            if e.name == "f" {
                stop.store(true, Relaxed);
            }
            false
        };
        let gone = remove(&open(&dir), &at_bottom, Way::ForGood, &stop);
        assert_eq!(gone.skipped.last().map(|s| s.why), Some(Why::Stopped));

        let gone = clean(&dir, &|_| true);
        assert_eq!((gone.files, gone.folders), (sum.files, sum.folders), "{:?}", gone.skipped.first());
        assert_eq!(gone.bytes, 109);
    }
}

/// Where paths end on Windows, the numbers of the folders go on, so everything is counted. What crosses the end stays
/// and is reported. Moved back to where paths are short, the rest goes too: nothing was lost without being counted.
#[cfg(windows)]
#[test]
fn deeper_than_windows() {
    let clean_twice = |dir: &Path, (joint, other): (PathBuf, PathBuf)| {
        let gone = clean(dir, &|_| true);
        assert!(!gone.skipped.is_empty() && joint.exists(), "{} {}", gone.files, gone.folders);
        fs::rename(joint, other).unwrap();
        let rest = clean(dir, &|_| true);
        assert!(rest.skipped.is_empty() && rest.files > 0, "{:?}", rest.skipped.first().map(|s| s.why));
        assert_eq!((gone.files + rest.files, gone.folders + rest.folders), (205, 204));
        assert!(open(dir).remove_empty().is_ok());
        gone.skipped
    };
    // Windows counts the path from the root of the drive. One folder ends at each of these places.
    for end in [32_735, 32_740, 32_755, 32_766, 32_767, 32_768, 32_775] {
        let dir = scratch();
        let before =
            fs::canonicalize(&*dir).unwrap().as_os_str().len() - r"\\?\C:".len() + r"\top".len() + 100 * 201 + 1;
        let moved = deep(&dir, &"n".repeat(200), 200, &"o".repeat((end - before - 1) % 201 + 1));
        let sum = measure(&dir, &GO);
        // On some computers a driver puts the name of the drive in front (`\Device\HarddiskVolume12`) and then refuses
        // what would only fit without it. Nothing leads there, so it is reported.
        let refused = sum.denied > 0 && (32_740..=32_767).contains(&end);
        assert_eq!((sum.files, sum.folders, sum.denied) == (205, 204, 0), !refused, "{end}: {sum:?}");
        let skipped = clean_twice(&dir, moved);
        // The folder and the file beside it, whose name is as long.
        assert!(refused || skipped.len() == 2, "{end}: {}", skipped.len());
        assert!(skipped.iter().all(|s| s.why == Why::Failed), "{end}: {:?}", skipped[0].why);
    }
    // Other file systems may not reach everything there. What they miss is reported.
    for base in places().into_iter().filter(|base| base.components().count() == 2) {
        let dir = scratch_in(&base);
        let moved = deep(&dir, &"n".repeat(200), 200, "o");
        let sum = measure(&dir, &GO);
        println!("{base:?}: {} files, {} denied", sum.files, sum.denied);
        assert_eq!((sum.files, sum.folders) == (205, 204), sum.denied == 0, "{base:?}");
        clean_twice(&dir, moved);
    }
}

/// Where paths end on Windows, nothing changes its place, not even for a moment: what was not accepted is still where it
/// was, and every path in the report leads to something. At each length around the end, because Windows opens some
/// things there that it would not let back in.
#[cfg(windows)]
#[test]
fn nothing_moves_where_paths_end() {
    for end in 32_736..=32_770 {
        let dir = scratch();
        let real = fs::canonicalize(&*dir).unwrap();
        let (mut top, other) = (real.join("top"), real.join("other"));
        top.extend(vec!["n".repeat(200); 81]);
        let mut below = PathBuf::new();
        below.extend(vec!["n".repeat(200); 81]);
        below.push("node");
        fs::create_dir_all(&top).unwrap();
        fs::create_dir_all(other.join(&below).join("in")).unwrap();
        fs::write(other.join(&below).join("keep.txt"), b"1").unwrap();
        fs::write(other.join(&below).join("in").join("f".repeat(40)), b"1").unwrap();
        // From the root of the drive, `node` ends at `end`.
        let rest = end - (top.as_os_str().len() - r"\\?\C:".len()) - below.as_os_str().len() - 2;
        let joint = top.join("o".repeat(rest));
        fs::rename(&other, &joint).unwrap();

        let gone = clean(&dir, &|e| e.name == "in" || e.name.to_string_lossy().starts_with("ff"));
        let mut names: Vec<_> = fs::read_dir(&*dir).unwrap().map(|e| e.unwrap().file_name()).collect();
        names.sort();
        assert_eq!(names, ["a.log", "sub", "top"], "{end}");
        // Back to where paths are short, to see what is there.
        fs::rename(&joint, &other).unwrap();
        assert!(other.join(&below).join("keep.txt").exists(), "{end}");
        let joint = joint.strip_prefix(&real).unwrap();
        for skip in &gone.skipped {
            let inside = skip.path.strip_prefix(open(&dir).real()).unwrap().strip_prefix(joint).unwrap();
            assert!(other.join(inside).exists(), "{end}: {:?}", skip.why);
        }
        // What was accepted is gone or reported.
        let left = other.join(&below).join("in").exists();
        assert_eq!(left, !gone.skipped.is_empty(), "{end}: {} {}", gone.files, gone.folders);
    }
}

/// A deep tree with something left to do on every level keeps many folders open, more than a program gets at first.
/// Afterwards the limit is what it was. In a process of its own, because the limit is for all tests at once.
#[cfg(unix)]
#[test]
fn more_open_folders_than_usual() {
    if std::env::var_os("FILES_FEW_HANDLES").is_none() {
        let mut again = std::process::Command::new("sh");
        again.args(["-c", "ulimit -Sn 1024 && exec \"$0\" --exact tests::more_open_folders_than_usual"]);
        let done = again.arg(std::env::current_exe().unwrap()).env("FILES_FEW_HANDLES", "1").output().unwrap();
        assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stdout));
        return;
    }
    let limit = || {
        let mut now = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
        // SAFETY: the struct is valid
        assert_eq!(unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut now) }, 0);
        now.rlim_cur
    };
    assert_eq!(limit(), 1024);
    let dir = scratch();
    let mut path = dir.to_path_buf();
    for _ in 0..1500 {
        path.push("d");
        fs::create_dir(&path).unwrap();
        fs::create_dir(path.with_file_name("e")).unwrap();
    }
    let sum = measure(&dir, &GO);
    assert_eq!((sum.folders, sum.denied), (3002, 0));
    let gone = clean(&dir, &|_| true);
    assert_eq!((gone.folders, gone.skipped.len()), (3002, 0));
    assert_eq!(limit(), 1024);
}

/// Links are never counted and never followed: the target outside the place survives.
#[test]
fn links_are_not_followed() {
    let (dir, outside) = (scratch(), scratch());
    let link = dir.join("sub").join("link");
    assert!(point_at(&link, &outside));
    assert_eq!(measure(&dir, &GO), Sum { newest: measure(&dir, &GO).newest, ..measure(&outside, &GO) });
    assert_eq!(measure(&link, &GO), Sum { denied: 1, ..Sum::default() }, "a link is not a folder to measure");
    assert!(Place::open_if(&link, &|_| true).is_err());
    assert!(Place::open_if(&link.join(""), &|_| true).is_err(), "nor with a separator at the end");
    let gone = clean(&dir, &|e| !e.is_link);
    assert_eq!(
        (gone.files, gone.links, gone.folders, gone.skipped.len()),
        (3, 0, 1, 0),
        "a link stays unless accepted"
    );

    // Swapped in after the listing: opened from the parent it shows nothing of the target.
    let sub = open_plain(&dir.join("sub")).unwrap();
    let mut seen = 0;
    if let Ok(link) = sys::open_folder(&sub, OsStr::new("link")) {
        sys::list(&link, &sys::Volume::of(&link), &mut |_, _| {
            seen += 1;
            true
        })
        .unwrap();
    }
    assert_eq!(seen, 0);
    drop(sub);

    // Accepted, the link goes itself, and so its folder can go too. The target stays.
    let gone = clean(&dir, &|_| true);
    assert_eq!((gone.files, gone.links, gone.folders, gone.skipped.len()), (0, 1, 1, 0), "{:?}", gone.skipped);
    assert!(!dir.join("sub").exists());
    assert_eq!(measure(&outside, &GO).files, 3);
}

/// A link in the middle of the path is resolved, and `real` says where it led to. The same folder opened directly
/// names the same place.
#[test]
fn real_names_the_place_behind_a_link() {
    let dir = scratch();
    let link = dir.join("link");
    assert!(point_at(&link, &dir.join("sub")));
    let through = open(&link.join("empty"));
    let direct = open(&dir.join("sub").join("empty"));
    assert_eq!(through.real(), direct.real());
    assert!(through.real().ends_with("sub/empty"), "{:?}", through.real());
    assert!(!through.real().to_string_lossy().starts_with(r"\\?\"));
    unlink(&link);
}

/// While `remove` runs, a folder inside the place is swapped back and forth between a real folder and a link to a
/// folder outside. Nothing outside may go missing.
#[test]
fn swapped_links_during_removal_leave_outside_alone() {
    let (dir, outside) = (scratch(), scratch());
    for i in 0..200 {
        let sub = dir.join(format!("bulk{i}"));
        fs::create_dir_all(&sub).unwrap();
        for j in 0..20 {
            fs::write(sub.join(format!("f{j}.log")), b"x").unwrap();
        }
    }
    let swap = dir.join("sub").join("swap");
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            for round in 0.. {
                if done.load(Relaxed) {
                    break;
                }
                unlink(&swap);
                if round % 2 == 0 {
                    point_at(&swap, &outside);
                } else if fs::create_dir(&swap).is_ok() {
                    let _ = fs::write(swap.join("inside.log"), b"x");
                }
            }
        });
        let gone = clean(&dir, &|e| !e.is_folder);
        assert!(gone.files >= 4000, "the bulk folders are emptied: {}", gone.files);
        for _ in 0..50 {
            clean(&dir, &|_| true);
        }
        done.store(true, Relaxed);
    });
    unlink(&swap);
    assert_eq!(measure(&outside, &GO).files, 3);
}

/// A file with two names takes up its bytes once, and frees them only when both are gone. FAT and exFAT have no such
/// files, all other drives must.
#[test]
fn hard_links_count_once() {
    for base in places() {
        let (dir, outside) = (scratch_in(&base), scratch_in(&base));
        let linked = fs::hard_link(dir.join("a.log"), dir.join("sub").join("twin.log"));
        #[cfg(windows)]
        let fat = matches!(sys::Volume::of(&open_plain(&base).unwrap()), sys::Volume::Without);
        #[cfg(unix)]
        let fat = base.ends_with("fat32");
        assert_eq!(linked.is_err(), fat, "{base:?}: {linked:?}");
        if fat {
            continue;
        }
        fs::hard_link(dir.join("sub").join("b.log"), outside.join("other.txt")).unwrap();
        let sum = measure(&dir, &GO);
        assert_eq!((sum.files, sum.bytes), (4, 9), "{base:?}");
        assert_eq!(tree::build(&dir, 1, &GO).sum, sum);
        let gone = clean(&dir, &is_log);
        assert_eq!((gone.files, gone.bytes), (3, 5), "b.log still has a name outside, {base:?}");
        assert_eq!(fs::read(outside.join("other.txt")).unwrap(), b"123");
    }
}

/// When one name of a file goes, the system notes a change. The other name is not new because of that.
#[test]
fn hard_links_do_not_get_younger() {
    let dir = scratch();
    for n in 0..20 {
        fs::hard_link(dir.join("a.log"), dir.join(format!("{n}.log"))).unwrap();
    }
    let touched = Mutex::new(0);
    walk(&dir, &|e| {
        let mut touched = touched.lock().unwrap();
        *touched = e.touched().max(*touched);
        Go::Into
    });
    let touched = touched.into_inner().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1500));
    let gone = clean(&dir, &|e| !e.is_folder && e.touched() <= touched);
    assert_eq!((gone.files, gone.bytes, gone.skipped.len()), (23, 9, 0));
}

/// What a file is long and what it takes up are two things.
#[cfg(windows)]
#[test]
fn sparse_files_free_little() {
    use std::os::windows::io::AsRawHandle;
    let dir = scratch();
    let file = fs::File::create(dir.join("sparse.log")).unwrap();
    let mut len = 0;
    // SAFETY: the file is open, nothing goes in or out
    let ok = unsafe {
        windows_sys::Win32::System::IO::DeviceIoControl(
            file.as_raw_handle(),
            windows_sys::Win32::System::Ioctl::FSCTL_SET_SPARSE,
            std::ptr::null(),
            0,
            std::ptr::null_mut(),
            0,
            &mut len,
            std::ptr::null_mut(),
        )
    };
    assert_ne!(ok, 0);
    file.set_len(1 << 30).unwrap();
    drop(file);
    let sum = measure(&dir, &GO);
    let gone = clean(&dir, &|_| true);
    assert_eq!((gone.bytes, gone.on_disk), (sum.bytes, sum.on_disk));
    assert!(gone.bytes > 1 << 30 && gone.on_disk < 1 << 20);
}

/// Several threads must count exactly what one thread counts, and the tree must agree.
#[test]
fn any_number_of_threads_counts_the_same() {
    let dir = scratch();
    for i in 0..200 {
        let sub = dir.join(format!("many{i}")).join("inner");
        fs::create_dir_all(&sub).unwrap();
        for j in 0..5 {
            fs::write(sub.join(format!("g{j}.bin")), vec![0u8; i]).unwrap();
        }
    }
    let count = |threads: usize| {
        let parts = crawl(&dir, &GO, threads, &|| 0u64, &|n: &mut u64, e: &Entry| {
            *n += e.bytes * u64::from(!e.is_folder);
            Go::Into
        });
        parts.iter().sum::<u64>()
    };
    let bytes = 9 + 5 * (0..200).sum::<u64>();
    assert_eq!((count(1), count(4), count(64)), (bytes, bytes, bytes));
    let tree = tree::build(&dir, 1, &GO);
    assert_eq!(tree.sum, measure(&dir, &GO));
    assert_eq!((tree.children.len(), &*tree.children[0].name), (201, OsStr::new("many199")));
    assert_eq!((tree.children[0].sum.bytes, tree.children[0].children.len()), (995, 0));
}

/// What a tree is built from: numbers of folders without a gap, and what names of one file have in common.
#[test]
fn a_tree_can_be_built_from_the_entries() {
    let dir = scratch();
    for i in 0..30 {
        fs::create_dir_all(dir.join(format!("n{i}/.inner"))).unwrap();
        fs::write(dir.join(format!("n{i}/.inner/x")), vec![0u8; i]).unwrap();
    }
    fs::hard_link(dir.join("n3/.inner/x"), dir.join("again")).unwrap();
    type Seen = Vec<(String, u32, u32, Option<u64>, bool)>;
    let each = |seen: &mut Seen, e: &Entry| {
        assert!(!e.unread());
        seen.push((e.name.to_string_lossy().into(), e.number(), e.within(), e.file(), e.hidden()));
        Go::Into
    };
    let parts = walk_with(&dir, &GO, 0, &Vec::new, &each);
    // a thread reports one folder to its end
    for part in &parts {
        let mut folders: Vec<u32> = part.iter().map(|e| e.2).collect();
        folders.dedup();
        let runs = folders.len();
        folders.sort_unstable();
        folders.dedup();
        assert_eq!(folders.len(), runs);
    }
    let all: Seen = parts.into_iter().flatten().collect();
    let mut numbers: Vec<u32> = all.iter().map(|e| e.1).filter(|&n| n != 0).collect();
    numbers.sort_unstable();
    assert!(numbers.iter().copied().eq(1..=numbers.len() as u32) && numbers.len() >= 60);
    let again = all.iter().find(|e| e.0 == "again").unwrap();
    let same: Vec<_> = all.iter().filter(|e| e.3.is_some() && e.3 == again.3).collect();
    assert_eq!(same.len(), 2);
    let inner = all.iter().find(|e| e.1 == same.iter().find(|e| e.0 == "x").unwrap().2).unwrap();
    assert_eq!((&*inner.0, inner.4), (".inner", cfg!(not(windows))));
}

/// Stopped from outside, by the caller's answer, or by a panic of the caller: nobody may wait for ever.
#[test]
fn every_way_to_end_early_ends() {
    let dir = scratch();
    for i in 0..500 {
        fs::create_dir_all(dir.join(format!("d{i}/e/f"))).unwrap();
    }
    assert_eq!(measure(&dir, &AtomicBool::new(true)), Sum::default());
    for _ in 0..30 {
        let stop = AtomicBool::new(false);
        let seen = AtomicUsize::new(0);
        std::thread::scope(|scope| {
            scope.spawn(|| stop.store(true, Relaxed));
            measure(&dir, &stop);
        });
        walk(&dir, &|_| if seen.fetch_add(1, Relaxed) == 700 { Go::Stop } else { Go::Into });
        assert!(seen.load(Relaxed) >= 700);
    }
    let seen = AtomicUsize::new(0);
    let panics = std::panic::AssertUnwindSafe(|| {
        walk(&dir, &|_| {
            assert!(seen.fetch_add(1, Relaxed) != 700, "expected");
            Go::Into
        })
    });
    assert!(std::panic::catch_unwind(panics).is_err());
}

/// The caller may ask for more while it is asked.
#[test]
fn walks_within_walks() {
    let dir = scratch();
    let files = AtomicUsize::new(0);
    walk(&dir, &|e| {
        if e.is_folder {
            files.fetch_add(measure(&e.folder.join(e.name), &GO).files as usize, Relaxed);
        }
        Go::Over
    });
    assert_eq!(files.into_inner(), 2);
}

/// However often something is called, the threads stay the same: each new one would have a number of its own.
#[test]
fn no_new_threads_for_each_call() {
    const BINS: usize = 5;
    let dir = scratch();
    for i in 0..300 {
        fs::create_dir_all(dir.join(format!("d{i}/e"))).unwrap();
    }
    let seen = Mutex::new(HashSet::new());
    let note = || _ = lock(&seen).insert(std::thread::current().id());
    for round in 0..100 {
        walk(&dir, &|_| {
            note();
            Go::Into
        });
        map(&[0; 40], &|_| note());
        let remove = |way| {
            let which = |_: &Entry| {
                note();
                false
            };
            remove(&open(&dir), &which, way, &GO)
        };
        remove(Way::ForGood);
        if round < BINS {
            remove(Way::Bin);
        }
    }
    // The two for the recycle bin of Windows. When other tests keep both busy, a call gets a thread of its own.
    let for_bin = if cfg!(windows) { 2 + BINS } else { 0 };
    let (seen, most) = (lock(&seen).len(), 1 + pool::POOL.most + for_bin);
    assert!((2..=most).contains(&seen), "{seen} threads, there may be {most}");
}

#[test]
fn the_drive_of_the_temp_folder_is_listed() {
    let temp = fs::canonicalize(std::env::temp_dir()).unwrap();
    let temp = PathBuf::from(temp.to_string_lossy().trim_start_matches(r"\\?\"));
    let drives = drives();
    assert!(drives.iter().any(|d| temp.starts_with(&d.root)), "{temp:?} {drives:?}");
}

/// Into the real recycle bin, and out of it again: only with `FILES_SYSTEM_TESTS=1`. On every kind of drive a file is in
/// the bin afterwards, or it is still there and reported.
#[test]
fn files_go_into_the_recycle_bin() {
    if !system_tests() {
        return;
    }
    for base in places() {
        let dir = scratch_in(&base);
        for i in 0..200 {
            fs::write(dir.join("sub").join(format!("many{i}.log")), b"12").unwrap();
        }
        read_only(&dir.join("a.log"), true);
        // Longer than most programs take.
        let long = fs::canonicalize(&*dir).unwrap().join("n".repeat(120)).join("n".repeat(120));
        fs::create_dir_all(&long).unwrap();
        fs::write(long.join("long.log"), b"12").unwrap();
        let started = std::time::Instant::now();
        let gone = remove(&open(&dir), &|e| e.is_folder || is_log(e), Way::Bin, &GO);
        println!("{base:?}: {} files into the bin in {:?}", gone.files, started.elapsed());
        assert!(dir.join("sub").join("keep.txt").exists());
        let left = measure(&dir, &GO).files - 1;
        assert_eq!((gone.files + left, gone.skipped.len() as u64), (203, left), "{base:?}: {:?}", gone.skipped.first());
        assert_eq!(empty_from_bin(&open(&dir)), gone.files, "{base:?}");
        // A share is the only place here without a bin. In that of Windows no path has more than 259 characters.
        let expected = match () {
            () if base.to_string_lossy().starts_with(r"\\") => 203,
            () => u64::from(cfg!(windows)),
        };
        assert_eq!(left, expected, "{base:?}: {:?}", gone.skipped.first());
        assert!(!cfg!(windows) || long.join("long.log").exists());
    }
}

/// Removes everything from the bins that came from the scratch folder, and says how many entries that were.
fn empty_from_bin(from: &Place) -> u64 {
    let entries = in_bin(from.real());
    for (note, entry) in &entries {
        fs::remove_file(note).unwrap();
        if entry.is_dir() {
            fs::remove_dir_all(entry).unwrap();
        } else {
            #[cfg(windows)]
            read_only(entry, false);
            fs::remove_file(entry).unwrap();
        }
    }
    entries.len() as u64
}

/// The entries of the bins that came from the scratch folder, each with its note.
fn in_bin(from: &Path) -> Vec<(PathBuf, PathBuf)> {
    let folder = from.file_name().unwrap().to_str().unwrap();
    let mark = if cfg!(windows) { folder.encode_utf16().flat_map(u16::to_le_bytes).collect() } else { folder.into() };
    let mark: Vec<u8> = mark;
    let mut notes = Vec::new();
    #[cfg(windows)]
    {
        // One folder per user, on FAT one for all.
        let bin = from.ancestors().last().unwrap().join("$Recycle.Bin");
        let users = fs::read_dir(&bin).into_iter().flatten().map(|user| user.unwrap().path());
        for folder in users.chain([bin]) {
            notes.extend(fs::read_dir(folder).into_iter().flatten().map(|note| note.unwrap().path()));
        }
        notes.retain(|note| note.file_name().unwrap().to_str().unwrap().starts_with("$I"));
    }
    #[cfg(unix)]
    for trash in from.ancestors().map(|top| {
        // SAFETY: only returns a number
        top.join(format!(".Trash-{}", unsafe { libc::geteuid() }))
    }) {
        let home = std::env::home_dir().unwrap().join(".local/share/Trash");
        for trash in [trash, home] {
            let found = fs::read_dir(trash.join("info")).into_iter().flatten();
            notes.extend(found.map(|note| note.unwrap().path()));
        }
    }
    notes.sort();
    notes.dedup();
    notes.retain(|note| fs::read(note).is_ok_and(|text| text.windows(mark.len()).any(|part| part == mark)));
    let entry = |note: &PathBuf| {
        let name = note.file_name().unwrap().to_str().unwrap();
        match name.strip_prefix("$I") {
            Some(rest) => note.with_file_name(format!("$R{rest}")),
            None => note.ancestors().nth(2).unwrap().join("files").join(name.strip_suffix(".trashinfo").unwrap()),
        }
    };
    notes.into_iter().map(|note| (note.clone(), entry(&note))).collect()
}

/// Everything below a folder: names, what they are, and what is in the files. Of links only that they are some.
fn content(folder: &Path) -> Vec<(PathBuf, String)> {
    let found = Mutex::new(Vec::new());
    walk(folder, &|e| {
        let path = e.folder.join(e.name);
        let what = match () {
            () if e.is_link => "link".into(),
            () if e.is_folder => "folder".into(),
            () => fs::read_to_string(&path).unwrap(),
        };
        lock(&found).push((path.strip_prefix(folder).unwrap().to_path_buf(), what));
        Go::Into
    });
    let mut found = found.into_inner().unwrap();
    found.sort();
    found
}

/// Into the real bin as well: a folder with files, a link and an empty folder is one entry there, and looks as before.
/// On a drive without a bin it stays as it was.
#[test]
fn folders_go_into_the_recycle_bin_as_a_whole() {
    if !system_tests() {
        return;
    }
    for base in places() {
        let (dir, outside) = (scratch_in(&base), scratch());
        // FAT knows no links.
        let links = u64::from(point_at(&dir.join("sub/link"), &outside));
        read_only(&dir.join("sub/keep.txt"), true);
        let before = content(&dir);
        let place = open(&dir);
        let real = place.real().to_path_buf();
        let sum = measure(&dir, &GO);
        let done = place.into_bin(&|_| true, &GO);
        let entries = in_bin(&real);
        if base.to_string_lossy().starts_with(r"\\") {
            let stays = done.err().unwrap();
            assert_eq!((stays.place.real(), stays.why.unwrap().path), (&*real, real.clone()));
            assert_eq!((entries.len(), content(&dir)), (0, before), "a share has no bin");
        } else {
            let gone = done.unwrap_or_else(|stays| panic!("{base:?}: {:?}", stays.why));
            assert_eq!((gone.files, gone.folders, gone.links), (3, 3, links), "{base:?}");
            assert_eq!((gone.bytes, gone.on_disk, gone.skipped.len()), (sum.bytes, sum.on_disk, 0), "{base:?}");
            assert!(!dir.exists() && entries.len() == 1, "{base:?}: {entries:?}");
            assert_eq!(content(&entries[0].1), before, "{base:?}");
            read_only(&entries[0].1.join("sub/keep.txt"), false);
            fs::create_dir(&*dir).unwrap();
            assert_eq!(empty_from_bin(&open(&dir)), 1);
        }
        assert_eq!(measure(&outside, &GO).files, 3);
        #[cfg(windows)]
        let _ = fs::exists(dir.join("sub/keep.txt")).unwrap().then(|| read_only(&dir.join("sub/keep.txt"), false));
    }
}

/// Whatever keeps a folder from going as a whole, it is said, and nothing is touched.
#[test]
fn folders_that_cannot_go_as_a_whole_stay() {
    let dir = scratch();
    let before = content(&dir);
    let stays = |which: &(dyn Fn(&Entry) -> bool + Sync), stop: &AtomicBool| {
        let stays = open(&dir).into_bin(which, stop).err().unwrap();
        assert_eq!(content(&dir), before);
        stays.why.map(|skip| (skip.path, skip.why))
    };
    assert_eq!(stays(&|e| e.is_folder || is_log(e), &GO), None);
    assert_eq!(stays(&|e| e.name != "empty", &GO), None);
    let real = open(&dir).real().to_path_buf();
    assert_eq!(stays(&|_| true, &AtomicBool::new(true)), Some((real.clone(), Why::Stopped)));
    let flat = open(&dir).flat().into_bin(&|_| true, &GO).err().unwrap();
    assert!(flat.why.is_none() && before == content(&dir), "it holds folders, which `flat` does not take");
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let held = fs::OpenOptions::new().read(true).share_mode(1).open(dir.join("sub/b.log")).unwrap();
        assert_eq!(stays(&|_| true, &GO), Some((real.join("sub").join("b.log"), Why::Locked)));
        drop(held);
    }
    #[cfg(unix)]
    {
        let socket = std::os::unix::net::UnixListener::bind(dir.join("socket")).unwrap();
        let stays = open(&dir).into_bin(&|_| true, &GO).err().unwrap();
        assert_eq!(stays.why, Some(Skip { path: real.join("socket"), why: Why::Special }));
        drop(socket);
    }
}

/// While its content is looked at, a link takes the place of the folder. The link stays, and so does what it leads to.
#[test]
fn a_folder_swapped_for_a_link_stays() {
    let (dir, outside) = (scratch(), scratch());
    let (sub, aside) = (dir.join("sub"), dir.join("aside"));
    let swap = |e: &Entry| {
        if e.name == "empty" {
            fs::rename(&sub, &aside).unwrap();
            assert!(point_at(&sub, &outside));
        }
        true
    };
    let place = open(&sub);
    let real = place.real().to_path_buf();
    let stays = place.into_bin(&swap, &GO).err().unwrap();
    assert_eq!(stays.why.unwrap().path, real);
    assert!(sub.join("a.log").exists() && aside.join("empty").exists());
    assert_eq!((measure(&outside, &GO).files, measure(&aside, &GO).files), (3, 2));
    unlink(&sub);
}

/// The same at any moment, also right before the move, and with a folder inside: only with the real bin.
#[test]
fn swapped_links_on_the_way_into_the_bin() {
    if !system_tests() {
        return;
    }
    let (dir, outside) = (scratch(), scratch());
    let (sub, aside, inner) = (dir.join("sub"), dir.join("aside"), dir.join("sub/inner"));
    let before = content(&outside);
    let done = AtomicBool::new(false);
    let mut went = 0;
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while !done.load(Relaxed) {
                if fs::rename(&sub, &aside).is_ok() {
                    point_at(&sub, &outside);
                    std::thread::yield_now();
                    unlink(&sub);
                    let _ = fs::rename(&aside, &sub);
                }
                point_at(&inner, &outside);
                unlink(&inner);
            }
        });
        for _ in 0..60 {
            let _ = fs::create_dir_all(dir.join("sub"));
            let _ = fs::write(dir.join("sub/new.log"), b"1");
            if let Ok(place) = Place::open_if(&sub, &|_| true) {
                went += u32::from(place.into_bin(&|_| true, &GO).is_ok());
            }
        }
        done.store(true, Relaxed);
    });
    println!("{went} of 60 went into the bin");
    for (_, entry) in in_bin(open(&dir).real()) {
        assert!(!fs::symlink_metadata(&entry).unwrap().is_symlink(), "never the link in place of the folder");
    }
    // `new.log` may have been written through the link, by the lines above.
    let mut after = content(&outside);
    after.retain(|(path, _)| path != Path::new("new.log"));
    assert_eq!(after, before);
    empty_from_bin(&open(&dir));
    unlink(&inner);
}

/// More than the bin of a small drive takes: it stays or it is in the bin, but it is never gone. The CI has such drives.
#[test]
fn folders_too_large_for_the_bin_are_not_lost() {
    if !system_tests() {
        return;
    }
    let mut stayed = Vec::new();
    for base in places().iter().skip(1) {
        let dir = scratch_in(base);
        for name in ["large", "sub/large"] {
            let written = fs::write(dir.join(name), vec![1; 30 << 20]);
            written.unwrap_or_else(|e| panic!("{base:?}: {e}"));
        }
        let before = measure(&dir, &GO);
        let place = open(&dir);
        let real = place.real().to_path_buf();
        let done = place.into_bin(&|_| true, &GO);
        if let Err(stays) = &done {
            stayed.push((base.clone(), stays.why.clone()));
        }
        let there = if done.is_ok() { in_bin(&real)[0].1.clone() } else { dir.to_path_buf() };
        assert_eq!(measure(&there, &GO).bytes, before.bytes, "{base:?}");
        let _ = fs::create_dir(&*dir);
        empty_from_bin(&open(&dir));
    }
    // The one of FAT32 has 300 MB, and its bin a tenth of that.
    let small = |(base, _): &(PathBuf, _)| base.starts_with(r"R:\");
    assert!(!cfg!(windows) || stayed.iter().any(small), "{stayed:?}");
}

/// Files of a cloud folder are counted with what they take up here, never fetched and never removed.
#[cfg(windows)]
#[test]
fn cloud_files_are_left_alone() {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::CloudFilters::*;
    if !system_tests() {
        return;
    }
    let dir = scratch();
    let wide = |text: &OsStr| -> Vec<u16> { text.encode_wide().chain([0]).collect() };
    let cloud = dir.join("sub").join("empty");
    let (path, provider, version) = (wide(cloud.as_os_str()), wide(OsStr::new("files test")), wide(OsStr::new("1")));
    let (name, id) = (wide(OsStr::new("in-the-cloud.log")), [1u8, 2, 3]);
    // SAFETY: all structs are plain C structs with their size set, and every pointer in them lives through the calls
    unsafe {
        let registration = CF_SYNC_REGISTRATION {
            StructSize: size_of::<CF_SYNC_REGISTRATION>() as u32,
            ProviderName: provider.as_ptr(),
            ProviderVersion: version.as_ptr(),
            ..std::mem::zeroed()
        };
        let mut policies: CF_SYNC_POLICIES = std::mem::zeroed();
        policies.StructSize = size_of::<CF_SYNC_POLICIES>() as u32;
        policies.Hydration.Primary = CF_HYDRATION_POLICY_FULL;
        policies.Population.Primary = CF_POPULATION_POLICY_ALWAYS_FULL;
        let done = CfRegisterSyncRoot(path.as_ptr(), &registration, &policies, CF_REGISTER_FLAG_NONE);
        assert_eq!(done, 0, "CfRegisterSyncRoot {done:#x}");
        let mut file: CF_PLACEHOLDER_CREATE_INFO = std::mem::zeroed();
        file.RelativeFileName = name.as_ptr();
        file.FsMetadata.FileSize = 5_000_000;
        file.FsMetadata.BasicInfo.FileAttributes = 0x80;
        file.FileIdentity = id.as_ptr().cast();
        file.FileIdentityLength = id.len() as u32;
        file.Flags = CF_PLACEHOLDER_CREATE_FLAG_MARK_IN_SYNC;
        let done = CfCreatePlaceholders(path.as_ptr(), &mut file, 1, CF_CREATE_FLAG_NONE, std::ptr::null_mut());
        assert_eq!(done, 0, "CfCreatePlaceholders {done:#x}");
    }
    let clouds = Mutex::new(Vec::new());
    walk(&dir, &|e| {
        if e.is_cloud {
            clouds.lock().unwrap().push((e.name.to_os_string(), e.is_link, e.bytes, e.on_disk));
        }
        Go::Into
    });
    let sum = measure(&dir, &GO);
    let gone = clean(&dir, &|_| true);
    let there = cloud.join("in-the-cloud.log").exists();
    // SAFETY: the path ends with NUL
    unsafe { CfUnregisterSyncRoot(path.as_ptr()) };
    let clouds = clouds.into_inner().unwrap();
    let file = clouds.iter().find(|c| c.0 == "in-the-cloud.log").expect("the file is known as a cloud file");
    assert!(!file.1 && file.2 == 5_000_000 && file.3 < 100_000, "{file:?}");
    assert_eq!((sum.files, sum.bytes, sum.denied), (4, 5_000_009, 0));
    assert!(there, "it is still there");
    assert_eq!(gone.files, 3);
    assert!(gone.skipped.iter().any(|s| s.why == Why::Cloud && s.path.ends_with("in-the-cloud.log")), "{gone:?}");
}
