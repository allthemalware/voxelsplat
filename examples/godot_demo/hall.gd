extends "res://iso_scene.gd"
## The Fox walks east and back under one lamp hanging over the middle of the hall. Each
## sprite is drawn in flat colour with a screen-space normal map, so Godot's 2D lights
## shade it as if it were solid: faces turned to the light brighten and faces turned
## away stay dark.

const PATH_Y := 2.5                     # the Fox walks east and back along this line
const PATH_X := Vector2(4.0, 11.0)
# Loops of the walk in one crossing: 7 tiles in 7 loops of 17 frames is 1.41 tiles a
# second, about the speed the paws on the floor slide back at in the walk, so they stay
# planted. A whole number keeps a round trip seamless when it repeats.
const LOOPS_PER_CROSSING := 7
const LAMP := Vector3(7.5, 2.5, 2.5)    # the lamp, z tiles above the floor
const LAMP_COLOR := Color(1.0, 0.8, 0.5)
const AMBIENT := Color(0.24, 0.25, 0.34)
# The Fox's body for its shadow, an ellipsoid: centre height and half sizes, in tiles.
const FOX_CENTRE_Z := 0.4
const FOX_HALF := Vector3(0.75, 0.2, 0.25)

var lamp: Lamp
var fox_east: Sprite2D
var fox_west: Sprite2D
var fox_shadow: Polygon2D
var fps := 24.0
var clock := 0.0


func _ready() -> void:
	build_hall(AMBIENT)
	lamp = add_lamp(LAMP, LAMP_COLOR, 4.5, 5.0, 1.4, 0.7)
	for points in pillar_boxes():
		cast(points, lamp_shadow(lamp), lamp)
	fox_shadow = lamp_shadow(lamp)
	fox_east = sprite("fox_walk_east")
	fox_west = sprite("fox_walk_west")
	fps = sidecar("fox_walk_east").fps
	_process(0.0)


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
	place(fox, Vector3(x, PATH_Y, 0.0))
	fox.z_index = depth(x, PATH_Y)
	cast(ellipsoid(Vector3(x, PATH_Y, FOX_CENTRE_Z), FOX_HALF), fox_shadow, lamp)
