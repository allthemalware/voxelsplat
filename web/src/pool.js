// A pool of render workers, each with its own renderer and stored meshes.

import { compileEngine } from "./engine.js";
import { createJobs } from "./jobs.js";

export class Pool {
  /** Starts `size` workers sharing one compiled module. */
  static async start({ wasm, size, workerUrl }) {
    const module = await compileEngine(wasm);
    const workers = Array.from({ length: size }, () => new Worker(workerUrl, { type: "module" }));
    const pool = new Pool(workers);
    const infos = await Promise.all(workers.map((_, i) => pool.call(i, "init", { wasm: module })));
    pool.info = infos[0];
    return pool;
  }

  constructor(workers) {
    this.workers = workers;
    this.pending = workers.map(() => 0);
    // Keys of the meshes each worker holds.
    this.have = workers.map(() => new Set());
    this.calls = new Map();
    this.next = 1;
    workers.forEach((worker, index) => {
      worker.onmessage = ({ data }) => this.#answer(index, data);
      worker.onerror = (event) => {
        event.preventDefault?.();
        this.#failAll(index, event.message || "a render worker failed");
      };
    });
  }

  get size() {
    return this.workers.length;
  }

  /** The worker with the fewest calls in flight. */
  least() {
    let best = 0;
    for (let i = 1; i < this.pending.length; i++) if (this.pending[i] < this.pending[best]) best = i;
    return best;
  }

  call(index, type, args, transfer = []) {
    const id = this.next++;
    this.pending[index]++;
    return new Promise((resolve, reject) => {
      this.calls.set(id, { index, resolve, reject });
      this.workers[index].postMessage({ id, type, args }, transfer);
    });
  }

  #answer(index, { id, ok, result, error, fatal }) {
    const call = this.calls.get(id);
    if (!call) return;
    this.calls.delete(id);
    this.pending[index]--;
    // After an internal error the worker starts a fresh renderer with no meshes.
    if (fatal) this.have[index].clear();
    if (ok) call.resolve(result);
    else call.reject(new Error(error));
  }

  #failAll(index, message) {
    this.have[index].clear();
    for (const [id, call] of this.calls) {
      if (call.index !== index) continue;
      this.calls.delete(id);
      this.pending[index]--;
      call.reject(new Error(message));
    }
  }

  /** Forgets every stored mesh and frame. */
  async reset() {
    await Promise.all(this.workers.map((_, i) => this.call(i, "reset", {})));
    this.have.forEach((set) => set.clear());
  }

  terminate() {
    this.workers.forEach((w) => w.terminate());
  }
}

/**
 * The same interface without workers: jobs run on this thread, one at a time per
 * slot. For tests, and for browsers that cannot start module workers.
 */
export class LocalPool {
  static async start({ wasm, size = 1 }) {
    const module = await compileEngine(wasm);
    const pool = new LocalPool(size);
    const infos = await Promise.all(pool.runs.map((_, i) => pool.call(i, "init", { wasm: module })));
    pool.info = infos[0];
    return pool;
  }

  constructor(size) {
    this.runs = Array.from({ length: size }, () => createJobs());
    this.pending = this.runs.map(() => 0);
    this.have = this.runs.map(() => new Set());
    this.queues = this.runs.map(() => Promise.resolve());
  }

  get size() {
    return this.runs.length;
  }

  least() {
    let best = 0;
    for (let i = 1; i < this.pending.length; i++) if (this.pending[i] < this.pending[best]) best = i;
    return best;
  }

  call(index, type, args) {
    this.pending[index]++;
    // Jobs copy their input, as a message to a worker would (a compiled module is shared).
    const input = type === "init" ? args : structuredClone(args);
    const result = this.queues[index].then(() => this.runs[index](type, input));
    this.queues[index] = result.catch(() => {});
    return result.then(
      (value) => {
        this.pending[index]--;
        return value;
      },
      (error) => {
        this.pending[index]--;
        if (error.fatal) this.have[index].clear();
        throw error;
      },
    );
  }

  async reset() {
    await Promise.all(this.runs.map((_, i) => this.call(i, "reset", {})));
    this.have.forEach((set) => set.clear());
  }

  terminate() {}
}
