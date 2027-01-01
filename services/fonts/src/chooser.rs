//! What one chooses a font with: a list of families, their styles, sizes and a line to read. It is the same in the
//! panel, in sheets and as a view in an app.

use std::sync::Arc;

use byo::Prop;
use byo_kit::lists;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, flag_if};
use byo_kit::props::{get, number};
use byo_kit::tr;

use crate::choice::{
    self, Choice, Entry, Limits, Look, MONO, Named, RANGE, closest, has_letters, label, put_family,
    size_of,
};
use crate::library::{Family, Library};
use crate::saved::Saved;

/// How high a family and a size are in their lists
const ROW: usize = 26;

/// The height of these lists, the line to read, and all controls, with what is between them
pub const LISTS: f64 = 218.0;
const PREVIEW: f64 = 56.0;
const CONTROL: f64 = 24.0;
const GAP: f64 = 8.0;

/// How many items there are before the list has said what it needs
const FIRST: usize = 24;

/// Larger text wouldn't fit there.
const LARGEST: f64 = 36.0;

/// What all of them have to know
#[derive(Default)]
pub struct Known {
    /// Empty until all fonts have been read
    pub library: Arc<Library>,
    pub saved: Saved,
    /// The families that the system uses
    pub text: String,
    pub mono: String,
}

impl Known {
    fn find(&self, family: &str, limits: &Limits) -> Option<&Family> {
        let name: &str = match family {
            "" if !limits.is_mono() => &self.text,
            "" | MONO => &self.mono,
            name => name,
        };
        self.library.find(name)
    }

    /// The styles of a family
    pub fn styles(&self, family: &str, limits: &Limits) -> Vec<Named> {
        choice::styles(self.find(family, limits))
    }
}

/// What the app should hear about
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Told {
    Nothing,
    /// Someone still types a size.
    Input,
    Change,
    /// It is this one, and there is nothing more to do.
    Done,
}

pub struct Chooser {
    number: u64,
    pub choice: Choice,
    pub limits: Limits,
    /// The style that someone has chosen. Not every family has it, but the next one may.
    wanted: Look,
    category: String,
    text: String,
    /// Another number is another field, which is empty.
    round: u32,
    /// What was typed as a size, until that is over
    typed: Option<String>,
    shown: Vec<Entry>,
    /// The items that the list needs, without the last
    range: (usize, usize),
    /// The list has said that. It can't scroll before, as it doesn't know how high it is.
    is_ready: bool,
    has_to_reveal: bool,
    /// Someone has chosen another family.
    is_new: bool,
    /// The categories are somewhere else, such as next to the buttons of a window.
    pub has_bar: bool,
}

impl Chooser {
    pub fn new(number: u64) -> Self {
        Self {
            number,
            choice: Choice::default(),
            limits: Limits::default(),
            wanted: Look::default(),
            category: "all".to_owned(),
            text: String::new(),
            round: 0,
            typed: None,
            shown: Vec::new(),
            range: (0, FIRST),
            is_ready: false,
            has_to_reveal: true,
            is_new: false,
            has_bar: false,
        }
    }

    fn id(&self, part: &str) -> String {
        format!("f{}-{part}", self.number)
    }

    /// The field that one types a name into
    fn field(&self) -> String {
        self.id(&format!("search-{}", self.round))
    }

    /// What gets the focus at first
    pub fn first(&self) -> String {
        match self.limits.has("search") {
            true => self.field(),
            false => self.id("list"),
        }
    }

    /// How high all of it is, with lists of the usual height
    pub fn height(&self) -> f64 {
        let has = |part| self.limits.has(part);
        let row = |is_there: bool, height: f64| if is_there { height + GAP } else { 0.0 };
        LISTS
            + row(has("search"), CONTROL)
            + row(has("style") || has("size"), CONTROL)
            + row(has("preview"), PREVIEW)
    }

    /// Show something else, which nobody has chosen here.
    pub fn show(&mut self, choice: Choice, known: &Known) {
        // While someone types a size, the app may say an older one again.
        let is_same = (&choice.family, choice.look) == (&self.choice.family, self.choice.look);
        if self.choice == choice || (is_same && self.typed.is_some()) {
            return;
        }
        let is_other = self.choice.family != choice.family;
        self.wanted = choice.look;
        self.choice = choice;
        self.typed = None;
        if is_other && self.at(known).is_none() {
            // It has to be in the list to be seen.
            self.all_families(known);
        }
        self.has_to_reveal |= is_other;
    }

    /// Have all families in the list, as if nobody had searched for one.
    fn all_families(&mut self, known: &Known) {
        self.category = "all".to_owned();
        if !std::mem::take(&mut self.text).is_empty() {
            self.round += 1;
        }
        self.start_again(known);
    }

    /// Look again which families there are.
    pub fn refresh(&mut self, known: &Known) {
        let recent = &known.saved.recent;
        let kinds = choice::categories(&known.library, recent, &self.limits);
        if !kinds.iter().any(|(name, _)| *name == self.category) {
            self.category = "all".to_owned();
        }
        self.shown = choice::entries(
            &known.library,
            recent,
            &self.limits,
            &self.category,
            &self.text,
        );
        // There is a text instead of the list then.
        self.is_ready &= !self.shown.is_empty();
    }

    /// There are others in the list now, so what was seen of it means nothing any more.
    fn start_again(&mut self, known: &Known) {
        self.refresh(known);
        let count = self.range.1.saturating_sub(self.range.0);
        self.range = (0, count.max(FIRST));
    }

    /// Where the family that is chosen is in the list
    fn at(&self, known: &Known) -> Option<usize> {
        let mut all = self.shown.iter();
        all.position(|e| e.family(&known.library) == self.choice.family)
    }

    fn styles(&self, known: &Known) -> Vec<Named> {
        known.styles(&self.choice.family, &self.limits)
    }

    /// What the app hears
    pub fn told(&self, known: &Known) -> Vec<Prop> {
        let styles = self.styles(known);
        let look = self.choice.look;
        let style = styles.iter().find(|s| s.look == look);
        choice::told(&self.choice, style.map(|s| s.name.as_str()), &self.limits)
    }

    /// For the dialog of the platform
    pub fn platform(&self, title: &str, parent: Option<&str>) -> Vec<Prop> {
        let mut props = vec![val("kind", "font"), val("title", title)];
        props.extend(choice::told(&self.choice, None, &self.limits));
        flag_if(&mut props, "only-family", !self.limits.has("size"));
        flag_if(&mut props, "only-monospaced", self.limits.is_mono());
        props.extend(parent.map(|p| val("parent", p)));
        props
    }

    /// What was chosen in that
    pub fn chosen_there(&mut self, props: &[Prop], known: &Known) {
        let mut choice = Choice::read(props);
        if !self.limits.has("size") {
            // Only the family was chosen.
            (choice.size, choice.look) = (self.choice.size, self.choice.look);
        }
        self.is_new |= choice.family != self.choice.family;
        self.show(choice, known);
    }

    /// Someone goes on with something else, so the family that they have chosen last is one that they use.
    /// Returns whether others have to know about it.
    pub fn settle(&mut self, known: &mut Known) -> bool {
        let is_new = std::mem::take(&mut self.is_new);
        let family = &self.choice.family;
        is_new && !family.is_empty() && family != MONO && known.saved.note(family)
    }

    // -- what it looks like -----------------------------------------------------------------------

    /// The lists of families, by what they are like
    pub fn categories(&self, known: &Known) -> Option<Part> {
        let recent = &known.saved.recent;
        let kinds = choice::categories(&known.library, recent, &self.limits);
        if !self.limits.has("search") || kinds.len() < 2 {
            return None;
        }
        let options = kinds.iter().map(|(name, label)| format!("{name}={label}"));
        let options = options.collect::<Vec<_>>().join("\n");
        Some(Part::new("select", self.id("category"), |id, page| {
            let props = [
                val("options", options),
                val("value", &*self.category),
                val("class", "w-36 shrink-0"),
            ];
            page.put("select", id, &props);
        }))
    }

    /// `lists` are classes for how high the lists are.
    pub fn draw(&self, known: &Known, lists: &str) -> Vec<Part> {
        let mut all = Vec::new();
        if self.limits.has("search") {
            all.push(self.draw_top(known));
        }
        all.push(self.draw_lists(known, lists));
        if self.limits.has("style") || self.limits.has("size") {
            all.push(self.draw_row(known));
        }
        if self.limits.has("preview") {
            all.push(self.draw_preview(known));
        }
        all
    }

    fn draw_top(&self, known: &Known) -> Part {
        let kinds = self.categories(known).filter(|_| !self.has_bar);
        Part::new("view", self.id("top"), |id, page| {
            page.view(id, "w-full shrink-0 flex-row items-center gap-2", |page| {
                // The arrow keys are for the list then, which doesn't have the focus.
                let props = [val("class", "flex-1 min-w-0"), val("events", "keydown")];
                page.put_with("view", &self.id("search"), &props, |page| {
                    let props = [
                        val("placeholder", tr!("Search")),
                        val("purpose", "search"),
                        val("spelling", "off"),
                        val("events", "input"),
                    ];
                    page.put("text-field", &self.field(), &props);
                });
                if let Some(kinds) = kinds {
                    kinds.draw(page);
                }
            });
        })
    }

    fn draw_lists(&self, known: &Known, class: &str) -> Part {
        const BOX: &str = "h-full overflow-clip skin-field";
        Part::new("view", self.id("lists"), |id, page| {
            page.view(id, &format!("w-full flex-row gap-2 {class}"), |page| {
                let class = format!("flex-1 min-w-0 flex-col {BOX}");
                page.view(&self.id("families"), &class, |page| {
                    match self.shown.is_empty() {
                        true => {
                            let class = "w-full h-full flex-col items-center justify-center";
                            page.view(&self.id("none"), class, |page| {
                                let id = self.id("none-text");
                                page.text(&id, tr!("No fonts"), "text-sm text-fg-muted");
                            });
                        }
                        false => self.draw_families(known, page),
                    }
                });
                if self.limits.has("size") {
                    let class = format!("w-14 shrink-0 flex-col {BOX}");
                    page.view(&self.id("usual"), &class, |page| self.draw_sizes(page));
                }
            });
        })
    }

    fn draw_families(&self, known: &Known, page: &mut Page) {
        let at = self.at(known);
        let selected = at.map_or(String::new(), |i| i.to_string());
        let props = [
            val("count", self.shown.len().to_string()),
            val("item-height", ROW.to_string()),
            val("selected", selected),
            val("class", "w-full h-full"),
        ];
        let end = self.range.1.min(self.shown.len());
        page.put_with("list-view", &self.id("list"), &props, |page| {
            for i in self.range.0.min(end)..end {
                let entry = self.shown[i];
                let family = entry.family(&known.library);
                let is_readable = match entry {
                    Entry::Family(i) => known.library.families.get(i).is_some_and(has_letters),
                    _ => true,
                };
                let id = self.id(&format!("item-{i}"));
                let class = "w-full h-full flex-row items-center px-2";
                let props = [val("index", i.to_string()), val("class", class)];
                page.put_with("list-item", &id, &props, |page| {
                    let mut props = vec![val("content", label(family, &self.limits))];
                    let skins = lists::label(at == Some(i));
                    let class = format!("w-full text-sm leading-tight truncate {skins}");
                    match is_readable {
                        true => put_family(&mut props, &class, family, &self.limits),
                        false => props.push(val("class", class)),
                    }
                    page.put("text", &format!("{id}-name"), &props);
                });
            }
        });
    }

    fn draw_sizes(&self, page: &mut Page) {
        let sizes = &self.limits.sizes;
        let selected = sizes.iter().position(|s| *s == self.choice.size);
        let props = [
            val("count", sizes.len().to_string()),
            val("item-height", ROW.to_string()),
            val(
                "selected",
                selected.map_or(String::new(), |i| i.to_string()),
            ),
            val("class", "w-full h-full"),
        ];
        page.put_with("list-view", &self.id("sizes"), &props, |page| {
            for (i, size) in sizes.iter().enumerate() {
                let id = self.id(&format!("size-{i}"));
                let class = "w-full h-full flex-row items-center justify-end px-2";
                let props = [val("index", i.to_string()), val("class", class)];
                page.put_with("list-item", &id, &props, |page| {
                    let class = format!("text-sm {}", lists::label(selected == Some(i)));
                    page.text(&format!("{id}-text"), &size.to_string(), &class);
                });
            }
        });
    }

    /// The style, and the size as a field
    fn draw_row(&self, known: &Known) -> Part {
        let styles = self.styles(known);
        let size = self.choice.size.to_string();
        Part::new("view", self.id("row"), |id, page| {
            page.view(id, "w-full shrink-0 flex-row items-center gap-2", |page| {
                if self.limits.has("style") {
                    let at = closest(&styles, self.choice.look);
                    let one_line = |name: &str| name.replace(char::is_control, " ");
                    let options = styles.iter().enumerate();
                    let options = options.map(|(i, s)| format!("{i}={}", one_line(&s.name)));
                    let mut props = vec![
                        val("options", options.collect::<Vec<_>>().join("\n")),
                        val("value", at.map_or(String::new(), |i| i.to_string())),
                        val("class", "flex-1 min-w-0"),
                    ];
                    flag_if(&mut props, "disabled", styles.len() < 2);
                    page.put("select", &self.id("style"), &props);
                } else {
                    let class = "flex-1 min-w-0 text-sm text-fg-muted text-end";
                    page.text(&self.id("size-label"), tr!("Size"), class);
                }
                if self.limits.has("size") {
                    let props = [val("class", "w-12 shrink-0"), val("events", "keydown")];
                    page.put_with("view", &self.id("size-box"), &props, |page| {
                        let props = [
                            val("value", self.typed.as_deref().unwrap_or(&size)),
                            val("aria-label", tr!("Size")),
                            val("spelling", "off"),
                            val("events", "input,change"),
                        ];
                        page.put("text-field", &self.id("size"), &props);
                    });
                    let props = [
                        val("min", RANGE.0.to_string()),
                        val("max", RANGE.1.to_string()),
                        val("value", &*size),
                        flag("plain"),
                    ];
                    page.put("stepper", &self.id("step"), &props);
                }
            });
        })
    }

    fn draw_preview(&self, known: &Known) -> Part {
        let family = known.find(&self.choice.family, &self.limits);
        Part::new("view", self.id("preview"), |id, page| {
            let class = format!(
                "w-full h-[{PREVIEW}px] shrink-0 flex-row items-center px-2.5 overflow-clip \
                 skin-field"
            );
            page.view(id, &class, |page| {
                let size = self.choice.size.min(LARGEST);
                let mut props = vec![
                    val("content", choice::sample(family)),
                    val("font-size", size.to_string()),
                ];
                let class = "leading-tight whitespace-nowrap text-fg";
                put_family(&mut props, class, &self.choice.family, &self.limits);
                props.extend(self.choice.look.props());
                page.put("text", &self.id("preview-text"), &props);
            });
        })
    }

    /// Once what was drawn is sent: show the family that is chosen, or the first ones.
    pub fn reveal(&mut self, known: &Known, page: &mut Page) {
        if self.is_ready && std::mem::take(&mut self.has_to_reveal) {
            let index = self.at(known).unwrap_or(0).to_string();
            page.message("reveal", &self.id("list"), &[val("index", index)]);
        }
    }

    // -- what people do ---------------------------------------------------------------------------

    /// Returns what the app should hear, or `None` if this isn't for us.
    pub fn event(&mut self, kind: &str, part: &str, props: &[Prop], known: &Known) -> Option<Told> {
        let value = get(props, "value").unwrap_or_default();
        let current = || get(props, "current").and_then(|c| c.parse::<usize>().ok());
        let told = match (part, kind) {
            ("search", "keydown") => return self.search_key(props, known),
            ("size-box", "keydown") => {
                let step = match get(props, "key") {
                    Some("ArrowUp") => 1.0,
                    Some("ArrowDown") => -1.0,
                    _ => return None,
                };
                self.set_size(self.choice.size + step)
            }
            (_, "input") if part.starts_with("search-") => {
                value.clone_into(&mut self.text);
                self.start_again(known);
                self.has_to_reveal = true;
                Told::Nothing
            }
            ("category", "change") => {
                value.clone_into(&mut self.category);
                self.start_again(known);
                self.has_to_reveal = true;
                Told::Nothing
            }
            ("list", "range") => {
                let of = |name| number(props, name).unwrap_or(0.0).max(0.0) as usize;
                self.range = (of("first"), of("last") + 1);
                self.is_ready = true;
                Told::Nothing
            }
            ("list", "select") => match current().and_then(|i| self.shown.get(i).copied()) {
                // Next to all of them
                _ if get(props, "selected") == Some("") => Told::Nothing,
                Some(entry) => self.choose(entry, known),
                None => Told::Nothing,
            },
            ("list" | "sizes", "open") => Told::Done,
            ("sizes", "select") => {
                match current().and_then(|i| self.limits.sizes.get(i).copied()) {
                    Some(size) => self.set_size(size),
                    None => Told::Nothing,
                }
            }
            ("sizes", "range") => Told::Nothing,
            ("size", "input") => {
                self.typed = Some(value.to_owned());
                match size_of(value) {
                    Some(size) => {
                        self.choice.size = size;
                        Told::Input
                    }
                    None => Told::Nothing,
                }
            }
            ("size", "change") => {
                // It also says that it lost the focus.
                match (self.typed.take(), size_of(value)) {
                    (None, _) => Told::Nothing,
                    (_, size) => {
                        self.choice.size = size.unwrap_or(self.choice.size);
                        Told::Change
                    }
                }
            }
            ("step", "change") => match size_of(value) {
                Some(size) => self.set_size(size),
                None => Told::Nothing,
            },
            ("style", "change") => {
                let styles = self.styles(known);
                let style = value.parse().ok().and_then(|i: usize| styles.get(i));
                match style {
                    Some(style) => {
                        self.wanted = style.look;
                        self.choice.look = style.look;
                        Told::Change
                    }
                    None => Told::Nothing,
                }
            }
            _ => return None,
        };
        Some(told)
    }

    fn set_size(&mut self, size: f64) -> Told {
        self.typed = None;
        let size = size.clamp(RANGE.0, RANGE.1);
        if self.choice.size == size {
            return Told::Nothing;
        }
        self.choice.size = size;
        Told::Change
    }

    fn choose(&mut self, entry: Entry, known: &Known) -> Told {
        let family = entry.family(&known.library);
        if family == self.choice.family {
            return Told::Nothing;
        }
        family.clone_into(&mut self.choice.family);
        self.is_new = true;
        if self.limits.has("style") {
            let styles = self.styles(known);
            if let Some(i) = closest(&styles, self.wanted) {
                self.choice.look = styles[i].look;
            }
        }
        Told::Change
    }

    /// While someone types a name, the arrow keys go through what was found.
    fn search_key(&mut self, props: &[Prop], known: &Known) -> Option<Told> {
        let at = self.at(known);
        let last = self.shown.len().checked_sub(1)?;
        let to = match (get(props, "key")?, at) {
            ("ArrowDown", Some(at)) => (at + 1).min(last),
            ("ArrowUp", Some(at)) => at.saturating_sub(1),
            ("ArrowDown" | "ArrowUp" | "Enter", None) => 0,
            _ => return None,
        };
        self.has_to_reveal = true;
        let entry = self.shown[to];
        Some(self.choose(entry, known))
    }
}
