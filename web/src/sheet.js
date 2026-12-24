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
export function sidecar({ base, model, clip, sheet, scale, fps, times, loop, views, names, grid, size, passes, version }) {
  const frameCount = times.length;
  const s = scale;
  const offsets = sheet.frames.map((f, i) => {
    const column = i % sheet.columns;
    const row = Math.floor(i / sheet.columns);
    return { x: (f.x - column * sheet.cellWidth) * s, y: (f.y - row * sheet.cellHeight) * s };
  });
  const files = { color: `${base}.png` };
  for (const pass of passes) files[pass] = `${base}${PASS_SUFFIX[pass]}.png`;
  return {
    generator: `voxelsplat-web ${version}`,
    model,
    animation: clip ?? null,
    frame_count: frameCount,
    frame_size: [sheet.cellWidth * s, sheet.cellHeight * s],
    origin: [sheet.origin[0] * s, sheet.origin[1] * s],
    fps,
    loop,
    times: times.map((t) => Math.round(t * 1e6) / 1e6),
    columns: sheet.columns,
    rows: views.map((view, row) => ({
      row,
      ...(names?.[row] ? { name: names[row] } : {}),
      camera: view.camera.kind,
      rotation_steps: view.camera.rotation_steps,
      ...(view.camera.turn ? { turn: view.camera.turn } : {}),
    })),
    image_size: [sheet.width * s, sheet.height * s],
    scale,
    size_tiles: size.map((v) => Math.round(v * 1000) / 1000),
    grid,
    frame_offsets: offsets,
    files,
  };
}

export const sidecarText = (data) => `${JSON.stringify(data, null, 2)}\n`;

/** Path of a frame scene in the scene-file archive: one folder per view (row). */
export const scenePath = (row, frame) => `scenes/view${row}/frame${String(frame).padStart(3, "0")}.json`;

/** A note for the scene-file archive saying how to render it again with the CLI. */
export function cliNote({ base, rows, columns, scale, passes }) {
  const command = (row, out) => `voxelsplat-cli sheet scenes/view${row}/*.json -o ${out}.png --columns ${columns}` +
    ` --scale ${scale}${passes ? ` --passes ${out}` : ""}`;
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
