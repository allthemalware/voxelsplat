//! Palette files: `.hex`, GIMP, JASC and PNG, told apart by their content.

use std::collections::HashSet;

use crate::{document::decode_image, error::ModelError};

/// Most colours a palette may hold.
const MAX_COLOURS: usize = 256;

type Colour = [u8; 3];

/// Reads a palette file's colours in file order, each colour once.
pub fn parse_palette(bytes: &[u8]) -> Result<Vec<Colour>, ModelError> {
    parse(bytes).map_err(ModelError::Settings)
}

/// The same as [`parse_palette`], with the error as plain text.
pub(crate) fn parse(bytes: &[u8]) -> Result<Vec<Colour>, String> {
    let mut colours = Colours::default();
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        read_image(bytes, &mut colours)?;
    } else {
        let text = std::str::from_utf8(bytes)
            .map_err(|_| "the file is neither a PNG nor a text palette".to_owned())?;
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let first = text.lines().map(str::trim).find(|l| !l.is_empty());
        match first {
            Some(l) if l.eq_ignore_ascii_case("GIMP Palette") => read_gimp(text, &mut colours)?,
            Some(l) if l.eq_ignore_ascii_case("JASC-PAL") => read_jasc(text, &mut colours)?,
            _ => read_hex(text, &mut colours)?,
        }
    }
    if colours.list.is_empty() {
        return Err("the palette has no colours".to_owned());
    }
    Ok(colours.list)
}

/// Colours in order of first appearance.
#[derive(Default)]
struct Colours {
    list: Vec<Colour>,
    seen: HashSet<Colour>,
}

impl Colours {
    fn add(&mut self, colour: Colour) -> Result<(), String> {
        if self.seen.insert(colour) {
            if self.list.len() == MAX_COLOURS {
                return Err(format!(
                    "a palette holds 1 to {MAX_COLOURS} colours, this has more"
                ));
            }
            self.list.push(colour);
        }
        Ok(())
    }
}

fn read_image(bytes: &[u8], colours: &mut Colours) -> Result<(), String> {
    let image = decode_image(bytes).map_err(|e| format!("could not read the PNG: {e}"))?;
    for pixel in image.rgba.chunks_exact(4) {
        if pixel[3] == 255 {
            colours.add([pixel[0], pixel[1], pixel[2]])?;
        }
    }
    Ok(())
}

fn read_hex(text: &str, colours: &mut Colours) -> Result<(), String> {
    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with(';') {
            continue;
        }
        let digits = line.strip_prefix('#').unwrap_or(line);
        let colour = hex_colour(digits)
            .ok_or_else(|| format!("line {}: {line:?} is not a colour (rrggbb)", index + 1))?;
        colours.add(colour)?;
    }
    Ok(())
}

/// Six hexadecimal digits as a colour.
pub(crate) fn hex_colour(digits: &str) -> Option<Colour> {
    if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let part = |at: usize| u8::from_str_radix(&digits[at..at + 2], 16).ok();
    Some([part(0)?, part(2)?, part(4)?])
}

/// `r g b` from the start of a line's words; each is 0 to 255.
fn numbers(words: &[&str]) -> Option<Colour> {
    let mut out = [0u8; 3];
    for (slot, word) in out.iter_mut().zip(words) {
        *slot = word.parse().ok()?;
    }
    (words.len() >= 3).then_some(out)
}

fn read_gimp(text: &str, colours: &mut Colours) -> Result<(), String> {
    let mut header = true;
    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if header {
            header = false;
            continue;
        }
        let lower = line.to_ascii_lowercase();
        if lower.starts_with("name:") || lower.starts_with("columns:") {
            continue;
        }
        let words: Vec<&str> = line.split_whitespace().collect();
        let colour = numbers(&words).ok_or_else(|| {
            format!(
                "line {}: {line:?} does not start with three numbers from 0 to 255",
                index + 1
            )
        })?;
        colours.add(colour)?;
    }
    Ok(())
}

fn read_jasc(text: &str, colours: &mut Colours) -> Result<(), String> {
    // Three header lines: the signature, the version and the colour count.
    let mut header = 3;
    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if header > 0 {
            header -= 1;
            if header == 0 && line.parse::<usize>().is_err() {
                return Err(format!(
                    "line {}: {line:?} is not a colour count",
                    index + 1
                ));
            }
            continue;
        }
        let words: Vec<&str> = line.split_whitespace().collect();
        let alpha_ok = words.get(3).is_none_or(|a| a.parse::<u8>().is_ok());
        let colour = numbers(&words)
            .filter(|_| words.len() <= 4 && alpha_ok)
            .ok_or_else(|| {
                format!(
                    "line {}: {line:?} is not three numbers from 0 to 255 (and an optional alpha)",
                    index + 1
                )
            })?;
        colours.add(colour)?;
    }
    Ok(())
}
