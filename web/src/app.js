// The page: choose a model, adjust the settings, preview a frame, render the sheet and
// download it. Models are read and rendered here, in the browser.

import { fromHex, toHex } from "./colours.js";
import { Engine } from "./engine.js";
import { ACCEPT, loadModel, readPixels } from "./model.js";
import { LocalPool, Pool } from "./pool.js";
import { AbortError, colourRole, Project } from "./project.js";
import { fromSettings, resolve, toProfile, updateProfile } from "./profile.js";
import { FACINGS } from "./sampler.js";
import { ANGLE_SETS, ANGLES, ASCII_RAMPS, AXIS_PATTERNS, LIGHTINGS, LOOK_PATTERNS, TILT_VIEWS, angleSettings } from "./scene.js";
import { baseName, cliNote, PASS_SUFFIX, scenePath, sidecar, sidecarText } from "./sheet.js";
import { Viewer } from "./viewer.js";
import { zip } from "./zip.js";

const $ = (id) => document.getElementById(id);
const WASM_URL = new URL("../voxelsplat.wasm", import.meta.url);
const WORKER_URL = new URL("./worker.js", import.meta.url);
const DECODER_PATH = new URL("../vendor/three/examples/jsm/libs/draco/", import.meta.url).href;
const MODEL_FILE = /\.(glb|gltf|fbx|obj)$/i;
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
  modelFile: "",
  game: null,
  shot: null,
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
    layout: readLayout(),
    exports: [...document.querySelectorAll("#exports input:checked")].map((box) => box.value),
  };
}

/** The sheet layout fields that are set, by the names of the renderer's options. */
function readLayout() {
  const field = (id) => ($(id).value.trim() === "" ? null : Number($(id).value));
  const layout = {};
  if (field("max-size") > 0) layout.max_size = Math.round(field("max-size"));
  const [w, h] = [field("cell-w"), field("cell-h")];
  const cell = w > 0 && h > 0;
  if (cell) layout.cell = [Math.round(w), Math.round(h)];
  const [x, y] = [field("anchor-x"), field("anchor-y")];
  if (cell && x !== null && y !== null && Number.isFinite(x + y)) layout.anchor = [Math.round(x), Math.round(y)];
  if (field("spacing") > 0) layout.spacing = Math.round(field("spacing"));
  if (field("extrude") > 0) layout.extrude = Math.round(field("extrude"));
  if (on("power-of-two")) layout.power_of_two = true;
  return layout;
}

/** One tick for each file format the renderer writes, keeping those already ticked. */
function buildExports() {
  const kept = new Set([...document.querySelectorAll("#exports input:checked")].map((box) => box.value));
  const boxes = app.engine.formats().map(({ id, label }) => {
    const text = document.createElement("label");
    text.className = "check";
    const input = document.createElement("input");
    input.type = "checkbox";
    input.value = id;
    input.checked = kept.has(id);
    text.append(input, ` ${label}`);
    return text;
  });
  $("exports-list").replaceChildren(...boxes);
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
  const { max_size: largest, cell, spacing = 0, extrude = 0, power_of_two: pow2 } = s.layout;
  const limit = largest && pow2 ? 2 ** Math.floor(Math.log2(largest)) : largest;
  const [cw, ch] = (cell ?? [span(0, (c) => c.width), span(1, (c) => c.height)]).map((n) => n * s.scale);
  const margin = extrude * s.scale;
  const gap = (spacing + 2 * extrude) * s.scale;
  const fit = limit ? Math.max(1, Math.floor((limit - 2 * margin + gap) / (cw + gap))) : frames;
  const across = Math.min(frames, fit);
  const down = rows * Math.ceil(frames / fit);
  const round = (n) => (pow2 ? 2 ** Math.ceil(Math.log2(Math.max(1, n))) : n);
  const sw = round(2 * margin + across * cw + (across - 1) * gap);
  const sh = round(2 * margin + down * ch + (down - 1) * gap);
  const { max_image_side: side, max_image_pixels: pixels } = app.pool.info;
  const over = Boolean(side) && (Math.max(sw, sh) > side || sw * sh > pixels);
  const tooLarge = !over && Boolean(largest) && Math.max(sw, sh) > largest;
  $("sheet-estimate").textContent = `The sheet will be about ${sw} × ${sh} px` +
    (s.scale > 1 ? ` at scale ${s.scale}` : "") +
    ` (${plural(frames, "frame")} × ${plural(rows, "row")}).` +
    (over ? ` That is over the limit of ${side} px a side or ${millions(pixels)} pixels: ` +
      "lower Tile px, Splat px, Padding or Scale, the fps, or the number of angles." : "") +
    (tooLarge ? ` That is over your largest side of ${largest} px.` : "");
  $("sheet-estimate").classList.toggle("warning", over || tooLarge);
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

/** The screenshot behind the sprite: one art pixel as large as one sprite pixel. */
function paintShot() {
  const view = $("shot-view");
  const box = $("preview-box");
  view.hidden = $("backdrop").value !== "shot" || !app.shot;
  if (view.hidden) return;
  const width = Math.max(1, box.clientWidth);
  const height = Math.max(1, box.clientHeight);
  if (view.width !== width) view.width = width;
  if (view.height !== height) view.height = height;
  const context = view.getContext("2d");
  context.imageSmoothingEnabled = false;
  context.clearRect(0, 0, width, height);
  // It stays with the sprite when a large one is scrolled.
  view.style.transform = `translate(${box.scrollLeft}px, ${box.scrollTop}px)`;
  const sprite = $("preview");
  const { bitmap, pixelSize } = app.shot;
  const x = app.shot.x + (Math.max(0, sprite.offsetWidth - width) / 2) - box.scrollLeft;
  const y = app.shot.y + (Math.max(0, sprite.offsetHeight - height) / 2) - box.scrollTop;
  const scale = Number($("zoom").value) / pixelSize;
  const [w, h] = [bitmap.width * scale, bitmap.height * scale];
  context.drawImage(bitmap, Math.round((width - w) / 2 + x), Math.round((height - h) / 2 + y), w, h);
}

function paint() {
  paintShot();
  const canvas = $("preview");
  const shown = app.shown;
  if (!shown) return;
  const zoom = Number($("zoom").value);
  const { source, sx, sy, width, height, scale = 1 } = shown;
  // A cell of a scaled sheet shows as large as one at scale 1.
  canvas.width = Math.max(1, Math.round((width / scale) * zoom));
  canvas.height = Math.max(1, Math.round((height / scale) * zoom));
  const context = canvas.getContext("2d");
  context.imageSmoothingEnabled = false;
  context.clearRect(0, 0, canvas.width, canvas.height);
  context.drawImage(source, sx, sy, width, height, 0, 0, canvas.width, canvas.height);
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
  const cell = colour.sheet.cells[row * times.length + frame];
  app.shown = {
    source: canvas,
    sx: cell.x,
    sy: cell.y,
    width: colour.sheet.cellWidth,
    height: colour.sheet.cellHeight,
    scale: app.sheet.s.scale,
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
      const sheets = await app.project.pack(app.pool, result.cells, {
        columns: times.length, lines: views.map(() => times.length), layout: s.layout, scale: s.scale,
      });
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
    normalSpace: s.normalSpace,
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
  const written = [];
  for (const { id, label } of app.engine.formats().filter((f) => s.exports.includes(f.id))) {
    try {
      const image = { width: colour.sheet.width, height: colour.sheet.height, rgba: colour.sheet.rgba };
      written.push(...app.engine.exportSheet({ sidecar: data, name: base, formats: [id], image }));
    } catch (error) {
      message(`${label}: ${error.message}`, "error");
    }
  }
  for (const file of written) files.push([file.name, file.bytes]);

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
    entries.push(["README.txt", cliNote({ base, rows: views.length, columns: times.length, scale: s.scale, passes: s.passes, layout: s.layout })]);
    const a = link(`${base}_scenes.zip`, zip(entries), "application/zip", "");
    a.click();
  });
  downloads.append(scenes);
  if (written.length) {
    const details = document.createElement("details");
    details.className = "engine-files";
    details.open = written.length <= 4;
    const summary = document.createElement("summary");
    summary.textContent = `Files for engines (${written.length})`;
    const list = document.createElement("div");
    list.append(...written.map((file) => link(file.name, file.bytes, "application/octet-stream", file.name)));
    details.append(summary, list);
    downloads.append(details);
  }

  const w = colour.sheet.cellWidth;
  const h = colour.sheet.cellHeight;
  $("sheet-info").textContent = `${times.length} frame${times.length === 1 ? "" : "s"} × ${views.length} row${views.length === 1 ? "" : "s"}, ` +
    `cells ${w} × ${h} px, sheet ${colour.sheet.width} × ${colour.sheet.height} px. ` +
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
    img.width = sheet.sheet.width;
    img.height = sheet.sheet.height;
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
      app.modelFile = [...files].find((f) => f.name.replace(/\.[^.]*$/, "") === loaded.name && MODEL_FILE.test(f.name))?.name ?? loaded.name;
      // A profile opened before the model has its colours by role name to set now.
      if (app.game?.palettes) profileForModel();
    });
    await preview();
  } catch (error) {
    $("model-info").textContent = "Could not read that model.";
    fail(error);
  }
}

// ------------------------------------------------------------------------------ game

const baseOf = (path) => path.replace(/^.*[\\/]/, "");

/** The form's reaction to a change of settings. */
function changed() {
  $("ascii-options").hidden = !on("ascii");
  showPixelInfo(readSettings());
  if (app.project) schedulePreview();
}

/** Selects `value`, as a choice of its own if the list doesn't have it. */
function choose(id, value) {
  const select = $(id);
  if (![...select.options].some((o) => o.value === String(value))) {
    const after = [...select.options].find((o) => Number(o.value) > value);
    select.insertBefore(new Option(value, value), after ?? null);
  }
  select.value = String(value);
}

/** Sets the form from the page settings of a profile (`fromSettings`). */
function fillForm(page) {
  const set = (id, value) => {
    $(id).value = String(value);
  };
  const check = (id, value) => {
    $(id).checked = value;
  };
  if (app.project) {
    const index = app.project.clips.findIndex((c) => c.name === page.clip);
    if (page.clip && index < 0) message(`The model has no clip called ${page.clip}, so the rest pose is shown.`, "warning");
    set("clip", index < 0 ? "" : index);
  }
  set("fps", page.fps);
  check("loop", page.loop);
  check("in-place", page.inPlace);
  set("facing", page.facing);
  set("size", page.size);
  set("fit-by", page.fitBy);
  choose("voxels", page.voxels);
  app.voxels = page.voxels;
  set("seed", page.seed);
  set("topology", page.topology);
  set("colour-count", page.colourCount);
  set("separation", page.separation.by);
  set("separation-colour", toHex(page.separation.colour));
  set("separation-px", page.separation.px);
  for (const angle of ANGLES) check(`angle-${angle.id}`, page.angles.includes(angle.id));
  set("tilt-view", page.tiltView);
  check("sort", page.sort === "splat");
  check("lock-dither", page.lockDither);
  set("tile-px", page.tilePx);
  set("splat-px", page.splatPx);
  set("padding", page.paddingPx);
  check("outline", page.outline);
  set("outline-colour", toHex(page.outlineColour));
  set("outline-px", page.outlinePx);
  set("lighting", page.lighting);
  set("light-steps", page.lightSteps);
  set("speckle", page.speckle);
  check("ascii", page.ascii);
  set("ascii-ramp", page.asciiRamp);
  set("ascii-cell", page.asciiCell);
  check("ascii-dither", page.asciiDither);
  check("ascii-background", page.asciiBackground);
  check("passes", page.passes);
  set("normal-space", page.normalSpace);
  choose("scale", page.scale);
  const layout = page.layout ?? {};
  set("max-size", layout.max_size ?? "");
  set("cell-w", layout.cell?.[0] ?? "");
  set("cell-h", layout.cell?.[1] ?? "");
  set("anchor-x", layout.anchor?.[0] ?? "");
  set("anchor-y", layout.anchor?.[1] ?? "");
  set("spacing", layout.spacing ?? "");
  set("extrude", layout.extrude ?? "");
  check("power-of-two", Boolean(layout.power_of_two));
  if (Object.keys(layout).length) $("layout").open = true;
  if (page.exports) {
    for (const box of document.querySelectorAll("#exports input")) box.checked = page.exports.includes(box.value);
  }

  // The colours, by role name, once there is a model to give them.
  if (app.project) {
    buildSwatches();
    [...$("swatches").children].forEach((li, i) => {
      const role = page.names[i] ?? colourRole(i);
      const field = (name) => li.querySelector(`[data-field="${name}"]`);
      li.querySelector("select").value = ROLE_CHOICES.some(([value]) => value === role) ? role : "";
      if (page.palette[role]) li.querySelector("input").value = toHex(page.palette[role]);
      const look = page.colourLooks[role];
      if (look) {
        field("look").value = look.pattern;
        field("seed").value = String(look.seed);
        field("axis").value = look.axis;
        field("axis").disabled = !AXIS_PATTERNS.includes(look.pattern);
      }
      const surface = page.surfaces[role];
      if (surface) {
        field("metallic").value = String(surface.metallic);
        field("roughness").value = String(surface.roughness);
      }
      const outline = page.outlines[role];
      if (outline) {
        field("outline-mode").value = outline.mode;
        field("outline-colour").value = toHex(outline.colour);
        field("outline-px").value = String(outline.px);
      }
    });
  }
  const colours = JSON.stringify(page.lockColours);
  if (colours !== JSON.stringify(app.lock)) {
    const file = Object.entries(app.game.palettes).find(([, list]) => JSON.stringify(list) === colours)?.[0];
    app.lock = page.lockColours;
    app.lockName = baseOf(file ?? app.game.file);
  }
  showLock();
}

/** Makes the choices of variant and model for the profile that was opened. */
function fillChoices(info) {
  $("profile-variant").replaceChildren(new Option("None", ""), ...info.variants.map((name) => new Option(name, name)));
  $("profile-model").replaceChildren(new Option("A new one", ""), ...info.models.map((m) => new Option(m.name, m.name)));
  $("profile-variant").closest("label").hidden = !info.variants.length;
  $("profile-model").closest("label").hidden = !info.models.length;
}

/** Selects the profile's entry for the model that is loaded; false if it has none. */
function chooseModel() {
  const match = app.game.info.models.find((m) => baseOf(m.file) === app.modelFile);
  $("profile-model").value = match?.name ?? "";
  return Boolean(match);
}

/** The settings as they would be saved, complete, to see later what was changed. */
function savedSettings() {
  const s = readSettings();
  return resolve(app.engine, s, { file: app.modelFile || "model", clip: app.project ? clipOf(s)?.name ?? "" : "" });
}

/** Sets the form from the opened profile, with the model and variant chosen. */
function applyProfile() {
  const game = app.game;
  const settings = app.engine.profileSettings(game.text, {
    model: $("profile-model").value || undefined,
    variant: $("profile-variant").value || undefined,
    palettes: game.palettes,
  });
  const { page, missing } = fromSettings(settings);
  page.exports = game.info.exports ?? [];
  fillForm(page);
  game.page = page;
  game.form = readSettings();
  game.before = savedSettings();
  if (missing.length) {
    message(`${game.file}: the page can't show ${missing.join(", ")}. Saving keeps ${missing.length === 1 ? "it" : "them"} as in the file.`, "warning");
  }
}

/** The settings of the look, which stay when another model is loaded. */
const LOOK_KEYS = ["voxels", "separation", "angles", "tiltView", "sort", "lockColours", "lockDither", "tilePx", "splatPx", "paddingPx",
  "outline", "outlineColour", "outlinePx", "lighting", "lightSteps", "speckle", "ascii", "asciiRamp", "asciiCell", "asciiDither",
  "asciiBackground", "passes", "normalSpace", "scale", "layout", "exports"];

/** Applies the opened profile to a model loaded after it, keeping changes made to the look. */
function profileForModel() {
  const now = readSettings();
  const { form } = app.game;
  const mine = LOOK_KEYS.filter((key) => JSON.stringify(now[key]) !== JSON.stringify(form[key])).map((key) => [key, now[key]]);
  chooseModel();
  applyProfile();
  if (mine.length) fillForm({ ...app.game.page, ...Object.fromEntries(mine) });
  $("ascii-options").hidden = !on("ascii");
  showPixelInfo(readSettings());
}

/** Opens a profile and the palette files it names, or the palette files it waits for. */
async function openProfile(files) {
  clearMessages();
  try {
    app.engine ??= await Engine.load(WASM_URL);
    const json = files.find((f) => /\.json$/i.test(f.name));
    const game = json ? { file: json.name, text: await json.text(), files: new Map() } : app.game;
    if (!game) {
      message("Open the profile (.json) first, with the palette files it names.", "error");
      return;
    }
    for (const file of files) if (file !== json) game.files.set(file.name, new Uint8Array(await file.arrayBuffer()));
    game.info = app.engine.profile(game.text);
    game.palettes = null;
    app.game = game;
    const absent = game.info.palettes.filter((path) => !game.files.has(baseOf(path)));
    if (absent.length) {
      message(`${game.file} needs ${absent.map(baseOf).join(", ")}. Open ${absent.length === 1 ? "that file" : "those files"} too.`, "warning");
      return;
    }
    game.palettes = {};
    for (const path of game.info.palettes) game.palettes[path] = app.engine.palette(game.files.get(baseOf(path)));
    $("game-name").value = game.info.name ?? "";
    fillChoices(game.info);
    // Before a model is loaded, the first one's settings show the game's look.
    if (!chooseModel() && !app.project) $("profile-model").value = game.info.models[0]?.name ?? "";
    applyProfile();
    changed();
  } catch (error) {
    if (error.fatal) app.engine = null;
    message(`${files.map((f) => f.name).join(", ")}: ${error.message}`, "error");
  }
}

/** Downloads the page's settings as a profile: the one opened with the changes, or a new one. */
function saveProfile() {
  clearMessages();
  if (!app.project) {
    message("Open a model first: a profile lists the models it is for.", "error");
    return;
  }
  const s = readSettings();
  const name = $("game-name").value.trim();
  const variant = $("profile-variant").value;
  const { profile, left } = toProfile(s, { name, file: app.modelFile, clip: clipOf(s)?.name ?? "" });
  const game = app.game?.palettes ? app.game : null;
  let out = profile;
  if (game) {
    out = updateProfile(JSON.parse(game.text), {
      model: game.info.models.findIndex((m) => m.name === $("profile-model").value),
      variant, name, entry: profile.models[0], before: game.before, after: savedSettings(), exports: s.exports,
    });
  }
  const file = `${name.replace(/[^\p{L}\p{N} _.-]/gu, "_") || "game"}.json`;
  const a = link(file, `${JSON.stringify(out, null, 2)}\n`, "application/json", file);
  const div = document.createElement("div");
  div.className = "message info";
  div.append("Saved ", a, game && variant ? `, with the changes in its variant ${variant}.` : ".");
  if (left.length) {
    const names = left.map((id) => ANGLES.find((angle) => angle.id === id)?.name ?? id);
    div.append(` A profile has one camera, so these angles are not in it: ${names.join(", ")}.`);
  }
  $("messages").append(div);
  a.click();
}

/** Shows the screenshot behind the sprite, or the plain backdrop chosen. */
function showBackdrop() {
  $("preview-box").className = `screen ${$("backdrop").value}`;
  paintShot();
}

/** Reads a screenshot's pixel size, palette and outline, and keeps it as a backdrop. */
async function matchShot(file) {
  clearMessages();
  try {
    app.engine ??= await Engine.load(WASM_URL);
    const bytes = new Uint8Array(await file.arrayBuffer());
    const tile = int("shot-tile", 1, 256, 16);
    const found = app.engine.match(bytes, { colours: 32, tile });
    // Decoded once; painting only draws it.
    const bitmap = await createImageBitmap(new Blob([bytes], { type: "image/png" }));
    app.shot?.bitmap.close();
    app.shot = { bitmap, pixelSize: found.pixelSize, x: 0, y: 0 };
    $("tile-px").value = String(tile);
    $("splat-px").value = "1";
    choose("voxels", tile);
    app.voxels = tile;
    $("outline").checked = Boolean(found.outline);
    if (found.outline) $("outline-colour").value = toHex(found.outline);
    app.lock = found.palette;
    app.lockName = file.name;
    showLock();
    $("shot-info").hidden = false;
    $("shot-info").textContent = `Pixel size ${pixelText(found.pixelSize)} px, ${plural(found.palette.length, "colour")}, ` +
      `outline ${found.outline ? toHex(found.outline) : "none"}.`;
    $("backdrop").querySelector('option[value="shot"]').disabled = false;
    $("backdrop").value = "shot";
    showBackdrop();
    changed();
  } catch (error) {
    if (error.fatal) app.engine = null;
    message(`${file.name}: ${error.message}`, "error");
  }
}

/** Dragging in the preview moves the screenshot. */
function wireShotDrag() {
  const box = $("preview-box");
  let from = null;
  let queued = false;
  box.addEventListener("pointerdown", (event) => {
    if (!app.shot || $("backdrop").value !== "shot" || event.target.closest("#preview-empty")) return;
    from = { x: event.clientX, y: event.clientY };
    box.setPointerCapture(event.pointerId);
  });
  box.addEventListener("pointermove", (event) => {
    if (!from) return;
    app.shot.x += event.clientX - from.x;
    app.shot.y += event.clientY - from.y;
    from = { x: event.clientX, y: event.clientY };
    if (queued) return;
    queued = true;
    requestAnimationFrame(() => {
      queued = false;
      paintShot();
    });
  });
  for (const type of ["pointerup", "pointercancel"]) box.addEventListener(type, () => { from = null; });
  window.addEventListener("resize", paintShot);
  box.addEventListener("scroll", paintShot);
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
  form.addEventListener("input", (event) => {
    const target = event.target;
    if (target.id === "files" || target.id === "lock-file" || target.closest("#game")) return;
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
  $("backdrop").addEventListener("change", showBackdrop);
  $("profile-file").addEventListener("change", async (event) => {
    const files = [...event.target.files];
    event.target.value = "";
    if (files.length) await openProfile(files);
  });
  for (const id of ["profile-variant", "profile-model"]) {
    $(id).addEventListener("change", () => {
      clearMessages();
      applyProfile();
      changed();
    });
  }
  $("profile-save").addEventListener("click", saveProfile);
  $("shot-file").addEventListener("change", async (event) => {
    const [file] = event.target.files;
    event.target.value = "";
    if (file) await matchShot(file);
  });
  wireShotDrag();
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
  app.engine ??= await Engine.load(WASM_URL);
  buildExports();
  $("version").textContent = `renderer ${app.pool.info.version} · scene format ${app.pool.info.format_version}`;
  setStatus("idle");
}

start().catch((error) => {
  fail(new Error(`The renderer could not start: ${error.message}`));
});
