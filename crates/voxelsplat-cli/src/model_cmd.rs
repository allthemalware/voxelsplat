//! `model-info` and `model`: glTF models in, sprite sheets out.

use std::{fs, path::Path};

use voxelsplat_model::{Model, ModelSettings, frame_scenes, render_model, stable_id};

const USAGE: &str = "  voxelsplat-cli model-info <model.glb|.gltf>
                          (clips, parts, materials and their roles, the default
                           colour palette and the fitted size, as JSON)
  voxelsplat-cli model    <model.glb|.gltf> --settings <s.json> -o <dir> [--threads N]
                          [--scenes <dir>]
                          (poses every requested clip, renders each to sheets and a
                           sidecar in <dir>: <base>.png, <base>_<pass>.png, <base>.json;
                           the settings' \"sheet\" changes the layout, see docs/sheet.md;
                           --scenes also writes every frame's scene file, one folder
                           per clip and view)";

/// True for the commands this module runs.
pub fn handles(command: &str) -> bool {
    matches!(command, "model-info" | "model")
}

pub(crate) fn load_model(path: &str) -> Result<Model, String> {
    let bytes = fs::read(path).map_err(|e| format!("could not read {path}: {e}"))?;
    let stem = Path::new(path)
        .file_stem()
        .map_or_else(|| "model".to_owned(), |s| s.to_string_lossy().into_owned());
    let is_glb = Path::new(path)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("glb"));
    let model = if is_glb {
        Model::from_glb(&bytes)
    } else {
        let dir = Path::new(path).parent().unwrap_or_else(|| Path::new("."));
        Model::from_gltf(&bytes, &|uri| fs::read(dir.join(uri)).ok())
    }
    .map_err(|e| format!("{path}: {e}"))?;
    Ok(model.with_name(&stem))
}

#[derive(Default)]
struct Options {
    model: Option<String>,
    settings: Option<String>,
    output: Option<String>,
    scenes: Option<String>,
    threads: usize,
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut o = Options::default();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--settings" => o.settings = Some(it.next().ok_or("--settings needs a file")?.clone()),
            "-o" | "--output" => o.output = Some(it.next().ok_or("-o needs a folder")?.clone()),
            "--scenes" => o.scenes = Some(it.next().ok_or("--scenes needs a folder")?.clone()),
            "--threads" => {
                o.threads = it
                    .next()
                    .and_then(|v| v.parse().ok())
                    .ok_or("--threads needs a numeric value")?;
            }
            flag if flag.starts_with('-') => {
                return Err(format!("unknown argument {flag:?}\n{}", USAGE));
            }
            _ if o.model.is_none() => o.model = Some(arg.clone()),
            _ => return Err(format!("unexpected argument {arg:?}\n{}", USAGE)),
        }
    }
    Ok(o)
}

pub(crate) fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    fs::write(path, bytes).map_err(|e| format!("could not write {}: {e}", path.display()))
}

pub fn run(command: &str, args: &[String]) -> Result<(), String> {
    let opts = parse(args)?;
    let path = opts
        .model
        .as_deref()
        .ok_or_else(|| format!("{command} needs a model file\n{USAGE}"))?;
    let model = load_model(path)?;
    for warning in model.warnings() {
        eprintln!("warning: {warning}");
    }
    if command == "model-info" {
        let info = serde_json::to_string_pretty(&model.info()).map_err(|e| e.to_string())?;
        println!("{info}");
        return Ok(());
    }

    let settings_path = opts
        .settings
        .as_deref()
        .ok_or("model needs --settings <s.json>")?;
    let out = opts.output.as_deref().ok_or("model needs -o <dir>")?;
    let text = fs::read_to_string(settings_path)
        .map_err(|e| format!("could not read {settings_path}: {e}"))?;
    let settings = ModelSettings::from_json(&text).map_err(|e| format!("{settings_path}: {e}"))?;
    let sheets = render_model(&model, &settings, opts.threads).map_err(|e| e.to_string())?;
    let out_dir = Path::new(out);
    fs::create_dir_all(out_dir).map_err(|e| format!("could not create {out}: {e}"))?;
    for sheet in &sheets {
        for (name, bytes) in sheet.files().map_err(|e| e.to_string())? {
            write(&out_dir.join(&name), &bytes)?;
            println!("wrote {}", out_dir.join(&name).display());
        }
        if let Some(scenes) = &opts.scenes {
            // A sheet of every clip has no clip of its own: each gets a folder in it.
            let together = settings.sheet.together;
            let clips: Vec<&str> = if together {
                sheet.sidecar["clips"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|c| c["name"].as_str())
                    .collect()
            } else {
                vec![sheet.clip.as_str()]
            };
            for clip in clips {
                let mut base = Path::new(scenes).join(&sheet.base);
                if together {
                    base = base.join(stable_id(clip));
                }
                for (row, &view) in settings.views.iter().enumerate() {
                    let folder = base.join(format!("view{row}"));
                    fs::create_dir_all(&folder)
                        .map_err(|e| format!("could not create {}: {e}", folder.display()))?;
                    let list =
                        frame_scenes(&model, &settings, clip, view).map_err(|e| e.to_string())?;
                    for (frame, scene) in list.iter().enumerate() {
                        let text = serde_json::to_string(scene).map_err(|e| e.to_string())?;
                        write(
                            &folder.join(format!("frame{frame:03}.json")),
                            text.as_bytes(),
                        )?;
                    }
                }
            }
        }
    }
    Ok(())
}
