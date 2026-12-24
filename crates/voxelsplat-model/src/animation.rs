//! Animation channels and their interpolation, after the glTF 2.0 specification.

use crate::math::{normalize_quat, slerp};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interpolation {
    Step,
    Linear,
    CubicSpline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Path {
    Translation,
    Rotation,
    Scale,
    Weights,
}

/// One animated property of one node.
#[derive(Debug, Clone)]
pub struct Channel {
    pub node: usize,
    pub path: Path,
    pub interpolation: Interpolation,
    pub times: Vec<f64>,
    /// Per keyframe `width` numbers; cubic spline keyframes hold three such groups
    /// (in-tangent, value, out-tangent).
    pub values: Vec<f64>,
    pub width: usize,
}

#[derive(Debug, Clone)]
pub struct Clip {
    pub name: String,
    pub duration: f64,
    pub channels: Vec<Channel>,
    /// Named moments in seconds, from the animation's extras.
    pub events: std::collections::BTreeMap<String, f64>,
}

impl Channel {
    fn group(&self, key: usize, part: usize) -> &[f64] {
        let parts = if self.interpolation == Interpolation::CubicSpline {
            3
        } else {
            1
        };
        let at = (key * parts + part) * self.width;
        &self.values[at..at + self.width]
    }

    fn value_at_key(&self, key: usize) -> Vec<f64> {
        let part = usize::from(self.interpolation == Interpolation::CubicSpline);
        self.group(key, part).to_vec()
    }

    /// The channel's value `time` seconds into the clip; before the first keyframe and
    /// after the last it holds the end values.
    pub fn sample(&self, time: f64) -> Vec<f64> {
        let last = self.times.len() - 1;
        if last == 0 || time <= self.times[0] {
            return self.value_at_key(0);
        }
        if time >= self.times[last] {
            return self.value_at_key(last);
        }
        // Largest key with times[key] <= time; `time` lies strictly inside the span.
        let key = self.times.partition_point(|&t| t <= time) - 1;
        let (t0, t1) = (self.times[key], self.times[key + 1]);
        let span = t1 - t0;
        let f = (time - t0) / span;
        let rotation = self.path == Path::Rotation;
        match self.interpolation {
            Interpolation::Step => self.value_at_key(key),
            Interpolation::Linear => {
                let (a, b) = (self.group(key, 0), self.group(key + 1, 0));
                if rotation {
                    slerp([a[0], a[1], a[2], a[3]], [b[0], b[1], b[2], b[3]], f).to_vec()
                } else {
                    a.iter().zip(b).map(|(a, b)| a + (b - a) * f).collect()
                }
            }
            Interpolation::CubicSpline => {
                let v0 = self.group(key, 1);
                let out_tangent = self.group(key, 2);
                let in_tangent = self.group(key + 1, 0);
                let v1 = self.group(key + 1, 1);
                let (f2, f3) = (f * f, f * f * f);
                let (h00, h10, h01, h11) = (
                    2.0 * f3 - 3.0 * f2 + 1.0,
                    f3 - 2.0 * f2 + f,
                    -2.0 * f3 + 3.0 * f2,
                    f3 - f2,
                );
                let out: Vec<f64> = (0..self.width)
                    .map(|k| {
                        h00 * v0[k]
                            + h10 * span * out_tangent[k]
                            + h01 * v1[k]
                            + h11 * span * in_tangent[k]
                    })
                    .collect();
                if rotation {
                    normalize_quat([out[0], out[1], out[2], out[3]]).to_vec()
                } else {
                    out
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn channel(
        path: Path,
        interpolation: Interpolation,
        width: usize,
        values: Vec<f64>,
    ) -> Channel {
        let keys = values.len()
            / width
            / if interpolation == Interpolation::CubicSpline {
                3
            } else {
                1
            };
        Channel {
            node: 0,
            path,
            interpolation,
            times: (0..keys).map(|k| k as f64).collect(),
            values,
            width,
        }
    }

    #[test]
    fn step_holds_the_earlier_key() {
        let c = channel(
            Path::Translation,
            Interpolation::Step,
            3,
            vec![0.0, 0.0, 0.0, 1.0, 2.0, 3.0],
        );
        assert_eq!(c.sample(0.99), vec![0.0, 0.0, 0.0]);
        assert_eq!(c.sample(1.0), vec![1.0, 2.0, 3.0]);
        assert_eq!(c.sample(-4.0), vec![0.0, 0.0, 0.0]);
        assert_eq!(c.sample(9.0), vec![1.0, 2.0, 3.0]);
    }

    #[test]
    fn linear_translation_interpolates() {
        let c = channel(
            Path::Translation,
            Interpolation::Linear,
            3,
            vec![0.0, 0.0, 0.0, 2.0, 4.0, 6.0],
        );
        assert_eq!(c.sample(0.25), vec![0.5, 1.0, 1.5]);
    }

    #[test]
    fn linear_rotation_takes_the_short_arc() {
        let h = std::f64::consts::FRAC_1_SQRT_2;
        // Identity, and the quarter turn about Z written with the opposite sign: the same
        // rotation the other way round, so the short path stays close to the identity.
        let c = channel(
            Path::Rotation,
            Interpolation::Linear,
            4,
            vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, -h, -h],
        );
        let mid = c.sample(0.5);
        // Halfway to a 90 degree turn is 45 degrees: z = sin(22.5 deg), w = cos(22.5 deg).
        let (z, w) = (
            libm::sin(0.125 * std::f64::consts::PI),
            libm::cos(0.125 * std::f64::consts::PI),
        );
        assert!(
            (mid[2] - z).abs() < 1e-9 && (mid[3] - w).abs() < 1e-9,
            "{mid:?}"
        );
        assert!(mid[0].abs() < 1e-12 && mid[1].abs() < 1e-12);
    }

    #[test]
    fn cubic_spline_matches_the_hermite_curve() {
        // Keys: (in, value, out). v0 = 1 with out tangent 2, v1 = 3 with in tangent -2.
        let c = channel(
            Path::Scale,
            Interpolation::CubicSpline,
            1,
            vec![0.0, 1.0, 2.0, -2.0, 3.0, 0.0],
        );
        // At s = 0.5: 0.5*1 + 0.125*2 + 0.5*3 + (-0.125)*(-2) = 2.5
        assert!((c.sample(0.5)[0] - 2.5).abs() < 1e-12);
        assert_eq!(c.sample(0.0), vec![1.0]);
        assert_eq!(c.sample(1.0), vec![3.0]);
    }
}
