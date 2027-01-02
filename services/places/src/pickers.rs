//! `location-well` and `location-dialog`, with which people choose a place. Each app has one panel for that, whichever of its
//! places it is about, as with colors and fonts.

use byo::Prop;
use byo_kit::dialog::{Actions, Dialog};
use byo_kit::objects::owner;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part};
use byo_kit::panels::{Frame, PANEL, beside};
use byo_kit::props::{get, has, number};
use byo_kit::tr;
use byo_map::consent::About;
use byo_map::geo::Place;
use byo_map::search::Spot;

use super::{APP, Places, Wish};
use crate::choice::Choice;
use crate::chooser::{Chooser, Told, WIDTH};

/// The space around what is in it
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
}

/// Something that an app has made. Its parts are called `l`, its number, a dash and a name.
pub struct Object {
    number: u64,
    kind: Kind,
    props: Vec<Prop>,
    /// What the app has said last. It only counts if it is something else.
    given: Choice,
    choice: Choice,
    /// Only a sheet has one itself.
    chooser: Option<Chooser>,
    frame: Frame,
    is_hovered: bool,
    /// How high the content of a sheet really is
    height: Option<f64>,
}

/// The panel of an app
pub struct Panel {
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

type Look = (Vec<Prop>, Vec<Part>);

/// Where a chooser is
#[derive(Debug, Clone, PartialEq)]
pub enum At {
    Sheet(String),
    Panel(String),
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

/// The map of a chooser, among those of the apps
pub fn map_key(number: u64) -> String {
    format!("@{number}")
}

impl Object {
    fn new(number: u64, kind: Kind) -> Self {
        let frame = match kind {
            Kind::Modal => Frame::new("app-window", format!("l{number}-window")),
            _ => Frame::new("view", format!("l{number}-root")),
        };
        Self {
            number,
            kind,
            props: Vec::new(),
            given: Choice::default(),
            choice: Choice::default(),
            chooser: (kind == Kind::Modal).then(|| Chooser::new(number)),
            frame,
            is_hovered: false,
            height: None,
        }
    }

    fn id(&self, part: &str) -> String {
        format!("l{}-{part}", self.number)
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
        title.unwrap_or(tr!("Location")).to_owned()
    }

    fn draw(&self, is_active: bool, is_imperial: bool) -> Look {
        match (self.kind, &self.chooser) {
            (Kind::Well, _) => self.draw_well(is_active),
            (Kind::Modal, Some(chooser)) => self.draw_sheet(chooser, is_imperial),
            _ => (Vec::new(), Vec::new()),
        }
    }

    /// A pin and the name of the place
    fn draw_well(&self, is_active: bool) -> Look {
        let is_disabled = self.is_disabled();
        let is_bubble = self.get("variant") == "bubble";
        let skins = match (is_bubble, is_disabled, is_active, self.is_hovered) {
            (false, true, ..) => "skin-location-well skin-location-well-disabled",
            (false, _, true, _) => "skin-location-well skin-location-well-active",
            (false, _, _, true) => "skin-location-well skin-location-well-hover",
            (false, ..) => "skin-location-well",
            (true, true, ..) => "skin-bubble skin-bubble-disabled skin-control-disabled",
            (true, _, true, _) => "skin-bubble skin-well-bubble-active",
            (true, _, _, true) => "skin-bubble skin-select-bubble-hover",
            (true, ..) if has(&self.props, "solid") => "skin-bubble skin-bubble-solid",
            (true, ..) => "skin-bubble",
        };
        let shape = match is_bubble {
            true => "h-tool px-3.5",
            false => "h-control px-field",
        };
        let class = format!(
            "flex-row items-center gap-2 shrink-0 overflow-clip transition-colors duration-150 \
             {shape} {skins} {}",
            self.get("class")
        );
        let place = self.choice.label();
        let hint = get(&self.props, "placeholder").unwrap_or(tr!("Choose a location"));
        let text = place.as_deref().unwrap_or(hint);
        let label = get(&self.props, "label").unwrap_or(tr!("Location"));
        let mut props = vec![
            val("class", class),
            val("role", "button"),
            val("aria-label", format!("{label}: {text}")),
            val("aria-expanded", is_active.to_string()),
        ];
        match is_disabled {
            true => props.push(val("aria-disabled", "true")),
            false => props.extend([
                val("events", "click,keydown,pointerenter,pointerleave"),
                val("cursor", "pointer"),
                val("focusable", "controls"),
            ]),
        }
        let color = match place.is_some() {
            true => "text-fg",
            false => "text-fg-muted",
        };
        let parts = vec![
            Part::new("icon", self.id("root-icon"), |id, page| {
                let class = "shrink-0 text-fg-muted";
                page.any_icon(id, "sf:mappin.and.ellipse fd:mark-location", 16.0, class);
            }),
            Part::new("text", self.id("root-name"), |id, page| {
                let class = format!("flex-1 min-w-0 text-sm leading-tight truncate {color}");
                page.text(id, text, &class);
            }),
        ];
        (props, parts)
    }

    fn draw_sheet(&self, chooser: &Chooser, is_imperial: bool) -> Look {
        // The buttons and what is above it, too
        let usual = chooser.height() + 84.0;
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
        let actions = Actions::new()
            .cancel(&self.id("cancel"), tr!("Cancel"))
            .confirm(&self.id("choose"), tr!("Choose"))
            .disabled_if(!chooser.can_choose());
        // Another window says its title itself, also on a phone.
        let title = parent.map_or(String::new(), |_| self.title());
        let dialog = Dialog::new(&self.id("dialog"), &title, actions)
            .fills()
            .title_in_bar()
            .part(chooser.draw(is_imperial));
        let corners = match parent {
            Some(_) => "rounded-concentric",
            None => "rounded-b-concentric",
        };
        let body = Part::new("view", self.id("body"), |id, page| {
            let class = format!(
                "w-full h-full flex-col skin-window-content dir-auto overflow-clip {corners}"
            );
            let props = [
                val("class", class),
                val("events", "keydown"),
                flag("focusable"),
            ];
            page.put_with("view", id, &props, |page| {
                column(&self.id("column"), "pt-3", vec![dialog], page);
            });
        });
        (props, vec![body])
    }
}

impl Panel {
    fn new(number: u64, owner: &str) -> Self {
        Self {
            number,
            owner: owner.to_owned(),
            chooser: Chooser::new(number),
            frame: Frame::new("app-window", format!("l{number}{PANEL}")),
            at: None,
            moved: None,
            height: None,
        }
    }

    fn id(&self, part: &str) -> String {
        format!("l{}-{part}", self.number)
    }

    fn size(&self) -> (f64, f64) {
        let usual = self.chooser.height() + AROUND;
        (WIDTH + 2.0 * AROUND, BAR + self.height.unwrap_or(usual))
    }

    fn draw(&self, title: &str, window: Option<&str>, at: (f64, f64), is_imperial: bool) -> Look {
        let (width, height) = self.size();
        let mut props = vec![
            val("title", title),
            val("app-id", APP),
            val("width", width.to_string()),
            val("height", height.to_string()),
            val("x", format!("{:.0}", at.0)),
            val("y", format!("{:.0}", at.1)),
            val("decorations", "overlay"),
            val("bar-height", BAR.to_string()),
            val("buttons", "close"),
            flag("fixed"),
            flag("fit-height"),
            flag("unlisted"),
        ];
        props.extend(window.map(|w| val("parent", w)));
        let parts = self.chooser.draw(is_imperial);
        let body = Part::new("view", self.id("body"), |id, page| {
            let class = "w-full h-full flex-col rounded-concentric overflow-clip skin-window-content dir-auto";
            let props = [
                val("class", class),
                val("events", "keydown"),
                flag("focusable"),
            ];
            page.put_with("view", id, &props, |page| {
                // It is only there for the buttons of the window, if those are on top of it.
                page.view(&self.id("bar"), "w-full h-safe-top shrink-0", |_| ());
                column(&self.id("column"), "", parts, page);
            });
        });
        (props, vec![body])
    }
}

impl Places {
    // -- what they look like ----------------------------------------------------------------------

    /// Whether the panel is about this object.
    fn has_panel(&self, object: &str) -> bool {
        let panel = self.panels.get(owner(object));
        panel.is_some_and(|p| p.owner == object)
    }

    fn redraw(&mut self, object: &str) {
        let is_active = self.has_panel(object);
        let is_imperial = self.common.is_imperial;
        let Some(this) = self.objects.get_mut(object) else {
            return;
        };
        if this.kind == Kind::Dialog {
            return;
        }
        let look = this.draw(is_active, is_imperial);
        let mut page = Page::new(());
        this.frame.update(look.0, look.1, &mut page);
        page.send(&self.out);
    }

    fn redraw_panel(&mut self, app: &str) {
        let is_imperial = self.common.is_imperial;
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
        let look = panel.draw(&owner.title(), window.as_deref(), at, is_imperial);
        let mut page = Page::new(());
        panel.frame.update(look.0, look.1, &mut page);
        page.send(&self.out);
    }

    pub(super) fn redraw_pickers(&mut self) {
        for object in self.objects.keys().cloned().collect::<Vec<_>>() {
            self.redraw(&object);
        }
        for app in self.panels.keys().cloned().collect::<Vec<_>>() {
            self.redraw_panel(&app);
        }
    }

    fn redraw_at(&mut self, at: &At) {
        match at {
            At::Sheet(object) => self.redraw(object),
            At::Panel(app) => self.redraw_panel(app),
        }
    }

    /// Where the chooser with this number is, if it is still there
    fn chooser_at(&self, number: u64) -> Option<At> {
        let is_sheet = |o: &Object| o.number == number && o.chooser.is_some();
        let sheet = self.objects.iter().find(|(_, o)| is_sheet(o));
        let panel = || self.panels.iter().find(|(_, p)| p.number == number);
        sheet
            .map(|(id, _)| At::Sheet(id.clone()))
            .or_else(|| panel().map(|(app, _)| At::Panel(app.clone())))
    }

    fn chooser(&mut self, at: &At) -> Option<&mut Chooser> {
        match at {
            At::Sheet(object) => self.objects.get_mut(object)?.chooser.as_mut(),
            At::Panel(app) => self.panels.get_mut(app).map(|p| &mut p.chooser),
        }
    }

    /// The window that a question belongs to
    pub(super) fn window_of(&self, number: u64) -> Option<String> {
        Some(match self.chooser_at(number)? {
            At::Sheet(object) => self.objects.get(&object)?.frame.id.clone(),
            At::Panel(app) => self.panels.get(&app)?.frame.id.clone(),
        })
    }

    // -- the map in it ----------------------------------------------------------------------------

    /// Put the map into a chooser that was just drawn for the first time, or as a whole.
    fn fill_map(&mut self, number: u64) {
        let Some(at) = self.chooser_at(number) else {
            return;
        };
        let key = map_key(number);
        if !self.maps.contains_key(&key) {
            let props = [
                val("controls", "zoom locate scale"),
                val("can-rotate", "false"),
                val("can-tilt", "false"),
                val("points", "all"),
                val("class", "w-full h-full"),
                // What one has chosen here the last time is a better start than all of the world.
                val("default-zoom", "2"),
            ];
            self.make_map(&key, &props);
            self.show_choice(number, true);
        }
        let Some(chooser) = self.chooser(&at) else {
            return;
        };
        let around = chooser.map();
        let content = self.map_content(&key);
        self.out.page(|page| {
            page.patch_with("view", &around, |page| page.commands.extend(content));
        });
    }

    /// Have the pin where the place is. `is_far` if the map has to go there, too.
    fn show_choice(&mut self, number: u64, is_far: bool) {
        let Some(at) = self.chooser_at(number) else {
            return;
        };
        let Some(chooser) = self.chooser(&at) else {
            return;
        };
        let choice = chooser.choice.clone();
        self.put_pin(&map_key(number), &choice, is_far);
    }

    /// Someone has clicked on the map of a chooser, or has moved the pin.
    pub(super) fn chosen_on_map(&mut self, number: u64, place: Place, name: Option<String>) {
        let Some(at) = self.chooser_at(number) else {
            return;
        };
        if let Some(chooser) = self.chooser(&at) {
            chooser.put(place, name);
            chooser.note.clear();
        }
        self.show_choice(number, false);
        self.chosen(&at, "change");
    }

    // -- the panel --------------------------------------------------------------------------------

    /// An object gets the panel of its app, which comes up if it isn't there yet.
    fn own(&mut self, object: &str) {
        let app = owner(object).to_owned();
        match self.panels.get_mut(&app) {
            Some(panel) if panel.owner == object => return,
            Some(panel) => {
                let old = std::mem::replace(&mut panel.owner, object.to_owned());
                self.let_go(&old);
            }
            None => {
                let mut panel = Panel::new(self.next_number(), object);
                panel.chooser.learn(&self.saved.own, &self.saved.of_maps());
                self.panels.insert(app.clone(), panel);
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
        let app = owner(object);
        let panel = self.panels.get_mut(app).filter(|p| p.owner == object);
        let (Some(panel), Some(owner)) = (panel, self.objects.get(object)) else {
            return;
        };
        let (number, choice) = (panel.number, owner.choice.clone());
        let old = &panel.chooser.choice;
        let is_far = old.place != choice.place;
        if old.radius.is_some() != choice.radius.is_some() {
            // It has other parts, so it isn't as high as before.
            panel.height = None;
        }
        panel.chooser.set(choice);
        self.redraw_panel(app);
        self.show_choice(number, is_far);
    }

    /// Come up where it was the last time, or next to the window.
    fn open(&mut self, app: &str) {
        let Some(panel) = self.panels.get(app) else {
            return;
        };
        if self.measures.values().any(|a| a == app) {
            return;
        }
        let (width, _) = panel.size();
        let screen = self.screen;
        let is_seen = |(x, y): &(f64, f64)| {
            *x > 40.0 - width && *x < screen.0 - 40.0 && *y >= 0.0 && *y < screen.1 - 40.0
        };
        if let Some(at) = self.saved.panel.filter(is_seen) {
            return self.open_at(app, at);
        }
        let window = self.windows.of(&panel.owner);
        match window.and_then(|w| self.windows.view(w)) {
            Some(view) => {
                let seq = self.request("measure", &view, &[]);
                self.measures.insert(seq, app.to_owned());
            }
            None => self.open_beside(app, &[]),
        }
    }

    pub(super) fn open_beside(&mut self, app: &str, window: &[Prop]) {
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
            let number = panel.number;
            self.redraw_panel(app);
            self.fill_map(number);
        }
    }

    /// Remember where it was moved to.
    fn save(&mut self, app: &str) {
        let Some(panel) = self.panels.get_mut(app) else {
            return;
        };
        if let Some(moved) = panel.moved.take().filter(|m| self.saved.panel != Some(*m)) {
            self.saved.move_panel(moved);
        }
    }

    /// `is_dismissed` if a person has closed it, or the window that it belongs to
    fn close(&mut self, app: &str, is_dismissed: bool) {
        self.save(app);
        self.forget_wish(self.panels.get(app).map(|p| p.number));
        let Some(panel) = self.panels.remove(app) else {
            return;
        };
        self.measures.retain(|_, a| a != app);
        if panel.at.is_some() {
            self.out
                .page(|page| page.remove(panel.frame.kind, &panel.frame.id));
        }
        self.drop_map(&map_key(panel.number));
        match is_dismissed {
            true => self.let_go(&panel.owner),
            false => self.redraw(&panel.owner),
        }
    }

    // -- what people do ---------------------------------------------------------------------------

    /// An event of something called `l`, its number, a dash and `part`
    pub(super) fn picker_event(
        &mut self,
        number: u64,
        part: &str,
        kind: &str,
        props: &[Prop],
    ) -> bool {
        let panel = self.panels.iter().find(|(_, p)| p.number == number);
        if let Some(app) = panel.map(|(app, _)| app.clone()) {
            return self.panel_event(&app, part, kind, props);
        }
        let object = self.objects.iter().find(|(_, o)| o.number == number);
        match object.map(|(id, _)| id.clone()) {
            Some(object) => self.object_event(&object, part, kind, props),
            None => false,
        }
    }

    fn panel_event(&mut self, app: &str, part: &str, kind: &str, props: &[Prop]) -> bool {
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
                self.out.page(|page| page.focus(&field, seat));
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
                let Some(told) = panel.chooser.event(kind, part, props) else {
                    return false;
                };
                let number = panel.number;
                self.follow(&At::Panel(app.to_owned()), number, told);
            }
        }
        true
    }

    fn object_event(&mut self, object: &str, part: &str, kind: &str, props: &[Prop]) -> bool {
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
                self.cancel(object);
            }
            (Kind::Modal, "body", "keydown") if key == "Escape" => self.cancel(object),
            (Kind::Modal, "choose", "press") => self.choose(object),
            (Kind::Modal, "window", "activate") => {
                let field = this.chooser.as_ref().map(Chooser::first);
                let seat = get(props, "seat").unwrap_or_default();
                if let Some(field) = field {
                    self.out.page(|page| page.focus(&field, seat));
                }
            }
            (Kind::Modal, "column", "resize") => {
                let height = number(props, "height").map(f64::ceil);
                if height.is_some() && height != this.height {
                    this.height = height;
                    self.redraw(object);
                }
            }
            (Kind::Modal, ..) => {
                let number = this.number;
                let told = this.chooser.as_mut();
                let Some(told) = told.and_then(|c| c.event(kind, part, props)) else {
                    return false;
                };
                self.follow(&At::Sheet(object.to_owned()), number, told);
            }
            _ => return false,
        }
        true
    }

    fn cancel(&mut self, object: &str) {
        let number = self.objects.get(object).map(|o| o.number);
        self.forget_wish(number);
        self.emit("close", object, &[]);
    }

    /// Do what someone wants in a chooser.
    fn follow(&mut self, at: &At, number: u64, told: Told) {
        match told {
            Told::Nothing => self.redraw_at(at),
            Told::Input => {
                self.show_choice(number, false);
                self.chosen(at, "input");
            }
            Told::Change => {
                self.show_choice(number, false);
                self.chosen(at, "change");
            }
            Told::Chosen(spot) => {
                self.show_choice(number, true);
                if let Some(area) = spot.area {
                    self.fit_map(&map_key(number), &[area.from, area.to]);
                }
                self.chosen(at, "change");
            }
            Told::Search(text) => {
                let near = self.map_area(&map_key(number));
                let about = About::Text(text.clone(), near.is_some());
                self.wants(number, Wish::Search(text), about);
            }
            Told::Address(place) => self.wants(number, Wish::Address(place), About::Point),
            Told::Here => {
                self.redraw_at(at);
                self.locate(&map_key(number), true);
            }
            Told::Done => match at {
                At::Sheet(object) => self.choose(object),
                At::Panel(app) => self.redraw_panel(app),
            },
        }
    }

    /// Something was chosen, which the object gets that it is for. A sheet only says so in the end.
    fn chosen(&mut self, at: &At, kind: &'static str) {
        self.redraw_at(at);
        let At::Panel(app) = at else {
            return;
        };
        let Some(panel) = self.panels.get(app) else {
            return;
        };
        let (object, choice) = (panel.owner.clone(), panel.chooser.choice.clone());
        if kind == "change" {
            self.remember(&choice);
        }
        let told = choice.told();
        if let Some(this) = self.objects.get_mut(&object) {
            this.choice = choice;
        }
        self.redraw(&object);
        self.emit(kind, &object, &told);
    }

    /// Places with a name come again the next time.
    fn remember(&mut self, choice: &Choice) {
        if choice.name.is_empty() && choice.address.is_empty() {
            return;
        }
        if let Some(spot) = choice.spot()
            && self.saved.own.recent.first().map(|s| s.place) != Some(spot.place)
        {
            self.saved.add(&spot);
        }
    }

    /// Someone has clicked on a well. The panel is about this one then, or goes away if it already was.
    fn press(&mut self, object: &str) {
        if self.has_panel(object) {
            self.close(owner(object), false);
        } else {
            self.own(object);
        }
    }

    /// That is the one, for a sheet.
    fn choose(&mut self, object: &str) {
        let chooser = self.objects.get(object).and_then(|o| o.chooser.as_ref());
        let Some(choice) = chooser.map(|c| c.choice.clone()) else {
            return;
        };
        if choice.place.is_some() {
            self.remember(&choice);
            self.emit("select", object, &choice.told());
        }
    }

    // -- answers ----------------------------------------------------------------------------------

    /// Say something in a chooser, such as what went wrong.
    pub(super) fn note(&mut self, number: u64, text: &str) {
        let is_waiting = matches!(&self.asked, Some((_, n, _)) if *n == number);
        let Some(at) = self.chooser_at(number) else {
            return;
        };
        if let Some(chooser) = self.chooser(&at) {
            text.clone_into(&mut chooser.note);
            chooser.is_waiting = is_waiting;
        }
        self.redraw_at(&at);
    }

    pub(super) fn found(&mut self, number: u64, spots: Vec<Spot>) {
        let Some(at) = self.chooser_at(number) else {
            return;
        };
        if let Some(chooser) = self.chooser(&at) {
            chooser.found(spots);
        }
        self.redraw_at(&at);
    }

    /// What was found at the place that is chosen, if it still is
    pub(super) fn has_address(&mut self, number: u64, place: Place, spot: Spot) {
        let Some(at) = self.chooser_at(number) else {
            return;
        };
        let Some(chooser) = self.chooser(&at) else {
            return;
        };
        chooser.note.clear();
        if chooser.choice.place == Some(place) {
            let choice = &mut chooser.choice;
            if choice.name.is_empty() {
                choice.name = spot.name;
            }
            choice.address = spot.detail;
            self.chosen(&at, "change");
        } else {
            self.redraw_at(&at);
        }
    }

    // -- what programs do -------------------------------------------------------------------------

    /// An app has made one of these, or has changed its props.
    pub(super) fn expand_picker(&mut self, seq: u64, object: &str, props: &[Prop]) {
        let is_first = !self.objects.contains_key(object);
        if is_first {
            let kind = match get(props, "kind").unwrap_or_default() {
                "location-well" => Kind::Well,
                _ if has(props, "modal") => Kind::Modal,
                _ => Kind::Dialog,
            };
            let mut new = Object::new(self.next_number(), kind);
            if let Some(chooser) = &mut new.chooser {
                chooser.learn(&self.saved.own, &self.saved.of_maps());
            }
            self.objects.insert(object.to_owned(), new);
        }
        let is_active = self.has_panel(object);
        let is_imperial = self.common.is_imperial;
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
        let given = Choice::read(props);
        if given != this.given {
            this.given = given.clone();
            this.choice = given;
            if let Some(chooser) = &mut this.chooser {
                chooser.set(this.choice.clone());
            }
        }
        let (number, kind, is_disabled) = (this.number, this.kind, this.is_disabled());
        // A dialog isn't in the app, but a window of its own.
        let commands = match kind {
            Kind::Dialog => Vec::new(),
            _ => {
                let look = this.draw(is_active, is_imperial);
                this.frame.whole(look.0, look.1)
            }
        };
        self.out
            .batch(|em| em.expanded_with(seq, |em| em.raw(&commands)));
        match kind {
            // If something else has got the panel since then, it keeps that.
            Kind::Dialog if is_first => self.own(object),
            Kind::Well if is_active && is_disabled => self.close(owner(object), false),
            Kind::Modal => {
                self.fill_map(number);
                self.show_choice(number, false);
            }
            _ if is_active => self.fill(object),
            _ => {}
        }
    }

    pub(super) fn picker_message(&mut self, kind: &str, object: &str, props: &[Prop]) {
        let Some(this) = self.objects.get(object).filter(|o| o.kind == Kind::Well) else {
            return;
        };
        match kind {
            "focus" => {
                let (id, seat) = (this.id("root"), get(props, "seat").unwrap_or_default());
                self.out.page(|page| page.focus(&id, seat));
            }
            "open" if !this.is_disabled() => self.own(object),
            _ => {}
        }
    }

    pub(super) fn window_removed(&mut self, info: &str) {
        let Some(window) = self.windows.removed(info) else {
            return;
        };
        // The panel that was in front of it goes, too.
        let parent = val("parent", window);
        let of_it = self
            .panels
            .iter()
            .filter(|(_, p)| p.frame.props.contains(&parent));
        for app in of_it.map(|(app, _)| app.clone()).collect::<Vec<_>>() {
            self.close(&app, true);
        }
    }

    pub(super) fn picker_removed(&mut self, object: &str) {
        let Some(this) = self.objects.remove(object) else {
            return;
        };
        self.forget_wish(Some(this.number));
        self.drop_map(&map_key(this.number));
        if self.has_panel(object) {
            self.close(owner(object), false);
        }
    }
}

#[cfg(test)]
impl Places {
    pub fn objects_choice(&self, object: &str) -> Choice {
        self.objects[object].choice.clone()
    }

    pub fn objects_number(&self, object: &str) -> u64 {
        self.objects[object].number
    }
}
