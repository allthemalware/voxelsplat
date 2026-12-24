// CONTRACT
//! `export`, and `exports` in a profile.

use std::{fs, path::PathBuf, process::Command};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("voxelsplat-cli-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let model =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/models/rigid_trap.glb");
    fs::copy(model, dir.join("trap.glb")).unwrap();
    dir
}

fn run(dir: &PathBuf, args: &[&str]) -> Result<String, String> {
    let done = Command::new(env!("CARGO_BIN_EXE_voxelsplat-cli"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    if done.status.success() {
        Ok(text(&done.stdout))
    } else {
        Err(text(&done.stderr))
    }
}

const PROFILE: &str = r#"{"profile": 1, "settings": {"voxels_per_tile": 8, "directions": 4, "views": [0, 1, 2, 3],
  "passes": ["normal"], "render": {"tile_px": 16, "normal_space": "screen", "camera": {"kind": "tilt"}}},
  "exports": EXPORTS, "models": [{"file": "trap.glb"}]}"#;

#[test]
fn a_profile_names_the_files_to_write() {
    let dir = scratch("exports");
    fs::write(
        dir.join("game.json"),
        PROFILE.replace("EXPORTS", r#"["godot", "aseprite"]"#),
    )
    .unwrap();
    run(&dir, &["build", "game.json", "-o", "out"]).unwrap();
    let mut names: Vec<String> = fs::read_dir(dir.join("out"))
        .unwrap()
        .map(|f| f.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            "trap_swing.aseprite.json",
            "trap_swing.json",
            "trap_swing.png",
            "trap_swing.tres",
            "trap_swing_normal.png"
        ]
    );
    let godot = fs::read_to_string(dir.join("out/trap_swing.tres")).unwrap();
    assert!(godot.contains("&\"swing_right\"") && godot.contains("trap_swing_normal.png"));

    // The same files from the sheet alone.
    let again = run(
        &dir,
        &[
            "export",
            "out/trap_swing.json",
            "--to",
            "aseprite,godot",
            "-o",
            "copy",
        ],
    )
    .unwrap();
    assert!(again.contains("trap_swing.tres"), "{again}");
    for name in ["trap_swing.tres", "trap_swing.aseprite.json"] {
        assert_eq!(
            fs::read(dir.join("out").join(name)).unwrap(),
            fs::read(dir.join("copy").join(name)).unwrap()
        );
    }
    // Without -o: beside the sheet.
    run(
        &dir,
        &["export", "out/trap_swing.json", "--to", "texturepacker"],
    )
    .unwrap();
    assert!(dir.join("out/trap_swing.atlas.json").exists());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn unknown_formats_are_errors_that_list_the_known_ones() {
    let dir = scratch("exports-bad");
    fs::write(
        dir.join("game.json"),
        PROFILE.replace("EXPORTS", r#"["flash"]"#),
    )
    .unwrap();
    let error = run(&dir, &["build", "game.json", "-o", "out"]).unwrap_err();
    assert!(
        error.contains("flash") && error.contains("texturepacker"),
        "{error}"
    );
    assert!(
        !dir.join("out").exists(),
        "checked before anything is written"
    );
    fs::write(
        dir.join("game.json"),
        PROFILE.replace("EXPORTS", r#""godot""#),
    )
    .unwrap();
    assert!(
        run(&dir, &["build", "game.json", "-o", "out"])
            .unwrap_err()
            .contains("exports")
    );
    fs::write(dir.join("sheet.json"), "{}").unwrap();
    let error = run(&dir, &["export", "sheet.json", "--to", "flash"]).unwrap_err();
    assert!(
        error.contains("flash") && error.contains("godot"),
        "{error}"
    );
    assert!(
        run(&dir, &["export", "sheet.json", "--to", "godot"])
            .unwrap_err()
            .contains("sheet.json")
    );
    assert!(
        run(&dir, &["export", "sheet.json"])
            .unwrap_err()
            .contains("--to")
    );
    let _ = fs::remove_dir_all(&dir);
}
