//! Roles of triangles: from settings, from material names, and from colour groups.

use std::collections::BTreeMap;

use crate::colours::{PaletteEntry, cluster};
use crate::model::Model;
use crate::settings::RoleSettings;

/// The roles the renderer has built-in colours for.
pub const BUILTIN_ROLES: [&str; 13] = [
    "bone",
    "ash",
    "rust",
    "pitch",
    "copper",
    "frost",
    "spark",
    "blood",
    "candle_amber",
    "moss_green",
    "water_blue",
    "emissive",
    "style",
];

/// The built-in role a name stands for (ignoring case), if it is one.
pub fn builtin_role(name: &str) -> Option<&'static str> {
    let name = name.trim();
    BUILTIN_ROLES
        .iter()
        .copied()
        .find(|r| r.eq_ignore_ascii_case(name))
}

/// The role of a palette entry that has no name in the settings.
pub fn colour_role(index: usize) -> String {
    format!("colour_{:02}", index + 1)
}

/// A part's roles in the contract's form: the commonest role, and the rest as a table.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PartRoles {
    pub role: String,
    pub table: Vec<String>,
    /// One per triangle (0 for the part's role); empty when the table is.
    pub triangle_roles: Vec<u32>,
}

pub(crate) struct RolePlan {
    pub parts: Vec<PartRoles>,
    /// Palette colours for roles the renderer has no built-in colour for.
    pub palette: BTreeMap<String, [u8; 3]>,
    /// The groups the remaining colours fell into, with their role names.
    pub clusters: Vec<(String, PaletteEntry)>,
}

pub(crate) fn plan(model: &Model, settings: &RoleSettings) -> RolePlan {
    // First pass: roles that name themselves.
    let mut names: Vec<Vec<Option<String>>> = Vec::new();
    let mut rest_colours = Vec::new();
    let mut rest_weights = Vec::new();
    for part in &model.parts {
        let mut per_triangle = Vec::with_capacity(part.tri_material.len());
        for (t, material) in part.tri_material.iter().enumerate() {
            let named = material
                .map(|m| model.materials[m].name.as_str())
                .and_then(|name| {
                    settings
                        .materials
                        .get(name)
                        .cloned()
                        .or_else(|| builtin_role(name).map(str::to_owned))
                });
            if named.is_none() {
                rest_colours.push(part.tri_colour[t]);
                rest_weights.push(part.tri_area[t]);
            }
            per_triangle.push(named);
        }
        names.push(per_triangle);
    }

    // Second pass: group what is left by colour.
    let (palette, assignment) = cluster(&rest_colours, &rest_weights, settings.colour_count);
    let cluster_names: Vec<String> = (0..palette.len())
        .map(|i| {
            settings
                .colours
                .get(i)
                .cloned()
                .unwrap_or_else(|| colour_role(i))
        })
        .collect();
    let mut next = 0;
    let mut colours = BTreeMap::new();
    for (name, entry) in cluster_names.iter().zip(&palette) {
        if builtin_role(name).is_none() {
            colours.entry(name.clone()).or_insert(entry.rgb);
        }
    }
    let parts = names
        .into_iter()
        .map(|per_triangle| {
            let roles: Vec<String> = per_triangle
                .into_iter()
                .map(|named| match named {
                    Some(n) => n,
                    None => {
                        let n = cluster_names[assignment[next]].clone();
                        next += 1;
                        n
                    }
                })
                .collect();
            part_roles(&roles)
        })
        .collect();
    RolePlan {
        parts,
        palette: colours,
        clusters: cluster_names.into_iter().zip(palette).collect(),
    }
}

/// The commonest role (the first one met on a tie) is the part's; the others go in a
/// table in order of first use.
fn part_roles(roles: &[String]) -> PartRoles {
    let mut order: Vec<&str> = Vec::new();
    let mut counts: Vec<usize> = Vec::new();
    for r in roles {
        match order.iter().position(|o| *o == r) {
            Some(i) => counts[i] += 1,
            None => {
                order.push(r);
                counts.push(1);
            }
        }
    }
    let Some(first) = roles.first() else {
        return PartRoles {
            role: "ash".to_owned(),
            table: Vec::new(),
            triangle_roles: Vec::new(),
        };
    };
    let mut role = first.as_str();
    let mut best = counts[0];
    for (name, &count) in order.iter().zip(&counts) {
        if count > best {
            role = name;
            best = count;
        }
    }
    let mut table: Vec<String> = Vec::new();
    let mut triangle_roles = vec![0u32; roles.len()];
    for (t, r) in roles.iter().enumerate() {
        if r == role {
            continue;
        }
        let k = match table.iter().position(|x| x == r) {
            Some(k) => k,
            None => {
                table.push(r.clone());
                table.len() - 1
            }
        };
        triangle_roles[t] = k as u32 + 1;
    }
    if table.is_empty() {
        PartRoles {
            role: role.to_owned(),
            table,
            triangle_roles: Vec::new(),
        }
    } else {
        PartRoles {
            role: role.to_owned(),
            table,
            triangle_roles,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commonest_role_is_the_parts_and_the_rest_are_tabled() {
        let roles: Vec<String> = ["a", "b", "b", "c", "b"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let p = part_roles(&roles);
        assert_eq!(p.role, "b");
        assert_eq!(p.table, vec!["a", "c"]);
        assert_eq!(p.triangle_roles, vec![1, 0, 0, 2, 0]);
        let single = part_roles(&["x".to_owned()]);
        assert!(single.table.is_empty() && single.triangle_roles.is_empty());
    }

    #[test]
    fn builtin_names_match_loosely() {
        assert_eq!(builtin_role("Rust"), Some("rust"));
        assert_eq!(builtin_role("candle_amber"), Some("candle_amber"));
        assert_eq!(builtin_role("Iron"), None);
    }
}
