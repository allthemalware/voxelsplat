//! Role palette. Overrides in render settings win over the built-ins.

use std::collections::BTreeMap;

pub const GREY: [u8; 3] = [128, 128, 128];
pub const BONE: [u8; 3] = [220, 210, 195];
pub const ASH: [u8; 3] = [110, 110, 110];

pub fn builtin(role: &str) -> Option<[u8; 3]> {
    Some(match role {
        "bone" => BONE,
        "ash" => ASH,
        "rust" => [140, 70, 40],
        "pitch" => [58, 44, 38],
        "copper" => [192, 120, 56],
        "frost" => [160, 216, 232],
        "spark" => [180, 160, 255],
        "blood" => [140, 20, 20],
        "candle_amber" => [220, 160, 50],
        "moss_green" => [70, 110, 60],
        "water_blue" => [50, 100, 150],
        "emissive" => [255, 214, 120],
        "style" => [214, 72, 128],
        _ => return None,
    })
}

pub fn lookup(role: &str, overrides: &BTreeMap<String, [u8; 3]>) -> [u8; 3] {
    overrides
        .get(role)
        .copied()
        .or_else(|| builtin(role))
        .unwrap_or(GREY)
}

/// Nearest entry by squared RGB distance; the first entry wins ties. Empty palette is a no-op.
pub fn quantize(color: [u8; 3], palette: &[[u8; 3]]) -> [u8; 3] {
    let dist = |p: &[u8; 3]| -> i32 {
        (0..3)
            .map(|k| {
                let d = i32::from(p[k]) - i32::from(color[k]);
                d * d
            })
            .sum()
    };
    let mut best = color;
    let mut best_d = i32::MAX;
    for p in palette {
        let d = dist(p);
        if d < best_d {
            best_d = d;
            best = *p;
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quantize_snaps_to_nearest_with_first_tie_winner() {
        let pal = [[0, 0, 0], [10, 0, 0], [255, 255, 255]];
        assert_eq!(quantize([4, 0, 0], &pal), [0, 0, 0]);
        assert_eq!(quantize([5, 0, 0], &pal), [0, 0, 0]);
        assert_eq!(quantize([6, 0, 0], &pal), [10, 0, 0]);
        assert_eq!(quantize([200, 200, 200], &pal), [255, 255, 255]);
        assert_eq!(quantize([7, 7, 7], &[]), [7, 7, 7]);
    }

    #[test]
    fn overrides_then_builtin_then_grey() {
        let mut overrides = BTreeMap::new();
        overrides.insert("ash".to_owned(), [1, 2, 3]);
        assert_eq!(lookup("ash", &overrides), [1, 2, 3]);
        assert_eq!(lookup("rust", &overrides), [140, 70, 40]);
        assert_eq!(lookup("unknown", &overrides), GREY);
    }
}
