//! A Godot 4 `SpriteFrames` resource for an `AnimatedSprite2D`.

use std::fmt::Write;

use crate::{Animation, Sheet, animations, number_text};

/// A string as Godot reads it.
fn quote(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub(crate) fn write(sheet: &Sheet) -> String {
    let [w, h] = sheet.frame_size;
    let list = animations(sheet);
    let lit = sheet.lit_normal();
    // Writing to a String does not fail.
    let mut out = String::from("[gd_resource type=\"SpriteFrames\" format=3]\n\n");
    let _ = writeln!(
        out,
        "[ext_resource type=\"Texture2D\" path={} id=\"1\"]",
        quote(&sheet.image)
    );
    if let Some(normal) = lit {
        let _ = writeln!(
            out,
            "[ext_resource type=\"Texture2D\" path={} id=\"2\"]",
            quote(normal)
        );
    }
    out.push('\n');
    let atlas = if lit.is_some() {
        out.push_str(
            "[sub_resource type=\"CanvasTexture\" id=\"lit\"]\ndiffuse_texture = ExtResource(\"1\")\nnormal_texture = ExtResource(\"2\")\n\n",
        );
        "SubResource(\"lit\")"
    } else {
        "ExtResource(\"1\")"
    };
    for animation in &list {
        for frame in animation.frames.clone() {
            let at = sheet.frames[frame];
            let _ = write!(
                out,
                "[sub_resource type=\"AtlasTexture\" id=\"frame_{frame}\"]\natlas = {atlas}\nregion = Rect2({}, {}, {w}, {h})\n\n",
                at[0], at[1]
            );
        }
    }
    out.push_str("[resource]\nanimations = [");
    for (n, animation) in list.iter().enumerate() {
        out.push_str(if n == 0 { "{\n" } else { ", {\n" });
        out.push_str("\"frames\": [");
        for (i, frame) in animation.frames.clone().enumerate() {
            out.push_str(if i == 0 { "{\n" } else { ", {\n" });
            let _ = write!(
                out,
                "\"duration\": 1.0,\n\"texture\": SubResource(\"frame_{frame}\")\n}}"
            );
        }
        let _ = write!(
            out,
            "],\n\"loop\": {},\n\"name\": &{},\n\"speed\": {:?}\n}}",
            animation.looped,
            quote(&animation.name),
            animation.fps
        );
    }
    let _ = write!(
        out,
        "]\nmetadata/origin = Vector2({}, {})\n",
        number_text(sheet.origin[0]),
        number_text(sheet.origin[1])
    );
    if !sheet.points.is_empty() {
        let text = by_animation(&list, |a| {
            a.points
                .iter()
                .map(|(name, list)| {
                    let numbers: Vec<String> = list
                        .iter()
                        .flat_map(|p| p.iter().map(|v| number_text(*v)))
                        .collect();
                    format!(
                        "{}: PackedVector3Array({})",
                        quote(name),
                        numbers.join(", ")
                    )
                })
                .collect()
        });
        let _ = writeln!(out, "metadata/points = {text}");
    }
    if list.iter().any(|a| !a.events.is_empty()) {
        let text = by_animation(&list, |a| {
            a.events
                .iter()
                .map(|(name, frame)| format!("{}: {frame}", quote(name)))
                .collect()
        });
        let _ = writeln!(out, "metadata/events = {text}");
    }
    if !sheet.boxes.is_empty() {
        let text = by_animation(&list, |a| {
            a.boxes
                .iter()
                .map(|(name, list)| {
                    let rects: Vec<String> = list
                        .iter()
                        .map(|b| {
                            let [x, y, w, h] = b.unwrap_or([0, 0, 0, 0]);
                            format!("Rect2({x}, {y}, {w}, {h})")
                        })
                        .collect();
                    format!("{}: [{}]", quote(name), rects.join(", "))
                })
                .collect()
        });
        let _ = writeln!(out, "metadata/boxes = {text}");
    }
    out
}

/// A dictionary with an entry for every animation, each holding the given `"name": value` parts.
fn by_animation(list: &[Animation], parts: impl Fn(&Animation) -> Vec<String>) -> String {
    let entries: Vec<String> = list
        .iter()
        .map(|a| format!("{}: {{{}}}", quote(&a.name), parts(a).join(", ")))
        .collect();
    format!("{{{}}}", entries.join(", "))
}
