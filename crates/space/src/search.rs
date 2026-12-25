//! Finds files by name and puts entries in order.

use crate::tree::{DIR, GONE, Tree};
use rayon::prelude::*;
use std::cmp::Ordering;

/// Words that must all be in the name, or a pattern with `*` and `?` for the whole name. Large and small letters are the
/// same.
#[derive(Clone, Debug, Default)]
pub struct Query {
    words: Vec<Word>,
}

#[derive(Clone, Debug)]
struct Word {
    /// In small letters.
    text: String,
    pattern: bool,
}

impl Query {
    pub fn new(q: &str) -> Query {
        let word = |w: &str| Word { text: w.into(), pattern: w.contains(['*', '?']) };
        Query { words: q.to_lowercase().split_whitespace().map(word).collect() }
    }

    /// Whether anything is asked for at all.
    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    pub fn fits(&self, name: &[u8]) -> bool {
        self.words.iter().all(|w| {
            let word = w.text.as_bytes();
            // only a letter beyond ASCII needs the name rewritten, and then the name must have one as well, or a `?`
            if word.is_ascii() || name.is_ascii() {
                return if w.pattern { like(name, word) } else { holds(name, word) };
            }
            let low = String::from_utf8_lossy(name).to_lowercase();
            if w.pattern { like(low.as_bytes(), word) } else { low.contains(&w.text) }
        })
    }
}

/// Whether `word`, in small letters, is in `name`.
fn holds(name: &[u8], word: &[u8]) -> bool {
    let Some((&first, rest)) = word.split_first() else { return true };
    let Some(last) = name.len().checked_sub(word.len()) else { return false };
    let is = |at: usize| name[at + 1..][..rest.len()].eq_ignore_ascii_case(rest);
    memchr::memchr2_iter(first, first.to_ascii_uppercase(), &name[..=last]).any(is)
}

/// Whether all of `name` is like `pattern`, in small letters.
fn like(name: &[u8], pattern: &[u8]) -> bool {
    let (mut n, mut p, mut star) = (0, 0, None);
    while n < name.len() {
        match pattern.get(p) {
            Some(b'*') => {
                star = Some((p, n));
                p += 1;
            }
            // a letter may have several bytes
            Some(b'?') => {
                n += 1 + name[n + 1..].iter().take_while(|&&b| b & 0xC0 == 0x80).count();
                p += 1;
            }
            Some(&c) if c == name[n].to_ascii_lowercase() => (n, p) = (n + 1, p + 1),
            _ => match &mut star {
                // the star takes one more
                Some((at, from)) => {
                    *from += 1;
                    (p, n) = (*at + 1, *from);
                }
                None => return false,
            },
        }
    }
    pattern[p..].iter().all(|&c| c == b'*')
}

/// What a list is ordered by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum By {
    Name,
    Size,
    #[default]
    Alloc,
    Files,
    Dirs,
    Time,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Order {
    pub by: By,
    pub up: bool,
}

impl Order {
    pub fn compare(self, tree: &Tree, a: u32, b: u32) -> Ordering {
        let (x, y) = (tree.node(a), tree.node(b));
        let o = match self.by {
            By::Name => low(tree.name_bytes(a)).cmp(low(tree.name_bytes(b))),
            By::Size => x.size.cmp(&y.size),
            By::Alloc => x.alloc.cmp(&y.alloc),
            By::Files => (x.files, x.dirs).cmp(&(y.files, y.dirs)),
            By::Dirs => x.dirs.cmp(&y.dirs),
            By::Time => x.mtime.cmp(&y.mtime),
        };
        let o = if self.up { o } else { o.reverse() };
        // otherwise rows would change places when the list is made again
        o.then_with(|| y.size.cmp(&x.size)).then(a.cmp(&b))
    }

    pub fn sort(self, tree: &Tree, ids: &mut [u32]) {
        ids.par_sort_unstable_by(|&a, &b| self.compare(tree, a, b));
    }

    /// Something that is the smaller the earlier an entry stands in the list, as far as one number can say it.
    fn key(self, tree: &Tree, id: u32) -> u64 {
        let n = tree.node(id);
        let up = match self.by {
            By::Name => {
                let mut start = [0; 8];
                start.iter_mut().zip(low(tree.name_bytes(id))).for_each(|(to, from)| *to = from);
                u64::from_be_bytes(start)
            }
            By::Size => n.size,
            By::Alloc => n.alloc,
            By::Files => u64::from(n.files) << 32 | u64::from(n.dirs),
            By::Dirs => n.dirs.into(),
            By::Time => n.mtime.into(),
        };
        if self.up { up } else { !up }
    }
}

fn low(name: &[u8]) -> impl Iterator<Item = u8> + '_ {
    name.iter().map(|b| b.to_ascii_lowercase())
}

/// What a search found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hits {
    /// The first ones in the order asked for.
    pub ids: Vec<u32>,
    /// How many there are in all, and what they take up.
    pub found: usize,
    pub alloc: u64,
}

/// The first `most` files whose names fit and, with `only`, that have this ending (place in `Tree::exts`).
pub fn files(tree: &Tree, query: &Query, only: Option<u32>, order: Order, most: usize) -> Hits {
    let fits = |i: u32| {
        let n = tree.node(i);
        n.flags & (DIR | GONE) == 0 && only.is_none_or(|e| n.ext == e) && query.fits(tree.name_bytes(i))
    };
    // Of millions of hits nearly all come too late to be shown. A few of them tell how far the list will reach, and what
    // lies far behind that is only counted.
    let step = (tree.len() / 50_000).max(1);
    let mut some: Vec<u64> = (0..tree.len() / step)
        .into_par_iter()
        .map(|i| (i * step) as u32)
        .filter(|&i| fits(i))
        .map(|i| order.key(tree, i))
        .collect();
    let enough = most / step + most / step / 4 + 100;
    let last = if some.len() > enough { *some.select_nth_unstable(enough).1 } else { u64::MAX };
    let mut hits = up_to(tree, last, order, &fits);
    if hits.0.len() < most.min(hits.1) {
        hits = up_to(tree, u64::MAX, order, &fits);
    }
    let (mut list, found, alloc) = hits;
    let full = |a: &(u64, u32), b: &(u64, u32)| a.0.cmp(&b.0).then_with(|| order.compare(tree, a.1, b.1));
    list.par_sort_unstable_by(full);
    list.truncate(most);
    Hits { ids: list.into_iter().map(|h| h.1).collect(), found, alloc }
}

/// The hits whose key is not above `last`, and of all of them how many there are and what they take up.
fn up_to(tree: &Tree, last: u64, order: Order, fits: &(impl Fn(u32) -> bool + Sync)) -> (Vec<(u64, u32)>, usize, u64) {
    const STEP: usize = 1 << 14;
    let piece = |at: usize| {
        let (mut list, mut found, mut alloc) = (Vec::new(), 0, 0u64);
        for i in (at * STEP..((at + 1) * STEP).min(tree.len())).map(|i| i as u32).filter(|&i| fits(i)) {
            (found, alloc) = (found + 1, alloc.saturating_add(tree.node(i).alloc));
            let key = order.key(tree, i);
            if key <= last {
                list.push((key, i));
            }
        }
        (list, found, alloc)
    };
    let pieces: Vec<_> = (0..tree.len().div_ceil(STEP)).into_par_iter().map(piece).collect();
    let mut all = (Vec::with_capacity(pieces.iter().map(|p| p.0.len()).sum()), 0, 0u64);
    for (list, found, alloc) in pieces {
        all.0.extend(list);
        (all.1, all.2) = (all.1 + found, all.2.saturating_add(alloc));
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::tests::sample;
    use crate::tree::{Builder, Kind};

    #[test]
    fn names() {
        let fits = |q: &str, n: &str| Query::new(q).fits(n.as_bytes());
        for (q, n) in [
            ("", "a"),
            ("urlaub 2026", "Bilder 2026 Urlaub.zip"),
            ("*.MP4", "film.mp4"),
            ("ü", "MÜLL"),
            ("LL", "Müll"),
            ("a?c*", "abcdef"),
            ("a?c", "aüc"),
            ("?ü?", "xÜy"),
            ("*a*b", "xaab"),
            ("*", ""),
            ("*.jpg urlaub", "Urlaub.JPG"),
        ] {
            assert!(fits(q, n), "{q} {n}");
        }
        for (q, n) in [
            ("urlaub 2025", "Urlaub 2026"),
            ("*.mp4", "film.mp4.txt"),
            ("a?c", "ac"),
            ("a??c", "aüc"),
            ("zu lang", "z"),
            ("ü", "u"),
        ] {
            assert!(!fits(q, n), "{q} {n}");
        }
        assert!(Query::new(" ").is_empty());
        // a half character, as names under Windows can hold
        assert!(Query::new("a?b").fits(b"a\xED\xA0\x80b"));
    }

    #[test]
    fn the_largest_files_first() {
        let t = sample();
        let find = |q: &str, only, most| {
            let hits = files(&t, &Query::new(q), only, Order::default(), most);
            let names: Vec<_> = hits.ids.iter().map(|&i| t.name(i)).collect();
            (names.join(" "), hits.found, hits.alloc)
        };
        assert_eq!(find("", None, 2), ("b.bin x.TXT".into(), 3, 35));
        assert_eq!(find("*.txt", None, 9), ("x.TXT y.txt".into(), 2, 15));
        assert_eq!(find("fehlt", None, 9), (String::new(), 0, 0));
        assert_eq!(find("", Some(t.node(2).ext), 9), ("b.bin".into(), 1, 20));
    }

    /// Whatever the order and however many are asked for: the same as sorting everything.
    #[test]
    fn the_first_ones_of_many() {
        let mut b = Builder::new("X:");
        for i in 0..5000u32 {
            let dice = i.wrapping_mul(2_654_435_761) >> 20;
            b.add(0, &format!("{:x}datei{}", dice % 7, dice % 900), Kind::File(u64::from(dice % 1000)), dice % 50);
        }
        let t = b.build();
        for by in [By::Name, By::Size, By::Alloc, By::Files, By::Dirs, By::Time] {
            for up in [true, false] {
                let order = Order { by, up };
                let mut all: Vec<u32> = t.files().collect();
                order.sort(&t, &mut all);
                for most in [0, 1, 10, 3000, 9000] {
                    let hits = files(&t, &Query::default(), None, order, most);
                    assert_eq!((hits.found, &hits.ids[..]), (5000, &all[..most.min(5000)]), "{order:?} {most}");
                }
            }
        }
    }
}
