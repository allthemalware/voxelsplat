import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { crc32, zip } from "../src/zip.js";
import { unzip } from "./helpers.mjs";

test("CRC-32 matches the standard check value", () => {
  assert.equal(crc32(new TextEncoder().encode("123456789")), 0xcbf43926);
});

test("archives hold their files and are the same every time", () => {
  const entries = [["a.txt", "hello\n"], ["dir/b.bin", Uint8Array.of(0, 1, 2, 255)], ["é.json", "{}"]];
  const archive = zip(entries);
  assert.deepEqual(zip(entries), archive);
  const files = unzip(archive);
  assert.deepEqual(Object.keys(files), ["a.txt", "dir/b.bin", "é.json"]);
  assert.equal(new TextDecoder().decode(files["a.txt"].bytes), "hello\n");
  assert.deepEqual([...files["dir/b.bin"].bytes], [0, 1, 2, 255]);
  assert.equal(files["dir/b.bin"].crc, crc32(Uint8Array.of(0, 1, 2, 255)));
});

test("other tools read the archives", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "voxelsplat-zip-"));
  try {
    const path = join(dir, "test.zip");
    writeFileSync(path, zip([["a.txt", "hello\n"], ["dir/b.txt", "world\n"]]));
    let listing;
    try {
      listing = execFileSync("python3", ["-I", "-m", "zipfile", "-t", path], { encoding: "utf8" });
    } catch (error) {
      if (error.code === "ENOENT") return t.skip("python3 is not installed");
      throw error;
    }
    assert.match(listing, /Done testing/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
