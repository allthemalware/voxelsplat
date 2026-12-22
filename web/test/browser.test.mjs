// The page in a real browser: load a model, render a sheet, and check that the scene
// files it writes give the same sheet, byte for byte, from the native CLI.

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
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
        await waitStatus(page, ["ready"]);
        await page.click("#render");
        await waitStatus(page, ["rendered"]);

        const base = `${name}_${name === "rigid" ? "Swing" : "Bend"}`;
        const sidecar = JSON.parse((await linkBytes(page, `a[download="${base}.json"]`)).toString());
        assert.equal(sidecar.frame_count, 6);
        assert.equal(sidecar.scale, 2);
        assert.deepEqual(Object.keys(sidecar.files), ["color", "normal", "depth", "part_id", "emission"]);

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
        assert.match(readFileSync(join(out, "README.txt"), "utf8"), /voxelsplat-cli sheet scenes\/view0\/\*\.json/);
        execFileSync(binary, ["sheet", ...frames, "-o", join(out, "cli.png"), "--columns", "6", "--scale", "2",
          "--passes", join(out, "cli")], { stdio: "pipe" });
        for (const [suffix, cliName] of [["", "cli.png"], ["_normal", "cli_normal.png"], ["_depth", "cli_depth.png"],
          ["_id", "cli_id.png"], ["_emission", "cli_emission.png"]]) {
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
