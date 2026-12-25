//! Looks for a version, checks it, swaps the program file and starts the new one. If that does not start, the one before
//! comes back. On Windows a program that its setup has installed gets the new version from the setup too.
use crate::{Program, Special};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// The program looks by itself every six hours at most.
const CHECK_INTERVAL: i64 = 6 * 60 * 60;

/// So long GitHub may be silent. Without it a lost connection holds an installation for half an hour, and [`Progress::stop`]
/// only counts between two reads.
const SILENCE: Duration = if cfg!(test) { Duration::from_millis(200) } else { Duration::from_secs(15) };

/// A version that can be installed on this system.
#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    pub date: String,
}

/// The newer version and what is new since this one, when there is one.
pub type Found = Option<(String, String)>;

/// How far a download is, and whether the person still wants it.
#[derive(Default)]
pub struct Progress {
    pub loaded: AtomicU64,
    pub size: AtomicU64,
    pub stop: AtomicBool,
}

impl Progress {
    pub fn is_loaded(&self) -> bool {
        let size = self.size.load(Relaxed);
        size > 0 && self.loaded.load(Relaxed) >= size
    }
}

/// How this program got here.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    /// a file of the person, which the program replaces itself
    Own,
    /// a package of the system; `small` is the one for the terminal, `<program>-cli`, which needs no window libraries
    Deb {
        small: bool,
    },
    Rpm {
        small: bool,
    },
}

/// The package for the terminal is called like the program in it. A program for the terminal has that name in `packaged`,
/// one with windows has the name without the ending.
fn small_package(program: &Program) -> String {
    let name = program.packaged.rsplit('/').next().unwrap_or_default();
    format!("{}-cli", name.strip_suffix("-cli").unwrap_or(name))
}

/// `My-Tool-Linux-amd64.deb` becomes `My-Tool-cli-Linux-amd64.deb`, as `ablauf/linux.sh` names it.
fn small_file(name: &str) -> String {
    name.rsplit_once("-Linux").map_or_else(|| name.into(), |(start, end)| format!("{start}-cli-Linux{end}"))
}

/// `dpkg-query -S` answers "package: path", with ":amd64" behind the package where several architectures are possible.
fn dpkg_names(answer: &[u8], package: &str) -> bool {
    answer.strip_prefix(package.as_bytes()).is_some_and(|rest| rest.starts_with(b":"))
}

impl Kind {
    fn of(program: &Program, exe: &Path) -> Kind {
        let small = small_package(program);
        let packaged = Path::new(program.packaged);
        if cfg!(windows) || exe != packaged && exe != packaged.with_file_name(&small) {
            return Kind::Own;
        }
        // Debian can have `rpm` too, but there it knows of no package
        match Command::new("rpm").args(["-qf", "--queryformat", "%{NAME}"]).arg(exe).output() {
            Ok(output) if output.status.success() => Kind::Rpm { small: output.stdout == small.as_bytes() },
            _ => {
                let owner = Command::new("dpkg-query").arg("-S").arg(exe).output();
                Kind::Deb { small: owner.is_ok_and(|output| dpkg_names(&output.stdout, &small)) }
            }
        }
    }

    fn file_name(self, program: &Program) -> String {
        match self {
            Kind::Own if cfg!(windows) => program.exe.into(),
            Kind::Own => program.tar_gz.into(),
            Kind::Deb { small: false } => program.deb.into(),
            Kind::Deb { small: true } => small_file(program.deb),
            Kind::Rpm { small: false } => program.rpm.into(),
            Kind::Rpm { small: true } => small_file(program.rpm),
        }
    }
}

pub fn now() -> i64 {
    std::time::SystemTime::UNIX_EPOCH.elapsed().map_or(0, |since| since.as_secs() as i64)
}

pub fn is_due(last: i64, now: i64) -> bool {
    // a last look in the future means the clock was wrong once
    !(0..CHECK_INTERVAL).contains(&(now - last))
}

/// Only versions of three numbers are on offer, so never one such as 2.0.0-beta.1. Who runs that one gets 2.0.0.
pub fn is_newer(version: &str, than: &str) -> bool {
    let (than, early) = than.split_once('-').map_or((than, false), |(numbers, _)| (numbers, true));
    let parts = |text: &str| -> Option<Vec<u32>> {
        let numbers: Vec<u32> =
            text.trim_start_matches('v').split('.').map(|part| part.parse().ok()).collect::<Option<_>>()?;
        (numbers.len() == 3).then_some(numbers)
    };
    matches!((parts(version), parts(than)), (Some(a), Some(b)) if a > b || early && a == b)
}

fn text_of<'a>(json: &'a Value, key: &str) -> &'a str {
    json[key].as_str().unwrap_or_default()
}

fn version_of(release: &Value) -> &str {
    text_of(release, "tag_name").trim_start_matches('v')
}

fn asset<'a>(release: &'a Value, name: &str) -> Option<&'a Value> {
    let name = name.replace("{version}", version_of(release));
    release["assets"].as_array()?.iter().find(|asset| asset["name"] == name)
}

/// Loads a file over HTTPS.
pub fn download(program: &Program, url: &str, minutes: u64) -> Result<Vec<u8>, String> {
    download_with(program, url, minutes, &Progress::default())
}

fn download_with(program: &Program, url: &str, minutes: u64, progress: &Progress) -> Result<Vec<u8>, String> {
    use ureq::tls::{RootCerts, TlsConfig};
    // the system's certificates, or it fails behind virus scanners that read HTTPS
    let tls = TlsConfig::builder().root_certs(RootCerts::PlatformVerifier).build();
    // ureq panics when other letters are in it, such as an umlaut
    let name: String = program.name.chars().filter(char::is_ascii_alphanumeric).collect();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .timeout_global(Some(Duration::from_secs(minutes * 60)))
        .timeout_connect(Some(SILENCE))
        .timeout_per_read(Some(SILENCE))
        .user_agent(format!("{name}/{}", program.version))
        .tls_config(tls)
        .build()
        .into();
    let mut answer = agent.get(url).call().map_err(|error| no_answer(program, &error))?;
    let mut body = answer.body_mut().with_config().limit(500 << 20).reader();
    let mut data = Vec::new();
    while !progress.stop.load(Relaxed) {
        let read = body.by_ref().take(8 << 10).read_to_end(&mut data);
        if read.map_err(|error| format!("{} {error}", program.text("The download broke off:", &[])))? == 0 {
            return Ok(data);
        }
        progress.loaded.store(data.len() as u64, Relaxed);
    }
    Err(String::new())
}

fn no_answer(program: &Program, error: &ureq::Error) -> String {
    match error {
        ureq::Error::StatusCode(404) => program.text("No version has been published yet.", &[]),
        // too many requests, or GitHub itself has a problem
        ureq::Error::StatusCode(403 | 429 | 500..) => {
            program.text("GitHub takes no requests at the moment. Please try again later.", &[])
        }
        error => {
            let text = program.text("No connection to GitHub. Is the computer connected to the internet?", &[]);
            format!("{text} ({error})")
        }
    }
}

fn github_api(program: &Program, what: &str) -> Result<Value, String> {
    let url = format!("{}/{what}", program.repo.replace("https://github.com/", "https://api.github.com/repos/"));
    serde_json::from_slice(&download(program, &url, 1)?)
        .map_err(|error| format!("{} {error}", program.text("Unexpected answer from GitHub:", &[])))
}

pub fn find_newer_version(program: &Program) -> Result<Found, String> {
    let latest = github_api(program, "releases/latest")?;
    let version = version_of(&latest).to_string();
    if !is_newer(&version, program.version) {
        return Ok(None);
    }
    // the versions left out in between too; if that fails, the newest is enough
    let all = github_api(program, "releases?per_page=100").unwrap_or_else(|_| vec![latest].into());
    let notes = whats_new(program, &all, &version);
    Ok(Some((version, notes)))
}

/// The news of all versions after this one up to `to`.
fn whats_new(program: &Program, releases: &Value, to: &str) -> String {
    news(program, releases, |version| is_newer(version, program.version) && !is_newer(version, to))
}

/// The news of all versions, the newest first.
// ponytail: the newest 100, the link beside it leads to the rest
pub fn all_news(program: &Program) -> Result<String, String> {
    let text = news(program, &github_api(program, "releases?per_page=100")?, |version| is_newer(version, "0.0.0"));
    if text.is_empty() { Err(program.text("No version has been published yet.", &[])) } else { Ok(text) }
}

/// The news of the versions `wanted`, each under a heading.
fn news(program: &Program, releases: &Value, wanted: impl Fn(&str) -> bool) -> String {
    let mut text = String::new();
    for release in releases.as_array().into_iter().flatten() {
        let version = version_of(release);
        if wanted(version) {
            let heading = program.text("New in {}", &[version]);
            let notes = notes(text_of(release, "body"), version, &heading);
            if !notes.is_empty() {
                text += &format!("## {heading}\n{notes}\n");
            }
        }
    }
    text
}

/// The part of a release text for the person: what stands under the heading in their language, or in English. Without
/// such headings it is everything up to the notes on downloading and the list for developers GitHub adds.
fn notes(body: &str, version: &str, heading: &str) -> String {
    let lines = || body.lines().map(str::trim_end);
    let section = |heading: &str| {
        let mut rest = lines().skip_while(|line| line.strip_prefix("## ") != Some(heading));
        rest.next().map(|_| rest.take_while(|line| !line.starts_with("## ")).collect::<Vec<_>>())
    };
    let for_all = || {
        let end = |line: &str| {
            line.starts_with("## What's Changed")
                || line.starts_with("**Full Changelog**")
                || line.trim_matches(['#', '*', ':', ' ']) == "Herunterladen"
        };
        lines().take_while(|line| !end(line)).collect()
    };
    let found = section(heading).or_else(|| section(&format!("New in {version}"))).unwrap_or_else(for_all);
    found.join("\n").trim().to_string()
}

/// The archive for Linux. Where only the program for the terminal is swapped, the small one is enough, if the release has
/// it. In that one lies what `ablauf/linux.sh` puts there: `bin/<program>-cli` and a link. A lost companion counts as one
/// beside it: it comes back before the swap and is then swapped too.
fn archive<'a>(program: &Program, exe: &Path, release: &'a Value) -> Option<&'a Value> {
    let alone = program.in_archive == format!("bin/{}", small_package(program))
        && companions_beside(program, exe).is_empty()
        && lost_companions(program, exe).next().is_none();
    let small = if alone { asset(release, &small_file(program.tar_gz)) } else { None };
    small.or_else(|| asset(release, program.tar_gz))
}

/// The version a release stands for; None when it has no file `name`.
fn parse_release(release: &Value, name: &str) -> Option<Release> {
    asset(release, name)?;
    let date: Vec<&str> = text_of(release, "published_at").split('T').next()?.rsplit('-').collect();
    Some(Release { version: version_of(release).to_string(), date: date.join(".") })
}

/// All versions for this system, the newest first.
pub fn all_versions(program: &Program) -> Result<Vec<Release>, String> {
    let (name, oldest) = match (program.special)() {
        Some(special) => (special.file.to_string(), special.oldest),
        None => (std::env::current_exe().map_or(Kind::Own, |exe| Kind::of(program, &exe)).file_name(program), ""),
    };
    let releases = github_api(program, "releases?per_page=100")?;
    let releases = releases.as_array().into_iter().flatten().filter_map(|release| parse_release(release, &name));
    Ok(releases.filter(|release| !is_newer(oldest, &release.version)).collect())
}

/// Compares with "sha256:…", as GitHub gives it for every file of a release.
pub fn checksum_matches(data: &[u8], digest: &str) -> bool {
    let actual: String = Sha256::digest(data).iter().map(|byte| format!("{byte:02x}")).collect();
    digest.strip_prefix("sha256:").is_some_and(|want| want.eq_ignore_ascii_case(&actual))
}

fn load(program: &Program, asset: &Value, progress: &Progress) -> Result<Vec<u8>, String> {
    progress.loaded.store(0, Relaxed);
    progress.size.store(asset["size"].as_u64().unwrap_or(0), Relaxed);
    let data = download_with(program, text_of(asset, "browser_download_url"), 30, progress)?;
    if checksum_matches(&data, text_of(asset, "digest")) {
        return Ok(data);
    }
    Err(program.text("The file loaded is damaged. Nothing was changed.", &[]))
}

/// Loads the version, checks it, puts it in the place of this program and starts it. After Ok this program has to end.
/// The windows do this by themselves; a program for the terminal calls it.
pub fn install(program: &Program, version: &str) -> Result<(), String> {
    install_with(program, version, &Progress::default())
}

pub fn install_with(program: &Program, version: &str, progress: &Progress) -> Result<(), String> {
    // asked before the swap: Linux names a replaced program "….alt" or "… (deleted)"
    let exe = std::env::current_exe().map_err(|error| error.to_string())?;
    let kind = Kind::of(program, &exe);
    let special = (program.special)();
    let release = github_api(program, &format!("releases/tags/v{version}"))?;
    if let (None, Some(for_all)) = (&special, installed(&exe))
        && let Some(setup) = setup_in(&release)
    {
        let data = load(program, setup, progress)?;
        // an earlier version to go back to can have one that asks everything again
        if can_update(&data) {
            install_by_setup(program, &exe, for_all, &data)?;
            if program.terminal {
                clean_up_beside(program, &exe);
            }
            return Ok(());
        }
    }
    let main = match &special {
        Some(special) => asset(&release, special.file),
        None if kind == Kind::Own && !cfg!(windows) => archive(program, &exe, &release),
        None => asset(&release, &kind.file_name(program)),
    };
    let main = main.ok_or_else(|| program.text("Version {} has no file for this system.", &[version]))?;
    let data = load(program, main, progress)?;
    if let Some(Special { install, .. }) = special {
        return install(data);
    }
    let (mut swapped, mut _alone) = (Vec::new(), None);
    if kind == Kind::Own {
        // held until the new version runs or the one before is back
        _alone = Some(alone(&exe).map_err(|error| not_replaced(program, &exe, &error))?);
        bring_companions_back(program, &exe)?;
        let files = new_files(program, &exe, version, &release, &data, progress)?;
        replace_all(&files).map_err(|error| not_replaced(program, &exe, &error))?;
        swapped.extend(files.into_iter().map(|file| file.0));
    } else {
        install_package(program, kind, &data).map_err(|error| not_replaced(program, &exe, &error))?;
    }
    start_or_restore(program, &exe, &swapped, 15, Duration::from_secs(1))?;
    if program.terminal {
        clean_up_beside(program, &exe);
    }
    Ok(())
}

fn not_replaced(program: &Program, exe: &Path, error: &io::Error) -> String {
    // the file that is missing now, this program first
    let lost = if exe.exists() { lost_companions(program, exe).next() } else { None };
    let exe = lost.as_deref().unwrap_or(exe);
    let why = match error.kind() {
        // Linux names a program that another window has replaced "… (deleted)"; the new one can be started
        IN_THE_WAY if cfg!(unix) || exe.exists() => program.text(
            "Another window of the program is in the way. Please close all its windows, start it again and try again.",
            &[],
        ),
        _ if exe.exists() => error.to_string(),
        // the one before could not come back: once this window is closed, there is nothing to start
        _ => format!("{} ({error})", program.text("Please download the program again.", &[])),
    };
    format!("{} {why}\n{}", program.text("The program cannot be replaced:", &[]), exe.display())
}

/// The setup of a release. All programs name it like this, see `installer/basis.iss`.
fn setup_in(release: &Value) -> Option<&Value> {
    release["assets"].as_array()?.iter().find(|asset| text_of(asset, "name").ends_with("-Setup.exe"))
}

/// What a setup that knows how to update has among its properties, see `VersionInfoProductTextVersion` in
/// `installer/basis.iss`.
const UPDATE: &str = "/UPDATE=1";

fn can_update(setup: &[u8]) -> bool {
    let mark: Vec<u8> = UPDATE.encode_utf16().flat_map(u16::to_le_bytes).collect();
    setup.starts_with(b"MZ") && setup.windows(mark.len()).any(|part| part == mark)
}

/// Whether the setup has put this program here for the person who runs it, and if so whether for all. None for a file on
/// its own, and for one of another account: the setup would not find it and install a second one.
#[cfg(windows)]
fn installed(exe: &Path) -> Option<bool> {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    let folder = exe.parent()?;
    let is_here = |root| installed_folders(root).iter().any(|other| is_same_folder(other, folder));
    [(HKEY_CURRENT_USER, false), (HKEY_LOCAL_MACHINE, true)].into_iter().find(|&(root, _)| is_here(root)).map(|at| at.1)
}

#[cfg(unix)]
fn installed(_: &Path) -> Option<bool> {
    None
}

#[cfg(windows)]
fn is_same_folder(a: &str, b: &Path) -> bool {
    let plain = |text: &str| text.trim_end_matches('\\').to_lowercase();
    !a.is_empty() && plain(a) == plain(&b.to_string_lossy())
}

/// The folders of all programs a setup by Inno has installed.
#[cfg(windows)]
fn installed_folders(root: windows_sys::Win32::System::Registry::HKEY) -> Vec<String> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::System::Registry::{
        KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY, RRF_RT_REG_SZ, RegCloseKey, RegEnumKeyExW, RegGetValueW,
        RegOpenKeyExW,
    };
    let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let list = wide("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall");
    let value = wide("InstallLocation");
    let mut folders = Vec::new();
    // a setup that itself runs with 32 bits writes elsewhere
    for view in [KEY_WOW64_64KEY, KEY_WOW64_32KEY] {
        let mut all = null_mut();
        // SAFETY: the text ends with 0, the key is closed below
        if unsafe { RegOpenKeyExW(root, list.as_ptr(), 0, KEY_READ | view, &mut all) } != 0 {
            continue;
        }
        for index in 0.. {
            // the longest name a key can have, and the 0
            let mut name = [0u16; 256];
            let mut length = name.len() as u32;
            // SAFETY: the buffer has the length given
            let end = unsafe {
                RegEnumKeyExW(all, index, name.as_mut_ptr(), &mut length, null(), null_mut(), null_mut(), null_mut())
            };
            if end != 0 {
                break;
            }
            if !String::from_utf16_lossy(&name[..length as usize]).ends_with("_is1") {
                continue;
            }
            let mut folder = [0u16; 1024];
            let mut size = size_of_val(&folder) as u32;
            // SAFETY: both texts end with 0, the buffer has the size given
            let got = unsafe {
                let to = folder.as_mut_ptr().cast();
                RegGetValueW(all, name.as_ptr(), value.as_ptr(), RRF_RT_REG_SZ, null_mut(), to, &mut size)
            };
            if got == 0 {
                folders.push(String::from_utf16_lossy(folder.split(|&unit| unit == 0).next().unwrap_or_default()));
            }
        }
        // SAFETY: opened above
        unsafe { RegCloseKey(all) };
    }
    folders
}

/// Lets the setup install the version and starts it. The setup asks nothing it has asked before, see `/UPDATE=1` in
/// `installer/basis.iss`. Meanwhile this program goes on as "….alt".
fn install_by_setup(program: &Program, exe: &Path, for_all: bool, data: &[u8]) -> Result<(), String> {
    let folder = exe.parent().unwrap_or(exe);
    let failed = |error: io::Error| not_replaced(program, exe, &error);
    // where all share the program, only the setup may write; it is never there twice
    let _alone = if for_all { None } else { Some(alone(exe).map_err(failed)?) };
    // a window from before the last update still runs from it
    let old = with_ending(exe, ".alt");
    if !for_all && std::fs::remove_file(&old).is_err() && old.exists() {
        return Err(failed(IN_THE_WAY.into()));
    }
    let own = tempfile::tempdir().map_err(failed)?;
    let setup = own.path().join("Setup.exe");
    std::fs::write(&setup, data).map_err(failed)?;
    let mut code = None;
    let args = setup_args(for_all, program.terminal && std::env::var_os("SSH_CONNECTION").is_some());
    again(|| {
        code = Command::new(&setup).args(&args).status()?.code();
        Ok(())
    })
    .map_err(failed)?;
    let moved = moved_aside(folder);
    if code != Some(0) {
        // the setup does this itself, unless something has ended it
        for path in moved.iter().filter(|path| !path.exists()) {
            let _ = again(|| rename(&with_ending(path, ".alt"), path));
        }
        return Err(match code {
            _ if !exe.exists() => program.text("Please download the program again.", &[]),
            // cancelled, also where Windows asks for the administrator
            Some(2 | 5) => String::new(),
            // it has said why
            Some(7) => failed(IN_THE_WAY.into()),
            code => format!("{} (Setup: {})", program.text("The version before stays.", &[]), code.unwrap_or(-1)),
        });
    }
    // where all share the program, this one may not bring anything back
    start_or_restore(program, exe, if for_all { &[] } else { &moved }, 15, Duration::from_secs(1))
}

fn setup_args(for_all: bool, unseen: bool) -> Vec<&'static str> {
    let mut args = vec![UPDATE, if for_all { "/ALLUSERS" } else { "/CURRENTUSER" }, "/NORESTART"];
    if unseen {
        // nobody could answer; new options are then as the setup proposes them
        args.extend(["/VERYSILENT", "/SUPPRESSMSGBOXES"]);
    }
    args
}

/// What the setup has put out of its way: programs and libraries with their one before beside them as "….alt". It looks no
/// deeper than one folder either.
fn moved_aside(folder: &Path) -> Vec<PathBuf> {
    let list = |folder: &Path| std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());
    let deeper = list(folder).filter(|path| path.is_dir()).flat_map(|path| list(&path).collect::<Vec<_>>());
    let all = list(folder).chain(deeper);
    let is_old = |path: &PathBuf| {
        let name = path.to_string_lossy().to_lowercase();
        name.ends_with(".exe.alt") || name.ends_with(".dll.alt")
    };
    all.filter(is_old).map(|path| path.with_extension("")).collect()
}

/// This program and those beside it as they are in the release: where each belongs and its content.
fn new_files(
    program: &Program,
    exe: &Path,
    version: &str,
    release: &Value,
    data: &[u8],
    progress: &Progress,
) -> Result<Vec<(PathBuf, Vec<u8>)>, String> {
    let unpack = |data: &[u8], in_archive: &str| program_in(data, &in_archive.replace("{version}", version));
    let failed = |error: io::Error| not_replaced(program, exe, &error);
    let mut files = Vec::new();
    for (path, name, in_archive) in companions_beside(program, exe) {
        // an older version can be without it; then the one there stays
        let unpacked = if cfg!(windows) {
            let Some(asset) = asset(release, name) else { continue };
            unpack(&load(program, asset, progress)?, in_archive)
        } else {
            match unpack(data, in_archive) {
                Err(error) if error.kind() == io::ErrorKind::InvalidData => continue,
                unpacked => unpacked,
            }
        };
        files.push((path, unpacked.map_err(failed)?));
    }
    files.push((exe.into(), unpack(data, program.in_archive).map_err(failed)?));
    Ok(files)
}

/// The other programs that lie beside this one: path, file of the release, place in the archive.
fn companions_beside(program: &Program, exe: &Path) -> Vec<(PathBuf, &'static str, &'static str)> {
    companions(program, exe).filter(|companion| companion.0.is_file()).collect()
}

/// Also those that are not there. A link is none: in the archive for the terminal the short command links to this
/// program, and the one with windows must not take its place.
fn companions(program: &Program, exe: &Path) -> impl Iterator<Item = (PathBuf, &'static str, &'static str)> {
    let place = |&(name, in_archive): &(&'static str, &'static str)| {
        let here = if cfg!(windows) { name } else { in_archive.rsplit('/').next().unwrap_or(in_archive) };
        (exe.with_file_name(here), name, in_archive)
    };
    program.companions.iter().map(place).filter(|companion| !companion.0.is_symlink())
}

/// Those of which only the file before is left: a swap has failed and could not bring them back.
fn lost_companions(program: &Program, exe: &Path) -> impl Iterator<Item = PathBuf> {
    let is_lost = |path: &PathBuf| !path.exists() && with_ending(path, ".alt").exists();
    companions(program, exe).map(|companion| companion.0).filter(is_lost)
}

/// Before the next swap, which would pass them over and still tell of success. One the person has deleted in the seconds
/// after an update comes back too: better one too many than one missing.
fn bring_companions_back(program: &Program, exe: &Path) -> Result<(), String> {
    for path in lost_companions(program, exe) {
        again(|| rename(&with_ending(&path, ".alt"), &path)).map_err(|error| not_replaced(program, exe, &error))?;
    }
    Ok(())
}

/// A package belongs to the system: its package manager installs it once the person gave the password.
fn install_package(program: &Program, kind: Kind, data: &[u8]) -> io::Result<()> {
    let folder = tempfile::tempdir()?;
    let file = folder.path().join(kind.file_name(program));
    std::fs::write(&file, data)?;
    let command: &[&str] = match kind {
        // Fedora refuses packages without a signature; the checksum from GitHub was compared before
        Kind::Rpm { .. } => &["rpm", "-U", "--oldpackage", "--replacepkgs", "--nosignature"],
        _ => &["apt-get", "install", "-y", "--allow-downgrades"],
    };
    // a terminal can ask for the password itself, also where there is no desktop
    let mut command_line = match program.terminal {
        false => Command::new("pkexec"),
        true if is_root() => Command::new("env"),
        true => Command::new("sudo"),
    };
    command_line.args(command).arg(&file);
    if program.terminal {
        command_line.stdin(Stdio::inherit()).stdout(Stdio::inherit());
    }
    let out = command_line.output()?;
    if out.status.success() {
        return Ok(());
    }
    let text = String::from_utf8_lossy(&out.stderr);
    Err(io::Error::other(text.trim().lines().last().unwrap_or(command[0]).to_string()))
}

#[cfg(unix)]
fn is_root() -> bool {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata("/proc/self").is_ok_and(|process| process.uid() == 0)
}

#[cfg(windows)]
fn is_root() -> bool {
    false
}

/// The program in a file of a release: on Windows the file itself, on Linux it is in the archive.
fn program_in(data: &[u8], in_archive: &str) -> io::Result<Vec<u8>> {
    let none = |why| Err(io::Error::new(io::ErrorKind::InvalidData, why));
    if cfg!(windows) {
        return if data.starts_with(b"MZ") { Ok(data.to_vec()) } else { none("not a Windows program") };
    }
    let folder = tempfile::tempdir()?;
    let archive = folder.path().join("archive.tar.gz");
    std::fs::write(&archive, data)?;
    let out = Command::new("tar").arg("-xzOf").arg(&archive).arg(in_archive).output()?;
    let good = out.status.success() && out.stdout.starts_with(b"\x7fELF");
    if good { Ok(out.stdout) } else { none("no program in the archive") }
}

fn with_ending(path: &Path, ending: &str) -> PathBuf {
    let mut combined = path.as_os_str().to_owned();
    combined.push(ending);
    combined.into()
}

/// Another window of this program is installing, or still runs from a file that has to go.
const IN_THE_WAY: io::ErrorKind = io::ErrorKind::ExecutableFileBusy;

/// The same for all programs in a folder, since each swaps those beside it too. The name is not one a person would give:
/// the file goes when the lock ends.
#[cfg(windows)]
const LOCK: &str = ".rust-bausteine.sperre";

/// Only one window at a time may swap the files: two at once could leave no program at all. The lock ends with the
/// file, also after a crash.
// ponytail: a program that has nothing to do with this one cannot install in these seconds either, if it is in the same
// folder. A lock for each set of programs would need a name all of them know, and on Linux a file that is taken away
// safely and is not in the way after a crash.
#[cfg(windows)]
fn alone(exe: &Path) -> io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    const DELETE_ON_CLOSE: u32 = 0x0400_0000;
    // a link of that name goes and not the file it leads to
    const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    const HELD_BY_ANOTHER: i32 = 32;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).share_mode(0).custom_flags(DELETE_ON_CLOSE | OPEN_REPARSE_POINT);
    options.open(exe.with_file_name(LOCK)).map_err(|error| match error.raw_os_error() {
        Some(HELD_BY_ANOTHER) => IN_THE_WAY.into(),
        _ => error,
    })
}

/// See above. Linux can lock the folder itself; where the disk knows no locks it goes on without one.
#[cfg(unix)]
fn alone(exe: &Path) -> io::Result<std::fs::File> {
    let folder = std::fs::File::open(exe.parent().unwrap_or(exe))?;
    match folder.try_lock() {
        Err(std::fs::TryLockError::WouldBlock) => Err(IN_THE_WAY.into()),
        _ => Ok(folder),
    }
}

/// Virus scanners hold a fresh file for some seconds, and Windows does not rename it then.
fn again(mut rename: impl FnMut() -> io::Result<()>) -> io::Result<()> {
    for _ in 1..20 {
        match rename() {
            Err(error) if error.kind() != io::ErrorKind::NotFound => pause(),
            done => return done,
        }
    }
    rename()
}

fn pause() {
    std::thread::sleep(if cfg!(test) { Duration::from_millis(1) } else { Duration::from_millis(500) });
    #[cfg(all(test, windows))]
    tests::scanner::after_a_pause();
}

fn rename(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::rename(from, to)?;
    #[cfg(all(test, windows))]
    tests::scanner::after_a_rename(to);
    Ok(())
}

/// Either all files are new afterwards or none is.
fn replace_all(files: &[(PathBuf, Vec<u8>)]) -> io::Result<()> {
    for (index, (path, data)) in files.iter().enumerate() {
        replace(path, data).inspect_err(|_| {
            for (done, _) in &files[..index] {
                let _ = restore(done);
            }
        })?;
    }
    Ok(())
}

fn replace(exe: &Path, data: &[u8]) -> io::Result<()> {
    let (new, old) = (with_ending(exe, ".neu"), with_ending(exe, ".alt"));
    // the one before comes back, if need be on the next try. It is not there when another window has replaced it on Linux
    let is_there = || exe.exists() || again(|| rename(&old, exe)).is_ok();
    if !is_there() {
        return Err(IN_THE_WAY.into());
    }
    // before anything is touched. A window from before the last update runs from the old file, and Windows keeps that.
    // Linux does not, there it is something else, such as missing rights
    match std::fs::remove_file(&old) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            return Err(if cfg!(windows) { IN_THE_WAY.into() } else { error });
        }
        _ => (),
    }
    let write = || {
        // one left there may belong to someone else or be a link to another file: writing would go there
        if let Err(error) = std::fs::remove_file(&new)
            && error.kind() != io::ErrorKind::NotFound
        {
            return Err(error);
        }
        let mut file = std::fs::File::create_new(&new)?;
        file.write_all(data)?;
        // without it a power cut can leave an empty file under the right name
        file.sync_all()
    };
    let done = write().and_then(|()| {
        // the same rights as before; on Linux running it is one of them
        #[cfg(unix)]
        std::fs::set_permissions(&new, std::fs::metadata(exe)?.permissions())?;
        // Windows lets a running file be renamed, but not overwritten
        again(|| {
            // away already when the one before could not come back on the last try
            if exe.exists() {
                rename(exe, &old)?;
            }
            // back at once and not after the pauses: meanwhile there would be no program
            rename(&new, exe).inspect_err(|_| _ = rename(&old, exe))
        })
    });
    done.inspect_err(|_| {
        // without a program nothing is thrown away
        if is_there() {
            let _ = std::fs::remove_file(&new);
        }
    })
}

/// Brings the file before back.
fn restore(exe: &Path) -> io::Result<()> {
    let old = with_ending(exe, ".alt");
    // without the file before nothing is deleted; the scanner may have taken the new one away already
    std::fs::metadata(&old)?;
    // moved away and not deleted: if the one before cannot come back, there is still a program
    let bad = with_ending(exe, ".neu");
    again(|| {
        let _ = rename(exe, &bad);
        rename(&old, exe).inspect_err(|_| _ = rename(&bad, exe))
    })?;
    let _ = std::fs::remove_file(bad);
    Ok(())
}

/// Starts the new version. Virus scanners often hold a fresh file for some seconds. If it does not start at all, the
/// `swapped` files before come back, or there would be no program left.
fn start_or_restore(
    program: &Program,
    exe: &Path,
    swapped: &[PathBuf],
    tries: u32,
    pause: Duration,
) -> Result<(), String> {
    start(exe, program.start_args, tries, pause).map_err(|error| {
        // every file on its own: one that fails does not stop the others
        let restored = |file: &PathBuf| restore(file).map_err(|error| format!("{}: {error}", file.display()));
        let failed: Vec<String> = swapped.iter().filter_map(|file| restored(file).err()).collect();
        // a package has no file before
        if failed.is_empty() && !swapped.is_empty() {
            return format!("{} ({error})", program.text("The version before stays.", &[]));
        }
        let why = [vec![error], failed].concat().join("; ");
        format!("{} ({why})", program.text("Please download the program again.", &[]))
    })
}

fn start(exe: &Path, args: &[&str], tries: u32, pause: Duration) -> Result<(), String> {
    let mut last = String::new();
    for _ in 0..tries {
        // what it writes is not for the terminal this one may run in
        match Command::new(exe).args(args).stdout(Stdio::null()).spawn() {
            Ok(mut child) => {
                // if it ends at once with an error, the old window stays open
                let until = Instant::now() + pause * 3;
                while Instant::now() < until {
                    match child.try_wait() {
                        Ok(Some(end)) if !end.success() => return Err(end.to_string()),
                        Ok(Some(_)) => break,
                        _ => std::thread::sleep(Duration::from_millis(20)),
                    }
                }
                return Ok(());
            }
            Err(error) => last = error.to_string(),
        }
        std::thread::sleep(pause);
    }
    Err(last)
}

/// Once at the start: removes the files before that an update left.
pub fn clean_up(program: &Program) {
    if let Ok(exe) = std::env::current_exe() {
        clean_up_beside(program, &exe);
    }
}

/// After a swap Linux names this program "….alt", so `exe` is the path from before it.
fn clean_up_beside(program: &Program, exe: &Path) {
    let companions = companions_beside(program, exe).into_iter().map(|companion| companion.0);
    let old: Vec<PathBuf> =
        companions.chain([exe.into()]).map(|path| with_ending(&path, ".alt")).filter(|old| old.exists()).collect();
    if old.is_empty() {
        return;
    }
    let old: BTreeSet<PathBuf> = match installed(exe).and(exe.parent()) {
        Some(folder) => moved_aside(folder).iter().map(|path| with_ending(path, ".alt")).chain(old).collect(),
        None => old.into_iter().collect(),
    };
    let remove = move || {
        // a swap that has failed since then may have left nothing else of the program
        let not_needed = old.iter().filter(|file| file.with_extension("").exists());
        not_needed.filter(|file| std::fs::remove_file(file).is_err() && file.exists()).count() == 0
    };
    if program.terminal {
        // Windows keeps the one that is running until the next start
        remove();
        return;
    }
    std::thread::spawn(move || {
        // so long the version before may still bring them back, see `start`; after it they can be held for a moment
        std::thread::sleep(Duration::from_secs(5));
        for _ in 0..20 {
            if remove() {
                return;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::PROGRAM;
    use serde_json::json;

    /// A virus scanner, without the chance of a real one: it takes a file between two steps and lets it go at a pause.
    #[cfg(windows)]
    pub mod scanner {
        use super::*;
        use std::cell::{Cell, RefCell};

        thread_local! {
            /// what it holds, and for how many pauses after the next one
            static HELD: RefCell<Vec<(u32, std::fs::File)>> = const { RefCell::new(Vec::new()) };
            /// so long it holds "….neu" and "….alt", from when the program is moved away
            pub static SWAP: Cell<Option<[u32; 2]>> = const { Cell::new(None) };
        }

        /// Others may read the file, but not rename or delete it.
        pub fn hold(file: &Path, pauses: u32) {
            use std::os::windows::fs::OpenOptionsExt;
            const SHARE_READ: u32 = 1;
            let file = std::fs::OpenOptions::new().read(true).share_mode(SHARE_READ).open(file).unwrap();
            HELD.with_borrow_mut(|held| held.push((pauses, file)));
        }

        pub fn holds_nothing() -> bool {
            HELD.with_borrow(Vec::is_empty)
        }

        pub fn let_go() {
            HELD.take();
        }

        pub fn after_a_pause() {
            HELD.with_borrow_mut(|held| {
                held.retain(|(pauses, _)| *pauses > 0);
                held.iter_mut().for_each(|(pauses, _)| *pauses -= 1);
            });
        }

        pub fn after_a_rename(to: &Path) {
            if let Some([new, old]) = SWAP.take() {
                hold(&to.with_extension("neu"), new);
                hold(to, old);
            }
        }
    }

    const NEW: &[u8] = if cfg!(windows) { b"MZ new" } else { b"\x7fELF new" };

    #[test]
    fn versions_and_pause() {
        assert!(is_newer("v1.10.0", "1.9.9") && is_newer("2.0.0", "1.9.9"));
        for old in ["v1.0.0", "1.0.1", "v1.0", "abc", "", "v2.0.0-beta.1"] {
            assert!(!is_newer(old, "1.0.1"), "{old}");
        }
        assert!(is_newer("0.3.0", "0.3.0-rc1") && !is_newer("0.2.9", "0.3.0-rc1"));
        assert!(is_due(0, now()) && is_due(2000, 1000));
        assert!(!is_due(1000, 1000 + CHECK_INTERVAL - 1) && is_due(1000, 1000 + CHECK_INTERVAL));
    }

    #[test]
    fn a_release_needs_the_file_for_this_system() {
        let release = json!({ "tag_name": "v0.3.0", "published_at": "2027-01-02T10:00:00Z", "assets": [
            { "name": "My-Tool.exe", "browser_download_url": "https://x/y", "digest": "sha256:ab" }, { "name": "My-Tool-0.3.0.zip" },
        ] });
        let want = Release { version: "0.3.0".into(), date: "02.01.2027".into() };
        for name in ["My-Tool.exe", "My-Tool-{version}.zip"] {
            assert_eq!(parse_release(&release, name).as_ref(), Some(&want));
        }
        assert_eq!(parse_release(&release, "My-Tool-Linux-amd64.deb"), None);
        assert_eq!(parse_release(&json!({ "message": "Not Found" }), "My-Tool.exe"), None);
        assert_eq!(Kind::of(&PROGRAM, Path::new("/home/a/my-tool")), Kind::Own);
    }

    #[test]
    fn the_terminal_package_has_its_own_file() {
        assert_eq!(Kind::Deb { small: false }.file_name(&PROGRAM), "My-Tool-Linux-amd64.deb");
        assert_eq!(Kind::Deb { small: true }.file_name(&PROGRAM), "My-Tool-cli-Linux-amd64.deb");
        assert_eq!(Kind::Rpm { small: true }.file_name(&PROGRAM), "My-Tool-cli-Linux-x86_64.rpm");
        // only the last "-Linux" is the system
        assert_eq!(small_file("Linux-Linux-Tool-Linux-amd64.deb"), "Linux-Linux-Tool-cli-Linux-amd64.deb");
        // the same package, whichever of the two programs asks
        assert_eq!(small_package(&PROGRAM), "my-tool-cli");
        assert_eq!(small_package(&Program { packaged: "/usr/bin/my-tool-cli", ..PROGRAM }), "my-tool-cli");
    }

    #[test]
    fn the_terminal_program_alone_gets_the_small_archive() {
        const TERMINAL: Program =
            Program { in_archive: "bin/my-tool-cli", companions: &[("my-tool.exe", "bin/my-tool")], ..PROGRAM };
        const BIG: &str = "My-Tool-Linux-x86_64.tar.gz";
        const SMALL: &str = "My-Tool-cli-Linux-x86_64.tar.gz";
        let folder = tempfile::tempdir().unwrap();
        let exe = folder.path().join("my-tool-cli");
        let both = json!({ "assets": [{ "name": BIG }, { "name": SMALL }] });
        let before = json!({ "assets": [{ "name": BIG }] });
        let name = |program: &Program, exe: &Path, release: &Value| {
            archive(program, exe, release).map(|asset| text_of(asset, "name").to_string()).unwrap_or_default()
        };
        assert_eq!(name(&TERMINAL, &exe, &both), SMALL);
        // a release without the small one
        assert_eq!(name(&TERMINAL, &exe, &before), BIG);
        // the program with windows is never in the small one, also when nothing lies beside it
        assert_eq!(name(&PROGRAM, &folder.path().join("my-tool"), &both), BIG);
        let other = folder.path().join(if cfg!(windows) { "my-tool.exe" } else { "my-tool" });
        // the short command of the small archive
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("my-tool-cli", &other).unwrap();
            std::fs::write(&exe, "cli").unwrap();
            assert_eq!(name(&TERMINAL, &exe, &both), SMALL);
            std::fs::remove_file(&other).unwrap();
        }
        // the one with windows lies beside it and is swapped too
        std::fs::write(&other, "window").unwrap();
        assert_eq!(name(&TERMINAL, &exe, &both), BIG);
        // also when only the file before is left of it
        std::fs::rename(&other, with_ending(&other, ".alt")).unwrap();
        assert_eq!(name(&TERMINAL, &exe, &both), BIG);
    }

    #[test]
    fn dpkg_names_the_package_first() {
        assert!(dpkg_names(b"my-tool-cli: /usr/bin/my-tool-cli\n", "my-tool-cli"));
        assert!(dpkg_names(b"my-tool-cli:amd64: /usr/bin/my-tool-cli\n", "my-tool-cli"));
        assert!(!dpkg_names(b"my-tool: /usr/bin/my-tool-cli\n", "my-tool-cli"));
        assert!(!dpkg_names(b"", "my-tool-cli"));
    }

    #[cfg(unix)]
    #[test]
    fn the_short_command_is_no_program_of_its_own() {
        let folder = tempfile::tempdir().unwrap();
        let exe = folder.path().join("my-tool");
        std::fs::write(&exe, "cli").unwrap();
        let link = folder.path().join("my-tool-cli");
        std::os::unix::fs::symlink("my-tool", &link).unwrap();
        assert!(companions_beside(&PROGRAM, &exe).is_empty());
        // not a lost one either while the program it leads to is away
        std::fs::write(with_ending(&link, ".alt"), "old").unwrap();
        std::fs::remove_file(&exe).unwrap();
        bring_companions_back(&PROGRAM, &exe).unwrap();
        assert!(link.is_symlink());
    }

    #[test]
    fn the_news_of_all_versions_since() {
        let release = |version: &str| {
            let body = format!(
                "## Neu in {version}\r\n\r\n- **A:** de{version}\r\n\r\n## New in {version}\r\n\r\n- en{version}\r\n\r\n## What's Changed\r\n* x"
            );
            json!({ "tag_name": format!("v{version}"), "body": body })
        };
        let mut all = json!([release("1.4.0"), release("1.3.0"), release("1.2.0"), release("1.1.0")]);
        all[2]["body"] = Value::Null;
        assert_eq!(whats_new(&PROGRAM, &all, "1.3.0"), "## Neu in 1.3.0\n- **A:** de1.3.0\n");
        // a language without a text of its own gets the English one
        let french =
            Program { translate: |text| if text == "New in {}" { "Nouveau dans {}" } else { text }, ..PROGRAM };
        assert_eq!(
            whats_new(&french, &all, "1.4.0"),
            "## Nouveau dans 1.4.0\n- en1.4.0\n## Nouveau dans 1.3.0\n- en1.3.0\n"
        );
        assert_eq!(whats_new(&PROGRAM, &Value::Null, "1.4.0"), "");
        // the installed one and those before it too
        let every = news(&PROGRAM, &all, |_| true);
        assert!(
            every.starts_with("## Neu in 1.4.0\n") && every.ends_with("## Neu in 1.1.0\n- **A:** de1.1.0\n"),
            "{every}"
        );
    }

    #[test]
    fn only_a_setup_that_can_update_is_used() {
        let release = json!({ "assets": [{ "name": "My-Tool.exe" }, { "name": "My-Tool-Setup.exe" }] });
        assert_eq!(setup_in(&release).unwrap()["name"], "My-Tool-Setup.exe");
        assert!(setup_in(&json!({ "assets": [{ "name": "My-Tool.exe" }] })).is_none());
        let wide = |text: &str| text.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
        assert!(can_update(&[b"MZ..", wide("1.2.3 (/UPDATE=1)").as_slice()].concat()));
        assert!(!can_update(&[b"MZ..", wide("1.2.3").as_slice()].concat()) && !can_update(&wide("/UPDATE=1")));
    }

    #[test]
    fn what_the_setup_moved_is_found() {
        let folder = tempfile::tempdir().unwrap();
        let deep = folder.path().join("bin/deep");
        std::fs::create_dir_all(&deep).unwrap();
        for name in ["my-tool.exe.alt", "my-tool.exe", "bin/my-tool.exe.alt", "bin/deep/x.exe.alt", "notes.alt"] {
            std::fs::write(folder.path().join(name), "").unwrap();
        }
        let mut found = moved_aside(folder.path());
        found.sort();
        assert_eq!(found, [folder.path().join("bin").join("my-tool.exe"), folder.path().join("my-tool.exe")]);
    }

    #[cfg(windows)]
    #[test]
    fn a_file_on_its_own_has_no_setup() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(installed(&folder.path().join("my-tool.exe")), None);
        assert!(is_same_folder(r"C:\Programs\My Tool\", Path::new(r"c:\programs\my tool")));
        assert!(
            !is_same_folder("", Path::new("")) && !is_same_folder(r"C:\Programs", Path::new(r"C:\Programs\My Tool"))
        );
    }

    /// `ablauf/test_setup.ps1` builds the setup, installs the version before and says what it expects.
    #[cfg(windows)]
    #[test]
    #[ignore = "needs a real setup"]
    fn a_real_setup() {
        let var = |name: &str| std::env::var(name).unwrap();
        let exe = PathBuf::from(var("SETUP_EXE"));
        let data = std::fs::read(var("SETUP_FILE")).unwrap();
        let for_all = var("SETUP_FOR_ALL") == "1";
        assert_eq!(installed(&exe), Some(for_all));
        assert!(can_update(&data));
        let result = install_by_setup(&PROGRAM, &exe, for_all, &data);
        assert_eq!(result.is_ok(), var("SETUP_WORKS") == "1", "{result:?}");
    }

    #[test]
    fn a_text_without_headings_for_languages() {
        for end in ["**Herunterladen**\n\n- Windows", "## What's Changed\n* x", "**Full Changelog**: x", ""] {
            assert_eq!(notes(&format!("- **A:** b\r\n\r\n{end}"), "1.2.0", "Neu in 1.2.0"), "- **A:** b", "{end}");
        }
    }

    #[test]
    fn a_silent_server_is_not_waited_for() {
        // takes the connection and never says a word
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let start = Instant::now();
        let url = format!("https://{}", server.local_addr().unwrap());
        let error = download(&PROGRAM, &url, 1).unwrap_err();
        assert!(error.starts_with("Keine Verbindung zu GitHub."), "{error}");
        assert!(start.elapsed() < Duration::from_secs(20), "{:?}", start.elapsed());
    }

    #[test]
    fn a_name_can_have_an_umlaut() {
        let program = Program { name: "Foto Prüfer", ..PROGRAM };
        // nobody listens there
        let error = download(&program, "https://127.0.0.1:9", 1).unwrap_err();
        assert!(error.starts_with("Keine Verbindung zu GitHub."), "{error}");
    }

    #[test]
    fn a_problem_of_github_is_not_one_of_the_internet() {
        for code in [403, 429, 500, 503] {
            let error = no_answer(&PROGRAM, &ureq::Error::StatusCode(code));
            assert!(error.starts_with("GitHub nimmt gerade keine Anfragen an."), "{code}: {error}");
        }
        // the reason helps where the internet works, such as with a wrong certificate
        let error = no_answer(&PROGRAM, &ureq::Error::Tls("unknown issuer"));
        assert!(error.starts_with("Keine Verbindung zu GitHub.") && error.contains("unknown issuer"), "{error}");
    }

    #[test]
    fn only_with_the_right_sum() {
        let want = "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert!(checksum_matches(b"abc", want));
        assert!(["", "sha256:", &want[7..]].iter().all(|digest| !checksum_matches(b"abc", digest)));
        assert!(!checksum_matches(b"abd", want));
    }

    #[test]
    fn swapping_and_going_back() {
        let folder = tempfile::tempdir().unwrap();
        let exe = folder.path().join("my-tool");
        std::fs::write(&exe, "old").unwrap();
        assert!(restore(&exe).is_err() && exe.exists());
        for new_there in [true, false] {
            replace(&exe, NEW).unwrap();
            assert_eq!(std::fs::read(&exe).unwrap(), NEW);
            if !new_there {
                std::fs::remove_file(&exe).unwrap();
            }
            restore(&exe).unwrap();
            assert_eq!(std::fs::read(&exe).unwrap(), b"old");
        }
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
    }

    #[test]
    fn a_link_left_in_the_way_is_not_written_to() {
        let folder = tempfile::tempdir().unwrap();
        let (exe, other) = (folder.path().join("my-tool"), folder.path().join("other"));
        std::fs::write(&exe, "old").unwrap();
        std::fs::write(&other, "keep").unwrap();
        std::fs::hard_link(&other, with_ending(&exe, ".neu")).unwrap();
        replace(&exe, NEW).unwrap();
        assert_eq!((std::fs::read(&other).unwrap(), std::fs::read(&exe).unwrap()), (b"keep".to_vec(), NEW.to_vec()));
    }

    #[test]
    fn only_one_window_installs_at_a_time() {
        let folder = tempfile::tempdir().unwrap();
        let exe = folder.path().join("my-tool");
        std::fs::write(&exe, "old").unwrap();
        let first = alone(&exe).unwrap();
        // the program beside it swaps the same files
        let error = alone(&folder.path().join("my-tool-cli")).unwrap_err();
        let text = not_replaced(&PROGRAM, &exe, &error);
        assert!(text.contains("Bitte alle seine Fenster schließen"), "{text}");
        drop(first);
        // on Linux a process another test starts at this moment has the lock too, until its own program runs
        again(|| alone(&exe).map(drop)).unwrap();
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
    }

    #[cfg(windows)]
    #[test]
    fn a_link_named_like_the_lock_does_not_cost_its_file() {
        let folder = tempfile::tempdir().unwrap();
        let (exe, other) = (folder.path().join("my-tool.exe"), folder.path().join("other"));
        std::fs::write(&other, "keep").unwrap();
        let link = exe.with_file_name(LOCK);
        const NOT_ALLOWED: i32 = 1314;
        match std::os::windows::fs::symlink_file(&other, &link) {
            // only administrators may, such as the runners on GitHub; a hard link would not show the mistake
            Err(error) if error.raw_os_error() == Some(NOT_ALLOWED) => return eprintln!("skipped: {error}"),
            made => made.unwrap(),
        }
        drop(alone(&exe).unwrap());
        assert!(std::fs::symlink_metadata(&link).is_err());
        assert_eq!(std::fs::read(&other).unwrap(), b"keep");
    }

    #[cfg(windows)]
    #[test]
    fn a_swap_waits_for_the_virus_scanner() {
        let folder = tempfile::tempdir().unwrap();
        let exe = folder.path().join("my-tool.exe");
        std::fs::write(&exe, "old").unwrap();
        scanner::hold(&exe, 0);
        replace(&exe, NEW).unwrap();
        assert!(scanner::holds_nothing());
        assert_eq!(std::fs::read(&exe).unwrap(), NEW);
        scanner::hold(&exe, 0);
        restore(&exe).unwrap();
        assert!(scanner::holds_nothing());
        assert_eq!(std::fs::read(&exe).unwrap(), b"old");
    }

    /// A swap while the scanner holds "….neu" and "….alt" for so many pauses after the first.
    #[cfg(windows)]
    fn replace_while_held(exe: &Path, pauses: [u32; 2]) -> io::Result<()> {
        std::fs::write(exe, "old").unwrap();
        scanner::SWAP.set(Some(pauses));
        let swapped = replace(exe, NEW);
        assert_eq!(scanner::SWAP.take(), None, "nothing was held");
        swapped
    }

    #[cfg(windows)]
    #[test]
    fn a_swap_goes_on_when_both_files_were_held() {
        let folder = tempfile::tempdir().unwrap();
        let exe = folder.path().join("my-tool.exe");
        let swapped = replace_while_held(&exe, [0, 0]);
        assert_eq!(std::fs::read(&exe).unwrap(), NEW);
        swapped.unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn the_program_before_comes_back_after_the_last_try() {
        let folder = tempfile::tempdir().unwrap();
        let exe = folder.path().join("my-tool.exe");
        // longer than all tries to swap
        let swapped = replace_while_held(&exe, [20, 20]);
        assert_eq!(std::fs::read(&exe).unwrap(), b"old");
        assert!(swapped.is_err());
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
    }

    #[cfg(windows)]
    #[test]
    fn without_a_program_nothing_is_thrown_away() {
        let folder = tempfile::tempdir().unwrap();
        let exe = folder.path().join("my-tool.exe");
        // the new one could be deleted at the end
        let swapped = replace_while_held(&exe, [20, u32::MAX]);
        assert!(!exe.exists());
        for error in [swapped.unwrap_err(), replace(&exe, NEW).unwrap_err()] {
            assert!([".neu", ".alt"].iter().all(|ending| with_ending(&exe, ending).exists()));
            // nobody is told to close the only window left
            let text = not_replaced(&PROGRAM, &exe, &error);
            assert!(text.contains("Bitte das Programm neu herunterladen.") && !text.contains("schließen"), "{text}");
        }
        scanner::let_go();
        clean_up_beside(&Program { terminal: true, ..PROGRAM }, &exe);
        replace(&exe, NEW).unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), NEW);
    }

    #[cfg(windows)]
    #[test]
    fn a_lost_companion_is_named_and_comes_back() {
        let folder = tempfile::tempdir().unwrap();
        let (exe, other) = (folder.path().join("my-tool.exe"), folder.path().join("my-tool-cli.exe"));
        for path in [&exe, &other] {
            std::fs::write(path, "old").unwrap();
        }
        let files = || {
            let beside = companions_beside(&PROGRAM, &exe).into_iter().map(|companion| companion.0);
            beside.chain([exe.clone()]).map(|path| (path, NEW.to_vec())).collect::<Vec<_>>()
        };
        scanner::SWAP.set(Some([20, u32::MAX]));
        let error = replace_all(&files()).unwrap_err();
        assert!(exe.exists() && !other.exists());
        for text in [not_replaced(&PROGRAM, &exe, &error), bring_companions_back(&PROGRAM, &exe).unwrap_err()] {
            assert!(text.contains("Bitte das Programm neu herunterladen."), "{text}");
            assert!(text.ends_with(&other.display().to_string()), "{text}");
        }
        scanner::let_go();
        let clean_up = || clean_up_beside(&Program { terminal: true, ..PROGRAM }, &exe);
        clean_up();
        // also when the version chosen has no such file
        bring_companions_back(&PROGRAM, &exe).unwrap();
        assert_eq!(std::fs::read(&other).unwrap(), b"old");
        replace_all(&files()).unwrap();
        assert_eq!([&exe, &other].map(|path| std::fs::read(path).unwrap()), [NEW, NEW]);
        clean_up();
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 2);
    }

    #[cfg(windows)]
    #[test]
    fn an_old_window_that_still_runs_is_named() {
        let folder = tempfile::tempdir().unwrap();
        let exe = folder.path().join("my-tool.exe");
        std::fs::copy(Path::new(&std::env::var_os("WINDIR").unwrap()).join("System32/ping.exe"), &exe).unwrap();
        let mut window = Command::new(&exe).args(["-t", "127.0.0.1"]).stdout(Stdio::null()).spawn().unwrap();
        let updates = [replace(&exe, NEW), replace(&exe, b"MZ newer")];
        window.kill().unwrap();
        window.wait().unwrap();
        assert!(updates[0].is_ok());
        assert_eq!(updates[1].as_ref().unwrap_err().kind(), IN_THE_WAY);
        assert_eq!(std::fs::read(&exe).unwrap(), NEW);
        assert!(!with_ending(&exe, ".neu").exists());
    }

    #[cfg(unix)]
    #[test]
    fn an_old_file_that_cannot_go_is_no_window_in_the_way() {
        let folder = tempfile::tempdir().unwrap();
        let exe = folder.path().join("my-tool");
        std::fs::write(&exe, "old").unwrap();
        std::fs::create_dir(with_ending(&exe, ".alt")).unwrap();
        assert_ne!(replace(&exe, NEW).unwrap_err().kind(), IN_THE_WAY);
        assert_eq!(std::fs::read(&exe).unwrap(), b"old");
    }

    #[test]
    fn a_program_another_window_has_replaced_is_named() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(replace(&folder.path().join("my-tool (deleted)"), NEW).unwrap_err().kind(), IN_THE_WAY);
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
    }

    #[test]
    fn all_programs_or_none() {
        let folder = tempfile::tempdir().unwrap();
        let exe = folder.path().join("my-tool");
        assert!(companions_beside(&PROGRAM, &exe).is_empty());
        let other = folder.path().join(if cfg!(windows) { "my-tool-cli.exe" } else { "my-tool-cli" });
        for path in [&exe, &other] {
            std::fs::write(path, "old").unwrap();
        }
        let now = || [&exe, &other].map(|path| std::fs::read(path).unwrap());
        assert_eq!(companions_beside(&PROGRAM, &exe)[0].0, other);
        let both = [(other.clone(), NEW.to_vec()), (exe.clone(), NEW.to_vec())];
        replace_all(&both).unwrap();
        assert_eq!(now(), [NEW, NEW]);
        // the new one is no program: both are the old ones again
        let paths = both.map(|file| file.0);
        let error = start_or_restore(&PROGRAM, &exe, &paths, 1, Duration::ZERO).unwrap_err();
        assert!(error.starts_with("Die bisherige Version bleibt installiert."), "{error}");
        assert_eq!(now(), [b"old", b"old"]);
        // the second one cannot be replaced
        let gone = folder.path().join("gone/my-tool");
        assert!(replace_all(&[(other.clone(), NEW.to_vec()), (gone, NEW.to_vec())]).is_err());
        assert_eq!(now(), [b"old", b"old"]);
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 2);
    }

    #[test]
    fn nothing_is_left_of_an_update_in_a_terminal() {
        let folder = tempfile::tempdir().unwrap();
        let exe = folder.path().join("my-tool");
        std::fs::write(&exe, "old").unwrap();
        replace(&exe, NEW).unwrap();
        clean_up_beside(&Program { terminal: true, ..PROGRAM }, &exe);
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
    }

    #[test]
    fn a_failed_start_is_told() {
        assert!(start(Path::new("no-such-my-tool"), &[], 2, Duration::ZERO).is_err());
        // starts, but ends at once with an error
        let bad = if cfg!(windows) { "where.exe" } else { "false" };
        assert!(start(Path::new(bad), &[], 1, Duration::from_secs(10)).is_err());
        // after a package there is nothing to bring back
        let error = start_or_restore(&PROGRAM, Path::new("no-such-my-tool"), &[], 1, Duration::ZERO).unwrap_err();
        assert!(error.starts_with("Bitte das Programm neu herunterladen."), "{error}");
        // the message names the file that could not come back
        let lost = [PathBuf::from("no-such-my-tool-cli")];
        let error = start_or_restore(&PROGRAM, Path::new("no-such-my-tool"), &lost, 1, Duration::ZERO).unwrap_err();
        assert!(error.contains("no-such-my-tool-cli: "), "{error}");
    }

    #[cfg(windows)]
    #[test]
    fn a_start_waits_for_the_virus_scanner() {
        use std::os::windows::fs::OpenOptionsExt;
        let folder = tempfile::tempdir().unwrap();
        let exe = folder.path().join("held.exe");
        std::fs::copy(Path::new(&std::env::var_os("WINDIR").unwrap()).join("System32/hostname.exe"), &exe).unwrap();
        let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(&exe).unwrap();
        assert!(start(&exe, &[], 1, Duration::ZERO).is_err());
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            drop(held);
        });
        assert_eq!(start(&exe, &[], 50, Duration::from_millis(100)), Ok(()));
    }

    #[test]
    fn only_a_program_is_taken_from_a_file() {
        for data in [b"<html>".as_slice(), b""] {
            assert_eq!(program_in(data, "bin/my-tool").unwrap_err().kind(), io::ErrorKind::InvalidData);
        }
        if cfg!(windows) {
            assert_eq!(program_in(NEW, "bin/my-tool").unwrap(), NEW);
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_archive_and_the_rights() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        std::fs::create_dir(folder.path().join("bin")).unwrap();
        let exe = folder.path().join("bin/my-tool");
        std::fs::write(&exe, NEW).unwrap();
        let archive = Command::new("tar").arg("-czC").arg(folder.path()).arg("bin").output().unwrap().stdout;
        assert_eq!(program_in(&archive, "bin/my-tool").unwrap(), NEW);
        assert_eq!(program_in(&archive, "bin/my-tool-cli").unwrap_err().kind(), io::ErrorKind::InvalidData);
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o700)).unwrap();
        replace(&exe, b"newer").unwrap();
        assert_eq!(std::fs::metadata(&exe).unwrap().permissions().mode() & 0o777, 0o700);
    }
}
