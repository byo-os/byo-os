//! Menus that the platform shows itself, see “Menus” in `platforms/WIDGETS.md`. It gets all that is in them, with the submenus, and
//! says what someone has chosen. The same for the menu bars of windows.

use std::collections::{BTreeMap, HashMap, HashSet};

use byo::Prop;
use byo_kit::app_menu::Titles;
use byo_kit::bar::{role, whole};
use byo_kit::native::Native;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts, flag_if};

use crate::{Popup, Popups, has_more, is, is_elsewhere, is_separator, is_usable, text};

/// How deep menus can be in each other, as what they open can be another one that is somewhere else
const DEPTH: u32 = 8;

/// What an item says that the platform has to know, too
const TOLD: [&str; 2] = ["type", "icon"];
const FLAGS: [&str; 4] = ["checked", "disabled", "danger", "accent"];

#[derive(Default)]
pub struct Menus {
    pub types: Native,
    /// The menu bar of each window. They stay as they are while another one is active, as only that has the standard menus.
    bars: BTreeMap<String, Bar>,
    drawn: Parts,
    /// What we have made for whom
    made: Made,
}

type Made = HashMap<String, Target>;

struct Bar {
    titles: Titles,
    part: Part,
    made: Made,
}

/// Where a menu is
#[derive(Clone)]
enum Root {
    Popup(u32),
    /// The bar of this window
    Bar(String),
}

#[derive(Clone)]
struct Target {
    root: Root,
    /// The item, unless it is all of the menu
    item: Option<String>,
}

/// The ID of someone else’s object as a part of one of ours
fn part(id: &str) -> String {
    id.replace('_', "__").replace(':', "_-")
}

/// What one of `byo-menus` is for that platforms have themselves, too
fn of_all_apps(id: &str) -> Option<&'static str> {
    let (_, name) = id.split_once(':')?;
    Some(match name {
        "app-hide" => "hide",
        "window-min" => "minimize",
        "window-max" => "zoom",
        "window-full" => "fullscreen",
        "window-close" => "close",
        "window-front" => "front",
        "edit-dictate" => "dictate",
        "edit-characters" => "characters",
        _ if name.starts_with("window-to-") => "window",
        _ => return None,
    })
}

/// Draws one menu, and keeps what it has made.
struct Drawing<'a> {
    popups: &'a Popups,
    root: Root,
    /// The ID of the menu
    id: String,
    has_app_items: bool,
    made: Made,
    used: HashSet<String>,
}

impl Drawing<'_> {
    fn items(&mut self, page: &mut Page, menu: &String, after: Option<&String>, depth: u32) {
        if depth == 0 {
            return;
        }
        let popups = self.popups;
        for item in popups.items_of(menu, after, self.has_app_items) {
            self.item(page, item, depth);
        }
    }

    /// An ID for what stands for that of someone else. The same item can be in several places.
    fn name(&mut self, of: &str) -> String {
        let first = format!("{}-{}", self.id, part(of));
        let mut name = first.clone();
        let mut n = 1;
        while !self.used.insert(name.clone()) {
            n += 1;
            name = format!("{first}-{n}");
        }
        name
    }

    fn item(&mut self, page: &mut Page, item: &crate::Object, depth: u32) {
        let id = self.name(&item.id);
        if is_separator(item) {
            page.put("native-item", &id, &[val("type", "separator")]);
            return;
        }
        // Platforms have no second text.
        let label = match text(item, "detail") {
            "" => text(item, "label").to_owned(),
            detail => format!("{} ({detail})", text(item, "label")),
        };
        let mut props = vec![val("label", label)];
        for name in TOLD {
            let value = text(item, name);
            // The others say where its items are from.
            let is_known = name != "type" || matches!(value, "checkbox" | "radio");
            props.extend((is_known && !value.is_empty()).then(|| val(name, value)));
        }
        for name in FLAGS {
            flag_if(&mut props, name, is(item, name));
        }
        let keys = text(item, "shortcut");
        if !keys.is_empty() {
            props.push(val("shortcut", self.popups.keys.show(keys)));
            let plain = self.popups.keys.plain(keys);
            props.extend(plain.map(|keys| val("keys", keys)));
        }
        // What it is doesn't depend on who has made it, so a platform can have such an item in its own place.
        let role = role(item).or_else(|| of_all_apps(&item.id));
        props.extend(role.map(|role| val("role", role)));
        let more = has_more(item);
        flag_if(&mut props, "submenu", more);
        self.made.insert(
            id.clone(),
            Target {
                root: self.root.clone(),
                item: Some(item.id.clone()),
            },
        );
        page.put_with("native-item", &id, &props, |page| {
            if !more {
                return;
            }
            match is_elsewhere(item) {
                true => {
                    let menu = whole(text(item, "from"), item);
                    self.items(page, &menu, Some(&item.id), depth - 1);
                }
                false => self.items(page, &item.id, None, depth - 1),
            }
        });
    }
}

impl Popups {
    /// Whether the platform shows it. It has none that stay, nor those that come down from the top of a phone.
    pub fn is_native(&self, popup: &Popup) -> bool {
        self.native.types.has("menu") && !popup.stays && popup.titles.is_none()
    }

    pub fn draw_native(&mut self, page: &mut Page) {
        let mut parts = Vec::new();
        let mut made = HashMap::new();
        for popup in self.popups.iter().filter(|p| !p.is_closed) {
            if self.is_native(popup) {
                // It comes once we know where.
                parts.extend(self.native_popup(popup, &mut made));
            }
        }
        match self.native.types.has("menu-bar") {
            true => self.follow_bars(),
            false => self.native.bars.clear(),
        }
        for bar in self.native.bars.values() {
            parts.push(bar.part.clone());
            made.extend(bar.made.clone());
        }
        self.native.made = made;
        let mut drawn = std::mem::take(&mut self.native.drawn);
        drawn.update_top(parts, page);
        self.native.drawn = drawn;
    }

    fn native_popup(&self, popup: &Popup, made: &mut Made) -> Option<Part> {
        let level = popup.levels.first()?;
        let anchor = level.anchor?;
        let root = Root::Popup(popup.number);
        let id = format!("m{}", popup.number);
        let screen = self.screen_for(popup);
        let (x, y) = screen.map_or((0.0, 0.0), |s| (s.place.x, s.place.y));
        let sides = [
            ("x", anchor.x - x),
            ("y", anchor.y - y),
            ("width", anchor.w),
            ("height", anchor.h),
        ];
        let mut props = sides.map(|(n, v)| val(n, format!("{v:.1}"))).to_vec();
        props.extend(screen.map(|s| val("screen", &*s.id)));
        props.extend(popup.seat.as_deref().map(|s| val("seat", s)));
        flag_if(&mut props, "at-pointer", level.is_lost);
        Some(self.native_menu(
            id,
            root,
            &props,
            level.has_app_items,
            made,
            |drawing, page| {
                drawing.items(page, &level.menu, level.after.as_ref(), DEPTH);
            },
        ))
    }

    fn native_menu(
        &self,
        id: String,
        root: Root,
        props: &[Prop],
        has_app_items: bool,
        made: &mut Made,
        draw: impl FnOnce(&mut Drawing, &mut Page),
    ) -> Part {
        let target = Target {
            root: root.clone(),
            item: None,
        };
        made.insert(id.clone(), target);
        let mut drawing = Drawing {
            popups: self,
            root,
            id: id.clone(),
            has_app_items,
            made: HashMap::new(),
            used: HashSet::new(),
        };
        let part = Part::new("native-menu", id, |id, page| {
            page.put_with("native-menu", id, props, |page| draw(&mut drawing, page));
        });
        made.extend(drawing.made);
        part
    }

    /// What is in the menu bars now
    fn follow_bars(&mut self) {
        let mut old = std::mem::take(&mut self.native.bars);
        let windows = self.tree.objects_of_type("window-info");
        let all = windows
            .iter()
            .filter(|w| !is(w, "parent") && !is(w, "unlisted"));
        let next = all.filter_map(|window| {
            let (id, app) = (text(window, "window"), text(window, "app-id"));
            let old = old.remove(id);
            let titles = old.as_ref().map(|b| b.titles.clone()).unwrap_or_default();
            let bar = match titles.next(&self.tree, id, app, "") {
                Some(titles) => self.native_bar(window, titles),
                None => old?,
            };
            Some((id.to_owned(), bar))
        });
        self.native.bars = next.collect();
    }

    fn native_bar(&self, info: &crate::Object, titles: Titles) -> Bar {
        let window = text(info, "window");
        let mut made = HashMap::new();
        let mut props = vec![flag("bar"), val("for", window)];
        let screen = text(info, "screen");
        props.extend((!screen.is_empty()).then(|| val("screen", screen)));
        // Only some platforms have a menu with the name of the app.
        let has_app = self.native.types.has("app-menu");
        let root = Root::Bar(window.to_owned());
        let id = format!("b-{}", part(window));
        let part = self.native_menu(id, root, &props, !has_app, &mut made, |drawing, page| {
            if has_app {
                for title in &titles.titles {
                    let mut props = vec![val("label", &*title.label)];
                    let standard = match title.is_app {
                        true => "app",
                        false => &title.standard,
                    };
                    props.extend((!standard.is_empty()).then(|| val("standard", standard)));
                    drawing.title(page, &title.id, &props, &[]);
                }
                return;
            }
            for title in titles.in_row() {
                // One that is only there for what comes from the menu of the app has no ID.
                let id = match title.id.is_empty() {
                    true => &title.label,
                    false => &title.id,
                };
                drawing.title(page, id, &[val("label", &*title.label)], &title.groups);
            }
        });
        Bar { titles, part, made }
    }

    /// Returns whether it was about one of these.
    pub fn native_event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let Some(Target { root, item }) = self.native.made.get(id).cloned() else {
            return false;
        };
        let item = item.and_then(|id| self.tree.get(&id).cloned());
        let seat = byo_kit::props::get(props, "seat").map(str::to_owned);
        match (kind, item) {
            ("press", Some(item)) if is_usable(&item) && !has_more(&item) => {
                let (about, number) = match &root {
                    Root::Popup(number) => {
                        let popup = self.popups.iter().find(|p| p.number == *number);
                        let Some(popup) = popup.filter(|p| !p.is_closed) else {
                            return true;
                        };
                        (self.about(popup), Some(*number))
                    }
                    Root::Bar(window) => {
                        let seat = seat.map(|s| val("seat", s));
                        let window = val("window", &**window);
                        ([window].into_iter().chain(seat).collect(), None)
                    }
                };
                self.tell("activate", &item.id, None, &about);
                if let Some(number) = number {
                    self.finish(number, "done");
                }
            }
            ("open-menu", Some(item)) => {
                let menu = match is_elsewhere(&item) {
                    true => whole(text(&item, "from"), &item),
                    false => item.id,
                };
                let menu = self.tree.get(&menu);
                if menu.is_some_and(|m| m.kind.as_type() == Some("menu-item")) {
                    let menu = menu.map(|m| m.id.clone()).unwrap_or_default();
                    self.tell("open-menu", &menu, seat, &[]);
                }
            }
            ("close", None) => {
                if let Root::Popup(number) = root {
                    self.press_outside(number, props);
                }
            }
            _ => {}
        }
        true
    }
}

impl Drawing<'_> {
    /// A menu of a bar. `groups` are items of others that come after its own, with a line before each.
    fn title(&mut self, page: &mut Page, of: &String, props: &[Prop], groups: &[Vec<String>]) {
        let id = self.name(of);
        let is_there = self.popups.tree.get(of).is_some();
        if is_there {
            let target = Target {
                root: self.root.clone(),
                item: Some(of.to_owned()),
            };
            self.made.insert(id.clone(), target);
        }
        let props: Vec<_> = props.iter().cloned().chain([flag("submenu")]).collect();
        page.put_with("native-item", &id, &props, |page| {
            let mut has_some = is_there
                && !self
                    .popups
                    .items_of(of, None, self.has_app_items)
                    .is_empty();
            self.items(page, of, None, DEPTH);
            for (n, group) in groups.iter().enumerate() {
                let popups = self.popups;
                let items: Vec<_> = group.iter().filter_map(|id| popups.tree.get(id)).collect();
                if items.is_empty() {
                    continue;
                }
                if has_some {
                    let line = format!("{id}-line{n}");
                    page.put("native-item", &line, &[val("type", "separator")]);
                }
                has_some = true;
                items
                    .into_iter()
                    .for_each(|item| self.item(page, item, DEPTH));
            }
        });
    }
}
