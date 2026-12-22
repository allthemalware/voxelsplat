//! Mesh -> sparse exposed-cell list. Geometry is voxelized in part-local space.
//!
//! Cell membership is half-open: a point belongs to `floor((p - origin) / size)`.
//! The overlap box of a cell is closed on its minimum side and shrunk by a tiny
//! epsilon on its maximum side so shared faces are not double-counted.

use voxelsplat_contract::{Grid, TopologyMode, TriMesh};

use crate::{
    GridCoord,
    linalg::{Vec3, normalize},
    sat::triangle_box_overlap,
    topology::{TopologyReport, analyze},
};

pub const DEFAULT_MAX_CELLS: usize = 1 << 25;
const MAX_SPAN: f64 = 1.0e9;

#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    pub coord: GridCoord,
    /// Unit normal in part-local space derived from which faces are exposed.
    pub normal: Vec3,
    /// True for thin features exposed on both sides; the renderer picks the camera-facing side.
    pub two_sided: bool,
    /// 0 = the part's role, `k > 0` = `role_table[k - 1]`. The lowest-index triangle wins ties.
    pub role: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Voxelization {
    /// Exposed cells sorted by `(x, y, z)`.
    pub cells: Vec<Cell>,
    pub occupied: usize,
    pub filled: bool,
    pub fell_back: bool,
    pub report: TopologyReport,
}

#[derive(Debug, Clone, PartialEq)]
pub enum VoxelizeError {
    TopologyRejected(TopologyReport),
    TooManyCells { requested: u64, max: usize },
}

impl std::fmt::Display for VoxelizeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TopologyRejected(r) => write!(
                f,
                "mesh is not a closed manifold ({} open edge(s), {} non-manifold edge(s)); \
                 fix the mesh or use topology_mode \"surface\" or \"solid_fallback\"",
                r.open_edges, r.non_manifold_edges
            ),
            Self::TooManyCells { requested, max } => write!(
                f,
                "mesh spans {requested} grid cells, exceeding the limit of {max}; use a larger voxel_size"
            ),
        }
    }
}

impl std::error::Error for VoxelizeError {}

pub fn voxelize(
    mesh: &TriMesh,
    grid: &Grid,
    mode: TopologyMode,
    max_cells: usize,
) -> Result<Voxelization, VoxelizeError> {
    let report = analyze(mesh);
    let want_solid = mode != TopologyMode::Surface;
    let filled = want_solid && report.is_solid_safe();
    if mode == TopologyMode::SolidRequired && !filled {
        return Err(VoxelizeError::TopologyRejected(report));
    }
    let fell_back = want_solid && !filled;

    let size = f64::from(grid.voxel_size);
    let origin = grid.origin.map(f64::from);
    let verts: Vec<Vec3> = mesh
        .positions
        .chunks_exact(3)
        .map(|p| [0, 1, 2].map(|k| f64::from(p[k]) - origin[k]))
        .collect();

    if verts.is_empty() || mesh.triangles.is_empty() {
        return Ok(Voxelization {
            cells: Vec::new(),
            occupied: 0,
            filled,
            fell_back,
            report,
        });
    }

    let mut lo = [i64::MAX; 3];
    let mut hi = [i64::MIN; 3];
    for v in &verts {
        for k in 0..3 {
            let c = (v[k] / size).floor();
            if c.abs() > MAX_SPAN {
                return Err(VoxelizeError::TooManyCells {
                    requested: u64::MAX,
                    max: max_cells,
                });
            }
            lo[k] = lo[k].min(c as i64);
            hi[k] = hi[k].max(c as i64);
        }
    }
    // One empty margin cell on every side lets the outside flood reach everything.
    let dims = [0, 1, 2].map(|k| (hi[k] - lo[k] + 3) as u64);
    let requested = dims[0].saturating_mul(dims[1]).saturating_mul(dims[2]);
    if requested > max_cells as u64 {
        return Err(VoxelizeError::TooManyCells {
            requested,
            max: max_cells,
        });
    }
    let (nx, ny, nz) = (dims[0] as usize, dims[1] as usize, dims[2] as usize);
    let index = |x: usize, y: usize, z: usize| x + nx * (y + ny * z);

    const EMPTY: u8 = 0;
    const SHELL: u8 = 1;
    const OUTSIDE: u8 = 2;
    let mut state = vec![EMPTY; nx * ny * nz];
    let mut roles = vec![0u32; nx * ny * nz];

    // Cells are half-open: a triangle on the plane between two cells belongs to the
    // upper one. The test box is the cell moved down by `delta`, far above rounding
    // error, so a face lying exactly on a grid plane hits the cell above it wherever it
    // sits; building the box from a rounded centre and half-size let such faces miss.
    let delta = size * 1.0e-9;
    let half = [size / 2.0; 3];
    for (tri_index, tri) in mesh.triangles.chunks_exact(3).enumerate() {
        let v = [
            verts[tri[0] as usize],
            verts[tri[1] as usize],
            verts[tri[2] as usize],
        ];
        let mut tlo = [0i64; 3];
        let mut thi = [0i64; 3];
        for k in 0..3 {
            tlo[k] = (v[0][k].min(v[1][k]).min(v[2][k]) / size).floor() as i64;
            thi[k] = (v[0][k].max(v[1][k]).max(v[2][k]) / size).floor() as i64;
        }
        for cz in tlo[2]..=thi[2] {
            for cy in tlo[1]..=thi[1] {
                for cx in tlo[0]..=thi[0] {
                    let center = [
                        cx as f64 * size + half[0] - delta,
                        cy as f64 * size + half[1] - delta,
                        cz as f64 * size + half[2] - delta,
                    ];
                    if triangle_box_overlap(center, half, v) {
                        let i = index(
                            (cx - lo[0] + 1) as usize,
                            (cy - lo[1] + 1) as usize,
                            (cz - lo[2] + 1) as usize,
                        );
                        if state[i] != SHELL {
                            state[i] = SHELL;
                            roles[i] = mesh.triangle_roles.get(tri_index).copied().unwrap_or(0);
                        }
                    }
                }
            }
        }
    }

    if filled {
        let mut stack = vec![0usize];
        state[0] = OUTSIDE;
        while let Some(i) = stack.pop() {
            let (x, y, z) = (i % nx, (i / nx) % ny, i / (nx * ny));
            let mut visit = |n: usize| {
                if state[n] == EMPTY {
                    state[n] = OUTSIDE;
                    stack.push(n);
                }
            };
            if x > 0 {
                visit(i - 1);
            }
            if x + 1 < nx {
                visit(i + 1);
            }
            if y > 0 {
                visit(i - nx);
            }
            if y + 1 < ny {
                visit(i + nx);
            }
            if z > 0 {
                visit(i - nx * ny);
            }
            if z + 1 < nz {
                visit(i + nx * ny);
            }
        }
    }

    let solid = |i: usize| {
        if filled {
            state[i] != OUTSIDE
        } else {
            state[i] == SHELL
        }
    };

    let mut cells = Vec::new();
    let mut occupied = 0;
    for x in 1..nx - 1 {
        for y in 1..ny - 1 {
            for z in 1..nz - 1 {
                let i = index(x, y, z);
                if !solid(i) {
                    continue;
                }
                occupied += 1;
                let neighbors = [
                    (index(x + 1, y, z), 0, 1.0),
                    (index(x - 1, y, z), 0, -1.0),
                    (index(x, y + 1, z), 1, 1.0),
                    (index(x, y - 1, z), 1, -1.0),
                    (index(x, y, z + 1), 2, 1.0),
                    (index(x, y, z - 1), 2, -1.0),
                ];
                let mut sum = [0.0; 3];
                let mut both = [false; 3];
                let mut any = false;
                for (n, axis, sign) in neighbors {
                    if !solid(n) {
                        sum[axis] += sign;
                        any = true;
                    }
                }
                if !any {
                    continue;
                }
                for (axis, flag) in both.iter_mut().enumerate() {
                    *flag = neighbors
                        .iter()
                        .filter(|(n, a, _)| *a == axis && !solid(*n))
                        .count()
                        == 2;
                }
                let (normal, two_sided) = match normalize(sum) {
                    Some(n) => (n, false),
                    None => {
                        let axis = [2, 1, 0].into_iter().find(|&a| both[a]).unwrap_or(2);
                        let mut n = [0.0; 3];
                        n[axis] = 1.0;
                        (n, true)
                    }
                };
                cells.push(Cell {
                    coord: GridCoord {
                        x: (x as i64 - 1 + lo[0]) as i32,
                        y: (y as i64 - 1 + lo[1]) as i32,
                        z: (z as i64 - 1 + lo[2]) as i32,
                    },
                    normal,
                    two_sided,
                    role: roles[i],
                });
            }
        }
    }

    Ok(Voxelization {
        cells,
        occupied,
        filled,
        fell_back,
        report,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(size: f32) -> Grid {
        Grid {
            origin: [0.0; 3],
            voxel_size: size,
            seed: 0,
        }
    }

    fn cube(min: f32, max: f32) -> TriMesh {
        let (a, b) = (min, max);
        TriMesh {
            positions: vec![
                a, a, a, b, a, a, b, b, a, a, b, a, a, a, b, b, a, b, b, b, b, a, b, b,
            ],
            triangles: vec![
                0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 3, 7, 6, 3, 6, 2, 0, 4, 7, 0,
                7, 3, 1, 2, 6, 1, 6, 5,
            ],
            ..TriMesh::default()
        }
    }

    #[test]
    fn unit_cube_fills_to_27_cells_with_26_exposed() {
        let v = voxelize(
            &cube(0.0, 1.0),
            &grid(0.5),
            TopologyMode::SolidRequired,
            DEFAULT_MAX_CELLS,
        )
        .unwrap();
        assert!(v.filled && !v.fell_back);
        assert_eq!(v.occupied, 27);
        assert_eq!(v.cells.len(), 26);
        let mut sorted = v.cells.clone();
        sorted.sort_by_key(|c| c.coord);
        assert_eq!(sorted, v.cells);
    }

    #[test]
    fn grid_aligned_boxes_keep_every_face_wherever_they_sit() {
        // A box whose faces all lie on grid planes, at many offsets: always solid, with
        // every face exposed (n^3 - (n - 2)^3 cells for n cells a side).
        for offset in [0.0_f32, 2.0, 3.25, 11.0, 12.25, 37.5, -5.0, 101.0] {
            let mut mesh = cube(0.0, 1.25);
            for p in mesh.positions.iter_mut() {
                *p += offset;
            }
            let v = voxelize(
                &mesh,
                &grid(1.0 / 16.0),
                TopologyMode::SolidRequired,
                DEFAULT_MAX_CELLS,
            )
            .unwrap();
            let n = 21; // 20 cells plus the layer the upper faces fall in
            assert_eq!(v.occupied, n * n * n, "offset {offset}");
            assert_eq!(v.cells.len(), n * n * n - (n - 2).pow(3), "offset {offset}");
        }
    }

    #[test]
    fn surface_mode_returns_only_the_shell() {
        let v = voxelize(
            &cube(0.0, 1.0),
            &grid(0.25),
            TopologyMode::Surface,
            DEFAULT_MAX_CELLS,
        )
        .unwrap();
        // 5x5x5 block minus its 3x3x3 core.
        assert_eq!(v.cells.len(), 125 - 27);
        assert!(!v.filled);
    }

    #[test]
    fn face_normals_point_outward() {
        let v = voxelize(
            &cube(0.0, 1.0),
            &grid(0.25),
            TopologyMode::SolidRequired,
            DEFAULT_MAX_CELLS,
        )
        .unwrap();
        let top = v
            .cells
            .iter()
            .find(|c| c.coord == GridCoord { x: 2, y: 2, z: 4 })
            .unwrap();
        assert_eq!(top.normal, [0.0, 0.0, 1.0]);
        let corner = v
            .cells
            .iter()
            .find(|c| c.coord == GridCoord { x: 0, y: 0, z: 0 })
            .unwrap();
        assert!(corner.normal.iter().all(|n| *n < 0.0));
    }

    #[test]
    fn inverted_winding_still_fills() {
        let mut mesh = cube(0.0, 1.0);
        for tri in mesh.triangles.chunks_exact_mut(3) {
            tri.swap(1, 2);
        }
        let v = voxelize(
            &mesh,
            &grid(0.5),
            TopologyMode::SolidRequired,
            DEFAULT_MAX_CELLS,
        )
        .unwrap();
        assert_eq!(v.occupied, 27);
    }

    #[test]
    fn open_mesh_is_rejected_or_falls_back() {
        let mut mesh = cube(0.0, 1.0);
        mesh.triangles.truncate(30);
        assert!(matches!(
            voxelize(
                &mesh,
                &grid(0.25),
                TopologyMode::SolidRequired,
                DEFAULT_MAX_CELLS
            ),
            Err(VoxelizeError::TopologyRejected(_))
        ));
        let v = voxelize(
            &mesh,
            &grid(0.25),
            TopologyMode::SolidFallback,
            DEFAULT_MAX_CELLS,
        )
        .unwrap();
        assert!(v.fell_back && !v.filled);
    }

    #[test]
    fn triangle_roles_reach_the_cells_they_cover() {
        let mut mesh = cube(0.0, 1.0);
        mesh.role_table = vec!["rust".to_owned()];
        mesh.triangle_roles = vec![0; 12];
        mesh.triangle_roles[2] = 1;
        mesh.triangle_roles[3] = 1;
        let v = voxelize(
            &mesh,
            &grid(0.25),
            TopologyMode::SolidRequired,
            DEFAULT_MAX_CELLS,
        )
        .unwrap();
        let role_at = |x, y, z| {
            v.cells
                .iter()
                .find(|c| c.coord == GridCoord { x, y, z })
                .unwrap()
                .role
        };
        assert_eq!(role_at(2, 2, 4), 1);
        assert_eq!(role_at(2, 2, 0), 0);
        assert_eq!(role_at(0, 2, 2), 0);
    }

    #[test]
    fn thin_plane_cells_are_two_sided() {
        let mesh = TriMesh {
            positions: vec![0.0, 0.0, 0.1, 1.0, 0.0, 0.1, 1.0, 1.0, 0.1, 0.0, 1.0, 0.1],
            triangles: vec![0, 1, 2, 0, 2, 3],
            ..TriMesh::default()
        };
        let v = voxelize(&mesh, &grid(0.25), TopologyMode::Surface, DEFAULT_MAX_CELLS).unwrap();
        assert!(!v.cells.is_empty());
        let interior: Vec<_> = v
            .cells
            .iter()
            .filter(|c| (1..=3).contains(&c.coord.x) && (1..=3).contains(&c.coord.y))
            .collect();
        assert_eq!(interior.len(), 9);
        assert!(
            interior
                .iter()
                .all(|c| c.two_sided && c.normal == [0.0, 0.0, 1.0])
        );
    }

    #[test]
    fn size_limit_is_enforced() {
        let err =
            voxelize(&cube(0.0, 100.0), &grid(0.01), TopologyMode::Surface, 1000).unwrap_err();
        assert!(matches!(err, VoxelizeError::TooManyCells { .. }));
    }
}
