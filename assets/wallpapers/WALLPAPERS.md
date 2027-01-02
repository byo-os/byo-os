# Where wallpapers come from

None are in our repository as pictures. There are three kinds:

- **Drawn by code**, in Settings at once, for any size: [`libs/scenes`](../../libs/scenes/SCENES.md)
- **Photos and paintings** from others, which [`byo-wallpapers`](../../services/wallpapers/WALLPAPERS.md) gets once someone wants them. What is in our own
  selection is in `services/wallpapers/src/collection.txt`
- **Scenes in Blender**, in `blender/scenes`. `blender/make.sh` renders them, which takes a few minutes for each. They are in
  `~/.local/share/byo-os/wallpapers` then, and Settings shows all pictures in that folder at “On This Computer”. Those who make packages can put them into
  `share/byo-os/wallpapers`

A new scene is a file with a function `make(scene)`, and a name in `make.sh`. `common.py` has materials, lamps, a camera and the letters of our logo.

Some are stylized on purpose (`clay`, `diorama`). The others should look like photos, which is mostly about three things:

- Light is from a photo of a real place (`around`), and surfaces are scanned (`surface`). These photos are from [Poly Haven](https://polyhaven.com), which
  gives them away under CC0. They are in `photos.txt`, and `make.sh` gets and checks them. Never add one to the repository.
- Nothing is perfectly even: `bumpy` has dents and fingerprints.
- `graded` has the colors at the end. It keeps the hue of bright things, so that yellow doesn't turn orange.

`filled.py` fills letters with air, with a simulation of cloth, which is where the creases in the foil of balloons are from. `floats.py` makes them as floats for a pool: round
tubes of vinyl, with creases only at the seam, and ropes to hold on to. `water.py` makes waves, and works out what light they gather on the
ground. `export.py` writes the balloons as a glTF file for the screen saver Foil Balloons, which draws them live. Run it again if they have changed:

```sh
BYO_PHOTOS=~/.cache/byo-os/blender blender -b --factory-startup --python-exit-code 1 -P assets/wallpapers/blender/export.py -- libs/scenes/src/savers/balloons.glb
```

On a computer without a screen, Blender needs `libegl1` for the last step. To try a scene quickly:

```sh
OUT=/tmp/out SIZE=640x360 SAMPLES=32 assets/wallpapers/blender/make.sh ducks
```
