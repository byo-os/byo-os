//! The account, and the pages about one's people, groups and shared folders. `byo-devices-pages` draws nearly all of it, as for the
//! app Devices, and asks `byo-devices`. This puts it into the window, and has “Shared Between My Devices” of `byo-together`.

use byo::{Command, Prop};
use byo_devices_pages::model::Device;
use byo_devices_pages::{Home, Pages, Place as There};
use byo_kit::formats;
use byo_kit::out::{SharedOut, val};
use byo_kit::page::{Page, Part};
use byo_kit::props::get;
use byo_kit::tr;

use crate::pages::{self, Place};
use crate::parts::{card, gray_out, row, select_as_wide, switch};
use crate::settings::Settings;
use crate::{Domain, WINDOW, privacy};

/// The names of the pages. Except for `together`, `byo-devices-pages` calls them the same.
pub const NAME: &str = "account";
pub const RECOVERY: &str = "recovery";
pub const TOGETHER: &str = "together";
pub const FOLDERS: &str = "shared-folders";
pub const FAMILY: &str = "family";
pub const PEOPLE: &str = "people";
pub const MANAGEMENT: &str = "management";

/// Of `byo-together`: whether the settings here are those of other devices, too
const SHARED: &str = "shared-settings";
/// The numbers of our requests start here, so that nobody else in this app has the same.
const FIRST: u64 = 1 << 44;
const DEVICES: &str = "sf:laptopcomputer.and.iphone fd:computer-laptop fd:computer";

pub fn has(page: &str) -> bool {
    page == NAME || needs_one(page)
}

/// There is only something on these with an account.
pub fn needs_one(page: &str) -> bool {
    [RECOVERY, TOGETHER, FOLDERS, FAMILY, PEOPLE, MANAGEMENT].contains(&page)
}

/// What `byo-devices-pages` calls it
fn there(place: &Place) -> Option<There> {
    match &*place.of {
        "" => There::read(place.page),
        of => There::read(of),
    }
}

pub struct Account {
    out: SharedOut,
    pub pages: Pages,
    shared: Domain,
    is_observing: bool,
    /// Something of these pages is shown.
    is_shown: bool,
    /// The last question whether to use the settings of another device
    asked: u64,
    /// What was chosen, until it is so
    wanted: String,
    /// Why that has failed
    problem: String,
}

impl Account {
    pub fn new(out: SharedOut) -> Self {
        // This one is enough to know whether there is an account. The rest is only observed once it is of use.
        out.batch(|em| em.observe("link-account"));
        Self {
            pages: Pages::new(out.clone(), WINDOW, Home::Settings),
            out,
            shared: Domain::default(),
            is_observing: false,
            is_shown: false,
            asked: FIRST,
            wanted: String::new(),
            problem: String::new(),
        }
    }

    pub fn is_ready(&self) -> bool {
        self.pages.model().is_ready()
    }

    /// Without the service, nobody could set up anything.
    pub fn has_page(&self, page: &str) -> bool {
        match needs_one(page) {
            true => self.is_ready(),
            false => self.pages.model().account.is_some(),
        }
    }

    /// About a single person, group and so on
    pub fn is_there(&self, place: &Place) -> bool {
        self.is_ready() && there(place).is_some_and(|p| self.pages.is_there(&p))
    }

    pub fn title(&self, place: &Place) -> String {
        there(place).map_or(String::new(), |p| self.pages.title(&p))
    }

    fn is_own(&self, id: &str) -> bool {
        self.pages.model().device(id).is_some_and(|d| d.is_own)
    }

    /// Own devices without this one
    fn others(&self) -> impl Iterator<Item = &Device> {
        let all = self.pages.model().own_devices().into_iter();
        all.filter(|d| !d.is_this && !d.is_unconfirmed && d.lost.is_empty())
    }

    pub fn has_others(&self) -> bool {
        self.others().next().is_some()
    }

    pub fn set_time(&mut self) {
        self.pages.now = byo_devices_pages::now();
    }

    pub fn tick(&mut self) {
        self.set_time();
        self.pages.tick();
    }

    pub fn set_picture(&mut self, path: Option<&str>) {
        if self.pages.picture.as_deref() != path {
            self.pages.picture = path.map(str::to_owned);
        }
    }

    pub fn has_changed(&mut self) -> bool {
        let has_changed = self.pages.has_changed();
        if self.is_ready() {
            // Other pages depend on it, too, such as whether there are devices to search on.
            self.pages.observe();
        }
        has_changed
    }

    /// Nothing of it is shown any more, so nothing has to go on.
    pub fn leave(&mut self) {
        if std::mem::take(&mut self.is_shown) {
            self.pages.close();
        }
    }

    /// A page of the window is shown now, and is drawn after this.
    pub fn enter(&mut self, place: &Place) {
        if !has(place.page) && place.page != privacy::NAME {
            return self.leave();
        }
        self.is_shown = true;
        match place.page {
            TOGETHER => {
                if !std::mem::replace(&mut self.is_observing, true) {
                    self.out.batch(|em| em.observe(SHARED));
                }
                self.problem.clear();
                self.pages.show(There::Account);
                self.pages.load_notices();
            }
            // One row there is ours.
            privacy::NAME if self.is_ready() => self.pages.open(),
            _ => {
                if let Some(place) = there(place) {
                    self.pages.show(place);
                }
            }
        }
        self.pages.has_changed();
    }

    /// Where the pages have gone by themselves. `wanted` is the page that someone wants to see: if that is about something else,
    /// it stays.
    pub fn take_move(&mut self, wanted: &str) -> Option<Place> {
        let to = self.pages.take_move()?;
        if !has(wanted) {
            return None;
        }
        let name = to.name();
        if let Some(info) = pages::find(&name) {
            return Some(Place::page(info.name));
        }
        let page = match &to {
            There::Rules | There::This => NAME,
            There::Device(id) if self.is_own(id) => NAME,
            There::Allowed(whose) if whose == "group:own" => NAME,
            There::Allowed(whose)
                if whose
                    .strip_prefix("device:")
                    .is_some_and(|d| self.is_own(d)) =>
            {
                NAME
            }
            _ if wanted == FAMILY => FAMILY,
            _ => PEOPLE,
        };
        Some(Place::someone(page, name))
    }

    /// Returns whether it was only about this.
    pub fn update(&mut self, command: &Command) -> bool {
        if self.pages.hear(command) {
            return true;
        }
        match command {
            Command::Upsert { kind, id, props } if &**kind == SHARED => {
                self.shared.id = Some(id.to_string());
                self.shared.props.clone_from(props);
            }
            Command::Patch { kind, props, .. } if &**kind == SHARED => {
                self.shared.patch(props.clone());
                // Now it is as someone has wanted it, or they see what it is instead.
                if props.iter().any(|p| p.key() == "state") {
                    self.wanted.clear();
                    self.problem.clear();
                }
            }
            Command::Destroy { kind, .. } if &**kind == SHARED => self.shared = Domain::default(),
            Command::Response { seq, props, .. } if *seq == self.asked => {
                if get(props, "error").is_some() {
                    self.wanted.clear();
                }
                self.problem = match get(props, "error") {
                    None => String::new(),
                    Some("unknown") => {
                        tr!("This device can’t be reached. Try again later.").to_owned()
                    }
                    Some(_) => tr!("Settings can’t be shared right now. Try again.").to_owned(),
                };
            }
            _ => return false,
        }
        true
    }

    /// Returns whether it was something of this.
    pub fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        if (kind, id) != ("change", "together-use") {
            return false;
        }
        let value = get(props, "value").unwrap_or_default();
        let from = match value {
            "only" => Some(""),
            _ => {
                let id = value.strip_prefix("from:");
                id.filter(|id| self.others().any(|d| d.id == *id))
            }
        };
        if let (Some(from), Some(target)) = (from, &self.shared.id) {
            self.asked += 1;
            self.problem.clear();
            value.clone_into(&mut self.wanted);
            let seq = self.asked;
            self.out
                .batch(|em| em.request("use", seq, target, &[val("from", from)]));
        }
        true
    }

    // -- What it looks like --------------------------------------------------------------------------

    /// The row at the top of the sidebar
    pub fn draw_row(&self, index: usize, id: &str) -> Part {
        let account = self.pages.model().account.as_ref();
        let name = account.filter(|_| self.is_ready()).map(|a| &*a.name);
        let (label, detail) = match name {
            Some("") => (tr!("Account"), ""),
            Some(name) => (name, tr!("Account")),
            None => (tr!("Set Up Account"), tr!("Connect your devices")),
        };
        Part::new("source-item", id, |id, page| {
            let mut props = vec![val("index", index.to_string()), val("label", label)];
            props.extend((!detail.is_empty()).then(|| val("detail", detail)));
            page.put_with("source-item", id, &props, |page| {
                page.slot("start", |page| self.draw_portrait(name, page));
            });
        })
    }

    /// `name` is nothing without an account.
    fn draw_portrait(&self, name: Option<&str>, page: &mut Page) {
        let round = "w-8 h-8 flex-none rounded-full overflow-clip";
        let picture = self.pages.picture.as_ref();
        if let Some(path) = picture.filter(|_| name.is_some()) {
            return page.view("account-round", round, |page| {
                let props = [val("path", &**path), val("size", "32")];
                page.put("thumbnail", "account-picture", &props);
            });
        }
        match name.and_then(formats::initials) {
            Some(letters) => {
                let class = format!("{round} flex items-center justify-center bg-accent");
                page.view("account-round", &class, |page| {
                    let class = "text-xs font-semibold text-white";
                    page.text("account-letters", &letters, class);
                });
            }
            None => {
                let icon = match name {
                    Some(_) => "sf:person.crop.circle.fill fd:avatar-default",
                    None => DEVICES,
                };
                page.any_icon("account-icon", icon, 28.0, "flex-none");
            }
        }
    }

    /// The page that was entered. Only `together` isn't from there.
    pub fn draw(&self, page: &mut Page) {
        for part in self.pages.parts() {
            part.draw(page);
        }
    }

    pub fn draw_receiving(&self, page: &mut Page) {
        let model = self.pages.model();
        if model.is_ready() && !model.is_child() {
            card("receiving", tr!("Receiving files"), page, |page| {
                self.pages.receiving_row(page)
            });
        }
    }

    /// “Shared Between My Devices”
    pub fn draw_together(&self, settings: &Settings, page: &mut Page) {
        let is_paused = self.pages.is_paused();
        let toggle = |key: &str, label: &str, note: &str, page: &mut Page| {
            let name = format!("together-{key}");
            let (row_id, id) = (format!("{name}-r"), format!("opt-{name}"));
            row(&row_id, label, note, page, |page| {
                switch(&id, settings.is(&name), page);
            });
            if is_paused {
                gray_out(&row_id, ("switch", &id), page);
            }
        };
        card("all-sharing", "", page, |page| self.pages.pause_row(page));
        card("together", "", page, |page| {
            let note = tr!("Paste what was copied on another device within the last two minutes");
            toggle("clipboard", tr!("Shared Clipboard"), note, page);
            let note = tr!("What you’re doing on another device is at the end of the dock");
            toggle("continue", tr!("Continue on Other Devices"), note, page);
            toggle("players", tr!("Media controls"), "", page);
            toggle("printers", tr!("Printers"), "", page);
        });
        self.draw_settings(page);
        card("together-notes", "", page, |page| {
            let label = tr!("Show notifications on my other devices");
            toggle("notifications", label, "", page);
            if settings.is("together-notifications") {
                self.pages.notices_rows(page);
            }
        });
    }

    /// Whose settings and themes this device has
    fn draw_settings(&self, page: &mut Page) {
        let props = &self.shared.props;
        let is_joined = matches!(get(props, "state"), Some("joined" | "joining"));
        // There is nothing to choose without another one.
        if self.shared.id.is_none() || !is_joined && !self.has_others() {
            return;
        }
        let mut options = vec![format!("only={}", tr!("Only for This Device"))];
        if is_joined {
            options.insert(0, format!("all={}", tr!("Same on All Devices")));
        } else {
            let same = |d: &Device| {
                let label = tr!("Same as “{name}”", name = d.name);
                format!("from:{}={label}", d.id)
            };
            options.extend(self.others().map(same));
        }
        let said = get(props, "problem").or_else(|| get(props, "status"));
        let said = byo_kit::plain::line(said.unwrap_or_default(), 200);
        let note = match () {
            () if !self.problem.is_empty() => &*self.problem,
            () if !said.is_empty() => &*said,
            () if is_joined => "",
            () => tr!("The settings that this device has now are kept for 30 days."),
        };
        card("together-settings", "", page, |page| {
            row(
                "together-settings-r",
                tr!("Settings and themes"),
                note,
                page,
                |page| {
                    let value = match &*self.wanted {
                        "" if is_joined => "all",
                        "" => "only",
                        wanted => wanted,
                    };
                    select_as_wide(
                        "together-use",
                        &options.join("\n"),
                        value,
                        "w-[200px]",
                        page,
                    );
                },
            );
            if self.pages.is_paused() {
                gray_out("together-settings-r", ("select", "together-use"), page);
            }
        });
    }
}
