//! Scene contract -> voxelized, posed parts.

use std::sync::{
    Mutex,
    atomic::{AtomicUsize, Ordering},
};

use voxelsplat_contract::{Grid, Scene, ValidationError};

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

    let worlds: Vec<Mat4> = scene
        .parts
        .iter()
        .map(|part| {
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
            world
        })
        .collect();

    // Parts voxelize independently, so workers fill per-index slots; results and the
    // first reported error (by part order) never depend on the thread count.
    let count = scene.parts.len();
    let workers = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(count)
        .max(1);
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
                    let part = &scene.parts[i];
                    let result = voxelize(&part.mesh, &scene.grid, scene.topology_mode, max_cells);
                    *slots[i].lock().unwrap() = Some(result);
                }
            });
        }
    });

    let mut parts = Vec::with_capacity(count);
    for ((part, world), slot) in scene.parts.iter().zip(worlds).zip(slots) {
        let result = slot
            .into_inner()
            .unwrap()
            .expect("every part voxelized")
            .map_err(|error| BuildError::Part {
                part_id: part.id.clone(),
                error,
            })?;
        parts.push(VoxelPart {
            id: part.id.clone(),
            role: part.role.clone(),
            role_table: part.mesh.role_table.clone(),
            strike: part.strike,
            world,
            cells: result.cells,
            filled: result.filled,
            fell_back: result.fell_back,
            report: result.report,
        });
    }
    Ok(VoxelScene {
        grid: scene.grid.clone(),
        parts,
    })
}
