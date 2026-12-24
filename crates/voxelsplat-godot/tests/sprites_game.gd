extends Node2D
# CONTRACT
# The main scene of the game that tests/sprites.sh exports without the addon.


func _ready() -> void:
	var problems := []
	var frames: SpriteFrames = $Trap.sprite_frames
	if ClassDB.class_exists(&"VoxelSplatModel"):
		problems.append("the extension is in the game")
	if FileAccess.file_exists("res://addons/voxelsplat/plugin.gd"):
		problems.append("the addon is in the game")
	if frames == null or not frames.has_animation(&"swing_front_right"):
		problems.append("no sprites")
	else:
		var sheet := (frames.get_frame_texture(&"swing_front_right", 0) as AtlasTexture).atlas as CanvasTexture
		var image := sheet.diffuse_texture.get_image()
		if image == null or image.is_invisible():
			problems.append("the sheet is empty")
		if sheet.normal_texture == null:
			problems.append("no normal map")
	print("GAME ok" if problems.is_empty() else "GAME " + ", ".join(problems))
	get_tree().quit()
