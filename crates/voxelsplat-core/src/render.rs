//! CPU reference renderer: voxel cells -> grid-snapped splats -> RGBA image.
//!
//! Only IEEE basic operations are used, and every ordering is fully specified,
//! so output is byte-identical across platforms and thread counts.

use voxelsplat_contract::{Light, Lighting, NormalSpace, RenderSettings, SnapMode, SpeckleMode};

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

/// Linear light of each sRGB byte, times 65535, rounded. A fixed table keeps scene
/// lighting byte-identical on every platform, which `powf` does not promise.
const SRGB_TO_LINEAR: [u16; 256] = [
    0, 20, 40, 60, 80, 99, 119, 139, 159, 179, 199, 219, 241, 264, 288, 313, 340, 367, 396, 427,
    458, 491, 526, 562, 599, 637, 677, 718, 761, 805, 851, 898, 947, 997, 1048, 1101, 1156, 1212,
    1270, 1330, 1391, 1453, 1517, 1583, 1651, 1720, 1790, 1863, 1937, 2013, 2090, 2170, 2250, 2333,
    2418, 2504, 2592, 2681, 2773, 2866, 2961, 3058, 3157, 3258, 3360, 3464, 3570, 3678, 3788, 3900,
    4014, 4129, 4247, 4366, 4488, 4611, 4736, 4864, 4993, 5124, 5257, 5392, 5530, 5669, 5810, 5953,
    6099, 6246, 6395, 6547, 6700, 6856, 7014, 7174, 7335, 7500, 7666, 7834, 8004, 8177, 8352, 8528,
    8708, 8889, 9072, 9258, 9445, 9635, 9828, 10022, 10219, 10417, 10619, 10822, 11028, 11235,
    11446, 11658, 11873, 12090, 12309, 12530, 12754, 12980, 13209, 13440, 13673, 13909, 14146,
    14387, 14629, 14874, 15122, 15371, 15623, 15878, 16135, 16394, 16656, 16920, 17187, 17456,
    17727, 18001, 18277, 18556, 18837, 19121, 19407, 19696, 19987, 20281, 20577, 20876, 21177,
    21481, 21787, 22096, 22407, 22721, 23038, 23357, 23678, 24002, 24329, 24658, 24990, 25325,
    25662, 26001, 26344, 26688, 27036, 27386, 27739, 28094, 28452, 28813, 29176, 29542, 29911,
    30282, 30656, 31033, 31412, 31794, 32179, 32567, 32957, 33350, 33745, 34143, 34544, 34948,
    35355, 35764, 36176, 36591, 37008, 37429, 37852, 38278, 38706, 39138, 39572, 40009, 40449,
    40891, 41337, 41785, 42236, 42690, 43147, 43606, 44069, 44534, 45002, 45473, 45947, 46423,
    46903, 47385, 47871, 48359, 48850, 49344, 49841, 50341, 50844, 51349, 51858, 52369, 52884,
    53401, 53921, 54445, 54971, 55500, 56032, 56567, 57105, 57646, 58190, 58737, 59287, 59840,
    60396, 60955, 61517, 62082, 62650, 63221, 63795, 64372, 64952, 65535,
];

/// The sRGB byte whose linear light is nearest `linear` (1.0 = white); values above
/// white clip.
fn linear_to_srgb(linear: f64) -> u8 {
    let target = linear * 65535.0;
    // Count the midpoints between neighbouring table entries that lie below the target.
    let (mut low, mut high) = (0usize, 255usize);
    while low < high {
        let mid = (low + high) / 2;
        let midpoint = (f64::from(SRGB_TO_LINEAR[mid]) + f64::from(SRGB_TO_LINEAR[mid + 1])) / 2.0;
        if target > midpoint {
            low = mid + 1;
        } else {
            high = mid;
        }
    }
    low as u8
}

/// Scales a role colour by a light factor. Face shading scales the sRGB values, as it
/// always has; scene lighting (`linear`) scales linear light, as Blender does, so bright
/// light whitens a colour instead of shifting its hue.
fn shade(color: [u8; 3], factor: [f64; 3], linear: bool) -> [f64; 3] {
    [0, 1, 2].map(|k| {
        if linear {
            let light = f64::from(SRGB_TO_LINEAR[color[k] as usize]) / 65535.0;
            f64::from(linear_to_srgb(light * factor[k]))
        } else {
            f64::from(color[k]) * factor[k]
        }
    })
}

/// Light reaching a point with world normal `normal`, per channel; see [`Lighting`].
fn light_at(lighting: &Lighting, point: Vec3, normal: Vec3) -> [f64; 3] {
    let mut total = lighting.ambient;
    for light in &lighting.lights {
        let (towards, irradiance, color) = match light {
            Light::Sun {
                direction,
                color,
                strength,
            } => (direction.map(|v| -v), *strength, color),
            Light::Point {
                position,
                color,
                strength,
            } => {
                let offset = [0, 1, 2].map(|k| position[k] - point[k]);
                let distance_sq = dot(offset, offset).max(1e-6);
                (offset, strength / distance_sq, color)
            }
        };
        let Some(towards) = crate::linalg::normalize(towards) else {
            continue;
        };
        let cosine = dot(normal, towards).max(0.0);
        for k in 0..3 {
            total[k] += color[k] * irradiance * cosine / std::f64::consts::PI;
        }
    }
    if lighting.steps > 0 {
        let steps = f64::from(lighting.steps);
        total = total.map(|v| (v * steps).round() / steps);
    }
    total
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
    let lit = settings.lighting.is_some();
    let screen = projector.screen_axes();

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
            let world_point = part.world.point(local);
            let mut world_normal = part.world.direction(cell.normal);
            let center = projector.rotate(world_point);
            let mut normal: Vec3 = projector.rotate(world_normal);
            let mut facing = dot(normal, to_camera);
            if cell.two_sided && facing < 0.0 {
                normal = normal.map(|v| -v);
                world_normal = world_normal.map(|v| -v);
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

            let factor = match &settings.lighting {
                Some(lighting) => light_at(lighting, world_point, world_normal),
                None => {
                    [match projector.shade_class(normal) {
                        1 => look.left_shade,
                        2 => look.right_shade,
                        _ => 1.0,
                    }; 3]
                }
            };
            let fleck = f64::from(match look.speckle {
                SpeckleMode::Fnv => speckle(&part.id, cell.coord, seed),
                SpeckleMode::Gorecraft => speckle_gorecraft(cell.coord, index as u32),
            });
            let rgb = if is_style {
                shade(
                    if fleck < look.fleck_light { ash } else { bone },
                    factor,
                    lit,
                )
            } else {
                let mut c = shade(base, factor, lit);
                if fleck < look.fleck_light {
                    let b = shade(bone, factor, lit);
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
                normal: match settings.normal_space {
                    NormalSpace::World => normal,
                    NormalSpace::Screen => screen.map(|axis| dot(normal, axis)),
                }
                .map(encode),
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
    let h = i64::from(settings.halo_px());
    let mut min = [i64::MAX; 2];
    let mut max = [i64::MIN; 2];
    for (_, _, splats) in parts {
        for sp in splats {
            let halo_pad = if sp.halo.is_some() { h } else { 0 };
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
                    sp.x + ox - h,
                    sp.y + oy - h,
                    (s + 2 * h) as u32,
                    (s + 2 * h) as u32,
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
    if let Some(ascii) = &settings.ascii {
        // Ink is where a splat is visible; cells start at the splat grid through the
        // scene origin, so they keep their place from frame to frame.
        let ink: Vec<bool> = part_id.rgba.chunks_exact(4).map(|p| p[3] == 255).collect();
        let anchor = [ox - s / 2, oy - s / 2];
        crate::ascii::apply(
            &mut image,
            &ink,
            anchor,
            ascii.cell_splats * settings.splat_px,
            ascii,
        );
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
    fn outline_px_sets_how_far_halos_reach() {
        let scene = build_voxel_scene(&cube_scene()).unwrap();
        let with = |splat_px, outline_px| {
            let settings = RenderSettings {
                splat_px,
                outline_px,
                ..RenderSettings::default()
            };
            render_passes(&scene, &settings).unwrap()
        };
        // One splat is the default reach.
        assert_eq!(with(3, Some(3)), with(3, None));

        let (wide, thin) = (with(3, None), with(3, Some(1)));
        // The halo reaches 2 fewer pixels on every side, so the crop shrinks by 4 and
        // the origin moves 2 up and left; the ink is the same.
        assert_eq!(
            (thin.color.width + 4, thin.color.height + 4),
            (wide.color.width, wide.color.height)
        );
        assert_eq!(thin.origin.map(|v| v + 2), wide.origin);
        let ink = |p: &Passes, dx: u32| {
            p.part_id
                .rgba
                .chunks_exact(4)
                .enumerate()
                .filter(|(_, c)| c[3] == 255)
                .map(|(i, _)| {
                    let (x, y) = (i as u32 % p.color.width, i as u32 / p.color.width);
                    (x + dx, y + dx)
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(ink(&thin, 2), ink(&wide, 0));
        let opaque = |p: &Passes| p.color.rgba.chunks_exact(4).filter(|c| c[3] == 255).count();
        assert!(opaque(&thin) < opaque(&wide));
    }

    #[test]
    fn ascii_redraws_ink_only_and_keeps_the_passes() {
        use voxelsplat_contract::Ascii;
        let scene = build_voxel_scene(&cube_scene()).unwrap();
        let plain = render_passes(&scene, &RenderSettings::default()).unwrap();
        for background in [false, true] {
            let settings = RenderSettings {
                ascii: Some(Ascii {
                    cell_splats: 2,
                    background,
                    ..Ascii::default()
                }),
                ..RenderSettings::default()
            };
            let text = render_passes(&scene, &settings).unwrap();
            assert_eq!(text.origin, plain.origin);
            assert_eq!(
                (&text.normal, &text.depth, &text.part_id),
                (&plain.normal, &plain.depth, &plain.part_id)
            );
            assert_ne!(text.color, plain.color);
            let pixels = plain
                .color
                .rgba
                .chunks_exact(4)
                .zip(text.color.rgba.chunks_exact(4));
            for ((before, after), id) in pixels.zip(plain.part_id.rgba.chunks_exact(4)) {
                if id[3] != 255 {
                    assert_eq!(before, after, "halo and empty pixels stay");
                } else if background {
                    assert_eq!(after[3], 255, "a background keeps the silhouette solid");
                }
            }
        }
    }

    #[test]
    fn white_ambient_light_matches_unshaded_faces() {
        let scene = build_voxel_scene(&cube_scene()).unwrap();
        let flat = RenderSettings {
            look: voxelsplat_contract::Look {
                left_shade: 1.0,
                right_shade: 1.0,
                ..Default::default()
            },
            ..RenderSettings::default()
        };
        let lit = RenderSettings {
            lighting: Some(Lighting {
                lights: Vec::new(),
                ambient: [1.0; 3],
                steps: 0,
            }),
            ..RenderSettings::default()
        };
        assert_eq!(
            render(&scene, &lit).unwrap(),
            render(&scene, &flat).unwrap()
        );
        // A sun from straight above lights the cube unevenly, unlike the ambient light.
        let sun = RenderSettings {
            lighting: Some(Lighting {
                lights: vec![Light::Sun {
                    direction: [0.0, 0.0, -1.0],
                    color: [1.0; 3],
                    strength: std::f64::consts::PI,
                }],
                ambient: [0.0; 3],
                steps: 0,
            }),
            ..RenderSettings::default()
        };
        assert_ne!(render(&scene, &sun).unwrap(), render(&scene, &lit).unwrap());
    }

    #[test]
    fn screen_normals_face_the_viewer_and_only_change_the_normal_pass() {
        let scene = build_voxel_scene(&cube_scene()).unwrap();
        let world = render_passes(&scene, &RenderSettings::default()).unwrap();
        let settings = RenderSettings {
            normal_space: NormalSpace::Screen,
            ..RenderSettings::default()
        };
        let screen = render_passes(&scene, &settings).unwrap();
        assert_eq!(
            (&screen.color, &screen.depth, &screen.part_id),
            (&world.color, &world.depth, &world.part_id)
        );
        assert_ne!(screen.normal, world.normal);
        let visible: Vec<&[u8]> = screen
            .normal
            .rgba
            .chunks_exact(4)
            .filter(|p| p[3] == 255)
            .collect();
        // Every visible face points towards the viewer, so blue is above the middle.
        assert!(visible.iter().all(|p| p[2] > 128));
        // The iso camera's top faces (world +Z) lean up the screen: (0, 0.866, 0.5).
        assert!(visible.contains(&&[128u8, 238, 191, 255][..]));
    }

    #[test]
    fn linear_light_round_trips_and_clips() {
        for byte in 0..=255u8 {
            let light = f64::from(SRGB_TO_LINEAR[byte as usize]) / 65535.0;
            assert_eq!(linear_to_srgb(light), byte);
            assert_eq!(shade([byte; 3], [1.0; 3], true), [f64::from(byte); 3]);
        }
        assert_eq!(linear_to_srgb(0.0), 0);
        assert_eq!(linear_to_srgb(7.0), 255);
        // Half the light of white is mid-grey 188 in sRGB, not 128.
        assert_eq!(linear_to_srgb(0.5), 188);
        // Strong light keeps orange orange until the red channel clips.
        let [r, g, b] = shade([220, 135, 41], [1.2; 3], true);
        assert!(
            r > 230.0 && g > 145.0 && b >= 45.0 && g < 160.0,
            "{r} {g} {b}"
        );
    }

    #[test]
    fn light_follows_lambert_and_inverse_square() {
        use std::f64::consts::PI;
        let up = [0.0, 0.0, 1.0];
        let none = Lighting {
            lights: Vec::new(),
            ambient: [0.0; 3],
            steps: 0,
        };
        let sun = |direction, strength| Lighting {
            lights: vec![Light::Sun {
                direction,
                color: [1.0, 0.5, 0.0],
                strength,
            }],
            ..none.clone()
        };
        // Strength pi head-on gives a factor of 1, scaled by the light's colour.
        assert_eq!(
            light_at(&sun([0.0, 0.0, -1.0], PI), [0.0; 3], up),
            [1.0, 0.5, 0.0]
        );
        // Behind the face: nothing. At 60 degrees: half.
        assert_eq!(light_at(&sun([0.0, 0.0, 1.0], PI), [0.0; 3], up), [0.0; 3]);
        let tilted = light_at(&sun([0.0, -(3f64.sqrt()) / 2.0, -0.5], PI), [0.0; 3], up);
        assert!((tilted[0] - 0.5).abs() < 1e-12, "{tilted:?}");
        // A point light twice as far gives a quarter.
        let point = |z| Lighting {
            lights: vec![Light::Point {
                position: [0.0, 0.0, z],
                color: [1.0; 3],
                strength: PI,
            }],
            ..none.clone()
        };
        let near = light_at(&point(1.0), [0.0; 3], up)[0];
        let far = light_at(&point(2.0), [0.0; 3], up)[0];
        assert!((near - 1.0).abs() < 1e-12 && (far - 0.25).abs() < 1e-12);
        // Steps round to bands; ambient adds everywhere.
        let banded = Lighting {
            steps: 4,
            ambient: [0.1; 3],
            ..sun([0.0, 0.0, -1.0], PI * 0.33)
        };
        assert_eq!(light_at(&banded, [0.0; 3], up), [0.5, 0.25, 0.0]);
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
