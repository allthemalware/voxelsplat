//! Fitting a model into the scene and sampling it frame by frame.
//!
//! glTF is Y-up with a model's front facing +Z; voxelsplat is Z-up with the front
//! facing +X and one unit equal to one tile. A rigid part keeps its own vertices and
//! moves by its world transform, so it voxelizes once in its own space and its speckle
//! stays put while it moves. A skinned or morphing part is posed every frame and
//! voxelized in scene space.

use std::collections::BTreeMap;

use voxelsplat_contract::{Grid, Part, Scene, TriMesh};

use crate::error::ModelError;
use crate::math::{self, IDENTITY, Mat4};
use crate::model::{Model, Motion, PartDef, Pose};
use crate::roles::RolePlan;
use crate::settings::{ClipSettings, FitBy, ModelSettings};

/// glTF Y-up axes to voxelsplat Z-up axes: (x, y, z) -> (z, x, y).
const Y_UP_TO_Z_UP: Mat4 = [
    0.0, 0.0, 1.0, 0.0, //
    1.0, 0.0, 0.0, 0.0, //
    0.0, 1.0, 0.0, 0.0, //
    0.0, 0.0, 0.0, 1.0,
];

/// The matrix from glTF world space to scene space, and the size it gives the model.
#[derive(Debug, Clone)]
pub struct Fit {
    pub matrix: Mat4,
    pub scale: f64,
    /// The fitted model's size in tiles.
    pub size: [f64; 3],
    /// Corners of the fitted rest pose.
    pub min: [f64; 3],
    pub max: [f64; 3],
}

impl Model {
    /// Turns the model to face +X, scales its rest pose to `size` tiles along its
    /// longest side (or its height), and stands it centred on the scene origin.
    pub fn fit(&self, settings: &ModelSettings) -> Fit {
        let [c, s] = settings.facing.turn();
        let turn: Mat4 = [
            c, -s, 0.0, 0.0, //
            s, c, 0.0, 0.0, //
            0.0, 0.0, 1.0, 0.0, //
            0.0, 0.0, 0.0, 1.0,
        ];
        let axes = math::mul(&turn, &Y_UP_TO_Z_UP);
        let rest = self.rest_pose();
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for part in &self.parts {
            let p = self.part_positions(part, &rest, &axes);
            for v in p.chunks_exact(3) {
                for k in 0..3 {
                    lo[k] = lo[k].min(v[k]);
                    hi[k] = hi[k].max(v[k]);
                }
            }
        }
        if lo[0] > hi[0] {
            lo = [0.0; 3];
            hi = [1.0; 3];
        }
        let extent = [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]];
        if settings.fit_by == FitBy::Origin {
            let scale = 1.0 / settings.units_per_tile;
            return Fit {
                matrix: math::mul(&math::scaling(scale, scale, scale), &axes),
                scale,
                size: extent.map(|e| e * scale),
                min: lo.map(|v| v * scale),
                max: hi.map(|v| v * scale),
            };
        }
        let measure = match settings.fit_by {
            FitBy::Height => extent[2],
            FitBy::Longest | FitBy::Origin => extent[0].max(extent[1]).max(extent[2]),
        };
        let scale = if measure > 0.0 {
            settings.size / measure
        } else {
            1.0
        };
        let centre = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
        let place = math::translation(-centre[0] * scale, -centre[1] * scale, -lo[2] * scale);
        let matrix = math::mul(
            &math::mul(&place, &math::scaling(scale, scale, scale)),
            &axes,
        );
        let size = [extent[0] * scale, extent[1] * scale, extent[2] * scale];
        Fit {
            matrix,
            scale,
            size,
            min: [-size[0] / 2.0, -size[1] / 2.0, 0.0],
            max: [size[0] / 2.0, size[1] / 2.0, size[2]],
        }
    }
}

/// `A = R * diag(s)` for a matrix without shear; `None` for sheared or degenerate ones.
fn rotation_and_scale(m: &Mat4) -> Option<([[f64; 3]; 3], [f64; 3])> {
    let cols = [math::column(m, 0), math::column(m, 1), math::column(m, 2)];
    let mut scale = cols.map(math::length3);
    let largest = scale.iter().copied().fold(0.0, f64::max);
    if largest.is_nan() || largest <= 0.0 || scale.iter().any(|&s| s <= largest * 1e-9) {
        return None;
    }
    let mut r = [0, 1, 2].map(|i| cols[i].map(|v| v / scale[i]));
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    for i in 0..3 {
        for j in 0..3 {
            let want = if i == j { 1.0 } else { 0.0 };
            if (dot(r[i], r[j]) - want).abs() > 1e-5 {
                return None;
            }
        }
    }
    let det = r[0][0] * (r[1][1] * r[2][2] - r[1][2] * r[2][1])
        - r[1][0] * (r[0][1] * r[2][2] - r[0][2] * r[2][1])
        + r[2][0] * (r[0][1] * r[1][2] - r[0][2] * r[1][1]);
    if det < 0.0 {
        // A mirror: keep the rotation proper and mirror the vertices instead.
        scale[0] = -scale[0];
        r[0] = r[0].map(|v| -v);
    }
    Some((r, scale))
}

/// A rigid mesh baked at one scale (or shear), shared by every frame that uses it.
pub(crate) struct Baked {
    pub part: usize,
    pub empty: bool,
    pub positions: Vec<f32>,
}

struct Bake {
    id: usize,
    scale: Option<[f64; 3]>,
    signature: Option<Vec<u32>>,
}

#[derive(Clone)]
pub(crate) enum MeshSource {
    /// An index into the run's baked meshes.
    Baked(usize),
    /// This frame's own vertices in scene space.
    Deformed(Vec<f32>),
}

#[derive(Clone)]
pub(crate) struct PartFrame {
    /// Row-major, as the contract stores it.
    pub transform: [f32; 16],
    pub mesh: MeshSource,
}

/// One clip sampled into frames, with the roles and fit they were made under.
pub(crate) struct Run {
    pub clip: Option<usize>,
    pub options: ClipSettings,
    pub fit: Fit,
    pub roles: RolePlan,
    pub times: Vec<f64>,
    pub fps: f64,
    pub frames: Vec<Vec<PartFrame>>,
    pub baked: Vec<Baked>,
    /// Named points: their scene-space position in every frame.
    pub points: Vec<(String, Vec<[f64; 3]>)>,
    /// Moments of the clip, in the order of their times.
    pub events: Vec<RunEvent>,
}

/// A named moment of a clip and the frame that shows it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RunEvent {
    pub name: String,
    pub time: f64,
    pub frame: usize,
}

/// A point resolved to the node it follows and its offset in that node's space.
struct PointPlan {
    name: String,
    node: usize,
    offset: [f64; 3],
}

pub(crate) const STILL: &str = "still";

/// Picks a clip by name: `None` in the outer option's error case, `Some(None)` for the
/// still frame.
pub(crate) fn find_clip(model: &Model, name: &str) -> Result<Option<usize>, ModelError> {
    if let Some(i) = model.clips.iter().position(|c| c.name == name) {
        return Ok(Some(i));
    }
    if name == STILL {
        return Ok(None);
    }
    let names: Vec<String> = model
        .clips
        .iter()
        .map(|c| format!("{:?}", c.name))
        .collect();
    Err(ModelError::Settings(format!(
        "the model has no clip {name:?}; its clips are: {}",
        if names.is_empty() {
            "none (use \"still\")".to_owned()
        } else {
            names.join(", ")
        }
    )))
}

/// Sample times of a clip: a loop leaves out the end, which repeats the start.
pub(crate) fn frame_times(duration: f64, options: &ClipSettings) -> (Vec<f64>, f64) {
    let limit = if options.looped {
        options.max_frames
    } else {
        options.max_frames.saturating_sub(1)
    };
    let wanted = libm::floor(duration * f64::from(options.fps) + 0.5);
    let n = (wanted.max(1.0) as usize).min(limit).max(1);
    let count = if options.looped { n } else { n + 1 };
    let times = (0..count).map(|i| i as f64 * duration / n as f64).collect();
    (times, n as f64 / duration)
}

pub(crate) fn sample_run(
    model: &Model,
    settings: &ModelSettings,
    clip_name: &str,
) -> Result<Run, ModelError> {
    let clip = find_clip(model, clip_name)?;
    let options = settings
        .clips
        .iter()
        .find(|c| c.name == clip_name)
        .cloned()
        .unwrap_or_else(|| ClipSettings {
            name: clip_name.to_owned(),
            ..ClipSettings::default()
        });
    let fit = model.fit(settings);
    let roles = crate::roles::plan(model, &settings.roles);
    let (times, fps) = match clip {
        Some(c) => frame_times(model.clips[c].duration, &options),
        None => (vec![0.0], f64::from(options.fps)),
    };
    let motion: Option<Motion> = clip
        .filter(|_| options.in_place)
        .and_then(|c| model.motion(c));

    let plans = point_plans(model, settings)?;
    let events = clip_events(model, clip, clip_name, &options, &times)?;
    let mut points: Vec<(String, Vec<[f64; 3]>)> = plans
        .iter()
        .map(|p| (p.name.clone(), Vec::with_capacity(times.len())))
        .collect();

    let mut bakes: Vec<Vec<Bake>> = model.parts.iter().map(|_| Vec::new()).collect();
    let mut baked: Vec<Baked> = Vec::new();
    let mut frames = Vec::with_capacity(times.len());
    for &time in &times {
        let pose = model.pose(clip, time, motion.as_ref());
        for (plan, (_, track)) in plans.iter().zip(points.iter_mut()) {
            let world = math::mul(&fit.matrix, &pose.world[plan.node]);
            track.push(math::transform_point(&world, plan.offset));
        }
        let mut parts = Vec::with_capacity(model.parts.len());
        for (index, part) in model.parts.iter().enumerate() {
            parts.push(if part.deformed {
                let positions = model
                    .part_positions(part, &pose, &fit.matrix)
                    .into_iter()
                    .map(|v| v as f32)
                    .collect();
                PartFrame {
                    transform: IDENTITY.map(|v| v as f32),
                    mesh: MeshSource::Deformed(positions),
                }
            } else {
                rigid(
                    model,
                    part,
                    index,
                    &pose,
                    &fit,
                    &mut bakes[index],
                    &mut baked,
                )
            });
        }
        frames.push(parts);
    }
    Ok(Run {
        clip,
        options,
        fit,
        roles,
        times,
        fps,
        frames,
        baked,
        points,
        events,
    })
}

/// The points to follow: the model's own, then the settings' on top of them.
fn point_plans(model: &Model, settings: &ModelSettings) -> Result<Vec<PointPlan>, ModelError> {
    let mut wanted: BTreeMap<String, (Option<usize>, String, [f64; 3])> = BTreeMap::new();
    for (name, &node) in &model.points {
        let label = model.nodes[node].name.clone().unwrap_or_default();
        wanted.insert(name.clone(), (Some(node), label, [0.0; 3]));
    }
    for (name, point) in &settings.points {
        match point {
            None => {
                wanted.remove(name);
            }
            Some(p) => {
                wanted.insert(name.clone(), (None, p.node.clone(), p.offset));
            }
        }
    }
    let mut plans = Vec::with_capacity(wanted.len());
    for (name, (node, label, offset)) in wanted {
        let node = match node.or_else(|| model.find_node(&label)) {
            Some(node) => node,
            None => {
                let names = model.node_names();
                let shown: Vec<String> = names.iter().take(30).map(|n| format!("{n:?}")).collect();
                let more = names.len().saturating_sub(30);
                return Err(ModelError::Settings(format!(
                    "the point {name:?} follows the node {label:?}, which the model does not have; its nodes are: {}{}",
                    if shown.is_empty() {
                        "none".to_owned()
                    } else {
                        shown.join(", ")
                    },
                    if more > 0 {
                        format!(" and {more} more")
                    } else {
                        String::new()
                    }
                )));
            }
        };
        plans.push(PointPlan { name, node, offset });
    }
    Ok(plans)
}

/// The clip's events (the model's, then the settings' on top), each with the frame that
/// shows it, in the order of their times.
fn clip_events(
    model: &Model,
    clip: Option<usize>,
    clip_name: &str,
    options: &ClipSettings,
    times: &[f64],
) -> Result<Vec<RunEvent>, ModelError> {
    let mut wanted: BTreeMap<String, f64> = clip
        .map(|c| model.clips[c].events.clone())
        .unwrap_or_default();
    for (name, time) in &options.events {
        match time {
            Some(t) => {
                wanted.insert(name.clone(), *t);
            }
            None => {
                wanted.remove(name);
            }
        }
    }
    let length = clip.map_or(0.0, |c| model.clips[c].duration);
    let mut events = Vec::with_capacity(wanted.len());
    for (name, time) in wanted {
        if !(0.0..=length).contains(&time) {
            return Err(ModelError::Settings(format!(
                "the event {name:?} of the clip {clip_name:?} is at {time} s, which is outside the clip, \
                 which lasts {length} s; use a time from 0 to {length}"
            )));
        }
        let frame = times.iter().rposition(|&t| t <= time + 1e-9).unwrap_or(0);
        events.push(RunEvent { name, time, frame });
    }
    events.sort_by(|a, b| a.time.total_cmp(&b.time).then_with(|| a.name.cmp(&b.name)));
    Ok(events)
}

impl Model {
    /// The first node of the default scene with this name.
    pub(crate) fn find_node(&self, name: &str) -> Option<usize> {
        self.order
            .iter()
            .copied()
            .find(|&i| self.nodes[i].name.as_deref() == Some(name))
    }

    /// Names of the default scene's named nodes, in scene order.
    pub(crate) fn node_names(&self) -> Vec<&str> {
        self.order
            .iter()
            .filter_map(|&i| self.nodes[i].name.as_deref())
            .collect()
    }
}

/// The hit box a part belongs to: the settings' choice, else the model's, else `strike`
/// for a part that strikes and `body` for any other. `None` for no box.
pub(crate) fn part_box(part: &PartDef, settings: &ModelSettings) -> Option<String> {
    let chosen = settings
        .parts
        .get(&part.id)
        .into_iter()
        .chain(part.node_names.iter().filter_map(|n| settings.parts.get(n)))
        .find_map(|p| p.box_name.clone())
        .or_else(|| part.box_name.clone())
        .unwrap_or_else(|| {
            if part_strike(part, settings) {
                "strike".to_owned()
            } else {
                "body".to_owned()
            }
        });
    (!chosen.is_empty()).then_some(chosen)
}

fn rigid(
    model: &Model,
    part: &PartDef,
    index: usize,
    pose: &Pose,
    fit: &Fit,
    bakes: &mut Vec<Bake>,
    store: &mut Vec<Baked>,
) -> PartFrame {
    let world = math::mul(&fit.matrix, &pose.world[part.prims[0].node]);
    let t = [world[3], world[7], world[11]];
    let mut transform = IDENTITY;
    let id;
    if let Some((_, scale)) = rotation_and_scale(&world) {
        // Reuse a known scale when this one differs only by rounding noise.
        let known = bakes.iter().find(|b| {
            b.scale
                .is_some_and(|k| (0..3).all(|i| (k[i] - scale[i]).abs() <= k[i].abs() * 1e-6))
        });
        let (scale, existing) = match known {
            Some(b) => (b.scale.unwrap(), Some(b.id)),
            None => (scale, None),
        };
        // Columns of the rotation, scaled by the bake's scale rather than this one's.
        for c in 0..3 {
            for k in 0..3 {
                transform[k * 4 + c] = world[k * 4 + c] / scale[c];
            }
        }
        transform[3] = t[0];
        transform[7] = t[1];
        transform[11] = t[2];
        id = match existing {
            Some(id) => id,
            None => {
                let local = model.local_positions(part);
                let positions = local
                    .chunks_exact(3)
                    .flat_map(|v| [v[0] * scale[0], v[1] * scale[1], v[2] * scale[2]])
                    .map(|v| v as f32)
                    .collect();
                store.push(Baked {
                    part: index,
                    empty: false,
                    positions,
                });
                bakes.push(Bake {
                    id: store.len() - 1,
                    scale: Some(scale),
                    signature: None,
                });
                store.len() - 1
            }
        };
    } else {
        // Shear, or a scale of zero that hides the part: bake the linear part into the
        // vertices, or give the part no geometry at all.
        let mut linear = world;
        linear[3] = 0.0;
        linear[7] = 0.0;
        linear[11] = 0.0;
        transform[3] = t[0];
        transform[7] = t[1];
        transform[11] = t[2];
        let norms = [0, 1, 2].map(|c| math::length3(math::column(&world, c)));
        let det = math::determinant3(&linear).abs();
        let empty = det.is_nan() || det <= 1e-12 * norms[0] * norms[1] * norms[2];
        let signature: Vec<u32> = if empty {
            Vec::new()
        } else {
            linear.iter().map(|&v| (v as f32).to_bits()).collect()
        };
        let known = bakes
            .iter()
            .find(|b| b.signature.as_ref() == Some(&signature));
        id = match known {
            Some(b) => b.id,
            None => {
                let positions = if empty {
                    Vec::new()
                } else {
                    model
                        .local_positions(part)
                        .chunks_exact(3)
                        .flat_map(|v| math::transform_point(&linear, [v[0], v[1], v[2]]))
                        .map(|v| v as f32)
                        .collect()
                };
                store.push(Baked {
                    part: index,
                    empty,
                    positions,
                });
                bakes.push(Bake {
                    id: store.len() - 1,
                    scale: None,
                    signature: Some(signature),
                });
                store.len() - 1
            }
        };
    }
    PartFrame {
        transform: transform.map(|v| v as f32),
        mesh: MeshSource::Baked(id),
    }
}

impl Run {
    pub(crate) fn mesh_of(&self, part: usize, source: &MeshSource, model: &Model) -> TriMesh {
        let def = &model.parts[part];
        let (positions, empty) = match source {
            MeshSource::Baked(id) => (self.baked[*id].positions.clone(), self.baked[*id].empty),
            MeshSource::Deformed(p) => (p.clone(), false),
        };
        if empty {
            return TriMesh::default();
        }
        let roles = &self.roles.parts[part];
        TriMesh {
            positions,
            triangles: def.triangles.clone(),
            role_table: roles.table.clone(),
            triangle_roles: roles.triangle_roles.clone(),
        }
    }

    /// The scene of one frame. With `meshes` false a rigid part's mesh is left empty
    /// (the caller supplies its voxelization instead).
    pub(crate) fn scene(
        &self,
        model: &Model,
        settings: &ModelSettings,
        frame: usize,
        meshes: bool,
    ) -> Scene {
        let parts = model
            .parts
            .iter()
            .enumerate()
            .map(|(i, def)| {
                let pf = &self.frames[frame][i];
                let mesh = match (&pf.mesh, meshes) {
                    (MeshSource::Baked(_), false) => TriMesh::default(),
                    (source, _) => self.mesh_of(i, source, model),
                };
                Part {
                    id: def.id.clone(),
                    parent_id: None,
                    role: self.roles.parts[i].role.clone(),
                    strike: part_strike(def, settings),
                    transform: pf.transform,
                    mesh,
                }
            })
            .collect();
        Scene {
            format_version: voxelsplat_contract::FORMAT_VERSION.to_owned(),
            grid: grid_of(settings),
            topology_mode: settings.topology,
            parts,
            render: None,
        }
    }
}

pub(crate) fn grid_of(settings: &ModelSettings) -> Grid {
    Grid {
        origin: [0.0; 3],
        voxel_size: (1.0 / f64::from(settings.voxels_per_tile)) as f32,
        seed: settings.seed,
    }
}

/// A part strikes when the settings say so by node name or part ID, or the model's node
/// extras do.
pub(crate) fn part_strike(part: &PartDef, settings: &ModelSettings) -> bool {
    let by_settings = settings
        .parts
        .get(&part.id)
        .into_iter()
        .chain(part.node_names.iter().filter_map(|n| settings.parts.get(n)))
        .any(|p| p.strike);
    by_settings || part.strike
}

/// A part throws a shadow unless the settings (by part ID or node name) or else the model's
/// node extras say it does not.
pub(crate) fn part_casts_shadow(part: &PartDef, settings: &ModelSettings) -> bool {
    let by_settings = settings
        .parts
        .get(&part.id)
        .into_iter()
        .chain(part.node_names.iter().filter_map(|n| settings.parts.get(n)))
        .filter_map(|p| p.shadow)
        .min();
    by_settings.or(part.shadow).unwrap_or(true)
}

/// The layer a part is drawn in: the settings' choice (by part ID, then node name), else
/// the model's. `None` for no layer; an empty name in the settings says that too.
pub(crate) fn part_layer(part: &PartDef, settings: &ModelSettings) -> Option<String> {
    let chosen = settings
        .parts
        .get(&part.id)
        .into_iter()
        .chain(part.node_names.iter().filter_map(|n| settings.parts.get(n)))
        .find_map(|p| p.layer.clone())
        .or_else(|| part.layer.clone())?;
    (!chosen.is_empty()).then_some(chosen)
}

/// The render settings of one view: the settings' own, turned to that view, with the
/// colours of the colour groups added where the settings give none.
pub(crate) fn view_settings(
    settings: &ModelSettings,
    roles: &RolePlan,
    view: u8,
) -> voxelsplat_contract::RenderSettings {
    let mut render = settings.render.clone();
    if settings.directions == 0 {
        render.camera.rotation_steps = view;
    } else {
        render.camera.rotation_steps = 0;
        render.camera.turn = Some(voxelsplat_contract::Turn {
            step: view,
            of: settings.directions,
        });
    }
    for (name, rgb) in &roles.palette {
        render.palette.entry(name.clone()).or_insert(*rgb);
    }
    render
}
