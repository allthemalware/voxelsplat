// CONTRACT
//! Points, events and hit boxes in the sidecar (docs/game-data.md).

mod common;

use common::*;
use serde_json::{Value, json};
use voxelsplat_core::render::Image;
use voxelsplat_model::{ClipSheets, Model, ModelSettings, render_model};

/// The rigid trap (nodes `Base` and `Blade`, a clip `swing` of one second), with changes to
/// its glTF.
fn trap(change: impl Fn(&mut Value)) -> Model {
    let bytes = rigid_trap();
    let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
    let json_len = word(12);
    let mut doc: Value = serde_json::from_slice(&bytes[20..20 + json_len]).unwrap();
    change(&mut doc);
    let bin = &bytes[20 + json_len + 8..];
    Model::from_glb(&glb(&doc, bin)).unwrap().with_name("trap")
}

fn settings(extra: Value) -> ModelSettings {
    let mut base = json!({
        "voxels_per_tile": 8,
        "fit_by": "origin",
        "clips": [{"name": "swing", "fps": 4}],
        "render": {"tile_px": 16, "splat_px": 2, "camera": {"kind": "front"}},
    });
    for (key, value) in extra.as_object().unwrap() {
        base[key] = value.clone();
    }
    ModelSettings::from_json(&base.to_string()).unwrap()
}

fn render(model: &Model, extra: Value) -> ClipSheets {
    let settings = settings(extra);
    let one = render_model(model, &settings, 1).unwrap();
    let four = render_model(model, &settings, 4).unwrap();
    assert_eq!(one[0].images, four[0].images);
    assert_eq!(one[0].sidecar, four[0].sidecar);
    one.into_iter().next().unwrap()
}

fn fails(model: &Model, extra: Value) -> String {
    render_model(model, &settings(extra), 1)
        .expect_err("should fail")
        .to_string()
}

fn numbers(value: &Value) -> Vec<f64> {
    value
        .as_array()
        .unwrap_or_else(|| panic!("a list, not {value}"))
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect()
}

fn close(a: &[f64], b: &[f64]) {
    assert!(
        a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.0101),
        "{a:?} is not {b:?}"
    );
}

/// Bounds of the inked pixels of `image` in the cell of frame `index`, for part numbers that
/// pass `wanted`.
fn ink(sheet: &ClipSheets, index: usize, wanted: impl Fn(u32) -> bool) -> Option<[f64; 4]> {
    let image: &Image = &sheet.images["part_id"];
    let at = &sheet.sidecar["frames"][index];
    let size = numbers(&sheet.sidecar["frame_size"]);
    let (left, top) = (at["x"].as_u64().unwrap(), at["y"].as_u64().unwrap());
    let mut found: Option<[u32; 4]> = None;
    for y in 0..size[1] as u32 {
        for x in 0..size[0] as u32 {
            let p = image.pixel(left as u32 + x, top as u32 + y);
            let number = u32::from(p[0]) + 256 * u32::from(p[1]);
            if p[3] > 0 && number > 0 && wanted(number - 1) {
                let [x0, y0, x1, y1] = found.unwrap_or([x, y, x, y]);
                found = Some([x0.min(x), y0.min(y), x1.max(x), y1.max(y)]);
            }
        }
    }
    found.map(|[x0, y0, x1, y1]| [x0, y0, x1 - x0 + 1, y1 - y0 + 1].map(f64::from))
}

fn holds(outer: &[f64], inner: &[f64]) -> bool {
    outer[0] <= inner[0]
        && outer[1] <= inner[1]
        && outer[0] + outer[2] >= inner[0] + inner[2]
        && outer[1] + outer[3] >= inner[1] + inner[3]
}

#[test]
fn a_point_is_where_the_camera_puts_it() {
    // Base stands at glTF (0, 0.1, 0), so the point is at (0.25, 0.6, 0.125): in the scene
    // 0.125 to the front, 0.25 to the side and 0.6 up. A tile is 16 pixels, drawn twice as large.
    let points = json!({"tip": {"node": "Base", "offset": [0.25, 0.5, 0.125]}, "foot": "Base"});
    let sheet = render(
        &trap(|_| {}),
        json!({"points": points, "views": [0, 1], "scale": 2}),
    );
    let side = &sheet.sidecar;
    let origin = numbers(&side["origin"]);
    let list = side["points"]["tip"].as_array().unwrap();
    assert_eq!(list.len(), side["frames"].as_array().unwrap().len());
    assert_eq!(list.len(), 8);
    for (i, entry) in list.iter().enumerate() {
        let wanted = if i < 4 {
            [8.0, -19.2, 4.0]
        } else {
            [4.0, -19.2, -8.0]
        };
        close(
            &numbers(entry),
            &[origin[0] + wanted[0], origin[1] + wanted[1], wanted[2]],
        );
    }
    close(
        &numbers(&side["points"]["foot"][0]),
        &[origin[0], origin[1] - 3.2, 0.0],
    );
}

#[test]
fn z_is_measured_over_the_ground_whatever_the_height() {
    // The point is 0.125 to the front and 0.25 to the side. As the model turns, the way across
    // the picture and the way to the viewer add up to the same distance; its height of 0.6
    // counts for neither.
    let distance = (0.25_f64 * 0.25 + 0.125 * 0.125).sqrt() * 16.0;
    for (camera, views, scale) in [
        (json!({"kind": "iso"}), 4, std::f64::consts::FRAC_1_SQRT_2),
        (json!({"kind": "side"}), 4, 1.0),
        (json!({"kind": "tilt", "ground": 0.6}), 4, 1.0),
        (json!({"kind": "tilt", "ground": 0.6}), 16, 1.0),
    ] {
        let sheet = tip(&camera, views);
        let origin = numbers(&sheet.sidecar["origin"]);
        let mut signs = [false; 2];
        for entry in sheet.sidecar["points"]["tip"].as_array().unwrap() {
            let p = numbers(entry);
            let length = ((p[0] - origin[0]).powi(2) + p[2].powi(2)).sqrt();
            assert!(
                (length - distance * scale).abs() < 0.02,
                "{camera}: {length}"
            );
            signs[usize::from(p[2] > 0.0)] = true;
        }
        assert_eq!(signs, [true, true], "{camera}: in front and behind");
    }
    // Seen from the top it is the height.
    for entry in tip(&json!({"kind": "top"}), 4).sidecar["points"]["tip"]
        .as_array()
        .unwrap()
    {
        close(&numbers(entry)[2..], &[0.6 * 16.0]);
    }
}

fn tip(camera: &Value, views: u8) -> ClipSheets {
    render(
        &trap(|_| {}),
        json!({
            "points": {"tip": {"node": "Base", "offset": [0.25, 0.5, 0.125]}},
            "directions": if views == 4 { 0 } else { views },
            "views": (0..views).collect::<Vec<_>>(),
            "render": {"tile_px": 16, "splat_px": 2, "camera": camera},
        }),
    )
}

#[test]
fn a_point_moves_with_its_node() {
    let sheet = render(
        &trap(|_| {}),
        json!({"points": {"edge": {"node": "Blade", "offset": [0.3, 0, 0]}, "hub": "Blade"}}),
    );
    let side = &sheet.sidecar;
    let entries: Vec<Vec<f64>> = side["points"]["edge"]
        .as_array()
        .unwrap()
        .iter()
        .map(numbers)
        .collect();
    let hub = numbers(&side["points"]["hub"][0]);
    assert!(
        entries
            .iter()
            .any(|e| (e[1] - entries[0][1]).abs() > 1.0 || (e[0] - entries[0][0]).abs() > 1.0)
    );
    for e in &entries {
        let d = [e[0] - hub[0], e[1] - hub[1], e[2] - hub[2]];
        let length = d.iter().map(|v| v * v).sum::<f64>().sqrt();
        assert!((length - 0.3 * 16.0).abs() < 0.03, "{length}");
    }
}

#[test]
fn a_model_can_name_its_points_and_settings_win() {
    let model = trap(|doc| {
        doc["nodes"][0]["extras"] = json!({"voxelsplat": {"point": "floor"}});
        doc["nodes"][1]["extras"] = json!({"voxelsplat": {"point": true, "strike": true}});
    });
    let names = |extra: Value| -> Vec<String> {
        render(&model, extra).sidecar["points"]
            .as_object()
            .map(|o| o.keys().cloned().collect())
            .unwrap_or_default()
    };
    assert_eq!(names(json!({})), ["Blade", "floor"]);
    assert_eq!(
        names(json!({"points": {"Blade": null, "x": "Base"}})),
        ["floor", "x"]
    );
    assert_eq!(
        names(json!({"points": {"Blade": null, "floor": null}})),
        Vec::<String>::new()
    );
    let moved = render(&model, json!({"points": {"floor": "Blade"}}));
    assert_eq!(
        moved.sidecar["points"]["floor"],
        moved.sidecar["points"]["Blade"]
    );
}

#[test]
fn events_name_the_frame_that_shows() {
    // Frames start at 0, 0.25, 0.5 and 0.75 seconds.
    let clips = json!([{"name": "swing", "fps": 4,
        "events": {"late": 0.6, "hit": 0.5, "start": 0, "before": 0.49, "end": 1}}]);
    let sheet = render(&trap(|_| {}), json!({"clips": clips, "views": [0, 1]}));
    assert_eq!(
        sheet.sidecar["clips"][0]["events"],
        json!([
            {"name": "start", "time": 0.0, "frame": 0},
            {"name": "before", "time": 0.49, "frame": 1},
            {"name": "hit", "time": 0.5, "frame": 2},
            {"name": "late", "time": 0.6, "frame": 2},
            {"name": "end", "time": 1.0, "frame": 3},
        ])
    );
}

#[test]
fn a_model_can_name_its_events_and_settings_win() {
    let model = trap(|doc| {
        doc["animations"][0]["extras"] =
            json!({"voxelsplat": {"events": {"hit": 0.5, "whoosh": 0.25}}});
    });
    let events = |own: Value| {
        let clips = json!([{"name": "swing", "fps": 4, "events": own}]);
        render(&model, json!({"clips": clips})).sidecar["clips"][0]["events"].clone()
    };
    let hit = |time: f64, frame: u32| json!({"name": "hit", "time": time, "frame": frame});
    let whoosh = json!({"name": "whoosh", "time": 0.25, "frame": 1});
    assert_eq!(events(json!({})), json!([whoosh, hit(0.5, 2)]));
    assert_eq!(events(json!({"hit": 0})), json!([hit(0.0, 0), whoosh]));
    assert_eq!(events(json!({"whoosh": null})), json!([hit(0.5, 2)]));
    // Without settings for clips at all, the model's still count.
    let all = render(&model, json!({"clips": []}));
    assert_eq!(all.sidecar["clips"][0]["events"][1]["name"], "hit");
}

#[test]
fn boxes_hold_the_drawn_parts() {
    for camera in [
        json!({"kind": "iso"}),
        json!({"kind": "tilt", "ground": 0.6}),
        json!({"kind": "side"}),
    ] {
        let sheet = render(
            &trap(|_| {}),
            json!({
                "boxes": true, "views": [0, 1], "scale": 2, "passes": ["part_id"],
                "render": {"tile_px": 16, "splat_px": 1, "camera": camera, "outline": [0, 0, 0]},
            }),
        );
        let boxes = &sheet.sidecar["boxes"];
        assert_eq!(
            boxes.as_object().unwrap().keys().collect::<Vec<_>>(),
            ["body", "strike"]
        );
        for i in 0..8 {
            // The trap's parts are in the order of its nodes: 0 is Base, 1 is Blade, which strikes.
            let body = numbers(&boxes["body"][i]);
            let strike = numbers(&boxes["strike"][i]);
            assert!(holds(&body, &ink(&sheet, i, |p| p == 0).unwrap()));
            if let Some(seen) = ink(&sheet, i, |p| p == 1) {
                assert!(holds(&strike, &seen));
            }
            let all = ink(&sheet, i, |_| true).unwrap();
            let left = body[0].min(strike[0]);
            let top = body[1].min(strike[1]);
            let right = (body[0] + body[2]).max(strike[0] + strike[2]);
            let bottom = (body[1] + body[3]).max(strike[1] + strike[3]);
            assert_eq!(
                [left, top, right - left, bottom - top],
                all,
                "{camera} frame {i}"
            );
        }
    }
}

#[test]
fn parts_choose_their_box() {
    let names = |model: &Model, parts: Value| -> Vec<String> {
        render(model, json!({"boxes": true, "parts": parts})).sidecar["boxes"]
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect()
    };
    let plain = trap(|_| {});
    assert_eq!(
        names(&plain, json!({"Blade": {"box": "blade"}})),
        ["blade", "body"]
    );
    assert_eq!(names(&plain, json!({"Blade": {"box": ""}})), ["body"]);
    let marked = trap(|doc| {
        doc["nodes"][0]["extras"] = json!({"voxelsplat": {"box": "plate"}});
    });
    assert_eq!(names(&marked, json!({})), ["plate", "strike"]);
    assert_eq!(
        names(&marked, json!({"Base": {"box": "body"}})),
        ["body", "strike"]
    );
}

#[test]
fn a_part_that_is_not_drawn_has_no_box() {
    // A blade scaled to nothing in the rest pose; the clip only turns it.
    let model = trap(|doc| doc["nodes"][1]["scale"] = json!([0, 0, 0]));
    let sheet = render(&model, json!({"boxes": true}));
    assert!(
        sheet.sidecar["boxes"]["strike"]
            .as_array()
            .unwrap()
            .iter()
            .all(Value::is_null)
    );
    assert_eq!(
        sheet.sidecar["boxes"]["strike"].as_array().unwrap().len(),
        4
    );
}

#[test]
fn all_clips_in_one_sheet_keep_the_order_of_frames() {
    let model = trap(|doc| {
        let mut second = doc["animations"][0].clone();
        second["name"] = json!("again");
        doc["animations"].as_array_mut().unwrap().push(second);
    });
    let extra = json!({
        "clips": [{"name": "swing", "fps": 4, "events": {"a": 0.5}}, {"name": "again", "fps": 2, "events": {"b": 0.5}}],
        "views": [0, 1], "boxes": true, "sheet": {"together": true},
        "points": {"edge": {"node": "Blade", "offset": [0.3, 0, 0]}},
    });
    let side = render(&model, extra).sidecar;
    let count = side["frames"].as_array().unwrap().len();
    assert_eq!(count, 12);
    assert_eq!(side["points"]["edge"].as_array().unwrap().len(), count);
    assert_eq!(side["boxes"]["body"].as_array().unwrap().len(), count);
    // `again` has every second frame of `swing`, in both views.
    for (a, b) in [(8, 0), (9, 2), (10, 4), (11, 6)] {
        assert_eq!(side["points"]["edge"][a], side["points"]["edge"][b]);
        assert_eq!(side["boxes"]["strike"][a], side["boxes"]["strike"][b]);
    }
    assert_eq!(side["clips"][0]["events"][0]["frame"], 2);
    assert_eq!(side["clips"][1]["events"][0]["frame"], 1);
}

#[test]
fn nothing_is_added_unasked_and_images_stay_the_same() {
    let model = trap(|_| {});
    let plain = render(&model, json!({}));
    for key in ["points", "boxes"] {
        assert!(plain.sidecar.get(key).is_none(), "{key}");
    }
    assert!(plain.sidecar["clips"][0].get("events").is_none());
    let full = render(
        &model,
        json!({
            "points": {"hub": "Blade"}, "boxes": true,
            "clips": [{"name": "swing", "fps": 4, "events": {"hit": 0.5}}],
        }),
    );
    assert_eq!(plain.images, full.images);
    let mut rest = full.sidecar.clone();
    rest.as_object_mut().unwrap().remove("points");
    rest.as_object_mut().unwrap().remove("boxes");
    rest["clips"][0].as_object_mut().unwrap().remove("events");
    assert_eq!(rest, plain.sidecar);
}

#[test]
fn mistakes_are_explained() {
    let model = trap(|_| {});
    let error = fails(&model, json!({"points": {"hand": "Hand.R"}}));
    assert!(
        error.contains("hand") && error.contains("Hand.R") && error.contains("Blade"),
        "{error}"
    );
    for time in [-0.1, 1.5] {
        let clips = json!([{"name": "swing", "events": {"hit": time}}]);
        let error = fails(&model, json!({"clips": clips}));
        assert!(error.contains("hit") && error.contains("swing"), "{error}");
    }
    assert!(ModelSettings::from_json(r#"{"points": {"": "Base"}}"#).is_err());
    assert!(ModelSettings::from_json(r#"{"points": {"a": {"offset": [0, 0, 0]}}}"#).is_err());
    assert!(
        ModelSettings::from_json(r#"{"points": {"a": {"node": "Base", "ofset": [0, 0, 0]}}}"#)
            .is_err()
    );
    // Settings survive being written and read again.
    let text = r#"{"points": {"a": "Base", "b": null, "c": {"node": "Base", "offset": [0, 1, 0]}},
        "boxes": true, "parts": {"Base": {"box": "x"}}, "clips": [{"name": "swing", "events": {"hit": 0.5, "x": null}}]}"#;
    let one = ModelSettings::from_json(text).unwrap();
    let again = ModelSettings::from_json(&serde_json::to_string(&one).unwrap()).unwrap();
    assert_eq!(one, again);
}

#[test]
fn info_lists_what_can_be_named() {
    let model = trap(|doc| {
        doc["nodes"][0]["extras"] = json!({"voxelsplat": {"point": "floor", "box": "plate"}});
        doc["animations"][0]["extras"] = json!({"voxelsplat": {"events": {"hit": 0.5}}});
    });
    let info = serde_json::to_value(model.info()).unwrap();
    assert_eq!(info["nodes"], json!(["Base", "Blade"]));
    assert_eq!(info["points"], json!({"floor": "Base"}));
    assert_eq!(info["clips"][0]["events"], json!({"hit": 0.5}));
    assert_eq!(info["parts"][0]["box"], "plate");
    assert_eq!(info["parts"][1]["box"], "strike");
}
