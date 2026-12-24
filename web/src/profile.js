// The page's settings as a game profile (docs/profile.md) and back. No page code, so
// tests can drive it.

import { toHex } from "./colours.js";
import { colourRole } from "./project.js";
import { addLooks, ANGLES, ASCII_RAMPS, AXIS_PATTERNS, LIGHTINGS, LOOK_PATTERNS, TILT_VIEWS } from "./scene.js";

const DEFAULT_OUTLINE = [16, 14, 20];
const DEFAULT_CHARS = ASCII_RAMPS.ascii[1];
const PROFILE_PASSES = ["normal", "depth", "part_id", "emission", "specular"];
const LOOK_DEFAULTS = { left_shade: 0.8, right_shade: 0.55, fleck_light: 0.14, fleck_dark: 0.14, fleck_blend: 0.5, fleck_shade: 0.6, speckle: "fnv" };
const VALID_NAME = /^[A-Za-z0-9_-][A-Za-z0-9 _.-]*$/;

const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
const near = (a, b) => Math.abs(a - b) < 1e-4;
const nearAll = (a, b) => Array.isArray(a) && Array.isArray(b) && a.length === b.length && a.every((x, i) => near(x, b[i]));
const cameraOf = (angle) => (angle.group === "flat" ? angle.kind : angle.group);
const angleById = (id) => ANGLES.find((a) => a.id === id) ?? ANGLES[0];
const eighth = (angle) => angle.turn?.step ?? angle.turns * 2;

/**
 * The profile for the page's settings `s` (what `readSettings` returns, with the clip
 * as its name): `{profile, left}`. A profile has one camera, so the first angle's decides
 * and the ids of the angles that need another go in `left`.
 */
export function toProfile(s, { name = "", file, clip = "" }) {
  const first = angleById(s.angles[0]);
  const camera = cameraOf(first);
  const left = s.angles.filter((id) => cameraOf(angleById(id)) !== camera);
  const kept = ANGLES.filter((a) => s.angles.includes(a.id) && cameraOf(a) === camera);
  if (!kept.length) kept.push(first);

  let directions = 0;
  let views;
  if (camera === "tilt" || kept.some((a) => a.turn)) {
    directions = 8;
    views = kept.map(eighth);
  } else {
    views = kept.map((a) => a.turns);
  }
  if (views.length === 1 && views[0] === 0) directions = 0;

  const settings = {};
  const render = {};
  if (s.voxels !== 16) settings.voxels_per_tile = s.voxels;
  if (s.scale !== 1) settings.scale = s.scale;
  if (s.passes) settings.passes = [...PROFILE_PASSES];
  if (directions) settings.directions = directions;
  if (!(views.length === 1 && views[0] === 0)) settings.views = views;

  if (camera !== "iso") {
    render.camera = { kind: camera };
    if (camera === "tilt") {
      const view = TILT_VIEWS[s.tiltView] ?? TILT_VIEWS.three_quarter;
      if (view.ground !== 0.5) render.camera.ground = view.ground;
      if (view.height !== undefined) render.camera.height = view.height;
    }
  }
  if (s.tilePx !== 32) render.tile_px = s.tilePx;
  if (s.splatPx !== 2) render.splat_px = s.splatPx;
  if (s.paddingPx !== 2) render.padding_px = s.paddingPx;
  if (!s.outline) {
    render.outline = null;
  } else {
    if (!same(s.outlineColour, DEFAULT_OUTLINE)) render.outline = s.outlineColour;
    if (s.outlinePx) render.outline_px = s.outlinePx;
  }
  if (s.speckle === "gorecraft") render.look = { speckle: "gorecraft" };
  const preset = LIGHTINGS[s.lighting]?.lighting;
  if (preset) {
    render.lighting = { lights: structuredClone(preset.lights), ambient: [...preset.ambient] };
    if (s.lightSteps) render.lighting.steps = s.lightSteps;
  }
  if (s.ascii) {
    const ascii = {};
    const chars = ASCII_RAMPS[s.asciiRamp]?.[1] ?? DEFAULT_CHARS;
    if (s.asciiCell !== 4) ascii.cell_splats = s.asciiCell;
    if (chars !== DEFAULT_CHARS) ascii.chars = chars;
    if (s.asciiBackground) ascii.background = true;
    if (s.asciiDither) ascii.dither = true;
    render.ascii = ascii;
  }
  if (s.normalSpace === "screen") render.normal_space = "screen";
  if (s.sort === "splat") render.sort = "splat";
  if (s.lockColours?.length && s.lockDither) render.palette_lock = { dither: "ordered" };

  // What belongs to the model: the colours and how each looks.
  const palette = {};
  s.names.forEach((role, i) => {
    if (!(role in palette) && s.colours[i]) palette[role] = s.colours[i];
  });
  const looks = {};
  addLooks(looks, s, palette);
  const separation = looks.separation;
  delete looks.separation;
  if (separation) {
    render.separation = { by: separation.by };
    if (!same(separation.color, DEFAULT_OUTLINE)) render.separation.color = separation.color;
    if (separation.px !== 1) render.separation.px = separation.px;
  }
  if (Object.keys(render).length) settings.render = render;

  const model = {};
  if (s.facing !== "+z") model.facing = s.facing;
  if (s.size !== 3) model.size = s.size;
  if (s.fitBy !== "longest") model.fit_by = s.fitBy;
  if (s.seed) model.seed = s.seed;
  model.topology = s.topology;
  const roles = {};
  if (s.colourCount !== 8) roles.colour_count = s.colourCount;
  if (s.names.some((role, i) => role !== colourRole(i))) roles.colours = [...s.names];
  if (Object.keys(roles).length) model.roles = roles;
  if (clip) model.clips = [{ name: clip, fps: s.fps, loop: s.loop, in_place: s.inPlace }];
  const modelRender = { ...looks };
  if (Object.keys(palette).length) modelRender.palette = palette;
  if (Object.keys(modelRender).length) model.render = modelRender;

  const entry = { file, settings: model };
  const stem = file.replace(/^.*[\\/]/, "").replace(/\.[^.]*$/, "");
  if (!VALID_NAME.test(stem)) {
    entry.name = stem.replace(/[^A-Za-z0-9 _.-]/g, "_").replace(/^[. ]+/, "") || "model";
  }
  const profile = { profile: 1 };
  if (name) profile.name = name;
  if (s.lockColours?.length) profile.palette = s.lockColours.map(toHex);
  if (Object.keys(s.layout ?? {}).length) settings.sheet = { ...s.layout };
  if (Object.keys(settings).length) profile.settings = settings;
  if (s.exports?.length) profile.exports = [...s.exports];
  profile.models = [entry];
  return { profile, left };
}

/** Whether a light rig is the page's preset. */
function sameLighting(preset, lighting) {
  return nearAll(preset.ambient, lighting.ambient) && preset.lights.length === lighting.lights?.length &&
    preset.lights.every((light, i) => {
      const other = lighting.lights[i];
      return light.kind === other.kind && nearAll(light.direction, other.direction) &&
        nearAll(light.color, other.color) && near(light.strength, other.strength);
    });
}

/** The angles a camera and its views give, in the order of ANGLES. */
function anglesOf(camera, directions, views, flag) {
  const kind = camera.kind ?? "iso";
  if (!["iso", "front", "side", "top", "tilt"].includes(kind) || kind === "side") flag("render.camera.kind");
  if (camera.rotation_steps) flag("render.camera.rotation_steps");
  if (camera.turn) flag("render.camera.turn");
  const of = directions || 4;
  const ids = new Set();
  for (const view of views.length ? views : [0]) {
    const exact = ((((view % of) + of) % of) * 8) / of;
    const step = Math.floor(exact);
    if (exact !== step || (kind !== "iso" && kind !== "tilt" && step % 2)) flag("directions");
    let angle;
    if (kind === "top") angle = ANGLES.find((a) => a.kind === "top");
    else if (kind === "tilt") angle = ANGLES.find((a) => a.group === "tilt" && a.turn.step === step);
    else if (kind === "front" || kind === "side") {
      angle = ANGLES.find((a) => a.group === "flat" && a.kind === "front" && a.turns === ((step >> 1) + (kind === "side" ? 1 : 0)) % 4);
    } else if (step % 2) angle = ANGLES.find((a) => a.group === "iso" && a.turn?.step === step);
    else angle = ANGLES.find((a) => a.group === "iso" && !a.turn && a.turns === step / 2);
    ids.add(angle.id);
  }
  return ANGLES.filter((a) => ids.has(a.id)).map((a) => a.id);
}

/** The tilt view nearest a camera's `ground` and `height`. */
function tiltViewOf(camera, flag) {
  const effective = (ground, height) => height ?? Math.sqrt(Math.max(0, 1 - ground * ground));
  const ground = camera.ground ?? 0.5;
  const height = effective(ground, camera.height ?? undefined);
  let best = "three_quarter";
  let bestGap = Infinity;
  for (const [key, view] of Object.entries(TILT_VIEWS)) {
    const gap = Math.abs(view.ground - ground) + Math.abs(effective(view.ground, view.height) - height);
    if (gap < bestGap - 1e-9) [best, bestGap] = [key, gap];
  }
  const view = TILT_VIEWS[best];
  if (camera.ground != null && !near(camera.ground, view.ground)) flag("render.camera.ground");
  if (camera.height != null && !near(camera.height, effective(view.ground, view.height))) flag("render.camera.height");
  return best;
}

/** The sheet layout the page has controls for; the page renders one clip at a time. */
function layoutOf(sheet, flag) {
  const layout = {};
  for (const [key, value] of Object.entries(sheet ?? {})) {
    if (key === "together") {
      if (value) flag("sheet.together");
    } else if (value !== null && value !== undefined && value !== 0 && value !== false) {
      layout[key] = value;
    }
  }
  return layout;
}

/** The page's looks, surfaces and outlines by role, from a model's `render` settings. */
function colourSettings(render, known, flag) {
  const colourLooks = {};
  const surfaces = {};
  const outlines = {};
  const used = new Set();
  const patterns = LOOK_PATTERNS.map(([value]) => value).filter(Boolean);
  for (const [role, look] of Object.entries(render.role_looks ?? {})) {
    if (!known.has(role)) {
      flag(`render.role_looks.${role}`);
    } else if (patterns.includes(look)) {
      colourLooks[role] = { pattern: look, seed: 0, axis: "" };
    } else if (render.looks?.[look]) {
      const entry = render.looks[look];
      used.add(look);
      if (!patterns.includes(entry.pattern)) flag(`render.looks.${look}.pattern`);
      else {
        const axis = AXIS_PATTERNS.includes(entry.pattern) && entry.axis !== "z" ? entry.axis ?? "" : "";
        colourLooks[role] = { pattern: entry.pattern, seed: entry.seed ?? 0, axis };
      }
      if (entry.scale && !nearAll(entry.scale, [1, 1, 1])) flag(`render.looks.${look}.scale`);
      for (const key of ["light", "dark", "light_role", "dark_role", "tile"]) {
        if (entry[key] != null) flag(`render.looks.${look}.${key}`);
      }
    } else {
      flag(`render.role_looks.${role}`);
    }
  }
  for (const name of Object.keys(render.looks ?? {})) {
    if (!used.has(name)) flag(`render.looks.${name}`);
  }
  for (const [role, surface] of Object.entries(render.surfaces ?? {})) {
    if (known.has(role)) surfaces[role] = { metallic: surface.metallic ?? 0, roughness: surface.roughness ?? 1 };
    else flag(`render.surfaces.${role}`);
  }
  for (const [role, outline] of Object.entries(render.role_outlines ?? {})) {
    if (!known.has(role)) flag(`render.role_outlines.${role}`);
    else if (outline === null) outlines[role] = { mode: "none", colour: DEFAULT_OUTLINE, px: 1 };
    else {
      if (outline.color == null || outline.px == null) flag(`render.role_outlines.${role}`);
      outlines[role] = { mode: "custom", colour: outline.color ?? render.outline ?? DEFAULT_OUTLINE, px: outline.px ?? 1 };
    }
  }
  return { colourLooks, surfaces, outlines };
}

/**
 * The page's settings for a model's resolved profile settings (`Engine.profileSettings`):
 * `{page, missing}`. `page` has the keys of `readSettings`, with `clip` the clip's name
 * and `palette` the colour of each role; `missing` names the settings the page has no
 * control for, which are not kept.
 */
export function fromSettings(s) {
  const missing = [];
  const flag = (path) => {
    if (!missing.includes(path)) missing.push(path);
  };
  const render = s.render ?? {};
  const camera = render.camera ?? {};

  if (s.units_per_tile !== undefined && s.units_per_tile !== 1) flag("units_per_tile");
  if (Object.keys(s.parts ?? {}).length) flag("parts");
  if (Object.keys(s.roles?.materials ?? {}).length) flag("roles.materials");
  if (s.fit_by === "origin") flag("fit_by");
  if ((s.clips?.length ?? 0) > 1) flag("clips");
  const clip = s.clips?.[0];
  if (clip?.max_frames !== undefined && clip.max_frames !== 240) flag("clips.max_frames");
  if (render.quantize?.length) flag("render.quantize");
  if (render.snap !== undefined && render.snap !== "stable") flag("render.snap");
  if (Object.keys(render.part_outlines ?? {}).length) flag("render.part_outlines");
  for (const [key, value] of Object.entries(render.look ?? {})) {
    if (key === "speckle" ? !["fnv", "gorecraft"].includes(value) : !near(value, LOOK_DEFAULTS[key] ?? NaN)) flag(`render.look.${key}`);
  }
  if (render.palette_lock?.strength !== undefined && render.palette_lock.strength !== 1) flag("render.palette_lock.strength");

  const count = s.roles?.colour_count ?? 8;
  const names = Array.from({ length: count }, (_, i) => s.roles?.colours?.[i] ?? colourRole(i));
  const known = new Set(names);
  const palette = {};
  for (const [role, colour] of Object.entries(render.palette ?? {})) {
    if (known.has(role)) palette[role] = colour;
    else flag(`render.palette.${role}`);
  }

  const angles = anglesOf(camera, s.directions ?? 0, s.views ?? [0], flag);
  const tiltView = camera.kind === "tilt" ? tiltViewOf(camera, flag) : "three_quarter";

  let lighting = "faces";
  if (render.lighting) {
    const preset = Object.entries(LIGHTINGS).find(([, p]) => p.lighting && sameLighting(p.lighting, render.lighting));
    if (preset) lighting = preset[0];
    else flag("render.lighting");
  }
  const ascii = render.ascii;
  let asciiRamp = "ascii";
  if (ascii) {
    const ramp = Object.entries(ASCII_RAMPS).find(([, [, chars]]) => chars === ascii.chars);
    if (ramp) asciiRamp = ramp[0];
    else flag("render.ascii.chars");
    if (ascii.background_shade !== undefined && !near(ascii.background_shade, 0.35)) flag("render.ascii.background_shade");
  }
  const passes = new Set((s.passes ?? []).map((p) => (p === "id" ? "part_id" : p)).filter((p) => p !== "color"));
  if (passes.size && !PROFILE_PASSES.every((p) => passes.has(p))) flag("passes");
  const separation = render.separation;

  const page = {
    clip: clip?.name ?? "",
    fps: clip?.fps ?? 12,
    loop: clip?.loop ?? true,
    inPlace: clip?.in_place ?? true,
    facing: s.facing ?? "+z",
    size: s.size ?? 3,
    fitBy: s.fit_by === "height" ? "height" : "longest",
    voxels: s.voxels_per_tile ?? 16,
    seed: s.seed ?? 0,
    topology: s.topology ?? "solid_fallback",
    colourCount: count,
    names,
    palette,
    ...colourSettings(render, known, flag),
    separation: { by: separation?.by ?? "off", colour: separation?.color ?? DEFAULT_OUTLINE, px: separation?.px ?? 1 },
    angles,
    tiltView,
    sort: render.sort === "splat" ? "splat" : "part",
    lockColours: render.palette_lock?.colors ?? [],
    lockDither: render.palette_lock?.dither === "ordered",
    tilePx: render.tile_px ?? 32,
    splatPx: render.splat_px ?? 2,
    paddingPx: render.padding_px ?? 2,
    outline: Array.isArray(render.outline) || render.outline === undefined,
    outlineColour: Array.isArray(render.outline) ? render.outline : DEFAULT_OUTLINE,
    outlinePx: render.outline_px ?? 0,
    lighting,
    lightSteps: render.lighting?.steps ?? 0,
    speckle: render.look?.speckle === "gorecraft" ? "gorecraft" : "fnv",
    ascii: Boolean(ascii),
    asciiRamp,
    asciiCell: ascii?.cell_splats ?? 4,
    asciiDither: ascii?.dither ?? false,
    asciiBackground: ascii?.background ?? false,
    passes: passes.size > 0,
    normalSpace: render.normal_space === "screen" ? "screen" : "world",
    scale: s.scale ?? 1,
    layout: layoutOf(s.sheet, flag),
  };
  return { page, missing };
}

// ------------------------------------------------------------ saving into a profile

/** The settings that belong to one model; all others are the game's. */
const MODEL_KEYS = ["clips", "facing", "fit_by", "roles", "seed", "size", "topology"];
const MODEL_RENDER = ["palette", "role_looks", "looks", "surfaces", "role_outlines"];
/** Settings that are left out of resolved settings at a default other than null. */
const UNSET = {
  directions: 0, "render.sort": "part", "render.normal_space": "world",
  "sheet.spacing": 0, "sheet.extrude": 0, "sheet.power_of_two": false,
};

const isObject = (v) => v !== null && typeof v === "object" && !Array.isArray(v);
const ofModel = (path) => MODEL_KEYS.includes(path[0]) || (path[0] === "render" && MODEL_RENDER.includes(path[1]));

/** The settings, complete with defaults, that the page's settings `s` save as. */
export function resolve(engine, s, options) {
  const text = JSON.stringify(toProfile(s, options).profile);
  return engine.profileSettings(text, { model: engine.profile(text).models[0].name });
}

/** `[path, value]` for each setting that differs; the value is undefined for an entry that is gone. */
function changes(before, after, path = []) {
  return [...new Set([...Object.keys(before), ...Object.keys(after)])].flatMap((key) => {
    const at = [...path, key];
    let [a, b] = [before[key], after[key]];
    if (same(a, b) || at.join(".") === "render.palette_lock") return [];
    // Empty tables are left out of resolved settings.
    if ((at.length === 2 && ofModel(at)) || at.join(".") === "sheet") [a, b] = [a ?? {}, b ?? {}];
    if (isObject(a) && isObject(b)) return changes(a, b, at);
    if (b === undefined && !(at.length > 2 && ofModel(at))) b = UNSET[at.join(".")] ?? null;
    return [[at, b]];
  });
}

const lookup = (settings, path) => path.reduce((at, key) => (isObject(at) ? at[key] : undefined), settings);

function write(layer, path, value) {
  let at = (layer.settings ??= {});
  for (const key of path.slice(0, -1)) {
    if (!isObject(at[key])) at[key] = {};
    at = at[key];
  }
  at[path.at(-1)] = value;
}

function remove(layer, path) {
  const parent = lookup(layer?.settings, path.slice(0, -1));
  if (isObject(parent)) delete parent[path.at(-1)];
}

/**
 * The opened `profile` with what was changed on the page since: `before` and `after` are
 * the resolved settings (`resolve`) then and now. A change goes to the model's entry if
 * it is about the model or the entry already sets it, else to the profile, or to those
 * two layers of `variant` if one is chosen. All else stays as it was, so settings the
 * page can't show, other models and other variants are kept. `model` is the index of
 * the model's entry; without one, `entry` (from `toProfile`) is added.
 */
export function updateProfile(profile, { model = -1, variant = "", entry, name, before, after, exports }) {
  const out = structuredClone(profile);
  if (exports?.length) out.exports = [...exports];
  else if (exports) delete out.exports;
  out.models ??= [];
  if (model < 0) {
    const stem = (m) => m.name ?? m.file.replace(/^.*[\\/]/, "").replace(/\.[^.]*$/, "");
    const taken = new Set(out.models.map(stem));
    const added = structuredClone(entry);
    for (let n = 2; taken.has(stem(added)); n++) added.name = `${stem(entry)}-${n}`;
    model = out.models.push(added) - 1;
  }
  if (name !== undefined && name !== (out.name ?? "")) out.name = name;
  const own = out.models[model];
  const has = (layer, test) => layer !== undefined && test(layer) !== undefined;
  // A variant's layers are made when something is written to them.
  const pick = (about, test) => {
    const inModel = about || has(own, test) || has(own.variants?.[variant], test);
    const holder = inModel ? own : out;
    if (!variant) return holder;
    holder.variants ??= {};
    return (holder.variants[variant] ??= {});
  };
  for (const [path, value] of changes(before, after)) {
    if (value === undefined) {
      for (const layer of [out, out.variants?.[variant], own, own.variants?.[variant]]) remove(layer, path);
    } else {
      write(pick(ofModel(path), (layer) => lookup(layer.settings, path)), path, value);
    }
  }
  const [lock, wanted] = [before.render.palette_lock, after.render.palette_lock];
  if (!same(lock?.colors, wanted?.colors)) {
    pick(false, (layer) => layer.palette).palette = wanted ? wanted.colors.map(toHex) : null;
  }
  const dither = ["render", "palette_lock", "dither"];
  if (wanted && (wanted.dither ?? "none") !== (lock?.dither ?? "none")) {
    write(pick(false, (layer) => lookup(layer.settings, dither)), dither, wanted.dither ?? "none");
  }
  return out;
}
