// CONTRACT
//! How the frames of a sheet are laid out. See `docs/sheet.md`.

use serde::{Deserialize, Serialize};

/// Largest width, height, cell side or anchor distance, as for images.
pub const MAX_SHEET_SIDE: u32 = 32_768;
pub const MAX_EXTRUDE: u32 = 64;
pub const MAX_SPACING: u32 = 256;

/// Layout settings. `max_size` and `power_of_two` count pixels of the written image, the
/// others pixels before `scale`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SheetOptions {
    /// Largest width and height of the image; lines that are too long are wrapped.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_size: Option<u32>,
    /// Size of every cell instead of the smallest that fits.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cell: Option<[u32; 2]>,
    /// Where the scene origin lies in a cell of that size.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anchor: Option<[i32; 2]>,
    /// Empty pixels between cells.
    #[serde(skip_serializing_if = "is_zero")]
    pub spacing: u32,
    /// How often a cell's outermost pixels are repeated around it.
    #[serde(skip_serializing_if = "is_zero")]
    pub extrude: u32,
    /// Rounds the image's sides up to powers of two.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub power_of_two: bool,
    /// All clips of a model in one sheet.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub together: bool,
}

fn is_zero(value: &u32) -> bool {
    *value == 0
}

impl SheetOptions {
    /// Checks the ranges; the message names the setting.
    pub fn validate(&self) -> Result<(), String> {
        let side = 1..=MAX_SHEET_SIDE;
        if self.max_size.is_some_and(|v| !side.contains(&v)) {
            return Err(format!("sheet.max_size must be from 1 to {MAX_SHEET_SIDE}"));
        }
        if self
            .cell
            .is_some_and(|c| c.iter().any(|v| !side.contains(v)))
        {
            return Err(format!(
                "sheet.cell must be two sizes from 1 to {MAX_SHEET_SIDE}"
            ));
        }
        if self.anchor.is_some() && self.cell.is_none() {
            return Err("sheet.anchor needs sheet.cell".to_owned());
        }
        let far = MAX_SHEET_SIDE as i32;
        if self
            .anchor
            .is_some_and(|a| a.iter().any(|v| !(-far..=far).contains(v)))
        {
            return Err(format!("sheet.anchor must be within {far} of the cell"));
        }
        if self.extrude > MAX_EXTRUDE {
            return Err(format!("sheet.extrude must be at most {MAX_EXTRUDE}"));
        }
        if self.spacing > MAX_SPACING {
            return Err(format!("sheet.spacing must be at most {MAX_SPACING}"));
        }
        Ok(())
    }

    /// Where the scene origin lies in a fixed cell: the anchor, or half the width, a
    /// quarter of the width above the bottom, but never above the middle.
    pub fn anchor_in(&self, cell: [u32; 2]) -> [i32; 2] {
        self.anchor.unwrap_or_else(|| {
            let [w, h] = cell.map(|v| v as i32);
            [w / 2, (h - w / 4).max(h / 2)]
        })
    }
}
