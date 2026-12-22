extends SceneTree
# Headless check of the extension: run with --script after the project has been imported.

var failures: Array[String] = []


func expect(ok: bool, what: String) -> void:
	if not ok:
		failures.append(what)


func _init() -> void:
	var path := OS.get_environment("VS_FIXTURE")
	var bytes := FileAccess.get_file_as_bytes(path)
	expect(bytes.size() > 0, "fixture readable: " + path)

	expect(VoxelSplatModel.version().contains("scene format"), "version string")

	var model := VoxelSplatModel.load_glb(bytes)
	if model == null:
		finish("load_glb returned null: " + VoxelSplatModel.last_load_error())
		return
	expect(VoxelSplatModel.last_load_error() == "", "no load error after success")

	var info := model.info()
	var clips: Array = info.get("clips", [])
	expect(clips.size() == 1 and clips[0]["name"] == "swing", "info lists the swing clip")
	var ids := []
	for part in info.get("parts", []):
		ids.append(part["id"])
	ids.sort()
	expect(ids == ["Base", "Blade"], "info lists both parts: " + str(ids))

	var settings := '{"voxels_per_tile": 8, "views": [0, 1], "passes": ["normal", "depth"]}'
	var direct := model.render(settings, 2)
	expect(model.last_error() == "", "render error: " + model.last_error())
	expect(direct.size() == 1, "one clip rendered")
	if direct.size() == 1:
		check_entry(direct[0])

	var job := model.start_render(settings, 2)
	expect(job != null, "start_render gave a job")
	if job != null:
		var guard := 0
		while not job.is_done() and guard < 60000:
			OS.delay_msec(5)
			guard += 5
		expect(job.is_done(), "job finished")
		expect(job.progress() == 1.0, "progress reaches 1")
		var threaded := job.take_result()
		expect(job.error() == "", "job error: " + job.error())
		expect(threaded.size() == direct.size(), "job result count")
		if threaded.size() == direct.size() and direct.size() == 1:
			for pass_name in direct[0]["images"]:
				var a: Image = direct[0]["images"][pass_name]
				var b: Image = threaded[0]["images"].get(pass_name)
				expect(b != null and a.get_data() == b.get_data(), "same pixels for " + pass_name)
			expect(direct[0]["sidecar"] == threaded[0]["sidecar"], "same sidecar")
		expect(job.take_result().size() == 0, "second take is empty")

	var bad := VoxelSplatModel.load_glb(PackedByteArray([1, 2, 3, 4]))
	expect(bad == null, "bad file gives null")
	expect(VoxelSplatModel.last_load_error() != "", "bad file sets last_load_error")

	expect(model.start_render("{", 1) == null and model.last_error() != "", "bad settings rejected")

	var cancelled := model.start_render(settings, 1)
	cancelled.cancel()
	while not cancelled.is_done():
		OS.delay_msec(5)
	cancelled.take_result()

	finish("")


func check_entry(entry: Dictionary) -> void:
	var side: Dictionary = entry["sidecar"]
	var size: Array = side["frame_size"]
	var width: int = int(side["columns"]) * int(size[0])
	var height: int = (side["rows"] as Array).size() * int(size[1])
	expect(entry["images"].has("color"), "has color")
	expect(entry["images"].has("normal"), "has normal")
	expect(entry["images"].has("depth"), "has depth")
	expect(entry["images"].size() == 3, "exactly the requested passes")
	expect((side["rows"] as Array).size() == 2, "two view rows")
	for pass_name in entry["images"]:
		var image: Image = entry["images"][pass_name]
		expect(image.get_format() == Image.FORMAT_RGBA8, pass_name + " is RGBA8")
		expect(not image.has_mipmaps(), pass_name + " has no mipmaps")
		expect(image.get_width() == width and image.get_height() == height,
			"%s is %dx%d, sidecar says %dx%d" % [pass_name, image.get_width(), image.get_height(), width, height])


func finish(message: String) -> void:
	if message != "":
		failures.append(message)
	if failures.is_empty():
		print("PASS voxelsplat-godot")
		quit(0)
	else:
		for f in failures:
			printerr("FAIL: ", f)
		quit(1)
