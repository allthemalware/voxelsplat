<!-- CONTRACT -->
# Layers for weapons and armour

A part of the model can get images of its own, so that a game can show, hide or swap it while it runs: a weapon, a helmet, a lantern.
Name its layer in the [model settings](model.md):

```json
"parts": {"Staff": {"layer": "weapon"}, "StaffCrystal": {"layer": "weapon"}}
```

or in the model, as the custom property `{"voxelsplat": {"layer": "weapon"}}` of the object. The settings win; an empty name takes a part out
of the layer the model gives it.

The sheet then shows the model without these parts, and every layer is an image with the same layout: `mage_Walk.png` and
`mage_Walk_weapon.png`, and `mage_Walk_weapon_normal.png` and so on for the other `passes`. Draw the layer over the sheet, with the same frame at
the same position. What the body hides, say a staff behind its back, is already left out, so the two together look exactly like the whole
model, outlines included. An object in a layer is always a part of its own, with an outline against the body, also where the model would otherwise
count the two as one part.

For several weapons put all of them in the model, each in a layer of its own, and draw the one the character holds. A layer only knows the
body and not the other layers: of two layers that cover each other, the one drawn last is in front.

The sheet's JSON file lists the images of every layer by kind, like `files`:

```json
"layers": {"weapon": {"color": "mage_Walk_weapon.png", "normal": "mage_Walk_weapon_normal.png"}}
```

- [Points, events and hit boxes](game-data.md) are those of the whole model. Give a weapon a `box` of its own if it should not count as body.
- The [shadow](shadow-roles.md) of a layer is what it adds to the shadow of the body. Draw both below the sprites.
- The numbers of the [roles](shadow-roles.md#team-colours) are the same in all images.
- The other images of a layer hold the pixels that its colour image holds.

A layer's name consists of letters, digits and `-`, and is not the name or file ending of a pass, such as `normal` or `id`. Layers don't work together with
`ascii`. The web page and the Blender extension don't make layers yet.
