mod common;

use common::*;
use serde_json::{Value, json};
use voxelsplat_model::{Model, ModelSettings, render_model};

fn settings(json: Value) -> ModelSettings {
    serde_json::from_value(json).unwrap()
}

fn small(extra: Value) -> ModelSettings {
    let mut base = json!({
        "voxels_per_tile": 4,
        "clips": [{"name": "swing", "fps": 4}],
    });
    for (key, value) in extra.as_object().unwrap() {
        base[key] = value.clone();
    }
    settings(base)
}

#[test]
fn eight_directions_make_eight_rows_that_carry_their_turn() {
    let model = Model::from_glb(&rigid_trap()).unwrap();
    let one = render_model(&model, &small(json!({"views": [0]})), 1).unwrap();
    let eight = render_model(
        &model,
        &small(json!({
            "directions": 8,
            "views": [0, 1, 2, 3, 4, 5, 6, 7],
            "render": {"camera": {"kind": "tilt"}},
        })),
        1,
    )
    .unwrap();
    let side = &eight[0].sidecar;
    let rows = side["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 8);
    for (i, row) in rows.iter().enumerate() {
        assert_eq!(row["row"], i);
        assert_eq!(row["camera"], "tilt");
        assert_eq!(row["rotation_steps"], 0);
        assert_eq!(row["turn"], json!({"step": i, "of": 8}));
    }
    let cell_height = side["frame_size"][1].as_u64().unwrap();
    assert_eq!(side["image_size"][1].as_u64().unwrap(), 8 * cell_height);
    assert_eq!(
        eight[0].images["color"].height as u64,
        side["image_size"][1].as_u64().unwrap()
    );
    // Without directions the rows carry no turn.
    assert!(one[0].sidecar["rows"][0].get("turn").is_none());
}

#[test]
fn four_directions_draw_the_same_image_as_quarter_turns() {
    let model = Model::from_glb(&rigid_trap()).unwrap();
    let quarters = render_model(&model, &small(json!({"views": [0, 1, 2, 3]})), 1).unwrap();
    let directions = render_model(
        &model,
        &small(json!({"directions": 4, "views": [0, 1, 2, 3]})),
        1,
    )
    .unwrap();
    assert_eq!(
        directions[0].images["color"], quarters[0].images["color"],
        "same pixels"
    );
    assert_eq!(directions[0].sidecar["rows"][2]["turn"]["of"], 4);
    assert_eq!(quarters[0].sidecar["rows"][2]["rotation_steps"], 2);
    assert_eq!(directions[0].sidecar["rows"][2]["rotation_steps"], 0);
}

#[test]
fn bad_directions_and_views_are_named() {
    for (text, field) in [
        (json!({"directions": 5}), "directions"),
        (json!({"directions": 32}), "directions"),
        (json!({"directions": 8, "views": [0, 8]}), "views"),
        (json!({"directions": 4, "views": [4]}), "views"),
    ] {
        let e = ModelSettings::from_json(&text.to_string())
            .unwrap_err()
            .to_string();
        assert!(e.contains(field), "{text}: {e}");
    }
    // Rotation steps stay free of the check when directions is 0.
    assert!(ModelSettings::from_json(r#"{"views": [0, 9]}"#).is_ok());
    let ok = ModelSettings::from_json(r#"{"directions": 16, "views": [0, 15]}"#).unwrap();
    assert_eq!(ok.directions, 16);
}

#[test]
fn zero_directions_are_left_out_of_written_settings() {
    let written = serde_json::to_value(ModelSettings::default()).unwrap();
    assert!(written.get("directions").is_none());
    let written = serde_json::to_value(settings(json!({"directions": 8}))).unwrap();
    assert_eq!(written["directions"], 8);
}
