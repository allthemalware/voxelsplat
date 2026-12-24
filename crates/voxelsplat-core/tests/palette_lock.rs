// CONTRACT
//! Limiting the finished image to a palette (scene format 1.6, `palette_lock`).

use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

use voxelsplat_contract::{
    Ascii, Camera, CameraKind, Dither, PaletteLock, RenderSettings, Scene, Separation,
};
use voxelsplat_core::{
    palette, png_io,
    render::{Image, Passes, render_passes},
    scene::build_voxel_scene,
};

const FOUR: [[u8; 3]; 4] = [[15, 56, 15], [48, 98, 48], [139, 172, 15], [155, 188, 15]];

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

fn trap() -> Scene {
    let text = std::fs::read_to_string(fixtures().join("trap.scene.json")).unwrap();
    let mut scene: Scene = serde_json::from_str(&text).unwrap();
    scene.format_version = "1.6.0".to_owned();
    scene
}

fn lock(colors: &[[u8; 3]], dither: Dither, strength: f64) -> Option<PaletteLock> {
    Some(PaletteLock {
        colors: colors.to_vec(),
        dither,
        strength,
    })
}

fn draw(scene: &Scene, edit: impl Fn(&mut RenderSettings)) -> Passes {
    let mut settings = scene.render_settings();
    edit(&mut settings);
    settings.validate().unwrap();
    render_passes(&build_voxel_scene(scene).unwrap(), &settings).unwrap()
}

fn colours(passes: &Passes) -> BTreeSet<[u8; 3]> {
    let pixels = passes.color.rgba.chunks_exact(4);
    pixels
        .filter(|p| p[3] != 0)
        .map(|p| [p[0], p[1], p[2]])
        .collect()
}

#[test]
fn everything_drawn_is_in_the_palette() {
    let allowed: BTreeSet<_> = FOUR.into_iter().collect();
    for dither in [Dither::None, Dither::Ordered] {
        for characters in [false, true] {
            let out = draw(&trap(), |s| {
                s.outline = Some([200, 30, 30]);
                s.separation = Some(Separation {
                    color: [0, 0, 255],
                    ..Separation::default()
                });
                s.ascii = characters.then(|| Ascii {
                    background: true,
                    ..Ascii::default()
                });
                s.palette_lock = lock(&FOUR, dither, 1.0);
            });
            let used = colours(&out);
            assert!(used.is_subset(&allowed) && used.len() > 1, "{used:?}");
        }
    }
}

#[test]
fn without_dither_each_pixel_takes_its_nearest_colour() {
    let free = draw(&trap(), |_| {});
    for (dither, strength) in [(Dither::None, 1.0), (Dither::Ordered, 0.0)] {
        let locked = draw(&trap(), |s| s.palette_lock = lock(&FOUR, dither, strength));
        for (a, b) in free
            .color
            .rgba
            .chunks_exact(4)
            .zip(locked.color.rgba.chunks_exact(4))
        {
            assert_eq!(a[3], b[3]);
            if a[3] != 0 {
                assert_eq!(b[..3], palette::quantize([a[0], a[1], a[2]], &FOUR));
            }
        }
    }
}

#[test]
fn the_other_passes_do_not_change() {
    let free = draw(&trap(), |_| {});
    let mut locked = draw(&trap(), |s| {
        s.palette_lock = lock(&FOUR, Dither::Ordered, 1.0)
    });
    assert_ne!(free.color, locked.color);
    locked.color = free.color.clone();
    assert_eq!(free, locked);
}

/// One plain slab seen from above, in one colour.
fn slab(grey: u8, extra: bool) -> Scene {
    let quad = |lo: [f32; 2], hi: [f32; 2]| {
        serde_json::json!({
            "positions": [lo[0],lo[1],0.01, hi[0],lo[1],0.01, hi[0],hi[1],0.01, lo[0],hi[1],0.01],
            "triangles": [0,1,2, 0,2,3],
        })
    };
    let part = |id: &str, mesh| {
        serde_json::json!({
            "id": id, "parent_id": null, "role": "plain", "strike": false,
            "transform": [1.0,0.0,0.0,0.0, 0.0,1.0,0.0,0.0, 0.0,0.0,1.0,0.0, 0.0,0.0,0.0,1.0],
            "mesh": mesh,
        })
    };
    let mut parts = vec![part("slab", quad([0.0, 0.0], [4.0, 4.0]))];
    if extra {
        parts.push(part("far", quad([4.6, 5.3], [5.0, 6.1])));
    }
    serde_json::from_value(serde_json::json!({
        "format_version": "1.6.0",
        "grid": {"origin": [0.0,0.0,0.0], "voxel_size": 0.0625, "seed": 1},
        "topology_mode": "surface",
        "parts": parts,
        "render": {
            "camera": {"kind": "top"}, "outline": null, "padding_px": 0,
            "palette": {"plain": [grey, grey, grey]},
            "look": {"fleck_light": 0.0, "fleck_dark": 0.0},
        },
    }))
    .unwrap()
}

#[test]
fn ordered_dither_mixes_two_colours_in_the_right_share() {
    let two = [[0, 0, 0], [255, 255, 255]];
    for (grey, strength, want) in [
        (64u8, 1.0, 0.25),
        (128, 1.0, 0.5),
        (191, 1.0, 0.75),
        (64, 0.5, 0.125),
    ] {
        let out = draw(&slab(grey, false), |s| {
            s.palette_lock = lock(&two, Dither::Ordered, strength)
        });
        let ink: Vec<_> = out
            .color
            .rgba
            .chunks_exact(4)
            .filter(|p| p[3] != 0)
            .collect();
        let white = ink.iter().filter(|p| p[0] == 255).count() as f64 / ink.len() as f64;
        assert!(
            (white - want).abs() < 0.04,
            "grey {grey}: {white}, not {want}"
        );
    }
    // A colour that is in the palette stays plain.
    let out = draw(&slab(255, false), |s| {
        s.palette_lock = lock(&two, Dither::Ordered, 1.0)
    });
    assert_eq!(colours(&out).len(), 1);
}

#[test]
fn a_mix_uses_neighbouring_colours_of_a_like_hue() {
    let mixed = |rgb: [u8; 3], colors: &[[u8; 3]]| {
        let mut image = Image::new(16, 16);
        image.fill_rect(0, 0, 16, 16, rgb);
        let lock = lock(colors, Dither::Ordered, 1.0).unwrap();
        voxelsplat_core::lock::apply(&mut image, [0, 0], 1, &lock);
        let mut counts = BTreeMap::new();
        for p in image.rgba.chunks_exact(4) {
            *counts.entry([p[0], p[1], p[2]]).or_insert(0) += 1;
        }
        counts
    };
    // A colour on the far side of the nearest one doesn't stop the mix.
    let greys = [[0; 3], [100; 3], [200; 3]];
    let light = mixed([140; 3], &greys);
    assert_eq!(light, BTreeMap::from([([100; 3], 160), ([200; 3], 96)]));
    // Black and white don't mix across the grey between them.
    let dark = mixed([64; 3], &[[0; 3], [255; 3], [128; 3]]);
    assert!(!dark.contains_key(&[255; 3]) && dark.len() == 2, "{dark:?}");
    // Red would bring blue-grey closer to grey, but as dots it only looks like noise.
    let stone = mixed([110, 104, 118], &[[86, 108, 134], [177, 62, 83]]);
    assert_eq!(stone, BTreeMap::from([([86, 108, 134], 256)]));
}

#[test]
fn the_pattern_stays_put_when_the_image_grows() {
    let two = [[0, 0, 0], [255, 255, 255]];
    let small = draw(&slab(96, false), |s| {
        s.palette_lock = lock(&two, Dither::Ordered, 1.0)
    });
    let large = draw(&slab(96, true), |s| {
        s.palette_lock = lock(&two, Dither::Ordered, 1.0)
    });
    assert_ne!(small.origin, large.origin);
    let (dx, dy) = (
        large.origin[0] - small.origin[0],
        large.origin[1] - small.origin[1],
    );
    for y in 0..small.color.height {
        for x in 0..small.color.width {
            let there = large
                .color
                .pixel((x as i32 + dx) as u32, (y as i32 + dy) as u32);
            assert_eq!(small.color.pixel(x, y), there, "{x},{y}");
        }
    }
}

#[test]
fn a_dither_dot_is_one_splat() {
    let two = [[0, 0, 0], [255, 255, 255]];
    let out = draw(&slab(128, false), |s| {
        s.splat_px = 4;
        s.tile_px = 64;
        s.palette_lock = lock(&two, Dither::Ordered, 1.0);
    });
    for y in 0..out.color.height {
        for x in 0..out.color.width {
            let corner = out.color.pixel(x - x % 4, y - y % 4);
            assert_eq!(out.color.pixel(x, y), corner, "{x},{y}");
        }
    }
}

fn check(name: &str, dither: Dither) {
    let image = draw(&trap(), |s| {
        s.camera = Camera {
            kind: CameraKind::Tilt,
            ..Camera::default()
        };
        s.palette_lock = lock(&FOUR, dither, 1.0);
    })
    .color;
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
fn locked_images_match_their_goldens() {
    check("lock_plain", Dither::None);
    check("lock_ordered", Dither::Ordered);
}
