@tool
extends EditorPlugin
# Adds the sprite importer, and imports sprites again when a file they were baked from changes.

const Importer := preload("importer.gd")

var importer: EditorImportPlugin
var files: EditorFileSystem
var busy := false


func _enter_tree() -> void:
	importer = Importer.new()
	add_import_plugin(importer)
	files = get_editor_interface().get_resource_filesystem()
	files.filesystem_changed.connect(refresh)
	files.sources_changed.connect(refresh_after_sources)


func _exit_tree() -> void:
	if files != null:
		if files.filesystem_changed.is_connected(refresh):
			files.filesystem_changed.disconnect(refresh)
		if files.sources_changed.is_connected(refresh_after_sources):
			files.sources_changed.disconnect(refresh_after_sources)
		files = null
	if importer != null:
		remove_import_plugin(importer)
		importer = null


func refresh_after_sources(_exist: bool) -> void:
	refresh()


# Imports every source with a changed file in one go. Importing changes the files of the editor
# in turn, so a run that is under way ignores the signals.
func refresh() -> void:
	if busy or files == null or not ClassDB.class_exists(&"VoxelSplatBaker"):
		return
	busy = true
	var baker: RefCounted = ClassDB.instantiate(&"VoxelSplatBaker")
	var stale: PackedStringArray = Importer.stale_sources(str(baker.call("version")))
	if not stale.is_empty():
		files.reimport_files(stale)
	busy = false
