// Triangle colours from a model's materials, and the palette roles they become.
//
// Each triangle takes its material's base colour, times its texture at the triangle's
// UV centre and its vertex colours, as the Fox example does in Blender. The colours
// are then grouped into a few palette roles, so the voxelsplat speckle and shading
// work on flat masses rather than on texture noise.

/** sRGB byte to linear light. */
export function srgbToLinear(byte) {
  const c = byte / 255;
  return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
}

/** Linear light to an sRGB byte. */
export function linearToSrgb(value) {
  const c = Math.min(1, Math.max(0, value));
  const s = c <= 0.0031308 ? c * 12.92 : 1.055 * c ** (1 / 2.4) - 0.055;
  return Math.round(s * 255);
}

const SRGB = "srgb";

function wrap(value, mode) {
  // three.js wrap modes: 1000 repeat, 1001 clamp to edge, 1002 mirrored repeat.
  if (mode === 1001) return Math.min(1, Math.max(0, value));
  if (mode === 1002) {
    const period = ((value % 2) + 2) % 2;
    return period > 1 ? 2 - period : period;
  }
  return value - Math.floor(value);
}

function uvAttribute(geometry, channel) {
  const name = channel ? `uv${channel}` : "uv";
  return geometry.attributes[name] ?? geometry.attributes.uv ?? null;
}

/**
 * Linear RGB of a texture at a UV, or null when its pixels are unavailable.
 * `pixels(image)` returns `{width, height, data}` (RGBA bytes) or null.
 */
function sampleTexture(texture, u, v, pixels) {
  const image = texture.image;
  const data = image && pixels(image);
  if (!data || !data.width || !data.height) return null;
  if (texture.matrixAutoUpdate) texture.updateMatrix();
  const m = texture.matrix.elements;
  const tu = m[0] * u + m[3] * v + m[6];
  const tv = m[1] * u + m[4] * v + m[7];
  const x = Math.min(data.width - 1, Math.floor(wrap(tu, texture.wrapS) * data.width));
  const yUnit = wrap(tv, texture.wrapT);
  const y = Math.min(data.height - 1, Math.floor((texture.flipY ? 1 - yUnit : yUnit) * data.height));
  const at = (y * data.width + x) * 4;
  const rgb = [data.data[at], data.data[at + 1], data.data[at + 2]];
  return texture.colorSpace === SRGB ? rgb.map(srgbToLinear) : rgb.map((c) => c / 255);
}

/**
 * sRGB colours (3 bytes per triangle) of every part's triangles. `pixels` reads an
 * image's RGBA bytes; without it textures are skipped.
 */
export function triangleColours(parts, pixels = () => null) {
  return parts.map((part) => {
    const out = new Uint8Array(part.triangles.length);
    let at = 0;
    for (const member of part.members) {
      memberColours(member, pixels, out, at);
      at += member.triangles.length;
    }
    return out;
  });
}

function memberColours(member, pixels, out, at) {
  const mesh = member.mesh;
  const geometry = mesh.geometry;
  const materials = Array.isArray(mesh.material) ? mesh.material : [mesh.material];
  const t = member.triangles;
  const colours = geometry.attributes.color;
  for (let i = 0; i < t.length; i += 3) {
    const material = materials[member.materials[i / 3]] ?? materials[0];
    let rgb = material?.color ? [material.color.r, material.color.g, material.color.b] : [0.5, 0.5, 0.5];
    const map = material?.map;
    if (map) {
      const uv = uvAttribute(geometry, map.channel);
      if (uv) {
        let u = 0;
        let v = 0;
        for (let k = 0; k < 3; k++) {
          u += uv.getX(t[i + k]) / 3;
          v += uv.getY(t[i + k]) / 3;
        }
        const texel = sampleTexture(map, u, v, pixels);
        if (texel) rgb = rgb.map((c, k) => c * texel[k]);
      }
    }
    if (material?.vertexColors && colours) {
      const mean = [0, 0, 0];
      for (let k = 0; k < 3; k++) {
        mean[0] += colours.getX(t[i + k]) / 3;
        mean[1] += colours.getY(t[i + k]) / 3;
        mean[2] += colours.getZ(t[i + k]) / 3;
      }
      rgb = rgb.map((c, k) => c * mean[k]);
    }
    out[at + i] = linearToSrgb(rgb[0]);
    out[at + i + 1] = linearToSrgb(rgb[1]);
    out[at + i + 2] = linearToSrgb(rgb[2]);
  }
}

function toOklab([r, g, b]) {
  const [lr, lg, lb] = [r, g, b].map(srgbToLinear);
  const l = Math.cbrt(0.4122214708 * lr + 0.5363325363 * lg + 0.0514459929 * lb);
  const m = Math.cbrt(0.2119034982 * lr + 0.6806995451 * lg + 0.1073969566 * lb);
  const s = Math.cbrt(0.0883024619 * lr + 0.2817188376 * lg + 0.6299787005 * lb);
  return [
    0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s,
    1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s,
    0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s,
  ];
}

function fromOklab([L, a, b]) {
  const l = (L + 0.3963377774 * a + 0.2158037573 * b) ** 3;
  const m = (L - 0.1055613458 * a - 0.0638541728 * b) ** 3;
  const s = (L - 0.0894841775 * a - 1.291485548 * b) ** 3;
  return [
    4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
    -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
    -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s,
  ].map(linearToSrgb);
}

const distance2 = (a, b) => (a[0] - b[0]) ** 2 + (a[1] - b[1]) ** 2 + (a[2] - b[2]) ** 2;

/**
 * Groups triangle colours into at most `count` palette entries, heaviest first.
 * `weights` give each triangle's share (its area). Returns `{palette, assignment}`:
 * palette entries are `{rgb, weight}` (weight as a fraction of the total) and
 * `assignment[p][t]` is the palette index of triangle `t` of part `p`. Deterministic:
 * the same colours and weights always give the same palette.
 */
export function clusterColours(colours, weights, count = 8) {
  // Weigh each distinct colour by the area it covers.
  const keys = new Map();
  const unique = [];
  colours.forEach((part, p) => {
    for (let i = 0; i < part.length; i += 3) {
      const key = (part[i] << 16) | (part[i + 1] << 8) | part[i + 2];
      let entry = keys.get(key);
      if (!entry) {
        entry = { key, rgb: [part[i], part[i + 1], part[i + 2]], weight: 0 };
        keys.set(key, entry);
        unique.push(entry);
      }
      // A zero-area triangle still counts a little, so no colour has no weight.
      entry.weight += Math.max(weights[p][i / 3], 1e-12);
    }
  });
  const total = unique.reduce((sum, u) => sum + u.weight, 0) || 1;
  unique.sort((a, b) => b.weight - a.weight || a.key - b.key);
  for (const u of unique) u.lab = toOklab(u.rgb);

  let centres;
  let members;
  if (unique.length <= count) {
    centres = unique.map((u) => u.lab);
    members = unique.map((_, i) => i);
  } else {
    // Farthest-point seeds from the heaviest colour, then weighted k-means in OKLab.
    centres = [unique[0].lab];
    const nearest = unique.map((u) => distance2(u.lab, centres[0]));
    while (centres.length < count) {
      let best = -1;
      let bestScore = -1;
      unique.forEach((u, i) => {
        const score = nearest[i] * u.weight;
        if (score > bestScore) {
          best = i;
          bestScore = score;
        }
      });
      if (bestScore <= 0) break;
      centres.push(unique[best].lab);
      unique.forEach((u, i) => { nearest[i] = Math.min(nearest[i], distance2(u.lab, unique[best].lab)); });
    }
    members = new Array(unique.length).fill(0);
    for (let round = 0; round < 24; round++) {
      let moved = false;
      unique.forEach((u, i) => {
        let best = 0;
        for (let c = 1; c < centres.length; c++) {
          if (distance2(u.lab, centres[c]) < distance2(u.lab, centres[best])) best = c;
        }
        if (best !== members[i]) moved = true;
        members[i] = best;
      });
      const sums = centres.map(() => [0, 0, 0, 0]);
      unique.forEach((u, i) => {
        const s = sums[members[i]];
        for (let k = 0; k < 3; k++) s[k] += u.lab[k] * u.weight;
        s[3] += u.weight;
      });
      centres = centres.map((c, j) => (sums[j][3] > 0 ? sums[j].slice(0, 3).map((v) => v / sums[j][3]) : c));
      if (!moved && round > 0) break;
    }
  }

  // Heaviest group first; empty groups drop out.
  const groups = centres.map((lab, index) => ({ index, lab, weight: 0, exact: null }));
  unique.forEach((u, i) => { groups[members[i]].weight += u.weight; });
  if (unique.length <= count) groups.forEach((g, i) => { g.exact = unique[i].rgb; });
  const order = groups.filter((g) => g.weight > 0).sort((a, b) => b.weight - a.weight || a.index - b.index);
  const remap = new Map(order.map((g, i) => [g.index, i]));
  const palette = order.map((g) => ({ rgb: g.exact ?? fromOklab(g.lab), weight: g.weight / total }));
  const indexOf = new Map(unique.map((u, i) => [u.key, remap.get(members[i])]));
  const assignment = colours.map((part) => {
    const out = new Uint16Array(part.length / 3);
    for (let i = 0; i < part.length; i += 3) out[i / 3] = indexOf.get((part[i] << 16) | (part[i + 1] << 8) | part[i + 2]);
    return out;
  });
  return { palette, assignment };
}

/** `#rrggbb` for an sRGB triple, and back. */
export const toHex = (rgb) => `#${rgb.map((c) => c.toString(16).padStart(2, "0")).join("")}`;
export const fromHex = (hex) => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16));
