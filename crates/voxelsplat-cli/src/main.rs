use std::{env, fs, process::ExitCode, time::Instant};

mod build_cmd;
mod export_cmd;
mod match_cmd;
mod model_cmd;

use serde_json::json;
use voxelsplat_contract::{Scene, SheetOptions};
use voxelsplat_core::{
    batch::{pack_lines, render_frames, render_pass_frames},
    png_io,
    render::{Frame, render, render_passes},
    scene::{VoxelScene, build_voxel_scene},
};

const USAGE: &str = "usage:
  voxelsplat-cli validate <scene.json>
  voxelsplat-cli inspect  <scene.json>
  voxelsplat-cli render   <scene.json> -o <out.png> [--scale N] [--json <meta.json>] [--passes <prefix>]
  voxelsplat-cli sheet    <scene.json>... -o <sheet.png> [--columns N] [--threads N] [--scale N]
                          [--passes <prefix>] [--max-size N] [--cell WxH] [--anchor X,Y]
                          [--spacing N] [--extrude N] [--power-of-two]
                          (render settings come from the first scene; also writes
                           <sheet>.json with per-frame placement and the scene
                           origin's position in each cell; --passes writes matching
                           sheets of every pass, with one depth scale for all frames;
                           --columns is the number of frames in a line; --max-size is the
                           largest width and height of the image, wrapping lines that are
                           too long; --cell and --anchor fix the size of a cell and where
                           the scene origin lies in it; --spacing leaves empty pixels
                           between cells; --extrude repeats the edge pixels of a cell
                           that many times around it; --power-of-two rounds the image's
                           sides up; see docs/sheet.md)
  voxelsplat-cli bench    <scene.json> [--iterations N] [--threads N]
  voxelsplat-cli model-info <model.glb|.gltf>
  voxelsplat-cli model    <model.glb|.gltf> --settings <s.json> -o <dir> [--threads N] [--scenes <dir>]
                          (renders a glTF model's clips to sheets, passes and sidecars;
                           see docs/model.md)
  voxelsplat-cli build    <game.json> -o <dir> [--variant <name>]... [--model <name>]... [--threads N]
                          (renders every model of a game profile in every variant;
                           see docs/profile.md)
  voxelsplat-cli export   <sheet.json>... --to <name>[,<name>]... [-o <dir>]
                          (writes the files that Phaser, PixiJS, Godot, GameMaker,
                           RPG Maker and Tiled read; see docs/export.md)
  voxelsplat-cli match    <image.png>... [-o <game.json>] [--colours N] [--colors N] [--tile N]
                          (reads the palette, pixel size and outline colour of a game's art
                           and writes a starting profile; without -o it prints the profile;
                           see docs/match.md)
  voxelsplat-cli <scene.json>            (same as validate)";

fn load(path: &str) -> Result<Scene, String> {
    let input = fs::read_to_string(path).map_err(|e| format!("could not read {path}: {e}"))?;
    let scene: Scene =
        serde_json::from_str(&input).map_err(|e| format!("invalid scene {path}: {e}"))?;
    scene
        .validate()
        .map_err(|e| format!("invalid scene {path}: {e}"))?;
    Ok(scene)
}

#[derive(Default)]
struct Options {
    positional: Vec<String>,
    output: Option<String>,
    json: Option<String>,
    passes: Option<String>,
    scale: Option<u32>,
    columns: Option<u32>,
    threads: Option<usize>,
    iterations: Option<usize>,
    layout: SheetOptions,
}

fn number<T: std::str::FromStr>(flag: &str, value: Option<&String>) -> Result<T, String> {
    value
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| format!("{flag} needs a numeric value"))
}

/// Two numbers joined by `separator`, such as `64x96` or `32,80`.
fn pair<T: std::str::FromStr>(
    flag: &str,
    separator: char,
    value: Option<&String>,
) -> Result<[T; 2], String> {
    let bad = || format!("{flag} needs two numbers joined by {separator:?}");
    let (a, b) = value
        .and_then(|v| v.split_once(separator))
        .ok_or_else(bad)?;
    Ok([a.parse().map_err(|_| bad())?, b.parse().map_err(|_| bad())?])
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut o = Options::default();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "-o" | "--output" => o.output = Some(it.next().ok_or("-o needs a path")?.clone()),
            "--json" => o.json = Some(it.next().ok_or("--json needs a path")?.clone()),
            "--passes" => o.passes = Some(it.next().ok_or("--passes needs a prefix")?.clone()),
            "--scale" => {
                let v: u32 = number("--scale", it.next())?;
                if !(1..=64).contains(&v) {
                    return Err("--scale must be in 1..=64".into());
                }
                o.scale = Some(v);
            }
            "--columns" => o.columns = Some(number("--columns", it.next())?),
            "--threads" => o.threads = Some(number("--threads", it.next())?),
            "--iterations" => o.iterations = Some(number("--iterations", it.next())?),
            "--max-size" => o.layout.max_size = Some(number("--max-size", it.next())?),
            "--cell" => o.layout.cell = Some(pair("--cell", 'x', it.next())?),
            "--anchor" => o.layout.anchor = Some(pair("--anchor", ',', it.next())?),
            "--spacing" => o.layout.spacing = number("--spacing", it.next())?,
            "--extrude" => o.layout.extrude = number("--extrude", it.next())?,
            "--power-of-two" => o.layout.power_of_two = true,
            flag if flag.starts_with('-') => {
                return Err(format!("unknown argument {flag:?}\n{USAGE}"));
            }
            _ => o.positional.push(arg.clone()),
        }
    }
    Ok(o)
}

fn write_png(path: &str, image: &voxelsplat_core::render::Image, scale: u32) -> Result<(), String> {
    let image = image.scaled(scale).map_err(|e| e.to_string())?;
    let bytes = png_io::encode(&image).map_err(|e| e.to_string())?;
    fs::write(path, bytes).map_err(|e| format!("could not write {path}: {e}"))
}

fn run(args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("--version" | "-V") => {
            println!("voxelsplat-cli {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Some("--help" | "-h" | "help") => {
            println!("{USAGE}");
            return Ok(());
        }
        _ => {}
    }
    if let Some(command) = args.first().filter(|c| model_cmd::handles(c)) {
        return model_cmd::run(command, &args[1..]);
    }
    if args.first().is_some_and(|c| build_cmd::handles(c)) {
        return build_cmd::run(&args[1..]);
    }
    if args.first().is_some_and(|c| export_cmd::handles(c)) {
        return export_cmd::run(&args[1..]);
    }
    if args.first().is_some_and(|c| match_cmd::handles(c)) {
        return match_cmd::run(&args[1..]);
    }
    let (command, rest) = match args.first().map(String::as_str) {
        Some("validate" | "inspect" | "render" | "sheet" | "bench") => {
            (args[0].as_str(), &args[1..])
        }
        Some(_) => ("validate", args),
        None => return Err(USAGE.to_owned()),
    };
    let opts = parse(rest)?;
    let first = opts.positional.first().ok_or(USAGE)?;

    if command == "sheet" {
        let mut scenes = Vec::new();
        let mut settings = None;
        for path in &opts.positional {
            let scene = load(path)?;
            settings.get_or_insert_with(|| scene.render_settings());
            scenes.push(build_voxel_scene(&scene).map_err(|e| format!("{path}: {e}"))?);
        }
        let out = opts.output.ok_or("sheet needs -o <sheet.png>")?;
        let (settings, threads) = (settings.unwrap(), opts.threads.unwrap_or(0));
        opts.layout.validate()?;
        // `--columns` frames to a line; the size limit may wrap a line further.
        let columns = opts.columns.unwrap_or(scenes.len() as u32).max(1) as usize;
        let lines: Vec<usize> = (0..scenes.len())
            .step_by(columns)
            .map(|start| (scenes.len() - start).min(columns))
            .collect();
        let scale = opts.scale.unwrap_or(1);
        let pack = |frames: &[Frame]| {
            pack_lines(frames, &lines, &opts.layout, scale).map_err(|e| e.to_string())
        };
        let frames = match &opts.passes {
            None => render_frames(&scenes, &settings, threads).map_err(|e| e.to_string())?,
            Some(prefix) => {
                let passes =
                    render_pass_frames(&scenes, &settings, threads).map_err(|e| e.to_string())?;
                type Pick = fn(&voxelsplat_core::render::Passes) -> &voxelsplat_core::render::Image;
                let picks: [(&str, Pick); 5] = [
                    ("normal", |p| &p.normal),
                    ("depth", |p| &p.depth),
                    ("id", |p| &p.part_id),
                    ("emission", |p| &p.emission),
                    ("specular", |p| &p.specular),
                ];
                for (name, pick) in picks {
                    let frames: Vec<Frame> = passes
                        .iter()
                        .map(|p| Frame {
                            image: pick(p).clone(),
                            origin: p.origin,
                        })
                        .collect();
                    write_png(&format!("{prefix}_{name}.png"), &pack(&frames)?.image, 1)?;
                }
                passes
                    .into_iter()
                    .map(|p| Frame {
                        image: p.color,
                        origin: p.origin,
                    })
                    .collect()
            }
        };
        let sheet = pack(&frames)?;
        write_png(&out, &sheet.image, 1)?;
        let meta = json!({
            "margin": sheet.margin,
            "spacing": sheet.spacing,
            "image": { "width": sheet.image.width, "height": sheet.image.height },
            "scale": scale,
            "cell": { "width": sheet.cell_width, "height": sheet.cell_height },
            "origin": { "x": sheet.origin[0], "y": sheet.origin[1] },
            "columns": sheet.columns,
            "frames": sheet.frames.iter().map(|f| json!({
                "index": f.index, "source": opts.positional[f.index],
                "x": f.x, "y": f.y,
                "width": f.width, "height": f.height,
            })).collect::<Vec<_>>(),
        });
        let sidecar = format!("{}.json", out.strip_suffix(".png").unwrap_or(&out));
        fs::write(&sidecar, serde_json::to_string_pretty(&meta).unwrap())
            .map_err(|e| format!("could not write {sidecar}: {e}"))?;
        println!("wrote {out} and {sidecar} ({} frame(s))", frames.len());
        return Ok(());
    }

    let scene = load(first)?;
    match command {
        "validate" => println!(
            "valid VoxelSplat {} scene: {} part(s), {} unit voxel size",
            scene.format_version,
            scene.parts.len(),
            scene.grid.voxel_size
        ),
        "inspect" => {
            let built = build_voxel_scene(&scene).map_err(|e| e.to_string())?;
            for part in &built.parts {
                println!(
                    "{:<12} role={:<10} exposed_cells={:<6} filled={} fell_back={} open_edges={} non_manifold_edges={} warnings(degenerate={}, loose={}, inconsistent={})",
                    part.id,
                    part.role,
                    part.cells.len(),
                    part.filled,
                    part.fell_back,
                    part.report.open_edges,
                    part.report.non_manifold_edges,
                    part.report.degenerate_triangles,
                    part.report.loose_vertices,
                    part.report.inconsistent_edges,
                );
            }
        }
        "bench" => bench(&scene, &opts)?,
        _ => {
            let out = opts.output.ok_or("render needs -o <out.png>")?;
            let built = build_voxel_scene(&scene).map_err(|e| e.to_string())?;
            let passes =
                render_passes(&built, &scene.render_settings()).map_err(|e| e.to_string())?;
            let scale = opts.scale.unwrap_or(1);
            if let Some(prefix) = &opts.passes {
                for (name, image) in [
                    ("normal", &passes.normal),
                    ("depth", &passes.depth),
                    ("id", &passes.part_id),
                    ("emission", &passes.emission),
                    ("specular", &passes.specular),
                ] {
                    write_png(&format!("{prefix}_{name}.png"), image, scale)?;
                }
            }
            write_png(&out, &passes.color, scale)?;
            let (width, height) = (passes.color.width * scale, passes.color.height * scale);
            if let Some(path) = opts.json {
                let meta = json!({
                    "image": { "width": width, "height": height },
                    "scale": scale,
                    "origin": {
                        "x": passes.origin[0] * scale as i32,
                        "y": passes.origin[1] * scale as i32,
                    },
                    "parts": built.parts.iter().map(|p| json!({
                        "id": p.id, "role": p.role, "strike": p.strike,
                        "exposed_cells": p.cells.len(),
                        "filled": p.filled, "fell_back": p.fell_back,
                        "topology": {
                            "open_edges": p.report.open_edges,
                            "non_manifold_edges": p.report.non_manifold_edges,
                            "degenerate_triangles": p.report.degenerate_triangles,
                            "loose_vertices": p.report.loose_vertices,
                            "inconsistent_edges": p.report.inconsistent_edges,
                        },
                    })).collect::<Vec<_>>(),
                });
                fs::write(&path, serde_json::to_string_pretty(&meta).unwrap())
                    .map_err(|e| format!("could not write {path}: {e}"))?;
            }
            println!("wrote {out} ({width}x{height})");
        }
    }
    Ok(())
}

fn bench(scene: &Scene, opts: &Options) -> Result<(), String> {
    let iterations = opts.iterations.unwrap_or(20).max(1);
    let triangles: usize = scene.parts.iter().map(|p| p.mesh.triangles.len() / 3).sum();
    let settings = scene.render_settings();

    let mut build_ms = Vec::new();
    let mut render_ms = Vec::new();
    let mut built: Option<VoxelScene> = None;
    for _ in 0..iterations {
        let t = Instant::now();
        let b = build_voxel_scene(scene).map_err(|e| e.to_string())?;
        build_ms.push(t.elapsed().as_secs_f64() * 1e3);
        let t = Instant::now();
        let image = render(&b, &settings).map_err(|e| e.to_string())?;
        render_ms.push(t.elapsed().as_secs_f64() * 1e3);
        std::hint::black_box(image);
        built = Some(b);
    }
    let built = built.unwrap();
    let cells: usize = built.parts.iter().map(|p| p.cells.len()).sum();

    let frames = vec![built; 32];
    let threads = opts.threads.unwrap_or(0);
    let t = Instant::now();
    let serial = render_frames(&frames, &settings, 1).map_err(|e| e.to_string())?;
    let serial_ms = t.elapsed().as_secs_f64() * 1e3;
    let t = Instant::now();
    let parallel = render_frames(&frames, &settings, threads).map_err(|e| e.to_string())?;
    let parallel_ms = t.elapsed().as_secs_f64() * 1e3;
    if serial != parallel {
        return Err("parallel output differs from serial output".into());
    }

    let median = |v: &mut Vec<f64>| {
        v.sort_by(|a, b| a.total_cmp(b));
        v[v.len() / 2]
    };
    println!("triangles={triangles} exposed_cells={cells} iterations={iterations}");
    println!("voxelize median: {:.3} ms", median(&mut build_ms));
    println!("render   median: {:.3} ms", median(&mut render_ms));
    println!(
        "32 frames: serial {serial_ms:.2} ms, parallel({}) {parallel_ms:.2} ms, speedup {:.2}x, outputs identical",
        if threads == 0 {
            "auto".to_owned()
        } else {
            threads.to_string()
        },
        serial_ms / parallel_ms
    );
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
