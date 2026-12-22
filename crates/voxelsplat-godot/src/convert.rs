//! Conversions between the renderer's data and plain structures the engine layer copies.

use serde_json::Value;
use voxelsplat_model::Rgba;

/// A tree of JSON-like values the engine layer turns into variants.
pub use serde_json::Value as Json;

/// Checks that an image's buffer is `width * height * 4` bytes, as `Image::create_from_data`
/// for RGBA8 requires.
pub fn image_dims(image: &Rgba) -> Result<(i32, i32), String> {
    let (w, h) = (image.width as usize, image.height as usize);
    if w == 0 || h == 0 || image.rgba.len() != w * h * 4 {
        return Err(format!("sheet is {w}x{h} with {} bytes", image.rgba.len()));
    }
    Ok((w as i32, h as i32))
}

/// Parses the relight setup JSON and lights the colour sheet from its normal and specular
/// passes.
pub fn relight_sheets(
    color: &Rgba,
    normal: &Rgba,
    specular: &Rgba,
    setup_json: &str,
) -> Result<Rgba, String> {
    let setup: voxelsplat_core::relight::RelightSetup =
        serde_json::from_str(setup_json).map_err(|e| format!("invalid relight setup: {e}"))?;
    voxelsplat_core::relight::relight(color, normal, specular, &setup)
}

/// Serialises something to a JSON value (used for the model description).
pub fn to_json<T: serde::Serialize>(value: &T) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Null)
}

/// Splits a model file name's glTF JSON `files` map into owned byte vectors; used by
/// `load_gltf`.
pub fn lookup<'a>(files: &'a [(String, Vec<u8>)], uri: &str) -> Option<&'a Vec<u8>> {
    let plain = uri.strip_prefix("./").unwrap_or(uri);
    files
        .iter()
        .find(|(k, _)| k == uri || k == plain)
        .map(|(_, v)| v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_dims_checks_buffer_length() {
        let mut image = Rgba::new(3, 2);
        assert_eq!(image_dims(&image).unwrap(), (3, 2));
        image.rgba.pop();
        assert!(image_dims(&image).is_err());
        assert!(image_dims(&Rgba::new(0, 0)).is_err());
    }

    #[test]
    fn relight_sheets_parses_the_setup_and_lights_the_sheet() {
        let mut color = Rgba::new(2, 2);
        let mut normal = Rgba::new(2, 2);
        for (c, n) in color.rgba.chunks_mut(4).zip(normal.rgba.chunks_mut(4)) {
            c.copy_from_slice(&[60, 60, 60, 255]);
            n.copy_from_slice(&[128, 128, 255, 255]);
        }
        let specular = Rgba::new(2, 2);
        let setup = r#"{"frame":[2,2],"origin":[1,1],
            "lights":[{"offset":[1,1,20],"radius":100}]}"#;
        let lit = relight_sheets(&color, &normal, &specular, setup).unwrap();
        assert!(lit.rgba[0] > 60 && lit.rgba[3] == 255);
        let none = relight_sheets(
            &color,
            &normal,
            &specular,
            r#"{"frame":[2,2],"origin":[0,0]}"#,
        );
        assert_eq!(none.unwrap(), color);
        assert!(relight_sheets(&color, &normal, &specular, "{").is_err());
        let small = Rgba::new(1, 1);
        assert!(relight_sheets(&color, &small, &specular, setup).is_err());
    }

    #[test]
    fn lookup_ignores_leading_dot_slash() {
        let files = vec![("a.bin".to_owned(), vec![1u8])];
        assert!(lookup(&files, "./a.bin").is_some());
        assert!(lookup(&files, "a.bin").is_some());
        assert!(lookup(&files, "b.bin").is_none());
    }
}
