shader_type canvas_item;
render_mode unshaded;
// A shadow on the floor of the hall. It takes away the lamp's light and leaves the
// ambient light, so it fades out where the lamp's pools of light fade out. The
// polygon's own coordinates are screen pixels from the projected scene origin.

uniform float tile_px = 32.0;
uniform vec2 lamp;                // the floor point under the lamp, in tiles
uniform float pool_radius;
uniform float pool_energy;
uniform float spill_radius;
uniform float spill_energy;
uniform float ambient = 0.3;      // light left in the shadow

varying vec2 floor_tiles;

void vertex() {
	// Undo the iso projection of the floor, z = 0: x + y = sx / (t / 2), x - y = sy / (t / 4).
	float sum = VERTEX.x / (tile_px / 2.0);
	float difference = VERTEX.y / (tile_px / 4.0);
	floor_tiles = vec2(sum + difference, sum - difference) * 0.5;
}

// The lamp textures' radial gradient: 1 at the centre, 0.75 at 55 %, 0 at the rim.
float pool(float t) {
	return t < 0.55 ? mix(1.0, 0.75, t / 0.55) : max(mix(0.75, 0.0, (t - 0.55) / 0.45), 0.0);
}

void fragment() {
	float d = distance(floor_tiles, lamp);
	// The spill is centred halfway up the lamp on screen; on the floor that is roughly
	// half as strong at the same distance.
	float light = pool_energy * pool(d / pool_radius) + 0.5 * spill_energy * pool(d / spill_radius);
	COLOR = vec4(0.0, 0.0, 0.0, light / (light + ambient));
}
