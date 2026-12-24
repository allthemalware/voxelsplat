//! Import options to a model and its settings, with no engine types involved.
//!
//! The editor's importer gives `prepare` the options of one model; it reads the model, the
//! profile, the palette and the files of a `.gltf` through `read`, and notes every file it
//! reads or looks for, so the editor knows when to bake again.

use std::cell::RefCell;
use std::collections::BTreeMap;

use serde_json::Value;
use voxelsplat_contract::NormalSpace;
use voxelsplat_model::{Model, ModelSettings, Profile};

use crate::job::whole_floats_to_integers;

/// The import options that decide what is baked.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// Path of a game profile, or empty.
    pub profile: String,
    /// Name of one of the profile's variants, or empty.
    pub variant: String,
    /// Model settings as JSON text; they win over the profile.
    pub settings: String,
    /// Adds the passes a 2D light needs.
    pub lighting: bool,
}

/// A model and the settings to render it with.
pub struct Baked {
    pub model: Model,
    pub settings: ModelSettings,
    pub warnings: Vec<String>,
}

/// What `prepare` found out. `files` lists everything read or looked for besides the model,
/// also when it failed.
pub struct Attempt {
    pub files: Vec<String>,
    pub result: Result<Baked, String>,
}

/// The largest sheet written when the settings give no `sheet.max_size`; every graphics card
/// can show it.
const MAX_SHEET: u32 = 4096;

/// Splits a path into its root (`res://`, `/` or nothing) and the rest.
fn split_root(path: &str) -> (&str, &str) {
    if let Some(at) = path.find("://") {
        path.split_at(at + 3)
    } else if path.starts_with('/') {
        path.split_at(1)
    } else {
        ("", path)
    }
}

fn is_rooted(path: &str) -> bool {
    !split_root(path).0.is_empty()
}

/// Removes `.` and resolves `..`, so `res://a/b/../c` becomes `res://a/c`.
fn clean(path: &str) -> String {
    let (root, rest) = split_root(path);
    let mut parts: Vec<&str> = Vec::new();
    for part in rest.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.last().is_some_and(|p| *p != "..") {
                    parts.pop();
                } else if root.is_empty() {
                    parts.push("..");
                }
            }
            _ => parts.push(part),
        }
    }
    format!("{root}{}", parts.join("/"))
}

/// `path` as seen from the folder of `file`. A path with a root (`res://...`) is taken as it is.
fn join(file: &str, path: &str) -> String {
    if is_rooted(path) {
        return clean(path);
    }
    let dir = file.rfind('/').map_or("", |at| &file[..=at]);
    clean(&format!("{dir}{path}"))
}

fn file_stem(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    match name.rfind('.') {
        Some(at) if at > 0 => &name[..at],
        _ => name,
    }
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push((hi * 16 + lo) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Reads files and remembers which.
struct Reader<'a> {
    read: &'a dyn Fn(&str) -> Option<Vec<u8>>,
    files: RefCell<Vec<String>>,
}

impl Reader<'_> {
    /// Reads a file that the result depends on.
    fn file(&self, path: &str) -> Option<Vec<u8>> {
        let mut files = self.files.borrow_mut();
        if !files.iter().any(|f| f == path) {
            files.push(path.to_owned());
        }
        drop(files);
        (self.read)(path)
    }
}

/// The settings of the profile and the options, with lighting and the size limit.
fn settings_for(source: &str, options: &Options, reader: &Reader) -> Result<ModelSettings, String> {
    let mut own: Value = if options.settings.trim().is_empty() {
        Value::Object(Default::default())
    } else {
        serde_json::from_str(&options.settings).map_err(|e| format!("the settings option: {e}"))?
    };
    if !own.is_object() {
        return Err("the settings option: must be a JSON object".to_owned());
    }
    whole_floats_to_integers(&mut own);

    let mut settings = if options.profile.is_empty() {
        ModelSettings::from_json(&own.to_string())
            .map_err(|e| format!("the settings option: {e}"))?
    } else {
        profile_settings(source, options, &own, reader)?
    };

    if options.lighting {
        for pass in ["normal", "specular"] {
            if !settings.passes.iter().any(|p| p == pass) {
                settings.passes.push(pass.to_owned());
            }
        }
        settings.render.normal_space = NormalSpace::Screen;
    }
    if settings.sheet.max_size.is_none() {
        settings.sheet.max_size = Some(MAX_SHEET);
    }
    settings
        .validate()
        .map_err(|e| format!("the settings: {e}"))?;
    Ok(settings)
}

fn profile_settings(
    source: &str,
    options: &Options,
    own: &Value,
    reader: &Reader,
) -> Result<ModelSettings, String> {
    let path = clean(&options.profile);
    let bytes = reader
        .file(&path)
        .ok_or_else(|| format!("could not read the profile {path}"))?;
    let text = String::from_utf8(bytes).map_err(|_| format!("the profile {path} is not text"))?;
    let profile = Profile::from_json(&text).map_err(|e| format!("the profile {path}: {e}"))?;

    let source = clean(source);
    let model = profile
        .models()
        .into_iter()
        .find(|m| join(&path, &m.file) == source)
        .map(|m| m.name);
    let variant = Some(options.variant.as_str()).filter(|v| !v.is_empty());

    // The palette's own path is only known here, so a failed read is named in full.
    let missing: RefCell<Option<String>> = RefCell::new(None);
    let read = |file: &str| {
        let full = join(&path, file);
        let bytes = reader.file(&full);
        if bytes.is_none() {
            missing.borrow_mut().get_or_insert(full);
        }
        bytes
    };
    let unmixed = |last: &Value, culprit: &str| {
        profile
            .settings_over(model.as_deref(), variant, last, &read)
            .map_err(|e| match missing.borrow().as_ref() {
                Some(full) => format!("could not read the palette {full}"),
                None => format!("{culprit}: {e}"),
            })
    };
    let empty = Value::Object(Default::default());
    let from_profile = unmixed(&empty, &format!("the profile {path}"))?;
    if own.as_object().is_some_and(|o| o.is_empty()) {
        return Ok(from_profile);
    }
    unmixed(own, "the settings option")
}

/// The files a `.gltf` names: its buffers (which it can't do without) and images, as full
/// paths. `data:` addresses are left out.
fn external_files(json: &[u8], gltf: &str) -> Vec<(String, bool)> {
    let Ok(Value::Object(root)) = serde_json::from_slice::<Value>(json) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (key, needed) in [("buffers", true), ("images", false)] {
        let Some(Value::Array(list)) = root.get(key) else {
            continue;
        };
        for uri in list.iter().filter_map(|item| item.get("uri")?.as_str()) {
            if !uri.starts_with("data:") {
                out.push((join(gltf, &percent_decode(uri)), needed));
            }
        }
    }
    out
}

fn load_model(source: &str, reader: &Reader) -> Result<Model, String> {
    let bytes =
        (reader.read)(source).ok_or_else(|| format!("could not read the model {source}"))?;
    let model = if bytes.starts_with(b"glTF") {
        Model::from_glb(&bytes)
    } else {
        let mut loaded: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        let mut missing: Option<String> = None;
        for (full, needed) in external_files(&bytes, source) {
            match reader.file(&full) {
                Some(data) => {
                    loaded.insert(full, data);
                }
                None if needed => {
                    missing.get_or_insert(full);
                }
                None => {}
            }
        }
        if let Some(full) = missing {
            return Err(format!("could not read the file {full}"));
        }
        let resolve = |uri: &str| loaded.get(&join(source, &percent_decode(uri))).cloned();
        Model::from_gltf(&bytes, &resolve)
    };
    model
        .map(|m| m.with_name(file_stem(source)))
        .map_err(|e| e.to_string())
}

/// Turns the options into the model and settings to render. `read` returns a file's bytes
/// by its full path. A settings error comes before a model error.
pub fn prepare(source: &str, options: &Options, read: &dyn Fn(&str) -> Option<Vec<u8>>) -> Attempt {
    let reader = Reader {
        read,
        files: RefCell::new(Vec::new()),
    };
    let settings = settings_for(source, options, &reader);
    let model = load_model(source, &reader);
    let result = settings.and_then(|settings| {
        let model = model?;
        let warnings = model.warnings().to_vec();
        Ok(Baked {
            model,
            settings,
            warnings,
        })
    });
    Attempt {
        files: reader.files.into_inner(),
        result,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    const SOURCE: &str = "res://art/trap.glb";

    fn glb() -> Vec<u8> {
        std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../fixtures/models/rigid_trap.glb"
        ))
        .unwrap()
    }

    /// Files by full path.
    fn disk(files: &[(&str, Vec<u8>)]) -> HashMap<String, Vec<u8>> {
        files
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect()
    }

    fn run(
        files: &HashMap<String, Vec<u8>>,
        source: &str,
        options: &Options,
    ) -> (Vec<String>, Result<Baked, String>) {
        let read = |path: &str| files.get(path).cloned();
        let attempt = prepare(source, options, &read);
        (attempt.files, attempt.result)
    }

    fn options(profile: &str, variant: &str, settings: &str) -> Options {
        Options {
            profile: profile.to_owned(),
            variant: variant.to_owned(),
            settings: settings.to_owned(),
            lighting: false,
        }
    }

    fn game(models: &str) -> Vec<u8> {
        format!(
            r#"{{"profile": 1, "settings": {{"seed": 1, "scale": 1, "voxels_per_tile": 8}},
            "variants": {{"night": {{"settings": {{"seed": 2, "scale": 2}}}}}},
            "models": [{models}]}}"#
        )
        .into_bytes()
    }

    #[test]
    fn paths_are_resolved() {
        assert_eq!(clean("res://a/./b/../c.glb"), "res://a/c.glb");
        assert_eq!(clean("res://../a"), "res://a");
        assert_eq!(clean("a/../../b"), "../b");
        assert_eq!(
            join("res://game.json", "art/trap.glb"),
            "res://art/trap.glb"
        );
        assert_eq!(join("res://art/a.gltf", "../b/c.bin"), "res://b/c.bin");
        assert_eq!(join("res://a/x.json", "res://b/y.hex"), "res://b/y.hex");
        assert_eq!(join("game.json", "a.glb"), "a.glb");
        assert_eq!(percent_decode("a%20b%2Fc%zz%4"), "a b/c%zz%4");
    }

    #[test]
    fn layers_win_in_order() {
        let model = r#"{"file": "art/trap.glb", "settings": {"seed": 3},
            "variants": {"night": {"settings": {"seed": 4}}}}"#;
        let files = disk(&[
            (SOURCE, glb()),
            ("res://game.json", game(model)),
            ("res://other.json", game(r#"{"file": "x.glb"}"#)),
        ]);
        let get = |variant: &str, settings: &str| {
            let (_, result) = run(
                &files,
                SOURCE,
                &options("res://game.json", variant, settings),
            );
            let s = result.unwrap_or_else(|e| panic!("{e}")).settings;
            (s.seed, s.scale, s.voxels_per_tile)
        };
        assert_eq!(get("", ""), (3, 1, 8));
        assert_eq!(get("night", ""), (4, 2, 8));
        assert_eq!(get("night", r#"{"seed": 5.0}"#), (5, 2, 8));
        assert_eq!(get("", r#"{"voxels_per_tile": 4}"#), (3, 1, 4));
        // A model the profile doesn't list gets the profile's and the variant's.
        let (_, result) = run(&files, SOURCE, &options("res://other.json", "night", ""));
        let s = result.unwrap_or_else(|e| panic!("{e}")).settings;
        assert_eq!((s.seed, s.scale), (2, 2));
        // Without a profile the option alone counts; a variant is no use.
        let (files_read, result) = run(&files, SOURCE, &options("", "night", r#"{"seed": 7}"#));
        assert_eq!(result.unwrap_or_else(|e| panic!("{e}")).settings.seed, 7);
        assert!(files_read.is_empty());
    }

    #[test]
    fn a_model_under_dots_is_found() {
        let model = r#"{"file": "art/sub/../trap.glb", "settings": {"seed": 3}}"#;
        let files = disk(&[(SOURCE, glb()), ("res://game.json", game(model))]);
        let (_, result) = run(&files, SOURCE, &options("res://game.json", "", ""));
        assert_eq!(result.unwrap_or_else(|e| panic!("{e}")).settings.seed, 3);
        // The profile is in a folder, and its paths are relative to it.
        let model = r#"{"file": "../art/trap.glb", "settings": {"seed": 3}}"#;
        let files = disk(&[(SOURCE, glb()), ("res://cfg/game.json", game(model))]);
        let (_, result) = run(&files, SOURCE, &options("res://cfg/game.json", "", ""));
        assert_eq!(result.unwrap_or_else(|e| panic!("{e}")).settings.seed, 3);
    }

    #[test]
    fn a_missing_profile_is_named() {
        let files = disk(&[(SOURCE, glb())]);
        let (listed, result) = run(&files, SOURCE, &options("res://later.json", "", ""));
        let Err(error) = result else {
            panic!("should fail")
        };
        assert_eq!(error, "could not read the profile res://later.json");
        assert_eq!(listed, ["res://later.json"]);
    }

    #[test]
    fn a_missing_palette_is_named() {
        let profile = br#"{"profile": 1, "palette": "colours/main.hex"}"#.to_vec();
        let files = disk(&[(SOURCE, glb()), ("res://game.json", profile)]);
        let (listed, result) = run(&files, SOURCE, &options("res://game.json", "", ""));
        let Err(error) = result else {
            panic!("should fail")
        };
        assert_eq!(error, "could not read the palette res://colours/main.hex");
        assert_eq!(listed, ["res://game.json", "res://colours/main.hex"]);

        let mut with_palette = files.clone();
        with_palette.insert(
            "res://colours/main.hex".into(),
            b"101018\nc04030\n".to_vec(),
        );
        let (listed, result) = run(&with_palette, SOURCE, &options("res://game.json", "", ""));
        let settings = result.unwrap_or_else(|e| panic!("{e}")).settings;
        assert_eq!(settings.render.palette_lock.unwrap().colors.len(), 2);
        assert_eq!(listed, ["res://game.json", "res://colours/main.hex"]);
    }

    #[test]
    fn errors_say_which_settings_are_meant() {
        let files = disk(&[(SOURCE, glb()), ("res://game.json", game(""))]);
        let bad_option = options("res://game.json", "", r#"{"views": []}"#);
        let (_, result) = run(&files, SOURCE, &bad_option);
        assert!(result.err().unwrap().starts_with("the settings option: "));
        let (_, result) = run(&files, SOURCE, &options("", "", "{"));
        assert!(result.err().unwrap().starts_with("the settings option: "));
        let broken = disk(&[
            (SOURCE, glb()),
            ("res://game.json", br#"{"profile": 2}"#.to_vec()),
        ]);
        let (_, result) = run(&broken, SOURCE, &options("res://game.json", "", ""));
        assert!(
            result
                .err()
                .unwrap()
                .starts_with("the profile res://game.json: ")
        );
        let (_, result) = run(&files, SOURCE, &options("res://game.json", "day", ""));
        assert!(result.err().unwrap().contains("day"));
    }

    #[test]
    fn a_missing_model_is_named() {
        let (listed, result) = run(&HashMap::new(), SOURCE, &options("", "", ""));
        assert_eq!(
            result.err().unwrap(),
            "could not read the model res://art/trap.glb"
        );
        assert!(listed.is_empty());
    }

    #[test]
    fn lighting_adds_passes_and_screen_normals() {
        let files = disk(&[(SOURCE, glb())]);
        let mut lit = options("", "", r#"{"passes": ["depth", "specular"]}"#);
        lit.lighting = true;
        let (_, result) = run(&files, SOURCE, &lit);
        let s = result.unwrap_or_else(|e| panic!("{e}")).settings;
        assert_eq!(s.passes, ["depth", "specular", "normal"]);
        assert_eq!(s.render.normal_space, NormalSpace::Screen);
        let (_, result) = run(&files, SOURCE, &options("", "", ""));
        let s = result.unwrap_or_else(|e| panic!("{e}")).settings;
        assert!(s.passes.is_empty());
        assert_eq!(s.render.normal_space, NormalSpace::World);
    }

    #[test]
    fn sheets_stay_within_4096_unless_told() {
        let files = disk(&[(SOURCE, glb())]);
        let (_, result) = run(&files, SOURCE, &options("", "", ""));
        assert_eq!(
            result
                .unwrap_or_else(|e| panic!("{e}"))
                .settings
                .sheet
                .max_size,
            Some(4096)
        );
        let (_, result) = run(
            &files,
            SOURCE,
            &options("", "", r#"{"sheet": {"max_size": 512}}"#),
        );
        assert_eq!(
            result
                .unwrap_or_else(|e| panic!("{e}"))
                .settings
                .sheet
                .max_size,
            Some(512)
        );
    }

    /// The fixture as a `.gltf` whose buffer is a separate file.
    fn gltf(uri: &str) -> (Vec<u8>, Vec<u8>) {
        let data = glb();
        let word = |at: usize| u32::from_le_bytes(data[at..at + 4].try_into().unwrap()) as usize;
        let json_end = 20 + word(12);
        let mut tree: Value = serde_json::from_slice(&data[20..json_end]).unwrap();
        tree["buffers"][0]["uri"] = Value::from(uri);
        let bin = data[json_end + 8..json_end + 8 + word(json_end)].to_vec();
        (serde_json::to_vec(&tree).unwrap(), bin)
    }

    #[test]
    fn a_gltf_reads_the_files_it_names() {
        let (json, bin) = gltf("parts/loose%20one.bin");
        let source = "res://art/loose.gltf";
        let files = disk(&[
            (source, json.clone()),
            ("res://art/parts/loose one.bin", bin),
        ]);
        let (listed, result) = run(&files, source, &options("", "", ""));
        let baked = result.unwrap_or_else(|e| panic!("{e}"));
        assert!(!baked.model.clip_names().is_empty());
        assert_eq!(listed, ["res://art/parts/loose one.bin"]);

        let (listed, result) = run(&disk(&[(source, json)]), source, &options("", "", ""));
        assert_eq!(
            result.err().unwrap(),
            "could not read the file res://art/parts/loose one.bin"
        );
        assert_eq!(listed, ["res://art/parts/loose one.bin"]);
    }

    #[test]
    fn the_plugin_has_the_version_of_the_crate() {
        let cfg = include_str!("../addon/plugin.cfg");
        let version = cfg
            .lines()
            .find_map(|l| l.strip_prefix("version="))
            .map(|v| v.trim().trim_matches('"'));
        assert_eq!(version, Some(env!("CARGO_PKG_VERSION")));
    }

    #[test]
    fn data_addresses_are_not_files() {
        let (json, _) = gltf("data:application/octet-stream;base64,AAAA");
        assert!(external_files(&json, "res://a.gltf").is_empty());
        assert!(external_files(b"nonsense", "res://a.gltf").is_empty());
    }
}
