// CONTRACT
//! The shadow and role sheets (docs/shadow-roles.md).

mod common;

use common::*;
use serde_json::{Value, json};
use voxelsplat_core::render::Image;
use voxelsplat_model::{ClipSheets, Model, ModelSettings, render_model};

fn settings(extra: Value) -> ModelSettings {
    let mut base = json!({
        "voxels_per_tile": 8,
        "render": {"tile_px": 16, "splat_px": 2, "snap": "stable", "outline": null, "camera": {"kind": "top"}},
    });
    for (key, value) in extra.as_object().unwrap() {
        if key == "render" {
            for (k, v) in value.as_object().unwrap() {
                base["render"][k] = v.clone();
            }
        } else {
            base[key] = value.clone();
        }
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

/// A box one unit wide and deep and two high, with its middle at the model's origin. It is a
/// little smaller, so that it does not touch the cells around it.
fn tower() -> Model {
    let mut b = Builder::default();
    let (p, i) = box_geometry([0.0; 3], [0.49, 0.99, 0.49]);
    let (pos, idx) = (b.positions(&p), b.indices(&i));
    let glb = b.glb(json!({
        "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [{"name": "Tower", "mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": pos}, "indices": idx}]}]
    }));
    Model::from_glb(&glb).unwrap().with_name("tower")
}

/// The trap with other extras on its blade.
fn with_blade_extras(extras: Value) -> Vec<u8> {
    let bytes = rigid_trap();
    let length = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let mut root: Value = serde_json::from_slice(&bytes[20..20 + length]).unwrap();
    root["nodes"][1]["extras"] = extras;
    glb(&root, &bytes[20 + length + 8..])
}

fn trap() -> Model {
    Model::from_glb(&rigid_trap()).unwrap().with_name("trap")
}

/// The drawn pixels of one frame, measured from the sheet's origin.
fn ink(sheet: &ClipSheets, pass: &str, frame: usize) -> Vec<([i32; 2], [u8; 4])> {
    let image: &Image = &sheet.images[pass];
    let whole = |v: &Value| v.as_i64().unwrap() as i32;
    let at = &sheet.sidecar["frames"][frame];
    let (origin, size) = (&sheet.sidecar["origin"], &sheet.sidecar["frame_size"]);
    let mut found = Vec::new();
    for y in 0..whole(&size[1]) {
        for x in 0..whole(&size[0]) {
            let p = image.pixel((whole(&at["x"]) + x) as u32, (whole(&at["y"]) + y) as u32);
            if p[3] > 0 {
                found.push(([x - whole(&origin[0]), y - whole(&origin[1])], p));
            }
        }
    }
    found
}

fn places(pixels: &[([i32; 2], [u8; 4])]) -> Vec<[i32; 2]> {
    pixels.iter().map(|(at, _)| *at).collect()
}

/// Left, top, right and bottom, the last two past the last pixel.
fn bounds(places: &[[i32; 2]]) -> [i32; 4] {
    let of = |k: usize| places.iter().map(move |p| p[k]);
    [
        of(0).min().unwrap(),
        of(1).min().unwrap(),
        of(0).max().unwrap() + 1,
        of(1).max().unwrap() + 1,
    ]
}

fn near(a: [i32; 4], b: [i32; 4]) {
    assert!(
        a.iter().zip(&b).all(|(a, b)| (a - b).abs() <= 2),
        "{a:?} is not {b:?}"
    );
}

/// Stands the tower on the ground, two tiles high. A little less, so that its top does not
/// touch the cells above.
const FITTED: &str = "height";
const HIGH: f64 = 1.98;

#[test]
fn from_straight_above_the_shadow_is_the_outline_seen_from_above() {
    let sheet = render(
        &tower(),
        json!({"passes": ["shadow"], "size": HIGH, "fit_by": FITTED}),
    );
    let shadow = ink(&sheet, "shadow", 0);
    assert!(shadow.iter().all(|(_, p)| *p == [0, 0, 0, 255]));
    assert_eq!(places(&shadow), places(&ink(&sheet, "color", 0)));
    assert_eq!(shadow.len(), 16 * 16);
    assert_eq!(sheet.sidecar["files"]["shadow"], "tower_still_shadow.png");
    assert!(
        sheet
            .files()
            .unwrap()
            .iter()
            .any(|(name, _)| name == "tower_still_shadow.png")
    );
}

#[test]
fn the_light_pushes_the_shadow_across_the_picture() {
    // Two tiles high: the top's shadow lies twice `to` away. A tile is 16 pixels.
    let at = |to: Value, camera: Value| {
        let sheet = render(
            &tower(),
            json!({"passes": ["shadow"], "size": HIGH, "fit_by": FITTED, "shadow": {"to": to}, "render": {"camera": camera}}),
        );
        bounds(&places(&ink(&sheet, "shadow", 0)))
    };
    let top = json!({"kind": "top"});
    near(at(json!([0.5, 0]), top.clone()), [-8, -8, 24, 8]);
    near(at(json!([-0.5, 0]), top.clone()), [-24, -8, 8, 8]);
    near(at(json!([0, 0.5]), top.clone()), [-8, -8, 8, 24]);
    near(at(json!([0.25, -0.5]), top), [-8, -24, 16, 8]);
    // The ground is half as deep in this picture.
    let tilt = json!({"kind": "tilt", "ground": 0.5});
    near(at(json!([0.5, 0.5]), tilt), [-8, -4, 24, 12]);
    // Across an iso picture a tile is 1/sqrt(2) as wide as its diamond.
    let iso = json!({"kind": "iso"});
    let [left, _, right, _] = at(json!([1, 0]), iso.clone());
    let [plain_left, _, plain_right, _] = at(json!([0, 0]), iso);
    assert!((left - plain_left).abs() <= 2);
    let moved = f64::from(right - plain_right);
    assert!(
        (moved - 2.0 * 16.0 / 2.0_f64.sqrt()).abs() <= 2.0,
        "{moved}"
    );
}

#[test]
fn a_shadow_has_no_holes() {
    for camera in [
        json!({"kind": "iso"}),
        json!({"kind": "tilt", "ground": 0.7}),
        json!({"kind": "top"}),
    ] {
        for splat in [1, 2] {
            let sheet = render(
                &tower(),
                json!({
                    "passes": ["shadow"], "size": HIGH, "fit_by": FITTED, "voxels_per_tile": 4,
                    "shadow": {"to": [0.9, 0.4]}, "render": {"camera": camera, "splat_px": splat},
                }),
            );
            let all = places(&ink(&sheet, "shadow", 0));
            let [_, top, _, bottom] = bounds(&all);
            for y in top..bottom {
                let row: Vec<i32> = all.iter().filter(|p| p[1] == y).map(|p| p[0]).collect();
                let width = row.iter().max().unwrap() - row.iter().min().unwrap() + 1;
                assert_eq!(width as usize, row.len(), "{camera} {splat}: row {y}");
            }
        }
    }
}

#[test]
fn a_model_that_turns_keeps_its_shadow_on_one_side() {
    for camera in [
        json!({"kind": "iso"}),
        json!({"kind": "tilt", "ground": 0.5}),
    ] {
        let sheet = render(
            &tower(),
            json!({
                "passes": ["shadow"], "size": HIGH, "fit_by": FITTED, "views": [0, 1, 2, 3],
                "shadow": {"to": [0.5, 0.25]}, "render": {"camera": camera},
            }),
        );
        let first = places(&ink(&sheet, "shadow", 0));
        for view in 1..4 {
            assert_eq!(
                places(&ink(&sheet, "shadow", view)),
                first,
                "{camera} view {view}"
            );
        }
    }
}

#[test]
fn cells_grow_and_the_sprite_stays_as_it_was() {
    let extra = |passes: Value| {
        json!({"passes": passes, "views": [0, 1], "shadow": {"to": [3, 0.5]}, "sheet": {"spacing": 2},
            "clips": [{"name": "swing", "fps": 4}], "render": {"camera": {"kind": "iso"}, "outline": [9, 9, 9]}})
    };
    let plain = render(&trap(), extra(json!(["normal"])));
    let with = render(&trap(), extra(json!(["normal", "shadow"])));
    assert_eq!(plain.sidecar["frames"].as_array().unwrap().len(), 8);
    for frame in 0..8 {
        for pass in ["color", "normal"] {
            assert_eq!(
                ink(&plain, pass, frame),
                ink(&with, pass, frame),
                "{pass} {frame}"
            );
        }
    }
    let wide = |s: &ClipSheets| s.sidecar["frame_size"][0].as_u64().unwrap();
    assert!(wide(&with) > wide(&plain));
    let sizes: Vec<[u32; 2]> = with.images.values().map(|i| [i.width, i.height]).collect();
    assert!(sizes.iter().all(|s| *s == sizes[0]));
}

#[test]
fn parts_can_be_left_out_and_nothing_below_the_ground_counts() {
    // The blade lies above the base, so a light from its side throws its shadow past the base.
    let count = |parts: Value| -> usize {
        [[3, 0], [-3, 0], [0, 3], [0, -3]]
            .iter()
            .map(|to| {
                let sheet = render(
                    &trap(),
                    json!({"passes": ["shadow"], "clips": [{"name": "swing", "fps": 1}],
                        "shadow": {"to": to}, "parts": parts}),
                );
                ink(&sheet, "shadow", 0).len()
            })
            .sum()
    };
    let (all, less) = (count(json!({})), count(json!({"Blade": {"shadow": false}})));
    assert!(less < all, "{less} {all}");
    let marked = json!({"voxelsplat": {"strike": true, "shadow": false}});
    let bytes = with_blade_extras(marked);
    let marked = Model::from_glb(&bytes).unwrap().with_name("trap");
    let right = json!({"passes": ["shadow"], "clips": [{"name": "swing", "fps": 1}], "shadow": {"to": [3, 0]}});
    let mut by_settings = right.clone();
    by_settings["parts"] = json!({"Blade": {"shadow": false}});
    assert_eq!(
        render(&marked, right.clone()).images["shadow"],
        render(&trap(), by_settings).images["shadow"]
    );
    // The settings win over the model.
    let mut back = right.clone();
    back["parts"] = json!({"Blade": {"shadow": true}});
    assert_eq!(
        render(&marked, back).images["shadow"],
        render(&trap(), right).images["shadow"]
    );
    // Kept where it was modelled, the box reaches one tile below the ground and one above.
    let low = json!({"passes": ["shadow"], "fit_by": "origin", "shadow": {"to": [0.5, 0]}});
    let sheet = render(&tower(), low);
    near(bounds(&places(&ink(&sheet, "shadow", 0))), [-8, -8, 16, 8]);
}

#[test]
fn cameras_that_look_along_the_ground_are_refused() {
    for camera in [
        json!({"kind": "front"}),
        json!({"kind": "side"}),
        json!({"kind": "tilt", "ground": 0}),
    ] {
        let text = json!({"passes": ["shadow"], "render": {"camera": camera}}).to_string();
        let error = ModelSettings::from_json(&text)
            .expect_err("refused")
            .to_string();
        assert!(
            error.contains("shadow") && error.contains("camera"),
            "{error}"
        );
    }
    for to in [json!([1]), json!([1, null]), json!([17, 0])] {
        let text = json!({"passes": ["shadow"], "shadow": {"to": to}}).to_string();
        assert!(ModelSettings::from_json(&text).is_err());
    }
}

fn role_sheet(extra: Value) -> ClipSheets {
    let mut all = json!({
        "passes": ["roles", "part_id"], "views": [0, 1], "clips": [{"name": "swing", "fps": 4}],
        "render": {"camera": {"kind": "iso"}, "look": {"fleck_light": 0, "fleck_dark": 0}},
    });
    for (key, value) in extra.as_object().unwrap() {
        all[key] = value.clone();
    }
    render(&trap(), all)
}

#[test]
fn a_role_pixel_gives_the_colour_back() {
    let sheet = role_sheet(json!({}));
    let roles = sheet.sidecar["roles"].as_array().unwrap();
    let names: Vec<&str> = roles.iter().map(|r| r["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["ash", "rust"]);
    assert_eq!(sheet.sidecar["files"]["roles"], "trap_swing_roles.png");
    let colour = |number: u8| -> [f64; 3] {
        let entry = &roles[usize::from(number) - 1];
        assert_eq!(entry["number"], number);
        let hex = entry["color"].as_str().unwrap().strip_prefix('#').unwrap();
        [0, 2, 4].map(|i| f64::from(u8::from_str_radix(&hex[i..i + 2], 16).unwrap()))
    };
    let mut greens = std::collections::BTreeSet::new();
    for frame in 0..8 {
        let role = ink(&sheet, "roles", frame);
        let drawn = ink(&sheet, "color", frame);
        // Without outlines every drawn pixel has a role; the blade is rust and the base ash.
        assert_eq!(places(&role), places(&drawn));
        assert_eq!(places(&role), places(&ink(&sheet, "part_id", frame)));
        for ((_, r), ((_, c), (_, part))) in role
            .iter()
            .zip(drawn.iter().zip(&ink(&sheet, "part_id", frame)))
        {
            assert_eq!((r[0], r[2], r[3]), (part[0], 0, 255));
            greens.insert(r[1]);
            let base = colour(r[0]);
            for k in 0..3 {
                let again = base[k] * f64::from(r[1]) / 128.0;
                assert!(
                    (again - f64::from(c[k])).abs() <= 2.5,
                    "{r:?} {c:?} {base:?}"
                );
            }
        }
    }
    assert!(greens.contains(&128) && greens.len() >= 2, "{greens:?}");
}

#[test]
fn outlines_and_separation_lines_have_no_role() {
    let sheet = role_sheet(json!({
        "render": {"camera": {"kind": "iso"}, "outline": [1, 2, 3], "separation": {"px": 1, "color": [4, 5, 6]}}
    }));
    let role = places(&ink(&sheet, "roles", 0));
    let mut lines = 0;
    for (at, c) in ink(&sheet, "color", 0) {
        let line = c[..3] == [1, 2, 3] || c[..3] == [4, 5, 6];
        lines += usize::from(line);
        assert_eq!(role.contains(&at), !line, "{at:?} {c:?}");
    }
    assert!(lines > 0);
}

#[test]
fn a_palette_does_not_change_the_roles() {
    let plain = role_sheet(json!({}));
    let locked = role_sheet(json!({
        "render": {"camera": {"kind": "iso"}, "look": {"fleck_light": 0, "fleck_dark": 0},
            "palette_lock": {"colors": [[0, 0, 0], [255, 255, 255]]}}
    }));
    assert_eq!(plain.images["roles"], locked.images["roles"]);
    assert_eq!(plain.sidecar["roles"], locked.sidecar["roles"]);
}

#[test]
fn nothing_is_added_unasked() {
    let sheet = render(
        &trap(),
        json!({"shadow": {"to": [1, 1]}, "clips": [{"name": "swing", "fps": 4}]}),
    );
    assert!(sheet.sidecar.get("roles").is_none());
    assert_eq!(sheet.images.keys().collect::<Vec<_>>(), ["color"]);
    let bare = render(&trap(), json!({"clips": [{"name": "swing", "fps": 4}]}));
    assert_eq!((sheet.images, sheet.sidecar), (bare.images, bare.sidecar));
}
