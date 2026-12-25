// CONTRACT
//! `export` and `build` write files for layers and shadows too (docs/export.md).

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::json;
use voxelsplat_core::{png_io, render::Image};

fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn run(dir: &Path, args: &[&str]) {
    let done = Command::new(env!("CARGO_BIN_EXE_voxelsplat-cli"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        done.status.success(),
        "{}",
        String::from_utf8_lossy(&done.stderr)
    );
}

fn image(path: PathBuf) -> Image {
    png_io::decode(&std::fs::read(&path).unwrap()).unwrap_or_else(|e| panic!("{path:?}: {e}"))
}

fn settings() -> serde_json::Value {
    json!({
        "voxels_per_tile": 8, "passes": ["shadow"], "shadow": {"to": [3, 0.5]}, "views": [0, 1],
        "clips": [{"name": "swing", "fps": 4}], "parts": {"Blade": {"layer": "blade"}},
    })
}

#[test]
fn every_format_is_written_for_every_layer_and_shadow() {
    let dir = scratch("layers_cli_export");
    let model =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/models/rigid_trap.glb");
    std::fs::copy(model, dir.join("trap.glb")).unwrap();
    std::fs::write(dir.join("s.json"), settings().to_string()).unwrap();
    run(
        &dir,
        &["model", "trap.glb", "--settings", "s.json", "-o", "."],
    );
    run(
        &dir,
        &[
            "export",
            "trap_swing.json",
            "--to",
            "godot,texturepacker,aseprite,tiled,gamemaker",
        ],
    );
    for stem in [
        "trap_swing",
        "trap_swing_shadow",
        "trap_swing_blade",
        "trap_swing_blade_shadow",
    ] {
        for ending in [
            ".png",
            ".tres",
            ".atlas.json",
            ".aseprite.json",
            ".tsx",
            ".gamemaker.txt",
        ] {
            assert!(
                dir.join(format!("{stem}{ending}")).is_file(),
                "{stem}{ending}"
            );
        }
        // Strips are cut from the layer's own image: all of its drawn pixels are in them.
        let drawn = |i: &Image| i.rgba.chunks_exact(4).filter(|p| p[3] > 0).count();
        let strips: usize = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .filter(|n| {
                n.strip_prefix(stem).is_some_and(|rest| {
                    ["_front_right_strip4.png", "_back_right_strip4.png"].contains(&rest)
                })
            })
            .map(|n| drawn(&image(dir.join(n))))
            .sum();
        let whole = drawn(&image(dir.join(format!("{stem}.png"))));
        assert!(whole > 0);
        assert_eq!(strips, whole, "{stem}");
    }
}

#[test]
fn a_build_writes_them_too() {
    let dir = scratch("layers_cli_build");
    let model =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/models/rigid_trap.glb");
    std::fs::copy(model, dir.join("trap.glb")).unwrap();
    let profile = json!({
        "profile": 1, "settings": settings(), "exports": ["godot"], "models": [{"file": "trap.glb"}],
    });
    std::fs::write(dir.join("game.json"), profile.to_string()).unwrap();
    run(&dir, &["build", "game.json", "-o", "out"]);
    let found = |name: &str| dir.join("out").join(name).is_file();
    assert!(
        found("trap_swing.tres")
            && found("trap_swing_blade.tres")
            && found("trap_swing_blade_shadow.tres")
    );
}
