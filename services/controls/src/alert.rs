//! `alert`: a question with buttons, and perhaps one field. All of them look the same and use the same
//! keys, wherever they are from. See `ALERTS.md`.

use std::collections::HashMap;
use std::io::{self, Write};

use byo::emitter::Emitter;
use byo::protocol::Prop;
use byo_kit::mirror;
use byo_kit::native::Native;

use crate::dialogs;
use crate::state::{Daemon, expansion_prefix, number};

/// How narrow and wide it can be
const WIDTH: (f64, f64) = (300.0, 420.0);
/// The space around everything, and that above the buttons
const AROUND: f64 = 20.0;
const ABOVE: f64 = 16.0;
/// What everything that is drawn is in. Nobody draws this one, so windows in it are at the top level. It is there because
/// slots only work in expansions, and what is in one can be moved from the trial to the window.
const PARTS: &str = "alert-parts";
/// Between two buttons
const GAP: f64 = 8.0;

type Out<'a> = &'a mut dyn Write;
type Em = Emitter<Vec<u8>>;

struct Button {
    /// Where the app has it, which is what its ID is from
    number: usize,
    name: String,
    label: String,
    is_danger: bool,
}

#[derive(Clone, Copy, PartialEq)]
struct Shape {
    width: f64,
    height: f64,
    /// The buttons don't fit next to each other.
    is_stacked: bool,
}

struct Alert {
    prefix: String,
    /// The client that it is from
    client: String,
    props: HashMap<String, String>,
    /// What is in the field
    text: String,
    is_checked: bool,
    /// The button that the keyboard is on, by its place on the screen
    current: Option<usize>,
    /// It is laid out where nobody sees it, to know how large it is.
    is_trying: bool,
    /// The sizes of what is above the buttons, and of the buttons next to each other
    column: Option<(f64, f64)>,
    row: Option<(f64, f64)>,
    /// How high what the app has put into it is
    more: f64,
    /// What the window has, once there is one
    shape: Option<Shape>,
    /// How high the screen, or the window behind it, lets it be
    limit: f64,
    /// How high the buttons are in the window
    seen: Option<f64>,
    /// How far what is in it is from its edges
    around: f64,
    /// The space between buttons
    gap: f64,
    /// The platform shows it. That is only possible with nothing of the app in it, which is known once it was tried.
    is_native: bool,
    confirms_first: bool,
    /// Lines go from top to bottom, and what was below something is next to it. Then widths are heights here, and the other way
    /// around.
    is_turned: bool,
}

#[derive(Default)]
pub struct Alerts {
    alerts: HashMap<String, Alert>,
    /// By the start of the IDs of their parts
    prefixes: HashMap<String, String>,
    /// What the theme says about that
    around: Option<f64>,
    has_widgets: bool,
    /// The platform has alerts, and can have a checkbox in them.
    is_native: bool,
    has_check: bool,
    gap: Option<f64>,
    is_turned: bool,
    /// That of all dialogs
    pub look: dialogs::Look,
}

fn class(class: impl Into<String>) -> Prop {
    Prop::val("class", class.into())
}

fn get<'a>(props: &'a [Prop], name: &str) -> &'a str {
    let value = props.iter().find_map(|p| match p {
        Prop::Value { key, value } if key == name => Some(value.as_ref()),
        _ => None,
    });
    value.unwrap_or_default()
}

fn has(props: &[Prop], name: &str) -> bool {
    props.iter().any(|p| match p {
        Prop::Value { key, value } => key == name && value != "false",
        Prop::Boolean { key } => key == name,
        Prop::Remove { .. } | Prop::Refer { .. } => false,
    })
}

fn frame(out: Out, write: impl FnOnce(&mut Em) -> io::Result<()>) -> io::Result<()> {
    let mut em = Emitter::new(Vec::new());
    write(&mut em)?;
    let commands = em.into_inner();
    if commands.is_empty() {
        return Ok(());
    }
    Emitter::new(out).frame(|em| em.raw(&commands))
}

fn text(em: &mut Em, id: &str, content: &str, look: &str) -> io::Result<()> {
    let props = [Prop::val("content", content.to_owned()), class(look)];
    em.upsert("text", id, &props)
}

impl Alert {
    fn get(&self, name: &str) -> &str {
        self.props.get(name).map_or("", String::as_str)
    }

    fn is(&self, name: &str) -> bool {
        self.props.get(name).is_some_and(|v| v != "false")
    }

    /// Even with nothing in it yet
    fn has_field(&self) -> bool {
        self.props.contains_key("field")
    }

    fn part(&self, name: &str) -> String {
        format!("{}-{name}", self.prefix)
    }

    fn cancel(&self) -> &str {
        match self.get("cancel") {
            "" => "cancel",
            name => name,
        }
    }

    /// As the app says them
    fn buttons(&self) -> Vec<Button> {
        let mut lines: Vec<&str> = self.get("buttons").lines().collect();
        lines.retain(|l| !l.is_empty());
        if lines.is_empty() {
            lines.push("ok=OK");
        }
        let dangers: Vec<&str> = self.get("danger").split_whitespace().collect();
        let buttons = lines.into_iter().enumerate().map(|(number, line)| {
            let (name, label) = line.split_once('=').unwrap_or((line, line));
            Button {
                number,
                name: name.to_owned(),
                label: label.to_owned(),
                is_danger: dangers.contains(&name),
            }
        });
        buttons.collect()
    }

    /// The button that Enter means. It is only a dangerous one if the app says so.
    fn main(&self) -> String {
        let buttons = self.buttons();
        let is_there = |name: &str| buttons.iter().any(|b| b.name == name);
        let said = self.get("default");
        if is_there(said) {
            return said.to_owned();
        }
        let is_usual = |b: &&Button| !b.is_danger && b.name != self.cancel();
        let usual = buttons.iter().find(is_usual).map(|b| b.name.clone());
        usual.unwrap_or_else(|| self.way_out())
    }

    /// What Escape means. If there is only one button, it is that.
    fn way_out(&self) -> String {
        match &self.buttons()[..] {
            [only] => only.name.clone(),
            _ => self.cancel().to_owned(),
        }
    }

    /// Whether it can be closed without an answer, such as by pulling it down on a phone. That is the same as “Cancel”,
    /// or the only button.
    fn can_be_left(&self) -> bool {
        let buttons = self.buttons();
        buttons.len() == 1 || buttons.iter().any(|b| b.name == self.cancel())
    }

    /// From left to right, or from top to bottom, whatever order the app has them in
    fn order(&self, is_stacked: bool) -> Vec<Button> {
        let (main, cancel) = (self.main(), self.cancel().to_owned());
        let rank = |b: &Button| match is_stacked {
            // What people want most is on top, and the way out below everything.
            true if b.name == cancel => 3,
            true if b.is_danger => 2,
            true => usize::from(b.name != main),
            false if b.is_danger => 0,
            false if self.confirms_first && b.name == main => 1,
            false if self.confirms_first => 2 + usize::from(b.name == cancel),
            false if b.name == main => 3,
            false => 1 + usize::from(b.name == cancel),
        };
        let mut buttons = self.buttons();
        buttons.sort_by_key(rank);
        buttons
    }

    fn is_stacked(&self) -> bool {
        self.shape.is_some_and(|s| s.is_stacked)
    }

    /// The field has to have something in it first.
    fn is_disabled(&self, name: &str) -> bool {
        self.is("required") && self.text.trim().is_empty() && name == self.main()
    }

    // -- How large it is ------------------------------------------------------

    /// What the app puts into it, below the words. The place for it can only be made in an expansion, and is only moved later. If there
    /// is nothing, it takes no space: the margin takes back the gap above it, as the first view in it has no height.
    fn draw_more(&self, em: &mut Em, is_expansion: bool) -> io::Result<()> {
        let look = "w-full -mt-2 shrink-0 flex-col gap-2";
        let props = [class(look), Prop::val("events", "resize")];
        let id = self.part("more");
        if !is_expansion {
            return em.upsert("view", &id, &props);
        }
        em.upsert_with("view", &id, &props, |em| {
            em.upsert("view", &self.part("more-top"), &[class("h-0 shrink-0")])?;
            em.slot_push("_")?;
            em.pop()
        })
    }

    /// Outside of an expansion
    fn frame_parts(
        &self,
        out: Out,
        write: impl FnOnce(&mut Em) -> io::Result<()>,
    ) -> io::Result<()> {
        frame(out, |em| {
            em.patch_with(PARTS, &self.part("all"), &[], write)
        })
    }

    /// The same as in the window, but without anything that does something
    fn draw_trial(&self, em: &mut Em, is_expansion: bool) -> io::Result<()> {
        let look =
            "absolute left-0 top-0 opacity-0 pointer-events-none flow-auto flex-col items-start";
        em.upsert_with("view", &self.part("try"), &[class(look)], |em| {
            let (min, max) = (WIDTH.0 - 2.0 * self.around, WIDTH.1 - 2.0 * self.around);
            let look = format!("flex-row gap-4 min-w-[{min}px] max-w-[{max}px]");
            let props = [class(look), Prop::val("events", "resize")];
            em.upsert_with("view", &self.part("try-column"), &props, |em| {
                self.draw_column(em, "try-", |em| {
                    match self.shape.filter(|_| !self.is_native) {
                        None => self.draw_more(em, is_expansion)?,
                        // It stays in the window that is there.
                        Some(_) => {
                            let look = format!("-mt-2 h-[{}px] shrink-0", self.more);
                            em.upsert("view", &self.part("try-more"), &[class(look)])?;
                        }
                    }
                    if self.has_field() {
                        em.upsert(
                            "view",
                            &self.part("try-field"),
                            &[class("w-full h-control")],
                        )?;
                    }
                    if !self.get("check").is_empty() {
                        let look = "flex-row items-center gap-group";
                        em.upsert_with("view", &self.part("try-check"), &[class(look)], |em| {
                            em.upsert("view", &self.part("try-box"), &[class("w-check h-check")])?;
                            let label = self.get("check");
                            text(em, &self.part("try-label"), label, "text-sm")
                        })?;
                    }
                    Ok(())
                })
            })?;
            let props = [
                class("shrink-0 flex-row items-center gap-buttons"),
                Prop::val("events", "resize"),
            ];
            em.upsert_with("view", &self.part("try-row"), &props, |em| {
                let buttons = self.order(false);
                if buttons.iter().any(|b| b.is_danger) && buttons.len() > 1 {
                    em.upsert("view", &self.part("try-space"), &[class("w-4 shrink-0")])?;
                }
                for button in &buttons {
                    let look = "min-w-[72px] h-control px-control shrink-0 flex-row items-center \
                                justify-center skin-button";
                    let id = self.part(&format!("try-b{}", button.number));
                    em.upsert_with("view", &id, &[class(look)], |em| {
                        let look = "text-sm whitespace-nowrap skin-button-label";
                        text(em, &format!("{id}-label"), &button.label, look)
                    })?;
                }
                Ok(())
            })
        })
    }

    /// The icon, and what is next to it. `more` is what comes below the words.
    fn draw_column(
        &self,
        em: &mut Em,
        start: &str,
        more: impl FnOnce(&mut Em) -> io::Result<()>,
    ) -> io::Result<()> {
        if !self.get("icon").is_empty() {
            let id = self.part(&format!("{start}icon"));
            // It takes its space also if nobody draws it.
            em.upsert_with("view", &id, &[class("w-10 h-10 shrink-0")], |em| {
                if start.is_empty() {
                    let props = [
                        Prop::val("name", self.get("icon").to_owned()),
                        Prop::val("size", "40"),
                    ];
                    em.upsert("icon", &self.part("picture"), &props)?;
                }
                Ok(())
            })?;
        }
        // How wide it is depends on the words only as long as nobody sees it.
        let look = match start {
            "" => "flex-1 min-w-0 flex-col gap-2",
            _ => "min-w-0 flex-col gap-2",
        };
        em.upsert_with(
            "view",
            &self.part(&format!("{start}main")),
            &[class(look)],
            |em| {
                let look = "text-base font-semibold text-fg break-words";
                let id = self.part(&format!("{start}title"));
                text(em, &id, self.get("title"), look)?;
                if !self.get("text").is_empty() {
                    let look = "text-sm text-fg-muted break-words";
                    text(
                        em,
                        &self.part(&format!("{start}text")),
                        self.get("text"),
                        look,
                    )?;
                }
                more(em)
            },
        )
    }

    /// `None` until both parts have been laid out
    fn measured(&self) -> Option<Shape> {
        let ((width, height), (row_width, row_height)) = self.column.zip(self.row)?;
        let is_stacked = row_width + 2.0 * self.around > WIDTH.1;
        let row_width = if is_stacked { 0.0 } else { row_width };
        let buttons = match is_stacked {
            true => {
                let count = self.buttons().len() as f64;
                count * row_height + (count - 1.0) * self.gap
            }
            false => row_height,
        };
        // Words that are a bit wider than their space would need another line.
        let width = (width.max(row_width) + 1.0).ceil() + 2.0 * self.around;
        Some(Shape {
            width: width.clamp(WIDTH.0, WIDTH.1),
            height: (height + ABOVE + buttons).ceil() + 2.0 * self.around,
            is_stacked,
        })
    }

    // -- What one sees --------------------------------------------------------

    /// What is in it has another height now.
    fn fit(&mut self, out: Out) -> io::Result<()> {
        if self.is_native {
            return Ok(());
        }
        let Some((mut shape, new)) = self.shape.zip(self.measured()) else {
            return Ok(());
        };
        if (shape.height - new.height).abs() < 1.0 {
            return Ok(());
        }
        shape.height = new.height;
        self.shape = Some(shape);
        let size = self.size(shape);
        frame(out, |em| {
            em.patch("app-window", &self.part("window"), &size)
        })
    }

    fn size(&self, shape: Shape) -> [Prop; 2] {
        let (long, wide) = (shape.width, shape.height.min(self.limit));
        let (width, height) = if self.is_turned {
            (wide, long)
        } else {
            (long, wide)
        };
        [
            Prop::val("width", width.to_string()),
            Prop::val("height", height.to_string()),
        ]
    }

    /// It is from a service, not from an app that has a place in the dock. What was started for people has such a name.
    fn is_of_desktop(&self) -> bool {
        let of_people = ["app-", "attached-"];
        !of_people.iter().any(|p| self.client.starts_with(p))
    }

    /// IDs in props belong to whoever says them.
    fn parent(&self) -> String {
        let parent = self.get("parent");
        match parent.contains(':') || self.client.is_empty() {
            true => parent.to_owned(),
            false => format!("{}:{parent}", self.client),
        }
    }

    /// The platform shows it, with places of its own for everything.
    fn draw_native(&self, em: &mut Em) -> io::Result<()> {
        let mut props = vec![Prop::val("kind", "alert")];
        for name in ["title", "text", "icon", "placeholder", "purpose", "check"] {
            let value = self.get(name);
            props.extend((!value.is_empty()).then(|| Prop::val(name.to_owned(), value.to_owned())));
        }
        if !self.get("parent").is_empty() {
            props.push(Prop::val("parent", self.parent()));
        }
        if self.has_field() {
            props.push(Prop::val("field", self.text.clone()));
        }
        props.extend(self.is("required").then(|| Prop::flag("required")));
        props.extend(self.is_checked.then(|| Prop::flag("checked")));
        em.upsert_with("native-dialog", &self.part("window"), &props, |em| {
            let (main, way_out) = (self.main(), self.way_out());
            self.buttons().into_iter().try_for_each(|button| {
                let mut props = vec![Prop::val("label", button.label.clone())];
                let flags = [
                    ("default", button.name == main),
                    ("cancel", button.name == way_out),
                    ("danger", button.is_danger),
                ];
                props.extend(flags.iter().filter(|f| f.1).map(|f| Prop::flag(f.0)));
                let id = self.part(&format!("b{}", button.number));
                em.upsert("native-item", &id, &props)
            })
        })
    }

    fn draw_window(&self, em: &mut Em, shape: Shape, is_expansion: bool) -> io::Result<()> {
        if self.is_native {
            return self.draw_native(em);
        }
        let mut window = vec![
            Prop::val("title", self.get("title").to_owned()),
            Prop::flag("heading"),
            Prop::flag("fixed"),
        ];
        window.extend(self.size(shape));
        let corners = match self.get("parent") {
            "" => {
                window.push(Prop::val("buttons", "close"));
                if self.is_of_desktop() {
                    window.push(Prop::flag("over"));
                }
                "rounded-b-concentric"
            }
            _ => {
                window.extend([
                    Prop::val("parent", self.parent()),
                    Prop::flag("modal"),
                    Prop::flag("sheet"),
                ]);
                "rounded-concentric"
            }
        };
        // With that of an app, the question of a service would be somewhere behind its windows.
        if !self.get("app-id").is_empty() && !self.is_of_desktop() {
            window.push(Prop::val("app-id", self.get("app-id").to_owned()));
        }
        if !self.can_be_left() {
            window.push(Prop::val("closable", "false"));
        }
        match self.get("only-people") {
            "here" => window.push(Prop::val("only-people", "here")),
            _ if self.is("only-people") => window.push(Prop::flag("only-people")),
            _ => {}
        }
        em.upsert_with("app-window", &self.part("window"), &window, |em| {
            let look = format!(
                "w-full h-full flow-auto flex-col gap-[{ABOVE}px] p-[{}px] overflow-clip skin-alert {corners}",
                self.around
            );
            let body = [
                class(look),
                Prop::val("events", "keydown"),
                Prop::flag("focusable"),
                // What is behind it still knows what is selected.
                Prop::flag("focus-over"),
            ];
            em.upsert_with("view", &self.part("body"), &body, |em| {
                // Many words can be scrolled, but the buttons are always there.
                let look = "w-full flex-1 min-h-0 flex-col overflow-y-scroll";
                em.upsert_with("view", &self.part("scroll"), &[class(look)], |em| {
                    let props = [
                        class("w-full shrink-0 flex-row gap-4"),
                        Prop::val("events", "resize"),
                    ];
                    em.upsert_with("view", &self.part("column"), &props, |em| {
                        self.draw_column(em, "", |em| {
                            self.draw_more(em, is_expansion)?;
                            self.draw_input(em)
                        })
                    })
                })?;
                self.draw_buttons(em, shape.is_stacked)
            })
        })
    }

    fn draw_input(&self, em: &mut Em) -> io::Result<()> {
        if self.has_field() {
            let mut props = vec![
                Prop::val("default-value", self.get("field").to_owned()),
                Prop::val("spelling", "off"),
                Prop::val("events", "input"),
                class("w-full"),
            ];
            for name in ["placeholder", "purpose"] {
                let value = self.get(name);
                props.extend((!value.is_empty()).then(|| Prop::val(name, value.to_owned())));
            }
            em.upsert("text-field", &self.part("field"), &props)?;
        }
        if !self.get("check").is_empty() {
            let mut props = vec![Prop::val("label", self.get("check").to_owned())];
            props.extend(self.is_checked.then(|| Prop::flag("default-checked")));
            em.upsert("checkbox", &self.part("check"), &props)?;
        }
        Ok(())
    }

    fn draw_buttons(&self, em: &mut Em, is_stacked: bool) -> io::Result<()> {
        let (id, look) = match is_stacked {
            true => ("stack", "w-full shrink-0 flex-col gap-buttons"),
            false => ("row", "w-full shrink-0 flex-row items-center gap-buttons"),
        };
        let main = self.main();
        let is_calm = main == self.cancel() && self.buttons().len() > 1;
        let props = [class(look), Prop::val("events", "resize")];
        em.upsert_with("view", &self.part(id), &props, |em| {
            let buttons = self.order(is_stacked);
            let dangers = buttons.iter().filter(|b| b.is_danger).count();
            // All that isn't dangerous is at the right, and a button that is alone, too.
            let left = if dangers == buttons.len() { 0 } else { dangers };
            for (at, button) in buttons.iter().enumerate() {
                if !is_stacked && at == left {
                    em.upsert("view", &self.part("space"), &[class("flex-1")])?;
                }
                let variant = match button.is_danger {
                    true => "danger",
                    false if button.name == main && !is_calm => "primary",
                    false => "default",
                };
                let width = if is_stacked { "w-full" } else { "min-w-[72px]" };
                let ring = match self.current == Some(at) {
                    true => " skin-button-focus",
                    false => "",
                };
                let mut props = vec![
                    Prop::val("label", button.label.clone()),
                    Prop::val("variant", variant),
                    class(format!("{width} shrink-0{ring}")),
                ];
                if self.is_disabled(&button.name) {
                    props.push(Prop::flag("disabled"));
                }
                em.upsert("button", &self.part(&format!("b{}", button.number)), &props)?;
            }
            Ok(())
        })
    }

    fn focus(&self, em: &mut Em, seat: &[Prop]) -> io::Result<()> {
        let is_in_field = self.has_field() && self.current.is_none();
        let part = if is_in_field { "field" } else { "body" };
        em.message("focus", &self.part(part), seat)
    }

    /// Go to the next button, or back, with Tab also to the field.
    fn step(&mut self, is_back: bool, with_field: bool) {
        let count = self.buttons().len();
        let stops = count + usize::from(with_field && self.has_field());
        // The field is after the last button, and so before the first one.
        let last = stops - 1;
        let at = match self.current {
            Some(at) if is_back => at.checked_sub(1).unwrap_or(last),
            Some(at) => (at + 1) % stops,
            None if is_back => count - 1,
            None => 0,
        };
        self.current = (at < count).then_some(at);
    }

    /// Go to the next button that begins with this. Returns whether there is one.
    fn go_to(&mut self, letter: &str) -> bool {
        let letter = letter.to_lowercase();
        let buttons = self.order(self.is_stacked());
        let after = self.current.map_or(0, |at| at + 1);
        let mut places = (after..buttons.len()).chain(0..after);
        let is_it = |at: &usize| buttons[*at].label.to_lowercase().starts_with(&letter);
        let found = places.find(is_it);
        self.current = found.or(self.current);
        found.is_some()
    }
}

/// What a key does
enum Key {
    Press(String),
    /// Another button, or the field, has the keyboard now.
    Move,
    Nothing,
}

impl Alert {
    fn key(&mut self, props: &[Prop]) -> Key {
        let mods = ["mod-ctrl", "mod-meta", "mod-alt"].map(|m| has(props, m));
        let has_mods = mods.contains(&true);
        // Someone may have clicked into it.
        let is_in_field = get(props, "target").contains(&self.part("field"));
        if is_in_field {
            self.current = None;
        }
        let on = |alert: &Self| {
            let at = alert.current?;
            let mut buttons = alert.order(alert.is_stacked()).into_iter();
            buttons.nth(at).map(|b| b.name)
        };
        match get(props, "key") {
            // It could still be held from what has opened this.
            "Enter" | " " if has(props, "repeat") && !is_in_field => Key::Nothing,
            "Enter" => Key::Press(on(self).unwrap_or_else(|| self.main())),
            " " if !is_in_field => on(self).map_or(Key::Nothing, Key::Press),
            "Escape" => Key::Press(self.way_out()),
            "." if mods[0] || mods[1] => Key::Press(self.way_out()),
            "Tab" if !has_mods => {
                self.step(has(props, "mod-shift"), true);
                Key::Move
            }
            "ArrowLeft" | "ArrowUp" if !is_in_field && !has_mods => {
                self.step(true, false);
                Key::Move
            }
            "ArrowRight" | "ArrowDown" if !is_in_field && !has_mods => {
                self.step(false, false);
                Key::Move
            }
            key if !is_in_field && !has_mods && key.chars().count() == 1 => match self.go_to(key) {
                true => Key::Move,
                false => Key::Nothing,
            },
            _ => Key::Nothing,
        }
    }
}

impl Alerts {
    pub fn is_ours(kind: &str) -> bool {
        kind == "alert"
    }

    /// Whether its buttons are those of the platform
    pub fn set_native(&mut self, native: &Native) {
        self.has_widgets = native.has("button");
        self.is_native = native.has("alert");
        self.has_check = !native.has("no-check");
    }

    /// Those that are already there stay as they are.
    pub fn set_around(&mut self, around: Option<f64>) {
        self.around = around;
    }

    /// Whether the interface is for a script that is written from top to bottom
    pub fn set_vertical(&mut self, is_vertical: bool) {
        self.is_turned = is_vertical;
    }

    pub fn set_gap(&mut self, gap: Option<f64>) {
        self.gap = gap;
    }

    /// The window comes once it is known how large it has to be.
    pub fn expand(
        &mut self,
        out: Out,
        seq: u64,
        id: &str,
        props: HashMap<String, String>,
    ) -> io::Result<()> {
        let is_new = !self.alerts.contains_key(id);
        let around = self.around.unwrap_or(AROUND);
        let gap = self.gap.unwrap_or(GAP);
        let confirms_first = self.look.confirms_first;
        let is_turned = self.is_turned;
        let alert = self.alerts.entry(id.to_owned()).or_insert_with(|| Alert {
            // Apps have objects such as `ask` and `ask-body`, which mustn't be taken for a part of this.
            prefix: format!("{}-al", expansion_prefix(id)),
            client: id.split_once(':').map_or("", |i| i.0).to_owned(),
            props: HashMap::new(),
            text: String::new(),
            is_checked: false,
            current: None,
            is_trying: false,
            column: None,
            row: None,
            more: 0.0,
            shape: None,
            limit: f64::MAX,
            seen: None,
            around,
            gap,
            is_native: false,
            confirms_first,
            is_turned,
        });

        if !is_new && alert.props == props {
            return alert.draw_expansion(out, seq);
        }
        (alert.around, alert.gap) = (around, gap);
        let old = std::mem::replace(&mut alert.props, props);
        if old.get("field") != alert.props.get("field") {
            alert.text = alert.get("field").to_owned();
        }
        if is_new {
            alert.is_checked = alert.is("checked");
        }
        if old.get("buttons") != alert.props.get("buttons") {
            alert.current = None;
        }
        let can_be_native = self.is_native && (self.has_check || alert.get("check").is_empty());
        if alert.is_native && can_be_native {
            return alert.draw_expansion(out, seq);
        }
        alert.is_native = false;
        // Sizes are only told if they change, so those of before still count if it is there.
        if !std::mem::replace(&mut alert.is_trying, true) {
            (alert.column, alert.row) = (None, None);
        }
        self.prefixes.insert(alert.prefix.clone(), id.to_owned());
        alert.draw_expansion(out, seq)
    }

    /// The alert that a part belongs to, and the name of the part
    pub fn owner_of(&self, part: &str) -> Option<(String, String)> {
        let part = part.rsplit(':').next().unwrap_or(part);
        let mut ends = part.match_indices("-al-").map(|(at, _)| at + 3);
        ends.find_map(|end| {
            let owner = self.prefixes.get(&part[..end])?;
            Some((owner.clone(), part[end + 1..].to_owned()))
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
        let (around, gap) = (self.around.unwrap_or(AROUND), self.gap.unwrap_or(GAP));
        let Some(alert) = self.alerts.get_mut(id) else {
            return Ok(false);
        };
        let can_be_native = self.is_native && (self.has_check || alert.get("check").is_empty());
        let seat: Vec<Prop> = match get(props, "seat") {
            "" => Vec::new(),
            seat => vec![Prop::val("seat", seat.to_owned())],
        };
        let props = &*mirror::event(props);
        let size = || Some((number(get(props, "width"))?, number(get(props, "height"))?));
        match (part.as_str(), kind) {
            ("try-column", "resize") if alert.is_trying => {
                // The text may not be measured yet. There is another one once it is.
                let is_empty = number(get(props, "content-height")) == Some(0.0);
                let has_text = !(alert.get("title").is_empty() && alert.get("text").is_empty());
                if is_empty && has_text {
                    return Ok(true);
                }
                alert.column = size();
                alert.show(out, can_be_native)?;
            }
            ("try-row", "resize") if alert.is_trying => {
                alert.row = size();
                alert.show(out, can_be_native)?;
            }
            ("more", "resize") => {
                alert.more = size().map_or(0.0, |(_, height)| height);
                if alert.is_native && alert.more > 0.0 && !alert.is_trying {
                    alert.show(out, false)?;
                }
            }
            // Fonts can have changed since, or what the app has put into it.
            ("column", "resize") if !alert.is_trying => {
                alert.column = size();
                alert.fit(out)?;
            }
            // Buttons of a platform can be higher than ours, which the trial has.
            ("row" | "stack", "resize") if self.has_widgets && !alert.is_trying => {
                let height = size().map(|(_, height)| match part.as_str() {
                    "stack" => {
                        let count = alert.buttons().len().max(1) as f64;
                        (height - (count - 1.0) * alert.gap) / count
                    }
                    _ => height,
                });
                if let (Some(row), Some(height)) = (&mut alert.row, height) {
                    row.1 = height;
                }
                alert.fit(out)?;
            }
            // The theme has changed. That of the trial can always be another height, such as without the frame of the default button.
            ("row" | "stack", "resize") if !alert.is_trying => {
                let new = size().map(|(_, height)| height);
                let old = std::mem::replace(&mut alert.seen, new);
                if let (Some(old), Some(new)) = (old, new)
                    && (old - new).abs() >= 1.0
                {
                    (alert.around, alert.gap) = (around, gap);
                    (alert.column, alert.row) = (None, None);
                    alert.is_trying = true;
                    alert.frame_parts(out, |em| alert.draw_trial(em, false))?;
                }
            }
            ("window", "configure") => {
                let most = if alert.is_turned {
                    "max-width"
                } else {
                    "max-height"
                };
                if let Some(limit) = number(get(props, most)).filter(|l| *l > 0.0) {
                    alert.limit = limit;
                }
                if let Some(shape) = alert.shape {
                    let size = alert.size(shape);
                    frame(out, |em| {
                        em.patch("app-window", &alert.part("window"), &size)
                    })?;
                }
            }
            ("window", "activate") => frame(out, |em| alert.focus(em, &seat))?,
            ("window", "close") => alert.press(out, daemon, id, &alert.way_out(), seat)?,
            ("field", "input" | "change") => {
                let was_disabled = alert.is_disabled(&alert.main());
                get(props, "value").clone_into(&mut alert.text);
                if was_disabled != alert.is_disabled(&alert.main()) {
                    frame(out, |em| alert.draw_buttons(em, alert.is_stacked()))?;
                }
            }
            ("check", "press") => alert.is_checked = !alert.is_checked,
            ("body", "keydown") => match alert.key(props) {
                Key::Press(name) => alert.press(out, daemon, id, &name, seat)?,
                Key::Move => frame(out, |em| {
                    alert.draw_buttons(em, alert.is_stacked())?;
                    alert.focus(em, &seat)
                })?,
                Key::Nothing => return Ok(false),
            },
            (part, "press") => {
                if alert.is_native {
                    get(props, "text").clone_into(&mut alert.text);
                    alert.is_checked = has(props, "checked");
                }
                let number = part.strip_prefix('b').and_then(|n| n.parse::<usize>().ok());
                let mut buttons = alert.buttons().into_iter();
                let Some(button) = number.and_then(|n| buttons.nth(n)) else {
                    return Ok(false);
                };
                alert.press(out, daemon, id, &button.name, seat)?;
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// All that was drawn is gone with its expansion. Returns whether it was one.
    pub fn destroy(&mut self, id: &str) -> bool {
        let alert = self.alerts.remove(id);
        let prefix = alert.map(|a| self.prefixes.remove(&a.prefix));
        prefix.is_some()
    }
}

impl Alert {
    /// All that there is now
    fn draw_expansion(&self, out: Out, seq: u64) -> io::Result<()> {
        let mut em = Emitter::new(Vec::new());
        em.upsert_with(PARTS, &self.part("all"), &[], |em| {
            if let Some(shape) = self.shape {
                self.draw_window(em, shape, true)?;
            }
            if self.is_trying || self.is_native {
                self.draw_trial(em, true)?;
            }
            Ok(())
        })?;
        let commands = em.into_inner();
        Emitter::new(out).frame(|em| em.expanded_with(seq, |em| em.raw(&commands)))
    }

    /// Open the window as soon as its size is known, or change it.
    fn show(&mut self, out: Out, can_be_native: bool) -> io::Result<()> {
        let Some(shape) = self.measured() else {
            return Ok(());
        };
        let was_native = self.is_native;
        self.is_native = can_be_native && self.more == 0.0;
        let old = self.shape.replace(shape).filter(|_| !was_native);
        self.is_trying = false;
        let seat = self.get("seat");
        let seat = (!seat.is_empty()).then(|| Prop::val("seat", seat.to_owned()));
        if old.is_some() {
            self.seen = None;
        }
        frame(out, |em| {
            if let Some(old) = old {
                let gone = if old.is_stacked { "stack" } else { "row" };
                // Those that are the same get new places, and others may not be there any more.
                em.destroy("view", &self.part(gone))?;
            }
            em.patch_with(PARTS, &self.part("all"), &[], |em| {
                self.draw_window(em, shape, false)
            })?;
            if self.is_native {
                // The trial stays, as it has the place for what the app may put into it. The platform sees to the keyboard.
                return Ok(());
            }
            // What the app has put into it is in the window now.
            em.destroy("view", &self.part("try"))?;
            match old {
                Some(_) => Ok(()),
                None => {
                    self.focus(em, seat.as_slice())?;
                    if self.text.is_empty() {
                        return Ok(());
                    }
                    // So that what one types replaces it, such as a name.
                    let mut props = vec![Prop::val("by", "all")];
                    props.extend(seat);
                    em.message("select", &self.part("field"), &props)
                }
            }
        })
    }

    /// Tell the app, which destroys the alert then.
    fn press(
        &self,
        out: Out,
        daemon: &mut Daemon,
        id: &str,
        name: &str,
        seat: Vec<Prop>,
    ) -> io::Result<()> {
        if self.is_disabled(name) {
            return Ok(());
        }
        let mut props = vec![Prop::val("button", name.to_owned())];
        if self.has_field() {
            props.push(Prop::val("text", self.text.clone()));
        }
        if self.is_checked {
            props.push(Prop::flag("checked"));
        }
        props.extend(seat);
        let seq = daemon.next_seq("press");
        frame(out, |em| em.event("press", seq, id, &props))
    }
}
