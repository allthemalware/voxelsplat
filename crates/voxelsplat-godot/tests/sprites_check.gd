extends SceneTree
# CONTRACT
# Checks the sprites that tests/sprites.sh imported against a render with the settings written out here.

var failures: Array[String] = []
var night := [Color8(0x10, 0x10, 0x20), Color8(0x80, 0x80, 0xa0), Color8(0xff, 0xff, 0xff)]
var first := [Color8(0x10, 0x10, 0x18), Color8(0xc0, 0x40, 0x30), Color8(0xf0, 0xe0, 0xc0)]
var second := [Color8(0x08, 0x18, 0x20), Color8(0x88, 0xc0, 0x70), Color8(0xe0, 0xf8, 0xd0)]


func expect(ok: bool, what: String) -> void:
	if not ok:
		failures.append(what)


func _init() -> void:
	var part: String = OS.get_cmdline_user_args()[0]
	match part:
		"sprites":
			check_trap(first)
			check_night()
			check_plain()
			check_model("res://art/loose.gltf", {"voxels_per_tile": 8}, true, true)
			check_model("res://art/layers.glb", {
				"voxels_per_tile": 8,
				"passes": ["shadow", "roles"],
				"shadow": {"to": [0.5, 0.25]},
				"parts": {"Blade": {"layer": "blade"}},
			}, true, true)
			check_model("res://art/two.glb", {"voxels_per_tile": 8}, true, false)
			expect(load("res://art/scene.glb") is PackedScene, "a model without the importer stays a scene")
		"palette":
			check_trap(second)
			check_night()
		"later":
			check_model("res://art/lost.glb", {"voxels_per_tile": 8}, true, true)
	for f in failures:
		printerr("FAIL: ", f)
	if failures.is_empty():
		print("PASS ", part)
	quit(0 if failures.is_empty() else 1)


func channels(colours: Array) -> Array:
	return colours.map(func(c: Color) -> Array: return [c.r8, c.g8, c.b8])


func check_trap(colours: Array) -> void:
	var frames := check_model("res://art/trap.glb", {
		"voxels_per_tile": 8,
		"views": [0, 1],
		"clips": [{"name": "swing", "fps": 6, "loop": false, "events": {"hit": 0.5}}],
		"sheet": {"spacing": 2},
		"boxes": true,
		"points": {"hub": "Blade"},
		"render": {"tile_px": 16, "outline": [20, 16, 24], "palette_lock": {"colors": channels(colours)}},
	}, true, true)
	if frames == null:
		return
	for animation in frames.get_animation_names():
		expect(frames.get_animation_speed(animation) == 6.0, "trap: speed from the profile's model entry")
		expect(not frames.get_animation_loop(animation), "trap: plays once")
		var hub: Vector3 = frames.get_meta("points")[animation]["hub"][0]
		var stands: Vector2 = frames.get_meta("origin")
		expect(hub.y < stands.y and absf(hub.x - stands.x) < 0.02, "trap: the blade turns above the ground point: %s" % hub)
		expect(frames.get_meta("events")[animation]["hit"] == 3, "trap: the blade hits in the middle of the clip")
	check_colours("trap", frames, colours)


func check_night() -> void:
	var frames := check_model("res://art/night.glb", {
		"voxels_per_tile": 8,
		"views": [0, 1],
		"render": {"tile_px": 16, "outline": [20, 16, 24], "palette_lock": {"colors": channels(night)}},
	}, false, false)
	if frames != null:
		check_colours("night", frames, night)


func check_plain() -> void:
	var frames := check_model("res://art/plain.glb", {}, true, true)
	if frames != null:
		expect(Array(frames.get_animation_names()) == ["swing"], "plain: one view is named after the clip")


func check_colours(what: String, frames: SpriteFrames, colours: Array) -> void:
	var image := sheet_images(frames.get_frame_texture(frames.get_animation_names()[0], 0))[0] as Image
	var seen := {}
	for y in image.get_height():
		for x in image.get_width():
			var c := image.get_pixel(x, y)
			if c.a8 > 0:
				seen[Color8(c.r8, c.g8, c.b8)] = true
	expect(seen.size() > 1, what + ": more than one colour")
	for c in seen:
		expect(c in colours, "%s: %s is in the palette" % [what, c])


# The colour, normal and specular images behind a frame; null where there is none.
func sheet_images(texture: Texture2D) -> Array:
	var atlas: Texture2D = (texture as AtlasTexture).atlas
	if atlas is CanvasTexture:
		var out := []
		for map in [atlas.diffuse_texture, atlas.normal_texture, atlas.specular_texture]:
			out.append(map.get_image() if map != null else null)
		return out
	return [atlas.get_image(), null, null]


# Points and boxes are moved by the padding around a frame; what a model doesn't have is no metadata.
func check_game_data(what: String, frames: SpriteFrames, animation: Dictionary, padding: Vector2) -> void:
	for kind in ["points", "events", "boxes"]:
		if animation[kind].is_empty():
			expect(not frames.has_meta(kind), "%s: no %s" % [what, kind])
	for point in animation["points"]:
		var list: PackedVector3Array = frames.get_meta("points")[animation["name"]][point]
		var direct: PackedVector3Array = animation["points"][point]
		expect(list.size() == animation["frames"].size() and list.size() == direct.size(), "%s: %s in every frame" % [what, point])
		for i in list.size():
			expect(list[i].is_equal_approx(direct[i] + Vector3(padding.x, padding.y, 0)), "%s: %s in frame %d" % [what, point, i])
	for box in animation["boxes"]:
		var list: Array = frames.get_meta("boxes")[animation["name"]][box]
		var direct: Array = animation["boxes"][box]
		expect(list.size() == animation["frames"].size() and list.size() == direct.size(), "%s: %s in every frame" % [what, box])
		for i in list.size():
			var moved: Rect2 = direct[i]
			if moved.has_area():
				moved.position += padding
			expect(list[i] == moved, "%s: %s in frame %d" % [what, box, i])
	if not animation["events"].is_empty():
		expect(frames.get_meta("events")[animation["name"]] == animation["events"], what + ": events")


# Layers are sprites of their own that lie over the model's.
func check_layers(what: String, frames: SpriteFrames, sheets: Array, lighting: bool) -> void:
	check_extras(what, frames, frames, sheets, func(sheet: Dictionary) -> Dictionary: return sheet["images"])
	var names: Array = sheets[0]["layers"].keys()
	expect(names == (["blade"] if what.ends_with("layers.glb") else []), "%s: layers %s" % [what, names])
	expect(frames.has_meta("layers") != names.is_empty(), what + ": layers only where the model has some")
	for layer: String in names:
		var sprites := frames.get_meta("layers")[layer] as SpriteFrames
		var images := func(sheet: Dictionary) -> Dictionary: return sheet["layers"][layer]
		var place := "%s layer %s" % [what, layer]
		check_over(place, frames, sprites, sheets, images, "color")
		check_extras(place, frames, sprites, sheets, images)
		for sheet in sheets:
			var maps := sheet_images(sprites.get_frame_texture(sheet["animations"][0]["name"], 0))
			for n in [1, 2]:
				if not lighting:
					expect(maps[n] == null, place + ": no light maps")
				else:
					var direct: Image = images.call(sheet)[["", "normal", "specular"][n]]
					expect(maps[n] != null and maps[n].get_data() == direct.get_data(), place + ": light maps")


# The shadow and the role images, only where they are asked for.
func check_extras(what: String, frames: SpriteFrames, sprites: SpriteFrames, sheets: Array, images: Callable) -> void:
	var made: Dictionary = images.call(sheets[0])
	for kind in ["shadow", "roles"]:
		expect(made.has(kind) == what.contains("layers.glb"), "%s: %s is rendered if asked for" % [what, kind])
		expect(sprites.has_meta(kind) == made.has(kind), "%s: %s if asked for" % [what, kind])
	expect(sprites.has_meta("role_numbers") == made.has("roles"), what + ": role numbers with the roles")
	if sprites.has_meta("shadow"):
		check_over(what + " shadow", frames, sprites.get_meta("shadow"), sheets, images, "shadow")
	if sprites.has_meta("roles"):
		for sheet in sheets:
			for animation in sheet["animations"]:
				var texture := sprites.get_meta("roles")[animation["name"]] as Texture2D
				expect(texture.get_image().get_data() == images.call(sheet)["roles"].get_data(), what + ": role image")
			for role in sheet["sidecar"]["roles"]:
				expect(sprites.get_meta("role_numbers")[role["name"]] == int(role["number"]), "%s: %s" % [what, role])


# Sprites that show another image of the same sheets, with every frame in the same place.
func check_over(what: String, frames: SpriteFrames, sprites: SpriteFrames, sheets: Array, images: Callable, kind: String) -> void:
	expect(sprites.get_animation_names() == frames.get_animation_names(), what + ": the same animations")
	expect(sprites.get_meta("origin") == frames.get_meta("origin"), what + ": the same origin")
	for sheet in sheets:
		for animation in sheet["animations"]:
			var name: String = animation["name"]
			expect(sprites.get_animation_speed(name) == frames.get_animation_speed(name), what + ": the same speed")
			expect(sprites.get_animation_loop(name) == frames.get_animation_loop(name), what + ": loops alike")
			expect(sprites.get_frame_count(name) == frames.get_frame_count(name), what + ": as many frames")
			for i in frames.get_frame_count(name):
				var below := frames.get_frame_texture(name, i) as AtlasTexture
				var above := sprites.get_frame_texture(name, i) as AtlasTexture
				expect(above.region == below.region and above.margin == below.margin, "%s: frame %d lies over the sprite" % [what, i])
			var image: Image = sheet_images(sprites.get_frame_texture(name, 0))[0]
			expect(image.get_data() == images.call(sheet)[kind].get_data(), what + ": same pixels as a direct render")


# Compares an imported model with a direct render.
func check_model(path: String, settings: Dictionary, lighting: bool, centered: bool) -> SpriteFrames:
	var frames := load(path) as SpriteFrames
	if frames == null:
		failures.append(path + " is not a SpriteFrames")
		return null
	var wanted := settings.duplicate(true)
	if lighting:
		wanted["passes"] = wanted.get("passes", []) + ["normal", "specular"]
		wanted["render"] = wanted.get("render", {})
		wanted["render"]["normal_space"] = "screen"
	wanted["sheet"] = wanted.get("sheet", {})
	wanted["sheet"]["max_size"] = 4096
	# Of the .gltf only the text is in its file; it is the same model as the scene.
	var source := path if path.ends_with(".glb") else "res://art/scene.glb"
	var model := VoxelSplatModel.load_glb(FileAccess.get_file_as_bytes(source))
	var sheets := model.render(JSON.stringify(wanted), 0)
	expect(model.last_error() == "", path + ": the comparison renders: " + model.last_error())
	var names := []
	var sizes := {}
	for sheet in sheets:
		sizes[str(sheet["sidecar"]["frame_size"])] = true
	expect(path != "res://art/two.glb" or sizes.size() == 2, "the two clips have frames of different sizes")
	for sheet in sheets:
		var side: Dictionary = sheet["sidecar"]
		var size := Vector2(side["frame_size"][0], side["frame_size"][1])
		var origin := Vector2(side["origin"][0], side["origin"][1])
		for animation in sheet["animations"]:
			var name: String = animation["name"]
			names.append(name)
			if not frames.has_animation(name):
				failures.append("%s has no animation %s, only %s" % [path, name, frames.get_animation_names()])
				continue
			expect(is_equal_approx(frames.get_animation_speed(name), animation["fps"]), "%s %s: speed" % [path, name])
			expect(frames.get_animation_loop(name) == animation["loop"], "%s %s: loop" % [path, name])
			expect(frames.get_frame_count(name) == animation["frames"].size(), "%s %s: frame count" % [path, name])
			for i in frames.get_frame_count(name):
				var place := "%s %s frame %d" % [path, name, i]
				var texture := frames.get_frame_texture(name, i) as AtlasTexture
				if texture == null:
					failures.append(place + " is not an AtlasTexture")
					continue
				var at: Dictionary = side["frames"][animation["frames"][i]]
				expect(texture.region == Rect2(Vector2(at["x"], at["y"]), size), place + ": region")
				var stands: Vector2 = frames.get_meta("origin")
				expect(texture.margin.position + origin == stands, place + ": the ground point is where the origin says")
				if centered:
					expect(texture.get_size() == stands * 2.0, place + ": the ground point is the middle")
				elif sheets.size() == 1:
					expect(texture.margin == Rect2(), place + ": no margin")
				expect(frames.get_frame_duration(name, i) == 1.0, place + ": duration")
			check_game_data(path + " " + name, frames, animation, frames.get_meta("origin") - origin)
			var images := sheet_images(frames.get_frame_texture(name, 0))
			var passes := ["color", "normal", "specular"] if lighting else ["color"]
			for n in 3:
				if n >= passes.size():
					expect(images[n] == null, "%s: no light maps" % path)
				elif images[n] == null:
					failures.append("%s has no %s map" % [path, passes[n]])
				else:
					var same: bool = images[n].get_data() == sheet["images"][passes[n]].get_data()
					expect(same, "%s: same %s pixels as a direct render" % [path, passes[n]])
	expect(Array(frames.get_animation_names()).size() == names.size(), "%s: only %s, not %s" % [path, names, frames.get_animation_names()])
	check_layers(path, frames, sheets, lighting)
	return frames
