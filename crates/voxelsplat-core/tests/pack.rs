// CONTRACT
//! Sheet layouts: wrapping, fixed cells, spacing, extruded edges and size limits.

use voxelsplat_contract::SheetOptions;
use voxelsplat_core::{
    batch::{SpriteSheet, pack_lines, pack_sheet},
    render::{Frame, Image},
};

/// A frame filled with one colour per index, whose origin is `origin`.
fn frame(index: u8, size: [u32; 2], origin: [i32; 2]) -> Frame {
    let mut image = Image::new(size[0], size[1]);
    image.fill_rect(0, 0, size[0], size[1], [index + 1, 100, 200]);
    Frame { image, origin }
}

/// `n` frames of 4 by 6 with the origin at 2,5.
fn frames(n: u8) -> Vec<Frame> {
    (0..n).map(|i| frame(i, [4, 6], [2, 5])).collect()
}

fn size(sheet: &SpriteSheet) -> [u32; 2] {
    [sheet.image.width, sheet.image.height]
}

fn options(edit: impl Fn(&mut SheetOptions)) -> SheetOptions {
    let mut options = SheetOptions::default();
    edit(&mut options);
    options
}

/// Every cell shows its own frame and nothing else, whatever the layout.
fn check_cells(sheet: &SpriteSheet, frames: &[Frame], scale: u32) {
    assert_eq!(sheet.cells.len(), frames.len());
    for (i, (cell, frame)) in sheet.cells.iter().zip(frames).enumerate() {
        for y in 0..sheet.cell_height {
            for x in 0..sheet.cell_width {
                let sx = i64::from(x / scale) - i64::from(sheet.origin[0] / scale as i32)
                    + i64::from(frame.origin[0]);
                let sy = i64::from(y / scale) - i64::from(sheet.origin[1] / scale as i32)
                    + i64::from(frame.origin[1]);
                let inside = sx >= 0
                    && sy >= 0
                    && sx < i64::from(frame.image.width)
                    && sy < i64::from(frame.image.height);
                let want = if inside {
                    frame.image.pixel(sx as u32, sy as u32)
                } else {
                    [0; 4]
                };
                assert_eq!(
                    sheet.image.pixel(cell[0] + x, cell[1] + y),
                    want,
                    "frame {i} at {x},{y}"
                );
            }
        }
    }
}

#[test]
fn without_options_the_sheet_is_what_it_was() {
    let frames = [
        frame(0, [4, 6], [2, 5]),
        frame(1, [5, 5], [1, 5]),
        frame(2, [3, 7], [2, 4]),
        frame(3, [4, 6], [2, 5]),
        frame(4, [4, 6], [2, 5]),
        frame(5, [4, 6], [2, 5]),
    ];
    let old = pack_sheet(&frames, 3).unwrap();
    let new = pack_lines(&frames, &[3, 3], &SheetOptions::default(), 1).unwrap();
    assert_eq!(old, new);
    assert_eq!([new.margin, new.spacing], [0, 0]);
    let (w, h) = (new.cell_width, new.cell_height);
    assert_eq!(
        new.cells,
        [[0, 0], [w, 0], [2 * w, 0], [0, h], [w, h], [2 * w, h]]
    );
    check_cells(&new, &frames, 1);
}

#[test]
fn every_line_starts_anew_and_wraps_at_the_size_limit() {
    let frames = frames(8);
    // Lines of five, one and two frames.
    let free = pack_lines(&frames, &[5, 1, 2], &SheetOptions::default(), 1).unwrap();
    assert_eq!((free.columns, size(&free)), (5, [20, 18]));
    assert_eq!(free.cells[5], [0, 6]);
    assert_eq!(free.cells[6], [0, 12]);
    let same = pack_lines(&frames, &[5, 1, 2], &options(|o| o.max_size = Some(20)), 1).unwrap();
    assert_eq!(same, free, "a limit that is not reached changes nothing");
    // Four cells fit into 18 pixels.
    let wrapped = pack_lines(&frames, &[8], &options(|o| o.max_size = Some(18)), 1).unwrap();
    assert_eq!((wrapped.columns, size(&wrapped)), (4, [16, 12]));
    check_cells(&wrapped, &frames, 1);
    // Five frames in lines of four, then the other two lines: four lines of 6 pixels.
    let wrapped = pack_lines(&frames, &[5, 1, 2], &options(|o| o.max_size = Some(24)), 1).unwrap();
    assert_eq!(size(&wrapped), [20, 18]);
    let four = options(|o| o.max_size = Some(19));
    let error = pack_lines(&frames, &[5, 1, 2], &four, 1)
        .unwrap_err()
        .to_string();
    assert!(error.contains("16x24") && error.contains("19"), "{error}");
    // A single cell that is too large.
    let error = pack_lines(&frames, &[8], &options(|o| o.max_size = Some(5)), 1)
        .unwrap_err()
        .to_string();
    assert!(error.contains("5") && error.contains("4x"), "{error}");
    // The limit is about the written image.
    let doubled = pack_lines(&frames, &[8], &options(|o| o.max_size = Some(18)), 2).unwrap_err();
    assert!(doubled.to_string().contains("18"), "{doubled}");
    let doubled = pack_lines(&frames, &[8], &options(|o| o.max_size = Some(36)), 2).unwrap();
    assert_eq!((doubled.columns, size(&doubled)), (4, [32, 24]));
    check_cells(&doubled, &frames, 2);
}

#[test]
fn a_fixed_cell_puts_the_origin_at_its_anchor() {
    let frames = frames(3);
    let set = options(|o| {
        o.cell = Some([16, 24]);
        o.anchor = Some([7, 19]);
    });
    let sheet = pack_lines(&frames, &[3], &set, 1).unwrap();
    assert_eq!([sheet.cell_width, sheet.cell_height], [16, 24]);
    assert_eq!(sheet.origin, [7, 19]);
    assert_eq!((sheet.frames[1].x, sheet.frames[1].y), (16 + 5, 14));
    check_cells(&sheet, &frames, 1);
    // Without an anchor: the middle, a quarter of the width above the bottom.
    for (cell, anchor) in [
        ([16, 24], [8, 20]),
        ([48, 48], [24, 36]),
        ([32, 10], [16, 5]),
    ] {
        let sheet = pack_lines(&frames, &[3], &options(|o| o.cell = Some(cell)), 1).unwrap();
        assert_eq!(sheet.origin, anchor, "{cell:?}");
    }
    let scaled = pack_lines(&frames, &[3], &set, 3).unwrap();
    assert_eq!([scaled.cell_width, scaled.cell_height], [48, 72]);
    assert_eq!(scaled.origin, [21, 57]);
    check_cells(&scaled, &frames, 3);
    // Nothing is cut off: the error names the size and the anchor that would do.
    for (cell, anchor) in [
        ([3, 24], [2, 19]),
        ([16, 5], [7, 5]),
        ([16, 24], [1, 19]),
        ([16, 24], [7, 24]),
    ] {
        let set = options(|o| {
            o.cell = Some(cell);
            o.anchor = Some(anchor);
        });
        let error = pack_lines(&frames, &[3], &set, 1).unwrap_err().to_string();
        assert!(
            error.contains("4x6") && error.contains("2,5"),
            "{cell:?}: {error}"
        );
    }
}

#[test]
fn spacing_stays_empty_and_extruded_edges_repeat() {
    let frames = frames(4);
    let sheet = pack_lines(&frames, &[2, 2], &options(|o| o.spacing = 3), 1).unwrap();
    assert_eq!(size(&sheet), [4 * 2 + 3, 6 * 2 + 3]);
    assert_eq!([sheet.margin, sheet.spacing], [0, 3]);
    assert_eq!(sheet.cells, [[0, 0], [7, 0], [0, 9], [7, 9]]);
    assert_eq!(sheet.image.pixel(5, 2), [0; 4]);
    check_cells(&sheet, &frames, 1);

    let set = options(|o| {
        o.spacing = 1;
        o.extrude = 2;
    });
    let sheet = pack_lines(&frames, &[2, 2], &set, 1).unwrap();
    assert_eq!([sheet.margin, sheet.spacing], [2, 5]);
    assert_eq!(size(&sheet), [2 * 8 + 1, 2 * 10 + 1]);
    assert_eq!(sheet.cells, [[2, 2], [11, 2], [2, 13], [11, 13]]);
    check_cells(&sheet, &frames, 1);
    // The border of the first cell is its own colour, corners included.
    for (x, y) in [(0, 0), (1, 4), (7, 9), (6, 0), (3, 9)] {
        assert_eq!(sheet.image.pixel(x, y), [1, 100, 200, 255], "{x},{y}");
    }
    assert_eq!(sheet.image.pixel(8, 4), [0; 4], "the spacing");
    assert_eq!(sheet.image.pixel(9, 4), [2, 100, 200, 255]);
    let scaled = pack_lines(&frames, &[2, 2], &set, 2).unwrap();
    assert_eq!([scaled.margin, scaled.spacing], [4, 10]);
    assert_eq!(scaled.image, sheet.image.scaled(2).unwrap());
}

#[test]
fn power_of_two_rounds_the_written_image_up() {
    let frames = frames(5);
    let set = options(|o| o.power_of_two = true);
    let sheet = pack_lines(&frames, &[5], &set, 1).unwrap();
    assert_eq!(size(&sheet), [32, 8]);
    check_cells(&sheet, &frames, 1);
    assert_eq!(sheet.image.pixel(31, 7), [0; 4]);
    // 60 by 18 at three times the size, not 3 times 32.
    assert_eq!(size(&pack_lines(&frames, &[5], &set, 3).unwrap()), [64, 32]);
    // Rounding up may not break the limit: 20 would become 32, so the line wraps.
    let set = options(|o| {
        o.power_of_two = true;
        o.max_size = Some(30);
    });
    let sheet = pack_lines(&frames, &[5], &set, 1).unwrap();
    assert_eq!((sheet.columns, size(&sheet)), (4, [16, 16]));
}

#[test]
fn options_are_checked() {
    let bad = [
        r#"{"cell": [0, 4]}"#,
        r#"{"anchor": [1, 1]}"#,
        r#"{"max_size": 0}"#,
        r#"{"max_size": 40000}"#,
        r#"{"extrude": 65}"#,
        r#"{"spacing": 257}"#,
    ];
    for text in bad {
        let options: SheetOptions = serde_json::from_str(text).unwrap();
        assert!(options.validate().is_err(), "{text}");
    }
    assert!(serde_json::from_str::<SheetOptions>(r#"{"cel": [1, 4]}"#).is_err());
    assert!(SheetOptions::default().validate().is_ok());
    assert_eq!(
        serde_json::to_string(&SheetOptions::default()).unwrap(),
        "{}"
    );
}
