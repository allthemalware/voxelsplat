use std::{fs, path::PathBuf, process::Command};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/models")
        .join(name)
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("voxelsplat-cli-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_voxelsplat-cli"))
}

#[test]
fn model_info_prints_json() {
    let out = cli()
        .arg("model-info")
        .arg(fixture("rigid_trap.glb"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let info: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(info["clips"][0]["name"], "swing");
    assert_eq!(info["parts"].as_array().unwrap().len(), 2);
}

#[test]
fn model_writes_sheets_passes_sidecar_and_scenes() {
    let dir = scratch("model");
    let settings = dir.join("s.json");
    fs::write(
        &settings,
        r#"{"voxels_per_tile": 8, "clips": [{"name": "swing", "fps": 12, "loop": false}],
            "passes": ["normal", "depth", "part_id", "emission"]}"#,
    )
    .unwrap();
    let (out, scenes) = (dir.join("out"), dir.join("scenes"));
    let run = cli()
        .arg("model")
        .arg(fixture("rigid_trap.glb"))
        .args(["--settings"])
        .arg(&settings)
        .arg("-o")
        .arg(&out)
        .arg("--scenes")
        .arg(&scenes)
        .args(["--threads", "2"])
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    for name in [
        "rigid_trap_swing.png",
        "rigid_trap_swing_normal.png",
        "rigid_trap_swing_depth.png",
        "rigid_trap_swing_id.png",
        "rigid_trap_swing_emission.png",
        "rigid_trap_swing.json",
    ] {
        assert!(out.join(name).is_file(), "{name}");
    }
    let side: serde_json::Value =
        serde_json::from_slice(&fs::read(out.join("rigid_trap_swing.json")).unwrap()).unwrap();
    assert_eq!(side["frame_count"], 13);
    assert_eq!(
        fs::read_dir(scenes.join("rigid_trap_swing/view0"))
            .unwrap()
            .count(),
        13
    );

    // A scene file renders with the existing sheet command.
    let sheet = dir.join("one.png");
    let status = cli()
        .arg("sheet")
        .arg(scenes.join("rigid_trap_swing/view0/frame000.json"))
        .arg("-o")
        .arg(&sheet)
        .status()
        .unwrap();
    assert!(status.success() && sheet.is_file());
}

#[test]
fn model_reports_bad_input() {
    let out = cli()
        .arg("model")
        .arg(fixture("rigid_trap.glb"))
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("--settings"));
}
