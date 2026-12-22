// Per-colour looks, surfaces and outlines, and the separation lines: what the page
// writes into a scene, and what the renderer makes of it.

import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { test } from "node:test";
import { LocalPool } from "../src/pool.js";
import { colourRole, Project } from "../src/project.js";
import { formatVersion, renderSettings } from "../src/scene.js";
import { parseGlb, wasmBytes } from "./helpers.mjs";
import { rigidModel } from "./models.mjs";

const LOOK = {
  camera: "iso", tilePx: 32, splatPx: 2, paddingPx: 2, outline: true, outlineColour: [16, 14, 20], outlinePx: 0,
  lighting: "faces", lightSteps: 0, normalSpace: "world", speckle: "fnv", ascii: false,
};

async function setup() {
  const p = new Project({ ...(await parseGlb(rigidModel())), name: "test" });
  const palette = Object.fromEntries(p.palette(8).palette.map((entry, i) => [colourRole(i), entry.rgb]));
  return { p, palette, prepared: p.prepare({ size: 2 }) };
}

// Enough roles for the settings under test, whatever the model's own palette holds.
const ROLES = Object.fromEntries([0, 1, 2, 3].map((i) => [colourRole(i), [i * 40, 80, 120]]));
const settings = (palette, extra) => renderSettings({ ...LOOK, ...extra }, palette);

test("a_colour_look_seed_and_axis_reach_the_scene", async () => {
  const palette = ROLES;
  const render = settings(palette, {
    colourLooks: {
      colour_01: { pattern: "plates", seed: 0, axis: "" },
      colour_02: { pattern: "grain", seed: 7, axis: "y" },
      colour_03: { pattern: "strata", seed: 0, axis: "x" },
      colour_04: { pattern: "plates", seed: 0, axis: "z" },
    },
  });
  // A bare built-in name is written directly; a seed or axis makes a named look.
  assert.equal(render.role_looks.colour_01, "plates");
  assert.equal(render.role_looks.colour_02, "colour_02_look");
  assert.deepEqual(render.looks.colour_02_look, { pattern: "grain", seed: 7, axis: "y" });
  assert.deepEqual(render.looks.colour_03_look, { pattern: "strata", axis: "x" });
  // The axis only means something for grain and strata.
  assert.equal(render.role_looks.colour_04, "plates");
  assert.equal(Object.keys(render.looks).length, 2);
  assert.equal(formatVersion(render), "1.5.0");
  const { p, prepared } = await setup();
  assert.equal(p.scene(prepared, p.sample(prepared, null, 0), render).format_version, "1.5.0");
});

test("surfaces_are_written_only_when_set", async () => {
  const palette = ROLES;
  const render = settings(palette, {
    surfaces: { colour_01: { metallic: 0.8, roughness: 0.35 }, colour_02: { metallic: 0, roughness: 1 } },
  });
  assert.deepEqual(render.surfaces, { colour_01: { metallic: 0.8, roughness: 0.35 } });
  const plain = settings(palette, { surfaces: { colour_01: { metallic: 0, roughness: 1 } } });
  assert.equal("surfaces" in plain, false);
  assert.equal(formatVersion(plain), "1.4.0");
});

test("outline_none_writes_null_and_custom_writes_colour_and_px", async () => {
  const palette = ROLES;
  const render = settings(palette, {
    outlines: {
      colour_01: { mode: "none", colour: [1, 2, 3], px: 1 },
      colour_02: { mode: "custom", colour: [200, 40, 40], px: 3 },
      colour_03: { mode: "default", colour: [9, 9, 9], px: 5 },
    },
  });
  assert.deepEqual(render.role_outlines, { colour_01: null, colour_02: { color: [200, 40, 40], px: 3 } });
  assert.equal(formatVersion(render), "1.5.0");
});

test("separation_by_part_and_by_colour", async () => {
  const palette = ROLES;
  const by = (value) => settings(palette, { separation: { by: value, colour: [10, 8, 12], px: 2 } });
  assert.deepEqual(by("part").separation, { by: "part", color: [10, 8, 12], px: 2 });
  assert.deepEqual(by("role").separation, { by: "role", color: [10, 8, 12], px: 2 });
  assert.equal("separation" in by("off"), false);
  assert.equal(formatVersion(by("off")), "1.4.0");
  assert.equal(formatVersion(by("role")), "1.5.0");
});

test("untouched_settings_keep_format_1_4_and_the_same_bytes", async () => {
  const { p, palette, prepared } = await setup();
  const frame = p.sample(prepared, p.clips[0], 0);
  const text = (render) => p.sceneText(prepared, frame, render);
  const plain = text(renderSettings(LOOK, palette));
  // Settings at their defaults write nothing, whatever the page passes in.
  const idle = text(settings(palette, {
    colourLooks: { colour_01: { pattern: "", seed: 5, axis: "x" } },
    surfaces: { colour_01: { metallic: 0, roughness: 1 } },
    outlines: { colour_01: { mode: "default", colour: [1, 2, 3], px: 4 } },
    separation: { by: "off", colour: [1, 2, 3], px: 4 },
  }));
  assert.equal(idle, plain);
  assert.equal(JSON.parse(plain).format_version, "1.4.0");
  // The bytes a page without these controls wrote before.
  assert.equal(createHash("sha256").update(plain).digest("hex"),
    "db954f7c33c3740e0be504e2986fd4c7fa581157261547007e588012cda284d4");
});

test("the_specular_sheet_comes_with_the_passes", async () => {
  const pool = await LocalPool.start({ wasm: wasmBytes(), size: 1 });
  const { p, palette, prepared } = await setup();
  const metallic = settings(palette, {
    lighting: "sun",
    surfaces: Object.fromEntries(Object.keys(palette).map((role) => [role, { metallic: 1, roughness: 0.2 }])),
  });
  const rendered = await p.render(pool, prepared, { times: [0], views: [metallic], passes: true });
  const sheets = await p.pack(pool, rendered.cells, { columns: 1 });
  assert.deepEqual(sheets.map((s) => s.pass), ["color", "normal", "depth", "part_id", "emission", "specular"]);
  const specular = sheets[5].sheet.rgba;
  assert.ok(specular.some((byte, i) => i % 4 === 3 && byte > 0), "the specular sheet has gloss somewhere");
  assert.ok(sheets[5].png.length > 0);
  // A matte model has nothing in it; without passes there is no such sheet.
  const matte = await p.render(pool, prepared, { times: [0], views: [renderSettings(LOOK, palette)], passes: true });
  const [, , , , , flat] = await p.pack(pool, matte.cells, { columns: 1 });
  assert.ok(flat.sheet.rgba.every((byte) => byte === 0));
  const colourOnly = await p.render(pool, prepared, { times: [0], views: [metallic] });
  assert.equal(colourOnly.cells[0].images.length, 1);
  assert.equal((await p.pack(pool, colourOnly.cells, { columns: 1 })).length, 1);
});
