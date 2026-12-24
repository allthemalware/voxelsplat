//! RPG Maker MZ and MV: a character file of four directions and three pictures each.

use crate::{
    Clip, Content, ExportError, File, ImagePlan, Placed, Sheet, gamemaker::plain, origin_px,
};

/// The views of a character in the order of its rows, as a tilted and as a front camera
/// names them.
const TILT: [&str; 4] = ["tilt_down", "tilt_left", "tilt_right", "tilt_up"];
const FRONT: [&str; 4] = ["front", "left", "right", "back"];

pub(crate) fn write(sheet: &Sheet) -> Result<Vec<File>, ExportError> {
    let has = |name: &str| sheet.views.iter().any(|v| v == name);
    let front = !TILT.iter().all(|v| has(v)) && FRONT.iter().any(|v| has(v));
    let names = if front { FRONT } else { TILT };
    let found: Vec<Option<usize>> = names
        .iter()
        .map(|name| sheet.views.iter().position(|v| v == name))
        .collect();
    let missing: Vec<&str> = names
        .iter()
        .zip(&found)
        .filter(|(_, view)| view.is_none())
        .map(|(name, _)| *name)
        .collect();
    if !missing.is_empty() {
        return Err(ExportError::new(format!(
            "RPG Maker needs the views {}; the sheet lacks {}",
            names.join(", "),
            missing.join(", ")
        )));
    }
    let views: Vec<usize> = found.into_iter().flatten().collect();

    let [w, h] = sheet.frame_size;
    let ox = origin_px(sheet.origin[0])?;
    let half = ox.max(i64::from(w) - ox);
    let width = u32::try_from(half * 2)
        .map_err(|_| ExportError::new("the origin lies too far outside the cell"))?;
    let at = [
        i32::try_from(half - ox)
            .map_err(|_| ExportError::new("the origin lies too far outside the cell"))?,
        0,
    ];

    let idle = sheet
        .clips
        .iter()
        .position(|c| c.name.to_lowercase().contains("idle"));
    let mut files = Vec::new();
    for (index, clip) in sheet.clips.iter().enumerate() {
        let n = clip.frame_count;
        let mut cells = Vec::new();
        for &view in &views {
            let start = |c: &Clip| c.first + view * c.frame_count;
            let own = start(clip);
            let standing = match idle {
                Some(i) if i != index => start(&sheet.clips[i]),
                _ => own + n / 4,
            };
            for frame in [own, standing, own + n / 2] {
                cells.push(Some(Placed { frame, at }));
            }
        }
        let name = if sheet.clips.len() > 1 {
            format!("${}_{}.png", sheet.stem, plain(&clip.name))
        } else {
            format!("${}.png", sheet.stem)
        };
        files.push(File {
            name,
            content: Content::Image(ImagePlan {
                source: "color".to_owned(),
                cell: [width, h],
                columns: 3,
                cells,
            }),
        });
    }
    Ok(files)
}
