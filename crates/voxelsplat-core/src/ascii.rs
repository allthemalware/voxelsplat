//! ASCII texturing: a part's ink is cut into square cells and each cell is redrawn
//! as one character.
//!
//! It is the cell pipeline of a terminal video renderer: average the cell, take its
//! Rec.601 luminance `(r*77 + g*150 + b*29) >> 8`, quantize that into the ramp
//! (optionally with 4x4 Bayer dithering) and draw the ramp glyph in the cell's
//! colour. Only ink pixels change, so halos and the silhouette stay as they were.
//! Everything is integer arithmetic or exact `f64`, so output is deterministic.

use font8x8::legacy::{BASIC_LEGACY, BLOCK_LEGACY, BOX_LEGACY, LATIN_LEGACY};
use voxelsplat_contract::Ascii;

use crate::render::Image;

/// 4x4 ordered-dither matrix.
pub(crate) const BAYER4: [u8; 16] = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];

/// A braille pattern (U+2800..=U+28FF) as an 8x8 bitmap: bits 0..=7 of the code
/// point are dots 1..=8, two columns of four 2x2 dots.
fn braille(code: u32) -> [u8; 8] {
    // (column, row) of dots 1..=8.
    const DOTS: [(usize, usize); 8] = [
        (0, 0),
        (0, 1),
        (0, 2),
        (1, 0),
        (1, 1),
        (1, 2),
        (0, 3),
        (1, 3),
    ];
    let mut rows = [0u8; 8];
    for (bit, &(column, row)) in DOTS.iter().enumerate() {
        if (code - 0x2800) & (1 << bit) != 0 {
            let mask = if column == 0 {
                0b0000_0110
            } else {
                0b0110_0000
            };
            rows[row * 2] |= mask;
            rows[row * 2 + 1] |= mask;
        }
    }
    rows
}

/// 8x8 bitmap of a character, one byte per row with the lowest bit leftmost. The
/// contract only admits characters this covers; anything else is blank.
pub fn glyph(c: char) -> [u8; 8] {
    let code = c as u32;
    match code {
        0x20..=0x7E => BASIC_LEGACY[code as usize],
        0xA0..=0xFF => LATIN_LEGACY[(code - 0xA0) as usize],
        0x2500..=0x257F => BOX_LEGACY[(code - 0x2500) as usize],
        0x2580..=0x259F => BLOCK_LEGACY[(code - 0x2580) as usize],
        0x2800..=0x28FF => braille(code),
        _ => [0; 8],
    }
}

/// A glyph scaled to a `cell` x `cell` square: a pixel is set when the glyph covers
/// at least half of it. Above 8 pixels this is nearest-neighbour scaling; below, it
/// keeps each glyph's density as well as a pixel grid allows.
pub fn glyph_mask(c: char, cell: usize) -> Vec<bool> {
    let rows = glyph(c);
    // Pixel (px, py) spans glyph positions [px*8, px*8 + 8) in units of 1/cell glyph
    // pixel; count the covered ones out of 64.
    let covered = |px: usize, py: usize| {
        let mut count = 0;
        for sy in py * 8..py * 8 + 8 {
            let row = rows[sy / cell];
            for sx in px * 8..px * 8 + 8 {
                count += usize::from(row & (1 << (sx / cell)) != 0);
            }
        }
        count
    };
    (0..cell * cell)
        .map(|i| covered(i % cell, i / cell) >= 32)
        .collect()
}

/// Redraws the ink of `image` as characters. `ink` marks the ink pixels (row-major,
/// one per pixel), `anchor` is the pixel corner of cell (0, 0) and `cell` the side
/// of a cell in pixels.
pub fn apply(image: &mut Image, ink: &[bool], anchor: [i64; 2], cell: u32, ascii: &Ascii) {
    let ramp: Vec<char> = ascii.chars.chars().collect();
    let levels = ramp.len().saturating_sub(1) as u32;
    if levels == 0 || cell == 0 {
        return;
    }
    let (width, height) = (i64::from(image.width), i64::from(image.height));
    let size = i64::from(cell);
    let mut masks: Vec<Option<Vec<bool>>> = vec![None; ramp.len()];
    let shade = ascii.background_shade.clamp(0.0, 1.0);

    let first = |a: i64| (0 - a).div_euclid(size);
    let last = |a: i64, extent: i64| (extent - 1 - a).div_euclid(size);
    for cy in first(anchor[1])..=last(anchor[1], height) {
        for cx in first(anchor[0])..=last(anchor[0], width) {
            let (x0, y0) = (anchor[0] + cx * size, anchor[1] + cy * size);
            let xs = x0.max(0)..(x0 + size).min(width);
            let ys = y0.max(0)..(y0 + size).min(height);

            let mut sum = [0u64; 3];
            let mut count = 0u64;
            for y in ys.clone() {
                for x in xs.clone() {
                    let at = (y * width + x) as usize;
                    if ink[at] {
                        let px = &image.rgba[at * 4..at * 4 + 3];
                        for k in 0..3 {
                            sum[k] += u64::from(px[k]);
                        }
                        count += 1;
                    }
                }
            }
            if count == 0 {
                continue;
            }
            let colour = sum.map(|s| ((s + count / 2) / count) as u8);
            let [r, g, b] = colour.map(u32::from);
            let luma = (r * 77 + g * 150 + b * 29) >> 8;
            let index = if ascii.dither {
                let step = BAYER4[(cy.rem_euclid(4) * 4 + cx.rem_euclid(4)) as usize];
                let offset = (f64::from(step) + 0.5) / 16.0 - 0.5;
                let t = f64::from(luma) * f64::from(levels) / 255.0 + offset;
                t.round_ties_even().clamp(0.0, f64::from(levels)) as usize
            } else {
                ((luma * levels + 127) / 255) as usize
            };
            let mask = masks[index].get_or_insert_with(|| glyph_mask(ramp[index], cell as usize));
            let background =
                colour.map(|c| (f64::from(c) * shade + 0.5).floor().clamp(0.0, 255.0) as u8);

            for y in ys.clone() {
                for x in xs.clone() {
                    let at = (y * width + x) as usize;
                    if !ink[at] {
                        continue;
                    }
                    let local = ((y - y0) * size + (x - x0)) as usize;
                    let px = &mut image.rgba[at * 4..at * 4 + 4];
                    if mask[local] {
                        px.copy_from_slice(&[colour[0], colour[1], colour[2], 255]);
                    } else if ascii.background {
                        px.copy_from_slice(&[background[0], background[1], background[2], 255]);
                    } else {
                        px.copy_from_slice(&[0, 0, 0, 0]);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use voxelsplat_contract::ascii_char_supported;

    #[test]
    fn every_supported_character_has_a_glyph_and_space_is_blank() {
        assert_eq!(glyph(' '), [0; 8]);
        for code in (0x21..=0x7E).chain(0x2588..=0x2588).chain(0x2801..=0x28FF) {
            let c = char::from_u32(code).unwrap();
            assert!(ascii_char_supported(c));
            assert_ne!(glyph(c), [0; 8], "{c:?} has no glyph");
        }
        assert!(glyph('\u{28FF}').iter().all(|&row| row == 0b0110_0110));
    }

    #[test]
    fn masks_keep_full_and_empty_glyphs_at_every_size() {
        for cell in [1, 2, 3, 5, 8, 13, 24] {
            assert!(
                glyph_mask('\u{2588}', cell).iter().all(|&on| on),
                "full block, {cell}"
            );
            assert!(glyph_mask(' ', cell).iter().all(|&on| !on), "space, {cell}");
        }
        // At 8 pixels a mask is the bitmap itself.
        let at = glyph_mask('A', 8);
        let rows = glyph('A');
        for (i, &on) in at.iter().enumerate() {
            assert_eq!(on, rows[i / 8] & (1 << (i % 8)) != 0);
        }
        // Denser glyphs keep more pixels when shrunk.
        let lit = |c| glyph_mask(c, 2).iter().filter(|&&on| on).count();
        assert!(lit('@') >= lit('.'));
    }

    fn solid(width: u32, height: u32, colour: [u8; 3]) -> (Image, Vec<bool>) {
        let mut image = Image::new(width, height);
        image.fill_rect(0, 0, width, height, colour);
        (image, vec![true; (width * height) as usize])
    }

    #[test]
    fn brightness_picks_the_character_and_background_fills_the_rest() {
        let ascii = Ascii {
            chars: " \u{2588}".to_owned(),
            ..Ascii::default()
        };
        // Bright cells become the full block; dark cells the blank, which is transparent
        // without a background and shaded with one.
        let (mut bright, ink) = solid(8, 8, [250, 250, 250]);
        let before = bright.clone();
        apply(&mut bright, &ink, [0, 0], 4, &ascii);
        assert_eq!(bright, before);

        let (mut dark, ink) = solid(8, 8, [20, 20, 20]);
        apply(&mut dark, &ink, [0, 0], 4, &ascii);
        assert!(dark.rgba.chunks_exact(4).all(|p| p[3] == 0));

        let (mut dark, ink) = solid(8, 8, [20, 20, 20]);
        let shaded = Ascii {
            background: true,
            background_shade: 0.5,
            ..ascii
        };
        apply(&mut dark, &ink, [0, 0], 4, &shaded);
        assert!(dark.rgba.chunks_exact(4).all(|p| p == [10, 10, 10, 255]));
    }

    #[test]
    fn only_ink_changes_and_cells_follow_the_anchor() {
        let ascii = Ascii {
            background: true,
            ..Ascii::default()
        };
        let mut image = Image::new(12, 12);
        image.fill_rect(0, 0, 12, 12, [40, 30, 20]); // halo everywhere
        image.fill_rect(2, 2, 8, 8, [200, 120, 60]); // ink inside
        let ink: Vec<bool> = (0..144)
            .map(|i| (2..10).contains(&(i % 12)) && (2..10).contains(&(i / 12)))
            .collect();
        let mut out = image.clone();
        apply(&mut out, &ink, [2, 2], 4, &ascii);
        for (i, (a, b)) in image
            .rgba
            .chunks_exact(4)
            .zip(out.rgba.chunks_exact(4))
            .enumerate()
        {
            if !ink[i] {
                assert_eq!(a, b, "halo pixel {i} changed");
            }
        }
        assert_ne!(image, out);

        // Moving the picture and its anchor by whole cells moves the result exactly.
        let mut shifted = Image::new(12, 12);
        shifted.fill_rect(0, 0, 12, 12, [40, 30, 20]);
        shifted.fill_rect(2, 2, 8, 8, [200, 120, 60]);
        let mut moved = shifted.clone();
        apply(&mut moved, &ink, [-2, -2], 4, &ascii);
        assert_eq!(
            moved, out,
            "the same cells relative to the ink give the same result"
        );
    }

    #[test]
    fn dithering_is_fixed_to_the_cell_grid() {
        let ascii = Ascii {
            dither: true,
            background: true,
            ..Ascii::default()
        };
        let (mut a, ink) = solid(16, 16, [128, 128, 128]);
        let (mut b, _) = solid(16, 16, [128, 128, 128]);
        apply(&mut a, &ink, [0, 0], 4, &ascii);
        apply(&mut b, &ink, [0, 0], 4, &ascii);
        assert_eq!(a, b);
        // A flat grey dithers to more than one character.
        let cells: std::collections::BTreeSet<Vec<u8>> = (0..4)
            .map(|c| {
                (0..4)
                    .flat_map(|row| {
                        let at = (row * 16 + c * 4) * 4;
                        a.rgba[at..at + 16].to_vec()
                    })
                    .collect()
            })
            .collect();
        assert!(cells.len() > 1);
    }
}
