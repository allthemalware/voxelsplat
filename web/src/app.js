// The page: choose a model, adjust the settings, preview a frame, render the sheet and
// download it. Models are read and rendered here, in the browser.

import { fromHex, toHex } from "./colours.js";
import { Engine } from "./engine.js";
import { ACCEPT, loadModel, readPixels } from "./model.js";
import { LocalPool, Pool } from "./pool.js";
import { AbortError, colourRole, Project } from "./project.js";
import { FACINGS } from "./sampler.js";
import { ANGLE_SETS, ANGLES, ASCII_RAMPS, AXIS_PATTERNS, LIGHTINGS, LOOK_PATTERNS, TILT_VIEWS, angleSettings } from "./scene.js";
import { baseName, cliNote, PASS_SUFFIX, scenePath, sidecar, sidecarText } from "./sheet.js";
import { Viewer } from "./viewer.js";
import { zip } from "./zip.js";

const $ = (id) => document.getElementById(id);
const WASM_URL = new URL("../voxelsplat.wasm", import.meta.url);
const WORKER_URL = new URL("./worker.js", import.meta.url);
const DECODER_PATH = new URL("../vendor/three/examples/jsm/libs/draco/", import.meta.url).href;
const ROLE_CHOICES = [["", "Own colour"], ["emissive", "Glows"], ["style", "Style halo"]];

const app = {
  pool: null,
  project: null,
  prepared: null,
  prepareKey: null,
  sheet: null,
  shown: null,
  task: null,
  timer: 0,
  playing: false,
  voxels: 16,
  urls: [],
  lock: [],
  lockName: "",
  engine: null,
};

// ---------------------------------------------------------------------------- status

function setStatus(status) {
  document.body.dataset.status = status;
}

function message(text, kind = "info") {
  const div = document.createElement("div");
  div.className = `message ${kind}`;
  div.textContent = text;
  $("messages").append(div);
}

function clearMessages() {
  $("messages").replaceChildren();
}

function progress(done, total) {
  const bar = $("progress");
  bar.hidden = total === 0;
  bar.max = Math.max(1, total);
  bar.value = done;
}

/** Runs one task at a time; starting another cancels the one running. */
async function exclusive(fn) {
  app.task?.controller.abort();
  const previous = app.task?.promise ?? Promise.resolve();
  const controller = new AbortController();
  const promise = previous.catch(() => {}).then(() => {
    if (controller.signal.aborted) throw new AbortError();
    return fn(controller.signal);
  });
  app.task = { controller, promise };
  try {
    return await promise;
  } catch (error) {
    if (error instanceof AbortError) return undefined;
    throw error;
  } finally {
    if (app.task?.promise === promise) app.task = null;
  }
}

// -------------------------------------------------------------------------- settings

const int = (id, min, max, fallback) => {
  const value = Math.round(Number($(id).value));
  return Number.isFinite(value) ? Math.min(max, Math.max(min, value)) : fallback;
};
const num = (id, min, max, fallback) => {
  const value = Number($(id).value);
  return Number.isFinite(value) && $(id).value !== "" ? Math.min(max, Math.max(min, value)) : fallback;
};
const on = (id) => $(id).checked;

function readSettings() {
  const swatches = [...$("swatches").children];
  return {
    clip: $("clip").value,
    fps: int("fps", 1, 60, 12),
    loop: on("loop"),
    inPlace: on("in-place"),
    facing: $("facing").value,
    size: num("size", 0.25, 64, 3),
    fitBy: $("fit-by").value,
    voxels: int("voxels", 1, 256, 16),
    seed: int("seed", 0, 4294967295, 0),
    topology: $("topology").value,
    colourCount: int("colour-count", 1, 32, 8),
    names: swatches.map((li, i) => li.querySelector("select").value || colourRole(i)),
    colours: swatches.map((li) => fromHex(li.querySelector("input").value)),
    ...readColourLooks(swatches),
    separation: {
      by: $("separation").value,
      colour: fromHex($("separation-colour").value),
      px: int("separation-px", 1, 16, 1),
    },
    angles: checkedAngles(),
    tiltView: $("tilt-view").value,
    sort: on("sort") ? "splat" : "part",
    lockColours: app.lock,
    lockDither: on("lock-dither"),
    tilePx: int("tile-px", 1, 4096, 32),
    splatPx: int("splat-px", 1, 64, 2),
    paddingPx: int("padding", 0, 64, 2),
    outline: on("outline"),
    outlineColour: fromHex($("outline-colour").value),
    outlinePx: int("outline-px", 0, 64, 0),
    lighting: $("lighting").value,
    lightSteps: int("light-steps", 0, 64, 0),
    speckle: $("speckle").value,
    ascii: on("ascii"),
    asciiRamp: $("ascii-ramp").value,
    asciiCell: int("ascii-cell", 1, 64, 4),
    asciiDither: on("ascii-dither"),
    asciiBackground: on("ascii-background"),
    passes: on("passes"),
    normalSpace: $("normal-space").value,
    scale: int("scale", 1, 64, 1),
  };
}

/**
 * The per-colour looks, surfaces and outlines, by role name. As with the palette, the
 * first colour of a role decides it.
 */
function readColourLooks(swatches) {
  const colourLooks = {};
  const surfaces = {};
  const outlines = {};
  swatches.forEach((li, i) => {
    const role = li.querySelector("select").value || colourRole(i);
    if (role in colourLooks) return;
    const field = (name) => li.querySelector(`[data-field="${name}"]`);
    const number = (name, min, max, fallback) => {
      const input = field(name);
      const value = Number(input.value);
      return Number.isFinite(value) && input.value !== "" ? Math.min(max, Math.max(min, value)) : fallback;
    };
    colourLooks[role] = {
      pattern: field("look").value,
      seed: Math.round(number("seed", 0, 4294967295, 0)),
      axis: field("axis").value,
    };
    surfaces[role] = { metallic: number("metallic", 0, 1, 0), roughness: number("roughness", 0, 1, 1) };
    outlines[role] = {
      mode: field("outline-mode").value,
      colour: fromHex(field("outline-colour").value),
      px: Math.round(number("outline-px", 1, 64, 1)),
    };
  });
  return { colourLooks, surfaces, outlines };
}

/** The ids of the ticked angles, in the order of ANGLES; the first if none is. */
function checkedAngles() {
  const ids = ANGLES.filter((a) => $(`angle-${a.id}`)?.checked).map((a) => a.id);
  return ids.length ? ids : [ANGLES[0].id];
}

const angleOf = (id) => ANGLES.find((a) => a.id === id) ?? ANGLES[0];

function clipOf(s) {
  return s.clip === "" ? null : app.project.clips[Number(s.clip)] ?? null;
}

function timesOf(s) {
  return app.project.rig.frameTimes(clipOf(s), { fps: s.fps, loop: s.loop });
}

function viewsOf(s) {
  const palette = {};
  s.names.forEach((name, i) => {
    if (!(name in palette)) palette[name] = s.colours[i];
  });
  return s.angles.map((id) => {
    const angle = angleOf(id);
    return angleSettings(s, palette, angle);
  });
}

async function ensurePrepared(s) {
  const key = JSON.stringify([s.facing, s.size, s.fitBy, s.voxels, s.seed, s.topology, s.colourCount, s.names]);
  if (app.prepared && app.prepared.project === app.project && app.prepareKey === key) return app.prepared;
  app.prepared = {
    ...app.project.prepare({
      facing: s.facing,
      size: s.size,
      fitBy: s.fitBy,
      voxelSize: 1 / s.voxels,
      seed: s.seed,
      topology: s.topology,
      colourCount: s.colourCount,
      names: s.names,
    }),
    project: app.project,
  };
  app.prepareKey = key;
  // Meshes of the previous shape are no longer needed.
  await app.pool.reset();
  return app.prepared;
}

// ----------------------------------------------------------------------------- hints

const plural = (n, word) => `${n} ${word}${n === 1 ? "" : "s"}`;
const millions = (n) => `${(n / 1e6).toFixed(1)} million`;
const pixelText = (n) => (Number.isInteger(n) ? String(n) : n.toFixed(2).replace(/\.?0+$/, ""));

/** How many pixels a voxel and a splat cover, and a way to match them. */
function showPixelInfo(s) {
  const voxel = s.tilePx / s.voxels;
  const matched = s.voxels * s.splatPx;
  let text = `Each voxel is ${pixelText(voxel)} px across, each splat ${s.splatPx} px.`;
  if (voxel < s.splatPx) text += " Splats overlap, so fine detail merges.";
  else if (voxel > s.splatPx) text += " Splats may leave gaps.";
  $("pixel-text").textContent = text;
  const button = $("match-tile");
  button.hidden = voxel === s.splatPx || matched > 4096;
  button.textContent = `Use ${matched} tile px`;
}

/** The voxel grid the model spans at rest, against the most one part may span. */
function showGridInfo(s, prepared) {
  // The voxelizer adds a few cells of margin around each part.
  const axes = prepared.fit.size.map((v) => Math.ceil(v * s.voxels) + 3);
  const cells = axes.reduce((a, b) => a * b, 1);
  const limit = app.pool.info.max_cells;
  const over = Boolean(limit) && cells > limit;
  $("grid-info").textContent = `The model spans about ${axes.join(" × ")} voxels.` +
    (over ? ` That is ${millions(cells)} cells, and one part may span at most ${millions(limit)} here: ` +
      "if a large part fails, lower Voxels per tile or Size." : "");
  $("grid-info").classList.toggle("warning", over);
}

/**
 * The sheet's size from one previewed frame at every angle, against the largest image
 * the renderer makes. Like the renderer's packing, cells line up on the scene origin.
 */
function showSheetEstimate(s, cells, frames) {
  const rows = s.angles.length;
  const span = (axis, size) => Math.max(...cells.map((c) => c.origin[axis])) +
    Math.max(...cells.map((c) => size(c) - c.origin[axis]));
  const [w, h] = [span(0, (c) => c.width) * frames, span(1, (c) => c.height) * rows];
  const [sw, sh] = [w * s.scale, h * s.scale];
  const { max_image_side: side, max_image_pixels: pixels } = app.pool.info;
  const over = Boolean(side) && (Math.max(sw, sh) > side || sw * sh > pixels);
  $("sheet-estimate").textContent = `The sheet will be about ${w} × ${h} px` +
    (s.scale > 1 ? `, ${sw} × ${sh} px at scale ${s.scale}` : "") +
    ` (${plural(frames, "frame")} × ${plural(rows, "row")}).` +
    (over ? ` That is over the limit of ${side} px a side or ${millions(pixels)} pixels: ` +
      "lower Tile px, Splat px, Padding or Scale, the fps, or the number of angles." : "");
  $("sheet-estimate").classList.toggle("warning", over);
}

/** Keeps Tile px matched to the voxels when it was: one splat per voxel. */
function followVoxels() {
  const voxels = int("voxels", 1, 256, 16);
  const splat = int("splat-px", 1, 64, 2);
  if (int("tile-px", 1, 4096, 32) === app.voxels * splat && voxels * splat <= 4096) $("tile-px").value = String(voxels * splat);
  app.voxels = voxels;
}

// --------------------------------------------------------------------------- preview

function imageCanvas(width, height, rgba) {
  const canvas = new OffscreenCanvas(Math.max(1, width), Math.max(1, height));
  if (width && height) canvas.getContext("2d").putImageData(new ImageData(new Uint8ClampedArray(rgba), width, height), 0, 0);
  return canvas;
}

function paint() {
  const canvas = $("preview");
  const shown = app.shown;
  if (!shown) return;
  const zoom = Number($("zoom").value);
  const { source, sx, sy, width, height } = shown;
  canvas.width = Math.max(1, width * zoom);
  canvas.height = Math.max(1, height * zoom);
  const context = canvas.getContext("2d");
  context.imageSmoothingEnabled = false;
  context.clearRect(0, 0, canvas.width, canvas.height);
  context.drawImage(source, sx, sy, width, height, 0, 0, width * zoom, height * zoom);
  $("preview-empty").hidden = true;
}

function showCell(cell) {
  app.shown = { source: imageCanvas(cell.width, cell.height, cell.images[0]), sx: 0, sy: 0, width: cell.width, height: cell.height };
  paint();
}

function showSheetFrame() {
  const { colour, canvas, times } = app.sheet;
  const frame = Math.min(int("frame", 0, times.length - 1, 0), times.length - 1);
  const row = Math.min(int("row", 0, ANGLES.length - 1, 0), app.sheet.views.length - 1);
  app.shown = {
    source: canvas,
    sx: frame * colour.sheet.cellWidth,
    sy: row * colour.sheet.cellHeight,
    width: colour.sheet.cellWidth,
    height: colour.sheet.cellHeight,
  };
  $("frame-out").value = `${frame + 1} / ${times.length}`;
  paint();
  // Keep the 3D view on the same pose.
  app.project.rig.pose(app.sheet.clip, times[frame], { inPlace: app.sheet.s.inPlace });
  app.viewer.show(app.project.rig.root, app.sheet.prepared.fit, app.sheet.views[row].camera);
}

function sheetCurrent(s) {
  return app.sheet && app.sheet.key === JSON.stringify(s) && app.sheet.project === app.project;
}

function updateScrub(s) {
  const { times } = timesOf(s);
  const frame = $("frame");
  frame.max = String(times.length - 1);
  frame.disabled = times.length < 2;
  if (Number(frame.value) > times.length - 1) frame.value = "0";
  $("frame-out").value = `${Number(frame.value) + 1} / ${times.length}`;
  const row = $("row");
  const names = s.angles.map((id) => angleOf(id).name);
  if (row.dataset.angles !== s.angles.join()) {
    // Stay on the same angle when others are ticked or unticked.
    const shown = row.dataset.angles?.split(",")[Number(row.value)];
    row.replaceChildren(...names.map((name, i) => new Option(name, String(i))));
    row.value = String(Math.max(0, s.angles.indexOf(shown)));
    row.dataset.angles = s.angles.join();
  }
  row.disabled = names.length < 2;
  const flat = s.angles.some((id) => !["iso", "tilt"].includes(angleOf(id).kind));
  $("angle-info").textContent = `${names.length} angle${names.length === 1 ? "" : "s"}, a sheet row each.` +
    (flat && s.lighting === "faces" ? " Face shading only shades the isometric angles: pick a light to shade the flat ones." : "");
  const clip = clipOf(s);
  const fps = timesOf(s).fps;
  const capped = clip && Math.round(clip.duration * s.fps) > times.length + (s.loop ? 0 : -1) ? " (the most a sheet holds)" : "";
  $("frame-info").textContent = clip
    ? `${times.length} frame${times.length === 1 ? "" : "s"}${capped} of ${clip.duration.toFixed(2)} s, at ${fps.toFixed(2)} fps.`
    : "One frame of the rest pose.";
}

function schedulePreview() {
  clearTimeout(app.timer);
  app.timer = setTimeout(() => preview().catch(fail), 120);
}

async function preview() {
  if (!app.project) return;
  const s = readSettings();
  updateScrub(s);
  const current = sheetCurrent(s);
  $("play").disabled = !current;
  if (current) {
    showSheetFrame();
    return;
  }
  stopPlaying();
  const { times } = timesOf(s);
  const frame = Math.min(Number($("frame").value), times.length - 1);
  const row = Math.min(Number($("row").value), viewsOf(s).length - 1);
  setStatus("previewing");
  await exclusive(async (signal) => {
    const prepared = await ensurePrepared(s);
    showGridInfo(s, prepared);
    // Every angle, so the estimate sees the widest and tallest of them; the voxels are
    // built once for all.
    const views = viewsOf(s);
    const view = views[row];
    const { cells } = await app.project.render(app.pool, prepared, {
      clip: clipOf(s), times: [times[frame]], inPlace: s.inPlace, views, signal,
    });
    showCell(cells[row]);
    showSheetEstimate(s, cells, times.length);
    $("preview-note").textContent = "one frame · render the sheet to play it";
    app.viewer.show(app.project.rig.root, prepared.fit, view.camera);
    setStatus("ready");
  });
}

function stopPlaying() {
  app.playing = false;
  $("play").textContent = "▸ Play";
  $("play").setAttribute("aria-pressed", "false");
}

function play() {
  if (app.playing) {
    stopPlaying();
    return;
  }
  if (!app.sheet) return;
  app.playing = true;
  $("play").textContent = "❚❚ Pause";
  $("play").setAttribute("aria-pressed", "true");
  const { times, fps } = app.sheet;
  let last = performance.now();
  const tick = (now) => {
    if (!app.playing || !app.sheet) return;
    if (now - last >= 1000 / fps) {
      last = now;
      const frame = $("frame");
      frame.value = String((Number(frame.value) + 1) % times.length);
      showSheetFrame();
    }
    requestAnimationFrame(tick);
  };
  requestAnimationFrame(tick);
}

// ----------------------------------------------------------------------------- sheet

function release() {
  app.urls.forEach((url) => URL.revokeObjectURL(url));
  app.urls = [];
}

function link(name, bytes, type, label, primary = false) {
  const url = URL.createObjectURL(new Blob([bytes], { type }));
  app.urls.push(url);
  const a = document.createElement("a");
  a.href = url;
  a.download = name;
  a.textContent = label;
  if (primary) a.className = "primary";
  return a;
}

async function renderSheet() {
  if (!app.project) return;
  // A preview queued by the last change would cancel this render.
  clearTimeout(app.timer);
  const s = readSettings();
  const key = JSON.stringify(s);
  stopPlaying();
  clearMessages();
  setStatus("rendering");
  $("render").disabled = true;
  $("cancel").hidden = false;
  const started = performance.now();
  try {
    const finished = await exclusive(async (signal) => {
      const prepared = await ensurePrepared(s);
      const views = viewsOf(s);
      const clip = clipOf(s);
      const { times, fps } = timesOf(s);
      progress(0, 1);
      const result = await app.project.render(app.pool, prepared, {
        clip, times, inPlace: s.inPlace, views, passes: s.passes, signal,
        onProgress: (done, total) => progress(done, total + 1),
      });
      const sheets = await app.project.pack(app.pool, result.cells, { columns: times.length, scale: s.scale });
      if (signal.aborted) throw new AbortError();
      const colour = sheets[0];
      const canvas = imageCanvas(colour.sheet.width, colour.sheet.height, colour.sheet.rgba);
      app.sheet = {
        key, project: app.project, s, prepared, views, times, fps, clip, frames: result.frames, sheets, colour, canvas,
        seconds: (performance.now() - started) / 1000,
      };
      return true;
    });
    if (!finished) {
      setStatus("ready");
      return;
    }
    showResults();
    updateScrub(s);
    $("play").disabled = false;
    $("preview-note").textContent = "";
    showSheetFrame();
    if (app.sheet.times.length > 1) play();
    setStatus("rendered");
  } catch (error) {
    fail(error);
  } finally {
    $("render").disabled = !app.project;
    $("cancel").hidden = true;
    progress(0, 0);
  }
}

function showResults() {
  release();
  const { s, sheets, colour, times, views, clip, fps, prepared, seconds } = app.sheet;
  const base = baseName(app.project.name, clip?.name);
  const passes = sheets.slice(1).map((sheet) => sheet.pass);
  const data = sidecar({
    base,
    model: app.project.name,
    clip: clip?.name,
    sheet: colour.sheet,
    scale: s.scale,
    fps: Math.round(fps * 1e6) / 1e6,
    times,
    loop: Boolean(clip) && s.loop,
    views,
    names: s.angles,
    grid: { origin: [0, 0, 0], voxel_size: 1 / s.voxels, seed: s.seed, topology_mode: s.topology },
    size: prepared.fit.size,
    passes,
    version: app.pool.info.version,
  });
  const json = sidecarText(data);
  const files = sheets.map((sheet) => [`${base}${PASS_SUFFIX[sheet.pass]}.png`, sheet.png]);
  files.push([`${base}.json`, json]);

  const downloads = $("downloads");
  downloads.replaceChildren(
    link(`${base}.png`, colour.png, "image/png", `${base}.png`, true),
    ...sheets.slice(1).map((sheet) => link(`${base}${PASS_SUFFIX[sheet.pass]}.png`, sheet.png, "image/png", `${sheet.pass.replace("_", " ")}`)),
    link(`${base}.json`, json, "application/json", `${base}.json`),
    link(`${base}.zip`, zip(files), "application/zip", "Everything (.zip)"),
  );
  const scenes = document.createElement("button");
  scenes.type = "button";
  scenes.textContent = "Scene files for the CLI (.zip)";
  scenes.addEventListener("click", () => {
    const entries = [];
    views.forEach((view, row) => {
      app.sheet.frames.forEach((frame, f) => entries.push([scenePath(row, f), app.project.sceneText(prepared, frame, view)]));
    });
    entries.push(["README.txt", cliNote({ base, rows: views.length, columns: times.length, scale: s.scale, passes: s.passes })]);
    const a = link(`${base}_scenes.zip`, zip(entries), "application/zip", "");
    a.click();
  });
  downloads.append(scenes);

  const w = colour.sheet.cellWidth * s.scale;
  const h = colour.sheet.cellHeight * s.scale;
  $("sheet-info").textContent = `${times.length} frame${times.length === 1 ? "" : "s"} × ${views.length} row${views.length === 1 ? "" : "s"}, ` +
    `cells ${w} × ${h} px, sheet ${colour.sheet.width * s.scale} × ${colour.sheet.height * s.scale} px. ` +
    `Rendered in ${seconds.toFixed(1)} s on ${app.pool.size} thread${app.pool.size === 1 ? "" : "s"}.`;
  $("sheets").replaceChildren(...sheets.map((sheet) => {
    const figure = document.createElement("figure");
    const caption = document.createElement("figcaption");
    caption.textContent = sheet.pass === "color" ? "Colour" : sheet.pass.replace("_", " ");
    const box = document.createElement("div");
    box.className = "sheet-box checker";
    const img = document.createElement("img");
    img.alt = `${caption.textContent} sprite sheet`;
    img.src = downloads.querySelector(`a[download="${base}${PASS_SUFFIX[sheet.pass]}.png"]`).href;
    img.width = sheet.sheet.width * s.scale;
    img.height = sheet.sheet.height * s.scale;
    box.append(img);
    figure.append(caption, box);
    return figure;
  }));
  $("results").hidden = false;
}

// ------------------------------------------------------------------------------ model

// What to change on this page when the renderer refuses a size.
const ADVICE = [
  [/exceeding the limit/, "Here: lower Voxels per tile or Size in tiles."],
  [/over the limit of \d+ per side/, "Here: lower Tile px, Splat px, Padding or Scale, or render fewer frames per second or fewer angles."],
];

function fail(error) {
  console.error(error);
  const text = error?.message ?? String(error);
  const advice = ADVICE.find(([pattern]) => pattern.test(text))?.[1];
  message(advice ? `${text}. ${advice}` : text, "error");
  setStatus("error");
}

/** The disclosure under a palette row: look, surface and outline of that colour. */
function colourDetails(i) {
  const details = document.createElement("details");
  details.className = "colour-more";
  const summary = document.createElement("summary");
  summary.textContent = "Look, surface, outline";
  const body = document.createElement("div");
  body.className = "colour-fields";
  const label = (text, control, title) => {
    const l = document.createElement("label");
    if (title) l.title = title;
    l.append(`${text} `, control);
    return l;
  };
  const make = (tag, field, aria) => {
    const el = document.createElement(tag);
    el.dataset.field = field;
    el.setAttribute("aria-label", `Colour ${i + 1} ${aria}`);
    return el;
  };
  const input = (field, aria, type, attrs) => {
    const el = make("input", field, aria);
    el.type = type;
    Object.assign(el, attrs);
    return el;
  };
  const look = make("select", "look", "look");
  for (const [value, text] of LOOK_PATTERNS) look.append(new Option(text, value));
  const axis = make("select", "axis", "axis");
  for (const [value, text] of [["", "Default"], ["x", "X"], ["y", "Y"], ["z", "Z"]]) axis.append(new Option(text, value));
  const outline = make("select", "outline-mode", "outline");
  for (const [value, text] of [["default", "Default"], ["none", "None"], ["custom", "Custom"]]) outline.append(new Option(text, value));
  body.append(
    label("Look", look, "Flecks pattern for this colour"),
    label("Seed", input("seed", "look seed", "number", { min: 0, max: 4294967295, step: 1, value: "0" })),
    label("Axis", axis, "Direction of grain and strata"),
    label("Metallic", input("metallic", "metallic", "range", { min: 0, max: 1, step: 0.05, value: "0" }),
      "Shades the splat and writes the specular sheet"),
    label("Roughness", input("roughness", "roughness", "range", { min: 0, max: 1, step: 0.05, value: "1" }),
      "1 is matte"),
    label("Outline", outline),
    label("Outline colour", input("outline-colour", "outline colour", "color", { value: "#100e14" })),
    label("Outline px", input("outline-px", "outline width", "number", { min: 1, max: 64, step: 1, value: "1" })),
  );
  axis.disabled = true;
  details.append(summary, body);
  return details;
}

function buildSwatches() {
  const count = int("colour-count", 1, 32, 8);
  const { palette } = app.project.palette(count);
  $("colour-count-out").value = palette.length < count ? `${count} (the model has ${palette.length})` : String(count);
  $("swatches").replaceChildren(...palette.map((entry, i) => {
    const li = document.createElement("li");
    const colour = document.createElement("input");
    colour.type = "color";
    colour.value = toHex(entry.rgb);
    colour.setAttribute("aria-label", `Colour ${i + 1}`);
    const role = document.createElement("select");
    role.setAttribute("aria-label", `Colour ${i + 1} role`);
    for (const [value, label] of ROLE_CHOICES) role.append(new Option(label, value));
    role.title = "Glows: drawn in this colour and in the emission pass. Style halo: bone and ash speckle with a halo in this colour.";
    const share = document.createElement("span");
    share.className = "share";
    share.textContent = `${(entry.weight * 100).toFixed(entry.weight < 0.01 ? 1 : 0)}%`;
    li.append(colour, role, share, colourDetails(i));
    return li;
  }));
}

async function openFiles(files) {
  if (!files?.length) return;
  clearMessages();
  stopPlaying();
  setStatus("loading");
  $("model-info").hidden = false;
  $("model-info").textContent = "Reading the model…";
  try {
    await exclusive(async () => {
      const loaded = await loadModel(files, { decoderPath: DECODER_PATH });
      const project = new Project({ root: loaded.root, clips: loaded.clips, name: loaded.name, pixels: readPixels });
      if (!project.rig.parts.length) throw new Error("The model has no visible meshes.");
      app.project = project;
      app.prepared = null;
      app.sheet = null;
      $("results").hidden = true;
      release();
      const clip = $("clip");
      clip.replaceChildren(
        ...project.clips.map((c, i) => new Option(`${c.name} (${c.duration.toFixed(2)} s)`, String(i))),
        new Option("No animation (rest pose)", ""),
      );
      clip.value = project.clips.length ? "0" : "";
      $("frame").value = "0";
      const deformed = project.rig.parts.filter((p) => p.deformed).length;
      $("model-info").textContent = `${loaded.name}: ${project.rig.parts.length} mesh part${project.rig.parts.length === 1 ? "" : "s"}` +
        `${deformed ? ` (${deformed} skinned or morphing)` : ""}, ${project.rig.triangleCount.toLocaleString()} triangles, ` +
        `${project.clips.length} animation${project.clips.length === 1 ? "" : "s"}.`;
      buildSwatches();
      for (const id of ["animation", "shape", "colours", "look", "output"]) $(id).disabled = false;
      $("render").disabled = false;
      loaded.warnings.forEach((w) => message(w, "warning"));
    });
    await preview();
  } catch (error) {
    $("model-info").textContent = "Could not read that model.";
    fail(error);
  }
}

// ------------------------------------------------------------------------------ start

function fillSelects() {
  $("facing").replaceChildren(...Object.entries(FACINGS).map(([value, f]) => new Option(f.label, value)));
  $("lighting").replaceChildren(...Object.entries(LIGHTINGS).map(([value, l]) => new Option(l.label, value)));
  $("ascii-ramp").replaceChildren(...Object.entries(ASCII_RAMPS).map(([value, [label]]) => new Option(label, value)));
  $("files").accept = ACCEPT;
  $("tilt-view").replaceChildren(...Object.entries(TILT_VIEWS).map(([value, v]) => new Option(v.label, value)));
  $("tilt-view").value = "three_quarter";
  for (const group of ["iso", "tilt", "flat"]) {
    $(`angles-${group}`).replaceChildren(...ANGLES.filter((a) => a.group === group).map((angle) => {
      const label = document.createElement("label");
      label.className = "check";
      const box = document.createElement("input");
      box.type = "checkbox";
      box.id = `angle-${angle.id}`;
      box.name = "angle";
      box.value = angle.id;
      box.checked = angle === ANGLES[0];
      label.append(box, ` ${angle.label}`);
      return label;
    }));
  }
}

/** The loaded palette as swatches with their number. */
function showLock() {
  const colours = app.lock;
  $("lock-swatches").replaceChildren(...colours.map((rgb) => {
    const li = document.createElement("li");
    li.style.background = toHex(rgb);
    li.title = toHex(rgb);
    return li;
  }));
  $("lock-count").textContent = colours.length
    ? `${plural(colours.length, "colour")} from ${app.lockName}` : "Any colour. Open a palette file to draw only its colours.";
  $("lock-clear").disabled = !colours.length;
  $("lock-dither").disabled = !colours.length;
}

function wire() {
  const drop = $("drop");
  $("files").addEventListener("change", (event) => openFiles(event.target.files));
  for (const type of ["dragenter", "dragover"]) {
    drop.addEventListener(type, (event) => {
      event.preventDefault();
      drop.classList.add("over");
    });
  }
  for (const type of ["dragleave", "drop"]) drop.addEventListener(type, () => drop.classList.remove("over"));
  // A model dropped on the drop zone or anywhere else on the page opens here, not in the tab.
  window.addEventListener("dragover", (event) => event.preventDefault());
  window.addEventListener("drop", (event) => {
    event.preventDefault();
    if (event.dataTransfer?.files.length) openFiles(event.dataTransfer.files);
  });

  // On narrow screens the settings are a sheet behind a button.
  const toggle = $("panel-toggle");
  const showPanel = (open) => {
    document.body.classList.toggle("panel-open", open);
    toggle.setAttribute("aria-expanded", String(open));
  };
  toggle.addEventListener("click", () => showPanel(!document.body.classList.contains("panel-open")));

  const form = $("controls");
  form.addEventListener("submit", (event) => {
    event.preventDefault();
    showPanel(false);
    renderSheet();
  });
  const changed = () => {
    $("ascii-options").hidden = !on("ascii");
    showPixelInfo(readSettings());
    if (app.project) schedulePreview();
  };
  form.addEventListener("input", (event) => {
    const target = event.target;
    if (target.id === "files" || target.id === "lock-file") return;
    if (target.id === "colour-count") buildSwatches();
    if (target.id === "voxels") followVoxels();
    if (target.dataset.field === "look") {
      const axis = target.closest("li").querySelector('[data-field="axis"]');
      axis.disabled = !AXIS_PATTERNS.includes(target.value);
    }
    // A sheet needs at least one angle.
    if (target.name === "angle" && !form.querySelector('input[name="angle"]:checked')) target.checked = true;
    changed();
  });
  for (const button of form.querySelectorAll("[data-angles]")) {
    button.addEventListener("click", () => {
      const set = ANGLE_SETS[button.dataset.angles];
      for (const angle of ANGLES) $(`angle-${angle.id}`).checked = set.includes(angle.id);
      changed();
    });
  }
  $("lock-file").addEventListener("change", async (event) => {
    const [file] = event.target.files;
    event.target.value = "";
    if (!file) return;
    try {
      app.engine ??= await Engine.load(WASM_URL);
      const colours = app.engine.palette(new Uint8Array(await file.arrayBuffer()));
      app.lock = colours;
      app.lockName = file.name;
      showLock();
      changed();
    } catch (error) {
      // A trapped module is replaced on the next file; the palette already loaded stays.
      if (error.fatal) app.engine = null;
      message(`${file.name}: ${error.message}`, "error");
    }
  });
  $("lock-clear").addEventListener("click", () => {
    app.lock = [];
    showLock();
    changed();
  });
  $("match-tile").addEventListener("click", () => {
    $("tile-px").value = String(int("voxels", 1, 256, 16) * int("splat-px", 1, 64, 2));
    changed();
  });
  $("cancel").addEventListener("click", () => app.task?.controller.abort());
  $("play").addEventListener("click", play);
  $("zoom").addEventListener("change", paint);
  $("backdrop").addEventListener("change", () => {
    $("preview-box").className = `canvas-box ${$("backdrop").value}`;
  });
  $("frame").addEventListener("input", () => {
    stopPlaying();
    schedulePreview();
  });
  $("row").addEventListener("change", schedulePreview);
}

async function start() {
  fillSelects();
  wire();
  app.voxels = int("voxels", 1, 256, 16);
  showLock();
  showPixelInfo(readSettings());
  setStatus("starting");
  app.viewer = new Viewer($("viewer"));
  const threads = Math.max(1, Math.min(6, (navigator.hardwareConcurrency || 2) - 1));
  try {
    app.pool = await Pool.start({ wasm: WASM_URL, size: threads, workerUrl: WORKER_URL });
  } catch (error) {
    console.warn("render workers unavailable, rendering on the page", error);
    app.pool = await LocalPool.start({ wasm: WASM_URL, size: 1 });
  }
  $("version").textContent = `renderer ${app.pool.info.version} · scene format ${app.pool.info.format_version}`;
  setStatus("idle");
}

start().catch((error) => {
  fail(new Error(`The renderer could not start: ${error.message}`));
});
