// CONTRACT
// Game profiles on the page: what the settings save as, what a profile loads as, and
// reading a screenshot.

import assert from "node:assert/strict";
import { test } from "node:test";
import { Engine } from "../src/engine.js";
import { fromSettings, resolve, toProfile, updateProfile } from "../src/profile.js";
import { ANGLE_SETS, LIGHTINGS } from "../src/scene.js";
import { wasmBytes } from "./helpers.mjs";

/** The page's settings, as its form reads them. */
const PAGE = {
  fps: 8, loop: true, inPlace: false,
  facing: "-z", size: 1.5, fitBy: "height", voxels: 16, seed: 7, topology: "solid_fallback",
  colourCount: 3, names: ["skin", "cloth", "colour_03"], colours: [[1, 2, 3], [4, 5, 6], [7, 8, 9]],
  colourLooks: { skin: { pattern: "none", seed: 0, axis: "" }, cloth: { pattern: "grain", seed: 4, axis: "x" } },
  surfaces: { skin: { metallic: 0, roughness: 1 }, cloth: { metallic: 0.5, roughness: 0.25 } },
  outlines: {}, separation: { by: "off", colour: [16, 14, 20], px: 1 },
  angles: ANGLE_SETS.tilt8, tiltView: "high",
  tilePx: 16, splatPx: 1, paddingPx: 1, outline: true, outlineColour: [26, 28, 44], outlinePx: 0,
  sort: "splat", lockColours: [[26, 28, 44], [244, 244, 244]], lockDither: true,
  lighting: "sun", lightSteps: 4, speckle: "fnv",
  ascii: false, asciiRamp: "ascii", asciiCell: 4, asciiDither: false, asciiBackground: false,
  passes: true, normalSpace: "screen", scale: 2,
};
const page = (extra) => ({ ...PAGE, ...extra });
const save = (extra, options) => toProfile(page(extra), { name: "Test game", file: "models/fox.glb", clip: "Walk", ...options });
const engine = await Engine.load(wasmBytes());
const settingsOf = (profile, options) => engine.profileSettings(JSON.stringify(profile), options);

test("the page's settings save as a profile the build command accepts", () => {
  const { profile, left } = save();
  assert.deepEqual(left, []);
  assert.equal(profile.profile, 1);
  assert.equal(profile.name, "Test game");
  assert.deepEqual(profile.palette, ["#1a1c2c", "#f4f4f4"]);
  assert.deepEqual(engine.profile(JSON.stringify(profile)), {
    name: "Test game", variants: [], models: [{ name: "fox", file: "models/fox.glb" }], palettes: [],
  });
  // What belongs to the model stays with the model, so more models can be added by hand.
  const [model] = profile.models;
  assert.deepEqual(Object.keys(model.settings).sort(), ["clips", "facing", "fit_by", "render", "roles", "seed", "size", "topology"]);
  assert.deepEqual(model.settings.clips, [{ name: "Walk", fps: 8, loop: true, in_place: false }]);
  assert.equal("size" in profile.settings || "roles" in profile.settings, false);

  const s = settingsOf(profile, { model: "fox" });
  assert.equal(s.size, 1.5);
  assert.equal(s.directions, 8);
  assert.deepEqual(s.views, [0, 1, 2, 3, 4, 5, 6, 7]);
  assert.deepEqual([s.render.camera.kind, s.render.camera.ground], ["tilt", 0.7]);
  assert.deepEqual(s.render.palette_lock.colors, [[26, 28, 44], [244, 244, 244]]);
  assert.equal(s.render.palette_lock.dither, "ordered");
  assert.equal(s.render.sort, "splat");
  assert.deepEqual(s.passes, ["normal", "depth", "part_id", "emission", "specular"]);
  assert.deepEqual(s.roles, { materials: {}, colour_count: 3, colours: ["skin", "cloth", "colour_03"] });
  assert.deepEqual(s.render.palette.cloth, [4, 5, 6]);
  assert.equal(s.render.role_looks.skin, "none");
  assert.deepEqual(s.render.lighting.lights.length, LIGHTINGS.sun.lighting.lights.length);
});

test("a saved profile loads back as the same settings", () => {
  const cases = [
    {},
    { angles: ANGLE_SETS.iso, lighting: "faces", lightSteps: 0, lockColours: [], lockDither: false, sort: "part", outline: false, passes: false },
    { angles: ["iso_front_right", "iso_right", "iso_front"], outlinePx: 3, voxels: 32 },
    { angles: ["tilt_left"], tiltView: "oblique", ascii: true, asciiRamp: "blocks_shade", asciiCell: 6, asciiDither: true, asciiBackground: true },
    { angles: ["front", "right", "left"], speckle: "gorecraft", normalSpace: "world", separation: { by: "role", colour: [1, 2, 3], px: 2 } },
    { angles: ["top"], outlines: { skin: { mode: "custom", colour: [9, 9, 9], px: 2 } } },
  ];
  for (const extra of cases) {
    const wanted = page(extra);
    const { profile, left } = save(extra);
    assert.deepEqual(left, [], JSON.stringify(extra));
    const { page: loaded, missing } = fromSettings(settingsOf(profile, { model: "fox" }));
    assert.deepEqual(missing, [], JSON.stringify(extra));
    assert.equal(loaded.clip, "Walk");
    for (const key of ["fps", "loop", "inPlace", "facing", "size", "fitBy", "voxels", "seed", "topology", "colourCount", "names",
      "tilePx", "splatPx", "paddingPx", "outline", "outlinePx", "sort", "lockColours", "lockDither", "lighting", "lightSteps",
      "speckle", "ascii", "passes", "normalSpace", "scale"]) {
      assert.deepEqual(loaded[key], wanted[key], `${key} of ${JSON.stringify(extra)}`);
    }
    assert.deepEqual(new Set(loaded.angles), new Set(wanted.angles));
    if (wanted.angles[0].startsWith("tilt")) assert.equal(loaded.tiltView, wanted.tiltView);
    if (wanted.outline) assert.deepEqual(loaded.outlineColour, wanted.outlineColour);
    if (wanted.ascii) {
      for (const key of ["asciiRamp", "asciiCell", "asciiDither", "asciiBackground"]) assert.deepEqual(loaded[key], wanted[key]);
    }
    assert.deepEqual(loaded.palette, { skin: [1, 2, 3], cloth: [4, 5, 6], colour_03: [7, 8, 9] });
    // Saving what was loaded gives the same file again.
    const again = toProfile({ ...wanted, ...loaded, colours: loaded.names.map((n) => loaded.palette[n]) },
      { name: "Test game", file: "models/fox.glb", clip: loaded.clip });
    assert.deepEqual(again.profile, profile);
  }
});

test("a profile holds one camera, so angles of another are named and left out", () => {
  const { profile, left } = save({ angles: ["iso_front_right", "iso_back", "front", "tilt_down"] });
  assert.deepEqual(left, ["front", "tilt_down"]);
  const s = settingsOf(profile, { model: "fox" });
  assert.equal(s.render.camera.kind, "iso");
  assert.deepEqual([s.directions, s.views], [8, [0, 3]]);
  // The flat sides are quarter turns of the front camera; the top is a camera of its own.
  const flat = save({ angles: ["front", "back", "top"] });
  assert.deepEqual(flat.left, ["top"]);
  assert.deepEqual(settingsOf(flat.profile, { model: "fox" }).views, [0, 2]);
});

test("settings the page has no control for are named", () => {
  const profile = {
    profile: 1,
    settings: {
      directions: 16, views: [0, 1, 2], parts: { blade: { strike: true } },
      render: { camera: { kind: "tilt", ground: 0.62 }, lighting: { lights: [{ kind: "sun", direction: [0, 0, -1], strength: 1 }] } },
    },
    models: [{ file: "a.glb" }],
  };
  const { page: loaded, missing } = fromSettings(settingsOf(profile, { model: "a" }));
  assert.deepEqual(missing.sort(), ["directions", "parts", "render.camera.ground", "render.lighting"]);
  // The nearest the page has: every second one of 16 directions, and the closest view.
  assert.deepEqual(loaded.angles, ["tilt_down", "tilt_down_right"]);
  assert.equal(loaded.tiltView, "high");
  assert.equal(loaded.lighting, "faces");
});

test("variants, palette files and profiles without models", () => {
  const text = JSON.stringify({
    profile: 1, palette: "pal/day.hex",
    variants: { day: {}, night: { palette: "pal/night.hex" } },
    models: [{ file: "m/fox.glb" }, { file: "owl.glb", settings: { size: 9 } }],
  });
  const info = engine.profile(text);
  assert.deepEqual(info.variants, ["day", "night"]);
  assert.deepEqual(info.models.map((m) => m.name), ["fox", "owl"]);
  assert.deepEqual(info.palettes, ["pal/day.hex", "pal/night.hex"]);
  const palettes = { "pal/day.hex": [[1, 1, 1]], "pal/night.hex": [[2, 2, 2], [3, 3, 3]] };
  const night = engine.profileSettings(text, { model: "owl", variant: "night", palettes });
  assert.deepEqual(night.render.palette_lock.colors, [[2, 2, 2], [3, 3, 3]]);
  assert.equal(night.size, 9);
  // Without a model: the profile's own settings.
  const own = engine.profileSettings(text, { palettes });
  assert.deepEqual(own.render.palette_lock.colors, [[1, 1, 1]]);
  assert.equal(own.size, 3);
  assert.equal(engine.profileSettings(JSON.stringify({ profile: 1, models: [], settings: { size: 2 } })).size, 2);
  assert.throws(() => engine.profileSettings(text, { model: "fox" }), /pal\/day\.hex/);
  assert.throws(() => engine.profile("{"), /profile/);
  assert.throws(() => engine.profile(JSON.stringify({ profile: 1, modles: [] })), /modles/);
  assert.equal(engine.profileSettings(text, { palettes }).size, 3, "usable after an error");
});

test("a screenshot gives its pixel size, colours and outline", () => {
  // Three outlined boxes of 10 by 14 art pixels, enlarged three times.
  const [sky, ink, skin] = [[120, 170, 200], [30, 26, 40], [220, 160, 120]];
  const [w, h, k] = [48, 24, 3];
  const rgba = new Uint8Array(w * k * h * k * 4);
  for (let y = 0; y < h * k; y++) {
    for (let x = 0; x < w * k; x++) {
      const [ax, ay] = [Math.floor(x / k) - 3, Math.floor(y / k) - 5];
      const [bx, inside] = [ax % 15, ax >= 0 && ax < 45 && ax % 15 < 10 && ay >= 0 && ay < 14];
      const line = bx === 0 || bx === 9 || ay === 0 || ay === 13;
      rgba.set([...(inside ? (line ? ink : skin) : sky), 255], (y * w * k + x) * 4);
    }
  }
  const found = engine.match(engine.png(w * k, h * k, rgba), { colours: 16, tile: 24 });
  assert.equal(found.pixelSize, 3);
  assert.equal(found.exact, true);
  assert.deepEqual(new Set(found.palette.map(String)), new Set([sky, ink, skin].map(String)));
  assert.deepEqual(found.palette[0], sky);
  assert.deepEqual(found.outline, ink);
  assert.throws(() => engine.match(new Uint8Array([1, 2, 3])), /PNG/i);
});

const SHARED = {
  profile: 1,
  name: "Shared",
  palette: "pal/day.hex",
  settings: {
    directions: 16, views: [0, 2, 4],
    render: { camera: { kind: "tilt", ground: 0.62 }, tile_px: 16, outline: [1, 1, 1], lighting: { lights: [{ kind: "sun", direction: [0, 0, -1], strength: 2 }] } },
  },
  variants: { day: {}, night: { palette: "pal/night.hex", settings: { render: { outline: [9, 9, 9] } } } },
  models: [
    { file: "m/fox.glb", settings: { size: 2, parts: { tail: { strike: true } }, render: { outline: null } } },
    { file: "m/owl.glb", settings: { size: 1 } },
  ],
};
const PALETTES = { "pal/day.hex": [[10, 10, 10], [200, 200, 200]], "pal/night.hex": [[0, 0, 40]] };

/** Opens SHARED as the page does, changes settings and saves. */
function edited(model, variant, change) {
  const text = JSON.stringify(SHARED);
  const { page: loaded } = fromSettings(engine.profileSettings(text, { model, variant: variant || undefined, palettes: PALETTES }));
  const options = { file: `${model}.glb`, clip: loaded.clip };
  const form = { ...loaded, colours: loaded.names.map((n) => loaded.palette[n]) };
  const saved = updateProfile(SHARED, {
    model: SHARED.models.findIndex((m) => m.file.includes(model)), variant, name: "Shared",
    before: resolve(engine, form, options), after: resolve(engine, { ...form, ...change }, options),
  });
  engine.profile(JSON.stringify(saved));
  return saved;
}

/** SHARED with `edit` applied. */
function but(edit) {
  const copy = structuredClone(SHARED);
  edit(copy);
  return copy;
}

test("saving into an opened profile changes only what was changed on the page", () => {
  assert.deepEqual(edited("fox", "", {}), SHARED);
  assert.deepEqual(edited("fox", "night", {}), SHARED);
  assert.deepEqual(edited("owl", "", { tilePx: 24, size: 4, sort: "splat" }), but((p) => {
    p.settings.render.tile_px = 24;
    p.settings.render.sort = "splat";
    p.models[1].settings.size = 4;
  }));
  // The fox has its own outline, so a new one is the fox's, not everybody's.
  assert.deepEqual(edited("fox", "", { outline: true, outlineColour: [5, 5, 5] }), but((p) => {
    p.models[0].settings.render.outline = [5, 5, 5];
  }));
  // Back to a default is written out where another layer sets something else.
  assert.deepEqual(edited("owl", "", { tilePx: 32, angles: ["iso_front_right"] }).settings, {
    directions: 0, views: [0],
    render: { ...SHARED.settings.render, tile_px: 32, camera: { kind: "iso", ground: null } },
  });
});

test("with a variant chosen, changes are the variant's", () => {
  assert.deepEqual(edited("owl", "night", { tilePx: 24, size: 4 }), but((p) => {
    p.variants.night.settings.render.tile_px = 24;
    p.models[1].variants = { night: { settings: { size: 4 } } };
  }));
  assert.deepEqual(edited("fox", "night", { outline: true, outlineColour: [5, 5, 5] }), but((p) => {
    p.models[0].variants = { night: { settings: { render: { outline: [5, 5, 5] } } } };
  }));
  assert.deepEqual(edited("owl", "day", { lockColours: [[7, 7, 7]], lockDither: true }), but((p) => {
    p.variants.day = { palette: ["#070707"], settings: { render: { palette_lock: { dither: "ordered" } } } };
  }));
  assert.deepEqual(edited("owl", "", { lockColours: [] }), but((p) => {
    p.palette = null;
  }));
});

test("a model the profile doesn't list is added under a name of its own", () => {
  const text = JSON.stringify(SHARED);
  const { page: loaded } = fromSettings(engine.profileSettings(text, { palettes: PALETTES }));
  const form = { ...loaded, names: ["skin"], colours: [[1, 2, 3]] };
  const options = { file: "owl.glb", clip: "" };
  const saved = updateProfile(SHARED, {
    entry: toProfile({ ...form, size: 5 }, options).profile.models[0],
    before: resolve(engine, form, options), after: resolve(engine, { ...form, size: 5 }, options),
  });
  assert.deepEqual(engine.profile(JSON.stringify(saved)).models.map((m) => m.name), ["fox", "owl", "owl-2"]);
  assert.deepEqual(saved.models.slice(0, 2), SHARED.models);
  assert.equal(saved.models[2].settings.size, 5);
  assert.deepEqual(saved.models[2].settings.render.palette, { skin: [1, 2, 3] });
  assert.deepEqual(saved.settings, SHARED.settings);
});

test("a file name that isn't a valid model name gets one", () => {
  const { profile } = save({}, { file: ".Füchse (2).glb" });
  assert.equal(profile.models[0].file, ".Füchse (2).glb");
  assert.deepEqual(engine.profile(JSON.stringify(profile)).models.length, 1);
});
