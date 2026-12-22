//! Golden images for the 1.5 looks, surfaces and outlines, drawn from variants of the
//! trap fixture. Regenerate with
//! `VOXELSPLAT_UPDATE_GOLDEN=1 cargo test -p voxelsplat-core --test looks_golden <name>`;
//! only the named tests write their images.

use std::path::PathBuf;

use voxelsplat_contract::{
    Light, Lighting, LookPattern, LookTile, MaterialLook, RenderSettings, Scene, SectionOutline,
    Separation, SeparationBy, SnapMode, Surface,
};
use voxelsplat_core::{
    batch::render_pass_frames,
    png_io,
    render::{Image, render, render_passes},
    scene::build_voxel_scene,
};

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

fn trap() -> Scene {
    let text = std::fs::read_to_string(fixtures().join("trap.scene.json")).unwrap();
    serde_json::from_str(&text).unwrap()
}

/// The trap with a larger view, so one cell is a few pixels wide, and two roles on its
/// base: sides in rust, top in ash.
fn base() -> (Scene, RenderSettings) {
    let mut scene = trap();
    scene.format_version = "1.5.0".to_owned();
    let mesh = &mut scene.parts[0].mesh;
    mesh.role_table = vec!["rust".to_owned()];
    mesh.triangle_roles = vec![0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1];
    let settings = RenderSettings {
        tile_px: 48,
        snap: SnapMode::Stable,
        ..RenderSettings::default()
    };
    (scene, settings)
}

fn check_image(name: &str, image: &Image) {
    let golden = fixtures().join("golden").join(format!("{name}.png"));
    if std::env::var_os("VOXELSPLAT_UPDATE_GOLDEN").is_some() {
        std::fs::write(&golden, png_io::encode(image).unwrap()).unwrap();
    }
    let expected = png_io::decode(&std::fs::read(&golden).unwrap_or_else(|_| {
        panic!("missing golden {golden:?}; run with VOXELSPLAT_UPDATE_GOLDEN=1 and the test name")
    }))
    .unwrap();
    assert_eq!(*image, expected, "{name} differs from its golden image");
}

fn draw(scene: &Scene, settings: &RenderSettings) -> Image {
    render(&build_voxel_scene(scene).unwrap(), settings).unwrap()
}

/// Gives every role of the trap (ash, rust, copper) the same named look.
fn with_look(name: &str, look: Option<MaterialLook>) -> (Scene, RenderSettings) {
    let (scene, mut settings) = base();
    for role in ["ash", "rust", "copper"] {
        settings.role_looks.insert(role.to_owned(), name.to_owned());
    }
    if let Some(look) = look {
        settings.looks.insert(name.to_owned(), look);
    }
    (scene, settings)
}

fn pattern_golden(name: &str) {
    let (scene, settings) = with_look(name, None);
    check_image(&format!("look_{name}"), &draw(&scene, &settings));
}

#[test]
fn look_flecks() {
    pattern_golden("flecks");
}

#[test]
fn look_none() {
    pattern_golden("none");
}

#[test]
fn look_grain() {
    pattern_golden("grain");
}

#[test]
fn look_strata() {
    pattern_golden("strata");
}

#[test]
fn look_plates() {
    pattern_golden("plates");
}

#[test]
fn look_mottle() {
    pattern_golden("mottle");
}

#[test]
fn look_hatch() {
    pattern_golden("hatch");
}

#[test]
fn look_tile() {
    let tile = MaterialLook {
        pattern: LookPattern::Tile,
        tile: Some(LookTile {
            size: [4, 4],
            values: vec![1, 0, 0, 0, 0, 2, 0, 0, 0, 0, 1, 0, 0, 0, 0, 2],
        }),
        ..MaterialLook::default()
    };
    let (scene, settings) = with_look("checks", Some(tile));
    check_image("look_tile", &draw(&scene, &settings));
}

fn seeded(seed: u32) -> Image {
    let look = MaterialLook {
        pattern: LookPattern::Flecks,
        seed,
        light: Some(0.3),
        dark: Some(0.3),
        light_role: Some("frost".to_owned()),
        ..MaterialLook::default()
    };
    let (scene, settings) = with_look("speckled", Some(look));
    draw(&scene, &settings)
}

#[test]
fn look_seeds_differ() {
    let (a, b) = (seeded(1), seeded(2));
    check_image("look_seed_1", &a);
    check_image("look_seed_2", &b);
    assert_ne!(a, b);
}

fn metal_scene() -> (Scene, RenderSettings) {
    let (scene, mut settings) = base();
    settings.surfaces.insert(
        "copper".to_owned(),
        Surface {
            metallic: 0.7,
            roughness: 0.4,
        },
    );
    settings.surfaces.insert(
        "rust".to_owned(),
        Surface {
            metallic: 0.6,
            roughness: 0.5,
        },
    );
    settings.lighting = Some(Lighting {
        lights: vec![
            Light::Sun {
                direction: [-0.5, 0.2, -1.0],
                color: [1.0; 3],
                strength: 3.0,
            },
            Light::Point {
                position: [0.6, -1.0, 1.2],
                color: [1.0, 0.8, 0.6],
                strength: 3.0,
            },
        ],
        ambient: [0.2; 3],
        steps: 0,
    });
    (scene, settings)
}

#[test]
fn surface_metal_lit() {
    let (scene, settings) = metal_scene();
    let lit = draw(&scene, &settings);
    check_image("surface_metal_lit", &lit);
    let mut matte = settings.clone();
    matte.surfaces.clear();
    assert_ne!(lit, draw(&scene, &matte));
}

#[test]
fn surface_metal_specular_pass() {
    let (scene, settings) = metal_scene();
    let passes = render_passes(&build_voxel_scene(&scene).unwrap(), &settings).unwrap();
    check_image("surface_metal_specular", &passes.specular);
}

fn outlined() -> (Scene, RenderSettings) {
    let (scene, mut settings) = base();
    settings.outline = Some([16, 14, 20]);
    (scene, settings)
}

#[test]
fn outline_part_overrides() {
    let (scene, mut settings) = outlined();
    settings.part_outlines.insert(
        "ram".to_owned(),
        Some(SectionOutline {
            color: Some([255, 255, 255]),
            px: Some(1),
        }),
    );
    settings.part_outlines.insert("crest".to_owned(), None);
    check_image("outline_part", &draw(&scene, &settings));
}

#[test]
fn outline_role_overrides() {
    let (scene, mut settings) = outlined();
    settings.role_outlines.insert(
        "rust".to_owned(),
        Some(SectionOutline {
            color: Some([200, 40, 40]),
            px: Some(1),
        }),
    );
    settings.role_outlines.insert("ash".to_owned(), None);
    check_image("outline_role", &draw(&scene, &settings));
}

fn separated(by: SeparationBy) -> Image {
    let (scene, mut settings) = outlined();
    settings.outline = None;
    settings.separation = Some(Separation {
        by,
        color: [255, 60, 200],
        px: 1,
    });
    draw(&scene, &settings)
}

#[test]
fn separation_by_part() {
    check_image("separation_part", &separated(SeparationBy::Part));
}

#[test]
fn separation_by_role() {
    check_image("separation_role", &separated(SeparationBy::Role));
}

#[test]
fn all_three_features_are_identical_at_any_thread_count() {
    let text = std::fs::read_to_string(fixtures().join("trap_looks.scene.json")).unwrap();
    let scene: Scene = serde_json::from_str(&text).unwrap();
    scene.validate().unwrap();
    let settings = scene.render_settings();
    let built = build_voxel_scene(&scene).unwrap();
    let mut moved = scene.clone();
    moved.parts[0].transform[3] += 1.0;
    let frames = vec![built.clone(), build_voxel_scene(&moved).unwrap(), built];
    let one = render_pass_frames(&frames, &settings, 1).unwrap();
    let four = render_pass_frames(&frames, &settings, 4).unwrap();
    assert_eq!(one, four);
    // The scene really exercises the features: highlights and a custom halo show up.
    let passes = &one[0];
    assert!(passes.specular.rgba.chunks_exact(4).any(|p| p[3] > 0));
    assert!(
        passes
            .color
            .rgba
            .chunks_exact(4)
            .any(|p| p[..3] == [255, 255, 255] && p[3] == 255)
    );
}
