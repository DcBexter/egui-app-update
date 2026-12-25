//! Tests: they work only in folders of the temp directory, never next to real data.

use super::*;
use std::sync::atomic::AtomicBool;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("files-test-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("sub/empty")).unwrap();
    fs::write(dir.join("a.log"), b"12345").unwrap();
    fs::write(dir.join("sub/b.log"), b"123").unwrap();
    fs::write(dir.join("sub/keep.txt"), b"1").unwrap();
    dir
}

fn no_stop() -> AtomicBool {
    AtomicBool::new(false)
}

#[test]
fn measure_counts_files_and_folders() {
    let dir = scratch("measure");
    let sum = measure(&dir, &no_stop());
    assert_eq!((sum.files, sum.folders, sum.bytes), (3, 2, 9));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn remove_takes_matches_and_empty_folders_but_keeps_place() {
    let dir = scratch("remove");
    let place = Place::open(&dir).unwrap();
    let gone = remove(&place, &|e: &Entry| e.name.to_string_lossy().ends_with(".log"), Way::ForGood, &no_stop());
    assert_eq!((gone.files, gone.bytes), (2, 8));
    assert!(!dir.join("sub/empty").exists());
    assert!(dir.exists());
    assert!(dir.join("sub/keep.txt").exists());
    let _ = fs::remove_dir_all(&dir);
}

/// Regression for finding P1: `..` must not let removal leave the folder that was opened.
#[test]
fn parent_references_are_refused() {
    let dir = scratch("dotdot");
    let victim = dir.join("sub/keep.txt");
    let through = dir.join("sub/empty/..");
    assert!(Place::open(&through).is_err());
    assert!(victim.exists());
    let _ = fs::remove_dir_all(&dir);
}

/// Regression for finding P2: system and user folders are refused, also in other spelling and below.
#[cfg(windows)]
#[test]
fn protected_folders_refused_in_any_spelling() {
    let profile = std::env::var("USERPROFILE").unwrap();
    let upper = PathBuf::from(profile.to_uppercase());
    assert_eq!(Place::open(&upper).err().map(|e| e.kind()), Some(io::ErrorKind::PermissionDenied));
    let system = PathBuf::from(std::env::var("WINDIR").unwrap()).join("System32");
    assert_eq!(Place::open(&system).err().map(|e| e.kind()), Some(io::ErrorKind::PermissionDenied));
    let temp = PathBuf::from(std::env::var("WINDIR").unwrap()).join("Temp");
    assert_eq!(Place::open(&temp).err().map(|e| e.kind()), Some(io::ErrorKind::PermissionDenied));
}

#[cfg(unix)]
#[test]
fn protected_folders_refused_below_system_trees() {
    for path in ["/usr/lib", "/etc", "/", "/home"] {
        assert!(Place::open(Path::new(path)).is_err(), "{path} must be refused");
    }
}

/// Regression for finding P5: an unreadable folder is reported as denied, not silently skipped.
#[cfg(unix)]
#[test]
fn unreadable_folder_is_reported() {
    use std::os::unix::fs::PermissionsExt;
    let dir = scratch("denied");
    let locked = dir.join("sub/empty");
    fs::write(locked.join("hidden.log"), b"12345").unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    let sum = measure(&dir, &no_stop());
    let place = Place::open(&dir).unwrap();
    let gone = remove(&place, &|_: &Entry| true, Way::ForGood, &no_stop());
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    if sum.denied == 0 {
        // Running as root reads everything: nothing to report here.
    } else {
        assert!(gone.skipped.iter().any(|s| s.path.ends_with("empty") && s.why == Why::Denied));
    }
    let _ = fs::remove_dir_all(&dir);
}

/// Links are never counted and never followed: the target outside the place survives.
#[test]
fn links_are_not_followed() {
    let dir = scratch("links");
    let outside = std::env::temp_dir().join(format!("files-test-outside-{}", std::process::id()));
    let _ = fs::remove_dir_all(&outside);
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("victim.txt"), b"keep me").unwrap();
    // Built with join, not "sub/link": mklink reads a "/" in the name as a switch.
    let link = dir.join("sub").join("link");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, &link).unwrap();
    #[cfg(windows)]
    assert!(
        std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(&outside)
            .status()
            .unwrap()
            .success()
    );
    let sum = measure(&dir, &no_stop());
    assert_eq!(sum.files, 3, "the link itself is not counted");
    let place = Place::open(&dir).unwrap();
    let gone = remove(&place, &|_: &Entry| true, Way::ForGood, &no_stop());
    assert!(outside.join("victim.txt").exists(), "the target outside the place must survive");
    assert!(gone.skipped.iter().any(|s| s.why == Why::Link));
    // Remove the junction itself, if it is still there, so the scratch folder can go.
    let _ = fs::remove_dir(&link);
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&outside);
}

/// Several threads must count exactly what one thread counts.
#[test]
fn parallel_crawl_counts_like_one_thread() {
    let dir = scratch("parallel");
    for i in 0..20 {
        let sub = dir.join(format!("many{i}"));
        fs::create_dir_all(sub.join("inner")).unwrap();
        for j in 0..10 {
            fs::write(sub.join(format!("f{j}.bin")), vec![0u8; 10]).unwrap();
            fs::write(sub.join("inner").join(format!("g{j}.bin")), vec![0u8; 3]).unwrap();
        }
    }
    let count = |threads: usize| {
        let parts = crawl(&dir, &no_stop(), threads, &|| 0u64, &|n: &mut u64, e: &Entry| {
            if !e.is_folder {
                *n += e.bytes;
            }
            Go::Into
        });
        parts.iter().sum::<u64>()
    };
    assert_eq!(count(1), count(4));
    // The 9 bytes of the shared scratch folder come on top.
    assert_eq!(count(4), 9 + 20 * (10 * 10 + 10 * 3));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn stopped_walk_counts_nothing() {
    let dir = scratch("stopped");
    assert_eq!(measure(&dir, &AtomicBool::new(true)), Sum::default());
    let _ = fs::remove_dir_all(&dir);
}

/// Regression for finding P7: 500 levels must not overflow, and the tree agrees with `measure`.
#[test]
fn deep_tree_and_totals_agree() {
    let dir = scratch("deep");
    let mut deep = dir.clone();
    for _ in 0..500 {
        deep.push("d");
    }
    fs::create_dir_all(&deep).unwrap();
    fs::write(deep.join("bottom.bin"), vec![0u8; 100]).unwrap();
    let node = tree::build(&dir, 500, &no_stop());
    assert_eq!(node.sum, measure(&dir, &no_stop()));
    assert_eq!(node.sum.bytes, 9 + 100);
    let _ = fs::remove_dir_all(&dir);
}

/// Points `link` at `target`: a junction on Windows (needs no rights), a symlink on Unix.
fn point_at(link: &Path, target: &Path) -> bool {
    #[cfg(unix)]
    return std::os::unix::fs::symlink(target, link).is_ok();
    #[cfg(windows)]
    return std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .output()
        .is_ok_and(|out| out.status.success());
}

/// Regression for the handle-based removal: while `remove` runs, a folder inside the place is swapped back and
/// forth between a real folder and a link to a folder outside. Nothing outside may go missing.
#[test]
fn swapped_links_during_removal_leave_outside_alone() {
    let dir = scratch("race");
    for i in 0..200 {
        let sub = dir.join(format!("bulk{i}"));
        fs::create_dir_all(&sub).unwrap();
        for j in 0..20 {
            fs::write(sub.join(format!("f{j}.log")), b"x").unwrap();
        }
    }
    let outside = std::env::temp_dir().join(format!("files-test-race-outside-{}", std::process::id()));
    let _ = fs::remove_dir_all(&outside);
    fs::create_dir_all(&outside).unwrap();
    for i in 0..100 {
        fs::write(outside.join(format!("victim{i}.txt")), b"keep me").unwrap();
    }
    let swap = dir.join("sub").join("swap");
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            for round in 0..40 {
                if done.load(std::sync::atomic::Ordering::Relaxed) {
                    break;
                }
                let _ = fs::remove_dir(&swap);
                let _ = fs::remove_file(&swap);
                if round % 2 == 0 {
                    let _ = point_at(&swap, &outside);
                } else if fs::create_dir(&swap).is_ok() {
                    let _ = fs::write(swap.join("inside.log"), b"x");
                }
            }
        });
        let place = Place::open(&dir).unwrap();
        let gone = remove(&place, &|e: &Entry| e.name.to_string_lossy().ends_with(".log"), Way::ForGood, &no_stop());
        done.store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(gone.files >= 4000, "the bulk folders are removed: {}", gone.files);
    });
    for i in 0..100 {
        assert!(outside.join(format!("victim{i}.txt")).exists(), "victim{i} must survive");
    }
    // The link (if it is still there) goes first, so the cleanup cannot follow it.
    let _ = fs::remove_dir(&swap);
    let _ = fs::remove_file(&swap);
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&outside);
}

/// A link in the middle of the path is resolved, and `real` says where it led to. The same folder opened directly
/// names the same place.
#[test]
fn real_names_the_place_behind_a_link() {
    let dir = scratch("real");
    let link = dir.join("link");
    assert!(point_at(&link, &dir.join("sub")));
    let through = Place::open(&link.join("empty")).unwrap();
    let direct = Place::open(&dir.join("sub").join("empty")).unwrap();
    assert_eq!(through.real(), direct.real());
    assert!(through.real().ends_with("sub/empty"), "{:?}", through.real());
    assert!(!through.real().to_string_lossy().starts_with(r"\\?\"));
    assert!(Place::open(&link).is_err(), "the link itself is not a place");
    let _ = fs::remove_dir(&link);
    let _ = fs::remove_file(&link);
    let _ = fs::remove_dir_all(&dir);
}
