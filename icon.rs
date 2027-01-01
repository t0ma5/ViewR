//! The ViewR icon, drawn in code: a picture frame with a mountain in a thin light line on a dark square.
//! Used by build.rs for the program file. Needs only std.

/// Background, as 0xRRGGBB.
pub const BACKGROUND: u32 = 0x111111;
/// Line, as 0xRRGGBB.
pub const LINE: u32 = 0xE6E6E6;

/// Samples per pixel in each direction.
const SAMPLES: u32 = 8;

fn to_line(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    (p.0 - a.0 - t * dx).hypot(p.1 - a.1 - t * dy)
}

/// Draws the icon at `size` x `size` pixels. Returns BGRA bytes, top row first, fully opaque.
pub fn draw(size: u32) -> Vec<u8> {
    let s = size as f32;
    // The line gets heavier more slowly than the icon, so it stays visible at 16 px and thin at 64.
    let line = (s * 0.045 + 0.8).max(1.5);
    let half = line / 2.0;
    // Whole-pixel edges keep the frame sharp at small sizes.
    let (left, top) = ((s * 0.15).round() + half, (s * 0.21).round() + half);
    let (right, bottom) = (s - left, s - top);
    let (w, h) = (right - left, bottom - top);
    let at = |x: f32, y: f32| (left + w * x, top + h * y);
    let frame = [at(0.0, 0.0), at(1.0, 0.0), at(1.0, 1.0), at(0.0, 1.0), at(0.0, 0.0)];
    let mountain = [at(0.0, 0.82), at(0.36, 0.36), at(0.64, 0.74), at(0.78, 0.58), at(1.0, 0.84)];

    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let mut hits = 0;
            for sy in 0..SAMPLES {
                for sx in 0..SAMPLES {
                    let p =
                        (x as f32 + (sx as f32 + 0.5) / SAMPLES as f32, y as f32 + (sy as f32 + 0.5) / SAMPLES as f32);
                    let near = |l: &[(f32, f32)]| l.windows(2).any(|e| to_line(p, e[0], e[1]) <= half);
                    if near(&frame) || near(&mountain) {
                        hits += 1;
                    }
                }
            }
            let share = hits as f32 / (SAMPLES * SAMPLES) as f32;
            for shift in [0, 8, 16] {
                let from = (BACKGROUND >> shift & 0xFF) as f32;
                let to = (LINE >> shift & 0xFF) as f32;
                out.push((from + (to - from) * share).round() as u8);
            }
            out.push(0xFF);
        }
    }
    out
}
