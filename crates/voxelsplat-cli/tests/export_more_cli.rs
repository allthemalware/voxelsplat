// CONTRACT
//! Exports that cut new images from a sheet, written by `build` and `export`.

use std::{fs, path::PathBuf, process::Command};

use voxelsplat_core::{png_io, render::Image};

const PROFILE: &str = r#"{"profile": 1, "settings": {"voxels_per_tile": 8, "directions": 4, "views": [0, 1, 2, 3],
  "sheet": {"extrude": 1, "max_size": 420}, "render": {"tile_px": 16, "camera": {"kind": "tilt"}}},
  "exports": ["gamemaker", "rpgmaker", "tiled"], "models": [{"file": "trap.glb", "settings": {"clips": [{"name": "swing", "fps": 8}]}}]}"#;

fn cell(image: &Image, x: u32, y: u32, w: u32, h: u32) -> Vec<[u8; 4]> {
    (y..y + h)
        .flat_map(|py| (x..x + w).map(move |px| (px, py)))
        .map(|(px, py)| image.pixel(px, py))
        .collect()
}

#[test]
fn images_are_cut_from_the_sheet() {
    let dir = std::env::temp_dir().join(format!("voxelsplat-cli-cut-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let model =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/models/rigid_trap.glb");
    fs::copy(model, dir.join("trap.glb")).unwrap();
    fs::write(dir.join("game.json"), PROFILE).unwrap();
    let run = |args: &[&str]| {
        let done = Command::new(env!("CARGO_BIN_EXE_voxelsplat-cli"))
            .current_dir(&dir)
            .args(args)
            .output()
            .unwrap();
        assert!(
            done.status.success(),
            "{}",
            String::from_utf8_lossy(&done.stderr)
        );
    };
    run(&["build", "game.json", "-o", "out"]);
    let read = |name: &str| png_io::decode(&fs::read(dir.join("out").join(name)).unwrap()).unwrap();
    let side: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.join("out/trap_swing.json")).unwrap()).unwrap();
    let n = side["frame_count"].as_u64().unwrap() as u32;
    let number = |v: &serde_json::Value| v.as_u64().unwrap() as u32;
    let (w, h) = (
        number(&side["frame_size"][0]),
        number(&side["frame_size"][1]),
    );

    let sheet = read("trap_swing.png");
    let strip = read(&format!("trap_swing_right_strip{n}.png"));
    assert_eq!((strip.width, strip.height), (w * n, h));
    for f in 0..n {
        let at = &side["frames"][(n + f) as usize];
        assert_eq!(
            cell(&strip, f * w, 0, w, h),
            cell(&sheet, number(&at["x"]), number(&at["y"]), w, h),
            "frame {f}"
        );
    }
    let character = read("$trap_swing.png");
    assert_eq!((character.width % 3, character.height), (0, 4 * h));
    assert!(
        dir.join("out/trap_swing.tsx").exists()
            && dir.join("out/trap_swing.gamemaker.txt").exists()
    );

    // From the files alone, the same bytes.
    run(&[
        "export",
        "out/trap_swing.json",
        "--to",
        "gamemaker,rpgmaker",
        "-o",
        "copy",
    ]);
    for name in [
        format!("trap_swing_right_strip{n}.png"),
        "$trap_swing.png".to_owned(),
    ] {
        assert_eq!(
            fs::read(dir.join("out").join(&name)).unwrap(),
            fs::read(dir.join("copy").join(&name)).unwrap(),
            "{name}"
        );
    }
    let _ = fs::remove_dir_all(&dir);
}
