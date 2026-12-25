//! Removes 20,000 small files with `files::remove` and with `fs::remove_dir_all`, in turn, in a folder of its own
//! below the temp folder. Prints the median of each. Run: cargo run -p files --release --example remove_bench

use std::fs;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

const FILES: usize = 20_000;
const ROUNDS: usize = 5;

fn build(root: &Path, folders: usize) {
    for folder in 0..folders {
        let dir = root.join(format!("d{folder:05}"));
        fs::create_dir_all(&dir).unwrap();
        for file in 0..FILES / folders {
            fs::write(dir.join(format!("f{file:05}.tmp")), b"0123456789").unwrap();
        }
    }
}

fn median(times: &mut [Duration]) -> Duration {
    times.sort();
    times[times.len() / 2]
}

fn main() {
    let base = std::env::temp_dir().join(format!("files-remove-bench-{}", std::process::id()));
    for folders in [1, 100, 5000] {
        let (mut ours, mut std) = ([Duration::ZERO; ROUNDS], [Duration::ZERO; ROUNDS]);
        for round in 0..ROUNDS {
            build(&base, folders);
            let started = Instant::now();
            let place = files::Place::open_if(&base, &|_| true).unwrap();
            let gone = files::remove(&place, &|_| true, files::Way::ForGood, &AtomicBool::new(false));
            place.remove_empty().unwrap();
            ours[round] = started.elapsed();
            assert_eq!((gone.files as usize, gone.folders as usize), (FILES, folders), "{:?}", gone.skipped);

            build(&base, folders);
            let started = Instant::now();
            fs::remove_dir_all(&base).unwrap();
            std[round] = started.elapsed();
        }
        println!(
            "{FILES} files in {folders} folders: files::remove {:?}, fs::remove_dir_all {:?}",
            median(&mut ours),
            median(&mut std)
        );
    }
}
