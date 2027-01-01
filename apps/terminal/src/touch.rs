//! On a phone: a toolbar instead of a title, and the keys that its keyboard doesn't have.

use byo::Prop;
use byo_kit::device;
use byo_kit::out::{flag, val};
use byo_kit::page::Page;
use byo_kit::tr;

use super::Terminal;

/// The name of each, what is on it, or an icon, and the key or the text that it stands for
pub const KEYS: [(&str, &str, &str); 11] = [
    ("esc", "esc", "Escape"),
    ("tab", "tab", "Tab"),
    ("ctrl", "ctrl", ""),
    ("left", "sf:arrow.left fd:go-previous", "ArrowLeft"),
    ("down", "sf:arrow.down fd:go-down", "ArrowDown"),
    ("up", "sf:arrow.up fd:go-up", "ArrowUp"),
    ("right", "sf:arrow.right fd:go-next", "ArrowRight"),
    ("pipe", "|", "|"),
    ("slash", "/", "/"),
    ("tilde", "~", "~"),
    ("dash", "-", "-"),
];

/// What is in the window around the tabs
pub fn draw(n: u64, is_phone: bool, page: &mut Page) {
    let window = format!("w{n}");
    let rest = format!("rest{n}");
    if !is_phone {
        page.remove("toolbar", &format!("top{n}"));
        page.remove("view", &format!("keys{n}"));
        let safe = [Prop::remove("safe-area"), Prop::remove("safe-corners")];
        page.patch("view", &rest, &safe);
        page.patch("app-window", &window, &[Prop::remove("decorations")]);
        return;
    }
    page.patch("app-window", &window, &[val("decorations", "overlay")]);
    page.patch_with("view", &format!("body{n}"), |page| {
        let class = "w-full h-safe-top-or-toolbar-sm px-safe-top-or-3 shrink-0";
        let bar = [val("window", &*window), val("class", class)];
        page.put_with("toolbar", &format!("top{n}"), &bar, |page| {
            let title = [
                val("name", "title"),
                val("label", tr!("Title")),
                flag("flexible"),
                flag("always"),
            ];
            page.put_with("toolbar-item", &format!("name{n}"), &title, |page| {
                let class = "text-base font-semibold text-fg truncate";
                page.text(&format!("title{n}"), tr!("Terminal"), class);
            });
            for (name, icon, label) in [
                ("tab", "sf:plus fd:tab-new", tr!("New Tab")),
                (
                    "tabs",
                    "sf:square.on.square fd:view-grid",
                    tr!("Show All Tabs"),
                ),
            ] {
                let props = [val("name", name), val("icon", icon), val("label", label)];
                page.put("button", &format!("top{n}-{name}"), &props);
            }
        });
        // The bars around it are at the edges.
        let safe = [val("safe-area", "0"), val("safe-corners", "0")];
        page.patch("view", &rest, &safe);
        // The keyboard is below it, or the edge of the screen.
        let class = "w-full shrink-0 flex-col bg-zinc-900 pb-safe";
        page.view(&format!("keys{n}"), class, |page| {
            let class = "w-full flex-row items-center gap-1 px-1.5 py-1.5";
            page.view(&format!("keyrow{n}"), class, |page| {
                KEYS.iter().for_each(|key| draw_key(n, key, page));
            });
        });
    });
    draw_control(n, false, page);
}

const KEY: &str = "flex-1 min-w-0 h-10 flex-row items-center justify-center rounded-md";

fn draw_key(n: u64, (name, label, _): &(&str, &str, &str), page: &mut Page) {
    let id = format!("key{n}-{name}");
    let props = [
        val("class", format!("{KEY} bg-zinc-700 active:bg-zinc-500")),
        // As on a keyboard, it counts once it is pressed.
        val("events", "pointerdown"),
        val("touch-action", "none"),
        val("role", "button"),
        val("aria-label", *name),
    ];
    page.put_with("view", &id, &props, |page| match label.starts_with("sf:") {
        true => {
            let icon = [
                val("name", *label),
                val("size", "16"),
                val("class", "text-white"),
            ];
            page.put("icon", &format!("{id}-sign"), &icon);
        }
        false => page.text(&format!("{id}-sign"), label, "text-sm text-white"),
    });
}

/// Whether ctrl is for the next key
pub fn draw_control(n: u64, is_on: bool, page: &mut Page) {
    let (key, text) = match is_on {
        true => ("bg-white", "text-sm text-black"),
        false => ("bg-zinc-700 active:bg-zinc-500", "text-sm text-white"),
    };
    let class = [val("class", format!("{KEY} {key}"))];
    page.patch("view", &format!("key{n}-ctrl"), &class);
    page.patch("text", &format!("key{n}-ctrl-sign"), &[val("class", text)]);
}

impl Terminal {
    /// Give all windows what they have where they are now.
    pub fn set_phones(&mut self) {
        let mut changed = Vec::new();
        for (n, window) in &mut self.windows {
            let is_phone = device::is_phone(&format!("w{n}"));
            if std::mem::replace(&mut window.is_phone, is_phone) != is_phone {
                changed.push((*n, is_phone));
            }
        }
        if changed.is_empty() {
            return;
        }
        self.page(|page| {
            for (n, is_phone) in changed {
                draw(n, is_phone, page);
                self.renew(n, page);
            }
        });
    }

    /// Whether the next key is held together with ctrl
    pub fn set_control(&mut self, n: u64, is_on: bool) {
        let Some(window) = self.window(n) else {
            return;
        };
        if std::mem::replace(&mut window.has_control, is_on) != is_on {
            self.page(|page| draw_control(n, is_on, page));
        }
    }
}
