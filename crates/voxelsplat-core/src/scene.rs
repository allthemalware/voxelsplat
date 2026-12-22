//! Scene contract -> voxelized, posed parts.

use std::sync::{
    Mutex,
    atomic::{AtomicUsize, Ordering},
};

use voxelsplat_contract::{Grid, Part, Scene, ValidationError};

use crate::{
    linalg::Mat4,
    topology::TopologyReport,
    voxelize::{Cell, DEFAULT_MAX_CELLS, Voxelization, VoxelizeError, voxelize},
};

#[derive(Debug, Clone, PartialEq)]
pub struct VoxelPart {
    pub id: String,
    pub role: String,
    /// Per-triangle role names referenced by `Cell::role`.
    pub role_table: Vec<String>,
    pub strike: bool,
    /// Part-local to world transform (parent chain applied).
    pub world: Mat4,
    pub cells: Vec<Cell>,
    pub filled: bool,
    pub fell_back: bool,
    pub report: TopologyReport,
}

#[derive(Debug, Clone, PartialEq)]
pub struct VoxelScene {
    pub grid: Grid,
    pub parts: Vec<VoxelPart>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum BuildError {
    Invalid(ValidationError),
    Part {
        part_id: String,
        error: VoxelizeError,
    },
}

impl std::fmt::Display for BuildError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(e) => write!(f, "{e}"),
            Self::Part { part_id, error } => write!(f, "part {part_id:?}: {error}"),
        }
    }
}

impl std::error::Error for BuildError {}

pub fn build_voxel_scene(scene: &Scene) -> Result<VoxelScene, BuildError> {
    build_voxel_scene_with_limit(scene, DEFAULT_MAX_CELLS)
}

pub fn build_voxel_scene_with_limit(
    scene: &Scene,
    max_cells: usize,
) -> Result<VoxelScene, BuildError> {
    scene.validate().map_err(BuildError::Invalid)?;
    let results = voxelize_parts(scene, max_cells);
    let mut voxelized = Vec::with_capacity(results.len());
    for (part, result) in scene.parts.iter().zip(results) {
        voxelized.push(result.map_err(|error| part_error(part, error))?);
    }
    Ok(assemble(scene, voxelized))
}

/// Builds a voxel scene like [`build_voxel_scene_with_limit`], but asks `voxelize_part`
/// for each part's voxelization, in part order on the calling thread. It must return
/// what `voxelize(&part.mesh, &scene.grid, scene.topology_mode, max_cells)` would for
/// that part; a caller can hand back a result kept from an earlier frame in which the
/// part's mesh, the grid and the topology mode were the same, so a rigid part
/// voxelizes once per animation. The first error stops the build.
pub fn build_voxel_scene_using(
    scene: &Scene,
    mut voxelize_part: impl FnMut(usize, &Part) -> Result<Voxelization, VoxelizeError>,
) -> Result<VoxelScene, BuildError> {
    scene.validate().map_err(BuildError::Invalid)?;
    let mut voxelized = Vec::with_capacity(scene.parts.len());
    for (index, part) in scene.parts.iter().enumerate() {
        voxelized.push(voxelize_part(index, part).map_err(|error| part_error(part, error))?);
    }
    Ok(assemble(scene, voxelized))
}

fn part_error(part: &Part, error: VoxelizeError) -> BuildError {
    BuildError::Part {
        part_id: part.id.clone(),
        error,
    }
}

/// Voxelizes every part. Parts are independent, so workers fill per-index slots;
/// results never depend on the thread count. With one worker, as on WebAssembly where
/// the parallelism is unknown and threads cannot start, parts run on this thread.
fn voxelize_parts(scene: &Scene, max_cells: usize) -> Vec<Result<Voxelization, VoxelizeError>> {
    let count = scene.parts.len();
    let one = |part: &Part| voxelize(&part.mesh, &scene.grid, scene.topology_mode, max_cells);
    let workers = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(count)
        .max(1);
    if workers == 1 {
        return scene.parts.iter().map(one).collect();
    }
    let next = AtomicUsize::new(0);
    let slots: Vec<Mutex<Option<Result<Voxelization, VoxelizeError>>>> =
        (0..count).map(|_| Mutex::new(None)).collect();
    std::thread::scope(|threads| {
        for _ in 0..workers {
            threads.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= count {
                        break;
                    }
                    *slots[i].lock().unwrap() = Some(one(&scene.parts[i]));
                }
            });
        }
    });
    slots
        .into_iter()
        .map(|slot| slot.into_inner().unwrap().expect("every part voxelized"))
        .collect()
}

/// Poses voxelized parts with their parent chains. `voxelized` follows part order.
fn assemble(scene: &Scene, voxelized: Vec<Voxelization>) -> VoxelScene {
    let parts = scene
        .parts
        .iter()
        .zip(voxelized)
        .map(|(part, result)| {
            let mut world = Mat4::from_f32(&part.transform);
            let mut current = part;
            while let Some(parent_id) = &current.parent_id {
                current = scene
                    .parts
                    .iter()
                    .find(|p| &p.id == parent_id)
                    .expect("validated parent");
                world = Mat4::from_f32(&current.transform).mul(&world);
            }
            VoxelPart {
                id: part.id.clone(),
                role: part.role.clone(),
                role_table: part.mesh.role_table.clone(),
                strike: part.strike,
                world,
                cells: result.cells,
                filled: result.filled,
                fell_back: result.fell_back,
                report: result.report,
            }
        })
        .collect();
    VoxelScene {
        grid: scene.grid.clone(),
        parts,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trap() -> Scene {
        serde_json::from_str(include_str!("../../../fixtures/trap.scene.json")).unwrap()
    }

    #[test]
    fn supplied_voxelizations_build_the_same_scene() {
        let scene = trap();
        let mut asked = Vec::new();
        let built = build_voxel_scene_using(&scene, |index, part| {
            asked.push(index);
            voxelize(
                &part.mesh,
                &scene.grid,
                scene.topology_mode,
                DEFAULT_MAX_CELLS,
            )
        })
        .unwrap();
        assert_eq!(built, build_voxel_scene(&scene).unwrap());
        assert_eq!(asked, (0..scene.parts.len()).collect::<Vec<_>>());
    }

    #[test]
    fn the_first_failing_part_stops_a_supplied_build() {
        let scene = trap();
        let mut asked = 0;
        let error = build_voxel_scene_using(&scene, |_, _| {
            asked += 1;
            Err(VoxelizeError::TooManyCells {
                requested: 9,
                max: 1,
            })
        })
        .unwrap_err();
        assert_eq!(asked, 1);
        assert!(matches!(error, BuildError::Part { part_id, .. } if part_id == scene.parts[0].id));
    }

    #[test]
    fn supplied_builds_validate_first() {
        let mut scene = trap();
        scene.grid.voxel_size = 0.0;
        let error = build_voxel_scene_using(&scene, |_, _| unreachable!()).unwrap_err();
        assert_eq!(
            error,
            BuildError::Invalid(ValidationError::InvalidVoxelSize)
        );
    }
}
