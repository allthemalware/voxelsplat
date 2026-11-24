//! Frame-level parallelism and sprite-sheet packing.
//!
//! Frames are independent, so workers claim indices from an atomic counter and
//! write into per-index slots. Output order and bytes never depend on the thread count.

use std::sync::{
    Mutex,
    atomic::{AtomicUsize, Ordering},
};

use voxelsplat_contract::RenderSettings;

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpriteSheet {
    pub image: Image,
    pub cell_width: u32,
    pub cell_height: u32,
    pub columns: u32,
    /// Position of the scene origin inside every cell, in pixel edges from the cell's
    /// top-left corner. It may lie outside the cell.
    pub origin: [i32; 2],
    pub frames: Vec<SheetFrame>,
}

/// Packs frames into a grid of equal cells, row by row.
///
/// Every frame is placed so that its scene origin lands on the same spot in its cell,
/// so parts that do not move stay still from frame to frame. Cells are just large
/// enough to hold every frame at that alignment.
pub fn pack_sheet(frames: &[Frame], columns: u32) -> Result<SpriteSheet, RenderError> {
    let columns = columns.max(1).min(frames.len().max(1) as u32);
    let rows = (frames.len() as u32).div_ceil(columns).max(1);

    // Extents of each frame around its origin: left/up of it, right/down of it.
    let before = |axis: usize| frames.iter().map(|f| i64::from(f.origin[axis])).max();
    let after = |axis: usize, size: fn(&Image) -> u32| {
        frames
            .iter()
            .map(|f| i64::from(size(&f.image)) - i64::from(f.origin[axis]))
            .max()
    };
    let origin_x = before(0).unwrap_or(0);
    let origin_y = before(1).unwrap_or(0);
    let cell_w = (origin_x + after(0, |i| i.width).unwrap_or(1)).max(1) as u64;
    let cell_h = (origin_y + after(1, |i| i.height).unwrap_or(1)).max(1) as u64;
    let (sheet_w, sheet_h) = (cell_w * u64::from(columns), cell_h * u64::from(rows));
    check_size(sheet_w, sheet_h)?;
    let (cell_w, cell_h) = (cell_w as u32, cell_h as u32);

    let mut image = Image::new(sheet_w as u32, sheet_h as u32);
    let mut placed = Vec::with_capacity(frames.len());
    for (index, frame) in frames.iter().enumerate() {
        let col = index as u32 % columns;
        let row = index as u32 / columns;
        // Non-negative because origin_x/origin_y are the maxima over all frames.
        let ox = col * cell_w + (origin_x - i64::from(frame.origin[0])) as u32;
        let oy = row * cell_h + (origin_y - i64::from(frame.origin[1])) as u32;
        let src = &frame.image;
        for y in 0..src.height {
            let from = (y * src.width) as usize * 4;
            let to = (((oy + y) * image.width) + ox) as usize * 4;
            let len = src.width as usize * 4;
            image.rgba[to..to + len].copy_from_slice(&src.rgba[from..from + len]);
        }
        placed.push(SheetFrame {
            index,
            x: ox,
            y: oy,
            width: src.width,
            height: src.height,
        });
    }
    Ok(SpriteSheet {
        image,
        cell_width: cell_w,
        cell_height: cell_h,
        columns,
        // Both fit in i32: frame origins are i32 and the cell stays within MAX_IMAGE_SIDE.
        origin: [origin_x as i32, origin_y as i32],
        frames: placed,
    })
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
