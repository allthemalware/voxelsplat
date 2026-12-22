//! Triangle colours from a model's materials, and the palette they group into.
//!
//! Each triangle takes its material's base colour, times its texture at the triangle's
//! UV centre and its vertex colours. The colours are then grouped (weighted k-means in
//! OKLab) into a few palette entries, so the speckle and shading work on flat masses
//! rather than on texture noise.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::document::Texels;

/// sRGB byte to linear light.
pub fn srgb_to_linear(byte: u8) -> f64 {
    let c = f64::from(byte) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        libm::pow((c + 0.055) / 1.055, 2.4)
    }
}

/// Linear light to an sRGB byte.
pub fn linear_to_srgb(value: f64) -> u8 {
    let c = if value.is_nan() {
        0.0
    } else {
        value.clamp(0.0, 1.0)
    };
    let s = if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * libm::pow(c, 1.0 / 2.4) - 0.055
    };
    libm::floor(s * 255.0 + 0.5) as u8
}

#[derive(Debug, Clone)]
pub struct Texture {
    pub image: Arc<Texels>,
    pub uv_set: usize,
    pub wrap_s: u32,
    pub wrap_t: u32,
}

#[derive(Debug, Clone)]
pub struct Material {
    pub name: String,
    /// Base colour factor in linear light.
    pub base: [f64; 3],
    pub texture: Option<Texture>,
    /// A texture was named but could not be read.
    pub texture_failed: bool,
}

fn wrap(value: f64, mode: u32) -> f64 {
    match mode {
        33071 => value.clamp(0.0, 1.0),
        33648 => {
            let period = ((value % 2.0) + 2.0) % 2.0;
            if period > 1.0 { 2.0 - period } else { period }
        }
        _ => value - libm::floor(value),
    }
}

impl Texture {
    /// Linear RGB of the texture at a UV.
    pub fn sample(&self, u: f64, v: f64) -> [f64; 3] {
        let img = &*self.image;
        let x = ((wrap(u, self.wrap_s) * img.width as f64) as usize).min(img.width - 1);
        let y = ((wrap(v, self.wrap_t) * img.height as f64) as usize).min(img.height - 1);
        let at = (y * img.width + x) * 4;
        [
            srgb_to_linear(img.rgba[at]),
            srgb_to_linear(img.rgba[at + 1]),
            srgb_to_linear(img.rgba[at + 2]),
        ]
    }
}

/// A palette entry: its sRGB colour and the share of the weighed area it covers.
#[derive(Debug, Clone, PartialEq)]
pub struct PaletteEntry {
    pub rgb: [u8; 3],
    pub weight: f64,
}

fn to_oklab(rgb: [u8; 3]) -> [f64; 3] {
    let [r, g, b] = rgb.map(srgb_to_linear);
    let l = libm::cbrt(0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b);
    let m = libm::cbrt(0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_9 * b);
    let s = libm::cbrt(0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b);
    [
        0.210_454_255_3 * l + 0.793_617_785 * m - 0.004_072_046_8 * s,
        1.977_998_495_1 * l - 2.428_592_205 * m + 0.450_593_709_9 * s,
        0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766 * s,
    ]
}

fn from_oklab([lightness, a, b]: [f64; 3]) -> [u8; 3] {
    let cube = |x: f64| x * x * x;
    let l = cube(lightness + 0.396_337_777_4 * a + 0.215_803_757_3 * b);
    let m = cube(lightness - 0.105_561_345_8 * a - 0.063_854_172_8 * b);
    let s = cube(lightness - 0.089_484_177_5 * a - 1.291_485_548 * b);
    [
        4.076_741_662_1 * l - 3.307_711_591_3 * m + 0.230_969_929_2 * s,
        -1.268_438_004_6 * l + 2.609_757_401_1 * m - 0.341_319_396_5 * s,
        -0.004_196_086_3 * l - 0.703_418_614_7 * m + 1.707_614_701 * s,
    ]
    .map(linear_to_srgb)
}

fn distance2(a: &[f64; 3], b: &[f64; 3]) -> f64 {
    (a[0] - b[0]) * (a[0] - b[0]) + (a[1] - b[1]) * (a[1] - b[1]) + (a[2] - b[2]) * (a[2] - b[2])
}

struct Unique {
    key: u32,
    rgb: [u8; 3],
    weight: f64,
    lab: [f64; 3],
}

/// Groups triangle colours into at most `count` palette entries, heaviest first.
/// `weights` give each triangle's share (its area). Returns the palette and, per
/// triangle, the index of its entry. Deterministic: the same colours and weights always
/// give the same palette.
pub fn cluster(
    colours: &[[u8; 3]],
    weights: &[f64],
    count: usize,
) -> (Vec<PaletteEntry>, Vec<usize>) {
    let count = count.max(1);
    let mut by_key: BTreeMap<u32, usize> = BTreeMap::new();
    let mut unique: Vec<Unique> = Vec::new();
    for (rgb, &w) in colours.iter().zip(weights) {
        let key = (u32::from(rgb[0]) << 16) | (u32::from(rgb[1]) << 8) | u32::from(rgb[2]);
        let at = *by_key.entry(key).or_insert_with(|| {
            unique.push(Unique {
                key,
                rgb: *rgb,
                weight: 0.0,
                lab: [0.0; 3],
            });
            unique.len() - 1
        });
        // A zero-area triangle still counts a little, so no colour has no weight.
        unique[at].weight += w.max(1e-12);
    }
    if unique.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let total = {
        let t: f64 = unique.iter().map(|u| u.weight).sum();
        if t > 0.0 { t } else { 1.0 }
    };
    unique.sort_by(|a, b| b.weight.total_cmp(&a.weight).then(a.key.cmp(&b.key)));
    for u in &mut unique {
        u.lab = to_oklab(u.rgb);
    }

    let mut members: Vec<usize>;
    let mut centres: Vec<[f64; 3]>;
    if unique.len() <= count {
        centres = unique.iter().map(|u| u.lab).collect();
        members = (0..unique.len()).collect();
    } else {
        // Farthest-point seeds from the heaviest colour, then weighted k-means in OKLab.
        centres = vec![unique[0].lab];
        let mut nearest: Vec<f64> = unique
            .iter()
            .map(|u| distance2(&u.lab, &centres[0]))
            .collect();
        while centres.len() < count {
            let mut best = usize::MAX;
            let mut best_score = -1.0;
            for (i, u) in unique.iter().enumerate() {
                let score = nearest[i] * u.weight;
                if score > best_score {
                    best = i;
                    best_score = score;
                }
            }
            if best_score <= 0.0 {
                break;
            }
            centres.push(unique[best].lab);
            let seed = unique[best].lab;
            for (i, u) in unique.iter().enumerate() {
                nearest[i] = nearest[i].min(distance2(&u.lab, &seed));
            }
        }
        members = vec![0; unique.len()];
        for round in 0..24 {
            let mut moved = false;
            for (i, u) in unique.iter().enumerate() {
                let mut best = 0;
                for c in 1..centres.len() {
                    if distance2(&u.lab, &centres[c]) < distance2(&u.lab, &centres[best]) {
                        best = c;
                    }
                }
                if best != members[i] {
                    moved = true;
                }
                members[i] = best;
            }
            let mut sums = vec![[0.0f64; 4]; centres.len()];
            for (i, u) in unique.iter().enumerate() {
                let s = &mut sums[members[i]];
                for k in 0..3 {
                    s[k] += u.lab[k] * u.weight;
                }
                s[3] += u.weight;
            }
            for (c, s) in centres.iter_mut().zip(&sums) {
                if s[3] > 0.0 {
                    *c = [s[0] / s[3], s[1] / s[3], s[2] / s[3]];
                }
            }
            if !moved && round > 0 {
                break;
            }
        }
    }

    // Heaviest group first; empty groups drop out.
    struct Group {
        index: usize,
        lab: [f64; 3],
        weight: f64,
        exact: Option<[u8; 3]>,
    }
    let mut groups: Vec<Group> = centres
        .iter()
        .enumerate()
        .map(|(index, lab)| Group {
            index,
            lab: *lab,
            weight: 0.0,
            exact: None,
        })
        .collect();
    for (u, &m) in unique.iter().zip(&members) {
        groups[m].weight += u.weight;
    }
    if unique.len() <= count {
        for (g, u) in groups.iter_mut().zip(&unique) {
            g.exact = Some(u.rgb);
        }
    }
    let mut order: Vec<&Group> = groups.iter().filter(|g| g.weight > 0.0).collect();
    order.sort_by(|a, b| b.weight.total_cmp(&a.weight).then(a.index.cmp(&b.index)));
    let mut remap = vec![usize::MAX; groups.len()];
    for (rank, g) in order.iter().enumerate() {
        remap[g.index] = rank;
    }
    let palette = order
        .iter()
        .map(|g| PaletteEntry {
            rgb: g.exact.unwrap_or_else(|| from_oklab(g.lab)),
            weight: g.weight / total,
        })
        .collect();
    let index_of: BTreeMap<u32, usize> = unique
        .iter()
        .zip(&members)
        .map(|(u, &m)| (u.key, remap[m]))
        .collect();
    let assignment = colours
        .iter()
        .map(|rgb| {
            index_of[&((u32::from(rgb[0]) << 16) | (u32::from(rgb[1]) << 8) | u32::from(rgb[2]))]
        })
        .collect();
    (palette, assignment)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn few_colours_are_kept_exactly_and_ordered_by_area() {
        let colours = [[10, 20, 30], [200, 0, 0], [200, 0, 0]];
        let (palette, assignment) = cluster(&colours, &[1.0, 1.0, 1.0], 8);
        assert_eq!(palette.len(), 2);
        assert_eq!(palette[0].rgb, [200, 0, 0]);
        assert_eq!(assignment, vec![1, 0, 0]);
        assert!((palette[0].weight - 2.0 / 3.0).abs() < 1e-12);
    }

    #[test]
    fn many_colours_group_into_the_requested_count() {
        let mut colours = Vec::new();
        for i in 0..40u8 {
            colours.push([i, 0, 0]);
            colours.push([0, 200 + i % 3, 0]);
        }
        let weights = vec![1.0; colours.len()];
        let (palette, assignment) = cluster(&colours, &weights, 2);
        assert_eq!(palette.len(), 2);
        assert_eq!(assignment.len(), colours.len());
        let first = assignment[0];
        assert!(assignment.iter().step_by(2).all(|&a| a == first));
    }

    #[test]
    fn srgb_round_trips() {
        for b in [0u8, 1, 17, 128, 254, 255] {
            assert_eq!(linear_to_srgb(srgb_to_linear(b)), b);
        }
    }
}
