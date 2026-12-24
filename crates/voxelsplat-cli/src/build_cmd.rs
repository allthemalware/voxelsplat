//! `build`: every model of a game profile, in every variant, to sprite sheets.

use std::{
    fs,
    path::{Path, PathBuf},
};

use voxelsplat_model::{Profile, render_model};

use crate::{
    export_cmd,
    model_cmd::{load_model, write},
};

pub const USAGE: &str =
    "  voxelsplat-cli build    <game.json> -o <dir> [--variant <name>]... [--model <name>]...
                          [--threads N]
                          (renders every model of a game profile in every variant, each
                           variant into its own folder of <dir>; see docs/profile.md)";

/// True for the commands this module runs.
pub fn handles(command: &str) -> bool {
    command == "build"
}

#[derive(Default)]
struct Options {
    profile: Option<String>,
    output: Option<String>,
    variants: Vec<String>,
    models: Vec<String>,
    threads: usize,
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut o = Options::default();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "-o" | "--output" => o.output = Some(it.next().ok_or("-o needs a folder")?.clone()),
            "--variant" => o
                .variants
                .push(it.next().ok_or("--variant needs a name")?.clone()),
            "--model" => o
                .models
                .push(it.next().ok_or("--model needs a name")?.clone()),
            "--threads" => {
                o.threads = it
                    .next()
                    .and_then(|v| v.parse().ok())
                    .ok_or("--threads needs a numeric value")?;
            }
            flag if flag.starts_with('-') => {
                return Err(format!("unknown argument {flag:?}\n{USAGE}"));
            }
            _ if o.profile.is_none() => o.profile = Some(arg.clone()),
            _ => return Err(format!("unexpected argument {arg:?}\n{USAGE}")),
        }
    }
    Ok(o)
}

pub fn run(args: &[String]) -> Result<(), String> {
    let opts = parse(args)?;
    let profile_path = opts
        .profile
        .as_deref()
        .ok_or_else(|| format!("build needs a profile file\n{USAGE}"))?;
    let out = opts.output.as_deref().ok_or("build needs -o <dir>")?;
    let text = fs::read_to_string(profile_path)
        .map_err(|e| format!("could not read {profile_path}: {e}"))?;
    let profile = Profile::from_json(&text).map_err(|e| format!("{profile_path}: {e}"))?;
    let base = Path::new(profile_path)
        .parent()
        .unwrap_or_else(|| Path::new(""));

    let exports =
        export_cmd::formats(profile.exports()).map_err(|e| format!("{profile_path}: {e}"))?;

    let mut models = profile.models();
    if models.is_empty() {
        return Err(format!("{profile_path}: the profile lists no models"));
    }
    for wanted in &opts.models {
        if !models.iter().any(|m| &m.name == wanted) {
            let names: Vec<&str> = models.iter().map(|m| m.name.as_str()).collect();
            return Err(format!(
                "the profile has no model {wanted:?} (it has {})",
                names.join(", ")
            ));
        }
    }
    if !opts.models.is_empty() {
        models.retain(|m| opts.models.contains(&m.name));
    }

    // `None` is a profile without variants: the sheets go straight into the folder.
    let known = profile.variants();
    for wanted in &opts.variants {
        if !known.contains(&wanted.as_str()) {
            return Err(format!(
                "the profile has no variant {wanted:?} (it has {})",
                if known.is_empty() {
                    "none".to_owned()
                } else {
                    known.join(", ")
                }
            ));
        }
    }
    let variants: Vec<Option<&str>> = if known.is_empty() {
        vec![None]
    } else {
        known
            .iter()
            .copied()
            .filter(|v| opts.variants.is_empty() || opts.variants.iter().any(|w| w == v))
            .map(Some)
            .collect()
    };

    let read = |path: &str| fs::read(base.join(path)).ok();
    let mut files: Vec<(PathBuf, Vec<u8>)> = Vec::new();
    for entry in &models {
        let path = base.join(&entry.file);
        let model = load_model(&path.to_string_lossy())?.with_name(&entry.name);
        for warning in model.warnings() {
            eprintln!("warning: {}: {warning}", entry.name);
        }
        for &variant in &variants {
            let settings = profile
                .settings(&entry.name, variant, &read)
                .map_err(|e| format!("{profile_path}: {e}"))?;
            let folder = variant.map_or_else(|| PathBuf::from(out), |v| Path::new(out).join(v));
            let sheets = render_model(&model, &settings, opts.threads)
                .map_err(|e| format!("{} ({}): {e}", entry.name, entry.file))?;
            for sheet in &sheets {
                let written = sheet.files().map_err(|e| e.to_string())?;
                // The sheet's own images, for the exports that cut new ones from it.
                let image = |name: &str| {
                    written
                        .iter()
                        .find(|(n, _)| n == name)
                        .map(|(_, bytes)| bytes.clone())
                        .ok_or_else(|| format!("{name} was not rendered"))
                };
                for (name, bytes) in &written {
                    if let Some(stem) = name.strip_suffix(".json").filter(|_| !exports.is_empty()) {
                        let json = String::from_utf8_lossy(bytes);
                        for (extra, content) in export_cmd::files_for(&json, stem, &exports, &image)
                            .map_err(|e| format!("{name}: {e}"))?
                        {
                            files.push((folder.join(extra), content));
                        }
                    }
                    files.push((folder.join(name), bytes.clone()));
                }
            }
        }
    }

    for (path, bytes) in &files {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)
                .map_err(|e| format!("could not create {}: {e}", dir.display()))?;
        }
        write(path, bytes)?;
        println!("wrote {}", path.display());
    }
    Ok(())
}
