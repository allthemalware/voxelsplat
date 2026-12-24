//! Drawing an `ImagePlan` from the pixels of a sheet's image.

use crate::{ExportError, ImagePlan, Sheet};

impl ImagePlan {
    /// Draws the plan from `rgba`, the pixels of the sheet's image `source`, which is
    /// `width` x `height`. Only each frame's own cell is copied, and only where it lies in
    /// the new cell. Returns the new image's width, height and pixels.
    pub fn draw(
        &self,
        sheet: &Sheet,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<(u32, u32, Vec<u8>), ExportError> {
        if [width, height] != sheet.image_size {
            return Err(ExportError::new(format!(
                "the image {} is {width} x {height}, but the sheet says {} x {}",
                self.source, sheet.image_size[0], sheet.image_size[1]
            )));
        }
        if rgba.len() as u64 != u64::from(width) * u64::from(height) * 4 {
            return Err(ExportError::new(format!(
                "the image {} holds {} bytes, not {width} x {height} pixels of 4",
                self.source,
                rgba.len()
            )));
        }
        let [cw, ch] = self.cell;
        if self.columns == 0 || cw == 0 || ch == 0 {
            return Err(ExportError::new("an image needs cells of at least 1 x 1"));
        }
        let columns = u64::from(self.columns);
        let rows = (self.cells.len() as u64).div_ceil(columns).max(1);
        let out_w = columns * u64::from(cw);
        let out_h = rows * u64::from(ch);
        let too_large = || ExportError::new("the new image is too large");
        let bytes = out_w
            .checked_mul(out_h)
            .and_then(|n| n.checked_mul(4))
            .filter(|&n| n <= 1 << 31)
            .and_then(|n| usize::try_from(n).ok())
            .ok_or_else(too_large)?;
        let out_w = u32::try_from(out_w).map_err(|_| too_large())?;
        let out_h = u32::try_from(out_h).map_err(|_| too_large())?;
        let mut out = vec![0_u8; bytes];
        let [fw, fh] = sheet.frame_size.map(i64::from);
        let stride_in = width as usize * 4;
        let stride_out = out_w as usize * 4;
        for (n, cell) in self.cells.iter().enumerate() {
            let Some(placed) = cell else { continue };
            let from = sheet.frames.get(placed.frame).ok_or_else(|| {
                ExportError::new(format!(
                    "frame {} is not in the sheet's {} frames",
                    placed.frame,
                    sheet.frames.len()
                ))
            })?;
            let cell_x = (n as u64 % columns) as usize * cw as usize;
            let cell_y = (n as u64 / columns) as usize * ch as usize;
            let [ax, ay] = placed.at.map(i64::from);
            // The part of the frame that lies in the new cell, in the frame's own pixels.
            let x0 = (-ax).max(0);
            let x1 = (i64::from(cw) - ax).min(fw);
            let y0 = (-ay).max(0);
            let y1 = (i64::from(ch) - ay).min(fh);
            if x0 >= x1 || y0 >= y1 {
                continue;
            }
            let length = (x1 - x0) as usize * 4;
            for y in y0..y1 {
                let source = (from[1] as usize + y as usize) * stride_in
                    + (from[0] as usize + x0 as usize) * 4;
                let target = (cell_y as i64 + ay + y) as usize * stride_out
                    + (cell_x as i64 + ax + x0) as usize * 4;
                out[target..target + length].copy_from_slice(&rgba[source..source + length]);
            }
        }
        Ok((out_w, out_h, out))
    }
}
