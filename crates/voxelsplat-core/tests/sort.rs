// CONTRACT
//! Drawing order by splat (scene format 1.6, `sort: "splat"`).

use voxelsplat_contract::{Camera, CameraKind, RenderSettings, Scene, SortMode};
use voxelsplat_core::{
    render::{Image, Passes, render_passes},
    scene::build_voxel_scene,
};

const HALO: [u8; 3] = [255, 0, 255];

/// A scene of axis-aligned boxes given as (part ID, role, lower corner, upper corner), in tiles.
fn boxes(list: &[(&str, &str, [f32; 3], [f32; 3])]) -> Scene {
    let parts: Vec<_> = list
        .iter()
        .map(|(id, role, lo, hi)| {
            let positions: Vec<f32> = (0..8)
                .flat_map(|i| [0, 1, 2].map(|k| if i >> k & 1 == 1 { hi[k] } else { lo[k] }))
                .collect();
            serde_json::json!({
                "id": id, "parent_id": null, "role": role, "strike": false,
                "transform": [1.0,0.0,0.0,0.0, 0.0,1.0,0.0,0.0, 0.0,0.0,1.0,0.0, 0.0,0.0,0.0,1.0],
                "mesh": {"positions": positions, "triangles": [
                    0,2,1, 1,2,3,  4,5,6, 5,7,6,  0,1,4, 1,5,4,
                    2,6,3, 3,6,7,  0,4,2, 2,4,6,  1,3,5, 3,7,5]},
            })
        })
        .collect();
    serde_json::from_value(serde_json::json!({
        "format_version": "1.6.0",
        "grid": {"origin": [0.0, 0.0, 0.0], "voxel_size": 0.0625, "seed": 1},
        "topology_mode": "surface",
        "parts": parts,
    }))
    .unwrap()
}

/// A floor whose middle is nearer to the camera than the crate standing at its back.
fn room() -> Scene {
    boxes(&[
        ("floor", "ash", [-2.0, -2.0, -0.25], [2.0, 2.0, 0.0]),
        ("crate", "rust", [-1.5, -0.5, 0.0], [-0.5, 0.5, 1.0]),
    ])
}

fn passes(scene: &Scene, kind: CameraKind, edit: impl Fn(&mut RenderSettings)) -> Passes {
    let mut settings = RenderSettings {
        camera: Camera {
            kind,
            ..Camera::default()
        },
        outline: Some(HALO),
        ..RenderSettings::default()
    };
    edit(&mut settings);
    settings.validate().unwrap();
    render_passes(&build_voxel_scene(scene).unwrap(), &settings).unwrap()
}

fn by_splat(settings: &mut RenderSettings) {
    settings.sort = SortMode::Splat;
}

/// Pixels of part `number` (counting from 1), relative to the scene origin.
fn owned(passes: &Passes, number: u8) -> Vec<[i64; 2]> {
    coloured(&passes.part_id, passes.origin, [number, 0, 0])
}

fn coloured(image: &Image, origin: [i32; 2], rgb: [u8; 3]) -> Vec<[i64; 2]> {
    let mut found = Vec::new();
    for y in 0..image.height {
        for x in 0..image.width {
            let p = image.pixel(x, y);
            if p[3] == 255 && p[..3] == rgb {
                found.push([
                    i64::from(x) - i64::from(origin[0]),
                    i64::from(y) - i64::from(origin[1]),
                ]);
            }
        }
    }
    found
}

#[test]
fn a_floor_never_covers_what_stands_on_it() {
    let crate_alone = boxes(&[("crate", "rust", [-1.5, -0.5, 0.0], [-0.5, 0.5, 1.0])]);
    for kind in [CameraKind::Tilt, CameraKind::Iso] {
        let whole = owned(&passes(&crate_alone, kind, by_splat), 1);
        let part = owned(&passes(&room(), kind, |_| {}), 2);
        let splat = owned(&passes(&room(), kind, by_splat), 2);
        assert!(
            part.len() < whole.len(),
            "{kind:?}: the part order hides some of it"
        );
        // Splats are larger than cells, so the floor may cover the lowest row.
        assert!(
            splat.len() * 100 >= whole.len() * 94,
            "{kind:?}: {} of {} pixels show",
            splat.len(),
            whole.len()
        );
    }
}

#[test]
fn nearer_things_still_hide_farther_ones() {
    let scene = boxes(&[
        ("wall", "ash", [1.0, -1.0, 0.0], [1.25, 1.0, 2.0]),
        ("crate", "rust", [-0.5, -0.25, 0.0], [0.0, 0.25, 0.5]),
    ]);
    let shown = owned(&passes(&scene, CameraKind::Tilt, by_splat), 2);
    assert!(shown.is_empty(), "{} pixels show through", shown.len());
}

#[test]
fn the_order_of_the_part_list_does_not_matter() {
    let mut reversed = room();
    reversed.parts.reverse();
    for kind in [CameraKind::Tilt, CameraKind::Iso] {
        let one = owned(&passes(&room(), kind, by_splat), 2);
        let other = owned(&passes(&reversed, kind, by_splat), 1);
        assert!(
            one.len().abs_diff(other.len()) * 50 <= one.len(),
            "{kind:?}"
        );
    }
}

#[test]
fn halos_leave_all_ink_alone() {
    let mut fine = room();
    fine.grid.voxel_size = 1.0 / 48.0;
    for (scene, kind) in [
        (&room(), CameraKind::Tilt),
        (&room(), CameraKind::Iso),
        (&fine, CameraKind::Tilt),
        (&fine, CameraKind::Iso),
    ] {
        let with = passes(scene, kind, by_splat);
        let without = passes(scene, kind, |s| {
            by_splat(s);
            s.outline = None;
        });
        for number in [1, 2] {
            assert_eq!(owned(&with, number), owned(&without, number), "{kind:?}");
        }
        let halo = coloured(&with.color, with.origin, HALO);
        assert!(!halo.is_empty());
        // Ink of the nearest part is never repainted.
        let crate_ink = owned(&with, 2);
        assert!(halo.iter().all(|p| !crate_ink.contains(p)), "{kind:?}");
    }
}

#[test]
fn a_part_is_outlined_against_the_one_behind_it() {
    let with = passes(&room(), CameraKind::Tilt, by_splat);
    let floor = owned(&with, 1);
    let halo = coloured(&with.color, with.origin, HALO);
    let on_floor = halo.iter().filter(|p| floor.contains(p)).count();
    assert!(on_floor > 20, "{on_floor} halo pixels lie over the floor");
}

#[test]
fn one_part_draws_the_same_either_way() {
    let scene = boxes(&[("crate", "rust", [-0.5, -0.5, 0.0], [0.5, 0.5, 1.0])]);
    for kind in [
        CameraKind::Tilt,
        CameraKind::Iso,
        CameraKind::Side,
        CameraKind::Front,
        CameraKind::Top,
    ] {
        assert_eq!(
            passes(&scene, kind, by_splat),
            passes(&scene, kind, |_| {}),
            "{kind:?}"
        );
    }
}

#[test]
fn every_pixel_shows_the_nearest_depth() {
    let part = passes(&room(), CameraKind::Tilt, |_| {});
    let splat = passes(&room(), CameraKind::Tilt, by_splat);
    assert_eq!(part.origin, splat.origin);
    let pairs = part
        .depth
        .rgba
        .chunks_exact(4)
        .zip(splat.depth.rgba.chunks_exact(4));
    let mut nearer = 0;
    for (a, b) in pairs {
        assert!(b[0] >= a[0] && a[3] == b[3]);
        nearer += usize::from(b[0] > a[0]);
    }
    assert!(nearer > 0);
}
