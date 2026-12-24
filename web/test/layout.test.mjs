// CONTRACT
// Sheet layouts, format 2 sidecars and files for engines on the page (docs/sheet.md,
// docs/export.md).

import assert from "node:assert/strict";
import { test } from "node:test";
import { Engine } from "../src/engine.js";
import { fromSettings, resolve, toProfile, updateProfile } from "../src/profile.js";
import { cliNote, sidecar } from "../src/sheet.js";
import { wasmBytes } from "./helpers.mjs";

const engine = await Engine.load(wasmBytes());
const solid = (w, h, value, origin) => ({ width: w, height: h, origin, rgba: new Uint8Array(w * h * 4).fill(value) });
const FRAMES = [solid(2, 3, 7, [0, 3]), solid(4, 2, 9, [2, 2]), solid(2, 2, 5, [1, 2]), solid(2, 2, 4, [1, 2])];

const describe = (sheet, extra = {}) => sidecar({
  base: "fox_Walk", model: "fox", clip: "Walk", sheet, scale: 2, fps: 8, times: [0, 0.125], loop: true,
  views: [{ camera: { kind: "tilt", rotation_steps: 0, turn: { step: 0, of: 8 } } }, { camera: { kind: "tilt", rotation_steps: 0, turn: { step: 2, of: 8 } } }],
  names: ["tilt_down", "tilt_right"], grid: {}, size: [1, 1, 1], passes: ["normal"], normalSpace: "screen", version: "test", ...extra,
});

test("a layout and the scale reach the packed sheet", () => {
  const plain = engine.packSheet(FRAMES, { lines: [2, 2] });
  assert.deepEqual([plain.width, plain.height, plain.cellWidth, plain.cellHeight, plain.columns], [8, 6, 4, 3, 2]);
  assert.deepEqual(plain.origin, [2, 3]);
  assert.deepEqual([plain.margin, plain.spacing], [0, 0]);
  assert.deepEqual(plain.frames[1], { x: 4, y: 1, width: 4, height: 2 });
  assert.deepEqual(plain.cells, [{ x: 0, y: 0 }, { x: 4, y: 0 }, { x: 0, y: 3 }, { x: 4, y: 3 }]);

  const layout = { cell: [6, 5], anchor: [3, 4], extrude: 1, spacing: 1, max_size: 64, power_of_two: true };
  const sheet = engine.packSheet(FRAMES, { lines: [2, 2], layout, scale: 2 });
  assert.deepEqual([sheet.width, sheet.height, sheet.cellWidth, sheet.cellHeight, sheet.columns], [64, 32, 12, 10, 2]);
  assert.deepEqual(sheet.origin, [6, 8]);
  assert.deepEqual([sheet.margin, sheet.spacing], [2, 6]);
  assert.equal(sheet.rgba.length, sheet.width * sheet.height * 4);
  assert.throws(() => engine.packSheet(FRAMES, { lines: [2, 2], layout: { cell: [2, 2] } }), /2x2/);
  assert.throws(() => engine.packSheet(FRAMES, { lines: [2, 2], layout: { anchor: [2, 2] } }), /cell/);
  assert.throws(() => engine.packSheet(FRAMES, { lines: [2, 1] }), /frames/);
});

test("the sidecar says where every frame is", () => {
  const layout = { extrude: 1, max_size: 30 };
  const sheet = engine.packSheet(FRAMES, { lines: [2, 2], layout, scale: 2 });
  assert.equal(sheet.columns, 2);
  const data = describe(sheet);
  assert.equal(data.format, 2);
  assert.deepEqual([data.margin, data.spacing, data.columns], [2, 4, 2]);
  assert.deepEqual(data.clips, [{ name: "Walk", first: 0, frame_count: 2, fps: 8, loop: true, times: [0, 0.125] }]);
  assert.deepEqual(data.frames, [{ x: 2, y: 2 }, { x: 14, y: 2 }, { x: 2, y: 12 }, { x: 14, y: 12 }]);
  assert.deepEqual(data.frame_offsets[1], { x: 0, y: 2 });
  assert.deepEqual([data.frame_size, data.origin, data.image_size], [[8, 6], [4, 6], [24, 20]]);
  assert.equal(data.normal_space, "screen");
  assert.deepEqual(data.rows[1], { row: 1, name: "tilt_right", camera: "tilt", rotation_steps: 0, turn: { step: 2, of: 8 } });
  const still = describe(sheet, { clip: undefined, times: [0], loop: false, passes: [] });
  assert.equal(still.clips[0].name, "still");
  assert.equal("normal_space" in still, false);
});

test("files for engines come from the sidecar and the sheet", () => {
  const known = engine.formats();
  assert.deepEqual(known.map((f) => f.id), ["aseprite", "texturepacker", "godot", "gamemaker", "rpgmaker", "tiled"]);
  assert.ok(known.every((f) => f.label));
  const sheet = engine.packSheet(FRAMES, { lines: [2, 2] });
  const data = describe(sheet, { scale: 1 });
  const files = engine.exportSheet({ sidecar: data, name: "fox_Walk", formats: ["godot", "gamemaker"], image: sheet });
  assert.deepEqual(files.map((f) => f.name), ["fox_Walk.tres", "fox_Walk_down_strip2.png", "fox_Walk_right_strip2.png", "fox_Walk.gamemaker.txt"]);
  const text = new TextDecoder().decode(files[0].bytes);
  assert.match(text, /&"Walk_right"/);
  assert.match(text, /fox_Walk_normal\.png/);
  assert.deepEqual([...files[1].bytes.subarray(16, 24)], [0, 0, 0, 8, 0, 0, 0, 3], "a PNG of 8 by 3");
  // The strip of the second row, drawn again as a sheet of its own.
  const own = engine.packSheet([{ ...solid(8, 3, 0, [0, 0]), rgba: sheet.rgba.slice(8 * 3 * 4) }], { lines: [1] });
  assert.deepEqual(files[2].bytes, engine.png(own.width, own.height, own.rgba, 1));
  assert.throws(() => engine.exportSheet({ sidecar: data, name: "fox_Walk", formats: ["rpgmaker"], image: sheet }), /tilt_left/);
  assert.throws(() => engine.exportSheet({ sidecar: data, name: "fox_Walk", formats: ["flash"], image: sheet }), /flash/);
});

/** The page's settings, as its form reads them. */
const PAGE = {
  fps: 8, loop: true, inPlace: false, facing: "+z", size: 3, fitBy: "longest", voxels: 16, seed: 0, topology: "solid_fallback",
  colourCount: 1, names: ["skin"], colours: [[1, 2, 3]], colourLooks: {}, surfaces: {}, outlines: {},
  separation: { by: "off", colour: [16, 14, 20], px: 1 }, angles: ["tilt_down"], tiltView: "three_quarter",
  tilePx: 32, splatPx: 2, paddingPx: 2, outline: true, outlineColour: [16, 14, 20], outlinePx: 0, sort: "part", lockColours: [], lockDither: false,
  lighting: "faces", lightSteps: 0, speckle: "fnv", ascii: false, asciiRamp: "ascii", asciiCell: 4, asciiDither: false, asciiBackground: false,
  passes: false, normalSpace: "world", scale: 1, layout: {}, exports: [],
};
const OPTIONS = { name: "Game", file: "fox.glb", clip: "Walk" };
const LAYOUT = { max_size: 2048, cell: [64, 96], anchor: [32, 80], spacing: 1, extrude: 2, power_of_two: true };

test("a profile keeps the layout and the engine files", () => {
  const plain = toProfile(PAGE, OPTIONS).profile;
  assert.equal("exports" in plain || "sheet" in (plain.settings ?? {}), false);
  const { profile } = toProfile({ ...PAGE, layout: LAYOUT, exports: ["godot", "tiled"] }, OPTIONS);
  assert.deepEqual(profile.settings.sheet, LAYOUT);
  assert.deepEqual(profile.exports, ["godot", "tiled"]);
  const text = JSON.stringify(profile);
  assert.deepEqual(engine.profile(text).exports, ["godot", "tiled"]);
  const { page, missing } = fromSettings(engine.profileSettings(text, { model: "fox" }));
  assert.deepEqual([page.layout, missing], [LAYOUT, []]);
  assert.deepEqual(fromSettings(engine.profileSettings(JSON.stringify(plain), { model: "fox" })).page.layout, {});
  // The page renders one clip at a time.
  const together = structuredClone(profile);
  together.settings.sheet.together = true;
  const loaded = fromSettings(engine.profileSettings(JSON.stringify(together), { model: "fox" }));
  assert.deepEqual([loaded.page.layout, loaded.missing], [LAYOUT, ["sheet.together"]]);
});

test("saving into an opened profile changes the layout and the engine files alone", () => {
  const opened = { profile: 1, exports: ["godot"], settings: { sheet: { max_size: 1024, spacing: 2, together: true } }, models: [{ file: "fox.glb" }] };
  const at = (extra) => resolve(engine, { ...PAGE, ...extra }, OPTIONS);
  const before = at({ layout: { max_size: 1024, spacing: 2 } });
  const save = (layout, exports) => {
    const out = updateProfile(opened, { model: 0, before, after: at({ layout }), exports });
    engine.profileSettings(JSON.stringify(out), { model: "fox" });
    return out;
  };
  assert.deepEqual(save({ max_size: 1024, spacing: 2 }, ["godot"]), opened);
  assert.deepEqual(save({ max_size: 1024, spacing: 2 }, undefined), opened);
  const bigger = save({ max_size: 4096, spacing: 2, extrude: 1 }, ["tiled", "godot"]);
  assert.deepEqual(bigger.settings.sheet, { max_size: 4096, spacing: 2, extrude: 1, together: true });
  assert.deepEqual(bigger.exports, ["tiled", "godot"]);
  const none = save({}, []);
  assert.equal("exports" in none, false);
  const left = engine.profileSettings(JSON.stringify(none), { model: "fox" });
  assert.deepEqual(left.sheet, { together: true });
});

test("the note for the command line has the layout", () => {
  const note = cliNote({ base: "fox_Walk", rows: 1, columns: 8, scale: 1, passes: false, layout: LAYOUT });
  assert.match(note, /--max-size 2048 --cell 64x96 --anchor 32,80 --spacing 1 --extrude 2 --power-of-two/);
  assert.doesNotMatch(cliNote({ base: "fox_Walk", rows: 1, columns: 8, scale: 1, passes: false, layout: {} }), /--cell|--spacing/);
});
