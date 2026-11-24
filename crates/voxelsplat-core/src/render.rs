//! CPU reference renderer: voxel cells -> grid-snapped splats -> RGBA image.
//!
//! Only IEEE basic operations are used, and every ordering is fully specified,
//! so output is byte-identical across platforms and thread counts.

use voxelsplat_contract::{RenderSettings, SnapMode, SpeckleMode};

use crate::{
    GridCoord,
    camera::Projector,
    linalg::{Vec3, dot},
    palette,
    scene::VoxelScene,
    speckle, speckle_gorecraft,
};

/// Largest accepted width or height of any image this crate produces.
pub const MAX_IMAGE_SIDE: u64 = 32_768;
/// Largest accepted pixel count of any image this crate produces (256 MiB of RGBA).
pub const MAX_IMAGE_PIXELS: u64 = 1 << 26;
/// Splats projected further than this many pixels from the scene origin are rejected.
const MAX_SCREEN_EXTENT: f64 = 1.0e9;
/// Bias of [`SnapMode::Stable`], in splats. A power of two, so adding it is exact for
/// every position within [`MAX_SCREEN_EXTENT`]; large enough to absorb the rounding
/// noise of near-identity rotations (Blender writes 90-degree turns with entries
/// around 4e-8), far too small to move a splat that is not on a half.
const STABLE_SNAP_BIAS: f64 = 1.0 / 65_536.0;

/// Snaps a position measured in splats to a whole splat index.
fn snap(v: f64, mode: SnapMode) -> f64 {
    match mode {
        SnapMode::Nearest => v.round(),
        SnapMode::Stable => (v + 0.5 + STABLE_SNAP_BIAS).floor(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenderError {
    /// The output would exceed [`MAX_IMAGE_SIDE`] or [`MAX_IMAGE_PIXELS`].
    ImageTooLarge { width: u64, height: u64 },
    /// A part projects too far from the scene origin to be drawn.
    PartTooFar { part_id: String },
}

impl std::fmt::Display for RenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ImageTooLarge { width, height } => write!(
                f,
                "image would be {width}x{height} pixels, over the limit of {MAX_IMAGE_SIDE} per side \
                 and {MAX_IMAGE_PIXELS} in total; lower tile_px, splat_px, padding_px or the scale, \
                 or bring the parts closer together"
            ),
            Self::PartTooFar { part_id } => write!(
                f,
                "part {part_id:?} projects more than {MAX_SCREEN_EXTENT} pixels from the scene origin"
            ),
        }
    }
}

impl std::error::Error for RenderError {}

/// Rejects image sizes that would need an unreasonable allocation.
pub fn check_size(width: u64, height: u64) -> Result<(), RenderError> {
    if width > MAX_IMAGE_SIDE
        || height > MAX_IMAGE_SIDE
        || width.saturating_mul(height) > MAX_IMAGE_PIXELS
    {
        return Err(RenderError::ImageTooLarge { width, height });
    }
    Ok(())
}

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
    pub fn scaled(&self, factor: u32) -> Result<Image, RenderError> {
        let factor = factor.max(1);
        let (width, height) = (
            u64::from(self.width) * u64::from(factor),
            u64::from(self.height) * u64::from(factor),
        );
        check_size(width, height)?;
        let f = factor as usize;
        let mut out = Image::new(width as u32, height as u32);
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
        Ok(out)
    }
}

/// A rendered image and the pixel position of the scene origin in it.
///
/// `origin` is measured in pixel edges from the image's top-left corner and may lie
/// outside the image. Frames of one animation share a fixed origin, so aligning frames
/// on it keeps static parts still; scaling an image by `k` scales its origin by `k`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub image: Image,
    pub origin: [i32; 2],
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
/// - `depth`: grey `1..=255` (255 nearest) normalized over the drawn splats' depth range,
///   or over a given [`DepthRange`] (see [`render_passes_with_depth`]).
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
    /// Where the scene origin lands; see [`Frame::origin`].
    pub origin: [i32; 2],
}

fn shade(color: [u8; 3], factor: f64) -> [f64; 3] {
    color.map(|c| f64::from(c) * factor)
}

fn to_u8(v: f64) -> u8 {
    (v + 0.5).floor().clamp(0.0, 255.0) as u8
}

pub fn render(scene: &VoxelScene, settings: &RenderSettings) -> Result<Image, RenderError> {
    Ok(render_passes(scene, settings)?.color)
}

/// Renders the colour image together with its scene-origin position.
pub fn render_frame(scene: &VoxelScene, settings: &RenderSettings) -> Result<Frame, RenderError> {
    let passes = render_passes(scene, settings)?;
    Ok(Frame {
        image: passes.color,
        origin: passes.origin,
    })
}

/// Camera depth range that the depth pass maps to grey 1 (`far`) through 255 (`near`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DepthRange {
    pub far: f64,
    pub near: f64,
}

impl DepthRange {
    /// The smallest range covering both.
    pub fn union(self, other: DepthRange) -> DepthRange {
        DepthRange {
            far: self.far.min(other.far),
            near: self.near.max(other.near),
        }
    }
}

/// Depth range of the splats a render would draw; `None` when it draws none.
pub fn depth_range(
    scene: &VoxelScene,
    settings: &RenderSettings,
) -> Result<Option<DepthRange>, RenderError> {
    Ok(range_of(&gather(scene, settings)?))
}

fn range_of(parts: &[(f64, usize, Vec<Splat>)]) -> Option<DepthRange> {
    parts
        .iter()
        .flat_map(|(_, _, splats)| splats.iter().map(|sp| sp.depth))
        .fold(None, |range: Option<DepthRange>, d| {
            let here = DepthRange { far: d, near: d };
            Some(range.map_or(here, |r| r.union(here)))
        })
}

/// Renders every pass, normalizing depth over this render's own splats.
pub fn render_passes(scene: &VoxelScene, settings: &RenderSettings) -> Result<Passes, RenderError> {
    render_passes_with_depth(scene, settings, None)
}

/// Renders every pass, mapping depth through `depth` when given (depths outside it
/// clamp to 1 or 255) or else over this render's own splats. Frames of one animation
/// rendered with the union of their [`depth_range`]s share one depth scale.
pub fn render_passes_with_depth(
    scene: &VoxelScene,
    settings: &RenderSettings,
    depth: Option<DepthRange>,
) -> Result<Passes, RenderError> {
    let parts = gather(scene, settings)?;
    let depth_range = depth.or_else(|| range_of(&parts));
    raster(&parts, settings, depth_range)
}

/// Projects, shades and orders the visible splats: parts back to front, each part's
/// splats back to front. Entries are (part depth, part index, splats).
fn gather(
    scene: &VoxelScene,
    settings: &RenderSettings,
) -> Result<Vec<(f64, usize, Vec<Splat>)>, RenderError> {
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
            if !(sx.abs() <= MAX_SCREEN_EXTENT && sy.abs() <= MAX_SCREEN_EXTENT) {
                return Err(RenderError::PartTooFar {
                    part_id: part.id.clone(),
                });
            }
            let kx = snap(sx / s as f64, settings.snap) as i64;
            let ky = snap(sy / s as f64, settings.snap) as i64;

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
    Ok(parts)
}

fn raster(
    parts: &[(f64, usize, Vec<Splat>)],
    settings: &RenderSettings,
    depth_range: Option<DepthRange>,
) -> Result<Passes, RenderError> {
    let s = i64::from(settings.splat_px);
    let mut min = [i64::MAX; 2];
    let mut max = [i64::MIN; 2];
    for (_, _, splats) in parts {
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
        return Ok(Passes {
            color: blank.clone(),
            normal: blank.clone(),
            depth: blank.clone(),
            part_id: blank.clone(),
            emission: blank,
            origin: [0, 0],
        });
    }
    let pad = i64::from(settings.padding_px);
    let (width, height) = (max[0] - min[0] + 2 * pad, max[1] - min[1] + 2 * pad);
    check_size(width as u64, height as u64)?;
    let (width, height) = (width as u32, height as u32);
    let mut image = Image::new(width, height);
    let mut normal = Image::new(width, height);
    let mut depth = Image::new(width, height);
    let mut part_id = Image::new(width, height);
    let mut emission = Image::new(width, height);
    let DepthRange { far, near } = depth_range.unwrap_or(DepthRange {
        far: 0.0,
        near: 0.0,
    });
    let ox = pad - min[0];
    let oy = pad - min[1];

    for (_, index, splats) in parts {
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
    // The scene origin projects to unpadded screen position (0, 0). Splats lie within
    // MAX_SCREEN_EXTENT of it and padding is capped, so the offsets fit in i32.
    Ok(Passes {
        color: image,
        normal,
        depth,
        part_id,
        emission,
        origin: [ox as i32, oy as i32],
    })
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
        let p = render_passes(&scene, &settings).unwrap();
        assert_eq!(p.color, render(&scene, &settings).unwrap());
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
            let p = render_passes(&build_voxel_scene(s).unwrap(), &settings).unwrap();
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
        let img = render(&built, &settings).unwrap();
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
        let (a, b) = (
            render(&built, &base).unwrap(),
            render(&built, &gore).unwrap(),
        );
        assert_ne!(a, b);
        assert_eq!(render(&built, &gore).unwrap(), b);
        let alpha = |i: &Image| i.rgba.chunks_exact(4).map(|c| c[3]).collect::<Vec<_>>();
        assert_eq!(alpha(&a), alpha(&b));
    }

    #[test]
    fn rendering_is_deterministic_and_non_empty() {
        let scene = build_voxel_scene(&cube_scene()).unwrap();
        let settings = RenderSettings::default();
        let a = render(&scene, &settings).unwrap();
        assert_eq!(a, render(&scene, &settings).unwrap());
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
        let a = render(&build_voxel_scene(&plain).unwrap(), &settings).unwrap();
        let b = render(&build_voxel_scene(&mixed).unwrap(), &settings).unwrap();
        assert_ne!(a, b);
        for (p, q) in a.rgba.chunks_exact(4).zip(b.rgba.chunks_exact(4)) {
            assert_eq!(p[3], q[3]);
        }
    }

    #[test]
    fn four_rotation_steps_match_zero() {
        let scene = build_voxel_scene(&cube_scene()).unwrap();
        let mut settings = RenderSettings::default();
        let zero = render(&scene, &settings).unwrap();
        settings.camera.rotation_steps = 4;
        assert_eq!(zero, render(&scene, &settings).unwrap());
    }

    #[test]
    fn empty_scene_renders_a_single_transparent_pixel() {
        let mut raw = cube_scene();
        raw.parts[0].mesh.triangles.clear();
        let scene = build_voxel_scene(&raw).unwrap();
        let image = render(&scene, &RenderSettings::default()).unwrap();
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
        let image = render(&scene, &settings).unwrap();
        assert!(
            !image
                .rgba
                .chunks_exact(4)
                .any(|p| p[3] == 255 && p[..3] == [16, 14, 20])
        );
    }

    #[test]
    fn oversized_images_are_rejected_instead_of_allocated() {
        assert!(check_size(MAX_IMAGE_SIDE, 1).is_ok());
        assert!(check_size(MAX_IMAGE_SIDE + 1, 1).is_err());
        assert!(check_size(16_384, 16_384).is_err());
        assert!(Image::new(8_192, 8_192).scaled(64).is_err());

        let mut far = cube_scene();
        far.parts[0].transform[3] = 1.0e30;
        let built = build_voxel_scene(&far).unwrap();
        assert!(matches!(
            render(&built, &RenderSettings::default()),
            Err(RenderError::PartTooFar { .. })
        ));

        let mut spread = cube_scene();
        let mut second = spread.parts[0].clone();
        second.id = "second".to_owned();
        second.transform[3] = 1.0e5;
        spread.parts.push(second);
        let built = build_voxel_scene(&spread).unwrap();
        assert!(matches!(
            render(&built, &RenderSettings::default()),
            Err(RenderError::ImageTooLarge { .. })
        ));
    }

    #[test]
    fn origin_stays_fixed_while_other_parts_move() {
        let mut scene = cube_scene();
        let mut moving = scene.parts[0].clone();
        moving.id = "moving".to_owned();
        moving.transform[3] = 3.0;
        scene.parts.push(moving);
        let settings = RenderSettings {
            outline: None,
            ..RenderSettings::default()
        };
        let frame = |offset: f32| {
            let mut s = scene.clone();
            s.parts[1].transform[3] += offset;
            render_passes(&build_voxel_scene(&s).unwrap(), &settings).unwrap()
        };
        let (a, b) = (frame(0.0), frame(3.0));
        assert_ne!(a.color.width, b.color.width);
        // The first part (id 1) never moves, so its pixels relative to the origin must match.
        let still = |p: &Passes| {
            let mut px = Vec::new();
            for y in 0..p.part_id.height {
                for x in 0..p.part_id.width {
                    if p.part_id.pixel(x, y) == [1, 0, 0, 255] {
                        let (rx, ry) = (x as i32 - p.origin[0], y as i32 - p.origin[1]);
                        px.push((rx, ry, p.color.pixel(x, y)));
                    }
                }
            }
            px
        };
        assert!(!still(&a).is_empty());
        assert_eq!(still(&a), still(&b));
    }

    fn trap_scene() -> Scene {
        serde_json::from_str(include_str!("../../../fixtures/trap.scene.json")).unwrap()
    }

    /// Moves the whole scene by `d` tiles. The grid is part-local, so cells (and speckle)
    /// are unchanged.
    fn shifted(scene: &Scene, d: [f32; 3]) -> Scene {
        let mut s = scene.clone();
        for part in s.parts.iter_mut().filter(|p| p.parent_id.is_none()) {
            for k in 0..3 {
                part.transform[4 * k + 3] += d[k];
            }
        }
        s
    }

    fn frame(scene: &Scene, snap: SnapMode) -> Frame {
        let settings = RenderSettings {
            snap,
            ..RenderSettings::default()
        };
        render_frame(&build_voxel_scene(scene).unwrap(), &settings).unwrap()
    }

    #[test]
    fn snap_rules_round_halves_as_documented() {
        assert_eq!(snap(-0.5, SnapMode::Nearest), -1.0);
        assert_eq!(snap(7.5, SnapMode::Nearest), 8.0);
        assert_eq!(snap(-0.5, SnapMode::Stable), 0.0);
        assert_eq!(snap(7.5, SnapMode::Stable), 8.0);
        assert_eq!(snap(0.5 - 1e-9, SnapMode::Stable), 1.0);
        assert_eq!(snap(0.5 - 1e-4, SnapMode::Stable), 0.0);
        assert_eq!(snap(-2.3, SnapMode::Stable), -2.0);
        assert_eq!(snap(2.7, SnapMode::Stable), 3.0);
    }

    #[test]
    fn stable_snap_moves_pixels_exactly_with_whole_tile_shifts() {
        let base = trap_scene();
        let a = frame(&base, SnapMode::Stable);
        // Iso with 32 px tiles: +X is (+16, +8) px, +Y is (+16, -8) px.
        for (d, px) in [([1.0, 0.0, 0.0], [16, 8]), ([0.0, -2.0, 0.0], [-32, 16])] {
            let b = frame(&shifted(&base, d), SnapMode::Stable);
            assert_eq!(a.image, b.image, "{d:?}");
            assert_eq!([a.origin[0] - b.origin[0], a.origin[1] - b.origin[1]], px);
        }
        // The default rule breaks this on the trap, which is why the stable rule exists.
        let n = frame(&base, SnapMode::Nearest);
        assert_ne!(
            n,
            frame(&shifted(&base, [1.0, 0.0, 0.0]), SnapMode::Nearest)
        );
    }

    #[test]
    fn stable_snap_ignores_rotation_noise() {
        // A quarter turn about Z, exact and as Blender stores it (cos 90 deg = -4.371139e-8).
        let turn = |c: f32| {
            let mut s = trap_scene();
            let m = &mut s.parts[0].transform;
            (m[0], m[1], m[4], m[5]) = (c, -1.0, 1.0, c);
            s
        };
        let (exact, noisy) = (turn(0.0), turn(-4.371_139e-8));
        // Snapping decides coverage. (Colours may still differ: the noise also breaks
        // exact ties between normal components and between splat depths.)
        let coverage = |f: Frame| {
            let alpha: Vec<u8> = f.image.rgba.chunks_exact(4).map(|p| p[3]).collect();
            (f.image.width, f.image.height, f.origin, alpha)
        };
        assert_eq!(
            coverage(frame(&exact, SnapMode::Stable)),
            coverage(frame(&noisy, SnapMode::Stable))
        );
    }

    #[test]
    fn scaling_replicates_pixels() {
        let mut i = Image::new(2, 1);
        i.fill_rect(0, 0, 1, 1, [9, 9, 9]);
        let s = i.scaled(2).unwrap();
        assert_eq!((s.width, s.height), (4, 2));
        assert_eq!(s.pixel(1, 1), [9, 9, 9, 255]);
        assert_eq!(s.pixel(2, 0)[3], 0);
    }
}
