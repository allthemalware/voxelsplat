//! Deterministic, Blender-independent pre-render primitives.

use voxelsplat_contract::Grid;

pub mod ascii;
pub mod batch;
pub mod camera;
pub mod linalg;
pub mod lock;
pub mod looks;
pub mod palette;
pub mod png_io;
pub mod relight;
pub mod render;
pub mod sat;
pub mod scene;
pub mod topology;
pub mod voxelize;

pub use relight::{RelightLight, RelightSetup, relight};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Ord, PartialOrd)]
pub struct GridCoord {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuantizationError {
    NonFinitePosition,
    OutOfRange,
}

/// Converts a scene position into the cell containing it.
///
/// The contract defines the grid origin as the minimum corner of cell [0, 0, 0].
pub fn quantize_position(grid: &Grid, position: [f32; 3]) -> Result<GridCoord, QuantizationError> {
    let coordinates = position
        .into_iter()
        .zip(grid.origin)
        .map(|(position, origin)| {
            let coordinate = (position - origin) / grid.voxel_size;
            if !coordinate.is_finite() {
                return Err(QuantizationError::NonFinitePosition);
            }
            let floored = coordinate.floor();
            if floored < i32::MIN as f32 || floored > i32::MAX as f32 {
                return Err(QuantizationError::OutOfRange);
            }
            Ok(floored as i32)
        })
        .collect::<Result<Vec<_>, _>>()?;

    Ok(GridCoord {
        x: coordinates[0],
        y: coordinates[1],
        z: coordinates[2],
    })
}

/// Returns a stable FNV-1a-derived value in `[0.0, 1.0]`.
///
/// The byte sequence is explicit so results do not depend on Rust's randomized
/// hashers, architecture word size, or parallel execution order.
pub fn speckle(part_id: &str, cell: GridCoord, seed: u32) -> f32 {
    let mut hash = 0x811c_9dc5_u32;

    for byte in part_id
        .as_bytes()
        .iter()
        .copied()
        .chain([0xff])
        .chain(cell.x.to_le_bytes())
        .chain(cell.y.to_le_bytes())
        .chain(cell.z.to_le_bytes())
        .chain(seed.to_le_bytes())
    {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }

    hash as f32 / u32::MAX as f32
}

/// The speckle of Gorecraft, the game this look comes from: a 32-bit mixer over
/// the cell coordinates and the part's index in the rig. Returns `[0.0, 1.0]`.
pub fn speckle_gorecraft(cell: GridCoord, part_index: u32) -> f32 {
    let mut value = 2_166_136_261_u32;
    for coordinate in [cell.x as u32, cell.y as u32, cell.z as u32, part_index] {
        value ^= coordinate;
        value = (value ^ (value >> 16)).wrapping_mul(73_244_475);
        value = (value ^ (value >> 16)).wrapping_mul(73_244_475);
        value ^= value >> 16;
    }
    (f64::from(value) / 4_294_967_295.0) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid() -> Grid {
        Grid {
            origin: [0.0, 0.0, 0.0],
            voxel_size: 0.5,
            seed: 123,
        }
    }

    #[test]
    fn quantization_uses_floor_with_an_explicit_origin() {
        assert_eq!(
            quantize_position(&grid(), [-0.01, 0.5, 0.999]),
            Ok(GridCoord { x: -1, y: 1, z: 1 })
        );
    }

    #[test]
    fn gorecraft_speckle_matches_the_reference_vectors() {
        // Vectors computed by running the game's own integer implementation.
        let cases = [
            ((0, 0, 0), 0, 2_734_687_253_u32),
            ((3, -2, 7), 1, 2_445_741_279),
            ((-1, 5, 2), 4, 1_250_139_508),
        ];
        for ((x, y, z), part, raw) in cases {
            let got = speckle_gorecraft(GridCoord { x, y, z }, part);
            assert_eq!(got, (f64::from(raw) / 4_294_967_295.0) as f32);
        }
    }

    #[test]
    fn speckle_is_stable_and_sensitive_to_its_identity_inputs() {
        let cell = GridCoord { x: 2, y: -3, z: 4 };
        let value = speckle("ram", cell, 123);

        assert_eq!(value, speckle("ram", cell, 123));
        assert_ne!(value, speckle("base", cell, 123));
        assert_ne!(value, speckle("ram", cell, 124));
        assert!((0.0..=1.0).contains(&value));
    }
}
