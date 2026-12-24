// Builds the static site into web/dist: the renderer compiled to WebAssembly, the page,
// its scripts, and the parts of three.js it loads. Run `npm run build` in web/.

import { execFileSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, "..");
const dist = join(here, "dist");
const three = join(here, "node_modules", "three");

const WASM_TARGET = "wasm32-unknown-unknown";
// three.js modules the page imports; their own imports are followed and copied too.
const THREE_ENTRIES = [
  "build/three.module.js",
  "examples/jsm/loaders/GLTFLoader.js",
  "examples/jsm/loaders/FBXLoader.js",
  "examples/jsm/loaders/OBJLoader.js",
  "examples/jsm/loaders/DRACOLoader.js",
  "examples/jsm/libs/meshopt_decoder.module.js",
  "examples/jsm/controls/OrbitControls.js",
];
// Loaded at run time by DRACOLoader for Draco-compressed glTF.
const THREE_FILES = [
  "LICENSE",
  "examples/jsm/libs/draco/draco_decoder.wasm",
  "examples/jsm/libs/draco/draco_wasm_wrapper.js",
  "examples/jsm/libs/draco/README.md",
];
const PAGE_FILES = ["index.html", "src/style.css", "src/app.js", "src/colours.js", "src/engine.js", "src/jobs.js",
  "src/model.js", "src/pool.js", "src/profile.js", "src/project.js", "src/sampler.js", "src/scene.js", "src/sheet.js",
  "src/viewer.js", "src/worker.js", "src/zip.js"];

function copy(from, to) {
  mkdirSync(dirname(to), { recursive: true });
  copyFileSync(from, to);
}

function buildWasm() {
  // Size-friendly settings for this build only; they change no output bytes.
  const env = {
    ...process.env,
    CARGO_PROFILE_RELEASE_LTO: "true",
    CARGO_PROFILE_RELEASE_CODEGEN_UNITS: "1",
    CARGO_PROFILE_RELEASE_STRIP: "symbols",
    CARGO_PROFILE_RELEASE_PANIC: "abort",
  };
  execFileSync("cargo", ["build", "--release", "--target", WASM_TARGET, "-p", "voxelsplat-wasm"],
    { cwd: root, env, stdio: "inherit" });
  copy(join(root, "target", WASM_TARGET, "release", "voxelsplat_wasm.wasm"), join(dist, "voxelsplat.wasm"));
}

/** Copies a three.js module and every module it imports by relative path. */
function vendorThree() {
  if (!existsSync(three)) throw new Error("three.js is missing; run `npm ci` in web/ first");
  const seen = new Set();
  const queue = [...THREE_ENTRIES];
  while (queue.length) {
    const file = queue.pop();
    if (seen.has(file)) continue;
    seen.add(file);
    const source = readFileSync(join(three, file), "utf8");
    copy(join(three, file), join(dist, "vendor", "three", file));
    const specifiers = source.matchAll(/(?:import|export)\s[^'"]*?from\s*['"]([^'"]+)['"]|import\s*['"]([^'"]+)['"]/g);
    for (const match of specifiers) {
      const specifier = match[1] ?? match[2];
      if (!specifier.startsWith(".")) continue;
      queue.push(relative(three, resolve(dirname(join(three, file)), specifier)));
    }
  }
  for (const file of THREE_FILES) copy(join(three, file), join(dist, "vendor", "three", file));
  return [...seen].sort();
}

rmSync(dist, { recursive: true, force: true });
mkdirSync(dist, { recursive: true });
if (!process.argv.includes("--no-wasm")) buildWasm();
else copy(join(root, "target", WASM_TARGET, "release", "voxelsplat_wasm.wasm"), join(dist, "voxelsplat.wasm"));
for (const file of PAGE_FILES) copy(join(here, file), join(dist, file));
const vendored = vendorThree();
const version = JSON.parse(readFileSync(join(three, "package.json"), "utf8")).version;
copy(join(root, "LICENSE"), join(dist, "LICENSE.txt"));
writeFileSync(join(dist, "vendor", "README.md"), `# Third-party code

- three.js ${version} (MIT licence, \`three/LICENSE\`): ${vendored.length} modules for loading
  and posing models, plus the Draco decoder (Apache 2.0, \`three/examples/jsm/libs/draco/README.md\`).
`);
console.log(`built ${relative(process.cwd(), dist) || "."}: page, renderer and ${vendored.length} three.js modules`);
