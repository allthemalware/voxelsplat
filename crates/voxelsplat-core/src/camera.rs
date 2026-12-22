//! Camera projection and view-space helpers.

use voxelsplat_contract::{Camera, CameraKind};

use crate::linalg::Vec3;

const ISO_C: f64 = 0.612_372_435_695_794_5;

pub struct Projector {
    kind: CameraKind,
    steps: u8,
    tile: f64,
    level_m: f64,
}

impl Projector {
    pub fn new(camera: Camera, tile_px: u32) -> Self {
        Self {
            kind: camera.kind,
            steps: camera.rotation_steps % 4,
            tile: f64::from(tile_px),
            level_m: (2.0_f64 / 3.0).sqrt(),
        }
    }

    /// Counter-clockwise quarter turns about +Z: (x, y) -> (-y, x).
    pub fn rotate(&self, v: Vec3) -> Vec3 {
        let mut v = v;
        for _ in 0..self.steps {
            v = [-v[1], v[0], v[2]];
        }
        v
    }

    /// Vector from the scene toward the camera in rotated space.
    pub fn to_camera(&self) -> Vec3 {
        match self.kind {
            CameraKind::Iso => [ISO_C, -ISO_C, 0.5],
            CameraKind::Side => [0.0, -1.0, 0.0],
            CameraKind::Front => [1.0, 0.0, 0.0],
            CameraKind::Top => [0.0, 0.0, 1.0],
        }
    }

    /// Screen axes in rotated space: right, up and towards the viewer, orthonormal and
    /// right-handed. Right and up follow the projection's screen x and -y.
    pub fn screen_axes(&self) -> [Vec3; 3] {
        use std::f64::consts::FRAC_1_SQRT_2;
        const ISO_UP_XY: f64 = 0.353_553_390_593_273_8; // 1 / (2 sqrt 2)
        const ISO_UP_Z: f64 = 0.866_025_403_784_438_6; // sqrt 3 / 2
        let toward = self.to_camera();
        match self.kind {
            CameraKind::Iso => [
                [FRAC_1_SQRT_2, FRAC_1_SQRT_2, 0.0],
                [-ISO_UP_XY, ISO_UP_XY, ISO_UP_Z],
                toward,
            ],
            CameraKind::Side => [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0], toward],
            CameraKind::Front => [[0.0, 1.0, 0.0], [0.0, 0.0, 1.0], toward],
            CameraKind::Top => [[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], toward],
        }
    }

    /// Larger depth means nearer the camera.
    pub fn depth(&self, p: Vec3) -> f64 {
        let c = self.to_camera();
        p[0] * c[0] + p[1] * c[1] + p[2] * c[2]
    }

    /// Screen position in pixels; +x right, +y down.
    pub fn project(&self, p: Vec3) -> (f64, f64) {
        let t = self.tile;
        match self.kind {
            CameraKind::Iso => (
                t / 2.0 * (p[0] + p[1]),
                t / 4.0 * (p[0] - p[1]) - p[2] * (t / 2.0) / self.level_m,
            ),
            CameraKind::Side => (t * p[0], -t * p[2]),
            CameraKind::Front => (t * p[1], -t * p[2]),
            CameraKind::Top => (-t * p[1], -t * p[0]),
        }
    }

    /// 0 = top/full, 1 = left face, 2 = right face. Only the iso camera shades by face.
    pub fn shade_class(&self, n: Vec3) -> u8 {
        if self.kind != CameraKind::Iso {
            return 0;
        }
        let v = [n[0], -n[1], n[2]];
        if v[2] >= v[0].max(v[1]) {
            0
        } else if v[1] >= v[0] {
            1
        } else {
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn iso() -> Projector {
        Projector::new(Camera::default(), 32)
    }

    #[test]
    fn iso_axes_project_as_a_two_to_one_diamond() {
        let p = iso();
        assert_eq!(p.project([1.0, 0.0, 0.0]), (16.0, 8.0));
        assert_eq!(p.project([0.0, 1.0, 0.0]), (16.0, -8.0));
        let (_, up) = p.project([0.0, 0.0, 1.0]);
        assert!((up + 16.0 / (2.0_f64 / 3.0).sqrt()).abs() < 1e-9);
    }

    #[test]
    fn four_rotation_steps_are_identity() {
        let p = Projector::new(
            Camera {
                kind: CameraKind::Iso,
                rotation_steps: 4,
            },
            32,
        );
        assert_eq!(p.rotate([1.0, 2.0, 3.0]), [1.0, 2.0, 3.0]);
        let one = Projector::new(
            Camera {
                kind: CameraKind::Iso,
                rotation_steps: 1,
            },
            32,
        );
        assert_eq!(one.rotate([1.0, 0.0, 0.0]), [0.0, 1.0, 0.0]);
    }

    #[test]
    fn screen_axes_are_orthonormal_and_follow_the_projection() {
        use crate::linalg::dot;
        for kind in [
            CameraKind::Iso,
            CameraKind::Side,
            CameraKind::Front,
            CameraKind::Top,
        ] {
            let p = Projector::new(
                Camera {
                    kind,
                    rotation_steps: 0,
                },
                32,
            );
            let [right, up, toward] = p.screen_axes();
            for (a, b, want) in [
                (right, right, 1.0),
                (up, up, 1.0),
                (toward, toward, 1.0),
                (right, up, 0.0),
                (right, toward, 0.0),
                (up, toward, 0.0),
            ] {
                assert!((dot(a, b) - want).abs() < 1e-12, "{kind:?}");
            }
            let cross = [
                right[1] * up[2] - right[2] * up[1],
                right[2] * up[0] - right[0] * up[2],
                right[0] * up[1] - right[1] * up[0],
            ];
            assert!(
                (dot(cross, toward) - 1.0).abs() < 1e-12,
                "{kind:?} is right-handed"
            );
            // Moving along right moves right on screen, along up moves up (screen y falls).
            let (x0, y0) = p.project([0.0; 3]);
            let (x1, _) = p.project(right);
            let (_, y2) = p.project(up);
            assert!(x1 > x0 && y2 < y0, "{kind:?}");
        }
    }

    #[test]
    fn shade_classes_split_top_left_right() {
        let p = iso();
        assert_eq!(p.shade_class([0.0, 0.0, 1.0]), 0);
        assert_eq!(p.shade_class([0.0, -1.0, 0.0]), 1);
        assert_eq!(p.shade_class([1.0, 0.0, 0.0]), 2);
    }
}
