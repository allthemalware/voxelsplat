mod common;

use common::*;
use serde_json::{Value, json};
use voxelsplat_model::{Model, ModelSettings, encode_png, frame_scenes, render_model};

fn settings(json: Value) -> ModelSettings {
    serde_json::from_value(json).unwrap()
}

fn bbox(scene: &voxelsplat_contract::Scene) -> ([f32; 3], [f32; 3]) {
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    for part in &scene.parts {
        for v in part.mesh.positions.chunks(3) {
            for k in 0..3 {
                lo[k] = lo[k].min(v[k]);
                hi[k] = hi[k].max(v[k]);
            }
        }
    }
    (lo, hi)
}

#[test]
fn rigid_trap_info_lists_clip_parts_and_roles() {
    let model = Model::from_glb(&rigid_trap()).unwrap();
    let info = model.info();
    assert_eq!(info.clips.len(), 1);
    assert_eq!(info.clips[0].name, "swing");
    assert!((info.clips[0].duration - 1.0).abs() < 1e-12);
    let ids: Vec<&str> = info.parts.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["Base", "Blade"]);
    assert!(info.parts.iter().all(|p| !p.skinned && !p.morphing));
    assert!(info.parts[1].strike);
    assert_eq!(info.parts[0].materials, ["ash"]);
    assert_eq!(info.parts[0].triangles, 12);
    let roles: Vec<Option<&str>> = info.materials.iter().map(|m| m.role).collect();
    assert_eq!(roles, [Some("ash"), Some("rust")]);
    assert!(!info.materials[0].textured);
    // Both materials name roles, so no colour is left to group.
    assert!(info.palette.is_empty());
    // Fitted at 3 tiles along the longest side.
    let longest = info.bounds.size.iter().cloned().fold(0.0, f64::max);
    assert!((longest - 3.0).abs() < 1e-9);
    // And the info serializes.
    serde_json::to_string(&info).unwrap();
}

#[test]
fn rigid_trap_renders_thirteen_frames_with_a_sidecar() {
    let model = Model::from_glb(&rigid_trap())
        .unwrap()
        .with_name("spike trap");
    let s = settings(json!({
        "voxels_per_tile": 8,
        "clips": [{"name": "swing", "fps": 12, "loop": false}],
        "passes": ["normal", "depth", "part_id", "emission"]
    }));
    let sheets = render_model(&model, &s, 2).unwrap();
    assert_eq!(sheets.len(), 1);
    let sheet = &sheets[0];
    assert_eq!(sheet.clip, "swing");
    assert_eq!(sheet.base, "spike_trap_swing");
    let side = &sheet.sidecar;
    assert_eq!(side["frame_count"], 13);
    assert_eq!(side["fps"], 12.0);
    assert_eq!(side["loop"], false);
    assert_eq!(side["columns"], 13);
    assert_eq!(side["times"].as_array().unwrap().len(), 13);
    assert_eq!(side["rows"][0]["rotation_steps"], 0);
    assert!(side["frame_size"].is_array() && side["origin"].is_array());
    assert_eq!(side["frame_offsets"].as_array().unwrap().len(), 13);
    assert_eq!(side["files"]["color"], "spike_trap_swing.png");
    assert_eq!(side["files"]["part_id"], "spike_trap_swing_id.png");
    for pass in ["color", "normal", "depth", "part_id", "emission"] {
        let image = &sheet.images[pass];
        assert_eq!(image.width, sheet.images["color"].width, "{pass}");
        assert_eq!(side["image_size"][0], image.width);
    }
    let files = sheet.files().unwrap();
    let names: Vec<&str> = files.iter().map(|(n, _)| n.as_str()).collect();
    assert!(names.contains(&"spike_trap_swing.json"));
    assert!(names.contains(&"spike_trap_swing_depth.png"));
    // The blade moves: the first and last frame differ.
    let color = &sheet.images["color"];
    let cell = color.width as usize / 13;
    let row = |f: usize, y: usize| {
        let at = (y * color.width as usize + f * cell) * 4;
        color.rgba[at..at + cell * 4].to_vec()
    };
    let differs = (0..color.height as usize).any(|y| row(0, y) != row(12, y));
    assert!(differs);
}

#[test]
fn strike_flags_and_roles_reach_the_scenes() {
    let model = Model::from_glb(&rigid_trap()).unwrap();
    let s = settings(json!({"clips": [{"name": "swing", "loop": false}]}));
    let scenes = frame_scenes(&model, &s, "swing", 0).unwrap();
    assert_eq!(scenes.len(), 13);
    let scene = &scenes[6];
    assert_eq!(scene.parts[0].id, "Base");
    assert_eq!(scene.parts[0].role, "ash");
    assert!(!scene.parts[0].strike);
    assert_eq!(scene.parts[1].role, "rust");
    assert!(scene.parts[1].strike);
    scene.validate().unwrap();
    // The blade turns about its pivot: its transform changes, its mesh does not.
    assert_ne!(scenes[0].parts[1].transform, scenes[12].parts[1].transform);
    assert_eq!(scenes[0].parts[1].mesh, scenes[12].parts[1].mesh);

    // The settings can also mark a part by node name.
    let s = settings(json!({"parts": {"Base": {"strike": true}}}));
    let scenes = frame_scenes(&model, &s, "swing", 0).unwrap();
    assert!(scenes[0].parts[0].strike);
}

#[test]
fn views_make_rows_and_unknown_clips_list_the_choices() {
    let model = Model::from_glb(&rigid_trap()).unwrap();
    let s = settings(
        json!({"voxels_per_tile": 4, "views": [0, 1], "clips": [{"name": "swing", "fps": 4}]}),
    );
    let sheets = render_model(&model, &s, 1).unwrap();
    assert_eq!(sheets[0].sidecar["rows"].as_array().unwrap().len(), 2);
    assert_eq!(sheets[0].sidecar["rows"][1]["rotation_steps"], 1);

    let s = settings(json!({"clips": [{"name": "nope"}]}));
    let e = render_model(&model, &s, 1).unwrap_err().to_string();
    assert!(e.contains("nope") && e.contains("swing"), "{e}");
}

#[test]
fn a_model_without_animation_renders_one_still_frame() {
    let model = Model::from_glb(&tall_box()).unwrap().with_name("crate");
    let s = settings(json!({"voxels_per_tile": 8}));
    let sheets = render_model(&model, &s, 0).unwrap();
    assert_eq!(sheets[0].clip, "still");
    assert_eq!(sheets[0].base, "crate_still");
    assert_eq!(sheets[0].sidecar["frame_count"], 1);
    assert!(sheets[0].sidecar["animation"].is_null());
    assert_eq!(sheets[0].sidecar["loop"], false);
}

#[test]
fn skinned_bar_bends() {
    let model = Model::from_glb(&skinned_bar()).unwrap();
    let info = model.info();
    assert!(info.parts[0].skinned);
    let s = settings(
        json!({"voxels_per_tile": 8, "clips": [{"name": "bend", "fps": 4, "loop": false}]}),
    );
    let scenes = frame_scenes(&model, &s, "bend", 0).unwrap();
    let (first, last) = (&scenes[0], scenes.last().unwrap());
    assert_ne!(first.parts[0].mesh.positions, last.parts[0].mesh.positions);
    let (a, b) = (bbox(first), bbox(last));
    assert_ne!(a, b, "the bounds change as the bar bends");
    // Standing: tall and thin; bent about glTF Z, the top swings out along the scene's Y.
    assert!(a.1[2] - a.0[2] > a.1[1] - a.0[1]);
    assert!(b.1[1] - b.0[1] > 2.0 * (a.1[1] - a.0[1]));
    assert!(b.1[2] - b.0[2] < a.1[2] - a.0[2]);

    let sheets = render_model(&model, &s, 2).unwrap();
    let color = &sheets[0].images["color"];
    let n = sheets[0].sidecar["frame_count"].as_u64().unwrap() as usize;
    let cell = color.width as usize / n;
    let frame = |f: usize| -> Vec<u8> {
        (0..color.height as usize)
            .flat_map(|y| {
                let at = (y * color.width as usize + f * cell) * 4;
                color.rgba[at..at + cell * 4].to_vec()
            })
            .collect()
    };
    assert_ne!(frame(0), frame(n - 1));
}

#[test]
fn texture_colours_become_roles() {
    let pixels = [[220, 30, 30], [30, 200, 40], [40, 60, 230], [240, 240, 240]];
    let model = Model::from_glb(&textured_quads(pixels)).unwrap();
    let info = model.info();
    assert!(info.materials[0].textured);
    let mut found: Vec<[u8; 3]> = info.palette.iter().map(|p| p.colour).collect();
    found.sort();
    let mut want = pixels.to_vec();
    want.sort();
    assert_eq!(found, want);
    assert!(info.palette.iter().all(|p| (p.share - 0.25).abs() < 1e-9));

    let s = settings(json!({"roles": {"colours": ["bone"]}}));
    let scenes = frame_scenes(&model, &s, "still", 0).unwrap();
    let scene = &scenes[0];
    let part = &scene.parts[0];
    // Four equal colours: the first palette entry is a built-in role, the others are
    // numbered and carry their colour in the render palette.
    let mut all = vec![part.role.clone()];
    all.extend(part.mesh.role_table.clone());
    all.sort();
    assert_eq!(all, ["bone", "colour_02", "colour_03", "colour_04"]);
    let palette = &scene.render.as_ref().unwrap().palette;
    assert_eq!(palette.len(), 3);
    assert!(palette.contains_key("colour_02") && !palette.contains_key("bone"));

    // Settings win over the colour groups.
    let s = settings(json!({"render": {"palette": {"colour_02": [1, 2, 3]}}}));
    let scene = &frame_scenes(&model, &s, "still", 0).unwrap()[0];
    assert_eq!(
        scene.render.as_ref().unwrap().palette["colour_02"],
        [1, 2, 3]
    );
}

#[test]
fn material_roles_come_from_settings_then_names() {
    let model = Model::from_glb(&rigid_trap()).unwrap();
    let s = settings(json!({"roles": {"materials": {"ash": "frost", "rust": "copper"}}}));
    let scene = &frame_scenes(&model, &s, "swing", 0).unwrap()[0];
    assert_eq!(scene.parts[0].role, "frost");
    assert_eq!(scene.parts[1].role, "copper");
}

#[test]
fn facing_turns_the_front_to_plus_x() {
    let model = Model::from_glb(&tall_box()).unwrap();
    // (facing, the model's own front axis in glTF terms)
    for (facing, front) in [
        ("+z", [0.0, 0.0, 1.0]),
        ("-z", [0.0, 0.0, -1.0]),
        ("+x", [1.0, 0.0, 0.0]),
        ("-x", [-1.0, 0.0, 0.0]),
    ] {
        let s = settings(json!({"facing": facing, "size": 2, "fit_by": "longest"}));
        let fit = model.fit(&s);
        let m = fit.matrix;
        let dir = |v: [f64; 3]| {
            [0, 1, 2]
                .map(|r| (m[r * 4] * v[0] + m[r * 4 + 1] * v[1] + m[r * 4 + 2] * v[2]) / fit.scale)
        };
        let out = dir(front);
        assert!(
            (out[0] - 1.0).abs() < 1e-9 && out[1].abs() < 1e-9 && out[2].abs() < 1e-9,
            "{facing}: {out:?}"
        );
        let up = dir([0.0, 1.0, 0.0]);
        assert!((up[2] - 1.0).abs() < 1e-9, "{facing}: up {up:?}");
    }
    // The box is 2 long along glTF Z, so a model facing +Z is 2 tiles long along X.
    let s = settings(json!({"size": 2}));
    let fit = model.fit(&s);
    assert!(
        (fit.size[0] - 2.0).abs() < 1e-9
            && (fit.size[1] - 1.0).abs() < 1e-9
            && (fit.size[2] - 1.0).abs() < 1e-9
    );
    // Facing +X turns it so the long side lies along Y.
    let s = settings(json!({"size": 2, "facing": "+x"}));
    let fit = model.fit(&s);
    assert!((fit.size[1] - 2.0).abs() < 1e-9 && (fit.size[0] - 1.0).abs() < 1e-9);
    // Fitting by height measures the vertical extent instead.
    let s = settings(json!({"size": 2, "fit_by": "height"}));
    assert!((model.fit(&s).size[2] - 2.0).abs() < 1e-9);
    // It stands on the floor, centred.
    let fit = model.fit(&settings(json!({"size": 2})));
    assert_eq!(fit.min[2], 0.0);
    assert!((fit.min[0] + fit.max[0]).abs() < 1e-9);
}

#[test]
fn a_moving_rigid_part_keeps_every_material_role() {
    let model = Model::from_glb(&two_material_arm()).unwrap();
    let s = settings(json!({"clips": [{"name": "turn", "fps": 4, "loop": false}],
        "render": {"palette": {"rust": [200, 40, 0], "bone": [0, 220, 40]}, "look": {"fleck_light": 0, "fleck_dark": 0}}}));
    let sheets = render_model(&model, &s, 2).unwrap();
    let colour = &sheets[0].images["color"];
    // Both roles are drawn (their shades keep the dominant channel) in every frame of
    // the sheet, though the voxels were made once and moved.
    let reddish = colour
        .rgba
        .chunks_exact(4)
        .filter(|p| p[3] > 0 && p[0] > 100 && p[1] < 60)
        .count();
    let greenish = colour
        .rgba
        .chunks_exact(4)
        .filter(|p| p[3] > 0 && p[1] > 100 && p[0] < 60)
        .count();
    assert!(
        reddish > 0 && greenish > 0,
        "rust {reddish}, bone {greenish}"
    );
}

#[test]
fn origin_fit_keeps_the_model_where_it_was_modelled() {
    let model = Model::from_glb(&tall_box()).unwrap();
    let centred = model.fit(&settings(json!({"size": 2})));
    for (units, scale) in [(1.0, 1.0), (2.0, 0.5)] {
        let fit = model.fit(&settings(
            json!({"fit_by": "origin", "units_per_tile": units, "size": 7}),
        ));
        assert_eq!(fit.scale, scale);
        // No translation: the model's origin is the scene origin.
        assert_eq!(
            [fit.matrix[3], fit.matrix[7], fit.matrix[11]],
            [0.0, 0.0, 0.0]
        );
        // The bounds are the model's own, scaled, not centred; `size` is ignored.
        for k in 0..3 {
            assert!((fit.max[k] - fit.min[k] - fit.size[k]).abs() < 1e-9);
        }
        assert!((fit.size[0] - 2.0 * scale).abs() < 1e-9, "{:?}", fit.size);
    }
    // The centred fit moves the same box; the origin fit does not.
    let origin = model.fit(&settings(json!({"fit_by": "origin"})));
    assert!(centred.matrix != origin.matrix);
    // Bad values are rejected.
    let bad =
        serde_json::from_value::<ModelSettings>(json!({"fit_by": "origin", "units_per_tile": 0}))
            .unwrap();
    assert!(bad.validate().is_err());
}

#[test]
fn gltf_with_external_buffer_loads_through_the_resolver() {
    let mut b = Builder::default();
    let (p, i) = box_geometry([0.0; 3], [0.5; 3]);
    let (pos, idx) = (b.positions(&p), b.indices(&i));
    let mut doc = b.document(json!({
        "scene": 0, "scenes": [{"nodes": [0]}],
        "nodes": [{"name": "Cube", "mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": pos}, "indices": idx}]}]
    }));
    doc["buffers"][0]["uri"] = json!("cube%20data.bin");
    let bin = b.bin.clone();
    let json = serde_json::to_vec(&doc).unwrap();
    let model = Model::from_gltf(&json, &|uri| {
        (uri == "cube%20data.bin" || uri == "cube data.bin").then(|| bin.clone())
    })
    .unwrap();
    assert_eq!(model.info().parts[0].triangles, 12);

    let missing = Model::from_gltf(&json, &|_| None).unwrap_err().to_string();
    assert!(missing.contains("cube"), "{missing}");

    // A data URI needs no resolver.
    let mut doc2 = doc.clone();
    let encoded = {
        const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for chunk in bin.chunks(3) {
            let n = chunk
                .iter()
                .enumerate()
                .fold(0u32, |n, (k, &v)| n | u32::from(v) << (16 - 8 * k));
            for k in 0..4 {
                if k <= chunk.len() {
                    out.push(A[(n >> (18 - 6 * k) & 63) as usize] as char);
                } else {
                    out.push('=');
                }
            }
        }
        out
    };
    doc2["buffers"][0]["uri"] = json!(format!("data:application/octet-stream;base64,{encoded}"));
    let model = Model::from_gltf(&serde_json::to_vec(&doc2).unwrap(), &|_| None).unwrap();
    assert_eq!(model.info().parts[0].triangles, 12);
}

#[test]
fn compressed_models_fail_with_a_clear_message() {
    let doc = json!({
        "asset": {"version": "2.0"},
        "extensionsUsed": ["KHR_draco_mesh_compression"],
        "extensionsRequired": ["KHR_draco_mesh_compression"],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "extensions": {"KHR_draco_mesh_compression": {"bufferView": 0, "attributes": {"POSITION": 0}}}}]}]
    });
    let e = Model::from_glb(&glb(&doc, &[])).unwrap_err().to_string();
    assert!(
        e.contains("KHR_draco_mesh_compression") && e.contains("without Draco compression"),
        "{e}"
    );
    let doc =
        json!({"asset": {"version": "2.0"}, "extensionsRequired": ["EXT_meshopt_compression"]});
    let e = Model::from_gltf(&serde_json::to_vec(&doc).unwrap(), &|_| None)
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("EXT_meshopt_compression") && e.contains("meshopt"),
        "{e}"
    );
}

#[test]
fn output_is_identical_at_any_thread_count() {
    for bytes in [rigid_trap(), skinned_bar()] {
        let model = Model::from_glb(&bytes).unwrap();
        let s = settings(
            json!({"voxels_per_tile": 8, "views": [0, 2], "passes": ["normal", "depth", "part_id", "emission"]}),
        );
        let one = render_model(&model, &s, 1).unwrap();
        let four = render_model(&model, &s, 4).unwrap();
        assert_eq!(one.len(), four.len());
        for (a, b) in one.iter().zip(&four) {
            assert_eq!(a.sidecar, b.sidecar);
            assert_eq!(
                a.images.keys().collect::<Vec<_>>(),
                b.images.keys().collect::<Vec<_>>()
            );
            for (key, image) in &a.images {
                assert_eq!(
                    encode_png(image).unwrap(),
                    encode_png(&b.images[key]).unwrap(),
                    "{key}"
                );
            }
        }
    }
}

#[test]
fn in_place_removes_travel_over_the_ground() {
    // A walker: one node moves 2 units along X over the clip.
    let mut b = Builder::default();
    let (p, i) = box_geometry([0.0; 3], [0.2; 3]);
    let (pos, idx) = (b.positions(&p), b.indices(&i));
    let times = b.floats(&[0.0, 1.0], "SCALAR");
    let travel = b.floats(&[0.0, 0.0, 0.0, 2.0, 0.0, 0.0], "VEC3");
    let glb = b.glb(json!({
        "scene": 0, "scenes": [{"nodes": [0]}],
        "nodes": [{"name": "Walker", "mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": pos}, "indices": idx}]}],
        "animations": [{"name": "walk", "samplers": [{"input": times, "output": travel}],
                        "channels": [{"sampler": 0, "target": {"node": 0, "path": "translation"}}]}]
    }));
    let model = Model::from_glb(&glb).unwrap();
    let moving =
        settings(json!({"clips": [{"name": "walk", "loop": false, "fps": 4, "in_place": false}]}));
    let fixed =
        settings(json!({"clips": [{"name": "walk", "loop": false, "fps": 4, "in_place": true}]}));
    let a = frame_scenes(&model, &moving, "walk", 0).unwrap();
    let b = frame_scenes(&model, &fixed, "walk", 0).unwrap();
    assert_ne!(
        a[0].parts[0].transform,
        a.last().unwrap().parts[0].transform
    );
    assert_eq!(
        b[0].parts[0].transform,
        b.last().unwrap().parts[0].transform
    );
}
