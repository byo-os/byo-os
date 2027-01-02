//! `select`: a button that shows one of several options, and a menu to choose another.

use std::collections::HashMap;
use std::io::{self, Write};

use byo::emitter::Emitter;
use byo::protocol::Prop;
use byo_kit::native::Native;

use crate::aria;
use crate::expand::{control_height, control_text};
use crate::keys;
use crate::native;
use crate::state::{Daemon, expansion_prefix};
use crate::toolbar::{SOLID, bubble_skins};

struct Select {
    prefix: String,
    props: HashMap<String, String>,
    /// If the app doesn't say it itself
    value: String,
    hover: bool,
    is_open: bool,
    /// The values in the menu that is open, as the options can be others by the time that one is chosen
    offered: Vec<String>,
    has_focus: bool,
    /// It was reached with a controller, and the compositor shows that around it.
    is_directed: bool,
    /// It is a widget of the platform, which has a menu itself.
    is_native: bool,
}

#[derive(Default)]
pub struct Selects {
    selects: HashMap<String, Select>,
    native: Native,
    /// By the start of the IDs of its parts
    prefixes: HashMap<String, String>,
}

type Out<'a> = &'a mut dyn Write;

/// What stands for a line between options in the menu, as an option of its own
const SEPARATOR: &str = "-";

impl Select {
    /// The options and separators, as the app has written them
    fn lines(&self) -> impl Iterator<Item = &str> {
        let lines = self.props.get("options").map_or("", String::as_str).lines();
        lines.filter(|l| !l.is_empty())
    }

    /// The values and what they are called.
    fn options(&self) -> Vec<(&str, &str)> {
        let lines = self.lines().filter(|l| *l != SEPARATOR);
        lines.map(|l| l.split_once('=').unwrap_or((l, l))).collect()
    }

    /// Before which options there is a separator
    fn separators(&self) -> Vec<usize> {
        let mut count = 0;
        let mut before = Vec::new();
        for line in self.lines() {
            match line == SEPARATOR {
                true => before.push(count),
                false => count += 1,
            }
        }
        before.dedup();
        before
    }

    /// The icon of an option, if it has one. There is a line in `icons` for each.
    fn icon(&self, index: usize) -> Option<&str> {
        let icons = self.props.get("icons")?;
        let icon = icons.split('\n').nth(index)?.trim();
        (!icon.is_empty()).then_some(icon)
    }

    fn value(&self) -> &str {
        self.props.get("value").unwrap_or(&self.value)
    }

    fn is_disabled(&self) -> bool {
        self.props.get("disabled").is_some_and(|v| v != "false")
    }

    fn part(&self, name: &str) -> String {
        format!("{}-{name}", self.prefix)
    }

    fn root_props(&self) -> Vec<Prop> {
        let get = |name| self.props.get(name).map_or("", String::as_str);
        let is_active = self.is_open || self.hover;
        let focus = match self.has_focus && !self.is_directed && !self.is_disabled() {
            true => "skin-select-focus",
            false => "",
        };
        if get("variant") == "bubble" {
            let is_solid = self.props.get(SOLID).is_some_and(|v| v != "false");
            let skins = match (self.is_disabled(), is_active) {
                (false, true) => {
                    "skin-bubble skin-select-bubble skin-select-bubble-hover".to_owned()
                }
                // What it looks like as a select is more special than a bubble, but less than its state.
                (is_disabled, _) => bubble_skins("bubble", is_disabled, is_solid && !is_disabled)
                    .replacen("skin-bubble", "skin-bubble skin-select-bubble", 1),
            };
            return self.with_class(format!(
                "flex-row items-center gap-group h-tool ps-3.5 pe-3 shrink-0 \
                 transition-colors duration-150 {skins} {focus} {}",
                get("class")
            ));
        }
        let state = match (self.is_disabled(), is_active) {
            (true, _) => "skin-select-disabled",
            (_, true) => "skin-select-hover",
            _ => "",
        };
        let height = control_height(get("size"));
        let class = format!(
            "flex-row items-center gap-group {height} ps-field pe-[5px] skin-select {state} \
             {focus} {}",
            get("class")
        );
        self.with_class(class)
    }

    fn with_class(&self, class: String) -> Vec<Prop> {
        let events = "pointerdown, pointerenter, pointerleave, keydown, focus, blur";
        let mut props = vec![Prop::val("class", class), Prop::val("events", events)];
        props.push(aria::role("combobox"));
        props.push(Prop::val("aria-haspopup", "listbox"));
        props.extend(aria::disabled(self.is_disabled()));
        if !self.is_disabled() {
            props.push(Prop::val("cursor", "pointer"));
            props.extend(keys::focusable(false));
        }
        for name in ["width", "autofocus", "aria-label"] {
            if let Some(value) = self.props.get(name) {
                props.push(Prop::val(name, value.clone()));
            }
        }
        props
    }

    /// The icon of the one that is chosen. `chosen` is where that is.
    fn draw_icon(&self, em: &mut Emitter<Vec<u8>>, chosen: Option<usize>) -> io::Result<()> {
        let icon = chosen.and_then(|i| self.icon(i));
        let class = match icon {
            None => "hidden",
            Some(_) if self.is_disabled() => "w-4 h-4 shrink-0 opacity-50 pointer-events-none",
            Some(_) => "w-4 h-4 shrink-0 pointer-events-none",
        };
        let class = [Prop::val("class", class)];
        em.upsert_with("view", &self.part("sign"), &class, |em| match icon {
            Some(image) if image.starts_with('$') => {
                let props = [
                    Prop::val("class", "w-4 h-4"),
                    Prop::val("background-image", image.to_owned()),
                ];
                em.upsert("view", &self.part("icon"), &props)
            }
            Some(name) => {
                let props = [Prop::val("name", name.to_owned()), Prop::val("size", "16")];
                em.upsert("icon", &self.part("icon"), &props)
            }
            None => Ok(()),
        })
    }

    fn native_props(&self) -> Vec<Prop> {
        let mut props = native::common("select", &self.props);
        props.push(native::options(self.lines(), Some(SEPARATOR)));
        if self.options().iter().any(|(v, _)| *v == self.value()) {
            props.push(Prop::val("value", self.value().to_owned()));
        }
        for name in ["variant", "placeholder", "icons", "width", "autofocus"] {
            if let Some(value) = self.props.get(name) {
                props.push(match value.is_empty() {
                    true => Prop::flag(name),
                    false => Prop::val(name, value.clone()),
                });
            }
        }
        props.extend(native::input(self.is_disabled(), self.has_focus, false, ""));
        props
    }

    fn draw(&self, em: &mut Emitter<Vec<u8>>) -> io::Result<()> {
        if self.is_native {
            return em.upsert("native", &self.part("root"), &self.native_props());
        }
        let options = self.options();
        let at = options.iter().position(|(v, _)| *v == self.value());
        let chosen = at.map(|i| &options[i]);
        let text = match chosen {
            Some((_, label)) => label,
            None => self.props.get("placeholder").map_or("", String::as_str),
        };
        let color = match (self.is_disabled(), chosen) {
            (true, _) => "text-fg-faint",
            (_, None) => "text-fg-muted",
            _ => "text-fg",
        };
        em.upsert_with("view", &self.part("root"), &self.root_props(), |em| {
            if self.props.contains_key("icons") {
                self.draw_icon(em, at)?;
            }
            let class = [Prop::val("class", "flex-1 min-w-0 overflow-clip")];
            em.upsert_with("view", &self.part("box"), &class, |em| {
                let size = match self.props.get("variant").is_some_and(|v| v == "bubble") {
                    true => "text-sm",
                    false => control_text(self.props.get("size").map_or("", String::as_str)),
                };
                let class = format!("{size} truncate skin-select-label {color}");
                let props = [
                    Prop::val("content", text.to_owned()),
                    Prop::val("class", class),
                ];
                em.upsert("text", &self.part("label"), &props)
            })?;
            let class = "w-4 h-4 shrink-0 flex flex-col items-center justify-center \
                         skin-select-button";
            let class = [Prop::val("class", class)];
            em.upsert_with("view", &self.part("arrow"), &class, |em| {
                // Only some themes have one that points up, too.
                let class = [Prop::val("class", "skin-select-sign-up")];
                em.upsert("view", &self.part("chevron-up"), &class)?;
                // Two edges of a box that is turned
                let class = match self.is_disabled() {
                    true => "skin-select-sign skin-select-sign-disabled",
                    false => "skin-select-sign",
                };
                em.upsert("view", &self.part("chevron"), &[Prop::val("class", class)])
            })
        })
    }
}

impl Select {
    /// Someone has chosen this.
    fn choose(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        id: &str,
        value: String,
        seat: Option<Prop>,
    ) -> io::Result<()> {
        let is_there = self.options().iter().any(|(v, _)| *v == value);
        if !is_there || value == self.value() {
            return Ok(());
        }
        self.value.clone_from(&value);
        let mut props = vec![Prop::val("value", value)];
        props.extend(seat);
        let seq = daemon.next_seq("change");
        frame(out, |em| {
            // What an app says itself, it has to change itself.
            self.draw(em)?;
            em.event("change", seq, id, &props)
        })
    }
}

fn frame(out: Out, write: impl FnOnce(&mut Emitter<Vec<u8>>) -> io::Result<()>) -> io::Result<()> {
    let mut em = Emitter::new(Vec::new());
    write(&mut em)?;
    let commands = em.into_inner();
    Emitter::new(out).frame(|em| em.raw(&commands))
}

impl Selects {
    pub fn expand(
        &mut self,
        out: Out,
        seq: u64,
        id: &str,
        props: HashMap<String, String>,
    ) -> io::Result<()> {
        let select = self.selects.entry(id.to_owned()).or_insert_with(|| {
            let value = props.get("default-value").cloned().unwrap_or_default();
            Select {
                prefix: expansion_prefix(id),
                props: HashMap::new(),
                value,
                hover: false,
                is_open: false,
                offered: Vec::new(),
                has_focus: false,
                is_directed: false,
                is_native: false,
            }
        });
        select.props = props;
        select.is_native = self.native.has("select");
        // Nobody says when the pointer leaves one that is off.
        select.hover &= !select.is_disabled();
        self.prefixes.insert(select.prefix.clone(), id.to_owned());
        frame(out, |em| {
            let mut inside = Emitter::new(Vec::new());
            select.draw(&mut inside)?;
            em.expanded_with(seq, |em| em.raw(&inside.into_inner()))
        })
    }

    /// There are other widgets now, or people want another look.
    pub fn set_native(&mut self, out: Out, native: &Native) -> io::Result<()> {
        self.native = native.clone();
        for select in self.selects.values_mut() {
            let is_native = native.has("select");
            if select.is_native == is_native {
                continue;
            }
            select.is_native = is_native;
            // Nobody says when the pointer leaves what isn't there any more.
            select.hover = false;
            let was_open = std::mem::take(&mut select.is_open);
            frame(out, |em| {
                if was_open {
                    em.destroy("popup", &select.part("popup"))?;
                }
                select.draw(em)
            })?;
        }
        Ok(())
    }

    /// The select that an object belongs to, and which part of it that is.
    pub fn owner_of(&self, part: &str) -> Option<(String, String)> {
        let part = part.rsplit(':').next().unwrap_or(part);
        let mut dashes = part.match_indices('-').rev();
        dashes.find_map(|(at, _)| {
            let owner = self.prefixes.get(&part[..at])?;
            Some((owner.clone(), part[at + 1..].to_owned()))
        })
    }

    /// Returns whether it was handled.
    pub fn on_event(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        kind: &str,
        (id, part): &(String, String),
        props: &[Prop],
    ) -> io::Result<bool> {
        let get = |name: &str| {
            props.iter().find_map(|p| match p {
                Prop::Value { key, value } if key == name => Some(value.as_ref()),
                _ => None,
            })
        };
        let Some(select) = self.selects.get_mut(id) else {
            return Ok(false);
        };
        if select.is_disabled() && !select.is_open && !matches!(kind, "focus" | "blur") {
            return Ok(false);
        }
        let seat = get("seat").map(|s| Prop::val("seat", s.to_owned()));
        if select.is_native {
            match kind {
                "focus" | "blur" => select.has_focus = kind == "focus",
                "change" => {
                    let value = get("value").unwrap_or_default().to_owned();
                    select.choose(out, daemon, id, value, seat)?;
                }
                // The widget opens its menu itself.
                _ => return Ok(false),
            }
            return Ok(true);
        }
        match (kind, part.as_str()) {
            ("focus" | "blur", "root") => {
                select.has_focus = kind == "focus";
                select.is_directed = byo_kit::props::has(props, "directional");
            }
            ("pointerenter", _) => select.hover = true,
            ("pointerleave", _) => select.hover = false,
            ("pointerdown", "root") if get("button").unwrap_or("0") != "0" => return Ok(false),
            // With a controller, those go on to what is next to it.
            ("keydown", "root")
                if byo_kit::props::has(props, "directional")
                    && get("key").is_some_and(|k| k.starts_with("Arrow")) =>
            {
                return Ok(false);
            }
            ("keydown", "root")
                if !matches!(get("key"), Some("Enter" | " " | "ArrowDown" | "ArrowUp")) =>
            {
                return Ok(false);
            }
            ("pointerdown" | "keydown", "root") if !select.is_open => {
                select.is_open = true;
                let values = select
                    .options()
                    .into_iter()
                    .map(|(value, _)| value.to_owned());
                select.offered = values.collect();
                let root = select.part("root");
                let mut popup = vec![
                    Prop::val("at", root),
                    Prop::flag("match-width"),
                    Prop::flag("choice"),
                ];
                popup.extend(seat);
                return frame(out, |em| {
                    em.patch("view", &select.part("root"), &select.root_props())?;
                    em.upsert_with("popup", &select.part("popup"), &popup, |em| {
                        let separators = select.separators();
                        for (i, (value, label)) in select.options().iter().enumerate() {
                            if i > 0 && separators.contains(&i) {
                                let line = [Prop::val("type", "separator")];
                                em.upsert("menu-item", &select.part(&format!("line{i}")), &line)?;
                            }
                            let mut props = vec![
                                Prop::val("label", (*label).to_owned()),
                                Prop::val("type", "radio"),
                            ];
                            if *value == select.value() {
                                props.push(Prop::flag("checked"));
                            }
                            if let Some(icon) = select.icon(i) {
                                props.push(Prop::val("icon", icon.to_owned()));
                            }
                            em.upsert("menu-item", &select.part(&format!("option{i}")), &props)?;
                        }
                        Ok(())
                    })
                })
                .map(|()| true);
            }
            ("activate", option) => {
                let index = option.strip_prefix("option").and_then(|i| i.parse().ok());
                let value = index.and_then(|i: usize| select.offered.get(i)).cloned();
                if let Some(value) = value {
                    select.choose(out, daemon, id, value, seat)?;
                }
                return Ok(true);
            }
            ("close", _) => {
                select.is_open = false;
                return frame(out, |em| {
                    em.destroy("popup", &select.part("popup"))?;
                    em.patch("view", &select.part("root"), &select.root_props())
                })
                .map(|()| true);
            }
            _ => return Ok(false),
        }
        frame(out, |em| {
            em.patch("view", &select.part("root"), &select.root_props())
        })?;
        Ok(true)
    }

    /// Returns whether it was one of ours.
    pub fn destroy(&mut self, out: Out, id: &str) -> io::Result<bool> {
        let Some(select) = self.selects.remove(id) else {
            return Ok(false);
        };
        self.prefixes.remove(&select.prefix);
        if select.is_open {
            frame(out, |em| em.destroy("popup", &select.part("popup")))?;
        }
        Ok(true)
    }
}
