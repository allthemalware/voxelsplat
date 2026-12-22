//! The committed model fixtures are what the test builders make. Run with
//! `VOXELSPLAT_WRITE_FIXTURES=1` to write them again.

mod common;

use std::path::PathBuf;

fn folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/models")
}

#[test]
fn committed_fixtures_match_their_builders() {
    let all = [
        ("rigid_trap.glb", common::rigid_trap()),
        ("skinned_bar.glb", common::skinned_bar()),
    ];
    for (name, bytes) in all {
        let path = folder().join(name);
        assert!(bytes.len() < 20_000, "{name} is {} bytes", bytes.len());
        if std::env::var_os("VOXELSPLAT_WRITE_FIXTURES").is_some() {
            std::fs::create_dir_all(folder()).unwrap();
            std::fs::write(&path, &bytes).unwrap();
        }
        let committed = std::fs::read(&path).unwrap_or_default();
        assert!(
            committed == bytes,
            "{name} is out of date; run the tests with VOXELSPLAT_WRITE_FIXTURES=1"
        );
    }
}
