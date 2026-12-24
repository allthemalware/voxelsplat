<!-- CONTRACT -->
# Shadows and team colours

Two extra sheets for the game to work with. Ask for them like the other `passes` in the [model settings](model.md):

```json
"passes": ["shadow", "roles"],
"shadow": {"to": [0.4, 0.2]}
```

They share the layout of the colour sheet, so frame `i` is at the same place in all of them. `voxelsplat-cli model` and `build` and the
Godot addon make them. The web page and the Blender extension don't yet.

## Shadow

`<sheet>_shadow.png` is the shadow the model throws on the ground, frame by frame: black where there is shadow, transparent
elsewhere. Draw it below the sprite, at the same position, as transparent as you like.

`shadow.to` says where the shadow of a point one tile above the ground falls: so many tiles to the right in the picture, and so many
towards the viewer, which is down the picture. Both can be negative and go up to 16. `[0, 0]`, the default, is a light straight above. A
character that turns around keeps its shadow on the same side.

The ground is the height of the model's origin; what is below it throws no shadow. To leave a part out, for example a flame:

```json
"parts": {"Flame": {"shadow": false}}
```

or in the model the custom property `{"voxelsplat": {"shadow": false}}`. The settings win over the model.

The cells of all the sheet's images grow until the shadow fits. The `front` and `side` cameras look along the ground, so they can't
show a shadow; asking for one is an error.

## Team colours

`<sheet>_roles.png` says which [role](model.md#settings) every pixel has, so that a shader can give one of them a new colour while the game
runs:

- red is the number of the role, from 1
- green is how bright the pixel is compared to the role's colour: 128 is the colour itself, 64 half of it, 255 almost twice
- blue is 0, and the pixel is transparent where the sprite has no colour of the model: outside, on outlines and on separation lines

The numbers and brightness are those from before the palette, if the settings have one. The sheet's JSON file lists the roles, with the
same numbers in every sheet of the model:

```json
"roles": [{"number": 1, "name": "cloth", "color": "#b13e53"}, {"number": 2, "name": "rust", "color": "#8a4b2d"}]
```

A new pixel is the new colour times `green / 128`. In a Godot shader on the sprite:

```glsl
shader_type canvas_item;
uniform sampler2D roles : filter_nearest;
uniform int team_role = 1;
uniform vec3 team_colour : source_color = vec3(0.2, 0.4, 0.9);

void fragment() {
    vec4 role = texture(roles, UV);
    if (role.a > 0.5 && int(role.r * 255.0 + 0.5) == team_role) {
        COLOR.rgb = team_colour * role.g * 255.0 / 128.0;
    }
}
```

Give the material that should change a role of its own, see `roles` in the [model settings](model.md#settings).
