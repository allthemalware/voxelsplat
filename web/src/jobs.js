// Render jobs: one renderer instance, its stored meshes and its built frames. A web
// worker runs them (worker.js); tests run them in-process.

import { Engine, EngineError, compileEngine } from "./engine.js";

export function createJobs() {
  let module = null;
  let engine = null;
  const meshes = new Map(); // mesh key -> handle
  const scenes = new Map(); // frame id -> built scene handle

  async function fresh() {
    engine = await Engine.load(module);
    meshes.clear();
    scenes.clear();
  }

  function clear() {
    for (const handle of scenes.values()) engine.removeScene(handle);
    for (const handle of meshes.values()) engine.removeMesh(handle);
    scenes.clear();
    meshes.clear();
  }

  const handlers = {
    async init({ wasm }) {
      module = await compileEngine(wasm);
      await fresh();
      return engine.info();
    },

    reset() {
      clear();
      return null;
    },

    /**
     * Stores new rigid meshes, voxelizes a frame and keeps it for `render`. Returns each
     * view's depth range when `ranges` is set.
     */
    build({ id, scene, uploads, views, ranges }) {
      for (const [key, bytes] of uploads) {
        if (!meshes.has(key)) meshes.set(key, engine.addMesh(bytes));
      }
      const temporary = [];
      try {
        const parts = scene.parts.map((part) => {
          if (part.mesh.key !== undefined) {
            const handle = meshes.get(part.mesh.key);
            if (!handle) throw new Error(`mesh ${part.mesh.key} was not uploaded`);
            return { ...part, mesh: handle };
          }
          const handle = engine.addMesh(part.mesh.bytes);
          temporary.push(handle);
          return { ...part, mesh: handle };
        });
        scenes.set(id, engine.buildScene({ ...scene, parts }));
      } finally {
        // A deformed mesh is only needed until its frame is voxelized.
        for (const handle of temporary) engine.removeMesh(handle);
      }
      if (!ranges) return null;
      const handle = scenes.get(id);
      return views.map((view) => {
        engine.setSettings(handle, view);
        return engine.depthRange(handle);
      });
    },

    /** Renders a built frame in every view, then forgets it unless `keep` is set. */
    render({ id, views, passes, depthRange, keep }) {
      const handle = scenes.get(id);
      if (!handle) throw new Error(`frame ${id} was not built`);
      const out = views.map((view) => {
        engine.setSettings(handle, view);
        return engine.render(handle, { passes, depthRange });
      });
      if (!keep) {
        engine.removeScene(handle);
        scenes.delete(id);
      }
      return out;
    },

    drop({ ids }) {
      for (const id of ids) {
        const handle = scenes.get(id);
        if (handle) engine.removeScene(handle);
        scenes.delete(id);
      }
      return null;
    },

    /** Packs frames into a sheet at its final scale and encodes it as PNG. */
    pack({ frames, lines, layout, scale }) {
      const sheet = engine.packSheet(frames, { lines, layout, scale });
      const png = engine.png(sheet.width, sheet.height, sheet.rgba);
      return { sheet, png };
    },
  };

  /** Runs a job; after an internal error the renderer restarts with nothing stored. */
  async function run(type, args) {
    try {
      return await handlers[type](args);
    } catch (error) {
      const fatal = error instanceof EngineError && error.fatal;
      if (fatal && module) {
        try {
          await fresh();
        } catch {
          // The next call reports the failure again.
        }
      }
      throw Object.assign(new Error(String(error?.message ?? error)), { fatal });
    }
  }

  return run;
}
