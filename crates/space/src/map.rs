//! The map of tiles: every file is a tile as large as its share, shaded like a cushion so that folders stand out.
//! Drawn by the processor into one picture; a second array of the same size knows the file under each point.

use crate::tree::{NONE, Tree};
use rayon::prelude::*;
use std::ops::Range;

/// Red, green, blue.
pub type Rgb = [u8; 3];

// Shape and light of the cushions.
const HEIGHT: f32 = 0.18;
const FALLOFF: f32 = 0.91;
const AMBIENT: f32 = 0.13;
const BRIGHTNESS: f32 = 0.88;
const PALETTE_BRIGHTNESS: f32 = 0.6;
const LIGHT: [f32; 3] = [-1.0, -1.0, 10.0];

/// Free space on the drive, as an entry of its own.
pub const FREE: u32 = NONE - 1;

/// Pixels: left, top, right, bottom.
pub type Tile = [i32; 4];

#[derive(Default)]
pub struct Map {
    /// Width and height in pixels.
    pub size: [usize; 2],
    /// Red, green, blue and 255, line by line.
    pub pixels: Vec<[u8; 4]>,
    under: Vec<u32>,
    /// All tiles, those of folders before those of what is in them.
    pub tiles: Vec<(u32, Tile)>,
    /// Folders with a line of their own for the name.
    pub heads: Vec<(u32, Tile)>,
}

#[derive(Clone, Debug, Default)]
pub struct Look {
    /// The colour of each file type, as in `Tree::exts`.
    pub colors: Vec<Rgb>,
    /// Only this type in full colour.
    pub only: Option<u32>,
    /// Height of the line with the name of a folder; 0 for none.
    pub head: f32,
    pub back: Rgb,
    pub frame: Rgb,
    /// Bytes still free on the drive, to be drawn beside the rest.
    pub free: u64,
}

struct Leaf {
    id: u32,
    tile: Tile,
    /// The surface: x, x², y, y².
    s: [f32; 4],
}

fn ridge(lo: f64, hi: f64, h: f32, s: &mut [f32]) {
    if hi - lo >= 1.0 {
        let k = 4.0 * h / (hi - lo) as f32;
        s[0] += k * (hi + lo) as f32;
        s[1] -= k;
    }
}

/// Divides `r` (left, top, right, bottom) among `sizes`, the largest first, into tiles as square as possible.
fn squarify(sizes: &[u64], mut r: [f64; 4], mut put: impl FnMut(usize, [f64; 4])) {
    let mut left: f64 = sizes.iter().map(|&s| s as f64).sum();
    let mut i = 0;
    while i < sizes.len() && left > 0.0 {
        let (w, h) = (r[2] - r[0], r[3] - r[1]);
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let (short, area) = (w.min(h), w * h / left);
        let (count, sum) = row(&sizes[i..], short, area);
        let end = i + count;
        let thick = if end == sizes.len() { w.max(h) } else { sum * area / short };
        // the row stands at the left of a wide area and at the top of a high one
        let (along, across) = if w >= h { (1, 0) } else { (0, 1) };
        let mut tile = r;
        tile[across + 2] = r[across] + thick;
        for (k, &s) in sizes.iter().enumerate().take(end - 1).skip(i) {
            tile[along + 2] = tile[along] + s as f64 / sum * short;
            put(k, tile);
            tile[along] = tile[along + 2];
        }
        // the last one ends exactly at the border
        tile[along + 2] = r[along + 2];
        put(end - 1, tile);
        r[across] += thick;
        left -= sum;
        i = end;
    }
}

/// How many of `sizes` make up the next row, and their sum: tiles are added as long as the worst of them gets better.
fn row(sizes: &[u64], short: f64, area: f64) -> (usize, f64) {
    let (mut sum, mut worst) = (0.0, f64::MAX);
    for (i, &s) in sizes.iter().enumerate() {
        let with = sum + s as f64;
        let thick = with * area / short;
        let ratio = |s: u64| {
            let long = s as f64 * area / thick;
            (long / thick).max(thick / long)
        };
        let now = ratio(sizes[0]).max(ratio(s));
        if now > worst {
            return (i, sum);
        }
        (sum, worst) = (with, now);
    }
    (sizes.len(), sum)
}

/// Draws what is in `root`, a folder or a single file, in so many pixels.
pub fn draw(t: &Tree, root: u32, [w, h]: [usize; 2], look: &Look) -> Map {
    let mut m =
        Map { size: [w, h], pixels: vec![solid(look.back); w * h], under: vec![NONE; w * h], ..Default::default() };
    if w == 0 || h == 0 {
        return m;
    }
    let mut all = [0.0, 0.0, w as f64, h as f64];
    let used = t.node(root).alloc;
    if look.free > 0 {
        all[2] = (w as f64 * used as f64 / used.saturating_add(look.free) as f64).round();
        let tile = [all[2] as i32 + 1, 0, w as i32, h as i32];
        if tile[0] < tile[2] {
            m.tiles.push((FREE, tile));
            m.fill(tile, FREE, look.frame);
        }
    }
    let leaves = m.lay_out(t, root, all, look);
    // in bands from top to bottom, each a thread's own
    let lines = h.div_ceil(rayon::current_num_threads() * 4);
    let bands = m.pixels.par_chunks_mut(w * lines).zip(m.under.par_chunks_mut(w * lines)).enumerate();
    bands.for_each(|(i, (pixels, under))| {
        let band = i * lines..i * lines + pixels.len() / w;
        for l in leaves.iter().filter(|l| l.tile[1] < band.end as i32 && l.tile[3] > band.start as i32) {
            l.paint(color_of(t.node(l.id).ext, look), w, &band, pixels, under);
        }
    });
    m
}

fn solid([r, g, b]: Rgb) -> [u8; 4] {
    [r, g, b, 255]
}

fn color_of(ext: u32, look: &Look) -> [f32; 3] {
    let c = look.colors.get(ext as usize).copied().unwrap_or([128; 3]);
    let [r, g, b] = c.map(u32::from);
    let dim = look.only.is_some_and(|o| o != ext);
    normal(if dim { [((r * 3 + g * 6 + b) / 30 + 18) as u8; 3] } else { c })
}

/// All colours equally bright, so that only the light makes a difference.
fn normal(c: Rgb) -> [f32; 3] {
    let v = c.map(f32::from);
    let k = PALETTE_BRIGHTNESS * 255.0 * 3.0 / v.iter().sum::<f32>().max(1.0);
    // dimmed ones stay dim
    v.map(|x| x * k.min(1.0))
}

impl Leaf {
    /// The part of the tile that lies in these lines of the picture, which begin with `pixels` and `under`.
    fn paint(&self, base: [f32; 3], w: usize, band: &Range<usize>, pixels: &mut [[u8; 4]], under: &mut [u32]) {
        let len = LIGHT.iter().map(|v| v * v).sum::<f32>().sqrt();
        let [x0, y0, x1, y1] = self.tile.map(|v| v.max(0) as usize);
        let across = x0.min(w)..x1.min(w);
        for y in y0.max(band.start)..y1.min(band.end) {
            let line = (y - band.start) * w;
            let line = line + across.start..line + across.end;
            under[line.clone()].fill(self.id);
            let ny = -(2.0 * self.s[3] * (y as f32 + 0.5) + self.s[2]);
            for (x, pixel) in across.clone().zip(&mut pixels[line]) {
                let nx = -(2.0 * self.s[1] * (x as f32 + 0.5) + self.s[0]);
                let cos = (nx * LIGHT[0] + ny * LIGHT[1] + LIGHT[2]) / ((nx * nx + ny * ny + 1.0).sqrt() * len);
                let i = (AMBIENT + (1.0 - AMBIENT) * cos.max(0.0)) * BRIGHTNESS / PALETTE_BRIGHTNESS;
                *pixel = solid(base.map(|c| (c * i) as u8));
            }
        }
    }
}

impl Map {
    /// Finds the place of everything that is at least a pixel large, and draws the folders.
    fn lay_out(&mut self, t: &Tree, root: u32, all: [f64; 4], look: &Look) -> Vec<Leaf> {
        let mut leaves = Vec::new();
        let mut stack = vec![(root, all, [0f32; 4], HEIGHT)];
        let mut sizes = Vec::new();
        while let Some((id, r, mut s, height)) = stack.pop() {
            let tile: Tile = r.map(|v| v.round() as i32);
            if tile[2] <= tile[0] || tile[3] <= tile[1] {
                continue;
            }
            if id != root {
                ridge(r[0], r[2], height, &mut s[..2]);
                ridge(r[1], r[3], height, &mut s[2..]);
            }
            self.tiles.push((id, tile));
            if !t.node(id).is_dir() {
                leaves.push(Leaf { id, tile, s });
                continue;
            }
            let mut inner = r;
            let head = look.head as f64;
            if head > 0.0 && id != root && r[3] - r[1] > head * 2.5 && r[2] - r[0] > head * 5.0 {
                self.heads.push((id, [tile[0], tile[1], tile[2], tile[1] + head as i32]));
                self.fill(tile, id, look.frame);
                inner = [r[0] + 2.0, r[1] + head, r[2] - 2.0, r[3] - 2.0];
                self.fill(inner.map(|v| v.round() as i32), id, look.back);
            } else {
                self.fill(tile, id, look.back);
            }
            // sorted by size: from the first empty one on, all are empty
            let kids = t.kids(id);
            let kids = &kids[..kids.partition_point(|&k| t.node(k).alloc > 0)];
            sizes.clear();
            sizes.extend(kids.iter().map(|&k| t.node(k).alloc));
            let height = if id == root { height } else { height * FALLOFF };
            squarify(&sizes, inner, |k, r| stack.push((kids[k], r, s, height)));
        }
        leaves
    }

    fn fill(&mut self, [x0, y0, x1, y1]: Tile, id: u32, c: Rgb) {
        let w = self.size[0];
        for y in y0.max(0) as usize..(y1.max(0) as usize).min(self.size[1]) {
            let row = y * w + (x0.max(0) as usize).min(w)..y * w + (x1.max(0) as usize).min(w);
            if row.start < row.end {
                self.pixels[row.clone()].fill(solid(c));
                self.under[row].fill(id);
            }
        }
    }

    /// The entry at a point, in pixels.
    pub fn at(&self, x: f32, y: f32) -> Option<u32> {
        let (x, y) = (x as usize, y as usize);
        (x < self.size[0] && y < self.size[1]).then(|| self.under[y * self.size[0] + x]).filter(|&i| i != NONE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::tests::sample;

    #[test]
    fn tiles_fill_the_area_by_size() {
        let sizes = [60, 30, 20, 10, 5, 5, 1];
        let mut sum = 0.0;
        squarify(&sizes, [0.0, 0.0, 131.0, 100.0], |i, r| {
            let area = (r[2] - r[0]) * (r[3] - r[1]);
            assert!((area - sizes[i] as f64 * 100.0).abs() < 0.01, "{i}: {area}");
            assert!((r[2] - r[0]) / (r[3] - r[1]) < 8.0);
            sum += area;
        });
        assert!((sum - 13100.0).abs() < 0.01);
    }

    #[test]
    fn every_point_knows_its_file() {
        let t = sample();
        let mut look = Look { colors: vec![[255, 0, 0], [0, 0, 255]], frame: [128; 3], ..Default::default() };
        let m = draw(&t, 0, [350, 100], &look);
        let share = |id| m.under.iter().filter(|&&i| i == id).count();
        // b.bin 20, x.TXT 10, y.txt 5 of 35
        assert_eq!((share(2), share(3), share(5)), (20_000, 10_000, 5_000));
        assert_eq!((m.at(350.0, 0.0), m.at(1.0, 1.0)), (None, Some(2)));
        assert!(m.pixels.iter().all(|p| p[3] == 255 && p[..3] != [0; 3]), "every tile is painted");
        look.free = 35;
        let m = draw(&t, 0, [350, 100], &look);
        assert_eq!(m.at(340.0, 50.0), Some(FREE));
        look.head = 10.0;
        assert!(!draw(&t, 0, [350, 100], &look).heads.is_empty());
        for (root, size) in [(0, [0, 5]), (2, [1, 1]), (0, [3, 700])] {
            assert_eq!(draw(&t, root, size, &look).pixels.len(), size[0] * size[1]);
        }
    }
}
