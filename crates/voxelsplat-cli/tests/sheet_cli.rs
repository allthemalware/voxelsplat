// CONTRACT
//! Layout flags of `voxelsplat-cli sheet`.

use std::{fs, path::PathBuf, process::Command};

#[test]
fn sheet_takes_the_layout_settings_as_flags() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let dir = std::env::temp_dir().join(format!("voxelsplat-cli-layout-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let scene = root.join("fixtures/trap.scene.json");
    let run = |flags: &[&str]| {
        let out = dir.join("sheet.png");
        let done = Command::new(env!("CARGO_BIN_EXE_voxelsplat-cli"))
            .arg("sheet")
            .args([&scene, &scene, &scene])
            .arg("-o")
            .arg(&out)
            .args(flags)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&done.stderr).into_owned();
        if !done.status.success() {
            return Err(text);
        }
        let json: serde_json::Value =
            serde_json::from_slice(&fs::read(dir.join("sheet.json")).unwrap()).unwrap();
        Ok(json)
    };
    let set = run(&[
        "--cell",
        "200x220",
        "--anchor",
        "100,150",
        "--spacing",
        "3",
        "--extrude",
        "1",
        "--max-size",
        "512",
        "--power-of-two",
    ])
    .unwrap();
    assert_eq!(
        set["cell"],
        serde_json::json!({"width": 200, "height": 220})
    );
    assert_eq!(set["origin"], serde_json::json!({"x": 100, "y": 150}));
    assert_eq!(
        set["image"],
        serde_json::json!({"width": 512, "height": 512})
    );
    assert_eq!(set["columns"], 2);
    assert_eq!([&set["margin"], &set["spacing"]], [1, 5]);
    let error = run(&["--cell", "8x8"]).unwrap_err();
    assert!(error.contains("8x8"), "{error}");
    let error = run(&["--cell", "wide"]).unwrap_err();
    assert!(error.contains("--cell"), "{error}");
    let _ = fs::remove_dir_all(&dir);
}
