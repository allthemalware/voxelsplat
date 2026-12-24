//! The settings that turn a model into sprite sheets.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use voxelsplat_contract::{RenderSettings, SheetOptions, TopologyMode};

use crate::error::ModelError;

/// Which glTF axis the model's front points along.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Facing {
    #[default]
    #[serde(rename = "+z", alias = "+Z")]
    PlusZ,
    #[serde(rename = "-z", alias = "-Z")]
    MinusZ,
    #[serde(rename = "+x", alias = "+X")]
    PlusX,
    #[serde(rename = "-x", alias = "-X")]
    MinusX,
}

impl Facing {
    /// `[cos, sin]` of the turn about the vertical axis that brings the front to +X.
    pub(crate) fn turn(self) -> [f64; 2] {
        match self {
            Facing::PlusZ => [1.0, 0.0],
            Facing::MinusZ => [-1.0, 0.0],
            Facing::PlusX => [0.0, -1.0],
            Facing::MinusX => [0.0, 1.0],
        }
    }
}

/// What `size` measures, or `Origin` to keep the model where it was modelled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FitBy {
    #[default]
    Longest,
    Height,
    /// No fitting: the model's origin stays at the scene origin and `units_per_tile`
    /// model units make one tile. For props placed relative to a cell, such as traps.
    Origin,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RoleSettings {
    /// Material name to role.
    pub materials: BTreeMap<String, String>,
    /// How many palette entries the remaining colours group into (1 to 32).
    pub colour_count: usize,
    /// Role names for the palette entries by index, heaviest first; missing ones are
    /// `colour_01`, `colour_02` and so on.
    pub colours: Vec<String>,
}

impl Default for RoleSettings {
    fn default() -> Self {
        Self {
            materials: BTreeMap::new(),
            colour_count: 8,
            colours: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PartSettings {
    pub strike: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClipSettings {
    pub name: String,
    pub fps: u32,
    #[serde(rename = "loop")]
    pub looped: bool,
    pub in_place: bool,
    pub max_frames: usize,
}

impl Default for ClipSettings {
    fn default() -> Self {
        Self {
            name: String::new(),
            fps: 12,
            looped: true,
            in_place: true,
            max_frames: 240,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ModelSettings {
    pub format: u32,
    pub facing: Facing,
    /// Size in tiles of the model's longest side (or height).
    pub size: f64,
    pub fit_by: FitBy,
    /// Model units per tile when `fit_by` is `origin`.
    pub units_per_tile: f64,
    pub voxels_per_tile: u32,
    pub seed: u32,
    pub topology: TopologyMode,
    pub roles: RoleSettings,
    /// By node name (or part ID).
    pub parts: BTreeMap<String, PartSettings>,
    pub clips: Vec<ClipSettings>,
    /// Camera `rotation_steps` of each row of the sheet.
    pub views: Vec<u8>,
    /// 0 reads `views` as quarter turns; 4, 8 or 16 reads them as steps of that many
    /// directions, each below it.
    #[serde(skip_serializing_if = "is_zero")]
    pub directions: u8,
    /// Whole-number enlargement of the written sheets.
    pub scale: u32,
    /// Extra sheets besides colour: `normal`, `depth`, `part_id`, `emission`, `specular`.
    pub passes: Vec<String>,
    /// How the frames are laid out in the sheets (see `docs/sheet.md`).
    #[serde(skip_serializing_if = "is_default_sheet")]
    pub sheet: SheetOptions,
    /// Copied into every frame scene; `camera.rotation_steps` is set per view.
    pub render: RenderSettings,
}

impl Default for ModelSettings {
    fn default() -> Self {
        Self {
            format: 1,
            facing: Facing::PlusZ,
            size: 3.0,
            fit_by: FitBy::Longest,
            units_per_tile: 1.0,
            voxels_per_tile: 16,
            seed: 0,
            topology: TopologyMode::SolidFallback,
            roles: RoleSettings::default(),
            parts: BTreeMap::new(),
            clips: Vec::new(),
            views: vec![0],
            directions: 0,
            scale: 1,
            passes: Vec::new(),
            sheet: SheetOptions::default(),
            render: RenderSettings::default(),
        }
    }
}

/// The extra sheets, in file order.
pub const PASS_NAMES: [&str; 5] = ["normal", "depth", "part_id", "emission", "specular"];

/// File name suffix of a sheet kind, as the web page and the CLI name them.
pub fn pass_suffix(pass: &str) -> &'static str {
    match pass {
        "normal" => "_normal",
        "depth" => "_depth",
        "part_id" => "_id",
        "emission" => "_emission",
        "specular" => "_specular",
        _ => "",
    }
}

fn is_zero(value: &u8) -> bool {
    *value == 0
}

fn is_default_sheet(sheet: &SheetOptions) -> bool {
    *sheet == SheetOptions::default()
}

fn bad(message: impl Into<String>) -> ModelError {
    ModelError::Settings(message.into())
}

impl ModelSettings {
    /// Parses settings JSON and checks it.
    pub fn from_json(text: &str) -> Result<ModelSettings, ModelError> {
        let settings: ModelSettings = serde_json::from_str(text).map_err(|e| bad(e.to_string()))?;
        settings.validate()?;
        Ok(settings)
    }

    /// The extra sheets requested, as canonical names in file order.
    pub fn passes_wanted(&self) -> Vec<&'static str> {
        PASS_NAMES
            .iter()
            .copied()
            .filter(|p| {
                self.passes
                    .iter()
                    .any(|w| w == p || (*p == "part_id" && w == "id"))
            })
            .collect()
    }

    pub fn validate(&self) -> Result<(), ModelError> {
        if self.format != 1 {
            return Err(bad(format!(
                "format {} is not supported (this reads format 1)",
                self.format
            )));
        }
        if !self.size.is_finite() || !(0.25..=64.0).contains(&self.size) {
            return Err(bad("size must be between 0.25 and 64 tiles"));
        }
        if !self.units_per_tile.is_finite() || !(1e-3..=1e3).contains(&self.units_per_tile) {
            return Err(bad("units_per_tile must be between 0.001 and 1000"));
        }
        if !(1..=256).contains(&self.voxels_per_tile) {
            return Err(bad("voxels_per_tile must be between 1 and 256"));
        }
        if !(1..=64).contains(&self.scale) {
            return Err(bad("scale must be between 1 and 64"));
        }
        if !(1..=32).contains(&self.roles.colour_count) {
            return Err(bad("roles.colour_count must be between 1 and 32"));
        }
        if self.views.is_empty() {
            return Err(bad("views must list at least one camera rotation"));
        }
        if ![0, 4, 8, 16].contains(&self.directions) {
            return Err(bad("directions must be 0, 4, 8 or 16"));
        }
        if self.directions != 0 {
            if let Some(view) = self.views.iter().find(|&&v| v >= self.directions) {
                return Err(bad(format!(
                    "views must each be below directions ({}), but one is {view}",
                    self.directions
                )));
            }
        }
        for pass in &self.passes {
            if pass != "color" && pass != "id" && !PASS_NAMES.contains(&pass.as_str()) {
                return Err(bad(format!(
                    "unknown pass {pass:?}; the passes are {}",
                    PASS_NAMES.join(", ")
                )));
            }
        }
        for clip in &self.clips {
            if !(1..=60).contains(&clip.fps) {
                return Err(bad(format!(
                    "clip {:?}: fps must be between 1 and 60",
                    clip.name
                )));
            }
            if clip.max_frames == 0 {
                return Err(bad(format!(
                    "clip {:?}: max_frames must be at least 1",
                    clip.name
                )));
            }
        }
        self.sheet.validate().map_err(bad)?;
        self.render.validate().map_err(|e| bad(e.to_string()))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_settings_are_the_web_defaults() {
        let s = ModelSettings::from_json("{}").unwrap();
        assert_eq!(s, ModelSettings::default());
        assert_eq!(s.render.tile_px, 32);
    }

    #[test]
    fn unknown_fields_are_ignored_and_render_is_the_contract_type() {
        let s = ModelSettings::from_json(
            r#"{"format":1,"facing":"-x","future":true,"render":{"tile_px":48,"outline":null},
                "clips":[{"name":"fire","loop":false,"fps":24}],"passes":["id","depth"]}"#,
        )
        .unwrap();
        assert_eq!(s.facing, Facing::MinusX);
        assert_eq!(s.render.tile_px, 48);
        assert!(s.render.outline.is_none());
        assert!(!s.clips[0].looped && s.clips[0].fps == 24 && s.clips[0].in_place);
        assert_eq!(s.passes_wanted(), vec!["depth", "part_id"]);
    }

    #[test]
    fn bad_values_are_named() {
        let e = ModelSettings::from_json(r#"{"passes":["sparkle"]}"#).unwrap_err();
        assert!(e.to_string().contains("sparkle"));
        assert!(ModelSettings::from_json(r#"{"voxels_per_tile":0}"#).is_err());
        assert!(ModelSettings::from_json(r#"{"views":[]}"#).is_err());
    }
}
