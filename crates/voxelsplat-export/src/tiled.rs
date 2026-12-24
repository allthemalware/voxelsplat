//! Tiled: a tileset that names the sheet's image and plays each animation.

use std::fmt::Write;

use crate::{Content, ExportError, File, Sheet, animations, number_text, origin_px};

/// Text as an XML attribute value.
fn escape(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
    out
}

/// How many cells of `cell` pixels with `spacing` between fit in `image`, after `margin`.
fn count(image: u32, margin: u32, spacing: u32, cell: u32) -> u64 {
    let room = (u64::from(image) + u64::from(spacing)).saturating_sub(u64::from(margin));
    room / (u64::from(cell) + u64::from(spacing))
}

pub(crate) fn write(sheet: &Sheet) -> Result<Vec<File>, ExportError> {
    let [w, h] = sheet.frame_size;
    let (margin, spacing) = (sheet.margin, sheet.spacing);
    let columns = count(sheet.image_size[0], margin, spacing, w);
    let rows = count(sheet.image_size[1], margin, spacing, h);
    let id = |index: usize| -> Result<u64, ExportError> {
        let at = sheet.frames[index];
        let place = |axis: usize, cell: u32| {
            let from = u64::from(at[axis]).checked_sub(u64::from(margin))?;
            let step = u64::from(cell) + u64::from(spacing);
            (from % step == 0).then_some(from / step)
        };
        match (place(0, w), place(1, h)) {
            (Some(x), Some(y)) if x < columns && y < rows => Ok(y * columns + x),
            _ => Err(ExportError::new(format!(
                "frame {index} at ({}, {}) is not on the grid of {w} x {h} tiles that Tiled cuts",
                at[0], at[1]
            ))),
        }
    };
    let offset_x = i64::from(w / 2) - origin_px(sheet.origin[0])?;
    let offset_y = i64::from(h) - origin_px(sheet.origin[1])?;

    // Writing to a String does not fail.
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    let _ = writeln!(
        out,
        "<tileset version=\"1.10\" name=\"{}\" tilewidth=\"{w}\" tileheight=\"{h}\" spacing=\"{spacing}\" margin=\"{margin}\" tilecount=\"{}\" columns=\"{columns}\" objectalignment=\"bottom\">",
        escape(&sheet.stem),
        columns * rows
    );
    let _ = writeln!(out, " <tileoffset x=\"{offset_x}\" y=\"{offset_y}\"/>");
    let _ = writeln!(
        out,
        " <image source=\"{}\" width=\"{}\" height=\"{}\"/>",
        escape(&sheet.image),
        sheet.image_size[0],
        sheet.image_size[1]
    );
    for animation in animations(sheet) {
        let first = id(animation.frames.start)?;
        // The animation's first tile, then the others that have data.
        for (i, frame) in animation.frames.clone().enumerate() {
            let events: Vec<&str> = animation
                .events
                .iter()
                .filter(|(_, f)| *f == i)
                .map(|(n, _)| n.as_str())
                .collect();
            let mut objects = Vec::new();
            for (name, list) in &animation.boxes {
                if let Some([x, y, w, h]) = list[i] {
                    objects.push(format!(
                        "name=\"{}\" x=\"{x}\" y=\"{y}\" width=\"{w}\" height=\"{h}\"/>",
                        escape(name)
                    ));
                }
            }
            for (name, list) in &animation.points {
                let [x, y, _] = list[i];
                objects.push(format!(
                    "name=\"{}\" x=\"{}\" y=\"{}\">\n    <point/>\n   </object>",
                    escape(name),
                    number_text(x),
                    number_text(y)
                ));
            }
            if i > 0 && events.is_empty() && objects.is_empty() {
                continue;
            }
            let tile = if i == 0 { first } else { id(frame)? };
            let _ = writeln!(out, " <tile id=\"{tile}\">");
            if i == 0 || !events.is_empty() {
                out.push_str("  <properties>\n");
                if i == 0 {
                    let _ = writeln!(
                        out,
                        "   <property name=\"animation\" value=\"{}\"/>",
                        escape(&animation.name)
                    );
                }
                if !events.is_empty() {
                    let _ = writeln!(
                        out,
                        "   <property name=\"events\" value=\"{}\"/>",
                        escape(&events.join(","))
                    );
                }
                out.push_str("  </properties>\n");
            }
            if !objects.is_empty() {
                out.push_str("  <objectgroup draworder=\"index\">\n");
                for (n, object) in objects.iter().enumerate() {
                    let _ = writeln!(out, "   <object id=\"{}\" {object}", n + 1);
                }
                out.push_str("  </objectgroup>\n");
            }
            if i == 0 {
                animation_element(&mut out, &animation, &id)?;
            }
            out.push_str(" </tile>\n");
        }
    }
    out.push_str("</tileset>\n");
    Ok(vec![File {
        name: format!("{}.tsx", sheet.stem),
        content: Content::Text(out),
    }])
}

fn animation_element(
    out: &mut String,
    animation: &crate::Animation,
    id: &dyn Fn(usize) -> Result<u64, ExportError>,
) -> Result<(), ExportError> {
    if animation.frames.len() > 1 {
        out.push_str("  <animation>\n");
        for (i, frame) in animation.frames.clone().enumerate() {
            let _ = writeln!(
                out,
                "   <frame tileid=\"{}\" duration=\"{}\"/>",
                id(frame)?,
                animation.duration_ms(i)
            );
        }
        out.push_str("  </animation>\n");
    }
    Ok(())
}
