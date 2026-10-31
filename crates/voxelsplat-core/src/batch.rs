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
    render::{Image, render},
    scene::VoxelScene,
};

/// Renders every scene with up to `threads` workers (0 = available parallelism).
pub fn render_frames(
    scenes: &[VoxelScene],
    settings: &RenderSettings,
    threads: usize,
) -> Vec<Image> {
    let workers = if threads == 0 {
        std::thread::available_parallelism().map_or(1, |n| n.get())
    } else {
        threads
    }
    .min(scenes.len().max(1));

    if workers <= 1 {
        return scenes.iter().map(|s| render(s, settings)).collect();
    }

    let next = AtomicUsize::new(0);
    let slots: Vec<Mutex<Option<Image>>> = scenes.iter().map(|_| Mutex::new(None)).collect();
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(scene) = scenes.get(i) else { break };
                    let image = render(scene, settings);
                    *slots[i].lock().unwrap() = Some(image);
                }
            });
        }
    });
    slots
        .into_iter()
        .map(|slot| slot.into_inner().unwrap().expect("every frame is rendered"))
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SheetFrame {
    pub index: usize,
    pub x: u32,
    pub y: u32,
    /// Original rendered size before padding to the common cell size.
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpriteSheet {
    pub image: Image,
    pub cell_width: u32,
    pub cell_height: u32,
    pub columns: u32,
    pub frames: Vec<SheetFrame>,
}

/// Packs frames into a grid of equal cells. Each frame is centered horizontally and
/// bottom-aligned so a shared ground point stays stable between frames.
pub fn pack_sheet(frames: &[Image], columns: u32) -> SpriteSheet {
    let cell_w = frames.iter().map(|f| f.width).max().unwrap_or(1);
    let cell_h = frames.iter().map(|f| f.height).max().unwrap_or(1);
    let columns = columns.max(1).min(frames.len().max(1) as u32);
    let rows = (frames.len() as u32).div_ceil(columns).max(1);
    let mut image = Image::new(cell_w * columns, cell_h * rows);
    let mut placed = Vec::with_capacity(frames.len());

    for (index, frame) in frames.iter().enumerate() {
        let col = index as u32 % columns;
        let row = index as u32 / columns;
        let ox = col * cell_w + (cell_w - frame.width) / 2;
        let oy = row * cell_h + (cell_h - frame.height);
        for y in 0..frame.height {
            let src = (y * frame.width) as usize * 4;
            let dst = (((oy + y) * image.width) + ox) as usize * 4;
            let len = frame.width as usize * 4;
            image.rgba[dst..dst + len].copy_from_slice(&frame.rgba[src..src + len]);
        }
        placed.push(SheetFrame {
            index,
            x: ox,
            y: oy,
            width: frame.width,
            height: frame.height,
        });
    }
    SpriteSheet {
        image,
        cell_width: cell_w,
        cell_height: cell_h,
        columns,
        frames: placed,
    }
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
        let one = render_frames(&scenes, &settings, 1);
        for threads in [2, 4, 8, 0] {
            assert_eq!(one, render_frames(&scenes, &settings, threads), "{threads}");
        }
        assert_eq!(one.len(), scenes.len());
    }

    #[test]
    fn empty_input_renders_nothing() {
        assert!(render_frames(&[], &RenderSettings::default(), 4).is_empty());
    }

    #[test]
    fn sheet_places_frames_in_equal_cells() {
        let mut a = Image::new(2, 3);
        a.fill_rect(0, 0, 2, 3, [1, 2, 3]);
        let mut b = Image::new(4, 2);
        b.fill_rect(0, 0, 4, 2, [9, 9, 9]);
        let sheet = pack_sheet(&[a, b], 2);
        assert_eq!((sheet.cell_width, sheet.cell_height), (4, 3));
        assert_eq!((sheet.image.width, sheet.image.height), (8, 3));
        assert_eq!(sheet.frames[0].x, 1);
        assert_eq!(sheet.frames[1].y, 1);
        assert_eq!(sheet.image.pixel(1, 0), [1, 2, 3, 255]);
        assert_eq!(sheet.image.pixel(0, 0)[3], 0);
        assert_eq!(sheet.image.pixel(4, 0)[3], 0);
        assert_eq!(sheet.image.pixel(4, 1), [9, 9, 9, 255]);
    }
}
