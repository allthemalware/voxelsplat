// CONTRACT
//! `voxelsplat-cli match`: a profile from a screenshot.

use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
};

use voxelsplat_core::{png_io, render::Image};

fn folder(name: &str) -> PathBuf {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    let mut art = Image::new(24, 24);
    art.fill_rect(0, 0, 24, 24, [106, 190, 48]);
    art.fill_rect(5, 6, 11, 9, [34, 32, 52]);
    art.fill_rect(6, 7, 9, 7, [238, 195, 154]);
    let shot = png_io::encode(&art.scaled(3).unwrap()).unwrap();
    fs::write(root.join("my shot.png"), shot).unwrap();
    fs::write(root.join("notes.png"), "not an image").unwrap();
    root
}

fn run(root: &PathBuf, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_voxelsplat-cli"))
        .current_dir(root)
        .arg("match")
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn a_screenshot_becomes_a_profile() {
    let root = folder("match_write");
    let out = run(&root, &["my shot.png", "-o", "game.json", "--tile", "24"]);
    assert!(out.status.success(), "{out:?}");
    let report = String::from_utf8(out.stdout).unwrap();
    assert!(
        report.contains('3') && report.contains("#222034"),
        "{report}"
    );
    let text = fs::read_to_string(root.join("game.json")).unwrap();
    let game: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(game["name"], "my shot");
    assert_eq!(game["settings"]["render"]["tile_px"], 24);
    assert_eq!(game["palette"].as_array().unwrap().len(), 3);

    let again = run(&root, &["my shot.png", "-o", "game.json"]);
    assert!(!again.status.success(), "an existing file is kept");
    assert_eq!(fs::read_to_string(root.join("game.json")).unwrap(), text);
}

#[test]
fn without_an_output_the_profile_goes_to_stdout_alone() {
    let root = folder("match_print");
    let out = run(&root, &["my shot.png"]);
    assert!(out.status.success(), "{out:?}");
    let game: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(game["profile"], 1);
    assert!(!out.stderr.is_empty());
}

#[test]
fn mistakes_name_the_file_or_option() {
    let root = folder("match_errors");
    for (args, says) in [
        (vec!["gone.png"], "gone.png"),
        (vec!["notes.png"], "notes.png"),
        (vec!["my shot.png", "--colours", "0"], "colours"),
        (vec!["my shot.png", "--colors", "many"], "colors"),
        (vec![], "match"),
    ] {
        let out = run(&root, &args);
        let message = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(
            !out.status.success() && message.contains(says),
            "{args:?}: {message}"
        );
    }
}
