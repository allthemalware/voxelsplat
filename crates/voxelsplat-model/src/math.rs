//! Small float helpers. Everything is binary64 with basic operations only, and the
//! transcendental functions come from `libm`, so results match on every platform.

/// Row-major 4x4 matrix; translation lives in elements 3, 7 and 11.
pub type Mat4 = [f64; 16];

pub const IDENTITY: Mat4 = [
    1.0, 0.0, 0.0, 0.0, //
    0.0, 1.0, 0.0, 0.0, //
    0.0, 0.0, 1.0, 0.0, //
    0.0, 0.0, 0.0, 1.0,
];

pub fn mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut out = [0.0; 16];
    for r in 0..4 {
        for c in 0..4 {
            let mut sum = 0.0;
            for k in 0..4 {
                sum += a[r * 4 + k] * b[k * 4 + c];
            }
            out[r * 4 + c] = sum;
        }
    }
    out
}

pub fn translation(x: f64, y: f64, z: f64) -> Mat4 {
    let mut m = IDENTITY;
    m[3] = x;
    m[7] = y;
    m[11] = z;
    m
}

pub fn scaling(x: f64, y: f64, z: f64) -> Mat4 {
    let mut m = IDENTITY;
    m[0] = x;
    m[5] = y;
    m[10] = z;
    m
}

/// Translation, rotation (a unit quaternion x, y, z, w) and scale as `T * R * S`.
pub fn from_trs(t: [f64; 3], q: [f64; 4], s: [f64; 3]) -> Mat4 {
    let [x, y, z, w] = q;
    let (xx, yy, zz) = (x * x, y * y, z * z);
    let (xy, xz, yz) = (x * y, x * z, y * z);
    let (wx, wy, wz) = (w * x, w * y, w * z);
    [
        (1.0 - 2.0 * (yy + zz)) * s[0],
        2.0 * (xy - wz) * s[1],
        2.0 * (xz + wy) * s[2],
        t[0],
        2.0 * (xy + wz) * s[0],
        (1.0 - 2.0 * (xx + zz)) * s[1],
        2.0 * (yz - wx) * s[2],
        t[1],
        2.0 * (xz - wy) * s[0],
        2.0 * (yz + wx) * s[1],
        (1.0 - 2.0 * (xx + yy)) * s[2],
        t[2],
        0.0,
        0.0,
        0.0,
        1.0,
    ]
}

pub fn transform_point(m: &Mat4, p: [f64; 3]) -> [f64; 3] {
    [
        m[0] * p[0] + m[1] * p[1] + m[2] * p[2] + m[3],
        m[4] * p[0] + m[5] * p[1] + m[6] * p[2] + m[7],
        m[8] * p[0] + m[9] * p[1] + m[10] * p[2] + m[11],
    ]
}

pub fn length3(v: [f64; 3]) -> f64 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

/// Column `c` of the upper 3x3 block.
pub fn column(m: &Mat4, c: usize) -> [f64; 3] {
    [m[c], m[4 + c], m[8 + c]]
}

pub fn determinant3(m: &Mat4) -> f64 {
    m[0] * (m[5] * m[10] - m[6] * m[9]) - m[1] * (m[4] * m[10] - m[6] * m[8])
        + m[2] * (m[4] * m[9] - m[5] * m[8])
}

/// Inverse of a general 4x4 matrix; `None` when it is singular.
pub fn invert(m: &Mat4) -> Option<Mat4> {
    let a = m;
    let s0 = a[0] * a[5] - a[4] * a[1];
    let s1 = a[0] * a[6] - a[4] * a[2];
    let s2 = a[0] * a[7] - a[4] * a[3];
    let s3 = a[1] * a[6] - a[5] * a[2];
    let s4 = a[1] * a[7] - a[5] * a[3];
    let s5 = a[2] * a[7] - a[6] * a[3];
    let c5 = a[10] * a[15] - a[14] * a[11];
    let c4 = a[9] * a[15] - a[13] * a[11];
    let c3 = a[9] * a[14] - a[13] * a[10];
    let c2 = a[8] * a[15] - a[12] * a[11];
    let c1 = a[8] * a[14] - a[12] * a[10];
    let c0 = a[8] * a[13] - a[12] * a[9];
    let det = s0 * c5 - s1 * c4 + s2 * c3 + s3 * c2 - s4 * c1 + s5 * c0;
    if det.abs() <= 1e-300 || !det.is_finite() {
        return None;
    }
    let inv = 1.0 / det;
    Some([
        (a[5] * c5 - a[6] * c4 + a[7] * c3) * inv,
        (-a[1] * c5 + a[2] * c4 - a[3] * c3) * inv,
        (a[13] * s5 - a[14] * s4 + a[15] * s3) * inv,
        (-a[9] * s5 + a[10] * s4 - a[11] * s3) * inv,
        (-a[4] * c5 + a[6] * c2 - a[7] * c1) * inv,
        (a[0] * c5 - a[2] * c2 + a[3] * c1) * inv,
        (-a[12] * s5 + a[14] * s2 - a[15] * s1) * inv,
        (a[8] * s5 - a[10] * s2 + a[11] * s1) * inv,
        (a[4] * c4 - a[5] * c2 + a[7] * c0) * inv,
        (-a[0] * c4 + a[1] * c2 - a[3] * c0) * inv,
        (a[12] * s4 - a[13] * s2 + a[15] * s0) * inv,
        (-a[8] * s4 + a[9] * s2 - a[11] * s0) * inv,
        (-a[4] * c3 + a[5] * c1 - a[6] * c0) * inv,
        (a[0] * c3 - a[1] * c1 + a[2] * c0) * inv,
        (-a[12] * s3 + a[13] * s1 - a[14] * s0) * inv,
        (a[8] * s3 - a[9] * s1 + a[10] * s0) * inv,
    ])
}

pub fn normalize_quat(q: [f64; 4]) -> [f64; 4] {
    let n = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    if n > 0.0 {
        [q[0] / n, q[1] / n, q[2] / n, q[3] / n]
    } else {
        [0.0, 0.0, 0.0, 1.0]
    }
}

/// Spherical interpolation along the shorter arc.
pub fn slerp(a: [f64; 4], b: [f64; 4], t: f64) -> [f64; 4] {
    let mut dot = a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3];
    let mut b = b;
    if dot < 0.0 {
        dot = -dot;
        b = [-b[0], -b[1], -b[2], -b[3]];
    }
    let (wa, wb) = if dot > 0.9995 {
        (1.0 - t, t)
    } else {
        let theta = libm::acos(dot.min(1.0));
        let sin_theta = libm::sin(theta);
        (
            libm::sin((1.0 - t) * theta) / sin_theta,
            libm::sin(t * theta) / sin_theta,
        )
    };
    normalize_quat([
        a[0] * wa + b[0] * wb,
        a[1] * wa + b[1] * wb,
        a[2] * wa + b[2] * wb,
        a[3] * wa + b[3] * wb,
    ])
}

/// Splits a matrix into translation, rotation and scale; a mirror goes into a negative
/// scale on the first axis.
pub fn decompose(m: &Mat4) -> ([f64; 3], [f64; 4], [f64; 3]) {
    let t = [m[3], m[7], m[11]];
    let mut s = [
        length3(column(m, 0)),
        length3(column(m, 1)),
        length3(column(m, 2)),
    ];
    if determinant3(m) < 0.0 {
        s[0] = -s[0];
    }
    let inv = |v: f64| if v != 0.0 { 1.0 / v } else { 0.0 };
    let r = |row: usize, col: usize| m[row * 4 + col] * inv(s[col]);
    let (m00, m01, m02) = (r(0, 0), r(0, 1), r(0, 2));
    let (m10, m11, m12) = (r(1, 0), r(1, 1), r(1, 2));
    let (m20, m21, m22) = (r(2, 0), r(2, 1), r(2, 2));
    let trace = m00 + m11 + m22;
    let q = if trace > 0.0 {
        let k = (trace + 1.0).sqrt() * 2.0;
        [(m21 - m12) / k, (m02 - m20) / k, (m10 - m01) / k, 0.25 * k]
    } else if m00 > m11 && m00 > m22 {
        let k = (1.0 + m00 - m11 - m22).sqrt() * 2.0;
        [0.25 * k, (m01 + m10) / k, (m02 + m20) / k, (m21 - m12) / k]
    } else if m11 > m22 {
        let k = (1.0 + m11 - m00 - m22).sqrt() * 2.0;
        [(m01 + m10) / k, 0.25 * k, (m12 + m21) / k, (m02 - m20) / k]
    } else {
        let k = (1.0 + m22 - m00 - m11).sqrt() * 2.0;
        [(m02 + m20) / k, (m12 + m21) / k, 0.25 * k, (m10 - m01) / k]
    };
    (t, normalize_quat(q), s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inverse_undoes_a_transform() {
        let q = normalize_quat([0.2, 0.4, -0.1, 0.9]);
        let m = from_trs([1.0, -2.0, 3.0], q, [2.0, 1.5, 0.5]);
        let p = mul(&m, &invert(&m).unwrap());
        for (i, v) in p.iter().enumerate() {
            let want = if i % 5 == 0 { 1.0 } else { 0.0 };
            assert!((v - want).abs() < 1e-12, "{i}: {v}");
        }
    }

    #[test]
    fn decompose_round_trips() {
        let q = normalize_quat([0.3, -0.5, 0.2, 0.7]);
        let m = from_trs([4.0, 5.0, 6.0], q, [1.0, 2.0, 3.0]);
        let (t, r, s) = decompose(&m);
        let back = from_trs(t, r, s);
        for i in 0..16 {
            assert!((m[i] - back[i]).abs() < 1e-12);
        }
    }
}
