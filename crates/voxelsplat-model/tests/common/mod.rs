//! Builds small glTF files for the tests.

#![allow(dead_code)]

use serde_json::{Value, json};

#[derive(Default)]
pub struct Builder {
    pub bin: Vec<u8>,
    pub views: Vec<Value>,
    pub accessors: Vec<Value>,
}

impl Builder {
    pub fn view(&mut self, bytes: &[u8]) -> usize {
        while self.bin.len() % 4 != 0 {
            self.bin.push(0);
        }
        self.views.push(json!({
            "buffer": 0, "byteOffset": self.bin.len(), "byteLength": bytes.len()
        }));
        self.bin.extend_from_slice(bytes);
        self.views.len() - 1
    }

    fn push(
        &mut self,
        view: usize,
        component: u32,
        count: usize,
        kind: &str,
        extra: Value,
    ) -> usize {
        let mut a = json!({
            "bufferView": view, "componentType": component, "count": count, "type": kind
        });
        if let Value::Object(map) = extra {
            for (k, v) in map {
                a[k] = v;
            }
        }
        self.accessors.push(a);
        self.accessors.len() - 1
    }

    pub fn floats(&mut self, data: &[f32], kind: &str) -> usize {
        let width = match kind {
            "SCALAR" => 1,
            "VEC2" => 2,
            "VEC3" => 3,
            "VEC4" => 4,
            "MAT4" => 16,
            _ => panic!(),
        };
        let bytes: Vec<u8> = data.iter().flat_map(|v| v.to_le_bytes()).collect();
        let view = self.view(&bytes);
        self.push(view, 5126, data.len() / width, kind, json!({}))
    }

    pub fn positions(&mut self, data: &[f32]) -> usize {
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        for v in data.chunks(3) {
            for k in 0..3 {
                lo[k] = lo[k].min(v[k]);
                hi[k] = hi[k].max(v[k]);
            }
        }
        let bytes: Vec<u8> = data.iter().flat_map(|v| v.to_le_bytes()).collect();
        let view = self.view(&bytes);
        self.push(
            view,
            5126,
            data.len() / 3,
            "VEC3",
            json!({"min": lo, "max": hi}),
        )
    }

    pub fn indices(&mut self, data: &[u32]) -> usize {
        let bytes: Vec<u8> = data
            .iter()
            .flat_map(|v| (*v as u16).to_le_bytes())
            .collect();
        let view = self.view(&bytes);
        self.push(view, 5123, data.len(), "SCALAR", json!({}))
    }

    pub fn joints(&mut self, data: &[u8]) -> usize {
        let view = self.view(data);
        self.push(view, 5121, data.len() / 4, "VEC4", json!({}))
    }

    pub fn document(&self, mut root: Value) -> Value {
        root["asset"] = json!({"version": "2.0"});
        root["buffers"] = json!([{"byteLength": self.bin.len()}]);
        root["bufferViews"] = json!(self.views);
        root["accessors"] = json!(self.accessors);
        root
    }

    pub fn glb(&self, root: Value) -> Vec<u8> {
        glb(&self.document(root), &self.bin)
    }
}

pub fn glb(json: &Value, bin: &[u8]) -> Vec<u8> {
    let mut text = serde_json::to_vec(json).unwrap();
    while text.len() % 4 != 0 {
        text.push(b' ');
    }
    let mut bin = bin.to_vec();
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let total = 12 + 8 + text.len() + 8 + bin.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(&0x4654_6C67u32.to_le_bytes());
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(text.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
    out.extend_from_slice(&text);
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x004E_4942u32.to_le_bytes());
    out.extend_from_slice(&bin);
    out
}

/// Vertices and outward-facing triangles of a box.
pub fn box_geometry(centre: [f32; 3], half: [f32; 3]) -> (Vec<f32>, Vec<u32>) {
    let mut positions = Vec::new();
    for i in 0..8u32 {
        for k in 0..3 {
            let sign = if (i >> k) & 1 == 1 { 1.0 } else { -1.0 };
            positions.push(centre[k] + sign * half[k]);
        }
    }
    let mut triangles = Vec::new();
    for axis in 0..3 {
        for high in [false, true] {
            let corners: Vec<u32> = (0..8u32)
                .filter(|i| ((i >> axis) & 1 == 1) == high)
                .collect();
            let normal = {
                let mut n = [0.0f32; 3];
                n[axis] = if high { 1.0 } else { -1.0 };
                n
            };
            // Order the face's four corners around its edge, then split into two triangles.
            let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
            let at = |c: u32, k: usize| if (c >> k) & 1 == 1 { 1 } else { 0 };
            let mut ring = corners.clone();
            ring.sort_by_key(|&c| match (at(c, u), at(c, v)) {
                (0, 0) => 0,
                (1, 0) => 1,
                (1, 1) => 2,
                _ => 3,
            });
            for tri in [[ring[0], ring[1], ring[2]], [ring[0], ring[2], ring[3]]] {
                let p = |c: u32| {
                    let i = c as usize * 3;
                    [positions[i], positions[i + 1], positions[i + 2]]
                };
                let (a, b, c) = (p(tri[0]), p(tri[1]), p(tri[2]));
                let e1 = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
                let e2 = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
                let cross = [
                    e1[1] * e2[2] - e1[2] * e2[1],
                    e1[2] * e2[0] - e1[0] * e2[2],
                    e1[0] * e2[1] - e1[1] * e2[0],
                ];
                let facing: f32 = (0..3).map(|k| cross[k] * normal[k]).sum();
                if facing > 0.0 {
                    triangles.extend_from_slice(&tri);
                } else {
                    triangles.extend_from_slice(&[tri[0], tri[2], tri[1]]);
                }
            }
        }
    }
    (positions, triangles)
}

/// A pivoting blade over a base: the rigid trap of the tests.
pub fn rigid_trap() -> Vec<u8> {
    let mut b = Builder::default();
    let (bp, bi) = box_geometry([0.0, 0.0, 0.0], [1.0, 0.1, 1.0]);
    let (kp, ki) = box_geometry([0.5, 0.0, 0.0], [0.5, 0.05, 0.1]);
    let (base_pos, base_idx) = (b.positions(&bp), b.indices(&bi));
    let (blade_pos, blade_idx) = (b.positions(&kp), b.indices(&ki));
    let times = b.floats(&[0.0, 1.0], "SCALAR");
    let h = std::f32::consts::FRAC_1_SQRT_2;
    let turns = b.floats(&[0.0, 0.0, 0.0, 1.0, 0.0, h, 0.0, h], "VEC4");
    b.glb(json!({
        "scene": 0,
        "scenes": [{"nodes": [0, 1]}],
        "nodes": [
            {"name": "Base", "mesh": 0, "translation": [0.0, 0.1, 0.0]},
            {"name": "Blade", "mesh": 1, "translation": [0.0, 0.5, 0.0],
             "extras": {"voxelsplat": {"strike": true}}}
        ],
        "meshes": [
            {"name": "BaseMesh", "primitives": [{"attributes": {"POSITION": base_pos}, "indices": base_idx, "material": 0}]},
            {"name": "BladeMesh", "primitives": [{"attributes": {"POSITION": blade_pos}, "indices": blade_idx, "material": 1}]}
        ],
        "materials": [
            {"name": "ash", "pbrMetallicRoughness": {"baseColorFactor": [0.2, 0.2, 0.2, 1.0]}},
            {"name": "rust", "pbrMetallicRoughness": {"baseColorFactor": [0.5, 0.2, 0.1, 1.0]}}
        ],
        "animations": [{
            "name": "swing",
            "samplers": [{"input": times, "output": turns, "interpolation": "LINEAR"}],
            "channels": [{"sampler": 0, "target": {"node": 1, "path": "rotation"}}]
        }]
    }))
}

/// One animated rigid node whose mesh has two primitives: a box in `rust` and a
/// box in `bone` beside it, turning a quarter about Y over a second.
pub fn two_material_arm() -> Vec<u8> {
    let mut b = Builder::default();
    let (ap, ai) = box_geometry([0.0, 0.0, 0.0], [0.5, 0.1, 0.1]);
    let (cp, ci) = box_geometry([0.7, 0.0, 0.0], [0.2, 0.2, 0.2]);
    let (arm_pos, arm_idx) = (b.positions(&ap), b.indices(&ai));
    let (cap_pos, cap_idx) = (b.positions(&cp), b.indices(&ci));
    let times = b.floats(&[0.0, 1.0], "SCALAR");
    let h = std::f32::consts::FRAC_1_SQRT_2;
    let turns = b.floats(&[0.0, 0.0, 0.0, 1.0, 0.0, h, 0.0, h], "VEC4");
    b.glb(json!({
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"name": "Arm", "mesh": 0, "translation": [0.0, 0.5, 0.0]}],
        "meshes": [{"name": "ArmMesh", "primitives": [
            {"attributes": {"POSITION": arm_pos}, "indices": arm_idx, "material": 0},
            {"attributes": {"POSITION": cap_pos}, "indices": cap_idx, "material": 1}
        ]}],
        "materials": [
            {"name": "rust", "pbrMetallicRoughness": {"baseColorFactor": [0.5, 0.2, 0.1, 1.0]}},
            {"name": "bone", "pbrMetallicRoughness": {"baseColorFactor": [0.9, 0.9, 0.8, 1.0]}}
        ],
        "animations": [{
            "name": "turn",
            "samplers": [{"input": times, "output": turns, "interpolation": "LINEAR"}],
            "channels": [{"sampler": 0, "target": {"node": 0, "path": "rotation"}}]
        }]
    }))
}

/// A square bar bent by two joints; the upper joint turns 90 degrees about Z.
pub fn skinned_bar() -> Vec<u8> {
    let mut b = Builder::default();
    let ring = [[-0.2f32, -0.2], [0.2, -0.2], [0.2, 0.2], [-0.2, 0.2]];
    let mut positions = Vec::new();
    let mut joints = Vec::new();
    let mut weights = Vec::new();
    for (r, y) in [0.0f32, 1.0, 2.0].into_iter().enumerate() {
        for c in ring {
            positions.extend_from_slice(&[c[0], y, c[1]]);
            joints.extend_from_slice(&[0u8, 1, 0, 0]);
            weights.extend_from_slice(&match r {
                0 => [1.0f32, 0.0, 0.0, 0.0],
                1 => [0.5, 0.5, 0.0, 0.0],
                _ => [0.0, 1.0, 0.0, 0.0],
            });
        }
    }
    let mut tris: Vec<u32> = Vec::new();
    for r in 0..2u32 {
        for c in 0..4u32 {
            let (a, bq) = (r * 4 + c, r * 4 + (c + 1) % 4);
            let (a2, b2) = (a + 4, bq + 4);
            tris.extend_from_slice(&[a, bq, b2, a, b2, a2]);
        }
    }
    tris.extend_from_slice(&[0, 2, 1, 0, 3, 2, 8, 9, 10, 8, 10, 11]);
    // Orient every triangle away from the bar's axis.
    for t in tris.chunks_mut(3) {
        let p = |i: u32| {
            let k = i as usize * 3;
            [positions[k], positions[k + 1], positions[k + 2]]
        };
        let (a, bb, c) = (p(t[0]), p(t[1]), p(t[2]));
        let e1 = [bb[0] - a[0], bb[1] - a[1], bb[2] - a[2]];
        let e2 = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let n = [
            e1[1] * e2[2] - e1[2] * e2[1],
            e1[2] * e2[0] - e1[0] * e2[2],
            e1[0] * e2[1] - e1[1] * e2[0],
        ];
        let mid = [
            (a[0] + bb[0] + c[0]) / 3.0,
            (a[1] + bb[1] + c[1]) / 3.0 - 1.0,
            (a[2] + bb[2] + c[2]) / 3.0,
        ];
        if n[0] * mid[0] + n[1] * mid[1] + n[2] * mid[2] < 0.0 {
            t.swap(1, 2);
        }
    }
    let pos = b.positions(&positions);
    let idx = b.indices(&tris);
    let jnt = b.joints(&joints);
    let wgt = b.floats(&weights, "VEC4");
    let mut ibm = vec![0.0f32; 32];
    for m in 0..2 {
        for d in 0..4 {
            ibm[m * 16 + d * 5] = 1.0;
        }
    }
    ibm[16 + 13] = -1.0; // joint 1 sits at y = 1
    let ibm = b.floats(&ibm, "MAT4");
    let times = b.floats(&[0.0, 1.0], "SCALAR");
    let h = std::f32::consts::FRAC_1_SQRT_2;
    let turns = b.floats(&[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, h, h], "VEC4");
    b.glb(json!({
        "scene": 0,
        "scenes": [{"nodes": [0, 2]}],
        "nodes": [
            {"name": "Root", "children": [1]},
            {"name": "Mid", "translation": [0.0, 1.0, 0.0]},
            {"name": "Bar", "mesh": 0, "skin": 0}
        ],
        "meshes": [{"primitives": [{
            "attributes": {"POSITION": pos, "JOINTS_0": jnt, "WEIGHTS_0": wgt},
            "indices": idx, "material": 0}]}],
        "materials": [{"name": "bone"}],
        "skins": [{"joints": [0, 1], "inverseBindMatrices": ibm}],
        "animations": [{
            "name": "bend",
            "samplers": [{"input": times, "output": turns}],
            "channels": [{"sampler": 0, "target": {"node": 1, "path": "rotation"}}]
        }]
    }))
}

/// A 2x2 grid of quads, each showing one texel of a 2x2 PNG.
pub fn textured_quads(texture_pixels: [[u8; 3]; 4]) -> Vec<u8> {
    let mut b = Builder::default();
    let mut positions = Vec::new();
    let mut uvs = Vec::new();
    let mut tris = Vec::new();
    for j in 0..2u32 {
        for i in 0..2u32 {
            let base = positions.len() as u32 / 3;
            for (dx, dy) in [(0, 0), (1, 0), (1, 1), (0, 1)] {
                let (x, y) = ((i + dx) as f32, (j + dy) as f32);
                positions.extend_from_slice(&[x, y, 0.0]);
                uvs.extend_from_slice(&[x / 2.0, 1.0 - y / 2.0]);
            }
            tris.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        }
    }
    let mut png_bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png_bytes, 2, 2);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        let data: Vec<u8> = texture_pixels.iter().flatten().copied().collect();
        writer.write_image_data(&data).unwrap();
    }
    let pos = b.positions(&positions);
    let uv = b.floats(&uvs, "VEC2");
    let idx = b.indices(&tris);
    let image = b.view(&png_bytes);
    b.glb(json!({
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"name": "Quads", "mesh": 0}],
        "meshes": [{"primitives": [{
            "attributes": {"POSITION": pos, "TEXCOORD_0": uv}, "indices": idx, "material": 0}]}],
        "materials": [{"name": "Painted", "pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}}],
        "textures": [{"source": 0, "sampler": 0}],
        "samplers": [{"wrapS": 33071, "wrapT": 33071}],
        "images": [{"bufferView": image, "mimeType": "image/png"}]
    }))
}

/// A 1 x 1 x 2 box (long along glTF Z) as one still part.
pub fn tall_box() -> Vec<u8> {
    let mut b = Builder::default();
    let (p, i) = box_geometry([0.0; 3], [0.5, 0.5, 1.0]);
    let (pos, idx) = (b.positions(&p), b.indices(&i));
    b.glb(json!({
        "scene": 0, "scenes": [{"nodes": [0]}],
        "nodes": [{"name": "Box", "mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": pos}, "indices": idx}]}]
    }))
}
