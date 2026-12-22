extends Node2D
## An isometric hall of VoxelSplat sprites under one spotlight. Each sprite is drawn in
## flat colour with a screen-space normal map, so Godot's 2D lights shade it as if it
## were solid: faces turned to the light brighten and faces turned away stay dark.
##
## Shadows are worked out in 3D, as the shadow each object casts on the floor from the
## lamp, and drawn as dark polygons that take away the lamp's light. Godot's own 2D
## shadows are cast from a light's position on screen, which for a lamp hanging over an
## iso floor is in the wrong place.
##
## Run with `-- --flat` to leave the normal maps out, for comparison.

const SHADOW := preload("res://shadow.gdshader")

const TILE_PX := 32.0                   # VoxelSplat's tile_px, the default
const LEVEL_M := 0.816496580927726      # sqrt(2 / 3): the iso camera's height scale
const PIXELS_PER_TILE := 22.627416997969522  # TILE_PX / sqrt(2), along any screen axis
const PATH_Y := 2.5                     # the Fox walks east and back along this line
const PATH_X := Vector2(4.0, 11.0)
# Loops of the walk in one crossing: 7 tiles in 7 loops of 17 frames is 1.41 tiles a
# second, about the speed the paws on the floor slide back at in the walk, so they stay
# planted. A whole number keeps a round trip seamless when it repeats.
const LOOPS_PER_CROSSING := 7
const LAMP := Vector3(7.5, 2.5, 2.5)    # the spotlight, z tiles above the floor
const POOL_RADIUS := 4.5                # its pool of light on the floor, in tiles
const SPILL_RADIUS := 5.0               # how far it reaches upright faces, in tiles
const LAMP_COLOR := Color(1.0, 0.8, 0.5)
const POOL_ENERGY := 1.4
const SPILL_ENERGY := 0.7
const AMBIENT := Color(0.24, 0.25, 0.34)
# The floor that shadows fall on, in tiles: the hall inside its walls, short of the dais.
const FLOOR := [Vector2(1, 1), Vector2(14, 1), Vector2(14, 9), Vector2(1, 9)]
const PILLARS := [["pillar_west", Vector2(5, 4)], ["pillar_east", Vector2(9, 4)]]
const PILLAR_HEIGHT := 3.0
# The Fox's body for its shadow, an ellipsoid: centre height and half sizes, in tiles.
const FOX_CENTRE_Z := 0.4
const FOX_HALF := Vector3(0.75, 0.2, 0.25)

var flat := "--flat" in OS.get_cmdline_user_args()
var fox_east: Sprite2D
var fox_west: Sprite2D
var fox_shadow: Polygon2D
var fps := 24.0
var clock := 0.0


## Where a point in tiles (x east, y north, z up) lands on screen, as VoxelSplat's iso
## camera puts it. Every sprite is anchored on the projected scene origin.
static func project(p: Vector3) -> Vector2:
	return Vector2(
		TILE_PX / 2.0 * (p.x + p.y),
		TILE_PX / 4.0 * (p.x - p.y) - p.z * TILE_PX / 2.0 / LEVEL_M)


func _ready() -> void:
	texture_filter = CanvasItem.TEXTURE_FILTER_NEAREST
	position = Vector2(12, 180)  # centres the hall in the 480 x 320 view
	var ambient := CanvasModulate.new()
	ambient.color = AMBIENT
	add_child(ambient)

	sprite("hall").z_index = -1000
	for pillar in PILLARS:
		var corner: Vector2 = pillar[1]
		sprite(pillar[0]).z_index = depth(corner.x + 0.5, corner.y + 0.5)
		var points: Array[Vector3] = []
		for dx in [0.0, 1.0]:
			for dy in [0.0, 1.0]:
				for z in [0.0, PILLAR_HEIGHT]:
					points.append(Vector3(corner.x + dx, corner.y + dy, z))
		cast(points, shadow())
	fox_shadow = shadow()
	fox_east = sprite("fox_walk_east")
	fox_west = sprite("fox_walk_west")
	fps = sidecar("fox_walk_east").fps
	add_child(lamp_light(POOL_RADIUS, 0.5, 0.0, POOL_ENERGY))
	add_child(lamp_light(SPILL_RADIUS, 1.0, 0.5, SPILL_ENERGY))
	var fill := DirectionalLight2D.new()  # a faint cool light from the upper left
	fill.color = Color(0.55, 0.65, 1.0)
	fill.energy = 0.35
	fill.height = 0.5
	fill.rotation = -PI / 4.0
	add_child(fill)
	_process(0.0)


func sidecar(sheet: String) -> Dictionary:
	return JSON.parse_string(FileAccess.get_file_as_string("res://assets/%s.json" % sheet))


## A sprite from a VoxelSplat sheet: its colour, its normal map and its sidecar, which
## says where the scene origin sits in each frame.
func sprite(sheet: String) -> Sprite2D:
	var info := sidecar(sheet)
	var texture := CanvasTexture.new()
	texture.diffuse_texture = load("res://assets/%s.png" % sheet)
	if not flat:
		texture.normal_texture = load("res://assets/%s_normal.png" % sheet)
	var node := Sprite2D.new()
	node.texture = texture
	node.centered = false
	node.hframes = int(info.frame_count)
	node.offset = -Vector2(info.origin[0], info.origin[1])
	add_child(node)
	return node


## Draw order for things standing on the floor: nearer the camera (east and south) is
## later. Enough for this hall, where nothing that moves passes behind a pillar.
static func depth(x: float, y: float) -> int:
	return int(round((x - y) * 8.0))


func shadow() -> Polygon2D:
	var material := ShaderMaterial.new()
	material.shader = SHADOW
	material.set_shader_parameter("tile_px", TILE_PX)
	material.set_shader_parameter("lamp", Vector2(LAMP.x, LAMP.y))
	material.set_shader_parameter("pool_radius", POOL_RADIUS)
	material.set_shader_parameter("pool_energy", POOL_ENERGY)
	material.set_shader_parameter("spill_radius", SPILL_RADIUS)
	material.set_shader_parameter("spill_energy", SPILL_ENERGY)
	var node := Polygon2D.new()
	node.material = material
	node.z_index = -999  # on the floor, under everything standing on it
	add_child(node)
	return node


## Shapes `polygon` into the shadow that a convex object, given by points on it in
## tiles, casts on the floor from the lamp. Points as high as the lamp or higher cast
## past the edge of the light.
func cast(points: Array[Vector3], polygon: Polygon2D) -> void:
	var under_lamp := Vector2(LAMP.x, LAMP.y)
	var on_floor := PackedVector2Array()
	for p in points:
		var foot := Vector2(p.x, p.y)
		if p.z < LAMP.z - 0.01:
			on_floor.append(under_lamp + (foot - under_lamp) * LAMP.z / (LAMP.z - p.z))
		else:
			on_floor.append(under_lamp + (foot - under_lamp).normalized() * 4.0 * SPILL_RADIUS)
		on_floor.append(foot)  # and its foot, so the shadow meets the object
	var clipped := Geometry2D.intersect_polygons(
		Geometry2D.convex_hull(on_floor), PackedVector2Array(FLOOR))
	var screen := PackedVector2Array()
	if not clipped.is_empty():
		for p in clipped[0]:
			screen.append(project(Vector3(p.x, p.y, 0.0)))
	polygon.polygon = screen


## Light from the lamp. The node sits where the lamp is, which with its height sets
## the direction light arrives from at each pixel; the texture only says how strong it
## is there. Godot's 2D lights reach as far as their texture spans on screen, so the
## lamp is two lights: a pool on the floor, shifted down beneath the lamp and squashed
## 2:1 as a round pool looks from the iso camera (`squash` 0.5, `drop` 1), and a wider,
## dimmer round spill that reaches the faces of pillars and of the Fox standing up from
## the floor (`squash` 1, `drop` 0.5, centred halfway down).
func lamp_light(radius: float, squash: float, drop: float, energy: float) -> PointLight2D:
	var gradient := Gradient.new()
	gradient.offsets = PackedFloat32Array([0.0, 0.55, 1.0])
	gradient.colors = PackedColorArray([Color.WHITE, Color(0.75, 0.75, 0.75), Color.BLACK])
	var pool := GradientTexture2D.new()
	pool.gradient = gradient
	pool.fill = GradientTexture2D.FILL_RADIAL
	pool.fill_from = Vector2(0.5, 0.5)
	pool.fill_to = Vector2(1.0, 0.5)
	pool.width = int(radius * PIXELS_PER_TILE * 2.0)
	pool.height = int(pool.width * squash)
	var light := PointLight2D.new()
	light.texture = pool
	light.color = LAMP_COLOR
	light.energy = energy
	light.position = project(LAMP)
	light.offset = project(Vector3(LAMP.x, LAMP.y, LAMP.z * (1.0 - drop))) - light.position
	# Height is the lamp's distance towards the viewer: the 0.5 of world up that points
	# out of the screen, in screen pixels.
	light.height = LAMP.z * 0.5 * PIXELS_PER_TILE
	return light


## Seconds to walk from one end of the path to the other.
func crossing() -> float:
	return LOOPS_PER_CROSSING * fox_east.hframes / fps


func _process(delta: float) -> void:
	clock += delta
	var time := crossing()
	var leg := fmod(clock, 2.0 * time)
	var east := leg < time
	var x := PATH_X.x + (PATH_X.y - PATH_X.x) * (leg if east else 2.0 * time - leg) / time
	var fox := fox_east if east else fox_west
	fox_east.visible = east
	fox_west.visible = not east
	fox.frame = int(clock * fps) % fox.hframes
	# Whole splats (2 pixels) keep the Fox on the same pixel grid as the hall.
	fox.position = (project(Vector3(x, PATH_Y, 0.0)) / 2.0).round() * 2.0
	fox.z_index = depth(x, PATH_Y)
	var body: Array[Vector3] = []
	for ring in range(1, 6):
		var lat := PI * ring / 6.0
		for step in 16:
			var lon := TAU * step / 16.0
			body.append(Vector3(
				x + FOX_HALF.x * sin(lat) * cos(lon),
				PATH_Y + FOX_HALF.y * sin(lat) * sin(lon),
				FOX_CENTRE_Z + FOX_HALF.z * cos(lat)))
	cast(body, fox_shadow)
