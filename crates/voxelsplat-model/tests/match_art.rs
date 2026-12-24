// CONTRACT
//! Reading palette, pixel size and outline from a game's own art.

use voxelsplat_core::render::Image;
use voxelsplat_model::{ArtMatch, MatchOptions, ModelSettings, Profile, match_art};

const SKY: [u8; 3] = [99, 155, 255];
const GRASS: [u8; 3] = [106, 190, 48];
const SHADE: [u8; 3] = [55, 148, 110];
const SKIN: [u8; 3] = [238, 195, 154];
const INK: [u8; 3] = [34, 32, 52];

/// 60 by 40 art pixels: sky, two greens and three outlined figures.
fn art() -> Image {
    let mut image = Image::new(60, 40);
    image.fill_rect(0, 0, 60, 24, SKY);
    image.fill_rect(0, 24, 60, 16, GRASS);
    for x in (0..60).step_by(7) {
        image.fill_rect(x, 26 + x % 5, 4, 3, SHADE);
    }
    for (x, y) in [(6, 10), (24, 14), (43, 9)] {
        image.fill_rect(x, y, 9, 15, INK);
        image.fill_rect(x + 1, y + 1, 7, 13, SKIN);
        image.fill_rect(x + 1, y + 7, 7, 1, INK);
    }
    image
}

/// `image` enlarged `k` times, with the first `cut` rows and columns cropped off.
fn enlarged(image: &Image, k: u32, cut: [u32; 2]) -> Image {
    let big = image.scaled(k).unwrap();
    let mut out = Image::new(big.width - cut[0], big.height - cut[1]);
    for y in 0..out.height {
        for x in 0..out.width {
            let p = big.pixel(x + cut[0], y + cut[1]);
            out.fill_rect_rgba(i64::from(x), i64::from(y), 1, 1, p);
        }
    }
    out
}

fn read(image: Image) -> ArtMatch {
    match_art(&[image], &MatchOptions::default()).unwrap()
}

fn colours(found: &ArtMatch) -> Vec<[u8; 3]> {
    let mut list: Vec<_> = found.palette.iter().map(|e| e.rgb).collect();
    list.sort();
    list
}

fn own_colours() -> Vec<[u8; 3]> {
    let mut list = vec![SKY, GRASS, SHADE, SKIN, INK];
    list.sort();
    list
}

#[test]
fn enlarged_and_cropped_art_gives_its_pixel_size_and_exact_colours() {
    for (k, cut) in [
        (1, [0, 0]),
        (2, [1, 0]),
        (3, [0, 2]),
        (4, [3, 1]),
        (6, [5, 5]),
    ] {
        let found = read(enlarged(&art(), k, cut));
        assert_eq!(found.pixel_size, k, "cut {cut:?}");
        assert!(found.exact);
        assert_eq!(colours(&found), own_colours());
        assert_eq!(found.outline, Some(INK));
    }
}

#[test]
fn the_palette_is_ordered_by_use_and_its_shares_add_up() {
    let found = read(art());
    assert_eq!(found.palette[0].rgb, SKY);
    assert!(found.palette.windows(2).all(|w| w[0].weight >= w[1].weight));
    let total: f64 = found.palette.iter().map(|e| e.weight).sum();
    assert!((total - 1.0).abs() < 1e-9);
}

#[test]
fn a_few_stray_pixels_do_not_hide_the_pixel_size() {
    let mut shot = enlarged(&art(), 4, [0, 0]);
    // A one-pixel cursor drawn at screen size.
    for i in 0..9 {
        shot.fill_rect(101 + i, 53 + i, 1, 1, [255, 255, 255]);
    }
    assert_eq!(read(shot).pixel_size, 4);
}

#[test]
fn a_few_edges_are_no_grid_but_one_plain_axis_does_not_hide_one() {
    // One box: its four edges would fit a size of 10.
    let mut sprite = Image::new(30, 30);
    sprite.fill_rect(4, 4, 10, 10, SKIN);
    assert_eq!(read(sprite).pixel_size, 1);
    // Upright stripes 3, 6 and 9 pixels wide over one horizon.
    let mut stripes = Image::new(90, 40);
    stripes.fill_rect(0, 0, 90, 40, SKY);
    for x in [3, 12, 21, 36, 60, 75] {
        stripes.fill_rect(x, 0, 6 + (x as u32 % 2) * 3, 25, INK);
    }
    assert_eq!(read(stripes).pixel_size, 3);
}

#[test]
fn art_without_dark_lines_has_no_outline() {
    let mut flat = Image::new(40, 40);
    flat.fill_rect(0, 0, 40, 20, SKY);
    flat.fill_rect(0, 20, 40, 20, INK);
    assert_eq!(read(flat).outline, None);
    let mut light = Image::new(40, 40);
    light.fill_rect(0, 0, 40, 40, INK);
    for x in (0..40).step_by(5) {
        light.fill_rect(x, 0, 1, 40, SKIN);
    }
    assert_eq!(
        read(light).outline,
        None,
        "thin but light lines are no outline"
    );
}

#[test]
fn an_outline_that_also_fills_dark_areas_is_found() {
    // A figure with a dark body in its outline's colour and a lighter thin trim, which
    // alone would pass as lines.
    let trim = [60, 70, 140];
    let mut image = Image::new(60, 40);
    image.fill_rect(0, 0, 60, 40, SKY);
    for x in [4, 24, 44] {
        image.fill_rect(x, 5, 12, 30, INK);
        image.fill_rect(x + 1, 6, 10, 18, SKIN);
        image.fill_rect(x + 2, 26, 8, 1, trim);
        image.fill_rect(x + 2, 30, 8, 1, trim);
    }
    assert_eq!(read(image).outline, Some(INK));
}

#[test]
fn many_colours_are_reduced_to_the_number_asked_for() {
    let mut photo = Image::new(64, 64);
    for y in 0..64u32 {
        for x in 0..64u32 {
            let rgb = [(x * 4) as u8, (y * 4) as u8, ((x + y) * 2) as u8];
            photo.fill_rect(i64::from(x), i64::from(y), 1, 1, rgb);
        }
    }
    let options = MatchOptions {
        colours: 12,
        ..MatchOptions::default()
    };
    let found = match_art(&[photo], &options).unwrap();
    assert!(!found.exact && found.pixel_size == 1);
    assert!((2..=12).contains(&found.palette.len()));
}

#[test]
fn several_images_are_read_together() {
    let mut other = Image::new(30, 30);
    other.fill_rect(0, 0, 30, 30, [1, 2, 3]);
    other.fill_rect(5, 5, 11, 13, GRASS);
    let shots = [
        enlarged(&art(), 3, [0, 0]),
        enlarged(&art(), 3, [1, 1]),
        enlarged(&other, 3, [0, 0]),
    ];
    let found = match_art(&shots, &MatchOptions::default()).unwrap();
    assert_eq!(found.pixel_size, 3);
    assert!(colours(&found).contains(&[1, 2, 3]) && colours(&found).contains(&SKIN));
    assert_eq!(
        found,
        match_art(&shots, &MatchOptions::default()).unwrap(),
        "the same images give the same answer"
    );
}

#[test]
fn transparent_pixels_do_not_count() {
    let mut sprite = Image::new(20, 20);
    sprite.fill_rect_rgba(0, 0, 20, 20, [250, 0, 250, 0]);
    sprite.fill_rect(4, 4, 10, 10, SKIN);
    assert_eq!(colours(&read(sprite)), [SKIN]);
}

#[test]
fn the_profile_is_ready_to_use() {
    let options = MatchOptions {
        tile: 24,
        ..MatchOptions::default()
    };
    let found = match_art(&[enlarged(&art(), 4, [0, 0])], &options).unwrap();
    let mut value = found.profile("shot", &options);
    assert_eq!(value["palette"][0], "#639bff");
    value["models"] = serde_json::json!([{"file": "a.glb"}]);
    let profile = Profile::from_json(&value.to_string()).unwrap();
    assert_eq!(profile.name(), Some("shot"));
    let settings: ModelSettings = profile.settings("a", None, &|_| None).unwrap();
    assert_eq!(settings.voxels_per_tile, 24);
    assert_eq!((settings.render.tile_px, settings.render.splat_px), (24, 1));
    assert_eq!(settings.render.outline, Some(INK));
    assert_eq!(settings.render.palette_lock.unwrap().colors.len(), 5);
}

#[test]
fn bad_input_is_an_error() {
    let error = |images: &[Image], colours, tile| {
        match_art(images, &MatchOptions { colours, tile })
            .unwrap_err()
            .to_string()
    };
    assert!(error(&[], 32, 16).contains("image"));
    assert!(error(&[Image::new(4, 4)], 32, 16).contains("opaque"));
    assert!(error(&[art()], 0, 16).contains("colours"));
    assert!(error(&[art()], 257, 16).contains("colours"));
    assert!(error(&[art()], 32, 0).contains("tile"));
}
