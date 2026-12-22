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
    fn lookup_ignores_leading_dot_slash() {
        let files = vec![("a.bin".to_owned(), vec![1u8])];
        assert!(lookup(&files, "./a.bin").is_some());
        assert!(lookup(&files, "a.bin").is_some());
        assert!(lookup(&files, "b.bin").is_none());
    }
}
