// CONTRACT
//! Game profiles: layers, palettes and errors. See docs/profile.md.

use voxelsplat_contract::{CameraKind, Dither};
use voxelsplat_model::{ModelSettings, Profile};

const GAME: &str = r##"{
  "profile": 1,
  "name": "My game",
  "palette": "palettes/day.hex",
  "settings": {
    "voxels_per_tile": 16,
    "views": [0, 1],
    "render": {
      "camera": {"kind": "tilt", "ground": 0.4},
      "tile_px": 16, "splat_px": 1,
      "outline": [1, 2, 3],
      "palette": {"skin": [9, 9, 9], "cloth": [8, 8, 8]},
      "palette_lock": {"dither": "ordered", "strength": 0.5}
    }
  },
  "variants": {
    "night": {"palette": ["#000000", "#FFffff"], "settings": {"views": [2], "render": {"palette": {"skin": [7, 7, 7]}}}},
    "day": {}
  },
  "models": [
    {"file": "models/fox.glb"},
    {"file": "models/wizard-v3.gltf", "name": "wizard", "palette": null,
     "settings": {"size": 2, "views": [3], "render": {"tile_px": 24}},
     "variants": {"night": {"settings": {"size": 4, "render": {"outline": null}}, "palette": "palettes/deep.hex"}}}
  ]
}"##;

fn read(path: &str) -> Option<Vec<u8>> {
    match path {
        "palettes/day.hex" => Some(b"102030\n405060".to_vec()),
        "palettes/deep.hex" => Some(b"000011".to_vec()),
        _ => None,
    }
}

fn game() -> Profile {
    Profile::from_json(GAME).unwrap()
}

fn settings(model: &str, variant: Option<&str>) -> ModelSettings {
    game().settings(model, variant, &read).unwrap()
}

#[test]
fn a_profile_lists_its_models_and_variants() {
    let game = game();
    assert_eq!(game.name(), Some("My game"));
    assert_eq!(game.variants(), ["day", "night"]);
    let models: Vec<_> = game
        .models()
        .into_iter()
        .map(|m| (m.name, m.file))
        .collect();
    assert_eq!(
        models,
        [
            ("fox".to_owned(), "models/fox.glb".to_owned()),
            ("wizard".to_owned(), "models/wizard-v3.gltf".to_owned())
        ]
    );
}

#[test]
fn the_profile_alone_applies_to_a_plain_model() {
    for variant in [None, Some("day")] {
        let s = settings("fox", variant);
        assert_eq!((s.voxels_per_tile, s.views.clone()), (16, vec![0, 1]));
        assert_eq!(s.render.camera.kind, CameraKind::Tilt);
        assert_eq!(s.render.outline, Some([1, 2, 3]));
        assert_eq!(s.size, ModelSettings::default().size);
        let lock = s.render.palette_lock.unwrap();
        assert_eq!(lock.colors, [[0x10, 0x20, 0x30], [0x40, 0x50, 0x60]]);
        assert_eq!((lock.dither, lock.strength), (Dither::Ordered, 0.5));
    }
}

#[test]
fn a_variant_merges_objects_and_replaces_the_rest() {
    let s = settings("fox", Some("night"));
    assert_eq!(s.views, [2]);
    assert_eq!(s.render.palette["skin"], [7, 7, 7]);
    assert_eq!(s.render.palette["cloth"], [8, 8, 8]);
    assert_eq!(s.render.tile_px, 16);
    let lock = s.render.palette_lock.unwrap();
    assert_eq!(lock.colors, [[0, 0, 0], [255, 255, 255]]);
    assert_eq!(lock.strength, 0.5);
}

#[test]
fn a_model_beats_the_variant_and_its_own_variant_beats_all() {
    let plain = settings("wizard", Some("day"));
    assert_eq!((plain.size, plain.render.tile_px), (2.0, 24));
    assert!(
        plain.render.palette_lock.is_none(),
        "null turns the limit off"
    );
    assert_eq!(plain.render.outline, Some([1, 2, 3]));

    let night = settings("wizard", Some("night"));
    assert_eq!((night.size, night.views.clone()), (4.0, vec![3]));
    assert_eq!(night.render.outline, None);
    assert_eq!(night.render.palette["skin"], [7, 7, 7]);
    assert_eq!(night.render.palette_lock.unwrap().colors, [[0, 0, 0x11]]);
}

#[test]
fn without_a_palette_the_settings_stay_as_written() {
    let text = r#"{"profile":1,"settings":{"render":{"palette_lock":{"colors":[[1,1,1]]}}},"models":[{"file":"a.glb"}]}"#;
    let s = Profile::from_json(text)
        .unwrap()
        .settings("a", None, &read)
        .unwrap();
    assert_eq!(s.render.palette_lock.unwrap().colors, [[1, 1, 1]]);
    let bare = Profile::from_json(r#"{"profile":1,"models":[{"file":"a.glb"}]}"#).unwrap();
    assert_eq!(
        bare.settings("a", None, &read).unwrap(),
        ModelSettings::default()
    );
}

#[test]
fn mistakes_are_named() {
    for (text, says) in [
        ("{", "line"),
        ("[]", "object"),
        (r#"{}"#, "profile"),
        (r#"{"profile":2}"#, "2"),
        (r#"{"profile":1,"setings":{}}"#, "setings"),
        (r#"{"profile":1,"settings":[]}"#, "settings"),
        (r#"{"profile":1,"palette":["red"]}"#, "red"),
        (r#"{"profile":1,"palette":[]}"#, "palette"),
        (r#"{"profile":1,"palette":7}"#, "palette"),
        (
            r#"{"profile":1,"variants":{"n":{"setings":{}}}}"#,
            "setings",
        ),
        (r#"{"profile":1,"variants":{"../up":{}}}"#, "../up"),
        (r#"{"profile":1,"variants":{".hidden":{}}}"#, ".hidden"),
        (r#"{"profile":1,"models":[{"name":"x"}]}"#, "file"),
        (
            r#"{"profile":1,"models":[{"file":"a.glb","name":"a/b"}]}"#,
            "a/b",
        ),
        (
            r#"{"profile":1,"models":[{"file":"x/a.glb"},{"file":"y/a.glb"}]}"#,
            "\"a\"",
        ),
        (
            r#"{"profile":1,"models":[{"file":"a.glb","variants":{"dusk":{}}}]}"#,
            "dusk",
        ),
    ] {
        let error = Profile::from_json(text).expect_err(text).to_string();
        assert!(error.contains(says), "{text}: {error}");
    }
}

#[test]
fn problems_with_one_model_name_it() {
    let game = game();
    let error = |model: &str, variant| {
        game.settings(model, variant, &|_| None)
            .unwrap_err()
            .to_string()
    };
    assert!(error("dragon", None).contains("dragon"));
    assert!(error("fox", Some("dusk")).contains("dusk"));
    assert!(error("fox", None).contains("palettes/day.hex"));
    let text = r#"{"profile":1,"settings":{"voxels_per_tile":0},"models":[{"file":"a.glb"}]}"#;
    let bad = Profile::from_json(text).unwrap();
    let message = bad.settings("a", None, &read).unwrap_err().to_string();
    assert!(
        message.contains("\"a\"") && message.contains("voxels_per_tile"),
        "{message}"
    );
}
