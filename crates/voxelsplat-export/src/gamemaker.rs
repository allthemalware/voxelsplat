//! GameMaker: one strip image per animation, and a list of origins and speeds.

use std::fmt::Write;

use crate::{Content, ExportError, File, ImagePlan, Placed, Sheet, animations, number_text};

/// Letters, digits and `_` as they are; anything else becomes `_`.
pub(crate) fn plain(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}

pub(crate) fn write(sheet: &Sheet) -> Result<Vec<File>, ExportError> {
    let several_clips = sheet.clips.len() > 1;
    let mut files = Vec::new();
    let mut list = String::from("Sprite, frames, origin x, y, speed in frames per second\n");
    for animation in animations(sheet) {
        let clip = &sheet.clips[animation.clip];
        // The animation's name is the clip's, then the view's if there are several views.
        let view = animation.name.get(clip.name.len() + 1..).unwrap_or("");
        let mut name = plain(&sheet.stem);
        if several_clips {
            name = format!("{name}_{}", plain(&clip.name));
        }
        if !view.is_empty() {
            name = format!("{name}_{}", plain(view));
        }
        let count = animation.frames.len();
        let cells = animation
            .frames
            .clone()
            .map(|frame| Some(Placed { frame, at: [0, 0] }))
            .collect();
        files.push(File {
            name: format!("{name}_strip{count}.png"),
            content: Content::Image(ImagePlan {
                source: "color".to_owned(),
                cell: sheet.frame_size,
                columns: u32::try_from(count)
                    .map_err(|_| ExportError::new("too many frames in one clip"))?,
                cells,
            }),
        });
        // Writing to a String does not fail.
        let _ = writeln!(
            list,
            "{name}: {count} frames, origin {}, {}, {} fps",
            number_text(sheet.origin[0]),
            number_text(sheet.origin[1]),
            number_text(animation.fps)
        );
        for (event, frame) in &animation.events {
            let _ = writeln!(list, "  {event}: image_index {frame}");
        }
    }
    files.push(File {
        name: format!("{}.gamemaker.txt", sheet.stem),
        content: Content::Text(list),
    });
    Ok(files)
}
