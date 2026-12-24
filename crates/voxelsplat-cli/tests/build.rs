// CONTRACT
//! `voxelsplat-cli build`: a whole profile in one command.

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

const GAME: &str = r##"{
  "profile": 1,
  "palette": "colours/two.hex",
  "settings": {"size": 1, "voxels_per_tile": 8, "clips": [{"name": "swing", "fps": 2}],
               "render": {"tile_px": 16, "outline": [255, 0, 0]}},
  "variants": {"red": {}, "blue": {"palette": ["#0000ff"]}},
  "models": [{"file": "models/rigid_trap.glb"}, {"file": "models/rigid_trap.glb", "name": "big", "settings": {"size": 2}}]
}"##;

fn project(name: &str, game: &str) -> PathBuf {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("models")).unwrap();
    fs::create_dir_all(root.join("colours")).unwrap();
    let model = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/models/rigid_trap.glb");
    fs::copy(model, root.join("models/rigid_trap.glb")).unwrap();
    fs::write(root.join("colours/two.hex"), "ff0000\n400000\n").unwrap();
    fs::write(root.join("game.json"), game).unwrap();
    root
}

fn build(root: &Path, extra: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_voxelsplat-cli"))
        .arg("build")
        .arg(root.join("game.json"))
        .arg("-o")
        .arg(root.join("out"))
        .args(extra)
        .output()
        .unwrap()
}

fn files(dir: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut open = vec![dir.to_owned()];
    while let Some(next) = open.pop() {
        for entry in fs::read_dir(&next).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                open.push(path);
            } else {
                let name = path.strip_prefix(dir).unwrap().to_string_lossy();
                found.push(name.replace('\\', "/"));
            }
        }
    }
    found.sort();
    found
}

#[test]
fn every_model_is_rendered_in_every_variant() {
    let root = project("build_all", GAME);
    let run = build(&root, &[]);
    assert!(run.status.success(), "{run:?}");
    assert_eq!(
        files(&root.join("out")),
        [
            "blue/big_swing.json",
            "blue/big_swing.png",
            "blue/rigid_trap_swing.json",
            "blue/rigid_trap_swing.png",
            "red/big_swing.json",
            "red/big_swing.png",
            "red/rigid_trap_swing.json",
            "red/rigid_trap_swing.png",
        ]
    );
    let size = |name: &str| -> serde_json::Value {
        let text = fs::read_to_string(root.join("out").join(name)).unwrap();
        serde_json::from_str::<serde_json::Value>(&text).unwrap()["size_tiles"].clone()
    };
    assert_ne!(
        size("red/big_swing.json"),
        size("red/rigid_trap_swing.json")
    );
}

#[test]
fn a_build_can_be_limited_and_a_plain_profile_needs_no_folder() {
    let root = project("build_some", GAME);
    let run = build(&root, &["--variant", "red", "--model", "big"]);
    assert!(run.status.success(), "{run:?}");
    let out = files(&root.join("out"));
    assert_eq!(out, ["red/big_swing.json", "red/big_swing.png"]);

    let plain = project(
        "build_plain",
        r#"{"profile":1,"settings":{"size":1,"voxels_per_tile":8},"models":[{"file":"models/rigid_trap.glb"}]}"#,
    );
    assert!(build(&plain, &[]).status.success());
    assert!(files(&plain.join("out")).iter().all(|f| !f.contains('/')));
}

#[test]
fn nothing_is_written_when_anything_is_wrong() {
    let missing = GAME.replace(
        "\"name\": \"big\"",
        "\"name\": \"big\", \"palette\": \"gone.hex\"",
    );
    let model = GAME.replacen("models/rigid_trap.glb", "models/gone.glb", 1);
    let clip = GAME.replace("\"swing\"", "\"dance\"");
    for (name, game, says) in [
        ("build_palette", missing.as_str(), "gone.hex"),
        ("build_model", model.as_str(), "gone.glb"),
        ("build_clip", clip.as_str(), "dance"),
        ("build_empty", r#"{"profile":1}"#, "models"),
    ] {
        let root = project(name, game);
        let run = build(&root, &[]);
        let message = String::from_utf8_lossy(&run.stderr).into_owned();
        assert!(
            !run.status.success() && message.contains(says),
            "{name}: {message}"
        );
        assert!(files(&root.join("out")).is_empty(), "{name} wrote files");
    }
    let root = project("build_names", GAME);
    for (flag, name) in [("--variant", "dusk"), ("--model", "dragon")] {
        let run = build(&root, &[flag, name]);
        let message = String::from_utf8_lossy(&run.stderr).into_owned();
        assert!(!run.status.success() && message.contains(name), "{message}");
    }
}
