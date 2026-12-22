// Drives the built page in a headless Chromium-family browser.

import { existsSync } from "node:fs";
import puppeteer from "puppeteer-core";
import { serve } from "../serve.mjs";

const CANDIDATES = [
  "/usr/bin/chromium", "/usr/bin/chromium-browser", "/usr/bin/google-chrome", "/usr/bin/google-chrome-stable",
  "/usr/bin/brave", "/usr/bin/microsoft-edge", "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
];

/** The browser to test with: VOXELSPLAT_BROWSER, or the first one installed. */
export function findBrowser() {
  if (process.env.VOXELSPLAT_BROWSER) return process.env.VOXELSPLAT_BROWSER;
  return CANDIDATES.find((path) => existsSync(path)) ?? null;
}

/** Serves web/dist on a free port, opens the page and passes `{page, url, errors}` to `fn`. */
export async function withPage(fn) {
  const server = await serve(0);
  const url = `http://127.0.0.1:${server.address().port}/`;
  const browser = await puppeteer.launch({
    executablePath: findBrowser(),
    headless: true,
    args: ["--no-sandbox", "--use-angle=swiftshader", "--enable-unsafe-swiftshader", "--no-first-run"],
  });
  try {
    const page = await browser.newPage();
    await page.setViewport({ width: 1440, height: 1000 });
    const errors = [];
    page.on("pageerror", (error) => errors.push(error.message));
    page.on("console", (msg) => {
      if (msg.type() === "error") errors.push(msg.text());
    });
    await page.goto(url);
    await page.waitForFunction(() => document.body.dataset.status === "idle", { timeout: 30000 });
    return await fn({ page, url, errors });
  } finally {
    await browser.close();
    server.close();
  }
}

/** Waits until the page's status is one of `statuses`; fails on "error". */
export async function waitStatus(page, statuses, timeout = 120000) {
  await page.waitForFunction((wanted) => wanted.includes(document.body.dataset.status) || document.body.dataset.status === "error",
    { timeout, polling: 100 }, statuses);
  const status = await page.evaluate(() => document.body.dataset.status);
  if (status === "error") {
    const text = await page.evaluate(() => document.getElementById("messages").innerText);
    throw new Error(`page error: ${text}`);
  }
  return status;
}

/** Bytes behind a link on the page (a blob URL). */
export async function linkBytes(page, selector) {
  const base64 = await page.evaluate(async (sel) => {
    const response = await fetch(document.querySelector(sel).href);
    const bytes = new Uint8Array(await response.arrayBuffer());
    let text = "";
    for (let i = 0; i < bytes.length; i += 0x8000) text += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
    return btoa(text);
  }, selector);
  return Buffer.from(base64, "base64");
}
