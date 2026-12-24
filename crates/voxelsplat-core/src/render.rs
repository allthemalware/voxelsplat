//! CPU reference renderer: voxel cells -> grid-snapped splats -> RGBA image.
//!
//! Only IEEE basic operations are used, and every ordering is fully specified,
//! so output is byte-identical across platforms and thread counts.

use std::collections::BTreeMap;

use voxelsplat_contract::{
    CameraKind, Light, Lighting, LookPattern, MaterialLook, NormalSpace, RenderSettings,
    SeparationBy, SnapMode, SortMode, SpeckleMode, Surface,
};

use crate::{
    GridCoord,
    camera::Projector,
    linalg::{Vec3, dot},
    looks::{self, Fleck},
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
    /// The frames do not fit the requested sheet layout; the message says what is needed.
    Layout(String),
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
            Self::Layout(message) => f.write_str(message),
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

    /// Fills a rectangle with one RGBA value, clipped to the image.
    pub fn fill_rect_rgba(&mut self, x: i64, y: i64, w: u32, h: u32, rgba: [u8; 4]) {
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (x + i64::from(w)).min(i64::from(self.width));
        let y1 = (y + i64::from(h)).min(i64::from(self.height));
        for py in y0..y1 {
            for px in x0..x1 {
                let i = (py as usize * self.width as usize + px as usize) * 4;
                self.rgba[i..i + 4].copy_from_slice(&rgba);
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
    /// Halo colour and how far it reaches past the splat, in pixels.
    halo: Option<([u8; 3], i64)>,
    normal: [u8; 3],
    emission: [u8; 3],
    specular: [u8; 4],
    /// Index of the part in the scene.
    part: u32,
    /// Number of the splat's role, in order of first use.
    role: u32,
    /// How bright the ink is against the role's colour, 128 being equal.
    brightness: u8,
}

/// Brightness of a colour, for comparing an ink to its role's colour.
fn luminance(c: [u8; 3]) -> f64 {
    0.2126 * f64::from(c[0]) + 0.7152 * f64::from(c[1]) + 0.0722 * f64::from(c[2])
}

/// `round(128 * luminance(ink) / luminance(base))`, at most 255; 128 for a black base.
fn brightness_of(ink: [u8; 3], base: [u8; 3]) -> u8 {
    let reference = luminance(base);
    if reference <= 0.0 {
        return 128;
    }
    to_u8(128.0 * luminance(ink) / reference)
}

/// Colour image plus auxiliary passes sharing its dimensions and splat coverage.
///
/// - `normal`: camera-rotated surface normal encoded as `round((n * 0.5 + 0.5) * 255)`.
/// - `depth`: grey `1..=255` (255 nearest) normalized over the drawn splats' depth range,
///   or over a given [`DepthRange`] (see [`render_passes_with_depth`]).
/// - `part_id`: red = low byte, green = high byte of `part_index + 1`; blue 0.
///
/// - `specular` (1.5): specular colour in RGB, `mix(4% grey, role colour, metallic)`
///   times `1 - roughness`, and gloss `round((1 - roughness) * 255)` in alpha.
///
/// Auxiliary pixels are written only where an ink splat is visible (halos are
/// excluded). In `specular` the alpha is the gloss, so a matte surface is transparent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Passes {
    pub color: Image,
    pub normal: Image,
    pub depth: Image,
    pub part_id: Image,
    /// Unshaded palette colour for `emissive` and `style` roles; black elsewhere.
    pub emission: Image,
    /// Specular colour and gloss for a 2D engine's specular slot.
    pub specular: Image,
    /// Roles: red is the number of the pixel's role (the index in `role_names` plus 1),
    /// green is `round(128 * luminance(ink) / luminance(role colour))` up to 255, taken
    /// before the palette; blue 0. Transparent where an outline or a separation line
    /// covers the sprite, and outside it.
    pub roles: Image,
    /// The role of each number in `roles`, in order of first use.
    pub role_names: Vec<String>,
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
        let Some((towards, irradiance, color)) = light_terms(light, point) else {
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

/// A light's unit direction towards `point`'s side, its irradiance there and its colour.
fn light_terms(light: &Light, point: Vec3) -> Option<(Vec3, f64, [f64; 3])> {
    let (towards, irradiance, color) = match light {
        Light::Sun {
            direction,
            color,
            strength,
        } => (direction.map(|v| -v), *strength, *color),
        Light::Point {
            position,
            color,
            strength,
        } => {
            let offset = [0, 1, 2].map(|k| position[k] - point[k]);
            let distance_sq = dot(offset, offset).max(1e-6);
            (offset, strength / distance_sq, *color)
        }
    };
    crate::linalg::normalize(towards).map(|towards| (towards, irradiance, color))
}

/// `x` to the power `n` by repeated squaring: basic operations only, in a fixed order.
fn power(mut x: f64, mut n: u32) -> f64 {
    let mut result = 1.0;
    while n > 0 {
        if n & 1 == 1 {
            result *= x;
        }
        x *= x;
        n >>= 1;
    }
    result
}

/// Blinn-Phong highlight exponent of a roughness: 2 (rough) to 128 (smooth).
fn highlight_exponent(roughness: f64) -> u32 {
    let gloss = 1.0 - roughness;
    2 + (gloss * gloss * 126.0).round() as u32
}

/// Linear specular reflectance of a surface, per channel: `mix(4%, role colour,
/// metallic) * (1 - roughness)`.
fn specular_reflectance(surface: &Surface, base: [u8; 3]) -> [f64; 3] {
    base.map(|c| {
        let role = f64::from(SRGB_TO_LINEAR[c as usize]) / 65535.0;
        (0.04 + (role - 0.04) * surface.metallic) * (1.0 - surface.roughness)
    })
}

/// Highlights the lights add to a point, per channel in linear light, as a Blinn-Phong
/// lobe towards the camera. `normal` and `to_camera` are in the camera's turned space;
/// `turn` brings a world vector there.
fn highlights_at(
    lighting: &Lighting,
    turn: impl Fn(Vec3) -> Vec3,
    point: Vec3,
    normal: Vec3,
    to_camera: Vec3,
    exponent: u32,
) -> [f64; 3] {
    let mut total = [0.0; 3];
    for light in &lighting.lights {
        let Some((towards, irradiance, color)) = light_terms(light, point) else {
            continue;
        };
        let towards = turn(towards);
        if dot(normal, towards) <= 0.0 {
            continue;
        }
        let Some(half) = crate::linalg::normalize([0, 1, 2].map(|k| towards[k] + to_camera[k]))
        else {
            continue;
        };
        let lobe = power(dot(normal, half).max(0.0), exponent);
        for k in 0..3 {
            total[k] += color[k] * irradiance * lobe / std::f64::consts::PI;
        }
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

/// The shadow a scene throws on the ground (z = 0 of the scene) as black pixels, the rest
/// empty. A point at height `z` has its shadow `to[0] * z` to the right in the picture and
/// `to[1] * z` towards the viewer, which is down the picture (see
/// [`Projector::ground_axes`]), whichever way the scene is turned.
///
/// Every cell of a part with `casts[part index]` (parts it does not list cast) whose centre
/// is above the ground counts, whichever way its surface faces. Its cube is carried along
/// the light onto the ground and the splats whose centres lie inside it are filled, so
/// cubes that touch leave no gap. There is no halo and no padding. The origin is that of
/// [`render_frame`] for the same scene and settings.
pub fn render_shadow(
    scene: &VoxelScene,
    settings: &RenderSettings,
    to: [f64; 2],
    casts: &[bool],
) -> Result<Frame, RenderError> {
    let projector = Projector::new(settings.camera, settings.tile_px);
    let [right, down] = projector.ground_axes();
    let slant = [0, 1].map(|k| to[0] * right[k] + to[1] * down[k]);
    // Linear: the point goes along the light to the ground, then to the screen.
    let to_screen = |v: Vec3| {
        let v = projector.rotate(v);
        projector.project([v[0] + v[2] * slant[0], v[1] + v[2] * slant[1], 0.0])
    };
    let s = i64::from(settings.splat_px);
    let size = f64::from(scene.grid.voxel_size);
    let origin = scene.grid.origin.map(f64::from);
    let mut found: Vec<(i64, i64)> = Vec::new();
    for (index, part) in scene.parts.iter().enumerate() {
        if !casts.get(index).copied().unwrap_or(true) {
            continue;
        }
        let cube = Cube::new(to_screen, &part.world, size, s as f64, &part.id)?;
        let mut mine: Vec<(i64, i64)> = Vec::new();
        for cell in &part.cells {
            let local = [
                origin[0] + (f64::from(cell.coord.x) + 0.5) * size,
                origin[1] + (f64::from(cell.coord.y) + 0.5) * size,
                origin[2] + (f64::from(cell.coord.z) + 0.5) * size,
            ];
            let centre = part.world.point(local);
            if centre[2].is_nan() || centre[2] <= 0.0 {
                continue;
            }
            let (sx, sy) = to_screen(centre);
            if !(sx.abs() <= MAX_SCREEN_EXTENT && sy.abs() <= MAX_SCREEN_EXTENT) {
                return Err(RenderError::PartTooFar {
                    part_id: part.id.clone(),
                });
            }
            mine.extend(cube.reach((sx / s as f64, sy / s as f64)));
        }
        mine.sort_unstable_by_key(|&(x, y)| (y, x));
        mine.dedup();
        found.extend(mine);
    }
    found.sort_unstable_by_key(|&(x, y)| (y, x));
    found.dedup();
    let (Some(min_x), Some(max_x), Some(min_y), Some(max_y)) = (
        found.iter().map(|p| p.0).min(),
        found.iter().map(|p| p.0).max(),
        found.iter().map(|p| p.1).min(),
        found.iter().map(|p| p.1).max(),
    ) else {
        return Ok(Frame {
            image: Image::new(1, 1),
            origin: [0, 0],
        });
    };
    let (width, height) = ((max_x - min_x + 1) * s, (max_y - min_y + 1) * s);
    check_size(width as u64, height as u64)?;
    let mut image = Image::new(width as u32, height as u32);
    for &(kx, ky) in &found {
        image.fill_rect(
            (kx - min_x) * s,
            (ky - min_y) * s,
            s as u32,
            s as u32,
            [0; 3],
        );
    }
    // A splat sits at `k * s - s / 2` in screen space, as in `gather`.
    let at = |k: i64| s / 2 - k * s;
    Ok(Frame {
        image,
        origin: [at(min_x) as i32, at(min_y) as i32],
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
    Ok(range_of(&gather(scene, settings)?.parts))
}

/// Where scene points land in a render, as `[x, y, z]` in pixels from the scene origin:
/// `x` to the right, `y` down, and `z` how far the point is in front of the origin, along
/// the ground towards the viewer (for the top camera: how high it is). It is measured
/// before `scale`, and the origin of a [`Frame`] is the position of `[0, 0]`.
pub fn place_points(points: &[Vec3], settings: &RenderSettings) -> Vec<[f64; 3]> {
    let projector = Projector::new(settings.camera, settings.tile_px);
    let towards = projector.towards_viewer();
    let tile = projector.tile_px();
    points
        .iter()
        .map(|&p| {
            let rotated = projector.rotate(p);
            let (x, y) = projector.project(rotated);
            [x, y, dot(rotated, towards) * tile]
        })
        .collect()
}

/// The smallest rectangle around the splats of each part of a render, as
/// `[x, y, width, height]` in pixels from the scene origin, or `None` for a part with no
/// splat. It leaves out halos and counts splats that other parts hide.
pub fn part_bounds(
    scene: &VoxelScene,
    settings: &RenderSettings,
) -> Result<Vec<Option<[i64; 4]>>, RenderError> {
    let s = i64::from(settings.splat_px);
    let mut bounds = vec![None; scene.parts.len()];
    for (_, index, splats) in gather(scene, settings)?.parts {
        let mut found: Option<[i64; 4]> = None;
        for sp in &splats {
            let [x0, y0, x1, y1] = found.unwrap_or([sp.x, sp.y, sp.x + s, sp.y + s]);
            found = Some([
                x0.min(sp.x),
                y0.min(sp.y),
                x1.max(sp.x + s),
                y1.max(sp.y + s),
            ]);
        }
        bounds[index] = found.map(|[x0, y0, x1, y1]| [x0, y0, x1 - x0, y1 - y0]);
    }
    Ok(bounds)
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
    let Gathered { parts, names } = gather(scene, settings)?;
    let depth_range = depth.or_else(|| range_of(&parts));
    let touch = touch_of(scene, settings);
    Ok(raster(&parts, names, settings, (depth_range, touch), None, false)?.0)
}

/// How far apart in depth two touching surfaces can seem: a cell, or a splat where
/// splats are larger than cells. An iso tile is 1/sqrt(2) as wide as its diamond.
fn touch_of(scene: &VoxelScene, settings: &RenderSettings) -> f64 {
    let tile = f64::from(settings.tile_px)
        * match settings.camera.kind {
            CameraKind::Iso => std::f64::consts::FRAC_1_SQRT_2,
            _ => 1.0,
        };
    f64::from(scene.grid.voxel_size).max(f64::from(settings.splat_px) / tile)
}

/// The part index that [`Drawn::last`] holds for a pixel no part drew.
pub const NO_PART: u32 = u32::MAX;

/// A render and, for each pixel of its colour image, the part that drew it last.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Drawn {
    pub passes: Passes,
    /// Row by row, the index of the part whose ink or outline was drawn last on the pixel,
    /// or [`NO_PART`]. Separation lines and the palette lock recolour pixels without
    /// changing it.
    pub last: Vec<u32>,
}

/// The splats of a scene, worked out once so that sets of its parts can be drawn from them.
/// A set keeps the role numbers and the depth range of the whole scene, whichever parts it
/// leaves out.
pub struct Splats {
    gathered: Gathered,
    touch: f64,
}

/// Works out the splats of every part of `scene`.
pub fn gather_splats(scene: &VoxelScene, settings: &RenderSettings) -> Result<Splats, RenderError> {
    Ok(Splats {
        gathered: gather(scene, settings)?,
        touch: touch_of(scene, settings),
    })
}

impl Splats {
    /// Depth range of all the splats; `None` when there are none.
    pub fn depth_range(&self) -> Option<DepthRange> {
        range_of(&self.gathered.parts)
    }

    /// Draws the parts that `only` marks (by part index; a missing entry is false), or all
    /// of them. `settings` are those the splats were worked out with.
    pub fn draw(
        &self,
        settings: &RenderSettings,
        depth: Option<DepthRange>,
        only: Option<&[bool]>,
    ) -> Result<Drawn, RenderError> {
        let (passes, last) = raster(
            &self.gathered.parts,
            self.gathered.names.clone(),
            settings,
            (depth.or_else(|| self.depth_range()), self.touch),
            only,
            true,
        )?;
        Ok(Drawn { passes, last })
    }
}

/// The fleck a cell takes and the roles whose colours replace its light and dark shades.
/// Roles without a look keep the speckle driven by `look`.
fn fleck_of<'a>(
    settings: &'a RenderSettings,
    role: &str,
    (coord, normal, part_index): (GridCoord, Vec3, u32),
    (part_id, salt): (&str, u32),
    grid_seed: u32,
) -> (Fleck, Option<&'a str>, Option<&'a str>) {
    let look = &settings.look;
    let named = settings.role_looks.get(role);
    let defined: Option<&MaterialLook> = named.and_then(|name| settings.looks.get(name));
    let builtin = match defined {
        Some(_) => None,
        None => named.and_then(|name| looks::builtin(name)),
    };
    let material = defined.or(builtin.as_ref());
    let (light_role, dark_role) = defined.map_or((None, None), |m| {
        (m.light_role.as_deref(), m.dark_role.as_deref())
    });
    let (light, dark) = material.map_or((look.fleck_light, look.fleck_dark), |m| {
        (
            m.light.unwrap_or(look.fleck_light),
            m.dark.unwrap_or(look.fleck_dark),
        )
    });
    let kind = match material {
        Some(m) if m.pattern != LookPattern::Flecks => {
            looks::classify(m, light, dark, coord, normal, salt)
        }
        _ => {
            // Seed 0 is the plain speckle; other seeds move the flecks around.
            let seed = material.map_or(0, |m| m.seed);
            let value = f64::from(match look.speckle {
                SpeckleMode::Fnv => {
                    speckle(part_id, coord, grid_seed ^ seed.wrapping_mul(0x9e37_79b1))
                }
                SpeckleMode::Gorecraft => {
                    speckle_gorecraft(coord, part_index ^ seed.wrapping_mul(0x9e37_79b1))
                }
            });
            if value < light {
                Fleck::Light
            } else if value > 1.0 - dark {
                Fleck::Dark
            } else {
                Fleck::Base
            }
        }
    };
    (kind, light_role, dark_role)
}

/// A cell's projected cube in splat units: three half-edges, whose sums and reach bound
/// the splats whose centres fall inside it.
struct Cube {
    edges: [(f64, f64); 3],
    /// For each edge, the sum over all edges of `|cross(e_j, e_i)|`.
    bound: [f64; 3],
    half_width: f64,
    half_height: f64,
}

/// Where a splat's centre is sampled, in splats: a little left and up, so a centre on the
/// edge between two cells has exactly one owner.
const SAMPLE_X: f64 = 1.0 / 65_536.0;
const SAMPLE_Y: f64 = 5.0 / 524_288.0;

impl Cube {
    /// `to_screen` maps a vector of the scene's space to pixels; it must be linear.
    fn new(
        to_screen: impl Fn(Vec3) -> (f64, f64),
        world: &crate::linalg::Mat4,
        voxel_size: f64,
        splat_px: f64,
        part_id: &str,
    ) -> Result<Self, RenderError> {
        let m = &world.0;
        let half = voxel_size / 2.0;
        let edge = |axis: usize| {
            let mut d = [0.0; 3];
            d[axis] = half;
            let linear = [
                m[0] * d[0] + m[1] * d[1] + m[2] * d[2],
                m[4] * d[0] + m[5] * d[1] + m[6] * d[2],
                m[8] * d[0] + m[9] * d[1] + m[10] * d[2],
            ];
            let (x, y) = to_screen(linear);
            (x / splat_px, y / splat_px)
        };
        let edges = [edge(0), edge(1), edge(2)];
        let cross = |a: (f64, f64), b: (f64, f64)| a.0 * b.1 - a.1 * b.0;
        let bound = [0, 1, 2].map(|i| {
            let mut sum = 0.0;
            for e in edges {
                sum += cross(e, edges[i]).abs();
            }
            sum
        });
        let half_width = edges[0].0.abs() + edges[1].0.abs() + edges[2].0.abs();
        let half_height = edges[0].1.abs() + edges[1].1.abs() + edges[2].1.abs();
        let limit = MAX_SCREEN_EXTENT / splat_px;
        if !(half_width <= limit && half_height <= limit) {
            return Err(RenderError::PartTooFar {
                part_id: part_id.to_owned(),
            });
        }
        Ok(Self {
            edges,
            bound,
            half_width,
            half_height,
        })
    }

    /// The splats whose sampled centres lie inside the cube projected around `c`.
    fn reach(&self, c: (f64, f64)) -> Vec<(i64, i64)> {
        let lo_x = (c.0 - self.half_width).floor() as i64 - 1;
        let hi_x = (c.0 + self.half_width).ceil() as i64 + 1;
        let lo_y = (c.1 - self.half_height).floor() as i64 - 1;
        let hi_y = (c.1 + self.half_height).ceil() as i64 + 1;
        let mut found = Vec::new();
        for ky in lo_y..=hi_y {
            for kx in lo_x..=hi_x {
                let q = (kx as f64 - SAMPLE_X - c.0, ky as f64 - SAMPLE_Y - c.1);
                let inside = (0..3).all(|i| {
                    let e = self.edges[i];
                    if e.0 * e.0 + e.1 * e.1 <= 1e-18 {
                        return true;
                    }
                    (q.0 * e.1 - q.1 * e.0).abs() <= self.bound[i] + 1e-9
                });
                if inside {
                    found.push((kx, ky));
                }
            }
        }
        found
    }
}

/// Projects, shades and orders the visible splats: parts back to front, each part's
/// splats back to front. Entries are (part depth, part index, splats).
fn gather(scene: &VoxelScene, settings: &RenderSettings) -> Result<Gathered, RenderError> {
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
    let halo_reach = i64::from(settings.halo_px());
    let lit = settings.lighting.is_some();
    let screen = projector.screen_axes();
    let mut role_numbers: BTreeMap<&str, u32> = BTreeMap::new();
    let cover = projector.covers_cells();

    // (part depth, index, splats)
    let mut parts: Vec<(f64, usize, Vec<Splat>)> = Vec::new();
    for (index, part) in scene.parts.iter().enumerate() {
        let salt = looks::part_salt(&part.id);
        let part_outline = settings.part_outlines.get(&part.id);
        let mut splats = Vec::with_capacity(part.cells.len());
        let mut centroid = [0.0; 3];
        let cube = if cover {
            Some(Cube::new(
                |v| projector.project(projector.rotate(v)),
                &part.world,
                size,
                s as f64,
                &part.id,
            )?)
        } else {
            None
        };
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
            let reach = cube
                .as_ref()
                .map(|cube| cube.reach((sx / s as f64, sy / s as f64)));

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
            let surface = settings.surfaces.get(role);
            let reflectance = surface.map(|surface| specular_reflectance(surface, base));
            // Metal takes its colour from the highlight, not from diffuse light.
            let diffuse = match surface {
                Some(surface) if lit => factor.map(|v| v * (1.0 - surface.metallic)),
                _ => factor,
            };

            let (kind, light_role, dark_role) = fleck_of(
                settings,
                role,
                (cell.coord, cell.normal, index as u32),
                (&part.id, salt),
                seed,
            );
            let rgb = if is_style {
                shade(if kind == Fleck::Light { ash } else { bone }, diffuse, lit)
            } else {
                let mut c = shade(base, diffuse, lit);
                match kind {
                    Fleck::Light => {
                        if let Some(name) = light_role {
                            c = shade(palette::lookup(name, &settings.palette), diffuse, lit);
                        } else {
                            let b = shade(bone, diffuse, lit);
                            for k in 0..3 {
                                c[k] += (b[k] - c[k]) * look.fleck_blend;
                            }
                        }
                    }
                    Fleck::Dark => {
                        if let Some(name) = dark_role {
                            c = shade(palette::lookup(name, &settings.palette), diffuse, lit);
                        } else {
                            c = c.map(|v| v * look.fleck_shade);
                        }
                    }
                    Fleck::Base => {}
                }
                c
            };
            let mut ink = rgb.map(to_u8);
            if let (Some(lighting), Some(reflectance), Some(surface)) =
                (&settings.lighting, reflectance, surface)
            {
                let lobe = highlights_at(
                    lighting,
                    |v| projector.rotate(v),
                    world_point,
                    normal,
                    to_camera,
                    highlight_exponent(surface.roughness),
                );
                if lobe.iter().any(|&v| v > 0.0) {
                    ink = [0, 1, 2].map(|k| {
                        let diffuse = f64::from(SRGB_TO_LINEAR[ink[k] as usize]) / 65535.0;
                        linear_to_srgb(diffuse + reflectance[k] * lobe[k])
                    });
                }
            }
            let specular = surface.map_or([0; 4], |surface| {
                let grey = 0.04 * 255.0;
                let mut out = [0; 4];
                for k in 0..3 {
                    let mixed = grey + (f64::from(base[k]) - grey) * surface.metallic;
                    out[k] = to_u8(mixed * (1.0 - surface.roughness));
                }
                out[3] = to_u8((1.0 - surface.roughness) * 255.0);
                out
            });
            // A part's entry beats its roles' entries, which beat the global outline.
            let halo_colour = if is_style { Some(style) } else { halo_bg };
            let halo = match part_outline.or_else(|| settings.role_outlines.get(role)) {
                None => halo_colour.map(|c| (c, halo_reach)),
                Some(None) => None,
                Some(Some(entry)) => entry
                    .color
                    .or(halo_colour)
                    .map(|c| (c, entry.px.map_or(halo_reach, i64::from))),
            };
            let next_role = role_numbers.len() as u32;
            let role_number = *role_numbers.entry(role).or_insert(next_role);
            let brightness = brightness_of(ink, base);
            let encode = |v: f64| to_u8((v * 0.5 + 0.5) * 255.0);
            let splat = |kx: i64, ky: i64| Splat {
                normal: match settings.normal_space {
                    NormalSpace::World => normal,
                    NormalSpace::Screen => screen.map(|axis| dot(normal, axis)),
                }
                .map(encode),
                depth: projector.depth(center),
                coord: cell.coord,
                x: kx * s - s / 2,
                y: ky * s - s / 2,
                color: palette::quantize(ink, &settings.quantize),
                emission: if is_style || role == "emissive" {
                    base
                } else {
                    [0; 3]
                },
                specular,
                halo,
                part: index as u32,
                role: role_number,
                brightness,
            };
            match reach {
                Some(reach) => {
                    for (kx, ky) in reach {
                        splats.push(splat(kx, ky));
                    }
                }
                None => {
                    let kx = snap(sx / s as f64, settings.snap) as i64;
                    let ky = snap(sy / s as f64, settings.snap) as i64;
                    splats.push(splat(kx, ky));
                }
            }
        }
        let n = part.cells.len().max(1) as f64;
        let part_depth = projector.depth(centroid.map(|v| v / n));
        splats.sort_by(|a, b| {
            a.depth
                .total_cmp(&b.depth)
                .then(a.coord.cmp(&b.coord))
                .then(a.y.cmp(&b.y))
                .then(a.x.cmp(&b.x))
        });
        parts.push((part_depth, index, splats));
    }
    parts.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let mut names = vec![String::new(); role_numbers.len()];
    for (name, number) in role_numbers {
        names[number as usize] = name.to_owned();
    }
    Ok(Gathered { parts, names })
}

/// The visible splats of a scene and the roles their numbers stand for.
struct Gathered {
    /// (part depth, part index, splats), back to front.
    parts: Vec<(f64, usize, Vec<Splat>)>,
    /// The role of each splat role number, in order of first use.
    names: Vec<String>,
}

/// Colours the ink pixels that lie within `px` pixels (a square reach) of a visible
/// pixel of another section that is farther from the camera, so overlapping sections
/// read apart. `section` is `u32::MAX` where there is no ink.
fn draw_separation(
    (image, roles): (&mut Image, &mut Image),
    section: &[u32],
    depth: &[f64],
    px: u32,
    color: [u8; 3],
) {
    let (width, height) = (image.width as i64, image.height as i64);
    let reach = i64::from(px);
    let mut marked = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let i = (y * width + x) as usize;
            if section[i] == u32::MAX {
                continue;
            }
            let behind = (y - reach).max(0)..=(y + reach).min(height - 1);
            let found = behind.into_iter().any(|ny| {
                ((x - reach).max(0)..=(x + reach).min(width - 1)).any(|nx| {
                    let j = (ny * width + nx) as usize;
                    section[j] != u32::MAX && section[j] != section[i] && depth[j] < depth[i]
                })
            });
            if found {
                marked.push(i);
            }
        }
    }
    for i in marked {
        image.rgba[i * 4..i * 4 + 3].copy_from_slice(&color);
        roles.rgba[i * 4..i * 4 + 4].fill(0);
    }
}

fn raster(
    parts: &[(f64, usize, Vec<Splat>)],
    role_names: Vec<String>,
    settings: &RenderSettings,
    (depth_range, touch): (Option<DepthRange>, f64),
    only: Option<&[bool]>,
    track: bool,
) -> Result<(Passes, Vec<u32>), RenderError> {
    let s = i64::from(settings.splat_px);
    let used = |index: usize| only.is_none_or(|only| only.get(index).copied().unwrap_or(false));
    let mut min = [i64::MAX; 2];
    let mut max = [i64::MIN; 2];
    for (_, _, splats) in parts.iter().filter(|(_, index, _)| used(*index)) {
        for sp in splats {
            let halo_pad = sp.halo.map_or(0, |(_, reach)| reach);
            min[0] = min[0].min(sp.x - halo_pad);
            min[1] = min[1].min(sp.y - halo_pad);
            max[0] = max[0].max(sp.x + s + halo_pad);
            max[1] = max[1].max(sp.y + s + halo_pad);
        }
    }
    if min[0] == i64::MAX {
        let blank = Image::new(1, 1);
        let passes = Passes {
            color: blank.clone(),
            normal: blank.clone(),
            depth: blank.clone(),
            part_id: blank.clone(),
            emission: blank.clone(),
            specular: blank.clone(),
            roles: blank,
            role_names,
            origin: [0, 0],
        };
        return Ok((passes, if track { vec![NO_PART] } else { Vec::new() }));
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
    let mut specular = Image::new(width, height);
    let mut roles = Image::new(width, height);
    // Which section and how deep each ink pixel is, for separation lines.
    let separation = settings.separation.as_ref();
    let pixels = width as usize * height as usize;
    let mut section = vec![u32::MAX; if separation.is_some() { pixels } else { 0 }];
    let mut section_depth = vec![0.0f64; section.len()];
    // The part that drew each pixel last, when asked for.
    let mut last = vec![NO_PART; if track { pixels } else { 0 }];
    let DepthRange { far, near } = depth_range.unwrap_or(DepthRange {
        far: 0.0,
        near: 0.0,
    });
    let ox = pad - min[0];
    let oy = pad - min[1];

    // The grey level a depth has in the depth pass.
    let level = |d: f64| -> u8 {
        let t = if near > far {
            (d - far) / (near - far)
        } else {
            1.0
        };
        (1.0 + t * 254.0 + 0.5).floor().clamp(1.0, 255.0) as u8
    };

    // Records `part` as the last to draw the square at (x, y) with the given side.
    let mark = |last: &mut [u32], x: i64, y: i64, side: i64, part: u32| {
        for py in y.max(0)..(y + side).min(i64::from(height)) {
            for px in x.max(0)..(x + side).min(i64::from(width)) {
                last[py as usize * width as usize + px as usize] = part;
            }
        }
    };

    // Draws one splat's ink into every pass.
    macro_rules! draw_ink {
        ($sp:expr) => {{
            let sp: &Splat = $sp;
            image.fill_rect(sp.x + ox, sp.y + oy, s as u32, s as u32, sp.color);
            let (x, y, w) = (sp.x + ox, sp.y + oy, s as u32);
            normal.fill_rect(x, y, w, w, sp.normal);
            let grey = level(sp.depth);
            depth.fill_rect(x, y, w, w, [grey; 3]);
            emission.fill_rect(x, y, w, w, sp.emission);
            specular.fill_rect_rgba(x, y, w, w, sp.specular);
            roles.fill_rect(x, y, w, w, [(sp.role + 1).min(255) as u8, sp.brightness, 0]);
            if let Some(separation) = separation {
                let id = match separation.by {
                    SeparationBy::Part => sp.part,
                    SeparationBy::Role => sp.role,
                };
                for py in y.max(0)..(y + s).min(i64::from(height)) {
                    for px in x.max(0)..(x + s).min(i64::from(width)) {
                        let i = py as usize * width as usize + px as usize;
                        section[i] = id;
                        section_depth[i] = sp.depth;
                    }
                }
            }
            let id = sp.part + 1;
            part_id.fill_rect(x, y, w, w, [(id & 255) as u8, ((id >> 8) & 255) as u8, 0]);
            if track {
                mark(&mut last, x, y, w as i64, sp.part);
            }
        }};
    }

    if settings.sort == SortMode::Splat {
        // Every splat of the scene, nearest last. The sort is stable, so equal depths keep
        // the order they have inside their part.
        let mut order: Vec<(&usize, &Splat)> = parts
            .iter()
            .filter(|(_, index, _)| used(*index))
            .flat_map(|(_, index, splats)| splats.iter().map(move |sp| (index, sp)))
            .collect();
        order.sort_by(|a, b| a.1.depth.total_cmp(&b.1.depth).then(a.0.cmp(b.0)));
        // The part and depth of the ink last drawn on each pixel.
        let mut owner = vec![u32::MAX; pixels];
        let mut owner_depth = vec![0.0f64; pixels];
        for &(index, sp) in &order {
            draw_ink!(sp);
            let (x, y) = (sp.x + ox, sp.y + oy);
            for py in y.max(0)..(y + s).min(i64::from(height)) {
                for px in x.max(0)..(x + s).min(i64::from(width)) {
                    let i = py as usize * width as usize + px as usize;
                    owner[i] = *index as u32;
                    owner_depth[i] = sp.depth;
                }
            }
        }
        // A halo covers empty pixels and ink of other parts that is clearly farther away
        // than its splat, so parts that touch, like a prop and its floor, get no line
        // where they meet.
        for &(index, sp) in &order {
            let Some((halo, reach)) = sp.halo else {
                continue;
            };
            let margin = touch * (1.0 + reach as f64 / s as f64);
            let (x, y) = (sp.x + ox - reach, sp.y + oy - reach);
            let side = s + 2 * reach;
            for py in y.max(0)..(y + side).min(i64::from(height)) {
                for px in x.max(0)..(x + side).min(i64::from(width)) {
                    let i = py as usize * width as usize + px as usize;
                    if owner[i] != u32::MAX
                        && (owner[i] == *index as u32 || owner_depth[i] + margin >= sp.depth)
                    {
                        continue;
                    }
                    image.rgba[i * 4..i * 4 + 3].copy_from_slice(&halo);
                    image.rgba[i * 4 + 3] = 255;
                    roles.rgba[i * 4..i * 4 + 4].fill(0);
                    if track {
                        last[i] = sp.part;
                    }
                }
            }
        }
    } else {
        for (_, _, splats) in parts.iter().filter(|(_, index, _)| used(*index)) {
            for sp in splats {
                if let Some((halo, reach)) = sp.halo {
                    let side = (s + 2 * reach) as u32;
                    let (x, y) = (sp.x + ox - reach, sp.y + oy - reach);
                    image.fill_rect(x, y, side, side, halo);
                    roles.fill_rect_rgba(x, y, side, side, [0; 4]);
                    if track {
                        mark(&mut last, x, y, i64::from(side), sp.part);
                    }
                }
            }
            for sp in splats {
                draw_ink!(sp);
            }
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
    if let Some(separation) = separation {
        draw_separation(
            (&mut image, &mut roles),
            &section,
            &section_depth,
            separation.px,
            separation.color,
        );
    }
    if let Some(lock) = &settings.palette_lock {
        crate::lock::apply(
            &mut image,
            [ox - s / 2, oy - s / 2],
            settings.splat_px,
            lock,
        );
    }
    // The scene origin projects to unpadded screen position (0, 0). Splats lie within
    // MAX_SCREEN_EXTENT of it and padding is capped, so the offsets fit in i32.
    let passes = Passes {
        color: image,
        normal,
        depth,
        part_id,
        emission,
        specular,
        roles,
        role_names,
        origin: [ox as i32, oy as i32],
    };
    Ok((passes, last))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::build_voxel_scene;
    use voxelsplat_contract::{MaterialLook, Scene, SectionOutline, Separation};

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

    fn v15(mut scene: Scene) -> Scene {
        scene.format_version = "1.5.0".to_owned();
        scene
    }

    fn colour_count(image: &Image, rgb: [u8; 3]) -> usize {
        image
            .rgba
            .chunks_exact(4)
            .filter(|p| p[3] == 255 && p[..3] == rgb)
            .count()
    }

    #[test]
    fn the_plain_flecks_look_is_todays_speckle_and_seeds_move_it() {
        let scene = v15(trap_scene());
        let plain = RenderSettings::default();
        let draw = |settings: &RenderSettings| {
            render(&build_voxel_scene(&scene).unwrap(), settings).unwrap()
        };
        let mut named = plain.clone();
        for role in ["ash", "copper", "style"] {
            named
                .role_looks
                .insert(role.to_owned(), "flecks".to_owned());
        }
        assert_eq!(draw(&named), draw(&plain));
        named.looks.insert(
            "flecks".to_owned(),
            MaterialLook {
                seed: 4,
                ..MaterialLook::default()
            },
        );
        assert_ne!(draw(&named), draw(&plain));
        named
            .role_looks
            .values_mut()
            .for_each(|v| *v = "none".to_owned());
        let none = draw(&named);
        let colours: std::collections::BTreeSet<[u8; 3]> = none
            .rgba
            .chunks_exact(4)
            .map(|p| [p[0], p[1], p[2]])
            .collect();
        assert!(
            colours.len()
                < draw(&plain)
                    .rgba
                    .chunks_exact(4)
                    .map(|p| [p[0], p[1], p[2]])
                    .collect::<std::collections::BTreeSet<_>>()
                    .len()
        );
    }

    #[test]
    fn looks_stay_fixed_to_the_part_when_it_moves_by_whole_tiles() {
        let base = v15(trap_scene());
        let mut settings = RenderSettings::default();
        for (role, look) in [("ash", "plates"), ("copper", "grain"), ("style", "mottle")] {
            settings.role_looks.insert(role.to_owned(), look.to_owned());
        }
        let draw =
            |scene: &Scene| render_frame(&build_voxel_scene(scene).unwrap(), &settings).unwrap();
        let a = draw(&base);
        for d in [[1.0, 0.0, 0.0], [0.0, -2.0, 0.0]] {
            let b = draw(&shifted(&base, d));
            assert_eq!(a.image, b.image, "{d:?}");
        }
    }

    #[test]
    fn a_null_part_outline_removes_that_parts_halo_and_no_other() {
        let scene = v15(trap_scene());
        let built = build_voxel_scene(&scene).unwrap();
        let (base, ram, crest) = ([250, 1, 1], [1, 250, 1], [1, 1, 250]);
        let mut settings = RenderSettings::default();
        for (id, color) in [("base", base), ("ram", ram), ("crest", crest)] {
            settings.part_outlines.insert(
                id.to_owned(),
                Some(SectionOutline {
                    color: Some(color),
                    px: None,
                }),
            );
        }
        let all = render_passes(&built, &settings).unwrap();
        settings.part_outlines.insert("ram".to_owned(), None);
        let cut = render_passes(&built, &settings).unwrap();
        assert!(colour_count(&all.color, ram) > 0);
        assert_eq!(colour_count(&cut.color, ram), 0);
        // The other parts' halos are all still there (the ram's used to hide some).
        assert!(colour_count(&cut.color, base) >= colour_count(&all.color, base));
        assert!(colour_count(&cut.color, crest) >= colour_count(&all.color, crest));
        assert!(colour_count(&cut.color, base) > 0 && colour_count(&cut.color, crest) > 0);
    }

    #[test]
    fn role_outlines_split_a_part_by_role_and_parts_beat_roles() {
        let mut scene = v15(trap_scene());
        let mesh = &mut scene.parts[0].mesh;
        mesh.role_table = vec!["rust".to_owned()];
        mesh.triangle_roles = vec![0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1];
        let built = build_voxel_scene(&scene).unwrap();
        let red = [250, 1, 1];
        let mut settings = RenderSettings::default();
        settings.role_outlines.insert(
            "rust".to_owned(),
            Some(SectionOutline {
                color: Some(red),
                px: None,
            }),
        );
        assert!(colour_count(&render(&built, &settings).unwrap(), red) > 0);
        settings.part_outlines.insert("base".to_owned(), None);
        assert_eq!(colour_count(&render(&built, &settings).unwrap(), red), 0);
    }

    fn two_cubes(shift: f32) -> VoxelScene {
        let mut scene = v15(cube_scene());
        let mut other = scene.parts[0].clone();
        other.id = "near".to_owned();
        other.transform[3] = shift;
        scene.parts.push(other);
        build_voxel_scene(&scene).unwrap()
    }

    #[test]
    fn separation_marks_the_nearer_section_where_sections_overlap_only() {
        let line = [1, 2, 3];
        let settings = RenderSettings {
            outline: None,
            separation: Some(Separation {
                by: SeparationBy::Part,
                color: line,
                px: 1,
            }),
            ..RenderSettings::default()
        };
        let plain = RenderSettings {
            separation: None,
            ..settings.clone()
        };
        let touching = two_cubes(0.5);
        let with = render_passes(&touching, &settings).unwrap();
        let without = render_passes(&touching, &plain).unwrap();
        assert!(colour_count(&with.color, line) > 0);
        assert_eq!(colour_count(&without.color, line), 0);
        // Only ink changes colour: coverage and the passes stay as they were.
        assert_eq!(with.part_id, without.part_id);
        assert_eq!(with.depth, without.depth);
        for (a, b) in with
            .color
            .rgba
            .chunks_exact(4)
            .zip(without.color.rgba.chunks_exact(4))
        {
            assert_eq!(a[3], b[3]);
        }
        // The lines lie on the nearer part's ink next to the farther part's.
        let id = with.part_id.rgba.chunks_exact(4);
        for (p, id) in with.color.rgba.chunks_exact(4).zip(id) {
            if p[..3] == line && p[3] == 255 {
                assert_eq!(id[3], 255);
            }
        }
        // Far apart, nothing overlaps and nothing is drawn.
        let apart = two_cubes(20.0);
        assert_eq!(
            colour_count(&render_passes(&apart, &settings).unwrap().color, line),
            0
        );
    }

    #[test]
    fn specular_encodes_colour_and_gloss_from_metallic_and_roughness() {
        let mut scene = v15(cube_scene());
        scene.parts[0].role = "copper".to_owned();
        let built = build_voxel_scene(&scene).unwrap();
        let copper = [192, 120, 56];
        let seen = |metallic: f64, roughness: f64| {
            let mut settings = RenderSettings::default();
            settings.surfaces.insert(
                "copper".to_owned(),
                Surface {
                    metallic,
                    roughness,
                },
            );
            let p = render_passes(&built, &settings).unwrap();
            let ink: Vec<[u8; 4]> = p
                .specular
                .rgba
                .chunks_exact(4)
                .zip(p.part_id.rgba.chunks_exact(4))
                .filter(|(_, id)| id[3] == 255)
                .map(|(s, _)| [s[0], s[1], s[2], s[3]])
                .collect();
            assert!(!ink.is_empty());
            assert!(ink.iter().all(|px| *px == ink[0]));
            // Nothing outside the ink.
            assert!(
                p.specular
                    .rgba
                    .chunks_exact(4)
                    .zip(p.part_id.rgba.chunks_exact(4))
                    .all(|(s, id)| id[3] == 255 || s == [0; 4])
            );
            ink[0]
        };
        assert_eq!(seen(0.0, 0.0), [10, 10, 10, 255]);
        assert_eq!(seen(1.0, 0.0), [copper[0], copper[1], copper[2], 255]);
        assert_eq!(seen(0.0, 1.0), [0, 0, 0, 0]);
        assert_eq!(seen(1.0, 1.0), [0, 0, 0, 0]);
        assert_eq!(seen(1.0, 0.5), [96, 60, 28, 128]);
        // No surface entry reads as matte.
        let p = render_passes(&built, &RenderSettings::default()).unwrap();
        assert!(p.specular.rgba.iter().all(|&b| b == 0));
    }

    #[test]
    fn metal_loses_its_diffuse_light_and_gains_a_highlight() {
        let mut scene = v15(cube_scene());
        scene.parts[0].role = "copper".to_owned();
        let built = build_voxel_scene(&scene).unwrap();
        let lighting = Lighting {
            lights: vec![Light::Sun {
                direction: [-0.6, 0.6, -0.5],
                color: [1.0; 3],
                strength: 3.0,
            }],
            ambient: [0.3; 3],
            steps: 0,
        };
        let draw = |surface: Option<Surface>| {
            let mut settings = RenderSettings {
                outline: None,
                lighting: Some(lighting.clone()),
                ..RenderSettings::default()
            };
            if let Some(surface) = surface {
                settings.surfaces.insert("copper".to_owned(), surface);
            }
            render(&built, &settings).unwrap()
        };
        let sum = |i: &Image| -> u64 {
            i.rgba
                .chunks_exact(4)
                .filter(|p| p[3] == 255)
                .map(|p| u64::from(p[0]) + u64::from(p[1]) + u64::from(p[2]))
                .sum()
        };
        let matte = draw(None);
        // A default surface is matte and changes nothing.
        assert_eq!(matte, draw(Some(Surface::default())));
        let metal = draw(Some(Surface {
            metallic: 1.0,
            roughness: 1.0,
        }));
        assert!(sum(&metal) < sum(&matte) / 4, "no diffuse left");
        let polished = draw(Some(Surface {
            metallic: 0.0,
            roughness: 0.1,
        }));
        assert!(sum(&polished) > sum(&matte), "highlights add light");
    }

    #[test]
    fn exponents_and_powers_use_basic_operations() {
        assert_eq!(highlight_exponent(1.0), 2);
        assert_eq!(highlight_exponent(0.0), 128);
        assert_eq!(highlight_exponent(0.5), 2 + 32);
        assert_eq!(power(0.5, 10), 1.0 / 1024.0);
        assert_eq!(power(3.0, 0), 1.0);
    }

    #[test]
    fn every_feature_together_is_the_same_on_every_run() {
        let scene = v15(trap_scene());
        let built = build_voxel_scene(&scene).unwrap();
        let mut settings = RenderSettings::default();
        settings
            .role_looks
            .insert("ash".to_owned(), "plates".to_owned());
        settings.surfaces.insert(
            "copper".to_owned(),
            Surface {
                metallic: 0.5,
                roughness: 0.3,
            },
        );
        settings.lighting = Some(Lighting::default());
        settings.separation = Some(Separation::default());
        settings.part_outlines.insert("ram".to_owned(), None);
        let a = render_passes(&built, &settings).unwrap();
        assert_eq!(a, render_passes(&built, &settings).unwrap());
    }

    fn near(got: [f64; 3], want: [f64; 3]) {
        assert!(
            got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-9),
            "{got:?} is not {want:?}"
        );
    }

    #[test]
    fn points_are_placed_by_an_iso_camera() {
        let settings = RenderSettings {
            tile_px: 32,
            ..RenderSettings::default()
        };
        let placed = place_points(&[[0.0; 3], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]], &settings);
        near(placed[0], [0.0; 3]);
        // One tile to the front is half a diamond across and a quarter down, and as far
        // towards the viewer as to the right.
        near(placed[1], [16.0, 8.0, 16.0]);
        // Height alone brings nothing nearer.
        near(placed[2], [0.0, -16.0 / (2.0_f64 / 3.0).sqrt(), 0.0]);
    }

    #[test]
    fn points_are_placed_by_a_tilt_camera_and_turn_with_the_view() {
        let mut settings = RenderSettings {
            tile_px: 16,
            ..RenderSettings::default()
        };
        settings.camera.kind = CameraKind::Tilt;
        settings.camera.ground = Some(0.6);
        settings.camera.height = Some(0.8);
        near(
            place_points(&[[0.125, 0.25, 0.6]], &settings)[0],
            [4.0, -6.48, 2.0],
        );
        // A quarter turn counter-clockwise takes (x, y) to (-y, x).
        settings.camera.rotation_steps = 1;
        near(
            place_points(&[[0.125, 0.25, 0.6]], &settings)[0],
            [2.0, 16.0 * (0.6 * -0.25 - 0.48), -4.0],
        );
    }

    #[test]
    fn bounds_cover_a_part_that_another_part_hides() {
        let mut scene = cube_scene();
        let mut front = scene.parts[0].clone();
        front.id = "front".to_owned();
        scene.parts.push(front);
        let mut nothing = scene.parts[0].clone();
        nothing.id = "nothing".to_owned();
        nothing.mesh = voxelsplat_contract::TriMesh::default();
        scene.parts.push(nothing);
        let settings = RenderSettings {
            outline: None,
            ..RenderSettings::default()
        };
        let built = build_voxel_scene(&scene).unwrap();
        let bounds = part_bounds(&built, &settings).unwrap();
        assert_eq!(bounds.len(), 3);
        // The second part draws over the first, which still has the same box.
        assert!(bounds[0].is_some());
        assert_eq!(bounds[0], bounds[1]);
        assert_eq!(bounds[2], None);
        // Without halos or padding the box is the image, placed by the origin.
        let passes = render_passes(&built, &settings).unwrap();
        let pad = i64::from(settings.padding_px);
        let [x, y, w, h] = bounds[0].unwrap();
        assert_eq!(
            [w + 2 * pad, h + 2 * pad],
            [
                i64::from(passes.color.width),
                i64::from(passes.color.height)
            ]
        );
        assert_eq!(
            [
                i64::from(passes.origin[0]) + x,
                i64::from(passes.origin[1]) + y
            ],
            [pad, pad]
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

    /// Left, top, right and bottom of the shadow, in pixels from the scene origin.
    fn shadow_bounds(frame: &Frame) -> [i32; 4] {
        let [ox, oy] = frame.origin;
        [
            -ox,
            -oy,
            frame.image.width as i32 - ox,
            frame.image.height as i32 - oy,
        ]
    }

    fn shadow_settings(kind: CameraKind) -> RenderSettings {
        let mut settings = RenderSettings {
            tile_px: 16,
            splat_px: 1,
            ..RenderSettings::default()
        };
        settings.camera.kind = kind;
        settings
    }

    #[test]
    fn a_shadow_is_black_and_leans_along_the_light_on_a_tilted_camera() {
        let scene = small_cube(0.0);
        let mut settings = shadow_settings(CameraKind::Tilt);
        settings.camera.ground = Some(0.5);
        let at = |to: [f64; 2]| render_shadow(&scene, &settings, to, &[true]).unwrap();
        let plain = at([0.0, 0.0]);
        let [left, top, right, bottom] = shadow_bounds(&plain);
        // The cube stands on the ground, a tile wide and deep: 16 by 8 pixels.
        assert_eq!((right - left, bottom - top), (16, 8));
        assert!(
            plain
                .image
                .rgba
                .chunks_exact(4)
                .all(|p| p == [0, 0, 0, 255])
        );
        // Its top is a tile up, so it lies `to` away: half a tile right and towards the
        // viewer, which is down the picture and half as deep.
        let lean = shadow_bounds(&at([0.5, 0.5]));
        assert_eq!(lean, [left, top, right + 8, bottom + 4]);
        // Opposite lights lean the other way.
        let back = shadow_bounds(&at([-0.5, -0.5]));
        assert_eq!(back, [left - 8, top - 4, right, bottom]);
        // A part left out casts nothing.
        let none = render_shadow(&scene, &settings, [0.5, 0.5], &[false]).unwrap();
        assert!(none.image.rgba.chunks_exact(4).all(|p| p[3] == 0));
    }

    #[test]
    fn a_shadow_on_an_iso_camera_moves_along_the_diamond() {
        let scene = small_cube(0.0);
        let settings = shadow_settings(CameraKind::Iso);
        let at =
            |to: [f64; 2]| shadow_bounds(&render_shadow(&scene, &settings, to, &[true]).unwrap());
        let plain = at([0.0, 0.0]);
        let moved = at([1.0, 0.0]);
        // One tile to the right across the picture is 16 / sqrt 2 pixels.
        let across = 16.0 / 2.0_f64.sqrt();
        assert_eq!(
            (moved[0], moved[1], moved[3]),
            (plain[0], plain[1], plain[3])
        );
        assert!((f64::from(moved[2] - plain[2]) - across).abs() <= 1.0);
    }

    #[test]
    fn nothing_below_the_ground_casts_a_shadow() {
        let settings = shadow_settings(CameraKind::Top);
        let low = small_cube(1.0);
        let frame = render_shadow(&low, &settings, [0.5, 0.0], &[true]).unwrap();
        assert!(frame.image.rgba.chunks_exact(4).all(|p| p[3] == 0));
        let up = render_shadow(&small_cube(0.0), &settings, [0.5, 0.0], &[true]).unwrap();
        assert!(up.image.rgba.chunks_exact(4).any(|p| p[3] == 255));
    }

    /// A cube a hair smaller than a tile, `drop` tiles lower, so that its cells (half a
    /// tile) are two to a side and none spill over the edge.
    fn small_cube(drop: f32) -> VoxelScene {
        let mut scene = cube_scene();
        for (i, p) in scene.parts[0].mesh.positions.iter_mut().enumerate() {
            *p = *p * 0.98 + 0.01 - if i % 3 == 2 { drop } else { 0.0 };
        }
        build_voxel_scene(&scene).unwrap()
    }

    fn outlined(sort: SortMode) -> RenderSettings {
        RenderSettings {
            outline: Some([1, 2, 3]),
            sort,
            ..RenderSettings::default()
        }
    }

    #[test]
    fn roles_are_empty_under_outlines_in_both_sort_modes() {
        let scene = build_voxel_scene(&cube_scene()).unwrap();
        for sort in [SortMode::Part, SortMode::Splat] {
            let p = render_passes(&scene, &outlined(sort)).unwrap();
            assert_eq!(p.role_names, ["ash"]);
            let mut outline = 0;
            let mut ink = 0;
            for (c, r) in p
                .color
                .rgba
                .chunks_exact(4)
                .zip(p.roles.rgba.chunks_exact(4))
            {
                if c[3] == 0 {
                    assert_eq!(r[3], 0);
                } else if c[..3] == [1, 2, 3] {
                    outline += 1;
                    assert_eq!(r, [0, 0, 0, 0]);
                } else {
                    ink += 1;
                    assert_eq!((r[0], r[2], r[3]), (1, 0, 255));
                }
            }
            assert!(outline > 0 && ink > 0);
        }
    }

    #[test]
    fn separation_lines_have_no_role() {
        let scene = two_cubes(0.5);
        let settings = RenderSettings {
            outline: None,
            separation: Some(Separation {
                px: 1,
                color: [4, 5, 6],
                ..Separation::default()
            }),
            ..RenderSettings::default()
        };
        let p = render_passes(&scene, &settings).unwrap();
        let lines = p
            .color
            .rgba
            .chunks_exact(4)
            .zip(p.roles.rgba.chunks_exact(4))
            .filter(|(c, _)| c[..3] == [4, 5, 6] && c[3] > 0)
            .inspect(|(_, r)| assert_eq!(r[3], 0))
            .count();
        assert!(lines > 0);
    }

    #[test]
    fn a_role_pixel_under_lighting_tells_how_bright_it_is() {
        let scene = build_voxel_scene(&cube_scene()).unwrap();
        let settings = RenderSettings {
            outline: None,
            lighting: Some(Lighting {
                lights: vec![Light::Sun {
                    direction: [0.0, 0.0, -1.0],
                    color: [1.0; 3],
                    strength: std::f64::consts::PI,
                }],
                ambient: [0.2; 3],
                steps: 0,
            }),
            ..RenderSettings::default()
        };
        let p = render_passes(&scene, &settings).unwrap();
        let base = crate::palette::lookup("ash", &settings.palette);
        let mut greens = std::collections::BTreeSet::new();
        for (c, r) in p
            .color
            .rgba
            .chunks_exact(4)
            .zip(p.roles.rgba.chunks_exact(4))
        {
            if c[3] == 0 {
                continue;
            }
            // Nothing quantizes the colour, so the pixel is the ink itself.
            let expected = (128.0 * luminance([c[0], c[1], c[2]]) / luminance(base)).round();
            assert_eq!(f64::from(r[1]), expected.min(255.0));
            greens.insert(r[1]);
        }
        assert!(greens.len() > 1, "{greens:?}");
    }

    #[test]
    fn the_part_that_drew_a_pixel_last_includes_outlines_in_both_sort_modes() {
        // Fine cells and far enough apart in depth for an outline to cross the other cube.
        let mut scene = v15(cube_scene());
        scene.grid.voxel_size = 0.125;
        let mut other = scene.parts[0].clone();
        other.id = "near".to_owned();
        other.transform[3] = 1.0;
        scene.parts.push(other);
        let scene = build_voxel_scene(&scene).unwrap();
        for sort in [SortMode::Part, SortMode::Splat] {
            let settings = outlined(sort);
            let splats = gather_splats(&scene, &settings).unwrap();
            let drawn = splats.draw(&settings, None, None).unwrap();
            let p = &drawn.passes;
            assert_eq!(drawn.last.len(), (p.color.width * p.color.height) as usize);
            let pixels = p
                .color
                .rgba
                .chunks_exact(4)
                .zip(p.part_id.rgba.chunks_exact(4));
            let (mut over_other, mut inked) = (0, 0);
            for ((c, id), last) in pixels.zip(&drawn.last) {
                if c[3] == 0 {
                    assert_eq!(*last, NO_PART);
                    continue;
                }
                assert!(*last < 2, "{sort:?}");
                if c[..3] == [1, 2, 3] {
                    // An outline over the ink of another part, or over nothing.
                    over_other += u32::from(id[3] == 255 && *last != u32::from(id[0]) - 1);
                } else {
                    // Ink is last drawn by the part whose ink it is.
                    assert_eq!(*last, u32::from(id[0]) - 1, "{sort:?}");
                    inked += 1;
                }
            }
            assert!(over_other > 0 && inked > 0, "{sort:?} {over_other} {inked}");
            // A part left out draws nothing, and the parts keep their index and roles.
            let near = splats.draw(&settings, None, Some(&[false, true])).unwrap();
            assert!(near.last.iter().all(|&part| part != 0));
            assert!(near.last.contains(&1));
            assert_eq!(near.passes.role_names, p.role_names);
        }
    }

    #[test]
    fn a_black_role_colour_has_the_brightness_of_the_colour_itself() {
        assert_eq!(brightness_of([200, 100, 50], [0, 0, 0]), 128);
        assert_eq!(brightness_of([255; 3], [1, 1, 1]), 255);
    }
}
