@tool
extends EditorImportPlugin
# Bakes a .glb or .gltf into a SpriteFrames with the VoxelSplatBaker of the extension.

const NOTES := "res://.godot/voxelsplat_sprites.json"
const IMPORTER := "voxelsplat.sprites"

const PRESETS := [
	["Isometric, one view", {}],
	["Isometric, 4 directions", {"views": [0, 1, 2, 3]}],
	[
		"Top-down, 4 directions",
		{"views": [0, 1, 2, 3], "render": {"camera": {"kind": "tilt", "ground": 0.5}}},
	],
	[
		"Top-down, 8 directions",
		{
			"directions": 8,
			"views": [0, 1, 2, 3, 4, 5, 6, 7],
			"render": {"camera": {"kind": "tilt", "ground": 0.5}},
		},
	],
	["Side view", {"views": [0, 2], "render": {"camera": {"kind": "side"}}}],
]


func _get_importer_name() -> String:
	return IMPORTER


func _get_visible_name() -> String:
	return "voxelsplat sprites"


func _get_recognized_extensions() -> PackedStringArray:
	return PackedStringArray(["glb", "gltf"])


func _get_save_extension() -> String:
	return "res"


func _get_resource_type() -> String:
	return "SpriteFrames"


func _get_priority() -> float:
	return 0.5


func _get_import_order() -> int:
	return 0


func _get_preset_count() -> int:
	return PRESETS.size()


func _get_preset_name(preset_index: int) -> String:
	return PRESETS[preset_index][0]


func _get_import_options(_path: String, preset_index: int) -> Array[Dictionary]:
	var settings: Dictionary = PRESETS[preset_index][1]
	var text := "{}" if settings.is_empty() else JSON.stringify(settings, "\t")
	return [
		{"name": "profile", "default_value": "", "property_hint": PROPERTY_HINT_FILE, "hint_string": "*.json"},
		{"name": "variant", "default_value": ""},
		{"name": "settings", "default_value": text, "property_hint": PROPERTY_HINT_MULTILINE_TEXT},
		{"name": "lighting", "default_value": true},
		{"name": "centered", "default_value": true},
	]


func _get_option_visibility(_path: String, option_name: StringName, options: Dictionary) -> bool:
	if option_name == &"variant":
		return str(options.get("profile", "")) != ""
	return true


func _import(
	source_file: String,
	save_path: String,
	options: Dictionary,
	_platform_variants: Array[String],
	_gen_files: Array[String],
) -> Error:
	if not ClassDB.class_exists(&"VoxelSplatBaker"):
		push_error("%s: the voxelsplat extension is not loaded. Restart the editor once the addon is installed." % source_file)
		return ERR_UNAVAILABLE
	var baker: RefCounted = ClassDB.instantiate(&"VoxelSplatBaker")
	var wanted := options.duplicate()
	wanted["profile"] = plain_path(str(options.get("profile", "")))
	var baked: Dictionary = baker.call("bake", source_file, wanted)
	var version: String = str(baker.call("version"))
	note(source_file, version, baked.get("files", PackedStringArray()))
	for text in baked.get("warnings", PackedStringArray()):
		push_warning("%s: %s" % [source_file, text])
	var failure: String = str(baked.get("error", ""))
	if failure != "":
		push_error("%s: %s" % [source_file, failure])
		return FAILED
	var frames := build(baked["sheets"], bool(options.get("lighting", true)), bool(options.get("centered", true)))
	return ResourceSaver.save(frames, "%s.%s" % [save_path, _get_save_extension()], ResourceSaver.FLAG_COMPRESS)


# The file picker of newer versions may give a file's UID instead of its path.
func plain_path(path: String) -> String:
	if not path.begins_with("uid://"):
		return path
	var id := ResourceUID.text_to_id(path)
	return ResourceUID.get_id_path(id) if ResourceUID.has_id(id) else path


# One animation per entry of the sheets' animations. Frames share the textures of their sheet.
# Layers and the shadow become sprites of their own in the metadata, with the same animations and frames.
func build(sheets: Array, lighting: bool, centered: bool) -> SpriteFrames:
	# How far any frame reaches from the ground point: left and up, right and down. Clips have frames of
	# different sizes; padded to these, the ground point is the same in all of them.
	var before := Vector2.ZERO
	var after := Vector2.ZERO
	for sheet in sheets:
		var side: Dictionary = sheet["sidecar"]
		var origin := pair(side["origin"])
		var rest := pair(side["frame_size"]) - origin
		before = Vector2(maxf(before.x, origin.x), maxf(before.y, origin.y))
		after = Vector2(maxf(after.x, rest.x), maxf(after.y, rest.y))
	if centered:
		before = Vector2(maxf(before.x, after.x), maxf(before.y, after.y))
		after = before
	var data := new_data()
	var main := func(sheet: Dictionary) -> Dictionary: return sheet["images"]
	var frames := sprites(sheets, main, lighting, before, after, data)
	# Metadata only where some animation has data of that kind.
	for kind in ["points", "events", "boxes"]:
		var any := false
		for animation in data[kind]:
			any = any or not data[kind][animation].is_empty()
		if any:
			frames.set_meta(kind, data[kind])
	extras(frames, sheets, main, before, after)
	var names := {}
	for sheet in sheets:
		for layer in sheet.get("layers", {}):
			names[layer] = true
	var layers := {}
	var sorted := names.keys()
	sorted.sort()
	for layer: String in sorted:
		var pick := func(sheet: Dictionary) -> Dictionary: return sheet["layers"].get(layer, {})
		var own := sprites(sheets, pick, lighting, before, after, new_data())
		extras(own, sheets, pick, before, after)
		layers[layer] = own
	if not layers.is_empty():
		frames.set_meta("layers", layers)
	return frames


func new_data() -> Dictionary:
	return {"points": {}, "events": {}, "boxes": {}}


# The shadow, roles and role numbers of one set of images, as metadata of its sprites.
func extras(frames: SpriteFrames, sheets: Array, pick: Callable, before: Vector2, after: Vector2) -> void:
	var shadows := func(sheet: Dictionary) -> Dictionary:
		var images: Dictionary = pick.call(sheet)
		return {"color": images["shadow"]} if images.has("shadow") else {}
	if not shadows.call(sheets[0]).is_empty():
		frames.set_meta("shadow", sprites(sheets, shadows, false, before, after, new_data()))
	var roles := {}
	var numbers := {}
	for sheet in sheets:
		var images: Dictionary = pick.call(sheet)
		if not images.has("roles"):
			continue
		var texture := ImageTexture.create_from_image(images["roles"])
		for animation in sheet["animations"]:
			roles[animation["name"]] = texture
		for role in sheet["sidecar"].get("roles", []):
			numbers[role["name"]] = int(role["number"])
	if not roles.is_empty():
		frames.set_meta("roles", roles)
		frames.set_meta("role_numbers", numbers)


# The sprites of one image of every sheet, which `pick` takes from a sheet; a sheet whose image has no
# `color` gets no frames. Points, events and boxes are added to `data`.
func sprites(sheets: Array, pick: Callable, lighting: bool, before: Vector2, after: Vector2, data: Dictionary) -> SpriteFrames:
	var frames := SpriteFrames.new()
	if frames.has_animation(&"default"):
		frames.remove_animation(&"default")
	for sheet in sheets:
		var images: Dictionary = pick.call(sheet)
		if not images.has("color"):
			continue
		var side: Dictionary = sheet["sidecar"]
		var size := pair(side["frame_size"])
		var origin := pair(side["origin"])
		var atlas := sheet_texture(images, lighting)
		var margin := Rect2(before - origin, before + after - size)
		for animation in sheet["animations"]:
			var title := StringName(animation["name"])
			var moved := {}
			for point in animation["points"]:
				var list := PackedVector3Array()
				for p in animation["points"][point]:
					list.append(p + Vector3(margin.position.x, margin.position.y, 0.0))
				moved[point] = list
			data["points"][animation["name"]] = moved
			data["events"][animation["name"]] = animation["events"]
			var shifted := {}
			for box in animation["boxes"]:
				var list := []
				for r in animation["boxes"][box]:
					var rect: Rect2 = r
					if rect.has_area():
						rect.position += margin.position
					list.append(rect)
				shifted[box] = list
			data["boxes"][animation["name"]] = shifted
			frames.add_animation(title)
			frames.set_animation_speed(title, float(animation["fps"]))
			frames.set_animation_loop(title, bool(animation["loop"]))
			for index in animation["frames"]:
				var at: Dictionary = side["frames"][index]
				var texture := AtlasTexture.new()
				texture.atlas = atlas
				texture.region = Rect2(Vector2(at["x"], at["y"]), size)
				texture.margin = margin
				frames.add_frame(title, texture, 1.0)
	frames.set_meta("origin", before)
	return frames


func pair(value: Array) -> Vector2:
	return Vector2(float(value[0]), float(value[1]))


# The sheet's colour image, or with lighting a CanvasTexture holding its colour, normal and specular images.
func sheet_texture(images: Dictionary, lighting: bool) -> Texture2D:
	var colour := ImageTexture.create_from_image(images["color"])
	if not lighting:
		return colour
	var canvas := CanvasTexture.new()
	canvas.diffuse_texture = colour
	if images.has("normal"):
		canvas.normal_texture = ImageTexture.create_from_image(images["normal"])
	if images.has("specular"):
		canvas.specular_texture = ImageTexture.create_from_image(images["specular"])
	return canvas


# ---- Notes on the files a sprite depends on, kept to bake it again when one changes.


static func read_notes() -> Dictionary:
	if not FileAccess.file_exists(NOTES):
		return {}
	var parsed: Variant = JSON.parse_string(FileAccess.get_file_as_string(NOTES))
	if parsed is Dictionary and parsed.get("sources") is Dictionary:
		return parsed["sources"]
	return {}


static func write_notes(sources: Dictionary) -> void:
	DirAccess.make_dir_recursive_absolute(NOTES.get_base_dir())
	var file := FileAccess.open(NOTES, FileAccess.WRITE)
	if file == null:
		push_warning("%s: could not write the notes on changed files" % NOTES)
		return
	file.store_string(JSON.stringify({"sources": sources}, "\t"))


static func stamp(path: String) -> Dictionary:
	if not FileAccess.file_exists(path):
		return {"time": 0, "md5": ""}
	return {"time": FileAccess.get_modified_time(path), "md5": FileAccess.get_md5(path)}


# Notes the files of one source, also after a failure.
static func note(source: String, version: String, files: PackedStringArray) -> void:
	var sources := read_notes()
	var seen := {}
	for path in files:
		seen[path] = stamp(path)
	sources[source] = {"version": version, "files": seen}
	write_notes(sources)


# The sources whose files changed, or all of them after another version. Sources that are gone or
# belong to another importer are dropped from the notes.
static func stale_sources(version: String) -> PackedStringArray:
	var sources := read_notes()
	var stale := PackedStringArray()
	var dirty := false
	for source in sources.keys():
		if not FileAccess.file_exists(source) or not uses_importer(source):
			sources.erase(source)
			dirty = true
			continue
		var entry: Dictionary = sources[source]
		if str(entry.get("version", "")) != version:
			stale.append(source)
			continue
		var files: Dictionary = entry.get("files", {})
		var changed := false
		for path in files.keys():
			var then: Dictionary = files[path]
			var time := 0
			if FileAccess.file_exists(path):
				time = FileAccess.get_modified_time(path)
			if time == int(then.get("time", 0)):
				continue
			var now := stamp(path)
			if str(now["md5"]) != str(then.get("md5", "")):
				changed = true
			else:
				files[path] = now
				dirty = true
		if changed:
			stale.append(source)
	if dirty:
		write_notes(sources)
	return stale


static func uses_importer(source: String) -> bool:
	var config := ConfigFile.new()
	if config.load(source + ".import") != OK:
		return false
	return str(config.get_value("remap", "importer", "")) == IMPORTER
