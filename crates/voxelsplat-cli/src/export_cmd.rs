//! `export`: the frame lists that game engines read, from a sheet's JSON file.

use std::{
    fs,
    path::{Path, PathBuf},
};

use voxelsplat_core::png_io;
use voxelsplat_export::{Content, Format, Sheet, export};

use crate::model_cmd::write;

pub const USAGE: &str =
    "  voxelsplat-cli export   <sheet.json>... --to <name>[,<name>]... [-o <dir>]
                          (writes the files that engines read beside each sheet, or into
                           <dir>; the names are aseprite, texturepacker, godot, gamemaker,
                           rpgmaker and tiled; the last three also read the sheet's image
                           from beside the JSON file; see docs/export.md)";

/// True for the commands this module runs.
pub fn handles(command: &str) -> bool {
    command == "export"
}

/// The formats the names stand for. An unknown name is an error that lists the known ones.
pub fn formats(names: &[String]) -> Result<Vec<Format>, String> {
    let mut found: Vec<Format> = Vec::new();
    for name in names {
        let format = Format::from_id(name).ok_or_else(|| {
            let known: Vec<&str> = Format::ALL.iter().map(|f| f.id()).collect();
            format!(
                "unknown export format {name:?}; the formats are {}",
                known.join(", ")
            )
        })?;
        if !found.contains(&format) {
            found.push(format);
        }
    }
    Ok(found)
}

/// The files of the given formats for one sheet's JSON. `stem` is the sheet's file name
/// without `.json`. `image` returns the bytes of a PNG beside the sheet by its name.
pub fn files_for(
    json: &str,
    stem: &str,
    formats: &[Format],
    image: &dyn Fn(&str) -> Result<Vec<u8>, String>,
) -> Result<Vec<(String, Vec<u8>)>, String> {
    let main = Sheet::from_json(json, stem).map_err(|e| e.to_string())?;
    let mut files = Vec::new();
    let mut sheets = vec![main.clone()];
    sheets.extend(main.companions());
    for sheet in &sheets {
        // The sheet's image, read when the first file is cut from it.
        let mut source = None;
        for &format in formats {
            for file in export(sheet, format).map_err(|e| e.to_string())? {
                match file.content {
                    Content::Text(text) => files.push((file.name, text.into_bytes())),
                    Content::Image(plan) => {
                        if plan.source != "color" {
                            return Err(format!(
                                "{}: no {} image to cut from",
                                file.name, plan.source
                            ));
                        }
                        let source = match &mut source {
                            Some(source) => source,
                            none => none.insert(decode(&sheet.image, image)?),
                        };
                        let (w, h, rgba) = plan
                            .draw(sheet, source.width, source.height, &source.rgba)
                            .map_err(|e| format!("{}: {e}", sheet.image))?;
                        let out = voxelsplat_core::render::Image {
                            width: w,
                            height: h,
                            rgba,
                        };
                        let bytes =
                            png_io::encode(&out).map_err(|e| format!("{}: {e}", file.name))?;
                        files.push((file.name, bytes));
                    }
                }
            }
        }
    }
    Ok(files)
}

fn decode(
    name: &str,
    image: &dyn Fn(&str) -> Result<Vec<u8>, String>,
) -> Result<voxelsplat_core::render::Image, String> {
    let bytes = image(name)?;
    png_io::decode(&bytes).map_err(|e| format!("{name} is not a readable PNG: {e}"))
}

#[derive(Default)]
struct Options {
    sheets: Vec<String>,
    to: Vec<String>,
    output: Option<String>,
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut o = Options::default();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "-o" | "--output" => o.output = Some(it.next().ok_or("-o needs a folder")?.clone()),
            "--to" => {
                let list = it.next().ok_or("--to needs format names")?;
                o.to.extend(list.split(',').map(str::to_owned));
            }
            flag if flag.starts_with('-') => {
                return Err(format!("unknown argument {flag:?}\n{USAGE}"));
            }
            _ => o.sheets.push(arg.clone()),
        }
    }
    Ok(o)
}

pub fn run(args: &[String]) -> Result<(), String> {
    let opts = parse(args)?;
    if opts.sheets.is_empty() {
        return Err(format!("export needs at least one sheet file\n{USAGE}"));
    }
    if opts.to.is_empty() {
        return Err(format!("export needs --to <name>[,<name>]...\n{USAGE}"));
    }
    let formats = formats(&opts.to)?;

    let mut written: Vec<(PathBuf, Vec<u8>)> = Vec::new();
    for path in &opts.sheets {
        let text = fs::read_to_string(path).map_err(|e| format!("could not read {path}: {e}"))?;
        let file = Path::new(path);
        let name = file
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let stem = name.strip_suffix(".json").unwrap_or(&name);
        let folder = match &opts.output {
            Some(dir) => PathBuf::from(dir),
            None => file.parent().map(Path::to_path_buf).unwrap_or_default(),
        };
        let beside = file.parent().map(Path::to_path_buf).unwrap_or_default();
        let image = |name: &str| {
            fs::read(beside.join(name)).map_err(|e| format!("could not read {name}: {e}"))
        };
        for (name, bytes) in
            files_for(&text, stem, &formats, &image).map_err(|e| format!("{path}: {e}"))?
        {
            written.push((folder.join(name), bytes));
        }
    }
    for (path, bytes) in &written {
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            fs::create_dir_all(dir)
                .map_err(|e| format!("could not create {}: {e}", dir.display()))?;
        }
        write(path, bytes)?;
        println!("wrote {}", path.display());
    }
    Ok(())
}
