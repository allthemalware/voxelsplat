//! CPU reference renderer: voxel cells -> grid-snapped splats -> RGBA image.
//!
//! Only IEEE basic operations are used, and every ordering is fully specified,
//! so output is byte-identical across platforms and thread counts.

use voxelsplat_contract::{RenderSettings, SpeckleMode};

use crate::{
    GridCoord,
    camera::Projector,
    linalg::{Vec3, dot},
    palette,
    scene::VoxelScene,
    speckle, speckle_gorecraft,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    /// Straight-alpha RGBA, row-major, top-left origin.
    pub rgba: Vec<u8>,
}

impl Image {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            rgba: vec![0; width as usize * height as usize * 4],
        }
    }

    /// Fills an opaque rectangle, clipped to the image.
    pub fn fill_rect(&mut self, x: i64, y: i64, w: u32, h: u32, color: [u8; 3]) {
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (x + i64::from(w)).min(i64::from(self.width));
        let y1 = (y + i64::from(h)).min(i64::from(self.height));
        for py in y0..y1 {
            for px in x0..x1 {
                let i = (py as usize * self.width as usize + px as usize) * 4;
                self.rgba[i..i + 3].copy_from_slice(&color);
                self.rgba[i + 3] = 255;
            }
        }
    }

    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let i = (y as usize * self.width as usize + x as usize) * 4;
        [
            self.rgba[i],
            self.rgba[i + 1],
            self.rgba[i + 2],
            self.rgba[i + 3],
        ]
    }

    /// Nearest-neighbour integer upscale for viewing.
    pub fn scaled(&self, factor: u32) -> Image {
        let f = factor.max(1) as usize;
        let mut out = Image::new(self.width * factor.max(1), self.height * factor.max(1));
        let row = self.width as usize * f * 4;
        for y in 0..self.height as usize {
            for x in 0..self.width as usize {
                let src = (y * self.width as usize + x) * 4;
                for dx in 0..f {
                    let dst = (y * f) * row + (x * f + dx) * 4;
                    out.rgba[dst..dst + 4].copy_from_slice(&self.rgba[src..src + 4]);
                }
            }
            for dy in 1..f {
                let (a, b) = out.rgba.split_at_mut((y * f + dy) * row);
                b[..row].copy_from_slice(&a[(y * f) * row..(y * f) * row + row]);
            }
        }
        out
    }
}

struct Splat {
    depth: f64,
    coord: GridCoord,
    /// Top-left pixel of the ink square in unpadded screen space.
    x: i64,
    y: i64,
    color: [u8; 3],
    halo: Option<[u8; 3]>,
    normal: [u8; 3],
    emission: [u8; 3],
}

/// Colour image plus auxiliary passes sharing its dimensions and splat coverage.
///
/// - `normal`: camera-rotated surface normal encoded as `round((n * 0.5 + 0.5) * 255)`.
/// - `depth`: grey `1..=255` (255 nearest) normalized over the drawn splats' depth range.
/// - `part_id`: red = low byte, green = high byte of `part_index + 1`; blue 0.
///
/// Auxiliary pixels are opaque only where an ink splat is visible (halos are excluded).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Passes {
    pub color: Image,
    pub normal: Image,
    pub depth: Image,
    pub part_id: Image,
    /// Unshaded palette colour for `emissive` and `style` roles; black elsewhere.
    pub emission: Image,
}

fn shade(color: [u8; 3], factor: f64) -> [f64; 3] {
    color.map(|c| f64::from(c) * factor)
}

fn to_u8(v: f64) -> u8 {
    (v + 0.5).floor().clamp(0.0, 255.0) as u8
}

pub fn render(scene: &VoxelScene, settings: &RenderSettings) -> Image {
    render_passes(scene, settings).color
}

pub fn render_passes(scene: &VoxelScene, settings: &RenderSettings) -> Passes {
    let projector = Projector::new(settings.camera, settings.tile_px);
    let s = i64::from(settings.splat_px);
    let size = f64::from(scene.grid.voxel_size);
    let origin = scene.grid.origin.map(f64::from);
    let look = &settings.look;
    let to_camera = projector.to_camera();
    let seed = scene.grid.seed;

    let bone = palette::lookup("bone", &settings.palette);
    let ash = palette::lookup("ash", &settings.palette);
    let style = palette::lookup("style", &settings.palette);
    let halo_bg = settings.outline;

    // (part depth, index, splats)
    let mut parts: Vec<(f64, usize, Vec<Splat>)> = Vec::new();
    for (index, part) in scene.parts.iter().enumerate() {
        let mut splats = Vec::with_capacity(part.cells.len());
        let mut centroid = [0.0; 3];
        for cell in &part.cells {
            let role = match cell.role {
                0 => part.role.as_str(),
                k => part.role_table[k as usize - 1].as_str(),
            };
            let base = palette::lookup(role, &settings.palette);
            let is_style = role == "style";
            let local = [
                origin[0] + (f64::from(cell.coord.x) + 0.5) * size,
                origin[1] + (f64::from(cell.coord.y) + 0.5) * size,
                origin[2] + (f64::from(cell.coord.z) + 0.5) * size,
            ];
            let center = projector.rotate(part.world.point(local));
            let mut normal: Vec3 = projector.rotate(part.world.direction(cell.normal));
            let mut facing = dot(normal, to_camera);
            if cell.two_sided && facing < 0.0 {
                normal = normal.map(|v| -v);
                facing = -facing;
            }
            for k in 0..3 {
                centroid[k] += center[k];
            }
            if facing <= 1e-6 {
                continue;
            }

            let (sx, sy) = projector.project(center);
            let kx = (sx / s as f64).round() as i64;
            let ky = (sy / s as f64).round() as i64;

            let class = projector.shade_class(normal);
            let factor = match class {
                1 => look.left_shade,
                2 => look.right_shade,
                _ => 1.0,
            };
            let fleck = f64::from(match look.speckle {
                SpeckleMode::Fnv => speckle(&part.id, cell.coord, seed),
                SpeckleMode::Gorecraft => speckle_gorecraft(cell.coord, index as u32),
            });
            let rgb = if is_style {
                shade(if fleck < look.fleck_light { ash } else { bone }, factor)
            } else {
                let mut c = shade(base, factor);
                if fleck < look.fleck_light {
                    let b = shade(bone, factor);
                    for k in 0..3 {
                        c[k] += (b[k] - c[k]) * look.fleck_blend;
                    }
                } else if fleck > 1.0 - look.fleck_dark {
                    c = c.map(|v| v * look.fleck_shade);
                }
                c
            };
            let encode = |v: f64| to_u8((v * 0.5 + 0.5) * 255.0);
            splats.push(Splat {
                normal: normal.map(encode),
                depth: projector.depth(center),
                coord: cell.coord,
                x: kx * s - s / 2,
                y: ky * s - s / 2,
                color: palette::quantize(rgb.map(to_u8), &settings.quantize),
                emission: if is_style || role == "emissive" {
                    base
                } else {
                    [0; 3]
                },
                halo: if is_style { Some(style) } else { halo_bg },
            });
        }
        let n = part.cells.len().max(1) as f64;
        let part_depth = projector.depth(centroid.map(|v| v / n));
        splats.sort_by(|a, b| a.depth.total_cmp(&b.depth).then(a.coord.cmp(&b.coord)));
        parts.push((part_depth, index, splats));
    }
    parts.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));

    let mut min = [i64::MAX; 2];
    let mut max = [i64::MIN; 2];
    for (_, _, splats) in &parts {
        for sp in splats {
            let halo_pad = if sp.halo.is_some() { s } else { 0 };
            min[0] = min[0].min(sp.x - halo_pad);
            min[1] = min[1].min(sp.y - halo_pad);
            max[0] = max[0].max(sp.x + s + halo_pad);
            max[1] = max[1].max(sp.y + s + halo_pad);
        }
    }
    if min[0] == i64::MAX {
        let blank = Image::new(1, 1);
        return Passes {
            color: blank.clone(),
            normal: blank.clone(),
            depth: blank.clone(),
            part_id: blank.clone(),
            emission: blank,
        };
    }
    let pad = i64::from(settings.padding_px);
    let width = (max[0] - min[0] + 2 * pad) as u32;
    let height = (max[1] - min[1] + 2 * pad) as u32;
    let mut image = Image::new(width, height);
    let mut normal = Image::new(width, height);
    let mut depth = Image::new(width, height);
    let mut part_id = Image::new(width, height);
    let mut emission = Image::new(width, height);
    let (far, near) = parts
        .iter()
        .flat_map(|(_, _, splats)| splats.iter().map(|sp| sp.depth))
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), d| {
            (lo.min(d), hi.max(d))
        });
    let ox = pad - min[0];
    let oy = pad - min[1];

    for (_, index, splats) in &parts {
        for sp in splats {
            if let Some(halo) = sp.halo {
                image.fill_rect(
                    sp.x + ox - s,
                    sp.y + oy - s,
                    (3 * s) as u32,
                    (3 * s) as u32,
                    halo,
                );
            }
        }
        for sp in splats {
            image.fill_rect(sp.x + ox, sp.y + oy, s as u32, s as u32, sp.color);
            let (x, y, w) = (sp.x + ox, sp.y + oy, s as u32);
            normal.fill_rect(x, y, w, w, sp.normal);
            let t = if near > far {
                (sp.depth - far) / (near - far)
            } else {
                1.0
            };
            let grey = (1.0 + t * 254.0 + 0.5).floor().clamp(1.0, 255.0) as u8;
            depth.fill_rect(x, y, w, w, [grey; 3]);
            emission.fill_rect(x, y, w, w, sp.emission);
            let id = *index as u32 + 1;
            part_id.fill_rect(x, y, w, w, [(id & 255) as u8, ((id >> 8) & 255) as u8, 0]);
        }
    }
    Passes {
        color: image,
        normal,
        depth,
        part_id,
        emission,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::build_voxel_scene;
    use voxelsplat_contract::Scene;

    fn cube_scene() -> Scene {
        serde_json::from_str(include_str!("../../../fixtures/cube.scene.json")).unwrap()
    }

    #[test]
    fn aux_passes_share_coverage_with_the_ink_splats() {
        let scene = build_voxel_scene(&cube_scene()).unwrap();
        let settings = RenderSettings {
            outline: None,
            ..RenderSettings::default()
        };
        let p = render_passes(&scene, &settings);
        assert_eq!(p.color, render(&scene, &settings));
        for pass in [&p.normal, &p.depth, &p.part_id, &p.emission] {
            assert_eq!((pass.width, pass.height), (p.color.width, p.color.height));
            // With no halo every opaque colour pixel is an ink pixel, so alpha must match.
            for (a, b) in p.color.rgba.chunks_exact(4).zip(pass.rgba.chunks_exact(4)) {
                assert_eq!(a[3], b[3]);
            }
        }
        let ids: Vec<u8> = p
            .part_id
            .rgba
            .chunks_exact(4)
            .filter(|c| c[3] == 255)
            .map(|c| c[0])
            .collect();
        assert!(ids.iter().all(|&i| i == 1));
        let depths: Vec<u8> = p
            .depth
            .rgba
            .chunks_exact(4)
            .filter(|c| c[3] == 255)
            .map(|c| c[0])
            .collect();
        assert_eq!(
            (depths.iter().min(), depths.iter().max()),
            (Some(&1), Some(&255))
        );
    }

    #[test]
    fn emission_pass_is_unshaded_for_emissive_roles_only() {
        let mut scene = cube_scene();
        let settings = RenderSettings::default();
        let dark = |s: &Scene| {
            let p = render_passes(&build_voxel_scene(s).unwrap(), &settings);
            p.emission
                .rgba
                .chunks_exact(4)
                .all(|c| c[0..3] == [0, 0, 0])
        };
        assert!(dark(&scene));
        scene.parts[0].role = "emissive".to_owned();
        assert!(!dark(&scene));
    }

    #[test]
    fn quantize_limits_ink_colours_to_the_palette() {
        let built = build_voxel_scene(&cube_scene()).unwrap();
        let pal = vec![[255, 0, 0], [0, 0, 255]];
        let settings = RenderSettings {
            outline: None,
            quantize: pal.clone(),
            ..RenderSettings::default()
        };
        let img = render(&built, &settings);
        let mut seen = 0;
        for c in img.rgba.chunks_exact(4).filter(|c| c[3] == 255) {
            assert!(pal.contains(&[c[0], c[1], c[2]]));
            seen += 1;
        }
        assert!(seen > 0);
    }

    #[test]
    fn gorecraft_speckle_mode_changes_flecks_but_not_coverage() {
        let built = build_voxel_scene(&cube_scene()).unwrap();
        let base = RenderSettings::default();
        let mut gore = base.clone();
        gore.look.speckle = SpeckleMode::Gorecraft;
        let (a, b) = (render(&built, &base), render(&built, &gore));
        assert_ne!(a, b);
        assert_eq!(render(&built, &gore), b);
        let alpha = |i: &Image| i.rgba.chunks_exact(4).map(|c| c[3]).collect::<Vec<_>>();
        assert_eq!(alpha(&a), alpha(&b));
    }

    #[test]
    fn rendering_is_deterministic_and_non_empty() {
        let scene = build_voxel_scene(&cube_scene()).unwrap();
        let settings = RenderSettings::default();
        let a = render(&scene, &settings);
        assert_eq!(a, render(&scene, &settings));
        assert!(a.rgba.chunks_exact(4).any(|p| p[3] == 255));
        assert!(a.width > 4 && a.height > 4);
    }

    #[test]
    fn per_triangle_roles_change_colours_without_changing_coverage() {
        let plain = cube_scene();
        let mut mixed = plain.clone();
        let mesh = &mut mixed.parts[0].mesh;
        mesh.role_table = vec!["rust".to_owned()];
        mesh.triangle_roles = vec![0; 12];
        mesh.triangle_roles[2] = 1;
        mesh.triangle_roles[3] = 1;
        let settings = RenderSettings::default();
        let a = render(&build_voxel_scene(&plain).unwrap(), &settings);
        let b = render(&build_voxel_scene(&mixed).unwrap(), &settings);
        assert_ne!(a, b);
        for (p, q) in a.rgba.chunks_exact(4).zip(b.rgba.chunks_exact(4)) {
            assert_eq!(p[3], q[3]);
        }
    }

    #[test]
    fn four_rotation_steps_match_zero() {
        let scene = build_voxel_scene(&cube_scene()).unwrap();
        let mut settings = RenderSettings::default();
        let zero = render(&scene, &settings);
        settings.camera.rotation_steps = 4;
        assert_eq!(zero, render(&scene, &settings));
    }

    #[test]
    fn empty_scene_renders_a_single_transparent_pixel() {
        let mut raw = cube_scene();
        raw.parts[0].mesh.triangles.clear();
        let scene = build_voxel_scene(&raw).unwrap();
        let image = render(&scene, &RenderSettings::default());
        assert_eq!((image.width, image.height), (1, 1));
        assert_eq!(image.pixel(0, 0)[3], 0);
    }

    #[test]
    fn disabling_the_outline_removes_halo_colour() {
        let scene = build_voxel_scene(&cube_scene()).unwrap();
        let settings = RenderSettings {
            outline: None,
            ..RenderSettings::default()
        };
        let image = render(&scene, &settings);
        assert!(
            !image
                .rgba
                .chunks_exact(4)
                .any(|p| p[3] == 255 && p[..3] == [16, 14, 20])
        );
    }

    #[test]
    fn scaling_replicates_pixels() {
        let mut i = Image::new(2, 1);
        i.fill_rect(0, 0, 1, 1, [9, 9, 9]);
        let s = i.scaled(2);
        assert_eq!((s.width, s.height), (4, 2));
        assert_eq!(s.pixel(1, 1), [9, 9, 9, 255]);
        assert_eq!(s.pixel(2, 0)[3], 0);
    }
}
