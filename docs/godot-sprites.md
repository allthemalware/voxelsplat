<!-- CONTRACT -->
# Models as sprites in the Godot editor

With the addon a `.glb` or `.gltf` in your project imports as a `SpriteFrames` resource, ready for an
`AnimatedSprite2D`. The editor does the rendering. The game itself holds only the finished images, so it needs neither the model
nor the addon.

## Setting it up

1. Install the addon as described in [godot.md](godot.md#installing-the-addon).
2. Turn on **voxelsplat** under Project > Project Settings > Plugins.
3. Select a model in the FileSystem dock, open the **Import** dock, choose **voxelsplat sprites** under **Import As** and
   press **Reimport**. Godot may ask to restart the editor.
4. Set the model file as `Sprite Frames` of an `AnimatedSprite2D`, or load it in a script:

```gdscript
$Fox.sprite_frames = load("res://models/fox.glb")
$Fox.play("Walk_down")
```

Other models stay normal 3D scenes. The importer is only used where you choose it. Leave the plugin on: without it
Godot can turn the sprites back into scenes.

## Import options

| Option | Meaning | At first |
|---|---|---|
| `profile` | A [game profile](profile.md), so that all models share one look. If the profile lists this model, the model's own settings count too. | none |
| `variant` | One of the profile's variants. | none |
| `settings` | [Model settings](model.md) as JSON. They win over the profile. | `{}` |
| `lighting` | Adds normal and specular maps, so that `PointLight2D` and `DirectionalLight2D` light the sprites. | on |
| `centered` | Puts the point the model stands on in the middle of every frame. The sprite then stands on its node's position without an offset. | on |

The presets of the Import dock fill in `settings` for common games: one isometric view, isometric with 4 directions, top-down
with 4 or 8 directions, and side view.

The result is the same as that of `voxelsplat-cli build` with the same profile, with one difference: without a `sheet.max_size`
the importer keeps the sheets within 4096 pixels, which every graphics card can show.

Paths in a profile are relative to the profile. A change to the model imports it again, as usual in Godot. So does a change to the
profile, to a palette file it uses or to a file the `.gltf` names, when the editor next looks for changed files.

If something is wrong, the import fails and the Output panel says why.

## What you get

- One animation per clip and view, named as in [export.md](export.md#animation-names): `Walk`, or `Walk_down` and so on with several views.
  Speed and looping come from the clip's settings.
- Every frame is an `AtlasTexture` of the clip's sheet, or of one sheet for all clips with `sheet.together`. With `lighting` the sheet is a
  `CanvasTexture`.
- `get_meta("origin")` is the point in a frame, in pixels, that the model stands on. With `centered` that is the middle. Without
  it, set the node up yourself:

```gdscript
$Fox.centered = false
$Fox.offset = -$Fox.sprite_frames.get_meta("origin")
```

- [Points, events and hit boxes](game-data.md), if the settings or the model name any, as `get_meta("points")`, `get_meta("events")` and
  `get_meta("boxes")`. They work as [described for the exported files](export.md#godot), and their positions count from the same corner as `origin`.

- [Layers](layers.md), if the settings or the model name any, as `get_meta("layers")`: a `SpriteFrames` for each, with the same animations and
  frames. Show a layer with an `AnimatedSprite2D` below the character's, and connect the character's signals `frame_changed` and
  `animation_changed`:

```gdscript
func _ready() -> void:
    $Mage/Weapon.sprite_frames = $Mage.sprite_frames.get_meta("layers")["weapon"]

func _on_mage_changed() -> void:
    $Mage/Weapon.animation = $Mage.animation
    $Mage/Weapon.frame = $Mage.frame
```

- The [shadow](shadow-roles.md#shadow), if the settings have it in `passes`, as `get_meta("shadow")`: a `SpriteFrames` to show the same way, in a node
  with `show_behind_parent` and a `modulate` like `Color(1, 1, 1, 0.4)`.
- The images for [team colours](shadow-roles.md#team-colours), if the settings have `roles` in `passes`, as `get_meta("roles")`: a texture by
  animation, for the shader's `roles`. `get_meta("role_numbers")` has the number of each role by name.

The sprites of a layer have an `origin` and, if asked for, a `shadow`, `roles` and `role_numbers` of their own.

For pixel art, set Project Settings > Rendering > Textures > Default Texture Filter to **Nearest**.

## Leaving the addon out of your game

In Project > Export > Resources, add `addons/voxelsplat/*` to the filters that exclude files. The sprites are already in the game's
own files. Godot 4.2 and 4.3 then print an error about a missing extension when the game starts; it is harmless.

This matters for games that are not open source: the addon is licensed under the GPL, and the images it makes are yours. A game that renders models
while it runs, as [godot.md](godot.md) describes, needs the addon and has to follow the GPL.

## Without the editor window

`godot --headless --import` bakes the sprites too, for build servers. Run it twice on a fresh checkout, see
[First import](godot.md#first-import).
