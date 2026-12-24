//! Palette lock: limits a finished colour image to a list of colours, optionally
//! mixing two entries with ordered dithering.

use std::collections::BTreeMap;

use voxelsplat_contract::{Dither, PaletteLock};

use crate::{ascii::BAYER4, palette::quantize, render::Image};

/// The nearest entry `a`, the entry `b` it mixes best with and the share `t` of `b`.
type Mix = ([u8; 3], [u8; 3], f64);

fn channels(c: [u8; 3]) -> [f64; 3] {
    [f64::from(c[0]), f64::from(c[1]), f64::from(c[2])]
}

fn mix_for(c: [u8; 3], colors: &[[u8; 3]]) -> Mix {
    let a = quantize(c, colors);
    let (cf, af) = (channels(c), channels(a));
    let mut best: Option<(f64, [u8; 3], f64)> = None;
    for &b in colors {
        if b == a {
            continue;
        }
        let bf = channels(b);
        let mut dot = 0.0;
        let mut len2 = 0.0;
        for k in 0..3 {
            let d = bf[k] - af[k];
            dot += (cf[k] - af[k]) * d;
            len2 += d * d;
        }
        let t = (dot / len2).clamp(0.0, 0.5);
        let mut dist2 = 0.0;
        for k in 0..3 {
            let e = cf[k] - (af[k] + t * (bf[k] - af[k]));
            dist2 += e * e;
        }
        let score = dist2 + t * (1.0 - t) * len2 / 8.0;
        if best.is_none_or(|(s, _, _)| score < s) {
            best = Some((score, b, t));
        }
    }
    match best {
        Some((_, b, t)) => (a, b, t),
        None => (a, a, 0.0),
    }
}

/// Limits every visible pixel of `image` to the lock's colours. `anchor` is the
/// pixel corner of splat (0, 0); a dither dot is one splat, so the pattern keeps
/// its place when the image grows.
pub fn apply(image: &mut Image, anchor: [i64; 2], splat_px: u32, lock: &PaletteLock) {
    if lock.colors.is_empty() {
        return;
    }
    let size = i64::from(splat_px.max(1));
    let width = image.width as usize;
    let ordered = lock.dither == Dither::Ordered;
    let mut mixes: BTreeMap<[u8; 3], Mix> = BTreeMap::new();
    for (i, px) in image.rgba.chunks_exact_mut(4).enumerate() {
        if px[3] == 0 {
            continue;
        }
        let c = [px[0], px[1], px[2]];
        let out = if ordered {
            let (a, b, t) = *mixes.entry(c).or_insert_with(|| mix_for(c, &lock.colors));
            let col = ((i % width) as i64 - anchor[0])
                .div_euclid(size)
                .rem_euclid(4);
            let row = ((i / width) as i64 - anchor[1])
                .div_euclid(size)
                .rem_euclid(4);
            let m = f64::from(BAYER4[(row * 4 + col) as usize]);
            if (m + 0.5) / 16.0 < t * lock.strength {
                b
            } else {
                a
            }
        } else {
            quantize(c, &lock.colors)
        };
        px[..3].copy_from_slice(&out);
    }
}
