//! WebAssembly interface to the voxelsplat renderer, used by the web app in `web/`.
//!
//! The module exports plain functions over its linear memory, so a page needs no
//! generated bindings. The caller copies input into buffers from `vs_alloc` and frees
//! them with `vs_free`. Every buffer the module returns starts with its own total
//! length as a little-endian `u32` (header included), so the caller reads that, copies
//! what it needs and passes the pointer and length to `vs_free`. A call that fails
//! returns 0 or a null pointer and leaves a message for `vs_error`.
//!
//! Meshes are uploaded once and named by handle in each frame's scene, so a part whose
//! mesh, grid and topology mode do not change between frames voxelizes once. Rendering
//! goes through the same contract validation, voxelizer and CPU renderer as the CLI and
//! the Blender extension, so a scene gives the same bytes everywhere.
//!
//! All multi-byte values are little-endian. Layouts:
//!
//! - mesh (`vs_mesh_add`): `u32` vertex count `n`, `u32` triangle count `m`, `u32`
//!   role table length `k`, then `k` times (`u32` byte length, UTF-8 role name),
//!   `u32` 1 if triangle roles follow (else 0), `f32[3n]` positions, `u32[3m]`
//!   triangles, and `u32[m]` triangle roles when present.
//! - frame scene (`vs_scene_build`): a scene contract JSON document in which each
//!   part's `mesh` is either the handle of an uploaded mesh or an inline contract mesh.
//! - render settings (`vs_scene_settings`): a contract `render` object as JSON; it
//!   replaces a built scene's settings, so one voxelization renders several views.
//! - depth range (`vs_scene_depth_range`): `u32` 1 if the scene draws anything (else
//!   0 and zeros follow), `f64` far, `f64` near.
//! - render result (`vs_scene_render`): `i32` origin x, `i32` origin y, `u32` width,
//!   `u32` height, `u32` image count (1, 5 for colour, normal, depth, part ID and
//!   emission, or 6 with specular added), then that many tightly packed
//!   straight-alpha RGBA images.
//! - sheet input (`vs_pack_sheet`): `u32` byte length and that many bytes of JSON
//!   `{"lines": [frames per line], "layout": SheetOptions, "scale": n}` (`layout` and
//!   `scale` optional), then `u32` frame count, then per frame `i32` origin x, `i32`
//!   origin y, `u32` width, `u32` height and its RGBA pixels.
//! - sheet result: `u32` width, `u32` height, `u32` cell width, `u32` cell height,
//!   `u32` columns, `i32` origin x, `i32` origin y in a cell, `u32` margin, `u32`
//!   spacing, `u32` frame count, per frame `u32` x, y, width and height of its image
//!   and `u32` x and y of its cell, then the sheet's RGBA pixels. All of it is in
//!   written pixels.
//! - formats (`vs_formats`): the engine file formats as JSON, `[{"id","label"}]`.
//! - export input (`vs_export`): `u32` byte length and that many bytes of JSON
//!   `{"sidecar": the sheet's JSON, "name": its name without `.json`, "formats": [ids]}`,
//!   then `u32` width, `u32` height and the RGBA pixels of the colour sheet.
//! - export result: `u32` file count, then per file `u32` name length, the name, `u32`
//!   length and the bytes. Images are PNGs.
//! - PNG input (`vs_png`): `u32` width, `u32` height, `u32` scale (1 to 64), RGBA.
//! - palette file (`vs_palette`): the file's bytes; the result is the colours as JSON,
//!   `[[r,g,b],...]`.
//! - profile (`vs_profile`): the file's text; the result is its name, variants, models
//!   and palette files as JSON, and its `exports` when it names any.
//! - profile settings (`vs_profile_settings`): JSON with the profile's text, optionally
//!   a model and a variant, and the colours of each palette file by path; the result is
//!   the settings as JSON.
//! - screenshot (`vs_match`): `u32` most colours, `u32` tile size, then the PNG file; the
//!   result is the pixel size, palette, outline and a profile as JSON.

use std::collections::BTreeMap;

use serde::Deserialize;
use voxelsplat_contract::{
    FORMAT_VERSION, Grid, Part, RenderSettings, Scene, SheetOptions, TopologyMode, TriMesh,
};
use voxelsplat_core::{
    batch::pack_lines,
    png_io,
    render::{
        DepthRange, Frame, Image, MAX_IMAGE_PIXELS, MAX_IMAGE_SIDE, check_size, depth_range,
        render_frame, render_passes_with_depth,
    },
    scene::{VoxelScene, build_voxel_scene_using},
    voxelize::{Voxelization, voxelize},
};
use voxelsplat_export::{Content, Format, Sheet, export};
use voxelsplat_model::{MatchOptions, Profile, match_art};

/// Most cells one part may span. Lower than the native default because every web
/// worker holds its own memory and a 32-bit module has 4 GiB at most.
pub const MAX_CELLS: usize = 1 << 24;

/// A mesh's place in the voxelization cache: its handle and every grid input.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct VoxelKey {
    mesh: u32,
    origin: [u32; 3],
    voxel_size: u32,
    seed: u32,
    mode: u8,
}

impl VoxelKey {
    fn new(mesh: u32, grid: &Grid, mode: TopologyMode) -> Self {
        Self {
            mesh,
            origin: grid.origin.map(f32::to_bits),
            voxel_size: grid.voxel_size.to_bits(),
            seed: grid.seed,
            mode: match mode {
                TopologyMode::Surface => 0,
                TopologyMode::SolidRequired => 1,
                TopologyMode::SolidFallback => 2,
            },
        }
    }
}

struct BuiltScene {
    voxels: VoxelScene,
    settings: RenderSettings,
}

/// Uploaded meshes, built frame scenes and cached voxelizations.
pub struct Engine {
    meshes: BTreeMap<u32, TriMesh>,
    scenes: BTreeMap<u32, BuiltScene>,
    voxelizations: BTreeMap<VoxelKey, Voxelization>,
    next_handle: u32,
    max_cells: usize,
}

impl Default for Engine {
    fn default() -> Self {
        Self::with_max_cells(MAX_CELLS)
    }
}

/// A part's mesh in a frame scene: an uploaded mesh's handle or the mesh itself.
#[derive(Deserialize)]
#[serde(untagged)]
enum MeshRef {
    Handle(u32),
    Inline(TriMesh),
}

#[derive(Deserialize)]
struct PartRequest {
    id: String,
    #[serde(default)]
    parent_id: Option<String>,
    role: String,
    #[serde(default)]
    strike: bool,
    transform: [f32; 16],
    mesh: MeshRef,
}

#[derive(Deserialize)]
struct SceneRequest {
    format_version: String,
    grid: Grid,
    topology_mode: TopologyMode,
    parts: Vec<PartRequest>,
    #[serde(default)]
    render: Option<RenderSettings>,
}

/// Little-endian reader over an input buffer; every read is bounds-checked.
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }

    fn take(&mut self, len: usize) -> Result<&'a [u8], String> {
        let end = self
            .at
            .checked_add(len)
            .filter(|&end| end <= self.bytes.len())
            .ok_or("input ends early")?;
        let slice = &self.bytes[self.at..end];
        self.at = end;
        Ok(slice)
    }

    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }

    fn i32(&mut self) -> Result<i32, String> {
        Ok(i32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }

    fn count(&mut self, item_size: usize) -> Result<usize, String> {
        let count = self.u32()? as usize;
        // Reject counts the remaining input cannot hold before allocating for them.
        if count.saturating_mul(item_size) > self.bytes.len() - self.at {
            return Err("input ends early".to_owned());
        }
        Ok(count)
    }

    fn u32s(&mut self, count: usize) -> Result<Vec<u32>, String> {
        let bytes = self.take(count.checked_mul(4).ok_or("input ends early")?)?;
        Ok(bytes
            .chunks_exact(4)
            .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
            .collect())
    }

    fn f32s(&mut self, count: usize) -> Result<Vec<f32>, String> {
        let bytes = self.take(count.checked_mul(4).ok_or("input ends early")?)?;
        Ok(bytes
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
            .collect())
    }

    fn rest(&mut self) -> &'a [u8] {
        let rest = &self.bytes[self.at..];
        self.at = self.bytes.len();
        rest
    }

    fn image(&mut self, width: u32, height: u32) -> Result<Image, String> {
        check_size(u64::from(width), u64::from(height)).map_err(|e| e.to_string())?;
        let len = width as usize * height as usize * 4;
        Ok(Image {
            width,
            height,
            rgba: self.take(len)?.to_vec(),
        })
    }

    fn finish(&self) -> Result<(), String> {
        if self.at == self.bytes.len() {
            Ok(())
        } else {
            Err("input has trailing bytes".to_owned())
        }
    }
}

/// Builds a returned buffer: a `u32` total length, then the body.
struct Writer {
    bytes: Vec<u8>,
}

impl Writer {
    fn new(body_len: usize) -> Self {
        let mut bytes = Vec::with_capacity(4 + body_len);
        bytes.extend_from_slice(&[0; 4]);
        Self { bytes }
    }

    fn u32(&mut self, value: u32) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    fn i32(&mut self, value: i32) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    fn raw(&mut self, value: &[u8]) {
        self.bytes.extend_from_slice(value);
    }

    fn finish(mut self) -> Result<Vec<u8>, String> {
        let len = u32::try_from(self.bytes.len()).map_err(|_| "result is over 4 GiB")?;
        self.bytes[..4].copy_from_slice(&len.to_le_bytes());
        Ok(self.bytes)
    }
}

/// Parses a mesh upload (see the crate documentation for the layout).
pub fn parse_mesh(bytes: &[u8]) -> Result<TriMesh, String> {
    let mut input = Reader::new(bytes);
    let vertices = input.count(12)?;
    let triangles = input.count(12)?;
    let roles = input.count(4)?;
    let mut role_table = Vec::with_capacity(roles);
    for _ in 0..roles {
        let len = input.count(1)?;
        let name = std::str::from_utf8(input.take(len)?).map_err(|_| "role name is not UTF-8")?;
        role_table.push(name.to_owned());
    }
    let has_roles = match input.u32()? {
        0 => false,
        1 => true,
        _ => return Err("triangle role flag must be 0 or 1".to_owned()),
    };
    let positions = input.f32s(vertices * 3)?;
    let indices = input.u32s(triangles * 3)?;
    let triangle_roles = if has_roles {
        input.u32s(triangles)?
    } else {
        Vec::new()
    };
    input.finish()?;
    Ok(TriMesh {
        positions,
        triangles: indices,
        role_table,
        triangle_roles,
    })
}

impl Engine {
    pub fn with_max_cells(max_cells: usize) -> Self {
        Self {
            meshes: BTreeMap::new(),
            scenes: BTreeMap::new(),
            voxelizations: BTreeMap::new(),
            next_handle: 1,
            max_cells,
        }
    }

    fn handle(&mut self) -> Result<u32, String> {
        let handle = self.next_handle;
        self.next_handle = handle.checked_add(1).ok_or("out of handles")?;
        Ok(handle)
    }

    /// Stores a mesh upload; returns its handle (never 0).
    pub fn add_mesh(&mut self, bytes: &[u8]) -> Result<u32, String> {
        let mesh = parse_mesh(bytes)?;
        let handle = self.handle()?;
        self.meshes.insert(handle, mesh);
        Ok(handle)
    }

    /// Forgets a mesh and its cached voxelizations. Unknown handles are ignored.
    pub fn remove_mesh(&mut self, handle: u32) {
        self.meshes.remove(&handle);
        self.voxelizations.retain(|key, _| key.mesh != handle);
    }

    pub fn mesh_count(&self) -> usize {
        self.meshes.len()
    }

    pub fn cached_voxelizations(&self) -> usize {
        self.voxelizations.len()
    }

    /// Parses a frame scene, swapping mesh handles for their meshes.
    fn scene(&self, json: &[u8]) -> Result<(Scene, Vec<Option<u32>>), String> {
        let request: SceneRequest =
            serde_json::from_slice(json).map_err(|e| format!("invalid scene: {e}"))?;
        let mut handles = Vec::with_capacity(request.parts.len());
        let mut parts = Vec::with_capacity(request.parts.len());
        for part in request.parts {
            let mesh = match part.mesh {
                MeshRef::Handle(handle) => {
                    handles.push(Some(handle));
                    self.meshes
                        .get(&handle)
                        .cloned()
                        .ok_or_else(|| format!("part {:?} names unknown mesh {handle}", part.id))?
                }
                MeshRef::Inline(mesh) => {
                    handles.push(None);
                    mesh
                }
            };
            parts.push(Part {
                id: part.id,
                parent_id: part.parent_id,
                role: part.role,
                strike: part.strike,
                transform: part.transform,
                mesh,
            });
        }
        let scene = Scene {
            format_version: request.format_version,
            grid: request.grid,
            topology_mode: request.topology_mode,
            parts,
            render: request.render,
        };
        Ok((scene, handles))
    }

    /// Validates and voxelizes a frame scene; returns its handle (never 0).
    pub fn build_scene(&mut self, json: &[u8]) -> Result<u32, String> {
        let (scene, handles) = self.scene(json)?;
        let (cache, max_cells) = (&mut self.voxelizations, self.max_cells);
        let voxels = build_voxel_scene_using(&scene, |index, part| {
            let key =
                handles[index].map(|mesh| VoxelKey::new(mesh, &scene.grid, scene.topology_mode));
            if let Some(found) = key.and_then(|key| cache.get(&key)) {
                return Ok(found.clone());
            }
            let result = voxelize(&part.mesh, &scene.grid, scene.topology_mode, max_cells)?;
            if let Some(key) = key {
                cache.insert(key, result.clone());
            }
            Ok(result)
        })
        .map_err(|e| e.to_string())?;
        let settings = scene.render_settings();
        let handle = self.handle()?;
        self.scenes.insert(handle, BuiltScene { voxels, settings });
        Ok(handle)
    }

    pub fn remove_scene(&mut self, handle: u32) {
        self.scenes.remove(&handle);
    }

    /// Replaces a built scene's render settings with a contract `render` object.
    pub fn set_settings(&mut self, handle: u32, json: &[u8]) -> Result<(), String> {
        let settings: RenderSettings =
            serde_json::from_slice(json).map_err(|e| format!("invalid render settings: {e}"))?;
        settings.validate().map_err(|e| e.to_string())?;
        let built = self
            .scenes
            .get_mut(&handle)
            .ok_or_else(|| format!("unknown scene {handle}"))?;
        built.settings = settings;
        Ok(())
    }

    /// [`Engine::depth_range`] as a returned buffer (layout in the crate docs).
    pub fn depth_range_bytes(&self, handle: u32) -> Result<Vec<u8>, String> {
        let range = self.depth_range(handle)?;
        let mut out = Writer::new(20);
        out.u32(u32::from(range.is_some()));
        let (far, near) = range.map_or((0.0, 0.0), |r| (r.far, r.near));
        out.raw(&far.to_le_bytes());
        out.raw(&near.to_le_bytes());
        out.finish()
    }

    fn built(&self, handle: u32) -> Result<&BuiltScene, String> {
        self.scenes
            .get(&handle)
            .ok_or_else(|| format!("unknown scene {handle}"))
    }

    /// The camera depth range of the splats the scene draws, if it draws any.
    pub fn depth_range(&self, handle: u32) -> Result<Option<DepthRange>, String> {
        let built = self.built(handle)?;
        depth_range(&built.voxels, &built.settings).map_err(|e| e.to_string())
    }

    /// Renders a built scene: the colour image alone (`passes` 0), the five passes
    /// colour, normal, depth, part ID and emission (1), or those and specular (2 or
    /// more). `range` gives the passes one depth scale across frames; `None`
    /// normalizes over this frame.
    pub fn render(
        &self,
        handle: u32,
        passes: u32,
        range: Option<DepthRange>,
    ) -> Result<Vec<u8>, String> {
        let built = self.built(handle)?;
        let (images, origin) = if passes != 0 {
            let p = render_passes_with_depth(&built.voxels, &built.settings, range)
                .map_err(|e| e.to_string())?;
            let mut images = vec![p.color, p.normal, p.depth, p.part_id, p.emission];
            if passes >= 2 {
                images.push(p.specular);
            }
            (images, p.origin)
        } else {
            let frame = render_frame(&built.voxels, &built.settings).map_err(|e| e.to_string())?;
            (vec![frame.image], frame.origin)
        };
        let (width, height) = (images[0].width, images[0].height);
        let mut out = Writer::new(20 + images.iter().map(|i| i.rgba.len()).sum::<usize>());
        out.i32(origin[0]);
        out.i32(origin[1]);
        out.u32(width);
        out.u32(height);
        out.u32(images.len() as u32);
        for image in &images {
            out.raw(&image.rgba);
        }
        out.finish()
    }
}

/// The JSON head of a sheet upload.
#[derive(Deserialize)]
struct PackRequest {
    lines: Vec<usize>,
    #[serde(default)]
    layout: SheetOptions,
    #[serde(default = "one")]
    scale: u32,
}

fn one() -> u32 {
    1
}

/// Reads a `u32` length and the JSON of that length that follows.
fn json_head<T: for<'de> Deserialize<'de>>(input: &mut Reader, what: &str) -> Result<T, String> {
    let len = input.u32()? as usize;
    serde_json::from_slice(input.take(len)?).map_err(|e| format!("{what}: {e}"))
}

/// The engine file formats as JSON `[{"id","label"}]`.
pub fn formats() -> Result<Vec<u8>, String> {
    let list: Vec<serde_json::Value> = Format::ALL
        .into_iter()
        .map(|f| serde_json::json!({"id": f.id(), "label": f.label()}))
        .collect();
    json_buffer(&serde_json::Value::Array(list))
}

/// The head of an export request.
#[derive(Deserialize)]
struct ExportRequest {
    sidecar: serde_json::Value,
    name: String,
    formats: Vec<String>,
}

/// Writes the files of the asked formats for a sheet and its colour image.
pub fn export_files(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut input = Reader::new(bytes);
    let request: ExportRequest = json_head(&mut input, "export request")?;
    let (width, height) = (input.u32()?, input.u32()?);
    let image = input.image(width, height)?;
    input.finish()?;
    let sheet =
        Sheet::from_json(&request.sidecar.to_string(), &request.name).map_err(|e| e.to_string())?;
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    for id in &request.formats {
        let format = Format::from_id(id).ok_or_else(|| format!("unknown format {id:?}"))?;
        for file in export(&sheet, format).map_err(|e| e.to_string())? {
            let data = match file.content {
                Content::Text(text) => text.into_bytes(),
                Content::Image(plan) => {
                    let (w, h, rgba) = plan
                        .draw(&sheet, image.width, image.height, &image.rgba)
                        .map_err(|e| format!("{}: {e}", file.name))?;
                    let drawn = Image {
                        width: w,
                        height: h,
                        rgba,
                    };
                    png_io::encode(&drawn).map_err(|e| format!("{}: {e}", file.name))?
                }
            };
            files.push((file.name, data));
        }
    }
    let size: usize = files.iter().map(|(n, d)| 8 + n.len() + d.len()).sum();
    let mut out = Writer::new(4 + size);
    out.u32(files.len() as u32);
    for (name, data) in &files {
        out.u32(name.len() as u32);
        out.raw(name.as_bytes());
        out.u32(data.len() as u32);
        out.raw(data);
    }
    out.finish()
}

/// Packs frames into a sheet with `batch::pack_lines` (layouts in the crate docs).
pub fn pack(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut input = Reader::new(bytes);
    let request: PackRequest = json_head(&mut input, "sheet request")?;
    request.layout.validate()?;
    if !(1..=64).contains(&request.scale) {
        return Err("scale must be in 1..=64".to_owned());
    }
    let count = input.count(16)?;
    let mut frames = Vec::with_capacity(count);
    for _ in 0..count {
        let origin = [input.i32()?, input.i32()?];
        let (width, height) = (input.u32()?, input.u32()?);
        frames.push(Frame {
            image: input.image(width, height)?,
            origin,
        });
    }
    input.finish()?;
    let sheet = pack_lines(&frames, &request.lines, &request.layout, request.scale)
        .map_err(|e| e.to_string())?;
    let mut out = Writer::new(40 + 24 * count + sheet.image.rgba.len());
    out.u32(sheet.image.width);
    out.u32(sheet.image.height);
    out.u32(sheet.cell_width);
    out.u32(sheet.cell_height);
    out.u32(sheet.columns);
    out.i32(sheet.origin[0]);
    out.i32(sheet.origin[1]);
    out.u32(sheet.margin);
    out.u32(sheet.spacing);
    out.u32(sheet.frames.len() as u32);
    for (frame, cell) in sheet.frames.iter().zip(&sheet.cells) {
        out.u32(frame.x);
        out.u32(frame.y);
        out.u32(frame.width);
        out.u32(frame.height);
        out.u32(cell[0]);
        out.u32(cell[1]);
    }
    out.raw(&sheet.image.rgba);
    out.finish()
}

/// Encodes RGBA pixels as PNG with the renderer's encoder, scaled by a whole factor.
pub fn png(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut input = Reader::new(bytes);
    let (width, height, scale) = (input.u32()?, input.u32()?, input.u32()?);
    if !(1..=64).contains(&scale) {
        return Err("scale must be in 1..=64".to_owned());
    }
    let image = input.image(width, height)?;
    input.finish()?;
    let image = image.scaled(scale).map_err(|e| e.to_string())?;
    let encoded = png_io::encode(&image).map_err(|e| e.to_string())?;
    let mut out = Writer::new(encoded.len());
    out.raw(&encoded);
    out.finish()
}

/// The colours of a palette file (`.hex`, GIMP, JASC or PNG) as JSON `[[r,g,b],...]`.
pub fn palette(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let colours = voxelsplat_model::parse_palette(bytes).map_err(|e| e.to_string())?;
    let text = serde_json::to_string(&colours).map_err(|e| e.to_string())?;
    let mut out = Writer::new(text.len());
    out.raw(text.as_bytes());
    out.finish()
}

fn json_buffer(value: &serde_json::Value) -> Result<Vec<u8>, String> {
    let text = serde_json::to_string(value).map_err(|e| e.to_string())?;
    let mut out = Writer::new(text.len());
    out.raw(text.as_bytes());
    out.finish()
}

/// A profile's name, variants, models and palette files as JSON.
pub fn profile_info(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "profile: the file is not UTF-8 text")?;
    let profile = Profile::from_json(text).map_err(|e| e.to_string())?;
    let models: Vec<serde_json::Value> = profile
        .models()
        .into_iter()
        .map(|m| serde_json::json!({"name": m.name, "file": m.file}))
        .collect();
    let mut info = serde_json::json!({
        "name": profile.name(),
        "variants": profile.variants(),
        "models": models,
        "palettes": profile.palette_files(),
    });
    if !profile.exports().is_empty() {
        info["exports"] = serde_json::json!(profile.exports());
    }
    json_buffer(&info)
}

/// The request of `profile_settings`: the profile's text, which model and variant, and
/// the colours of each palette file by the path the profile writes.
#[derive(Deserialize)]
struct ProfileRequest {
    profile: String,
    model: Option<String>,
    variant: Option<String>,
    #[serde(default)]
    palettes: BTreeMap<String, Vec<[u8; 3]>>,
}

/// The settings a profile gives one model in one variant, or its own when no model is
/// named, as JSON.
pub fn profile_settings(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let request: ProfileRequest =
        serde_json::from_slice(bytes).map_err(|e| format!("profile request: {e}"))?;
    let profile = Profile::from_json(&request.profile).map_err(|e| e.to_string())?;
    // A palette file is read from the colours the page already holds, written as `.hex`.
    let read = |path: &str| {
        request.palettes.get(path).map(|colours| {
            colours
                .iter()
                .map(|c| format!("{:02x}{:02x}{:02x}\n", c[0], c[1], c[2]))
                .collect::<String>()
                .into_bytes()
        })
    };
    let variant = request.variant.as_deref();
    let settings = match request.model.as_deref() {
        Some(model) => profile.settings(model, variant, &read),
        None => profile.own_settings(variant, &read),
    }
    .map_err(|e| e.to_string())?;
    json_buffer(&serde_json::to_value(&settings).map_err(|e| e.to_string())?)
}

/// Reads a PNG screenshot: `u32` most colours, `u32` tile size in art pixels, then the
/// file. The result is the pixel size, palette, outline and a profile as JSON.
pub fn match_screenshot(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut input = Reader::new(bytes);
    let colours = input.u32()? as usize;
    let tile = input.u32()?;
    let rest = input.rest();
    let image = png_io::decode(rest).map_err(|e| format!("not a readable PNG: {e}"))?;
    let options = MatchOptions { colours, tile };
    let found = match_art(&[image], &options).map_err(|e| e.to_string())?;
    let palette: Vec<[u8; 3]> = found.palette.iter().map(|e| e.rgb).collect();
    json_buffer(&serde_json::json!({
        "pixelSize": found.pixel_size,
        "palette": palette,
        "exact": found.exact,
        "outline": found.outline,
        "profile": found.profile("Game", &options),
    }))
}

/// Versions and limits as JSON: the crate, the scene format it writes, the most cells
/// one part may span and the largest image it draws or packs.
pub fn info() -> Result<Vec<u8>, String> {
    let text = serde_json::json!({
        "version": env!("CARGO_PKG_VERSION"),
        "format_version": FORMAT_VERSION,
        "max_cells": MAX_CELLS,
        "max_image_side": MAX_IMAGE_SIDE,
        "max_image_pixels": MAX_IMAGE_PIXELS,
    })
    .to_string();
    let mut out = Writer::new(text.len());
    out.raw(text.as_bytes());
    out.finish()
}

#[cfg(target_family = "wasm")]
mod exports {
    //! The module's exported functions: pointer glue around [`Engine`] and friends.

    use std::{cell::RefCell, ptr, slice};

    use voxelsplat_core::render::DepthRange;

    use super::{
        Engine, export_files, formats, info, match_screenshot, pack, palette, png, profile_info,
        profile_settings,
    };

    thread_local! {
        static ENGINE: RefCell<Engine> = RefCell::new(Engine::default());
        static ERROR: RefCell<String> = const { RefCell::new(String::new()) };
    }

    fn set_error(message: String) {
        ERROR.with(|error| *error.borrow_mut() = message);
    }

    fn input<'a>(ptr: *const u8, len: usize) -> &'a [u8] {
        if len == 0 {
            return &[];
        }
        // SAFETY: the page passes a buffer from `vs_alloc` of at least `len` bytes.
        unsafe { slice::from_raw_parts(ptr, len) }
    }

    fn leak(bytes: Vec<u8>) -> *mut u8 {
        Box::into_raw(bytes.into_boxed_slice()).cast::<u8>()
    }

    fn buffer(result: Result<Vec<u8>, String>) -> *mut u8 {
        match result {
            Ok(bytes) => leak(bytes),
            Err(message) => {
                set_error(message);
                ptr::null_mut()
            }
        }
    }

    fn handle(result: Result<u32, String>) -> u32 {
        result.unwrap_or_else(|message| {
            set_error(message);
            0
        })
    }

    /// Records panic messages for `vs_error`; the module traps after a panic, so the
    /// page reads the message and then loads a fresh instance.
    #[unsafe(no_mangle)]
    pub extern "C" fn vs_init() {
        std::panic::set_hook(Box::new(|panic| {
            set_error(format!("internal error: {panic}"))
        }));
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn vs_alloc(len: usize) -> *mut u8 {
        leak(vec![0; len])
    }

    /// # Safety
    /// `ptr` and `len` must come from `vs_alloc` or a returned buffer, freed once.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn vs_free(ptr: *mut u8, len: usize) {
        if !ptr.is_null() {
            // SAFETY: as documented, the pair came from a leaked boxed slice.
            drop(unsafe { Box::from_raw(ptr::slice_from_raw_parts_mut(ptr, len)) });
        }
    }

    /// The last error message as a returned buffer, or null when there is none.
    #[unsafe(no_mangle)]
    pub extern "C" fn vs_error() -> *mut u8 {
        let message = ERROR.with(|error| std::mem::take(&mut *error.borrow_mut()));
        if message.is_empty() {
            return ptr::null_mut();
        }
        let mut out = Vec::with_capacity(4 + message.len());
        out.extend_from_slice(&((4 + message.len()) as u32).to_le_bytes());
        out.extend_from_slice(message.as_bytes());
        leak(out)
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn vs_info() -> *mut u8 {
        buffer(info())
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn vs_mesh_add(ptr: *const u8, len: usize) -> u32 {
        handle(ENGINE.with(|e| e.borrow_mut().add_mesh(input(ptr, len))))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn vs_mesh_remove(handle: u32) {
        ENGINE.with(|e| e.borrow_mut().remove_mesh(handle));
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn vs_scene_build(ptr: *const u8, len: usize) -> u32 {
        handle(ENGINE.with(|e| e.borrow_mut().build_scene(input(ptr, len))))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn vs_scene_remove(handle: u32) {
        ENGINE.with(|e| e.borrow_mut().remove_scene(handle));
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn vs_scene_settings(handle: u32, ptr: *const u8, len: usize) -> u32 {
        match ENGINE.with(|e| e.borrow_mut().set_settings(handle, input(ptr, len))) {
            Ok(()) => 1,
            Err(message) => {
                set_error(message);
                0
            }
        }
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn vs_scene_depth_range(handle: u32) -> *mut u8 {
        buffer(ENGINE.with(|e| e.borrow().depth_range_bytes(handle)))
    }

    /// Renders a built scene. `passes` 0 renders colour only, 1 the five images colour,
    /// normal, depth, part ID and emission, and 2 those and specular, with one depth
    /// scale `far..near` when `use_range` is not 0.
    #[unsafe(no_mangle)]
    pub extern "C" fn vs_scene_render(
        handle: u32,
        passes: u32,
        use_range: u32,
        far: f64,
        near: f64,
    ) -> *mut u8 {
        let range = (use_range != 0).then_some(DepthRange { far, near });
        if range.is_some_and(|r| !r.far.is_finite() || !r.near.is_finite()) {
            set_error("depth range must be finite".to_owned());
            return ptr::null_mut();
        }
        buffer(ENGINE.with(|e| e.borrow().render(handle, passes, range)))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn vs_pack_sheet(ptr: *const u8, len: usize) -> *mut u8 {
        buffer(pack(input(ptr, len)))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn vs_formats() -> *mut u8 {
        buffer(formats())
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn vs_export(ptr: *const u8, len: usize) -> *mut u8 {
        buffer(export_files(input(ptr, len)))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn vs_png(ptr: *const u8, len: usize) -> *mut u8 {
        buffer(png(input(ptr, len)))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn vs_palette(ptr: *const u8, len: usize) -> *mut u8 {
        buffer(palette(input(ptr, len)))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn vs_profile(ptr: *const u8, len: usize) -> *mut u8 {
        buffer(profile_info(input(ptr, len)))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn vs_profile_settings(ptr: *const u8, len: usize) -> *mut u8 {
        buffer(profile_settings(input(ptr, len)))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn vs_match(ptr: *const u8, len: usize) -> *mut u8 {
        buffer(match_screenshot(input(ptr, len)))
    }
}

#[cfg(test)]
mod tests {
    use voxelsplat_core::{
        render::{render_frame, render_passes_with_depth},
        scene::build_voxel_scene,
    };

    use super::*;

    fn trap() -> Scene {
        serde_json::from_str(include_str!("../../../fixtures/trap.scene.json")).unwrap()
    }

    fn mesh_bytes(mesh: &TriMesh) -> Vec<u8> {
        let mut out = Vec::new();
        let u32s = |values: &[u32], out: &mut Vec<u8>| {
            for v in values {
                out.extend_from_slice(&v.to_le_bytes());
            }
        };
        u32s(
            &[
                (mesh.positions.len() / 3) as u32,
                (mesh.triangles.len() / 3) as u32,
                mesh.role_table.len() as u32,
            ],
            &mut out,
        );
        for role in &mesh.role_table {
            u32s(&[role.len() as u32], &mut out);
            out.extend_from_slice(role.as_bytes());
        }
        u32s(&[u32::from(!mesh.triangle_roles.is_empty())], &mut out);
        for p in &mesh.positions {
            out.extend_from_slice(&p.to_le_bytes());
        }
        u32s(&mesh.triangles, &mut out);
        u32s(&mesh.triangle_roles, &mut out);
        out
    }

    /// The scene as a frame request naming uploaded meshes.
    fn request(scene: &Scene, handles: &[u32]) -> Vec<u8> {
        let mut value = serde_json::to_value(scene).unwrap();
        for (part, handle) in value["parts"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .zip(handles)
        {
            part["mesh"] = (*handle).into();
        }
        serde_json::to_vec(&value).unwrap()
    }

    fn upload(engine: &mut Engine, scene: &Scene) -> Vec<u32> {
        scene
            .parts
            .iter()
            .map(|p| engine.add_mesh(&mesh_bytes(&p.mesh)).unwrap())
            .collect()
    }

    struct Rendered {
        origin: [i32; 2],
        images: Vec<Image>,
    }

    fn read_render(bytes: &[u8]) -> Rendered {
        let mut r = Reader::new(bytes);
        assert_eq!(r.u32().unwrap() as usize, bytes.len());
        let origin = [r.i32().unwrap(), r.i32().unwrap()];
        let (w, h, count) = (r.u32().unwrap(), r.u32().unwrap(), r.u32().unwrap());
        let images = (0..count).map(|_| r.image(w, h).unwrap()).collect();
        r.finish().unwrap();
        Rendered { origin, images }
    }

    #[test]
    fn meshes_round_trip_through_the_upload_layout() {
        let mut mesh = trap().parts[0].mesh.clone();
        mesh.role_table = vec!["bone".into(), "glow é".into()];
        mesh.triangle_roles = (0..mesh.triangles.len() / 3)
            .map(|i| (i % 3) as u32)
            .collect();
        assert_eq!(parse_mesh(&mesh_bytes(&mesh)).unwrap(), mesh);
    }

    #[test]
    fn broken_uploads_are_errors() {
        let good = mesh_bytes(&trap().parts[0].mesh);
        for cut in [0, 3, 11, good.len() - 1] {
            assert!(parse_mesh(&good[..cut]).is_err(), "{cut}");
        }
        let mut long = good.clone();
        long.push(0);
        assert!(parse_mesh(&long).is_err());
        let mut huge = good;
        huge[..4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(parse_mesh(&huge).is_err());
    }

    #[test]
    fn handle_scenes_render_like_the_native_pipeline() {
        let scene = trap();
        let mut engine = Engine::default();
        let handles = upload(&mut engine, &scene);
        let built = engine.build_scene(&request(&scene, &handles)).unwrap();

        let native = build_voxel_scene(&scene).unwrap();
        let settings = scene.render_settings();
        let frame = render_frame(&native, &settings).unwrap();
        let colour = read_render(&engine.render(built, 0, None).unwrap());
        assert_eq!(colour.origin, frame.origin);
        assert_eq!(colour.images, vec![frame.image]);

        let range = Some(DepthRange {
            far: -40.0,
            near: 40.0,
        });
        let p = render_passes_with_depth(&native, &settings, range).unwrap();
        let passes = read_render(&engine.render(built, 1, range).unwrap());
        assert_eq!(passes.origin, p.origin);
        assert_eq!(
            passes.images,
            vec![p.color, p.normal, p.depth, p.part_id, p.emission]
        );
        assert_eq!(
            engine.depth_range(built).unwrap(),
            voxelsplat_core::render::depth_range(&native, &settings).unwrap()
        );
    }

    #[test]
    fn inline_meshes_render_like_the_native_pipeline() {
        let scene = trap();
        let mut engine = Engine::default();
        let built = engine
            .build_scene(&serde_json::to_vec(&scene).unwrap())
            .unwrap();
        let frame = render_frame(
            &build_voxel_scene(&scene).unwrap(),
            &scene.render_settings(),
        )
        .unwrap();
        assert_eq!(
            read_render(&engine.render(built, 0, None).unwrap()).images,
            vec![frame.image]
        );
        assert_eq!(engine.cached_voxelizations(), 0);
    }

    #[test]
    fn rigid_parts_voxelize_once_and_still_render_each_pose() {
        let mut scene = trap();
        let mut engine = Engine::default();
        let handles = upload(&mut engine, &scene);
        for step in 0..4 {
            scene.parts[1].transform[11] = 0.2 + 0.1 * step as f32;
            let built = engine.build_scene(&request(&scene, &handles)).unwrap();
            let expected = render_frame(
                &build_voxel_scene(&scene).unwrap(),
                &scene.render_settings(),
            )
            .unwrap();
            let got = read_render(&engine.render(built, 0, None).unwrap());
            assert_eq!(
                (got.origin, &got.images[0]),
                (expected.origin, &expected.image)
            );
            engine.remove_scene(built);
            assert_eq!(engine.cached_voxelizations(), scene.parts.len());
        }
        // A finer grid is a different voxelization.
        scene.grid.voxel_size *= 0.5;
        engine.build_scene(&request(&scene, &handles)).unwrap();
        assert_eq!(engine.cached_voxelizations(), 2 * scene.parts.len());
        engine.remove_mesh(handles[0]);
        assert_eq!(engine.cached_voxelizations(), 2 * (scene.parts.len() - 1));
        assert_eq!(engine.mesh_count(), scene.parts.len() - 1);
    }

    #[test]
    fn scene_errors_are_reported() {
        let scene = trap();
        let mut engine = Engine::default();
        let missing = engine
            .build_scene(&request(&scene, &[7, 8, 9]))
            .unwrap_err();
        assert!(missing.contains("unknown mesh 7"), "{missing}");
        assert!(
            engine
                .build_scene(b"{")
                .unwrap_err()
                .starts_with("invalid scene")
        );
        let mut bad = scene.clone();
        bad.grid.voxel_size = -1.0;
        let invalid = engine
            .build_scene(&serde_json::to_vec(&bad).unwrap())
            .unwrap_err();
        assert!(invalid.contains("voxel_size"), "{invalid}");
        let mut small = Engine::with_max_cells(8);
        let too_big = small
            .build_scene(&serde_json::to_vec(&scene).unwrap())
            .unwrap_err();
        assert!(too_big.contains("exceeding the limit"), "{too_big}");
        assert!(engine.render(99, 0, None).is_err());
        assert!(engine.depth_range(99).is_err());
    }

    #[test]
    fn new_settings_render_another_view_of_the_same_voxels() {
        let scene = trap();
        let mut engine = Engine::default();
        let built = engine
            .build_scene(&serde_json::to_vec(&scene).unwrap())
            .unwrap();
        let side = r#"{"camera":{"kind":"side"},"outline":null}"#;
        engine.set_settings(built, side.as_bytes()).unwrap();
        let mut native = scene.clone();
        native.render = Some(serde_json::from_str(side).unwrap());
        let expected = render_frame(
            &build_voxel_scene(&native).unwrap(),
            &native.render_settings(),
        )
        .unwrap();
        let got = read_render(&engine.render(built, 0, None).unwrap());
        assert_eq!(
            (got.origin, &got.images[0]),
            (expected.origin, &expected.image)
        );

        assert!(engine.set_settings(built, br#"{"splat_px":0}"#).is_err());
        assert!(engine.set_settings(built, b"[").is_err());
        assert!(engine.set_settings(99, side.as_bytes()).is_err());

        let bytes = engine.depth_range_bytes(built).unwrap();
        let mut r = Reader::new(&bytes);
        assert_eq!(r.u32().unwrap() as usize, bytes.len());
        assert_eq!(r.u32().unwrap(), 1);
        let far = f64::from_le_bytes(r.take(8).unwrap().try_into().unwrap());
        let near = f64::from_le_bytes(r.take(8).unwrap().try_into().unwrap());
        let range = engine.depth_range(built).unwrap().unwrap();
        assert_eq!((far, near), (range.far, range.near));
        assert!(far < near);
    }

    fn frame_bytes(frames: &[(i32, i32, u32, u32, u8)], head: &str) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&(head.len() as u32).to_le_bytes());
        out.extend_from_slice(head.as_bytes());
        out.extend_from_slice(&(frames.len() as u32).to_le_bytes());
        for &(ox, oy, w, h, fill) in frames {
            for v in [
                ox.to_le_bytes(),
                oy.to_le_bytes(),
                w.to_le_bytes(),
                h.to_le_bytes(),
            ] {
                out.extend_from_slice(&v);
            }
            out.extend(std::iter::repeat_n(fill, (w * h * 4) as usize));
        }
        out
    }

    #[test]
    fn sheets_pack_like_the_cli() {
        let frames = [(0, 3, 2, 3, 7), (2, 2, 4, 2, 9)];
        let input = frame_bytes(&frames, r#"{"lines":[2]}"#);
        let out = pack(&input).unwrap();
        let mut r = Reader::new(&out);
        assert_eq!(r.u32().unwrap() as usize, out.len());
        let head: Vec<u32> = (0..5).map(|_| r.u32().unwrap()).collect();
        assert_eq!(head, vec![8, 3, 4, 3, 2]);
        assert_eq!([r.i32().unwrap(), r.i32().unwrap()], [2, 3]);
        assert_eq!([r.u32().unwrap(), r.u32().unwrap()], [0, 0]);
        assert_eq!(r.u32().unwrap(), 2);
        let placed: Vec<u32> = (0..12).map(|_| r.u32().unwrap()).collect();
        assert_eq!(placed, vec![2, 0, 2, 3, 0, 0, 4, 1, 4, 2, 4, 0]);
        let sheet = r.image(8, 3).unwrap();
        r.finish().unwrap();
        assert_eq!(sheet.pixel(2, 0), [7; 4]);
        assert_eq!(sheet.pixel(4, 1), [9; 4]);
        assert_eq!(sheet.pixel(0, 0), [0; 4]);
        assert!(pack(&input[..input.len() - 1]).is_err());
        let wrong = frame_bytes(&frames, r#"{"lines":[3]}"#);
        assert!(pack(&wrong).unwrap_err().contains("frames"));
        let bad = frame_bytes(&frames, r#"{"lines":[2],"layout":{"anchor":[1,1]}}"#);
        assert!(pack(&bad).unwrap_err().contains("cell"));
    }

    #[test]
    fn formats_and_files_come_back() {
        let out = formats().unwrap();
        let list: serde_json::Value = serde_json::from_slice(&out[4..]).unwrap();
        assert_eq!(list[2]["id"], "godot");
        assert!(export_files(&[1, 0, 0, 0, b'x']).is_err());
    }

    #[test]
    fn pngs_match_the_renderer_encoder() {
        let mut image = Image::new(3, 2);
        image.fill_rect(1, 0, 1, 2, [10, 20, 30]);
        let mut input = Vec::new();
        for v in [3u32, 2, 2] {
            input.extend_from_slice(&v.to_le_bytes());
        }
        input.extend_from_slice(&image.rgba);
        let out = png(&input).unwrap();
        assert_eq!(
            &out[4..],
            png_io::encode(&image.scaled(2).unwrap()).unwrap()
        );
        input[8] = 0;
        assert!(png(&input).is_err());
    }

    #[test]
    fn palettes_come_back_as_json() {
        let out = palette(b"#1a1c2c\n5d275d\n").unwrap();
        assert_eq!(&out[4..], b"[[26,28,44],[93,39,93]]");
        assert!(palette(b"no colours here").unwrap_err().contains("line 1"));
    }

    const PROFILE: &str = r#"{"profile":1,"name":"game","models":[{"file":"a.glb","settings":{"size":4}}],"palette":"pal/day.hex","variants":{"night":{"settings":{"voxels_per_tile":8}}}}"#;

    fn json(out: &[u8]) -> serde_json::Value {
        serde_json::from_slice(&out[4..]).unwrap()
    }

    #[test]
    fn profiles_list_their_models_and_palettes() {
        let value = json(&profile_info(PROFILE.as_bytes()).unwrap());
        assert_eq!(value["name"], "game");
        assert_eq!(value["variants"], serde_json::json!(["night"]));
        assert_eq!(value["models"][0]["file"], "a.glb");
        assert_eq!(value["models"][0]["name"], "a");
        assert_eq!(value["palettes"], serde_json::json!(["pal/day.hex"]));
        assert!(profile_info(b"{").unwrap_err().contains("profile"));
    }

    #[test]
    fn profile_settings_read_palettes_from_the_request() {
        let request = serde_json::json!({
            "profile": PROFILE,
            "model": "a",
            "variant": "night",
            "palettes": {"pal/day.hex": [[26, 28, 44], [93, 39, 93]]},
        });
        let bytes = serde_json::to_vec(&request).unwrap();
        let value = json(&profile_settings(&bytes).unwrap());
        assert_eq!(value["size"], 4.0);
        assert_eq!(value["voxels_per_tile"], 8);
        assert_eq!(
            value["render"]["palette_lock"]["colors"],
            serde_json::json!([[26, 28, 44], [93, 39, 93]])
        );

        let request = serde_json::json!({"profile": PROFILE, "model": "a"});
        let error = profile_settings(&serde_json::to_vec(&request).unwrap()).unwrap_err();
        assert!(error.contains("pal/day.hex"), "{error}");

        let request = serde_json::json!({"profile": PROFILE, "model": "b"});
        assert!(profile_settings(&serde_json::to_vec(&request).unwrap()).is_err());

        let request = serde_json::json!({
            "profile": r#"{"profile":1,"models":[],"settings":{"size":2}}"#,
        });
        let value = json(&profile_settings(&serde_json::to_vec(&request).unwrap()).unwrap());
        assert_eq!(value["size"], 2.0);
    }

    #[test]
    fn screenshots_are_matched() {
        let mut rgba = Vec::new();
        for i in 0..64 * 64 {
            let on = (i % 64 / 4 + i / 64 / 4) % 2 == 0;
            rgba.extend_from_slice(if on {
                &[200, 40, 40, 255]
            } else {
                &[30, 30, 90, 255]
            });
        }
        let png = png_io::encode(&Image {
            width: 64,
            height: 64,
            rgba,
        })
        .unwrap();
        let mut input = Vec::new();
        input.extend_from_slice(&32u32.to_le_bytes());
        input.extend_from_slice(&16u32.to_le_bytes());
        input.extend_from_slice(&png);
        let value = json(&match_screenshot(&input).unwrap());
        assert_eq!(value["pixelSize"], 4);
        assert_eq!(value["palette"].as_array().unwrap().len(), 2);
        assert!(value["profile"]["models"].is_array());

        let mut bad = input[..8].to_vec();
        bad.extend_from_slice(&[1, 2, 3]);
        assert!(match_screenshot(&bad).unwrap_err().contains("PNG"));
    }

    #[test]
    fn info_names_the_format() {
        let out = info().unwrap();
        let value: serde_json::Value = serde_json::from_slice(&out[4..]).unwrap();
        assert_eq!(value["format_version"], FORMAT_VERSION);
        assert_eq!(value["max_cells"], MAX_CELLS);
        assert_eq!(value["max_image_side"], MAX_IMAGE_SIDE);
        assert_eq!(value["max_image_pixels"], MAX_IMAGE_PIXELS);
    }
}
