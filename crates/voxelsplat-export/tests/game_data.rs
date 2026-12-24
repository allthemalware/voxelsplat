// CONTRACT
//! Points, events and hit boxes in the files for engines (docs/export.md).

use serde_json::{Value, json};
use voxelsplat_export::{Content, Format, Sheet, animations, export};

/// One clip of 3 frames at 10 fps in two directions, in a line of 16 x 16 cells.
fn sidecar() -> Value {
    json!({
        "format": 2, "files": {"color": "mage.png"},
        "image_size": [96, 16], "frame_size": [16, 16], "origin": [8, 14],
        "columns": 6, "margin": 0, "spacing": 0,
        "clips": [{"name": "Cast", "first": 0, "frame_count": 3, "fps": 10.0, "loop": false,
            "times": [0.0, 0.1, 0.2],
            "events": [{"name": "aim", "time": 0.1, "frame": 1}, {"name": "release", "time": 0.15, "frame": 1}]}],
        "frames": (0..6).map(|i| json!({"x": i * 16, "y": 0})).collect::<Vec<_>>(),
        "rows": [{"row": 0, "name": "tilt_down", "camera": "tilt"}, {"row": 1, "name": "tilt_up", "camera": "tilt"}],
        "points": {"hand": [[4.5, 6.25, 2.0], [5.0, 6.0, 2.5], [5.0, 6.0, 2.5], [11.5, 6.25, -2.0], [11.0, 6.0, -2.5], [11.0, 5.0, -2.5]]},
        "boxes": {
            "body": [[2, 3, 10, 12], [2, 3, 10, 12], [2, 2, 10, 13], [3, 3, 10, 12], [3, 3, 10, 12], [3, 3, 10, 12]],
            "strike": [null, [12, 4, 3, 5], null, null, null, null],
        },
    })
}

fn sheet(value: &Value) -> Sheet {
    Sheet::from_json(&value.to_string(), "mage").unwrap()
}

fn text(value: &Value, format: Format) -> String {
    let files = export(&sheet(value), format).unwrap();
    files
        .into_iter()
        .find_map(|f| match f.content {
            Content::Text(text) => Some(text),
            Content::Image(_) => None,
        })
        .unwrap()
}

fn data(value: &Value, format: Format) -> Value {
    serde_json::from_str(&text(value, format)).unwrap()
}

fn without_game_data() -> Value {
    let mut value = sidecar();
    value.as_object_mut().unwrap().remove("points");
    value.as_object_mut().unwrap().remove("boxes");
    value["clips"][0].as_object_mut().unwrap().remove("events");
    value
}

#[test]
fn an_animation_has_its_own_part_of_the_data() {
    let list = animations(&sheet(&sidecar()));
    assert_eq!(list.len(), 2);
    let up = &list[1];
    assert_eq!(up.name, "Cast_up");
    assert_eq!(
        up.events,
        [("aim".to_owned(), 1), ("release".to_owned(), 1)]
    );
    assert_eq!(
        up.points["hand"],
        [[11.5, 6.25, -2.0], [11.0, 6.0, -2.5], [11.0, 5.0, -2.5]]
    );
    assert_eq!(list[0].boxes["strike"], [None, Some([12, 4, 3, 5]), None]);
    assert_eq!(up.boxes["strike"], [None, None, None]);
    let plain = animations(&sheet(&without_game_data()));
    assert!(plain[0].events.is_empty() && plain[0].points.is_empty() && plain[0].boxes.is_empty());
}

#[test]
fn aseprite_has_slices_and_cel_data() {
    let out = data(&sidecar(), Format::Aseprite);
    let slices = out["meta"]["slices"].as_array().unwrap();
    let names: Vec<&str> = slices.iter().map(|s| s["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["origin", "hand", "body", "strike"]);
    // A key stands where something changes.
    let rect = |x: i32, y: i32, w: i32, h: i32| json!({"x": x, "y": y, "w": w, "h": h});
    let point = |frame: u32, x: i32, y: i32| json!({"frame": frame, "bounds": rect(x, y, 1, 1), "pivot": {"x": 0, "y": 0}});
    assert_eq!(
        slices[1]["keys"],
        json!([
            point(0, 4, 6),
            point(1, 5, 6),
            point(3, 11, 6),
            point(5, 11, 5)
        ])
    );
    let key = |frame: u32, bounds: Value| json!({"frame": frame, "bounds": bounds});
    assert_eq!(
        slices[2]["keys"],
        json!([
            key(0, rect(2, 3, 10, 12)),
            key(2, rect(2, 2, 10, 13)),
            key(3, rect(3, 3, 10, 12))
        ])
    );
    assert_eq!(
        slices[3]["keys"],
        json!([
            key(0, rect(0, 0, 0, 0)),
            key(1, rect(12, 4, 3, 5)),
            key(2, rect(0, 0, 0, 0))
        ])
    );
    assert_eq!(
        out["meta"]["layers"],
        json!([{"name": "events", "opacity": 255, "blendMode": "normal",
            "cels": [{"frame": 1, "data": "aim,release"}, {"frame": 4, "data": "aim,release"}]}])
    );
}

#[test]
fn aseprite_refuses_two_slices_of_one_name() {
    for name in ["body", "origin"] {
        let mut value = sidecar();
        value["points"][name] = value["points"]["hand"].clone();
        let error = export(&sheet(&value), Format::Aseprite)
            .unwrap_err()
            .to_string();
        assert!(error.contains(name), "{error}");
        assert!(export(&sheet(&value), Format::Godot).is_ok());
    }
}

#[test]
fn texturepacker_frames_carry_the_data() {
    let out = data(&sidecar(), Format::TexturePacker);
    let first = &out["frames"]["Cast_down_0"];
    assert_eq!(
        first["points"],
        json!({"hand": {"x": 4.5, "y": 6.25, "z": 2}})
    );
    assert_eq!(
        first["boxes"],
        json!({"body": {"x": 2, "y": 3, "w": 10, "h": 12}})
    );
    assert!(first.get("events").is_none());
    let second = &out["frames"]["Cast_down_1"];
    assert_eq!(second["events"], json!(["aim", "release"]));
    assert_eq!(
        second["boxes"]["strike"],
        json!({"x": 12, "y": 4, "w": 3, "h": 5})
    );
}

#[test]
fn godot_has_metadata_per_animation() {
    let out = text(&sidecar(), Format::Godot);
    let squeezed: String = out.split_whitespace().collect();
    for wanted in [
        r#"metadata/events={"Cast_down":{"aim":1,"release":1},"Cast_up":{"aim":1,"release":1}}"#,
        r#""Cast_up":{"hand":PackedVector3Array(11.5,6.25,-2,11,6,-2.5,11,5,-2.5)}"#,
        r#""strike":[Rect2(0,0,0,0),Rect2(12,4,3,5),Rect2(0,0,0,0)]"#,
    ] {
        assert!(squeezed.contains(wanted), "{wanted}\n{out}");
    }
}

#[test]
fn tiled_tiles_hold_objects() {
    let out = text(&sidecar(), Format::Tiled);
    let tile = |id: u32| {
        let from = out
            .find(&format!("<tile id=\"{id}\">"))
            .unwrap_or_else(|| panic!("no tile {id}\n{out}"));
        let to = from + out[from..].find("</tile>").unwrap();
        out[from..to]
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    let first = tile(0);
    assert!(first.contains(r#"<property name="animation" value="Cast_down"/>"#));
    assert!(first.contains(r#"<objectgroup draworder="index">"#));
    assert!(
        first.contains(r#"<object id="1" name="body" x="2" y="3" width="10" height="12"/>"#),
        "{first}"
    );
    assert!(
        first.contains(r#"<object id="2" name="hand" x="4.5" y="6.25"> <point/> </object>"#),
        "{first}"
    );
    // The order Tiled itself writes.
    let place = |what: &str| first.find(what).unwrap();
    assert!(
        place("<properties>") < place("<objectgroup")
            && place("<objectgroup") < place("<animation>")
    );
    let second = tile(1);
    assert!(
        second.contains(r#"<property name="events" value="aim,release"/>"#),
        "{second}"
    );
    assert!(second.contains(r#"name="strike" x="12" y="4" width="3" height="5""#));
    assert!(!second.contains("<animation>"));
}

#[test]
fn gamemaker_lists_the_events() {
    let out = text(&sidecar(), Format::GameMaker);
    assert!(out.contains("mage_down: 3 frames"));
    assert_eq!(
        out.matches("  release: image_index 1\n").count(),
        2,
        "{out}"
    );
}

#[test]
fn sheets_without_the_data_export_as_before() {
    let plain = without_game_data();
    for format in Format::ALL {
        if format.id() == "rpgmaker" {
            continue;
        }
        let out = text(&plain, format);
        for word in [
            "events",
            "points",
            "boxes",
            "layers",
            "objectgroup",
            "image_index",
        ] {
            assert!(!out.contains(word), "{}: {word}", format.id());
        }
    }
}

#[test]
fn broken_data_is_an_error_that_names_it() {
    let change = |change: &dyn Fn(&mut Value)| {
        let mut value = sidecar();
        change(&mut value);
        Sheet::from_json(&value.to_string(), "mage")
            .unwrap_err()
            .to_string()
    };
    let short = change(&|v| {
        v["points"]["hand"].as_array_mut().unwrap().pop();
    });
    assert!(
        short.contains("points") && short.contains("hand"),
        "{short}"
    );
    let flat = change(&|v| v["boxes"]["body"][2] = json!([1, 2, 3]));
    assert!(flat.contains("boxes") && flat.contains("body"), "{flat}");
    let late = change(&|v| v["clips"][0]["events"][0]["frame"] = json!(3));
    assert!(late.contains("aim"), "{late}");
}
