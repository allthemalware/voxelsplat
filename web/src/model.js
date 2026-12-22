// Reads a model the user chose (glTF/GLB, FBX or OBJ, plus any files it refers to)
// with the three.js loaders. Everything stays in the browser.

import * as THREE from "three";
import { DRACOLoader } from "three/addons/loaders/DRACOLoader.js";
import { FBXLoader } from "three/addons/loaders/FBXLoader.js";
import { GLTFLoader } from "three/addons/loaders/GLTFLoader.js";
import { OBJLoader } from "three/addons/loaders/OBJLoader.js";
import { MeshoptDecoder } from "three/addons/libs/meshopt_decoder.module.js";

export const MODEL_PATTERN = /\.(glb|gltf|fbx|obj)$/i;
export const ACCEPT = ".glb,.gltf,.fbx,.obj,.bin,.png,.jpg,.jpeg,.webp,.tga,.bmp,.gif";

const baseName = (url) => decodeURIComponent(String(url).split(/[?#]/)[0].split(/[\\/]/).pop() ?? "").toLowerCase();

/** A loading manager that serves the chosen files by name and can wait for them. */
function fileManager(files) {
  const urls = new Map();
  for (const file of files) urls.set(file.name.toLowerCase(), URL.createObjectURL(file));
  const manager = new THREE.LoadingManager();
  manager.setURLModifier((url) => (url.startsWith("data:") || url.startsWith("blob:") ? url : urls.get(baseName(url)) ?? url));
  let pending = 0;
  let waiters = [];
  const settle = () => {
    if (pending > 0) return;
    waiters.forEach((resolve) => resolve());
    waiters = [];
  };
  const start = manager.itemStart.bind(manager);
  const end = manager.itemEnd.bind(manager);
  const failed = [];
  manager.itemStart = (url) => {
    pending++;
    start(url);
  };
  manager.itemEnd = (url) => {
    pending--;
    end(url);
    settle();
  };
  manager.itemError = (url) => {
    failed.push(baseName(url) || url);
  };
  return {
    manager,
    failed,
    idle: () => (pending > 0 ? new Promise((resolve) => waiters.push(resolve)) : Promise.resolve()),
    release: () => urls.forEach((url) => URL.revokeObjectURL(url)),
  };
}

/**
 * Loads the model among `files`. Returns `{root, clips, name, warnings}`; `root` is a
 * three.js object at the top of its own hierarchy.
 */
export async function loadModel(files, { decoderPath } = {}) {
  const list = [...files];
  const main = list.find((file) => MODEL_PATTERN.test(file.name));
  if (!main) throw new Error("Choose a .glb, .gltf, .fbx or .obj file (and, for .gltf, its .bin and textures).");
  const name = main.name.replace(MODEL_PATTERN, "");
  const kind = main.name.split(".").pop().toLowerCase();
  const { manager, failed, idle, release } = fileManager(list);
  const warnings = [];
  try {
    let root;
    let clips = [];
    if (kind === "glb" || kind === "gltf") {
      const draco = new DRACOLoader(manager);
      if (decoderPath) draco.setDecoderPath(decoderPath);
      const loader = new GLTFLoader(manager).setDRACOLoader(draco).setMeshoptDecoder(MeshoptDecoder);
      const data = kind === "glb" ? await main.arrayBuffer() : await main.text();
      const gltf = await loader.parseAsync(data, "");
      draco.dispose();
      root = gltf.scene ?? gltf.scenes?.[0];
      clips = gltf.animations ?? [];
    } else if (kind === "fbx") {
      root = new FBXLoader(manager).parse(await main.arrayBuffer(), "");
      clips = root.animations ?? [];
    } else {
      root = new OBJLoader(manager).parse(await main.text());
    }
    await idle();
    if (failed.length) warnings.push(`Could not load ${[...new Set(failed)].join(", ")}; those colours come from the materials alone.`);
    if (!root) throw new Error("The file holds no scene.");
    root.removeFromParent();
    clips.forEach((clip, i) => {
      if (!clip.name) clip.name = `Animation ${i + 1}`;
    });
    return { root, clips, name, warnings };
  } finally {
    release();
  }
}

const pixelCache = new WeakMap();

/** RGBA bytes of a texture image, or null when it cannot be read (compressed data). */
export function readPixels(image) {
  if (!image || typeof image !== "object") return null;
  if (pixelCache.has(image)) return pixelCache.get(image);
  let result = null;
  try {
    if (image.data && image.width && image.height) {
      const data = image.data;
      if (data instanceof Uint8Array || data instanceof Uint8ClampedArray) {
        const channels = data.length / (image.width * image.height);
        if (channels === 4) result = { width: image.width, height: image.height, data };
        else if (channels === 3) {
          const rgba = new Uint8Array(image.width * image.height * 4);
          for (let i = 0, j = 0; i < data.length; i += 3, j += 4) {
            rgba[j] = data[i];
            rgba[j + 1] = data[i + 1];
            rgba[j + 2] = data[i + 2];
            rgba[j + 3] = 255;
          }
          result = { width: image.width, height: image.height, data: rgba };
        }
      }
    } else {
      const width = image.naturalWidth || image.videoWidth || image.width;
      const height = image.naturalHeight || image.videoHeight || image.height;
      if (width && height) {
        const canvas = typeof OffscreenCanvas !== "undefined"
          ? new OffscreenCanvas(width, height)
          : Object.assign(document.createElement("canvas"), { width, height });
        const context = canvas.getContext("2d", { willReadFrequently: true });
        context.drawImage(image, 0, 0, width, height);
        result = { width, height, data: context.getImageData(0, 0, width, height).data };
      }
    }
  } catch {
    result = null;
  }
  pixelCache.set(image, result);
  return result;
}
