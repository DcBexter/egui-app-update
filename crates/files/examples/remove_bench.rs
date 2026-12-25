//! Removes 100,000 small files with `files::remove` and with `fs::remove_dir_all`, alternating, in temp folders only.
//! Prints the median of each. Run: cargo run -p files --release --example remove_bench

use std::fs;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

const FILES: usize = 100_000;
const FOLDERS: usize = 100;
const ROUNDS: usize = 3;

fn build(root: &Path) {
    for f in 0..FOLDERS {
        let dir = root.join(format!("d{f:03}"));
        fs::create_dir_all(&dir).unwrap();
        for i in 0..FILES / FOLDERS {
            fs::write(dir.join(format!("f{i:04}.tmp")), b"0123456789").unwrap();
        }
    }
}

fn median(mut times: Vec<Duration>) -> Duration {
    times.sort();
    times[times.len() / 2]
}

fn main() {
    let base = std::env::temp_dir().join(format!("files-remove-bench-{}", std::process::id()));
    let (mut ours, mut theirs) = (Vec::new(), Vec::new());
    for round in 0..ROUNDS {
        let mine = base.join(format!("mine{round}"));
        build(&mine);
        let place = files::Place::open(&mine).unwrap();
        let started = Instant::now();
        let gone = files::remove(&place, &|_| true, files::Way::ForGood, &AtomicBool::new(false));
        ours.push(started.elapsed());
        assert_eq!(gone.files as usize, FILES, "every file goes");

        let theirs_dir = base.join(format!("std{round}"));
        build(&theirs_dir);
        let started = Instant::now();
        fs::remove_dir_all(&theirs_dir).unwrap();
        theirs.push(started.elapsed());
    }
    let _ = fs::remove_dir_all(&base);
    println!("files::remove      median {:?} over {ROUNDS} rounds", median(ours));
    println!("fs::remove_dir_all median {:?} over {ROUNDS} rounds", median(theirs));
}
