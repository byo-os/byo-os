//! A grid of characters. The `grid-view` of the controls daemon has it scroll, and asks for the cells that can
//! be seen.

use byo_kit::{tr, tr_later, tr_now};
use std::collections::BTreeMap;

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, flag_if};
use byo_kit::props::{get, has};

use crate::categories::{self, FAVORITES, SMILEYS};
use crate::data::{DATA, Item, codes};
use crate::details::{self, Look};
use crate::search::search;
use crate::sideways::Sheet;
use crate::used::Used;

/// How many cells there are before the grid has said which it needs
const FIRST: usize = 120;

/// The colors of skin, as they are in menus
const TONES: [&str; 6] = [
    tr_later!("Yellow"),
    tr_later!("skin tone", "Light"),
    tr_later!("Medium Light"),
    tr_later!("skin tone", "Medium"),
    tr_later!("Medium Dark"),
    tr_later!("skin tone", "Dark"),
];

/// What an app says
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Settings {
    pub category: Option<String>,
    pub text: String,
    pub size: Option<u32>,
    pub is_draggable: bool,
    /// Whether the app wants to hear that someone shares one
    pub is_shared: bool,
    /// Whether a single click is enough to choose one
    pub is_quick: bool,
    /// Categories next to each other
    pub sideways: Option<String>,
    pub autofocus: Option<Prop>,
    /// For the view around it, as they are
    pub outside: Vec<Prop>,
    /// Paddings, which scroll with the characters
    pub inside: String,
}

impl Settings {
    pub fn parse(props: &[Prop]) -> Self {
        let names = ["width", "height"];
        let outside = props.iter().filter(|p| names.contains(&p.key())).cloned();
        let class = get(props, "class").unwrap_or("w-full h-full");
        let paddings = ["p-", "px-", "py-", "pt-", "pr-", "pb-", "pl-", "ps-", "pe-"];
        let (inside, around): (Vec<&str>, Vec<&str>) = class
            .split_whitespace()
            .partition(|c| paddings.iter().any(|p| c.starts_with(p)));
        let class = val("class", format!("relative flex-col {}", around.join(" ")));
        let size = get(props, "size").and_then(|s| s.parse().ok());
        Self {
            category: get(props, "category").map(str::to_owned),
            text: get(props, "text").unwrap_or_default().to_owned(),
            size: size.map(|s: u32| s.clamp(24, 160)),
            is_draggable: true,
            is_shared: has(props, "can-share"),
            is_quick: has(props, "picks"),
            sideways: get(props, "sideways")
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
            autofocus: props.iter().find(|p| p.key() == "autofocus").cloned(),
            outside: outside.chain([class]).collect(),
            inside: inside.join(" "),
        }
    }
}

/// What others have to do, or be told
#[derive(Debug, PartialEq)]
pub enum Told {
    Selected,
    Opened,
    /// Other characters are shown.
    Shown,
    /// Someone wants a menu, at a point or an object.
    Menu(Vec<Prop>),
    Drag(String),
    Copy(String),
    /// A click, and whether there will be more
    Chosen {
        goes_on: bool,
    },
    /// The pointer is on it.
    Over(Item),
}

pub struct View {
    /// What the IDs of its parts begin with
    pub prefix: String,
    settings: Settings,
    pub category: String,
    pub text: String,
    pub items: Vec<Item>,
    pub selected: Option<usize>,
    /// What the menu is about
    pub asked: Option<Item>,
    /// While there are several categories next to each other. What was searched for is in a grid.
    sheet: Option<Sheet>,
    /// Cells that the grid wants, without the last
    range: (usize, usize),
    /// What is in the cells that there are
    cells: BTreeMap<usize, Look>,
    /// A click chooses, and the keys are somewhere else.
    is_picker: bool,
}

impl View {
    pub fn new(prefix: String, settings: Settings, is_picker: bool, used: &Used) -> Self {
        let category = settings.category.clone().unwrap_or(SMILEYS.to_owned());
        let mut view = Self {
            prefix,
            category,
            text: settings.text.clone(),
            settings,
            items: Vec::new(),
            selected: None,
            asked: None,
            sheet: None,
            range: (0, FIRST),
            cells: BTreeMap::new(),
            is_picker,
        };
        view.load(used);
        view
    }

    fn id(&self, part: &str) -> String {
        format!("{}-{part}", self.prefix)
    }

    fn size(&self) -> u32 {
        self.settings.size.unwrap_or(48)
    }

    pub fn current(&self) -> Option<Item> {
        self.items.get(self.selected?).copied()
    }

    /// Find out what is in it. What is found is there to be chosen.
    fn load(&mut self, used: &Used) {
        let is_search = !self.text.trim().is_empty();
        let list = self.settings.sideways.as_ref().filter(|_| !is_search);
        if let Some(list) = list {
            let old = self.sheet.take();
            let (mut sheet, items) = Sheet::new(list, f64::from(self.size()), used);
            if let Some(old) = old {
                sheet.take_view(&old);
            }
            self.range = sheet.range();
            (self.items, self.sheet, self.selected) = (items, Some(sheet), None);
            return;
        }
        self.sheet = None;
        self.items = match is_search {
            true => search(&self.text),
            false => categories::items(&self.category, used),
        };
        let has_first = (is_search || self.is_picker) && !self.items.is_empty();
        self.selected = has_first.then_some(0);
        // As many as before: the grid only says it again if it needs others.
        self.range = (0, FIRST.max(self.range.1 - self.range.0));
    }

    /// The app says something else. Returns whether other characters are shown. What people did in between
    /// stays, unless it is about that.
    pub fn set(&mut self, settings: Settings, used: &Used) -> bool {
        let old = std::mem::replace(&mut self.settings, settings);
        let has_other_text = old.text != self.settings.text;
        let has_other_category = old.category != self.settings.category;
        if has_other_text {
            self.text.clone_from(&self.settings.text);
        }
        if let Some(category) = self
            .settings
            .category
            .as_ref()
            .filter(|_| has_other_category)
        {
            self.category.clone_from(category);
        }
        let has_other_sheet = old.sideways != self.settings.sideways;
        if has_other_text || has_other_sheet || has_other_category && self.sheet.is_none() {
            self.load(used);
        }
        has_other_text || has_other_category
    }

    /// Show something else, as whoever has the view wants to.
    pub fn show(&mut self, category: Option<&str>, text: &str, used: &Used, page: &mut Page) {
        if let Some(category) = category {
            category.clone_into(&mut self.category);
        }
        text.clone_into(&mut self.text);
        if self.sheet.is_none() || !text.trim().is_empty() {
            self.load(used);
        }
        self.update(used, page);
        self.scroll(page);
    }

    /// Go to where a character is.
    pub fn reveal(&mut self, item: Item, used: &Used, page: &mut Page) -> bool {
        let is_other = !self.items.contains(&item);
        if is_other {
            let category = match item {
                Item::Char(code) => categories::block_of(code),
                Item::Emoji(_) => categories::group_of(item),
            };
            let Some(category) = category else {
                return false;
            };
            self.show(Some(&category), "", used, page);
        }
        self.selected = self.items.iter().position(|i| *i == item);
        self.scroll(page);
        is_other
    }

    /// Have the grid mark what is selected, and scroll there, or to the start.
    pub fn scroll(&self, page: &mut Page) {
        if let Some(sheet) = &self.sheet {
            if let Some(x) = sheet.place_of(&self.category) {
                let to = [val("x", format!("{x:.0}"))];
                page.message("scroll-to", &self.id("sheet"), &to);
            }
            return;
        }
        let grid = self.id("grid");
        let selected = self.selected.map_or(String::new(), |s| s.to_string());
        page.message("select", &grid, &[val("selected", selected)]);
        if self.selected.is_none() && !self.items.is_empty() {
            page.message("reveal", &grid, &[val("index", "0")]);
        }
    }

    // What it looks like

    fn grid(&self) -> Vec<Prop> {
        let size = self.size().to_string();
        let mut props = vec![
            val("count", self.items.len().to_string()),
            val("item-width", &*size),
            val("item-height", &*size),
            val(
                "class",
                format!("w-full flex-1 min-h-0 {}", self.settings.inside),
            ),
        ];
        flag_if(&mut props, "draggable", self.settings.is_draggable);
        if !self.is_picker && !self.settings.is_quick {
            props.push(val("tap", "open"));
        }
        props.extend(self.settings.autofocus.clone());
        props
    }

    /// All of it
    pub fn draw(&mut self, used: &Used, page: &mut Page) {
        let mut root = self.settings.outside.clone();
        root.push(val("events", "keydown"));
        self.cells.clear();
        if self.sheet.is_some() {
            return self.draw_sheet(&root, used, page);
        }
        page.put_with("view", &self.id("root"), &root, |page| {
            page.put_with("grid-view", &self.id("grid"), &self.grid(), |page| {
                self.draw_cells(used, page);
            });
            page.put_with("view", &self.id("empty"), &self.empty(), |page| {
                let class = "text-sm text-fg-muted text-center";
                page.text(&self.id("note"), self.note(), class);
            });
        });
    }

    fn draw_sheet(&mut self, root: &[Prop], used: &Used, page: &mut Page) {
        let Some(sheet) = self.sheet.clone() else {
            return;
        };
        page.put_with("view", &self.id("root"), root, |page| {
            let props = [
                val("class", "w-full flex-1 min-h-0 flex-row overflow-x-scroll"),
                val("events", "scroll,resize"),
            ];
            page.put_with("view", &self.id("sheet"), &props, |page| {
                page.put_with("view", &self.id("all"), &sheet.content(), |page| {
                    sheet.draw_titles(&self.prefix, page);
                    self.draw_cells(used, page);
                });
            });
        });
    }

    fn sheet_event(
        &mut self,
        kind: &str,
        props: &[Prop],
        used: &Used,
        page: &mut Page,
        told: &mut Vec<Told>,
    ) -> bool {
        let Some(sheet) = &mut self.sheet else {
            return false;
        };
        let number = |name| get(props, name)?.parse::<f64>().ok();
        match kind {
            "resize" => {
                let (width, height) = (number("width"), number("height"));
                let is_other = sheet.resize(width.unwrap_or(0.0), height.unwrap_or(0.0));
                if is_other {
                    page.patch_with("view", &format!("{}-all", self.prefix), |page| {
                        sheet.draw_titles(&self.prefix, page);
                    });
                    page.patch("view", &format!("{}-all", self.prefix), &sheet.content());
                    self.cells.clear();
                }
                self.range = sheet.range();
                self.update_cells(used, page);
                if is_other {
                    self.scroll(page);
                }
            }
            "scroll" => {
                let Some(x) = number("scroll-x") else {
                    return false;
                };
                let is_other = sheet.scrolled(x);
                let range = sheet.range();
                if is_other {
                    sheet.category().clone_into(&mut self.category);
                    told.push(Told::Shown);
                }
                if range != self.range {
                    self.range = range;
                    self.update_cells(used, page);
                }
            }
            _ => return false,
        }
        true
    }

    fn note(&self) -> &'static str {
        match () {
            () if !self.text.trim().is_empty() => tr!("No results"),
            () if self.category == FAVORITES => tr!("Your favorites appear here"),
            () => tr!("Characters you use appear here"),
        }
    }

    /// The view that says that there is nothing
    fn empty(&self) -> [Prop; 1] {
        let look = match self.items.is_empty() {
            true => "flex-row",
            false => "hidden",
        };
        let place = "absolute inset-0 items-center justify-center p-4 pointer-events-none";
        [val("class", format!("{look} {place}"))]
    }

    fn draw_cells(&mut self, used: &Used, page: &mut Page) {
        let end = self.range.1.min(self.items.len());
        let range = self.range.0.min(end)..end;
        for index in range {
            let look = details::look(self.items[index], used.tone);
            if self.cells.get(&index) != Some(&look) {
                self.draw_cell(index, &look, page);
                self.cells.insert(index, look);
            }
        }
    }

    fn draw_cell(&self, index: usize, look: &Look, page: &mut Page) {
        let item = [val("index", index.to_string())];
        let events = match self.is_picker || self.settings.is_quick {
            true => "pointerdown,click,pointerenter",
            false => "pointerdown",
        };
        let cell = [
            val(
                "class",
                "w-full h-full flex-row items-center justify-center",
            ),
            val("events", events),
        ];
        let size = f64::from(self.size());
        if let Some(sheet) = &self.sheet {
            let place = sheet.cell(index);
            let props = [
                val(
                    "class",
                    format!("{place} flex-row items-center justify-center"),
                ),
                val("events", events),
            ];
            page.put_with("view", &self.id(&format!("c{index}")), &props, |page| {
                draw_look(&self.id(&format!("t{index}")), look, size * 0.7, page);
            });
            return;
        }
        page.put_with("list-item", &self.id(&format!("i{index}")), &item, |page| {
            page.put_with("view", &self.id(&format!("c{index}")), &cell, |page| {
                draw_look(&self.id(&format!("t{index}")), look, size * 0.6, page);
            });
        });
    }

    /// Change what is there to what it should be.
    pub fn update(&mut self, used: &Used, page: &mut Page) {
        if self.sheet.is_some() {
            return self.update_cells(used, page);
        }
        page.patch("grid-view", &self.id("grid"), &self.grid());
        self.update_cells(used, page);
        page.patch("view", &self.id("empty"), &self.empty());
        let note = [val("content", self.note())];
        page.patch("text", &self.id("note"), &note);
    }

    pub fn has_favorites(&self) -> bool {
        self.category == FAVORITES && self.text.trim().is_empty()
    }

    /// People like something else, or another color.
    pub fn refresh(&mut self, used: &Used, page: &mut Page) {
        if self.has_favorites() {
            let selected = self.selected;
            self.load(used);
            self.selected = selected.filter(|s| *s < self.items.len());
        }
        self.update(used, page);
    }

    fn update_cells(&mut self, used: &Used, page: &mut Page) {
        let end = self.range.1.min(self.items.len());
        let mut cells = std::mem::take(&mut self.cells);
        let (kind, name) = match self.sheet {
            Some(_) => ("view", "c"),
            None => ("list-item", "i"),
        };
        cells.retain(|index, old| {
            // One with a frame has something else in it, which would stay.
            let had_frame = matches!(old, Look::Label(_));
            let stays = (self.range.0..end).contains(index)
                && !(had_frame && details::look(self.items[*index], used.tone) != *old);
            if !stays {
                page.remove(kind, &self.id(&format!("{name}{index}")));
            }
            stays
        });
        self.cells = cells;
        let mut inside = Page::new(());
        self.draw_cells(used, &mut inside);
        if !inside.commands.is_empty() {
            let (kind, name) = match self.sheet {
                Some(_) => ("view", "all"),
                None => ("grid-view", "grid"),
            };
            page.patch_with(kind, &self.id(name), |page| {
                page.commands.extend(inside.commands);
            });
        }
    }

    /// The menu of a character
    pub fn draw_menu(&self, item: Item, at: &[Prop], used: &Used, page: &mut Page) {
        let text = DATA.text(item, used.tone);
        let entry = |page: &mut Page, name: &str, props: &[Prop]| {
            page.put("menu-item", &self.id(&format!("do-{name}")), props);
        };
        page.put_with("popup", &self.id("menu"), at, |page| {
            entry(
                page,
                "copy",
                &[val("label", tr!("Copy")), val("shortcut", "Ctrl+C")],
            );
            let label = match used.is_favorite(&text) {
                true => tr!("Remove from Favorites"),
                false => tr!("Add to Favorites"),
            };
            entry(page, "favor", &[val("label", label)]);
            if self.settings.is_shared {
                let mut props = vec![val("label", tr_now!(byo_kit::share::LABEL))];
                flag_if(&mut props, "disabled", text.is_empty());
                entry(page, "share", &props);
            }
            if DATA.has_tones(item) {
                let more = [val("label", tr!("Skin Tone"))];
                page.put_with("menu-item", &self.id("do-tones"), &more, |page| {
                    for (i, label) in TONES.iter().enumerate() {
                        let mut props = vec![val("label", tr_now!(label)), val("type", "radio")];
                        flag_if(&mut props, "checked", used.tone == i);
                        entry(page, &format!("tone{i}"), &props);
                    }
                });
            }
            if !self.is_picker {
                let mut props = vec![val("label", tr!("Show in Block"))];
                flag_if(&mut props, "disabled", self.is_at_home(item));
                entry(page, "reveal", &props);
            }
        });
    }

    /// Whether the characters around it are those of its block or group
    fn is_at_home(&self, item: Item) -> bool {
        let home = match item {
            Item::Char(code) => categories::block_of(code),
            Item::Emoji(_) => categories::group_of(item),
        };
        self.text.trim().is_empty() && home.is_some_and(|h| h == self.category)
    }

    // What people do

    /// Something in it. Returns whether it was handled.
    pub fn event(
        &mut self,
        kind: &str,
        part: &str,
        props: &[Prop],
        used: &Used,
        page: &mut Page,
        told: &mut Vec<Told>,
    ) -> bool {
        let number = |name| get(props, name)?.parse::<usize>().ok();
        let seat = || get(props, "seat").unwrap_or_default().to_owned();
        match (part, kind) {
            ("grid", "range") => {
                let (Some(first), Some(last)) = (number("first"), number("last")) else {
                    return false;
                };
                self.range = (first, last.max(first).saturating_add(1));
                self.update_cells(used, page);
            }
            ("grid", "select") => {
                let selected = number("selected").filter(|i| *i < self.items.len());
                self.selected = selected;
                told.push(Told::Selected);
            }
            ("grid", "open") => {
                self.selected = number("index").filter(|i| *i < self.items.len());
                told.push(Told::Opened);
            }
            ("grid", "dragstart") => {
                self.asked = number("index").and_then(|i| self.items.get(i)).copied();
                told.push(Told::Drag(seat()));
            }
            ("sheet", _) => return self.sheet_event(kind, props, used, page, told),
            ("root", "keydown") => return self.key(props, told),
            _ => {
                let index = part.strip_prefix('c').and_then(|i| i.parse::<usize>().ok());
                let Some(item) = index.and_then(|i| self.items.get(i)).copied() else {
                    return false;
                };
                return self.cell_event(kind, index, item, props, told);
            }
        }
        true
    }

    fn cell_event(
        &mut self,
        kind: &str,
        index: Option<usize>,
        item: Item,
        props: &[Prop],
        told: &mut Vec<Told>,
    ) -> bool {
        match kind {
            "pointerdown" if get(props, "button") == Some("2") => {
                self.asked = Some(item);
                let point = |name, from| Some(val(name, get(props, from)?));
                let place = [point("x", "client-x"), point("y", "client-y")];
                let seat = get(props, "seat").map(|s| val("seat", s));
                told.push(Told::Menu(
                    place.into_iter().chain([seat]).flatten().collect(),
                ));
            }
            "click" => {
                self.selected = index;
                told.push(Told::Chosen {
                    goes_on: has(props, "mod-shift"),
                });
            }
            "pointerenter" => told.push(Told::Over(item)),
            // The grid selects it.
            _ => return false,
        }
        true
    }

    fn key(&mut self, props: &[Prop], told: &mut Vec<Told>) -> bool {
        let Some((index, item)) = self.selected.zip(self.current()) else {
            return false;
        };
        let is_other = has(props, "mod-shift") || has(props, "mod-alt");
        let has_ctrl = has(props, "mod-ctrl") || has(props, "mod-meta");
        let seat = get(props, "seat").unwrap_or_default();
        match get(props, "key").unwrap_or_default() {
            "c" | "C" if has_ctrl && !is_other => told.push(Told::Copy(seat.to_owned())),
            "ContextMenu" => {
                self.asked = Some(item);
                let at = val("at", self.id(&format!("c{index}")));
                told.push(Told::Menu(vec![at, val("seat", seat)]));
            }
            _ => return false,
        }
        true
    }

    /// Move what is selected, in a grid that has so many columns and rows. For keys that the grid doesn't get
    /// itself.
    pub fn go(&mut self, key: &str, columns: usize, rows: usize, page: &mut Page) -> bool {
        let Some(last) = self.items.len().checked_sub(1) else {
            return false;
        };
        let at = self.selected.unwrap_or(0);
        let to = match key {
            "ArrowLeft" => at.saturating_sub(1),
            "ArrowRight" => at + 1,
            "ArrowUp" => at.checked_sub(columns).unwrap_or(at),
            // From the row before the last, which may not be full
            "ArrowDown" if at / columns < last / columns => at + columns,
            "ArrowDown" => at,
            "PageUp" => at.checked_sub(columns * rows).unwrap_or(at % columns),
            "PageDown" => at + columns * rows,
            _ => return false,
        };
        // Without one, it begins at the start.
        self.selected = Some(self.selected.map_or(0, |_| to.min(last)));
        self.scroll(page);
        true
    }

    /// What events say about what is selected
    pub fn about(&self, used: &Used) -> Vec<Prop> {
        let Some(item) = self.current() else {
            return Vec::new();
        };
        let text = DATA.text(item, used.tone);
        let code = match item {
            Item::Char(code) => format!("{code:X}"),
            Item::Emoji(_) => codes(&text),
        };
        vec![
            val("code", code),
            val("text", text),
            val("name", details::title(item)),
        ]
    }

    /// What `!navigate` says
    pub fn place(&self) -> Vec<Prop> {
        let category = self.sheet.as_ref().map_or(&*self.category, Sheet::category);
        let label = categories::find(category).map(|c| c.label);
        let mut props = vec![
            val("category", category),
            val("name", label.unwrap_or_default()),
            val("count", self.items.len().to_string()),
        ];
        if !self.text.trim().is_empty() {
            props.push(flag("found"));
        }
        props
    }
}

/// A character, or what stands for it, with a font as large as `size`
fn draw_look(id: &str, look: &Look, size: f64, page: &mut Page) {
    match look {
        Look::Text(text) => {
            // A letter on its side isn't easy to find.
            let writing = byo_kit::mirror::writing_of(text);
            let class =
                format!("text-[{size:.0}px] leading-none text-fg whitespace-nowrap {writing}");
            page.text(id, text, &class);
        }
        Look::Label(label) => {
            let class = "px-1 py-0.5 rounded border border-dashed border-line";
            page.view(&format!("{id}-box"), class, |page| {
                let size = (size * 0.36).max(8.0);
                let class = format!("text-[{size:.0}px] font-mono text-fg-faint whitespace-nowrap");
                page.text(id, label, &class);
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(category: &str, text: &str) -> View {
        let settings = Settings {
            category: Some(category.to_owned()),
            text: text.to_owned(),
            ..Settings::default()
        };
        View::new("v1".to_owned(), settings, true, &Used::default())
    }

    #[test]
    fn arrows_go_through_the_grid() {
        // 112 arrows, in rows of ten
        let mut view = view("block-2190", "");
        assert_eq!(view.items.len(), 112);
        let mut go = |key: &str| {
            view.go(key, 10, 5, &mut Page::new(()));
            view.selected.unwrap()
        };
        assert_eq!(go("ArrowUp"), 0);
        assert_eq!(go("ArrowRight"), 1);
        assert_eq!(go("ArrowDown"), 11);
        assert_eq!(go("PageDown"), 61);
        assert_eq!(go("PageDown"), 111);
        assert_eq!(go("ArrowRight"), 111);
        assert_eq!(go("ArrowDown"), 111);
        assert_eq!(go("ArrowUp"), 101);
        assert_eq!(go("ArrowUp"), 91);
        assert_eq!(go("ArrowLeft"), 90);
        for _ in 0..3 {
            go("PageUp");
        }
        assert_eq!(go("PageUp"), 0);
    }

    #[test]
    fn a_short_last_row() {
        let mut view = view("block-2190", "");
        view.selected = Some(108);
        view.go("ArrowDown", 10, 5, &mut Page::new(()));
        assert_eq!(view.selected, Some(111));
    }

    #[test]
    fn it_goes_to_where_something_is() {
        let used = Used::default();
        let mut view = view(SMILEYS, "arrow");
        let mut page = Page::new(());
        assert!(view.reveal(Item::Char(0x20ac), &used, &mut page));
        assert_eq!(
            (view.category.as_str(), view.text.as_str()),
            ("block-20A0", "")
        );
        assert_eq!(view.current(), Some(Item::Char(0x20ac)));
        assert!(!view.reveal(Item::Char(0x20ad), &used, &mut page));
    }
}
