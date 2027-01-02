//! A window for the settings that `byo-settings` keeps.

mod about;
mod access;
mod account;
mod changes;
mod colors;
mod components;
mod controllers;
mod defaults;
mod desktop;
mod devices;
mod dictionaries;
mod display;
mod dock;
mod finding;
mod gallery;
mod hardware;
mod home;
mod keys;
#[allow(dead_code)]
#[path = "../../../services/keyboard/src/layouts.rs"]
mod layouts;
mod looks;
mod matching;
mod mini;
mod neighbors;
mod networks;
mod others;
mod pages;
mod parts;
mod pointer;
mod privacy;
mod programs;
mod saver;
mod screen_keys;
mod screens;
mod settings;
mod sheet;
mod side;
mod speech;
mod spelling;
mod system;
#[cfg(test)]
mod tests;
mod themes;
mod tray;
mod typing;
mod undo;
mod unlock;
mod wallpapers;
mod windows;
mod writing;
mod zones;

use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError};

use byo::{Command, Prop};
use byo_about::Facts;
use byo_kit::device;
use byo_kit::findable::Findable;
use byo_kit::opening;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::{Page, Part, Parts, flag_if};
use byo_kit::props::{get, has};
use byo_kit::routes;
use byo_kit::split::{self, Panes};
use byo_kit::tr;

use account::Account;
use components::Components;
use controllers::Controllers;
use defaults::Defaults;
use devices::Devices;
use dictionaries::Said;
use finding::Index;
use gallery::Gallery;
use hardware::Hardware;
use matching::Scene;
use neighbors::Neighbors;
use pages::{Found, Info, PAGES, Place};
use privacy::Privacy;
use programs::Programs;
use screens::Displays;
use settings::Settings;
use speech::Speech;
use spelling::Spelling;
use themes::Themes;
use typing::Typing;
use unlock::Unlock;
use wallpapers::Wallpapers;
use writing::Writing;

const APP: &str = "org.byo.Preferences";

const WINDOW: &str = "settings";

/// How long something that was looked for is marked, in milliseconds
const MARKED: &str = "2000";

const BODY: &str =
    "relative w-full h-full flex-row skin-window-content dir-auto rounded-concentric overflow-clip";
const CONTENT: &str = "flex flex-col p-page pb-safe-offset-4";

/// Narrower windows show either the list of pages or one of them.
const WIDE: f64 = 672.0;

/// An object of `byo-settings` for a whole domain, and its ID, once it is there
#[derive(Default)]
struct Domain {
    id: Option<String>,
    props: Vec<Prop>,
}

impl Domain {
    fn patch(&mut self, props: Vec<Prop>) {
        for prop in props {
            self.props.retain(|p| p.key() != prop.key());
            if !matches!(prop, Prop::Remove { .. }) {
                self.props.push(prop);
            }
        }
    }
}

enum Input {
    /// Small pictures of wallpapers and so on
    Pictures(gallery::Made),
    Commands(Vec<Command>),
    /// About a dictionary that is being downloaded
    Dictionary(Said),
    /// The orchestrator has gone.
    Gone,
}

fn dictionaries() -> Vec<String> {
    spelling::installed(&byo_kit::types::data_folders())
}

struct App {
    out: SharedOut,
    account: Account,
    index: Index,
    /// Our pages, for `byo-search`
    findable: Findable,
    look: Domain,
    keys: Domain,
    /// What the compositor says about it
    display: Domain,
    screens: Displays,
    neighbors: Neighbors,
    controllers: Controllers,
    saver: saver::Options,
    devices: Devices,
    /// The pointer was pressed on something that is dragged.
    is_dragged: bool,
    settings: Settings,
    facts: Facts,
    /// Whether the window is there. A download can still go on after that.
    is_open: bool,
    /// Those for icons
    icon_themes: Vec<(String, String)>,
    themes: Themes,
    /// The sheet with the colors of a theme
    colors: colors::Sheet,
    hardware: Hardware,
    typing: Typing,
    writing: Writing,
    speech: Speech,
    unlock: Unlock,
    spelling: Spelling,
    defaults: Defaults,
    privacy: Privacy,
    programs: Programs,
    components: Components,
    lists: tray::Lists,
    wallpapers: Wallpapers,
    gallery: Gallery,
    /// The wallpapers in folders of ours
    files: Vec<PathBuf>,
    /// The page that someone wants, and whether that is all there is space for.
    /// It can be one that isn't there yet, as nobody has said what the computer has.
    place: Place,
    is_in_page: bool,
    /// How wide the window is, once that is known
    width: f64,
    /// The one that is shown, or nothing before that
    entered: Place,
    /// The one that someone has gone back from
    forward: Option<Place>,
    /// The page in the sidebar whose `navigation-view` is there: it has that page, and one of those inside it.
    root: &'static str,
    /// Where that is in the list at the side
    chosen: Option<usize>,
    /// A row is marked now.
    is_marked: bool,
    /// What someone looks for, and what there is
    query: String,
    found: Vec<Found>,
    /// Which of these Enter leads to
    current: usize,
    /// An event was for us, and nobody else should get it.
    is_handled: bool,
    /// What is on the page of the sidebar, and on the one inside it
    parts: Parts,
    inner: Parts,
    /// What is above the page inside one, and doesn't scroll with it
    pinned: Parts,
    side: Parts,
    menu: Parts,
    /// The items of the menu Edit
    edit: Parts,
}

impl App {
    fn new(out: SharedOut) -> Self {
        let settings = Settings::default();
        out.batch(|em| {
            em.observe_many(&["appearance", "key-bindings"])?;
            em.observe_many(&hardware::KINDS)?;
            em.observe_many(&defaults::OBSERVED)?;
            em.observe_many(&privacy::OBSERVED)?;
            em.observe_many(&tray::OBSERVED)?;
            em.observe(programs::OBSERVED)?;
            em.observe(components::OBSERVED)?;
            em.observe_many(&wallpapers::OBSERVED)?;
            em.observe_many(&speech::OBSERVED)?;
            em.observe(unlock::OBSERVED)?;
            em.observe(themes::OBSERVED)?;
            em.observe(finding::OBSERVED)?;
            em.observe(display::OBSERVED)?;
            em.observe(byo_kit::formats::OBSERVED)?;
            em.observe(screens::OBSERVED)?;
            em.observe_many(&neighbors::OBSERVED)?;
            em.observe_many(&controllers::OBSERVED)?;
            em.upsert("app", "main", &[val("app-id", APP)])
        });
        let account = Account::new(out.clone());
        settings.start(&out);
        let typing = Typing::default();
        typing.start(&out);
        let writing = Writing::default();
        writing.start(&out);
        let mut findable = Findable::new(
            out.clone(),
            byo_kit::here!(),
            byo_kit::tr_later!("Settings"),
            "byo-preferences",
        );
        findable.set(pages::findable(false));
        Self {
            out,
            account,
            index: Index::new(),
            findable,
            look: Domain::default(),
            keys: Domain::default(),
            display: Domain::default(),
            screens: Displays::default(),
            neighbors: Neighbors::default(),
            controllers: Controllers::default(),
            saver: saver::Options::default(),
            devices: Devices::default(),
            is_dragged: false,
            settings,
            facts: byo_about::facts(),
            is_open: false,
            icon_themes: looks::icon_themes(),
            themes: Themes::default(),
            colors: colors::Sheet::default(),
            hardware: Hardware::default(),
            typing,
            writing,
            speech: Speech::default(),
            unlock: Unlock::default(),
            spelling: Spelling::new(dictionaries()),
            defaults: Defaults::default(),
            privacy: Privacy::default(),
            programs: Programs::default(),
            components: Components::default(),
            lists: tray::Lists::default(),
            wallpapers: Wallpapers::default(),
            gallery: Gallery::default(),
            files: Vec::new(),
            place: Place::page(pages::FIRST),
            is_in_page: false,
            width: 0.0,
            entered: Place::default(),
            forward: None,
            root: "",
            chosen: None,
            is_marked: false,
            query: String::new(),
            found: Vec::new(),
            current: 0,
            is_handled: false,
            parts: Parts::default(),
            inner: Parts::default(),
            pinned: Parts::default(),
            side: Parts::default(),
            menu: Parts::default(),
            edit: Parts::default(),
        }
    }

    /// Open the window, or show it if it is there.
    fn open(&mut self, seat: Option<&str>) {
        let name = WINDOW;
        if std::mem::replace(&mut self.is_open, true) {
            let seat: Vec<Prop> = seat.map(|s| val("seat", s)).into_iter().collect();
            return self.out.batch(|em| em.message("activate", name, &seat));
        }
        let window = [
            val("title", tr!("Settings")),
            val("app-id", APP),
            val("width", "800"),
            val("height", "640"),
            val("min-width", "340"),
            val("min-height", "300"),
            val("decorations", "overlay"),
            val("bar-height", "toolbar"),
            // The list at the side has all that is in them.
            val("menus", "button"),
        ];
        let mut page = Page::new(());
        page.put_with("app-window", name, &window, |page| {
            let keys = [
                val("class", BODY),
                val("events", "keydown,resize"),
                flag("focusable"),
                flag("autofocus"),
            ];
            page.put_with("view", "body", &keys, |page| {
                let nav = [
                    val("route", self.route()),
                    val("toolbar", "bar-top"),
                    val("panes", "both"),
                    val("name", APP),
                    val("sidebar-width", "220"),
                    val("class", "w-full h-full"),
                ];
                page.put_with("navigation-view", "nav", &nav, |page| {
                    page.slot("sidebar", |page| {
                        page.view("side-all", split::side_class(Panes::Both), |page| {
                            split::phone_bar(page, name, tr!("Settings"));
                            page.view("side-below", split::SIDE_BELOW, |page| {
                                side::draw_field(page);
                                side::draw_list(page);
                            });
                        });
                    });
                    page.view("right", "w-full h-full flex-col", |page| {
                        let class = "w-full h-safe-top-or-toolbar px-safe-top-or-toolbar shrink-0";
                        let bar = [val("name", APP), val("window", name), val("class", class)];
                        page.put("toolbar", "bar-top", &bar);
                        let below = [
                            val("class", "w-full flex-1 min-h-0 flex-col"),
                            // The toolbar is next to the buttons of the window already.
                            val("safe-area", "0 inherit inherit"),
                            val("safe-corners", "0 0 inherit inherit"),
                        ];
                        page.put_with("view", "steps", &below, |_| ());
                    });
                });
            });
        });
        side::draw_menus(&mut page);
        page.send(&self.out);
        self.root = "";
        self.width = 0.0;
        self.side.clear();
        self.menu.clear();
        self.edit.clear();
        self.query.clear();
        self.entered = Place::default();
        self.draw();
    }

    /// Whether there is space for the list and a page next to each other
    fn is_wide(&self) -> bool {
        match self.width > 0.0 {
            true => self.width >= WIDE,
            false => !device::is_phone(WINDOW),
        }
    }

    fn panes(&self) -> Panes {
        Panes::of(
            self.is_wide() || !self.is_in_page,
            self.is_wide() || self.is_in_page,
        )
    }

    /// The pages in the sidebar, as far as there is something on them
    fn pages(&self) -> Vec<&'static Info> {
        let pages = PAGES.iter().filter(|p| p.parent().is_none());
        pages.filter(|p| self.has(p.name)).collect()
    }

    fn has(&self, page: &str) -> bool {
        match page {
            // Neither of them is there on a phone, nor the other way around.
            pages::WORKSPACE | saver::NAME | "dock" | "windows" | "pointer"
                if devices::on_phone() =>
            {
                false
            }
            home::NAME => devices::on_phone(),
            privacy::SANDBOXES => self.privacy.has_sandboxes(),
            writing::NAME => self.writing.is_there(),
            speech::NAME => self.speech.can_read(),
            speech::DICTATION => self.speech.can_listen(),
            pages::INPUT => self.typing.is_there(),
            components::NAME => self.components.is_there(),
            page if account::has(page) => self.account.has_page(page),
            wallpapers::NAME => self.wallpapers.is_there(),
            // When the display goes off is there, which doesn't depend on what the computer has.
            "power" if self.look.id.is_some() && !devices::on_phone() => true,
            page => self.hardware.has(page),
        }
    }

    fn has_place(&self, place: &Place) -> bool {
        match (place.page, place.of.as_str()) {
            (page, "") => self.has(page),
            (page, _) if account::has(page) => self.account.is_there(place),
            (programs::NAME, app) => self.programs.has(app, &self.privacy, &self.defaults),
            (_, permission) => self.privacy.has(permission),
        }
    }

    fn title_of(&self, place: &Place) -> String {
        match (place.page, place.of.as_str()) {
            (_, "") => place.info().shown_title().to_owned(),
            (page, _) if account::has(page) => self.account.title(place),
            (programs::NAME, app) => self.programs.label(app, &self.privacy),
            (_, permission) => self.privacy.label(permission).to_owned(),
        }
    }

    /// The page to show: what someone wants, or else what it is in, or the first one
    fn shown(&self) -> Place {
        let mut place = Some(self.place.clone());
        while let Some(wanted) = place {
            if self.has_place(&wanted) {
                return wanted;
            }
            place = wanted.parent();
        }
        Place::page(pages::FIRST)
    }

    /// Whether something about components is on a page
    fn shows_components(&self, place: &Place) -> bool {
        let is_about = [
            "looks",
            components::NAME,
            pages::SPELLING,
            pages::INPUT,
            speech::NAME,
            speech::DICTATION,
        ];
        is_about.contains(&place.page) || place.page == programs::NAME && !place.of.is_empty()
    }

    fn reveal(&self, page: &mut Page) {
        if let Some(index) = self.chosen {
            page.message("reveal", side::LIST, &[val("index", index.to_string())]);
        }
    }

    fn draw(&mut self) {
        self.settings.finish_step();
        if !self.is_open {
            return;
        }
        let pages = self.pages();
        let place = self.shown();
        let root = place.root();
        let is_new = self.entered != place;
        // It is where it was then.
        let is_back = self.entered.parent().as_ref() == Some(&place);
        if is_new {
            self.entered = place.clone();
            self.is_marked = false;
            self.hardware.enter(place.page, &self.out);
            self.account.enter(&place);
            if place.page == "desktop" {
                self.files = desktop::in_folders();
            }
            if root.name == programs::NAME {
                self.defaults.enter();
                self.defaults.refresh(&self.out);
            }
            if place.page == writing::NAME {
                self.writing.enter(&self.out);
            }
            if place.page == speech::NAME {
                self.speech.enter(&self.out);
            }
            if place.page == "lock" {
                self.unlock.enter(&self.out);
            }
            if self.shows_components(&place) {
                self.components.enter(&self.out);
            }
        }
        if is_new && place.page != wallpapers::NAME {
            self.wallpapers.leave(&self.out);
        }
        let (side, chosen) = match self.query.trim() {
            "" => {
                let all = side::pages(&pages, |i, id| self.account.draw_row(i, id));
                (all, side::place_of(&pages, root.name))
            }
            query => {
                // Something can have come or gone.
                self.found = pages::search(query, self.singles(), |found| self.is_there(found));
                self.current = self.current.min(self.found.len().saturating_sub(1));
                // The one that Enter leads to
                let chosen = (!self.found.is_empty()).then_some(self.current);
                (side::found(&self.found), chosen)
            }
        };
        let has_themes = place.page == "looks" && !self.themes.is_empty();
        if has_themes {
            self.themes.load(&self.look.props, &self.out);
        }
        let mut page = Page::new(());
        let title = self.title_of(&place);
        let nav = [
            val("route", self.route()),
            val("title", &*title),
            val("toolbar", "bar-top"),
        ];
        page.patch("navigation-view", "nav", &nav);
        let panes = self.panes();
        split::show_in(&mut page, "nav", panes);
        let side_class = split::side_class(panes);
        page.patch("view", "side-all", &[val("class", side_class)]);
        // Searching draws pages that nobody sees.
        self.gallery.begin();
        self.draw_steps(&place, &title, &mut page);
        self.gallery.finish();
        // On a phone, the list is all that one sees then, and a tap opens the same page again.
        let is_only_list = device::is_phone(WINDOW) && !self.is_in_page && self.query.is_empty();
        let chosen = chosen.filter(|_| !is_only_list);
        let chosen = chosen.map_or(String::new(), |i| i.to_string());
        page.patch("source-list", side::LIST, &[val("selected", &*chosen)]);
        self.side
            .update_in("source-list", side::LIST, side, &mut page);
        let ways = side::Ways {
            back: self.can_go_back(),
            forward: self.forward.is_some(),
        };
        let is_open_page = if place.of.is_empty() { place.page } else { "" };
        let menu = side::menu(&pages, |info| self.has(info.name), is_open_page, ways);
        self.menu
            .update_in("menu-item", "title-go", menu, &mut page);
        self.draw_edit(&mut page);
        if is_new {
            if !is_back {
                let which = match place.parent() {
                    Some(_) => "inner",
                    None => "content",
                };
                let view = format!("{which}-{}-scroll", root.name);
                page.message("scroll-to", &view, &[val("y", "0")]);
            }
            self.chosen = chosen.parse().ok();
            self.reveal(&mut page);
        }
        self.hardware.update_sheet(&mut page);
        self.themes
            .update_sheet(&self.look.props, &self.settings, &mut page);
        if let Some((field, seat)) = self.hardware.focus.take() {
            page.focus(&field, &seat);
        }
        self.controllers.draw_sheet(&self.settings, &mut page);
        self.saver.draw(&self.settings, &mut page);
        page.send(&self.out);
        if has_themes {
            self.themes.clean(&self.out);
        }
    }

    /// The page of the sidebar, and the one inside it, which slides over it
    fn draw_steps(&mut self, place: &Place, title: &str, page: &mut Page) {
        let root = place.root();
        let is_inside = place.parent().is_some();
        let steps = format!("steps-{}", root.name);
        let (content, inner) = (
            format!("content-{}", root.name),
            format!("inner-{}", root.name),
        );
        // A new one, so that nothing slides between pages next to each other
        if self.root != root.name {
            if !self.root.is_empty() {
                page.remove("navigation-view", &format!("steps-{}", self.root));
            }
            self.root = root.name;
            self.parts.clear();
            self.inner.clear();
            self.pinned.clear();
            self.programs.forget();
            page.patch_with("view", "steps", |page| {
                let props = [
                    val("toolbar", "bar-top"),
                    val("sidebar-title", root.shown_title()),
                    val("title", title),
                    val("panes", if is_inside { "content" } else { "sidebar" }),
                    val("class", "w-full h-full"),
                    // The one around it has the route.
                    flag("private"),
                ];
                page.put_with("navigation-view", &steps, &props, |page| {
                    page.slot("sidebar", |page| {
                        page.scroll(&content, "w-full h-full", CONTENT, |_| ());
                    });
                    page.view(
                        &format!("{inner}-column"),
                        "w-full h-full flex flex-col",
                        |page| {
                            // What stays while the rest scrolls
                            page.view(
                                &format!("{inner}-top"),
                                "w-full shrink-0 flex flex-col",
                                |_| (),
                            );
                            page.scroll(&inner, "w-full flex-1 min-h-0", CONTENT, |_| ());
                        },
                    );
                });
            });
        } else {
            // In another language, perhaps
            page.patch(
                "navigation-view",
                &steps,
                &[val("sidebar-title", root.shown_title())],
            );
        }
        // Pages of `account.rs` can have the same objects, and only know about one place at a time. So the other of the two is
        // empty, and is so first.
        let is_alone = account::has(root.name);
        if is_alone && !is_inside {
            self.inner.update(&inner, Vec::new(), page);
        }
        let below = (!is_alone || !is_inside).then(|| self.part_of(&Place::page(root.name)));
        self.parts
            .update(&content, below.into_iter().collect(), page);
        // While it slides away, it stays as it was.
        if is_inside {
            let part = self.part_of(place);
            self.inner.update(&inner, vec![part], page);
            let pinned = (place.page == saver::NAME && self.look.id.is_some()).then(|| {
                Part::new("view", "saver-top".to_owned(), |id, page| {
                    saver::draw_top(id, &self.settings, page);
                })
            });
            self.pinned
                .update(&format!("{inner}-top"), pinned.into_iter().collect(), page);
            page.patch("navigation-view", &steps, &[val("title", title)]);
        }
        split::show_in(page, &steps, Panes::of(!is_inside, is_inside));
    }

    fn part_of(&self, place: &Place) -> Part {
        Part::new("view", format!("page-{}", place.name()), |id, page| {
            let mut props = vec![val("class", "w-full shrink-0 flex flex-col gap-2")];
            // Apps can't press these switches for people.
            let is_about_apps = matches!(
                place.page,
                privacy::NAME | privacy::SANDBOXES | "notifications"
            );
            let is_about_apps = is_about_apps || !place.of.is_empty() || account::has(place.page);
            flag_if(&mut props, "only-people", is_about_apps);
            page.put_with("view", id, &props, |page| self.draw_page(place, page));
        })
    }

    /// What the row that leads to a page says about it
    fn value_of(&self, page: &str) -> String {
        let on = |is_on: bool| if is_on { tr!("On") } else { tr!("Off") }.to_owned();
        match page {
            pages::SPELLING => {
                let spelling = self.settings.get("text-spelling");
                on(!matches!(spelling, "off" | "false"))
            }
            speech::DICTATION => on(self.settings.is("dictation-enabled")),
            page if let Some(is_on) = access::is_on(page, &self.settings) => on(is_on),
            page => self.hardware.summary(page),
        }
    }

    /// Rows that lead to the pages inside one
    fn draw_links(&self, name: &str, page: &mut Page) {
        let mut inside = pages::all_inside(name);
        inside.retain(|info| self.has(info.name));
        if inside.is_empty() {
            return;
        }
        parts::card(&format!("inside-{name}"), "", page, |page| {
            for info in inside {
                let value = self.value_of(info.name);
                parts::link(info.name, info.icon, info.shown_title(), &value, page);
            }
        });
    }

    fn draw_page(&self, place: &Place, page: &mut Page) {
        match (place.page, place.of.as_str()) {
            (account::TOGETHER, _) => self.account.draw_together(&self.settings, page),
            (name, _) if account::has(name) => self.account.draw(page),
            (name, "") => self.draw_named(name, page),
            (programs::NAME, app) => {
                (self.programs).draw_app(app, &self.privacy, &self.defaults, page);
                let label = self.programs.label(app, &self.privacy);
                self.components.draw_used(&label, page);
            }
            (_, permission) => self.privacy.draw_one(permission, false, page),
        }
    }

    fn draw_named(&self, name: &str, page: &mut Page) {
        let is_from_others = matches!(name, "wifi" | "printers" | "users" | "storage")
            || matches!(name, "network" | "bluetooth" | "sound" | "power" | "apps")
            || matches!(name, privacy::NAME | programs::NAME | components::NAME)
            || matches!(name, privacy::SANDBOXES | pages::GENERAL | pages::WORKSPACE);
        if self.look.id.is_none() && !is_from_others && name != "about" {
            let text = tr!("Settings aren’t available because byo-settings isn’t running");
            // The page before is there, too.
            return page.text(&format!("nobody-{name}"), text, "text-sm text-fg-muted");
        }
        match name {
            "looks" => {
                looks::draw(
                    &self.look.props,
                    &self.themes,
                    &self.icon_themes,
                    &self.settings,
                    page,
                );
                // Such as the font that it was made for
                let theme = self.themes.of(&self.look.props);
                if let Some(name) = theme.and_then(|t| get(t, "name")) {
                    self.components.draw_used(&format!("{name} theme"), page);
                }
            }
            "pointer" => pointer::draw(&self.look.props, page),
            "desktop" => {
                let (web, gallery, files) = (&self.wallpapers, &self.gallery, &self.files);
                let (theme, look) = (self.theme(), &self.look.props);
                desktop::draw(&self.settings, web, gallery, files, theme, look, page);
            }
            wallpapers::NAME => self
                .wallpapers
                .draw_page(&self.settings, &self.gallery, page),
            saver::NAME => saver::draw(&self.settings, &self.gallery, self.theme(), page),
            "display" => {
                display::draw(&self.display.props, &self.screens, &self.settings, page);
                self.neighbors.draw(&self.settings, page);
                self.screens.draw_devices(&self.settings, page);
            }
            home::NAME => home::draw(&self.settings, page),
            "dock" => {
                dock::draw(self.themes.of(&self.look.props), &self.settings, page);
                self.lists.draw(page);
            }
            "windows" => windows::draw(self.themes.of(&self.look.props), &self.settings, page),
            pages::GENERAL | pages::WORKSPACE => self.draw_links(name, page),
            pages::KEYBOARD => {
                if devices::on_desktop() {
                    keys::draw(&self.keys.props, page);
                }
                self.draw_links(name, page);
                // Few phones have one, so what they always have comes first.
                if devices::on_phone() {
                    keys::draw(&self.keys.props, page);
                }
            }
            controllers::NAME => self.controllers.draw(&self.settings, page),
            pages::SCREEN_KEYS => screen_keys::draw(&self.settings, &self.typing, page),
            pages::INPUT => {
                self.typing.draw(page);
                self.components.draw_used("Keyboard", page);
            }
            pages::SPELLING => {
                (self.spelling).draw(self.settings.get("text-spelling"), page);
                self.components.draw_used("Text fields", page);
            }
            "apps" => self.defaults.draw(page),
            privacy::NAME => {
                self.privacy.draw(page);
                self.account.draw_receiving(page);
                self.draw_links(name, page);
            }
            privacy::SANDBOXES => self.privacy.draw_sandboxes(page),
            programs::NAME => {
                self.draw_links(name, page);
                self.components.draw_link(page);
                programs::draw_tabs(&self.settings, page);
                self.programs.draw_background(&self.settings, page);
                self.programs.draw(&self.privacy, &self.defaults, page);
            }
            "notifications" => {
                others::draw_notifications(&self.settings, &self.privacy, &self.programs, page);
            }
            "clipboard" => others::draw_clipboard(&self.settings, page),
            "files" => {
                let has_others = self.account.has_others();
                others::draw_files(&self.settings, &self.index, has_others, page);
            }
            "capture" => others::draw_capture(&self.settings, page),
            "lock" => {
                self.unlock.draw(page);
                others::draw_lock(&self.settings, page);
            }
            writing::NAME => self.writing.draw(page),
            speech::NAME => {
                self.speech.draw(&self.settings, page);
                self.components.draw_used("Speech", page);
            }
            speech::DICTATION => {
                self.speech.draw_dictation(&self.settings, page);
                self.components.draw_used("Dictation", page);
            }
            components::NAME => self.components.draw(page),
            name if access::is_on(name, &self.settings).is_some() => {
                access::draw(name, &self.settings, self.speech.voices(), page);
            }
            "about" => about::draw(&self.facts, page),
            "clock" => self.hardware.draw_clock(&self.settings, page),
            "region" => self.hardware.draw_region(&self.settings, page),
            pages::ACCESSIBILITY => {
                system::draw_accessibility(&self.look.props, &self.keys.props, page);
                self.draw_links(name, page);
            }
            name => {
                self.hardware.draw(name, page);
                if name == "power" && self.look.id.is_some() {
                    saver::draw_sleep(&self.settings, self.hardware.has_battery(), page);
                }
                if name == "storage" {
                    self.components.draw_link(page);
                }
            }
        }
    }

    /// The ID and the name of the theme that is on, if any
    fn theme(&self) -> Option<(&str, &str)> {
        let theme = self.themes.of(&self.look.props)?;
        Some((get(theme, "theme")?, get(theme, "name")?))
    }

    /// Whether something can be seen, as many rows depend on others, or on what the computer has
    fn is_there(&self, found: &Found) -> bool {
        self.has_place(&found.place)
            && found
                .row
                .is_none_or(|row| self.object_of(&found.place, row).is_some())
    }

    /// The pages about single apps and permissions, and what they are called
    fn singles(&self) -> Vec<(Place, String)> {
        let apps = self.programs.all(&self.privacy, &self.defaults).into_iter();
        let apps = apps.map(|app| (Place::app(&app.name), app.label));
        let permissions = self.privacy.names().into_iter().map(|name| {
            let label = self.privacy.label(name).to_owned();
            (Place::permission(name), label)
        });
        // There is a page about this one already.
        let permissions = permissions.filter(|(place, _)| place.of != "notifications");
        apps.chain(permissions).collect()
    }

    /// The object for something on a page, which is a row or a whole group, if it is there
    fn object_of(&self, on: &Place, row: &str) -> Option<(&'static str, String)> {
        let mut page = Page::new(());
        self.draw_page(on, &mut page);
        let all = String::from_utf8_lossy(&page.commands);
        let places = [
            ("form-row", format!("{row}-row")),
            ("form-group", row.to_owned()),
        ];
        let is_there = |(kind, id): &(_, _)| all.contains(&format!("+{kind} {id} "));
        places.into_iter().find(is_there)
    }

    fn go(&mut self, name: &str) {
        if let Some(place) = Place::find(name) {
            self.go_to_place(place);
        }
    }

    fn go_to_place(&mut self, place: Place) {
        self.place = place;
        self.is_in_page = true;
        self.forward = None;
        // Also if it is shown already: this looks for networks again.
        self.entered = Place::default();
        self.draw();
    }

    fn route(&self) -> String {
        let place = self.shown();
        let of = Some(&*place.of).filter(|of| !of.is_empty());
        routes::of(std::iter::once(place.page).chain(of))
    }

    /// Go to a route that anyone can have written. Returns whether there is such a place.
    fn go_to_route(&mut self, route: &str) -> bool {
        let page = |name: &str| pages::find(name).map(|info| Place::page(info.name));
        let place = match routes::parts(route).as_deref() {
            Some([]) => page(pages::FIRST),
            Some([name]) => page(name),
            Some([name, of]) => page(name).map(|page| Place {
                of: of.clone(),
                ..page
            }),
            _ => None,
        };
        let Some(place) = place.filter(|p| self.has_place(p)) else {
            return false;
        };
        self.go_to_place(place);
        true
    }

    fn go_to_address(&mut self, url: &str) {
        let Some(place) = Place::of_address(url) else {
            return;
        };
        let is_account = account::has(place.page) && place.page != account::TOGETHER;
        self.go_to_place(place);
        if is_account {
            // It knows who and what there is, and may have to wait for that.
            self.account.pages.open_address(url);
            self.follow();
        }
    }

    /// Go where the pages about the account and people have gone by themselves, such as to someone new.
    fn follow(&mut self) {
        if let Some(place) = self.account.take_move(self.place.page) {
            self.go_to_place(place);
        }
    }

    /// Time goes on, which some pages show.
    fn tick(&mut self) {
        self.account.tick();
        self.follow();
        if self.account.has_changed() {
            self.draw();
        }
    }

    /// The next page in the sidebar, or the one before
    fn go_by(&mut self, step: isize) {
        let pages = self.pages();
        let root = self.entered.root().name;
        let at = pages.iter().position(|p| p.name == root);
        let at = at.unwrap_or(0).saturating_add_signed(step);
        self.go(pages[at.min(pages.len() - 1)].name);
    }

    fn can_go_back(&self) -> bool {
        self.entered.parent().is_some() || self.panes() == Panes::Rest
    }

    /// To the page that leads to this one, or to the list if there is only space for that
    fn go_back(&mut self) {
        match self.entered.parent() {
            Some(parent) => {
                self.forward = Some(self.entered.clone());
                self.place = parent;
            }
            None => self.is_in_page = false,
        }
        self.draw();
    }

    /// To the one that someone has gone back from
    fn go_forward(&mut self) {
        if let Some(place) = self.forward.take() {
            self.go_to_place(place);
        }
    }

    /// Show something that was found, and mark it for a moment.
    fn go_to(&mut self, i: usize) {
        let Some(found) = self.found.get(i).cloned() else {
            return;
        };
        self.current = i;
        self.go_to_place(found.place.clone());
        if let Some(row) = found.row {
            self.mark(&found.place, row);
        }
    }

    /// Bring a row or a group into view, and mark a row for a moment.
    fn mark(&mut self, on: &Place, row: &str) {
        let Some((kind, row)) = self.object_of(on, row) else {
            return;
        };
        if kind == "form-group" {
            return self
                .out
                .batch(|em| em.message("reveal", &row, &[] as &[Prop]));
        }
        self.is_marked = true;
        self.out.batch(|em| {
            em.patch_with("form-row", &row, &[], |em| {
                let class = "absolute -left-2 -right-2 inset-y-0 rounded-lg bg-accent/15 \
                             pointer-events-none";
                em.upsert("view", "marked", &[val("class", class)])
            })?;
            em.upsert("timer", "marked-time", &[val("delay", MARKED)])?;
            em.message("reveal", &row, &[] as &[Prop])
        });
    }

    fn look_for(&mut self, text: &str) {
        text.clone_into(&mut self.query);
        self.current = 0;
        // The field gets what is in it from us, so that it can be cleared.
        self.out
            .batch(|em| em.patch("text-field", "find", &[val("value", text)]));
        self.draw();
    }

    /// A key while someone is in the field to search in. Returns whether it was for what is below that.
    fn find_key(&mut self, key: &str) -> bool {
        if self.query.trim().is_empty() {
            return false;
        }
        let last = self.found.len().saturating_sub(1);
        match key {
            "ArrowDown" => self.current = (self.current + 1).min(last),
            "ArrowUp" => self.current = self.current.saturating_sub(1),
            "Enter" => {
                self.go_to(self.current);
                return true;
            }
            "Escape" => {
                self.look_for("");
                return true;
            }
            _ => return false,
        }
        self.draw();
        if !self.found.is_empty() {
            let at = val("index", self.current.to_string());
            self.out.batch(|em| em.message("reveal", side::LIST, &[at]));
        }
        true
    }

    /// The field is only there while the sidebar is.
    fn focus_field(&mut self, seat: &str) {
        self.is_in_page = false;
        self.draw();
        let mut page = Page::new(());
        page.focus("find", seat);
        page.send(&self.out);
    }

    /// Another of our apps. It is an `application` object of `byo-apps`.
    fn launch(&mut self, app: &str, by: &[Prop]) {
        let props = opening::asked_by(by);
        let target = format!("apps:byo-{app}");
        self.hardware.launch(target, &props, &self.out);
    }

    /// The settings of one of the pages. Returns whether it was about one.
    fn change(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let out = &self.out;
        if self.spelling.dictionaries.event(kind, id, out) {
            return true;
        }
        let spelling = self.settings.get("text-spelling");
        if let Some(new) = self.spelling.event(kind, id, props, spelling) {
            self.settings.set("text-spelling", &new, out);
            return true;
        }
        if let ("press", Some(wish)) = (kind, byo_kit::help::wanted(props)) {
            self.defaults.open_with(&wish, out);
            return true;
        }
        if let Some(url) = self.wallpapers.event(kind, id, props, &self.settings, out) {
            if let Some(url) = url {
                self.defaults.open(&url, out);
            }
            return true;
        }
        if display::event(kind, id, props, &self.display.props, out) {
            return true;
        }
        let colors = self.settings.get("display-colors").to_owned();
        if let Some(colors) = display::changed_inks(kind, id, props, &colors) {
            self.settings.set("display-colors", &colors, out);
            return true;
        }
        if let Some(size) = display::chosen(kind, id, props, &self.display.props) {
            self.settings.set("display-scale", &size, out);
            self.screens.forget_size(&mut self.settings, out);
            return true;
        }
        let before = match kind {
            "change" | "press" | "reorder" => self.others(),
            _ => Vec::new(),
        };
        let is_about = self.account.event(kind, id, props)
            || self.programs.event(kind, id, props)
            || programs::switched(kind, id, props, &mut self.settings, out)
            || self.hardware.event(kind, id, props, out)
            || self.typing.event(kind, id, props, out)
            || self.writing.event(kind, id, props, out)
            || self.speech.event(kind, id, props, &self.settings, out)
            || self.unlock.event(kind, id, props, out)
            || self.components.event(kind, id, out)
            || self.defaults.event(kind, id, props, out)
            || self.privacy.event(kind, id, props, out)
            || self.neighbors.event(kind, id, props, out)
            || self.screens.event(kind, id, props, &mut self.settings, out)
            || access::event(kind, id, props, &mut self.settings, out)
            || home::event(kind, id, props, &mut self.settings, out)
            || self.gallery.event(kind, id)
            || (self.saver).event(kind, id, props, &mut self.settings, out)
            || saver::event(kind, id, props, &mut self.settings, out)
            || (self.controllers).event(kind, id, props, &mut self.settings, out)
            || screen_keys::event(kind, id, props, &mut self.settings, out)
            || desktop::event(kind, id, props, &self.files, &mut self.settings, out)
            || dock::event(kind, id, props, &mut self.settings, out)
            || self.lists.event(kind, id, props, &mut self.settings, out)
            || self.settings.event(kind, id, props, out);
        // Someone else has changed these.
        let is_heard = kind == "change" && (id.starts_with("input-") || id.starts_with("write-"));
        if is_about && !is_heard {
            self.note_others(before);
        }
        is_about
    }

    /// Something about a dictionary. Returns whether to go on, as it could have been what kept us from ending.
    fn heard(&mut self, said: Said) -> bool {
        let value = self.settings.get("text-spelling");
        let new = self.spelling.hear(said, value, dictionaries, &self.out);
        if let Some(new) = new {
            self.settings.set("text-spelling", &new, &self.out);
        }
        self.draw();
        self.is_open || self.spelling.dictionaries.is_busy()
    }

    /// Something from the menu bar or a key
    fn act(&mut self, name: &str, seat: &str) -> bool {
        match name {
            "close" => return self.close(),
            "find" => self.focus_field(seat),
            "previous" => self.go_by(-1),
            "next" => self.go_by(1),
            "back" if self.can_go_back() => self.go_back(),
            "forward" => self.go_forward(),
            "undo" | "redo" => self.step(name == "undo"),
            _ => {}
        }
        true
    }

    /// Returns whether to go on.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let id = id.rsplit(':').next().unwrap_or(id);
        let seat = get(props, "seat");
        let dragged = (self.screens).drag(kind, id, props, &mut self.settings, &self.out);
        if let Some(has_changed) = dragged {
            self.is_dragged = kind == "pointerdown";
            if has_changed {
                self.draw();
            }
            return true;
        }
        let theme = self.themes.of(&self.look.props);
        if let Some(answered) = self.colors.event(kind, id, props, theme) {
            self.answer(answered);
            return true;
        }
        let look = &self.look.props;
        let scene = Scene {
            out: &self.out,
            is_light: get(look, "color-scheme") == Some("light"),
            from_web: self.wallpapers.shown(&self.settings),
        };
        let settings = &mut self.settings;
        let answered = (self.themes).sheet_event(kind, id, props, look, settings, &scene);
        if let Some(answered) = answered {
            // The arrows shouldn't scroll as well.
            self.is_handled = kind == "keydown";
            self.answer(answered);
            self.draw();
            return true;
        }
        if self.change(kind, id, props) {
            self.draw();
            return true;
        }
        if let Some(new) = windows::event(kind, id, &mut self.settings, &self.out) {
            self.set_props("appearance", &[new]);
            self.draw();
            return true;
        }
        let new = self.themes.event(kind, id, &self.look.props);
        let new = new.or_else(|| looks::event(kind, id, props, &self.out));
        if let Some(new) = new.or_else(|| pointer::event(kind, id, props, &self.out)) {
            self.set_props("appearance", &[new]);
            self.draw();
            return true;
        }
        if let Some(new) = keys::event(kind, id, props) {
            self.set_props("keys", &[new]);
            self.draw();
            return true;
        }
        match (kind, id) {
            ("keydown", _) => return self.key(id, props),
            ("select", side::LIST) => {
                let at = get(props, "selected").and_then(|i| i.parse::<usize>().ok());
                let is_finding = !self.query.trim().is_empty();
                match at {
                    Some(at) if is_finding => self.go_to(at),
                    Some(at) => {
                        if let Some(name) = side::page_at(&self.pages(), at) {
                            self.go(name);
                        }
                    }
                    None => {}
                }
            }
            ("input", "find") => self.look_for(get(props, "value").unwrap_or_default()),
            ("fire", "marked-time") => {
                if std::mem::take(&mut self.is_marked) {
                    self.out.batch(|em| em.destroy("view", "marked"));
                }
            }
            ("navigate", "nav") => {
                self.is_handled = self.go_to_route(get(props, "route").unwrap_or_default());
            }
            ("back", "nav") => {
                self.is_in_page = false;
                self.draw();
            }
            ("back", id) if id.starts_with("steps-") => self.go_back(),
            ("resize", "body") => {
                let before = self.panes();
                self.width = get(props, "width")
                    .and_then(|w| w.parse().ok())
                    .unwrap_or(0.0);
                if self.panes() != before {
                    self.draw();
                }
            }
            ("quit", "main") => {
                self.spelling.dictionaries.stop(&self.out);
                return false;
            }
            ("configure", "settings") => {
                if device::configured(WINDOW, props) {
                    self.draw();
                }
                if let (Some(width), Some(height)) = (get(props, "width"), get(props, "height")) {
                    let size = [val("width", width), val("height", height)];
                    let mut page = Page::new(());
                    page.patch("app-window", id, &size);
                    // There may be less space for the list than there was.
                    self.reveal(&mut page);
                    page.send(&self.out);
                }
            }
            ("activate", "main") => self.open(seat),
            ("open", "main") => {
                let url = get(props, "url");
                if let Some(id) = url.and_then(components::of_address) {
                    self.components.want(id);
                }
                self.go_to_address(url.unwrap_or_default());
                self.open(seat);
            }
            ("action", "main") => {
                if let Some("config") = get(props, "name") {
                    self.launch("config-editor", props)
                }
            }
            ("activate", "settings") => {
                let mut page = Page::new(());
                page.focus("body", seat.unwrap_or_default());
                page.send(&self.out);
            }
            ("activate", id) => {
                if let Some(name) = id.strip_prefix("do-") {
                    return self.act(name, seat.unwrap_or_default());
                } else if let Some(name) = id.strip_prefix("to-") {
                    self.go(name);
                }
            }
            ("press", "search-rebuild") => self.index.rebuild(&self.out),
            ("press", "launch-mixer") => self.launch("mixer", props),
            ("press", "launch-disk-usage") => self.launch("disk-usage", props),
            ("press", "launch-disk-utility") => self.launch("disk-utility", props),
            ("press", id) if id.starts_with("link-") => self.go(&id["link-".len()..]),
            ("press", "launch-device") => self.launch("device-info", props),
            ("press", "launch-licenses") => self.launch("licenses", props),
            ("press", "launch-config") => self.launch("config-editor", props),
            ("press", "launch-font-book") => self.launch("font-book", props),
            ("press", id) if id.starts_with("manage-") => {
                self.components.want(&id["manage-".len()..]);
                self.go(components::NAME);
            }
            ("press", "launch-clipboard") => {
                let mut asked = vec![val("action", "settings")];
                asked.extend(opening::asked_by(props));
                let app = "apps:byo-clipboard-history".to_owned();
                self.hardware.launch(app, &asked, &self.out);
            }
            ("press", id) => {
                if let Some((app, action)) = self.programs.pressed(id) {
                    let mut asked = vec![action];
                    asked.extend(opening::asked_by(props));
                    self.hardware.launch(app, &asked, &self.out);
                }
            }
            ("close", "settings") => return self.close(),
            _ => {}
        }
        true
    }

    /// Returns whether to go on.
    fn key(&mut self, id: &str, props: &[Prop]) -> bool {
        let key = get(props, "key").unwrap_or_default();
        let has_command = has(props, "mod-meta") || has(props, "mod-ctrl");
        let name = match (id, key) {
            ("find-box", key) => {
                self.is_handled = !has_command && self.find_key(key);
                return true;
            }
            ("body", "w") if has_command => "close",
            ("body", "f") if has_command => "find",
            // Fields have undone something of their own then.
            ("body", "z" | "Z") if has_command && has(props, "mod-shift") => "redo",
            ("body", "z") if has_command => "undo",
            ("body", "[") if has_command => "back",
            ("body", "]") if has_command => "forward",
            ("body", "Escape") if self.can_go_back() => "back",
            ("body", "ArrowDown") => "next",
            ("body", "ArrowUp") => "previous",
            _ => return true,
        };
        self.is_handled = true;
        self.act(name, get(props, "seat").unwrap_or_default())
    }

    /// Returns whether to go on.
    fn close(&mut self) -> bool {
        self.is_open = false;
        self.account.leave();
        self.colors.forget();
        self.hardware.leave(&self.out);
        self.controllers.close(&self.out);
        self.saver.close(&self.out);
        self.wallpapers.leave(&self.out);
        self.gallery.forget(&self.out);
        self.out.batch(|em| {
            em.destroy("app-window", "settings")?;
            em.destroy("menu", "main-menu")
        });
        self.themes.forget();
        self.spelling.dictionaries.is_busy()
    }

    /// The language may be another one. This is what isn't drawn again with everything else.
    fn speak(&mut self) {
        self.findable.set(pages::findable(self.account.is_ready()));
        self.account.pages.speak();
        if !self.is_open {
            return;
        }
        let mut page = Page::new(());
        page.patch("app-window", WINDOW, &[val("title", tr!("Settings"))]);
        side::speak(&mut page);
        side::draw_menus(&mut page);
        page.send(&self.out);
        // `draw_menus` has made the menu Edit without what is in it.
        self.menu.clear();
        self.edit.clear();
    }

    /// Returns whether to go on.
    fn update(&mut self, commands: Vec<Command>) -> bool {
        let mut has_changed = self.programs.update(&commands);
        if byo_kit::formats::is_new(&commands) {
            self.speak();
            has_changed = true;
        }
        has_changed |= self.neighbors.update(&commands);
        has_changed |= self.controllers.update(&commands);
        let had_account = self.account.is_ready();
        self.account.set_time();
        for command in commands {
            if self.account.update(&command) {
                has_changed = true;
                continue;
            }
            self.devices.update(&command);
            if self.screens.update(&command) {
                has_changed = true;
                continue;
            }
            match command {
                Command::Event {
                    kind,
                    seq,
                    id,
                    props,
                } => {
                    let goes_on = self.event(kind.as_str(), &id, &props);
                    self.settings.finish_step();
                    let is_handled = std::mem::take(&mut self.is_handled);
                    let mut answer = Vec::new();
                    answer.extend(is_handled.then(|| val("handled", "true")));
                    let is_dragged = std::mem::take(&mut self.is_dragged);
                    answer.extend(is_dragged.then(|| val("capture", "true")));
                    self.out.batch(|em| em.ack(kind.as_str(), seq, &answer));
                    if !goes_on {
                        return false;
                    }
                }
                Command::Request {
                    kind,
                    seq,
                    targets,
                    props,
                } => {
                    let target = targets.first().map(|t| &**t).unwrap_or_default();
                    if !self.findable.answer(kind.as_str(), seq, target, &props) {
                        let answer = [val("error", "unhandled")];
                        self.out
                            .batch(|em| em.response(kind.as_str(), seq, &answer));
                    }
                }
                Command::Upsert { ref kind, .. }
                | Command::Patch { ref kind, .. }
                | Command::Destroy { ref kind, .. }
                    if &**kind == finding::OBSERVED =>
                {
                    self.index.update(command);
                    has_changed = true;
                }
                Command::Upsert { ref kind, .. }
                | Command::Patch { ref kind, .. }
                | Command::Destroy { ref kind, .. }
                    if hardware::KINDS.contains(&kind.as_ref()) =>
                {
                    self.hardware.update(command);
                    has_changed = true;
                }
                Command::Upsert { ref kind, .. }
                | Command::Patch { ref kind, .. }
                | Command::Destroy { ref kind, .. }
                    if defaults::OBSERVED.contains(&kind.as_ref()) =>
                {
                    if kind == "application" {
                        self.privacy.update(command.clone());
                    }
                    self.defaults.update(command);
                    self.hardware.has_help = self.defaults.can_open();
                    has_changed = true;
                }
                Command::Upsert { ref kind, .. }
                | Command::Patch { ref kind, .. }
                | Command::Destroy { ref kind, .. }
                    if privacy::OBSERVED.contains(&kind.as_ref()) =>
                {
                    self.privacy.update(command);
                    has_changed = true;
                }
                Command::Upsert { ref kind, .. }
                | Command::Patch { ref kind, .. }
                | Command::Destroy { ref kind, .. }
                    if kind == themes::OBSERVED =>
                {
                    self.themes.update(command);
                    self.follow_colors();
                    has_changed = true;
                }
                Command::Upsert { ref kind, .. }
                | Command::Patch { ref kind, .. }
                | Command::Destroy { ref kind, .. }
                    if tray::OBSERVED.contains(&kind.as_ref()) =>
                {
                    self.lists.update(command);
                    has_changed = true;
                }
                Command::Upsert { ref kind, .. } | Command::Destroy { ref kind, .. }
                    if wallpapers::OBSERVED.contains(&kind.as_ref()) =>
                {
                    self.wallpapers.update(command);
                    has_changed = true;
                }
                Command::Upsert { ref kind, .. } | Command::Destroy { ref kind, .. }
                    if kind == "input-methods" =>
                {
                    self.typing.update(command);
                    has_changed = true;
                }
                Command::Upsert { ref kind, .. } | Command::Destroy { ref kind, .. }
                    if speech::OBSERVED.contains(&kind.as_ref()) =>
                {
                    self.speech.update(command);
                    has_changed = true;
                }
                Command::Upsert { ref kind, .. }
                | Command::Patch { ref kind, .. }
                | Command::Destroy { ref kind, .. }
                    if kind == unlock::OBSERVED =>
                {
                    self.unlock.update(command);
                    has_changed = true;
                }
                Command::Upsert { ref kind, .. } | Command::Destroy { ref kind, .. }
                    if kind == writing::OBSERVED =>
                {
                    self.writing.update(command);
                    has_changed = true;
                }
                Command::Upsert { ref kind, .. } | Command::Destroy { ref kind, .. }
                    if kind == components::OBSERVED =>
                {
                    let is_shown = self.is_open && self.shows_components(&self.entered);
                    self.components.update(command, is_shown, &self.out);
                    has_changed = true;
                }
                Command::Response {
                    kind, seq, props, ..
                } => {
                    match kind.as_str() {
                        // It comes many times a second, and changes only one thing.
                        "level" => {
                            self.hardware.hear_level(&props, &self.out);
                            continue;
                        }
                        kind @ ("providers" | "models" | "allow") => {
                            self.writing.answer(kind, seq, &props, &self.out);
                        }
                        // They have numbers of their own.
                        kind @ ("apps" | "set-default") => self.defaults.answer(kind, seq, &props),
                        "decide" => self.privacy.answer(seq, &props),
                        // What was opened, and other wallpapers, are seen without this.
                        "open" | "next" | "arrange" => {}
                        "components" => self.components.answer(seq, &props),
                        kind if self.wallpapers.answer(kind, seq, &props) => {}
                        _ => self.hardware.answer(seq, &props, &self.out),
                    }
                    has_changed = true;
                }
                Command::Upsert { kind, id, props } => {
                    let own = match kind.as_ref() {
                        "appearance" => &mut self.look,
                        "key-bindings" => &mut self.keys,
                        display::OBSERVED => &mut self.display,
                        _ => continue,
                    };
                    own.props = props;
                    own.id = Some(id.to_string());
                    has_changed = true;
                }
                Command::Patch { kind, props, .. } => {
                    match kind.as_ref() {
                        "appearance" => self.look.patch(props),
                        "key-bindings" => self.keys.patch(props),
                        display::OBSERVED => self.display.patch(props),
                        _ => continue,
                    }
                    has_changed = true;
                }
                _ => {}
            }
        }
        self.account.set_picture(self.hardware.picture());
        has_changed |= self.account.has_changed();
        if self.account.is_ready() != had_account {
            self.findable.set(pages::findable(!had_account));
        }
        self.follow();
        if self.root == programs::NAME && self.is_open {
            self.defaults.refresh(&self.out);
        }
        if has_changed {
            self.devices.tell(&self.look.props);
            let is_here = self.is_open && self.entered.page == components::NAME;
            let wanted = is_here.then(|| self.components.take_wanted()).flatten();
            self.draw();
            if let Some(row) = wanted {
                self.mark(&Place::page(components::NAME), &row);
            }
        }
        true
    }
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let mut app = App::new(SharedOut::new(io::stdout()));
    app.go_to_address(&std::env::args().nth(1).unwrap_or_default());
    app.open(None);
    let (sender, inputs) = mpsc::channel();
    let said = sender.clone();
    app.spelling
        .dictionaries
        .tell(move |what| drop(said.send(Input::Dictionary(what))));
    let made = sender.clone();
    app.gallery
        .tell(move |all| drop(made.send(Input::Pictures(all))));
    std::thread::spawn(move || {
        byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
        let _ = sender.send(Input::Gone);
    });
    loop {
        let input = match app.account.pages.wait() {
            Some(time) => inputs.recv_timeout(time),
            None => inputs.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        let goes_on = match input {
            Ok(Input::Commands(commands)) => app.update(commands),
            Ok(Input::Dictionary(said)) => app.heard(said),
            Ok(Input::Pictures(made)) => {
                if app.gallery.add(made, &app.out) {
                    app.draw();
                }
                true
            }
            Err(RecvTimeoutError::Timeout) => {
                app.tick();
                true
            }
            Ok(Input::Gone) | Err(RecvTimeoutError::Disconnected) => {
                app.spelling.dictionaries.stop(&app.out);
                false
            }
        };
        if !goes_on {
            break;
        }
    }
}
