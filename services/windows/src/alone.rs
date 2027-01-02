//! `--alone`: a session for one app, without our desktop. Each `app-window` is a `native-window`, which the compositor makes
//! a real window of the system for, with a `screen` object of its own. So most of what is about several screens works for them
//! as it is: a window is always as large as its screen, and its sheets, panels and menus are on that. See “Without a
//! desktop” in `WINDOWS.md`.

use super::*;
use crate::controls::{Menus, Opening, Sheets};
use crate::density::is_near;
use crate::menubar::{MENUS, MENUS_BUTTON};
use crate::screens::Display;
use crate::window::{length, window_skin};
use byo_kit::native::Native;
use byo_kit::out::{flag as is_set, val};
use byo_kit::tr;

/// The type of the objects, and the end of their IDs
const KIND: &str = "native-window";
const PART: &str = "native";

/// The only window that there is on a phone, which has all others in it
const HOST: &str = "native";

/// The name of this daemon, as others see objects of ours
const CLIENT: &str = "windows";

/// How long a window keeps its size until that is the one that it has from then on. Whoever drags an edge would
/// have it pulled back otherwise.
const SETTLES: Duration = Duration::from_millis(500);

/// What covers a real window, such as the buttons of the system
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Safe {
    /// At the top, right, bottom and left
    area: [f64; 4],
    /// How wide it is in the corners, from the top left one clockwise
    corners: [f64; 4],
}

impl Safe {
    /// If nothing is said, nothing is covered.
    fn read(props: &[Prop]) -> Self {
        let four = |name| {
            let text = prop(props, name).unwrap_or_default();
            let numbers: Option<Vec<f64>> =
                text.split_whitespace().map(|n| n.parse().ok()).collect();
            let numbers = numbers.and_then(|all| <[f64; 4]>::try_from(all).ok());
            numbers.map_or([0.0; 4], |all| {
                all.map(|n| if n.is_finite() { n.max(0.0) } else { 0.0 })
            })
        };
        Self {
            area: four("safe-area"),
            corners: four("safe-corners"),
        }
    }

    /// The same for what begins this far below the top
    fn below(self, height: f64) -> Self {
        let mut new = self;
        new.area[0] = (self.area[0] - height).max(0.0);
        if height > 0.0 && new.area[0] == 0.0 {
            (new.corners[0], new.corners[1]) = (0.0, 0.0);
        }
        new
    }

    fn props(self) -> [Prop; 2] {
        let four = |[a, b, c, d]: [f64; 4]| format!("{a} {b} {c} {d}");
        [
            val("safe-area", four(self.area)),
            val("safe-corners", four(self.corners)),
        ]
    }
}

/// The real window that something is in
#[derive(Debug, Clone, Default)]
pub struct Own {
    /// How large the content should be, as the app or the theme wants it. It becomes the real size if people change that.
    wish: Size,
    /// How large all of it is, once that is known
    real: Size,
    /// When that has been the same for long enough
    settles: Option<Instant>,
    /// What the compositor knows
    told: Vec<Prop>,
    /// The place that the app knows
    at: Point,
    /// People use it now.
    is_in_front: bool,
    /// Nobody sees it. It is as large as before.
    is_minimized: bool,
    safe: Safe,
    /// Where the platform has the button with all menus: how far from the left and the top of the content, and how large
    menus_at: [f64; 4],
}

impl Own {
    fn below_menus(&self) -> Vec<Prop> {
        let [left, top, width, height] = self.menus_at;
        vec![
            val("class", "absolute pointer-events-none"),
            length("left", left),
            length("top", top.max(0.0)),
            length("width", width),
            length("height", (top + height).max(0.0) - top.max(0.0)),
        ]
    }

    fn want(&mut self, size: Size) {
        // What was the real size until now doesn't count any more.
        (self.wish, self.settles) = (size, None);
    }
}

#[derive(Default)]
pub struct Alone {
    native: Native,
    /// Those with a real window, in the order in which they were opened
    windows: Vec<String>,
    /// What the compositor knows about the one on a phone, if there is one
    host: Option<Vec<Prop>>,
    /// What all of this is on, once someone has said so
    device: Option<String>,
    /// What covers the one on a phone
    safe: Safe,
}

impl Window {
    pub fn is_native_minimized(&self) -> bool {
        self.native.as_ref().is_some_and(|own| own.is_minimized)
    }

    /// What the platform has on top of the content. Those that have asked for that also hear that there is nothing.
    pub fn native_covered(&self) -> Vec<Prop> {
        let safe = self.native.as_ref().map(|own| own.safe);
        let safe = safe.unwrap_or_default().below(self.bar());
        match self.decorations == Decorations::Overlay || safe != Safe::default() {
            true => safe.props().to_vec(),
            false => Vec::new(),
        }
    }

    fn native_id(&self) -> String {
        format!("{}-{PART}", self.prefix)
    }

    /// What its menu opens at, as the button itself is none of our objects
    fn menus_place(&self) -> String {
        format!("{}-{MENUS_BUTTON}", self.prefix)
    }

    fn native_root(&self) -> Vec<Prop> {
        let look = match self.is_undecorated() {
            true => String::new(),
            false => format!(" bg-surface {}", window_skin(self.active)),
        };
        let class = format!("absolute left-0 top-0 w-full h-full{look}");
        let mut root = vec![
            val("class", class),
            val("events", self.events()),
            self.matte(),
        ];
        root.extend(self.accent_prop());
        root.extend(self.waits());
        root
    }

    /// What people do with a toolbar that the app does nothing with moves the window, wherever its buttons are.
    fn native_content(&self) -> Vec<Prop> {
        let mut props = vec![
            val("class", "absolute left-0 right-0 bottom-0 @window"),
            length("top", self.bar()),
        ];
        props.extend(self.native_covered());
        let events = match (self.decorations == Decorations::Overlay, self.fits()) {
            (true, true) => "pointerdown,click,dblclick,fit",
            (true, false) => "pointerdown,click,dblclick",
            (false, true) => "fit",
            (false, false) => return props,
        };
        props.push(val("events", events));
        props
    }

    /// All of it, instead of a frame of ours
    pub fn draw_native<W: Write>(
        &self,
        em: &mut Emitter<W>,
        own: &Own,
        is_answer: bool,
    ) -> io::Result<()> {
        let root = format!("{}-root", self.prefix);
        em.upsert_with(KIND, &self.native_id(), &own.told, |em| {
            em.upsert_with("view", &root, &self.native_root(), |em| {
                self.draw_menus_row(em)?;
                if self.has_menus_button() {
                    em.upsert("view", &self.menus_place(), &own.below_menus())?;
                }
                self.put_content(em, &self.native_content(), is_answer)
            })
        })
    }

    /// What of it changes without the app
    pub fn write_native<W: Write>(&self, em: &mut Emitter<W>) -> io::Result<()> {
        let root = format!("{}-root", self.prefix);
        em.patch("view", &root, &self.native_root())
    }
}

/// What has to be patched to get from some props to others
fn difference(old: &[Prop], new: &[Prop]) -> Vec<Prop> {
    let changed = new.iter().filter(|p| !old.contains(p)).cloned();
    let is_gone = |p: &&Prop| new.iter().all(|n| n.key() != p.key());
    let gone = old.iter().filter(is_gone);
    let gone = gone.map(|p| Prop::remove(p.key().to_owned()));
    changed.chain(gone).collect()
}

fn is_same(a: Size, b: Size) -> bool {
    // They are at whole pixels there.
    (a.w - b.w).abs() < 1.0 && (a.h - b.h).abs() < 1.0
}

impl Daemon {
    /// There is only one app from now on, and no desktop.
    pub fn begin_alone(&mut self) -> io::Result<()> {
        self.alone = Some(Alone::default());
        self.update_look()?;
        self.follow_menus()
    }

    /// Returns whether the platform has other widgets now than before.
    pub fn learn_widgets(&mut self, commands: &[Command]) -> bool {
        let Some(alone) = &mut self.alone else {
            return false;
        };
        let learn = |is_new: bool, command: &Command| alone.native.learn(command) | is_new;
        commands.iter().fold(false, learn)
    }

    /// What windows look like without a desktop: nothing flies, and there is no panel with the menus.
    pub fn look_alone(&self, look: Look) -> Look {
        let Some(alone) = &self.alone else {
            return look;
        };
        let menus = match look.menus {
            _ if alone.native.has("menu-bar") => Menus::Elsewhere,
            // Only the platform can have a button next to its own.
            Menus::Button if alone.native.has("menu-button") => Menus::Button,
            Menus::Elsewhere | Menus::Button => Menus::Rows,
            menus => menus,
        };
        Look {
            menus,
            opening: Opening::None,
            ..look
        }
    }

    // -- Screens --------------------------------------------------------------

    /// The real windows by the IDs of their objects, and how large they are, or should be as long as nobody knows
    pub fn native_windows(&self) -> Option<Vec<(String, Size)>> {
        let alone = self.alone.as_ref()?;
        if alone.host.is_some() {
            return Some(vec![(HOST.to_owned(), Size::default())]);
        }
        let size = |window: &Window, own: &Own| match own.real.w > 0.0 {
            true => own.real,
            false => Size {
                w: own.wish.w,
                h: own.wish.h + window.bar(),
            },
        };
        let all = alone.windows.iter().filter_map(|id| {
            let window = self.windows.get(id)?;
            Some((window.native_id(), size(window, window.native.as_ref()?)))
        });
        Some(all.collect())
    }

    /// All of them are on the same device. What was a phone once stays one, as its windows come and go.
    pub fn read_own_device(&mut self, displays: &mut [Display]) {
        let looks = self.others.objects_of_type("appearance").into_iter();
        let look = looks.min_by(|a, b| a.id.cmp(&b.id));
        let look = look.map(|l| text(l, "device").to_owned());
        let said = self.known.iter().find_map(|s| s.device.clone()).or(look);
        let Some(alone) = &mut self.alone else {
            return;
        };
        let is_phone = |device: &String| byo_kit::device::is_small(device);
        if !alone.device.as_ref().is_some_and(is_phone) {
            alone.device = said;
        }
        for display in displays {
            display.device = alone.device.clone().unwrap_or_default();
        }
    }

    /// Windows are where their screens are.
    pub fn pin(&mut self) {
        for window in self.windows.values_mut().filter(|w| w.native.is_some()) {
            let key = window.native_id();
            if let Some(display) = self.displays.iter().find(|d| d.key == key) {
                (window.at, window.shown_at) = (display.area.at, display.area.at);
            }
        }
    }

    /// The same for the app, if that is anything new
    pub fn tell_place(&mut self, id: &str) -> io::Result<()> {
        let window = self.windows.get_mut(id).expect("it is there");
        let at = window.at;
        match window.native.as_mut() {
            Some(own) if own.at != at => own.at = at,
            _ => return Ok(()),
        }
        self.configure(id, None)
    }

    /// How much a camera covers at the top of a phone. There is no panel that says so.
    pub fn below_camera(&self, space: u64) -> f64 {
        if self.alone.is_none() {
            return 0.0;
        }
        let covered = self.covered_in_host(0);
        let display = self.display(space);
        let cutout = self.known.get(&display.id).and_then(|s| s.cutout);
        let end = cutout.map_or(0.0, |c| c.y + c.height);
        // It can also be at the side.
        if end < display.area.size.h / 4.0 {
            end.max(covered)
        } else {
            covered
        }
    }

    /// How much the platform covers at an edge of the window on a phone: the top, right, bottom or left one
    pub fn covered_in_host(&self, edge: usize) -> f64 {
        let alone = self.alone.as_ref();
        alone.map_or(0.0, |alone| alone.safe.area[edge])
    }

    // -- Opening and closing --------------------------------------------------

    /// Find out whether a window is a real one, or in that of another one, and on which screen it is.
    pub fn choose_native(&mut self, id: &str) -> io::Result<()> {
        let is_phone = self.has_phone();
        let Some(alone) = &mut self.alone else {
            return Ok(());
        };
        if is_phone || alone.host.is_some() {
            self.open_host()?;
            return self.use_screen_of(id, HOST);
        }
        let window = self.windows.get_mut(id).expect("just added");
        // Also those that hang at their window there, as on a Mac
        let is_real = alone.native.has("sheet") || window.look.sheets == Sheets::Window;
        if window.is_sheet_of && is_real {
            window.is_sheet_of = false;
            // As for the other ones, see `can_resize`
            window.resizable &= window.has_least && !window.wants_fit;
            window.use_sheet_look();
        }
        let is_own = !window.is_sheet_of;
        if is_own == window.native.is_some() {
            return Ok(());
        }
        let key = window.native_id();
        if is_own {
            window.native = Some(Own {
                wish: window.size,
                // The system gives it the focus.
                is_in_front: true,
                ..Own::default()
            });
            alone.windows.push(id.to_owned());
        } else {
            window.native = None;
            alone.windows.retain(|w| w != id);
        }
        self.read_screens()?;
        if is_own {
            return self.use_screen_of(id, &key);
        }
        let space = self.space_for(id);
        let window = self.windows.get_mut(id).expect("just added");
        (window.space, window.home) = (space, space);
        Ok(())
    }

    fn use_screen_of(&mut self, id: &str, key: &str) -> io::Result<()> {
        let space = self.spaces.desktop_near(self.spaces.shown_on(key));
        let window = self.windows.get_mut(id).expect("just added");
        (window.space, window.home) = (space, space);
        Ok(())
    }

    /// An app has made a real window, or changed it. `asked` is the size that it was asked for until now.
    pub fn expand_native(
        &mut self,
        seq: u64,
        id: &str,
        (old_size, asked): (Size, Option<Size>),
        is_new: bool,
    ) -> io::Result<()> {
        let window = self.windows.get_mut(id).expect("just added");
        (window.is_placed, window.is_inside) = (true, true);
        if window.own_height().is_some() && old_size.h > 0.0 {
            // What the app says about that doesn't count any more.
            window.size.h = old_size.h;
        }
        let answers_theme = window.answers_theme();
        self.use_fit(id);
        let mut asks = None;
        if is_new {
            self.windows
                .get_mut(id)
                .expect("just added")
                .begin_to_follow();
            asks = self.fit_theme(id);
        }
        let window = self.windows.get_mut(id).expect("just added");
        let size = asks.unwrap_or(window.size);
        // An app may round a size that it was asked for, and the window has that already.
        let is_answer = answers_theme || asked.is_some_and(|asked| is_near(asked, size));
        let is_own_size = is_new || (size != old_size && !is_answer);
        if is_own_size && window.mode == Mode::Floating {
            if !is_new && window.own_height().is_none() {
                window.stop_following();
            }
            if let Some(own) = &mut window.native {
                own.want(size);
            }
        }
        self.read_icon(id);
        self.bars.is_old = true;
        let props = self.native_props(id);
        let window = self.windows.get_mut(id).expect("just added");
        if let Some(own) = &mut window.native {
            own.told = props;
        }
        Emitter::new(&mut self.out).frame(|em| em.expanded_with(seq, |em| window.expand(em)))?;
        self.hang_sheets(id)?;
        if asks.is_some() {
            self.configure(id, asks)?;
        }
        match is_new {
            true => self.activate_new(id),
            false => Ok(()),
        }
    }

    /// The app has closed a real window.
    pub fn end_native(&mut self, id: &str) -> io::Result<()> {
        if let Some(alone) = &mut self.alone {
            alone.windows.retain(|w| w != id);
        }
        // Nobody can see what was in it any more. The system chooses who has the focus now.
        let is_its = |w: &&String| {
            let window = &self.windows[*w];
            window.native.is_none() && window.parent.as_deref() == Some(id)
        };
        let left: Vec<String> = self.stack.iter().filter(is_its).cloned().collect();
        for w in left {
            self.emit("close", &w, &[])?;
        }
        match self.read_screens()? {
            true => self.arrange_all(),
            false => Ok(()),
        }
    }

    // -- A phone --------------------------------------------------------------

    /// The window for all others, which are drawn on its screen as on that of a phone with our desktop
    fn open_host(&mut self) -> io::Result<()> {
        let Some(alone) = self.alone.as_mut().filter(|a| a.host.is_none()) else {
            return Ok(());
        };
        // As long as nobody knew what this is, each had one of its own. The orchestrator asks for them again.
        for id in std::mem::take(&mut alone.windows) {
            if let Some(window) = self.windows.get_mut(&id) {
                window.native = None;
            }
        }
        alone.host = Some(Vec::new());
        Emitter::new(&mut self.out).frame(|em| em.upsert(KIND, HOST, &[] as &[Prop]))?;
        self.read_screens()?;
        if self.stage_at(HOST).is_some() {
            return Ok(());
        }
        let device = self.displays[0].device.clone();
        self.add_stage(HOST, &device);
        self.begin_stage(self.stages.len() - 1)
    }

    /// The last window on a phone may be closed.
    pub fn end_host(&mut self) -> io::Result<()> {
        let is_empty = self.stack.is_empty();
        let Some(alone) = self.alone.as_mut().filter(|a| is_empty && a.host.is_some()) else {
            return Ok(());
        };
        alone.host = None;
        Emitter::new(&mut self.out).frame(|em| em.destroy(KIND, HOST))?;
        self.read_screens()?;
        self.update_devices()
    }

    /// The compositor may only say that this is a phone once there is a window.
    pub fn follow_own_device(&mut self) -> io::Result<()> {
        if (self.alone.as_ref()).is_none_or(|alone| alone.windows.is_empty()) {
            return Ok(());
        }
        let mut displays = self.displays.clone();
        self.read_devices(&mut displays);
        self.displays = displays;
        match self.has_phone() {
            true => self.open_host(),
            false => Ok(()),
        }
    }

    /// The window that people see on a phone
    fn page_in_host(&self) -> Option<&String> {
        let page = self.stages.first()?.current.as_ref();
        page.filter(|page| self.windows.contains_key(*page))
    }

    // -- What the compositor knows --------------------------------------------

    /// The real window that something is in, or belongs to
    pub fn native_of(&self, id: &str) -> Option<String> {
        let mut id = id;
        // Apps could make a circle.
        for _ in 0..16 {
            let window = self.windows.get(id)?;
            if window.native.is_some() {
                return Some(id.to_owned());
            }
            id = window.parent.as_deref()?;
        }
        None
    }

    fn names(&self, id: &str) -> Vec<Prop> {
        let window = &self.windows[id];
        let title = match window.shown_title() {
            "" => window.title.as_str(),
            title => title,
        };
        let mut props = vec![val("title", title)];
        if !window.app.is_empty() {
            props.push(val("app-id", window.app.as_str()));
        }
        props
    }

    fn native_props(&self, id: &str) -> Vec<Prop> {
        let window = &self.windows[id];
        let mut props = self.names(id);
        let wish = window.native.as_ref().map(|own| own.wish);
        // The row with the menus is there in addition to what the app knows.
        let row = window.usual_bar();
        for (w, h, size) in [
            ("width", "height", wish.unwrap_or_default()),
            ("min-width", "min-height", window.min),
            ("max-width", "max-height", window.max),
        ] {
            props.extend((size.w > 0.0).then(|| length(w, size.w)));
            props.extend((size.h > 0.0).then(|| length(h, size.h + row)));
        }
        if !window.can_resize() {
            props.push(val("resizable", "false"));
        }
        let parent = window.parent.as_deref().and_then(|p| self.native_of(p));
        if let Some(parent) = parent.filter(|p| p != id) {
            let parent = self.windows[&parent].native_id();
            props.push(val("parent", format!("{CLIENT}:{parent}")));
            props.extend(window.modal.then(|| is_set("modal")));
            props.extend(window.wants_sheet.then(|| is_set("sheet")));
        }
        let buttons = window.buttons.as_ref();
        let has_button = buttons.is_none_or(|all| all.iter().any(|b| b == "minimize"));
        if window.parent.is_some() || !has_button {
            props.push(val("minimizable", "false"));
        }
        match window.decorations {
            Decorations::None => props.push(val("decorations", "none")),
            // The buttons would be on top of the menus.
            Decorations::Overlay if row == 0.0 => props.push(val("decorations", "overlay")),
            _ => {}
        }
        props.extend(window.has_menus_button().then(|| is_set("menu-button")));
        props.extend(self.scrims.has(id).then(|| is_set("waiting")));
        // What is in a box inside it is about it as well.
        let inside = |w: &&String| self.native_of(w).as_deref() == Some(id);
        let mut all: Vec<_> = self.windows.keys().filter(inside).cloned().collect();
        all.sort();
        props.push(val("for", all.join(" ")));
        props.push(val("close-label", tr!("Close")));
        props
    }

    /// Tell the compositor what is different about real windows since the last time.
    pub fn write_natives(&mut self) -> io::Result<()> {
        let Some(alone) = &self.alone else {
            return Ok(());
        };
        let mut changed = Vec::new();
        for id in &alone.windows {
            let Some(own) = self.windows.get(id).and_then(|w| w.native.as_ref()) else {
                continue;
            };
            let new = self.native_props(id);
            if new != own.told {
                changed.push((id.clone(), difference(&own.told, &new), new));
            }
        }
        let of_page = || self.page_in_host().map(|page| self.names(page));
        let host = alone.host.as_ref();
        let host = host.and_then(|told| Some((told.clone(), of_page()?)));
        for (id, patch, new) in changed {
            let window = self.windows.get_mut(&id).expect("it is there");
            let name = window.native_id();
            if let Some(own) = &mut window.native {
                own.told = new;
            }
            Emitter::new(&mut self.out).frame(|em| em.patch(KIND, &name, &patch))?;
        }
        if let Some((told, new)) = host.filter(|(told, new)| told != new) {
            let patch = difference(&told, &new);
            Emitter::new(&mut self.out).frame(|em| em.patch(KIND, HOST, &patch))?;
            if let Some(alone) = &mut self.alone {
                alone.host = Some(new);
            }
        }
        Ok(())
    }

    /// Have the system do something with a real window.
    fn ask_native(&mut self, id: &str, kinds: &[&str], props: &[Prop]) -> io::Result<()> {
        let name = self.windows[id].native_id();
        Emitter::new(&mut self.out).frame(|em| {
            let mut kinds = kinds.iter();
            kinds.try_for_each(|kind| em.message(kind, &name, props))
        })
    }

    pub fn ask_for_mode(&mut self, id: &str, mode: Mode) -> io::Result<()> {
        let window = &self.windows[id];
        let kinds: &[&str] = match mode {
            Mode::Fullscreen => &["fullscreen"],
            Mode::Floating => &["restore"],
            Mode::Maximized if !window.resizable => return Ok(()),
            Mode::Maximized if window.mode == Mode::Fullscreen => &["restore", "maximize"],
            Mode::Maximized => &["maximize"],
            // Only a desktop has these.
            Mode::Tile(_) => return Ok(()),
        };
        self.ask_native(id, kinds, &[])
    }

    /// What a button for the size does with it
    pub fn other_mode(&self, id: &str) -> Mode {
        match self.windows[id].mode {
            Mode::Floating => Mode::Maximized,
            _ => Mode::Floating,
        }
    }

    pub fn minimize_native(&mut self, id: &str) -> io::Result<()> {
        if self.alone.as_ref().is_some_and(|a| a.host.is_some()) {
            return Emitter::new(&mut self.out)
                .frame(|em| em.message("minimize", HOST, &[] as &[Prop]));
        }
        match self.native_of(id) {
            Some(id) => self.ask_native(&id, &["minimize"], &[]),
            None => Ok(()),
        }
    }

    /// Someone wants to use a window, which may be behind those of other apps.
    pub fn raise_native(&mut self, id: &str) -> io::Result<()> {
        let is_behind = |w: &String| {
            let own = self.windows[w].native.as_ref();
            own.is_some_and(|own| !own.is_in_front)
        };
        match self.native_of(id).filter(is_behind) {
            Some(id) => self.ask_native(&id, &["raise"], &[]),
            None => Ok(()),
        }
    }

    /// The system moves a window with the pointer from now on, or changes its size at these edges.
    pub fn drag_native(&mut self, id: &str, edges: Option<Edges>) -> io::Result<()> {
        let Some(edges) = edges else {
            return self.ask_native(id, &["move"], &[]);
        };
        if !self.windows[id].can_resize() {
            return Ok(());
        }
        let side = |is_first, is_last, first, last| match (is_first, is_last) {
            (true, _) => first,
            (_, true) => last,
            _ => "",
        };
        let names = [
            side(edges.top, edges.bottom, "top", "bottom"),
            side(edges.left, edges.right, "left", "right"),
        ];
        let names: Vec<&str> = names.into_iter().filter(|n| !n.is_empty()).collect();
        self.ask_native(id, &["resize"], &[val("edge", names.join("-"))])
    }

    /// Someone has pressed a toolbar, and moves the pointer now.
    pub fn hand_drag_over(&mut self, seat: &str, id: &str) -> io::Result<()> {
        self.drags.remove(seat);
        self.let_go(id);
        self.write_position(id)?;
        self.drag_native(id, None)
    }

    // -- What happens to them -------------------------------------------------

    /// Something happens to a real window. `None` if it is about something else.
    pub fn native_event(
        &mut self,
        kind: &EventKind,
        part: &str,
        props: &[Prop],
    ) -> io::Result<Option<bool>> {
        let kind = kind.as_str();
        if self.alone.is_none() || !matches!(kind, "resize" | "close" | "focus" | "blur" | "menu") {
            return Ok(None);
        }
        if part == HOST {
            self.host_event(kind, props)?;
            return Ok(Some(true));
        }
        let Some((prefix, PART)) = self.split(part) else {
            return Ok(None);
        };
        let Some(id) = self.prefixes.get(prefix).cloned() else {
            return Ok(None);
        };
        let window = self.windows.get_mut(&id);
        let Some(own) = window.and_then(|w| w.native.as_mut()) else {
            return Ok(Some(true));
        };
        match kind {
            "resize" => self.native_resized(&id, props)?,
            "close" => self.emit("close", &id, &[])?,
            "menu" => {
                let number = |name| prop(props, name).and_then(|n| n.parse().ok());
                let at = ["x", "y", "width", "height"];
                own.menus_at = at.map(|name| number(name).unwrap_or_default());
                let window = &self.windows[&id];
                if window.has_menus_button() {
                    let (place, own) = (window.menus_place(), window.native.as_ref());
                    let place_props = own.map(Own::below_menus).unwrap_or_default();
                    Emitter::new(&mut self.out)
                        .frame(|em| em.patch("view", &place, &place_props))?;
                    let seat = prop(props, "seat").unwrap_or_default();
                    self.press_menus(&id, seat)?;
                }
            }
            "focus" => {
                own.is_in_front = true;
                // A dialog in it may be what people used last.
                let is_in_it = |w: &&String| self.native_of(w).as_ref() == Some(&id);
                let top = self.stack.iter().rev().find(is_in_it).cloned();
                if let Some(top) = top.filter(|w| !self.windows[w].active) {
                    self.activate(&top, "")?;
                }
            }
            _ => {
                own.is_in_front = false;
                let active = self.stack.iter().find(|w| self.windows[*w].active);
                // It may be another one of ours already.
                if active.and_then(|w| self.native_of(w)) == Some(id) {
                    self.deactivate()?;
                }
            }
        }
        Ok(Some(true))
    }

    fn host_event(&mut self, kind: &str, props: &[Prop]) -> io::Result<()> {
        match kind {
            // Its `screen` says how large it is.
            "resize" => {
                let safe = Safe::read(props);
                match &mut self.alone {
                    Some(alone) if alone.safe != safe => alone.safe = safe,
                    _ => return Ok(()),
                }
                self.lay_out_all()
            }
            "close" => match self.page_in_host().cloned() {
                Some(page) => self.emit("close", &page, &[]),
                None => Ok(()),
            },
            "focus" if !self.stages.is_empty() && !self.windows.values().any(|w| w.active) => {
                self.activate_shown(0, "")
            }
            "blur" => self.deactivate(),
            _ => Ok(()),
        }
    }

    /// People or the system have changed the size of a window, or what it fills.
    fn native_resized(&mut self, id: &str, props: &[Prop]) -> io::Result<()> {
        let (Some(w), Some(h)) = (number(props, "width"), number(props, "height")) else {
            return Ok(());
        };
        let mode = match prop(props, "state") {
            Some("fullscreen") => Mode::Fullscreen,
            Some("maximized") => Mode::Maximized,
            Some("minimized") => return self.native_minimized(id),
            _ => Mode::Floating,
        };
        let window = self.windows.get_mut(id).expect("checked by the caller");
        let was_minimized = window.is_native_minimized();
        let (old_mode, old_bar) = (window.mode, window.bar());
        let old_covered = window.native_covered();
        window.mode = mode;
        let bar = window.bar();
        if let Some(own) = &mut window.native {
            own.real = Size { w, h };
            own.settles = Some(Instant::now() + SETTLES);
            (own.is_minimized, own.safe) = (false, Safe::read(props));
        }
        let covered = window.native_covered();
        let content = format!("{}-content", window.prefix);
        let size = Size {
            w,
            h: (h - bar).max(1.0),
        };
        let is_known = is_same(window.wanted.unwrap_or(window.size), size);
        let fits = window.fits();
        if fits {
            // Nobody but us says how high it is.
            window.size = size;
        }
        if bar != old_bar {
            self.draw_native_again(id)?;
        } else if covered != old_covered {
            let patch = difference(&old_covered, &covered);
            Emitter::new(&mut self.out).frame(|em| em.patch("view", &content, &patch))?;
        }
        if !is_known && fits {
            self.tell_fitted(id, None)?;
        } else if !is_known {
            self.configure(id, Some(size))?;
        } else if mode != old_mode || covered != old_covered || was_minimized {
            self.configure(id, None)?;
        }
        self.hang_sheets(id)
    }

    /// It keeps its size and what it fills, and is like that again later.
    fn native_minimized(&mut self, id: &str) -> io::Result<()> {
        let window = self.windows.get_mut(id).expect("checked by the caller");
        match &mut window.native {
            Some(own) if !own.is_minimized => own.is_minimized = true,
            _ => return Ok(()),
        }
        self.configure(id, None)
    }

    /// The row with the menus is there now, or not any more, or everything looks different.
    fn draw_native_again(&mut self, id: &str) -> io::Result<()> {
        let window = &self.windows[id];
        Emitter::new(&mut self.out).frame(|em| {
            if !window.has_shown_row() {
                em.destroy("view", &format!("{}-{MENUS}", window.prefix))?;
            }
            window.draw_again(em)
        })
    }

    /// People or a theme want something else in the windows.
    pub fn build_native_again(&mut self, id: &str, look: Look) -> io::Result<()> {
        let window = self.windows.get_mut(id).expect("it is there");
        window.look = look;
        window.chosen_menu_bar = self.bars.choice(&window.app);
        self.draw_native_again(id)?;
        self.hang_sheets(id)?;
        self.configure(id, None)
    }

    /// What is in a window with `fit-height` has another height now.
    pub fn fit_native(&mut self, id: &str) -> io::Result<()> {
        let old = self.windows[id].size;
        self.use_fit(id);
        let window = self.windows.get_mut(id).expect("it is there");
        let size = window.size;
        if size == old {
            return Ok(());
        }
        if let Some(own) = &mut window.native {
            own.want(size);
        }
        self.tell_fitted(id, None)
    }

    /// The theme has other sizes now.
    pub fn follow_theme_in_native(&mut self, id: &str) -> io::Result<()> {
        let size = self.size_in_theme(id);
        let window = self.windows.get_mut(id).expect("it is there");
        let old = window.wanted.unwrap_or(window.size);
        let is_free = window.mode == Mode::Floating;
        let Some(size) = size.filter(|size| is_free && *size != old) else {
            return Ok(());
        };
        window.followed = Some(size);
        if let Some(own) = &mut window.native {
            own.want(size);
        }
        self.configure(id, Some(size))
    }

    pub fn natives_settle(&self) -> Option<Instant> {
        let own = self.windows.values().filter_map(|w| w.native.as_ref());
        own.filter_map(|own| own.settles).min()
    }

    /// Whatever people have made of a window is its size from now on. Otherwise, an app couldn't get back the one that it
    /// wanted before, as nothing would change.
    pub fn wake_natives(&mut self, now: Instant) {
        for window in self.windows.values_mut() {
            let (row, is_free) = (window.usual_bar(), window.mode == Mode::Floating);
            let Some(own) = &mut window.native else {
                continue;
            };
            if own.settles.is_none_or(|at| at > now) {
                continue;
            }
            own.settles = None;
            if is_free {
                own.wish = Size {
                    w: own.real.w,
                    h: (own.real.h - row).max(1.0),
                };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_covers_a_window() {
        let safe = Safe::read(&[
            val("safe-area", "28.5 0 10 0"),
            val("safe-corners", "70 0 0 0"),
        ]);
        assert_eq!(safe.area, [28.5, 0.0, 10.0, 0.0]);
        assert_eq!(safe.props()[1], val("safe-corners", "70 0 0 0"));
        assert_eq!(safe.below(0.0), safe);
        // The buttons are next to the menus then, and not above the content.
        let below = safe.below(30.0);
        assert_eq!(
            (below.area, below.corners),
            ([0.0, 0.0, 10.0, 0.0], [0.0; 4])
        );
        let wrong = [val("safe-area", "1 2"), val("safe-corners", "a 0 0 0")];
        assert_eq!(Safe::read(&wrong), Safe::default());
    }

    #[test]
    fn only_what_is_different() {
        let old = [val("title", "a"), val("width", "10"), is_set("modal")];
        let new = [val("title", "b"), val("width", "10")];
        let patch = difference(&old, &new);
        assert_eq!(patch, [val("title", "b"), Prop::remove("modal")]);
        assert!(difference(&new, &new).is_empty());
    }
}
