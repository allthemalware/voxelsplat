//! Rendering a model's clips to sprite sheets and sidecars.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{Value, json};
use voxelsplat_contract::{CameraKind, RenderSettings, Scene};
use voxelsplat_core::{
    batch::{SpriteSheet, pack_lines},
    png_io,
    render::{
        DepthRange, Frame, Image, Passes, depth_range, gather_splats, part_bounds, place_points,
        render_frame, render_passes_with_depth, render_shadow,
    },
    scene::{VoxelScene, build_voxel_scene_using},
    voxelize::{DEFAULT_MAX_CELLS, Voxelization, voxelize},
};

use crate::error::ModelError;
use crate::frames::{
    MeshSource, Run, STILL, part_box, part_casts_shadow, part_layer, sample_run, view_settings,
};
use crate::model::{Model, stable_id};
use crate::settings::{ModelSettings, pass_suffix};

/// The pixels of a sheet (the core's image type: straight-alpha RGBA, row-major).
pub type Rgba = Image;

/// The sheets of one clip, or of all clips with `sheet.together`: `images` holds
/// `"color"` and each requested pass by name (`normal`, `depth`, `part_id`, `emission`,
/// `specular`, `shadow`, `roles`); `sidecar` describes the layout. See
/// `docs/shadow-roles.md` for the last two.
#[derive(Debug, Clone)]
pub struct ClipSheets {
    /// The clip's name; empty when the sheets hold every clip.
    pub clip: String,
    /// File name stem, as the web page names them: `<model>_<clip>`, or `<model>` when
    /// the sheets hold every clip.
    pub base: String,
    pub images: BTreeMap<String, Rgba>,
    /// The images of each layer (see `docs/layers.md`) by layer name, then by the same
    /// keys as `images`. Empty when the model has no layers.
    pub layers: BTreeMap<String, BTreeMap<String, Rgba>>,
    pub sidecar: Value,
}

impl ClipSheets {
    /// The names of the files `files` gives, in the same order.
    pub fn file_names(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .images
            .keys()
            .map(|pass| format!("{}{}.png", self.base, pass_suffix(pass)))
            .collect();
        for (layer, images) in &self.layers {
            out.extend(
                images
                    .keys()
                    .map(|pass| format!("{}_{layer}{}.png", self.base, pass_suffix(pass))),
            );
        }
        out.push(format!("{}.json", self.base));
        out
    }

    /// The PNG file name and bytes of every image, then those of every layer, then the
    /// sidecar's.
    pub fn files(&self) -> Result<Vec<(String, Vec<u8>)>, ModelError> {
        let mut out = Vec::new();
        for (pass, image) in &self.images {
            let name = format!("{}{}.png", self.base, pass_suffix(pass));
            out.push((name, encode_png(image)?));
        }
        for (layer, images) in &self.layers {
            for (pass, image) in images {
                let name = format!("{}_{layer}{}.png", self.base, pass_suffix(pass));
                out.push((name, encode_png(image)?));
            }
        }
        out.push((
            format!("{}.json", self.base),
            (serde_json::to_string_pretty(&self.sidecar).unwrap() + "\n").into_bytes(),
        ));
        Ok(out)
    }
}

/// Encodes an image as PNG, byte-stable across platforms.
pub fn encode_png(image: &Image) -> Result<Vec<u8>, ModelError> {
    png_io::encode(image).map_err(|e| ModelError::Render(e.to_string()))
}

fn render_err(e: impl std::fmt::Display) -> ModelError {
    ModelError::Render(e.to_string())
}

/// Applies `f` to `0..count` with up to `threads` workers (0 = available parallelism),
/// keeping order. Returns the error of the lowest failing index, whatever the thread count.
pub(crate) fn parallel_map<T, F>(count: usize, threads: usize, f: F) -> Result<Vec<T>, ModelError>
where
    T: Send,
    F: Fn(usize) -> Result<T, ModelError> + Sync,
{
    let workers = if threads == 0 {
        std::thread::available_parallelism().map_or(1, |n| n.get())
    } else {
        threads
    }
    .min(count.max(1));
    if workers <= 1 {
        return (0..count).map(f).collect();
    }
    let next = AtomicUsize::new(0);
    let slots: Vec<Mutex<Option<Result<T, ModelError>>>> =
        (0..count).map(|_| Mutex::new(None)).collect();
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= count {
                        break;
                    }
                    *slots[i].lock().unwrap() = Some(f(i));
                }
            });
        }
    });
    slots
        .into_iter()
        .map(|s| s.into_inner().unwrap().expect("every item is processed"))
        .collect()
}

/// The names of the clips a render covers: the settings' list, or every clip, or
/// `still` for a model without animation.
fn clip_names(model: &Model, settings: &ModelSettings) -> Vec<String> {
    if !settings.clips.is_empty() {
        return settings.clips.iter().map(|c| c.name.clone()).collect();
    }
    if model.clips.is_empty() {
        return vec![STILL.to_owned()];
    }
    model.clips.iter().map(|c| c.name.clone()).collect()
}

/// The scenes of every frame of `clip` in one view, as full scene documents (every
/// part's mesh written out), for inspection or for rendering with the CLI.
pub fn frame_scenes(
    model: &Model,
    settings: &ModelSettings,
    clip: &str,
    view: u8,
) -> Result<Vec<Scene>, ModelError> {
    settings.validate()?;
    let split = model.split_by_layer(settings);
    let model = split.as_ref().unwrap_or(model);
    let run = sample_run(model, settings, clip)?;
    let render = view_settings(settings, &run.roles, view);
    Ok((0..run.times.len())
        .map(|f| {
            let mut scene = run.scene(model, settings, f, true);
            scene.render = Some(render.clone());
            scene
        })
        .collect())
}

/// Renders every requested clip (see [`ModelSettings::clips`]) to sheets, one per clip,
/// or one for all with `sheet.together`. The same model and settings give the same bytes
/// whatever `threads` is (0 = available parallelism).
pub fn render_model(
    model: &Model,
    settings: &ModelSettings,
    threads: usize,
) -> Result<Vec<ClipSheets>, ModelError> {
    settings.validate()?;
    let split = model.split_by_layer(settings);
    let model = split.as_ref().unwrap_or(model);
    if settings.render.ascii.is_some() {
        if let Some(layer) = model.parts.iter().find_map(|p| part_layer(p, settings)) {
            return Err(ModelError::Settings(format!(
                "layer {layer:?} does not work with render.ascii"
            )));
        }
    }
    let names = clip_names(model, settings);
    let sheets = if settings.sheet.together {
        let clips = names
            .iter()
            .map(|name| voxelize_clip(model, settings, name, threads))
            .collect::<Result<Vec<_>, _>>()?;
        vec![render_sheets(
            model,
            settings,
            &clips,
            stable_id(model.name()),
            threads,
        )?]
    } else {
        names
            .iter()
            .map(|name| {
                let clip = voxelize_clip(model, settings, name, threads)?;
                let base = base_name(
                    model.name(),
                    clip.run.clip.map(|c| model.clips[c].name.as_str()),
                );
                render_sheets(model, settings, &[clip], base, threads)
            })
            .collect::<Result<Vec<_>, _>>()?
    };
    // Layers make names like `<model>_<clip>_<layer>.png`, which another clip's can equal.
    if sheets.iter().any(|s| !s.layers.is_empty()) {
        let mut seen = std::collections::BTreeSet::new();
        for name in sheets.iter().flat_map(ClipSheets::file_names) {
            if !seen.insert(name.clone()) {
                return Err(ModelError::Render(format!(
                    "two files would be called {name}; rename a layer or a clip"
                )));
            }
        }
    }
    Ok(sheets)
}

/// A clip posed and voxelized, one scene per frame.
struct Voxelized {
    run: Run,
    scenes: Vec<VoxelScene>,
}

fn voxelize_clip(
    model: &Model,
    settings: &ModelSettings,
    clip_name: &str,
    threads: usize,
) -> Result<Voxelized, ModelError> {
    let run = sample_run(model, settings, clip_name)?;
    let frame_count = run.times.len();

    // Rigid meshes voxelize once each; deformed ones every frame.
    let grid = crate::frames::grid_of(settings);
    let baked: Vec<Voxelization> = parallel_map(run.baked.len(), threads, |i| {
        let mesh = run.mesh_of(run.baked[i].part, &MeshSource::Baked(i), model);
        voxelize(&mesh, &grid, settings.topology, DEFAULT_MAX_CELLS).map_err(render_err)
    })?;
    let scenes: Vec<VoxelScene> = parallel_map(frame_count, threads, |f| {
        let scene = run.scene(model, settings, f, false);
        let mut voxel_scene =
            build_voxel_scene_using(&scene, |index, part| match &run.frames[f][index].mesh {
                MeshSource::Baked(id) => Ok(baked[*id].clone()),
                MeshSource::Deformed(_) => voxelize(
                    &part.mesh,
                    &scene.grid,
                    scene.topology_mode,
                    DEFAULT_MAX_CELLS,
                ),
            })
            .map_err(render_err)?;
        // A reused voxelization carries its cells' role indices but the frame scene left
        // the mesh (and with it the role table) out, so give each part its table back.
        for (index, part) in voxel_scene.parts.iter_mut().enumerate() {
            if part.role_table.is_empty() {
                part.role_table.clone_from(&run.roles.parts[index].table);
            }
        }
        Ok(voxel_scene)
    })?;
    Ok(Voxelized { run, scenes })
}

/// Renders the views of the clips into one set of sheets. Depth is normalized over every
/// frame of every clip and view together.
fn render_sheets(
    model: &Model,
    settings: &ModelSettings,
    clips: &[Voxelized],
    base: String,
    threads: usize,
) -> Result<ClipSheets, ModelError> {
    let views = &settings.views;
    let passes = settings.passes_wanted();
    let view_render: Vec<Vec<RenderSettings>> = clips
        .iter()
        .map(|clip| {
            views
                .iter()
                .map(|&v| view_settings(settings, &clip.run.roles, v))
                .collect()
        })
        .collect();

    // Every view of every frame of every clip, clip-major then view-major: each view of
    // each clip is a line of the sheet.
    let mut jobs: Vec<(usize, usize, usize)> = Vec::new();
    let mut lines: Vec<usize> = Vec::new();
    for (c, clip) in clips.iter().enumerate() {
        for v in 0..views.len() {
            lines.push(clip.scenes.len());
            jobs.extend((0..clip.scenes.len()).map(|f| (c, v, f)));
        }
    }
    let scene_of = |j: usize| {
        let (c, v, f) = jobs[j];
        (&clips[c].scenes[f], &view_render[c][v])
    };
    let sprite_passes = passes.iter().any(|p| *p != "shadow");
    let casts: Vec<bool> = model
        .parts
        .iter()
        .map(|p| part_casts_shadow(p, settings))
        .collect();
    let groups = Groups::of(model, settings);
    let mut shadows: Vec<Frame> = Vec::new();
    let mut layered: Vec<Vec<LayerFrame>> = Vec::new();
    let (mut colour, mut extra): (Vec<Frame>, Vec<Passes>) = if !groups.layers.is_empty() {
        let range = if passes.contains(&"depth") {
            let ranges = parallel_map(jobs.len(), threads, |j| {
                let (scene, render) = scene_of(j);
                depth_range(scene, render).map_err(render_err)
            })?;
            ranges.into_iter().flatten().reduce(DepthRange::union)
        } else {
            None
        };
        let to = passes.contains(&"shadow").then_some(settings.shadow.to);
        let done = parallel_map(jobs.len(), threads, |j| {
            let (scene, render) = scene_of(j);
            layered_frame(scene, render, &groups, &casts, to, range)
        })?;
        let mut colour = Vec::new();
        let mut extra = Vec::new();
        let mut body_shadows = Vec::new();
        for frame in done {
            colour.push(Frame {
                image: frame.body.color.clone(),
                origin: frame.body.origin,
            });
            extra.push(frame.body);
            body_shadows.push(frame.shadow);
            layered.push(frame.layers);
        }
        if to.is_some() {
            shadows = body_shadows.into_iter().flatten().collect();
        }
        (colour, extra)
    } else if !sprite_passes {
        let frames = parallel_map(jobs.len(), threads, |j| {
            let (scene, render) = scene_of(j);
            render_frame(scene, render).map_err(render_err)
        })?;
        (frames, Vec::new())
    } else {
        let ranges = parallel_map(jobs.len(), threads, |j| {
            let (scene, render) = scene_of(j);
            depth_range(scene, render).map_err(render_err)
        })?;
        let range = ranges.into_iter().flatten().reduce(DepthRange::union);
        let all = parallel_map(jobs.len(), threads, |j| {
            let (scene, render) = scene_of(j);
            render_passes_with_depth(scene, render, range).map_err(render_err)
        })?;
        let colour = all
            .iter()
            .map(|p| Frame {
                image: p.color.clone(),
                origin: p.origin,
            })
            .collect();
        (colour, all)
    };

    // The shadows, and the cells grown to hold them with the sprite around their common
    // origin. Without a shadow pass nothing is touched.
    if passes.contains(&"shadow") && groups.layers.is_empty() {
        shadows = parallel_map(jobs.len(), threads, |j| {
            let (scene, render) = scene_of(j);
            render_shadow(scene, render, settings.shadow.to, &casts).map_err(render_err)
        })?;
        grow_cells(&mut colour, &mut extra, &mut shadows);
    }

    let pack = |frames: &[Frame]| {
        pack_lines(frames, &lines, &settings.sheet, settings.scale).map_err(render_err)
    };
    let sheet = pack(&colour)?;

    // Points of every frame, and the boxes when asked for, in the order of the frames.
    let points: Vec<(String, Vec<[f64; 3]>)> = clips[0]
        .run
        .points
        .iter()
        .enumerate()
        .map(|(p, (name, _))| {
            let track = jobs
                .iter()
                .map(|&(c, v, f)| {
                    let at = clips[c].run.points[p].1[f];
                    place_points(&[at], &view_render[c][v])[0]
                })
                .collect();
            (name.clone(), track)
        })
        .collect();
    let boxes = if settings.boxes {
        let bounds = parallel_map(jobs.len(), threads, |j| {
            let (scene, render) = scene_of(j);
            part_bounds(scene, render).map_err(render_err)
        })?;
        let mut boxes: BTreeMap<String, Vec<Option<[i64; 4]>>> = BTreeMap::new();
        for part in &model.parts {
            if let Some(name) = part_box(part, settings) {
                boxes.entry(name).or_insert_with(|| vec![None; jobs.len()]);
            }
        }
        for (j, found) in bounds.iter().enumerate() {
            for (index, part) in model.parts.iter().enumerate() {
                let (Some(name), Some(Some(rect))) = (
                    part_box(part, settings),
                    found.get(index).map(|b| b.as_ref()),
                ) else {
                    continue;
                };
                let slot = &mut boxes.get_mut(&name).expect("every box name is listed")[j];
                *slot = Some(match slot {
                    Some(have) => union_rect(have, rect),
                    None => *rect,
                });
            }
        }
        boxes.into_iter().collect()
    } else {
        Vec::new()
    };
    let tracks = Tracks { points, boxes };
    let mut sidecar = sidecar(model, settings, clips, &sheet, &base, &passes, &tracks);
    let numbers = role_numbers(clips);
    if passes.contains(&"roles") {
        let palette = &view_render[0][0].palette;
        sidecar["roles"] = numbers
            .iter()
            .enumerate()
            .map(|(i, name)| {
                let [r, g, b] = voxelsplat_core::palette::lookup(name, palette);
                json!({"number": i + 1, "name": name, "color": format!("#{r:02x}{g:02x}{b:02x}")})
            })
            .collect();
    }
    let pass_frame = |pass: &str, p: &Passes| Frame {
        image: match pass {
            "normal" => p.normal.clone(),
            "depth" => p.depth.clone(),
            "part_id" => p.part_id.clone(),
            "specular" => p.specular.clone(),
            "roles" => renumbered(&p.roles, &p.role_names, &numbers),
            "color" => p.color.clone(),
            _ => p.emission.clone(),
        },
        origin: p.origin,
    };
    let mut images = BTreeMap::new();
    images.insert("color".to_owned(), sheet.image);
    for pass in &passes {
        let frames: Vec<Frame> = if *pass == "shadow" {
            shadows.clone()
        } else {
            extra.iter().map(|p| pass_frame(pass, p)).collect()
        };
        images.insert((*pass).to_owned(), pack(&frames)?.image);
    }
    let mut layer_images: BTreeMap<String, BTreeMap<String, Rgba>> = BTreeMap::new();
    for (k, (name, _)) in groups.layers.iter().enumerate() {
        let mut own = BTreeMap::new();
        for pass in std::iter::once(&"color").chain(&passes) {
            let frames: Vec<Frame> = layered
                .iter()
                .map(|job| {
                    if *pass == "shadow" {
                        job[k].shadow.clone().unwrap_or_else(|| Frame {
                            image: Image::new(
                                job[k].passes.color.width,
                                job[k].passes.color.height,
                            ),
                            origin: job[k].passes.origin,
                        })
                    } else {
                        pass_frame(pass, &job[k].passes)
                    }
                })
                .collect();
            own.insert((*pass).to_owned(), pack(&frames)?.image);
        }
        layer_images.insert(name.clone(), own);
    }
    if !layer_images.is_empty() {
        sidecar["layers"] = layer_images
            .iter()
            .map(|(layer, own)| {
                let files: serde_json::Map<String, Value> = own
                    .keys()
                    .map(|pass| {
                        (
                            pass.clone(),
                            json!(format!("{base}_{layer}{}.png", pass_suffix(pass))),
                        )
                    })
                    .collect();
                (layer.clone(), Value::Object(files))
            })
            .collect::<serde_json::Map<String, Value>>()
            .into();
    }

    let clip = if settings.sheet.together {
        String::new()
    } else {
        model_clip_name(model, &clips[0].run)
    };
    Ok(ClipSheets {
        clip,
        base,
        images,
        layers: layer_images,
        sidecar,
    })
}

/// The parts of a model that are drawn in layers.
struct Groups {
    /// The parts that are in no layer, by index.
    body: Vec<bool>,
    /// Each layer by name (sorted) with its parts, by index.
    layers: Vec<(String, Vec<bool>)>,
}

impl Groups {
    fn of(model: &Model, settings: &ModelSettings) -> Self {
        let named: Vec<Option<String>> = model
            .parts
            .iter()
            .map(|p| part_layer(p, settings))
            .collect();
        let mut names: Vec<&String> = named.iter().flatten().collect();
        names.sort();
        names.dedup();
        Groups {
            body: named.iter().map(Option::is_none).collect(),
            layers: names
                .into_iter()
                .map(|name| {
                    let mask = named.iter().map(|n| n.as_ref() == Some(name)).collect();
                    (name.clone(), mask)
                })
                .collect(),
        }
    }
}

/// One layer of one frame, as big as the cells and at the same origin.
struct LayerFrame {
    passes: Passes,
    shadow: Option<Frame>,
}

/// One frame with its layers, all on the same canvas.
struct LayeredFrame {
    body: Passes,
    shadow: Option<Frame>,
    layers: Vec<LayerFrame>,
}

/// `[left, top, right, bottom]` of an image around the scene origin.
fn extent(image: &Image, origin: [i32; 2]) -> [i32; 4] {
    [
        -origin[0],
        -origin[1],
        image.width as i32 - origin[0],
        image.height as i32 - origin[1],
    ]
}

/// The image on a transparent canvas of `size` with its origin at `before`; what lies
/// outside the canvas is cut off.
fn placed(image: &Image, origin: [i32; 2], before: [i32; 2], size: [u32; 2]) -> Image {
    let mut canvas = Image::new(size[0], size[1]);
    let dx = i64::from(before[0] - origin[0]);
    let dy = i64::from(before[1] - origin[1]);
    for y in 0..i64::from(image.height) {
        let to_y = y + dy;
        if to_y < 0 || to_y >= i64::from(size[1]) {
            continue;
        }
        let from_x = (-dx).max(0);
        let to_x = (i64::from(size[0]) - dx).min(i64::from(image.width));
        if from_x >= to_x {
            continue;
        }
        let from = (y * i64::from(image.width) + from_x) as usize * 4;
        let to = (to_y * i64::from(size[0]) + from_x + dx) as usize * 4;
        let count = (to_x - from_x) as usize * 4;
        canvas.rgba[to..to + count].copy_from_slice(&image.rgba[from..from + count]);
    }
    canvas
}

fn placed_passes(p: &Passes, before: [i32; 2], size: [u32; 2]) -> Passes {
    let put = |image: &Image| placed(image, p.origin, before, size);
    Passes {
        color: put(&p.color),
        normal: put(&p.normal),
        depth: put(&p.depth),
        part_id: put(&p.part_id),
        emission: put(&p.emission),
        specular: put(&p.specular),
        roles: put(&p.roles),
        role_names: p.role_names.clone(),
        origin: before,
    }
}

/// One frame drawn as the body (without the layered parts) and as each layer: the body with
/// that layer's parts, cut down to the pixels the layer adds. The shadows are worked out
/// alike. Every image has the size of the whole model's frame and its shadows, and the same
/// origin.
fn layered_frame(
    scene: &VoxelScene,
    render: &RenderSettings,
    groups: &Groups,
    casts: &[bool],
    shadow_to: Option<[f64; 2]>,
    range: Option<DepthRange>,
) -> Result<LayeredFrame, ModelError> {
    let splats = gather_splats(scene, render).map_err(render_err)?;
    // The body and the parts of one layer.
    let with = |mask: &[bool]| -> Vec<bool> {
        groups
            .body
            .iter()
            .zip(mask)
            .map(|(a, b)| *a || *b)
            .collect()
    };
    let draw = |only: Option<&[bool]>| splats.draw(render, range, only).map_err(render_err);
    let whole = draw(None)?;
    let body = draw(Some(&groups.body))?;
    let drawn = groups
        .layers
        .iter()
        .map(|(_, mask)| draw(Some(&with(mask))))
        .collect::<Result<Vec<_>, _>>()?;
    let mut shadows: Vec<Frame> = Vec::new();
    if let Some(to) = shadow_to {
        let only = |mask: &[bool]| -> Vec<bool> {
            casts.iter().zip(mask).map(|(c, m)| *c && *m).collect()
        };
        shadows.push(render_shadow(scene, render, to, &only(&groups.body)).map_err(render_err)?);
        for (_, mask) in &groups.layers {
            let both = only(&with(mask));
            shadows.push(render_shadow(scene, render, to, &both).map_err(render_err)?);
        }
    }

    // The cells: the whole model's frame, grown to hold every shadow around the origin.
    let mut room = extent(&whole.passes.color, whole.passes.origin);
    let mut grow = |image: &Image, origin: [i32; 2]| {
        if has_ink(image) {
            let [a, b, c, d] = extent(image, origin);
            room = [
                room[0].min(a),
                room[1].min(b),
                room[2].max(c),
                room[3].max(d),
            ];
        }
    };
    grow(&body.passes.color, body.passes.origin);
    for d in &drawn {
        grow(&d.passes.color, d.passes.origin);
    }
    for s in &shadows {
        grow(&s.image, s.origin);
    }
    let before = [-room[0], -room[1]];
    let size = [(room[2] - room[0]) as u32, (room[3] - room[1]) as u32];

    let body_passes = placed_passes(&body.passes, before, size);
    let shadow_on = |s: &Frame| Frame {
        image: placed(&s.image, s.origin, before, size),
        origin: before,
    };
    let body_shadow = shadows.first().map(shadow_on);
    let mut layers = Vec::new();
    for (k, d) in drawn.iter().enumerate() {
        let mut passes = placed_passes(&d.passes, before, size);
        // The pixels the layer's parts drew last, in the layer's own frame, then on the canvas.
        let mut owned = Image::new(d.passes.color.width, d.passes.color.height);
        for (pixel, part) in owned.rgba.chunks_exact_mut(4).zip(&d.last) {
            if groups.layers[k].1.get(*part as usize) == Some(&true) {
                pixel.copy_from_slice(&[255; 4]);
            }
        }
        let owned = placed(&owned, d.passes.origin, before, size);
        let mut keep = vec![false; (size[0] * size[1]) as usize];
        for (i, k) in keep.iter_mut().enumerate() {
            let at = i * 4..i * 4 + 4;
            *k = owned.rgba[at.start + 3] > 0
                || passes.color.rgba[at.clone()] != body_passes.color.rgba[at];
        }
        for image in [
            &mut passes.color,
            &mut passes.normal,
            &mut passes.depth,
            &mut passes.part_id,
            &mut passes.emission,
            &mut passes.specular,
            &mut passes.roles,
        ] {
            for (pixel, keep) in image.rgba.chunks_exact_mut(4).zip(&keep) {
                if !keep {
                    pixel.fill(0);
                }
            }
        }
        // What the layer adds to the shadow of the body.
        let shadow = shadows.get(k + 1).map(|s| {
            let mut own = shadow_on(s);
            if let Some(under) = &body_shadow {
                for (pixel, below) in own
                    .image
                    .rgba
                    .chunks_exact_mut(4)
                    .zip(under.image.rgba.chunks_exact(4))
                {
                    if below[3] > 0 {
                        pixel.fill(0);
                    }
                }
            }
            own
        });
        layers.push(LayerFrame { passes, shadow });
    }
    Ok(LayeredFrame {
        body: body_passes,
        shadow: body_shadow,
        layers,
    })
}

/// The roles of the model's parts, by name; a role's number in the sheets is its place
/// here plus 1, so it is the same in every sheet and frame.
fn role_numbers(clips: &[Voxelized]) -> Vec<String> {
    let mut names: Vec<String> = clips
        .iter()
        .flat_map(|clip| &clip.run.roles.parts)
        .flat_map(|part| std::iter::once(&part.role).chain(&part.table))
        .cloned()
        .collect();
    names.sort();
    names.dedup();
    names
}

/// `roles` with the red of every pixel changed from its place among `names` (plus 1) to
/// its number among `numbers`.
fn renumbered(roles: &Image, names: &[String], numbers: &[String]) -> Image {
    let map: Vec<u8> = names
        .iter()
        .map(|name| {
            let place = numbers.binary_search(name).unwrap_or(0);
            (place + 1).min(255) as u8
        })
        .collect();
    let mut out = roles.clone();
    for pixel in out.rgba.chunks_exact_mut(4) {
        // An empty pixel has no number, so it stays as it is.
        let place = usize::from(pixel[0]).checked_sub(1);
        if let Some(&number) = place.and_then(|i| map.get(i)) {
            pixel[0] = number;
        }
    }
    out
}

fn has_ink(image: &Image) -> bool {
    image.rgba.chunks_exact(4).any(|p| p[3] > 0)
}

/// Puts `frame` on a transparent canvas of `size` with its origin at `before`.
fn on_canvas(frame: &Frame, before: [i32; 2], size: [u32; 2]) -> Frame {
    let image = &frame.image;
    let mut canvas = Image::new(size[0], size[1]);
    let dx = (before[0] - frame.origin[0]) as usize;
    let dy = (before[1] - frame.origin[1]) as usize;
    let row = image.width as usize * 4;
    for y in 0..image.height as usize {
        let from = y * row;
        let to = ((y + dy) * size[0] as usize + dx) * 4;
        canvas.rgba[to..to + row].copy_from_slice(&image.rgba[from..from + row]);
    }
    Frame {
        image: canvas,
        origin: before,
    }
}

/// Makes every image of frame `i` as large as the sprite and the shadow of that frame
/// around their common origin, so that the sheets pack alike and `frame_offsets` hold for
/// all of them.
fn grow_cells(colour: &mut [Frame], extra: &mut [Passes], shadows: &mut [Frame]) {
    for (i, shadow) in shadows.iter_mut().enumerate() {
        let sprite = &colour[i];
        let mut before = sprite.origin;
        let mut after = [
            sprite.image.width as i32 - sprite.origin[0],
            sprite.image.height as i32 - sprite.origin[1],
        ];
        if has_ink(&shadow.image) {
            for k in 0..2 {
                let size = [shadow.image.width, shadow.image.height][k] as i32;
                before[k] = before[k].max(shadow.origin[k]);
                after[k] = after[k].max(size - shadow.origin[k]);
            }
        }
        let size = [0, 1].map(|k| (before[k] + after[k]) as u32);
        if has_ink(&shadow.image) {
            *shadow = on_canvas(shadow, before, size);
        } else {
            *shadow = Frame {
                image: Image::new(size[0], size[1]),
                origin: before,
            };
        }
        colour[i] = on_canvas(&colour[i], before, size);
        if let Some(p) = extra.get_mut(i) {
            for image in [
                &mut p.color,
                &mut p.normal,
                &mut p.depth,
                &mut p.part_id,
                &mut p.emission,
                &mut p.specular,
                &mut p.roles,
            ] {
                let moved = on_canvas(
                    &Frame {
                        image: std::mem::replace(image, Image::new(1, 1)),
                        origin: p.origin,
                    },
                    before,
                    size,
                );
                *image = moved.image;
            }
            p.origin = before;
        }
    }
}

/// Points and boxes of every frame of the sheet, in pixels from the scene origin before
/// `scale`.
struct Tracks {
    points: Vec<(String, Vec<[f64; 3]>)>,
    boxes: Vec<(String, Vec<Option<[i64; 4]>>)>,
}

/// The smallest rectangle around two `[x, y, width, height]` rectangles.
fn union_rect(a: &[i64; 4], b: &[i64; 4]) -> [i64; 4] {
    let left = a[0].min(b[0]);
    let top = a[1].min(b[1]);
    let right = (a[0] + a[2]).max(b[0] + b[2]);
    let bottom = (a[1] + a[3]).max(b[1] + b[3]);
    [left, top, right - left, bottom - top]
}

fn model_clip_name(model: &Model, run: &Run) -> String {
    run.clip
        .map_or_else(|| STILL.to_owned(), |c| model.clips[c].name.clone())
}

/// File name stem: `<model>_<clip>`, or `<model>_still`.
pub fn base_name(model: &str, clip: Option<&str>) -> String {
    format!(
        "{}_{}",
        stable_id(model),
        clip.map_or_else(|| "still".to_owned(), stable_id)
    )
}

/// What a view of a sheet is called in the sidecar (`rows[].name`, see `docs/sheet.md`):
/// the way the model faces for the steps of `iso` and `tilt` cameras and the quarter
/// turns of the others, else `<camera>_<step>_of_<count>`. `directions` is 0 when `view`
/// is a quarter turn.
pub fn view_name(kind: CameraKind, view: u8, directions: u8) -> String {
    const ISO: [&str; 8] = [
        "iso_front_right",
        "iso_right",
        "iso_back_right",
        "iso_back",
        "iso_back_left",
        "iso_left",
        "iso_front_left",
        "iso_front",
    ];
    const TILT: [&str; 8] = [
        "tilt_down",
        "tilt_down_right",
        "tilt_right",
        "tilt_up_right",
        "tilt_up",
        "tilt_up_left",
        "tilt_left",
        "tilt_down_left",
    ];
    const FRONT: [&str; 4] = ["front", "right", "back", "left"];
    const SIDE: [&str; 4] = ["right", "back", "left", "front"];
    const TOP: [&str; 4] = ["top", "top_1", "top_2", "top_3"];
    let (step, of) = if directions == 0 {
        (u32::from(view % 4), 4)
    } else {
        (u32::from(view), u32::from(directions))
    };
    let (kind_name, names): (&str, &[&str]) = match kind {
        CameraKind::Iso => ("iso", &ISO),
        CameraKind::Tilt => ("tilt", &TILT),
        CameraKind::Front => ("front", &FRONT),
        CameraKind::Side => ("side", &SIDE),
        CameraKind::Top => ("top", &TOP),
    };
    // The step as a position among the named ones, when it falls on one.
    let count = names.len() as u32;
    if (step * count) % of == 0 {
        return names[(step * count / of) as usize].to_owned();
    }
    format!("{kind_name}_{step}_of_{of}")
}

fn round_to(value: f64, digits: f64) -> f64 {
    libm::floor(value * digits + 0.5) / digits
}

/// The sidecar of a sheet (`docs/sheet.md`). It keeps the Blender extension's fields
/// (`frame_count`, `frame_size`, `origin`, `fps`, `grid`, `frame_offsets`) as those of the
/// first clip, and adds the rows of a sheet with several views and the place of every
/// frame.
fn sidecar(
    model: &Model,
    settings: &ModelSettings,
    clips: &[Voxelized],
    sheet: &SpriteSheet,
    base: &str,
    passes: &[&str],
    tracks: &Tracks,
) -> Value {
    let run = &clips[0].run;
    let offsets: Vec<Value> = sheet
        .frames
        .iter()
        .zip(&sheet.cells)
        .map(|(f, cell)| json!({"x": f.x - cell[0], "y": f.y - cell[1]}))
        .collect();
    let places: Vec<Value> = sheet
        .cells
        .iter()
        .map(|cell| json!({"x": cell[0], "y": cell[1]}))
        .collect();
    let mut first = 0;
    let clip_list: Vec<Value> = clips
        .iter()
        .map(|clip| {
            let mut entry = json!({
                "name": model_clip_name(model, &clip.run),
                "first": first,
                "frame_count": clip.run.times.len(),
                "fps": round_to(clip.run.fps, 1e6),
                "loop": clip.run.clip.is_some() && clip.run.options.looped,
                "times": clip.run.times.iter().map(|&t| round_to(t, 1e6)).collect::<Vec<_>>(),
            });
            if !clip.run.events.is_empty() {
                entry["events"] = clip
                    .run
                    .events
                    .iter()
                    .map(|e| json!({"name": e.name, "time": round_to(e.time, 1e6), "frame": e.frame}))
                    .collect();
            }
            first += settings.views.len() * clip.run.times.len();
            entry
        })
        .collect();
    let mut files = serde_json::Map::new();
    files.insert("color".to_owned(), json!(format!("{base}.png")));
    for pass in passes {
        files.insert(
            (*pass).to_owned(),
            json!(format!("{base}{}.png", pass_suffix(pass))),
        );
    }
    let rows: Vec<Value> = settings
        .views
        .iter()
        .enumerate()
        .map(|(row, &view)| {
            let camera = view_settings(settings, &run.roles, view).camera;
            let mut entry = json!({
                "row": row,
                "name": view_name(camera.kind, view, settings.directions),
                "camera": serde_json::to_value(camera.kind).unwrap(),
                "rotation_steps": camera.rotation_steps,
            });
            if settings.directions != 0 {
                entry["turn"] = json!({"step": view, "of": settings.directions});
            }
            entry
        })
        .collect();
    let mut sidecar = json!({
        "format": 2,
        "generator": format!("voxelsplat-model {}", env!("CARGO_PKG_VERSION")),
        "model": model.name(),
        "animation": if clips.len() == 1 { run.clip.map(|c| model.clips[c].name.clone()) } else { None },
        "frame_count": run.times.len(),
        "frame_size": [sheet.cell_width, sheet.cell_height],
        "origin": sheet.origin,
        "fps": round_to(run.fps, 1e6),
        "loop": run.clip.is_some() && run.options.looped,
        "times": run.times.iter().map(|&t| round_to(t, 1e6)).collect::<Vec<_>>(),
        "columns": sheet.columns,
        "margin": sheet.margin,
        "spacing": sheet.spacing,
        "clips": clip_list,
        "frames": places,
        "rows": rows,
        "image_size": [sheet.image.width, sheet.image.height],
        "scale": settings.scale,
        "size_tiles": run.fit.size.map(|v| round_to(v, 1e3)),
        "grid": {
            "origin": [0, 0, 0],
            "voxel_size": 1.0 / f64::from(settings.voxels_per_tile),
            "seed": settings.seed,
            "topology_mode": serde_json::to_value(settings.topology).unwrap(),
        },
        "frame_offsets": offsets,
        "files": Value::Object(files),
    });
    let scale = f64::from(settings.scale);
    let origin = sheet.origin.map(f64::from);
    if !tracks.points.is_empty() {
        let points: serde_json::Map<String, Value> = tracks
            .points
            .iter()
            .map(|(name, track)| {
                let list: Vec<Value> = track
                    .iter()
                    .map(|p| {
                        json!([
                            round_to(origin[0] + p[0] * scale, 100.0),
                            round_to(origin[1] + p[1] * scale, 100.0),
                            round_to(p[2] * scale, 100.0),
                        ])
                    })
                    .collect();
                (name.clone(), Value::Array(list))
            })
            .collect();
        sidecar["points"] = Value::Object(points);
    }
    if !tracks.boxes.is_empty() {
        let width = i64::from(settings.scale);
        let boxes: serde_json::Map<String, Value> = tracks
            .boxes
            .iter()
            .map(|(name, track)| {
                let list: Vec<Value> = track
                    .iter()
                    .map(|b| match b {
                        Some(b) => json!([
                            i64::from(sheet.origin[0]) + b[0] * width,
                            i64::from(sheet.origin[1]) + b[1] * width,
                            b[2] * width,
                            b[3] * width,
                        ]),
                        None => Value::Null,
                    })
                    .collect();
                (name.clone(), Value::Array(list))
            })
            .collect();
        sidecar["boxes"] = Value::Object(boxes);
    }
    if passes.contains(&"normal") {
        sidecar["normal_space"] = serde_json::to_value(settings.render.normal_space).unwrap();
    }
    sidecar
}
