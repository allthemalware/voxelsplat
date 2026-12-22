// Small animated glTF models built in code, so tests need no downloaded assets.

const FLOAT = 5126;
const UINT = 5125;
const USHORT = 5123;

/** Builds a GLB file from a glTF document whose accessors give typed arrays as `data`. */
export function glb(doc) {
  const chunks = [];
  let length = 0;
  const views = [];
  const accessors = doc.accessors.map((a) => {
    const bytes = new Uint8Array(a.data.buffer, a.data.byteOffset, a.data.byteLength);
    const view = views.push({ buffer: 0, byteOffset: length, byteLength: bytes.length }) - 1;
    chunks.push(bytes);
    length += bytes.length;
    const pad = (4 - (length % 4)) % 4;
    if (pad) {
      chunks.push(new Uint8Array(pad));
      length += pad;
    }
    const { data, ...rest } = a;
    return { ...rest, bufferView: view, byteOffset: 0 };
  });
  const json = { asset: { version: "2.0" }, ...doc, accessors, bufferViews: views, buffers: [{ byteLength: length }] };
  let text = new TextEncoder().encode(JSON.stringify(json));
  const textPad = (4 - (text.length % 4)) % 4;
  text = Uint8Array.from([...text, ...new Array(textPad).fill(0x20)]);
  const bin = new Uint8Array(length);
  let at = 0;
  for (const c of chunks) {
    bin.set(c, at);
    at += c.length;
  }
  const total = 12 + 8 + text.length + 8 + bin.length;
  const out = new Uint8Array(total);
  const view = new DataView(out.buffer);
  view.setUint32(0, 0x46546c67, true);
  view.setUint32(4, 2, true);
  view.setUint32(8, total, true);
  view.setUint32(12, text.length, true);
  view.setUint32(16, 0x4e4f534a, true);
  out.set(text, 20);
  view.setUint32(20 + text.length, bin.length, true);
  view.setUint32(24 + text.length, 0x004e4942, true);
  out.set(bin, 28 + text.length);
  return out;
}

function vec3(data) {
  const min = [Infinity, Infinity, Infinity];
  const max = [-Infinity, -Infinity, -Infinity];
  for (let i = 0; i < data.length; i += 3) {
    for (let k = 0; k < 3; k++) {
      min[k] = Math.min(min[k], data[i + k]);
      max[k] = Math.max(max[k], data[i + k]);
    }
  }
  return { componentType: FLOAT, type: "VEC3", count: data.length / 3, min, max, data };
}

/** A box from `lo` to `hi`: positions and its 12 triangles, outward-facing. */
export function box(lo, hi) {
  const p = [];
  for (let i = 0; i < 8; i++) p.push(i & 1 ? hi[0] : lo[0], i & 2 ? hi[1] : lo[1], i & 4 ? hi[2] : lo[2]);
  const quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
  const t = quads.flatMap(([a, b, c, d]) => [a, b, c, a, c, d]);
  return { positions: Float32Array.from(p), triangles: Uint32Array.from(t) };
}

const material = (rgb) => ({ pbrMetallicRoughness: { baseColorFactor: [...rgb, 1], metallicFactor: 0 } });

/**
 * A rigid model: a two-material body (one glTF mesh, two primitives: five faces and
 * the sixth), an arm that swings about its pivot, and a marker that is scaled to
 * nothing halfway through.
 */
export function rigidModel() {
  const body = box([-0.5, 0, -0.25], [0.5, 1, 0.25]);
  const arm = box([0, -0.1, -0.1], [0.8, 0.1, 0.1]);
  const marker = box([-0.1, -0.1, -0.1], [0.1, 0.1, 0.1]);
  const accessors = [];
  const add = (a) => accessors.push(a) - 1;
  const bodyPos = add(vec3(body.positions));
  const bodySides = add({ componentType: UINT, type: "SCALAR", count: 30, data: body.triangles.slice(0, 30) });
  const bodyEnd = add({ componentType: UINT, type: "SCALAR", count: 6, data: body.triangles.slice(30) });
  const armPos = add(vec3(arm.positions));
  const armIdx = add({ componentType: UINT, type: "SCALAR", count: arm.triangles.length, data: arm.triangles });
  const markPos = add(vec3(marker.positions));
  const markIdx = add({ componentType: UINT, type: "SCALAR", count: 36, data: marker.triangles });
  const times = add({ componentType: FLOAT, type: "SCALAR", count: 3, min: [0], max: [1], data: Float32Array.of(0, 0.5, 1) });
  const s = Math.SQRT1_2;
  const turns = add({ componentType: FLOAT, type: "VEC4", count: 3, data: Float32Array.of(0, 0, 0, 1, 0, 0, s, s, 0, 0, 0, 1) });
  const scales = add({ componentType: FLOAT, type: "VEC3", count: 3, data: Float32Array.of(1, 1, 1, 0, 0, 0, 1, 1, 1) });
  return glb({
    scene: 0,
    scenes: [{ nodes: [0, 1, 2] }],
    nodes: [
      { name: "Body", mesh: 0 },
      { name: "Arm", mesh: 1, translation: [0.5, 0.8, 0] },
      { name: "Marker", mesh: 2, translation: [-0.6, 1.2, 0] },
    ],
    meshes: [
      { name: "Body", primitives: [{ attributes: { POSITION: bodyPos }, indices: bodySides, material: 0 },
        { attributes: { POSITION: bodyPos }, indices: bodyEnd, material: 1 }] },
      { name: "Arm", primitives: [{ attributes: { POSITION: armPos }, indices: armIdx, material: 2 }] },
      { name: "Marker", primitives: [{ attributes: { POSITION: markPos }, indices: markIdx, material: 1 }] },
    ],
    materials: [material([0.8, 0.1, 0.1]), material([0.1, 0.7, 0.2]), material([0.1, 0.2, 0.9])],
    animations: [{
      name: "Swing",
      samplers: [{ input: times, output: turns, interpolation: "LINEAR" }, { input: times, output: scales, interpolation: "STEP" }],
      channels: [{ sampler: 0, target: { node: 1, path: "rotation" } }, { sampler: 1, target: { node: 2, path: "scale" } }],
    }],
    accessors,
  });
}

/**
 * A skinned bar standing on +Y with two joints: the upper joint bends about X, and
 * the root joint walks 2 units along +Z over the clip.
 */
export function skinnedModel() {
  const positions = [];
  const joints = [];
  const weights = [];
  const triangles = [];
  const rings = 5;
  for (let r = 0; r < rings; r++) {
    const y = (r / (rings - 1)) * 2;
    for (const [x, z] of [[-0.15, -0.15], [0.15, -0.15], [0.15, 0.15], [-0.15, 0.15]]) {
      positions.push(x, y, z);
      const upper = Math.min(1, Math.max(0, y - 0.5));
      joints.push(0, 1, 0, 0);
      weights.push(1 - upper, upper, 0, 0);
    }
  }
  for (let r = 0; r + 1 < rings; r++) {
    for (let k = 0; k < 4; k++) {
      const a = r * 4 + k;
      const b = r * 4 + ((k + 1) % 4);
      triangles.push(a, b, b + 4, a, b + 4, a + 4);
    }
  }
  const top = (rings - 1) * 4;
  triangles.push(0, 2, 1, 0, 3, 2, top, top + 1, top + 2, top, top + 2, top + 3);
  const accessors = [];
  const add = (a) => accessors.push(a) - 1;
  const pos = add(vec3(Float32Array.from(positions)));
  const jnt = add({ componentType: USHORT, type: "VEC4", count: joints.length / 4, data: Uint16Array.from(joints) });
  const wgt = add({ componentType: FLOAT, type: "VEC4", count: weights.length / 4, data: Float32Array.from(weights) });
  const idx = add({ componentType: UINT, type: "SCALAR", count: triangles.length, data: Uint32Array.from(triangles) });
  const inverse = add({
    componentType: FLOAT, type: "MAT4", count: 2,
    data: Float32Array.of(1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, -1, 0, 1),
  });
  const times = add({ componentType: FLOAT, type: "SCALAR", count: 2, min: [0], max: [1], data: Float32Array.of(0, 1) });
  // A quarter turn about X: (sin 45°, 0, 0, cos 45°).
  const turns = add({ componentType: FLOAT, type: "VEC4", count: 2, data: Float32Array.of(0, 0, 0, 1, Math.SQRT1_2, 0, 0, Math.SQRT1_2) });
  const walk = add({ componentType: FLOAT, type: "VEC3", count: 2, data: Float32Array.of(0, 0, 0, 0, 0, 2) });
  return glb({
    scene: 0,
    scenes: [{ nodes: [0, 1] }],
    nodes: [
      { name: "Bar", mesh: 0, skin: 0 },
      { name: "Root", children: [2] },
      { name: "Upper", translation: [0, 1, 0] },
    ],
    skins: [{ joints: [1, 2], inverseBindMatrices: inverse }],
    meshes: [{ name: "Bar", primitives: [{ attributes: { POSITION: pos, JOINTS_0: jnt, WEIGHTS_0: wgt }, indices: idx, material: 0 }] }],
    materials: [material([0.9, 0.75, 0.1])],
    animations: [{
      name: "Bend",
      samplers: [{ input: times, output: turns, interpolation: "LINEAR" }, { input: times, output: walk, interpolation: "LINEAR" }],
      channels: [{ sampler: 0, target: { node: 2, path: "rotation" } }, { sampler: 1, target: { node: 1, path: "translation" } }],
    }],
    accessors,
  });
}
