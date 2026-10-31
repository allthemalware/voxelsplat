//! Mesh topology analysis used to decide whether solid filling is trustworthy.

use std::collections::{BTreeMap, BTreeSet};

use voxelsplat_contract::TriMesh;

use crate::linalg::{cross, dot, sub};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TopologyReport {
    /// Edges used by exactly one non-degenerate triangle (hard error for solid fill).
    pub open_edges: usize,
    /// Edges used by more than two triangles (hard error for solid fill).
    pub non_manifold_edges: usize,
    /// Warnings only: flood fill is unaffected by these.
    pub degenerate_triangles: usize,
    pub loose_vertices: usize,
    pub inconsistent_edges: usize,
    pub signed_volume: f64,
}

impl TopologyReport {
    pub fn is_solid_safe(&self) -> bool {
        self.open_edges == 0 && self.non_manifold_edges == 0
    }
}

fn weld_key(p: [f32; 3]) -> [u32; 3] {
    // -0.0 and 0.0 must weld together.
    p.map(|v| if v == 0.0 { 0 } else { v.to_bits() })
}

pub fn analyze(mesh: &TriMesh) -> TopologyReport {
    let vertex_count = mesh.positions.len() / 3;
    let position = |i: usize| -> [f32; 3] {
        [
            mesh.positions[i * 3],
            mesh.positions[i * 3 + 1],
            mesh.positions[i * 3 + 2],
        ]
    };

    let mut welded_ids: BTreeMap<[u32; 3], u32> = BTreeMap::new();
    let welded: Vec<u32> = (0..vertex_count)
        .map(|i| {
            let next = welded_ids.len() as u32;
            *welded_ids.entry(weld_key(position(i))).or_insert(next)
        })
        .collect();

    let mut report = TopologyReport::default();
    let mut edges: BTreeMap<(u32, u32), [u32; 2]> = BTreeMap::new();
    let mut used: BTreeSet<u32> = BTreeSet::new();
    let mut volume = 0.0;

    for tri in mesh.triangles.chunks_exact(3) {
        let ids = [
            welded[tri[0] as usize],
            welded[tri[1] as usize],
            welded[tri[2] as usize],
        ];
        let p = [0, 1, 2].map(|k| position(tri[k] as usize).map(f64::from));
        let normal = cross(sub(p[1], p[0]), sub(p[2], p[0]));
        if ids[0] == ids[1] || ids[1] == ids[2] || ids[0] == ids[2] || dot(normal, normal) == 0.0 {
            report.degenerate_triangles += 1;
            continue;
        }
        used.extend(ids);
        volume += dot(p[0], cross(p[1], p[2])) / 6.0;
        for (a, b) in [(ids[0], ids[1]), (ids[1], ids[2]), (ids[2], ids[0])] {
            let entry = edges.entry((a.min(b), a.max(b))).or_default();
            entry[usize::from(a > b)] += 1;
        }
    }

    for [forward, backward] in edges.values() {
        match forward + backward {
            1 => report.open_edges += 1,
            2 => {
                if *forward != 1 {
                    report.inconsistent_edges += 1;
                }
            }
            _ => report.non_manifold_edges += 1,
        }
    }
    report.loose_vertices = welded_ids.len() - used.len();
    report.signed_volume = volume;
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cube(flip: bool) -> TriMesh {
        let mut triangles: Vec<u32> = vec![
            0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 3, 7, 6, 3, 6, 2, 0, 4, 7, 0, 7,
            3, 1, 2, 6, 1, 6, 5,
        ];
        if flip {
            for tri in triangles.chunks_exact_mut(3) {
                tri.swap(1, 2);
            }
        }
        TriMesh {
            positions: vec![
                0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 1.0,
                0.0, 1.0, 1.0, 1.0, 1.0, 0.0, 1.0, 1.0,
            ],
            triangles,
            ..TriMesh::default()
        }
    }

    #[test]
    fn closed_outward_cube_is_clean() {
        let report = analyze(&cube(false));
        assert!(report.is_solid_safe());
        assert_eq!(report.inconsistent_edges, 0);
        assert!((report.signed_volume - 1.0).abs() < 1e-12);
    }

    #[test]
    fn inverted_cube_is_solid_safe_with_negative_volume() {
        let report = analyze(&cube(true));
        assert!(report.is_solid_safe());
        assert!((report.signed_volume + 1.0).abs() < 1e-12);
    }

    #[test]
    fn missing_face_reports_open_edges() {
        let mut mesh = cube(false);
        mesh.triangles.truncate(mesh.triangles.len() - 6);
        assert!(analyze(&mesh).open_edges > 0);
    }

    #[test]
    fn welds_split_vertices_and_flags_degenerates() {
        let mut mesh = cube(false);
        // Duplicate vertex 0 and use the copy in one triangle; welding must close the seam.
        mesh.positions.extend([-0.0, 0.0, 0.0]);
        mesh.triangles[0] = 8;
        mesh.triangles.extend([1, 1, 2]);
        let report = analyze(&mesh);
        assert!(report.is_solid_safe());
        assert_eq!(report.degenerate_triangles, 1);
        assert_eq!(report.loose_vertices, 0);
    }
}
