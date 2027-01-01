# Where wallpapers come from

None are in our repository as pictures. There are three kinds:

- **Drawn by code**, in Settings at once, for any size: [`libs/scenes`](../../libs/scenes/SCENES.md)
- **Photos and paintings** from others, which [`byo-wallpapers`](../../services/wallpapers/WALLPAPERS.md) gets once someone wants them. What is in our own
  selection is in `services/wallpapers/src/collection.txt`
- **Scenes in Blender**, in `blender/scenes`. `blender/make.sh` renders them, which takes a few minutes for each. They are in
  `~/.local/share/byo-os/wallpapers` then, and Settings shows all pictures in that folder at “On This Computer”. Those who make packages can put them into
  `share/byo-os/wallpapers`

A new scene is a file with a function `make(scene)`, and a name in `make.sh`. `common.py` has materials, lamps, a camera and the letters of our logo. To try one quickly:

```sh
OUT=/tmp/out SIZE=640x360 SAMPLES=32 assets/wallpapers/blender/make.sh ducks
```
