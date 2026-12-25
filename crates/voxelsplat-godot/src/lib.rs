//! Godot extension: load a glTF model from bytes and render its clips to `Image`s.
//!
//! The engine-facing classes are thin. Parsing and rendering live in `voxelsplat-model`; the
//! worker thread in `job.rs` only ever holds Rust data. Images are built on the thread that
//! calls `take_result` (or `render`).

mod bake;
mod convert;
mod job;

use std::sync::{Arc, Mutex};

use godot::classes::image::Format;
use godot::classes::{FileAccess, Image};
use godot::prelude::*;
use serde_json::Value;
use voxelsplat_model::{ClipSheets, Model};

use convert::{Json, animations_of, image_dims, lookup, relight_sheets, to_json};
use job::{Worker, parse_settings, render_blocking};

struct VoxelSplatExtension;

#[gdextension]
unsafe impl ExtensionLibrary for VoxelSplatExtension {}

static LOAD_ERROR: Mutex<String> = Mutex::new(String::new());

fn set_load_error(message: &str) {
    *LOAD_ERROR.lock().unwrap_or_else(|e| e.into_inner()) = message.to_owned();
}

fn json_to_variant(value: &Json) -> Variant {
    match value {
        Value::Null => Variant::nil(),
        Value::Bool(b) => b.to_variant(),
        Value::Number(n) => match n.as_i64() {
            Some(i) => i.to_variant(),
            None => n.as_f64().unwrap_or(0.0).to_variant(),
        },
        Value::String(s) => GString::from(s.as_str()).to_variant(),
        Value::Array(items) => {
            let mut array = VarArray::new();
            for item in items {
                array.push(&json_to_variant(item));
            }
            array.to_variant()
        }
        Value::Object(map) => {
            let mut dict = VarDictionary::new();
            for (k, v) in map {
                dict.set(&GString::from(k.as_str()).to_variant(), &json_to_variant(v));
            }
            dict.to_variant()
        }
    }
}

fn image_of(sheet: &voxelsplat_model::Rgba) -> Result<Gd<Image>, String> {
    let (w, h) = image_dims(sheet)?;
    Image::create_from_data(
        w,
        h,
        false,
        Format::RGBA8,
        &PackedByteArray::from(sheet.rgba.as_slice()),
    )
    .ok_or_else(|| "the engine refused the sheet".to_owned())
}

/// Copies an engine image into the renderer's RGBA8 buffer, converting its format first.
fn rgba_of(image: &Gd<Image>) -> Result<voxelsplat_model::Rgba, String> {
    let mut copy = image.duplicate_resource();
    if copy.is_compressed() {
        return Err("compressed images cannot be relit".to_owned());
    }
    copy.convert(Format::RGBA8);
    let (width, height) = (copy.get_width(), copy.get_height());
    if width <= 0 || height <= 0 {
        return Err("an image is empty".to_owned());
    }
    Ok(voxelsplat_model::Rgba {
        width: width as u32,
        height: height as u32,
        rgba: copy.get_data().to_vec(),
    })
}

fn relight_images(
    color: &Gd<Image>,
    normal: &Gd<Image>,
    specular: &Gd<Image>,
    setup_json: &str,
) -> Result<Gd<Image>, String> {
    let out = relight_sheets(
        &rgba_of(color)?,
        &rgba_of(normal)?,
        &rgba_of(specular)?,
        setup_json,
    )?;
    image_of(&out)
}

/// A dictionary from pass to `Image`.
fn images_of(
    set: &std::collections::BTreeMap<String, voxelsplat_model::Rgba>,
) -> Result<VarDictionary, String> {
    let mut images = VarDictionary::new();
    for (pass, sheet) in set {
        images.set(
            &GString::from(pass.as_str()).to_variant(),
            &image_of(sheet)?.to_variant(),
        );
    }
    Ok(images)
}

fn results_to_array(sheets: &[ClipSheets]) -> Result<Array<VarDictionary>, String> {
    let mut out = Array::new();
    for clip in sheets {
        let images = images_of(&clip.images)?;
        let mut layers = VarDictionary::new();
        for (layer, set) in &clip.layers {
            layers.set(
                &GString::from(layer.as_str()).to_variant(),
                &images_of(set)?.to_variant(),
            );
        }
        let mut entry = VarDictionary::new();
        entry.set(
            &"clip".to_variant(),
            &GString::from(clip.clip.as_str()).to_variant(),
        );
        entry.set(
            &"base".to_variant(),
            &GString::from(clip.base.as_str()).to_variant(),
        );
        entry.set(&"images".to_variant(), &images.to_variant());
        entry.set(&"layers".to_variant(), &layers.to_variant());
        entry.set(&"sidecar".to_variant(), &json_to_variant(&clip.sidecar));
        let mut animations = VarArray::new();
        for a in animations_of(&clip.sidecar, &clip.base)? {
            let mut one = VarDictionary::new();
            one.set(
                &"name".to_variant(),
                &GString::from(a.name.as_str()).to_variant(),
            );
            one.set(
                &"frames".to_variant(),
                &PackedInt32Array::from(a.frames.as_slice()).to_variant(),
            );
            one.set(&"fps".to_variant(), &a.fps.to_variant());
            one.set(&"loop".to_variant(), &a.looped.to_variant());
            let mut points = VarDictionary::new();
            for (name, list) in &a.points {
                let list: Vec<Vector3> = list
                    .iter()
                    .map(|p| Vector3::new(p[0] as f32, p[1] as f32, p[2] as f32))
                    .collect();
                points.set(
                    &GString::from(name.as_str()).to_variant(),
                    &PackedVector3Array::from(list.as_slice()).to_variant(),
                );
            }
            one.set(&"points".to_variant(), &points.to_variant());
            let mut events = VarDictionary::new();
            for (name, frame) in &a.events {
                events.set(
                    &GString::from(name.as_str()).to_variant(),
                    &frame.to_variant(),
                );
            }
            one.set(&"events".to_variant(), &events.to_variant());
            let mut boxes = VarDictionary::new();
            for (name, list) in &a.boxes {
                let mut rects = VarArray::new();
                for b in list {
                    let [x, y, w, h] = b.unwrap_or([0, 0, 0, 0]);
                    let rect = Rect2::new(
                        Vector2::new(x as f32, y as f32),
                        Vector2::new(w as f32, h as f32),
                    );
                    rects.push(&rect.to_variant());
                }
                boxes.set(
                    &GString::from(name.as_str()).to_variant(),
                    &rects.to_variant(),
                );
            }
            one.set(&"boxes".to_variant(), &boxes.to_variant());
            animations.push(&one.to_variant());
        }
        entry.set(&"animations".to_variant(), &animations.to_variant());
        out.push(&entry);
    }
    Ok(out)
}

/// A glTF model that is ready to render.
#[derive(GodotClass)]
#[class(base=RefCounted, no_init)]
pub struct VoxelSplatModel {
    model: Arc<Model>,
    error: String,
    base: Base<RefCounted>,
}

fn wrap(model: Model) -> Gd<VoxelSplatModel> {
    Gd::from_init_fn(|base| VoxelSplatModel {
        model: Arc::new(model),
        error: String::new(),
        base,
    })
}

#[godot_api]
impl VoxelSplatModel {
    /// Loads a binary glTF. Returns null on failure; see `last_load_error()`.
    #[func]
    fn load_glb(bytes: PackedByteArray) -> Option<Gd<VoxelSplatModel>> {
        match Model::from_glb(bytes.as_slice()) {
            Ok(model) => {
                set_load_error("");
                Some(wrap(model))
            }
            Err(e) => {
                set_load_error(&e.to_string());
                None
            }
        }
    }

    /// Loads glTF JSON; `files` maps each external uri to a PackedByteArray.
    #[func]
    fn load_gltf(json: PackedByteArray, files: VarDictionary) -> Option<Gd<VoxelSplatModel>> {
        let mut named: Vec<(String, Vec<u8>)> = Vec::new();
        for (key, value) in files.iter_shared() {
            match (key.try_to::<GString>(), value.try_to::<PackedByteArray>()) {
                (Ok(k), Ok(v)) => named.push((k.to_string(), v.to_vec())),
                _ => {
                    set_load_error("files must map uri strings to PackedByteArray");
                    return None;
                }
            }
        }
        let resolve = |uri: &str| lookup(&named, uri).cloned();
        match Model::from_gltf(json.as_slice(), &resolve) {
            Ok(model) => {
                set_load_error("");
                Some(wrap(model))
            }
            Err(e) => {
                set_load_error(&e.to_string());
                None
            }
        }
    }

    /// The reason the last `load_glb` or `load_gltf` returned null.
    #[func]
    fn last_load_error() -> GString {
        GString::from(
            LOAD_ERROR
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_str(),
        )
    }

    /// Adds lights to a rendered colour sheet using its normal pass (rendered with
    /// `normal_space` "screen") and specular pass; see docs/godot.md. Returns null on error;
    /// the reason is in `last_load_error()`.
    #[func]
    fn relight(
        color: Gd<Image>,
        normal: Gd<Image>,
        specular: Gd<Image>,
        setup_json: GString,
    ) -> Option<Gd<Image>> {
        match relight_images(&color, &normal, &specular, &setup_json.to_string()) {
            Ok(image) => {
                set_load_error("");
                Some(image)
            }
            Err(e) => {
                set_load_error(&e);
                None
            }
        }
    }

    /// Clips, parts, materials, palette and bounds of the model.
    #[func]
    fn info(&self) -> VarDictionary {
        match json_to_variant(&to_json(&self.model.info())).try_to::<VarDictionary>() {
            Ok(d) => d,
            Err(_) => VarDictionary::new(),
        }
    }

    /// Renders every requested clip on the calling thread. Returns [] on error.
    #[func]
    fn render(&mut self, settings_json: GString, threads: i64) -> Array<VarDictionary> {
        let outcome = parse_settings(&settings_json.to_string()).and_then(|settings| {
            let sheets = render_blocking(&self.model, &settings, threads.max(0) as usize)?;
            results_to_array(&sheets)
        });
        match outcome {
            Ok(array) => {
                self.error.clear();
                array
            }
            Err(e) => {
                self.error = e;
                Array::new()
            }
        }
    }

    /// Starts rendering on a worker thread. Returns null when the settings are bad (see
    /// `last_error()`).
    #[func]
    fn start_render(&mut self, settings_json: GString, threads: i64) -> Option<Gd<VoxelSplatJob>> {
        match parse_settings(&settings_json.to_string()) {
            Ok(settings) => {
                self.error.clear();
                let worker = Worker::start(self.model.clone(), &settings, threads.max(0) as usize);
                Some(Gd::from_init_fn(|base| VoxelSplatJob {
                    worker,
                    error: String::new(),
                    base,
                }))
            }
            Err(e) => {
                self.error = e;
                None
            }
        }
    }

    #[func]
    fn last_error(&self) -> GString {
        GString::from(self.error.as_str())
    }

    /// Notes about parts of the file that were skipped.
    #[func]
    fn warnings(&self) -> PackedStringArray {
        self.model
            .warnings()
            .iter()
            .map(|w| GString::from(w.as_str()))
            .collect()
    }

    /// Crate version and scene format version.
    #[func]
    fn version() -> GString {
        GString::from(
            format!(
                "{} (scene format {})",
                env!("CARGO_PKG_VERSION"),
                voxelsplat_contract::FORMAT_VERSION
            )
            .as_str(),
        )
    }
}

fn option_text(options: &VarDictionary, key: &str) -> String {
    options
        .get(key)
        .and_then(|v| v.try_to::<GString>().ok())
        .map(|s| s.to_string())
        .unwrap_or_default()
}

fn strings(list: &[String]) -> PackedStringArray {
    list.iter().map(|s| GString::from(s.as_str())).collect()
}

/// Turns a model and import options into sheets, for the editor's importer. It makes no
/// files; it reads them through the engine.
#[derive(GodotClass)]
#[class(base=RefCounted, init)]
pub struct VoxelSplatBaker {
    base: Base<RefCounted>,
}

#[godot_api]
impl VoxelSplatBaker {
    /// Bakes `source` with the options `profile`, `variant`, `settings` and `lighting`.
    /// Returns `sheets` (as `VoxelSplatModel.render` does), `files` (what was read or looked
    /// for besides `source`, also on failure), `warnings` and `error` ("" if fine).
    #[func]
    fn bake(&self, source: GString, options: VarDictionary) -> VarDictionary {
        let wanted = bake::Options {
            profile: option_text(&options, "profile"),
            variant: option_text(&options, "variant"),
            settings: option_text(&options, "settings"),
            lighting: options
                .get("lighting")
                .and_then(|v| v.try_to::<bool>().ok())
                .unwrap_or(false),
        };
        let read = |path: &str| {
            let path = GString::from(path);
            FileAccess::file_exists(&path).then(|| FileAccess::get_file_as_bytes(&path).to_vec())
        };
        let attempt = bake::prepare(&source.to_string(), &wanted, &read);
        let mut warnings: Vec<String> = Vec::new();
        let outcome = attempt.result.and_then(|baked| {
            warnings = baked.warnings.clone();
            let sheets = render_blocking(&baked.model, &baked.settings, 0)?;
            results_to_array(&sheets)
        });
        let mut out = VarDictionary::new();
        let (sheets, error) = match outcome {
            Ok(sheets) => (sheets, String::new()),
            Err(e) => (Array::new(), e),
        };
        out.set(&"sheets".to_variant(), &sheets.to_variant());
        out.set(&"files".to_variant(), &strings(&attempt.files).to_variant());
        out.set(&"warnings".to_variant(), &strings(&warnings).to_variant());
        out.set(
            &"error".to_variant(),
            &GString::from(error.as_str()).to_variant(),
        );
        out
    }

    /// Crate version and scene format version, as `VoxelSplatModel.version`.
    #[func]
    fn version() -> GString {
        VoxelSplatModel::version()
    }
}

/// A render running on a worker thread.
#[derive(GodotClass)]
#[class(base=RefCounted, no_init)]
pub struct VoxelSplatJob {
    worker: Worker,
    error: String,
    base: Base<RefCounted>,
}

#[godot_api]
impl VoxelSplatJob {
    #[func]
    fn is_done(&self) -> bool {
        self.worker.is_done()
    }

    /// Fraction of the clips that are rendered, 0 to 1.
    #[func]
    fn progress(&self) -> f64 {
        self.worker.progress()
    }

    /// The sheets, built on the calling thread. Call once `is_done()`; [] on error or when
    /// already taken.
    #[func]
    fn take_result(&mut self) -> Array<VarDictionary> {
        match self.worker.take() {
            Some(Ok(sheets)) => match results_to_array(&sheets) {
                Ok(array) => array,
                Err(e) => {
                    self.error = e;
                    Array::new()
                }
            },
            Some(Err(e)) => {
                self.error = e;
                Array::new()
            }
            None => Array::new(),
        }
    }

    /// The error of a failed or cancelled render; empty otherwise.
    #[func]
    fn error(&self) -> GString {
        GString::from(self.error.as_str())
    }

    #[func]
    fn cancel(&self) {
        self.worker.cancel();
    }
}
