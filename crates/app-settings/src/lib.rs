//! The settings file of a program: where it is, reading it and writing it. What the person had set is never lost: a
//! damaged file is kept beside the new one, one that cannot be read right now is not written over, and a crash while
//! saving leaves the old file whole.
use serde::{Serialize, de::DeserializeOwned};
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::io::{Error, ErrorKind, Result as IoResult, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

/// A virus scanner or another window holds a file only for a moment.
const TRIES: u32 = 5;
/// Reading never had to wait for windows that save, but these for each other: on a busy computer four of them needed up
/// to nine tries. Where it can never work this takes a second, on a busy computer several.
const TRIES_TO_REPLACE: u32 = 20;
const PAUSE: Duration = Duration::from_millis(50);

/// Files that are there but were not read: the program goes on with its defaults, which must not replace them. One stays
/// here until it was read, was moved away as damaged, or was gone and a new one was written. Named by [`full`], which does
/// not ask the disk: another name for the same file in between would lose the entry or keep it for ever.
static UNREAD: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

fn unread() -> MutexGuard<'static, BTreeSet<PathBuf>> {
    UNREAD.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Why there are no settings although there is a file.
#[derive(Debug)]
pub enum Problem {
    /// The content makes no sense to this version. The file has the name `kept` now, the next [`save`] starts a new one.
    Damaged { kept: PathBuf },
    /// The file cannot be read, or is damaged and cannot be renamed. [`save`] refuses to replace it until a [`load`]
    /// works, usually after the next start.
    Unreadable(Error),
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Problem::Damaged { kept } => write!(f, "the settings were damaged and are now in {}", kept.display()),
            Problem::Unreadable(error) => write!(f, "the settings cannot be read: {error}"),
        }
    }
}

impl std::error::Error for Problem {}

/// The folder for the settings: `%APPDATA%\<windows>`, on Linux `$XDG_CONFIG_HOME/<linux>` or `~/.config/<linux>`.
/// None when the system names no such place.
pub fn folder(windows: &str, linux: &str) -> Option<PathBuf> {
    folder_from(|key| std::env::var_os(key), windows, linux)
}

fn folder_from(env: impl Fn(&str) -> Option<OsString>, windows: &str, linux: &str) -> Option<PathBuf> {
    // a relative one would mean another folder with each start
    let path = |key: &str| env(key).map(PathBuf::from).filter(|path| path.is_absolute());
    if cfg!(windows) {
        Some(path("APPDATA")?.join(windows))
    } else {
        Some(path("XDG_CONFIG_HOME").or_else(|| Some(path("HOME")?.join(".config")))?.join(linux))
    }
}

/// Reads settings in JSON, `Ok(None)` when there are none yet. Whatever comes back, saving afterwards loses nothing.
pub fn load<T: DeserializeOwned>(file: &Path) -> Result<Option<T>, Problem> {
    load_with(file, |bytes| serde_json::from_slice(bytes).ok())
}

/// [`load`] for a format of the program's own. `parse` gives None for a damaged file.
pub fn load_with<T>(file: &Path, parse: impl FnOnce(&[u8]) -> Option<T>) -> Result<Option<T>, Problem> {
    let result = read(file, parse);
    match result {
        Err(Problem::Unreadable(_)) => _ = unread().insert(full(file)),
        _ => _ = unread().remove(&full(file)),
    }
    result
}

fn full(file: &Path) -> PathBuf {
    std::path::absolute(file).unwrap_or_else(|_| file.to_path_buf())
}

fn read<T>(file: &Path, parse: impl FnOnce(&[u8]) -> Option<T>) -> Result<Option<T>, Problem> {
    let bytes = match again(|| std::fs::read(file)) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(Problem::Unreadable(error)),
    };
    match parse(&bytes) {
        Some(settings) => Ok(Some(settings)),
        None => {
            let kept = free_name(file);
            again(|| std::fs::rename(file, &kept)).map_err(Problem::Unreadable)?;
            Err(Problem::Damaged { kept })
        }
    }
}

/// `settings.damaged.json`, then `settings.damaged-2.json`: an earlier one may be the one worth keeping.
fn free_name(file: &Path) -> PathBuf {
    let ending = file.extension().map(|ending| format!(".{}", ending.display())).unwrap_or_default();
    let name = |number: u32| match number {
        1 => file.with_extension(format!("damaged{ending}")),
        _ => file.with_extension(format!("damaged-{number}{ending}")),
    };
    (1..).map(name).find(|path| !path.exists()).expect("there is always one more number")
}

/// Writes the settings as JSON, see [`write()`].
pub fn save(file: &Path, settings: &impl Serialize) -> IoResult<()> {
    write(file, &serde_json::to_vec_pretty(settings)?)
}

/// Writes a file whole or not at all, by way of a second one beside it. Only where the folder allows no new files is it
/// written directly, and a crash in that moment can damage it. Makes the folder when it is missing. A link stays a link.
/// On Linux only the person can read the file. Two windows may save at once, the last one wins.
pub fn write(file: &Path, bytes: &[u8]) -> IoResult<()> {
    let file = full(file);
    if unread().contains(&file) && file.try_exists().unwrap_or(true) {
        return Err(Error::other("the file could not be read before, so it is not replaced"));
    }
    replace(&std::fs::canonicalize(&file).unwrap_or_else(|_| file.clone()), bytes)?;
    // only now: after a save that failed, the one not read may come back, such as on a network drive
    unread().remove(&file);
    Ok(())
}

fn replace(file: &Path, bytes: &[u8]) -> IoResult<()> {
    let folder = file.parent().unwrap_or(file);
    std::fs::create_dir_all(folder)?;
    let mut part = match tempfile::NamedTempFile::new_in(folder) {
        // no new file is allowed there, but this one may be written
        Err(error) if matches!(error.kind(), ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem) => {
            return write_directly(file, bytes);
        }
        part => part?,
    };
    part.write_all(bytes)?;
    // without it a power cut can leave an empty file under the right name
    part.as_file().sync_all()?;
    // not `fs::rename`: that keeps the mark of a temporary file, which backups under Windows leave out
    let mut part = part.into_temp_path();
    let mut done = part.persist(file);
    for _ in 1..TRIES_TO_REPLACE {
        let Err(failed) = done else { break };
        pause();
        part = failed.path;
        done = part.persist(file);
    }
    done.map_err(|failed| failed.error)
}

/// Not `fs::write`: that empties the file first, and a power cut or a full disk would leave it so.
fn write_directly(file: &Path, bytes: &[u8]) -> IoResult<()> {
    let mut file = std::fs::OpenOptions::new().write(true).create(true).truncate(false).open(file)?;
    file.write_all(bytes)?;
    file.set_len(bytes.len() as u64)?;
    file.sync_all()
}

/// Tries again when a file is held by someone else. One that is missing stays missing.
fn again<T>(mut work: impl FnMut() -> IoResult<T>) -> IoResult<T> {
    for _ in 1..TRIES {
        match work() {
            Err(error) if error.kind() != ErrorKind::NotFound => pause(),
            done => return done,
        }
    }
    work()
}

fn pause() {
    std::thread::sleep(PAUSE);
    #[cfg(test)]
    tests::HELD.take();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::fs;

    thread_local! {
        /// Held by someone else until the first pause, not for a time: on a busy computer that can be longer than all tries.
        pub static HELD: RefCell<Option<fs::File>> = const { RefCell::new(None) };
    }

    type Numbers = Vec<u32>;

    fn names(folder: &Path) -> Vec<String> {
        let mut names: Vec<_> =
            fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }

    #[test]
    fn what_is_saved_comes_back() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("new").join("settings.json");
        assert!(matches!(load::<Numbers>(&file), Ok(None)));
        for numbers in [vec![1, 2], vec![3]] {
            save(&file, &numbers).unwrap();
            assert_eq!(load::<Numbers>(&file).unwrap(), Some(numbers));
        }
        assert_eq!(names(file.parent().unwrap()), ["settings.json"]);
    }

    #[test]
    fn every_damaged_file_is_kept() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("settings.json");
        for (text, name) in [("[1, 2", "settings.damaged.json"), ("", "settings.damaged-2.json")] {
            fs::write(&file, text).unwrap();
            let Err(Problem::Damaged { kept }) = load::<Numbers>(&file) else { panic!("{text:?} was read") };
            assert_eq!(kept, folder.path().join(name));
            save(&file, &[7]).unwrap();
            assert_eq!(fs::read_to_string(kept).unwrap(), text);
        }
        assert_eq!(load::<Numbers>(&file).unwrap(), Some(vec![7]));
    }

    #[test]
    fn another_format_is_protected_as_well() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("tool.conf");
        let text = |bytes: &[u8]| String::from_utf8(bytes.to_vec()).ok();
        write(&file, b"lang=de").unwrap();
        assert_eq!(load_with(&file, text).unwrap().as_deref(), Some("lang=de"));
        fs::write(&file, b"lang=\xff").unwrap();
        assert!(matches!(load_with(&file, text), Err(Problem::Damaged { .. })));
        assert_eq!(names(folder.path()), ["tool.damaged.conf"]);
    }

    /// A folder in its place cannot be read on any system, not even by the administrator.
    #[test]
    fn what_was_not_read_is_not_replaced() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("settings.json");
        fs::create_dir(&file).unwrap();
        assert!(matches!(load::<Numbers>(&file), Err(Problem::Unreadable(_))));
        fs::remove_dir(&file).unwrap();
        fs::write(&file, "[1]").unwrap();
        assert!(save(&file, &[7]).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "[1]");
        // read after all
        assert_eq!(load::<Numbers>(&file).unwrap(), Some(vec![1]));
        save(&file, &[7]).unwrap();
        // gone in the meantime: nothing to protect
        fs::remove_file(&file).unwrap();
        fs::create_dir(&file).unwrap();
        assert!(load::<Numbers>(&file).is_err());
        fs::remove_dir(&file).unwrap();
        save(&file, &[8]).unwrap();
    }

    /// Makes the file unreadable for one [`load`]. A folder in its place is that on every system.
    fn not_read(file: &Path) {
        fs::create_dir_all(file).unwrap();
        assert!(matches!(load::<Numbers>(file), Err(Problem::Unreadable(_))));
        fs::remove_dir(file).unwrap();
    }

    #[test]
    fn nothing_is_protected_longer_than_it_is_there() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("settings.json");
        let saves_twice = || [[7], [8]].iter().all(|numbers| save(&file, numbers).is_ok());
        not_read(&file);
        fs::write(&file, "[1, 2").unwrap();
        assert!(matches!(load::<Numbers>(&file), Err(Problem::Damaged { .. })));
        assert!(saves_twice());
        fs::remove_file(&file).unwrap();
        // gone without a load
        not_read(&file);
        assert!(saves_twice());
    }

    /// The network drive is away while saving and comes back afterwards.
    #[test]
    fn a_save_that_failed_does_not_end_the_protection() {
        let folder = tempfile::tempdir().unwrap();
        let drive = folder.path().join("drive");
        let file = drive.join("settings.json");
        not_read(&file);
        fs::remove_dir(&drive).unwrap();
        fs::write(&drive, "").unwrap();
        assert!(save(&file, &[7]).is_err());
        fs::remove_file(&drive).unwrap();
        fs::create_dir(&drive).unwrap();
        fs::write(&file, "[1]").unwrap();
        assert!(save(&file, &[7]).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "[1]");
    }

    #[test]
    fn a_relative_path_is_the_same_file() {
        let folder = tempfile::tempdir_in(".").unwrap();
        let relative = Path::new(folder.path().file_name().unwrap()).join("settings.json");
        not_read(&relative);
        fs::write(&relative, "[1]").unwrap();
        assert!(save(&std::env::current_dir().unwrap().join(&relative), &[7]).is_err());
        assert_eq!(load::<Numbers>(&relative).unwrap(), Some(vec![1]));
    }

    /// A folder that leads to itself stands for a network drive that is away at the start and back later.
    #[test]
    fn what_was_out_of_reach_is_not_replaced_either() {
        let folder = tempfile::tempdir().unwrap();
        let drive = folder.path().join("drive");
        let file = drive.join("settings.json");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&drive, &drive).unwrap();
        #[cfg(windows)]
        assert!(
            std::process::Command::new("cmd")
                .args(["/c", "mklink", "/J"])
                .args([&drive, &drive])
                .status()
                .unwrap()
                .success()
        );
        assert!(matches!(load::<Numbers>(&file), Err(Problem::Unreadable(_))));
        if cfg!(windows) { fs::remove_dir(&drive) } else { fs::remove_file(&drive) }.unwrap();
        fs::create_dir(&drive).unwrap();
        fs::write(&file, "[1]").unwrap();
        assert!(save(&file, &[7]).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "[1]");
    }

    #[cfg(windows)]
    #[test]
    fn the_file_is_not_marked_as_temporary() {
        use std::os::windows::fs::MetadataExt;
        const TEMPORARY: u32 = 0x100;
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("settings.json");
        save(&file, &[1]).unwrap();
        assert_eq!(fs::metadata(&file).unwrap().file_attributes() & TEMPORARY, 0);
    }

    #[cfg(windows)]
    #[test]
    fn a_file_held_for_a_moment_is_read_and_replaced() {
        use std::os::windows::fs::OpenOptionsExt;
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("settings.json");
        save(&file, &[1]).unwrap();
        let hold = || HELD.set(Some(fs::OpenOptions::new().read(true).share_mode(0).open(&file).unwrap()));
        let was_let_go = || HELD.with_borrow(Option::is_none);
        hold();
        assert_eq!(load::<Numbers>(&file).unwrap(), Some(vec![1]));
        assert!(was_let_go());
        hold();
        save(&file, &[2]).unwrap();
        assert!(was_let_go());
        assert_eq!(load::<Numbers>(&file).unwrap(), Some(vec![2]));
    }

    #[test]
    fn a_failed_save_leaves_nothing_behind() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("settings.json");
        // a folder with something in it cannot be replaced
        fs::create_dir_all(file.join("full")).unwrap();
        assert!(save(&file, &[1]).is_err());
        assert_eq!(names(folder.path()), ["settings.json"]);
    }

    #[test]
    fn windows_saving_at_once_never_leave_half_a_file() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("settings.json");
        std::thread::scope(|scope| {
            for number in 0..4 {
                let file = &file;
                scope.spawn(move || (0..10).for_each(|_| save(file, &vec![number; 5000]).unwrap()));
            }
        });
        let numbers = load::<Numbers>(&file).unwrap().unwrap();
        assert!(numbers.len() == 5000 && numbers.iter().all(|number| *number == numbers[0]));
        assert_eq!(names(folder.path()), ["settings.json"]);
    }

    #[test]
    fn a_shorter_text_leaves_nothing_of_the_one_before() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("settings.json");
        for text in ["[1, 2, 3]", "[4]"] {
            write_directly(&file, text.as_bytes()).unwrap();
            assert_eq!(fs::read_to_string(&file).unwrap(), text);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_file_in_a_closed_folder_is_still_written() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("settings.json");
        save(&file, &[1]).unwrap();
        fs::set_permissions(folder.path(), fs::Permissions::from_mode(0o500)).unwrap();
        save(&file, &[2]).unwrap();
        fs::set_permissions(folder.path(), fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(load::<Numbers>(&file).unwrap(), Some(vec![2]));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_stays_a_link() {
        let folder = tempfile::tempdir().unwrap();
        let (real, link) = (folder.path().join("real.json"), folder.path().join("settings.json"));
        fs::write(&real, "[1]").unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        save(&link, &[2]).unwrap();
        assert!(link.is_symlink());
        assert_eq!(load::<Numbers>(&real).unwrap(), Some(vec![2]));
    }

    #[test]
    fn the_folder_is_the_one_of_the_system() {
        let root = if cfg!(windows) { r"C:\me" } else { "/me" };
        let find = |set: &[(&str, &str)]| {
            let set: Vec<_> = set.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect();
            folder_from(
                |key| set.iter().find(|entry| entry.0 == key).map(|entry| entry.1.clone().into()),
                "My Tool",
                "my-tool",
            )
        };
        if cfg!(windows) {
            assert_eq!(find(&[("APPDATA", root)]), Some(Path::new(root).join("My Tool")));
        } else {
            assert_eq!(find(&[("HOME", root)]), Some("/me/.config/my-tool".into()));
            assert_eq!(find(&[("HOME", root), ("XDG_CONFIG_HOME", "/conf")]), Some("/conf/my-tool".into()));
            // the rules for this variable say that a relative one does not count
            assert_eq!(find(&[("HOME", root), ("XDG_CONFIG_HOME", "conf")]), Some("/me/.config/my-tool".into()));
        }
        assert_eq!(find(&[("APPDATA", "here"), ("HOME", "here")]), None);
    }
}
