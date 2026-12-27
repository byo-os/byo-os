//! `font-well`, `font-dialog` and `font-view`, with which people choose a font. Each app has one panel for that, whichever
//! of its fonts it is about, as with colors in `byo-pickers`.

use std::collections::HashMap;
use std::sync::Arc;

use byo::Prop;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::{Page, Part, Parts};
use byo_kit::props::{get, has, number};

use crate::choice::{Choice, Limits, label, put_family};
use crate::chooser::{Chooser, Known, Told};
use crate::library::Library;
use crate::saved::Saved;
use crate::windows::{PANEL, Windows, beside};

pub const TYPES: [&str; 3] = ["font-well", "font-dialog", "font-view"];

const HANDLED: [&str; 3] = ["font-well?focus", "font-well?open", "font-view?focus"];

/// Only there to know how large the screen is
const SCREEN: &str = "font-screen";

/// What it has inside, and the space around that
const WIDTH: f64 = 276.0;
const AROUND: f64 = 12.0;

/// The part of the panel with the button to close it
const BAR: f64 = 36.0;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Well,
    /// It has the panel, until something else gets that.
    Dialog,
    /// A sheet that waits until someone has chosen
    Modal,
    View,
}

/// Something that an app has made. Its parts are called `f`, its number, a dash and a name.
struct Object {
    number: u64,
    kind: Kind,
    props: Vec<Prop>,
    /// What the app has said last. It only counts if it is something else.
    given: Choice,
    chooser: Chooser,
    frame: Frame,
    is_hovered: bool,
    /// How high the content of a sheet really is
    height: Option<f64>,
}

/// The panel of an app
struct Panel {
    number: u64,
    /// The object that it is about
    owner: String,
    chooser: Chooser,
    frame: Frame,
    /// Its left and top, once it is open
    at: Option<(f64, f64)>,
    /// Where people have moved it to
    moved: Option<(f64, f64)>,
    height: Option<f64>,
}

/// An object with parts, of which only those are sent that have changed
struct Frame {
    kind: &'static str,
    id: String,
    props: Vec<Prop>,
    parts: Parts,
}

type Look = (Vec<Prop>, Vec<Part>);

impl Frame {
    fn new(kind: &'static str, id: String) -> Self {
        Self {
            kind,
            id,
            props: Vec::new(),
            parts: Parts::default(),
        }
    }

    /// All of it, for those who haven't seen anything of it
    fn whole(&mut self, (props, parts): Look) -> Vec<u8> {
        self.parts.clear();
        // Remember what was sent.
        self.parts
            .update_in(self.kind, &self.id, parts.clone(), &mut Page::new(()));
        let mut page = Page::new(());
        page.put_with(self.kind, &self.id, &props, |page| {
            parts.into_iter().for_each(|part| part.draw(page));
        });
        self.props = props;
        page.commands
    }

    fn update(&mut self, (props, parts): Look, page: &mut Page) {
        if props != self.props {
            page.put(self.kind, &self.id, &props);
            self.props = props;
        }
        self.parts.update_in(self.kind, &self.id, parts, page);
    }
}

fn client(id: &str) -> &str {
    id.split_once(':').map_or("", |(client, _)| client)
}

fn local(id: &str) -> &str {
    id.split_once(':').map_or(id, |(_, local)| local)
}

/// An ID that an app has written in a prop of an object. Without a client, it is one of its own.
fn whole(id: &str, object: &str) -> String {
    match (id.contains(':'), object.split_once(':')) {
        (false, Some((client, _))) => format!("{client}:{id}"),
        _ => id.to_owned(),
    }
}

/// What is in a window. It says how high it really is, as texts can be larger.
fn column(id: &str, class: &str, parts: Vec<Part>, page: &mut Page) {
    let class = format!("w-full shrink-0 flex-col gap-2 px-[{AROUND}px] pb-[{AROUND}px] {class}");
    let props = [val("class", class), val("events", "resize")];
    page.put_with("view", id, &props, |page| {
        parts.into_iter().for_each(|part| part.draw(page));
    });
}

impl Object {
    fn new(number: u64, kind: Kind) -> Self {
        let frame = match kind {
            Kind::Modal => Frame::new("app-window", format!("f{number}-window")),
            _ => Frame::new("view", format!("f{number}-root")),
        };
        Self {
            number,
            kind,
            props: Vec::new(),
            given: Choice::default(),
            chooser: Chooser::new(number),
            frame,
            is_hovered: false,
            height: None,
        }
    }

    fn id(&self, part: &str) -> String {
        format!("f{}-{part}", self.number)
    }

    fn is_disabled(&self) -> bool {
        has(&self.props, "disabled")
    }

    fn get(&self, name: &str) -> &str {
        get(&self.props, name).unwrap_or_default()
    }

    /// What the panel or the sheet is called
    fn title(&self) -> String {
        let title = match self.kind {
            Kind::Well => get(&self.props, "label"),
            _ => get(&self.props, "title"),
        };
        title.unwrap_or("Fonts").to_owned()
    }

    fn draw(&self, known: &Known, is_active: bool) -> Look {
        match self.kind {
            Kind::Well => self.draw_well(is_active),
            Kind::View => self.draw_view(known),
            Kind::Modal => self.draw_sheet(known),
            Kind::Dialog => (Vec::new(), Vec::new()),
        }
    }

    fn draw_view(&self, known: &Known) -> Look {
        let class = format!("w-[{WIDTH}px] flex-col gap-2 {}", self.get("class"));
        let parts = self.chooser.draw(known, "h-[218px] grow shrink min-h-24");
        (vec![val("class", class)], parts)
    }

    /// The family in its own font, and the size
    fn draw_well(&self, is_active: bool) -> Look {
        let is_disabled = self.is_disabled();
        let is_bubble = self.get("variant") == "bubble";
        let look = match (is_bubble, is_disabled, is_active, self.is_hovered) {
            (false, true, ..) => "border-control-line bg-control opacity-50",
            (false, _, true, _) => "border-accent bg-control-pressed ring-2 ring-accent",
            (false, _, _, true) => {
                "border-control-hover-line bg-control-hover relief-[0.1] shadow-sm"
            }
            (false, ..) => "border-control-line bg-control relief-[0.1] shadow-sm",
            (true, true, ..) => "border border-line/60 opacity-50",
            (true, _, true, _) => {
                "bg-control-hover/60 bubble mirror-160 film-60 ring-2 ring-accent"
            }
            (true, _, _, true) => "bg-control-hover/60 bubble mirror-160 film-60",
            // On top of a picture or a map
            (true, ..) if has(&self.props, "solid") => {
                "bg-raised/90 shadow-md bubble mirror-160 film-60"
            }
            (true, ..) => "bg-control/50 bubble mirror-160 film-60",
        };
        let shape = match is_bubble {
            true => "h-8 px-3.5 rounded-full",
            false => "h-control px-field rounded-control border",
        };
        let class = format!(
            "flex-row items-center gap-2 shrink-0 overflow-clip transition-colors duration-150 \
             {shape} {look} {}",
            self.get("class")
        );
        let choice = &self.chooser.choice;
        let limits = &self.chooser.limits;
        let family = label(&choice.family, limits);
        let label = get(&self.props, "label").unwrap_or("Font");
        let mut props = vec![
            val("class", class),
            val("label", format!("{label}: {family}")),
        ];
        if !is_disabled {
            props.extend([
                val("events", "click,keydown,pointerenter,pointerleave"),
                val("cursor", "pointer"),
                flag("focusable"),
            ]);
        }
        let mut name = vec![val("content", family)];
        let class = "flex-1 min-w-0 text-sm leading-tight text-fg truncate";
        put_family(&mut name, class, &choice.family, limits);
        if limits.has("style") {
            name.extend(choice.look.props());
        }
        let mut parts = vec![Part::new("text", self.id("root-name"), |id, page| {
            page.put("text", id, &name);
        })];
        if limits.has("size") {
            let size = choice.size.to_string();
            parts.push(Part::new("text", self.id("root-size"), |id, page| {
                page.text(id, &size, "shrink-0 text-sm text-fg-muted");
            }));
        }
        (props, parts)
    }

    fn draw_sheet(&self, known: &Known) -> Look {
        // The buttons and what is above it, too
        let usual = self.chooser.height() + 24.0 + 2.0 * AROUND;
        let mut props = vec![
            val("title", self.title()),
            val("width", (WIDTH + 2.0 * AROUND).to_string()),
            val("height", self.height.unwrap_or(usual).to_string()),
            flag("fixed"),
        ];
        let parent = get(&self.props, "parent");
        if let Some(parent) = parent {
            props.extend([val("parent", parent), flag("modal"), flag("sheet")]);
        }
        let mut parts = self.chooser.draw(known, "h-[218px] shrink-0");
        parts.push(Part::new("view", self.id("buttons"), |id, page| {
            let class = "w-full shrink-0 flex-row justify-end gap-2";
            page.view(id, class, |page| {
                page.put("button", &self.id("cancel"), &[val("label", "Cancel")]);
                let props = [val("label", "Choose"), val("variant", "primary")];
                page.put("button", &self.id("choose"), &props);
            });
        }));
        let corners = match parent {
            Some(_) => "rounded-concentric",
            None => "rounded-b-concentric",
        };
        let body = Part::new("view", self.id("body"), |id, page| {
            let class = format!("w-full h-full flex-col bg-surface overflow-clip {corners}");
            let props = [
                val("class", class),
                val("events", "keydown"),
                flag("focusable"),
            ];
            page.put_with("view", id, &props, |page| {
                column(&self.id("column"), "pt-3", parts, page);
            });
        });
        (props, vec![body])
    }
}

impl Panel {
    fn new(number: u64, owner: &str) -> Self {
        let mut chooser = Chooser::new(number);
        chooser.has_bar = true;
        Self {
            number,
            owner: owner.to_owned(),
            chooser,
            frame: Frame::new("app-window", format!("f{number}{PANEL}")),
            at: None,
            moved: None,
            height: None,
        }
    }

    fn id(&self, part: &str) -> String {
        format!("f{}-{part}", self.number)
    }

    fn size(&self) -> (f64, f64) {
        // There is no gap after the last one, but space.
        let usual = self.chooser.height() + AROUND;
        (WIDTH + 2.0 * AROUND, BAR + self.height.unwrap_or(usual))
    }

    fn draw(&self, title: &str, window: Option<&str>, at: (f64, f64), known: &Known) -> Look {
        let (width, height) = self.size();
        let mut props = vec![
            val("title", title),
            val("app-id", crate::APP),
            val("width", width.to_string()),
            val("height", height.to_string()),
            val("x", format!("{:.0}", at.0)),
            val("y", format!("{:.0}", at.1)),
            val("decorations", "overlay"),
            val("bar-height", BAR.to_string()),
            val("buttons", "close"),
            flag("fixed"),
            flag("unlisted"),
        ];
        props.extend(window.map(|w| val("parent", w)));
        let kinds = self.chooser.categories(known);
        let parts = self.chooser.draw(known, "h-[218px] shrink-0");
        let body = Part::new("view", self.id("body"), |id, page| {
            let class = "w-full h-full flex-col rounded-concentric overflow-clip bg-surface";
            let props = [
                val("class", class),
                val("events", "keydown"),
                flag("focusable"),
            ];
            page.put_with("view", id, &props, |page| {
                let class = format!(
                    "w-full h-[{BAR}px] shrink-0 flex-row items-center justify-end px-safe-top-or-3"
                );
                page.view(&self.id("bar"), &class, |page| {
                    if let Some(kinds) = kinds {
                        kinds.draw(page);
                    }
                });
                column(&self.id("column"), "", parts, page);
            });
        });
        (props, vec![body])
    }
}

pub struct Pickers {
    out: SharedOut,
    pub known: Known,
    objects: HashMap<String, Object>,
    /// By the app that has it
    panels: HashMap<String, Panel>,
    windows: Windows,
    screen: (f64, f64),
    next: u64,
    requests: u64,
    /// The panels that wait to know where their window is
    asked: HashMap<u64, String>,
    sequences: HashMap<&'static str, u64>,
}

/// What something with a number is
enum Place {
    Object(String),
    Panel(String),
}

impl Pickers {
    pub fn new(out: SharedOut) -> Self {
        Self {
            out,
            known: Known::default(),
            objects: HashMap::new(),
            panels: HashMap::new(),
            windows: Windows::default(),
            screen: (1280.0, 800.0),
            next: 0,
            requests: 0,
            asked: HashMap::new(),
            sequences: HashMap::new(),
        }
    }

    pub fn start(&mut self, saved: Saved) {
        self.known.saved = saved;
        self.out.batch(|em| {
            em.claim_many(&TYPES)?;
            em.handle_many(&HANDLED)?;
            em.observe_many(&["window-info", "theme"])
        });
        let class = "absolute left-0 top-0 w-full h-full pointer-events-none";
        let screen = [
            val("order", "-1000"),
            val("class", class),
            val("events", "resize"),
        ];
        self.page(|page| page.put("view", SCREEN, &screen));
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        let mut page = Page::new(());
        f(&mut page);
        page.send(&self.out);
    }

    fn emit(&mut self, kind: &'static str, object: &str, props: &[Prop]) {
        let next = self.sequences.entry(kind).or_default();
        let seq = *next;
        *next += 1;
        self.out.batch(|em| em.event(kind, seq, object, props));
    }

    // -- what they look like ----------------------------------------------------------------------

    /// Whether the panel is about this object.
    fn has_panel(&self, object: &str) -> bool {
        let panel = self.panels.get(client(object));
        panel.is_some_and(|p| p.owner == object)
    }

    fn redraw(&mut self, object: &str) {
        let is_active = self.has_panel(object);
        let Some(this) = self.objects.get_mut(object) else {
            return;
        };
        if this.kind == Kind::Dialog {
            return;
        }
        let look = this.draw(&self.known, is_active);
        let mut page = Page::new(());
        this.frame.update(look, &mut page);
        this.chooser.reveal(&self.known, &mut page);
        page.send(&self.out);
    }

    fn redraw_panel(&mut self, app: &str) {
        let Some(panel) = self.panels.get_mut(app) else {
            return;
        };
        let (Some(at), Some(owner)) = (panel.at, self.objects.get(&panel.owner)) else {
            return;
        };
        // A dialog can say which window it is about.
        let parent = match owner.kind {
            Kind::Dialog => get(&owner.props, "parent").map(|p| whole(p, &panel.owner)),
            _ => None,
        };
        let window = parent.or_else(|| self.windows.of(&panel.owner).map(str::to_owned));
        let look = panel.draw(&owner.title(), window.as_deref(), at, &self.known);
        let mut page = Page::new(());
        panel.frame.update(look, &mut page);
        panel.chooser.reveal(&self.known, &mut page);
        page.send(&self.out);
    }

    fn redraw_all(&mut self) {
        for object in self.objects.keys().cloned().collect::<Vec<_>>() {
            self.redraw(&object);
        }
        for app in self.panels.keys().cloned().collect::<Vec<_>>() {
            self.redraw_panel(&app);
        }
    }

    /// Other fonts are there, or people have used others.
    fn refresh(&mut self) {
        let choosers = self.objects.values_mut().map(|o| &mut o.chooser);
        let choosers = choosers.chain(self.panels.values_mut().map(|p| &mut p.chooser));
        for chooser in choosers {
            chooser.refresh(&self.known);
        }
        self.redraw_all();
    }

    pub fn set_library(&mut self, library: Arc<Library>) {
        self.known.library = library;
        self.refresh();
    }

    // -- the panel --------------------------------------------------------------------------------

    /// An object gets the panel of its app, which comes up if it isn't there yet.
    fn own(&mut self, object: &str) {
        let app = client(object).to_owned();
        match self.panels.get_mut(&app) {
            Some(panel) if panel.owner == object => return,
            Some(panel) => {
                let has_noted = panel.chooser.settle(&mut self.known);
                let old = std::mem::replace(&mut panel.owner, object.to_owned());
                self.let_go(&old);
                if has_noted {
                    self.refresh();
                }
            }
            None => {
                self.next += 1;
                self.panels
                    .insert(app.clone(), Panel::new(self.next, object));
            }
        }
        self.fill(object);
        self.redraw(object);
        if self.panels.get(&app).is_some_and(|p| p.at.is_none()) {
            self.open(&app);
        }
    }

    /// Something else has the panel now. A dialog is over then.
    fn let_go(&mut self, object: &str) {
        match self.objects.get(object).map(|o| o.kind) {
            Some(Kind::Dialog) => self.emit("close", object, &[]),
            Some(_) => self.redraw(object),
            None => {}
        }
    }

    /// Have the panel show what an object has, if it is about that.
    fn fill(&mut self, object: &str) {
        let app = client(object);
        let panel = self.panels.get_mut(app).filter(|p| p.owner == object);
        let (Some(panel), Some(owner)) = (panel, self.objects.get(object)) else {
            return;
        };
        if panel.chooser.limits != owner.chooser.limits {
            panel.chooser.limits = owner.chooser.limits.clone();
            // It has other parts, so it isn't as high as before.
            panel.height = None;
        }
        panel.chooser.refresh(&self.known);
        panel
            .chooser
            .show(owner.chooser.choice.clone(), &self.known);
        self.redraw_panel(app);
    }

    /// Come up where it was the last time, or next to the window.
    fn open(&mut self, app: &str) {
        let Some(panel) = self.panels.get(app) else {
            return;
        };
        if self.asked.values().any(|a| a == app) {
            return;
        }
        let (width, _) = panel.size();
        let screen = self.screen;
        let is_seen = |(x, y): &(f64, f64)| {
            *x > 40.0 - width && *x < screen.0 - 40.0 && *y >= 0.0 && *y < screen.1 - 40.0
        };
        if let Some(at) = self.known.saved.place.filter(is_seen) {
            return self.open_at(app, at);
        }
        let window = self.windows.of(&panel.owner);
        match window.and_then(|w| self.windows.view(w)) {
            Some(view) => {
                self.requests += 1;
                let seq = self.requests;
                self.asked.insert(seq, app.to_owned());
                self.out
                    .batch(|em| em.request("measure", seq, &view, &[] as &[Prop]));
            }
            None => self.open_beside(app, &[]),
        }
    }

    fn open_beside(&mut self, app: &str, window: &[Prop]) {
        let of = |name| number(window, name);
        let place = of("x").zip(of("y")).zip(of("width").zip(of("height")));
        let window = match place {
            Some(((x, y), (w, h))) => [x, y, w, h],
            // At the edge of the screen
            None => [self.screen.0, 48.0, 0.0, 0.0],
        };
        if let Some(panel) = self.panels.get(app) {
            self.open_at(app, beside(window, panel.size(), self.screen));
        }
    }

    fn open_at(&mut self, app: &str, at: (f64, f64)) {
        if let Some(panel) = self.panels.get_mut(app).filter(|p| p.at.is_none()) {
            panel.at = Some(at);
            self.redraw_panel(app);
        }
    }

    /// Remember where it was moved to, and what was used.
    fn save(&mut self, app: &str) {
        let Some(panel) = self.panels.get_mut(app) else {
            return;
        };
        let place = self.known.saved.place;
        if let Some(moved) = panel.moved.take().filter(|m| place != Some(*m)) {
            self.known.saved.place = Some(moved);
            self.known.saved.store();
        }
        if panel.chooser.settle(&mut self.known) {
            self.refresh();
        }
    }

    /// `is_dismissed` if a person has closed it, or the window that it belongs to
    fn close(&mut self, app: &str, is_dismissed: bool) {
        self.save(app);
        let Some(panel) = self.panels.remove(app) else {
            return;
        };
        self.asked.retain(|_, a| a != app);
        if panel.at.is_some() {
            self.page(|page| page.remove("app-window", &panel.frame.id));
        }
        match is_dismissed {
            true => self.let_go(&panel.owner),
            false => self.redraw(&panel.owner),
        }
    }

    // -- what people do ---------------------------------------------------------------------------

    /// Someone has chosen something. The app hears it from the object.
    fn tell(&mut self, object: &str, told: Told) {
        let kind = match told {
            Told::Input => "input",
            Told::Change => "change",
            Told::Nothing | Told::Done => return,
        };
        if let Some(this) = self.objects.get(object) {
            let props = this.chooser.told(&self.known);
            self.emit(kind, object, &props);
        }
    }

    fn place_of(&self, number: u64) -> Option<Place> {
        let object = self.objects.iter().find(|(_, o)| o.number == number);
        let panel = || self.panels.iter().find(|(_, p)| p.number == number);
        object
            .map(|(id, _)| Place::Object(id.clone()))
            .or_else(|| panel().map(|(app, _)| Place::Panel(app.clone())))
    }

    /// Returns whether it was handled, or `None` if it is for something else in this program.
    pub fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> Option<bool> {
        let id = local(id);
        if id == SCREEN {
            let side = |name| number(props, name).unwrap_or(0.0);
            if kind == "resize" {
                self.screen = (side("width"), side("height"));
            }
            return Some(false);
        }
        let (number, part) = id.strip_prefix('f')?.split_once('-')?;
        let handled = match self.place_of(number.parse().ok()?) {
            Some(Place::Panel(app)) => self.panel_event(&app, kind, part, props),
            Some(Place::Object(object)) => self.object_event(&object, kind, part, props),
            None => false,
        };
        Some(handled)
    }

    fn panel_event(&mut self, app: &str, kind: &str, part: &str, props: &[Prop]) -> bool {
        let Some(panel) = self.panels.get_mut(app) else {
            return false;
        };
        let key = get(props, "key").unwrap_or_default();
        let is_command = has(props, "mod-ctrl") || has(props, "mod-meta");
        match (part, kind) {
            ("board", "close") => self.close(app, true),
            ("body", "keydown") if key == "Escape" => self.close(app, true),
            ("body", "keydown") if is_command && key.eq_ignore_ascii_case("w") => {
                self.close(app, true);
            }
            ("board", "activate") => {
                let field = panel.chooser.first();
                let seat = get(props, "seat").unwrap_or_default();
                self.page(|page| page.focus(&field, seat));
            }
            ("board", "configure") => {
                let place = number(props, "x").zip(number(props, "y"));
                if let Some((x, y)) = place.filter(|p| Some(*p) != panel.at) {
                    panel.moved = Some((x.round(), y.round()));
                }
                if !has(props, "active") {
                    self.save(app);
                }
            }
            ("column", "resize") => {
                let height = number(props, "height").map(f64::ceil);
                if height.is_some() && height != panel.height {
                    panel.height = height;
                    self.redraw_panel(app);
                }
            }
            _ => {
                let told = panel.chooser.event(kind, part, props, &self.known);
                let Some(told) = told else {
                    return false;
                };
                let (owner, choice) = (panel.owner.clone(), panel.chooser.choice.clone());
                self.redraw_panel(app);
                if let Some(object) = self.objects.get_mut(&owner) {
                    object.chooser.choice = choice;
                }
                self.redraw(&owner);
                self.tell(&owner, told);
            }
        }
        true
    }

    fn object_event(&mut self, object: &str, kind: &str, part: &str, props: &[Prop]) -> bool {
        let Some(this) = self.objects.get_mut(object) else {
            return false;
        };
        let key = get(props, "key").unwrap_or_default();
        match (this.kind, part, kind) {
            (Kind::Well, "root", "click") => self.press(object),
            (Kind::Well, "root", "keydown") if matches!(key, "Enter" | " ") => self.press(object),
            (Kind::Well, "root", "pointerenter" | "pointerleave") => {
                this.is_hovered = kind == "pointerenter";
                self.redraw(object);
            }
            (Kind::Modal, "window", "close") | (Kind::Modal, "cancel", "press") => {
                self.emit("close", object, &[]);
            }
            (Kind::Modal, "body", "keydown") if key == "Escape" => {
                self.emit("close", object, &[]);
            }
            (Kind::Modal, "body", "keydown") if key == "Enter" => self.select(object),
            (Kind::Modal, "choose", "press") => self.select(object),
            (Kind::Modal, "window", "activate") => {
                let field = this.chooser.first();
                let seat = get(props, "seat").unwrap_or_default();
                self.page(|page| page.focus(&field, seat));
            }
            (Kind::Modal, "column", "resize") => {
                let height = number(props, "height").map(f64::ceil);
                if height.is_some() && height != this.height {
                    this.height = height;
                    self.redraw(object);
                }
            }
            (Kind::Modal | Kind::View, ..) => {
                let Some(told) = this.chooser.event(kind, part, props, &self.known) else {
                    return false;
                };
                let is_over = told == Told::Done && this.kind == Kind::Modal;
                self.redraw(object);
                self.tell(object, told);
                if is_over {
                    self.select(object);
                }
            }
            _ => return false,
        }
        true
    }

    /// Someone has clicked on a well. The panel is about this one then, or goes away if it already was.
    fn press(&mut self, object: &str) {
        if self.has_panel(object) {
            self.close(client(object), false);
        } else {
            self.own(object);
        }
    }

    /// That is the one, for a sheet.
    fn select(&mut self, object: &str) {
        let Some(this) = self.objects.get_mut(object) else {
            return;
        };
        let props = this.chooser.told(&self.known);
        let has_noted = this.chooser.settle(&mut self.known);
        self.emit("select", object, &props);
        if has_noted {
            self.refresh();
        }
    }

    // -- what programs do -------------------------------------------------------------------------

    /// An app has made one of these, or has changed its props.
    pub fn expand(&mut self, seq: u64, object: &str, props: &[Prop]) {
        let is_first = !self.objects.contains_key(object);
        if is_first {
            let kind = match get(props, "kind").unwrap_or_default() {
                "font-well" => Kind::Well,
                "font-view" => Kind::View,
                _ if has(props, "modal") => Kind::Modal,
                _ => Kind::Dialog,
            };
            self.next += 1;
            let mut new = Object::new(self.next, kind);
            // What it says first counts, also where it is what we would take.
            new.given = Choice::read(props);
            new.chooser.show(new.given.clone(), &self.known);
            self.objects.insert(object.to_owned(), new);
        }
        let is_active = self.has_panel(object);
        let Some(this) = self.objects.get_mut(object) else {
            return;
        };
        this.props = props.to_vec();
        if let Some(parent) = get(props, "parent") {
            // The sheet is ours, so its window has to be said with the app that it is from.
            let parent = val("parent", whole(parent, object));
            this.props.retain(|p| p.key() != "parent");
            this.props.push(parent);
        }
        let limits = Limits::read(props);
        if this.chooser.limits != limits || is_first {
            this.chooser.limits = limits;
            this.chooser.refresh(&self.known);
        }
        let given = Choice::read(props);
        let mut choice = this.chooser.choice.clone();
        choice.follow(&this.given, &given);
        this.given = given;
        this.chooser.show(choice, &self.known);
        let (kind, is_disabled) = (this.kind, this.is_disabled());
        // A dialog isn't in the app, but a window of its own.
        let commands = match kind {
            Kind::Dialog => Vec::new(),
            _ => {
                let look = this.draw(&self.known, is_active);
                this.frame.whole(look)
            }
        };
        self.out
            .batch(|em| em.expanded_with(seq, |em| em.raw(&commands)));
        match kind {
            // If something else has got the panel since then, it keeps that.
            Kind::Dialog if is_first => self.own(object),
            Kind::Well if is_active && is_disabled => self.close(client(object), false),
            _ if is_active => self.fill(object),
            // It may have to scroll.
            Kind::View | Kind::Modal => self.redraw(object),
            _ => {}
        }
    }

    pub fn message(&mut self, kind: &str, object: &str, props: &[Prop]) {
        let Some(this) = self.objects.get(object) else {
            return;
        };
        let seat = get(props, "seat").unwrap_or_default();
        match (this.kind, kind) {
            (Kind::Well, "focus") => {
                let id = this.id("root");
                self.page(|page| page.focus(&id, seat));
            }
            (Kind::View, "focus") => {
                let id = this.chooser.first();
                self.page(|page| page.focus(&id, seat));
            }
            (Kind::Well, "open") if !this.is_disabled() => self.own(object),
            _ => {}
        }
    }

    pub fn answered(&mut self, seq: u64, props: &[Prop]) {
        if let Some(app) = self.asked.remove(&seq) {
            self.open_beside(&app, props);
        }
    }

    /// An object that this observes is there, or has changed.
    pub fn heard(&mut self, kind: &str, id: &str, props: &[Prop]) {
        if kind == "window-info" {
            return self.windows.heard(id, props);
        }
        let of = |name, old: &str| get(props, name).unwrap_or(old).to_owned();
        let text = of("font", &self.known.text);
        let mono = of("monospace-font", &self.known.mono);
        if (&text, &mono) != (&self.known.text, &self.known.mono) {
            self.known.text = text;
            self.known.mono = mono;
            self.redraw_all();
        }
    }

    pub fn removed(&mut self, kind: &str, id: &str) {
        if kind == "window-info" {
            let Some(window) = self.windows.removed(id) else {
                return;
            };
            // The panel that was in front of it goes, too.
            let of_it = self.panels.iter().filter(|(_, p)| {
                let parent = val("parent", &*window);
                p.frame.props.contains(&parent)
            });
            for app in of_it.map(|(app, _)| app.clone()).collect::<Vec<_>>() {
                self.close(&app, true);
            }
            return;
        }
        if !TYPES.contains(&kind) {
            return;
        }
        if let Some(mut object) = self.objects.remove(id)
            && object.chooser.settle(&mut self.known)
        {
            self.refresh();
        }
        if self.has_panel(id) {
            self.close(client(id), false);
        }
    }
}
