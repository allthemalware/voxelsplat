// CONTRACT
// Layout controls and engine files on the page, in a real browser.

import assert from "node:assert/strict";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { findBrowser, linkBytes, waitStatus, withPage } from "./browser.mjs";
import { unzip } from "./helpers.mjs";
import { rigidModel } from "./models.mjs";

const browser = findBrowser();

async function setValue(page, selector, value) {
  await page.$eval(selector, (element, v) => {
    if (element.type === "checkbox") element.checked = v;
    else element.value = v;
    element.dispatchEvent(new Event("input", { bubbles: true }));
    element.dispatchEvent(new Event("change", { bubbles: true }));
  }, value);
}

test("the page lays a sheet out and writes files for engines", { skip: !browser && "no Chromium-family browser found" }, async () => {
  const dir = mkdtempSync(join(tmpdir(), "voxelsplat-web-"));
  try {
    const model = join(dir, "rigid.glb");
    writeFileSync(model, rigidModel());
    await withPage(async ({ page, errors }) => {
      await (await page.$("#files")).uploadFile(model);
      await waitStatus(page, ["ready"]);
      await page.click('[data-angles="tilt4"]');
      await setValue(page, "#fps", "6");
      await setValue(page, "#scale", "2");
      const shown = () => page.$eval("#preview", (c) => [c.width, c.height]);
      await page.$eval("#layout", (details) => { details.open = true; });
      await setValue(page, "#cell-w", "200");
      await setValue(page, "#cell-h", "220");
      await setValue(page, "#anchor-x", "100");
      await setValue(page, "#anchor-y", "160");
      await setValue(page, "#max-size", "4096");
      await setValue(page, "#extrude", "1");
      await setValue(page, "#spacing", "2");
      await setValue(page, "#power-of-two", true);
      const formats = await page.$$eval("#exports input", (items) => items.map((e) => e.value));
      assert.deepEqual(formats, ["aseprite", "texturepacker", "godot", "gamemaker", "rpgmaker", "tiled"]);
      for (const id of ["godot", "gamemaker", "rpgmaker"]) await setValue(page, `#exports input[value="${id}"]`, true);
      await waitStatus(page, ["ready"]);
      await page.click("#render");
      await waitStatus(page, ["rendered"]);

      const base = "rigid_Swing";
      const data = JSON.parse((await linkBytes(page, `a[download="${base}.json"]`)).toString());
      assert.equal(data.format, 2);
      assert.deepEqual([data.frame_size, data.origin], [[400, 440], [200, 320]]);
      assert.deepEqual([data.margin, data.spacing, data.columns], [2, 8, data.frame_count]);
      assert.equal(data.frames.length, 4 * data.frame_count);
      assert.ok(data.image_size.every((side) => side <= 4096 && Number.isInteger(Math.log2(side))));

      const zip = unzip(await linkBytes(page, `a[download="${base}.zip"]`));
      const n = data.frame_count;
      for (const name of [`${base}.tres`, `${base}.gamemaker.txt`, `${base}_down_strip${n}.png`, `${base}_left_strip${n}.png`, `$${base}.png`]) {
        assert.ok(zip[name], `${name} is in the ZIP: ${Object.keys(zip)}`);
      }
      // The preview shows one frame's cell, as large as without the scale.
      const [w, h] = await shown();
      assert.equal(Math.round((w / h) * 1000), Math.round((200 / 220) * 1000));
      assert.equal(w % 200, 0);

      // Views that RPG Maker lacks: the sheet is still there, with a message.
      await page.click('[data-angles="iso"]');
      await waitStatus(page, ["ready"]);
      await page.click("#render");
      await waitStatus(page, ["rendered"]);
      assert.match(await page.$eval("#messages", (e) => e.textContent), /RPG Maker.*tilt_down/s);
      const second = unzip(await linkBytes(page, `a[download="${base}.zip"]`));
      assert.ok(second[`${base}.tres`] && second[`${base}.png`] && !second[`$${base}.png`]);

      // A cell that is too small says what would do, and the page recovers.
      await setValue(page, "#cell-w", "8");
      await waitStatus(page, ["ready"]);
      await page.click("#render");
      await page.waitForFunction(() => document.body.dataset.status === "error");
      assert.match(await page.$eval("#messages", (e) => e.textContent), /8x220/);
      for (const id of ["cell-w", "cell-h", "anchor-x", "anchor-y"]) await setValue(page, `#${id}`, "");
      await waitStatusAfterError(page);
      await page.click("#render");
      await page.waitForFunction(() => document.body.dataset.status === "rendered", { timeout: 60000 });
      assert.deepEqual(errors.filter((e) => !/8x220/.test(e)), []);
    });
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

async function waitStatusAfterError(page) {
  await page.waitForFunction(() => document.body.dataset.status === "ready", { timeout: 60000 });
}
