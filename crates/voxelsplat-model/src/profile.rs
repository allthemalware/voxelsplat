//! Game profiles: one JSON file with a game's look and the models to render with it.
//! See `docs/profile.md`.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use crate::{error::ModelError, palette_file, settings::ModelSettings};

fn bad(message: impl Into<String>) -> ModelError {
    ModelError::Settings(message.into())
}

/// A model the profile lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileModel {
    /// Starts the names of the written files.
    pub name: String,
    /// The path as written in the profile.
    pub file: String,
}

/// Where a layer's colours come from.
#[derive(Debug, Clone)]
enum PaletteSource {
    /// No limit on the colours.
    Off,
    File(String),
    Colours(Vec<[u8; 3]>),
}

/// One level of the profile: some settings and maybe a palette. A `palette` of `None`
/// means the layer has no such key, which is not the same as `null`.
#[derive(Debug, Clone, Default)]
struct Layer {
    settings: Option<Value>,
    palette: Option<PaletteSource>,
}

#[derive(Debug, Clone)]
struct Entry {
    name: String,
    file: String,
    layer: Layer,
    variants: BTreeMap<String, Layer>,
}

/// A parsed profile.
#[derive(Debug, Clone)]
pub struct Profile {
    name: Option<String>,
    layer: Layer,
    variants: BTreeMap<String, Layer>,
    models: Vec<Entry>,
    exports: Vec<String>,
}

const TOP_KEYS: [&str; 8] = [
    "$schema", "profile", "name", "settings", "palette", "variants", "models", "exports",
];
const MODEL_KEYS: [&str; 5] = ["file", "name", "settings", "palette", "variants"];
const LAYER_KEYS: [&str; 2] = ["settings", "palette"];

fn check_keys(
    object: &Map<String, Value>,
    allowed: &[&str],
    place: &str,
) -> Result<(), ModelError> {
    match object.keys().find(|k| !allowed.contains(&k.as_str())) {
        Some(key) => Err(bad(format!(
            "{place}: unknown field {key:?}; the fields are {}",
            allowed.join(", ")
        ))),
        None => Ok(()),
    }
}

/// Letters, digits, spaces and `-_.`, not starting with a dot or a space.
fn check_name(name: &str, what: &str) -> Result<(), ModelError> {
    let first = name.chars().next();
    let fine = first.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.'));
    if fine {
        Ok(())
    } else {
        Err(bad(format!(
            "{what} name {name:?} may use letters, digits, spaces, - _ and ., and can't start with a dot or a space"
        )))
    }
}

fn parse_palette_key(value: &Value, place: &str) -> Result<PaletteSource, ModelError> {
    match value {
        Value::Null => Ok(PaletteSource::Off),
        Value::String(path) if !path.is_empty() => Ok(PaletteSource::File(path.clone())),
        Value::Array(items) => {
            if items.is_empty() || items.len() > 256 {
                return Err(bad(format!(
                    "{place}: palette must list 1 to 256 colours, this lists {}",
                    items.len()
                )));
            }
            let mut colours: Vec<[u8; 3]> = Vec::new();
            for item in items {
                let colour = item
                    .as_str()
                    .and_then(|s| s.strip_prefix('#'))
                    .and_then(palette_file::hex_colour)
                    .ok_or_else(|| {
                        bad(format!("{place}: palette colour {item} is not \"#rrggbb\""))
                    })?;
                if !colours.contains(&colour) {
                    colours.push(colour);
                }
            }
            Ok(PaletteSource::Colours(colours))
        }
        _ => Err(bad(format!(
            "{place}: palette must be a file name, a list of \"#rrggbb\" colours or null"
        ))),
    }
}

fn parse_layer(object: &Map<String, Value>, place: &str) -> Result<Layer, ModelError> {
    let settings = match object.get("settings") {
        None => None,
        Some(value @ Value::Object(_)) => Some(value.clone()),
        Some(_) => return Err(bad(format!("{place}: settings must be an object"))),
    };
    let palette = object
        .get("palette")
        .map(|v| parse_palette_key(v, place))
        .transpose()?;
    Ok(Layer { settings, palette })
}

fn parse_variants(
    value: Option<&Value>,
    place: &str,
) -> Result<BTreeMap<String, Layer>, ModelError> {
    let mut out = BTreeMap::new();
    let Some(value) = value else { return Ok(out) };
    let Value::Object(map) = value else {
        return Err(bad(format!("{place}: variants must be an object")));
    };
    for (name, body) in map {
        check_name(name, "variant")?;
        let place = format!("{place} variant {name:?}");
        let Value::Object(body) = body else {
            return Err(bad(format!("{place}: must be an object")));
        };
        check_keys(body, &LAYER_KEYS, &place)?;
        out.insert(name.clone(), parse_layer(body, &place)?);
    }
    Ok(out)
}

/// The file's name without folders or the last extension.
fn file_stem(file: &str) -> &str {
    let name = file.rsplit(['/', '\\']).next().unwrap_or(file);
    match name.rfind('.') {
        Some(at) if at > 0 => &name[..at],
        _ => name,
    }
}

/// Puts `overlay` over `base`: objects key by key, anything else replaces.
fn merge(base: &mut Value, overlay: &Value) {
    match (base, overlay) {
        (Value::Object(into), Value::Object(from)) => {
            for (key, value) in from {
                match into.get_mut(key) {
                    Some(slot) => merge(slot, value),
                    None => {
                        into.insert(key.clone(), value.clone());
                    }
                }
            }
        }
        (slot, value) => *slot = value.clone(),
    }
}

/// Sets `render.palette_lock.colors`, or removes `palette_lock`.
fn apply_palette(settings: &mut Value, colours: Option<&[[u8; 3]]>) {
    let Value::Object(root) = settings else {
        return;
    };
    let Some(colours) = colours else {
        if let Some(Value::Object(render)) = root.get_mut("render") {
            render.remove("palette_lock");
        }
        return;
    };
    let render = root
        .entry("render")
        .or_insert_with(|| Value::Object(Map::new()));
    let Value::Object(render) = render else {
        return;
    };
    let lock = render
        .entry("palette_lock")
        .or_insert_with(|| Value::Object(Map::new()));
    if lock.is_null() {
        *lock = Value::Object(Map::new());
    }
    if let Value::Object(lock) = lock {
        let list = colours.iter().map(|c| Value::from(c.to_vec())).collect();
        lock.insert("colors".to_owned(), Value::Array(list));
    }
}

impl Profile {
    /// Parses a profile and checks everything that needs no other file.
    pub fn from_json(text: &str) -> Result<Profile, ModelError> {
        let value: Value = serde_json::from_str(text).map_err(|e| bad(format!("profile: {e}")))?;
        let Value::Object(top) = value else {
            return Err(bad("profile: the file must hold a JSON object"));
        };
        match top.get("profile") {
            None => {
                return Err(bad(
                    "profile: the field \"profile\" (the format number, 1) is missing",
                ));
            }
            Some(Value::Number(n)) if n.as_u64() == Some(1) => {}
            Some(other) => {
                return Err(bad(format!(
                    "profile: format {other} is not supported (this reads profile 1)"
                )));
            }
        }
        check_keys(&top, &TOP_KEYS, "profile")?;
        let name = match top.get("name") {
            None => None,
            Some(Value::String(s)) => Some(s.clone()),
            Some(_) => return Err(bad("profile: name must be text")),
        };
        let layer = parse_layer(&top, "profile")?;
        let variants = parse_variants(top.get("variants"), "profile")?;

        let mut models: Vec<Entry> = Vec::new();
        match top.get("models") {
            None => {}
            Some(Value::Array(list)) => {
                for (index, item) in list.iter().enumerate() {
                    let entry = Self::parse_model(item, index, &variants)?;
                    if models.iter().any(|m| m.name == entry.name) {
                        return Err(bad(format!(
                            "models: the name {:?} is used by two models; give one a \"name\"",
                            entry.name
                        )));
                    }
                    models.push(entry);
                }
            }
            Some(_) => return Err(bad("profile: models must be a list")),
        }
        let exports = match top.get("exports") {
            None => Vec::new(),
            Some(Value::Array(list)) => {
                let mut names: Vec<String> = Vec::new();
                for item in list {
                    match item {
                        Value::String(s) if !s.is_empty() => {
                            if !names.contains(s) {
                                names.push(s.clone());
                            }
                        }
                        _ => {
                            return Err(bad(format!(
                                "profile: exports must list format names as text, not {item}"
                            )));
                        }
                    }
                }
                names
            }
            Some(_) => {
                return Err(bad(
                    "profile: exports must be a list of format names, such as [\"godot\"]",
                ));
            }
        };
        Ok(Profile {
            name,
            layer,
            variants,
            models,
            exports,
        })
    }

    /// The names of the engine formats to write beside every sheet. They are not checked
    /// here; the exporter knows which exist.
    pub fn exports(&self) -> &[String] {
        &self.exports
    }

    fn parse_model(
        item: &Value,
        index: usize,
        variants: &BTreeMap<String, Layer>,
    ) -> Result<Entry, ModelError> {
        let place = format!("models[{index}]");
        let Value::Object(object) = item else {
            return Err(bad(format!("{place}: must be an object")));
        };
        check_keys(object, &MODEL_KEYS, &place)?;
        let file = match object.get("file") {
            Some(Value::String(s)) if !s.is_empty() => s.clone(),
            _ => {
                return Err(bad(format!(
                    "{place}: the field \"file\" must name a model file"
                )));
            }
        };
        let name = match object.get("name") {
            None => file_stem(&file).to_owned(),
            Some(Value::String(s)) => s.clone(),
            Some(_) => return Err(bad(format!("{place}: name must be text"))),
        };
        check_name(&name, "model")?;
        let place = format!("model {name:?}");
        let layer = parse_layer(object, &place)?;
        let own = parse_variants(object.get("variants"), &place)?;
        if let Some(unknown) = own.keys().find(|k| !variants.contains_key(*k)) {
            return Err(bad(format!(
                "{place}: variant {unknown:?} is not one of the profile's variants"
            )));
        }
        Ok(Entry {
            name,
            file,
            layer,
            variants: own,
        })
    }

    /// The game's name, if the profile gives one.
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// The variants, in name order.
    pub fn variants(&self) -> Vec<&str> {
        self.variants.keys().map(String::as_str).collect()
    }

    /// The models, in file order.
    pub fn models(&self) -> Vec<ProfileModel> {
        self.models
            .iter()
            .map(|m| ProfileModel {
                name: m.name.clone(),
                file: m.file.clone(),
            })
            .collect()
    }

    /// The palette files the profile names, each once: the profile's, the variants',
    /// then the models' with their variants', in file order.
    pub fn palette_files(&self) -> Vec<&str> {
        let mut layers: Vec<&Layer> = vec![&self.layer];
        layers.extend(self.variants.values());
        for entry in &self.models {
            layers.push(&entry.layer);
            layers.extend(entry.variants.values());
        }
        let mut files: Vec<&str> = Vec::new();
        for layer in layers {
            if let Some(PaletteSource::File(path)) = &layer.palette {
                if !files.contains(&path.as_str()) {
                    files.push(path);
                }
            }
        }
        files
    }

    /// The settings of one model in one variant. `read` returns a palette file's bytes by
    /// the path written in the profile.
    pub fn settings(
        &self,
        model: &str,
        variant: Option<&str>,
        read: &dyn Fn(&str) -> Option<Vec<u8>>,
    ) -> Result<ModelSettings, ModelError> {
        let entry = self
            .models
            .iter()
            .find(|m| m.name == model)
            .ok_or_else(|| bad(format!("the profile has no model {model:?}")))?;
        self.resolve(Some(entry), variant, None, read)
    }

    /// The settings the profile and one variant give on their own, with no model.
    pub fn own_settings(
        &self,
        variant: Option<&str>,
        read: &dyn Fn(&str) -> Option<Vec<u8>>,
    ) -> Result<ModelSettings, ModelError> {
        self.resolve(None, variant, None, read)
    }

    /// Like `settings` and `own_settings` (with no `model`), with `last` merged over every
    /// layer, the palette included. It wins over the profile.
    pub fn settings_over(
        &self,
        model: Option<&str>,
        variant: Option<&str>,
        last: &Value,
        read: &dyn Fn(&str) -> Option<Vec<u8>>,
    ) -> Result<ModelSettings, ModelError> {
        let entry = match model {
            None => None,
            Some(name) => Some(
                self.models
                    .iter()
                    .find(|m| m.name == name)
                    .ok_or_else(|| bad(format!("the profile has no model {name:?}")))?,
            ),
        };
        self.resolve(entry, variant, Some(last), read)
    }

    fn resolve(
        &self,
        entry: Option<&Entry>,
        variant: Option<&str>,
        last: Option<&Value>,
        read: &dyn Fn(&str) -> Option<Vec<u8>>,
    ) -> Result<ModelSettings, ModelError> {
        let mut context = match entry {
            Some(e) => format!("model {:?}", e.name),
            None => "profile".to_owned(),
        };
        if let Some(v) = variant {
            context = format!("{context}, variant {v:?}");
        }

        let mut layers: Vec<&Layer> = vec![&self.layer];
        if let Some(name) = variant {
            let own = self
                .variants
                .get(name)
                .ok_or_else(|| bad(format!("{context}: the profile has no variant {name:?}")))?;
            layers.push(own);
        }
        if let Some(entry) = entry {
            layers.push(&entry.layer);
            if let Some(own) = variant.and_then(|v| entry.variants.get(v)) {
                layers.push(own);
            }
        }

        let mut merged = Value::Object(Map::new());
        for settings in layers.iter().filter_map(|l| l.settings.as_ref()) {
            merge(&mut merged, settings);
        }
        match layers.iter().rev().find_map(|l| l.palette.as_ref()) {
            None => {}
            Some(PaletteSource::Off) => apply_palette(&mut merged, None),
            Some(PaletteSource::Colours(colours)) => apply_palette(&mut merged, Some(colours)),
            Some(PaletteSource::File(path)) => {
                let bytes = read(path)
                    .ok_or_else(|| bad(format!("{context}: could not read palette {path:?}")))?;
                let colours = palette_file::parse(&bytes)
                    .map_err(|e| bad(format!("{context}: palette {path:?}: {e}")))?;
                apply_palette(&mut merged, Some(&colours));
            }
        }

        if let Some(last) = last {
            merge(&mut merged, last);
        }
        let settings: ModelSettings =
            serde_json::from_value(merged).map_err(|e| bad(format!("{context}: {e}")))?;
        settings.validate().map_err(|e| match e {
            ModelError::Settings(m) => bad(format!("{context}: {m}")),
            other => bad(format!("{context}: {other}")),
        })?;
        Ok(settings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn last_layer_wins_over_palette_and_profile() {
        let profile = Profile::from_json(
            r##"{"profile": 1, "palette": ["#000000", "#ffffff"],
            "settings": {"seed": 1, "scale": 2},
            "models": [{"file": "a.glb", "settings": {"seed": 3}}]}"##,
        )
        .unwrap();
        let none = |_: &str| None;
        let last: Value = serde_json::from_str(r#"{"seed": 5}"#).unwrap();
        let s = profile
            .settings_over(Some("a"), None, &last, &none)
            .unwrap();
        assert_eq!((s.seed, s.scale), (5, 2));
        assert_eq!(profile.settings("a", None, &none).unwrap().seed, 3);
        assert!(
            profile
                .settings_over(Some("b"), None, &last, &none)
                .is_err()
        );
        let own = profile.settings_over(None, None, &last, &none).unwrap();
        assert_eq!(own.seed, 5);
    }
}
