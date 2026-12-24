# Matching a game's look

`voxelsplat-cli match` reads screenshots or sprite sheets of a game and writes a
[profile](profile.md) that starts from its look:

```sh
voxelsplat-cli match screenshot.png -o game.json
```

It works out three things:

- **Pixel size.** Pixel art is usually shown enlarged. If the colour changes in the image fall on a regular
  grid, the image is read at the size it was drawn. Smooth scaling, JPEG artefacts and uneven zoom hide
  that grid, so use a PNG at a whole-number zoom.
- **Palette.** If the art has at most 32 colours (`--colours N` changes that, up to 256) they are used as they are. Otherwise
  similar colours are merged until that many are left.
- **Outline.** The darkest colour that is drawn as lines, if there is one: mostly thin, or partly thin and
  most of the edge around the background.

The profile sets `render.tile_px` and `voxels_per_tile` to 16; `--tile N` sets the size of one of your
game's tiles in art pixels. One splat becomes one art pixel. The camera is not guessed: set
`render.camera` yourself, see [format.md](format.md).

Give several images to read them together. Crop out menus and text first, since their colours count too.
Without `-o` the profile is printed. An existing file is never replaced.

The [web page](../web/README.md) reads a screenshot too and shows the sprite in front of it.
