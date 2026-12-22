extends "res://iso_scene.gd"
## The Mage casts a fireball down the dark hall at a training dummy. The fireball is a
## light that moves: it lights the floor, the pillars and the Mage through their normal
## maps as it flies, the shadows it casts swing round behind them, and it bursts on the
## dummy in a flash.
##
## It flies in front of the pillars, between them and the camera. A 2D light's height
## always points out of the screen, so Godot would light the faces we see of a pillar
## even with the fireball behind it.

const MAGE := Vector3(2.5, 2.5, 0.0)    # where the Mage stands, facing east, in tiles
const DUMMY := Vector3(12.5, 2.5, 0.0)  # as placed in make_assets.py
const SPEED := 6.0                      # the fireball's speed, in tiles a second
const IDLE_LOOPS := 2                   # loops of Idle after each cast, whole so the
                                        # scene repeats without a jump
const CHARGE_FRAMES := 6                # the wand glows this long before it lets go
const AMBIENT := Color(0.17, 0.17, 0.26)
const FIRE_COLOR := Color(1.0, 0.55, 0.2)
# Stand-ins for the shadows: the Mage as an ellipsoid, the dummy as a box, in tiles.
const MAGE_CENTRE_Z := 1.1
const MAGE_HALF := Vector3(0.45, 0.45, 1.1)
const DUMMY_BOX := [Vector3(-0.25, -0.5, 0.0), Vector3(0.5, 1.0, 1.7)]

var fire: Lamp
var mage_idle: Sprite2D
var mage_cast: Sprite2D
var fireball: Sprite2D
var explosion: Sprite2D
var casters: Array = []                 # [points, shadow polygon, centre on the floor]
var release := 0
var tip := Vector3.ZERO                 # where the spell leaves the wand
var impact := Vector3.ZERO
var flight := 0                         # frames from the wand to the dummy
var fps := 24.0
var clock := 0.0


func _ready() -> void:
	build_hall(AMBIENT)
	var spell: Dictionary = JSON.parse_string(FileAccess.get_file_as_string("res://assets/mage_release.json"))
	release = int(spell.release_frame)
	tip = MAGE + Vector3(spell.tip[0], spell.tip[1], spell.tip[2])
	impact = Vector3(DUMMY.x - 0.5, tip.y, tip.z)  # its front meets the straw
	flight = ceili((impact.x - tip.x) / SPEED * fps)

	fire = add_lamp(tip, FIRE_COLOR, 4.5, 5.5, 1.8, 1.0)
	for points in pillar_boxes():
		casters.append([points, lamp_shadow(fire, 0.15), Vector2(points[0].x + 0.5, points[0].y + 0.5)])
	casters.append([box(DUMMY + DUMMY_BOX[0], DUMMY_BOX[1]), lamp_shadow(fire, 0.15),
		Vector2(DUMMY.x, DUMMY.y)])
	casters.append([ellipsoid(MAGE + Vector3(0, 0, MAGE_CENTRE_Z), MAGE_HALF), lamp_shadow(fire, 0.15),
		Vector2(MAGE.x, MAGE.y)])

	sprite("dummy").z_index = depth(DUMMY.x, DUMMY.y)
	mage_idle = sprite("mage_idle")
	mage_cast = sprite("mage_cast")
	for mage in [mage_idle, mage_cast]:
		place(mage, MAGE)
		mage.z_index = depth(MAGE.x, MAGE.y)
	fps = sidecar("mage_idle").fps
	fireball = glowing(sprite("fireball"))
	explosion = glowing(sprite("explosion"))
	explosion.z_index = depth(DUMMY.x, DUMMY.y) + 1  # the burst wraps round the dummy
	_process(0.0)


func glowing(node: Sprite2D) -> Sprite2D:
	var material := ShaderMaterial.new()
	material.shader = preload("res://glow.gdshader")
	node.material = material
	return node


## Frames in one cast and the idling after it.
func cycle() -> int:
	return mage_cast.hframes + IDLE_LOOPS * mage_idle.hframes


func _process(delta: float) -> void:
	clock += delta
	var frame := int(round(clock * fps)) % cycle()
	var casting := frame < mage_cast.hframes
	mage_cast.visible = casting
	mage_idle.visible = not casting
	if casting:
		mage_cast.frame = frame
	else:
		mage_idle.frame = (frame - mage_cast.hframes) % mage_idle.hframes

	var flying := frame - release
	var bursting := flying - flight
	fireball.visible = flying >= 0 and flying < flight
	explosion.visible = bursting >= 0 and bursting < explosion.hframes
	if frame >= release - CHARGE_FRAMES and flying < 0:
		# The wand gathers light before it lets go.
		move_lamp(fire, tip, 0.6 * (frame - release + CHARGE_FRAMES + 1) / (CHARGE_FRAMES + 1))
	elif fireball.visible:
		var at := tip + Vector3(SPEED * flying / fps, 0.0, 0.0)
		fireball.frame = frame % fireball.hframes
		place(fireball, at)
		fireball.z_index = depth(at.x, at.y)
		move_lamp(fire, at, 1.0 + 0.12 * sin(frame * 1.9) + 0.08 * sin(frame * 0.7))
	elif explosion.visible:
		explosion.frame = bursting
		place(explosion, impact)
		var fade := 1.0 - float(bursting) / explosion.hframes
		move_lamp(fire, impact, 2.2 * fade * fade)
	else:
		move_lamp(fire, tip, 0.0)
	for caster in casters:
		var polygon: Polygon2D = caster[1]
		# Nothing casts a shadow from a light inside it or touching it, as the burst
		# wrapping round the dummy is.
		if Vector2(fire.position.x, fire.position.y).distance_to(caster[2]) < 0.8:
			polygon.polygon = PackedVector2Array()
		else:
			cast(caster[0], polygon, fire)
