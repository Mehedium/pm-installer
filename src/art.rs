//! The still halftone artwork. Painted once per window size, then copied under every frame.
//!
//! `assets/halftone.bin` holds colour and dot size on a 64 x 180 grid. The dots themselves are
//! drawn here at any resolution: a 45 degree screen on near-black.

static FIELD: &[u8] = include_bytes!("../assets/halftone.bin");
const GRID_W: usize = 64;
const GRID_H: usize = 180;
/// The artwork's own size, in points.
const ART_W: f32 = 375.0;
const ART_H: f32 = 1060.0;
/// Half the distance between dots, across and down, and where the first dot sits.
const HALF_X: f32 = 5.8163;
const HALF_Y: f32 = 5.8181;
const START_X: f32 = 11.79;
const START_Y: f32 = 5.41;
const LARGEST_DOT: f32 = 6.0;
const BAND: f32 = 60.0;
/// Dots turn this blue as they shrink, the same rule the artwork follows.
const DEEP: [f32; 3] = [38.0, 70.0, 215.0];
const TOP: [f32; 3] = [8.0, 9.0, 12.0];
const GROUND: [f32; 3] = [13.0, 16.0, 23.0];

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t)
}

fn pack(c: [f32; 3]) -> u32 {
    let [r, g, b] = c.map(|v| (v + 0.5).clamp(0.0, 255.0) as u32);
    r << 16 | g << 8 | b
}

/// Colour (0-255) and dot size (0-1) at a point of the artwork.
fn field(x: f32, y: f32) -> ([f32; 3], f32) {
    let u = (x / ART_W * GRID_W as f32 - 0.5).clamp(0.0, GRID_W as f32 - 1.001);
    let v = (y / ART_H * GRID_H as f32 - 0.5).clamp(0.0, GRID_H as f32 - 1.001);
    let (i, j) = (u as usize, v as usize);
    let (fu, fv) = (u - i as f32, v - j as f32);
    let at = |a: usize, b: usize, k: usize| FIELD[(b * GRID_W + a) * 4 + k] as f32;
    let get = |k: usize| {
        (at(i, j, k) * (1.0 - fu) + at(i + 1, j, k) * fu) * (1.0 - fv)
            + (at(i, j + 1, k) * (1.0 - fu) + at(i + 1, j + 1, k) * fu) * fv
    };
    ([get(0), get(1), get(2)], get(3) / 255.0)
}

/// Paints the artwork over the whole window into `out` (`w` x `h` pixels, 0RGB). `scale` is
/// pixels per point. It stays dim, brightest at the edges, so text on it is easy to read.
pub fn paint(out: &mut Vec<u32>, w: usize, h: usize, scale: f32) {
    out.clear();
    out.resize(w * h, 0);
    let (wp, hp) = (w as f32 / scale, h as f32 / scale);
    let ground = |y: f32| mix(TOP, GROUND, smooth(0.0, 260.0, y));
    for (y, row) in out.chunks_exact_mut(w).enumerate() {
        row.fill(pack(ground(y as f32 / scale)));
    }

    // The artwork stands on both sides, the left one mirrored, so the window is symmetrical.
    let grow = (wp / 2.0 / ART_W).max(hp / (ART_H - BAND));
    let soft = 1.6f32;
    let cols = (wp / (2.0 * HALF_X)) as i32 + 2;
    let rows = (hp / HALF_Y) as i32 + 2;
    for r in -1..=rows {
        for c in -1..=cols {
            let x = START_X + (2 * c + (r & 1)) as f32 * HALF_X;
            let y = START_Y + r as f32 * HALF_Y;
            let side = (x - wp / 2.0).abs();
            let (colour, size) = field(ART_W - (wp / 2.0 - side) / grow, BAND + y / grow);
            // 0 in the middle of the window, 1 at its left and right edges.
            let edge = smooth(0.30, 1.0, side / (wp / 2.0));
            let radius = size * LARGEST_DOT * (0.45 + 0.55 * edge);
            if radius < 0.35 {
                continue;
            }
            let back = ground(y);
            let colour = mix(back, mix(colour, DEEP, (1.0 - edge) * 0.4), 0.14 + 0.36 * edge);

            // Each dot owns the diamond around it, so no pixel is painted twice.
            let reach = (radius + soft / 2.0).min(HALF_X * 2.0);
            let (x0, x1) = (((x - reach) * scale).floor().max(0.0) as usize, ((x + reach) * scale).ceil().max(0.0) as usize);
            let (y0, y1) = (((y - reach) * scale).floor().max(0.0) as usize, ((y + reach) * scale).ceil().max(0.0) as usize);
            for py in y0..y1.min(h) {
                let dy = (py as f32 + 0.5) / scale - y;
                for px in x0..x1.min(w) {
                    let dx = (px as f32 + 0.5) / scale - x;
                    if dx.abs() / HALF_X + dy.abs() / HALF_Y > 1.0 {
                        continue;
                    }
                    let a = ((radius + soft / 2.0 - (dx * dx + dy * dy).sqrt()) / soft).clamp(0.0, 1.0) * (radius / 0.5).min(1.0);
                    if a > 0.0 {
                        out[py * w + px] = pack(mix(back, colour, a));
                    }
                }
            }
        }
    }
}

/// The artwork as seen through thick glass: blurred and a little brighter. Made once per window
/// size, so glass costs no more than any other fill.
pub fn soften(art: &[u32], w: usize, h: usize, scale: f32) -> Vec<u32> {
    let cell = ((4.0 * scale).round() as usize).max(1);
    let (sw, sh) = (w.div_ceil(cell), h.div_ceil(cell));
    let mut soft = vec![[0f32; 3]; sw * sh];
    for (i, to) in soft.iter_mut().enumerate() {
        let (x0, y0) = (i % sw * cell, i / sw * cell);
        let mut n = 0.0;
        for row in art.chunks_exact(w).take((y0 + cell).min(h)).skip(y0) {
            for p in &row[x0..(x0 + cell).min(w)] {
                *to = [to[0] + (p >> 16 & 255) as f32, to[1] + (p >> 8 & 255) as f32, to[2] + (p & 255) as f32];
                n += 1.0;
            }
        }
        *to = to.map(|v| v / n);
    }
    for _ in 0..2 {
        soft = blur(&soft, sw, sh);
    }
    // Back to full size, smoothly.
    let place = |i: usize, most: usize| {
        let at = ((i as f32 + 0.5) / cell as f32 - 0.5).clamp(0.0, most as f32 - 1.0);
        (at as usize, (at as usize + 1).min(most - 1), at.fract())
    };
    let mut out = Vec::with_capacity(w * h);
    for y in 0..h {
        let (a, b, down) = place(y, sh);
        let line: Vec<[f32; 3]> = (0..sw).map(|x| mix(soft[a * sw + x], soft[b * sw + x], down)).collect();
        out.extend((0..w).map(|x| {
            let (a, b, right) = place(x, sw);
            pack(mix(line[a], line[b], right).map(|v| v * 1.45 + 5.0))
        }));
    }
    out
}

/// Averages each cell with its neighbours along a row, and turns the picture on its side.
/// Doing it twice blurs both ways and turns it back.
fn blur(from: &[[f32; 3]], w: usize, h: usize) -> Vec<[f32; 3]> {
    const REACH: usize = 2;
    let along = |from: &[[f32; 3]], w: usize, h: usize| {
        let mut to = vec![[0f32; 3]; w * h];
        for y in 0..h {
            let row = &from[y * w..(y + 1) * w];
            for x in 0..w {
                let near = &row[x.saturating_sub(REACH)..(x + REACH + 1).min(w)];
                let sum = near.iter().fold([0f32; 3], |s, c| std::array::from_fn(|k| s[k] + c[k]));
                to[x * h + y] = sum.map(|v| v / near.len() as f32);
            }
        }
        to
    };
    along(&along(from, w, h), h, w)
}
