// CONTRACT
//! Files for the layers and shadows of a sheet (docs/export.md).

use serde_json::{Value, json};
use voxelsplat_export::{Content, Format, Sheet, animations, export};

fn sidecar() -> Value {
    json!({
        "format": 2, "normal_space": "screen",
        "files": {"color": "mage_Walk.png", "normal": "mage_Walk_normal.png",
            "shadow": "mage_Walk_shadow.png", "roles": "mage_Walk_roles.png"},
        "layers": {
            "helmet": {"color": "mage_Walk_helmet.png"},
            "weapon": {"color": "mage_Walk_weapon.png", "normal": "mage_Walk_weapon_normal.png",
                "shadow": "mage_Walk_weapon_shadow.png"},
        },
        "image_size": [64, 16], "frame_size": [16, 16], "origin": [8, 14],
        "columns": 4, "margin": 0, "spacing": 0,
        "clips": [{"name": "Walk", "first": 0, "frame_count": 2, "fps": 10.0, "loop": true, "times": [0.0, 0.1]}],
        "frames": (0..4).map(|i| json!({"x": i * 16, "y": 0})).collect::<Vec<_>>(),
        "rows": [{"row": 0, "name": "tilt_down", "camera": "tilt"}, {"row": 1, "name": "tilt_up", "camera": "tilt"}],
    })
}

fn sheet(value: &Value) -> Sheet {
    Sheet::from_json(&value.to_string(), "mage_Walk").unwrap()
}

#[test]
fn layers_and_shadows_are_sheets_of_their_own() {
    let main = sheet(&sidecar());
    let others = main.companions();
    let names: Vec<_> = others
        .iter()
        .map(|s| (s.stem.as_str(), s.image.as_str(), s.normal.as_deref()))
        .collect();
    assert_eq!(
        names,
        [
            ("mage_Walk_shadow", "mage_Walk_shadow.png", None),
            ("mage_Walk_helmet", "mage_Walk_helmet.png", None),
            (
                "mage_Walk_weapon",
                "mage_Walk_weapon.png",
                Some("mage_Walk_weapon_normal.png")
            ),
            (
                "mage_Walk_weapon_shadow",
                "mage_Walk_weapon_shadow.png",
                None
            ),
        ]
    );
    for other in &others {
        assert_eq!(animations(other), animations(&main));
        assert_eq!((&other.frames, other.origin), (&main.frames, main.origin));
        assert!(other.companions().is_empty());
    }
}

#[test]
fn their_files_name_their_own_image() {
    let main = sheet(&sidecar());
    let weapon = &main.companions()[2];
    for format in [
        Format::Aseprite,
        Format::TexturePacker,
        Format::Godot,
        Format::Tiled,
    ] {
        let files = export(weapon, format).unwrap();
        assert!(
            files[0].name.starts_with("mage_Walk_weapon."),
            "{}",
            files[0].name
        );
        let Content::Text(text) = &files[0].content else {
            panic!("{} is text", files[0].name);
        };
        assert!(text.contains("mage_Walk_weapon.png") && !text.contains("mage_Walk.png"));
        assert_eq!(
            text.contains("mage_Walk_weapon_normal.png"),
            format == Format::Godot
        );
    }
}

#[test]
fn other_sheets_have_no_companions() {
    let mut value = sidecar();
    value.as_object_mut().unwrap().remove("layers");
    value["files"].as_object_mut().unwrap().remove("shadow");
    assert!(sheet(&value).companions().is_empty());

    for (key, bad) in [
        ("layers", json!([])),
        ("layers", json!({"weapon": {}})),
        ("layers", json!({"weapon": {"color": 3}})),
        ("layers", json!({"../x": {"color": "a.png"}})),
    ] {
        let mut value = sidecar();
        value[key] = bad.clone();
        let error = Sheet::from_json(&value.to_string(), "mage_Walk").expect_err("refused");
        assert!(error.to_string().contains("layers"), "{bad}: {error}");
    }
}
