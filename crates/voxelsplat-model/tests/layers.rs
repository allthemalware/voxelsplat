// CONTRACT
//! Parts with images of their own (docs/layers.md).

mod common;

use std::collections::BTreeMap;

use common::*;
use serde_json::{Value, json};
use voxelsplat_core::render::Image;
use voxelsplat_model::{ClipSheets, Model, ModelSettings, render_model};

type Pixels = BTreeMap<[i32; 2], [u8; 4]>;

fn settings(extra: &Value) -> ModelSettings {
    let mut base = json!({
        "voxels_per_tile": 8, "fit_by": "origin",
        "render": {"tile_px": 16, "splat_px": 2, "outline": [1, 2, 3], "camera": {"kind": "iso"}},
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
    let settings = settings(&extra);
    let one = render_model(model, &settings, 1).unwrap();
    let four = render_model(model, &settings, 4).unwrap();
    assert_eq!(one[0].images, four[0].images);
    assert_eq!(one[0].layers, four[0].layers);
    assert_eq!(one[0].sidecar, four[0].sidecar);
    one.into_iter().next().unwrap()
}

fn with(mut settings: Value, key: &str, value: Value) -> Value {
    settings[key] = value;
    settings
}

/// A body with a sword before it and a shield beside it, or only some of the three.
fn figure(names: &[&str]) -> Model {
    figure_with(names, true, |_| {})
}

/// The figure with changes to its document. Objects that are not placed `apart` have no
/// transform of their own, so they count as one part.
fn figure_with(names: &[&str], apart: bool, change: impl Fn(&mut Value)) -> Model {
    let mut b = Builder::default();
    let (mut nodes, mut meshes, mut materials) = (Vec::new(), Vec::new(), Vec::new());
    for (name, material, centre, half) in [
        ("Body", "ash", [0.0, 0.8, 0.0], [0.3, 0.8, 0.3]),
        ("Sword", "rust", [0.1, 0.7, 0.5], [0.6, 0.1, 0.1]),
        ("Shield", "bone", [0.45, 0.8, 0.1], [0.1, 0.4, 0.4]),
    ] {
        if !names.contains(&name) {
            continue;
        }
        let (p, i) = box_geometry(if apart { [0.0; 3] } else { centre }, half);
        let (pos, idx) = (b.positions(&p), b.indices(&i));
        let place = if apart { centre } else { [0.0; 3] };
        nodes.push(json!({"name": name, "mesh": meshes.len(), "translation": place}));
        meshes.push(json!({"primitives": [
            {"attributes": {"POSITION": pos}, "indices": idx, "material": materials.len()}
        ]}));
        materials.push(json!({"name": material}));
    }
    let mut doc = json!({
        "scene": 0, "scenes": [{"nodes": (0..nodes.len()).collect::<Vec<_>>()}],
        "nodes": nodes, "meshes": meshes, "materials": materials,
    });
    change(&mut doc);
    let glb = b.glb(doc);
    Model::from_glb(&glb).unwrap().with_name("figure")
}

/// The trap, whose blade turns above its base, with changes to its document.
fn trap(change: impl Fn(&mut Value)) -> Model {
    let bytes = rigid_trap();
    let length = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let mut root: Value = serde_json::from_slice(&bytes[20..20 + length]).unwrap();
    change(&mut root);
    Model::from_glb(&glb(&root, &bytes[20 + length + 8..]))
        .unwrap()
        .with_name("trap")
}

/// The drawn pixels of one frame of an image, measured from the sheet's origin.
fn ink(sheet: &ClipSheets, image: &Image, frame: usize) -> Pixels {
    let whole = |v: &Value| v.as_i64().unwrap() as i32;
    let at = &sheet.sidecar["frames"][frame];
    let (origin, size) = (&sheet.sidecar["origin"], &sheet.sidecar["frame_size"]);
    let mut found = BTreeMap::new();
    for y in 0..whole(&size[1]) {
        for x in 0..whole(&size[0]) {
            let p = image.pixel((whole(&at["x"]) + x) as u32, (whole(&at["y"]) + y) as u32);
            if p[3] > 0 {
                found.insert([x - whole(&origin[0]), y - whole(&origin[1])], p);
            }
        }
    }
    found
}

/// A pass of the sheet with a layer drawn over it.
fn over(sheet: &ClipSheets, layer: &str, pass: &str, frame: usize) -> Pixels {
    let mut all = ink(sheet, &sheet.images[pass], frame);
    all.extend(ink(sheet, &sheet.layers[layer][pass], frame));
    all
}

fn frames(sheet: &ClipSheets) -> usize {
    sheet.sidecar["frames"].as_array().unwrap().len()
}

#[test]
fn a_layer_over_the_sheet_is_the_whole_model() {
    let looks = [
        json!({}),
        json!({"outline": null}),
        json!({"sort": "splat"}),
        json!({"camera": {"kind": "tilt", "ground": 0.6}, "sort": "splat"}),
        json!({"camera": {"kind": "top"}, "separation": {"px": 1, "color": [9, 9, 9]}}),
        json!({"separation": {"px": 1, "color": [9, 9, 9]},
            "palette_lock": {"colors": [[0, 0, 0], [90, 60, 40], [200, 190, 170]], "dither": "ordered"}}),
    ];
    for look in looks {
        let extra =
            json!({"views": [0, 1, 2, 3], "clips": [{"name": "swing", "fps": 4}], "render": look});
        let whole = render(&trap(|_| {}), extra.clone());
        let parts = json!({"Blade": {"layer": "blade"}});
        let apart = render(&trap(|_| {}), with(extra, "parts", parts));
        assert_eq!(frames(&apart), 16);
        let mut hidden = false;
        for frame in 0..16 {
            let expected = ink(&whole, &whole.images["color"], frame);
            assert!(
                over(&apart, "blade", "color", frame) == expected,
                "{look} {frame}"
            );
            let body = ink(&apart, &apart.images["color"], frame);
            hidden |= body != expected;
        }
        assert!(hidden, "{look}: the sheet itself lacks the blade");
    }
}

#[test]
fn every_layer_is_cut_against_the_body_alone() {
    let views = json!({"views": [0, 1, 2, 3]});
    let parts = json!({"Sword": {"layer": "sword"}, "Shield": {"layer": "shield"}});
    let all = render(
        &figure(&["Body", "Sword", "Shield"]),
        with(views.clone(), "parts", parts),
    );
    let body = render(&figure(&["Body"]), views.clone());
    let armed = render(&figure(&["Body", "Sword"]), views.clone());
    let guarded = render(&figure(&["Body", "Shield"]), views);
    assert_eq!(all.layers.keys().collect::<Vec<_>>(), ["shield", "sword"]);
    let mut behind = false;
    for view in 0..4 {
        let plain = ink(&body, &body.images["color"], view);
        assert_eq!(ink(&all, &all.images["color"], view), plain);
        assert_eq!(
            over(&all, "sword", "color", view),
            ink(&armed, &armed.images["color"], view)
        );
        assert_eq!(
            over(&all, "shield", "color", view),
            ink(&guarded, &guarded.images["color"], view)
        );
        let sword = ink(&all, &all.layers["sword"]["color"], view);
        behind |= sword
            .keys()
            .all(|at| !plain.contains_key(at) || plain[at][..3] == [1, 2, 3]);
    }
    assert!(behind, "in one view the body stands before the sword");
}

#[test]
fn a_layer_takes_one_object_out_of_a_part_of_several() {
    let all = ["Body", "Sword", "Shield"];
    let same = |a: &ClipSheets, b: &ClipSheets| {
        (0..2).all(|view| ink(a, &a.images["color"], view) == ink(b, &b.images["color"], view))
    };
    let views = json!({"views": [0, 2]});
    let one = figure_with(&all, false, |_| {});
    assert_eq!(one.info().parts.len(), 1);
    let sword = with(views.clone(), "parts", json!({"Sword": {"layer": "sword"}}));
    let apart = render(&one, sword);
    let rest = render(
        &figure_with(&["Body", "Shield"], false, |_| {}),
        views.clone(),
    );
    assert!(same(&apart, &rest), "the sheet shows the other two");
    assert!(!ink(&apart, &apart.layers["sword"]["color"], 0).is_empty());

    // The settings put the sword back and take the shield out: as many parts, but others.
    let marked = figure_with(&all, false, |doc| {
        doc["nodes"][1]["extras"] = json!({"voxelsplat": {"layer": "sword"}});
    });
    assert_eq!(marked.info().parts.len(), 2);
    let parts = json!({"Sword": {"layer": ""}, "Shield": {"layer": "shield"}});
    let changed = render(&marked, with(views.clone(), "parts", parts));
    let rest = render(&figure_with(&["Body", "Sword"], false, |_| {}), views);
    assert_eq!(changed.layers.keys().collect::<Vec<_>>(), ["shield"]);
    assert!(same(&changed, &rest), "the sheet shows body and sword");
}

#[test]
fn armour_on_the_same_skeleton_can_be_a_layer() {
    // The armour bends with the bar: skinned to the same joints, they count as one part.
    let bytes = skinned_bar();
    let length = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let mut root: Value = serde_json::from_slice(&bytes[20..20 + length]).unwrap();
    let mut mesh = root["meshes"][0].clone();
    mesh["primitives"][0]["material"] = json!(1);
    root["meshes"].as_array_mut().unwrap().push(mesh);
    root["materials"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name": "rust"}));
    let armour = json!({"name": "Armour", "mesh": 1, "skin": 0});
    root["nodes"].as_array_mut().unwrap().push(armour);
    root["scenes"][0]["nodes"]
        .as_array_mut()
        .unwrap()
        .push(json!(3));
    let both = Model::from_glb(&glb(&root, &bytes[20 + length + 8..])).unwrap();
    assert_eq!(both.info().parts.len(), 1);
    let bar = Model::from_glb(&bytes).unwrap();

    let extra = json!({"clips": [{"name": "bend", "fps": 3}], "views": [0, 1]});
    let plain = render(&bar, extra.clone());
    let apart = render(
        &both,
        with(extra, "parts", json!({"Armour": {"layer": "armour"}})),
    );
    for frame in 0..frames(&plain) {
        let body = ink(&plain, &plain.images["color"], frame);
        assert!(
            ink(&apart, &apart.images["color"], frame) == body,
            "frame {frame}"
        );
        assert!(!ink(&apart, &apart.layers["armour"]["color"], frame).is_empty());
    }
}

#[test]
fn a_layer_keeps_pixels_of_the_same_colour() {
    // Blade and base look alike from the top, so comparing pictures would lose the blade.
    let extra = json!({
        "passes": ["part_id"], "clips": [{"name": "swing", "fps": 4}],
        "roles": {"materials": {"rust": "ash"}}, "parts": {"Blade": {"layer": "blade"}},
        "render": {"outline": null, "camera": {"kind": "top"}, "look": {"fleck_light": 0, "fleck_dark": 0}},
    });
    let apart = render(&trap(|_| {}), extra.clone());
    let whole = render(&trap(|_| {}), with(extra, "parts", json!({})));
    for frame in 0..4 {
        let id = ink(&whole, &whole.images["part_id"], frame);
        let blade: Vec<_> = id
            .iter()
            .filter(|(_, p)| p[0] == 2)
            .map(|(at, _)| *at)
            .collect();
        assert!(!blade.is_empty());
        let layer = ink(&apart, &apart.layers["blade"]["color"], frame);
        assert_eq!(layer.keys().copied().collect::<Vec<_>>(), blade);
        assert!(
            ink(&apart, &apart.images["part_id"], frame)
                .values()
                .all(|p| p[0] == 1)
        );
        assert!(
            ink(&apart, &apart.layers["blade"]["part_id"], frame)
                .values()
                .all(|p| p[0] == 2)
        );
    }
}

#[test]
fn layers_have_every_pass_in_the_same_layout() {
    let passes = [
        "normal", "depth", "part_id", "emission", "specular", "roles", "shadow",
    ];
    let extra = json!({
        "passes": passes, "views": [0, 1], "scale": 2, "sheet": {"spacing": 2, "extrude": 1},
        "clips": [{"name": "swing", "fps": 4}], "shadow": {"to": [0.7, 0.2]},
        "points": {"tip": "Blade"}, "boxes": true,
    });
    let parts = json!({"Blade": {"layer": "blade"}});
    let apart = render(&trap(|_| {}), with(extra.clone(), "parts", parts));
    let whole = render(&trap(|_| {}), extra);

    let files = &apart.sidecar["layers"]["blade"];
    assert_eq!(files["color"], "trap_swing_blade.png");
    assert_eq!(files["normal"], "trap_swing_blade_normal.png");
    assert_eq!(files["part_id"], "trap_swing_blade_id.png");
    assert_eq!(files.as_object().unwrap().len(), 8);
    let written: Vec<String> = apart
        .files()
        .unwrap()
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    assert_eq!(written.len(), 17);
    for name in files.as_object().unwrap().values() {
        assert!(
            written.iter().any(|w| w == name.as_str().unwrap()),
            "{name}"
        );
    }

    let size = |i: &Image| [i.width, i.height];
    let layer = &apart.layers["blade"];
    assert!(
        layer
            .values()
            .chain(apart.images.values())
            .all(|i| size(i) == size(&apart.images["color"]))
    );
    assert_eq!(
        apart.sidecar["points"],
        whole_moved(&whole, &apart, "points")
    );
    assert_eq!(apart.sidecar["boxes"], whole_moved(&whole, &apart, "boxes"));
    assert_eq!(apart.sidecar["roles"], whole.sidecar["roles"]);

    for frame in 0..frames(&apart) {
        let colour = ink(&apart, &layer["color"], frame);
        let id = ink(&whole, &whole.images["part_id"], frame);
        for pass in [
            "normal", "depth", "part_id", "emission", "specular", "roles",
        ] {
            let got = ink(&apart, &layer[pass], frame);
            let expected = ink(&whole, &whole.images[pass], frame);
            assert!(got.keys().all(|at| colour.contains_key(at)), "{pass}");
            for at in id.iter().filter(|(_, p)| p[0] == 2).map(|(at, _)| at) {
                if colour.contains_key(at) {
                    assert_eq!(got.get(at), expected.get(at), "{pass} {at:?}");
                }
            }
        }
        // The two shadows share no pixel and are the whole shadow together.
        let own = ink(&apart, &layer["shadow"], frame);
        let body = ink(&apart, &apart.images["shadow"], frame);
        assert!(own.keys().all(|at| !body.contains_key(at)));
        assert_eq!(
            over(&apart, "blade", "shadow", frame),
            ink(&whole, &whole.images["shadow"], frame)
        );
    }
}

/// Points or boxes of `from`, moved to where `to` has its origin.
fn whole_moved(from: &ClipSheets, to: &ClipSheets, key: &str) -> Value {
    let number = |s: &ClipSheets, k: usize| s.sidecar["origin"][k].as_f64().unwrap();
    let by = [0, 1].map(|k| number(to, k) - number(from, k));
    assert_eq!(by, [0.0, 0.0], "the cells are those of the whole model");
    from.sidecar[key].clone()
}

#[test]
fn the_model_can_name_layers_and_the_settings_win() {
    let marked = trap(|doc| {
        doc["nodes"][1]["extras"] = json!({"voxelsplat": {"strike": true, "layer": "arm-2"}});
    });
    let clips = json!({"clips": [{"name": "swing", "fps": 4}]});
    let sheet = render(&marked, clips.clone());
    assert_eq!(sheet.layers.keys().collect::<Vec<_>>(), ["arm-2"]);
    let other = render(
        &marked,
        with(clips.clone(), "parts", json!({"Blade": {"layer": "x"}})),
    );
    assert_eq!(other.layers.keys().collect::<Vec<_>>(), ["x"]);
    let none = render(
        &marked,
        with(clips.clone(), "parts", json!({"Blade": {"layer": ""}})),
    );
    let plain = render(&trap(|_| {}), clips);
    assert!(none.layers.is_empty() && plain.layers.is_empty());
    assert_eq!(
        (none.images, none.sidecar),
        (plain.images, plain.sidecar.clone())
    );
    assert!(plain.sidecar.get("layers").is_none());

    // A name in the model that can't be used is left out with a warning.
    let odd = trap(|doc| doc["nodes"][1]["extras"] = json!({"voxelsplat": {"layer": "a/b"}}));
    assert!(
        odd.warnings().iter().any(|w| w.contains("layer")),
        "{:?}",
        odd.warnings()
    );
}

#[test]
fn names_that_would_mix_up_files_are_refused() {
    for name in [
        "normal", "id", "part_id", "color", "roles", "shadow", "a b", "a_b", "../x", "ä",
    ] {
        let text = json!({"parts": {"Blade": {"layer": name}}}).to_string();
        let error = ModelSettings::from_json(&text).expect_err(name).to_string();
        assert!(error.contains("layer") && error.contains(name), "{error}");
    }
    let text = json!({"parts": {"Blade": {"layer": "blade"}}, "render": {"ascii": {}}}).to_string();
    let error = ModelSettings::from_json(&text)
        .expect_err("ascii")
        .to_string();
    assert!(
        error.contains("ascii") && error.contains("layer"),
        "{error}"
    );

    // The clip `swing_blade` and the layer `blade` of `swing` would both be trap_swing_blade.png.
    let twice = trap(|doc| {
        let mut again = doc["animations"][0].clone();
        again["name"] = json!("swing_blade");
        doc["animations"].as_array_mut().unwrap().push(again);
    });
    let settings = settings(&json!({"parts": {"Blade": {"layer": "blade"}}}));
    let error = render_model(&twice, &settings, 1).unwrap_err().to_string();
    assert!(error.contains("trap_swing_blade.png"), "{error}");
}
