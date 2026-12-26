//! Every app's icon in one shape and one size: a rounded square. An icon that is one already fills
//! it; any other lies on a plate of its own.

use shelldata::Image;

pub const PX: usize = 128;
/// How round the corners are, and how much of a plate the icon on it takes.
const ROUND: f32 = 0.235;
const ON: f32 = 0.7;

/// The part of the picture with more than `least` in it: left, top, right, bottom.
fn bounds(i: &Image, least: u8) -> Option<(usize, usize, usize, usize)> {
    let (w, h) = (i.width as usize, i.height as usize);
    let mut b = (w, h, 0, 0);
    for y in 0..h {
        for x in 0..w {
            if i.bgra[(y * w + x) * 4 + 3] > least {
                b = (b.0.min(x), b.1.min(y), b.2.max(x + 1), b.3.max(y + 1));
            }
        }
    }
    (b.2 > b.0 && b.3 > b.1).then_some(b)
}

/// Whether it is a square, sharp or rounded, and nothing else. A disc is none: it lacks its corners.
fn square(i: &Image, b: (usize, usize, usize, usize)) -> bool {
    let (w, h) = (b.2 - b.0, b.3 - b.1);
    if w.abs_diff(h) * 12 > w.max(h) {
        return false;
    }
    let solid = |x: f32, y: f32| {
        let (x, y) = (b.0 + ((w - 1) as f32 * x) as usize, b.1 + ((h - 1) as f32 * y) as usize);
        i.bgra[(y * i.width as usize + x) * 4 + 3] > 200
    };
    // Along its sides, and well into its corners.
    let steps = [0.3, 0.4, 0.5, 0.6, 0.7];
    let sides = steps.iter().all(|t| solid(*t, 0.05) && solid(*t, 0.95) && solid(0.05, *t) && solid(0.95, *t));
    let corners = [(0.11, 0.11), (0.89, 0.11), (0.11, 0.89), (0.89, 0.89)].iter().all(|c| solid(c.0, c.1));
    let filled = (0..400).filter(|n| solid((n % 20) as f32 / 19.0, (n / 20) as f32 / 19.0)).count();
    sides && corners && filled > 340
}

/// Colour with alpha multiplied in, taken from a whole patch of the source.
fn patch(i: &Image, x0: f32, y0: f32, x1: f32, y1: f32) -> [f32; 4] {
    let (w, h) = (i.width as f32, i.height as f32);
    let (mut sum, mut all) = ([0.0; 4], 0.0);
    // At least the pixels around the middle of it, mixed by how near they are.
    let (x0, x1) = if x1 - x0 < 1.0 { ((x0 + x1) / 2.0 - 0.5, (x0 + x1) / 2.0 + 0.5) } else { (x0, x1) };
    let (y0, y1) = if y1 - y0 < 1.0 { ((y0 + y1) / 2.0 - 0.5, (y0 + y1) / 2.0 + 0.5) } else { (y0, y1) };
    for y in y0.floor() as i32..y1.ceil() as i32 {
        for x in x0.floor() as i32..x1.ceil() as i32 {
            let k = ((x + 1) as f32).min(x1) - (x as f32).max(x0);
            let k = k * (((y + 1) as f32).min(y1) - (y as f32).max(y0));
            all += k;
            if k <= 0.0 || x < 0 || y < 0 || x as f32 >= w || y as f32 >= h {
                continue;
            }
            let at = (y as usize * i.width as usize + x as usize) * 4;
            let a = f32::from(i.bgra[at + 3]) / 255.0;
            for c in 0..3 {
                sum[c] += f32::from(i.bgra[at + c]) / 255.0 * a * k;
            }
            sum[3] += a * k;
        }
    }
    sum.map(|v| v / all.max(1e-6))
}

/// How much of a pixel the rounded square covers. Its corners bend softly into its sides.
fn cover(x: usize, y: usize) -> f32 {
    let half = PX as f32 / 2.0;
    let r = ROUND * PX as f32 * 1.28;
    let (dx, dy) = ((x as f32 + 0.5 - half).abs() - (half - r), (y as f32 + 0.5 - half).abs() - (half - r));
    if dx <= 0.0 || dy <= 0.0 {
        return 1.0;
    }
    let far = (dx.powf(2.6) + dy.powf(2.6)).powf(1.0 / 2.6);
    (r - far + 0.5).clamp(0.0, 1.0)
}

pub fn tile(i: &Image) -> Image {
    let Some(b) = bounds(i, 40).filter(|_| i.bgra.len() >= (i.width * i.height * 4) as usize) else {
        return Image { width: i.width, height: i.height, bgra: i.bgra.clone() };
    };
    // A shadow around it is no part of a square.
    let firm = bounds(i, 200).filter(|b| square(i, *b));
    let (whole, b) = (firm.is_some(), firm.unwrap_or(b));
    let (w, h) = ((b.2 - b.0) as f32, (b.3 - b.1) as f32);
    // A small icon is not blown up to mush.
    let size = if whole { PX as f32 } else { (PX as f32 * ON).min(w.max(h) * 1.5) };
    let k = size / w.max(h);
    let left = (PX as f32 - w * k) / 2.0;
    let top = (PX as f32 - h * k) / 2.0;
    // What shows where an icon's own corners are rounder than ours: the colour at its edge.
    let under = if whole {
        let near = [patch(i, b.0 as f32 + w * 0.3, b.1 as f32 + h * 0.03, b.0 as f32 + w * 0.7, b.1 as f32 + h * 0.07), patch(i, b.0 as f32 + w * 0.3, b.1 as f32 + h * 0.93, b.0 as f32 + w * 0.7, b.1 as f32 + h * 0.97)];
        near.map(|c| [c[0], c[1], c[2]].map(|v| v / c[3].max(0.01)))
    } else {
        // Dark under an icon that is all white.
        let mean = patch(i, b.0 as f32, b.1 as f32, b.2 as f32, b.3 as f32);
        let pale = mean[3] > 0.01 && mean[..3].iter().all(|v| v / mean[3] > 0.86);
        if pale { [[0.27, 0.25, 0.25], [0.17, 0.15, 0.15]] } else { [[1.0; 3], [0.93, 0.915, 0.91]] }
    };
    let mut bgra = vec![0u8; PX * PX * 4];
    for y in 0..PX {
        let t = y as f32 / (PX - 1) as f32;
        for x in 0..PX {
            let a = cover(x, y);
            if a <= 0.0 {
                continue;
            }
            let from = |v: f32, edge: f32, lo: usize| lo as f32 + (v - edge) / k;
            let c = patch(i, from(x as f32, left, b.0), from(y as f32, top, b.1), from(x as f32 + 1.0, left, b.0), from(y as f32 + 1.0, top, b.1));
            // Nothing from beyond the icon itself.
            let inside = x as f32 + 1.0 > left && (x as f32) < left + w * k && y as f32 + 1.0 > top && (y as f32) < top + h * k;
            let c = if inside { c } else { [0.0; 4] };
            let at = (y * PX + x) * 4;
            for n in 0..3 {
                let ground = under[0][n] + (under[1][n] - under[0][n]) * t;
                bgra[at + n] = ((c[n] + ground * (1.0 - c[3])).clamp(0.0, 1.0) * 255.0).round() as u8;
            }
            bgra[at + 3] = (a * 255.0).round() as u8;
        }
    }
    Image { width: PX as u32, height: PX as u32, bgra }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawn(px: usize, f: impl Fn(f32, f32) -> Option<[u8; 3]>) -> Image {
        let mut bgra = Vec::new();
        for n in 0..px * px {
            let c = f(((n % px) as f32 + 0.5) / px as f32, ((n / px) as f32 + 0.5) / px as f32);
            bgra.extend(c.map_or([0; 4], |c| [c[0], c[1], c[2], 255]));
        }
        Image { width: px as u32, height: px as u32, bgra }
    }

    fn at(i: &Image, x: f32, y: f32) -> [u8; 4] {
        let n = ((y * (PX - 1) as f32) as usize * PX + (x * (PX - 1) as f32) as usize) * 4;
        i.bgra[n..n + 4].try_into().unwrap()
    }

    #[test]
    fn a_square_fills_the_shape_and_others_lie_on_a_plate() {
        // With air around it, which goes.
        let square = tile(&drawn(100, |x, y| ((0.1..0.9).contains(&x) && (0.1..0.9).contains(&y)).then_some([200, 30, 30])));
        assert_eq!(at(&square, 0.02, 0.5), [200, 30, 30, 255]);
        assert_eq!(at(&square, 0.0, 0.0)[3], 0);
        let disc = tile(&drawn(100, |x, y| ((x - 0.5).hypot(y - 0.5) < 0.5).then_some([200, 30, 30])));
        assert_eq!(at(&disc, 0.5, 0.5), [200, 30, 30, 255]);
        assert!(at(&disc, 0.05, 0.5)[0..3].iter().all(|v| *v > 225));
        let white = tile(&drawn(100, |x, y| (x > 0.4 && x < 0.6 || y > 0.4 && y < 0.6).then_some([255; 3])));
        assert!(at(&white, 0.05, 0.5)[0..3].iter().all(|v| *v < 90));
    }
}
