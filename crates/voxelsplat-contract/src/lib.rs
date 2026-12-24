//! Versioned, renderer-independent VoxelSplat scene contract.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

pub mod sheet;

pub use sheet::SheetOptions;

pub const FORMAT_VERSION: &str = "1.6.0";
pub const SUPPORTED_MAJOR: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Scene {
    pub format_version: String,
    pub grid: Grid,
    pub topology_mode: TopologyMode,
    pub parts: Vec<Part>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub render: Option<RenderSettings>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Grid {
    pub origin: [f32; 3],
    pub voxel_size: f32,
    pub seed: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TopologyMode {
    Surface,
    SolidRequired,
    SolidFallback,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Part {
    pub id: String,
    pub parent_id: Option<String>,
    pub role: String,
    #[serde(default)]
    pub strike: bool,
    /// Row-major object-to-parent matrix; translation lives in elements 3, 7 and 11.
    pub transform: [f32; 16],
    pub mesh: TriMesh,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct TriMesh {
    pub positions: Vec<f32>,
    pub triangles: Vec<u32>,
    /// Optional per-triangle role overrides (1.2). `triangle_roles` holds one entry per
    /// triangle: 0 means the part's `role`, `k > 0` means `role_table[k - 1]`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub role_table: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub triangle_roles: Vec<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CameraKind {
    /// 2:1 dimetric view matching the reference renderer's projection.
    #[default]
    Iso,
    /// Orthographic, camera on -Y looking along +Y; +X is screen right.
    Side,
    /// Orthographic, camera on +X looking along -X; +Y is screen right.
    Front,
    /// Orthographic, camera above looking down; +X is screen up, -Y is screen right.
    Top,
    /// Orthographic, camera on +X raised above the floor; +Y is screen right (1.6).
    Tilt,
}

/// Default `ground` of a tilted camera.
pub const DEFAULT_GROUND: f64 = 0.5;

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Camera {
    pub kind: CameraKind,
    /// Counter-clockwise quarter turns about +Z applied to the scene before projection.
    pub rotation_steps: u8,
    /// How tall a floor tile looks on a `tilt` camera, as a share of its width (1.6;
    /// 0 to 1). Missing means [`DEFAULT_GROUND`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ground: Option<f64>,
    /// How tall an upright tile looks on a `tilt` camera, as a share of its width (1.6;
    /// 0 to 1). Missing means `sqrt(1 - ground²)`, a true orthographic view.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<f64>,
    /// Turn in 4, 8 or 16 directions, in place of `rotation_steps` (1.6).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turn: Option<Turn>,
}

impl Camera {
    /// `ground` and `height` of a tilted camera, defaults filled in.
    pub fn tilt(&self) -> (f64, f64) {
        let ground = self.ground.unwrap_or(DEFAULT_GROUND);
        let height = self
            .height
            .unwrap_or_else(|| (1.0 - ground * ground).max(0.0).sqrt());
        (ground, height)
    }

    /// Whether any field new in 1.6 is set.
    pub fn uses_1_6_fields(&self) -> bool {
        self.kind == CameraKind::Tilt
            || self.ground.is_some()
            || self.height.is_some()
            || self.turn.is_some()
    }

    fn validate(&self) -> Result<(), ValidationError> {
        use ValidationError::InvalidRenderSetting as Bad;
        for value in [self.ground, self.height].into_iter().flatten() {
            if self.kind != CameraKind::Tilt {
                return Err(Bad("camera.ground/height need camera.kind tilt"));
            }
            if !(0.0..=1.0).contains(&value) {
                return Err(Bad("camera.ground/height must be between 0 and 1"));
            }
        }
        if self.kind == CameraKind::Tilt && self.tilt() == (0.0, 0.0) {
            return Err(Bad("camera.ground and camera.height can't both be 0"));
        }
        if let Some(turn) = self.turn {
            if ![4, 8, 16].contains(&turn.of) || turn.step >= turn.of {
                return Err(Bad("camera.turn needs of 4, 8 or 16 and a step below it"));
            }
            if self.rotation_steps != 0 {
                return Err(Bad("camera.turn replaces camera.rotation_steps; set one"));
            }
        }
        Ok(())
    }
}

/// `step / of` of a full counter-clockwise turn about +Z (1.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Turn {
    pub step: u8,
    /// Number of directions: 4, 8 or 16.
    pub of: u8,
}

/// What is drawn over what (1.6).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SortMode {
    /// Whole parts, back to front by their mean depth, each part's splats inside it.
    #[default]
    Part,
    /// Every splat of the scene by its own depth, so a floor never covers what stands on it.
    Splat,
}

fn is_default_sort(sort: &SortMode) -> bool {
    *sort == SortMode::Part
}

/// How a [`PaletteLock`] mixes entries.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Dither {
    /// Each pixel takes its nearest entry.
    #[default]
    None,
    /// Two entries alternate in a 4x4 pattern where a mix is nearer than one alone.
    Ordered,
}

/// Largest accepted number of palette lock colours.
pub const MAX_LOCK_COLORS: usize = 256;

/// Limits the finished colour image to a list of colours (1.6).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PaletteLock {
    /// 1 to 256 colours; the first of equally near ones wins.
    pub colors: Vec<[u8; 3]>,
    #[serde(default)]
    pub dither: Dither,
    /// How much of the mix ordered dithering shows, 0 to 1.
    #[serde(default = "full_strength")]
    pub strength: f64,
}

fn full_strength() -> f64 {
    1.0
}

/// Which hash drives the per-cell speckle.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpeckleMode {
    /// FNV-1a over part ID, cell and seed.
    #[default]
    Fnv,
    /// The 32-bit mixer from Gorecraft, the game this look comes from, over cell x, y, z
    /// and the part's index in the scene.
    Gorecraft,
}

/// Axes of the normal pass (1.4).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NormalSpace {
    /// World axes (X, Y, Z up) turned with the view by `camera.rotation_steps`.
    #[default]
    World,
    /// Screen axes: X right, Y up, Z towards the viewer, as game engines expect of a
    /// sprite's normal map (OpenGL convention; flip green for DirectX).
    Screen,
}

/// How projected splat positions snap to the splat grid (1.3).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SnapMode {
    /// Round to nearest, halves away from zero. Not exact under translation: a
    /// position at -0.5 snaps to -1 but at 7.5 snaps to 8.
    Nearest,
    /// `floor(v + 0.5 + 2^-16)`: halves always round up, and positions within 2^-16 of
    /// a splat below a half (rounding noise) round up too. Moving the scene by whole
    /// splats moves every splat by exactly that much.
    #[default]
    Stable,
}

/// Constants of the reference splat look. Shades multiply a colour; flecks are keyed on speckle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    pub left_shade: f64,
    pub right_shade: f64,
    pub fleck_light: f64,
    pub fleck_dark: f64,
    pub fleck_blend: f64,
    pub fleck_shade: f64,
    pub speckle: SpeckleMode,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            left_shade: 0.8,
            right_shade: 0.55,
            fleck_light: 0.14,
            fleck_dark: 0.14,
            fleck_blend: 0.5,
            fleck_shade: 0.6,
            speckle: SpeckleMode::Fnv,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RenderSettings {
    pub camera: Camera,
    /// Isometric: width of one tile's diamond in pixels. Orthographic: pixels per tile.
    pub tile_px: u32,
    /// Side length of a splat; projected positions snap to this grid.
    pub splat_px: u32,
    pub padding_px: u32,
    /// Halo colour drawn behind each part's splats; `null` disables halos.
    pub outline: Option<[u8; 3]>,
    /// How far, in pixels, a halo reaches past each splat's edges (1 to 64). Missing
    /// means one splat (`splat_px`); fewer pixels than that draw a thinner outline.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outline_px: Option<u32>,
    /// Role colour overrides; roles missing here fall back to the built-in palette.
    pub palette: BTreeMap<String, [u8; 3]>,
    /// Final ink colours snap to the nearest entry (squared RGB distance, first wins ties); empty disables.
    pub quantize: Vec<[u8; 3]>,
    pub look: Look,
    pub snap: SnapMode,
    /// Redraws each part's ink as characters; missing or `null` leaves it as splats.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ascii: Option<Ascii>,
    /// Axes the normal pass is written in.
    #[serde(skip_serializing_if = "is_default_normal_space")]
    pub normal_space: NormalSpace,
    /// Shades splats from scene lights; missing or `null` keeps the fixed top, left and
    /// right face shades of `look`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lighting: Option<Lighting>,
    /// Named material looks (1.5), usable by `role_looks` next to the built-in ones.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub looks: BTreeMap<String, MaterialLook>,
    /// Which look each role's flecks follow (1.5); roles missing here keep `flecks`.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub role_looks: BTreeMap<String, String>,
    /// Metalness and roughness per role (1.5), for the specular pass and lighting.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub surfaces: BTreeMap<String, Surface>,
    /// Halo overrides per part ID (1.5); `null` removes that part's halo.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub part_outlines: BTreeMap<String, Option<SectionOutline>>,
    /// Halo overrides per role (1.5); `null` removes the halo of that role's ink.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub role_outlines: BTreeMap<String, Option<SectionOutline>>,
    /// Lines between overlapping sections (1.5); missing or `null` is off.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub separation: Option<Separation>,
    /// Drawing order (1.6).
    #[serde(skip_serializing_if = "is_default_sort")]
    pub sort: SortMode,
    /// Limits the finished colour image, outlines included, to these colours (1.6);
    /// missing or `null` is off.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub palette_lock: Option<PaletteLock>,
}

/// Names of the looks every scene may use without defining them.
pub const BUILTIN_LOOKS: [&str; 7] = [
    "flecks", "none", "grain", "strata", "plates", "mottle", "hatch",
];

/// Largest accepted look `scale` entry.
pub const MAX_LOOK_SCALE: u32 = 65_536;

/// Largest side of a `tile` look's grid.
pub const MAX_TILE_SIDE: u32 = 64;

/// How a look lays out its light and dark flecks (1.5).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LookPattern {
    /// Independent flecks from the speckle hash, as before.
    #[default]
    Flecks,
    /// No flecks at all.
    None,
    /// Wood: streaks along `axis`.
    Grain,
    /// Stone: layers across `axis`.
    Strata,
    /// Metal: dark seams every `scale` cells with light rivets at the plate corners.
    Plates,
    /// Cloth or skin: blotches from a coarse hash grid of `scale` cells.
    Mottle,
    /// Diagonal lines across each face, `scale[0]` cells apart.
    Hatch,
    /// A tile of `tile` laid on each face.
    Tile,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LookAxis {
    X,
    Y,
    #[default]
    Z,
}

impl LookAxis {
    pub fn index(self) -> usize {
        match self {
            Self::X => 0,
            Self::Y => 1,
            Self::Z => 2,
        }
    }
}

/// A repeating w x h pattern: 0 base, 1 light, 2 dark.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LookTile {
    pub size: [u32; 2],
    pub values: Vec<u8>,
}

/// One named material look (1.5). Every pattern is a pure integer function of the
/// part-local cell, the part, `seed` and these fields.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MaterialLook {
    pub pattern: LookPattern,
    /// Mixed into the hash: one shape, a different fleck layout per seed.
    pub seed: u32,
    pub scale: [u32; 3],
    pub axis: LookAxis,
    /// Share of cells (0 to 1) that take the light fleck; missing means `look.fleck_light`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub light: Option<f64>,
    /// Share of cells (0 to 1) that take the dark fleck; missing means `look.fleck_dark`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dark: Option<f64>,
    /// Draw light flecks in this role's colour instead of a lighter shade.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub light_role: Option<String>,
    /// Draw dark flecks in this role's colour instead of a darker shade.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dark_role: Option<String>,
    /// Required by (and only used for) the `tile` pattern.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tile: Option<LookTile>,
}

impl Default for MaterialLook {
    fn default() -> Self {
        Self {
            pattern: LookPattern::Flecks,
            seed: 0,
            scale: [1; 3],
            axis: LookAxis::Z,
            light: None,
            dark: None,
            light_role: None,
            dark_role: None,
            tile: None,
        }
    }
}

/// Metalness and roughness of a role (1.5).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Surface {
    pub metallic: f64,
    pub roughness: f64,
}

impl Default for Surface {
    fn default() -> Self {
        Self {
            metallic: 0.0,
            roughness: 1.0,
        }
    }
}

/// A halo override for one part or role (1.5); missing fields keep the global outline's.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SectionOutline {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<[u8; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub px: Option<u32>,
}

/// What separation lines tell apart (1.5).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SeparationBy {
    #[default]
    Part,
    Role,
}

/// Lines drawn where one section overlaps another behind it (1.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Separation {
    pub by: SeparationBy,
    pub color: [u8; 3],
    /// Width of the line in pixels, 1 to 16.
    pub px: u32,
}

impl Default for Separation {
    fn default() -> Self {
        Self {
            by: SeparationBy::Part,
            color: [16, 14, 20],
            px: 1,
        }
    }
}

fn is_default_normal_space(space: &NormalSpace) -> bool {
    *space == NormalSpace::World
}

/// Most lights a scene may have.
pub const MAX_LIGHTS: usize = 16;

/// Diffuse lighting in world space (Blender units, Z up). A splat's colour is its
/// role colour times `ambient + sum(color * irradiance * max(0, n . l) / pi)` per
/// channel, as Blender shades a Lambert surface, with `n` the cell normal in world
/// space and `l` the direction towards the light.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Lighting {
    pub lights: Vec<Light>,
    /// Light reaching every face, per channel (0 to 16).
    pub ambient: [f64; 3],
    /// Rounds each channel's light to multiples of `1 / steps` for banded, stylised
    /// shading (0 to 64; 0 keeps it smooth).
    pub steps: u32,
}

impl Default for Lighting {
    fn default() -> Self {
        Self {
            lights: Vec::new(),
            ambient: [0.15; 3],
            steps: 0,
        }
    }
}

fn white() -> [f64; 3] {
    [1.0; 3]
}

/// A light. `strength` is irradiance in W/m² for a sun, as Blender's sun strength,
/// and radiant intensity in W/sr for a point (Blender's power divided by 4 pi), whose
/// irradiance falls off as `strength / distance²`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Light {
    Sun {
        /// The way the light travels (a sun at noon points down, `[0, 0, -1]`).
        direction: [f64; 3],
        #[serde(default = "white")]
        color: [f64; 3],
        strength: f64,
    },
    Point {
        position: [f64; 3],
        #[serde(default = "white")]
        color: [f64; 3],
        strength: f64,
    },
}

/// Default character ramp, darkest first.
pub const ASCII_DEFAULT_CHARS: &str = " .:-=+*#%@";

/// ASCII texturing: the ink is cut into square cells and each cell is redrawn as one
/// character from `chars`, picked by the cell's average brightness and drawn in its
/// average colour. Halos and the silhouette are kept.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ascii {
    /// Side of a character cell in splats (1 to 64); cells line up with the splat grid
    /// at the scene origin.
    pub cell_splats: u32,
    /// Ramp of 2 to 256 characters, darkest first. Allowed: printable ASCII,
    /// U+00A0..=U+00FF, box drawing and block elements (U+2500..=U+259F) and braille
    /// (U+2800..=U+28FF).
    pub chars: String,
    /// Fill each cell's ink behind the character with its colour times
    /// `background_shade`; otherwise ink between strokes is transparent.
    pub background: bool,
    /// 0 to 1.
    pub background_shade: f64,
    /// Ordered (4x4 Bayer) dithering of the ramp index, fixed to the cell grid.
    pub dither: bool,
}

impl Default for Ascii {
    fn default() -> Self {
        Self {
            cell_splats: 4,
            chars: ASCII_DEFAULT_CHARS.to_owned(),
            background: false,
            background_shade: 0.35,
            dither: false,
        }
    }
}

/// Whether the renderer has a glyph for `c` in an ASCII ramp.
pub fn ascii_char_supported(c: char) -> bool {
    matches!(c as u32, 0x20..=0x7E | 0xA0..=0xFF | 0x2500..=0x259F | 0x2800..=0x28FF)
}

impl Default for RenderSettings {
    fn default() -> Self {
        Self {
            camera: Camera::default(),
            tile_px: 32,
            splat_px: 2,
            padding_px: 2,
            outline: Some([16, 14, 20]),
            outline_px: None,
            palette: BTreeMap::new(),
            quantize: Vec::new(),
            look: Look::default(),
            snap: SnapMode::Stable,
            ascii: None,
            lighting: None,
            normal_space: NormalSpace::World,
            looks: BTreeMap::new(),
            role_looks: BTreeMap::new(),
            surfaces: BTreeMap::new(),
            part_outlines: BTreeMap::new(),
            role_outlines: BTreeMap::new(),
            separation: None,
            sort: SortMode::Part,
            palette_lock: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValidationError {
    UnsupportedFormatVersion(String),
    InvalidVoxelSize,
    InvalidGridOrigin,
    DuplicatePartId(String),
    UnknownParent { part_id: String, parent_id: String },
    ParentCycle { part_id: String },
    InvalidPositionCount { part_id: String },
    InvalidTriangleCount { part_id: String },
    TriangleIndexOutOfBounds { part_id: String, index: u32 },
    NonFinitePosition { part_id: String },
    NonFiniteTransform { part_id: String },
    InvalidRenderSetting(&'static str),
    InvalidTriangleRoles { part_id: String },
}

impl std::fmt::Display for ValidationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnsupportedFormatVersion(v) => write!(f, "unsupported format version {v:?}"),
            Self::InvalidVoxelSize => write!(f, "grid.voxel_size must be finite and positive"),
            Self::InvalidGridOrigin => write!(f, "grid.origin must be finite"),
            Self::DuplicatePartId(id) => write!(f, "duplicate part id {id:?}"),
            Self::UnknownParent { part_id, parent_id } => {
                write!(f, "part {part_id:?} names unknown parent {parent_id:?}")
            }
            Self::ParentCycle { part_id } => write!(f, "part {part_id:?} is in a parent cycle"),
            Self::InvalidPositionCount { part_id } => {
                write!(
                    f,
                    "part {part_id:?}: positions length is not a multiple of 3"
                )
            }
            Self::InvalidTriangleCount { part_id } => {
                write!(
                    f,
                    "part {part_id:?}: triangles length is not a multiple of 3"
                )
            }
            Self::TriangleIndexOutOfBounds { part_id, index } => {
                write!(
                    f,
                    "part {part_id:?}: triangle index {index} is out of bounds"
                )
            }
            Self::NonFinitePosition { part_id } => {
                write!(f, "part {part_id:?}: mesh contains a non-finite position")
            }
            Self::NonFiniteTransform { part_id } => {
                write!(f, "part {part_id:?}: transform contains a non-finite value")
            }
            Self::InvalidTriangleRoles { part_id } => write!(
                f,
                "part {part_id:?}: triangle_roles must be empty or have one entry per triangle, each within role_table"
            ),
            Self::InvalidRenderSetting(name) => write!(f, "invalid render setting: {name}"),
        }
    }
}

impl std::error::Error for ValidationError {}

/// Parses `major.minor.patch`.
pub fn parse_version(version: &str) -> Option<(u32, u32, u32)> {
    let mut parts = version.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next()?.parse().ok()?;
    parts.next().is_none().then_some((major, minor, patch))
}

impl Scene {
    pub fn validate(&self) -> Result<(), ValidationError> {
        match parse_version(&self.format_version) {
            Some((major, _, _)) if major == SUPPORTED_MAJOR => {}
            _ => {
                return Err(ValidationError::UnsupportedFormatVersion(
                    self.format_version.clone(),
                ));
            }
        }
        if !self.grid.voxel_size.is_finite() || self.grid.voxel_size <= 0.0 {
            return Err(ValidationError::InvalidVoxelSize);
        }
        if !self.grid.origin.iter().all(|value| value.is_finite()) {
            return Err(ValidationError::InvalidGridOrigin);
        }
        if let Some(render) = &self.render {
            render.validate()?;
            if render.uses_1_5_fields() && parse_version(&self.format_version) < Some((1, 5, 0)) {
                return Err(ValidationError::InvalidRenderSetting(
                    "looks, surfaces, outlines and separation need format_version 1.5.0 or later",
                ));
            }
            if render.uses_1_6_fields() && parse_version(&self.format_version) < Some((1, 6, 0)) {
                return Err(ValidationError::InvalidRenderSetting(
                    "tilt, turn, sort and palette_lock need format_version 1.6.0 or later",
                ));
            }
        }

        let mut ids = BTreeSet::new();
        for part in &self.parts {
            if !ids.insert(part.id.as_str()) {
                return Err(ValidationError::DuplicatePartId(part.id.clone()));
            }
        }

        for part in &self.parts {
            if let Some(parent_id) = &part.parent_id {
                if !ids.contains(parent_id.as_str()) {
                    return Err(ValidationError::UnknownParent {
                        part_id: part.id.clone(),
                        parent_id: parent_id.clone(),
                    });
                }
            }
            if !part.transform.iter().all(|value| value.is_finite()) {
                return Err(ValidationError::NonFiniteTransform {
                    part_id: part.id.clone(),
                });
            }
            part.mesh.validate(&part.id)?;
        }

        // Every parent is known by now, so chains can be walked safely.
        let by_id: BTreeMap<&str, &Part> = self
            .parts
            .iter()
            .map(|part| (part.id.as_str(), part))
            .collect();
        for part in &self.parts {
            check_parent_chain(&by_id, part)?;
        }

        Ok(())
    }

    pub fn render_settings(&self) -> RenderSettings {
        self.render.clone().unwrap_or_default()
    }
}

fn check_parent_chain(by_id: &BTreeMap<&str, &Part>, part: &Part) -> Result<(), ValidationError> {
    let mut current = part;
    for _ in 0..by_id.len() {
        let Some(parent_id) = &current.parent_id else {
            return Ok(());
        };
        current = by_id
            .get(parent_id.as_str())
            .ok_or_else(|| ValidationError::UnknownParent {
                part_id: current.id.clone(),
                parent_id: parent_id.clone(),
            })?;
    }
    Err(ValidationError::ParentCycle {
        part_id: part.id.clone(),
    })
}

/// Largest accepted `tile_px`.
pub const MAX_TILE_PX: u32 = 4096;
/// Largest accepted `padding_px`.
pub const MAX_PADDING_PX: u32 = 4096;

impl RenderSettings {
    /// Pixels a halo reaches past each splat's edges.
    pub fn halo_px(&self) -> u32 {
        self.outline_px.unwrap_or(self.splat_px)
    }

    /// Whether any field new in 1.5 is set.
    pub fn uses_1_5_fields(&self) -> bool {
        !(self.looks.is_empty()
            && self.role_looks.is_empty()
            && self.surfaces.is_empty()
            && self.part_outlines.is_empty()
            && self.role_outlines.is_empty()
            && self.separation.is_none())
    }

    /// Whether any field new in 1.6 is set.
    pub fn uses_1_6_fields(&self) -> bool {
        self.camera.uses_1_6_fields() || self.sort != SortMode::Part || self.palette_lock.is_some()
    }

    fn validate_1_6(&self) -> Result<(), ValidationError> {
        use ValidationError::InvalidRenderSetting as Bad;
        self.camera.validate()?;
        if let Some(lock) = &self.palette_lock {
            if !(1..=MAX_LOCK_COLORS).contains(&lock.colors.len()) {
                return Err(Bad("palette_lock.colors needs 1 to 256 colours"));
            }
            if !(0.0..=1.0).contains(&lock.strength) {
                return Err(Bad("palette_lock.strength must be between 0 and 1"));
            }
        }
        Ok(())
    }

    fn validate_1_5(&self) -> Result<(), ValidationError> {
        use ValidationError::InvalidRenderSetting as Bad;
        for look in self.looks.values() {
            if look.scale.iter().any(|&v| v == 0 || v > MAX_LOOK_SCALE) {
                return Err(Bad("looks.scale"));
            }
            for share in [look.light, look.dark].into_iter().flatten() {
                if !(0.0..=1.0).contains(&share) {
                    return Err(Bad("looks.light/dark"));
                }
            }
            match (&look.tile, look.pattern) {
                (Some(tile), _) => {
                    let [w, h] = tile.size;
                    let side_ok = |v: u32| (1..=MAX_TILE_SIDE).contains(&v);
                    if !side_ok(w)
                        || !side_ok(h)
                        || tile.values.len() != (w * h) as usize
                        || tile.values.iter().any(|&v| v > 2)
                    {
                        return Err(Bad("looks.tile"));
                    }
                }
                (None, LookPattern::Tile) => return Err(Bad("looks.tile")),
                (None, _) => {}
            }
        }
        for name in self.role_looks.values() {
            if !self.looks.contains_key(name) && !BUILTIN_LOOKS.contains(&name.as_str()) {
                return Err(Bad("role_looks"));
            }
        }
        for surface in self.surfaces.values() {
            let unit = |v: f64| v.is_finite() && (0.0..=1.0).contains(&v);
            if !unit(surface.metallic) || !unit(surface.roughness) {
                return Err(Bad("surfaces"));
            }
        }
        for outline in self
            .part_outlines
            .values()
            .chain(self.role_outlines.values())
            .flatten()
        {
            if matches!(outline.px, Some(px) if px == 0 || px > 64) {
                return Err(Bad("part_outlines/role_outlines px"));
            }
        }
        if let Some(separation) = &self.separation {
            if separation.px == 0 || separation.px > 16 {
                return Err(Bad("separation.px"));
            }
        }
        Ok(())
    }

    pub fn validate(&self) -> Result<(), ValidationError> {
        self.validate_1_5()?;
        self.validate_1_6()?;
        if self.tile_px == 0 || self.tile_px > MAX_TILE_PX {
            return Err(ValidationError::InvalidRenderSetting("tile_px"));
        }
        if self.padding_px > MAX_PADDING_PX {
            return Err(ValidationError::InvalidRenderSetting("padding_px"));
        }
        if self.splat_px == 0 || self.splat_px > 64 {
            return Err(ValidationError::InvalidRenderSetting("splat_px"));
        }
        if matches!(self.outline_px, Some(px) if px == 0 || px > 64) {
            return Err(ValidationError::InvalidRenderSetting("outline_px"));
        }
        if let Some(lighting) = &self.lighting {
            let colour_ok =
                |c: &[f64; 3]| c.iter().all(|v| v.is_finite() && (0.0..=16.0).contains(v));
            if lighting.lights.len() > MAX_LIGHTS {
                return Err(ValidationError::InvalidRenderSetting("lighting.lights"));
            }
            if !colour_ok(&lighting.ambient) {
                return Err(ValidationError::InvalidRenderSetting("lighting.ambient"));
            }
            if lighting.steps > 64 {
                return Err(ValidationError::InvalidRenderSetting("lighting.steps"));
            }
            for light in &lighting.lights {
                let (vector, color, strength, is_sun) = match light {
                    Light::Sun {
                        direction,
                        color,
                        strength,
                    } => (direction, color, strength, true),
                    Light::Point {
                        position,
                        color,
                        strength,
                    } => (position, color, strength, false),
                };
                let length = vector.iter().map(|v| v * v).sum::<f64>().sqrt();
                if !length.is_finite() || (is_sun && length < 1e-9) {
                    return Err(ValidationError::InvalidRenderSetting("lighting.lights"));
                }
                if !colour_ok(color) || !strength.is_finite() || *strength < 0.0 {
                    return Err(ValidationError::InvalidRenderSetting("lighting.lights"));
                }
            }
        }
        if let Some(ascii) = &self.ascii {
            if ascii.cell_splats == 0 || ascii.cell_splats > 64 {
                return Err(ValidationError::InvalidRenderSetting("ascii.cell_splats"));
            }
            let count = ascii.chars.chars().count();
            if !(2..=256).contains(&count) || !ascii.chars.chars().all(ascii_char_supported) {
                return Err(ValidationError::InvalidRenderSetting("ascii.chars"));
            }
            if !(0.0..=1.0).contains(&ascii.background_shade) {
                return Err(ValidationError::InvalidRenderSetting(
                    "ascii.background_shade",
                ));
            }
        }
        let look = &self.look;
        for (name, value) in [
            ("look.left_shade", look.left_shade),
            ("look.right_shade", look.right_shade),
            ("look.fleck_light", look.fleck_light),
            ("look.fleck_dark", look.fleck_dark),
            ("look.fleck_blend", look.fleck_blend),
            ("look.fleck_shade", look.fleck_shade),
        ] {
            if !(0.0..=1.0).contains(&value) {
                return Err(ValidationError::InvalidRenderSetting(name));
            }
        }
        Ok(())
    }
}

impl TriMesh {
    fn validate(&self, part_id: &str) -> Result<(), ValidationError> {
        if self.positions.len() % 3 != 0 {
            return Err(ValidationError::InvalidPositionCount {
                part_id: part_id.to_owned(),
            });
        }
        if self.triangles.len() % 3 != 0 {
            return Err(ValidationError::InvalidTriangleCount {
                part_id: part_id.to_owned(),
            });
        }
        if !self.positions.iter().all(|value| value.is_finite()) {
            return Err(ValidationError::NonFinitePosition {
                part_id: part_id.to_owned(),
            });
        }

        let bad_roles = !self.triangle_roles.is_empty()
            && (self.triangle_roles.len() != self.triangles.len() / 3
                || self
                    .triangle_roles
                    .iter()
                    .any(|&r| r as usize > self.role_table.len()));
        if bad_roles || (self.triangle_roles.is_empty() && !self.role_table.is_empty()) {
            return Err(ValidationError::InvalidTriangleRoles {
                part_id: part_id.to_owned(),
            });
        }

        let vertex_count = (self.positions.len() / 3) as u64;
        if let Some(&index) = self
            .triangles
            .iter()
            .find(|&&index| u64::from(index) >= vertex_count)
        {
            return Err(ValidationError::TriangleIndexOutOfBounds {
                part_id: part_id.to_owned(),
                index,
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const IDENTITY: [f32; 16] = [
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
    ];

    fn part(id: &str, parent: Option<&str>) -> Part {
        Part {
            id: id.to_owned(),
            parent_id: parent.map(str::to_owned),
            role: "ash".to_owned(),
            strike: false,
            transform: IDENTITY,
            mesh: TriMesh {
                positions: vec![0.0; 9],
                triangles: vec![0, 1, 2],
                ..TriMesh::default()
            },
        }
    }

    fn scene() -> Scene {
        Scene {
            format_version: FORMAT_VERSION.to_owned(),
            grid: Grid {
                origin: [0.0; 3],
                voxel_size: 0.5,
                seed: 1,
            },
            topology_mode: TopologyMode::Surface,
            parts: vec![part("base", None)],
            render: None,
        }
    }

    #[test]
    fn accepts_well_formed_scene() {
        assert_eq!(scene().validate(), Ok(()));
    }

    #[test]
    fn accepts_any_minor_of_the_supported_major_and_rejects_others() {
        let mut scene = scene();
        for version in ["1.0.0", "1.9.3"] {
            scene.format_version = version.to_owned();
            assert_eq!(scene.validate(), Ok(()), "{version}");
        }
        for version in ["2.0.0", "0.9.0", "1.1", "1.x.0", ""] {
            scene.format_version = version.to_owned();
            assert_eq!(
                scene.validate(),
                Err(ValidationError::UnsupportedFormatVersion(
                    version.to_owned()
                )),
                "{version}"
            );
        }
    }

    #[test]
    fn rejects_triangle_indices_outside_the_mesh() {
        let mut scene = scene();
        scene.parts[0].mesh.triangles[2] = 3;

        assert_eq!(
            scene.validate(),
            Err(ValidationError::TriangleIndexOutOfBounds {
                part_id: "base".to_owned(),
                index: 3,
            })
        );
    }

    #[test]
    fn rejects_malformed_triangle_roles() {
        let mut scene = scene();
        let mesh = &mut scene.parts[0].mesh;
        mesh.role_table = vec!["rust".to_owned()];
        mesh.triangle_roles = vec![1];
        assert_eq!(scene.validate(), Ok(()));
        for roles in [vec![2], vec![0, 0], vec![]] {
            scene.parts[0].mesh.triangle_roles = roles;
            assert_eq!(
                scene.validate(),
                Err(ValidationError::InvalidTriangleRoles {
                    part_id: "base".to_owned()
                })
            );
        }
    }

    #[test]
    fn rejects_non_finite_geometry_and_transforms() {
        let mut scene = scene();
        scene.parts[0].mesh.positions[4] = f32::NAN;
        assert_eq!(
            scene.validate(),
            Err(ValidationError::NonFinitePosition {
                part_id: "base".to_owned()
            })
        );

        scene.parts[0].mesh.positions[4] = 0.0;
        scene.parts[0].transform[3] = f32::INFINITY;
        assert_eq!(
            scene.validate(),
            Err(ValidationError::NonFiniteTransform {
                part_id: "base".to_owned()
            })
        );
    }

    #[test]
    fn rejects_duplicate_ids_unknown_parents_and_cycles() {
        let mut scene = scene();
        scene.parts.push(part("base", None));
        assert_eq!(
            scene.validate(),
            Err(ValidationError::DuplicatePartId("base".to_owned()))
        );

        scene.parts = vec![part("a", Some("missing"))];
        assert_eq!(
            scene.validate(),
            Err(ValidationError::UnknownParent {
                part_id: "a".to_owned(),
                parent_id: "missing".to_owned()
            })
        );

        // The chain from "a" reaches "b" before "b"'s own parent has been checked.
        scene.parts = vec![part("a", Some("b")), part("b", Some("missing"))];
        assert_eq!(
            scene.validate(),
            Err(ValidationError::UnknownParent {
                part_id: "b".to_owned(),
                parent_id: "missing".to_owned()
            })
        );

        scene.parts = vec![part("a", Some("b")), part("b", Some("a"))];
        assert_eq!(
            scene.validate(),
            Err(ValidationError::ParentCycle {
                part_id: "a".to_owned()
            })
        );
    }

    #[test]
    fn rejects_out_of_range_render_settings() {
        let mut scene = scene();
        scene.render = Some(RenderSettings {
            splat_px: 0,
            ..RenderSettings::default()
        });
        assert_eq!(
            scene.validate(),
            Err(ValidationError::InvalidRenderSetting("splat_px"))
        );

        for (settings, name) in [
            (
                RenderSettings {
                    tile_px: MAX_TILE_PX + 1,
                    ..RenderSettings::default()
                },
                "tile_px",
            ),
            (
                RenderSettings {
                    padding_px: MAX_PADDING_PX + 1,
                    ..RenderSettings::default()
                },
                "padding_px",
            ),
            (
                RenderSettings {
                    ascii: Some(Ascii {
                        cell_splats: 0,
                        ..Ascii::default()
                    }),
                    ..RenderSettings::default()
                },
                "ascii.cell_splats",
            ),
            (
                RenderSettings {
                    ascii: Some(Ascii {
                        chars: "#".to_owned(),
                        ..Ascii::default()
                    }),
                    ..RenderSettings::default()
                },
                "ascii.chars",
            ),
            (
                RenderSettings {
                    ascii: Some(Ascii {
                        chars: " ｦｧ".to_owned(),
                        ..Ascii::default()
                    }),
                    ..RenderSettings::default()
                },
                "ascii.chars",
            ),
            (
                RenderSettings {
                    ascii: Some(Ascii {
                        background_shade: f64::NAN,
                        ..Ascii::default()
                    }),
                    ..RenderSettings::default()
                },
                "ascii.background_shade",
            ),
            (
                RenderSettings {
                    lighting: Some(Lighting {
                        lights: vec![Light::Sun {
                            direction: [0.0; 3],
                            color: [1.0; 3],
                            strength: 1.0,
                        }],
                        ..Lighting::default()
                    }),
                    ..RenderSettings::default()
                },
                "lighting.lights",
            ),
            (
                RenderSettings {
                    lighting: Some(Lighting {
                        lights: vec![Light::Point {
                            position: [0.0; 3],
                            color: [1.0; 3],
                            strength: -1.0,
                        }],
                        ..Lighting::default()
                    }),
                    ..RenderSettings::default()
                },
                "lighting.lights",
            ),
            (
                RenderSettings {
                    lighting: Some(Lighting {
                        steps: 65,
                        ..Lighting::default()
                    }),
                    ..RenderSettings::default()
                },
                "lighting.steps",
            ),
            (
                RenderSettings {
                    outline_px: Some(0),
                    ..RenderSettings::default()
                },
                "outline_px",
            ),
            (
                RenderSettings {
                    outline_px: Some(65),
                    ..RenderSettings::default()
                },
                "outline_px",
            ),
        ] {
            scene.render = Some(settings);
            assert_eq!(
                scene.validate(),
                Err(ValidationError::InvalidRenderSetting(name))
            );
        }
    }

    #[test]
    fn render_settings_fill_missing_fields_and_allow_disabling_the_outline() {
        let settings: RenderSettings =
            serde_json::from_str(r#"{"camera":{"kind":"side"},"outline":null}"#).unwrap();

        assert_eq!(settings.camera.kind, CameraKind::Side);
        assert_eq!(settings.camera.rotation_steps, 0);
        assert_eq!(settings.splat_px, 2);
        assert_eq!(settings.outline, None);
        assert_eq!((settings.outline_px, settings.halo_px()), (None, 2));
        // Left out when missing, so scenes without it serialize as before.
        assert!(
            !serde_json::to_string(&settings)
                .unwrap()
                .contains("outline_px")
        );
        assert_eq!(settings.ascii, None);
        assert!(!serde_json::to_string(&settings).unwrap().contains("ascii"));
        let ascii: RenderSettings =
            serde_json::from_str(r#"{"ascii":{"cell_splats":1,"background":true}}"#).unwrap();
        let ascii = ascii.ascii.unwrap();
        assert_eq!((ascii.cell_splats, ascii.background), (1, true));
        assert_eq!(ascii.chars, ASCII_DEFAULT_CHARS);
        assert!(
            !serde_json::to_string(&settings)
                .unwrap()
                .contains("lighting")
        );
        assert_eq!(settings.normal_space, NormalSpace::World);
        assert!(
            !serde_json::to_string(&settings)
                .unwrap()
                .contains("normal_space")
        );
        let screen: RenderSettings = serde_json::from_str(r#"{"normal_space":"screen"}"#).unwrap();
        assert_eq!(screen.normal_space, NormalSpace::Screen);
        let lit: RenderSettings = serde_json::from_str(
            r#"{"lighting":{"lights":[{"kind":"sun","direction":[0,0,-1],"strength":3},
                {"kind":"point","position":[1,2,3],"color":[1,0.5,0],"strength":10}]}}"#,
        )
        .unwrap();
        let lit = lit.lighting.unwrap();
        assert_eq!((lit.ambient, lit.steps), ([0.15; 3], 0));
        assert_eq!(
            lit.lights[0],
            Light::Sun {
                direction: [0.0, 0.0, -1.0],
                color: [1.0; 3],
                strength: 3.0
            }
        );
        let thin: RenderSettings = serde_json::from_str(r#"{"outline_px":1}"#).unwrap();
        assert_eq!(thin.halo_px(), 1);
        assert_eq!(settings.look, Look::default());
        assert_eq!(settings.snap, SnapMode::Stable);

        let nearest: RenderSettings = serde_json::from_str(r#"{"snap":"nearest"}"#).unwrap();
        assert_eq!(nearest.snap, SnapMode::Nearest);
        assert!(serde_json::from_str::<RenderSettings>(r#"{"snap":"other"}"#).is_err());
    }

    fn with_1_5(settings: RenderSettings) -> Scene {
        let mut scene = scene();
        scene.format_version = "1.5.0".to_owned();
        scene.render = Some(settings);
        scene
    }

    #[test]
    fn rejects_malformed_looks_surfaces_outlines_and_separation() {
        let tile = |size: [u32; 2], values: Vec<u8>| MaterialLook {
            pattern: LookPattern::Tile,
            tile: Some(LookTile { size, values }),
            ..MaterialLook::default()
        };
        let one_look = |look: MaterialLook| RenderSettings {
            looks: BTreeMap::from([("x".to_owned(), look)]),
            ..RenderSettings::default()
        };
        let surface = |metallic, roughness| RenderSettings {
            surfaces: BTreeMap::from([(
                "rust".to_owned(),
                Surface {
                    metallic,
                    roughness,
                },
            )]),
            ..RenderSettings::default()
        };
        let outline = |px| RenderSettings {
            part_outlines: BTreeMap::from([(
                "base".to_owned(),
                Some(SectionOutline { color: None, px }),
            )]),
            ..RenderSettings::default()
        };
        let separation = |px| RenderSettings {
            separation: Some(Separation {
                px,
                ..Separation::default()
            }),
            ..RenderSettings::default()
        };
        let cases = [
            (
                RenderSettings {
                    role_looks: BTreeMap::from([("rust".to_owned(), "missing".to_owned())]),
                    ..RenderSettings::default()
                },
                "role_looks",
            ),
            (
                one_look(MaterialLook {
                    scale: [4, 0, 4],
                    ..MaterialLook::default()
                }),
                "looks.scale",
            ),
            (
                one_look(MaterialLook {
                    scale: [MAX_LOOK_SCALE + 1, 1, 1],
                    ..MaterialLook::default()
                }),
                "looks.scale",
            ),
            (
                one_look(MaterialLook {
                    light: Some(1.5),
                    ..MaterialLook::default()
                }),
                "looks.light/dark",
            ),
            (
                one_look(MaterialLook {
                    dark: Some(f64::NAN),
                    ..MaterialLook::default()
                }),
                "looks.light/dark",
            ),
            // Tiles: missing, wrong length, empty, too wide, value out of range.
            (
                one_look(MaterialLook {
                    pattern: LookPattern::Tile,
                    ..MaterialLook::default()
                }),
                "looks.tile",
            ),
            (one_look(tile([2, 2], vec![0, 1, 2])), "looks.tile"),
            (one_look(tile([0, 2], vec![])), "looks.tile"),
            (
                one_look(tile([MAX_TILE_SIDE + 1, 1], vec![0; 65])),
                "looks.tile",
            ),
            (one_look(tile([1, 2], vec![0, 3])), "looks.tile"),
            (surface(1.5, 0.5), "surfaces"),
            (surface(0.5, -0.1), "surfaces"),
            (surface(f64::NAN, 0.5), "surfaces"),
            (outline(Some(0)), "part_outlines/role_outlines px"),
            (outline(Some(65)), "part_outlines/role_outlines px"),
            (separation(0), "separation.px"),
            (separation(17), "separation.px"),
        ];
        assert_eq!(
            with_1_5(RenderSettings {
                looks: BTreeMap::from([("ok".to_owned(), tile([1, 2], vec![1, 2]))]),
                role_looks: BTreeMap::from([
                    ("rust".to_owned(), "ok".to_owned()),
                    ("bone".to_owned(), "grain".to_owned()),
                ]),
                surfaces: BTreeMap::from([("rust".to_owned(), Surface::default())]),
                part_outlines: BTreeMap::from([("base".to_owned(), None)]),
                separation: Some(Separation::default()),
                ..RenderSettings::default()
            })
            .validate(),
            Ok(())
        );
        for (settings, name) in cases {
            assert_eq!(
                with_1_5(settings).validate(),
                Err(ValidationError::InvalidRenderSetting(name)),
                "{name}"
            );
        }
    }

    #[test]
    fn the_new_fields_need_format_1_5_and_parse_strictly() {
        let settings = RenderSettings {
            surfaces: BTreeMap::from([("rust".to_owned(), Surface::default())]),
            ..RenderSettings::default()
        };
        let mut scene = with_1_5(settings);
        assert_eq!(scene.validate(), Ok(()));
        scene.format_version = "1.4.0".to_owned();
        assert!(scene.validate().is_err());
        scene.render = Some(RenderSettings::default());
        assert_eq!(scene.validate(), Ok(()));

        // Unknown axes and patterns do not parse.
        assert!(serde_json::from_str::<MaterialLook>(r#"{"axis":"w"}"#).is_err());
        assert!(serde_json::from_str::<MaterialLook>(r#"{"pattern":"swirl"}"#).is_err());
        assert!(serde_json::from_str::<Separation>(r#"{"by":"layer"}"#).is_err());

        let parsed: RenderSettings = serde_json::from_str(
            r#"{"looks":{"iron_plate":{"pattern":"plates","scale":[4,4,4],"seed":3,
                "light":0.08,"dark":0.2}},
                "role_looks":{"rust":"iron_plate","bone":"grain"},
                "surfaces":{"rust":{"metallic":0.8,"roughness":0.35},"bone":{"roughness":0.9}},
                "part_outlines":{"blade":{"color":[255,255,255],"px":1},"base":null},
                "role_outlines":{"style":{"color":[200,40,40]}},
                "separation":{"by":"part","color":[10,8,12],"px":1}}"#,
        )
        .unwrap();
        assert_eq!(parsed.looks["iron_plate"].pattern, LookPattern::Plates);
        assert_eq!(parsed.looks["iron_plate"].axis, LookAxis::Z);
        assert_eq!(parsed.surfaces["bone"].metallic, 0.0);
        assert_eq!(parsed.part_outlines["base"], None);
        assert_eq!(parsed.role_outlines["style"].unwrap().px, None);
        assert!(parsed.uses_1_5_fields());
        // Unset, they leave no trace in the JSON.
        let plain = serde_json::to_string(&RenderSettings::default()).unwrap();
        for key in ["looks", "surfaces", "outlines", "separation"] {
            assert!(!plain.contains(key), "{key}");
        }
        let round: RenderSettings =
            serde_json::from_str(&serde_json::to_string(&parsed).unwrap()).unwrap();
        assert_eq!(round, parsed);
    }

    #[test]
    fn validates_the_versioned_fixtures() {
        for fixture in [
            include_str!("../../../fixtures/cube.scene.json"),
            include_str!("../../../fixtures/trap.scene.json"),
            include_str!("../../../fixtures/trap_looks.scene.json"),
        ] {
            let scene: Scene = serde_json::from_str(fixture).expect("fixture must be valid JSON");
            assert_eq!(scene.validate(), Ok(()));
        }
    }

    fn camera(json: &str) -> Result<RenderSettings, String> {
        let text = format!(r#"{{"camera":{json}}}"#);
        let settings: RenderSettings = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        settings.validate().map_err(|e| e.to_string())?;
        Ok(settings)
    }

    #[test]
    fn tilt_fills_in_its_defaults_and_checks_its_ranges() {
        let (ground, height) = camera(r#"{"kind":"tilt"}"#).unwrap().camera.tilt();
        assert_eq!((ground, height), (0.5, 0.75_f64.sqrt()));
        let settings = camera(r#"{"kind":"tilt","ground":1,"height":1}"#).unwrap();
        assert_eq!(settings.camera.tilt(), (1.0, 1.0));
        for (json, names) in [
            (r#"{"kind":"tilt","ground":1.1}"#, "camera.ground/height"),
            (r#"{"kind":"tilt","height":-0.1}"#, "camera.ground/height"),
            (r#"{"kind":"iso","ground":0.5}"#, "camera.kind tilt"),
            (r#"{"kind":"tilt","ground":0,"height":0}"#, "both be 0"),
            (r#"{"turn":{"step":0,"of":6}}"#, "camera.turn"),
            (r#"{"turn":{"step":8,"of":8}}"#, "camera.turn"),
            (
                r#"{"turn":{"step":1,"of":8},"rotation_steps":1}"#,
                "rotation_steps",
            ),
        ] {
            let error = camera(json).unwrap_err();
            assert!(error.contains(names), "{json}: {error}");
        }
    }

    #[test]
    fn a_palette_lock_checks_its_colours_and_strength() {
        let lock = |json: &str| {
            let text = format!(r#"{{"palette_lock":{json}}}"#);
            serde_json::from_str::<RenderSettings>(&text)
                .unwrap()
                .validate()
        };
        assert!(lock(r#"{"colors":[[0,0,0]]}"#).is_ok());
        assert!(lock(r#"{"colors":[]}"#).is_err());
        assert!(lock(r#"{"colors":[[0,0,0]],"strength":1.5}"#).is_err());
    }

    #[test]
    fn the_1_6_fields_need_format_1_6_and_stay_out_of_older_json() {
        let written = serde_json::to_string(&RenderSettings::default()).unwrap();
        for name in ["ground", "height", "turn", "sort", "palette_lock"] {
            assert!(!written.contains(&format!("\"{name}\"")), "{name}");
        }
        let mut scene = with_1_5(camera(r#"{"kind":"tilt"}"#).unwrap());
        assert!(scene.validate().unwrap_err().to_string().contains("1.6.0"));
        scene.format_version = "1.6.0".to_owned();
        assert!(scene.validate().is_ok());
    }
}
