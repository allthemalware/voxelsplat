// CONTRACT
//! Files for engines from a sheet's sidecar (docs/export.md).

use serde_json::{Value, json};
use voxelsplat_export::{Content, Format, Sheet, animations, export};

/// Two clips in two directions: Idle with 2 frames at 4 fps, Walk with 3 at 12 fps, once.
fn sidecar() -> Value {
    let cell = |column: u32, line: u32| json!({"x": 2 + column * 36, "y": 2 + line * 52});
    let mut frames = Vec::new();
    for (line, count) in [(0, 2), (1, 2), (2, 3), (3, 3)] {
        frames.extend((0..count).map(|c| cell(c, line)));
    }
    json!({
        "format": 2, "generator": "test", "model": "fox", "animation": null,
        "files": {"color": "fox.png", "normal": "fox_normal.png"}, "normal_space": "screen",
        "image_size": [128, 256], "frame_size": [32, 48], "origin": [16, 40],
        "columns": 3, "margin": 2, "spacing": 4,
        "clips": [
            {"name": "Idle", "first": 0, "frame_count": 2, "fps": 4.0, "loop": true, "times": [0.0, 0.25]},
            {"name": "Walk", "first": 4, "frame_count": 3, "fps": 12.0, "loop": false, "times": [0.0, 0.083333, 0.166667]},
        ],
        "frames": frames,
        "rows": [
            {"row": 0, "name": "tilt_down", "camera": "tilt", "rotation_steps": 0, "turn": {"step": 0, "of": 8}},
            {"row": 1, "name": "tilt_up_left", "camera": "tilt", "rotation_steps": 0, "turn": {"step": 5, "of": 8}},
        ],
        "frame_count": 2, "fps": 4.0, "loop": true, "times": [0.0, 0.25],
        "frame_offsets": [], "scale": 1, "size_tiles": [1.0, 1.0, 2.0], "grid": {},
    })
}

fn sheet(value: &Value) -> Sheet {
    Sheet::from_json(&value.to_string(), "fox").unwrap()
}

fn text(value: &Value, format: Format) -> (String, String) {
    let mut files = export(&sheet(value), format).unwrap();
    assert_eq!(files.len(), 1);
    let file = files.pop().unwrap();
    let Content::Text(text) = file.content else {
        panic!("{} is no text", file.name)
    };
    (file.name, text)
}

#[test]
fn formats_have_ids_and_can_be_looked_up() {
    let ids: Vec<&str> = Format::ALL.iter().map(|f| f.id()).collect();
    assert_eq!(&ids[..3], ["aseprite", "texturepacker", "godot"]);
    for format in Format::ALL {
        assert_eq!(Format::from_id(format.id()), Some(format));
        assert!(!format.label().is_empty());
    }
    assert_eq!(Format::from_id("flash"), None);
}

#[test]
fn an_animation_is_one_view_of_one_clip() {
    let list = animations(&sheet(&sidecar()));
    let names: Vec<&str> = list.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(
        names,
        ["Idle_down", "Idle_up_left", "Walk_down", "Walk_up_left"]
    );
    assert_eq!(list[3].frames, 7..10);
    assert_eq!(
        (list[3].clip, list[3].view, list[3].fps, list[3].looped),
        (1, 1, 12.0, false)
    );

    let mut mixed = sidecar();
    mixed["rows"][1]["name"] = json!("front");
    let names: Vec<String> = animations(&sheet(&mixed))
        .into_iter()
        .map(|a| a.name)
        .collect();
    assert_eq!(names[..2], ["Idle_tilt_down", "Idle_front"]);
    let mut one = sidecar();
    one["rows"].as_array_mut().unwrap().pop();
    one["clips"] = json!([{"name": "Walk", "first": 0, "frame_count": 10, "fps": 12.0, "loop": true, "times": []}]);
    assert_eq!(animations(&sheet(&one))[0].name, "Walk");
}

#[test]
fn aseprite_json_has_tags_durations_and_the_origin() {
    let (name, text) = text(&sidecar(), Format::Aseprite);
    assert_eq!(name, "fox.aseprite.json");
    let json: Value = serde_json::from_str(&text).unwrap();
    let frames = json["frames"].as_array().unwrap();
    assert_eq!(frames.len(), 10);
    // Phaser looks frames up by their number.
    assert_eq!(
        frames[5],
        json!({
            "filename": "5",
            "frame": {"x": 38, "y": 106, "w": 32, "h": 48},
            "rotated": false, "trimmed": false,
            "spriteSourceSize": {"x": 0, "y": 0, "w": 32, "h": 48},
            "sourceSize": {"w": 32, "h": 48},
            "duration": 84,
        })
    );
    // 1000 / 12 = 83.33: whole milliseconds that add up.
    let durations: Vec<u64> = frames[4..7]
        .iter()
        .map(|f| f["duration"].as_u64().unwrap())
        .collect();
    assert_eq!(durations, [83, 84, 83]);
    assert_eq!(frames[0]["duration"], 250);
    let meta = &json["meta"];
    assert_eq!(meta["image"], "fox.png");
    assert_eq!(meta["format"], "RGBA8888");
    assert_eq!(meta["size"], json!({"w": 128, "h": 256}));
    assert_eq!(meta["scale"], "1");
    assert!(
        meta["app"].as_str().unwrap().contains("voxelsplat"),
        "not Aseprite's own name"
    );
    let tags = meta["frameTags"].as_array().unwrap();
    assert_eq!(
        tags[0],
        json!({"name": "Idle_down", "from": 0, "to": 1, "direction": "forward", "color": "#000000ff"})
    );
    assert_eq!(
        tags[3],
        json!({"name": "Walk_up_left", "from": 7, "to": 9, "direction": "forward", "repeat": "1", "color": "#000000ff"})
    );
    assert_eq!(meta["slices"][0]["name"], "origin");
    assert_eq!(
        meta["slices"][0]["keys"],
        json!([{"frame": 0, "bounds": {"x": 0, "y": 0, "w": 32, "h": 48}, "pivot": {"x": 16, "y": 40}}])
    );
}

#[test]
fn texturepacker_json_has_named_frames_with_a_pivot() {
    let (name, text) = text(&sidecar(), Format::TexturePacker);
    assert_eq!(name, "fox.atlas.json");
    let json: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(json["frames"].as_object().unwrap().len(), 10);
    let point = json!({"x": 0.5, "y": 0.833333});
    assert_eq!(
        json["frames"]["Walk_up_left_1"],
        json!({
            "frame": {"x": 38, "y": 158, "w": 32, "h": 48},
            "rotated": false, "trimmed": false,
            "spriteSourceSize": {"x": 0, "y": 0, "w": 32, "h": 48},
            "sourceSize": {"w": 32, "h": 48},
            "pivot": point, "anchor": point,
        })
    );
    assert_eq!(
        json["animations"]["Idle_up_left"],
        json!(["Idle_up_left_0", "Idle_up_left_1"])
    );
    assert_eq!(json["meta"]["image"], "fox.png");
    assert_eq!(json["meta"]["size"], json!({"w": 128, "h": 256}));
    assert_eq!(json["meta"]["scale"], "1");
    // Numbers have the same length, so the frames sort in order.
    let mut long = sidecar();
    long["rows"].as_array_mut().unwrap().pop();
    let frames: Vec<Value> = (0..12).map(|i| json!({"x": i, "y": 0})).collect();
    long["frames"] = json!(frames);
    long["clips"] = json!([{"name": "Run", "first": 0, "frame_count": 12, "fps": 12.0, "loop": true, "times": []}]);
    let (_, text) = self::text(&long, Format::TexturePacker);
    let json: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(json["animations"]["Run"][3], "Run_03");
    assert_eq!(json["frames"]["Run_11"]["frame"]["x"], 11);
}

#[test]
fn godot_gets_sprite_frames() {
    let mut plain = sidecar();
    plain["clips"].as_array_mut().unwrap().remove(1);
    plain["rows"].as_array_mut().unwrap().pop();
    plain["frames"] = json!([{"x": 2, "y": 2}, {"x": 38, "y": 2}]);
    plain["files"].as_object_mut().unwrap().remove("normal");
    let (name, text) = text(&plain, Format::Godot);
    assert_eq!(name, "fox.tres");
    let expected = r#"[gd_resource type="SpriteFrames" format=3]

[ext_resource type="Texture2D" path="fox.png" id="1"]

[sub_resource type="AtlasTexture" id="frame_0"]
atlas = ExtResource("1")
region = Rect2(2, 2, 32, 48)

[sub_resource type="AtlasTexture" id="frame_1"]
atlas = ExtResource("1")
region = Rect2(38, 2, 32, 48)

[resource]
animations = [{
"frames": [{
"duration": 1.0,
"texture": SubResource("frame_0")
}, {
"duration": 1.0,
"texture": SubResource("frame_1")
}],
"loop": true,
"name": &"Idle",
"speed": 4.0
}]
metadata/origin = Vector2(16, 40)
"#;
    assert_eq!(text, expected);

    // A normal map in screen space lights the sprite through a CanvasTexture.
    let (_, lit) = self::text(&sidecar(), Format::Godot);
    assert!(lit.contains("[ext_resource type=\"Texture2D\" path=\"fox_normal.png\" id=\"2\"]"));
    assert!(lit.contains(
        "[sub_resource type=\"CanvasTexture\" id=\"lit\"]\ndiffuse_texture = ExtResource(\"1\")\nnormal_texture = ExtResource(\"2\")\n"
    ));
    assert!(lit.contains("atlas = SubResource(\"lit\")") && !lit.contains("atlas = ExtResource"));
    assert_eq!(lit.matches("\"name\": &\"").count(), 4);
    assert!(lit.contains("\"loop\": false,\n\"name\": &\"Walk_down\",\n\"speed\": 12.0"));
    // Normals in world space are no normal map.
    let mut world = sidecar();
    world["normal_space"] = json!("world");
    assert!(
        !self::text(&world, Format::Godot)
            .1
            .contains("CanvasTexture")
    );
    // Names are written as Godot strings.
    let mut odd = sidecar();
    odd["clips"][0]["name"] = json!("say \"hi\"\\");
    assert!(
        self::text(&odd, Format::Godot)
            .1
            .contains(r#"&"say \"hi\"\\_down""#)
    );
}

#[test]
fn older_sheets_work_too() {
    // The web page's and the command line's format 1.
    let old = json!({
        "generator": "voxelsplat-web 0.2.0", "model": "fox", "animation": "Walk",
        "frame_count": 3, "frame_size": [32, 48], "origin": [16, 40], "fps": 12, "loop": false,
        "times": [0, 0.083333, 0.166667], "columns": 3,
        "rows": [{"row": 0, "camera": "iso", "rotation_steps": 0}, {"row": 1, "camera": "iso", "rotation_steps": 1}],
        "image_size": [96, 96], "scale": 1, "frame_offsets": [], "files": {"color": "fox_Walk.png"},
    });
    let list = animations(&sheet(&old));
    assert_eq!(
        list.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(),
        ["Walk_front_right", "Walk_back_right"]
    );
    let json: Value = serde_json::from_str(&text(&old, Format::Aseprite).1).unwrap();
    assert_eq!(
        json["frames"][4]["frame"],
        json!({"x": 32, "y": 48, "w": 32, "h": 48})
    );
    // The Blender extension's: one row, no names. The file's own name stands in.
    let blender = json!({
        "frame_count": 2, "frame_size": [10, 12], "origin": [5, 11], "fps": 24,
        "grid": {"voxel_size": 0.5}, "frame_offsets": [{"x": 0, "y": 0}, {"x": 0, "y": 0}],
    });
    let sheet = Sheet::from_json(&blender.to_string(), "door open").unwrap();
    assert_eq!(animations(&sheet)[0].name, "door open");
    let file = &export(&sheet, Format::Aseprite).unwrap()[0];
    assert_eq!(file.name, "door open.aseprite.json");
    let Content::Text(text) = &file.content else {
        panic!()
    };
    let json: Value = serde_json::from_str(text).unwrap();
    assert_eq!(json["meta"]["image"], "door open.png");
    assert_eq!(json["meta"]["size"], json!({"w": 20, "h": 12}));
}

#[test]
fn broken_sheets_are_errors() {
    let bad = |edit: &dyn Fn(&mut Value)| {
        let mut value = sidecar();
        edit(&mut value);
        Sheet::from_json(&value.to_string(), "fox")
            .unwrap_err()
            .to_string()
    };
    assert!(bad(&|v| v["format"] = json!(3)).contains("3"));
    assert!(bad(&|v| v["clips"][1]["first"] = json!(5)).contains("frames"));
    assert!(bad(&|v| v["frames"][9]["x"] = json!(120)).contains("frame 9"));
    assert!(bad(&|v| v["clips"][0]["fps"] = json!(0)).contains("fps"));
    assert!(bad(&|v| v["frame_size"] = json!([0, 48])).contains("frame_size"));
    assert!(bad(&|v| v["files"] = json!({})).contains("color"));
    assert!(Sheet::from_json("[]", "x").is_err());
    assert!(Sheet::from_json("{}", "x").is_err());
}
