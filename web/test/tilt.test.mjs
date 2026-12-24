// CONTRACT
// Top-down angles, eight directions, drawing order and the palette lock: what the page
// writes into a scene, and what the renderer makes of it.

import assert from "node:assert/strict";
import { test } from "node:test";
import { Engine } from "../src/engine.js";
import { LocalPool } from "../src/pool.js";
import { colourRole, Project } from "../src/project.js";
import { ANGLE_SETS, ANGLES, angleSettings, formatVersion, renderSettings, TILT_VIEWS } from "../src/scene.js";
import { sidecar } from "../src/sheet.js";
import { parseGlb, wasmBytes } from "./helpers.mjs";
import { rigidModel } from "./models.mjs";

const LOOK = {
  camera: "iso", tilePx: 32, splatPx: 2, paddingPx: 2, outline: true, outlineColour: [16, 14, 20], outlinePx: 0,
  lighting: "faces", lightSteps: 0, normalSpace: "world", speckle: "fnv", ascii: false,
};
const PALETTE = { colour_01: [200, 40, 40] };
const EIGHT = ["down", "down_right", "right", "up_right", "up", "up_left", "left", "down_left"].map((d) => `tilt_${d}`);
const angle = (id) => ANGLES.find((a) => a.id === id);
const look = (extra) => ({ ...LOOK, ...extra });

async function setup() {
  const p = new Project({ ...(await parseGlb(rigidModel())), name: "test" });
  const palette = Object.fromEntries(p.palette(8).palette.map((entry, i) => [colourRole(i), entry.rgb]));
  return { p, palette, prepared: p.prepare({ size: 2 }), pool: await LocalPool.start({ wasm: wasmBytes(), size: 2 }) };
}

test("the older angles are written as before", () => {
  for (const a of ANGLES.filter((x) => !x.turn)) {
    const render = angleSettings(look(), PALETTE, a);
    assert.deepEqual(render, renderSettings(look(), PALETTE, a.turns, a.kind));
    assert.deepEqual(render.camera, { kind: a.kind, rotation_steps: a.turns });
    assert.equal(formatVersion(render), "1.4.0");
  }
  assert.deepEqual(ANGLE_SETS.iso, ["iso_front_right", "iso_back_right", "iso_back_left", "iso_front_left"]);
});

test("eight top-down directions turn a tilted camera", () => {
  assert.deepEqual(ANGLE_SETS.tilt8, EIGHT);
  assert.deepEqual(ANGLE_SETS.tilt4, ["tilt_down", "tilt_right", "tilt_up", "tilt_left"]);
  EIGHT.forEach((id, step) => {
    assert.equal(angle(id).group, "tilt");
    const render = angleSettings(look(), PALETTE, angle(id));
    assert.deepEqual(render.camera, { kind: "tilt", rotation_steps: 0, ground: 0.5, turn: { step, of: 8 } });
    assert.equal(formatVersion(render), "1.6.0");
  });
  for (const [id, { ground, height }] of Object.entries(TILT_VIEWS)) {
    const { camera } = angleSettings(look({ tiltView: id }), PALETTE, angle("tilt_down"));
    assert.equal(camera.ground, ground);
    assert.equal(camera.height, height);
  }
  assert.deepEqual(Object.keys(TILT_VIEWS), ["low", "three_quarter", "high", "oblique"]);
  assert.deepEqual([TILT_VIEWS.oblique.ground, TILT_VIEWS.oblique.height], [1, 1]);
});

test("the isometric camera has its in-between directions too", () => {
  assert.deepEqual(ANGLE_SETS.iso8, [
    "iso_front_right", "iso_right", "iso_back_right", "iso_back", "iso_back_left", "iso_left", "iso_front_left", "iso_front",
  ]);
  for (const [id, step] of [["iso_right", 1], ["iso_back", 3], ["iso_left", 5], ["iso_front", 7]]) {
    assert.deepEqual(angleSettings(look(), PALETTE, angle(id)).camera, { kind: "iso", rotation_steps: 0, turn: { step, of: 8 } });
  }
});

test("drawing order and palette lock are written only when set", () => {
  const plain = angleSettings(look({ sort: "part", lockColours: [] }), PALETTE, ANGLES[0]);
  assert.equal("sort" in plain || "palette_lock" in plain, false);
  const set = angleSettings(look({ sort: "splat", lockColours: [[1, 2, 3], [4, 5, 6]], lockDither: true }), PALETTE, ANGLES[0]);
  assert.equal(set.sort, "splat");
  assert.deepEqual(set.palette_lock, { colors: [[1, 2, 3], [4, 5, 6]], dither: "ordered" });
  assert.equal(formatVersion(set), "1.6.0");
  const hard = angleSettings(look({ lockColours: [[1, 2, 3]], lockDither: false }), PALETTE, ANGLES[0]);
  assert.deepEqual(hard.palette_lock, { colors: [[1, 2, 3]] });
});

test("a sheet of eight directions keeps to the locked colours", async () => {
  const { p, palette, prepared, pool } = await setup();
  const colours = [[20, 12, 28], [133, 149, 161], [210, 170, 153], [208, 70, 72]];
  const views = EIGHT.map((id) => angleSettings(look({ lockColours: colours, lockDither: true, sort: "splat" }), palette, angle(id)));
  const { cells } = await p.render(pool, prepared, { times: [0], views });
  assert.equal(cells.length, 8);
  const allowed = new Set(colours.map(String));
  for (const cell of cells) {
    const rgba = cell.images[0];
    for (let i = 0; i < rgba.length; i += 4) {
      if (rgba[i + 3]) assert.ok(allowed.has(String([rgba[i], rgba[i + 1], rgba[i + 2]])));
    }
  }
  const images = cells.map((cell) => Buffer.from(cell.images[0]).toString("base64"));
  assert.ok(new Set(images).size > 4, "the directions differ");

  const [colour] = await p.pack(pool, cells, { columns: 1 });
  const data = sidecar({
    base: "test_still", model: "test", sheet: colour.sheet, scale: 1, fps: 1, times: [0], loop: false, views, names: EIGHT,
    grid: {}, size: prepared.fit.size, passes: [], version: "test",
  });
  assert.deepEqual(data.rows[3], { row: 3, name: "tilt_up_right", camera: "tilt", rotation_steps: 0, turn: { step: 3, of: 8 } });
});

test("the engine reads palette files", async () => {
  const engine = await Engine.load(wasmBytes());
  const bytes = (text) => new TextEncoder().encode(text);
  assert.deepEqual(engine.palette(bytes("#1a1c2c\n5d275d\n")), [[26, 28, 44], [93, 39, 93]]);
  assert.deepEqual(engine.palette(bytes("GIMP Palette\n1 2 3 night\n")), [[1, 2, 3]]);
  const image = engine.png(2, 1, new Uint8Array([9, 8, 7, 255, 6, 5, 4, 255]));
  assert.deepEqual(engine.palette(image), [[9, 8, 7], [6, 5, 4]]);
  assert.throws(() => engine.palette(bytes("no colours here")), /line 1/);
  // An error leaves the engine usable.
  assert.deepEqual(engine.palette(bytes("ffffff")), [[255, 255, 255]]);
});
