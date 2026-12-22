// The page: choose a model, adjust the settings, preview a frame, render the sheet and
// download it. Models are read and rendered here, in the browser.

import { fromHex, toHex } from "./colours.js";
import { ACCEPT, loadModel, readPixels } from "./model.js";
import { LocalPool, Pool } from "./pool.js";
import { AbortError, colourRole, Project } from "./project.js";
import { FACINGS } from "./sampler.js";
import { ASCII_RAMPS, LIGHTINGS, renderSettings } from "./scene.js";
import { baseName, cliNote, PASS_SUFFIX, scenePath, sidecar, sidecarText } from "./sheet.js";
import { Viewer } from "./viewer.js";
import { zip } from "./zip.js";

const $ = (id) => document.getElementById(id);
const WASM_URL = new URL("../voxelsplat.wasm", import.meta.url);
const WORKER_URL = new URL("./worker.js", import.meta.url);
const DECODER_PATH = new URL("../vendor/three/examples/jsm/libs/draco/", import.meta.url).href;
const VIEW_NAMES = ["Facing", "Turned 90°", "Turned 180°", "Turned 270°"];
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
  urls: [],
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
    colourCount: int("colour-count", 1, 24, 8),
    names: swatches.map((li, i) => li.querySelector("select").value || colourRole(i)),
    colours: swatches.map((li) => fromHex(li.querySelector("input").value)),
    camera: $("camera").value,
    views: $("views").value,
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
  const rows = s.views === "all" ? [0, 1, 2, 3] : [Number(s.views)];
  return rows.map((turns) => renderSettings(s, palette, turns));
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
  const row = Math.min(int("row", 0, 3, 0), app.sheet.views.length - 1);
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
  app.viewer.show(app.project.rig.root, app.sheet.prepared.fit, app.sheet.views[row].camera.rotation_steps);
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
  const rows = s.views === "all" ? 4 : 1;
  const row = $("row");
  if (row.options.length !== rows) {
    row.replaceChildren(...Array.from({ length: rows }, (_, i) => new Option(rows === 1 ? VIEW_NAMES[Number(s.views)] : VIEW_NAMES[i], String(i))));
  }
  row.disabled = rows < 2;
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
    const view = viewsOf(s)[row];
    const { cells } = await app.project.render(app.pool, prepared, {
      clip: clipOf(s), times: [times[frame]], inPlace: s.inPlace, views: [view], signal,
    });
    showCell(cells[0]);
    $("preview-note").textContent = "one frame · render the sheet to play it";
    app.viewer.show(app.project.rig.root, prepared.fit, view.camera.rotation_steps);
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

function fail(error) {
  console.error(error);
  message(error?.message ?? String(error), "error");
  setStatus("error");
}

function buildSwatches() {
  const count = int("colour-count", 1, 24, 8);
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
    li.append(colour, role, share);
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
    if (event.target.id === "files") return;
    if (event.target.id === "colour-count") buildSwatches();
    $("ascii-options").hidden = !on("ascii");
    if (app.project) schedulePreview();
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
