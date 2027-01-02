//! What the editor does to a photo, as plain numbers. The preview and the saved photo go through the same code,
//! so they look the same.

use crate::decode::{turn, Pixels};
use crate::save::unmultiplied;

/// Everything is relative to the size of the photo, so it fits the small preview and the whole photo.
#[derive(Clone, PartialEq, Debug)]
pub struct Edit {
    /// Like the orientation of EXIF: turned and mirrored.
    pub turned: u16,
    /// Degrees, to the right.
    pub angle: f32,
    /// Left, top, right, bottom of what stays, 0 to 1.
    pub crop: [f32; 4],
    /// -100 to 100
    pub colors: Colors,
    /// Percent of the cropped size.
    pub size: u32,
    /// Painted black in the photo itself, before everything else. So they stay on what they cover, however it is turned.
    pub blocks: Vec<Block>,
}

/// Four corners, as shares of the photo before it is turned.
pub type Block = [[f32; 2]; 4];

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Colors {
    pub brightness: i32,
    pub contrast: i32,
    pub warmth: i32,
    pub saturation: i32,
}

pub const MOST_ANGLE: f32 = 15.0;

impl Default for Edit {
    fn default() -> Self {
        Edit { turned: 1, angle: 0.0, crop: [0.0, 0.0, 1.0, 1.0], colors: Colors::default(), size: 100, blocks: Vec::new() }
    }
}

/// Mirrored from left to right, whatever it was before.
pub fn mirrored(o: u16) -> u16 {
    match o {
        1 => 2,
        2 => 1,
        3 => 4,
        4 => 3,
        5 => 6,
        6 => 5,
        7 => 8,
        _ => 7,
    }
}

impl Edit {
    pub fn turn_right(&mut self) {
        self.turned = crate::meta::turned_right(self.turned);
        let [l, t, r, b] = self.crop;
        self.crop = [1.0 - b, l, 1.0 - t, r];
    }

    pub fn mirror(&mut self) {
        self.turned = mirrored(self.turned);
        self.angle = -self.angle;
        let [l, t, r, b] = self.crop;
        self.crop = [1.0 - r, t, 1.0 - l, b];
    }

    /// Where a point of the turned and straightened photo comes from, both as shares. `w`, `h`: the photo before turning.
    pub fn source_of(&self, x: f32, y: f32, w: u32, h: u32) -> [f32; 2] {
        let (fw, fh) = self.frame(w, h);
        let (fw, fh) = (fw as f32, fh as f32);
        // the same way as in `tilt`
        let (sin, cos) = (-self.angle.to_radians()).sin_cos();
        let size = 1.0 / grow(fw, fh, self.angle);
        let (px, py) = ((x - 0.5) * fw, (y - 0.5) * fh);
        let a = (px * cos - py * sin) * size / fw + 0.5;
        let b = (px * sin + py * cos) * size / fh + 0.5;
        match self.turned {
            2 => [1.0 - a, b],
            3 => [1.0 - a, 1.0 - b],
            4 => [a, 1.0 - b],
            5 => [b, a],
            6 => [b, 1.0 - a],
            7 => [1.0 - b, 1.0 - a],
            8 => [1.0 - b, a],
            _ => [a, b],
        }
    }

    /// The size of the photo after turning by quarters.
    pub fn frame(&self, w: u32, h: u32) -> (u32, u32) {
        if self.turned >= 5 {
            (h, w)
        } else {
            (w, h)
        }
    }

    /// The size of what is saved.
    pub fn result(&self, w: u32, h: u32) -> (u32, u32) {
        let (w, h) = self.frame(w, h);
        let c = self.crop_in(w, h);
        let n = |v: u32| ((v as u64 * self.size as u64 + 50) / 100).max(1) as u32;
        (n(c[2] - c[0]), n(c[3] - c[1]))
    }

    /// The crop in whole pixels, at least one wide and high.
    fn crop_in(&self, w: u32, h: u32) -> [u32; 4] {
        let n = |v: f32, max: u32| ((v as f64 * max as f64).round() as u32).min(max);
        let (l, t) = (n(self.crop[0], w).min(w - 1), n(self.crop[1], h).min(h - 1));
        [l, t, n(self.crop[2], w).max(l + 1), n(self.crop[3], h).max(t + 1)]
    }
}

/// How much a tilted photo has to grow until no corner is empty.
pub fn grow(w: f32, h: f32, angle: f32) -> f32 {
    let a = angle.to_radians().abs();
    a.cos() + a.sin() * (w / h).max(h / w)
}

fn threads() -> usize {
    std::thread::available_parallelism().map_or(4, |n| n.get()).min(8)
}

/// Gives each thread some whole rows. `f` gets the first row's number and the rows.
fn in_rows(data: &mut [u8], row: usize, f: impl Fn(usize, &mut [u8]) + Sync) {
    let rows = data.len() / row.max(1);
    let each = rows.div_ceil(threads()).max(16);
    std::thread::scope(|s| {
        for (i, part) in data.chunks_mut(each * row).enumerate() {
            let f = &f;
            s.spawn(move || f(i * each, part));
        }
    });
}

// ---- colors ----

/// For each of 256 values of blue, green and red, what it becomes.
fn tables(c: &Colors) -> [[f32; 256]; 3] {
    let share = |n: i32| n.clamp(-100, 100) as f32 / 100.0;
    let (bright, contrast, warm) = (share(c.brightness), share(c.contrast), share(c.warmth));
    // a curve, so that black stays black and white stays white
    let gamma = 2f32.powf(-bright);
    let slope = if contrast >= 0.0 { 1.0 + contrast } else { 1.0 + contrast * 0.6 };
    let gain = [1.0 - warm * 0.2, 1.0 + warm * 0.02, 1.0 + warm * 0.15];
    gain.map(|g| {
        std::array::from_fn(|i| {
            let v = (i as f32 / 255.0).powf(gamma);
            let v = if contrast > 0.0 {
                // an S: steeper in the middle, flat at the ends
                let s = |x: f32| 1.0 / (1.0 + (-(x - 0.5) * 6.0 * slope).exp());
                let (low, high) = (s(0.0), s(1.0));
                let curve = (s(v) - low) / (high - low);
                v + (curve - v) * contrast
            } else {
                0.5 + (v - 0.5) * slope
            };
            (v * g).clamp(0.0, 1.0) * 255.0
        })
    })
}

pub fn recolor(p: &mut Pixels, c: &Colors) {
    if *c == Colors::default() || p.data.is_empty() {
        return;
    }
    let t = tables(c);
    let strength = 1.0 + c.saturation.clamp(-100, 100) as f32 / 100.0;
    in_rows(&mut p.data, p.w as usize * 4, |_, rows| {
        for px in rows.as_chunks_mut::<4>().0 {
            let a = px[3];
            if a == 0 {
                continue;
            }
            let c = if a == 255 { *px } else { unmultiplied(*px) };
            let v = [t[0][c[0] as usize], t[1][c[1] as usize], t[2][c[2] as usize]];
            let gray = v[0] * 0.0722 + v[1] * 0.7152 + v[2] * 0.2126;
            let share = a as f32 / 255.0;
            for i in 0..3 {
                px[i] = ((gray + (v[i] - gray) * strength).clamp(0.0, 255.0) * share + 0.5) as u8;
            }
        }
    });
}

// ---- shape ----

fn cut(p: &Pixels, [l, t, r, b]: [u32; 4]) -> Pixels {
    let (w, h) = (r - l, b - t);
    let mut data = Vec::with_capacity(w as usize * h as usize * 4);
    for y in t..b {
        let at = (y as usize * p.w as usize + l as usize) * 4;
        data.extend_from_slice(&p.data[at..at + w as usize * 4]);
    }
    Pixels { w, h, data }
}

/// Weights of the four pixels around a place, for a sharp but smooth picture (Catmull-Rom).
fn weights(t: f32) -> [f32; 4] {
    let (t2, t3) = (t * t, t * t * t);
    [
        0.5 * (-t3 + 2.0 * t2 - t),
        0.5 * (3.0 * t3 - 5.0 * t2 + 2.0),
        0.5 * (-3.0 * t3 + 4.0 * t2 + t),
        0.5 * (t3 - t2),
    ]
}

/// Tilts the photo around its middle, lets it grow, and takes the crop out of it.
fn tilt(p: &Pixels, angle: f32, [l, t, r, b]: [u32; 4]) -> Pixels {
    let (w, h) = (r - l, b - t);
    let (pw, ph) = (p.w as i64, p.h as i64);
    let from = p.data.as_chunks::<4>().0;
    let size = 1.0 / grow(p.w as f32, p.h as f32, angle) as f64;
    let (sin, cos) = (-angle.to_radians() as f64).sin_cos();
    let (mx, my) = (p.w as f64 / 2.0, p.h as f64 / 2.0);
    let mut data = vec![0u8; w as usize * h as usize * 4];
    in_rows(&mut data, w as usize * 4, |first, rows| {
        for (i, px) in rows.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let x = (l as usize + i % w as usize) as f64 + 0.5 - mx;
            let y = (t as usize + first + i / w as usize) as f64 + 0.5 - my;
            let sx = (x * cos - y * sin) * size + mx - 0.5;
            let sy = (x * sin + y * cos) * size + my - 0.5;
            let (fx, fy) = (sx.floor(), sy.floor());
            let (wx, wy) = (weights((sx - fx) as f32), weights((sy - fy) as f32));
            let mut sum = [0f32; 4];
            for (j, wy) in wy.iter().enumerate() {
                let y = (fy as i64 + j as i64 - 1).clamp(0, ph - 1);
                for (k, wx) in wx.iter().enumerate() {
                    let x = (fx as i64 + k as i64 - 1).clamp(0, pw - 1);
                    let c = from[(y * pw + x) as usize];
                    let share = wx * wy;
                    for n in 0..4 {
                        sum[n] += c[n] as f32 * share;
                    }
                }
            }
            let a = sum[3].clamp(0.0, 255.0);
            *px = [sum[0], sum[1], sum[2], a].map(|v| (v.clamp(0.0, a) + 0.5) as u8);
        }
    });
    Pixels { w, h, data }
}

/// How far a point is inside the block, in pixels. Less than 0: outside.
fn depth(block: &Block, x: f32, y: f32, w: f32, h: f32) -> f32 {
    let corner = |i: usize| (block[i % 4][0] * w, block[i % 4][1] * h);
    // which way round the corners go: mirrored photos turn it around
    let area: f32 = (0..4).map(|i| (corner(i), corner(i + 1))).map(|(a, b)| a.0 * b.1 - b.0 * a.1).sum();
    let way = if area < 0.0 { -1.0 } else { 1.0 };
    (0..4)
        .map(|i| {
            let (a, b) = (corner(i), corner(i + 1));
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            way * (dx * (y - a.1) - dy * (x - a.0)) / dx.hypot(dy).max(1e-6)
        })
        .fold(f32::MAX, f32::min)
}

/// Whether a point is in a block, both as shares of the photo before it is turned.
pub fn is_in(block: &Block, at: [f32; 2], w: u32, h: u32) -> bool {
    let (w, h) = (w as f32, h as f32);
    depth(block, at[0] * w, at[1] * h, w, h) >= 0.0
}

/// Paints the blocks. Nothing of what was there stays, also not at the edges.
fn cover(p: &mut Pixels, blocks: &[Block]) {
    let (w, h) = (p.w as f32, p.h as f32);
    for b in blocks {
        let range = |i: usize, size: f32| {
            let all = b.iter().map(|c| c[i] * size);
            let low = all.clone().fold(f32::MAX, f32::min) - 2.0;
            let high = all.fold(f32::MIN, f32::max) + 2.0;
            (low.clamp(0.0, size) as usize, high.clamp(0.0, size) as usize)
        };
        let ((l, r), (t, bottom)) = (range(0, w), range(1, h));
        for y in t..bottom {
            let row = &mut p.data[y * p.w as usize * 4..][l * 4..r * 4];
            for (i, px) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                // one pixel more on all sides, as edges get mixed when the photo is made smaller
                if depth(b, (l + i) as f32 + 0.5, y as f32 + 0.5, w, h) >= -1.0 {
                    *px = [0, 0, 0, 255];
                }
            }
        }
    }
}

/// The finished photo. Only its size is still the one of the crop: making it smaller is left to Windows.
pub fn apply(mut p: Pixels, e: &Edit) -> Pixels {
    cover(&mut p, &e.blocks);
    let p = turn(p, e.turned);
    let c = e.crop_in(p.w, p.h);
    let mut p = if e.angle.abs() > 0.01 {
        tilt(&p, e.angle, c)
    } else if c != [0, 0, p.w, p.h] {
        cut(&p, c)
    } else {
        p
    };
    recolor(&mut p, &e.colors);
    p
}

/// Makes the crop fit a shape (width by height in pixels), as large as it can be around its middle.
/// None: any shape.
pub fn shape(crop: [f32; 4], ratio: Option<f32>, w: u32, h: u32) -> [f32; 4] {
    let Some(ratio) = ratio else { return crop };
    let whole = w as f32 / h as f32;
    let (cw, ch) = if ratio > whole { (1.0, whole / ratio) } else { (ratio / whole, 1.0) };
    let middle = |a: f32, b: f32, size: f32| {
        let start = ((a + b) / 2.0 - size / 2.0).clamp(0.0, 1.0 - size);
        (start, start + size)
    };
    let (l, r) = middle(crop[0], crop[2], cw);
    let (t, b) = middle(crop[1], crop[3], ch);
    [l, t, r, b]
}

/// Which sides of the crop are being dragged.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Sides {
    pub left: bool,
    pub top: bool,
    pub right: bool,
    pub bottom: bool,
}

/// The crop after dragging by `dx`, `dy` (shares of the photo). No side: the whole frame moves.
/// `ratio` is the shape that must stay, already as shares: width by height.
pub fn drag(from: [f32; 4], s: Sides, dx: f32, dy: f32, ratio: Option<f32>, least: [f32; 2]) -> [f32; 4] {
    let [l, t, r, b] = from;
    if s == Sides::default() {
        let (dx, dy) = (dx.clamp(-l, 1.0 - r), dy.clamp(-t, 1.0 - b));
        return [l + dx, t + dy, r + dx, b + dy];
    }
    let [lw, lh] = [least[0].min(r - l), least[1].min(b - t)];
    let mut c = from;
    if s.left {
        c[0] = (l + dx).clamp(0.0, r - lw);
    }
    if s.right {
        c[2] = (r + dx).clamp(l + lw, 1.0);
    }
    if s.top {
        c[1] = (t + dy).clamp(0.0, b - lh);
    }
    if s.bottom {
        c[3] = (b + dy).clamp(t + lh, 1.0);
    }
    let Some(ratio) = ratio else { return c };
    // the side that moved decides, the other one follows as far as there is room
    let sideways = s.left || s.right;
    let (mut w, mut h) = (c[2] - c[0], c[3] - c[1]);
    if sideways {
        h = w / ratio;
    } else {
        w = h * ratio;
    }
    let room_w = if s.left { r } else if s.right { 1.0 - l } else { 2.0 * ((l + r) / 2.0).min(1.0 - (l + r) / 2.0) };
    let room_h = if s.top { b } else if s.bottom { 1.0 - t } else { 2.0 * ((t + b) / 2.0).min(1.0 - (t + b) / 2.0) };
    let scale = (room_w / w).min(room_h / h).min(1.0);
    (w, h) = (w * scale, h * scale);
    let along = |low: bool, high: bool, a: f32, b: f32, n: f32| match (low, high) {
        (true, _) => (b - n, b),
        (_, true) => (a, a + n),
        _ => ((a + b - n) / 2.0, (a + b + n) / 2.0),
    };
    let (l, r) = along(s.left, s.right, l, r, w);
    let (t, b) = along(s.top, s.bottom, t, b, h);
    [l.max(0.0), t.max(0.0), r.min(1.0), b.min(1.0)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::tests::{at, near, sample};

    #[test]
    fn nothing_changes_nothing() {
        let p = sample(40, 20);
        assert!(apply(p.clone(), &Edit::default()).data == p.data);
    }

    #[test]
    fn crop_and_size() {
        let p = sample(40, 20);
        let mut e = Edit { crop: [0.5, 0.5, 1.0, 1.0], size: 50, ..Edit::default() };
        let q = apply(p.clone(), &e);
        assert_eq!((q.w, q.h), (20, 10));
        assert!(near(at(&q, 0, 0), [255, 0, 0, 255]));
        assert_eq!(e.result(40, 20), (10, 5));
        e.turn_right();
        let q = apply(p, &e);
        assert_eq!((q.w, q.h), (10, 20));
        assert!(q.data.as_chunks::<4>().0.iter().all(|c| near(*c, [255, 0, 0, 255])), "the same part as before");
    }

    #[test]
    fn mirror_keeps_the_part() {
        let mut e = Edit { crop: [0.0, 0.5, 0.25, 1.0], ..Edit::default() };
        e.mirror();
        let q = apply(sample(40, 20), &e);
        assert!(q.data.as_chunks::<4>().0.iter().all(|c| near(*c, [0, 0, 255, 255])));
        e.turn_right();
        let q = apply(sample(40, 20), &e);
        assert!(q.data.as_chunks::<4>().0.iter().all(|c| near(*c, [0, 0, 255, 255])));
    }

    #[test]
    fn tilted_has_no_empty_corner() {
        let p = Pixels { w: 90, h: 60, data: vec![255; 90 * 60 * 4] };
        for angle in [-15.0, -3.0, 0.5, 8.0, 15.0] {
            let q = apply(p.clone(), &Edit { angle, ..Edit::default() });
            assert_eq!((q.w, q.h), (90, 60));
            assert!(q.data.iter().all(|v| *v == 255));
            // the corner of the frame must lie inside the grown, tilted photo
            let g = grow(90.0, 60.0, angle);
            let (s, c) = angle.to_radians().sin_cos();
            for (x, y) in [(45.0f32, 30.0f32), (45.0, -30.0), (-45.0, 30.0)] {
                let (a, b) = ((x * c + y * s) / g, (-x * s + y * c) / g);
                assert!(a.abs() <= 45.01 && b.abs() <= 30.01, "{angle}: {a} {b}");
            }
        }
    }

    #[test]
    fn blocks_stay_on_what_they_cover() {
        // a white photo with a red spot that must never be seen again
        let (w, h) = (120u32, 80u32);
        let mut p = Pixels { w, h, data: vec![255; (w * h * 4) as usize] };
        for y in 50..60 {
            for x in 20..35 {
                p.data[((y * w + x) * 4) as usize..][..4].copy_from_slice(&[0, 0, 255, 255]);
            }
        }
        let red = |p: &Pixels| p.data.as_chunks::<4>().0.iter().any(|c| c[2] > c[0].saturating_add(8));
        for turned in 1..=8 {
            for angle in [0.0, 9.0, -14.0] {
                let mut e = Edit { turned, angle, ..Edit::default() };
                // where the spot is seen now: find it as someone who draws around it would
                let seen = apply(p.clone(), &e);
                assert!(red(&seen), "{turned} {angle}");
                let (mut l, mut t, mut r, mut b) = (seen.w, seen.h, 0, 0);
                for y in 0..seen.h {
                    for x in 0..seen.w {
                        let c = at(&seen, x, y);
                        if c[2] > c[0].saturating_add(8) {
                            (l, t, r, b) = (l.min(x), t.min(y), r.max(x + 1), b.max(y + 1));
                        }
                    }
                }
                let (fw, fh) = (seen.w as f32, seen.h as f32);
                let (l, t, r, b) = (l as f32 / fw, t as f32 / fh, r as f32 / fw, b as f32 / fh);
                let block = [(l, t), (r, t), (r, b), (l, b)].map(|(x, y)| e.source_of(x, y, w, h));
                assert!(is_in(&block, e.source_of((l + r) / 2.0, (t + b) / 2.0, w, h), w, h));
                e.blocks.push(block);
                assert!(!red(&apply(p.clone(), &e)), "{turned} {angle}");
                // turned afterwards it is still covered, and not everything is black
                e.turn_right();
                e.angle = -3.0;
                let q = apply(p.clone(), &e);
                assert!(!red(&q) && q.data.iter().filter(|v| **v == 255).count() > q.data.len() / 2);
            }
        }
    }

    #[test]
    fn color_ends_stay() {
        let p = Pixels { w: 2, h: 1, data: vec![0, 0, 0, 255, 255, 255, 255, 255] };
        for c in [Colors { brightness: 60, ..Default::default() }, Colors { contrast: 80, ..Default::default() }] {
            let mut q = p.clone();
            recolor(&mut q, &c);
            assert!(near(at(&q, 0, 0), [0, 0, 0, 255]) && near(at(&q, 1, 0), [255; 4]));
        }
        let mut q = sample(8, 8);
        recolor(&mut q, &Colors { saturation: -100, ..Default::default() });
        assert!(q.data.as_chunks::<4>().0.iter().all(|c| c[0].abs_diff(c[2]) < 2));
        let mut q = Pixels { w: 1, h: 1, data: vec![120, 120, 120, 255] };
        recolor(&mut q, &Colors { warmth: 100, ..Default::default() });
        assert!(q.data[2] > q.data[0] + 20);
    }

    #[test]
    fn alpha_is_never_passed() {
        let mut q = Pixels { w: 1, h: 1, data: vec![10, 20, 30, 40] };
        recolor(&mut q, &Colors { brightness: 100, saturation: 100, ..Default::default() });
        assert!(q.data[..3].iter().all(|v| *v <= 40) && q.data[3] == 40);
    }

    #[test]
    fn shapes() {
        let s = shape([0.0, 0.0, 1.0, 1.0], Some(1.0), 400, 200);
        assert_eq!(s, [0.25, 0.0, 0.75, 1.0]);
        let s = shape([0.8, 0.0, 1.0, 1.0], Some(1.0), 400, 200);
        assert_eq!(s, [0.5, 0.0, 1.0, 1.0]);
    }

    #[test]
    fn dragging_stays_inside() {
        let least = [0.05, 0.05];
        let mut seed = 7u32;
        let mut next = || {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 16 & 0x7FFF) as f32 / 32_768.0
        };
        for i in 0..4000 {
            let (a, b) = (next() * 0.6, next() * 0.6);
            let from = [a, b, a + 0.1 + next() * (0.9 - a), b + 0.1 + next() * (0.9 - b)];
            let bit = |n| i >> n & 1 == 1;
            let mut s = Sides { left: bit(0), top: bit(1), right: bit(2), bottom: bit(3) };
            s.right &= !s.left;
            s.bottom &= !s.top;
            let ratio = bit(4).then(|| 0.5 + next());
            let c = drag(from, s, next() * 3.0 - 1.5, next() * 3.0 - 1.5, ratio, least);
            assert!(c[0] >= 0.0 && c[1] >= 0.0 && c[2] <= 1.0001 && c[3] <= 1.0001, "{c:?}");
            assert!(c[2] > c[0] && c[3] > c[1], "{c:?}");
            if let (Some(r), true) = (ratio, s != Sides::default()) {
                assert!(((c[2] - c[0]) / (c[3] - c[1]) - r).abs() < 0.01 * r.max(1.0), "{c:?} {r}");
            }
        }
    }
}
