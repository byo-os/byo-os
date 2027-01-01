---
title: Displays
description: Scaling, several screens, old screens and e-ink.
---
## Make everything larger or smaller

Open Settings > Display, and choose a scale. Steps in between, such as 125% or 175%, are drawn at exactly that size, so text stays sharp.

To enlarge only text, change its size in Settings > Appearance.

## Several screens

Each screen can have its own scale and place. A phone can have a monitor, whose windows then work as on any desktop.

## Without a graphics card

If there is no GPU, BYO/OS draws with the processor. This also works in virtual machines. To choose yourself:

| Renderer | For |
|---|---|
| `gpu` | everything, including 3D, bloom and HDR |
| `software` | the same look, with glass and blur |
| `plain` | no blur or reflections |
| `direct` | slow computers: no compositing |
| `simple` | very slow computers: also no soft shadows or motion |

```sh
byo-settings write display renderer plain
```

## Few colors

BYO/OS can draw for screens with a palette, with 16 colors or with two. On a screen that has only so many, that happens by itself. On any other, you can try it:

```sh
byo-settings write display colors -string 256
byo-settings write display colors vga
byo-settings write display colors mono
byo-settings write display colors all        # as before
```

In these modes, small text is made of whole pixels, and photos, videos and plain areas each get another kind of dots.

## E-ink

`./run.sh --eink` is for paper: nothing moves or fades, contrast is high, and the picture changes only when something has. It takes the inks that a panel has, such as `--eink=inks:black,white,orange`. A driver for your panel is a separate program, see [the reference](/developers/reference/software/#e-ink).
