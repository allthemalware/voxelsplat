//! A loaded glTF model: its node tree, meshes, skins, clips and the parts the renderer
//! sees. Posing, fitting and the part grouping follow the web page's sampler.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::animation::{Channel, Clip, Interpolation, Path};
use crate::colours::{Material, Texture, linear_to_srgb};
use crate::document::{Accessor, Document, Root, Texels, decode_image, fetch, split_glb};
use crate::error::{ModelError, format_err};
use crate::math::{self, IDENTITY, Mat4};

#[derive(Debug, Clone)]
pub(crate) struct Node {
    pub name: Option<String>,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    pub mesh: Option<usize>,
    pub skin: Option<usize>,
    pub translation: [f64; 3],
    pub rotation: [f64; 4],
    pub scale: [f64; 3],
    pub weights: Vec<f64>,
    pub strike: bool,
    /// Whether the node's extras say it throws a shadow.
    pub shadow: Option<bool>,
    /// The point named in the node's extras.
    pub point: Option<String>,
    /// The hit box named in the node's extras; empty for none.
    pub box_name: Option<String>,
    /// The layer named in the node's extras.
    pub layer: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct Primitive {
    pub positions: Vec<f64>,
    /// Vertex indices, three per triangle.
    pub triangles: Vec<u32>,
    pub material: Option<usize>,
    /// UVs of the material's texture channel, two per vertex.
    pub uvs: Option<Vec<f64>>,
    /// Vertex colours (linear RGB), three per vertex.
    pub colours: Option<Vec<f64>>,
    pub joints: Vec<[usize; 4]>,
    pub joint_weights: Vec<[f64; 4]>,
    /// Position deltas of each morph target.
    pub morphs: Vec<Vec<f64>>,
}

#[derive(Debug, Clone)]
pub(crate) struct MeshData {
    pub name: Option<String>,
    pub primitives: Vec<Primitive>,
    pub weights: Vec<f64>,
}

#[derive(Debug, Clone)]
pub(crate) struct Skin {
    pub joints: Vec<usize>,
    pub inverse_bind: Vec<Mat4>,
}

/// One primitive of a part, with where its vertices start in the part's vertex list.
#[derive(Debug, Clone)]
pub(crate) struct PrimRef {
    pub node: usize,
    pub mesh: usize,
    pub primitive: usize,
    pub offset: usize,
}

/// A body that moves as one and gets one outline: the meshes of one node, or of nodes
/// that share a parent and a place in it and that no clip moves on its own; or every mesh
/// skinned to one skeleton.
#[derive(Debug, Clone)]
pub(crate) struct PartDef {
    pub id: String,
    /// Name of the first node, for settings that address parts by node name.
    pub node_name: String,
    pub node_names: Vec<String>,
    pub deformed: bool,
    pub skinned: bool,
    pub morphing: bool,
    pub strike: bool,
    /// Whether the nodes' extras say the part throws a shadow; false if any node says so.
    pub shadow: Option<bool>,
    /// The hit box the nodes' extras name for the part; empty for none.
    pub box_name: Option<String>,
    /// The layer the nodes' extras name for the part.
    pub layer: Option<String>,
    pub prims: Vec<PrimRef>,
    pub vertex_count: usize,
    /// Vertex indices into the part's concatenated vertex list, three per triangle.
    pub triangles: Vec<u32>,
    pub tri_material: Vec<Option<usize>>,
    pub tri_colour: Vec<[u8; 3]>,
    pub tri_area: Vec<f64>,
}

/// A parsed glTF model, ready to pose and render.
#[derive(Debug, Clone)]
pub struct Model {
    pub(crate) name: String,
    pub(crate) nodes: Vec<Node>,
    /// Nodes of the default scene, parents before children.
    pub(crate) order: Vec<usize>,
    pub(crate) meshes: Vec<MeshData>,
    pub(crate) skins: Vec<Skin>,
    pub(crate) materials: Vec<Material>,
    pub(crate) clips: Vec<Clip>,
    pub(crate) parts: Vec<PartDef>,
    /// Points the model names in its nodes' extras, by name: the node they follow.
    pub(crate) points: BTreeMap<String, usize>,
    pub(crate) warnings: Vec<String>,
}

/// The node transforms of one pose, and what follows from them.
pub(crate) struct Pose {
    pub translation: Vec<[f64; 3]>,
    pub rotation: Vec<[f64; 4]>,
    pub scale: Vec<[f64; 3]>,
    pub weights: Vec<Vec<f64>>,
    pub world: Vec<Mat4>,
    /// Per skin and joint: the joint's world matrix times its inverse bind matrix.
    pub joint_matrices: Vec<Vec<Mat4>>,
}

/// The node whose travel over the ground "in place" removes, and where it starts.
pub(crate) struct Motion {
    pub node: usize,
    pub start: [f64; 3],
}

impl Model {
    /// Parses a binary glTF (`.glb`).
    pub fn from_glb(bytes: &[u8]) -> Result<Model, ModelError> {
        let (json, bin) = split_glb(bytes)?;
        Self::build(Document::parse(json, bin, &|_| None)?)
    }

    /// Parses glTF JSON; `resolve(uri)` returns the bytes of an external buffer or image.
    pub fn from_gltf(
        json: &[u8],
        resolve: &dyn Fn(&str) -> Option<Vec<u8>>,
    ) -> Result<Model, ModelError> {
        Self::build_with(Document::parse(json, None, resolve)?, resolve)
    }

    /// Sets the name used for output file names and the sidecar.
    pub fn with_name(mut self, name: &str) -> Model {
        self.name = name.to_owned();
        self
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Notes about parts of the file that could not be read (for example a texture).
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    /// Names of the animation clips that move something.
    pub fn clip_names(&self) -> Vec<&str> {
        self.clips.iter().map(|c| c.name.as_str()).collect()
    }

    fn build(doc: Document) -> Result<Model, ModelError> {
        Self::build_with(doc, &|_| None)
    }

    fn build_with(
        doc: Document,
        resolve: &dyn Fn(&str) -> Option<Vec<u8>>,
    ) -> Result<Model, ModelError> {
        let root = &doc.root;
        let mut warnings = Vec::new();

        let mut nodes: Vec<Node> = root
            .nodes
            .iter()
            .map(|def| {
                let (t, r, s) = match &def.matrix {
                    Some(m) if m.len() == 16 => {
                        let mut row_major = [0.0; 16];
                        for r in 0..4 {
                            for c in 0..4 {
                                row_major[r * 4 + c] = m[c * 4 + r];
                            }
                        }
                        math::decompose(&row_major)
                    }
                    _ => (
                        def.translation.unwrap_or([0.0; 3]),
                        math::normalize_quat(def.rotation.unwrap_or([0.0, 0.0, 0.0, 1.0])),
                        def.scale.unwrap_or([1.0; 3]),
                    ),
                };
                let strike = def
                    .extras
                    .as_ref()
                    .and_then(|e| e.get("voxelsplat"))
                    .and_then(|v| v.get("strike"))
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let shadow = match def
                    .extras
                    .as_ref()
                    .and_then(|e| e.get("voxelsplat"))
                    .and_then(|v| v.get("shadow"))
                {
                    None => None,
                    Some(serde_json::Value::Bool(b)) => Some(*b),
                    Some(other) => {
                        warnings.push(format!(
                            "node {}: voxelsplat.shadow must be true or false, not {}",
                            def.name
                                .as_deref()
                                .map_or_else(|| "(unnamed)".to_owned(), |n| format!("{n:?}")),
                            value_kind(other)
                        ));
                        None
                    }
                };
                let (point, box_name) = game_names(
                    def.name.as_deref(),
                    def.extras.as_ref().and_then(|e| e.get("voxelsplat")),
                    &mut warnings,
                );
                let layer = layer_name(
                    def.name.as_deref(),
                    def.extras.as_ref().and_then(|e| e.get("voxelsplat")),
                    &mut warnings,
                );
                Node {
                    name: def.name.clone(),
                    parent: None,
                    children: def.children.clone(),
                    mesh: def.mesh,
                    skin: def.skin,
                    translation: t,
                    rotation: r,
                    scale: s,
                    weights: def.weights.clone().unwrap_or_default(),
                    strike,
                    shadow,
                    point,
                    box_name,
                    layer,
                }
            })
            .collect();
        for i in 0..nodes.len() {
            for c in nodes[i].children.clone() {
                let child = nodes.get_mut(c).ok_or_else(|| {
                    format_err(format!("node {i} lists a child {c} that does not exist"))
                })?;
                if child.parent.is_some() {
                    return Err(format_err(format!("node {c} has two parents")));
                }
                child.parent = Some(i);
            }
        }

        // The default scene's nodes, depth first, parents before children.
        let roots: Vec<usize> = if root.scenes.is_empty() {
            (0..nodes.len())
                .filter(|&i| nodes[i].parent.is_none())
                .collect()
        } else {
            let index = root.scene.unwrap_or(0);
            root.scenes
                .get(index)
                .ok_or_else(|| format_err(format!("scene {index} does not exist")))?
                .nodes
                .clone()
        };
        let mut order = Vec::new();
        let mut seen = BTreeSet::new();
        let mut stack: Vec<usize> = roots.iter().rev().copied().collect();
        while let Some(n) = stack.pop() {
            if n >= nodes.len() {
                return Err(format_err(format!("scene refers to missing node {n}")));
            }
            if !seen.insert(n) {
                return Err(format_err(format!(
                    "node {n} is reached twice (a cycle or shared node)"
                )));
            }
            order.push(n);
            stack.extend(nodes[n].children.iter().rev());
        }
        let mut points: BTreeMap<String, usize> = BTreeMap::new();
        for &n in &order {
            let Some(name) = &nodes[n].point else {
                continue;
            };
            match points.get(name) {
                Some(&first) => warnings.push(format!(
                    "point {name:?} is also given by node {}, which comes later; the first, {}, counts",
                    node_label(&nodes[n].name, n),
                    node_label(&nodes[first].name, first)
                )),
                None => {
                    points.insert(name.clone(), n);
                }
            }
        }

        // Materials and their textures.
        let mut images: BTreeMap<usize, Option<Arc<Texels>>> = BTreeMap::new();
        let mut materials = Vec::with_capacity(root.materials.len());
        for (i, def) in root.materials.iter().enumerate() {
            let pbr = def.pbr_metallic_roughness.clone().unwrap_or_default();
            let factor = pbr.base_color_factor.unwrap_or([1.0; 4]);
            let mut material = Material {
                name: def.name.clone().unwrap_or_else(|| format!("material_{i}")),
                base: [factor[0], factor[1], factor[2]],
                texture: None,
                texture_failed: false,
            };
            if let Some(reference) = &pbr.base_color_texture {
                let source = root.textures.get(reference.index).and_then(|t| t.source);
                let image = match source {
                    Some(s) => {
                        if let std::collections::btree_map::Entry::Vacant(slot) = images.entry(s) {
                            let loaded = load_image(&doc, s, resolve);
                            if let Err(message) = &loaded {
                                warnings.push(format!(
                                    "could not read texture image {s} of material {:?}: {message}; its colour comes from the material alone",
                                    material.name
                                ));
                            }
                            slot.insert(loaded.ok().map(Arc::new));
                        }
                        images[&s].clone()
                    }
                    None => None,
                };
                match image {
                    Some(image) => {
                        let sampler = root
                            .textures
                            .get(reference.index)
                            .and_then(|t| t.sampler)
                            .and_then(|s| root.samplers.get(s));
                        material.texture = Some(Texture {
                            image,
                            uv_set: reference.tex_coord,
                            wrap_s: sampler.and_then(|s| s.wrap_s).unwrap_or(10497),
                            wrap_t: sampler.and_then(|s| s.wrap_t).unwrap_or(10497),
                        });
                    }
                    None => material.texture_failed = true,
                }
            }
            materials.push(material);
        }

        // Skins.
        let mut skins = Vec::new();
        for def in &root.skins {
            let inverse_bind = match def.inverse_bind_matrices {
                Some(a) => {
                    let acc = doc.accessor(a)?;
                    if acc.components != 16 || acc.count < def.joints.len() {
                        return Err(format_err(
                            "a skin's inverse bind matrices do not match its joints",
                        ));
                    }
                    (0..def.joints.len())
                        .map(|j| {
                            let col = &acc.data[j * 16..j * 16 + 16];
                            let mut m = [0.0; 16];
                            for r in 0..4 {
                                for c in 0..4 {
                                    m[r * 4 + c] = col[c * 4 + r];
                                }
                            }
                            m
                        })
                        .collect()
                }
                None => vec![IDENTITY; def.joints.len()],
            };
            if def.joints.iter().any(|&j| j >= nodes.len()) {
                return Err(format_err("a skin lists a joint that does not exist"));
            }
            skins.push(Skin {
                joints: def.joints.clone(),
                inverse_bind,
            });
        }

        // Meshes.
        let mut meshes = Vec::with_capacity(root.meshes.len());
        for def in &root.meshes {
            let mut primitives = Vec::new();
            for prim in &def.primitives {
                if let Some(p) = read_primitive(&doc, root, prim, &materials)? {
                    primitives.push(p);
                }
            }
            meshes.push(MeshData {
                name: def.name.clone(),
                primitives,
                weights: def.weights.clone().unwrap_or_default(),
            });
        }

        // Clips; those that move nothing are left out.
        let mut clips = Vec::new();
        for (i, def) in root.animations.iter().enumerate() {
            let mut channels = Vec::new();
            let mut duration: f64 = 0.0;
            for channel in &def.channels {
                let Some(node) = channel.target.node else {
                    continue;
                };
                let path = match channel.target.path.as_str() {
                    "translation" => Path::Translation,
                    "rotation" => Path::Rotation,
                    "scale" => Path::Scale,
                    "weights" => Path::Weights,
                    _ => continue,
                };
                if node >= nodes.len() {
                    return Err(format_err(format!(
                        "animation {i} targets a node that does not exist"
                    )));
                }
                let sampler = def.samplers.get(channel.sampler).ok_or_else(|| {
                    format_err(format!("animation {i} uses a sampler that does not exist"))
                })?;
                let interpolation = match sampler.interpolation.as_deref() {
                    None | Some("LINEAR") => Interpolation::Linear,
                    Some("STEP") => Interpolation::Step,
                    Some("CUBICSPLINE") => Interpolation::CubicSpline,
                    Some(other) => {
                        return Err(format_err(format!("unknown interpolation {other:?}")));
                    }
                };
                let times = doc.accessor(sampler.input)?;
                let values = doc.accessor(sampler.output)?;
                if times.count == 0 {
                    continue;
                }
                let parts = if interpolation == Interpolation::CubicSpline {
                    3
                } else {
                    1
                };
                let width = match path {
                    Path::Translation | Path::Scale => 3,
                    Path::Rotation => 4,
                    Path::Weights => values.data.len() / (times.count * parts),
                };
                if width == 0 || values.data.len() != times.count * parts * width {
                    return Err(format_err(format!(
                        "animation {i}: a channel has {} keyframes but {} values",
                        times.count,
                        values.data.len()
                    )));
                }
                if let Some(end) = times.data.last() {
                    duration = duration.max(*end);
                }
                channels.push(Channel {
                    node,
                    path,
                    interpolation,
                    times: times.data,
                    values: values.data,
                    width,
                });
            }
            if duration > 0.0 && !channels.is_empty() {
                let name = def
                    .name
                    .clone()
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| format!("Animation {}", i + 1));
                let events = clip_events(&name, def.extras.as_ref(), &mut warnings);
                clips.push(Clip {
                    name,
                    duration,
                    channels,
                    events,
                });
            }
        }

        let mut model = Model {
            name: "model".to_owned(),
            nodes,
            order,
            meshes,
            skins,
            materials,
            clips,
            parts: Vec::new(),
            points,
            warnings,
        };
        model.group_parts(&|node| node.layer.clone());
        model.colour_triangles();
        Ok(model)
    }

    /// The model with its parts gathered anew for the layers the settings give to nodes by
    /// name, so that nodes in different layers are different parts even where they sit at
    /// the same place. `None` when that changes no part.
    pub(crate) fn split_by_layer(
        &self,
        settings: &crate::settings::ModelSettings,
    ) -> Option<Model> {
        if settings.parts.values().all(|p| p.layer.is_none()) {
            return None;
        }
        let mut split = self.clone();
        split.group_parts(&|node| {
            let own = node.name.as_ref().and_then(|n| settings.parts.get(n));
            match own.and_then(|p| p.layer.clone()) {
                Some(layer) => Some(layer).filter(|l| !l.is_empty()),
                None => node.layer.clone(),
            }
        });
        let nodes = |model: &Model| -> Vec<Vec<usize>> {
            let of = |part: &PartDef| part.prims.iter().map(|p| p.node).collect();
            model.parts.iter().map(of).collect()
        };
        if nodes(&split) == nodes(self) {
            return None;
        }
        split.colour_triangles();
        Some(split)
    }

    fn is_joint(&self) -> Vec<bool> {
        let mut joint = vec![false; self.nodes.len()];
        for skin in &self.skins {
            for &j in &skin.joints {
                joint[j] = true;
            }
        }
        joint
    }

    /// Gathers meshes into parts, in scene order. Nodes of different layers stay apart.
    fn group_parts(&mut self, layer_of: &dyn Fn(&Node) -> Option<String>) {
        let animated: BTreeSet<usize> = self
            .clips
            .iter()
            .flat_map(|c| c.channels.iter().map(|ch| ch.node))
            .collect();
        let joint = self.is_joint();

        #[derive(PartialEq, Eq, PartialOrd, Ord)]
        enum Key {
            /// Rigid single-primitive nodes: parent and local matrix.
            Place(Option<usize>, Vec<u64>),
            /// Skeleton: the top joint of the chain.
            Body(usize),
            /// Morphing meshes: their parent.
            Parent(Option<usize>),
            Own(usize),
        }

        let mut groups: Vec<(bool, Vec<usize>)> = Vec::new();
        let mut by_key: BTreeMap<(Key, Option<String>), usize> = BTreeMap::new();
        for &n in &self.order {
            let node = &self.nodes[n];
            let Some(mesh_index) = node.mesh else {
                continue;
            };
            let mesh = &self.meshes[mesh_index];
            if mesh.primitives.is_empty() {
                continue;
            }
            let skinned =
                node.skin.is_some() && mesh.primitives.iter().any(|p| !p.joints.is_empty());
            let morphing = mesh.primitives.iter().any(|p| !p.morphs.is_empty());
            let deformed = skinned || morphing;
            let single = mesh.primitives.len() == 1;
            let key = if skinned {
                let skin = &self.skins[node.skin.unwrap()];
                match skin.joints.first() {
                    Some(&first) => {
                        let mut top = first;
                        while let Some(p) = self.nodes[top].parent {
                            if !joint[p] {
                                break;
                            }
                            top = p;
                        }
                        Key::Body(top)
                    }
                    None => Key::Own(n),
                }
            } else if morphing {
                if single {
                    Key::Parent(node.parent)
                } else {
                    Key::Own(n)
                }
            } else if single && !animated.contains(&n) {
                let local = math::from_trs(node.translation, node.rotation, node.scale);
                Key::Place(node.parent, local.iter().map(|v| v.to_bits()).collect())
            } else {
                Key::Own(n)
            };
            let key = (key, layer_of(node));
            match by_key.get(&key) {
                Some(&g) => groups[g].1.push(n),
                None => {
                    by_key.insert(key, groups.len());
                    groups.push((deformed, vec![n]));
                }
            }
        }

        let mut ids = BTreeSet::new();
        let mut parts = Vec::new();
        for (deformed, members) in groups {
            let first = members[0];
            let label = |n: usize| -> String {
                let node = &self.nodes[n];
                node.name
                    .clone()
                    .filter(|s| !s.is_empty())
                    .or_else(|| node.mesh.and_then(|m| self.meshes[m].name.clone()))
                    .unwrap_or_default()
            };
            let mut name = label(first);
            if members.len() > 1 {
                let parent = self.nodes[first].parent;
                if members.iter().all(|&m| self.nodes[m].parent == parent) {
                    if let Some(p) = parent {
                        if let Some(pn) = self.nodes[p].name.clone().filter(|s| !s.is_empty()) {
                            name = pn;
                        }
                    }
                }
            }
            let base = stable_id(&name);
            let mut id = base.clone();
            let mut n = 2;
            while !ids.insert(id.clone()) {
                id = format!("{base}_{n}");
                n += 1;
            }
            let mut prims = Vec::new();
            let mut offset = 0;
            let mut triangles = Vec::new();
            let mut tri_material = Vec::new();
            let (mut skinned, mut morphing) = (false, false);
            for &m in &members {
                let node = &self.nodes[m];
                let mesh_index = node.mesh.unwrap();
                for (pi, prim) in self.meshes[mesh_index].primitives.iter().enumerate() {
                    skinned |= node.skin.is_some() && !prim.joints.is_empty();
                    morphing |= !prim.morphs.is_empty();
                    for &t in &prim.triangles {
                        triangles.push(t + offset as u32);
                    }
                    tri_material
                        .extend(std::iter::repeat_n(prim.material, prim.triangles.len() / 3));
                    prims.push(PrimRef {
                        node: m,
                        mesh: mesh_index,
                        primitive: pi,
                        offset,
                    });
                    offset += prim.positions.len() / 3;
                }
            }
            let node_names: Vec<String> = members
                .iter()
                .filter_map(|&m| self.nodes[m].name.clone())
                .collect();
            let strike = members.iter().any(|&m| self.nodes[m].strike);
            let shadow = members.iter().filter_map(|&m| self.nodes[m].shadow).min();
            let box_name = members.iter().find_map(|&m| self.nodes[m].box_name.clone());
            let layer = members.iter().find_map(|&m| self.nodes[m].layer.clone());
            parts.push(PartDef {
                id,
                node_name: self.nodes[first].name.clone().unwrap_or_default(),
                node_names,
                deformed,
                skinned,
                morphing,
                strike,
                shadow,
                box_name,
                layer,
                prims,
                vertex_count: offset,
                triangles,
                tri_material,
                tri_colour: Vec::new(),
                tri_area: Vec::new(),
            });
        }
        self.parts = parts;
    }

    /// Per-triangle sRGB colours and rest-pose areas of every part.
    fn colour_triangles(&mut self) {
        let rest = self.rest_pose();
        let mut parts = std::mem::take(&mut self.parts);
        for part in &mut parts {
            let positions = self.part_positions(part, &rest, &IDENTITY);
            let mut colours = Vec::with_capacity(part.triangles.len() / 3);
            let mut areas = Vec::with_capacity(part.triangles.len() / 3);
            let mut at = 0;
            for prim_ref in &part.prims {
                let prim = &self.meshes[prim_ref.mesh].primitives[prim_ref.primitive];
                for tri in prim.triangles.chunks_exact(3) {
                    let t = at;
                    at += 1;
                    let material = prim.material.and_then(|m| self.materials.get(m));
                    let mut rgb = material.map_or([1.0; 3], |m| m.base);
                    if let (Some(texture), Some(uvs)) =
                        (material.and_then(|m| m.texture.as_ref()), &prim.uvs)
                    {
                        let (mut u, mut v) = (0.0, 0.0);
                        for &i in tri {
                            u += uvs[i as usize * 2] / 3.0;
                            v += uvs[i as usize * 2 + 1] / 3.0;
                        }
                        let texel = texture.sample(u, v);
                        for k in 0..3 {
                            rgb[k] *= texel[k];
                        }
                    }
                    if let Some(vc) = &prim.colours {
                        let mut mean = [0.0; 3];
                        for &i in tri {
                            for k in 0..3 {
                                mean[k] += vc[i as usize * 3 + k] / 3.0;
                            }
                        }
                        for k in 0..3 {
                            rgb[k] *= mean[k];
                        }
                    }
                    colours.push([
                        linear_to_srgb(rgb[0]),
                        linear_to_srgb(rgb[1]),
                        linear_to_srgb(rgb[2]),
                    ]);
                    let p = |k: usize| {
                        let i = part.triangles[t * 3 + k] as usize * 3;
                        [positions[i], positions[i + 1], positions[i + 2]]
                    };
                    let (a, b, c) = (p(0), p(1), p(2));
                    let (u, v) = (
                        [b[0] - a[0], b[1] - a[1], b[2] - a[2]],
                        [c[0] - a[0], c[1] - a[1], c[2] - a[2]],
                    );
                    let cross = [
                        u[1] * v[2] - u[2] * v[1],
                        u[2] * v[0] - u[0] * v[2],
                        u[0] * v[1] - u[1] * v[0],
                    ];
                    areas.push(math::length3(cross) / 2.0);
                }
            }
            part.tri_colour = colours;
            part.tri_area = areas;
        }
        self.parts = parts;
    }

    pub(crate) fn material_name(&self, index: Option<usize>) -> &str {
        match index.and_then(|i| self.materials.get(i)) {
            Some(m) => &m.name,
            None => "default",
        }
    }

    // ------------------------------------------------------------------ posing

    pub(crate) fn rest_pose(&self) -> Pose {
        self.pose(None, 0.0, None)
    }

    /// Poses the model `time` seconds into clip `clip` (`None` for the rest pose).
    pub(crate) fn pose(&self, clip: Option<usize>, time: f64, motion: Option<&Motion>) -> Pose {
        let n = self.nodes.len();
        let mut pose = Pose {
            translation: self.nodes.iter().map(|x| x.translation).collect(),
            rotation: self.nodes.iter().map(|x| x.rotation).collect(),
            scale: self.nodes.iter().map(|x| x.scale).collect(),
            weights: self
                .nodes
                .iter()
                .map(|x| {
                    if !x.weights.is_empty() {
                        x.weights.clone()
                    } else {
                        x.mesh
                            .map(|m| self.meshes[m].weights.clone())
                            .unwrap_or_default()
                    }
                })
                .collect(),
            world: vec![IDENTITY; n],
            joint_matrices: Vec::new(),
        };
        if let Some(c) = clip {
            for channel in &self.clips[c].channels {
                let v = channel.sample(time);
                match channel.path {
                    Path::Translation => pose.translation[channel.node] = [v[0], v[1], v[2]],
                    Path::Rotation => pose.rotation[channel.node] = [v[0], v[1], v[2], v[3]],
                    Path::Scale => pose.scale[channel.node] = [v[0], v[1], v[2]],
                    Path::Weights => pose.weights[channel.node] = v,
                }
            }
        }
        self.update_world(&mut pose);
        if let Some(m) = motion {
            // Keep the height (jumps, bobbing) and drop the travel over the ground.
            let now = [
                pose.world[m.node][3],
                pose.world[m.node][7],
                pose.world[m.node][11],
            ];
            let wanted = [m.start[0], now[1], m.start[2]];
            let local = match self.nodes[m.node].parent {
                Some(p) => math::invert(&pose.world[p])
                    .map_or(wanted, |inv| math::transform_point(&inv, wanted)),
                None => wanted,
            };
            pose.translation[m.node] = local;
            self.update_world(&mut pose);
        }
        pose.joint_matrices = self
            .skins
            .iter()
            .map(|skin| {
                skin.joints
                    .iter()
                    .zip(&skin.inverse_bind)
                    .map(|(&j, ibm)| math::mul(&pose.world[j], ibm))
                    .collect()
            })
            .collect();
        pose
    }

    fn update_world(&self, pose: &mut Pose) {
        for &i in &self.order {
            let local = math::from_trs(pose.translation[i], pose.rotation[i], pose.scale[i]);
            pose.world[i] = match self.nodes[i].parent {
                Some(p) => math::mul(&pose.world[p], &local),
                None => local,
            };
        }
    }

    /// The node a clip moves that sits shallowest in the tree, and its start position.
    pub(crate) fn motion(&self, clip: usize) -> Option<Motion> {
        let depth = |mut n: usize| {
            let mut d = 0;
            while let Some(p) = self.nodes[n].parent {
                d += 1;
                n = p;
            }
            d
        };
        let mut best: Option<(usize, usize)> = None;
        for channel in &self.clips[clip].channels {
            if channel.path != Path::Translation {
                continue;
            }
            let d = depth(channel.node);
            if best.is_none_or(|(_, bd)| d < bd) {
                best = Some((channel.node, d));
            }
        }
        let (node, _) = best?;
        let start = self.pose(Some(clip), 0.0, None);
        Some(Motion {
            node,
            start: [
                start.world[node][3],
                start.world[node][7],
                start.world[node][11],
            ],
        })
    }

    /// A part's vertices in `pose`, through `matrix` from glTF world space.
    pub(crate) fn part_positions(&self, part: &PartDef, pose: &Pose, matrix: &Mat4) -> Vec<f64> {
        let mut out = vec![0.0; part.vertex_count * 3];
        for prim_ref in &part.prims {
            let prim = &self.meshes[prim_ref.mesh].primitives[prim_ref.primitive];
            let node = &self.nodes[prim_ref.node];
            let count = prim.positions.len() / 3;
            let skin = node
                .skin
                .filter(|_| !prim.joints.is_empty())
                .map(|s| &pose.joint_matrices[s]);
            let weights = &pose.weights[prim_ref.node];
            let node_matrix = math::mul(matrix, &pose.world[prim_ref.node]);
            for v in 0..count {
                let mut p = [
                    prim.positions[v * 3],
                    prim.positions[v * 3 + 1],
                    prim.positions[v * 3 + 2],
                ];
                for (target, delta) in prim.morphs.iter().enumerate() {
                    let w = weights.get(target).copied().unwrap_or(0.0);
                    if w != 0.0 {
                        for k in 0..3 {
                            p[k] += w * delta[v * 3 + k];
                        }
                    }
                }
                let world = match skin {
                    Some(joints) => {
                        let mut sum = [0.0; 3];
                        let mut total = 0.0;
                        for k in 0..4 {
                            let w = prim.joint_weights[v][k];
                            if w == 0.0 {
                                continue;
                            }
                            let Some(m) = joints.get(prim.joints[v][k]) else {
                                continue;
                            };
                            let q = math::transform_point(m, p);
                            for a in 0..3 {
                                sum[a] += w * q[a];
                            }
                            total += w;
                        }
                        if total > 0.0 {
                            math::transform_point(matrix, sum)
                        } else {
                            math::transform_point(&node_matrix, p)
                        }
                    }
                    None => math::transform_point(&node_matrix, p),
                };
                let at = (prim_ref.offset + v) * 3;
                out[at..at + 3].copy_from_slice(&world);
            }
        }
        out
    }

    /// A rigid part's vertices in its own space (members share one).
    pub(crate) fn local_positions(&self, part: &PartDef) -> Vec<f64> {
        let mut out = vec![0.0; part.vertex_count * 3];
        for prim_ref in &part.prims {
            let prim = &self.meshes[prim_ref.mesh].primitives[prim_ref.primitive];
            let at = prim_ref.offset * 3;
            out[at..at + prim.positions.len()].copy_from_slice(&prim.positions);
        }
        out
    }
}

fn node_label(name: &Option<String>, index: usize) -> String {
    match name {
        Some(name) => format!("{name:?}"),
        None => format!("number {index}"),
    }
}

fn value_kind(value: &serde_json::Value) -> &'static str {
    use serde_json::Value;
    match value {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(_) => "a number",
        Value::String(_) => "text",
        Value::Array(_) => "a list",
        Value::Object(_) => "an object",
    }
}

/// The point and hit box a node's `voxelsplat` extras name. Values of another kind are
/// left out with a warning.
fn game_names(
    node: Option<&str>,
    extras: Option<&serde_json::Value>,
    warnings: &mut Vec<String>,
) -> (Option<String>, Option<String>) {
    use serde_json::Value;
    let label = node.map_or_else(|| "(unnamed)".to_owned(), |n| format!("{n:?}"));
    let point = match extras.and_then(|e| e.get("point")) {
        None | Some(Value::Bool(false)) => None,
        Some(Value::String(name)) if !name.is_empty() => Some(name.clone()),
        Some(Value::Bool(true)) if node.is_some_and(|n| !n.is_empty()) => node.map(str::to_owned),
        Some(other) => {
            warnings.push(format!(
                "node {label}: voxelsplat.point must be a name, or true for a node with a name, not {}",
                value_kind(other)
            ));
            None
        }
    };
    let box_name = match extras.and_then(|e| e.get("box")) {
        None => None,
        Some(Value::String(name)) => Some(name.clone()),
        Some(other) => {
            warnings.push(format!(
                "node {label}: voxelsplat.box must be text, not {}",
                value_kind(other)
            ));
            None
        }
    };
    (point, box_name)
}

/// The layer a node's `voxelsplat` extras name. A value that is not a usable name is left
/// out with a warning.
fn layer_name(
    node: Option<&str>,
    extras: Option<&serde_json::Value>,
    warnings: &mut Vec<String>,
) -> Option<String> {
    use serde_json::Value;
    let label = node.map_or_else(|| "(unnamed)".to_owned(), |n| format!("{n:?}"));
    match extras.and_then(|e| e.get("layer"))? {
        Value::String(name) if name.is_empty() => None,
        Value::String(name) => match crate::settings::layer_name_problem(name) {
            None => Some(name.clone()),
            Some(problem) => {
                warnings.push(format!(
                    "node {label}: voxelsplat.layer {name:?} {problem}, so it is left out"
                ));
                None
            }
        },
        other => {
            warnings.push(format!(
                "node {label}: voxelsplat.layer must be text, not {}",
                value_kind(other)
            ));
            None
        }
    }
}

/// The events an animation's `voxelsplat` extras name, in seconds. Values of another kind
/// are left out with a warning.
fn clip_events(
    clip: &str,
    extras: Option<&serde_json::Value>,
    warnings: &mut Vec<String>,
) -> BTreeMap<String, f64> {
    let mut events = BTreeMap::new();
    let Some(found) = extras
        .and_then(|e| e.get("voxelsplat"))
        .and_then(|v| v.get("events"))
    else {
        return events;
    };
    let Some(map) = found.as_object() else {
        warnings.push(format!(
            "animation {clip:?}: voxelsplat.events must be an object of names and times, not {}",
            value_kind(found)
        ));
        return events;
    };
    for (name, value) in map {
        match value.as_f64() {
            Some(time) if !name.is_empty() && time.is_finite() => {
                events.insert(name.clone(), time);
            }
            _ => warnings.push(format!(
                "animation {clip:?}: the event {name:?} needs a name and a time in seconds, not {}",
                value_kind(value)
            )),
        }
    }
    events
}

/// A readable, stable part ID, as the Blender extension makes them.
pub fn stable_id(name: &str) -> String {
    let mut out = String::new();
    let mut gap = false;
    for c in name.trim().chars() {
        if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
            if gap && !out.is_empty() {
                out.push('_');
            }
            gap = false;
            out.push(c);
        } else {
            gap = true;
        }
    }
    let trimmed = out.trim_matches(|c| c == '_' || c == '-');
    if trimmed.is_empty() {
        "part".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn load_image(
    doc: &Document,
    index: usize,
    resolve: &dyn Fn(&str) -> Option<Vec<u8>>,
) -> Result<Texels, String> {
    let def = doc
        .root
        .images
        .get(index)
        .ok_or("the image does not exist")?;
    let bytes: Vec<u8> = match (&def.uri, def.buffer_view) {
        (Some(uri), _) => fetch(uri, resolve).map_err(|e| e.to_string())?,
        (None, Some(view)) => doc.view_bytes(view).map_err(|e| e.to_string())?.to_vec(),
        _ => return Err("the image has no data".into()),
    };
    decode_image(&bytes)
}

fn read_primitive(
    doc: &Document,
    root: &Root,
    def: &crate::document::PrimitiveDef,
    materials: &[Material],
) -> Result<Option<Primitive>, ModelError> {
    let mode = def.mode.unwrap_or(4);
    if !(4..=6).contains(&mode) {
        return Ok(None);
    }
    let Some(&position) = def.attributes.get("POSITION") else {
        return Ok(None);
    };
    let positions = doc.accessor(position)?;
    if positions.components != 3 {
        return Err(format_err("POSITION is not a VEC3 accessor"));
    }
    let count = positions.count;
    let indices: Vec<u32> = match def.indices {
        Some(i) => doc.accessor(i)?.data.iter().map(|&v| v as u32).collect(),
        None => (0..count as u32).collect(),
    };
    if let Some(&bad) = indices.iter().find(|&&i| i as usize >= count) {
        return Err(format_err(format!(
            "an index ({bad}) points past the vertices"
        )));
    }
    let mut triangles = Vec::new();
    match mode {
        4 => {
            for t in indices.chunks_exact(3) {
                triangles.extend_from_slice(t);
            }
        }
        5 => {
            for i in 0..indices.len().saturating_sub(2) {
                let (a, b, c) = (indices[i], indices[i + 1], indices[i + 2]);
                if i % 2 == 0 {
                    triangles.extend_from_slice(&[a, b, c]);
                } else {
                    triangles.extend_from_slice(&[b, a, c]);
                }
            }
        }
        _ => {
            for i in 1..indices.len().saturating_sub(1) {
                triangles.extend_from_slice(&[indices[0], indices[i], indices[i + 1]]);
            }
        }
    }

    let material = def.material.filter(|&m| m < root.materials.len());
    let uvs = material
        .and_then(|m| materials.get(m))
        .and_then(|m| m.texture.as_ref())
        .and_then(|t| {
            def.attributes
                .get(&format!("TEXCOORD_{}", t.uv_set))
                .or_else(|| def.attributes.get("TEXCOORD_0"))
        })
        .map(|&a| doc.accessor(a))
        .transpose()?
        .filter(|a| a.components == 2 && a.count == count)
        .map(|a| a.data);
    let colours = def
        .attributes
        .get("COLOR_0")
        .map(|&a| doc.accessor(a))
        .transpose()?
        .filter(|a| a.count == count && (a.components == 3 || a.components == 4))
        .map(|a: Accessor| {
            let mut out = Vec::with_capacity(count * 3);
            for v in 0..count {
                out.extend_from_slice(&a.data[v * a.components..v * a.components + 3]);
            }
            out
        });
    let (mut joints, mut joint_weights) = (Vec::new(), Vec::new());
    if let (Some(&j), Some(&w)) = (
        def.attributes.get("JOINTS_0"),
        def.attributes.get("WEIGHTS_0"),
    ) {
        let (j, w) = (doc.accessor(j)?, doc.accessor(w)?);
        if j.components != 4 || w.components != 4 || j.count != count || w.count != count {
            return Err(format_err(
                "JOINTS_0 and WEIGHTS_0 must be VEC4 accessors with one entry per vertex",
            ));
        }
        for v in 0..count {
            joints.push([0, 1, 2, 3].map(|k| j.data[v * 4 + k] as usize));
            joint_weights.push([0, 1, 2, 3].map(|k| w.data[v * 4 + k]));
        }
    }
    let mut morphs = Vec::new();
    for target in &def.targets {
        let delta = match target.get("POSITION") {
            Some(&a) => {
                let acc = doc.accessor(a)?;
                if acc.components != 3 || acc.count != count {
                    return Err(format_err(
                        "a morph target's POSITION does not match the mesh",
                    ));
                }
                acc.data
            }
            None => vec![0.0; count * 3],
        };
        morphs.push(delta);
    }
    Ok(Some(Primitive {
        positions: positions.data,
        triangles,
        material,
        uvs,
        colours,
        joints,
        joint_weights,
        morphs,
    }))
}
