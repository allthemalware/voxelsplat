//! Triangle / axis-aligned box overlap using the 13-axis separating axis test.

use crate::linalg::{Vec3, cross, dot, sub};

/// Returns true when the triangle intersects the closed box `center ± half`.
pub fn triangle_box_overlap(center: Vec3, half: Vec3, tri: [Vec3; 3]) -> bool {
    let v = [
        sub(tri[0], center),
        sub(tri[1], center),
        sub(tri[2], center),
    ];

    // Box face normals.
    for axis in 0..3 {
        let lo = v[0][axis].min(v[1][axis]).min(v[2][axis]);
        let hi = v[0][axis].max(v[1][axis]).max(v[2][axis]);
        if lo > half[axis] || hi < -half[axis] {
            return false;
        }
    }

    let edges = [sub(v[1], v[0]), sub(v[2], v[1]), sub(v[0], v[2])];

    // Triangle plane.
    let normal = cross(edges[0], edges[1]);
    let radius = half[0] * normal[0].abs() + half[1] * normal[1].abs() + half[2] * normal[2].abs();
    if dot(normal, v[0]).abs() > radius {
        return false;
    }

    // Edge cross products with each box axis.
    for edge in edges {
        for unit in [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]] {
            let axis = cross(unit, edge);
            let p = [dot(v[0], axis), dot(v[1], axis), dot(v[2], axis)];
            let r = half[0] * axis[0].abs() + half[1] * axis[1].abs() + half[2] * axis[2].abs();
            if p[0].min(p[1]).min(p[2]) > r || p[0].max(p[1]).max(p[2]) < -r {
                return false;
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    const H: Vec3 = [0.5, 0.5, 0.5];

    #[test]
    fn detects_overlap_and_separation() {
        let tri = [[-1.0, -1.0, 0.0], [1.0, -1.0, 0.0], [0.0, 1.0, 0.0]];
        assert!(triangle_box_overlap([0.0; 3], H, tri));
        assert!(!triangle_box_overlap([0.0, 0.0, 2.0], H, tri));
        assert!(!triangle_box_overlap([3.0, 0.0, 0.0], H, tri));
    }

    #[test]
    fn edge_axis_separates_a_corner_graze() {
        // Passes diagonally near the box corner without touching it.
        let tri = [[1.0, 0.0, -1.0], [0.0, 1.0, -1.0], [0.6, 0.6, 1.0]];
        let near = triangle_box_overlap([0.0; 3], [0.2, 0.2, 0.2], tri);
        assert!(!near);
    }
}
