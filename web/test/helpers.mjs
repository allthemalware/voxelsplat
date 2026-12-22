// Shared test helpers: the built renderer, models loaded through three.js, ZIP reading.

import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { GLTFLoader } from "three/addons/loaders/GLTFLoader.js";

export const WEB = join(dirname(fileURLToPath(import.meta.url)), "..");
export const ROOT = join(WEB, "..");

/** The renderer module built by `npm run build`. */
export function wasmBytes() {
  return readFileSync(join(WEB, "dist", "voxelsplat.wasm"));
}

/** Parses GLB bytes with three.js, as the page does. */
export async function parseGlb(bytes) {
  // The loader looks for browser globals; Node has the ones it needs under globalThis.
  globalThis.self ??= globalThis;
  const buffer = bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength);
  const gltf = await new GLTFLoader().parseAsync(buffer, "");
  return { root: gltf.scene, clips: gltf.animations };
}

/** Entries of a stored (uncompressed) ZIP archive as `{name: bytes}`. */
export function unzip(bytes) {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  let end = bytes.length - 22;
  while (end >= 0 && view.getUint32(end, true) !== 0x06054b50) end--;
  if (end < 0) throw new Error("no end of central directory");
  const count = view.getUint16(end + 10, true);
  let at = view.getUint32(end + 16, true);
  const files = {};
  const decoder = new TextDecoder();
  for (let i = 0; i < count; i++) {
    if (view.getUint32(at, true) !== 0x02014b50) throw new Error("bad central directory");
    const method = view.getUint16(at + 10, true);
    const crc = view.getUint32(at + 16, true);
    const size = view.getUint32(at + 20, true);
    const nameLength = view.getUint16(at + 28, true);
    const extra = view.getUint16(at + 30, true);
    const comment = view.getUint16(at + 32, true);
    const offset = view.getUint32(at + 42, true);
    const name = decoder.decode(bytes.subarray(at + 46, at + 46 + nameLength));
    if (method !== 0) throw new Error("compressed entry");
    const local = offset + 30 + view.getUint16(offset + 26, true) + view.getUint16(offset + 28, true);
    files[name] = { bytes: bytes.subarray(local, local + size), crc };
    at += 46 + nameLength + extra + comment;
  }
  return files;
}
