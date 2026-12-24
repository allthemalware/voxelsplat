//! Frame-level parallelism and sprite-sheet packing.
//!
//! Frames are independent, so workers claim indices from an atomic counter and
//! write into per-index slots. Output order and bytes never depend on the thread count.

use std::sync::{
    Mutex,
    atomic::{AtomicUsize, Ordering},
};

use voxelsplat_contract::{RenderSettings, SheetOptions};

use crate::{
    render::{
        DepthRange, Frame, Image, Passes, RenderError, check_size, depth_range, render_frame,
        render_passes_with_depth,
    },
    scene::VoxelScene,
};

/// Renders every scene with up to `threads` workers (0 = available parallelism).
///
/// On failure the error of the lowest-index failing frame is returned, whatever the
/// thread count.
pub fn render_frames(
    scenes: &[VoxelScene],
    settings: &RenderSettings,
    threads: usize,
) -> Result<Vec<Frame>, RenderError> {
    parallel_map(scenes, threads, |scene| render_frame(scene, settings))
}

/// Renders every pass of every scene. Depth is normalized over the splats of all
/// frames together, so a part keeps its depth grey while other parts move.
pub fn render_pass_frames(
    scenes: &[VoxelScene],
    settings: &RenderSettings,
    threads: usize,
) -> Result<Vec<Passes>, RenderError> {
    let ranges = parallel_map(scenes, threads, |scene| depth_range(scene, settings))?;
    let range = ranges.into_iter().flatten().reduce(DepthRange::union);
    parallel_map(scenes, threads, |scene| {
        render_passes_with_depth(scene, settings, range)
    })
}

/// Applies `f` to every item with up to `threads` workers (0 = available parallelism),
/// keeping input order. Returns the error of the lowest-index failing item.
fn parallel_map<T, F>(items: &[VoxelScene], threads: usize, f: F) -> Result<Vec<T>, RenderError>
where
    T: Send,
    F: Fn(&VoxelScene) -> Result<T, RenderError> + Sync,
{
    let workers = if threads == 0 {
        std::thread::available_parallelism().map_or(1, |n| n.get())
    } else {
        threads
    }
    .min(items.len().max(1));

    if workers <= 1 {
        return items.iter().map(f).collect();
    }

    let next = AtomicUsize::new(0);
    let slots: Vec<Mutex<Option<Result<T, RenderError>>>> =
        items.iter().map(|_| Mutex::new(None)).collect();
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(item) = items.get(i) else { break };
                    let result = f(item);
                    *slots[i].lock().unwrap() = Some(result);
                }
            });
        }
    });
    slots
        .into_iter()
        .map(|slot| slot.into_inner().unwrap().expect("every item is processed"))
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SheetFrame {
    pub index: usize,
    /// Top-left corner of the frame's image in the sheet.
    pub x: u32,
    pub y: u32,
    /// Rendered size of the frame's image.
    pub width: u32,
    pub height: u32,
}

/// A packed sheet. Every number and the image are those of the written image, so they
/// include the scale given to [`pack_lines`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpriteSheet {
    pub image: Image,
    pub cell_width: u32,
    pub cell_height: u32,
    /// The most cells beside each other.
    pub columns: u32,
    /// Position of the scene origin inside every cell, in pixel edges from the cell's
    /// top-left corner. It may lie outside the cell.
    pub origin: [i32; 2],
    pub frames: Vec<SheetFrame>,
    /// Top-left corner of each frame's cell, in the order of the frames.
    pub cells: Vec<[u32; 2]>,
    /// Pixels between the image's edge and the first cell.
    pub margin: u32,
    /// Pixels between two cells.
    pub spacing: u32,
}

/// Packs frames into a grid of equal cells, row by row.
///
/// Every frame is placed so that its scene origin lands on the same spot in its cell,
/// so parts that do not move stay still from frame to frame. Cells are just large
/// enough to hold every frame at that alignment.
pub fn pack_sheet(frames: &[Frame], columns: u32) -> Result<SpriteSheet, RenderError> {
    let columns = (columns.max(1) as usize).min(frames.len().max(1));
    let lines: Vec<usize> = (0..frames.len())
        .step_by(columns)
        .map(|start| (frames.len() - start).min(columns))
        .collect();
    pack_lines(frames, &lines, &SheetOptions::default(), 1)
}

/// Packs frames into cells of one size, enlarged by `scale`.
///
/// `lines` holds the number of frames of each line, in the order of `frames`; every line
/// starts a new line of cells, and a line wider than the size limit allows goes on in
/// the next one. Cells are placed as [`pack_sheet`] does, with the options' fixed cell
/// and anchor, spacing, extruded edges and size limits applied. A frame that does not
/// fit its cell, or a sheet over the size limit, is an error that says what is needed.
pub fn pack_lines(
    frames: &[Frame],
    lines: &[usize],
    options: &SheetOptions,
    scale: u32,
) -> Result<SpriteSheet, RenderError> {
    let scale = scale.max(1);
    let total = lines.iter().fold(0usize, |sum, &n| sum.saturating_add(n));
    if total != frames.len() {
        return Err(RenderError::Layout(format!(
            "the lines hold {total} frames but there are {}",
            frames.len()
        )));
    }

    // Extents of the frames around their origin: left/up of it, right/down of it.
    let before = |axis: usize| frames.iter().map(|f| i64::from(f.origin[axis])).max();
    let after = |axis: usize, size: fn(&Image) -> u32| {
        frames
            .iter()
            .map(|f| i64::from(size(&f.image)) - i64::from(f.origin[axis]))
            .max()
    };
    let before = [before(0).unwrap_or(0), before(1).unwrap_or(0)];
    let after = [
        after(0, |i| i.width).unwrap_or(1),
        after(1, |i| i.height).unwrap_or(1),
    ];
    let (cell, anchor) = match options.cell {
        None => ([0, 1].map(|a| (before[a] + after[a]).max(1)), before),
        Some(cell) => {
            let anchor = options.anchor_in(cell).map(i64::from);
            let cell = cell.map(i64::from);
            let fits = (0..2).all(|a| anchor[a] >= before[a] && cell[a] - anchor[a] >= after[a]);
            if !frames.is_empty() && !fits {
                return Err(RenderError::Layout(format!(
                    "a cell of {}x{} with its origin at {},{} is too small for the frames; \
                     the smallest that fits is {}x{} with its origin at {},{}",
                    cell[0],
                    cell[1],
                    anchor[0],
                    anchor[1],
                    before[0] + after[0],
                    before[1] + after[1],
                    before[0],
                    before[1],
                )));
            }
            (cell, anchor)
        }
    };

    // The layout in pixels before `scale`.
    let extrude = u64::from(options.extrude);
    let margin = extrude;
    let gap = u64::from(options.spacing) + 2 * extrude;
    let [cell_w, cell_h] = cell.map(|v| v as u64);
    let extent = |count: u64, cell: u64| {
        (2 * margin)
            .saturating_add(count.saturating_mul(cell))
            .saturating_add(count.saturating_sub(1).saturating_mul(gap))
    };
    // The side of the written image for a laid-out side.
    let written = |side: u64| {
        let side = side.saturating_mul(u64::from(scale));
        if options.power_of_two {
            side.checked_next_power_of_two().unwrap_or(u64::MAX)
        } else {
            side
        }
    };
    let longest = lines.iter().copied().max().unwrap_or(0).max(1) as u64;
    let columns = match options.max_size {
        None => longest,
        Some(max) => (1..=longest)
            .rev()
            .find(|&c| written(extent(c, cell_w)) <= u64::from(max))
            .unwrap_or(1),
    };
    let rows = lines
        .iter()
        .map(|&n| (n as u64).div_ceil(columns))
        .sum::<u64>()
        .max(1);
    let (laid_w, laid_h) = (extent(columns, cell_w), extent(rows, cell_h));
    let (sheet_w, sheet_h) = (written(laid_w), written(laid_h));
    if let Some(max) = options.max_size {
        if sheet_w > u64::from(max) || sheet_h > u64::from(max) {
            return Err(RenderError::Layout(format!(
                "the sheet would be {sheet_w}x{sheet_h} pixels, over the limit of {max}; \
                 raise sheet.max_size or shrink the cells"
            )));
        }
    }
    check_size(sheet_w, sheet_h)?;

    // Drawn at the written size when there is no scale to apply afterwards.
    let (draw_w, draw_h) = if scale == 1 {
        (sheet_w, sheet_h)
    } else {
        (laid_w, laid_h)
    };
    let mut image = Image::new(draw_w as u32, draw_h as u32);
    let mut cells = Vec::with_capacity(frames.len());
    let mut placed = Vec::with_capacity(frames.len());
    let mut first_row = 0u64;
    let mut index = 0;
    for &count in lines {
        for n in 0..count as u64 {
            let cell_x = margin + (n % columns) * (cell_w + gap);
            let cell_y = margin + (first_row + n / columns) * (cell_h + gap);
            let frame = &frames[index];
            // Non-negative: the anchor is at least every frame's origin.
            let x = cell_x + (anchor[0] - i64::from(frame.origin[0])) as u64;
            let y = cell_y + (anchor[1] - i64::from(frame.origin[1])) as u64;
            let src = &frame.image;
            let len = src.width as usize * 4;
            for row in 0..src.height as usize {
                let from = row * len;
                let to = ((y as usize + row) * image.width as usize + x as usize) * 4;
                image.rgba[to..to + len].copy_from_slice(&src.rgba[from..from + len]);
            }
            if extrude > 0 {
                extrude_cell(&mut image, [cell_x, cell_y], [cell_w, cell_h], extrude);
            }
            cells.push([cell_x as u32, cell_y as u32]);
            placed.push(SheetFrame {
                index,
                x: x as u32,
                y: y as u32,
                width: src.width,
                height: src.height,
            });
            index += 1;
        }
        first_row += (count as u64).div_ceil(columns);
    }

    if scale > 1 {
        image = image.scaled(scale)?;
        if (u64::from(image.width), u64::from(image.height)) != (sheet_w, sheet_h) {
            image = padded(&image, sheet_w as u32, sheet_h as u32);
        }
    }
    for frame in &mut placed {
        frame.x *= scale;
        frame.y *= scale;
        frame.width *= scale;
        frame.height *= scale;
    }
    for corner in &mut cells {
        *corner = corner.map(|v| v * scale);
    }
    Ok(SpriteSheet {
        image,
        cell_width: cell_w as u32 * scale,
        cell_height: cell_h as u32 * scale,
        columns: columns as u32,
        // Within i32 for anything check_size lets through, as frame origins are i32.
        origin: anchor.map(|v| (v * i64::from(scale)) as i32),
        frames: placed,
        cells,
        margin: margin as u32 * scale,
        spacing: gap as u32 * scale,
    })
}

/// Repeats the outermost pixels of a cell `by` times around it, corners included.
fn extrude_cell(image: &mut Image, at: [u64; 2], size: [u64; 2], by: u64) {
    let [x, y, w, h, by] = [at[0], at[1], size[0], size[1], by].map(|v| v as usize);
    let stride = image.width as usize * 4;
    for row in y..y + h {
        let line = row * stride;
        let left_at = line + x * 4;
        let right_at = line + (x + w - 1) * 4;
        let left: [u8; 4] = image.rgba[left_at..left_at + 4].try_into().unwrap();
        let right: [u8; 4] = image.rgba[right_at..right_at + 4].try_into().unwrap();
        for k in 1..=by {
            image.rgba[left_at - k * 4..left_at - k * 4 + 4].copy_from_slice(&left);
            image.rgba[right_at + k * 4..right_at + k * 4 + 4].copy_from_slice(&right);
        }
    }
    let span = (x - by) * 4..(x + w + by) * 4;
    for k in 1..=by {
        let top = y * stride;
        let bottom = (y + h - 1) * stride;
        image.rgba.copy_within(
            top + span.start..top + span.end,
            top - k * stride + span.start,
        );
        image.rgba.copy_within(
            bottom + span.start..bottom + span.end,
            bottom + k * stride + span.start,
        );
    }
}

/// The image in the top left corner of a larger, transparent one.
fn padded(image: &Image, width: u32, height: u32) -> Image {
    let mut out = Image::new(width, height);
    let len = image.width as usize * 4;
    for row in 0..image.height as usize {
        let to = row * width as usize * 4;
        out.rgba[to..to + len].copy_from_slice(&image.rgba[row * len..(row + 1) * len]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::build_voxel_scene;
    use voxelsplat_contract::Scene;

    fn scenes() -> Vec<VoxelScene> {
        let raw: Scene =
            serde_json::from_str(include_str!("../../../fixtures/trap.scene.json")).unwrap();
        (0..9)
            .map(|i| {
                let mut s = raw.clone();
                s.parts[1].transform[11] = 0.2 + 0.03 * i as f32;
                build_voxel_scene(&s).unwrap()
            })
            .collect()
    }

    #[test]
    fn thread_count_never_changes_output() {
        let scenes = scenes();
        let settings = RenderSettings::default();
        let one = render_frames(&scenes, &settings, 1).unwrap();
        for threads in [2, 4, 8, 0] {
            assert_eq!(
                one,
                render_frames(&scenes, &settings, threads).unwrap(),
                "{threads}"
            );
        }
        assert_eq!(one.len(), scenes.len());
    }

    #[test]
    fn pass_frames_share_one_depth_scale() {
        let raw: Scene =
            serde_json::from_str(include_str!("../../../fixtures/trap.scene.json")).unwrap();
        let settings = RenderSettings {
            outline: None,
            ..RenderSettings::default()
        };
        // Lifting the ram changes the frame's depth range but not the base's depths.
        let posed = |dz: f32| {
            let mut s = raw.clone();
            s.parts[1].transform[11] += dz;
            build_voxel_scene(&s).unwrap()
        };
        let scenes = [posed(0.0), posed(2.0)];
        // Depth greys of pixels showing the base (part 1) in both frames, compared at
        // the same offset from the scene origin.
        let base_pairs = |p: &[Passes]| {
            let (a, b) = (&p[0], &p[1]);
            let mut pairs = Vec::new();
            for y in 0..a.color.height {
                for x in 0..a.color.width {
                    let bx = x as i32 - a.origin[0] + b.origin[0];
                    let by = y as i32 - a.origin[1] + b.origin[1];
                    if bx < 0 || by < 0 || bx >= b.color.width as i32 || by >= b.color.height as i32
                    {
                        continue;
                    }
                    let (bx, by) = (bx as u32, by as u32);
                    let base = |p: &Passes, x, y| {
                        let id = p.part_id.pixel(x, y);
                        id[3] == 255 && id[0] == 1
                    };
                    if base(a, x, y) && base(b, bx, by) {
                        pairs.push((a.depth.pixel(x, y)[0], b.depth.pixel(bx, by)[0]));
                    }
                }
            }
            assert!(!pairs.is_empty());
            pairs
        };
        let alone: Vec<Passes> = scenes
            .iter()
            .map(|s| crate::render::render_passes(s, &settings).unwrap())
            .collect();
        assert!(base_pairs(&alone).iter().any(|(a, b)| a != b));

        let shared = render_pass_frames(&scenes, &settings, 1).unwrap();
        assert!(base_pairs(&shared).iter().all(|(a, b)| a == b));
        for (a, b) in alone.iter().zip(&shared) {
            assert_eq!(a.color, b.color);
        }
        assert_eq!(shared, render_pass_frames(&scenes, &settings, 4).unwrap());
    }

    #[test]
    fn empty_input_renders_nothing() {
        assert!(
            render_frames(&[], &RenderSettings::default(), 4)
                .unwrap()
                .is_empty()
        );
    }

    fn solid(width: u32, height: u32, color: [u8; 3], origin: [i32; 2]) -> Frame {
        let mut image = Image::new(width, height);
        image.fill_rect(0, 0, width, height, color);
        Frame { image, origin }
    }

    #[test]
    fn sheet_aligns_frames_on_their_origin() {
        // a: 2x3 with the origin at its bottom-left; b: 4x2 with the origin 2 px in.
        let a = solid(2, 3, [1, 2, 3], [0, 3]);
        let b = solid(4, 2, [9, 9, 9], [2, 2]);
        let sheet = pack_sheet(&[a, b], 2).unwrap();
        // Cells hold 2 px left of the origin, 2 px right, 3 px above and none below.
        assert_eq!((sheet.cell_width, sheet.cell_height), (4, 3));
        assert_eq!(sheet.origin, [2, 3]);
        assert_eq!((sheet.image.width, sheet.image.height), (8, 3));
        assert_eq!((sheet.frames[0].x, sheet.frames[0].y), (2, 0));
        assert_eq!((sheet.frames[1].x, sheet.frames[1].y), (4, 1));
        assert_eq!(sheet.image.pixel(2, 0), [1, 2, 3, 255]);
        assert_eq!(sheet.image.pixel(1, 0)[3], 0);
        assert_eq!(sheet.image.pixel(4, 0)[3], 0);
        assert_eq!(sheet.image.pixel(4, 1), [9, 9, 9, 255]);
    }

    #[test]
    fn oversized_sheets_are_rejected() {
        let frames: Vec<Frame> = (0..2)
            .map(|_| Frame {
                image: Image::new(1, 1),
                origin: [0, 0],
            })
            .chain([Frame {
                image: Image::new(1, 1),
                origin: [-40_000, 0],
            }])
            .collect();
        assert!(pack_sheet(&frames, 3).is_err());
    }

    #[test]
    fn static_parts_stay_still_across_packed_frames() {
        let raw: Scene =
            serde_json::from_str(include_str!("../../../fixtures/trap.scene.json")).unwrap();
        let settings = RenderSettings {
            outline: None,
            ..RenderSettings::default()
        };
        // The ram (and the crest riding on it) swings well clear of the base, to the
        // left in frame 0 and to the right in frame 1, so the cropped frames differ.
        let posed = |dy: f32| {
            let mut s = raw.clone();
            s.parts[1].transform[7] += dy;
            build_voxel_scene(&s).unwrap()
        };
        let frames = render_frames(&[posed(3.0), posed(-3.0)], &settings, 1).unwrap();
        assert_ne!(frames[0].origin, frames[1].origin);
        let sheet = pack_sheet(&frames, 2).unwrap();

        let mut base_only = raw.clone();
        base_only.parts.truncate(1);
        let base = render_frame(&build_voxel_scene(&base_only).unwrap(), &settings).unwrap();
        let mut checked = 0;
        for y in 0..base.image.height {
            for x in 0..base.image.width {
                let expected = base.image.pixel(x, y);
                if expected[3] != 255 {
                    continue;
                }
                let cx = (sheet.origin[0] + x as i32 - base.origin[0]) as u32;
                let cy = (sheet.origin[1] + y as i32 - base.origin[1]) as u32;
                assert_eq!(sheet.image.pixel(cx, cy), expected);
                assert_eq!(sheet.image.pixel(sheet.cell_width + cx, cy), expected);
                checked += 1;
            }
        }
        assert!(checked > 0);
    }
}
