// File names and the JSON sidecar of a rendered sprite sheet.
//
// The sidecar keeps the Blender extension's fields (`frame_count`, `frame_size`,
// `origin`, `fps`, `grid`, `frame_offsets`), so code that reads those sheets reads
// these, and adds the rows of a sheet with several views.

import { stableId } from "./sampler.js";

/** Suffixes of the pass sheets, as the CLI and Blender name them. */
export const PASS_SUFFIX = { color: "", normal: "_normal", depth: "_depth", part_id: "_id", emission: "_emission", specular: "_specular" };

export function baseName(model, clip) {
  return [stableId(model), clip ? stableId(clip) : "still"].join("_");
}

/**
 * The sidecar of a sheet. `sheet` is the colour sheet's layout from the packer, `views`
 * the camera of each row, `names` the name of each row's angle, if any, and `times`
 * the frame times in seconds.
 */
export function sidecar({ base, model, clip, sheet, scale, fps, times, loop, views, names, grid, size, passes, normalSpace, version }) {
  const frameCount = times.length;
  const roundedTimes = times.map((t) => Math.round(t * 1e6) / 1e6);
  // The packed sheet is at its final scale, so every number is written as it is.
  const offsets = sheet.frames.map((f, i) => ({ x: f.x - sheet.cells[i].x, y: f.y - sheet.cells[i].y }));
  const files = { color: `${base}.png` };
  for (const pass of passes) files[pass] = `${base}${PASS_SUFFIX[pass]}.png`;
  return {
    format: 2,
    generator: `voxelsplat-web ${version}`,
    model,
    animation: clip ?? null,
    files,
    ...(passes.includes("normal") ? { normal_space: normalSpace ?? "world" } : {}),
    image_size: [sheet.width, sheet.height],
    frame_size: [sheet.cellWidth, sheet.cellHeight],
    origin: [sheet.origin[0], sheet.origin[1]],
    columns: sheet.columns,
    margin: sheet.margin,
    spacing: sheet.spacing,
    clips: [{ name: clip ?? "still", first: 0, frame_count: frameCount, fps, loop, times: roundedTimes }],
    frames: sheet.cells.map((c) => ({ x: c.x, y: c.y })),
    frame_count: frameCount,
    fps,
    loop,
    times: roundedTimes,
    rows: views.map((view, row) => ({
      row,
      ...(names?.[row] ? { name: names[row] } : {}),
      camera: view.camera.kind,
      rotation_steps: view.camera.rotation_steps,
      ...(view.camera.turn ? { turn: view.camera.turn } : {}),
    })),
    scale,
    size_tiles: size.map((v) => Math.round(v * 1000) / 1000),
    grid,
    frame_offsets: offsets,
  };
}

export const sidecarText = (data) => `${JSON.stringify(data, null, 2)}\n`;

/** Path of a frame scene in the scene-file archive: one folder per view (row). */
export const scenePath = (row, frame) => `scenes/view${row}/frame${String(frame).padStart(3, "0")}.json`;

/** A note for the scene-file archive saying how to render it again with the CLI. */
export function cliNote({ base, rows, columns, scale, passes, layout = {} }) {
  const flags = [];
  if (layout.max_size) flags.push(`--max-size ${layout.max_size}`);
  if (layout.cell) flags.push(`--cell ${layout.cell[0]}x${layout.cell[1]}`);
  if (layout.anchor) flags.push(`--anchor ${layout.anchor[0]},${layout.anchor[1]}`);
  if (layout.spacing) flags.push(`--spacing ${layout.spacing}`);
  if (layout.extrude) flags.push(`--extrude ${layout.extrude}`);
  if (layout.power_of_two) flags.push("--power-of-two");
  const extra = flags.length ? ` ${flags.join(" ")}` : "";
  const command = (row, out) => `voxelsplat-cli sheet scenes/view${row}/*.json -o ${out}.png --columns ${columns}` +
    ` --scale ${scale}${extra}${passes ? ` --passes ${out}` : ""}`;
  const lines = [
    `These are the frame scenes of ${base}.png in voxelsplat's scene format,`,
    "one file per frame, with a folder for each view (sheet row). The command-line",
    "renderer turns them back into sprites:",
    "",
  ];
  if (rows === 1) {
    lines.push(`    ${command(0, base)}`, "", "which writes the same sheet, byte for byte.");
  } else {
    for (let row = 0; row < rows; row++) lines.push(`    ${command(row, `${base}_view${row}`)}`);
    lines.push("", "Each command writes one row of the sheet as a sheet of its own, with the same frames;",
      "its cells are sized for that view alone, where the combined sheet's cells fit every view.");
  }
  lines.push("", "(From a checkout of the repository, run the CLI as `cargo run --release -p voxelsplat-cli --`.)", "");
  return lines.join("\n");
}
