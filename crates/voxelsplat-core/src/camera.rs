//! Camera projection and view-space helpers.

use voxelsplat_contract::{Camera, CameraKind};

use crate::linalg::{Vec3, normalize};

const ISO_C: f64 = 0.612_372_435_695_794_5;

pub struct Projector {
    kind: CameraKind,
    steps: u8,
    /// `(cos, sin)` of the turn left over after the whole quarters, if any.
    rest: Option<(f64, f64)>,
    tile: f64,
    level_m: f64,
    ground: f64,
    height: f64,
}

// cos and sin of 22.5, 45 and 67.5 degrees, written out so no trigonometry runs.
const COS_22_5: f64 = 0.923_879_532_511_286_7;
const SIN_22_5: f64 = 0.382_683_432_365_089_8;
const COS_45: f64 = std::f64::consts::FRAC_1_SQRT_2;

impl Projector {
    pub fn new(camera: Camera, tile_px: u32) -> Self {
        let (steps, rest) = match camera.turn {
            Some(turn) if turn.of >= 4 => {
                let per_quarter = turn.of / 4;
                let rest = match (turn.of, turn.step % per_quarter) {
                    (_, 0) => None,
                    (8, _) | (16, 2) => Some((COS_45, COS_45)),
                    (16, 1) => Some((COS_22_5, SIN_22_5)),
                    _ => Some((SIN_22_5, COS_22_5)),
                };
                ((turn.step / per_quarter) % 4, rest)
            }
            _ => (camera.rotation_steps % 4, None),
        };
        let (ground, height) = camera.tilt();
        Self {
            kind: camera.kind,
            steps,
            rest,
            tile: f64::from(tile_px),
            level_m: (2.0_f64 / 3.0).sqrt(),
            ground,
            height,
        }
    }

    /// Whether a cell draws every splat inside its projected cube instead of the one its
    /// centre snaps to: tilted cameras and turns that are not whole quarters.
    pub fn covers_cells(&self) -> bool {
        self.kind == CameraKind::Tilt || self.rest.is_some()
    }

    /// Counter-clockwise turn about +Z: whole quarters, (x, y) -> (-y, x), then the rest.
    pub fn rotate(&self, v: Vec3) -> Vec3 {
        let mut v = v;
        for _ in 0..self.steps {
            v = [-v[1], v[0], v[2]];
        }
        if let Some((c, s)) = self.rest {
            v = [c * v[0] - s * v[1], s * v[0] + c * v[1], v[2]];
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
            CameraKind::Tilt => {
                normalize([self.height, 0.0, self.ground]).unwrap_or([1.0, 0.0, 0.0])
            }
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
            CameraKind::Tilt => [
                [0.0, 1.0, 0.0],
                normalize([-self.ground, 0.0, self.height]).unwrap_or([0.0, 0.0, 1.0]),
                toward,
            ],
        }
    }

    /// Pixels that one tile across the view measures. An iso tile is 1/sqrt(2) as wide as
    /// its diamond.
    pub fn tile_px(&self) -> f64 {
        match self.kind {
            CameraKind::Iso => self.tile * std::f64::consts::FRAC_1_SQRT_2,
            _ => self.tile,
        }
    }

    /// The direction over the ground towards the viewer in rotated space; for the top camera,
    /// which has none, the way up.
    pub fn towards_viewer(&self) -> Vec3 {
        use std::f64::consts::FRAC_1_SQRT_2;
        match self.kind {
            CameraKind::Iso => [FRAC_1_SQRT_2, -FRAC_1_SQRT_2, 0.0],
            CameraKind::Side => [0.0, -1.0, 0.0],
            CameraKind::Front | CameraKind::Tilt => [1.0, 0.0, 0.0],
            CameraKind::Top => [0.0, 0.0, 1.0],
        }
    }

    /// The directions over the ground, in rotated space, that go right in the picture and
    /// down it. Unlike [`Projector::towards_viewer`], the second one is down the picture for
    /// the top camera too, not up out of the ground.
    pub fn ground_axes(&self) -> [Vec3; 2] {
        let right = self.screen_axes()[0];
        match self.kind {
            CameraKind::Top => [right, [-1.0, 0.0, 0.0]],
            _ => [right, self.towards_viewer()],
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
            CameraKind::Tilt => (t * p[1], t * (self.ground * p[0] - self.height * p[2])),
        }
    }

    /// 0 = top/full, 1 = left face, 2 = right face. Only the iso and tilted cameras shade
    /// by face.
    pub fn shade_class(&self, n: Vec3) -> u8 {
        if self.kind == CameraKind::Tilt {
            return if n[2] >= n[0].max(n[1].abs()) {
                0
            } else if n[1] > 0.5 * n[0] {
                2
            } else {
                1
            };
        }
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
                ..Camera::default()
            },
            32,
        );
        assert_eq!(p.rotate([1.0, 2.0, 3.0]), [1.0, 2.0, 3.0]);
        let one = Projector::new(
            Camera {
                kind: CameraKind::Iso,
                rotation_steps: 1,
                ..Camera::default()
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
                    ..Camera::default()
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
    fn an_iso_tile_is_narrower_than_its_diamond() {
        assert_eq!(iso().tile_px(), 32.0 * std::f64::consts::FRAC_1_SQRT_2);
        let front = Projector::new(
            Camera {
                kind: CameraKind::Front,
                ..Camera::default()
            },
            32,
        );
        assert_eq!(front.tile_px(), 32.0);
    }

    #[test]
    fn shade_classes_split_top_left_right() {
        let p = iso();
        assert_eq!(p.shade_class([0.0, 0.0, 1.0]), 0);
        assert_eq!(p.shade_class([0.0, -1.0, 0.0]), 1);
        assert_eq!(p.shade_class([1.0, 0.0, 0.0]), 2);
    }
}
