// From a loaded three.js model to frames and sheets, without a browser.

import assert from "node:assert/strict";
import { test } from "node:test";
import * as THREE from "three";
import { clusterColours } from "../src/colours.js";
import { Engine } from "../src/engine.js";
import { LocalPool } from "../src/pool.js";
import { colourRole, Project } from "../src/project.js";
import { rotationAndScale, stableId } from "../src/sampler.js";
import { partRoles, renderSettings, short } from "../src/scene.js";
import { parseGlb, wasmBytes } from "./helpers.mjs";
import { rigidModel, skinnedModel } from "./models.mjs";

const LOOK = {
  camera: "iso", tilePx: 32, splatPx: 2, paddingPx: 2, outline: true, outlineColour: [16, 14, 20], outlinePx: 0,
  lighting: "faces", lightSteps: 0, normalSpace: "world", speckle: "fnv", ascii: false,
};

async function project(model) {
  return new Project({ ...(await parseGlb(model)), name: "test" });
}

function palette(p, count = 8) {
  return Object.fromEntries(p.palette(count).palette.map((entry, i) => [colourRole(i), entry.rgb]));
}

function bounds(positions) {
  const lo = [Infinity, Infinity, Infinity];
  const hi = [-Infinity, -Infinity, -Infinity];
  for (let i = 0; i < positions.length; i += 3) {
    for (let k = 0; k < 3; k++) {
      lo[k] = Math.min(lo[k], positions[i + k]);
      hi[k] = Math.max(hi[k], positions[i + k]);
    }
  }
  return { lo, hi };
}

test("a glTF mesh split by material stays one part; separately animated meshes do not", async () => {
  const p = await project(rigidModel());
  assert.deepEqual(p.rig.parts.map((part) => part.id), ["Body", "Arm", "Marker"]);
  const [body] = p.rig.parts;
  assert.equal(body.members.length, 2);
  assert.equal(body.triangles.length / 3, 12);
  assert.ok(p.rig.parts.every((part) => !part.deformed));
  // The body's two materials survive as two colours of one part.
  const roles = partRoles(p.palette(8).assignment[0], p.palette(8).palette.map((_, i) => colourRole(i)));
  assert.equal(roles.roleTable.length, 1);
  assert.equal(roles.triangleRoles.filter((r) => r === 1).length, 2);
});

test("the fit stands the model on the origin at the asked size, facing +X", async () => {
  const p = await project(skinnedModel());
  for (const [by, size] of [["longest", 3], ["height", 1.5]]) {
    const fit = p.rig.fit({ size, by });
    p.rig.pose(null, 0);
    const { lo, hi } = bounds(p.rig.positions(p.rig.parts[0], fit.matrix));
    assert.ok(Math.abs(hi[2] - size) < 1e-9 && Math.abs(lo[2]) < 1e-9, `${by}: z ${lo[2]}..${hi[2]}`);
    assert.ok(Math.abs(lo[0] + hi[0]) < 1e-9 && Math.abs(lo[1] + hi[1]) < 1e-9);
  }
  // glTF +Z (the model's front) becomes +X; facing +X turns the model a quarter turn.
  const front = new THREE.Vector3(0, 0, 1).transformDirection(p.rig.fit({}).matrix);
  assert.ok(front.distanceTo(new THREE.Vector3(1, 0, 0)) < 1e-12);
  const side = new THREE.Vector3(1, 0, 0).transformDirection(p.rig.fit({ facing: "+x" }).matrix);
  assert.ok(side.distanceTo(new THREE.Vector3(1, 0, 0)) < 1e-12);
});

test("rigid parts keep one mesh while they move; a part scaled to nothing has none", async () => {
  const p = await project(rigidModel());
  const prepared = p.prepare({ size: 2 });
  const clip = p.clips[0];
  const frames = p.rig.frameTimes(clip, { fps: 8 }).times.map((t) => p.sample(prepared, clip, t));
  assert.equal(frames.length, 8);
  const keys = (i) => new Set(frames.map((f) => f.parts[i].mesh.key));
  assert.equal(keys(0).size, 1, "the body never changes");
  assert.equal(keys(1).size, 1, "the arm only turns");
  assert.equal(keys(2).size, 2, "the marker is there, then scaled away");
  const arm = new Set(frames.map((f) => f.parts[1].transform.join()));
  assert.ok(arm.size > 4, "the arm's transform follows the swing");
  const hidden = frames.find((f) => f.data[2].triangles.length === 0);
  assert.ok(hidden && hidden.data[2].positions.length === 0);
  // A rigid part's transform is a rotation and a translation; scale is in its vertices.
  const m = new THREE.Matrix4().fromArray(frames[3].parts[1].transform).transpose();
  const { scale } = rotationAndScale(m);
  assert.ok(scale.every((s) => Math.abs(s - 1) < 1e-6), String(scale));
});

test("in place removes the walk but keeps the bend", async () => {
  const p = await project(skinnedModel());
  const prepared = p.prepare({ size: 2 });
  const clip = p.clips[0];
  const centre = (frame) => {
    const { lo, hi } = bounds(frame.data[0].positions);
    return [0, 1, 2].map((k) => (lo[k] + hi[k]) / 2);
  };
  const still = centre(p.sample(prepared, clip, 0, { inPlace: true }));
  const end = centre(p.sample(prepared, clip, 0.9, { inPlace: true }));
  const walked = centre(p.sample(prepared, clip, 0.9));
  // The root walks 2 units = 2 tiles along the model's front, scene +X, at 2/2 scale.
  assert.ok(walked[0] - still[0] > 1.5, `walked ${walked[0] - still[0]}`);
  assert.ok(Math.abs(end[0] - walked[0] + 1.8) < 1e-6, `in place ${end[0]} vs ${walked[0]}`);
  assert.ok(Math.abs(end[1] - still[1]) < 1e-9);
  // The bend tips the top forward, so the bar's top moves while its base stays.
  assert.ok(Math.abs(end[2] - still[2]) > 0.05);
});

test("rendering is repeatable and matches the written scene files", async () => {
  const pool = await LocalPool.start({ wasm: wasmBytes(), size: 2 });
  const engine = await Engine.load(wasmBytes());
  for (const model of [rigidModel(), skinnedModel()]) {
    const p = await project(model);
    const prepared = p.prepare({ size: 2 });
    const clip = p.clips[0];
    const { times } = p.rig.frameTimes(clip, { fps: 6 });
    const views = [0, 1].map((turns) => renderSettings(LOOK, palette(p), turns));
    const first = await p.render(pool, prepared, { clip, times, views, passes: true });
    const again = await p.render(pool, prepared, { clip, times, views, passes: true });
    assert.deepEqual(again.cells, first.cells);
    assert.equal(first.cells.length, times.length * 2);
    assert.ok(first.range && first.range.far < first.range.near);
    // Each written scene renders to the same pixels in a fresh renderer.
    for (const [v, view] of views.entries()) {
      for (const [f, frame] of first.frames.entries()) {
        const handle = engine.buildScene(p.sceneText(prepared, frame, view));
        const cell = first.cells[v * times.length + f];
        const alone = engine.render(handle, { passes: true, depthRange: first.range });
        assert.deepEqual(alone, cell);
        engine.removeScene(handle);
      }
    }
    const sheets = await p.pack(pool, first.cells, { columns: times.length, scale: 2 });
    assert.deepEqual(sheets.map((s) => s.pass), ["color", "normal", "depth", "part_id", "emission"]);
    const { sheet } = sheets[0];
    assert.equal(sheet.width, sheet.cellWidth * times.length);
    assert.equal(sheet.height, sheet.cellHeight * 2);
    assert.deepEqual([...sheets[0].png.subarray(1, 4)], [0x50, 0x4e, 0x47]);
  }
});

test("a cancelled render stops and frees what it built", async () => {
  const pool = await LocalPool.start({ wasm: wasmBytes(), size: 1 });
  const p = await project(rigidModel());
  const prepared = p.prepare({ size: 2 });
  const controller = new AbortController();
  const clip = p.clips[0];
  const render = p.render(pool, prepared, {
    clip, times: p.rig.frameTimes(clip, { fps: 24 }).times, views: [renderSettings(LOOK, palette(p))],
    signal: controller.signal, onProgress: () => controller.abort(),
  });
  await assert.rejects(render, { name: "AbortError" });
  // Later renders still work.
  const after = await p.render(pool, prepared, { clip, times: [0], views: [renderSettings(LOOK, palette(p))] });
  assert.equal(after.cells.length, 1);
});

test("render errors reach the caller", async () => {
  const pool = await LocalPool.start({ wasm: wasmBytes(), size: 1 });
  const p = await project(rigidModel());
  // A voxel far smaller than the model asks for more cells than one part may span.
  const prepared = p.prepare({ size: 64, voxelSize: 1 / 4096 });
  await assert.rejects(p.render(pool, prepared, { views: [renderSettings(LOOK, palette(p))] }), /exceeding the limit/);
});

test("colour groups are stable and heaviest first", () => {
  const colours = [Uint8Array.of(255, 0, 0, 250, 0, 0, 0, 0, 255, 0, 0, 250, 0, 255, 0)];
  const weights = [Float64Array.of(4, 3, 2, 1, 0.5)];
  const exact = clusterColours(colours, weights, 8);
  assert.deepEqual(exact.palette.map((e) => e.rgb), [[255, 0, 0], [250, 0, 0], [0, 0, 255], [0, 0, 250], [0, 255, 0]]);
  const merged = clusterColours(colours, weights, 3);
  assert.equal(merged.palette.length, 3);
  assert.deepEqual([...merged.assignment[0]], [0, 0, 1, 1, 2]);
  assert.deepEqual(clusterColours(colours, weights, 3), merged);
  const total = merged.palette.reduce((sum, e) => sum + e.weight, 0);
  assert.ok(Math.abs(total - 1) < 1e-12);
});

test("scene numbers keep their float32 value and IDs stay readable", () => {
  for (const x of [0.1, 1 / 3, -2.5e-7, 123456.789, 0.70710678118]) {
    assert.equal(Math.fround(short(x)), Math.fround(x));
    assert.ok(String(short(x)).replace(/^-|e.*$/g, "").replace(".", "").replace(/^0+/, "").length <= 9);
  }
  assert.equal(stableId(" Mage Body.001 "), "Mage_Body_001");
  assert.equal(stableId("***"), "part");
});
