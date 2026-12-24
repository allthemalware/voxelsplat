// A loaded model and everything needed to render it: sampling, roles and the jobs that
// turn frames into images and sheets. No page code, so tests can drive it.

import { clusterColours, triangleColours } from "./colours.js";
import { Rig } from "./sampler.js";
import { contractText, frameScene, meshBytes, meshData, partRoles } from "./scene.js";

const PASS_NAMES = ["color", "normal", "depth", "part_id", "emission", "specular"];

/** Default role names for palette entries: colour_01, colour_02, ... */
export const colourRole = (i) => `colour_${String(i + 1).padStart(2, "0")}`;

export class AbortError extends Error {
  constructor() {
    super("cancelled");
    this.name = "AbortError";
  }
}

const check = (signal) => {
  if (signal?.aborted) throw new AbortError();
};

const breathe = () => new Promise((resolve) => setTimeout(resolve, 0));

let generations = 0;
let frameIds = 0;

export class Project {
  /**
   * `root` and `clips` come from a three.js loader; `pixels(image)` reads an image's
   * RGBA bytes for texture colours (or returns null).
   */
  constructor({ root, clips = [], name = "model", pixels = () => null }) {
    this.name = name;
    this.rig = new Rig(root, clips);
    this.colours = triangleColours(this.rig.parts, pixels);
    this.areas = this.rig.restAreas();
    this.palettes = new Map();
  }

  get clips() {
    return this.rig.clips;
  }

  /** At most `count` palette entries for the model's colours (cached). */
  palette(count) {
    if (!this.palettes.has(count)) this.palettes.set(count, clusterColours(this.colours, this.areas, count));
    return this.palettes.get(count);
  }

  /**
   * Fixes the shape and roles for a run of renders. `names[i]` is the role of palette
   * entry i of `palette(colourCount)`.
   */
  prepare({ facing = "+z", size = 3, fitBy = "longest", voxelSize = 1 / 16, seed = 0, topology = "solid_fallback",
    colourCount = 8, names } = {}) {
    const { palette, assignment } = this.palette(colourCount);
    const roleNames = names ?? palette.map((_, i) => colourRole(i));
    return {
      generation: ++generations,
      fit: this.rig.fit({ facing, size, by: fitBy }),
      roles: assignment.map((a) => partRoles(a, roleNames)),
      voxelSize,
      seed,
      topology,
      // Rigid meshes by key: `{data, bytes}`.
      meshes: new Map(),
    };
  }

  /**
   * Poses the model and returns the frame's parts for the renderer, plus each part's
   * mesh data so the frame can be written out as a scene file.
   */
  sample(prepared, clip, time, { inPlace = false } = {}) {
    this.rig.pose(clip, time, { inPlace });
    const parts = [];
    const data = [];
    for (const sampled of this.rig.partsNow(prepared.fit)) {
      const roles = prepared.roles[sampled.part.index];
      let mesh;
      if (sampled.key !== null) {
        const key = `${prepared.generation}:${sampled.key}`;
        if (!prepared.meshes.has(key)) {
          const md = meshData(sampled, roles);
          prepared.meshes.set(key, { data: md, bytes: meshBytes(md) });
        }
        mesh = { key };
        data.push(prepared.meshes.get(key).data);
      } else {
        const md = meshData(sampled, roles);
        mesh = { bytes: meshBytes(md) };
        data.push(md);
      }
      parts.push({ id: sampled.part.id, role: roles.role, transform: sampled.transform, mesh });
    }
    return { parts, data };
  }

  /** The frame scene of a sampled frame in one view. */
  scene(prepared, frame, render) {
    return frameScene({
      voxelSize: prepared.voxelSize,
      seed: prepared.seed,
      topology: prepared.topology,
      parts: frame.parts,
      render,
    });
  }

  /** A sampled frame in one view as a self-contained scene contract document. */
  sceneText(prepared, frame, render) {
    const scene = this.scene(prepared, frame, render);
    return contractText(scene, (part) => frame.data[scene.parts.indexOf(part)]);
  }

  /**
   * Renders frames at `times` of `clip` in every view (`views` are contract render
   * objects). Returns `{frames, cells, range}`: the sampled frames, and per view and
   * frame (view-major) `{origin, width, height, images}` with one image, or five with
   * `passes` (and a sixth, specular), whose depth then shares one scale (`range`) across
   * all cells.
   */
  async render(pool, prepared, { clip = null, times = [0], inPlace = false, views, passes = false, signal, onProgress } = {}) {
    const frames = [];
    const builds = [];
    const step = (done, total, what) => onProgress?.(done, total, what);
    const total = times.length * 2;
    let done = 0;
    try {
      for (const time of times) {
        check(signal);
        const frame = this.sample(prepared, clip, time, { inPlace });
        frames.push(frame);
        const worker = pool.least();
        const uploads = [];
        for (const part of frame.parts) {
          const key = part.mesh.key;
          if (key === undefined || pool.have[worker].has(key)) continue;
          uploads.push([key, prepared.meshes.get(key).bytes]);
          pool.have[worker].add(key);
        }
        const id = `frame-${++frameIds}`;
        const scene = this.scene(prepared, frame, views[0]);
        const built = pool.call(worker, "build", { id, scene, uploads, views, ranges: passes })
          .then((ranges) => {
            step(++done, total, "voxelizing");
            return { worker, id, ranges };
          });
        // Settle now; a failure is reported once, below.
        built.catch(() => {});
        builds.push(built);
        await breathe();
      }
      const built = await Promise.all(builds);
      check(signal);
      let range = null;
      if (passes) {
        for (const b of built) {
          for (const r of b.ranges) {
            if (!r) continue;
            range = range ? { far: Math.min(range.far, r.far), near: Math.max(range.near, r.near) } : r;
          }
        }
      }
      const rendered = await Promise.all(built.map((b) =>
        pool.call(b.worker, "render", { id: b.id, views, passes: passes ? 2 : 0, depthRange: range }).then((out) => {
          step(++done, total, "rendering");
          return out;
        })));
      const cells = [];
      for (let v = 0; v < views.length; v++) {
        for (let f = 0; f < rendered.length; f++) cells.push(rendered[f][v]);
      }
      return { frames, cells, range };
    } catch (error) {
      // Free frames that were built before the failure.
      const settled = await Promise.allSettled(builds);
      const byWorker = new Map();
      for (const s of settled) {
        if (s.status !== "fulfilled") continue;
        if (!byWorker.has(s.value.worker)) byWorker.set(s.value.worker, []);
        byWorker.get(s.value.worker).push(s.value.id);
      }
      await Promise.allSettled([...byWorker].map(([w, ids]) => pool.call(w, "drop", { ids })));
      throw error;
    }
  }

  /**
   * Packs rendered cells into sheets at `scale`, with a `layout` (`SheetOptions`), and
   * encodes them as PNG. `lines` gives the frames of each line; without it, `columns`
   * frames make a line. Returns one `{pass, sheet, png}` per image kind.
   */
  async pack(pool, cells, { columns, lines, layout = {}, scale = 1 }) {
    const kinds = cells[0].images.length;
    const perLine = lines ?? Array.from({ length: Math.ceil(cells.length / columns) }, (_, i) => Math.min(columns, cells.length - i * columns));
    return Promise.all(Array.from({ length: kinds }, (_, k) => {
      const frames = cells.map((c) => ({ origin: c.origin, width: c.width, height: c.height, rgba: c.images[k] }));
      return pool.call(pool.least(), "pack", { frames, lines: perLine, layout, scale })
        .then(({ sheet, png }) => ({ pass: PASS_NAMES[k], sheet, png }));
    }));
  }
}
