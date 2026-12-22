extends Node2D
## What the demo's scenes share: VoxelSplat's iso projection, sprites from its sheets
## with their screen-space normal maps, draw order, the hall itself, and lamps that light
## it through those normal maps and cast shadows across its floor.
##
## Shadows are worked out in 3D, as the shadow each object casts on the floor from a
## lamp, and drawn as dark polygons that take away that lamp's light. Godot's own 2D
## shadows are cast from a light's position on screen, which for a lamp above an iso
## floor is in the wrong place.
##
## Run a scene with `-- --flat` to leave the normal maps out, for comparison.

const SHADOW := preload("res://shadow.gdshader")

const TILE_PX := 32.0                   # VoxelSplat's tile_px, the default
const LEVEL_M := 0.816496580927726      # sqrt(2 / 3): the iso camera's height scale
const PIXELS_PER_TILE := 22.627416997969522  # TILE_PX / sqrt(2), along any screen axis
# The floor that shadows fall on, in tiles: the hall inside its walls, short of the dais.
const FLOOR := [Vector2(1, 1), Vector2(14, 1), Vector2(14, 9), Vector2(1, 9)]
const PILLARS := [["pillar_west", Vector2(5, 4)], ["pillar_east", Vector2(9, 4)]]
const PILLAR_HEIGHT := 3.0


## A light hanging in the hall, as two Godot lights, and the shadows it casts.
class Lamp:
	var position: Vector3
	var pool_energy: float
	var spill_energy: float
	var pool: PointLight2D
	var spill: PointLight2D
	var shadows: Array[Polygon2D] = []


var flat := "--flat" in OS.get_cmdline_user_args()


## Where a point in tiles (x east, y north, z up) lands on screen, as VoxelSplat's iso
## camera puts it. Every sprite is anchored on the projected scene origin.
static func project(p: Vector3) -> Vector2:
	return Vector2(
		TILE_PX / 2.0 * (p.x + p.y),
		TILE_PX / 4.0 * (p.x - p.y) - p.z * TILE_PX / 2.0 / LEVEL_M)


## Draw order for things standing on the floor: nearer the camera (east and south) is
## later. Enough for these scenes, where nothing that moves passes through a pillar.
static func depth(x: float, y: float) -> int:
	return int(round((x - y) * 8.0))


## The corners of a box, in tiles.
static func box(corner: Vector3, size: Vector3) -> Array[Vector3]:
	var points: Array[Vector3] = []
	for dx in [0.0, size.x]:
		for dy in [0.0, size.y]:
			for dz in [0.0, size.z]:
				points.append(corner + Vector3(dx, dy, dz))
	return points


## Points on an ellipsoid, in tiles: a body's stand-in for casting its shadow.
static func ellipsoid(centre: Vector3, half: Vector3) -> Array[Vector3]:
	var points: Array[Vector3] = []
	for ring in range(1, 6):
		var lat := PI * ring / 6.0
		for step in 16:
			var lon := TAU * step / 16.0
			points.append(centre + Vector3(
				half.x * sin(lat) * cos(lon), half.y * sin(lat) * sin(lon), half.z * cos(lat)))
	return points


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


## Places a sprite at a point in tiles, on whole splats (2 pixels) so it keeps to the
## same pixel grid as the hall.
static func place(node: Node2D, p: Vector3) -> void:
	node.position = (project(p) / 2.0).round() * 2.0


## The hall, its pillars, the ambient light and a faint cool light from the upper left.
func build_hall(ambient: Color) -> void:
	texture_filter = CanvasItem.TEXTURE_FILTER_NEAREST
	position = Vector2(12, 180)  # centres the hall in the 480 x 320 view
	var modulate_node := CanvasModulate.new()
	modulate_node.color = ambient
	add_child(modulate_node)
	sprite("hall").z_index = -1000
	for pillar in PILLARS:
		var corner: Vector2 = pillar[1]
		sprite(pillar[0]).z_index = depth(corner.x + 0.5, corner.y + 0.5)
	var fill := DirectionalLight2D.new()
	fill.color = Color(0.55, 0.65, 1.0)
	fill.energy = 0.35
	fill.height = 0.5
	fill.rotation = -PI / 4.0
	add_child(fill)


## The corners of each pillar, for its shadows.
func pillar_boxes() -> Array:
	var boxes := []
	for pillar in PILLARS:
		var corner: Vector2 = pillar[1]
		boxes.append(box(Vector3(corner.x, corner.y, 0.0), Vector3(1.0, 1.0, PILLAR_HEIGHT)))
	return boxes


## A lamp in the hall. Its light is two Godot lights, because a 2D light reaches only as
## far as its texture spans on screen: a pool on the floor, squashed 2:1 as a round pool
## looks from the iso camera and shifted down beneath the lamp, and a wider, dimmer round
## spill centred halfway down that reaches faces standing up from the floor.
func add_lamp(at: Vector3, color: Color, pool_radius: float, spill_radius: float,
		pool_energy: float, spill_energy: float) -> Lamp:
	var lamp := Lamp.new()
	lamp.pool_energy = pool_energy
	lamp.spill_energy = spill_energy
	lamp.pool = light(pool_radius, 0.5, color)
	lamp.spill = light(spill_radius, 1.0, color)
	lamp.pool.set_meta("radius", pool_radius)
	lamp.spill.set_meta("radius", spill_radius)
	move_lamp(lamp, at, 1.0)
	return lamp


func light(radius: float, squash: float, color: Color) -> PointLight2D:
	var gradient := Gradient.new()
	gradient.offsets = PackedFloat32Array([0.0, 0.55, 1.0])
	gradient.colors = PackedColorArray([Color.WHITE, Color(0.75, 0.75, 0.75), Color.BLACK])
	var texture := GradientTexture2D.new()
	texture.gradient = gradient
	texture.fill = GradientTexture2D.FILL_RADIAL
	texture.fill_from = Vector2(0.5, 0.5)
	texture.fill_to = Vector2(1.0, 0.5)
	texture.width = int(radius * PIXELS_PER_TILE * 2.0)
	texture.height = int(texture.width * squash)
	var node := PointLight2D.new()
	node.texture = texture
	node.color = color
	add_child(node)
	return node


## Moves a lamp and sets how bright it is (1 as made, 0 off), shadows included. A light
## node sits where its lamp is, which with its height sets the direction light arrives
## from at each pixel; height is the lamp's distance towards the viewer, the 0.5 of world
## up that points out of the screen, in screen pixels.
func move_lamp(lamp: Lamp, at: Vector3, brightness: float) -> void:
	lamp.position = at
	for pair in [[lamp.pool, 1.0, lamp.pool_energy], [lamp.spill, 0.5, lamp.spill_energy]]:
		var node: PointLight2D = pair[0]
		node.position = project(at)
		node.offset = project(Vector3(at.x, at.y, at.z * (1.0 - pair[1]))) - node.position
		node.height = at.z * 0.5 * PIXELS_PER_TILE
		node.energy = pair[2] * brightness
		node.enabled = brightness > 0.0
	for polygon in lamp.shadows:
		var material: ShaderMaterial = polygon.material
		material.set_shader_parameter("lamp", Vector2(at.x, at.y))
		material.set_shader_parameter("pool_energy", lamp.pool_energy * brightness)
		material.set_shader_parameter("spill_energy", lamp.spill_energy * brightness)


## A shadow on the floor from a lamp, to be shaped with cast(). `ambient` is how much
## light is left in it.
func lamp_shadow(lamp: Lamp, ambient := 0.3) -> Polygon2D:
	var material := ShaderMaterial.new()
	material.shader = SHADOW
	material.set_shader_parameter("tile_px", TILE_PX)
	material.set_shader_parameter("pool_radius", lamp.pool.get_meta("radius"))
	material.set_shader_parameter("spill_radius", lamp.spill.get_meta("radius"))
	material.set_shader_parameter("ambient", ambient)
	var node := Polygon2D.new()
	node.material = material
	node.z_index = -999  # on the floor, under everything standing on it
	add_child(node)
	lamp.shadows.append(node)
	move_lamp(lamp, lamp.position, 1.0 if lamp.pool.enabled else 0.0)
	return node


## Shapes `polygon` into the shadow that a convex object, given by points on it in
## tiles, casts on the floor from a lamp. Points as high as the lamp or higher cast past
## the edge of its light.
func cast(points: Array[Vector3], polygon: Polygon2D, lamp: Lamp) -> void:
	var at := lamp.position
	var under := Vector2(at.x, at.y)
	var reach: float = 4.0 * lamp.spill.get_meta("radius")
	var on_floor := PackedVector2Array()
	for p in points:
		var foot := Vector2(p.x, p.y)
		if p.z < at.z - 0.01:
			on_floor.append(under + (foot - under) * at.z / (at.z - p.z))
		else:
			on_floor.append(under + (foot - under).normalized() * reach)
		on_floor.append(foot)  # and its foot, so the shadow meets the object
	var clipped := Geometry2D.intersect_polygons(
		Geometry2D.convex_hull(on_floor), PackedVector2Array(FLOOR))
	var screen := PackedVector2Array()
	if not clipped.is_empty():
		for p in clipped[0]:
			screen.append(project(Vector3(p.x, p.y, 0.0)))
	polygon.polygon = screen
