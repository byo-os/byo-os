// What runs in the browser. Each is built with `byo-native build web <id>`, and scripts/live.mjs puts them into public/live, see README.md.
import { existsSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";

const folder = join(process.cwd(), "public/live");

export const live = [
  { id: "playground", name: "Playground", about: "Write a few lines, and see what they become." },
  { id: "calculator", name: "Calculator", about: "0.1 + 0.2 is 0.3 here." },
  { id: "notes", name: "Notes", about: "Markdown files in folders. What you write here is gone when you close the page." },
  { id: "solitaire", name: "Solitaire", about: "You know this one." },
  { id: "minefield", name: "Minefield", about: "And this one." },
  { id: "gallery", name: "Control Gallery", about: "All our controls on a few pages." },
].filter(({ id }) => existsSync(join(folder, `${id}.html`)))
  .map((app) => {
    // The program, and what runs it
    const files = [JSON.parse(readFileSync(join(folder, `${app.id}.json`), "utf8")).program, "sdk/pkg/wasmer_sdk_js_bg.wasm"];
    return { ...app, megabytes: Math.round(files.reduce((all, file) => all + statSync(join(folder, file)).size, 0) / 1e6) };
  });

export const samples = [
  { name: "Counter", code: `+app-window main title="Counter" width=280 height=170 {
  +view page class="w-full h-full flex-col gap-4
      items-center justify-center bg-surface" {
    +text count content="3" class="text-4xl font-bold text-fg"
    +button add label="Add One" variant=primary
  }
}` },
  { name: "Controls", code: `+app-window main title="Controls" width=360 height=330 {
  +view page class="w-full h-full flex-col gap-4 p-6 bg-surface" {
    +text-field name placeholder="Your name"
    +switch wifi label="Wi-Fi" checked
    +checkbox news label="Tell me about new versions"
    +slider size label="Size" default-value=40
    +segmented view options="list=List\\ngrid=Grid" value=grid
  }
}` },
  { name: "Layout", code: `+app-window main title="Layout" width=380 height=260 {
  +view page class="w-full h-full flex-row gap-3 p-4 bg-surface" {
    +view side class="w-24 flex-col gap-3" {
      +view a class="h-12 rounded-lg bg-[#00ff00]"
      +view b class="flex-1 rounded-lg bg-[#ff3366]"
    }
    +view rest class="flex-1 rounded-lg bg-[#ffcc00]
        items-center justify-center" {
      +text t content="flex-1" class="text-xl text-black"
    }
  }
}` },
  { name: "Motion", code: `/* Change -100px, and watch it move. */
+app-window main title="Motion" width=360 height=220 {
  +view page class="w-full h-full items-center
      justify-center bg-surface" {
    +view ball class="w-20 h-20 rounded-full bg-accent
        transition-all duration-500 translate-x-[-100px]"
  }
}` },
];
