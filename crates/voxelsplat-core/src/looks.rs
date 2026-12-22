//! Material looks: which cells of a part take a light or dark fleck.
//!
//! Every pattern is a pure integer function of the part-local cell, the part, the
//! look's seed and its fields, so it stays fixed to the part as it moves and is the
//! same on every platform.

use voxelsplat_contract::{LookPattern, MaterialLook};

use crate::{GridCoord, linalg::Vec3};

/// What a look makes of one cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fleck {
    Base,
    Light,
    Dark,
}

/// Mixes integers into one well-spread word (the rounds of the Gorecraft speckle).
pub fn mix(values: &[u32]) -> u32 {
    let mut value = 2_166_136_261_u32;
    for &v in values {
        value ^= v;
        value = (value ^ (value >> 16)).wrapping_mul(73_244_475);
        value = (value ^ (value >> 16)).wrapping_mul(73_244_475);
        value ^= value >> 16;
    }
    value
}

/// FNV-1a of a part ID: a salt that follows the part, not its place in the scene.
pub fn part_salt(part_id: &str) -> u32 {
    let mut hash = 0x811c_9dc5_u32;
    for byte in part_id.bytes() {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    hash
}

/// A hashed share in `[0, 1)`.
fn share(h: u32) -> f64 {
    f64::from(h) / 4_294_967_296.0
}

fn shared_fleck(value: f64, light: f64, dark: f64) -> Fleck {
    if value < light {
        Fleck::Light
    } else if value > 1.0 - dark {
        Fleck::Dark
    } else {
        Fleck::Base
    }
}

/// Floor division and remainder, correct for negative cells.
fn split(c: i32, by: u32) -> (i64, u32) {
    let by = i64::from(by.max(1));
    (
        i64::from(c).div_euclid(by),
        i64::from(c).rem_euclid(by) as u32,
    )
}

/// The axis a cell's face is perpendicular to: its normal's largest component, with
/// ties to the lowest axis.
fn face_axis(normal: Vec3) -> usize {
    let a = normal.map(f64::abs);
    if a[0] >= a[1] && a[0] >= a[2] {
        0
    } else if a[1] >= a[2] {
        1
    } else {
        2
    }
}

/// The two part-space axes lying in a face, lowest first.
fn face_plane(axis: usize) -> [usize; 2] {
    match axis {
        0 => [1, 2],
        1 => [0, 2],
        _ => [0, 1],
    }
}

/// Where a pattern starts along an axis: the seed shifts it, and seed 0 keeps it at 0.
fn phase(seed: u32, salt: u32, k: u32, period: u32) -> i64 {
    if seed == 0 || period <= 1 {
        0
    } else {
        i64::from(mix(&[seed, salt, k]) % period)
    }
}

/// The look a built-in name stands for, with scales that suit it.
pub fn builtin(name: &str) -> Option<MaterialLook> {
    let (pattern, scale) = match name {
        "flecks" => (LookPattern::Flecks, [1, 1, 1]),
        "none" => (LookPattern::None, [1, 1, 1]),
        "grain" => (LookPattern::Grain, [1, 1, 1]),
        "strata" => (LookPattern::Strata, [1, 1, 2]),
        "plates" => (LookPattern::Plates, [4, 4, 4]),
        "mottle" => (LookPattern::Mottle, [3, 3, 3]),
        "hatch" => (LookPattern::Hatch, [3, 3, 3]),
        _ => return None,
    };
    Some(MaterialLook {
        pattern,
        scale,
        ..MaterialLook::default()
    })
}

/// Classifies a cell by the non-`flecks` patterns. `light` and `dark` are the shares
/// the look resolved against the scene's `look`.
pub fn classify(
    look: &MaterialLook,
    light: f64,
    dark: f64,
    cell: GridCoord,
    normal: Vec3,
    salt: u32,
) -> Fleck {
    let c = [cell.x, cell.y, cell.z];
    let scale = look.scale;
    let seed = look.seed;
    let face = face_axis(normal);
    let [u, v] = face_plane(face);
    match look.pattern {
        // Flecks come from the speckle hash, which the renderer owns.
        LookPattern::Flecks | LookPattern::None => Fleck::Base,
        LookPattern::Grain => {
            let a = look.axis.index();
            let [p, q] = face_plane(a);
            let (up, _) = split(c[p], scale[p]);
            let (uq, _) = split(c[q], scale[q]);
            // Streaks run 4 * scale cells along the axis, broken at hashed offsets.
            let run = scale[a].saturating_mul(4);
            let offset = mix(&[seed, salt, up as u32, uq as u32, 1]) % run;
            let (segment, _) = split(c[a].wrapping_add(offset as i32), run);
            let h = mix(&[seed, salt, up as u32, uq as u32, segment as u32]);
            shared_fleck(share(h), light, dark)
        }
        LookPattern::Strata => {
            let a = look.axis.index();
            let (layer, _) = split(c[a], scale[a]);
            shared_fleck(share(mix(&[seed, salt, layer as u32, 2])), light, dark)
        }
        LookPattern::Plates => {
            let seam = |k: usize| {
                let size = scale[k];
                if size < 2 {
                    return false;
                }
                let shifted = i64::from(c[k]) - phase(seed, salt, k as u32, size);
                shifted.rem_euclid(i64::from(size)) == 0
            };
            match (seam(u), seam(v)) {
                (true, true) => Fleck::Light,
                (false, false) => Fleck::Base,
                _ => Fleck::Dark,
            }
        }
        LookPattern::Mottle => {
            let b = [0, 1, 2].map(|k| split(c[k], scale[k]).0 as u32);
            shared_fleck(share(mix(&[seed, salt, b[0], b[1], b[2], 3])), light, dark)
        }
        LookPattern::Hatch => {
            let period = scale[0];
            let sum = i64::from(c[u]) + i64::from(c[v]) - phase(seed, salt, 0, period);
            if sum.rem_euclid(i64::from(period)) == 0 {
                Fleck::Dark
            } else {
                Fleck::Base
            }
        }
        LookPattern::Tile => {
            let Some(tile) = &look.tile else {
                return Fleck::Base;
            };
            let [w, h] = tile.size;
            let tu = split(c[u], scale[u]).0 - phase(seed, salt, 0, w);
            let tv = split(c[v], scale[v]).0 - phase(seed, salt, 1, h);
            let (tu, tv) = (tu.rem_euclid(i64::from(w)), tv.rem_euclid(i64::from(h)));
            match tile.values[(tv * i64::from(w) + tu) as usize] {
                1 => Fleck::Light,
                2 => Fleck::Dark,
                _ => Fleck::Base,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use voxelsplat_contract::LookAxis;

    fn look(pattern: LookPattern) -> MaterialLook {
        MaterialLook {
            pattern,
            scale: [4, 4, 4],
            ..MaterialLook::default()
        }
    }

    #[test]
    fn plates_have_seams_and_corner_rivets() {
        let l = look(LookPattern::Plates);
        let top = [0.0, 0.0, 1.0];
        let at = |x, y| classify(&l, 0.1, 0.1, GridCoord { x, y, z: 3 }, top, 5);
        assert_eq!(at(0, 0), Fleck::Light);
        assert_eq!(at(4, -8), Fleck::Light);
        assert_eq!(at(1, 0), Fleck::Dark);
        assert_eq!(at(0, 3), Fleck::Dark);
        assert_eq!(at(1, 1), Fleck::Base);
        assert_eq!(at(-3, 2), Fleck::Base);
    }

    #[test]
    fn hatch_runs_diagonally_and_seeds_move_it() {
        let mut l = look(LookPattern::Hatch);
        let top = [0.0, 0.0, 1.0];
        let line = |l: &MaterialLook, x, y| {
            classify(l, 0.1, 0.1, GridCoord { x, y, z: 0 }, top, 1) == Fleck::Dark
        };
        assert!(line(&l, 0, 0) && line(&l, 1, 3) && line(&l, -2, 6));
        assert!(!line(&l, 1, 0));
        l.seed = 9;
        let shifted: Vec<bool> = (0..4).map(|x| line(&l, x, 0)).collect();
        assert_eq!(shifted.iter().filter(|&&b| b).count(), 1);
        assert!(!shifted[0] || phase(9, 1, 0, 4) == 0);
    }

    #[test]
    fn grain_streaks_follow_the_axis_and_strata_layer_across_it() {
        let mut grain = look(LookPattern::Grain);
        grain.axis = LookAxis::X;
        let n = [0.0, 0.0, 1.0];
        // Inside one run along x the streak keeps its class.
        let class = |x| classify(&grain, 0.3, 0.3, GridCoord { x, y: 5, z: 2 }, n, 2);
        let runs: Vec<Fleck> = (0..64).map(class).collect();
        let changes = runs.windows(2).filter(|w| w[0] != w[1]).count();
        assert!(changes < 16, "{changes}");

        let mut strata = look(LookPattern::Strata);
        strata.axis = LookAxis::Z;
        let layer = |x, y, z| classify(&strata, 0.4, 0.4, GridCoord { x, y, z }, n, 2);
        assert_eq!(layer(0, 0, 4), layer(9, -3, 7));
    }

    #[test]
    fn tiles_wrap_with_negative_cells() {
        let mut l = look(LookPattern::Tile);
        l.scale = [1; 3];
        l.tile = Some(voxelsplat_contract::LookTile {
            size: [2, 2],
            values: vec![0, 1, 2, 0],
        });
        let top = [0.0, 0.0, 1.0];
        let at = |x, y| classify(&l, 0.1, 0.1, GridCoord { x, y, z: 0 }, top, 0);
        assert_eq!(at(1, 0), Fleck::Light);
        assert_eq!(at(0, 1), Fleck::Dark);
        assert_eq!(at(-1, 0), Fleck::Light);
        assert_eq!(at(-2, -1), Fleck::Dark);
    }
}
