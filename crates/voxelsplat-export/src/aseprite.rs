//! Aseprite's JSON, which Phaser's `load.aseprite` reads.

use serde_json::{Value, json};

use crate::{Sheet, animations, json_number, pretty, rect};

pub(crate) fn write(sheet: &Sheet) -> String {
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
    pretty(&json!({
        "frames": frames,
        "meta": {
            "app": "voxelsplat",
            "version": env!("CARGO_PKG_VERSION"),
            "image": sheet.image,
            "format": "RGBA8888",
            "size": {"w": sheet.image_size[0], "h": sheet.image_size[1]},
            "scale": "1",
            "frameTags": tags,
            "slices": [{
                "name": "origin",
                "color": "#0000ffff",
                "keys": [{
                    "frame": 0,
                    "bounds": rect(0, 0, w, h),
                    "pivot": {"x": json_number(sheet.origin[0]), "y": json_number(sheet.origin[1])},
                }],
            }],
        },
    }))
}
