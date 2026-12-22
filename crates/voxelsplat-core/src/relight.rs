//! Adds lights to an already rendered colour sheet from its normal and specular passes.
//!
//! The pass encodings are those of `docs/format.md`. The result depends only on the input
//! bytes: operations run in a fixed order and integer powers are computed by squaring.

use serde::Deserialize;

use crate::render::Image;

fn default_shininess() -> f64 {
    16.0
}

/// A point light in sprite space: x right, y down and z towards the viewer, in pixels from
/// the model's ground point.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct RelightLight {
    pub offset: [f64; 3],
    #[serde(default = "default_color")]
    pub color: [f64; 3],
    #[serde(default = "default_strength")]
    pub strength: f64,
    pub radius: f64,
}

fn default_color() -> [f64; 3] {
    [1.0; 3]
}

fn default_strength() -> f64 {
    1.0
}

/// The layout of the sheet and the lights to add.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct RelightSetup {
    /// Size of one cell of the sheet in pixels.
    pub frame: [u32; 2],
    /// The model's ground point in cell pixels.
    pub origin: [f64; 2],
    #[serde(default)]
    pub lights: Vec<RelightLight>,
    /// Exponent of the highlight, rounded to a whole number.
    #[serde(default = "default_shininess")]
    pub shininess: f64,
}

fn power(base: f64, exponent: u32) -> f64 {
    let (mut result, mut square, mut rest) = (1.0, base, exponent);
    while rest > 0 {
        if rest & 1 == 1 {
            result *= square;
        }
        square *= square;
        rest >>= 1;
    }
    result
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Lights `color` with `setup.lights`. `normal` must use the screen axes and `specular` is
/// the specular pass. Pixels that are transparent in `color` or `normal` stay as they are.
pub fn relight(
    color: &Image,
    normal: &Image,
    specular: &Image,
    setup: &RelightSetup,
) -> Result<Image, String> {
    let size = (color.width, color.height);
    for (name, image) in [("normal", normal), ("specular", specular)] {
        if (image.width, image.height) != size {
            return Err(format!(
                "the {name} pass is {}x{} but the colour sheet is {}x{}",
                image.width, image.height, size.0, size.1
            ));
        }
    }
    let [frame_w, frame_h] = setup.frame;
    if frame_w == 0 || frame_h == 0 {
        return Err(format!("frame {frame_w}x{frame_h} must not be empty"));
    }
    if size.0 % frame_w != 0 || size.1 % frame_h != 0 {
        return Err(format!(
            "the sheet is {}x{}, not a multiple of the {frame_w}x{frame_h} frame",
            size.0, size.1
        ));
    }
    let expected = size.0 as usize * size.1 as usize * 4;
    for (name, image) in [
        ("colour", color),
        ("normal", normal),
        ("specular", specular),
    ] {
        if image.rgba.len() != expected {
            return Err(format!(
                "the {name} pass holds {} bytes, expected {expected}",
                image.rgba.len()
            ));
        }
    }

    let mut out = color.clone();
    if setup.lights.is_empty() {
        return Ok(out);
    }
    let exponent = if setup.shininess.is_finite() {
        setup.shininess.round().clamp(0.0, 4096.0) as u32
    } else {
        0
    };

    for y in 0..size.1 {
        for x in 0..size.0 {
            let at = (y as usize * size.0 as usize + x as usize) * 4;
            if color.rgba[at + 3] == 0 || normal.rgba[at + 3] == 0 {
                continue;
            }
            let decode = |v: u8| f64::from(v) / 255.0 * 2.0 - 1.0;
            // The pass has y up; the sprite space has y down.
            let mut n = [
                decode(normal.rgba[at]),
                -decode(normal.rgba[at + 1]),
                decode(normal.rgba[at + 2]),
            ];
            let length = dot(n, n).sqrt();
            if length > 0.0 {
                n = n.map(|v| v / length);
            }
            let spec = [0, 1, 2].map(|k| f64::from(specular.rgba[at + k]) / 255.0);
            let p = [
                f64::from(x % frame_w) - setup.origin[0],
                f64::from(y % frame_h) - setup.origin[1],
                0.0,
            ];

            let mut added = [0.0; 3];
            for light in &setup.lights {
                let d = [
                    light.offset[0] - p[0],
                    light.offset[1] - p[1],
                    light.offset[2] - p[2],
                ];
                let distance = dot(d, d).sqrt();
                if distance >= light.radius || distance.is_nan() {
                    continue;
                }
                let l = if distance > 0.0 {
                    d.map(|v| v / distance)
                } else {
                    [0.0, 0.0, 1.0]
                };
                let falloff = 1.0 - distance / light.radius;
                let attenuation = light.strength * falloff * falloff;
                let h = [l[0], l[1], l[2] + 1.0];
                let h_length = dot(h, h).sqrt();
                let h = if h_length > 0.0 {
                    h.map(|v| v / h_length)
                } else {
                    [0.0, 0.0, 1.0]
                };
                let diffuse = dot(n, l).max(0.0);
                let highlight = power(dot(n, h).max(0.0), exponent);
                for k in 0..3 {
                    added[k] += attenuation
                        * light.color[k]
                        * (diffuse * f64::from(color.rgba[at + k]) + spec[k] * highlight * 255.0);
                }
            }
            for k in 0..3 {
                let value = f64::from(color.rgba[at + k]) + added[k];
                out.rgba[at + k] = (value + 0.5).floor().clamp(0.0, 255.0) as u8;
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sheet(width: u32, height: u32, pixel: [u8; 4]) -> Image {
        let mut image = Image::new(width, height);
        for chunk in image.rgba.chunks_mut(4) {
            chunk.copy_from_slice(&pixel);
        }
        image
    }

    fn setup(lights: Vec<RelightLight>) -> RelightSetup {
        RelightSetup {
            frame: [4, 4],
            origin: [2.0, 2.0],
            lights,
            shininess: 16.0,
        }
    }

    fn light(offset: [f64; 3]) -> RelightLight {
        RelightLight {
            offset,
            color: [1.0; 3],
            strength: 1.0,
            radius: 100.0,
        }
    }

    const FACING: [u8; 4] = [128, 128, 255, 255];
    const AWAY: [u8; 4] = [128, 128, 0, 255];

    #[test]
    fn no_lights_returns_the_input_bytes() {
        let color = sheet(8, 4, [10, 120, 250, 255]);
        let out = relight(
            &color,
            &sheet(8, 4, FACING),
            &sheet(8, 4, [9; 4]),
            &setup(vec![]),
        );
        assert_eq!(out.unwrap(), color);
    }

    #[test]
    fn a_light_in_front_brightens_in_proportion_to_the_colour() {
        let color = sheet(4, 4, [40, 80, 160, 255]);
        let out = relight(
            &color,
            &sheet(4, 4, FACING),
            &sheet(4, 4, [0; 4]),
            &setup(vec![light([2.0, 2.0, 50.0])]),
        )
        .unwrap();
        let at = (2 * 4 + 2) * 4;
        let (r, g, b) = (out.rgba[at], out.rgba[at + 1], out.rgba[at + 2]);
        assert!(r > 40 && g > 80 && b > 160);
        let gain = |after: u8, before: f64| f64::from(after) / before;
        assert!((gain(r, 40.0) - gain(g, 80.0)).abs() < 0.05);
        assert!((gain(g, 80.0) - gain(b, 160.0)).abs() < 0.05);
        assert_eq!(out.rgba[at + 3], 255);
    }

    #[test]
    fn a_light_behind_the_surface_adds_only_specular() {
        let color = sheet(4, 4, [40, 80, 160, 255]);
        let back = setup(vec![light([2.0, 2.0, -50.0])]);
        let matte = relight(&color, &sheet(4, 4, FACING), &sheet(4, 4, [0; 4]), &back).unwrap();
        assert_eq!(matte, color);

        // Beside and just behind the surface: N.L is negative but N.H is not.
        let mut grazing = setup(vec![light([60.0, 2.0, -5.0])]);
        grazing.shininess = 2.0;
        let at = (2 * 4 + 2) * 4;
        let n = sheet(4, 4, FACING);
        let lit = relight(&color, &n, &sheet(4, 4, [200, 200, 200, 255]), &grazing).unwrap();
        assert!(lit.rgba[at] > 40, "specular is added");
        let dull = relight(&color, &n, &sheet(4, 4, [0; 4]), &grazing).unwrap();
        assert_eq!(dull, color, "no specular, no change");
    }

    #[test]
    fn a_pixel_beyond_the_radius_is_unchanged() {
        let color = sheet(4, 4, [40, 80, 160, 255]);
        let mut near = light([2.0, 2.0, 50.0]);
        near.radius = 40.0;
        let out = relight(
            &color,
            &sheet(4, 4, FACING),
            &sheet(4, 4, [0; 4]),
            &setup(vec![near]),
        )
        .unwrap();
        assert_eq!(out, color);
    }

    #[test]
    fn pixels_outside_the_auxiliary_passes_are_unchanged() {
        let color = sheet(4, 4, [40, 80, 160, 255]);
        let out = relight(
            &color,
            &sheet(4, 4, [128, 128, 255, 0]),
            &sheet(4, 4, [0; 4]),
            &setup(vec![light([2.0, 2.0, 50.0])]),
        )
        .unwrap();
        assert_eq!(out, color);

        let clear = sheet(4, 4, [40, 80, 160, 0]);
        let out = relight(
            &clear,
            &sheet(4, 4, FACING),
            &sheet(4, 4, [0; 4]),
            &setup(vec![light([2.0, 2.0, 50.0])]),
        )
        .unwrap();
        assert_eq!(out, clear);
    }

    #[test]
    fn every_cell_uses_its_own_origin() {
        let color = sheet(8, 8, [40, 80, 160, 255]);
        let out = relight(
            &color,
            &sheet(8, 8, FACING),
            &sheet(8, 8, [0; 4]),
            &setup(vec![light([1.0, 1.0, 20.0])]),
        )
        .unwrap();
        let cell = |cx: usize, cy: usize| -> Vec<u8> {
            let mut bytes = Vec::new();
            for y in 0..4 {
                let start = ((cy * 4 + y) * 8 + cx * 4) * 4;
                bytes.extend_from_slice(&out.rgba[start..start + 16]);
            }
            bytes
        };
        assert_ne!(cell(0, 0), color.rgba[..64].to_vec());
        assert_eq!(cell(0, 0), cell(1, 0));
        assert_eq!(cell(0, 0), cell(0, 1));
        assert_eq!(cell(0, 0), cell(1, 1));
    }

    #[test]
    fn size_problems_are_errors() {
        let color = sheet(4, 4, [1, 2, 3, 255]);
        let lights = setup(vec![light([2.0, 2.0, 50.0])]);
        let err = relight(&color, &sheet(8, 4, FACING), &color, &lights).unwrap_err();
        assert!(err.contains("normal") && err.contains("8x4"), "{err}");
        let err = relight(&color, &color, &sheet(4, 8, FACING), &lights).unwrap_err();
        assert!(err.contains("specular"), "{err}");
        let odd = sheet(6, 4, [1, 2, 3, 255]);
        let err = relight(&odd, &odd, &odd, &lights).unwrap_err();
        assert!(err.contains("multiple") && err.contains("6x4"), "{err}");
    }

    #[test]
    fn setup_reads_json_with_defaults() {
        let parsed: RelightSetup = serde_json::from_str(
            r#"{"frame":[64,64],"origin":[32,56],"lights":[{"offset":[1,2,3],"radius":10}]}"#,
        )
        .unwrap();
        assert_eq!(parsed.shininess, 16.0);
        assert_eq!(parsed.lights[0].color, [1.0; 3]);
        assert_eq!(parsed.lights[0].strength, 1.0);
    }
}
