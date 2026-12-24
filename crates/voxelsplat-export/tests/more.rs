// CONTRACT
//! Files for GameMaker, RPG Maker and Tiled (docs/export.md).

use serde_json::{Value, json};
use voxelsplat_export::{Content, File, Format, ImagePlan, Placed, Sheet, export};

/// Cells of 3 by 4 with the origin at 1,3, three frames to a line, 1 pixel of margin
/// and 2 of spacing, in an image padded to 32 by 128.
fn sidecar(clips: &[(&str, u32)], views: &[&str]) -> Value {
    let (mut frames, mut list, mut line) = (Vec::new(), Vec::new(), 0u32);
    for (name, count) in clips {
        list.push(json!({"name": name, "first": frames.len(), "frame_count": count, "fps": 8.0, "loop": true, "times": []}));
        for _ in views {
            for f in 0..*count {
                frames.push(json!({"x": 1 + (f % 3) * 5, "y": 1 + (line + f / 3) * 6}));
            }
            line += count.div_ceil(3);
        }
    }
    let rows: Vec<Value> = views
        .iter()
        .enumerate()
        .map(|(row, name)| json!({"row": row, "name": name, "camera": "tilt", "rotation_steps": 0}))
        .collect();
    json!({
        "format": 2, "model": "Mage", "animation": null, "files": {"color": "mage.png"},
        "image_size": [32, (1 + line * 6).max(128)], "frame_size": [3, 4], "origin": [1, 3], "columns": 3, "margin": 1, "spacing": 2,
        "clips": list, "frames": frames, "rows": rows,
    })
}

fn sheet(value: &Value) -> Sheet {
    Sheet::from_json(&value.to_string(), "mage").unwrap()
}

fn plan(file: &File) -> &ImagePlan {
    let Content::Image(plan) = &file.content else {
        panic!("{} is no image", file.name)
    };
    plan
}

const FOUR: [&str; 4] = ["tilt_down", "tilt_right", "tilt_up", "tilt_left"];

#[test]
fn every_format_is_listed() {
    let ids: Vec<&str> = Format::ALL.iter().map(|f| f.id()).collect();
    assert_eq!(
        ids,
        [
            "aseprite",
            "texturepacker",
            "godot",
            "gamemaker",
            "rpgmaker",
            "tiled"
        ]
    );
}

#[test]
fn a_plan_draws_cells_into_a_new_image() {
    let sheet = sheet(&sidecar(&[("Walk", 2)], &["tilt_down"]));
    // Each pixel holds its own position.
    let rgba: Vec<u8> = (0..128u32)
        .flat_map(|y| (0..32u32).flat_map(move |x| [x as u8, y as u8, 7, 255]))
        .collect();
    let plan = ImagePlan {
        source: "color".to_owned(),
        cell: [4, 3],
        columns: 2,
        cells: vec![
            Some(Placed {
                frame: 1,
                at: [1, 0],
            }),
            None,
            Some(Placed {
                frame: 0,
                at: [-1, 1],
            }),
        ],
    };
    let (w, h, out) = plan.draw(&sheet, 32, 128, &rgba).unwrap();
    assert_eq!((w, h, out.len()), (8, 6, 8 * 6 * 4));
    let pixel = |x: usize, y: usize| &out[(y * 8 + x) * 4..(y * 8 + x) * 4 + 4];
    assert_eq!(pixel(0, 0), [0, 0, 0, 0]);
    assert_eq!(pixel(1, 0), [6, 1, 7, 255], "frame 1 starts at 6,1");
    assert_eq!(pixel(3, 2), [8, 3, 7, 255], "its last row is cut off");
    assert_eq!(pixel(4, 0), [0, 0, 0, 0], "an empty cell");
    assert_eq!(pixel(0, 3), [0, 0, 0, 0], "moved down by one");
    assert_eq!(pixel(0, 4), [2, 1, 7, 255], "its first column is cut off");
    assert_eq!(
        pixel(2, 4),
        [0, 0, 0, 0],
        "nothing from outside the frame's cell"
    );
    assert!(
        plan.draw(&sheet, 31, 128, &rgba).is_err(),
        "not the sheet's size"
    );
}

#[test]
fn gamemaker_gets_strips_and_a_list_of_origins() {
    let names = |value: &Value| -> Vec<String> {
        export(&sheet(value), Format::GameMaker)
            .unwrap()
            .into_iter()
            .map(|f| f.name)
            .collect()
    };
    let two = sidecar(&[("Idle", 1), ("Walk slow", 4)], &["tilt_down", "tilt_up"]);
    assert_eq!(
        names(&two),
        [
            "mage_Idle_down_strip1.png",
            "mage_Idle_up_strip1.png",
            "mage_Walk_slow_down_strip4.png",
            "mage_Walk_slow_up_strip4.png",
            "mage.gamemaker.txt",
        ]
    );
    let files = export(&sheet(&two), Format::GameMaker).unwrap();
    let strip = plan(&files[3]);
    assert_eq!(
        (strip.source.as_str(), strip.cell, strip.columns),
        ("color", [3, 4], 4)
    );
    let frames: Vec<usize> = strip
        .cells
        .iter()
        .map(|c| c.as_ref().unwrap().frame)
        .collect();
    assert_eq!(frames, [6, 7, 8, 9]);
    assert!(strip.cells.iter().all(|c| c.as_ref().unwrap().at == [0, 0]));
    let Content::Text(list) = &files[4].content else {
        panic!()
    };
    let line = list
        .lines()
        .find(|l| l.contains("mage_Walk_slow_up"))
        .unwrap();
    assert!(
        line.contains("1, 3") && line.contains('8') && line.contains('4'),
        "{line}"
    );
    // One clip: the sheet is already named after it.
    assert_eq!(
        names(&sidecar(&[("Walk", 2)], &["tilt_down", "tilt_up"]))[0],
        "mage_down_strip2.png"
    );
    assert_eq!(
        names(&sidecar(&[("Walk", 2)], &["tilt_down"]))[0],
        "mage_strip2.png"
    );
}

#[test]
fn rpg_maker_gets_three_pictures_of_four_directions() {
    let files = export(&sheet(&sidecar(&[("Walk", 8)], &FOUR)), Format::RpgMaker).unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].name, "$mage.png");
    let one = plan(&files[0]);
    // The origin, 1 from the left and 2 from the right, comes to the middle; the
    // lower edge stays.
    assert_eq!((one.cell, one.columns, one.cells.len()), ([4, 4], 3, 12));
    let frames: Vec<usize> = one
        .cells
        .iter()
        .map(|c| c.as_ref().unwrap().frame)
        .collect();
    // Down, left, right, up; the frames 0, 2 and 4 of each.
    assert_eq!(frames, [0, 2, 4, 24, 26, 28, 8, 10, 12, 16, 18, 20]);
    assert!(one.cells.iter().all(|c| c.as_ref().unwrap().at == [1, 0]));

    // An idle clip stands; the eight directions of a sheet are not all needed.
    let eight = [
        "tilt_down",
        "tilt_down_right",
        "tilt_right",
        "tilt_up_right",
        "tilt_up",
        "tilt_up_left",
        "tilt_left",
        "tilt_down_left",
    ];
    let files = export(
        &sheet(&sidecar(&[("Idle_A", 2), ("Walk", 8)], &eight)),
        Format::RpgMaker,
    )
    .unwrap();
    let names: Vec<&str> = files.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["$mage_Idle_A.png", "$mage_Walk.png"]);
    let frame = |file: usize, cell: usize| plan(&files[file]).cells[cell].as_ref().unwrap().frame;
    // Idle's own frames: 0, 2 / 4 = 0 and 1.
    assert_eq!([frame(0, 0), frame(0, 1), frame(0, 2)], [0, 0, 1]);
    // Walk facing left is view 6; it starts at frame 16.
    assert_eq!(
        [frame(1, 3), frame(1, 4), frame(1, 5)],
        [16 + 48, 12, 16 + 52]
    );

    let front = sidecar(&[("Walk", 4)], &["front", "right", "back", "left"]);
    let files = export(&sheet(&front), Format::RpgMaker).unwrap();
    assert_eq!(
        plan(&files[0]).cells[3].as_ref().unwrap().frame,
        12,
        "left is the fourth view"
    );
    // A sheet with both cameras has what it takes too.
    let mut both = FOUR.to_vec();
    both.push("front");
    assert!(export(&sheet(&sidecar(&[("Walk", 4)], &both)), Format::RpgMaker).is_ok());
    let still = export(&sheet(&sidecar(&[("still", 1)], &FOUR)), Format::RpgMaker).unwrap();
    assert_eq!(plan(&still[0]).cells[2].as_ref().unwrap().frame, 0);
    let error = export(
        &sheet(&sidecar(&[("Walk", 4)], &["tilt_down", "tilt_up"])),
        Format::RpgMaker,
    )
    .unwrap_err()
    .to_string();
    assert!(
        error.contains("tilt_left") && error.contains("tilt_right"),
        "{error}"
    );
}

#[test]
fn tiled_counts_its_tiles_over_the_whole_image() {
    let mut value = sidecar(&[("Walk", 4)], &["tilt_down", "tilt_up"]);
    value["files"]["color"] = json!("a & \"b\".png");
    let files = export(&sheet(&value), Format::Tiled).unwrap();
    assert_eq!((files.len(), files[0].name.as_str()), (1, "mage.tsx"));
    let Content::Text(text) = &files[0].content else {
        panic!()
    };
    // (32 - 1 + 2) / (3 + 2) = 6 columns although a line holds 3 frames, and
    // (128 - 1 + 2) / (4 + 2) = 21 rows.
    let expected = r#"<?xml version="1.0" encoding="UTF-8"?>
<tileset version="1.10" name="mage" tilewidth="3" tileheight="4" spacing="2" margin="1" tilecount="126" columns="6" objectalignment="bottom">
 <tileoffset x="0" y="1"/>
 <image source="a &amp; &quot;b&quot;.png" width="32" height="128"/>
 <tile id="0">
  <properties>
   <property name="animation" value="Walk_down"/>
  </properties>
  <animation>
   <frame tileid="0" duration="125"/>
   <frame tileid="1" duration="125"/>
   <frame tileid="2" duration="125"/>
   <frame tileid="6" duration="125"/>
  </animation>
 </tile>
 <tile id="12">
  <properties>
   <property name="animation" value="Walk_up"/>
  </properties>
  <animation>
   <frame tileid="12" duration="125"/>
   <frame tileid="13" duration="125"/>
   <frame tileid="14" duration="125"/>
   <frame tileid="18" duration="125"/>
  </animation>
 </tile>
</tileset>
"#;
    assert_eq!(text, expected);
    // A single frame has a name but nothing to play.
    let files = export(
        &sheet(&sidecar(&[("still", 1)], &["tilt_down"])),
        Format::Tiled,
    )
    .unwrap();
    let Content::Text(text) = &files[0].content else {
        panic!()
    };
    assert!(text.contains("value=\"still\"") && !text.contains("<animation>"));
    // Frames off the grid Tiled cuts cannot be named.
    let mut odd = sidecar(&[("Walk", 2)], &["tilt_down"]);
    odd["frames"][1]["x"] = json!(7);
    assert!(
        export(&sheet(&odd), Format::Tiled)
            .unwrap_err()
            .to_string()
            .contains("frame 1")
    );
}
