// Scene contract documents for the renderer, and the settings behind them.

import { encodeMesh } from "./engine.js";

export const FORMAT_VERSION = "1.4.0";
/** The version a scene needs once it sets any looks, surfaces or outlines. */
export const FORMAT_VERSION_LOOKS = "1.5.0";

/** Built-in flecks patterns for a colour; "" leaves the colour on the scene's default. */
export const LOOK_PATTERNS = [
  ["", "Default"],
  ["flecks", "Flecks"],
  ["none", "No flecks"],
  ["grain", "Grain (wood)"],
  ["strata", "Strata (stone)"],
  ["plates", "Plates (metal)"],
  ["mottle", "Mottle (cloth)"],
  ["hatch", "Hatch (lines)"],
];

/** Patterns whose `axis` matters. */
export const AXIS_PATTERNS = ["grain", "strata"];

/** The version a scene needs once it uses a tilted camera, a turn, a drawing order or a palette lock. */
export const FORMAT_VERSION_TILT = "1.6.0";

/** The render fields that need scene format 1.5. */
const LOOK_FIELDS = ["looks", "role_looks", "surfaces", "role_outlines", "separation"];

/** The render fields that need scene format 1.6. */
const TILT_FIELDS = ["sort", "palette_lock"];

/** The format version a scene with this `render` object is written under. */
export function formatVersion(render) {
  if (!render) return FORMAT_VERSION;
  const camera = render.camera;
  if (camera && (camera.kind === "tilt" || camera.turn !== undefined)) return FORMAT_VERSION_TILT;
  if (TILT_FIELDS.some((key) => render[key] !== undefined)) return FORMAT_VERSION_TILT;
  return LOOK_FIELDS.some((key) => render[key] !== undefined) ? FORMAT_VERSION_LOOKS : FORMAT_VERSION;
}

/** Character ramps for ASCII texturing, darkest first (as in the Blender panel). */
export const ASCII_RAMPS = {
  ascii: ["ASCII (10)", " .:-=+*#%@"],
  ascii_long: ["ASCII (long 70)", " .'`^\",:;Il!i><~+_-?][}{1)(|\\/tfjrxnuvczXYUJCLQ0OZmwqpdbkhao*#MW&8%B@$"],
  blocks_shade: ["Gradient blocks (shade)", " \u2591\u2592\u2593\u2588"],
  blocks_eighth: ["Gradient blocks (1/8)", " \u2581\u2582\u2583\u2584\u2585\u2586\u2587\u2588"],
  braille: ["Braille dots", " \u2801\u2803\u2807\u280f\u281f\u283f\u28bf\u28ff"],
  hex: ["Hexadecimal", " 0123456789ABCDEF"],
  binary: ["Binary", " 01"],
};

/**
 * Light rigs in scene space (Z up, the iso camera looking from +X -Y). A sun's
 * `direction` is the way its light travels; strength pi lights a face it meets head-on
 * at full colour. They stay fixed in the world as the view turns.
 */
export const LIGHTINGS = {
  faces: { label: "Face shading (classic)", lighting: null },
  sun: {
    label: "Sun",
    lighting: {
      lights: [{ kind: "sun", direction: [-0.35, 0.55, -0.76], color: [1, 0.96, 0.9], strength: 3.2 }],
      ambient: [0.3, 0.3, 0.34],
    },
  },
  studio: {
    label: "Key, fill and rim",
    lighting: {
      lights: [
        { kind: "sun", direction: [-0.25, 0.75, -0.6], color: [1, 0.82, 0.62], strength: 3.0 },
        { kind: "sun", direction: [-0.85, -0.2, -0.5], color: [0.45, 0.6, 1], strength: 1.3 },
        { kind: "sun", direction: [0.6, -0.6, -0.5], color: [1, 1, 1], strength: 1.6 },
      ],
      ambient: [0.12, 0.12, 0.14],
    },
  },
};

/** A number as short as possible that still reads back as the same float32. */
export function short(value) {
  const x = Math.fround(value);
  return Number.isInteger(x) ? x : Number.parseFloat(x.toPrecision(9));
}

/**
 * Splits a part's triangle palette indices into the contract's part role, role table
 * and per-triangle roles. `names[i]` is palette entry i's role name. The commonest
 * role becomes the part's role; the rest are listed in order of first use.
 */
export function partRoles(assignment, names) {
  const counts = new Map();
  for (const index of assignment) counts.set(names[index], (counts.get(names[index]) ?? 0) + 1);
  let role = names[assignment[0]] ?? names[0] ?? "ash";
  for (const name of names) {
    if ((counts.get(name) ?? 0) > (counts.get(role) ?? 0)) role = name;
  }
  const roleTable = [];
  const triangleRoles = new Uint32Array(assignment.length);
  for (let t = 0; t < assignment.length; t++) {
    const name = names[assignment[t]];
    if (name === role) continue;
    let k = roleTable.indexOf(name);
    if (k < 0) k = roleTable.push(name) - 1;
    triangleRoles[t] = k + 1;
  }
  return roleTable.length ? { role, roleTable, triangleRoles } : { role, roleTable: [], triangleRoles: null };
}

/**
 * The angles a sheet can show, one row each. The model faces +X, its right side -Y.
 * The renderer turns the model, not the camera or the lights, so one camera turned
 * through quarter turns lights every side of the model alike. The flat sides all use
 * the front camera for that reason (its quarter turn shows the right side exactly as
 * the side camera does, lit as the front is). There is no camera below.
 */
export const ANGLES = [
  { id: "iso_front_right", group: "iso", label: "Front-right", name: "Iso front-right", kind: "iso", turns: 0 },
  { id: "iso_right", group: "iso", label: "Right", name: "Iso right", kind: "iso", turns: 0, turn: { step: 1, of: 8 } },
  { id: "iso_back_right", group: "iso", label: "Back-right", name: "Iso back-right", kind: "iso", turns: 1 },
  { id: "iso_back", group: "iso", label: "Back", name: "Iso back", kind: "iso", turns: 0, turn: { step: 3, of: 8 } },
  { id: "iso_back_left", group: "iso", label: "Back-left", name: "Iso back-left", kind: "iso", turns: 2 },
  { id: "iso_left", group: "iso", label: "Left", name: "Iso left", kind: "iso", turns: 0, turn: { step: 5, of: 8 } },
  { id: "iso_front_left", group: "iso", label: "Front-left", name: "Iso front-left", kind: "iso", turns: 3 },
  { id: "iso_front", group: "iso", label: "Front", name: "Iso front", kind: "iso", turns: 0, turn: { step: 7, of: 8 } },
  { id: "front", group: "flat", label: "Front", name: "Front", kind: "front", turns: 0 },
  { id: "right", group: "flat", label: "Right", name: "Right side", kind: "front", turns: 1 },
  { id: "back", group: "flat", label: "Back", name: "Back", kind: "front", turns: 2 },
  { id: "left", group: "flat", label: "Left", name: "Left side", kind: "front", turns: 3 },
  { id: "top", group: "flat", label: "Top", name: "Top", kind: "top", turns: 0 },
  ...["down", "down_right", "right", "up_right", "up", "up_left", "left", "down_left"].map((direction, step) => {
    const words = direction.replace("_", "-");
    return {
      id: `tilt_${direction}`, group: "tilt", label: words[0].toUpperCase() + words.slice(1), name: `Top-down ${words}`,
      kind: "tilt", turns: 0, turn: { step, of: 8 },
    };
  }),
];

/** Named sets of angles. */
export const ANGLE_SETS = {
  iso: ["iso_front_right", "iso_back_right", "iso_back_left", "iso_front_left"],
  iso8: ["iso_front_right", "iso_right", "iso_back_right", "iso_back", "iso_back_left", "iso_left", "iso_front_left", "iso_front"],
  sides: ["front", "right", "back", "left", "top"],
  tilt8: ANGLES.filter((a) => a.group === "tilt").map((a) => a.id),
  tilt4: ["tilt_down", "tilt_right", "tilt_up", "tilt_left"],
  all: ANGLES.map((a) => a.id),
};

/**
 * How steeply a tilted camera looks down: `ground` is how tall a floor tile looks as a
 * share of its width, `height` the same for an upright tile (a true orthographic view
 * when left out).
 */
export const TILT_VIEWS = {
  low: { label: "Low", ground: 0.35 },
  three_quarter: { label: "Three-quarter", ground: 0.5 },
  high: { label: "High", ground: 0.7 },
  oblique: { label: "Oblique (floors and walls full size)", ground: 1, height: 1 },
};

/** The contract `render` object for one view: the camera `kind` turned by `rotationSteps`. */
export function renderSettings(look, palette, rotationSteps = 0, kind = look.camera ?? "iso") {
  const render = {
    camera: { kind, rotation_steps: rotationSteps },
    tile_px: look.tilePx,
    splat_px: look.splatPx,
    padding_px: look.paddingPx,
    outline: look.outline ? look.outlineColour : null,
    palette,
    snap: "stable",
  };
  if (look.outline && look.outlinePx) render.outline_px = look.outlinePx;
  if (look.normalSpace === "screen") render.normal_space = "screen";
  if (look.speckle === "gorecraft") render.look = { speckle: "gorecraft" };
  const preset = LIGHTINGS[look.lighting]?.lighting;
  if (preset) {
    render.lighting = {
      lights: preset.lights,
      ambient: preset.ambient,
      steps: look.lightSteps,
    };
  }
  if (look.ascii) {
    render.ascii = {
      cell_splats: look.asciiCell,
      chars: ASCII_RAMPS[look.asciiRamp]?.[1] ?? ASCII_RAMPS.ascii[1],
      background: look.asciiBackground,
      background_shade: 0.35,
      dither: look.asciiDither,
    };
  }
  addLooks(render, look, palette);
  return render;
}

/**
 * The `render` object of one angle of the sheet: the older angles as `renderSettings`
 * writes them; a turn, a tilt view, the drawing order and the palette lock (`look.sort`,
 * `look.tiltView`, `look.lockColours`, `look.lockDither`) only where they are set.
 */
export function angleSettings(look, palette, angle) {
  const render = renderSettings(look, palette, angle.turns, angle.kind);
  if (angle.turn) render.camera.turn = { ...angle.turn };
  if (angle.kind === "tilt") {
    const view = TILT_VIEWS[look.tiltView] ?? TILT_VIEWS.three_quarter;
    render.camera.ground = view.ground;
    if (view.height !== undefined) render.camera.height = view.height;
  }
  if (look.sort && look.sort !== "part") render.sort = look.sort;
  if (look.lockColours?.length) {
    render.palette_lock = { colors: look.lockColours };
    if (look.lockDither) render.palette_lock.dither = "ordered";
  }
  return render;
}

/**
 * Adds the 1.5 fields for the colours the palette uses. `look.colourLooks`, `surfaces`
 * and `outlines` are keyed by role name; anything unset (or at its default) is left
 * out, so a scene without such settings stays at format 1.4.
 */
export function addLooks(render, look, palette) {
  const looks = {};
  const roleLooks = {};
  const surfaces = {};
  const outlines = {};
  for (const role of Object.keys(palette)) {
    const pattern = look.colourLooks?.[role];
    if (pattern?.pattern) {
      const seed = pattern.seed || 0;
      const axis = AXIS_PATTERNS.includes(pattern.pattern) && pattern.axis ? pattern.axis : null;
      if (seed === 0 && !axis) {
        roleLooks[role] = pattern.pattern;
      } else {
        const entry = { pattern: pattern.pattern };
        if (seed) entry.seed = seed;
        if (axis) entry.axis = axis;
        looks[`${role}_look`] = entry;
        roleLooks[role] = `${role}_look`;
      }
    }
    const surface = look.surfaces?.[role];
    if (surface && (surface.metallic !== 0 || surface.roughness !== 1)) {
      surfaces[role] = { metallic: Math.round(surface.metallic * 1000) / 1000, roughness: Math.round(surface.roughness * 1000) / 1000 };
    }
    const outline = look.outlines?.[role];
    if (outline?.mode === "none") outlines[role] = null;
    else if (outline?.mode === "custom") outlines[role] = { color: outline.colour, px: outline.px };
  }
  if (Object.keys(roleLooks).length) render.role_looks = roleLooks;
  if (Object.keys(looks).length) render.looks = looks;
  if (Object.keys(surfaces).length) render.surfaces = surfaces;
  if (Object.keys(outlines).length) render.role_outlines = outlines;
  const separation = look.separation;
  if (separation && separation.by !== "off") {
    render.separation = { by: separation.by, color: separation.colour, px: separation.px };
  }
}

/**
 * Mesh data of a sampled part: `{positions, triangles, roleTable, triangleRoles}`.
 * A part scaled to nothing has no triangles.
 */
export function meshData(sampled, roles) {
  if (sampled.empty) {
    return { positions: new Float32Array(0), triangles: new Uint32Array(0), roleTable: [], triangleRoles: null };
  }
  return {
    positions: sampled.positions,
    triangles: sampled.part.triangles,
    roleTable: roles.roleTable,
    triangleRoles: roles.triangleRoles,
  };
}

export const meshBytes = (data) => encodeMesh(data);

/**
 * A frame scene for the renderer. Each part's `mesh` is `{key}` for a stored rigid
 * mesh or `{bytes}` for this frame's deformed mesh; workers swap in handles.
 */
export function frameScene({ voxelSize, seed, topology, parts, render }) {
  return {
    format_version: formatVersion(render),
    grid: { origin: [0, 0, 0], voxel_size: short(voxelSize), seed },
    topology_mode: topology,
    parts: parts.map((p) => ({
      id: p.id,
      parent_id: null,
      role: p.role,
      strike: false,
      transform: p.transform.map(short),
      mesh: p.mesh,
    })),
    render,
  };
}

/** A self-contained contract document: `scene` with each mesh written out in full. */
export function contractText(scene, meshOf) {
  const doc = {
    ...scene,
    parts: scene.parts.map((part) => {
      const data = meshOf(part);
      const mesh = {
        positions: Array.from(data.positions, short),
        triangles: Array.from(data.triangles),
      };
      if (data.roleTable.length) {
        mesh.role_table = data.roleTable;
        mesh.triangle_roles = Array.from(data.triangleRoles);
      }
      return { ...part, mesh };
    }),
  };
  return `${JSON.stringify(doc)}\n`;
}
