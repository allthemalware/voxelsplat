// CONTRACT
//! Tilted cameras and turns in 4, 8 or 16 directions (scene format 1.6).

use std::path::PathBuf;

use voxelsplat_contract::{Camera, CameraKind, RenderSettings, Scene, Turn};
use voxelsplat_core::{
    camera::Projector,
    linalg::{Vec3, dot},
    png_io,
    render::{Image, render},
    scene::build_voxel_scene,
};

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

fn fixture(name: &str) -> Scene {
    let text = std::fs::read_to_string(fixtures().join(name)).unwrap();
    let mut scene: Scene = serde_json::from_str(&text).unwrap();
    scene.format_version = "1.6.0".to_owned();
    scene
}

fn tilt(ground: f64, height: Option<f64>) -> Camera {
    Camera {
        kind: CameraKind::Tilt,
        ground: Some(ground),
        height,
        ..Camera::default()
    }
}

fn turned(camera: Camera, step: u8, of: u8) -> Camera {
    Camera {
        turn: Some(Turn { step, of }),
        ..camera
    }
}

fn kind(kind: CameraKind) -> Camera {
    Camera {
        kind,
        ..Camera::default()
    }
}

fn draw(scene: &Scene, camera: Camera, edit: impl Fn(&mut RenderSettings)) -> Image {
    let mut settings = scene.render_settings();
    settings.camera = camera;
    edit(&mut settings);
    settings.validate().unwrap();
    render(&build_voxel_scene(scene).unwrap(), &settings).unwrap()
}

/// The one-tile cube fixture at 16 voxels per tile.
fn cube() -> Scene {
    let mut scene = fixture("cube.scene.json");
    scene.grid.voxel_size = 1.0 / 16.0;
    scene
}

/// The cube with its mesh replaced by an octahedron two tiles across.
fn octahedron() -> Scene {
    let mut scene = cube();
    let mesh = &mut scene.parts[0].mesh;
    mesh.positions = [
        [1.0, 0.0, 0.0],
        [-1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, -1.0, 0.0],
        [0.0, 0.0, 1.0],
        [0.0, 0.0, -1.0],
    ]
    .concat();
    mesh.triangles = [
        [0, 2, 4],
        [2, 1, 4],
        [1, 3, 4],
        [3, 0, 4],
        [2, 0, 5],
        [1, 2, 5],
        [3, 1, 5],
        [0, 3, 5],
    ]
    .concat();
    mesh.role_table.clear();
    mesh.triangle_roles.clear();
    scene
}

#[test]
fn tilt_projects_floors_by_ground_and_walls_by_height() {
    let p = Projector::new(tilt(0.5, Some(0.75)), 40);
    assert_eq!(p.project([1.0, 2.0, 4.0]), (80.0, -100.0));
    assert_eq!(p.project([0.0, 1.0, 0.0]), (40.0, 0.0));
    let front = Projector::new(kind(CameraKind::Front), 40);
    let flat = Projector::new(tilt(0.0, None), 40);
    assert_eq!(
        flat.project([1.0, 2.0, 4.0]),
        front.project([1.0, 2.0, 4.0])
    );
}

#[test]
fn tilt_axes_are_orthonormal_and_follow_the_projection() {
    for (ground, height) in [
        (0.5, None),
        (0.0, None),
        (1.0, None),
        (0.7, Some(0.7)),
        (1.0, Some(1.0)),
        (0.25, Some(1.0)),
    ] {
        let p = Projector::new(tilt(ground, height), 32);
        let [right, up, toward] = p.screen_axes();
        for (a, b, want) in [
            (right, right, 1.0),
            (up, up, 1.0),
            (toward, toward, 1.0),
            (right, up, 0.0),
            (right, toward, 0.0),
            (up, toward, 0.0),
        ] {
            assert!((dot(a, b) - want).abs() < 1e-12, "{ground} {height:?}");
        }
        assert_eq!(toward, p.to_camera());
        let cross = [
            right[1] * up[2] - right[2] * up[1],
            right[2] * up[0] - right[0] * up[2],
            right[0] * up[1] - right[1] * up[0],
        ];
        assert!((dot(cross, toward) - 1.0).abs() < 1e-12, "right-handed");
        let (x, y) = p.project(toward);
        assert!(
            x.abs() < 1e-9 && y.abs() < 1e-9,
            "a point hides those behind it"
        );
        assert!(p.project(right).0 > 0.0 && p.project(up).1 < 0.0);
    }
}

#[test]
fn turns_go_counter_clockwise_in_even_steps() {
    let near = |a: Vec3, b: Vec3| (0..3).all(|k| (a[k] - b[k]).abs() < 1e-12);
    let half = std::f64::consts::FRAC_1_SQRT_2;
    let at = |step, of| Projector::new(turned(tilt(0.5, None), step, of), 32);
    assert!(near(at(1, 8).rotate([1.0, 0.0, 3.0]), [half, half, 3.0]));
    assert!(near(at(3, 8).rotate([1.0, 0.0, 0.0]), [-half, half, 0.0]));
    for step in 0..16u8 {
        let angle = f64::from(step) * std::f64::consts::PI / 8.0;
        let want = [
            2.0 * angle.cos() - angle.sin(),
            2.0 * angle.sin() + angle.cos(),
            0.5,
        ];
        assert!(near(at(step, 16).rotate([2.0, 1.0, 0.5]), want), "{step}");
    }
    // Whole quarters are exact, not merely close.
    assert_eq!(at(1, 4).rotate([1.0, 2.0, 3.0]), [-2.0, 1.0, 3.0]);
    assert_eq!(at(6, 8).rotate([1.0, 2.0, 3.0]), [2.0, -1.0, 3.0]);
}

#[test]
fn whole_quarter_turns_match_rotation_steps() {
    let scene = fixture("trap.scene.json");
    for camera in [
        kind(CameraKind::Iso),
        kind(CameraKind::Side),
        kind(CameraKind::Front),
        kind(CameraKind::Top),
        tilt(0.5, None),
    ] {
        for step in 0..4u8 {
            let quarter = Camera {
                rotation_steps: step,
                ..camera
            };
            let want = draw(&scene, quarter, |_| {});
            assert_eq!(draw(&scene, turned(camera, step, 4), |_| {}), want);
            assert_eq!(draw(&scene, turned(camera, step * 2, 8), |_| {}), want);
            assert_eq!(draw(&scene, turned(camera, step * 4, 16), |_| {}), want);
        }
    }
}

/// Transparent pixels with ink on all four sides, somewhere along their row and column.
fn enclosed_gaps(image: &Image) -> usize {
    let (w, h) = (image.width, image.height);
    let ink = |x: u32, y: u32| image.pixel(x, y)[3] != 0;
    let mut gaps = 0;
    for y in 0..h {
        for x in 0..w {
            let enclosed = (0..x).any(|i| ink(i, y))
                && (x + 1..w).any(|i| ink(i, y))
                && (0..y).any(|j| ink(x, j))
                && (y + 1..h).any(|j| ink(x, j));
            if !ink(x, y) && enclosed {
                gaps += 1;
            }
        }
    }
    gaps
}

#[test]
fn turned_and_tilted_shapes_have_no_pinholes() {
    for (name, scene) in [
        ("coarse cube", fixture("cube.scene.json")),
        ("cube", cube()),
        ("octahedron", octahedron()),
    ] {
        for (label, camera) in [
            ("low", tilt(0.3, None)),
            ("half", tilt(0.5, None)),
            ("high", tilt(0.8, None)),
            ("oblique", tilt(1.0, Some(1.0))),
            ("iso", kind(CameraKind::Iso)),
            ("side", kind(CameraKind::Side)),
            ("top", kind(CameraKind::Top)),
        ] {
            for step in 0..16 {
                // Whole quarters of the older cameras keep one splat per cell, which is
                // smaller than a coarse voxel.
                if name == "coarse cube" && camera.kind != CameraKind::Tilt && step % 4 == 0 {
                    continue;
                }
                let image = draw(&scene, turned(camera, step, 16), |s| s.outline = None);
                assert_eq!(enclosed_gaps(&image), 0, "{name} {label} step {step}");
            }
        }
    }
}

#[test]
fn a_turned_cube_is_as_wide_as_its_diagonal() {
    let scene = cube();
    let xs = scene.parts[0].mesh.positions.chunks(3).map(|p| p[0]);
    let side = f64::from(xs.clone().fold(f32::MIN, f32::max) - xs.fold(f32::MAX, f32::min));
    let width = |step| {
        let image = draw(&scene, turned(tilt(0.5, None), step, 8), |s| {
            s.outline = None;
            s.padding_px = 0;
            s.tile_px = 64;
            s.splat_px = 2;
        });
        f64::from(image.width)
    };
    // Voxels touched by the mesh may reach one cell past it on each side.
    let cell = f64::from(scene.grid.voxel_size) * 64.0;
    for (step, want) in [
        (0, side * 64.0),
        (1, side * 64.0 * std::f64::consts::SQRT_2),
    ] {
        let got = width(step);
        assert!(
            got >= want - 2.0 && got <= want + 3.0 * cell + 2.0,
            "step {step}: {got}, expected about {want}"
        );
    }
}

#[test]
fn tilt_shades_tops_left_and_right_walls_apart() {
    let p = Projector::new(tilt(0.5, None), 32);
    let half = std::f64::consts::FRAC_1_SQRT_2;
    assert_eq!(p.shade_class([0.0, 0.0, 1.0]), 0);
    assert_eq!(p.shade_class([1.0, 0.0, 0.0]), 1);
    assert_eq!(p.shade_class([half, -half, 0.0]), 1);
    assert_eq!(p.shade_class([half, half, 0.0]), 2);
    assert_eq!(p.shade_class([0.92, 0.38, 0.0]), 1);
    assert_eq!(p.shade_class([0.38, 0.92, 0.0]), 2);
    let front = Projector::new(kind(CameraKind::Front), 32);
    assert_eq!(
        front.shade_class([1.0, 0.0, 0.0]),
        0,
        "others stay unshaded"
    );
}

#[test]
fn moving_by_whole_splats_moves_every_pixel_alike() {
    let scene = cube();
    let mut moved = scene.clone();
    // Three tiles along screen right, before the camera's own turn of nothing.
    moved.parts[0].transform[7] += 3.0;
    for camera in [tilt(0.5, None), tilt(0.8, None), tilt(1.0, Some(1.0))] {
        assert_eq!(draw(&scene, camera, |_| {}), draw(&moved, camera, |_| {}));
    }
}

fn check(name: &str, camera: Camera) {
    let image = draw(&fixture("trap.scene.json"), camera, |_| {});
    let golden = fixtures().join("golden").join(format!("{name}.png"));
    if std::env::var_os("VOXELSPLAT_UPDATE_GOLDEN").is_some() {
        std::fs::write(&golden, png_io::encode(&image).unwrap()).unwrap();
    }
    let expected = png_io::decode(&std::fs::read(&golden).unwrap_or_else(|_| {
        panic!("missing golden {golden:?}; run with VOXELSPLAT_UPDATE_GOLDEN=1")
    }))
    .unwrap();
    assert_eq!(image, expected, "{name} differs from its golden image");
}

#[test]
fn tilted_views_match_their_goldens() {
    check("tilt_half_0_of_8", turned(tilt(0.5, None), 0, 8));
    check("tilt_half_1_of_8", turned(tilt(0.5, None), 1, 8));
    check("tilt_high_5_of_16", turned(tilt(0.8, None), 5, 16));
    check("tilt_oblique_3_of_8", turned(tilt(1.0, Some(1.0)), 3, 8));
    check("tilt_iso_1_of_8", turned(kind(CameraKind::Iso), 1, 8));
}
