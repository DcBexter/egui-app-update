//! The recycle bin of Windows, through the shell, which takes nothing but a path. The file is held open meanwhile, so
//! Windows moves no folder on the way to it: the path that was checked is the one the shell uses. Only the file itself
//! can still be exchanged. Afterwards the held one shows whether it is in the bin. If not, what went there goes back.
//!
//! Not `IFileOperation`: what it cannot recycle it deletes for good, on a share without a word. `RecycleItem` leaves
//! the file and says why.

use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::ERROR_FILE_EXISTS;
use windows::Win32::System::Com::{
    CO_MTA_USAGE_COOKIE, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoDecrementMTAUsage, CoIncrementMTAUsage,
    CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::Win32::UI::Shell::{
    BHID_Transfer, COPYENGINE_E_ACCESS_DENIED_SRC, COPYENGINE_E_REQUIRES_ELEVATION, COPYENGINE_E_SHARING_VIOLATION_SRC,
    FOLDERID_RecycleBinFolder, IShellItem, ITransferSource, KF_FLAG_DEFAULT, SHCreateItemFromParsingName,
    SHCreateItemFromRelativeName, SHGetKnownFolderItem, SIGDN_FILESYSPATH, TSF_NORMAL,
};
use windows::core::{Error, HSTRING};

use crate::pool::Pool;
use crate::sys::{self, File, Handle};

/// The shell needs COM, in a kind that the caller's thread may not have, nor one of `POOL` after the program worked with
/// COM on it. So the bin has its own. More than two only wait for each other: with four of them, 20,000 files of one
/// folder took more than twice as long.
static THREADS: Pool = Pool::new(2);

/// Runs what puts files into the bin, on a thread that can.
pub(crate) fn run(work: &(dyn Fn(&'static Pool) + Sync)) {
    // SAFETY: undone when this is dropped
    let _ready = Ready(unsafe { CoIncrementMTAUsage() }.ok());
    THREADS.elsewhere(&|| work(&THREADS));
}

/// Keeps COM loaded while files go into the bin. Otherwise it would be unloaded and loaded again for every folder.
struct Ready(Option<CO_MTA_USAGE_COOKIE>);

impl Drop for Ready {
    fn drop(&mut self) {
        if let Some(cookie) = self.0 {
            // SAFETY: matches the call above. When it fails, COM stays loaded
            let _ = unsafe { CoDecrementMTAUsage(cookie) };
        }
    }
}

/// The way from one folder into the bin.
pub(crate) struct Bin {
    path: PathBuf,
    folder: IShellItem,
    source: ITransferSource,
    bin: IShellItem,
    /// The last field, so that it is dropped last.
    _com: Com,
}

/// The shell needs COM on the thread that calls it.
struct Com;

impl Com {
    fn start() -> io::Result<Com> {
        // SAFETY: undone by the same thread, as `Bin` cannot be sent to another
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.ok().map_err(said)?;
        Ok(Com)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: matches the start above
        unsafe { CoUninitialize() }
    }
}

impl Bin {
    /// `path` is where the folder is.
    pub(crate) fn open(_: &Handle, path: &Path) -> io::Result<Bin> {
        let com = Com::start()?;
        // SAFETY: COM is started, and all arguments live through the calls
        unsafe {
            let bin = SHGetKnownFolderItem(&FOLDERID_RecycleBinFolder, KF_FLAG_DEFAULT, None).map_err(said)?;
            let folder: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(path), None).map_err(said)?;
            let source = same(&folder, path)?.BindToHandler(None, &BHID_Transfer).map_err(said)?;
            Ok(Bin { path: path.to_path_buf(), folder, source, bin, _com: com })
        }
    }

    /// Moves a file of the folder into the bin, or a folder in it with all that is in there. `file` is the one that was checked.
    pub(crate) fn take(&self, folder: &Handle, name: &OsStr, file: File) -> io::Result<()> {
        let held = sys::hold(file)?;
        if sys::real_path(&held)?.as_os_str() != self.path.join(name).as_os_str() {
            return Err(io::Error::other("moved meanwhile"));
        }
        self.recycle(folder, name, &held)
    }

    /// Lets the shell move what has this name, and says whether that was the held file.
    fn recycle(&self, folder: &Handle, name: &OsStr, held: &Handle) -> io::Result<()> {
        // SAFETY: COM is started, and all arguments live through the calls
        let recycled = unsafe {
            let item: IShellItem =
                SHCreateItemFromRelativeName(&self.folder, &HSTRING::from(name), None).map_err(said)?;
            let item = same(&item, &self.path.join(name))?;
            let recycle = || self.source.RecycleItem(item, &self.bin, TSF_NORMAL.0 as u32);
            recycle()
                // The bin gives every file a random name. Sometimes there is one like that.
                .or_else(|e| if e.code() == ERROR_FILE_EXISTS.to_hresult() { recycle() } else { Err(e) })
                .map_err(said)?
        };
        if sys::in_bin(held).unwrap_or(false) {
            return Ok(());
        }
        // Somebody put another file under this name at the last moment. If the name is taken again by now, that file
        // stays in the bin, where the user finds it.
        let _ = path_of(&recycled).and_then(|other| put_back(&other, folder, name));
        Err(io::Error::other("not the one in the bin"))
    }
}

/// Takes a file out of the bin again. The note next to it, which says where it was, goes: `$I…` for `$R…`.
fn put_back(path: &Path, folder: &Handle, name: &OsStr) -> io::Result<()> {
    sys::out_of_bin(path, folder, name)?;
    match path.file_name().and_then(OsStr::to_str).and_then(|name| name.strip_prefix("$R")) {
        Some(rest) => std::fs::remove_file(path.with_file_name(format!("$I{rest}"))),
        None => Ok(()),
    }
}

/// Refuses what the shell takes for something else: it drops a dot or a blank at the end of a name, for example, and
/// so finds the file next to it.
fn same<'a>(item: &'a IShellItem, path: &Path) -> io::Result<&'a IShellItem> {
    if path_of(item)?.as_os_str() == path.as_os_str() {
        Ok(item)
    } else {
        Err(io::Error::other("the shell knows no such name"))
    }
}

/// Where the shell sees it. Long paths come with the `\\?\` prefix, which is left out as everywhere here.
fn path_of(item: &IShellItem) -> io::Result<PathBuf> {
    // SAFETY: the text ends with NUL, is copied before it is freed, and belongs to nobody else
    unsafe {
        let text = item.GetDisplayName(SIGDN_FILESYSPATH).map_err(said)?;
        let path = sys::plain(text.as_wide());
        CoTaskMemFree(Some(text.as_ptr().cast()));
        Ok(path.into())
    }
}

/// The answers of the shell as those of the system. Never "not found": the file was just there.
fn said(e: Error) -> io::Error {
    match e.code() {
        COPYENGINE_E_SHARING_VIOLATION_SRC => io::ErrorKind::ResourceBusy.into(),
        COPYENGINE_E_ACCESS_DENIED_SRC | COPYENGINE_E_REQUIRES_ELEVATION => io::ErrorKind::PermissionDenied.into(),
        // An error of the system in the clothes of COM.
        code if code.0 as u32 >> 16 == 0x8007 && !matches!(code.0 & 0xffff, 2 | 3) => {
            io::Error::from_raw_os_error(code.0 & 0xffff)
        }
        _ => io::Error::other(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Next to a file with a name only Windows itself knows lies the one the shell would take instead.
    #[test]
    fn the_shell_must_find_the_same_file() {
        let dir = std::env::temp_dir().join(format!("files-test-shell-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let dir = std::fs::canonicalize(dir).unwrap();
        let folder = sys::open_path(&dir).unwrap();
        let path = sys::real_path(&folder).unwrap();
        let folder = sys::reopen(&folder).unwrap();
        for name in ["dot.", "dot", "blank ", "blank"] {
            std::fs::write(dir.join(name), b"1").unwrap();
        }
        let bin = Bin::open(&folder, &path).unwrap();
        for name in ["dot.", "blank "] {
            let (file, _) = sys::look(&folder, OsStr::new(name)).unwrap();
            assert!(bin.take(&folder, OsStr::new(name), file).is_err(), "{name:?}");
        }
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 4);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The shell finds files whose path is longer than most programs take. Nothing goes into the bin here.
    #[test]
    fn the_shell_finds_long_paths() {
        let dir = std::env::temp_dir().join(format!("files-test-long-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut path = std::fs::canonicalize(&dir).unwrap();
        for _ in 0..12 {
            path.push("n".repeat(50));
            std::fs::create_dir(&path).unwrap();
            std::fs::write(path.join("f"), b"1").unwrap();
            let folder = sys::reopen(&sys::open_path(&path).unwrap()).unwrap();
            let bin = Bin::open(&folder, &sys::real_path(&folder).unwrap()).unwrap();
            // SAFETY: COM is started, and all arguments live through the call
            let item: IShellItem =
                unsafe { SHCreateItemFromRelativeName(&bin.folder, &HSTRING::from("f"), None) }.unwrap();
            assert!(same(&item, &bin.path.join("f")).is_ok(), "{}", bin.path.as_os_str().len());
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Another file took the name after the last check: it goes back, and the bin forgets it. Uses the real bin, so
    /// only with `FILES_SYSTEM_TESTS=1`.
    #[test]
    fn exchanged_files_stay() {
        if std::env::var_os("FILES_SYSTEM_TESTS").is_none_or(|v| v != "1") {
            return;
        }
        let dir = std::env::temp_dir().join(format!("files-test-exchanged-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let folder = sys::reopen(&sys::open_path(&dir).unwrap()).unwrap();
        let bin = Bin::open(&folder, &sys::real_path(&folder).unwrap()).unwrap();
        let name = OsStr::new("f");
        std::fs::write(dir.join("f"), b"checked").unwrap();
        let held = sys::hold(sys::look(&folder, name).unwrap().0).unwrap();
        std::fs::rename(dir.join("f"), dir.join("g")).unwrap();
        std::fs::write(dir.join("f"), b"another").unwrap();
        assert!(bin.recycle(&folder, name, &held).is_err());
        assert_eq!(std::fs::read(dir.join("f")).unwrap(), b"another");
        assert_eq!(std::fs::read(dir.join("g")).unwrap(), b"checked");
        drop(held);
        // The same file goes, now that it is the one that was checked.
        let (file, _) = sys::look(&folder, name).unwrap();
        bin.take(&folder, name, file).unwrap();
        assert!(!dir.join("f").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The shell takes a path, so no folder on it may move between the check and the call.
    #[test]
    fn no_folder_moves_while_a_file_is_held() {
        let dir = std::env::temp_dir().join(format!("files-test-held-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("a/b")).unwrap();
        std::fs::write(dir.join("a/b/f"), b"1").unwrap();
        let folder = sys::reopen(&sys::open_path(&dir.join("a/b")).unwrap()).unwrap();
        let (file, _) = sys::look(&folder, OsStr::new("f")).unwrap();
        let held = sys::hold(file).unwrap();
        drop(folder);
        assert!(std::fs::rename(dir.join("a/b"), dir.join("a/c")).is_err());
        assert!(std::fs::rename(dir.join("a"), dir.join("c")).is_err());
        drop(held);
        std::fs::rename(dir.join("a"), dir.join("c")).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
