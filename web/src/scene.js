// Scene contract documents for the renderer, and the settings behind them.

import { encodeMesh } from "./engine.js";

export const FORMAT_VERSION = "1.4.0";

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
  { id: "iso_back_right", group: "iso", label: "Back-right", name: "Iso back-right", kind: "iso", turns: 1 },
  { id: "iso_back_left", group: "iso", label: "Back-left", name: "Iso back-left", kind: "iso", turns: 2 },
  { id: "iso_front_left", group: "iso", label: "Front-left", name: "Iso front-left", kind: "iso", turns: 3 },
  { id: "front", group: "flat", label: "Front", name: "Front", kind: "front", turns: 0 },
  { id: "right", group: "flat", label: "Right", name: "Right side", kind: "front", turns: 1 },
  { id: "back", group: "flat", label: "Back", name: "Back", kind: "front", turns: 2 },
  { id: "left", group: "flat", label: "Left", name: "Left side", kind: "front", turns: 3 },
  { id: "top", group: "flat", label: "Top", name: "Top", kind: "top", turns: 0 },
];

/** Named sets of angles. */
export const ANGLE_SETS = {
  iso: ["iso_front_right", "iso_back_right", "iso_back_left", "iso_front_left"],
  sides: ["front", "right", "back", "left", "top"],
  all: ANGLES.map((a) => a.id),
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
  return render;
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
    format_version: FORMAT_VERSION,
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
