// A 3D look at the loaded model in its current pose, from the sprite camera's angle,
// over a grid of tiles with an arrow at the front. It helps pick the facing and size;
// the sprites themselves always come from the CPU renderer.

import * as THREE from "three";
import { OrbitControls } from "three/addons/controls/OrbitControls.js";

// Each sprite camera's direction towards the viewer in scene space. The top camera
// leans a hair towards -X so that the orbit controls keep +Z up and the model's front,
// +X, points up the screen, as in the sprite.
const TOWARD = {
  iso: new THREE.Vector3(Math.sqrt(0.375), -Math.sqrt(0.375), 0.5),
  side: new THREE.Vector3(0, -1, 0),
  front: new THREE.Vector3(1, 0, 0),
  top: new THREE.Vector3(-0.001, 0, 1).normalize(),
};

/** Frees the GPU copies of a model's geometry, materials and textures. */
function release(root) {
  root.traverse((object) => {
    object.geometry?.dispose();
    const materials = Array.isArray(object.material) ? object.material : [object.material];
    for (const material of materials) {
      if (!material) continue;
      for (const value of Object.values(material)) if (value?.isTexture) value.dispose();
      material.dispose();
    }
  });
}

export class Viewer {
  constructor(canvas) {
    this.canvas = canvas;
    this.renderer = null;
    try {
      this.renderer = new THREE.WebGLRenderer({ canvas, antialias: true, alpha: true });
    } catch {
      // No WebGL: the sprite preview still works.
      return;
    }
    this.renderer.setPixelRatio(Math.min(2, globalThis.devicePixelRatio || 1));
    this.scene = new THREE.Scene();
    this.scene.add(new THREE.HemisphereLight(0xffffff, 0x445566, 2.2));
    const sun = new THREE.DirectionalLight(0xffffff, 2);
    sun.position.set(3, 6, 4);
    this.scene.add(sun);
    this.helpers = new THREE.Group();
    this.scene.add(this.helpers);
    this.camera = new THREE.OrthographicCamera(-1, 1, 1, -1, -1000, 1000);
    this.controls = new OrbitControls(this.camera, canvas);
    this.controls.addEventListener("change", () => this.draw());
    this.model = null;
    new ResizeObserver(() => this.#resize()).observe(canvas);
  }

  get available() {
    return Boolean(this.renderer);
  }

  #resize() {
    if (!this.renderer) return;
    const { clientWidth: w, clientHeight: h } = this.canvas;
    if (!w || !h) return;
    this.renderer.setSize(w, h, false);
    const aspect = w / h;
    const half = this.half ?? 1;
    Object.assign(this.camera, { left: -half * aspect, right: half * aspect, top: half, bottom: -half });
    this.camera.updateProjectionMatrix();
    this.draw();
  }

  /**
   * Shows `root` in its current pose, with the tile grid and front arrow of `fit`, seen
   * from the sprite camera `kind` turned by `turns` quarter turns; with the same model,
   * fit, camera and turns as last time it only redraws. `root` gets this viewer's scene as its parent,
   * which has no transform, so posing is unaffected.
   */
  show(root, fit, turns = 0, kind = "iso") {
    if (!this.renderer) return;
    if (this.model !== root) {
      if (this.model) {
        this.scene.remove(this.model);
        release(this.model);
      }
      this.model = root;
      this.scene.add(root);
    } else if (this.fit === fit && this.turns === turns && this.kind === kind) {
      // Same framing: keep the user's orbit and draw the new pose.
      this.draw();
      return;
    }
    this.fit = fit;
    this.turns = turns;
    this.kind = kind;
    this.helpers.clear();
    // Scene space back to the model's own space.
    const toModel = fit.matrix.clone().invert();
    const tile = 1 / fit.scale;
    const ground = new THREE.Vector3(0, 0, 0).applyMatrix4(toModel);
    const tiles = Math.max(4, Math.ceil(Math.max(...fit.size)) + 2);
    const grid = new THREE.GridHelper(tiles * tile, tiles, 0x8a9a5b, 0x3a4429);
    grid.applyMatrix4(new THREE.Matrix4().extractRotation(toModel).multiply(new THREE.Matrix4().makeRotationX(Math.PI / 2)));
    grid.position.copy(ground);
    this.helpers.add(grid);
    const front = new THREE.Vector3(1, 0, 0).transformDirection(toModel);
    this.helpers.add(new THREE.ArrowHelper(front, ground, tile * (fit.size[0] / 2 + 0.8), 0xd4e09b, tile * 0.3, tile * 0.18));
    // Look from the sprite camera, turned by the view's quarter turns.
    const turn = new THREE.Matrix4().makeRotationZ((-turns * Math.PI) / 2);
    const toward = (TOWARD[kind] ?? TOWARD.iso).clone().applyMatrix4(turn).transformDirection(toModel);
    const up = new THREE.Vector3(0, 0, 1).transformDirection(toModel);
    const centre = new THREE.Vector3(0, 0, fit.size[2] / 2).applyMatrix4(toModel);
    this.half = tile * (0.6 * Math.hypot(...fit.size) + 0.4);
    this.camera.up.copy(up);
    this.camera.position.copy(centre).addScaledVector(toward, tile * 20);
    this.camera.near = -tile * 100;
    this.camera.far = tile * 100;
    this.controls.target.copy(centre);
    this.controls.update();
    this.#resize();
  }

  draw() {
    if (this.renderer && this.model) this.renderer.render(this.scene, this.camera);
  }
}
