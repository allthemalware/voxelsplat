//! Reads the JSON and binary parts of a glTF 2.0 file: buffers, accessors and images.

use serde::Deserialize;
use serde_json::Value;

use crate::error::{ModelError, format_err};

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct Root {
    pub scene: Option<usize>,
    pub scenes: Vec<SceneDef>,
    pub nodes: Vec<NodeDef>,
    pub meshes: Vec<MeshDef>,
    pub materials: Vec<MaterialDef>,
    pub textures: Vec<TextureDef>,
    pub images: Vec<ImageDef>,
    pub samplers: Vec<SamplerDef>,
    pub accessors: Vec<AccessorDef>,
    pub buffer_views: Vec<BufferViewDef>,
    pub buffers: Vec<BufferDef>,
    pub skins: Vec<SkinDef>,
    pub animations: Vec<AnimationDef>,
    pub extensions_required: Vec<String>,
    pub extensions_used: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct SceneDef {
    pub nodes: Vec<usize>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct NodeDef {
    pub name: Option<String>,
    pub children: Vec<usize>,
    pub mesh: Option<usize>,
    pub skin: Option<usize>,
    pub matrix: Option<Vec<f64>>,
    pub translation: Option<[f64; 3]>,
    pub rotation: Option<[f64; 4]>,
    pub scale: Option<[f64; 3]>,
    pub weights: Option<Vec<f64>>,
    pub extras: Option<Value>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct MeshDef {
    pub name: Option<String>,
    pub primitives: Vec<PrimitiveDef>,
    pub weights: Option<Vec<f64>>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct PrimitiveDef {
    pub attributes: std::collections::BTreeMap<String, usize>,
    pub indices: Option<usize>,
    pub material: Option<usize>,
    pub mode: Option<u32>,
    pub targets: Vec<std::collections::BTreeMap<String, usize>>,
    pub extensions: Option<Value>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct MaterialDef {
    pub name: Option<String>,
    pub pbr_metallic_roughness: Option<PbrDef>,
}

#[derive(Debug, Default, Clone, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct PbrDef {
    pub base_color_factor: Option<[f64; 4]>,
    pub base_color_texture: Option<TextureRef>,
}

#[derive(Debug, Default, Clone, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct TextureRef {
    pub index: usize,
    pub tex_coord: usize,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct TextureDef {
    pub source: Option<usize>,
    pub sampler: Option<usize>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct SamplerDef {
    pub wrap_s: Option<u32>,
    pub wrap_t: Option<u32>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct ImageDef {
    pub uri: Option<String>,
    pub mime_type: Option<String>,
    pub buffer_view: Option<usize>,
    pub name: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct AccessorDef {
    pub buffer_view: Option<usize>,
    pub byte_offset: usize,
    pub component_type: u32,
    pub normalized: bool,
    pub count: usize,
    #[serde(rename = "type")]
    pub kind: String,
    pub sparse: Option<SparseDef>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct SparseDef {
    pub count: usize,
    pub indices: SparseIndices,
    pub values: SparseValues,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct SparseIndices {
    pub buffer_view: usize,
    pub byte_offset: usize,
    pub component_type: u32,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct SparseValues {
    pub buffer_view: usize,
    pub byte_offset: usize,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct BufferViewDef {
    pub buffer: usize,
    pub byte_offset: usize,
    pub byte_length: usize,
    pub byte_stride: Option<usize>,
    pub extensions: Option<Value>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct BufferDef {
    pub uri: Option<String>,
    pub byte_length: usize,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct SkinDef {
    pub inverse_bind_matrices: Option<usize>,
    pub joints: Vec<usize>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct AnimationDef {
    pub name: Option<String>,
    pub extras: Option<Value>,
    pub channels: Vec<ChannelDef>,
    pub samplers: Vec<AnimSamplerDef>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct ChannelDef {
    pub sampler: usize,
    pub target: TargetDef,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct TargetDef {
    pub node: Option<usize>,
    pub path: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct AnimSamplerDef {
    pub input: usize,
    pub output: usize,
    pub interpolation: Option<String>,
}

/// A parsed glTF file with its buffers loaded.
pub(crate) struct Document {
    pub root: Root,
    pub buffers: Vec<Vec<u8>>,
}

/// Decoded accessor values, widened to f64 (normalized integers mapped to 0..1 or -1..1).
pub(crate) struct Accessor {
    pub data: Vec<f64>,
    pub components: usize,
    pub count: usize,
}

const GLB_MAGIC: u32 = 0x4654_6C67;
const CHUNK_JSON: u32 = 0x4E4F_534A;
const CHUNK_BIN: u32 = 0x004E_4942;

const COMPRESSION: [(&str, &str); 2] = [
    ("KHR_draco_mesh_compression", "Draco"),
    ("EXT_meshopt_compression", "meshopt"),
];

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    bytes
        .get(at..at + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// Splits a GLB container into its JSON text and optional binary chunk.
pub(crate) fn split_glb(bytes: &[u8]) -> Result<(&[u8], Option<&[u8]>), ModelError> {
    if u32_at(bytes, 0) != Some(GLB_MAGIC) {
        return Err(format_err("not a GLB file (missing the glTF header)"));
    }
    if u32_at(bytes, 4) != Some(2) {
        return Err(format_err("only glTF version 2 is supported"));
    }
    let total = (u32_at(bytes, 8).ok_or_else(|| format_err("truncated GLB header"))? as usize)
        .min(bytes.len());
    let mut json = None;
    let mut bin = None;
    let mut at = 12;
    while at + 8 <= total {
        let length = u32_at(bytes, at).unwrap() as usize;
        let kind = u32_at(bytes, at + 4).unwrap();
        let body = bytes
            .get(at + 8..at + 8 + length)
            .ok_or_else(|| format_err("a GLB chunk runs past the end of the file"))?;
        match kind {
            CHUNK_JSON if json.is_none() => json = Some(body),
            CHUNK_BIN if bin.is_none() => bin = Some(body),
            _ => {}
        }
        at += 8 + length.div_ceil(4) * 4;
    }
    Ok((
        json.ok_or_else(|| format_err("the GLB has no JSON chunk"))?,
        bin,
    ))
}

pub(crate) fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = |c: u8| (c as char).to_digit(16);
            if let (Some(h), Some(l)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Decodes standard base64, skipping whitespace and padding.
pub(crate) fn base64_decode(text: &str) -> Result<Vec<u8>, ModelError> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut bits, mut have) = (0u32, 0u32);
    for c in text.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b' ' | b'\n' | b'\r' | b'\t' => continue,
            _ => return Err(format_err("bad character in a base64 data URI")),
        };
        bits = (bits << 6) | u32::from(v);
        have += 6;
        if have >= 8 {
            have -= 8;
            out.push((bits >> have) as u8);
            bits &= (1 << have) - 1;
        }
    }
    Ok(out)
}

/// The bytes of a `data:` URI, or `None` when `uri` is not one.
pub(crate) fn data_uri(uri: &str) -> Option<Result<Vec<u8>, ModelError>> {
    let rest = uri.strip_prefix("data:")?;
    let (head, body) = rest.split_once(',')?;
    Some(if head.ends_with(";base64") {
        base64_decode(body)
    } else {
        Ok(percent_decode(body).into_bytes())
    })
}

/// Bytes of an external resource: a data URI, or whatever `resolve` returns for it.
pub(crate) fn fetch(
    uri: &str,
    resolve: &dyn Fn(&str) -> Option<Vec<u8>>,
) -> Result<Vec<u8>, ModelError> {
    if let Some(bytes) = data_uri(uri) {
        return bytes;
    }
    resolve(uri)
        .or_else(|| {
            let decoded = percent_decode(uri);
            (decoded != uri).then(|| resolve(&decoded)).flatten()
        })
        .ok_or_else(|| ModelError::Missing(format!("{uri:?} was not found next to the model")))
}

impl Document {
    pub fn parse(
        json: &[u8],
        glb_bin: Option<&[u8]>,
        resolve: &dyn Fn(&str) -> Option<Vec<u8>>,
    ) -> Result<Document, ModelError> {
        let raw: Value = serde_json::from_slice(json).map_err(|e| format_err(e.to_string()))?;
        check_compression(&raw)?;
        let root: Root = serde_json::from_value(raw).map_err(|e| format_err(e.to_string()))?;
        let mut buffers = Vec::with_capacity(root.buffers.len());
        for (i, def) in root.buffers.iter().enumerate() {
            let bytes = match &def.uri {
                Some(uri) => fetch(uri, resolve)?,
                None if i == 0 => glb_bin
                    .ok_or_else(|| {
                        format_err("buffer 0 has no uri and the file has no binary chunk")
                    })?
                    .to_vec(),
                None => return Err(format_err(format!("buffer {i} has no data"))),
            };
            if bytes.len() < def.byte_length {
                return Err(format_err(format!(
                    "buffer {i} holds {} bytes but declares {}",
                    bytes.len(),
                    def.byte_length
                )));
            }
            buffers.push(bytes);
        }
        Ok(Document { root, buffers })
    }

    fn view(&self, index: usize) -> Result<(&[u8], &BufferViewDef), ModelError> {
        let view = self
            .root
            .buffer_views
            .get(index)
            .ok_or_else(|| format_err(format!("bufferView {index} does not exist")))?;
        let buffer = self
            .buffers
            .get(view.buffer)
            .ok_or_else(|| format_err(format!("buffer {} does not exist", view.buffer)))?;
        let end = view.byte_offset + view.byte_length;
        let bytes = buffer
            .get(view.byte_offset..end)
            .ok_or_else(|| format_err(format!("bufferView {index} runs past its buffer")))?;
        Ok((bytes, view))
    }

    /// The bytes of a buffer view (for embedded images).
    pub fn view_bytes(&self, index: usize) -> Result<&[u8], ModelError> {
        self.view(index).map(|(bytes, _)| bytes)
    }

    pub fn accessor(&self, index: usize) -> Result<Accessor, ModelError> {
        let def = self
            .root
            .accessors
            .get(index)
            .ok_or_else(|| format_err(format!("accessor {index} does not exist")))?;
        let components = components_of(&def.kind)?;
        let size = component_size(def.component_type)?;
        let mut data = vec![0.0; def.count * components];
        if let Some(view_index) = def.buffer_view {
            let (bytes, view) = self.view(view_index)?;
            let stride = view
                .byte_stride
                .filter(|&s| s > 0)
                .unwrap_or(components * size);
            for i in 0..def.count {
                let at = def.byte_offset + i * stride;
                for k in 0..components {
                    data[i * components + k] =
                        read_component(bytes, at + k * size, def.component_type, def.normalized)
                            .ok_or_else(|| {
                                format_err(format!("accessor {index} runs past its buffer view"))
                            })?;
                }
            }
        }
        if let Some(sparse) = &def.sparse {
            let (index_bytes, _) = self.view(sparse.indices.buffer_view)?;
            let (value_bytes, _) = self.view(sparse.values.buffer_view)?;
            let index_size = component_size(sparse.indices.component_type)?;
            for n in 0..sparse.count {
                let at = sparse.indices.byte_offset + n * index_size;
                let target = read_component(index_bytes, at, sparse.indices.component_type, false)
                    .ok_or_else(|| {
                    format_err("sparse indices run past their buffer view")
                })? as usize;
                if target >= def.count {
                    return Err(format_err("a sparse index is out of range"));
                }
                for k in 0..components {
                    let at = sparse.values.byte_offset + (n * components + k) * size;
                    data[target * components + k] =
                        read_component(value_bytes, at, def.component_type, def.normalized)
                            .ok_or_else(|| {
                                format_err("sparse values run past their buffer view")
                            })?;
                }
            }
        }
        Ok(Accessor {
            data,
            components,
            count: def.count,
        })
    }
}

fn check_compression(raw: &Value) -> Result<(), ModelError> {
    let text = raw.to_string();
    for (name, label) in COMPRESSION {
        let required = raw["extensionsRequired"]
            .as_array()
            .is_some_and(|a| a.iter().any(|v| v == name));
        // A file may list the extension only as used and carry an uncompressed fallback;
        // one that actually applies it names it on a primitive or buffer view.
        let applied = text.contains(&format!("\"{name}\":{{"));
        if required || applied {
            return Err(ModelError::Unsupported(format!(
                "the model uses the {name} extension ({label} compression), which is not supported; \
                 export it without {label} compression"
            )));
        }
    }
    Ok(())
}

fn components_of(kind: &str) -> Result<usize, ModelError> {
    Ok(match kind {
        "SCALAR" => 1,
        "VEC2" => 2,
        "VEC3" => 3,
        "VEC4" | "MAT2" => 4,
        "MAT3" => 9,
        "MAT4" => 16,
        other => return Err(format_err(format!("unknown accessor type {other:?}"))),
    })
}

fn component_size(kind: u32) -> Result<usize, ModelError> {
    Ok(match kind {
        5120 | 5121 => 1,
        5122 | 5123 => 2,
        5125 | 5126 => 4,
        other => return Err(format_err(format!("unknown component type {other}"))),
    })
}

fn read_component(bytes: &[u8], at: usize, kind: u32, normalized: bool) -> Option<f64> {
    let b = |n: usize| bytes.get(at..at + n);
    Some(match kind {
        5120 => {
            let v = f64::from(b(1)?[0] as i8);
            if normalized { (v / 127.0).max(-1.0) } else { v }
        }
        5121 => {
            let v = f64::from(b(1)?[0]);
            if normalized { v / 255.0 } else { v }
        }
        5122 => {
            let s = b(2)?;
            let v = f64::from(i16::from_le_bytes([s[0], s[1]]));
            if normalized {
                (v / 32767.0).max(-1.0)
            } else {
                v
            }
        }
        5123 => {
            let s = b(2)?;
            let v = f64::from(u16::from_le_bytes([s[0], s[1]]));
            if normalized { v / 65535.0 } else { v }
        }
        5125 => {
            let s = b(4)?;
            let v = f64::from(u32::from_le_bytes([s[0], s[1], s[2], s[3]]));
            if normalized { v / 4_294_967_295.0 } else { v }
        }
        5126 => {
            let s = b(4)?;
            f64::from(f32::from_le_bytes([s[0], s[1], s[2], s[3]]))
        }
        _ => return None,
    })
}

/// An 8-bit RGBA image.
#[derive(Debug, Clone)]
pub(crate) struct Texels {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

/// Decodes a PNG or JPEG into RGBA.
pub(crate) fn decode_image(bytes: &[u8]) -> Result<Texels, String> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        let mut decoder = png::Decoder::new(bytes);
        decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
        let mut buffer = vec![0; reader.output_buffer_size()];
        let info = reader.next_frame(&mut buffer).map_err(|e| e.to_string())?;
        let data = &buffer[..info.buffer_size()];
        let rgba: Vec<u8> = match info.color_type {
            png::ColorType::Rgba => data.to_vec(),
            png::ColorType::Rgb => data
                .chunks_exact(3)
                .flat_map(|p| [p[0], p[1], p[2], 255])
                .collect(),
            png::ColorType::Grayscale => data.iter().flat_map(|&g| [g, g, g, 255]).collect(),
            png::ColorType::GrayscaleAlpha => data
                .chunks_exact(2)
                .flat_map(|p| [p[0], p[0], p[0], p[1]])
                .collect(),
            png::ColorType::Indexed => return Err("indexed PNG was not expanded".into()),
        };
        return Ok(Texels {
            width: info.width as usize,
            height: info.height as usize,
            rgba,
        });
    }
    if bytes.starts_with(&[0xFF, 0xD8]) {
        use zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions};
        let options = DecoderOptions::new_safe().jpeg_set_out_colorspace(ColorSpace::RGB);
        let mut decoder = zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(bytes), options);
        let rgb = decoder.decode().map_err(|e| format!("{e:?}"))?;
        let info = decoder.info().ok_or("the JPEG has no header")?;
        let (width, height) = (usize::from(info.width), usize::from(info.height));
        if rgb.len() != width * height * 3 {
            return Err("the JPEG did not decode to RGB".into());
        }
        let rgba = rgb
            .chunks_exact(3)
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect();
        return Ok(Texels {
            width,
            height,
            rgba,
        });
    }
    Err("only PNG and JPEG textures are supported".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_and_percent() {
        assert_eq!(base64_decode("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(base64_decode("aGVsbG8").unwrap(), b"hello");
        assert_eq!(percent_decode("a%20b%2"), "a b%2");
    }
}
