// The page in a real browser: load a model, render a sheet, and check that the scene
// files it writes give the same sheet, byte for byte, from the native CLI.

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { inflateSync } from "node:zlib";
import { findBrowser, linkBytes, waitStatus, withPage } from "./browser.mjs";
import { ROOT, unzip } from "./helpers.mjs";
import { rigidModel, skinnedModel } from "./models.mjs";

const browser = findBrowser();

function cli() {
  execFileSync("cargo", ["build", "--release", "-q", "-p", "voxelsplat-cli"], { cwd: ROOT, stdio: "inherit" });
  return join(ROOT, "target", "release", process.platform === "win32" ? "voxelsplat-cli.exe" : "voxelsplat-cli");
}

async function setValue(page, selector, value) {
  await page.$eval(selector, (element, v) => {
    if (element.type === "checkbox") element.checked = v;
    else element.value = v;
    element.dispatchEvent(new Event("input", { bubbles: true }));
    element.dispatchEvent(new Event("change", { bubbles: true }));
  }, value);
}

test("the page renders sheets the CLI reproduces", { skip: !browser && "no Chromium-family browser found" }, async () => {
  const dir = mkdtempSync(join(tmpdir(), "voxelsplat-web-"));
  const binary = cli();
  try {
    for (const [name, bytes] of [["rigid", rigidModel()], ["skinned", skinnedModel()]]) {
      const model = join(dir, `${name}.glb`);
      writeFileSync(model, bytes);
      await withPage(async ({ page, errors }) => {
        const input = await page.$("#files");
        await input.uploadFile(model);
        await waitStatus(page, ["ready"]);
        assert.match(await page.$eval("#model-info", (e) => e.textContent), new RegExp(`^${name}: `));
        const preview = await page.$eval("#preview", (c) => [c.width, c.height]);
        assert.ok(preview[0] > 10 && preview[1] > 10, `preview ${preview}`);

        await setValue(page, "#fps", "6");
        await setValue(page, "#passes", true);
        await setValue(page, "#scale", "2");
        await setValue(page, "#lighting", "studio");
        // The first colour: plates, metal and a red outline of its own; lines between colours.
        await page.$eval("#swatches li details", (d) => { d.open = true; });
        const field = (name) => `#swatches li:first-child [data-field="${name}"]`;
        assert.ok(await page.$(field("look")) && await page.$(field("metallic")) && await page.$(field("outline-mode")));
        await setValue(page, field("look"), "plates");
        await setValue(page, field("metallic"), "0.8");
        await setValue(page, field("roughness"), "0.35");
        await setValue(page, field("outline-mode"), "custom");
        await setValue(page, field("outline-colour"), "#c82828");
        await setValue(page, "#separation", "role");
        await waitStatus(page, ["ready"]);
        await page.click("#render");
        await waitStatus(page, ["rendered"]);

        const base = `${name}_${name === "rigid" ? "Swing" : "Bend"}`;
        const sidecar = JSON.parse((await linkBytes(page, `a[download="${base}.json"]`)).toString());
        assert.equal(sidecar.frame_count, 6);
        assert.equal(sidecar.scale, 2);
        assert.deepEqual(Object.keys(sidecar.files), ["color", "normal", "depth", "part_id", "emission", "specular"]);

        // Ask for the scene files and catch the download the page starts.
        const scenes = await page.evaluate(async () => {
          const made = new Promise((resolve) => {
            const click = HTMLAnchorElement.prototype.click;
            HTMLAnchorElement.prototype.click = function () {
              HTMLAnchorElement.prototype.click = click;
              resolve(this.href);
            };
          });
          [...document.querySelectorAll("#downloads button")].find((b) => b.textContent.startsWith("Scene files")).click();
          const bytes = new Uint8Array(await (await fetch(await made)).arrayBuffer());
          let text = "";
          for (let i = 0; i < bytes.length; i += 0x8000) text += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
          return btoa(text);
        });
        const files = unzip(Buffer.from(scenes, "base64"));
        const out = join(dir, name);
        for (const [path, { bytes }] of Object.entries(files)) {
          mkdirSync(dirname(join(out, path)), { recursive: true });
          writeFileSync(join(out, path), bytes);
        }
        const frames = readdirSync(join(out, "scenes", "view0")).sort().map((f) => join(out, "scenes", "view0", f));
        assert.equal(frames.length, 6);
        const scene = JSON.parse(readFileSync(frames[0], "utf8"));
        assert.equal(scene.format_version, "1.5.0");
        assert.equal(scene.render.role_looks.colour_01, "plates");
        assert.deepEqual(scene.render.surfaces.colour_01, { metallic: 0.8, roughness: 0.35 });
        assert.equal(scene.render.separation.by, "role");
        assert.match(readFileSync(join(out, "README.txt"), "utf8"), /voxelsplat-cli sheet scenes\/view0\/\*\.json/);
        execFileSync(binary, ["sheet", ...frames, "-o", join(out, "cli.png"), "--columns", "6", "--scale", "2",
          "--passes", join(out, "cli")], { stdio: "pipe" });
        for (const [suffix, cliName] of [["", "cli.png"], ["_normal", "cli_normal.png"], ["_depth", "cli_depth.png"],
          ["_id", "cli_id.png"], ["_emission", "cli_emission.png"], ["_specular", "cli_specular.png"]]) {
          const fromPage = await linkBytes(page, `a[download="${base}${suffix}.png"]`);
          assert.ok(fromPage.equals(readFileSync(join(out, cliName))), `${name}${suffix} differs from the CLI`);
        }
        assert.deepEqual(errors, []);
      });
    }
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

/** The pixels of an 8-bit RGBA PNG, as `{width, height, rgba}`. */
test("a profile opened with its palette file sets the page and saves back as it was", { skip: !browser && "no Chromium-family browser found" }, async () => {
  const dir = mkdtempSync(join(tmpdir(), "voxelsplat-web-"));
  try {
    const model = join(dir, "rigid.glb");
    writeFileSync(model, rigidModel());
    const night = [[20, 12, 28], [133, 149, 161], [210, 170, 153], [208, 70, 72]];
    const hex = (rgb) => `#${rgb.map((c) => c.toString(16).padStart(2, "0")).join("")}`;
    const palette = join(dir, "night.hex");
    writeFileSync(palette, night.map((rgb) => hex(rgb).slice(1)).join("\n") + "\n");
    await withPage(async ({ page, errors }) => {
      await (await page.$("#files")).uploadFile(model);
      await waitStatus(page, ["ready"]);
      const count = await page.$$eval("#swatches li", (items) => items.length);
      const roles = {};
      for (let i = 0; i < count; i++) roles[`colour_${String(i + 1).padStart(2, "0")}`] = night[i % night.length];
      const opened = {
        profile: 1,
        name: "night",
        palette: "night.hex",
        settings: { voxels_per_tile: 12, scale: 2, render: { tile_px: 24, outline: null } },
        models: [{ file: "rigid.glb", settings: { size: 2, topology: "solid_fallback", render: { palette: roles } } }],
      };
      const profile = join(dir, "night.json");
      writeFileSync(profile, JSON.stringify(opened, null, 2));

      // The palette file is named by the profile, so it is chosen with it.
      await (await page.$("#profile-file")).uploadFile(profile, palette);
      await page.waitForFunction(() => document.querySelector("#voxels").value === "12");
      assert.equal(await page.$eval("#scale", (e) => e.value), "2");
      assert.equal(await page.$eval("#tile-px", (e) => e.value), "24");
      assert.equal(await page.$eval("#size", (e) => Number(e.value)), 2);
      assert.equal(await page.$eval("#outline", (e) => e.checked), false);
      assert.equal(await page.$eval("#game-name", (e) => e.value), "night");
      assert.equal(await page.$eval("#lock-count", (e) => e.textContent.startsWith("4 colours from night.hex")), true);
      assert.deepEqual(
        await page.$$eval('#swatches li input[type="color"]:not([data-field])', (items) => items.map((e) => e.value)),
        Object.values(roles).map(hex),
      );

      await page.click("#render");
      await waitStatus(page, ["rendered"]);
      const { rgba } = decodePng(await linkBytes(page, 'a[download="rigid_still.png"]'));
      const allowed = new Set(night.map(String));
      let drawn = 0;
      for (let i = 0; i < rgba.length; i += 4) {
        if (!rgba[i + 3]) continue;
        drawn++;
        assert.ok(allowed.has(String([rgba[i], rgba[i + 1], rgba[i + 2]])), `colour ${rgba.subarray(i, i + 3)} is not in the palette`);
      }
      assert.ok(drawn > 0);

      // Saving downloads a file; the page's link to it is read here instead.
      await page.evaluate(() => {
        HTMLAnchorElement.prototype.click = () => {};
      });
      await page.click("#profile-save");
      const saved = JSON.parse((await linkBytes(page, 'a[download="night.json"]')).toString());
      assert.deepEqual(saved, opened);
      assert.deepEqual(errors, []);
    });
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

function decodePng(bytes) {
  let at = 8;
  let header = null;
  const data = [];
  while (at < bytes.length) {
    const length = bytes.readUInt32BE(at);
    const type = bytes.toString("latin1", at + 4, at + 8);
    const body = bytes.subarray(at + 8, at + 8 + length);
    if (type === "IHDR") header = { width: body.readUInt32BE(0), height: body.readUInt32BE(4), depth: body[8], colour: body[9] };
    if (type === "IDAT") data.push(body);
    at += 12 + length;
  }
  assert.deepEqual([header.depth, header.colour], [8, 6]);
  const raw = inflateSync(Buffer.concat(data));
  const stride = header.width * 4;
  const rgba = Buffer.alloc(stride * header.height);
  for (let y = 0; y < header.height; y++) {
    const filter = raw[y * (stride + 1)];
    for (let i = 0; i < stride; i++) {
      const x = raw[y * (stride + 1) + 1 + i];
      const left = i >= 4 ? rgba[y * stride + i - 4] : 0;
      const up = y ? rgba[(y - 1) * stride + i] : 0;
      const corner = y && i >= 4 ? rgba[(y - 1) * stride + i - 4] : 0;
      const predictor = [0, left, up, (left + up) >> 1, (() => {
        const p = left + up - corner;
        const [pl, pu, pc] = [Math.abs(p - left), Math.abs(p - up), Math.abs(p - corner)];
        return pl <= pu && pl <= pc ? left : pu <= pc ? up : corner;
      })()][filter];
      rgba[y * stride + i] = (x + predictor) & 255;
    }
  }
  return { width: header.width, height: header.height, rgba };
}

test("eight top-down directions with a loaded palette give a sheet in the palette's colours", { skip: !browser && "no Chromium-family browser found" }, async () => {
  const dir = mkdtempSync(join(tmpdir(), "voxelsplat-web-"));
  try {
    const model = join(dir, "rigid.glb");
    writeFileSync(model, rigidModel());
    const palette = join(dir, "night.hex");
    const colours = [[20, 12, 28], [133, 149, 161], [210, 170, 153], [208, 70, 72]];
    writeFileSync(palette, colours.map(([r, g, b]) => [r, g, b].map((c) => c.toString(16).padStart(2, "0")).join("")).join("\n") + "\n");
    await withPage(async ({ page, errors }) => {
      await (await page.$("#files")).uploadFile(model);
      await waitStatus(page, ["ready"]);
      await page.click('[data-angles="tilt8"]');
      await (await page.$("#lock-file")).uploadFile(palette);
      await page.waitForFunction(() => document.querySelector("#lock-count").textContent.startsWith("4 colours"));
      assert.equal(await page.$$eval("#lock-swatches li", (items) => items.length), 4);
      await waitStatus(page, ["ready"]);
      await page.click("#render");
      await waitStatus(page, ["rendered"]);

      const sidecar = JSON.parse((await linkBytes(page, 'a[download="rigid_Swing.json"]')).toString());
      assert.equal(sidecar.rows.length, 8);
      assert.deepEqual(sidecar.rows.map((r) => r.name), [
        "tilt_down", "tilt_down_right", "tilt_right", "tilt_up_right", "tilt_up", "tilt_up_left", "tilt_left", "tilt_down_left",
      ]);
      const { rgba } = decodePng(await linkBytes(page, 'a[download="rigid_Swing.png"]'));
      const allowed = new Set(colours.map(String));
      let drawn = 0;
      for (let i = 0; i < rgba.length; i += 4) {
        if (!rgba[i + 3]) continue;
        drawn++;
        assert.ok(allowed.has(String([rgba[i], rgba[i + 1], rgba[i + 2]])), `colour ${rgba.subarray(i, i + 3)} is not in the palette`);
      }
      assert.ok(drawn > 0);
      assert.deepEqual(errors, []);
    });
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
