//! Where the menus of the active window are: next to each other in the bar, behind a single button there, in the
//! windows themselves, which the window daemon does, or in a menu of their own on the screen, whose submenus
//! can be torn off. Also whether the bar is only in the corner. The `appearance` object says all that.

use std::fmt::Write as _;
use std::io::Write;

use byo::Prop;
use byo_kit::bar::{self, Title};
use byo_kit::localized::is_mirrored;
use byo_kit::tr;

use crate::draw::{HEIGHT, Look, Part, quote};
use crate::{Panel, is, prop, text};

/// The number in the ID of the button with all menus, and what stands for it instead of the ID of a menu
pub const NUMBER: u32 = u32::MAX;
pub const ID: &str = "all-menus";

/// The start of the IDs of the popups that stay. After it comes `main` or the number of the menu, and then a number that
/// is another one each time, as a popup only opens when it is new.
const POPUP: &str = "float-";
const MAIN: &str = "main";

/// How wide the menu of the app is at least, and what is left free for it
const WIDTH: u32 = 136;
const SPACE: u32 = WIDTH + 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Menus {
    /// In the bar
    #[default]
    Global,
    /// In each window that can show them
    Window,
    /// On the screen, below each other
    Vertical,
}

/// A submenu that stays on the screen
struct Torn {
    menu: String,
    at: (f64, f64),
}

/// A popup that stays
struct Float {
    /// `main`, or the number of its menu
    key: String,
    /// Its props without the place, as people move it, and what is in it
    props: String,
    items: String,
    at: (f64, f64),
    /// What it was sent as
    id: String,
}

#[derive(Default)]
pub struct Floating {
    /// Where the menu of the app was moved to
    at: Option<(f64, f64)>,
    torn: Vec<Torn>,
    /// Those that are shown
    drawn: Vec<Float>,
    /// How many there were
    count: u32,
    /// What else follows from the look, as it was sent
    placed: String,
}

impl Floating {
    /// The bar is a new one, so say once more what it looks like.
    pub fn forget_places(&mut self) {
        let has_space = self.placed.contains("+reserve");
        self.placed = if has_space { "new +reserve" } else { "new" }.to_owned();
    }
}

impl<W: Write> Panel<W> {
    /// Menus are somewhere else now. Returns how to get rid of what floats.
    pub fn leave_menus(&mut self) -> String {
        let mut out = String::new();
        for gone in std::mem::take(&mut self.floating.drawn) {
            let _ = writeln!(out, "-popup {}", gone.id);
        }
        if self.floating.placed.contains("+reserve") {
            out += "-reserve menu-space\n";
        }
        self.floating.placed.clear();
        out
    }

    pub fn says(&self, name: &str) -> &str {
        self.look().map_or("", |l| text(l, name))
    }

    pub fn menus(&self) -> Menus {
        match self.says("menu-bar") {
            "window" => Menus::Window,
            "vertical" => Menus::Vertical,
            _ => Menus::Global,
        }
    }

    /// Also if it should be in a taskbar, but there is none
    pub fn is_in_corner(&self) -> bool {
        match self.says("panel-look") {
            "corner" => true,
            "taskbar" => self.tray.area.is_none() && self.menus() != Menus::Global,
            _ => false,
        }
    }

    /// Someone uses the desktop itself, and not only no window yet, such as while an app starts.
    fn is_desktop_used(&self) -> bool {
        let says_so = self.manager_says("desktop-used") || self.manager_says("desktop-shown");
        let windows = self.tree.objects_of_type("window-info");
        let is_there =
            |w: &&crate::Object| !is(w, "minimized") && !is(w, "unlisted") && self.is_ours(w);
        says_so || !windows.iter().any(is_there)
    }

    /// The window whose menus are shown
    pub fn bar_window(&self) -> Option<&crate::Object> {
        match self.role.is_apart {
            false => bar::window(&self.tree),
            true => (self.active_window()).map(|w| bar::owner(&self.tree, w)),
        }
    }

    /// Its menus, or those of the desktop
    pub fn bar_titles(&self) -> Vec<Title<'_>> {
        let tree = &self.tree;
        if !self.role.is_apart {
            return bar::titles(tree);
        }
        let Some(window) = self.bar_window() else {
            let desktop = bar::desktop(tree).filter(|_| !self.role.is_phone);
            return desktop.map_or_else(Vec::new, |bar| {
                bar::titles_of(tree, &bar::whole(text(bar, "window"), bar), "")
            });
        };
        let (target, app) = (text(window, "window"), text(window, "app-id"));
        let titles = bar::titles_of(tree, target, app);
        if titles.iter().any(|t| t.is_app) {
            return titles;
        }
        // Only the window that one uses has the standard ones, which may be on another device.
        let mut titles = bar::titles_before(tree, target, app);
        let name = self.app_of(window).map_or("", |a| text(a, "name"));
        let name = if name.is_empty() { app } else { name };
        for title in titles.iter_mut().filter(|t| t.is_app) {
            title.label = name;
        }
        titles
    }

    /// Whether a menu that is open is still one of those that can be
    pub fn has_title(&self, id: &str) -> bool {
        match id {
            ID if self.tray.area.is_some() => !self.bar_titles().is_empty(),
            ID => !self.titles().is_empty(),
            id => self.titles().iter().any(|t| t.id == id),
        }
    }

    /// The menus that the bar has: those that aren't anywhere else
    pub fn titles(&self) -> Vec<Title<'_>> {
        let is_elsewhere = match self.menus() {
            Menus::Global => false,
            _ if self.tray.area.is_some() => true,
            Menus::Window => match self.bar_window() {
                Some(window) => is(window, "menu-bar"),
                None => !self.is_desktop_used(),
            },
            // It would cover what is in the full screen.
            Menus::Vertical => !self.is_full(),
        };
        match is_elsewhere {
            true => Vec::new(),
            false => self.bar_titles(),
        }
    }

    /// Whether these menus are behind a single button
    pub fn has_menus_button(&self) -> bool {
        self.says("menu-bar-style") == "button"
    }

    /// A key opens the first menu, wherever it is.
    pub fn open_first(&mut self, seat: Option<&str>) {
        let window = self.bar_window().filter(|_| self.menus() == Menus::Window);
        let window = window.filter(|w| is(w, "menu-bar"));
        if let Some(window) = window.map(|w| text(w, "window").to_owned()) {
            let seat = seat.map(|s| Prop::val("seat", s.to_owned()));
            return self.batch(|em| em.message("show-menu", &window, seat.as_slice()));
        }
        let first = match self.has_menus_button() {
            // Nothing else shows them.
            _ if self.tray.area.is_some() => self.has_title(ID).then(|| ID.to_owned()),
            true if !self.titles().is_empty() => Some(ID.to_owned()),
            _ => self.titles().first().map(|t| t.id.clone()),
        };
        self.open_title(first.or(Some(crate::system::ID.to_owned())), seat);
    }

    /// The items of the menu with all menus
    pub fn all_menus(&self, prefix: &str) -> String {
        let mut items = String::new();
        for (n, title) in self.bar_titles().iter().enumerate() {
            // The menu itself already has the name of the app.
            let label = if title.is_app {
                tr!("Application")
            } else {
                title.label
            };
            let _ = writeln!(
                items,
                "+menu-item {prefix}{n} label={} type=menu from={}",
                quote(label),
                title.id
            );
        }
        items
    }

    /// The window that menus are about, as a prop of a popup
    pub fn menu_window(&self) -> Option<Prop> {
        let window = self.bar_window()?;
        Some(Prop::val("window", text(window, "window").to_owned()))
    }

    /// Whether a menu, or what it is in, is one of those of the active window
    fn is_shown(&self, menu: &str) -> bool {
        let titles = self.bar_titles();
        let mut at = Some(menu.to_owned());
        while let Some(id) = at {
            if titles
                .iter()
                .any(|t| t.id == id || t.object.children.contains(&id))
            {
                return true;
            }
            at = self.tree.get(&id).and_then(|o| o.parent.clone());
        }
        false
    }

    /// The popups that there are if menus are on the screen
    fn floating_menus(&self) -> Vec<Float> {
        let titles = self.bar_titles();
        if self.menus() != Menus::Vertical || self.is_full() || titles.is_empty() {
            return Vec::new();
        }
        let window = self.bar_window().map(|w| text(w, "window"));
        let window = window.map_or(String::new(), |w| format!("window={w}"));
        let app = titles.iter().find(|t| t.is_app);
        let name = app.map_or(tr!("Menu"), |t| t.label);
        let mut all = vec![Float {
            key: MAIN.to_owned(),
            props: format!("title={} min-width={WIDTH} stays {window}", quote(name)),
            items: self.all_menus("float-item-"),
            at: self.floating.at.unwrap_or_else(|| self.start_of_menus()),
            id: String::new(),
        }];
        for torn in self.floating.torn.iter().filter(|t| self.is_shown(&t.menu)) {
            let Some(number) = self.numbers.get(&torn.menu) else {
                continue;
            };
            all.push(Float {
                key: number.to_string(),
                props: format!("menu={} stays closes {window}", torn.menu),
                items: String::new(),
                at: torn.at,
                id: String::new(),
            });
        }
        all
    }

    /// Below the bar, unless that is in the other corner
    fn start_of_menus(&self) -> (f64, f64) {
        let (x, y) = match &self.tray.area {
            Some(area) => area.start(),
            None if self.is_in_corner() => (0.0, 0.0),
            None => (0.0, HEIGHT.into()),
        };
        let (left, top) = self.first_corner();
        (left + x, top + y)
    }

    /// Where menus open that no bar has, which is a corner of the screen
    pub fn menu_corner(&self) -> Option<(f64, f64)> {
        let (x, y) = self.tray.area.as_ref()?.start();
        let (left, top) = self.tray.corner;
        Some((left + x, top + y))
    }

    /// Show what floats as it should be now, and the bar where it should be.
    pub fn place_menus(&mut self) {
        let mut out = String::new();
        let mut new = self.floating_menus();
        let old = std::mem::take(&mut self.floating.drawn);
        let is_same =
            |a: &Float, b: &Float| (&a.key, &a.props, &a.items) == (&b.key, &b.props, &b.items);
        for gone in old.iter().filter(|o| !new.iter().any(|n| is_same(n, o))) {
            let _ = writeln!(out, "-popup {}", gone.id);
        }
        for popup in &mut new {
            if let Some(old) = old.iter().find(|o| is_same(o, popup)) {
                popup.id.clone_from(&old.id);
                continue;
            }
            self.floating.count += 1;
            popup.id = format!("{POPUP}{}-{}", popup.key, self.floating.count);
            let (x, y) = popup.at;
            let _ = writeln!(
                out,
                "+popup {} {} x={x} y={y} {{ {} }}",
                popup.id, popup.props, popup.items
            );
        }
        self.floating.drawn = new;
        let placed = self.places_of_bar();
        if placed != self.floating.placed {
            // Nothing is different at first.
            if !(self.floating.placed.is_empty() && placed == USUAL) {
                if self.floating.placed.contains("+reserve") && !placed.contains("+reserve") {
                    out += "-reserve menu-space\n";
                }
                out += &placed;
            }
            self.floating.placed = placed;
        }
        if !out.is_empty() {
            self.batch(|em| em.raw(out.as_bytes()));
        }
    }

    /// How much space a dock at the right takes, which notifications and so on are next to. In Arabic and Hebrew, that is one at
    /// the left.
    fn dock_at_end(&self) -> f64 {
        let all = self.tree.objects_of_type("reserve").into_iter();
        let is_here = |screen: &str| match self.role.is_apart {
            true => self.is_active_screen(screen),
            false => screen.is_empty(),
        };
        let docks = all.filter(|r| is(r, "dock") && is_here(text(r, "screen")));
        let side = if is_mirrored() { "left" } else { "right" };
        let sizes = docks.filter_map(|r| text(r, side).parse::<f64>().ok());
        sizes.filter(|n| n.is_finite()).fold(0.0, f64::max)
    }

    fn places_of_bar(&self) -> String {
        let mut out = match &self.tray.area {
            Some(area) => area.places(),
            None if self.is_in_corner() => CORNER.to_owned(),
            None => USUAL.to_owned(),
        };
        let dock = self.dock_at_end();
        if dock > 0.0 && self.tray.area.is_none() {
            out = out.replace(" end-[8px]", &format!(" end-[{}px]", dock + 8.0));
        }
        // Windows that fill the screen don't go below it, as long as nobody has moved it.
        if self.menus() == Menus::Vertical && self.floating.at.is_none() {
            let screen = self.space_screen();
            let _ = writeln!(out, "+reserve menu-space left={SPACE}{screen}");
        }
        out
    }

    /// Someone does something with a menu on the screen. Returns whether it was about one.
    pub fn floating_event(&mut self, kind: &str, view: &str, props: &[Prop]) -> bool {
        if !view.starts_with(POPUP) {
            return false;
        }
        let Some(float) = self.floating.drawn.iter().find(|f| f.id == view) else {
            // It was replaced meanwhile.
            return true;
        };
        let key = float.key.clone();
        let own = self.numbers.iter().find(|(_, n)| n.to_string() == key);
        let own = own.map(|(id, _)| id.clone());
        let side = |name| prop(props, name).and_then(|v| v.parse::<f64>().ok());
        match kind {
            "close" => {
                if let Some(own) = own {
                    self.floating.torn.retain(|t| t.menu != own);
                }
            }
            "tear" => {
                let menu = prop(props, "menu").unwrap_or_default().to_owned();
                let (Some(x), Some(y)) = (side("x"), side("y")) else {
                    return true;
                };
                if key == MAIN && menu.rsplit(':').next() == Some(view) {
                    self.floating.at = Some((x, y));
                } else if self.tree.get(&menu).is_some() {
                    // There is only one of each. If someone pulls it off once more, that is where it goes.
                    self.floating.torn.retain(|t| t.menu != menu);
                    let number = self.numbers.get(&menu).map(u32::to_string);
                    let number = number.unwrap_or_default();
                    if let Some(old) = self.floating.drawn.iter_mut().find(|f| f.key == number)
                        && old.id != view
                    {
                        old.props.clear();
                    }
                    self.floating.torn.push(Torn { menu, at: (x, y) });
                }
            }
            _ => {}
        }
        true
    }
}

/// The classes of the places in the bar: over the whole width, or only at the right end of it. One can use what is
/// next to it then.
const USUAL: &str =
    "@view bar class=\"absolute left-0 top-0 w-full h-[32px] dir-auto flex flex-row items-center px-2 skin-menu-bar-content\"
@view back-place class=\"absolute left-0 top-0 w-full h-full pointer-events-none\"
@view left class=\"flex flex-row items-center flex-1 basis-0 min-w-0 overflow-hidden\"
@view menus class=\"flex flex-row items-center flex-none\"
@view right class=\"flex flex-row items-center justify-end flex-none gap-1\"
@view clock-place class=hidden
@view notes class=\"absolute top-[40px] end-[8px] w-[360px] dir-auto flex flex-col gap-2 pointer-events-none\"
";
const CORNER: &str = "@view bar class=\"absolute left-0 top-0 w-full h-[32px] dir-auto flex flex-row items-center pointer-events-none\"
@view back-place class=hidden
@view left class=\"flex flex-row items-center justify-end flex-1 basis-0 min-w-0 h-full overflow-hidden\"
@view menus class=\"flex flex-row items-center flex-none h-full px-1 pointer-events-auto skin-menu-bar skin-panel-corner\"
@view right class=\"flex flex-row items-center justify-end flex-none gap-1 h-full px-1 pointer-events-auto skin-menu-bar skin-panel-corner\"
@view clock-place class=hidden
@view notes class=\"absolute top-[40px] end-[8px] w-[360px] dir-auto flex flex-col gap-2 pointer-events-none\"
";

/// The button with all menus
pub fn button(is_open: bool, look: &Look) -> Part {
    let id = format!("title-{NUMBER}");
    let back = if is_open { look.open } else { "" };
    let commands = format!(
        "+view {id} events=pointerdown
            class=\"flex items-center justify-center flex-none h-6 px-2 skin-menu-bar-item {back}\" {{
            +icon {id}-i name=\"sf:line.3.horizontal fd:open-menu\" size=16 }}"
    );
    Part::new(id, commands)
}
