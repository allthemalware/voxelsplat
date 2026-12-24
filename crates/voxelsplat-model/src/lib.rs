//! Loads glTF 2.0 models and renders their animation clips to voxelsplat sprite sheets,
//! with every pass and a sidecar, without Blender or a browser.
//!
//! The crate reads bytes and returns bytes: it never touches the file system, so it can
//! be linked into a game. See `docs/model.md` for the settings and the conventions for
//! models made in Blender.

mod animation;
mod colours;
mod document;
mod error;
mod frames;
mod info;
mod match_art;
mod math;
mod model;
mod palette_file;
mod profile;
mod render;
mod roles;
mod settings;

pub use colours::PaletteEntry;
pub use error::ModelError;
pub use frames::Fit;
pub use info::{BoundsInfo, ClipInfo, MaterialInfo, ModelInfo, PaletteInfo, PartInfo};
pub use match_art::{ArtMatch, MatchOptions, match_art};
pub use model::{Model, stable_id};
pub use palette_file::parse_palette;
pub use profile::{Profile, ProfileModel};
pub use render::{ClipSheets, Rgba, base_name, encode_png, frame_scenes, render_model, view_name};
pub use roles::{BUILTIN_ROLES, builtin_role, colour_role};
pub use settings::{
    ClipSettings, Facing, FitBy, ModelSettings, PASS_NAMES, PartSettings, PointSettings,
    RoleSettings, ShadowSettings, pass_suffix,
};
