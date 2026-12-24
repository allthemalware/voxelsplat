//! Files for game engines, written from a sprite sheet's JSON file (`docs/export.md`).
//!
//! This crate reads no files. Text formats come back as text, image formats as an
//! `ImagePlan` that `ImagePlan::draw` turns into pixels.

mod aseprite;
mod gamemaker;
mod godot;
mod image;
mod rpgmaker;
mod sheet;
mod texturepacker;
mod tiled;

use std::{collections::BTreeMap, fmt, ops::Range};

use serde_json::Value;

pub use sheet::{Clip, Sheet, animations};

/// Why a sheet could not be read or a file not written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportError(String);

impl ExportError {
    pub(crate) fn new(message: impl Into<String>) -> ExportError {
        ExportError(message.into())
    }
}

impl fmt::Display for ExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ExportError {}

/// One view of one clip: the unit an engine plays.
#[derive(Debug, Clone, PartialEq)]
pub struct Animation {
    /// The clip's name, with the view's after it if the sheet has several views.
    pub name: String,
    /// Index into the sheet's clips.
    pub clip: usize,
    /// Index into the sheet's views.
    pub view: usize,
    /// The frames in the sheet's `frames` list.
    pub frames: Range<usize>,
    pub fps: f64,
    pub looped: bool,
    /// Event names with their frame within the animation.
    pub events: Vec<(String, usize)>,
    /// Points by name, one `[x, y, z]` for each frame of the animation.
    pub points: BTreeMap<String, Vec<[f64; 3]>>,
    /// Hit boxes by name, one `[x, y, width, height]` or `None` for each frame.
    pub boxes: BTreeMap<String, Vec<Option<[i64; 4]>>>,
}

impl Animation {
    /// How long frame `i` of the animation lasts in whole milliseconds. The lengths of all
    /// frames add up to the length of the animation, rounded.
    pub fn duration_ms(&self, i: usize) -> u64 {
        let at = |n: usize| (n as f64 * 1000.0 / self.fps + 0.5).floor();
        (at(i + 1) - at(i)) as u64
    }
}

/// A file format for an engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Aseprite,
    TexturePacker,
    Godot,
    GameMaker,
    RpgMaker,
    Tiled,
}

impl Format {
    pub const ALL: [Format; 6] = [
        Format::Aseprite,
        Format::TexturePacker,
        Format::Godot,
        Format::GameMaker,
        Format::RpgMaker,
        Format::Tiled,
    ];

    /// The name used on the command line and in profiles.
    pub fn id(self) -> &'static str {
        match self {
            Format::Aseprite => "aseprite",
            Format::TexturePacker => "texturepacker",
            Format::Godot => "godot",
            Format::GameMaker => "gamemaker",
            Format::RpgMaker => "rpgmaker",
            Format::Tiled => "tiled",
        }
    }

    /// The name for people.
    pub fn label(self) -> &'static str {
        match self {
            Format::Aseprite => "Aseprite JSON (Phaser)",
            Format::TexturePacker => "TexturePacker JSON (Phaser, PixiJS)",
            Format::Godot => "Godot 4 SpriteFrames",
            Format::GameMaker => "GameMaker strips",
            Format::RpgMaker => "RPG Maker character",
            Format::Tiled => "Tiled tileset",
        }
    }

    pub fn from_id(id: &str) -> Option<Format> {
        Format::ALL.into_iter().find(|f| f.id() == id)
    }
}

/// A file to write beside the sheet's image.
#[derive(Debug, Clone, PartialEq)]
pub struct File {
    /// The file's name, without a folder.
    pub name: String,
    pub content: Content,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Content {
    Text(String),
    Image(ImagePlan),
}

/// An image to cut from the sheet's images, for formats that want other cells than the
/// sheet has. `draw` does the cutting; the caller reads and writes the files.
#[derive(Debug, Clone, PartialEq)]
pub struct ImagePlan {
    /// The sheet image to cut from, as named in the sheet's `files`.
    pub source: String,
    /// Width and height of a cell of the new image.
    pub cell: [u32; 2],
    /// The most cells beside each other in the new image.
    pub columns: u32,
    /// The new cells, row by row. `None` leaves a cell empty.
    pub cells: Vec<Option<Placed>>,
}

/// A frame's cell drawn into a new cell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placed {
    /// Index into the sheet's `frames`.
    pub frame: usize,
    /// Where the frame's top left corner lies in the new cell. May be negative.
    pub at: [i32; 2],
}

/// Writes the files of one format for a sheet.
pub fn export(sheet: &Sheet, format: Format) -> Result<Vec<File>, ExportError> {
    let (name, text) = match format {
        Format::Aseprite => (
            format!("{}.aseprite.json", sheet.stem),
            aseprite::write(sheet)?,
        ),
        Format::TexturePacker => (
            format!("{}.atlas.json", sheet.stem),
            texturepacker::write(sheet),
        ),
        Format::Godot => (format!("{}.tres", sheet.stem), godot::write(sheet)),
        Format::GameMaker => return gamemaker::write(sheet),
        Format::RpgMaker => return rpgmaker::write(sheet),
        Format::Tiled => return tiled::write(sheet),
    };
    Ok(vec![File {
        name,
        content: Content::Text(text),
    }])
}

/// A whole number as an integer, anything else as a decimal.
pub(crate) fn json_number(v: f64) -> Value {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        Value::from(v as i64)
    } else {
        Value::from(v)
    }
}

/// A pixel position rounded to a whole number.
pub(crate) fn origin_px(v: f64) -> Result<i64, ExportError> {
    if v.is_finite() && v.abs() < 1e6 {
        Ok((v + 0.5).floor() as i64)
    } else {
        Err(ExportError::new(format!("the origin {v} is out of range")))
    }
}

pub(crate) fn number_text(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

/// JSON, indented by two spaces, with a final line break.
pub(crate) fn pretty(value: &Value) -> String {
    let mut text = serde_json::to_string_pretty(value).unwrap_or_default();
    text.push('\n');
    text
}

pub(crate) fn rect(x: u32, y: u32, w: u32, h: u32) -> Value {
    serde_json::json!({"x": x, "y": y, "w": w, "h": h})
}
