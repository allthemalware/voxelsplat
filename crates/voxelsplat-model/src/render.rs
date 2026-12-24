//! Rendering a model's clips to sprite sheets and sidecars.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{Value, json};
use voxelsplat_contract::Scene;
use voxelsplat_core::{
    batch::{SpriteSheet, pack_sheet},
    png_io,
    render::{
        DepthRange, Frame, Image, Passes, depth_range, render_frame, render_passes_with_depth,
    },
    scene::{VoxelScene, build_voxel_scene_using},
    voxelize::{DEFAULT_MAX_CELLS, Voxelization, voxelize},
};

use crate::error::ModelError;
use crate::frames::{MeshSource, Run, STILL, sample_run, view_settings};
use crate::model::{Model, stable_id};
use crate::settings::{ModelSettings, pass_suffix};

/// The pixels of a sheet (the core's image type: straight-alpha RGBA, row-major).
pub type Rgba = Image;

/// The sheets of one clip: `images` holds `"color"` and each requested pass by name
/// (`normal`, `depth`, `part_id`, `emission`, `specular`); `sidecar` describes the layout.
#[derive(Debug, Clone)]
pub struct ClipSheets {
    pub clip: String,
    /// File name stem, as the web page names them: `<model>_<clip>`.
    pub base: String,
    pub images: BTreeMap<String, Rgba>,
    pub sidecar: Value,
}

impl ClipSheets {
    /// The PNG file name and bytes of every image, then the sidecar's.
    pub fn files(&self) -> Result<Vec<(String, Vec<u8>)>, ModelError> {
        let mut out = Vec::new();
        for (pass, image) in &self.images {
            let name = format!("{}{}.png", self.base, pass_suffix(pass));
            out.push((name, encode_png(image)?));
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

/// Renders every requested clip (see [`ModelSettings::clips`]) to sheets. The same model
/// and settings give the same bytes whatever `threads` is (0 = available parallelism).
pub fn render_model(
    model: &Model,
    settings: &ModelSettings,
    threads: usize,
) -> Result<Vec<ClipSheets>, ModelError> {
    settings.validate()?;
    clip_names(model, settings)
        .iter()
        .map(|name| render_clip(model, settings, name, threads))
        .collect()
}

fn render_clip(
    model: &Model,
    settings: &ModelSettings,
    clip_name: &str,
    threads: usize,
) -> Result<ClipSheets, ModelError> {
    let run = sample_run(model, settings, clip_name)?;
    let frame_count = run.times.len();
    let views = &settings.views;
    let view_render: Vec<_> = views
        .iter()
        .map(|&v| view_settings(settings, &run.roles, v))
        .collect();
    let passes = settings.passes_wanted();

    // Rigid meshes voxelize once each; deformed ones every frame.
    let grid = crate::frames::grid_of(settings);
    let baked: Vec<Voxelization> = parallel_map(run.baked.len(), threads, |i| {
        let mesh = run.mesh_of(run.baked[i].part, &MeshSource::Baked(i), model);
        voxelize(&mesh, &grid, settings.topology, DEFAULT_MAX_CELLS).map_err(render_err)
    })?;
    let voxel_scenes: Vec<VoxelScene> = parallel_map(frame_count, threads, |f| {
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

    // Every view of every frame, view-major: one row of the sheet per view.
    let jobs = views.len() * frame_count;
    let (colour, extra): (Vec<Frame>, Vec<Passes>) = if passes.is_empty() {
        let frames = parallel_map(jobs, threads, |j| {
            render_frame(
                &voxel_scenes[j % frame_count],
                &view_render[j / frame_count],
            )
            .map_err(render_err)
        })?;
        (frames, Vec::new())
    } else {
        let ranges = parallel_map(jobs, threads, |j| {
            depth_range(
                &voxel_scenes[j % frame_count],
                &view_render[j / frame_count],
            )
            .map_err(render_err)
        })?;
        let range = ranges.into_iter().flatten().reduce(DepthRange::union);
        let all = parallel_map(jobs, threads, |j| {
            render_passes_with_depth(
                &voxel_scenes[j % frame_count],
                &view_render[j / frame_count],
                range,
            )
            .map_err(render_err)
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

    let columns = frame_count as u32;
    let scale = settings.scale;
    let sheet = pack_sheet(&colour, columns).map_err(render_err)?;
    let mut images = BTreeMap::new();
    images.insert(
        "color".to_owned(),
        sheet.image.scaled(scale).map_err(render_err)?,
    );
    for pass in &passes {
        let frames: Vec<Frame> = extra
            .iter()
            .map(|p| Frame {
                image: match *pass {
                    "normal" => p.normal.clone(),
                    "depth" => p.depth.clone(),
                    "part_id" => p.part_id.clone(),
                    "specular" => p.specular.clone(),
                    _ => p.emission.clone(),
                },
                origin: p.origin,
            })
            .collect();
        let packed = pack_sheet(&frames, columns).map_err(render_err)?;
        images.insert(
            (*pass).to_owned(),
            packed.image.scaled(scale).map_err(render_err)?,
        );
    }

    let base = base_name(model.name(), run.clip.map(|c| model.clips[c].name.as_str()));
    let sidecar = sidecar(model, settings, &run, &sheet, &base, &passes);
    Ok(ClipSheets {
        clip: model_clip_name(model, &run),
        base,
        images,
        sidecar,
    })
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

fn round_to(value: f64, digits: f64) -> f64 {
    libm::floor(value * digits + 0.5) / digits
}

/// The sidecar of a sheet. It keeps the Blender extension's fields (`frame_count`,
/// `frame_size`, `origin`, `fps`, `grid`, `frame_offsets`) and adds the rows of a sheet
/// with several views.
fn sidecar(
    model: &Model,
    settings: &ModelSettings,
    run: &Run,
    sheet: &SpriteSheet,
    base: &str,
    passes: &[&str],
) -> Value {
    let s = settings.scale;
    let sf = i64::from(s);
    let offsets: Vec<Value> = sheet
        .frames
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let column = i as u32 % sheet.columns;
            json!({
                "x": i64::from(f.x - column * sheet.cell_width) * sf,
                "y": i64::from(f.y - (i as u32 / sheet.columns) * sheet.cell_height) * sf,
            })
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
                "camera": serde_json::to_value(camera.kind).unwrap(),
                "rotation_steps": camera.rotation_steps,
            });
            if settings.directions != 0 {
                entry["turn"] = json!({"step": view, "of": settings.directions});
            }
            entry
        })
        .collect();
    json!({
        "generator": format!("voxelsplat-model {}", env!("CARGO_PKG_VERSION")),
        "model": model.name(),
        "animation": run.clip.map(|c| model.clips[c].name.clone()),
        "frame_count": run.times.len(),
        "frame_size": [i64::from(sheet.cell_width) * sf, i64::from(sheet.cell_height) * sf],
        "origin": [i64::from(sheet.origin[0]) * sf, i64::from(sheet.origin[1]) * sf],
        "fps": round_to(run.fps, 1e6),
        "loop": run.clip.is_some() && run.options.looped,
        "times": run.times.iter().map(|&t| round_to(t, 1e6)).collect::<Vec<_>>(),
        "columns": sheet.columns,
        "rows": rows,
        "image_size": [i64::from(sheet.image.width) * sf, i64::from(sheet.image.height) * sf],
        "scale": s,
        "size_tiles": run.fit.size.map(|v| round_to(v, 1e3)),
        "grid": {
            "origin": [0, 0, 0],
            "voxel_size": 1.0 / f64::from(settings.voxels_per_tile),
            "seed": settings.seed,
            "topology_mode": serde_json::to_value(settings.topology).unwrap(),
        },
        "frame_offsets": offsets,
        "files": Value::Object(files),
    })
}
