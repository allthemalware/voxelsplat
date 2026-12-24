// The voxelsplat renderer compiled to WebAssembly (crates/voxelsplat-wasm).
//
// The module exports plain functions over its memory. Every buffer it returns starts
// with its total length as a little-endian u32; the wrapper copies what it needs and
// frees it. Works in a page, a worker and Node.

const encoder = new TextEncoder();
const decoder = new TextDecoder();

export class EngineError extends Error {
  constructor(message, { fatal = false } = {}) {
    super(message);
    this.name = "EngineError";
    // A fatal error trapped the module; load a new instance before the next call.
    this.fatal = fatal;
  }
}

/** Compiles the module from a URL, a Response, bytes or an existing module. */
export async function compileEngine(source) {
  if (source instanceof WebAssembly.Module) return source;
  if (source instanceof ArrayBuffer || ArrayBuffer.isView(source)) return WebAssembly.compile(source);
  const response = source instanceof Response ? source : await fetch(source);
  if (!response.ok) throw new EngineError(`could not load the renderer (${response.status})`);
  const type = response.headers.get("content-type") || "";
  if (WebAssembly.compileStreaming && type.startsWith("application/wasm")) {
    return WebAssembly.compileStreaming(response);
  }
  return WebAssembly.compile(await response.arrayBuffer());
}

export class Engine {
  static async load(source) {
    const module = await compileEngine(source);
    const instance = await WebAssembly.instantiate(module, {});
    return new Engine(instance);
  }

  constructor(instance) {
    this.exports = instance.exports;
    this.broken = false;
    this.exports.vs_init();
  }

  get #memory() {
    // Memory can grow during any call, which detaches earlier views.
    return this.exports.memory.buffer;
  }

  #guard(call) {
    if (this.broken) throw new EngineError("the renderer stopped after an internal error", { fatal: true });
    try {
      return call();
    } catch (error) {
      if (error instanceof EngineError) throw error;
      if (error instanceof WebAssembly.RuntimeError) {
        this.broken = true;
        let message = error.message;
        try {
          message = this.#error() || message;
        } catch {
          // The module may not answer after a trap; keep the trap's own message.
        }
        throw new EngineError(message, { fatal: true });
      }
      throw error;
    }
  }

  #error() {
    const ptr = this.exports.vs_error();
    return ptr ? decoder.decode(this.#take(ptr)) : "";
  }

  #fail() {
    throw new EngineError(this.#error() || "the renderer failed without a message");
  }

  /** Copies bytes into a module buffer, runs `call(ptr, len)`, frees the buffer. */
  #with(bytes, call) {
    const len = bytes.length;
    const ptr = this.exports.vs_alloc(len);
    try {
      new Uint8Array(this.#memory, ptr, len).set(bytes);
      return call(ptr, len);
    } finally {
      this.exports.vs_free(ptr, len);
    }
  }

  /** Copies a returned buffer's body out of the module and frees the buffer. */
  #take(ptr) {
    if (!ptr) this.#fail();
    const len = new DataView(this.#memory, ptr, 4).getUint32(0, true);
    const body = new Uint8Array(this.#memory, ptr + 4, len - 4).slice();
    this.exports.vs_free(ptr, len);
    return body;
  }

  info() {
    return this.#guard(() => JSON.parse(decoder.decode(this.#take(this.exports.vs_info()))));
  }

  /** Uploads a mesh (see encodeMesh); returns its handle. */
  addMesh(bytes) {
    return this.#guard(() => this.#with(bytes, (ptr, len) => this.exports.vs_mesh_add(ptr, len) || this.#fail()));
  }

  removeMesh(handle) {
    this.#guard(() => this.exports.vs_mesh_remove(handle));
  }

  /** Validates and voxelizes a frame scene (an object or JSON text); returns its handle. */
  buildScene(scene) {
    const json = encoder.encode(typeof scene === "string" ? scene : JSON.stringify(scene));
    return this.#guard(() => this.#with(json, (ptr, len) => this.exports.vs_scene_build(ptr, len) || this.#fail()));
  }

  /** Replaces a built scene's render settings, to render another view of it. */
  setSettings(handle, render) {
    const json = encoder.encode(JSON.stringify(render));
    this.#guard(() => this.#with(json, (ptr, len) => this.exports.vs_scene_settings(handle, ptr, len) || this.#fail()));
  }

  removeScene(handle) {
    this.#guard(() => this.exports.vs_scene_remove(handle));
  }

  /** The scene's depth range as `{far, near}`, or null when it draws nothing. */
  depthRange(handle) {
    return this.#guard(() => {
      const body = this.#take(this.exports.vs_scene_depth_range(handle));
      const view = new DataView(body.buffer);
      if (!view.getUint32(0, true)) return null;
      return { far: view.getFloat64(4, true), near: view.getFloat64(12, true) };
    });
  }

  /**
   * Renders a built scene: `{origin, width, height, images}` with one RGBA image, or
   * five (colour, normal, depth, part ID, emission) when `passes` is true, or six with
   * specular added when it is 2.
   */
  render(handle, { passes = false, depthRange = null } = {}) {
    return this.#guard(() => {
      const ptr = this.exports.vs_scene_render(
        handle, Number(passes), depthRange ? 1 : 0, depthRange?.far ?? 0, depthRange?.near ?? 0);
      const body = this.#take(ptr);
      const view = new DataView(body.buffer);
      const origin = [view.getInt32(0, true), view.getInt32(4, true)];
      const width = view.getUint32(8, true);
      const height = view.getUint32(12, true);
      const count = view.getUint32(16, true);
      const size = width * height * 4;
      const images = [];
      for (let i = 0; i < count; i++) images.push(body.subarray(20 + i * size, 20 + (i + 1) * size));
      return { origin, width, height, images };
    });
  }

  /**
   * Packs frames (`{origin, width, height, rgba}`) into a sheet, row by row, aligning
   * every frame on its scene origin as the CLI does.
   */
  packSheet(frames, { lines, layout = {}, scale = 1 }) {
    const head = encoder.encode(JSON.stringify({ lines, layout, scale }));
    let total = 8 + head.length;
    for (const frame of frames) total += 16 + frame.rgba.length;
    const input = new Uint8Array(total);
    const view = new DataView(input.buffer);
    view.setUint32(0, head.length, true);
    input.set(head, 4);
    view.setUint32(4 + head.length, frames.length, true);
    let at = 8 + head.length;
    for (const frame of frames) {
      view.setInt32(at, frame.origin[0], true);
      view.setInt32(at + 4, frame.origin[1], true);
      view.setUint32(at + 8, frame.width, true);
      view.setUint32(at + 12, frame.height, true);
      input.set(frame.rgba, at + 16);
      at += 16 + frame.rgba.length;
    }
    return this.#guard(() => {
      const body = this.#with(input, (ptr, len) => this.#take(this.exports.vs_pack_sheet(ptr, len)));
      const out = new DataView(body.buffer);
      const u32 = (offset) => out.getUint32(offset, true);
      const count = u32(36);
      const placed = [];
      const cells = [];
      for (let i = 0; i < count; i++) {
        const o = 40 + i * 24;
        placed.push({ x: u32(o), y: u32(o + 4), width: u32(o + 8), height: u32(o + 12) });
        cells.push({ x: u32(o + 16), y: u32(o + 20) });
      }
      return {
        width: u32(0),
        height: u32(4),
        cellWidth: u32(8),
        cellHeight: u32(12),
        columns: u32(16),
        origin: [out.getInt32(20, true), out.getInt32(24, true)],
        margin: u32(28),
        spacing: u32(32),
        frames: placed,
        cells,
        rgba: body.subarray(40 + count * 24),
      };
    });
  }

  /** The engine file formats as `[{id, label}]`. */
  formats() {
    return this.#json(() => this.#take(this.exports.vs_formats()));
  }

  /**
   * Files for engines from a sheet's sidecar (`sidecar`, an object), its `name` and the
   * colour `image` (`{width, height, rgba}`): `[{name, bytes}]` for the format ids.
   */
  exportSheet({ sidecar, name, formats, image }) {
    const head = encoder.encode(JSON.stringify({ sidecar, name, formats }));
    const input = new Uint8Array(12 + head.length + image.rgba.length);
    const view = new DataView(input.buffer);
    view.setUint32(0, head.length, true);
    input.set(head, 4);
    view.setUint32(4 + head.length, image.width, true);
    view.setUint32(8 + head.length, image.height, true);
    input.set(image.rgba, 12 + head.length);
    return this.#guard(() => {
      const body = this.#with(input, (ptr, len) => this.#take(this.exports.vs_export(ptr, len)));
      const out = new DataView(body.buffer, body.byteOffset, body.byteLength);
      const files = [];
      let at = 4;
      for (let i = 0, n = out.getUint32(0, true); i < n; i++) {
        const nameLength = out.getUint32(at, true);
        const fileName = decoder.decode(body.subarray(at + 4, at + 4 + nameLength));
        at += 4 + nameLength;
        const length = out.getUint32(at, true);
        files.push({ name: fileName, bytes: body.slice(at + 4, at + 4 + length) });
        at += 4 + length;
      }
      return files;
    });
  }

  /** The colours of a palette file (.hex, .gpl, .pal or PNG bytes) as `[[r, g, b], ...]`. */
  palette(bytes) {
    return this.#guard(() => JSON.parse(decoder.decode(this.#with(bytes, (ptr, len) => this.#take(this.exports.vs_palette(ptr, len))))));
  }

  #json(call) {
    return this.#guard(() => JSON.parse(decoder.decode(call())));
  }

  /** A game profile's `{name, variants, models: [{name, file}], palettes}`, from its JSON text. */
  profile(text) {
    return this.#json(() => this.#with(encoder.encode(text), (ptr, len) => this.#take(this.exports.vs_profile(ptr, len))));
  }

  /**
   * The settings a profile gives a model (and variant), or its own without a model.
   * `palettes` holds the colours of each palette file the profile names, by path.
   */
  profileSettings(text, { model, variant, palettes } = {}) {
    const request = encoder.encode(JSON.stringify({ profile: text, model, variant, palettes }));
    return this.#json(() => this.#with(request, (ptr, len) => this.#take(this.exports.vs_profile_settings(ptr, len))));
  }

  /**
   * Reads a game's screenshot (PNG bytes): `{pixelSize, palette, exact, outline, profile}`.
   * `tile` is the size of a game tile in art pixels.
   */
  match(png, { colours = 32, tile = 16 } = {}) {
    const input = new Uint8Array(8 + png.length);
    const view = new DataView(input.buffer);
    view.setUint32(0, colours, true);
    view.setUint32(4, tile, true);
    input.set(png, 8);
    return this.#json(() => this.#with(input, (ptr, len) => this.#take(this.exports.vs_match(ptr, len))));
  }

  /** PNG bytes of an RGBA image scaled by a whole factor, from the renderer's encoder. */
  png(width, height, rgba, scale = 1) {
    const input = new Uint8Array(12 + rgba.length);
    const view = new DataView(input.buffer);
    view.setUint32(0, width, true);
    view.setUint32(4, height, true);
    view.setUint32(8, scale, true);
    input.set(rgba, 12);
    return this.#guard(() => this.#with(input, (ptr, len) => this.#take(this.exports.vs_png(ptr, len))));
  }
}

/**
 * The upload layout of a mesh: positions (Float32Array, xyz), triangles (Uint32Array),
 * an optional role table and per-triangle role indices (Uint32Array or null).
 */
export function encodeMesh({ positions, triangles, roleTable = [], triangleRoles = null }) {
  const names = roleTable.map((name) => encoder.encode(name));
  const hasRoles = triangleRoles && triangleRoles.length > 0;
  const size = 16 + names.reduce((sum, n) => sum + 4 + n.length, 0) +
    positions.length * 4 + triangles.length * 4 + (hasRoles ? triangleRoles.length * 4 : 0);
  const bytes = new Uint8Array(size);
  const view = new DataView(bytes.buffer);
  let at = 0;
  const u32 = (value) => { view.setUint32(at, value, true); at += 4; };
  u32(positions.length / 3);
  u32(triangles.length / 3);
  u32(names.length);
  for (const name of names) {
    u32(name.length);
    bytes.set(name, at);
    at += name.length;
  }
  u32(hasRoles ? 1 : 0);
  for (const p of positions) { view.setFloat32(at, p, true); at += 4; }
  for (const t of triangles) u32(t);
  if (hasRoles) for (const r of triangleRoles) u32(r);
  return bytes;
}
