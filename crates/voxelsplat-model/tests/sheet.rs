// CONTRACT
//! Sheet format 2 (docs/sheet.md): what the sidecar of a model's sheets says, and the
//! `sheet` settings.

mod common;

use common::*;
use serde_json::{Value, json};
use voxelsplat_core::render::Image;
use voxelsplat_model::{ClipSheets, Model, ModelSettings, render_model};

/// The rigid trap with its clip twice: `swing` and, at the same times, `Fast one`.
fn two_clips() -> Model {
    let bytes = rigid_trap();
    let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
    let json_len = word(12);
    let mut doc: Value = serde_json::from_slice(&bytes[20..20 + json_len]).unwrap();
    let mut second = doc["animations"][0].clone();
    second["name"] = json!("Fast one");
    doc["animations"].as_array_mut().unwrap().push(second);
    let bin = &bytes[20 + json_len + 8..];
    Model::from_glb(&glb(&doc, bin)).unwrap().with_name("trap")
}

fn render(extra: Value) -> Vec<ClipSheets> {
    let mut base = json!({
        "voxels_per_tile": 4,
        "clips": [{"name": "swing", "fps": 4}, {"name": "Fast one", "fps": 8, "loop": false}],
        "render": {"tile_px": 8},
    });
    for (key, value) in extra.as_object().unwrap() {
        base[key] = value.clone();
    }
    let settings = ModelSettings::from_json(&base.to_string()).unwrap();
    let one = render_model(&two_clips(), &settings, 1).unwrap();
    let four = render_model(&two_clips(), &settings, 4).unwrap();
    assert_eq!(one.len(), four.len());
    for (a, b) in one.iter().zip(&four) {
        assert_eq!((&a.images, &a.sidecar), (&b.images, &b.sidecar));
    }
    one
}

fn pair(value: &Value) -> [u32; 2] {
    [0, 1].map(|i| value[i].as_u64().unwrap() as u32)
}

/// The pixels of one frame's cell, looked up as docs/sheet.md says.
fn cell(sheet: &ClipSheets, pass: &str, clip: usize, row: usize, frame: usize) -> Image {
    let side = &sheet.sidecar;
    let clip = &side["clips"][clip];
    let count = clip["frame_count"].as_u64().unwrap() as usize;
    assert!(frame < count);
    let index = clip["first"].as_u64().unwrap() as usize + row * count + frame;
    let at = &side["frames"][index];
    let (x, y) = (
        at["x"].as_u64().unwrap() as u32,
        at["y"].as_u64().unwrap() as u32,
    );
    let [w, h] = pair(&side["frame_size"]);
    let mut out = Image::new(w, h);
    for oy in 0..h {
        for ox in 0..w {
            let to = ((oy * w + ox) * 4) as usize;
            out.rgba[to..to + 4].copy_from_slice(&sheet.images[pass].pixel(x + ox, y + oy));
        }
    }
    out
}

/// What is drawn in a cell, by its distance from the origin.
fn drawn(image: &Image, origin: &Value) -> Vec<(i64, i64, [u8; 4])> {
    let (ox, oy) = (origin[0].as_i64().unwrap(), origin[1].as_i64().unwrap());
    let mut out = Vec::new();
    for y in 0..image.height {
        for x in 0..image.width {
            let p = image.pixel(x, y);
            if p[3] != 0 {
                out.push((i64::from(x) - ox, i64::from(y) - oy, p));
            }
        }
    }
    assert!(!out.is_empty());
    out
}

#[test]
fn a_plain_sheet_describes_its_clip_frames_and_rows() {
    let sheets = render(json!({"views": [0, 1]}));
    assert_eq!(sheets.len(), 2);
    let side = &sheets[1].sidecar;
    assert_eq!(side["format"], 2);
    assert_eq!(side["animation"], "Fast one");
    assert_eq!([&side["margin"], &side["spacing"]], [0, 0]);
    let clips = side["clips"].as_array().unwrap();
    assert_eq!(clips.len(), 1);
    assert_eq!(clips[0]["name"], "Fast one");
    assert_eq!(clips[0]["first"], 0);
    for key in ["frame_count", "fps", "loop", "times"] {
        assert_eq!(clips[0][key], side[key], "{key}");
    }
    let n = side["frame_count"].as_u64().unwrap();
    assert!(n > 2);
    let [w, h] = pair(&side["frame_size"]);
    let frames = side["frames"].as_array().unwrap();
    assert_eq!(frames.len() as u64, 2 * n);
    assert_eq!(frames[1], json!({"x": w, "y": 0}));
    assert_eq!(frames[n as usize], json!({"x": 0, "y": h}));
    assert_eq!(side["rows"][1]["name"], "iso_back_right");
    assert_eq!(side["files"]["color"], "trap_Fast_one.png");
}

#[test]
fn one_sheet_can_hold_every_clip() {
    let views = json!({"views": [0, 1, 2], "passes": ["normal", "depth"], "scale": 2});
    let apart = render(views.clone());
    let mut settings = views;
    settings["sheet"] = json!({"together": true});
    let sheets = render(settings);
    assert_eq!(sheets.len(), 1);
    let sheet = &sheets[0];
    let side = &sheet.sidecar;
    assert_eq!(sheet.base, "trap");
    assert_eq!(side["animation"], Value::Null);
    assert_eq!(side["files"]["normal"], "trap_normal.png");
    let names: Vec<String> = sheet.files().unwrap().into_iter().map(|f| f.0).collect();
    assert_eq!(
        names,
        ["trap.png", "trap_depth.png", "trap_normal.png", "trap.json"]
    );

    let count = |i: usize| side["clips"][i]["frame_count"].as_u64().unwrap() as usize;
    assert_ne!(count(0), count(1), "the clips have different lengths");
    assert_eq!(side["clips"][0]["name"], "swing");
    assert_eq!(side["clips"][1]["first"], 3 * count(0));
    assert_eq!(
        side["frames"].as_array().unwrap().len(),
        3 * (count(0) + count(1))
    );
    assert_eq!(
        side["frame_offsets"].as_array().unwrap().len(),
        3 * (count(0) + count(1))
    );
    assert_eq!(side["columns"], count(0).max(count(1)));
    assert_eq!(
        side["frame_count"],
        count(0),
        "the older fields are the first clip's"
    );
    assert_eq!(side["fps"], side["clips"][0]["fps"]);
    // Each view of each clip starts a line.
    let [_, h] = pair(&side["frame_size"]);
    for clip in 0..2 {
        for row in 0..3 {
            let first = side["clips"][clip]["first"].as_u64().unwrap() as usize;
            let at = &side["frames"][first + row * count(clip)];
            assert_eq!(at, &json!({"x": 0, "y": h * (3 * clip + row) as u32}));
        }
    }
    // Every frame looks as it does in a sheet of its own.
    for (clip, own) in apart.iter().enumerate() {
        for row in 0..3 {
            for frame in 0..count(clip) {
                for pass in ["color", "normal"] {
                    assert_eq!(
                        drawn(&cell(sheet, pass, clip, row, frame), &side["origin"]),
                        drawn(&cell(own, pass, 0, row, frame), &own.sidecar["origin"]),
                        "{pass} of clip {clip}, row {row}, frame {frame}"
                    );
                }
            }
        }
    }
}

#[test]
fn layout_settings_reach_the_sheet() {
    let sheets = render(json!({
        "views": [0, 1],
        "scale": 2,
        "sheet": {"cell": [64, 72], "anchor": [32, 50], "max_size": 1100, "extrude": 1, "spacing": 2, "power_of_two": true},
    }));
    let side = &sheets[1].sidecar;
    assert_eq!(side["frame_size"], json!([128, 144]));
    assert_eq!(side["origin"], json!([64, 100]));
    // A cell takes (64 + 2 + 2) * 2 pixels; seven take 948, so 1024 with the rounding.
    assert_eq!(side["columns"], 7);
    assert_eq!([&side["margin"], &side["spacing"]], [2, 8]);
    assert_eq!(side["frames"][1], json!({"x": 2 + 136, "y": 2}));
    let [w, h] = pair(&side["image_size"]);
    assert!(
        w.is_power_of_two() && h.is_power_of_two() && w <= 1100 && h <= 1100,
        "{w}x{h}"
    );
    assert_eq!(
        [
            sheets[1].images["color"].width,
            sheets[1].images["color"].height
        ],
        [w, h]
    );
    // Both clips have the same cell and anchor, so an engine can swap the sheets.
    assert_eq!(sheets[0].sidecar["frame_size"], side["frame_size"]);
    assert_eq!(sheets[0].sidecar["origin"], side["origin"]);
    let offset = &side["frame_offsets"][0];
    assert!(offset["x"].as_u64().unwrap() > 0 && offset["x"].as_u64().unwrap() < 128);

    let small = json!({"clips": [{"name": "swing", "fps": 4}], "sheet": {"cell": [4, 4]}});
    let settings = ModelSettings::from_json(&small.to_string()).unwrap();
    let error = render_model(&two_clips(), &settings, 1)
        .unwrap_err()
        .to_string();
    assert!(error.contains("cell") && error.contains("4x4"), "{error}");
    assert!(ModelSettings::from_json(r#"{"sheet": {"anchor": [1, 1]}}"#).is_err());
    let plain = serde_json::to_value(ModelSettings::default()).unwrap();
    assert!(plain.get("sheet").is_none(), "left out at its default");
}

#[test]
fn views_are_named_after_what_they_show() {
    let names = |settings: Value| -> Vec<String> {
        let mut settings = settings;
        settings["clips"] = json!([{"name": "swing", "fps": 2}]);
        let sheets = render(settings);
        let rows = sheets[0].sidecar["rows"].as_array().unwrap().clone();
        rows.iter()
            .map(|r| r["name"].as_str().unwrap().to_owned())
            .collect()
    };
    let camera = |kind: &str| json!({"tile_px": 8, "camera": {"kind": kind}});
    let all = |n: u8| (0..n).collect::<Vec<_>>();
    assert_eq!(
        names(json!({"directions": 8, "views": all(8), "render": camera("tilt")})),
        [
            "tilt_down",
            "tilt_down_right",
            "tilt_right",
            "tilt_up_right",
            "tilt_up",
            "tilt_up_left",
            "tilt_left",
            "tilt_down_left"
        ]
    );
    assert_eq!(
        names(json!({"directions": 8, "views": all(8), "render": camera("iso")})),
        [
            "iso_front_right",
            "iso_right",
            "iso_back_right",
            "iso_back",
            "iso_back_left",
            "iso_left",
            "iso_front_left",
            "iso_front"
        ]
    );
    assert_eq!(
        names(json!({"directions": 4, "views": all(4), "render": camera("tilt")})),
        ["tilt_down", "tilt_right", "tilt_up", "tilt_left"]
    );
    assert_eq!(
        names(json!({"views": all(4), "render": camera("tilt")})),
        ["tilt_down", "tilt_right", "tilt_up", "tilt_left"]
    );
    assert_eq!(
        names(json!({"views": all(4)})),
        [
            "iso_front_right",
            "iso_back_right",
            "iso_back_left",
            "iso_front_left"
        ]
    );
    assert_eq!(
        names(json!({"views": all(4), "render": camera("front")})),
        ["front", "right", "back", "left"]
    );
    assert_eq!(
        names(json!({"views": [0, 1], "render": camera("side")})),
        ["right", "back"]
    );
    assert_eq!(
        names(json!({"views": [0, 3], "render": camera("top")})),
        ["top", "top_3"]
    );
    assert_eq!(
        names(json!({"directions": 16, "views": [0, 2, 3], "render": camera("tilt")})),
        ["tilt_down", "tilt_down_right", "tilt_3_of_16"]
    );
    assert_eq!(
        names(json!({"directions": 8, "views": [2, 3], "render": camera("front")})),
        ["right", "front_3_of_8"]
    );
}
