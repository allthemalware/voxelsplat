//! Golden-image regression tests. Regenerate with `VOXELSPLAT_UPDATE_GOLDEN=1 cargo test`.

use std::path::PathBuf;

use voxelsplat_contract::{CameraKind, RenderSettings, Scene, SnapMode};
use voxelsplat_core::{png_io, render::render, scene::build_voxel_scene};

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

fn check(name: &str, kind: CameraKind, steps: u8) {
    check_snap(name, kind, steps, SnapMode::Nearest);
}

fn check_snap(name: &str, kind: CameraKind, steps: u8, snap: SnapMode) {
    let path = fixtures().join("trap.scene.json");
    let scene: Scene = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let mut settings: RenderSettings = scene.render_settings();
    settings.camera.kind = kind;
    settings.camera.rotation_steps = steps;
    settings.snap = snap;
    let image = render(&build_voxel_scene(&scene).unwrap(), &settings).unwrap();

    let golden = fixtures().join("golden").join(format!("{name}.png"));
    if std::env::var_os("VOXELSPLAT_UPDATE_GOLDEN").is_some() {
        std::fs::create_dir_all(golden.parent().unwrap()).unwrap();
        std::fs::write(&golden, png_io::encode(&image).unwrap()).unwrap();
    }
    let expected = png_io::decode(&std::fs::read(&golden).unwrap_or_else(|_| {
        panic!("missing golden {golden:?}; run with VOXELSPLAT_UPDATE_GOLDEN=1")
    }))
    .unwrap();
    assert_eq!(image, expected, "{name} differs from its golden image");
}

#[test]
fn trap_iso_rotation_0() {
    check("trap_iso0", CameraKind::Iso, 0);
}

#[test]
fn trap_iso_rotation_1() {
    check("trap_iso1", CameraKind::Iso, 1);
}

#[test]
fn trap_side() {
    check("trap_side", CameraKind::Side, 0);
}

#[test]
fn trap_front() {
    check("trap_front", CameraKind::Front, 0);
}

#[test]
fn trap_top() {
    check("trap_top", CameraKind::Top, 0);
}

#[test]
fn trap_iso_rotation_0_stable_snap() {
    check_snap("trap_iso0_stable", CameraKind::Iso, 0, SnapMode::Stable);
}

#[test]
fn trap_iso_rotation_1_stable_snap() {
    check_snap("trap_iso1_stable", CameraKind::Iso, 1, SnapMode::Stable);
}

#[test]
fn trap_side_stable_snap() {
    check_snap("trap_side_stable", CameraKind::Side, 0, SnapMode::Stable);
}
