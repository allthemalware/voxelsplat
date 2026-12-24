//! A summary of a loaded model, for deciding its settings.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::frames::part_box;
use crate::model::Model;
use crate::roles::{builtin_role, plan};
use crate::settings::ModelSettings;

#[derive(Debug, Clone, Serialize)]
pub struct ClipInfo {
    pub name: String,
    /// Length in seconds.
    pub duration: f64,
    /// Moments the model's animation names, in seconds.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub events: BTreeMap<String, f64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PartInfo {
    pub id: String,
    /// Name of the node the part hangs from.
    pub node: String,
    pub skinned: bool,
    pub morphing: bool,
    pub materials: Vec<String>,
    pub triangles: usize,
    /// The node's extras mark it as striking.
    pub strike: bool,
    /// The hit box the part belongs to at default settings; none when the model's extras
    /// give it an empty name.
    #[serde(rename = "box")]
    pub box_name: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MaterialInfo {
    pub name: String,
    /// Base colour factor, sRGB.
    pub base_colour: [u8; 3],
    pub textured: bool,
    /// The role the name stands for, when it is a built-in role.
    pub role: Option<&'static str>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PaletteInfo {
    pub colour: [u8; 3],
    /// Share of the area of the triangles the palette covers.
    pub share: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct BoundsInfo {
    pub min: [f64; 3],
    pub max: [f64; 3],
    /// Size in tiles after facing and fit at the default settings.
    pub size: [f64; 3],
}

#[derive(Debug, Clone, Serialize)]
pub struct ModelInfo {
    pub name: String,
    /// The named nodes of the default scene, in scene order: what a point can follow.
    pub nodes: Vec<String>,
    /// Points the model names, with the node each follows.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub points: BTreeMap<String, String>,
    pub clips: Vec<ClipInfo>,
    pub parts: Vec<PartInfo>,
    pub materials: Vec<MaterialInfo>,
    /// The 8-entry k-means palette of the colours no role names, at default settings.
    pub palette: Vec<PaletteInfo>,
    pub bounds: BoundsInfo,
    pub warnings: Vec<String>,
}

impl Model {
    pub fn info(&self) -> ModelInfo {
        let settings = ModelSettings::default();
        let fit = self.fit(&settings);
        let roles = plan(self, &settings.roles);
        ModelInfo {
            name: self.name.clone(),
            nodes: self.node_names().into_iter().map(str::to_owned).collect(),
            points: self
                .points
                .iter()
                .map(|(name, &node)| {
                    (
                        name.clone(),
                        self.nodes[node].name.clone().unwrap_or_default(),
                    )
                })
                .collect(),
            clips: self
                .clips
                .iter()
                .map(|c| ClipInfo {
                    name: c.name.clone(),
                    duration: c.duration,
                    events: c.events.clone(),
                })
                .collect(),
            parts: self
                .parts
                .iter()
                .map(|p| {
                    let mut materials: Vec<String> = Vec::new();
                    for m in &p.tri_material {
                        let name = self.material_name(*m).to_owned();
                        if !materials.contains(&name) {
                            materials.push(name);
                        }
                    }
                    PartInfo {
                        id: p.id.clone(),
                        node: p.node_name.clone(),
                        skinned: p.skinned,
                        morphing: p.morphing,
                        materials,
                        triangles: p.triangles.len() / 3,
                        strike: p.strike,
                        box_name: part_box(p, &settings),
                    }
                })
                .collect(),
            materials: self
                .materials
                .iter()
                .map(|m| MaterialInfo {
                    name: m.name.clone(),
                    base_colour: m.base.map(crate::colours::linear_to_srgb),
                    textured: m.texture.is_some(),
                    role: builtin_role(&m.name),
                })
                .collect(),
            palette: roles
                .clusters
                .iter()
                .map(|(_, e)| PaletteInfo {
                    colour: e.rgb,
                    share: e.weight,
                })
                .collect(),
            bounds: BoundsInfo {
                min: fit.min,
                max: fit.max,
                size: fit.size,
            },
            warnings: self.warnings.clone(),
        }
    }
}
