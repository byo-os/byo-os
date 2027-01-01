//! On a phone: a toolbar instead of a title. Keys such as Escape are in the keyboard, as terminals have `input-purpose`.

use byo::Prop;
use byo_kit::device;
use byo_kit::out::{flag, val};
use byo_kit::page::Page;
use byo_kit::tr;

use super::Terminal;

/// What is in the window around the tabs
pub fn draw(n: u64, is_phone: bool, page: &mut Page) {
    let window = format!("w{n}");
    let rest = format!("rest{n}");
    if !is_phone {
        page.remove("toolbar", &format!("top{n}"));
        page.remove("view", &format!("below{n}"));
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
        let class = "w-full shrink-0 bg-zinc-900 pb-safe";
        page.view(&format!("below{n}"), class, |_| ());
    });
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
}
