// Turns a loaded three.js model into voxelsplat parts, frame by frame.
//
// three.js (like glTF) is Y-up with a model's front facing +Z; voxelsplat is Z-up with
// the front facing +X and 1 unit = 1 tile. A part is a body that moves as one: the
// meshes of one node (three.js splits a glTF mesh into one mesh per material, where
// Blender keeps one object), or every mesh skinned to one skeleton. Each part gets one
// outline. A rigid part keeps its own vertices and moves by its world transform, so it
// voxelizes once in its own space and its speckle stays put while it moves, as in the
// Blender extension. A skinned or morphing part is posed on the CPU every frame and
// voxelized in scene space, the way Blender's evaluated meshes are.

import * as THREE from "three";

/** three.js Y-up axes to voxelsplat Z-up axes: (x, y, z) -> (z, x, y). */
export const Y_UP_TO_Z_UP = new THREE.Matrix4().set(
  0, 0, 1, 0,
  1, 0, 0, 0,
  0, 1, 0, 0,
  0, 0, 0, 1,
);

/** The way a model faces, in its own Y-up axes; glTF models face +Z. */
export const FACINGS = {
  "+z": { label: "+Z (glTF default)", turn: [1, 0] },
  "-z": { label: "-Z", turn: [-1, 0] },
  "+x": { label: "+X", turn: [0, -1] },
  "-x": { label: "-X", turn: [0, 1] },
};

/** A readable, stable part ID, as the Blender extension makes them. */
export function stableId(name) {
  const value = String(name ?? "").trim().replace(/[^A-Za-z0-9_-]+/g, "_").replace(/^[_-]+|[_-]+$/g, "");
  return value || "part";
}

/** Rounds to the nearest float32, as the scene contract stores coordinates. */
export const f32 = Math.fround;

/** Row-major float32 values of a three.js (column-major) matrix. */
export function rowMajor(matrix) {
  const e = matrix.elements;
  const out = new Array(16);
  for (let row = 0; row < 4; row++) {
    for (let col = 0; col < 4; col++) out[row * 4 + col] = f32(e[col * 4 + row]);
  }
  return out;
}

function trianglesOf(mesh) {
  const geometry = mesh.geometry;
  const index = geometry.index;
  const vertexCount = geometry.attributes.position.count;
  const count = index ? index.count : vertexCount;
  const start = Math.max(0, geometry.drawRange.start);
  const end = Math.min(count, geometry.drawRange.start + geometry.drawRange.count);
  const multi = Array.isArray(mesh.material) && geometry.groups.length > 0;
  const ranges = multi
    ? geometry.groups.map((g) => [Math.max(start, g.start), Math.min(end, g.start + g.count), g.materialIndex])
    : [[start, end, 0]];
  const triangles = [];
  const materials = [];
  for (const [from, to, material] of ranges) {
    for (let i = from; i + 2 < to; i += 3) {
      for (let k = 0; k < 3; k++) triangles.push(index ? index.getX(i + k) : i + k);
      materials.push(material ?? 0);
    }
  }
  return { triangles: Uint32Array.from(triangles), materials: Uint16Array.from(materials) };
}

function isDeformed(mesh) {
  const morphs = mesh.geometry.morphAttributes?.position;
  return Boolean(mesh.isSkinnedMesh || (morphs && morphs.length && mesh.morphTargetInfluences));
}

function quarterTurn([c, s]) {
  return new THREE.Matrix4().set(
    c, -s, 0, 0,
    s, c, 0, 0,
    0, 0, 1, 0,
    0, 0, 0, 1,
  );
}

const _v = new THREE.Vector3();
const _m = new THREE.Matrix4();

/**
 * Splits the 3x3 part of a matrix into a rotation and per-axis scales when it has no
 * shear: `A = R * diag(s)`. Returns null for sheared or degenerate matrices.
 */
export function rotationAndScale(matrix) {
  const e = matrix.elements;
  const cols = [0, 1, 2].map((c) => [e[c * 4], e[c * 4 + 1], e[c * 4 + 2]]);
  const scale = cols.map((c) => Math.hypot(c[0], c[1], c[2]));
  const largest = Math.max(...scale);
  if (!(largest > 0) || scale.some((s) => s <= largest * 1e-9)) return null;
  const r = cols.map((c, i) => c.map((v) => v / scale[i]));
  const dot = (a, b) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
  for (let i = 0; i < 3; i++) {
    for (let j = 0; j < 3; j++) {
      if (Math.abs(dot(r[i], r[j]) - (i === j ? 1 : 0)) > 1e-5) return null;
    }
  }
  const det = r[0][0] * (r[1][1] * r[2][2] - r[1][2] * r[2][1]) -
    r[1][0] * (r[0][1] * r[2][2] - r[0][2] * r[2][1]) +
    r[2][0] * (r[0][1] * r[1][2] - r[0][2] * r[1][1]);
  if (det < 0) {
    // A mirror: keep the rotation proper and mirror the vertices instead.
    scale[0] = -scale[0];
    r[0] = r[0].map((v) => -v);
  }
  return { rotation: r, scale };
}

/** The node a mesh's body hangs from: its skeleton's top bone, or its parent. */
function bodyKey(mesh, deformed) {
  if (mesh.isSkinnedMesh && mesh.skeleton?.bones?.length) {
    let bone = mesh.skeleton.bones[0];
    while (bone.parent?.isBone) bone = bone.parent;
    return bone;
  }
  return deformed ? mesh.parent : null;
}

/** A loaded model: its meshes gathered into parts, its rest pose and its animations. */
export class Rig {
  constructor(root, clips = []) {
    this.root = root;
    this.clips = clips.filter((clip) => clip.duration > 0 && clip.tracks.length > 0);
    root.updateMatrixWorld(true);
    // Rigid meshes join when they share a parent and their place in it and no clip
    // moves them on their own; deformed ones when they share a skeleton (or, for
    // morphing meshes, a parent).
    const animated = new Set();
    for (const clip of this.clips) {
      for (const track of clip.tracks) {
        const node = THREE.PropertyBinding.findNode(root, THREE.PropertyBinding.parseTrackName(track.name).nodeName);
        if (node) animated.add(node);
      }
    }
    const groups = [];
    const byKey = new Map();
    root.traverseVisible((object) => {
      if (!object.isMesh || !object.geometry?.attributes?.position) return;
      const { triangles, materials } = trianglesOf(object);
      if (!triangles.length) return;
      const deformed = isDeformed(object);
      const instances = object.isInstancedMesh ? object.count : 1;
      for (let instance = 0; instance < instances; instance++) {
        const member = {
          mesh: object,
          instance: object.isInstancedMesh ? instance : null,
          triangles,
          materials,
          vertexCount: object.geometry.attributes.position.count,
        };
        let group;
        if (!object.isInstancedMesh && (deformed || !animated.has(object))) {
          const node = bodyKey(object, deformed) ?? object.parent;
          const place = deformed ? "deformed" : object.matrix.elements.join(",");
          if (!byKey.has(node)) byKey.set(node, new Map());
          group = byKey.get(node).get(place);
          if (!group) {
            group = { deformed, members: [] };
            byKey.get(node).set(place, group);
            groups.push(group);
          }
        } else {
          group = { deformed, members: [] };
          groups.push(group);
        }
        group.members.push(member);
      }
    });
    const ids = new Set();
    this.parts = groups.map((group, index) => {
      const first = group.members[0];
      const parent = first.mesh.parent;
      const shared = group.members.every((m) => m.mesh.parent === parent);
      let name = first.mesh.name || parent?.name || "part";
      if (group.members.length > 1 && shared && parent?.name && parent !== root) name = parent.name;
      if (first.instance !== null) name = `${name}_${first.instance + 1}`;
      const base = stableId(name);
      let id = base;
      for (let n = 2; ids.has(id); n++) id = `${base}_${n}`;
      ids.add(id);
      let offset = 0;
      const triangles = [];
      for (const member of group.members) {
        member.offset = offset;
        for (const t of member.triangles) triangles.push(t + offset);
        offset += member.vertexCount;
      }
      return {
        index,
        id,
        deformed: group.deformed,
        members: group.members,
        triangles: Uint32Array.from(triangles),
        vertexCount: offset,
      };
    });
    this.rest = [];
    root.traverse((object) => {
      this.rest.push([object, object.position.clone(), object.quaternion.clone(), object.scale.clone(),
        object.morphTargetInfluences ? object.morphTargetInfluences.slice() : null]);
    });
    this.mixer = new THREE.AnimationMixer(root);
    this.rootMotion = new Map();
  }

  get triangleCount() {
    return this.parts.reduce((sum, p) => sum + p.triangles.length / 3, 0);
  }

  /** Puts every node back in its rest pose. */
  restore() {
    this.mixer.stopAllAction();
    for (const [object, position, quaternion, scale, morphs] of this.rest) {
      object.position.copy(position);
      object.quaternion.copy(quaternion);
      object.scale.copy(scale);
      if (morphs) object.morphTargetInfluences.splice(0, morphs.length, ...morphs);
    }
    this.root.updateMatrixWorld(true);
  }

  /** The shallowest node a clip moves, whose sideways travel "in place" removes. */
  #motionNode(clip) {
    if (this.rootMotion.has(clip)) return this.rootMotion.get(clip);
    let best = null;
    let bestDepth = Infinity;
    for (const track of clip.tracks) {
      const parsed = THREE.PropertyBinding.parseTrackName(track.name);
      if (parsed.propertyName !== "position") continue;
      const node = THREE.PropertyBinding.findNode(this.root, parsed.nodeName);
      if (!node || node === this.root) continue;
      let depth = 0;
      for (let p = node.parent; p && p !== this.root; p = p.parent) depth++;
      if (depth < bestDepth) {
        best = node;
        bestDepth = depth;
      }
    }
    let entry = null;
    if (best) {
      this.#apply(clip, 0);
      entry = { node: best, start: best.getWorldPosition(new THREE.Vector3()) };
    }
    this.rootMotion.set(clip, entry);
    return entry;
  }

  #apply(clip, time) {
    this.restore();
    if (!clip) return;
    const action = this.mixer.clipAction(clip);
    action.setLoop(THREE.LoopOnce, 1);
    action.clampWhenFinished = true;
    // A clamped action pauses when it finishes; reset it so each pose starts afresh.
    action.reset().play();
    this.mixer.setTime(time);
    this.root.updateMatrixWorld(true);
  }

  /** Poses the model at `time` seconds into `clip` (null for the rest pose). */
  pose(clip, time, { inPlace = false } = {}) {
    const motion = clip && inPlace ? this.#motionNode(clip) : null;
    this.#apply(clip, time);
    if (motion) {
      const { node, start } = motion;
      const now = node.getWorldPosition(new THREE.Vector3());
      // Keep the height (jumps, bobbing) and drop the travel over the ground.
      const wanted = new THREE.Vector3(start.x, now.y, start.z);
      node.position.copy(node.parent ? node.parent.worldToLocal(wanted) : wanted);
      node.updateMatrixWorld(true);
    }
  }

  /** World matrix of a part member in the current pose (three.js axes). */
  memberMatrix(member, target = new THREE.Matrix4()) {
    target.copy(member.mesh.matrixWorld);
    if (member.instance !== null) {
      member.mesh.getMatrixAt(member.instance, _m);
      target.multiply(_m);
    }
    return target;
  }

  /** A member's vertices in its mesh's own space for the current pose. */
  #memberLocal(member, out, at) {
    const position = member.mesh.geometry.attributes.position;
    const deformed = isDeformed(member.mesh);
    for (let i = 0; i < member.vertexCount; i++) {
      if (deformed) member.mesh.getVertexPosition(i, _v);
      else _v.fromBufferAttribute(position, i);
      out[at + i * 3] = _v.x;
      out[at + i * 3 + 1] = _v.y;
      out[at + i * 3 + 2] = _v.z;
    }
  }

  /** A rigid part's vertices in its own space (its members share one). */
  localPositions(part) {
    const out = new Float64Array(part.vertexCount * 3);
    for (const member of part.members) this.#memberLocal(member, out, member.offset * 3);
    return out;
  }

  /** A part's vertices in the current pose, through `matrix` from three.js world space. */
  positions(part, matrix) {
    const out = new Float64Array(part.vertexCount * 3);
    const world = new THREE.Matrix4();
    for (const member of part.members) {
      const at = member.offset * 3;
      this.#memberLocal(member, out, at);
      world.multiplyMatrices(matrix, this.memberMatrix(member));
      for (let i = at; i < at + member.vertexCount * 3; i += 3) {
        _v.set(out[i], out[i + 1], out[i + 2]).applyMatrix4(world);
        out[i] = _v.x;
        out[i + 1] = _v.y;
        out[i + 2] = _v.z;
      }
    }
    return out;
  }

  /**
   * The matrix from three.js world space to voxelsplat scene space that turns the
   * model to face +X, scales it so its rest pose is `size` tiles along its longest side
   * (or its height), and stands it centred on the scene origin.
   */
  fit({ facing = "+z", size = 3, by = "longest" } = {}) {
    const turn = quarterTurn((FACINGS[facing] ?? FACINGS["+z"]).turn);
    const axes = turn.clone().multiply(Y_UP_TO_Z_UP);
    this.restore();
    const box = new THREE.Box3();
    for (const part of this.parts) {
      const p = this.positions(part, axes);
      for (let i = 0; i < p.length; i += 3) box.expandByPoint(_v.set(p[i], p[i + 1], p[i + 2]));
    }
    if (box.isEmpty()) box.set(new THREE.Vector3(), new THREE.Vector3(1, 1, 1));
    const extent = box.getSize(new THREE.Vector3());
    const measure = by === "height" ? extent.z : Math.max(extent.x, extent.y, extent.z);
    const scale = measure > 0 ? size / measure : 1;
    const centre = box.getCenter(new THREE.Vector3());
    const place = new THREE.Matrix4().makeTranslation(-centre.x * scale, -centre.y * scale, -box.min.z * scale);
    const fitted = place.multiply(new THREE.Matrix4().makeScale(scale, scale, scale)).multiply(axes);
    return {
      matrix: fitted,
      scale,
      // The fitted model's size in tiles.
      size: [extent.x * scale, extent.y * scale, extent.z * scale],
      // Per part: known bake scales and their meshes, so noise does not split them.
      bakes: this.parts.map(() => []),
    };
  }

  /** Sample times for a clip: a loop leaves out the end, which repeats the start. */
  frameTimes(clip, { fps = 12, loop = true, maxFrames = 240 } = {}) {
    if (!clip) return { times: [0], fps };
    const n = Math.max(1, Math.min(loop ? maxFrames : maxFrames - 1, Math.round(clip.duration * fps)));
    const times = Array.from({ length: loop ? n : n + 1 }, (_, i) => (i * clip.duration) / n);
    return { times, fps: n / clip.duration };
  }

  /**
   * Every part in the current pose: `{part, transform, key, positions, empty}`. A rigid
   * part names a baked mesh `key` (its positions are given the first time the key
   * appears; `empty` marks a part scaled to nothing, which has no triangles); a deformed
   * part gives this frame's positions in scene space and an identity transform.
   * `transform` is row-major float32.
   */
  partsNow(fit) {
    const out = [];
    const world = new THREE.Matrix4();
    for (const part of this.parts) {
      if (part.deformed) {
        const positions = Float32Array.from(this.positions(part, fit.matrix));
        out.push({ part, transform: rowMajor(new THREE.Matrix4()), key: null, positions, empty: false });
        continue;
      }
      world.multiplyMatrices(fit.matrix, this.memberMatrix(part.members[0]));
      out.push(this.#rigid(part, world, fit.bakes[part.index]));
    }
    return out;
  }

  #rigid(part, world, bakes) {
    const split = rotationAndScale(world);
    const e = world.elements;
    const transform = new THREE.Matrix4();
    let bake;
    if (split) {
      // Reuse a known scale when this one differs only by rounding noise.
      bake = bakes.find((b) => b.scale && b.scale.every((s, i) => Math.abs(s - split.scale[i]) <= Math.abs(s) * 1e-6));
      const scale = bake ? bake.scale : split.scale;
      const r = [0, 1, 2].map((c) => [0, 1, 2].map((k) => e[c * 4 + k] / scale[c]));
      transform.set(
        r[0][0], r[1][0], r[2][0], e[12],
        r[0][1], r[1][1], r[2][1], e[13],
        r[0][2], r[1][2], r[2][2], e[14],
        0, 0, 0, 1,
      );
      if (!bake) {
        bake = { scale, key: `${part.index}:${bakes.length}`, matrix: null, fresh: true };
        bakes.push(bake);
      }
    } else {
      // Shear, or a scale of zero that hides the part: bake the linear part into the
      // vertices, or give the part no geometry at all.
      transform.makeTranslation(e[12], e[13], e[14]);
      const linear = new THREE.Matrix4().copy(world).setPosition(0, 0, 0);
      const norms = [0, 1, 2].map((c) => Math.hypot(e[c * 4], e[c * 4 + 1], e[c * 4 + 2]));
      const empty = !(Math.abs(linear.determinant()) > 1e-12 * norms[0] * norms[1] * norms[2]);
      const signature = empty ? "empty" : rowMajor(linear).join(",");
      bake = bakes.find((b) => b.signature === signature);
      if (!bake) {
        bake = { signature, empty, matrix: linear, key: `${part.index}:${bakes.length}`, fresh: true };
        bakes.push(bake);
      }
    }
    let positions = null;
    if (bake.fresh && bake.empty) {
      bake.fresh = false;
      positions = new Float32Array(0);
    } else if (bake.fresh) {
      bake.fresh = false;
      const local = this.localPositions(part);
      positions = new Float32Array(local.length);
      for (let i = 0; i < local.length; i += 3) {
        if (bake.scale) {
          positions[i] = local[i] * bake.scale[0];
          positions[i + 1] = local[i + 1] * bake.scale[1];
          positions[i + 2] = local[i + 2] * bake.scale[2];
        } else {
          _v.set(local[i], local[i + 1], local[i + 2]).applyMatrix4(bake.matrix);
          positions[i] = _v.x;
          positions[i + 1] = _v.y;
          positions[i + 2] = _v.z;
        }
      }
    }
    return { part, transform: rowMajor(transform), key: bake.key, positions, empty: Boolean(bake.empty) };
  }

  /** Triangle areas in the rest pose, in three.js units, to weigh colours. */
  restAreas() {
    this.restore();
    const identity = new THREE.Matrix4();
    const a = new THREE.Vector3();
    const b = new THREE.Vector3();
    const c = new THREE.Vector3();
    return this.parts.map((part) => {
      const p = this.positions(part, identity);
      const t = part.triangles;
      const areas = new Float64Array(t.length / 3);
      for (let i = 0; i < t.length; i += 3) {
        a.fromArray(p, t[i] * 3);
        b.fromArray(p, t[i + 1] * 3);
        c.fromArray(p, t[i + 2] * 3);
        areas[i / 3] = b.sub(a).cross(c.sub(a)).length() / 2;
      }
      return areas;
    });
  }
}
