//! TexturePacker's "JSON (Hash)", which Phaser's `load.atlas` and PixiJS read.

use serde_json::{Map, Value, json};

use crate::{Sheet, animations, json_number, pretty, rect};

fn six_places(v: f64) -> f64 {
    (v * 1e6 + 0.5).floor() / 1e6
}

pub(crate) fn write(sheet: &Sheet) -> String {
    let [w, h] = sheet.frame_size;
    let point = json!({
        "x": six_places(sheet.origin[0] / f64::from(w)),
        "y": six_places(sheet.origin[1] / f64::from(h)),
    });
    let mut frames = Map::new();
    let mut lists = Map::new();
    for animation in animations(sheet) {
        // Numbers of one length, so that engines that sort the names keep the order.
        let digits = (animation.frames.len() - 1).to_string().len();
        let mut names = Vec::new();
        for (i, frame) in animation.frames.clone().enumerate() {
            let name = format!("{}_{i:0digits$}", animation.name);
            let at = sheet.frames[frame];
            let mut entry = json!({
                "frame": rect(at[0], at[1], w, h),
                "rotated": false,
                "trimmed": false,
                "spriteSourceSize": rect(0, 0, w, h),
                "sourceSize": {"w": w, "h": h},
                "pivot": point,
                "anchor": point,
            });
            let points: Map<String, Value> = animation
                .points
                .iter()
                .map(|(n, l)| {
                    let [x, y, z] = l[i];
                    (
                        n.clone(),
                        json!({"x": json_number(x), "y": json_number(y), "z": json_number(z)}),
                    )
                })
                .collect();
            if !points.is_empty() {
                entry["points"] = Value::Object(points);
            }
            let events: Vec<&str> = animation
                .events
                .iter()
                .filter(|(_, f)| *f == i)
                .map(|(n, _)| n.as_str())
                .collect();
            if !events.is_empty() {
                entry["events"] = json!(events);
            }
            let boxes: Map<String, Value> = animation
                .boxes
                .iter()
                .filter_map(|(n, l)| {
                    let [x, y, w, h] = l[i]?;
                    Some((n.clone(), json!({"x": x, "y": y, "w": w, "h": h})))
                })
                .collect();
            if !boxes.is_empty() {
                entry["boxes"] = Value::Object(boxes);
            }
            frames.insert(name.clone(), entry);
            names.push(Value::from(name));
        }
        lists.insert(animation.name, Value::Array(names));
    }
    pretty(&json!({
        "frames": frames,
        "animations": lists,
        "meta": {
            "app": "voxelsplat",
            "version": env!("CARGO_PKG_VERSION"),
            "image": sheet.image,
            "format": "RGBA8888",
            "size": {"w": sheet.image_size[0], "h": sheet.image_size[1]},
            "scale": "1",
        },
    }))
}
