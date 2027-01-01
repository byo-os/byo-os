# Memory

What the compositor needs memory for, and how to keep that small. For computers that have little of it, it can also be built
without what draws with a GPU.

## Without support for GPUs

```
./build.sh --without-gpu     everything, with a compositor like that
cargo build -p byo-compositor --bin byo-compositor --profile small --no-default-features --features windows,kms     only that, in target/small
```

It has all that [`--software`](SOFTWARE.md) has, looks the same bit by bit, and takes the same flags except for `--gpu`. Without any, it
is as with `--software`. `--software=direct` needs the least memory.

- The feature `gpu` of `byo-compositor`, which is on by default, has wgpu, naga, and the parts of Bevy that draw: `bevy_render`, `bevy_core_pipeline`,
  `bevy_pbr`, `bevy_post_process`, `bevy_ui_render` and what they need. What others use of these is in [`gpu.rs`](src/gpu.rs), and
  [`no_gpu.rs`](src/no_gpu.rs) has stand-ins with the same names, which only say what there is to draw. So please get such types from `crate::gpu`, and what
  is about pixels, such as `TextureFormat`, from `wgpu_types`. What only the renderer does is in modules of its own, or has `#[cfg(feature = "gpu")]`.
- The profile `small` is for size instead of speed, except for `byo-raster`, which goes through all pixels. It takes about ten minutes to build, as everything is
  optimized as a whole.

Some of it can't be left out:

| What                        | Why it is still there                                                                        |
|-----------------------------|----------------------------------------------------------------------------------------------|
| `bevy_ecs`, `bevy_ui`, taffy | All objects are in the ECS, and the layout is that of Bevy                                  |
| `bevy_text`, parley, swash  | Text is laid out and drawn into pictures of characters by them. That never needed a GPU       |
| `bevy_camera`, `bevy_mesh`, `bevy_sprite` | `bevy_ui` can't be built without them. They hardly have any code that is used    |
| `wgpu-types`                | Names of formats, which the pictures of Bevy have. That isn't wgpu itself                     |
| winit                       | The window. `./build.sh --only-kms` leaves it out, too, but there is only [`--kms`](KMS.md) and `--headless` then |

`panic = "abort"` would save 1.5 MB more. But without any fonts on the system, `fontique` panics, and [`font.rs`](src/font.rs) goes on with
ours after that. And if something goes wrong with a picture that someone has sent, only that is missing.

## Objects

Bevy keeps entities with the same set of components in a table of their own, and has lists about each such set (an *archetype*). None of these goes
away again or gets smaller, and when a desktop starts, hundreds of objects go through them. So it matters how many sets there are on the way, and how
large the components are. [`parts.rs`](src/parts.rs) has the rules:

- Give a new object everything at once, in one bundle.
- What is often added and removed is always there instead, with an empty value, such as `EventSubscriptions`.
- Rare components are `#[component(storage = "SparseSet")]`. They aren't in tables, but it takes longer to go through them, so this isn't for what each
  view has.
- Large ones are in a `Box`, such as `ViewProps`. All of its props are 1656 bytes.
- What most objects have is registered before the plugins of Bevy. Its lists go up to the highest number of a component or bundle in them, and they are
  counted in the order in which they come up. If you add a component that many objects have, add it there.

## The allocator

Without a GPU, glibc is told to have only one heap, and to give back what is free, see `keep_little_memory`. Otherwise, all that was needed at some
time stays, in a heap for each of several threads.

## Numbers

Of a desktop with 12 services, Notes and Calculator at 1280×720, with `--software=direct`. These are MB of PSS, and “after use” is after a window was
dragged around for a few seconds, which varies by some MB.

| Build                                               | Program | Compositor | After use | Whole desktop |
|-----------------------------------------------------|---------|------------|-----------|---------------|
| `--release`, before all of this                     | 202     | 167        | 197–216   | 220           |
| … only the parts of Bevy that are used              | 167     | 138        | 184       | 187           |
| … and objects as below, and the allocator           | 167     | 128        | 133       | 178           |
| `small` without `gpu`                               | 28      | 83         | 128       | 132           |
| … and objects as below                              | 27      | 78         | 104       | 130           |
| … and the allocator, which is `--without-gpu`       | 27      | 75         | 79        | 126           |

With a GPU that is only software (llvmpipe), the compositor went from 468 to 418. Each frame takes as long as before.

In the ECS, before and after:

|                                          | Before  | After  |
|------------------------------------------|---------|--------|
| Sets of components (archetypes)          | 589     | 339    |
| Tables                                   | 220     | 79     |
| Reserved in tables                       | 12.6 MB | 3.2 MB |
| Lists of what comes after a bundle       | 7 MB    | 0.4 MB |

The numbers after are without `gpu`: about 120 of the sets that are gone were resources of parts of Bevy that aren't there. Much of what tables reserve is never written to, and so doesn't count as used: having
`ViewProps` in a `Box` makes hardly any difference by itself above.

What is left of that is mostly pictures: those of characters, the screen and its copy, the wallpaper, and icons, see [`SOFTWARE.md`](SOFTWARE.md).
