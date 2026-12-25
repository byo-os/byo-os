#!/usr/bin/env bash
# Nested layers: layout goes through, drawing doesn't.
#
# A layer inside a view is laid out and clicked like a view, but drawn on its own
# and put into the page as a whole. That is what opacity and glass need:
#   1. Opacity of a group, compared to opacity of each part
#   2. Glass that blurs, and glass that also bends what is behind its edge
#   3. Glass on glass
#   4. A layer at the top level, which is still a plane in 3D space

rows=""
for i in $(seq 1 9); do
  color=$(echo rose amber emerald sky violet rose amber emerald sky | cut -d' ' -f"$i")
  rows="$rows
    +view row$i class=\"flex gap-3 items-center\" {
      +view dot$i class=\"w-10 h-10 rounded-full bg-$color-500 shrink-0\"
      +text line$i content=\"Row $i  The quick brown fox jumps over the lazy dog, again and again\" class=\"text-white text-xl\"
    }"
done

printf '\e_B
  +view root class="flex w-full h-full bg-zinc-900 p-8 gap-8" {
    +view left class="flex flex-col gap-4 w-64 shrink-0" {
      +text t1 content="Opacity" class="text-xl text-white"
      +layer group class="opacity-50 h-24" {
        +view g1 class="absolute left-0 top-0 w-32 h-16 bg-red-500 rounded-lg"
        +view g2 class="absolute left-16 top-8 w-32 h-16 bg-blue-500 rounded-lg shadow-lg"
      }
      +text t2 content="as one, and each part" class="text-sm text-zinc-400"
      +view parts class="h-24" {
        +view p1 class="absolute left-0 top-0 w-32 h-16 bg-red-500/50 rounded-lg"
        +view p2 class="absolute left-16 top-8 w-32 h-16 bg-blue-500/50 rounded-lg"
      }
      +layer fit class="p-4 bg-zinc-800 rounded-lg self-start" {
        +text t3 content="As large as this" class="text-white"
      }
      +text t4 content="so this comes below" class="text-sm text-zinc-400"
    }
    +view page class="flex flex-col gap-4 grow p-4 bg-zinc-800 rounded-xl overflow-clip" {
      %s
      +layer blur class="absolute left-12 top-6 w-64 h-40 p-4 rounded-2xl backdrop-blur-md border border-white/30 bg-white/10" {
        +text b1 content="Blur" class="text-white text-2xl"
      }
      +layer lens class="absolute left-96 top-6 w-64 h-40 p-4 rounded-[40px] backdrop-blur-[1px] backdrop-saturate-150 refraction-[30] bevel-[24] border border-white/20 bg-white/5" {
        +text b2 content="Lens" class="text-white text-2xl"
      }
      +layer below class="absolute left-20 top-64 w-96 h-48 p-4 rounded-2xl backdrop-blur-lg bg-black/30" {
        +text b3 content="Glass" class="text-white text-2xl"
      }
      +layer above class="absolute left-64 top-80 w-64 h-40 p-4 rounded-2xl backdrop-blur-sm bg-sky-500/30 rotate-6" {
        +text b4 content="on glass" class="text-white text-2xl"
      }
    }
  }
\e\\' "$rows"

while true; do sleep 60; done
