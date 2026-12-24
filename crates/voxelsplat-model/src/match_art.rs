//! Reads the palette, the pixel size and the outline colour from a game's own art.
//!
//! Everything here counts integers and walks `BTreeMap`s, so the answer depends only on
//! the pixels, never on the order they were read in. See `docs/match.md`.

use std::collections::BTreeMap;

use serde_json::{Value, json};
use voxelsplat_core::render::Image;

use crate::colours::{PaletteEntry, cluster};
use crate::error::ModelError;

/// The largest art pixel, in screen pixels, that is looked for.
const LARGEST_BLOCK: u32 = 16;
/// An axis with fewer boundaries than this says nothing about the size: one boundary
/// fits every size and two always fit some.
const FEWEST_BOUNDARIES: usize = 4;
/// Pixels with less alpha than this are not art.
const MIN_ALPHA: u8 = 128;
/// A colour covering less than this many art pixels in 20,000 is noise.
const NOISE_PER_20000: u64 = 1;

/// What to read: how many colours to keep at most and the size of one game tile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MatchOptions {
    /// Largest palette, 1 to 256.
    pub colours: usize,
    /// Size of a game tile in art pixels, 1 to 256.
    pub tile: u32,
}

impl Default for MatchOptions {
    fn default() -> Self {
        Self {
            colours: 32,
            tile: 16,
        }
    }
}

/// The look read from a game's art.
#[derive(Debug, Clone, PartialEq)]
pub struct ArtMatch {
    /// Screen pixels per art pixel; 1 when no regular grid is found.
    pub pixel_size: u32,
    /// Most used first. Weights are shares of the art pixels the palette was made from.
    pub palette: Vec<PaletteEntry>,
    /// The palette is the art's own colours, not a reduction of them.
    pub exact: bool,
    /// The darkest colour that is mostly drawn as thin lines.
    pub outline: Option<[u8; 3]>,
}

impl ArtMatch {
    /// A game profile with this palette and outline, ready to get models added.
    pub fn profile(&self, name: &str, options: &MatchOptions) -> Value {
        let palette: Vec<String> = self
            .palette
            .iter()
            .map(|e| format!("#{:02x}{:02x}{:02x}", e.rgb[0], e.rgb[1], e.rgb[2]))
            .collect();
        json!({
            "profile": 1,
            "name": name,
            "palette": palette,
            "settings": {
                "voxels_per_tile": options.tile,
                "render": {
                    "tile_px": options.tile,
                    "splat_px": 1,
                    "outline": self.outline,
                },
            },
            "models": [],
        })
    }
}

/// Reads the pixel size, palette and outline of `images` together.
pub fn match_art(images: &[Image], options: &MatchOptions) -> Result<ArtMatch, ModelError> {
    if !(1..=256).contains(&options.colours) {
        return Err(ModelError::Settings(format!(
            "colours must be from 1 to 256, got {}",
            options.colours
        )));
    }
    if !(1..=256).contains(&options.tile) {
        return Err(ModelError::Settings(format!(
            "tile must be from 1 to 256, got {}",
            options.tile
        )));
    }
    if images.is_empty() {
        return Err(ModelError::Settings(
            "match needs at least one image".to_owned(),
        ));
    }
    for (i, image) in images.iter().enumerate() {
        let expected = (image.width as usize)
            .checked_mul(image.height as usize)
            .and_then(|n| n.checked_mul(4));
        if expected != Some(image.rgba.len()) {
            return Err(ModelError::Format(format!(
                "image {} has a pixel buffer that does not match its size",
                i + 1
            )));
        }
    }

    let axes: Vec<[Axis; 2]> = images
        .iter()
        .map(|image| [Axis::columns(image), Axis::rows(image)])
        .collect();
    let pixel_size = common_size(&axes);

    let grids: Vec<Grid> = images
        .iter()
        .zip(&axes)
        .map(|(image, axes)| Grid::sample(image, pixel_size, axes))
        .collect();

    let mut counts: BTreeMap<[u8; 3], u64> = BTreeMap::new();
    for cell in grids.iter().flat_map(|g| g.cells.iter().flatten()) {
        *counts.entry(*cell).or_insert(0) += 1;
    }
    let total: u64 = counts.values().sum();
    if total == 0 {
        return Err(ModelError::Settings(
            "none of the images has an opaque pixel".to_owned(),
        ));
    }

    // Rare colours are dropped as noise, unless that would leave nothing.
    let mut kept: Vec<([u8; 3], u64)> = counts
        .iter()
        .filter(|&(_, &n)| n * 20_000 >= total * NOISE_PER_20000)
        .map(|(&rgb, &n)| (rgb, n))
        .collect();
    if kept.is_empty() {
        kept = counts.iter().map(|(&rgb, &n)| (rgb, n)).collect();
    }

    let (palette, exact) = if kept.len() <= options.colours {
        let kept_total: u64 = kept.iter().map(|&(_, n)| n).sum();
        kept.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        let palette = kept
            .iter()
            .map(|&(rgb, n)| PaletteEntry {
                rgb,
                weight: n as f64 / kept_total as f64,
            })
            .collect();
        (palette, true)
    } else {
        let colours: Vec<[u8; 3]> = kept.iter().map(|&(rgb, _)| rgb).collect();
        let weights: Vec<f64> = kept.iter().map(|&(_, n)| n as f64).collect();
        (cluster(&colours, &weights, options.colours).0, false)
    };

    let outline = find_outline(&grids, &palette);
    Ok(ArtMatch {
        pixel_size,
        palette,
        exact,
        outline,
    })
}

/// How the colour changes at each boundary of one axis.
struct Axis {
    /// Differing pixel pairs across the boundary before position `x`; entry 0 is 0.
    diffs: Vec<u64>,
    total: u64,
}

impl Axis {
    fn columns(image: &Image) -> Self {
        let (w, h) = (image.width as usize, image.height as usize);
        let mut diffs = vec![0u64; w];
        for y in 0..h {
            let row = &image.rgba[y * w * 4..(y + 1) * w * 4];
            for x in 1..w {
                if row[(x - 1) * 4..x * 4] != row[x * 4..(x + 1) * 4] {
                    diffs[x] += 1;
                }
            }
        }
        Self::new(diffs)
    }

    fn rows(image: &Image) -> Self {
        let (w, h) = (image.width as usize, image.height as usize);
        let mut diffs = vec![0u64; h];
        for y in 1..h {
            let above = &image.rgba[(y - 1) * w * 4..y * w * 4];
            let below = &image.rgba[y * w * 4..(y + 1) * w * 4];
            diffs[y] = above
                .chunks_exact(4)
                .zip(below.chunks_exact(4))
                .filter(|(a, b)| a != b)
                .count() as u64;
        }
        Self::new(diffs)
    }

    fn new(diffs: Vec<u64>) -> Self {
        let total = diffs.iter().sum();
        Self { diffs, total }
    }

    /// Whether the axis has enough boundaries to show a grid.
    fn tells(&self) -> bool {
        self.diffs.iter().filter(|&&d| d > 0).count() >= FEWEST_BOUNDARIES
    }

    /// The offset in `0..k` that holds most boundaries, and whether it holds at least
    /// nine in ten. An axis with too few boundaries fits every size.
    fn fit(&self, k: u32) -> (u32, bool) {
        let mut sums = vec![0u64; k as usize];
        for (x, d) in self.diffs.iter().enumerate() {
            sums[x % k as usize] += d;
        }
        let mut best = 0;
        for (o, &s) in sums.iter().enumerate() {
            if s > sums[best] {
                best = o;
            }
        }
        let fits = !self.tells() || sums[best] * 10 >= self.total * 9;
        (best as u32, fits)
    }
}

/// The largest size at which both axes of one image fit, or 1.
fn size_of(axes: &[Axis; 2]) -> u32 {
    if !axes[0].tells() && !axes[1].tells() {
        return 1;
    }
    (2..=LARGEST_BLOCK)
        .rev()
        .find(|&k| axes[0].fit(k).1 && axes[1].fit(k).1)
        .unwrap_or(1)
}

/// The size most images agree on; the smaller one on a tie.
fn common_size(images: &[[Axis; 2]]) -> u32 {
    let mut votes: BTreeMap<u32, usize> = BTreeMap::new();
    for axes in images {
        *votes.entry(size_of(axes)).or_insert(0) += 1;
    }
    let mut best = (1, 0);
    for (&size, &n) in &votes {
        if n > best.1 {
            best = (size, n);
        }
    }
    best.0
}

/// The opaque art pixels of one image, `None` where transparent.
struct Grid {
    width: usize,
    height: usize,
    cells: Vec<Option<[u8; 3]>>,
}

impl Grid {
    /// Samples the middle of every whole `k` by `k` block.
    fn sample(image: &Image, k: u32, axes: &[Axis; 2]) -> Self {
        let (ox, oy) = if k == 1 {
            (0, 0)
        } else {
            (axes[0].fit(k).0, axes[1].fit(k).0)
        };
        let width = image.width.saturating_sub(ox) / k;
        let height = image.height.saturating_sub(oy) / k;
        let mut cells = Vec::with_capacity(width as usize * height as usize);
        for j in 0..height {
            for i in 0..width {
                let p = image.pixel(ox + i * k + k / 2, oy + j * k + k / 2);
                cells.push((p[3] >= MIN_ALPHA).then_some([p[0], p[1], p[2]]));
            }
        }
        Self {
            width: width as usize,
            height: height as usize,
            cells,
        }
    }
}

fn luminance(rgb: [u8; 3]) -> u64 {
    u64::from(rgb[0]) * 77 + u64::from(rgb[1]) * 150 + u64::from(rgb[2]) * 29
}

/// The palette entry for a colour: the exact one, or the nearest in RGB.
fn nearest(palette: &[PaletteEntry], rgb: [u8; 3]) -> usize {
    let mut best = (0, i64::MAX);
    for (i, entry) in palette.iter().enumerate() {
        let d: i64 = (0..3)
            .map(|c| {
                let diff = i64::from(entry.rgb[c]) - i64::from(rgb[c]);
                diff * diff
            })
            .sum();
        if d < best.1 {
            best = (i, d);
        }
    }
    best.0
}

/// The darkest palette entry that is drawn as lines, if there is one: either most of it
/// is thin, or a good part is and it makes up most of the edge of the background (the
/// most used colour, and anything transparent). The second case is an outline whose
/// colour also fills dark areas.
fn find_outline(grids: &[Grid], palette: &[PaletteEntry]) -> Option<[u8; 3]> {
    let mut entry_of: BTreeMap<[u8; 3], usize> = BTreeMap::new();
    let mut count = vec![0u64; palette.len()];
    let mut thin = vec![0u64; palette.len()];
    // Pixels next to the background, by colour. The palette's first entry is the most used.
    let mut edge = vec![0u64; palette.len()];
    for grid in grids {
        let mapped: Vec<Option<usize>> = grid
            .cells
            .iter()
            .map(|cell| {
                cell.map(|rgb| *entry_of.entry(rgb).or_insert_with(|| nearest(palette, rgb)))
            })
            .collect();
        let at = |x: i64, y: i64| -> Option<usize> {
            if x < 0 || y < 0 || x >= grid.width as i64 || y >= grid.height as i64 {
                None
            } else {
                mapped[y as usize * grid.width + x as usize]
            }
        };
        for y in 0..grid.height as i64 {
            for x in 0..grid.width as i64 {
                let Some(e) = at(x, y) else { continue };
                let differs = |dx: i64, dy: i64| at(x + dx, y + dy) != Some(e);
                let across_x =
                    (differs(-1, 0) || differs(-2, 0)) && (differs(1, 0) || differs(2, 0));
                let across_y =
                    (differs(0, -1) || differs(0, -2)) && (differs(0, 1) || differs(0, 2));
                count[e] += 1;
                if across_x || across_y {
                    thin[e] += 1;
                }
                let background = |dx: i64, dy: i64| {
                    let (nx, ny) = (x + dx, y + dy);
                    let inside =
                        nx >= 0 && ny >= 0 && nx < grid.width as i64 && ny < grid.height as i64;
                    inside && matches!(at(nx, ny), None | Some(0))
                };
                if e != 0
                    && (background(-1, 0)
                        || background(1, 0)
                        || background(0, -1)
                        || background(0, 1))
                {
                    edge[e] += 1;
                }
            }
        }
    }
    let total: u64 = count.iter().sum();
    let edges: u64 = edge.iter().sum();
    let lum_sum: u64 = palette
        .iter()
        .zip(&count)
        .map(|(e, &n)| luminance(e.rgb) * n)
        .sum();
    palette
        .iter()
        .enumerate()
        .filter(|&(i, e)| {
            let lines = thin[i] * 10 >= count[i] * 6;
            let border = thin[i] * 10 >= count[i] * 3 && edge[i] * 2 > edges;
            count[i] * 100 >= total && (lines || border) && luminance(e.rgb) * total < lum_sum
        })
        .map(|(_, e)| e.rgb)
        .min_by_key(|&rgb| (luminance(rgb), rgb))
}
