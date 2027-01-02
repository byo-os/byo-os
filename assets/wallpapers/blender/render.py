"""Render scenes: blender -b --python-exit-code 1 -P render.py -- <folder> <width> <height> <samples> <scene>…"""

import importlib
import pathlib
import sys

sys.path.insert(0, str(pathlib.Path(__file__).parent))

import _cycles  # noqa: E402
import bpy  # noqa: E402

import common  # noqa: E402

folder, width, height, samples, *names = sys.argv[sys.argv.index("--") + 1 :]
for name in names:
    scene = common.empty()
    scene.render.engine = "CYCLES"
    scene.view_settings.view_transform = "Filmic"
    scene.view_settings.look = "High Contrast"
    scene.cycles.max_bounces = 10
    scene.cycles.caustics_reflective = scene.cycles.caustics_refractive = False
    # A scene can change what is above, but not what is below.
    importlib.import_module(f"scenes.{name}").make(scene)
    scene.cycles.samples = int(samples)
    scene.cycles.use_adaptive_sampling = True
    # Some very bright points would otherwise be left as dots.
    scene.cycles.sample_clamp_indirect = 8
    # Blender of some distributions has no denoiser. More samples help there.
    scene.cycles.use_denoising = _cycles.with_openimagedenoise
    scene.render.resolution_x, scene.render.resolution_y = int(width), int(height)
    scene.render.resolution_percentage = 100
    scene.render.image_settings.file_format = "JPEG"
    scene.render.image_settings.quality = 93
    # Nothing about whoever makes it
    for field in dir(scene.render):
        if field.startswith("use_stamp"):
            setattr(scene.render, field, False)
    scene.render.filepath = str(pathlib.Path(folder) / f"{name}.jpg")
    bpy.ops.render.render(write_still=True)
