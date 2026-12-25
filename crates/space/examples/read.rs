//! Reads a folder, then searches in it, and prints how long each step took. `--only` stops after reading.
//! Changes nothing.
//! Run: cargo run -p space --release --example read -- <folder>

use space::{map, scan, search, text, tree};
use std::time::Instant;

fn main() {
    let mut args = std::env::args_os().skip(1);
    let Some(folder) = args.next() else {
        eprintln!("usage: read <folder> [--only]");
        std::process::exit(2);
    };
    let since = Instant::now();
    let found = scan::scan(folder.as_ref(), scan::is_admin(), &Default::default());
    let took = since.elapsed().as_millis();
    let t = match found {
        Ok(found) => found.tree,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    let n = t.node(t.root);
    if args.next().is_some() {
        println!("{} files, {} folders", n.files, n.dirs);
        return std::mem::forget(t);
    }
    let count = |flag| (0..t.len() as u32).filter(|&i| t.node(i).is(flag)).count();
    println!("read {took} ms: files={} folders={} size={} alloc={}", n.files, n.dirs, n.size, n.alloc);
    println!(
        "further names={} links={} denied={} in a cloud={}",
        count(tree::LINK),
        count(tree::JUNCTION),
        count(tree::DENIED),
        count(tree::CLOUD)
    );
    let largest = t.kids(t.root).iter().take(4).map(|&k| format!("{} {}", t.name(k), text::bytes(t.node(k).alloc)));
    println!("largest: {}", largest.collect::<Vec<_>>().join(", "));
    for q in ["", "a", "*.dll", "müll", "*a*e*.rs"] {
        let since = Instant::now();
        let hits = search::files(&t, &search::Query::new(q), None, Default::default(), 100_000);
        println!("search '{q}' {:.1} ms, {} found", since.elapsed().as_secs_f64() * 1000.0, hits.found);
    }
    let look = map::Look { colors: vec![[90, 120, 200]; t.exts.len()], head: 16.0, ..Default::default() };
    let since = Instant::now();
    let m = map::draw(&t, t.root, [1600, 500], &look);
    println!("map {:.1} ms, {} tiles", since.elapsed().as_secs_f64() * 1000.0, m.tiles.len());
    std::mem::forget(t);
}
