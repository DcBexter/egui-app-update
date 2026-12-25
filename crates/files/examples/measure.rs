//! Measures one folder and prints the totals and the time. Read only.
//! Run: cargo run -p files --release --example measure -- <folder>

use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

fn main() {
    let Some(folder) = std::env::args_os().nth(1) else {
        eprintln!("usage: measure <folder>");
        std::process::exit(2);
    };
    let started = Instant::now();
    let sum = files::measure(Path::new(&folder), &AtomicBool::new(false));
    println!(
        "files={} folders={} bytes={} denied={} ms={}",
        sum.files,
        sum.folders,
        sum.bytes,
        sum.denied,
        started.elapsed().as_millis()
    );
}
