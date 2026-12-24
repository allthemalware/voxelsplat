//! `match`: a game profile that starts from a screenshot's palette, pixel size and outline.

use std::{
    fs,
    io::{ErrorKind, Write},
    path::Path,
};

use voxelsplat_core::png_io;
use voxelsplat_model::{MatchOptions, match_art};

pub const USAGE: &str =
    "  voxelsplat-cli match    <image.png>... [-o <game.json>] [--colours N] [--tile N]
                          (reads the palette, pixel size and outline colour of a game's art
                           and writes a starting profile; without -o it prints the profile;
                           see docs/match.md)";

/// True for the commands this module runs.
pub fn handles(command: &str) -> bool {
    command == "match"
}

struct Options {
    images: Vec<String>,
    output: Option<String>,
    match_options: MatchOptions,
}

fn number(flag: &str, value: Option<&String>) -> Result<usize, String> {
    value
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| format!("{flag} needs a whole number"))
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut o = Options {
        images: Vec::new(),
        output: None,
        match_options: MatchOptions::default(),
    };
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "-o" | "--output" => o.output = Some(it.next().ok_or("-o needs a file name")?.clone()),
            flag @ ("--colours" | "--colors") => {
                o.match_options.colours = number(flag, it.next())?;
            }
            "--tile" => {
                o.match_options.tile =
                    u32::try_from(number("--tile", it.next())?).unwrap_or(u32::MAX);
            }
            flag if flag.starts_with('-') => {
                return Err(format!("unknown argument {flag:?}\n{USAGE}"));
            }
            _ => o.images.push(arg.clone()),
        }
    }
    Ok(o)
}

pub fn run(args: &[String]) -> Result<(), String> {
    let opts = parse(args)?;
    if opts.images.is_empty() {
        return Err(format!("match needs at least one image\n{USAGE}"));
    }
    let mut images = Vec::new();
    for path in &opts.images {
        let bytes = fs::read(path).map_err(|e| format!("could not read {path}: {e}"))?;
        images
            .push(png_io::decode(&bytes).map_err(|e| format!("{path}: not a readable PNG: {e}"))?);
    }
    let found = match_art(&images, &opts.match_options).map_err(|e| e.to_string())?;

    let name = Path::new(&opts.images[0])
        .file_stem()
        .map_or_else(|| "game".to_owned(), |s| s.to_string_lossy().into_owned());
    let profile = found.profile(&name, &opts.match_options);
    let mut text = serde_json::to_string_pretty(&profile).map_err(|e| e.to_string())?;
    text.push('\n');

    let report = format!(
        "pixel size {}\n{} colours ({})\noutline {}",
        found.pixel_size,
        found.palette.len(),
        if found.exact {
            "the art's own"
        } else {
            "reduced"
        },
        found.outline.map_or_else(
            || "none".to_owned(),
            |c| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
        ),
    );

    match &opts.output {
        Some(path) => {
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path)
                .map_err(|e| match e.kind() {
                    ErrorKind::AlreadyExists => {
                        format!("{path} already exists; it is not replaced")
                    }
                    _ => format!("could not write {path}: {e}"),
                })?;
            file.write_all(text.as_bytes())
                .map_err(|e| format!("could not write {path}: {e}"))?;
            println!("{report}\nwrote {path}");
        }
        None => {
            eprintln!("{report}");
            print!("{text}");
        }
    }
    Ok(())
}
