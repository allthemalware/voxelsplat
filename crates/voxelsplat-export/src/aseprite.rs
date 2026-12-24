//! Aseprite's JSON, which Phaser's `load.aseprite` reads.

use serde_json::{Value, json};

use crate::{Animation, ExportError, Sheet, animations, json_number, pretty, rect};

/// The pixel a position falls in.
fn pixel(v: f64) -> i64 {
    v.floor() as i64
}

/// Slices for the points and then the boxes, with a key only where the value changes.
fn slices(sheet: &Sheet) -> Result<Vec<Value>, ExportError> {
    let mut seen = vec!["origin"];
    for name in sheet.points.keys().chain(sheet.boxes.keys()) {
        if seen.contains(&name.as_str()) {
            return Err(ExportError::new(format!(
                "two slices would be named {name:?}: points, boxes and `origin` need different names for Aseprite"
            )));
        }
        seen.push(name);
    }
    let mut out = Vec::new();
    for (name, list) in &sheet.points {
        let mut keys = Vec::new();
        let mut last = None;
        for (frame, p) in list.iter().enumerate() {
            let at = [pixel(p[0]), pixel(p[1])];
            if last != Some(at) {
                keys.push(json!({
                    "frame": frame,
                    "bounds": {"x": at[0], "y": at[1], "w": 1, "h": 1},
                    "pivot": {"x": 0, "y": 0},
                }));
                last = Some(at);
            }
        }
        out.push(json!({"name": name, "color": "#00ff00ff", "keys": keys}));
    }
    for (name, list) in &sheet.boxes {
        let mut keys = Vec::new();
        let mut last = None;
        for (frame, b) in list.iter().enumerate() {
            if last != Some(*b) {
                let [x, y, w, h] = b.unwrap_or([0, 0, 0, 0]);
                keys.push(json!({"frame": frame, "bounds": {"x": x, "y": y, "w": w, "h": h}}));
                last = Some(*b);
            }
        }
        out.push(json!({"name": name, "color": "#ff0000ff", "keys": keys}));
    }
    Ok(out)
}

/// The names of each frame's events, joined with `,`, as the data of a cel.
fn event_cels(list: &[Animation]) -> Vec<Value> {
    let mut cels = Vec::new();
    for animation in list {
        for i in 0..animation.frames.len() {
            let names: Vec<&str> = animation
                .events
                .iter()
                .filter(|(_, frame)| *frame == i)
                .map(|(name, _)| name.as_str())
                .collect();
            if !names.is_empty() {
                cels.push(json!({"frame": animation.frames.start + i, "data": names.join(",")}));
            }
        }
    }
    cels
}

pub(crate) fn write(sheet: &Sheet) -> Result<String, ExportError> {
    let [w, h] = sheet.frame_size;
    let list = animations(sheet);
    let mut durations = vec![100_u64; sheet.frames.len()];
    for animation in &list {
        for (i, frame) in animation.frames.clone().enumerate() {
            durations[frame] = animation.duration_ms(i);
        }
    }
    let frames: Vec<Value> = sheet
        .frames
        .iter()
        .enumerate()
        .map(|(i, at)| {
            json!({
                "filename": i.to_string(),
                "frame": rect(at[0], at[1], w, h),
                "rotated": false,
                "trimmed": false,
                "spriteSourceSize": rect(0, 0, w, h),
                "sourceSize": {"w": w, "h": h},
                "duration": durations[i],
            })
        })
        .collect();
    let tags: Vec<Value> = list
        .iter()
        .map(|a| {
            let mut tag = json!({
                "name": a.name,
                "from": a.frames.start,
                "to": a.frames.end - 1,
                "direction": "forward",
                "color": "#000000ff",
            });
            if !a.looped {
                tag["repeat"] = json!("1");
            }
            tag
        })
        .collect();
    let mut slices_list = vec![json!({
        "name": "origin",
        "color": "#0000ffff",
        "keys": [{
            "frame": 0,
            "bounds": rect(0, 0, w, h),
            "pivot": {"x": json_number(sheet.origin[0]), "y": json_number(sheet.origin[1])},
        }],
    })];
    slices_list.extend(slices(sheet)?);
    let mut meta = json!({
        "app": "voxelsplat",
        "version": env!("CARGO_PKG_VERSION"),
        "image": sheet.image,
        "format": "RGBA8888",
        "size": {"w": sheet.image_size[0], "h": sheet.image_size[1]},
        "scale": "1",
        "frameTags": tags,
        "slices": slices_list,
    });
    let cels = event_cels(&list);
    if !cels.is_empty() {
        meta["layers"] =
            json!([{"name": "events", "opacity": 255, "blendMode": "normal", "cels": cels}]);
    }
    Ok(pretty(&json!({"frames": frames, "meta": meta})))
}
