import { shots } from "../lib/shots";
// The same desktop with the same windows, for the edge that wipes between them. What there is no picture of is left out.
const write = (key: string, value: string) => `byo-settings write ${key} ${value}`;
const make = (folder: string, all: [string, string, string, string?][], alt: (name: string) => string) =>
  all.filter(([id]) => shots[`${folder}/${id}`]).map(([id, name, about, command]) => ({ image: shots[`${folder}/${id}`], name, about, command, alt: alt(name) }));

export const themes = make("themes", [
  ["default", "BYO/OS", "Ours: flat, light, and a bit of glass.", "byo-settings delete appearance theme"],
  ["redmond-vintage", "Redmond Vintage", "The early nineties: thick frames, and icons of minimized windows on the desktop."],
  ["redmond-classic", "Redmond Classic", "Gray, beveled, and with a button at the bottom left that says where to begin."],
  ["redmond-blue", "Redmond Blue", "Blue title bars, a green button, and a hill if you want one."],
  ["redmond-glass", "Redmond Glass", "Frames that one sees through, and live previews above the taskbar."],
  ["cupertino-vintage", "Cupertino Vintage", "One bit, one menu bar, and stripes in the title."],
  ["cupertino-classic", "Cupertino Classic", "Platinum gray, with boxes that fold windows up."],
  ["cupertino-pinstripe", "Cupertino Pinstripe", "Gel buttons on fine stripes."],
  ["mountain-view-classic", "Mountain View Classic", "A workstation with menus that can be pinned."],
  ["mountain-view-studio", "Mountain View Studio", "Motif-like edges for serious work."],
  ["workstation-classic", "Workstation Classic", "The common desktop of the big Unix makers."],
  ["redwood-classic", "Redwood Classic", "Black and gray, menus at the left, and tiles at the edge."],
  ["menlo-classic", "Menlo Classic", "Yellow tabs instead of title bars."],
  ["ceramic", "Ceramic", "Glossy, colorful Linux desktops of the early 2000s."],
  ["paper", "Paper", "Large corners and flat colors, as on phones of today."],
].map(([id, name, about, command]) => [id, name, about, command ?? write("appearance theme", id)]) as any, (name) => `The same desktop in the theme ${name}`);

export const modes = make("modes", [
  ["modern", "Today", "Millions of colors, and twice as many pixels in each direction."],
  ["565", "65,536 colors", "Five bits for red, six for green, five for blue. Photos still look fine.", write("display colors", "-string 565")],
  ["256", "256 colors", "A palette, part of which follows what is on the screen.", write("display colors", "-string 256")],
  ["16", "16 colors", "The ones that every PC had. Photos get other dots than plain areas.", write("display colors", "vga")],
  ["gray", "Four grays", "As on the first laptops.", write("display colors", "gray4")],
  ["mono", "Black and white", "One bit for each pixel, with letters made of whole ones.", write("display colors", "mono")],
  ["eink", "E-ink with orange", "Paper with black, white and one more ink. Nothing moves, and nothing glows.", "./run.sh --eink=inks:black,white,orange"],
], (name) => `The same desktop with ${name.toLowerCase()}`);
