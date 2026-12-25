//! Reading a sheet's JSON file (`docs/sheet.md`), formats 1 and 2.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use crate::{Animation, ExportError};

fn err(message: impl Into<String>) -> ExportError {
    ExportError::new(message)
}

/// One clip of a sheet.
#[derive(Debug, Clone, PartialEq)]
pub struct Clip {
    pub name: String,
    /// Index in `frames` of the first view's first frame.
    pub first: usize,
    /// Frames per view.
    pub frame_count: usize,
    pub fps: f64,
    pub looped: bool,
    /// The clip's events: name and frame within the clip, in the order of the file.
    pub events: Vec<(String, usize)>,
}

/// What the exporters need of a sheet's JSON file.
#[derive(Debug, Clone, PartialEq)]
pub struct Sheet {
    /// The file's name without `.json`; names the written files.
    pub stem: String,
    /// The colour image's name.
    pub image: String,
    /// The normal map's name, if the sheet has one.
    pub normal: Option<String>,
    /// True if the normal map is in screen space, so a 2D light can use it.
    pub normal_screen: bool,
    pub image_size: [u32; 2],
    pub frame_size: [u32; 2],
    /// Pixels between the image's edge and the first cell.
    pub margin: u32,
    /// Pixels between two cells.
    pub spacing: u32,
    /// Where the model's origin lies in a cell.
    pub origin: [f64; 2],
    /// The top left corner of every cell.
    pub frames: Vec<[u32; 2]>,
    pub clips: Vec<Clip>,
    /// The names of the views; one empty name for a sheet without rows.
    pub views: Vec<String>,
    /// Points by name: one `[x, y, z]` for every entry of `frames`.
    pub points: BTreeMap<String, Vec<[f64; 3]>>,
    /// Hit boxes by name: one `[x, y, w, h]` or `None` for every entry of `frames`.
    pub boxes: BTreeMap<String, Vec<Option<[i64; 4]>>>,
    /// The images besides the main one, in the order `companions` gives them: stem, colour
    /// image and normal map.
    extras: Vec<(String, String, Option<String>)>,
}

fn field<'a>(object: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    object.get(key).filter(|v| !v.is_null())
}

fn whole(value: &Value, what: &str) -> Result<u32, ExportError> {
    value
        .as_u64()
        .and_then(|n| u32::try_from(n).ok())
        .ok_or_else(|| err(format!("{what} must be a whole number, not {value}")))
}

fn number(value: &Value, what: &str) -> Result<f64, ExportError> {
    value
        .as_f64()
        .filter(|v| v.is_finite())
        .ok_or_else(|| err(format!("{what} must be a number, not {value}")))
}

fn pair(object: &Map<String, Value>, key: &str) -> Result<Option<[u32; 2]>, ExportError> {
    let Some(value) = field(object, key) else {
        return Ok(None);
    };
    match value.as_array().map(Vec::as_slice) {
        Some([a, b]) => Ok(Some([whole(a, key)?, whole(b, key)?])),
        _ => Err(err(format!("{key} must be [width, height], not {value}"))),
    }
}

fn text(object: &Map<String, Value>, key: &str) -> Result<Option<String>, ExportError> {
    match field(object, key) {
        None => Ok(None),
        Some(Value::String(s)) if !s.is_empty() => Ok(Some(s.clone())),
        Some(other) => Err(err(format!("{key} must be text, not {other}"))),
    }
}

/// The name of a view, as `voxelsplat-model` writes it.
fn view_name(camera: &str, step: u32, of: u32) -> String {
    const ISO: [&str; 8] = [
        "iso_front_right",
        "iso_right",
        "iso_back_right",
        "iso_back",
        "iso_back_left",
        "iso_left",
        "iso_front_left",
        "iso_front",
    ];
    const TILT: [&str; 8] = [
        "tilt_down",
        "tilt_down_right",
        "tilt_right",
        "tilt_up_right",
        "tilt_up",
        "tilt_up_left",
        "tilt_left",
        "tilt_down_left",
    ];
    const FRONT: [&str; 4] = ["front", "right", "back", "left"];
    const SIDE: [&str; 4] = ["right", "back", "left", "front"];
    const TOP: [&str; 4] = ["top", "top_1", "top_2", "top_3"];
    let names: &[&str] = match camera {
        "iso" => &ISO,
        "tilt" => &TILT,
        "front" => &FRONT,
        "side" => &SIDE,
        "top" => &TOP,
        _ => &[],
    };
    let place = u64::from(step) * names.len() as u64;
    if of > 0 && !names.is_empty() && place % u64::from(of) == 0 {
        return names[(place / u64::from(of)) as usize % names.len()].to_owned();
    }
    format!("{camera}_{step}_of_{of}")
}

fn view_names(object: &Map<String, Value>) -> Result<Vec<String>, ExportError> {
    let rows = match field(object, "rows") {
        None => return Ok(vec![String::new()]),
        Some(Value::Array(rows)) if !rows.is_empty() => rows,
        Some(other) => return Err(err(format!("rows must list the views, not {other}"))),
    };
    let mut names = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        let Value::Object(row) = row else {
            return Err(err(format!("rows[{index}] must be an object")));
        };
        if let Some(name) = text(row, "name")? {
            names.push(name);
            continue;
        }
        let camera = text(row, "camera")?;
        let steps = match field(row, "rotation_steps") {
            Some(v) => whole(v, "rotation_steps")?,
            None => 0,
        };
        let turn = field(row, "turn").and_then(Value::as_object);
        let name = match (camera, turn) {
            (Some(camera), Some(turn)) => {
                let step = turn.get("step").and_then(Value::as_u64).unwrap_or(0);
                let of = turn.get("of").and_then(Value::as_u64).unwrap_or(4);
                view_name(&camera, step as u32, of as u32)
            }
            (Some(camera), None) => view_name(&camera, steps % 4, 4),
            (None, _) => format!("view_{index}"),
        };
        names.push(name);
    }
    Ok(names)
}

fn read_events(
    clip: &Map<String, Value>,
    place: &str,
    frame_count: usize,
) -> Result<Vec<(String, usize)>, ExportError> {
    let list = match field(clip, "events") {
        None => return Ok(Vec::new()),
        Some(Value::Array(list)) => list,
        Some(other) => {
            return Err(err(format!("{place}.events must be a list, not {other}")));
        }
    };
    let mut events = Vec::new();
    for (index, event) in list.iter().enumerate() {
        let name = event
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| err(format!("{place}.events[{index}].name must be text")))?;
        let frame = event
            .get("frame")
            .ok_or_else(|| err(format!("event {name:?} of {place} has no frame")))
            .and_then(|v| whole(v, &format!("the frame of event {name:?} of {place}")))?
            as usize;
        if frame >= frame_count {
            return Err(err(format!(
                "the frame {frame} of event {name:?} of {place} is not below the clip's frame_count {frame_count}"
            )));
        }
        events.push((name.to_owned(), frame));
    }
    Ok(events)
}

type Points = BTreeMap<String, Vec<[f64; 3]>>;
type Boxes = BTreeMap<String, Vec<Option<[i64; 4]>>>;

fn read_lists<T>(
    object: &Map<String, Value>,
    key: &str,
    frames: usize,
    entry: impl Fn(&Value, &str) -> Result<T, ExportError>,
) -> Result<BTreeMap<String, Vec<T>>, ExportError> {
    let mut out = BTreeMap::new();
    let map = match field(object, key) {
        None => return Ok(out),
        Some(Value::Object(map)) => map,
        Some(other) => return Err(err(format!("{key} must be an object, not {other}"))),
    };
    for (name, list) in map {
        let Value::Array(list) = list else {
            return Err(err(format!("{key} {name:?} must be a list, not {list}")));
        };
        if list.len() != frames {
            return Err(err(format!(
                "{key} {name:?} has {} entries, but the sheet has {frames} frames",
                list.len()
            )));
        }
        let mut entries = Vec::with_capacity(frames);
        for (i, v) in list.iter().enumerate() {
            entries.push(entry(v, &format!("{key} {name:?} entry {i}"))?);
        }
        out.insert(name.clone(), entries);
    }
    Ok(out)
}

fn read_points(object: &Map<String, Value>, frames: usize) -> Result<Points, ExportError> {
    read_lists(object, "points", frames, |v, what| {
        match v.as_array().map(Vec::as_slice) {
            Some([x, y, z]) => Ok([number(x, what)?, number(y, what)?, number(z, what)?]),
            _ => Err(err(format!("{what} must be [x, y, z], not {v}"))),
        }
    })
}

fn read_boxes(object: &Map<String, Value>, frames: usize) -> Result<Boxes, ExportError> {
    read_lists(object, "boxes", frames, |v, what| {
        if v.is_null() {
            return Ok(None);
        }
        let bad = || {
            err(format!(
                "{what} must be null or four whole numbers [x, y, width, height], not {v}"
            ))
        };
        match v.as_array().map(Vec::as_slice) {
            Some([x, y, w, h]) => {
                let n = |v: &Value| v.as_i64().ok_or_else(bad);
                Ok(Some([n(x)?, n(y)?, n(w)?, n(h)?]))
            }
            _ => Err(bad()),
        }
    })
}

fn read_clips(
    object: &Map<String, Value>,
    stem: &str,
    views: usize,
) -> Result<Vec<Clip>, ExportError> {
    let clip = |value: &Value, index: usize, name: String, first: usize| {
        let place = format!("clips[{index}]");
        let Value::Object(o) = value else {
            return Err(err(format!("{place} must be an object")));
        };
        let frame_count = o
            .get("frame_count")
            .ok_or_else(|| err(format!("{place}.frame_count is missing")))
            .and_then(|v| whole(v, &format!("{place}.frame_count")))?;
        if frame_count == 0 {
            return Err(err(format!("{place}.frame_count must be at least 1")));
        }
        let fps = number(
            o.get("fps")
                .ok_or_else(|| err(format!("{place}.fps is missing")))?,
            &format!("{place}.fps"),
        )?;
        if fps <= 0.0 {
            return Err(err(format!("{place}.fps must be above 0, not {fps}")));
        }
        let first = match o.get("first") {
            Some(v) => whole(v, &format!("{place}.first"))? as usize,
            None => first,
        };
        let looped = match o.get("loop") {
            None | Some(Value::Null) => true,
            Some(Value::Bool(b)) => *b,
            Some(other) => {
                return Err(err(format!(
                    "{place}.loop must be true or false, not {other}"
                )));
            }
        };
        let events = read_events(o, &place, frame_count as usize)?;
        Ok(Clip {
            name,
            first,
            frame_count: frame_count as usize,
            fps,
            looped,
            events,
        })
    };
    match field(object, "clips") {
        Some(Value::Array(list)) if !list.is_empty() => {
            let mut clips = Vec::new();
            let mut first = 0;
            for (index, value) in list.iter().enumerate() {
                let name = value
                    .get("name")
                    .and_then(Value::as_str)
                    .filter(|n| !n.is_empty())
                    .ok_or_else(|| err(format!("clips[{index}].name must be text")))?
                    .to_owned();
                let made = clip(value, index, name, first)?;
                first = made.first + views * made.frame_count;
                clips.push(made);
            }
            Ok(clips)
        }
        Some(other) => Err(err(format!(
            "clips must list at least one clip, not {other}"
        ))),
        None => {
            // Format 1: one clip, described at the top.
            let mut top = Map::new();
            for key in ["frame_count", "fps", "loop"] {
                if let Some(v) = object.get(key) {
                    top.insert(key.to_owned(), v.clone());
                }
            }
            let name = text(object, "animation")?.unwrap_or_else(|| stem.to_owned());
            Ok(vec![clip(&Value::Object(top), 0, name, 0).map_err(
                |e| err(e.to_string().replace("clips[0].", "")),
            )?])
        }
    }
}

fn read_frames(
    object: &Map<String, Value>,
    clips: &[Clip],
    views: usize,
    frame_size: [u32; 2],
) -> Result<Vec<[u32; 2]>, ExportError> {
    match field(object, "frames") {
        Some(Value::Array(list)) => list
            .iter()
            .enumerate()
            .map(|(i, f)| {
                let at = |key: &str| {
                    f.get(key)
                        .ok_or_else(|| err(format!("frames[{i}].{key} is missing")))
                        .and_then(|v| whole(v, &format!("frames[{i}].{key}")))
                };
                Ok([at("x")?, at("y")?])
            })
            .collect(),
        Some(other) => Err(err(format!("frames must be a list, not {other}"))),
        None if field(object, "clips").is_some() => {
            Err(err("frames is missing, but the sheet has clips"))
        }
        None => {
            // Format 1: the views one below the other, each wrapping at `columns`.
            let count = clips[0].frame_count as u64;
            let columns = match field(object, "columns") {
                Some(v) => u64::from(whole(v, "columns")?),
                None => count,
            };
            if columns == 0 {
                return Err(err("columns must be at least 1"));
            }
            let lines = count.div_ceil(columns);
            let mut frames = Vec::new();
            for view in 0..views as u64 {
                for f in 0..count {
                    let x = (f % columns) * u64::from(frame_size[0]);
                    let y = (view * lines + f / columns) * u64::from(frame_size[1]);
                    match (u32::try_from(x), u32::try_from(y)) {
                        (Ok(x), Ok(y)) => frames.push([x, y]),
                        _ => return Err(err("the frames lie too far out to be an image")),
                    }
                }
            }
            Ok(frames)
        }
    }
}

type Extras = Vec<(String, String, Option<String>)>;

fn read_extras(
    o: &Map<String, Value>,
    files: Option<&Map<String, Value>>,
    stem: &str,
) -> Result<Extras, ExportError> {
    let mut out: Extras = Vec::new();
    if let Some(files) = files {
        if let Some(image) = text(files, "shadow")? {
            out.push((format!("{stem}_shadow"), image, None));
        }
    }
    let layers = match field(o, "layers") {
        None => return Ok(out),
        Some(Value::Object(layers)) => layers,
        Some(other) => {
            return Err(err(format!("layers must be an object, not {other}")));
        }
    };
    let mut names: Vec<&String> = layers.keys().collect();
    names.sort();
    for name in names {
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return Err(err(format!(
                "layers: the name {name:?} must consist of letters, digits and -"
            )));
        }
        let Value::Object(images) = &layers[name] else {
            return Err(err(format!(
                "layers.{name} must be an object, not {}",
                layers[name]
            )));
        };
        let wrap = |e: ExportError| err(format!("layers.{name}: {e}"));
        let colour = text(images, "color")
            .map_err(wrap)?
            .ok_or_else(|| err(format!("layers.{name}.color is missing")))?;
        let normal = text(images, "normal").map_err(wrap)?;
        let shadow = text(images, "shadow").map_err(wrap)?;
        out.push((format!("{stem}_{name}"), colour, normal));
        if let Some(shadow) = shadow {
            out.push((format!("{stem}_{name}_shadow"), shadow, None));
        }
    }
    Ok(out)
}

impl Sheet {
    /// Reads a sheet's JSON. `stem` is the file's name without `.json`: it names the written
    /// files, the clip of a sheet that has none and the image of one that names none.
    pub fn from_json(text_in: &str, stem: &str) -> Result<Sheet, ExportError> {
        let value: Value =
            serde_json::from_str(text_in).map_err(|e| err(format!("not valid JSON: {e}")))?;
        let Value::Object(o) = value else {
            return Err(err("the sheet file must hold a JSON object"));
        };
        match field(&o, "format") {
            None => {}
            Some(v) if matches!(v.as_u64(), Some(1 | 2)) => {}
            Some(v) => {
                return Err(err(format!(
                    "format {v} is not supported (this reads sheets of format 1 and 2)"
                )));
            }
        }
        let frame_size = pair(&o, "frame_size")?.ok_or_else(|| err("frame_size is missing"))?;
        if frame_size.contains(&0) {
            return Err(err(format!(
                "frame_size must be at least 1 x 1, not {} x {}",
                frame_size[0], frame_size[1]
            )));
        }
        let origin = match field(&o, "origin")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
        {
            Some([x, y]) => [number(x, "origin")?, number(y, "origin")?],
            _ => return Err(err("origin must be [x, y]")),
        };

        let files = match field(&o, "files") {
            None => None,
            Some(Value::Object(files)) => Some(files),
            Some(other) => return Err(err(format!("files must be an object, not {other}"))),
        };
        let image = match files {
            None => format!("{stem}.png"),
            Some(files) => text(files, "color")?
                .ok_or_else(|| err("files.color is missing: the sheet names no colour image"))?,
        };
        let normal = match files {
            Some(files) => text(files, "normal")?,
            None => None,
        };
        let normal_screen = match text(&o, "normal_space")?.as_deref() {
            None | Some("world") => false,
            Some("screen") => true,
            Some(other) => {
                return Err(err(format!(
                    "normal_space must be \"world\" or \"screen\", not {other:?}"
                )));
            }
        };

        let margin = match field(&o, "margin") {
            Some(v) => whole(v, "margin")?,
            None => 0,
        };
        let spacing = match field(&o, "spacing") {
            Some(v) => whole(v, "spacing")?,
            None => 0,
        };
        let views = view_names(&o)?;
        let clips = read_clips(&o, stem, views.len())?;
        let frames = read_frames(&o, &clips, views.len(), frame_size)?;
        let image_size = match pair(&o, "image_size")? {
            Some(size) => size,
            None => {
                let far = |axis: usize| {
                    frames
                        .iter()
                        .map(|f| f[axis].saturating_add(frame_size[axis]))
                        .max()
                        .unwrap_or(0)
                };
                [far(0), far(1)]
            }
        };

        for (index, clip) in clips.iter().enumerate() {
            let end = clip.first + views.len() * clip.frame_count;
            if end > frames.len() {
                return Err(err(format!(
                    "clips[{index}] ({}) needs frames {} to {}, but the sheet lists only {} frames",
                    clip.name,
                    clip.first,
                    end - 1,
                    frames.len()
                )));
            }
        }
        for (index, frame) in frames.iter().enumerate() {
            let fits = |axis: usize| {
                u64::from(frame[axis]) + u64::from(frame_size[axis]) <= u64::from(image_size[axis])
            };
            if !fits(0) || !fits(1) {
                return Err(err(format!(
                    "frame {index} at ({}, {}) does not fit in the {} x {} image",
                    frame[0], frame[1], image_size[0], image_size[1]
                )));
            }
        }

        let points = read_points(&o, frames.len())?;
        let boxes = read_boxes(&o, frames.len())?;
        let extras = read_extras(&o, files, stem)?;
        let sheet = Sheet {
            extras,
            stem: stem.to_owned(),
            image,
            normal,
            normal_screen,
            image_size,
            frame_size,
            margin,
            spacing,
            origin,
            frames,
            clips,
            views,
            points,
            boxes,
        };
        let list = animations(&sheet);
        for (i, a) in list.iter().enumerate() {
            if list[..i].iter().any(|b| b.name == a.name) {
                return Err(err(format!(
                    "two animations are named {:?}; clips and views need different names",
                    a.name
                )));
            }
        }
        Ok(sheet)
    }

    /// Sheets for the shadow, then for each layer in order of its name the layer and its shadow.
    /// They share everything but the images with this sheet and have no companions of their own.
    pub fn companions(&self) -> Vec<Sheet> {
        self.extras
            .iter()
            .map(|(stem, image, normal)| Sheet {
                stem: stem.clone(),
                image: image.clone(),
                normal: normal.clone(),
                extras: Vec::new(),
                ..self.clone()
            })
            .collect()
    }

    /// The normal map if a 2D light can use it.
    pub fn lit_normal(&self) -> Option<&str> {
        self.normal.as_deref().filter(|_| self.normal_screen)
    }
}

/// One animation per view of every clip, clip by clip.
pub fn animations(sheet: &Sheet) -> Vec<Animation> {
    // Views of one camera share its name's start: `tilt_down`, `tilt_up`.
    let prefix = ["tilt_", "iso_"].into_iter().find(|p| {
        sheet.views.len() > 1
            && sheet
                .views
                .iter()
                .all(|v| v.starts_with(p) && v.len() > p.len())
    });
    let mut list = Vec::new();
    for (clip_index, clip) in sheet.clips.iter().enumerate() {
        for (view_index, view) in sheet.views.iter().enumerate() {
            let name = if sheet.views.len() == 1 {
                clip.name.clone()
            } else {
                let view = prefix.map_or(view.as_str(), |p| &view[p.len()..]);
                format!("{}_{view}", clip.name)
            };
            let start = clip.first + view_index * clip.frame_count;
            list.push(Animation {
                name,
                clip: clip_index,
                view: view_index,
                frames: start..start + clip.frame_count,
                fps: clip.fps,
                looped: clip.looped,
                events: clip.events.clone(),
                points: sheet
                    .points
                    .iter()
                    .map(|(n, l)| (n.clone(), l[start..start + clip.frame_count].to_vec()))
                    .collect(),
                boxes: sheet
                    .boxes
                    .iter()
                    .map(|(n, l)| (n.clone(), l[start..start + clip.frame_count].to_vec()))
                    .collect(),
            });
        }
    }
    list
}
