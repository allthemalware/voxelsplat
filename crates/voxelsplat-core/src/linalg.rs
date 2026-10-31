//! Minimal f64 vector and matrix helpers. Only IEEE basic operations are used.

pub type Vec3 = [f64; 3];

pub fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub fn normalize(v: Vec3) -> Option<Vec3> {
    let length = dot(v, v).sqrt();
    (length > 0.0 && length.is_finite()).then(|| [v[0] / length, v[1] / length, v[2] / length])
}

/// Row-major 4x4 matrix applied to column vectors; translation is in elements 3, 7 and 11.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mat4(pub [f64; 16]);

impl Mat4 {
    pub const IDENTITY: Mat4 = Mat4([
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
    ]);

    pub fn from_f32(values: &[f32; 16]) -> Self {
        Mat4(values.map(f64::from))
    }

    /// Returns `self * other`, so `other` is applied first.
    pub fn mul(&self, other: &Mat4) -> Mat4 {
        let mut out = [0.0; 16];
        for row in 0..4 {
            for col in 0..4 {
                let mut sum = 0.0;
                for k in 0..4 {
                    sum += self.0[row * 4 + k] * other.0[k * 4 + col];
                }
                out[row * 4 + col] = sum;
            }
        }
        Mat4(out)
    }

    pub fn point(&self, p: Vec3) -> Vec3 {
        let m = &self.0;
        [
            m[0] * p[0] + m[1] * p[1] + m[2] * p[2] + m[3],
            m[4] * p[0] + m[5] * p[1] + m[6] * p[2] + m[7],
            m[8] * p[0] + m[9] * p[1] + m[10] * p[2] + m[11],
        ]
    }

    /// Transforms a direction by the upper 3x3 block and renormalizes (valid for rigid or uniformly scaled transforms).
    pub fn direction(&self, d: Vec3) -> Vec3 {
        let m = &self.0;
        let out = [
            m[0] * d[0] + m[1] * d[1] + m[2] * d[2],
            m[4] * d[0] + m[5] * d[1] + m[6] * d[2],
            m[8] * d[0] + m[9] * d[1] + m[10] * d[2],
        ];
        normalize(out).unwrap_or(d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composition_applies_the_right_hand_matrix_first() {
        let translate = Mat4([
            1.0, 0.0, 0.0, 5.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        ]);
        let rot_z = Mat4([
            0.0, -1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        ]);
        assert_eq!(
            translate.mul(&rot_z).point([1.0, 0.0, 0.0]),
            [5.0, 1.0, 0.0]
        );
        assert_eq!(
            rot_z.mul(&translate).point([1.0, 0.0, 0.0]),
            [0.0, 6.0, 0.0]
        );
        assert_eq!(rot_z.direction([1.0, 0.0, 0.0]), [0.0, 1.0, 0.0]);
    }
}
