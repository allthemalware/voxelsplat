// The renderer compiled to WebAssembly gives the same bytes as the native renderer.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { Engine, EngineError, encodeMesh } from "../src/engine.js";
import { ROOT, wasmBytes } from "./helpers.mjs";

const trap = () => JSON.parse(readFileSync(join(ROOT, "fixtures", "trap.scene.json"), "utf8"));

// The golden images of crates/voxelsplat-core/tests/golden.rs and their settings.
const GOLDENS = [
  ["trap_iso0", "iso", 0, "nearest"],
  ["trap_iso1", "iso", 1, "nearest"],
  ["trap_side", "side", 0, "nearest"],
  ["trap_front", "front", 0, "nearest"],
  ["trap_top", "top", 0, "nearest"],
  ["trap_iso0_stable", "iso", 0, "stable"],
  ["trap_iso1_stable", "iso", 1, "stable"],
  ["trap_side_stable", "side", 0, "stable"],
];

test("golden images come out byte for byte", async () => {
  const engine = await Engine.load(wasmBytes());
  for (const [name, kind, steps, snap] of GOLDENS) {
    const scene = trap();
    scene.render = { camera: { kind, rotation_steps: steps }, snap };
    const handle = engine.buildScene(scene);
    const frame = engine.render(handle);
    const png = engine.png(frame.width, frame.height, frame.images[0]);
    const golden = readFileSync(join(ROOT, "fixtures", "golden", `${name}.png`));
    assert.deepEqual(Buffer.from(png), golden, name);
    engine.removeScene(handle);
  }
});

test("uploaded meshes render like inline ones, in every pass", async () => {
  const engine = await Engine.load(wasmBytes());
  const scene = trap();
  const inline = engine.render(engine.buildScene(scene), { passes: true });
  const parts = scene.parts.map((part) => ({
    ...part,
    mesh: engine.addMesh(encodeMesh({
      positions: Float32Array.from(part.mesh.positions),
      triangles: Uint32Array.from(part.mesh.triangles),
      roleTable: part.mesh.role_table ?? [],
      triangleRoles: part.mesh.triangle_roles ? Uint32Array.from(part.mesh.triangle_roles) : null,
    })),
  }));
  const handle = engine.buildScene({ ...scene, parts });
  const uploaded = engine.render(handle, { passes: true });
  assert.equal(uploaded.images.length, 5);
  assert.deepEqual(uploaded, inline);

  const range = engine.depthRange(handle);
  assert.ok(range.far < range.near);
  const wide = engine.render(handle, { passes: true, depthRange: { far: range.far - 1, near: range.near + 1 } });
  assert.deepEqual(wide.images[0], inline.images[0]);
  assert.notDeepEqual(wide.images[2], inline.images[2]);
});

test("new settings render another view of a built scene", async () => {
  const engine = await Engine.load(wasmBytes());
  const scene = trap();
  const handle = engine.buildScene(scene);
  engine.setSettings(handle, { camera: { kind: "side" } });
  const side = engine.render(handle);
  const fresh = engine.render(engine.buildScene({ ...scene, render: { camera: { kind: "side" } } }));
  assert.deepEqual(side, fresh);
});

test("sheets pack like the CLI and PNGs scale by whole pixels", async () => {
  const engine = await Engine.load(wasmBytes());
  const solid = (w, h, value, origin) => ({ width: w, height: h, origin, rgba: new Uint8Array(w * h * 4).fill(value) });
  const sheet = engine.packSheet([solid(2, 3, 7, [0, 3]), solid(4, 2, 9, [2, 2])], { lines: [2] });
  assert.deepEqual([sheet.width, sheet.height, sheet.cellWidth, sheet.cellHeight], [8, 3, 4, 3]);
  assert.deepEqual(sheet.origin, [2, 3]);
  assert.deepEqual(sheet.frames, [{ x: 2, y: 0, width: 2, height: 3 }, { x: 4, y: 1, width: 4, height: 2 }]);
  const png = engine.png(1, 1, Uint8Array.of(1, 2, 3, 255), 3);
  assert.deepEqual([...png.subarray(16, 24)], [0, 0, 0, 3, 0, 0, 0, 3]);
});

test("errors carry the renderer's message and leave it working", async () => {
  const engine = await Engine.load(wasmBytes());
  assert.throws(() => engine.buildScene("{"), (e) => e instanceof EngineError && /invalid scene/.test(e.message));
  const scene = trap();
  scene.parts[0].mesh = 99;
  assert.throws(() => engine.buildScene(scene), /unknown mesh 99/);
  assert.throws(() => engine.addMesh(new Uint8Array(3)), /input ends early/);
  assert.throws(() => engine.setSettings(1234, {}), /unknown scene/);
  assert.equal(engine.render(engine.buildScene(trap())).images.length, 1);
  assert.equal(engine.info().format_version, "1.6.0");
});
