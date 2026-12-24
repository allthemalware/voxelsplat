// CONTRACT
//! Palette files, recognised by their content.

use voxelsplat_core::{png_io, render::Image};
use voxelsplat_model::parse_palette;

const THREE: [[u8; 3]; 3] = [[26, 28, 44], [93, 39, 93], [255, 205, 117]];

#[test]
fn hex_lists_read_with_or_without_hashes() {
    for text in [
        "1a1c2c\n5d275d\nffcd75\n",
        "1a1c2c\r\n5d275d\r\nffcd75",
        "; sweetie\n\n#1A1C2C\n  #5D275D  \n#ffcd75\n#1a1c2c\n",
        "\u{feff}1a1c2c\n5d275d\nffcd75",
    ] {
        assert_eq!(parse_palette(text.as_bytes()).unwrap(), THREE, "{text:?}");
    }
}

#[test]
fn gimp_palettes_read_past_their_header_names_and_comments() {
    let text = "GIMP Palette\nName: Sweetie\nColumns: 4\n# a comment\n 26  28  44\tNight\n93 39 93\n255\t205\t117 Untitled 3\n";
    assert_eq!(parse_palette(text.as_bytes()).unwrap(), THREE);
}

#[test]
fn jasc_palettes_read_with_an_optional_alpha() {
    let text = "JASC-PAL\r\n0100\r\n3\r\n26 28 44\r\n93 39 93 255\r\n255 205 117\r\n";
    assert_eq!(parse_palette(text.as_bytes()).unwrap(), THREE);
}

#[test]
fn images_give_their_opaque_colours_in_reading_order() {
    let mut image = Image::new(8, 2);
    image.fill_rect(1, 0, 2, 1, THREE[0]);
    image.fill_rect(3, 0, 2, 1, THREE[1]);
    image.fill_rect(0, 1, 1, 1, THREE[0]);
    image.fill_rect(1, 1, 7, 1, THREE[2]);
    assert_eq!(
        parse_palette(&png_io::encode(&image).unwrap()).unwrap(),
        THREE
    );
}

#[test]
fn bad_files_say_what_is_wrong() {
    let mut busy = Image::new(300, 1);
    for x in 0..300u32 {
        busy.fill_rect(i64::from(x), 0, 1, 1, [(x % 256) as u8, (x / 256) as u8, 7]);
    }
    let busy = png_io::encode(&busy).unwrap();
    let many: String = (0..257).map(|i| format!("{i:06x}\n")).collect();
    let cases: [(&str, &[u8], &str); 7] = [
        ("empty", b"", "no colours"),
        ("only comments", b"; nothing\n\n", "no colours"),
        ("a bad line", b"1a1c2c\nnot a colour\n", "line 2"),
        ("a short GIMP line", b"GIMP Palette\n1 2\n", "line 2"),
        ("out of range", b"JASC-PAL\n0100\n1\n1 2 300\n", "line 4"),
        ("too many lines", many.as_bytes(), "256"),
        ("too many colours", &busy, "256"),
    ];
    for (label, bytes, says) in cases {
        let error = parse_palette(bytes).unwrap_err().to_string();
        assert!(error.contains(says), "{label}: {error}");
    }
    assert!(parse_palette(&[0xff, 0xfe, 0x00, 0x80, 0x81]).is_err());
}
