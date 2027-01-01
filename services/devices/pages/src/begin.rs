//! Setting up an account, one step after the other: who one is and where the account is, and then what goes with it, which can all
//! be skipped and done later. Each of those opens the sheet that there is for it anyway, and one gets back here after that.

use byo_kit::form;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part};
use byo_kit::{tr, tr_later, tr_now, trc};

use crate::sheets::{
    self, Look, NOTE, Sheet, TEXT, cancel, choices, field, own_name, problem, text,
};
use crate::{Asked, LINK, Pages, draw, model, words};

pub const CLOUD: &str = "sf:cloud fd:network-server";
pub const LOCAL: &str = "sf:house fd:user-home";
pub const FAMILY: &str = "sf:figure.2.and.child.holdinghands fd:system-users";
const ADULT: &str = "sf:figure.stand sf:person.fill fd:avatar-default";
const CHILD: &str = "sf:figure.child sf:person fd:avatar-default";

/// Those that people can choose without knowing an address. The one for trying things out runs on this computer.
const PROVIDERS: [(&str, &str); 1] = [("localhost", tr_later!("Test Server"))];
const OTHER: &str = "other";
/// An account without a server
const NONE: &str = "none";

/// Where an account is
#[derive(Debug, Clone, PartialEq)]
pub struct Provider {
    /// The address of one that is in the list, or [`OTHER`] or [`NONE`]
    choice: String,
    /// The address of another one, as it was typed
    pub typed: String,
}

impl Provider {
    fn new(is_cloud: bool) -> Self {
        let choice = if is_cloud { PROVIDERS[0].0 } else { NONE };
        Self {
            choice: choice.to_owned(),
            typed: String::new(),
        }
    }

    fn is_cloud(&self) -> bool {
        self.choice != NONE
    }

    fn is_other(&self) -> bool {
        self.choice == OTHER
    }

    /// Nothing if there is none, or if what was typed can't be an address
    pub fn host(&self) -> Option<&str> {
        match &*self.choice {
            NONE => None,
            OTHER => Some(self.typed.trim()).filter(|t| crate::steps::is_server(t)),
            host => Some(host),
        }
    }

    fn choose(&mut self, value: &str) -> bool {
        let is_known = [OTHER, NONE].contains(&value) || PROVIDERS.iter().any(|p| p.0 == value);
        if is_known {
            value.clone_into(&mut self.choice);
        }
        is_known
    }

    /// The pop-up menu in the corner of a sheet
    pub(crate) fn part(&self, can_be_none: bool) -> Part {
        let mut options = String::new();
        for (host, label) in PROVIDERS {
            options += &format!("{host}={}\n", tr_now!(label));
        }
        options += &format!("{OTHER}={}", tr!("Other…"));
        if can_be_none {
            options += &format!("\n-\n{NONE}={}", tr!("Local Account"));
        }
        let choice = self.choice.clone();
        Part::new("view", "dp-sheet-corner", move |id, page| {
            page.view(id, "absolute end-0 top-0 flex-row", |page| {
                let props = [
                    val("options", &*options),
                    val("value", &*choice),
                    val("aria-label", tr!("Provider")),
                    val("size", "sm"),
                    val("class", "w-[134px]"),
                    val("events", "change"),
                ];
                page.put("select", "dp-provider", &props);
            });
        })
    }

    pub(crate) fn field(&self) -> Option<Part> {
        let hint = "devices.example.org";
        self.is_other()
            .then(|| field("provider", tr!("Address of the provider"), hint, false))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Step {
    Account,
    Recovery,
    Devices,
    Family,
    /// What there is already, for someone who has signed in
    There,
}

#[derive(Debug, PartialEq)]
pub struct Begin {
    pub step: Step,
    pub provider: Provider,
    /// It only waits for someone who signs in, so it isn't shown if they don't.
    pub is_signing_in: bool,
    /// The account was made here, and wasn't there before.
    pub is_new: bool,
    /// The provider that was chosen and has answered
    pub host: String,
    pub needs_invitation: bool,
    pub invitation: String,
    /// What was in the field for the name at first
    pub first_name: String,
    pub name: String,
    /// What is before the `@`
    pub user: String,
    pub error: String,
    pub is_busy: bool,
    /// Someone wants to set up a family now, so they see who can be added.
    pub has_family: bool,
}

impl Begin {
    fn new(is_cloud: bool, name: &str) -> Self {
        Self {
            step: Step::Account,
            provider: Provider::new(is_cloud),
            is_signing_in: false,
            is_new: false,
            host: String::new(),
            needs_invitation: false,
            invitation: String::new(),
            first_name: name.to_owned(),
            name: name.to_owned(),
            user: String::new(),
            error: String::new(),
            is_busy: false,
            has_family: false,
        }
    }

    pub fn is_cloud(&self) -> bool {
        self.provider.is_cloud()
    }

    fn steps(&self) -> &'static [Step] {
        match self.is_cloud() {
            true => &[Step::Account, Step::Recovery, Step::Devices, Step::Family],
            // Without a server, there is nobody who could help to recover it.
            false => &[Step::Account, Step::Devices, Step::Family],
        }
    }

    fn at(&self) -> Option<usize> {
        self.steps().iter().position(|s| *s == self.step)
    }

    fn next(&self) -> Option<Step> {
        self.steps().get(self.at()? + 1).copied()
    }

    /// Nobody can go back to before the account was made.
    fn before(&self) -> Option<Step> {
        let before = self.steps()[self.at()?.checked_sub(1)?];
        (before > Step::Account).then_some(before)
    }

    /// What can be before the `@`: what was typed, or else the first part of the name
    fn user(&self) -> Option<String> {
        let typed = self.user.trim().to_lowercase();
        let user = match typed.is_empty() {
            true => {
                let first = self.name.split_whitespace().next().unwrap_or_default();
                first.to_lowercase()
            }
            false => typed,
        };
        let is_end = |b: Option<&u8>| b.is_some_and(u8::is_ascii_alphanumeric);
        let is_inside = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_');
        let bytes = user.as_bytes();
        let is_fine = (2..=40).contains(&bytes.len())
            && is_end(bytes.first())
            && is_end(bytes.last())
            && bytes.iter().all(|b| is_inside(*b));
        is_fine.then_some(user)
    }

    fn can_create(&self) -> bool {
        let has_user = !self.is_cloud() || self.user.trim().is_empty() || self.user().is_some();
        let has_provider = !self.is_cloud() || self.provider.host().is_some();
        let has_invitation = !self.needs_invitation || !self.invitation.trim().is_empty();
        !self.name.trim().is_empty() && has_user && has_provider && has_invitation && !self.is_busy
    }

    pub fn first_field(&self) -> &'static str {
        match self.step {
            Step::Account => "dp-in-name",
            _ => "dp-sheet-body",
        }
    }
}

impl Pages {
    pub(crate) fn open_begin(&mut self, is_cloud: bool, seat: &str) {
        self.begun = None;
        let begin = Begin::new(is_cloud, &self.model.user);
        self.open_sheet(Sheet::Begin(begin), seat);
    }

    /// Someone who has an account already sees what is in it after that.
    pub(crate) fn open_sign_in(&mut self, seat: &str) {
        let provider = Provider::new(true);
        self.open_sheet(Sheet::BackIn { provider }, seat);
        self.begun = Some(Begin {
            is_signing_in: true,
            ..Begin::new(true, "")
        });
    }

    pub(crate) fn choose_provider(&mut self, value: &str) -> bool {
        let provider = match &mut self.sheet {
            Some(Sheet::Begin(begin)) if !begin.is_new && !begin.is_busy => {
                begin.host.clear();
                begin.needs_invitation = false;
                begin.error.clear();
                &mut begin.provider
            }
            Some(Sheet::BackIn { provider }) => provider,
            _ => return false,
        };
        let did = provider.choose(value);
        if did && value == OTHER {
            self.draw();
            self.page(|page| page.focus("dp-in-provider", ""));
        }
        self.draw();
        did
    }

    fn begin_mut(&mut self) -> Option<&mut Begin> {
        match &mut self.sheet {
            Some(Sheet::Begin(begin)) => Some(begin),
            _ => None,
        }
    }

    fn go_to_step(&mut self, step: Step) {
        if let Some(begin) = self.begin_mut() {
            begin.step = step;
            begin.error.clear();
            begin.is_busy = false;
        }
        self.draw();
        self.focus_step();
    }

    /// What was opened from here is done, or was canceled.
    pub(crate) fn go_on_with(&mut self, mut begin: Begin) {
        begin.is_busy = false;
        begin.error.clear();
        if !self.model.is_ready() {
            let account = self.model.account.as_ref();
            // Someone who has to wait for others now, or for some days, sees that on the page.
            let is_waiting = account.is_some_and(|a| a.digits.is_some() || a.wait.is_some());
            if is_waiting || begin.is_signing_in {
                return;
            }
        } else if begin.step < Step::Recovery && !begin.is_new {
            begin.step = Step::There;
        }
        self.sheet = Some(Sheet::Begin(begin));
    }

    /// The account can come while one is still choosing, such as from another device nearby.
    pub(crate) fn look_at_begin(&mut self) {
        let is_ready = self.model.is_ready();
        if let Some(begin) = self.begin_mut()
            && is_ready
            && begin.step < Step::Recovery
            && !begin.is_new
            && !begin.is_busy
        {
            begin.step = Step::There;
        }
    }

    /// Whether the step for the family only asks if one should be set up now
    pub(crate) fn asks_about_family(&self) -> bool {
        let has_family = matches!(&self.sheet, Some(Sheet::Begin(b)) if b.has_family);
        let family = self.model.family();
        !has_family && family.is_none_or(|f| self.model.members_of(&f.id).is_empty())
    }

    /// The button that Enter means
    pub(crate) fn next_begin(&mut self) {
        let only_asks = self.asks_about_family();
        let can_add = self.can("family-member");
        let Some(begin) = self.begin_mut() else {
            return;
        };
        match begin.step {
            Step::Account => self.create(),
            Step::Family if only_asks => {
                begin.has_family = can_add;
                self.draw();
                self.focus_step();
            }
            Step::Recovery | Step::Devices | Step::Family | Step::There => match begin.next() {
                Some(step) => self.go_to_step(step),
                None => self.close_sheet(),
            },
        }
    }

    pub(crate) fn took_provider(&mut self, found: Result<(String, bool), String>) {
        let Some(begin) = self.begin_mut() else {
            return;
        };
        begin.is_busy = false;
        match found {
            Ok((host, needs_invitation)) => {
                begin.host = host;
                begin.needs_invitation = needs_invitation;
                if begin.can_create() {
                    return self.create();
                }
                self.draw();
                self.page(|page| page.focus("dp-in-invitation", ""));
            }
            Err(why) => {
                begin.error = why;
                self.draw();
            }
        }
    }

    fn create(&mut self) {
        let is_ready = self.model.is_ready();
        let Some(begin) = self.begin_mut().filter(|b| b.can_create()) else {
            return;
        };
        begin.is_busy = true;
        begin.error.clear();
        // See whether there is one before anything is made for it.
        if begin.host.is_empty()
            && let Some(host) = begin.provider.host()
        {
            let props = [val("address", host)];
            self.ask(LINK, "server-info", &props, Asked::Provider);
            return self.draw();
        }
        // It is there already if only the provider has said no.
        if begin.is_new && is_ready {
            return self.go_to_cloud();
        }
        let props = [val("name", model::clean(&begin.name))];
        self.ask(LINK, "create-account", &props, Asked::Begun);
        self.draw();
    }

    fn go_to_cloud(&mut self) {
        let Some(begin) = self.begin_mut() else {
            return;
        };
        let mut props = vec![val("address", &*begin.host)];
        props.extend(begin.user().map(|user| val("name", user)));
        let invitation = begin.needs_invitation.then(|| begin.invitation.trim());
        props.extend(invitation.map(|i| val("invitation", i)));
        self.ask(LINK, "server", &props, Asked::InCloud);
        self.draw();
    }

    /// The account is there.
    pub(crate) fn took_account(&mut self, failed: Option<String>) {
        let Some(begin) = self.begin_mut() else {
            return;
        };
        if let Some(why) = failed {
            begin.is_busy = false;
            begin.error = why;
            return self.draw();
        }
        begin.is_new = true;
        match begin.is_cloud() {
            true => self.go_to_cloud(),
            false => self.go_to_step(Step::Devices),
        }
    }

    pub(crate) fn took_cloud(&mut self, failed: Option<String>) {
        let Some(begin) = self.begin_mut() else {
            return;
        };
        match failed {
            None => self.go_to_step(Step::Recovery),
            Some(why) => {
                begin.is_busy = false;
                begin.error = why;
                self.draw();
            }
        }
    }

    pub(crate) fn typed_begin(&mut self, field: &str, value: String) -> bool {
        let Some(begin) = self.begin_mut() else {
            return false;
        };
        match field {
            "provider" => {
                begin.provider.typed = value;
                begin.host.clear();
                begin.needs_invitation = false;
            }
            "name" => begin.name = value,
            "user" => begin.user = value,
            "invitation" => begin.invitation = value,
            _ => return false,
        }
        self.draw();
        true
    }

    /// A button of this sheet, without `sheet-begin-`
    pub(crate) fn act_in_begin(&mut self, name: &str, seat: &str) -> bool {
        let Some(begin) = self.begin_mut().filter(|b| !b.is_busy) else {
            return false;
        };
        match (name, begin.step) {
            ("back", _) => match begin.before() {
                Some(step) => self.go_to_step(step),
                None => return false,
            },
            ("sign-in", Step::Account) => {
                let mut provider = begin.provider.clone();
                if !provider.is_cloud() {
                    provider = Provider::new(true);
                }
                self.open_sheet(Sheet::BackIn { provider }, seat);
            }
            ("password" | "print-kit" | "save-kit" | "trust", Step::Recovery)
            | ("add-device", Step::Devices) => return self.act(name, seat),
            ("skip", Step::Family) => self.close_sheet(),
            ("adult" | "child", Step::Family) => {
                let family = self.model.family().map(|f| f.id.clone());
                let family = family.unwrap_or_default();
                // Nobody has to choose what they have just chosen.
                if name == "child" && self.model.could_join(&family).is_empty() {
                    self.open_child(family, seat);
                    return true;
                }
                self.open_member(family, seat);
                self.choose_role_first(name);
            }
            ("recovery" | "family" | "people", Step::There) => {
                self.begun = None;
                self.sheet = None;
                self.draw();
                return self.act(name, seat);
            }
            _ => return false,
        }
        true
    }
}

// -- What it looks like --------------------------------------------------------------------------------------------

/// A row that goes on with something, with a line about what that means
pub(crate) fn way(id: &str, icon: &str, label: &str, note: &str, page: &mut Page) {
    form::plain_row(&format!("{id}-row"), page, |page| {
        let class = "absolute -left-2 -right-2 inset-y-0 w-auto h-auto";
        let props = [
            val("aria-label", label),
            val("variant", "row"),
            val("class", class),
        ];
        page.put("button", id, &props);
        let class = "relative w-full flex flex-row items-center gap-3 py-1 pointer-events-none";
        page.view(&format!("{id}-in"), class, |page| {
            page.any_icon(&format!("{id}-icon"), icon, 24.0, "flex-none");
            page.view(
                &format!("{id}-texts"),
                "flex-1 min-w-0 flex-col gap-[2px]",
                |page| {
                    let class = "w-full text-sm font-medium skin-form-label";
                    page.text(&format!("{id}-label"), label, class);
                    if !note.is_empty() {
                        page.text(&format!("{id}-note"), note, "w-full text-xs text-fg-muted");
                    }
                },
            );
            draw::chevron(id, page);
        });
    });
}

/// Something that can be set up now, with how it is
fn thing(name: &str, label: &str, state: &str, buttons: &[(&str, &str, bool)], page: &mut Page) {
    form::wide_row(&format!("dp-begin-{name}"), label, state, page, |page| {
        for (action, label, is_possible) in buttons {
            let mut props = vec![val("label", *label), val("size", "sm")];
            props.extend((!is_possible).then(|| flag("disabled")));
            page.put("button", &format!("dp-sheet-begin-{action}"), &props);
        }
    });
}

fn names<'a>(all: impl Iterator<Item = &'a str>) -> String {
    byo_kit::formats::names(&all.collect::<Vec<_>>(), 3)
}

pub(crate) fn look(app: &Pages, begin: &Begin) -> Look {
    let mut parts = Vec::new();
    if let Some(at) = begin.at() {
        let content = tr!(
            "Step {step} of {count}",
            step = at + 1,
            count = begin.steps().len()
        );
        let class = "text-xs text-fg-muted text-center w-full";
        parts.push(text("dp-begin-at", &content, class));
    }
    let back = begin
        .before()
        .map(|_| ("begin-back", tr!("Back"), "", !begin.is_busy));
    let mut left = back;
    let mut right = vec![cancel()];
    let title = match begin.step {
        Step::Account => {
            parts.extend(begin.provider.field());
            parts.push(own_name(&begin.first_name));
            if begin.is_cloud() {
                let user = begin.user();
                let hint = match begin.user.trim().is_empty() {
                    true => user.as_deref().unwrap_or(tr!("e.g. ana")),
                    false => "",
                };
                parts.push(field("user", tr!("Address"), hint, false));
                // The whole address, once there is one
                let address = match (&user, begin.provider.host()) {
                    (None, _) if !begin.user.trim().is_empty() => {
                        Some(tr!("Only letters from a to z, digits, dots, and dashes").to_owned())
                    }
                    (Some(user), Some(host)) => Some(format!("{user}@{host}")),
                    _ => None,
                };
                parts.extend(address.map(|a| text("dp-begin-address", &a, NOTE)));
            } else {
                let note = tr!("Your devices only find each other in the same network.");
                parts.push(text("dp-begin-local", note, NOTE));
            }
            if begin.needs_invitation {
                parts.push(field("invitation", tr!("Invitation"), "", false));
                let note = tr!("New accounts need one here. Ask whoever runs it.");
                parts.push(text("dp-begin-invitation", note, NOTE));
            }
            left = Some(("begin-sign-in", tr!("Sign In…"), "", !begin.is_busy));
            right.push(("next", tr!("Create Account"), "primary", begin.can_create()));
            tr!("Create Account")
        }
        Step::Recovery => {
            let note = tr!("Choose how you get back in if you lose all of your devices.");
            parts.push(text("dp-sheet-note", note, TEXT));
            let account = app.model.account.as_ref();
            let has = |way: &str| account.is_some_and(|a| a.recovery.iter().any(|w| w == way));
            parts.push(choices("dp-begin-ways", "", flag("only-people"), |page| {
                let (state, label) = match has("password") {
                    true => (trc!("state", "Done"), tr!("Change…")),
                    false => (tr!("You also get a code by email."), tr!("Set Up…")),
                };
                let can = app.can("password");
                thing(
                    "password",
                    tr!("Email and password"),
                    state,
                    &[("password", label, can)],
                    page,
                );
                let state = match has("kit") {
                    true => trc!("state", "Done"),
                    false => tr!("A page or file for a safe place"),
                };
                let can = app.can("save-kit");
                let buttons = [
                    ("print-kit", tr!("Print…"), can),
                    ("save-kit", tr!("Save…"), can),
                ];
                thing("kit", tr!("Recovery Kit"), state, &buttons, page);
                // Nobody is known yet in a new account, so there would be nobody to choose.
                if !app.model.people.is_empty() {
                    let trusted = app.model.trusted();
                    let trusted = names(trusted.iter().map(|p| &*p.name));
                    let state = match trusted.is_empty() {
                        true => tr!("Someone confirms that it’s you"),
                        false => &*trusted,
                    };
                    thing(
                        "trust",
                        tr!("Trusted person"),
                        state,
                        &[("trust", tr!("Choose…"), can)],
                        page,
                    );
                }
            }));
            right = vec![on(has("password") || has("kit") || has("people"))];
            // Translators: How to get back into an account if all devices are lost
            tr!("Recovery")
        }
        Step::Devices => {
            let others = draw::other_devices(app);
            let note = match begin.is_cloud() {
                true => tr!("Share files, the clipboard, and notifications between them."),
                false => tr!("Without a second device, your account is lost if you lose this one."),
            };
            parts.push(text("dp-sheet-note", note, TEXT));
            parts.push(choices(
                "dp-begin-devices",
                "",
                flag("only-people"),
                |page| {
                    for (i, device) in others.iter().enumerate() {
                        let (id, icon) =
                            (format!("dp-begin-device-{i}"), words::icon(&device.kind));
                        form::row_with_icon(&id, icon, &device.name, "", page, |_| ());
                    }
                    let note = tr!("Have it turned on and with you");
                    thing(
                        "add-device",
                        tr!("Another device"),
                        note,
                        &[("add-device", tr!("Add Device…"), true)],
                        page,
                    );
                },
            ));
            right = vec![on(!others.is_empty())];
            tr!("Your Devices")
        }
        Step::Family => {
            let note = tr!("Share folders and calendars, and help each other.");
            parts.push(text("dp-sheet-note", note, TEXT));
            if app.asks_about_family() {
                right = vec![
                    // Translators: A button that goes on without doing this step
                    ("begin-skip", tr!("Skip"), "", true),
                    (
                        "next",
                        tr!("Set Up Family"),
                        "primary",
                        app.can("family-member"),
                    ),
                ];
                return Look {
                    title: tr!("Family").to_owned(),
                    parts,
                    left,
                    right,
                };
            }
            let family = app.model.family();
            let members = family
                .map(|f| app.model.members_of(&f.id))
                .unwrap_or_default();
            parts.push(choices(
                "dp-begin-family",
                "",
                flag("only-people"),
                |page| {
                    for (i, member) in members.iter().enumerate() {
                        let id = format!("dp-begin-member-{i}");
                        let role =
                            crate::family::role(&member.role).map_or("", |r| tr_now!(r.label));
                        let name = app.model.name_of(member);
                        form::row_with_icon(&id, sheets::PERSON, name, role, page, |_| ());
                    }
                    let can = app.can("family-member");
                    for (role, icon, label, note) in [
                        (
                            "adult",
                            ADULT,
                            tr!("An adult"),
                            tr!("Has their own account"),
                        ),
                        (
                            "child",
                            CHILD,
                            tr!("A child"),
                            tr!("Adults approve who they get to know"),
                        ),
                    ] {
                        let id = format!("dp-begin-{role}");
                        form::row_with_icon(&id, icon, label, note, page, |page| {
                            let mut props = vec![val("label", tr!("Add…")), val("size", "sm")];
                            props.extend((!can).then(|| flag("disabled")));
                            page.put("button", &format!("dp-sheet-begin-{role}"), &props);
                        });
                    }
                },
            ));
            right = vec![match members.is_empty() {
                true => ("next", tr!("Skip"), "", true),
                false => ("next", tr!("Done"), "primary", true),
            }];
            tr!("Family")
        }
        Step::There => {
            let account = app.model.account.as_ref();
            parts.push(text(
                "dp-sheet-note",
                tr!("Your account already has:"),
                TEXT,
            ));
            parts.push(choices("dp-begin-there", "", flag("only-people"), |page| {
                let devices = draw::other_devices(app);
                let devices = names(devices.iter().map(|d| &*d.name));
                let none = |list: String| {
                    if list.is_empty() {
                        tr!("None").to_owned()
                    } else {
                        list
                    }
                };
                form::row_with_icon(
                    "dp-begin-there-devices",
                    sheets::DEVICES,
                    tr!("Devices"),
                    &none(devices),
                    page,
                    |_| (),
                );
                if account.is_some_and(|a| !a.server.is_empty()) {
                    let ways = account.map_or(0, |a| {
                        a.recovery
                            .iter()
                            .filter(|w| *w != "none" && *w != "devices")
                            .count()
                    });
                    let note = if ways > 0 { tr!("On") } else { tr!("Off") };
                    way(
                        "dp-sheet-begin-recovery",
                        sheets::RECOVERY,
                        tr!("Recovery"),
                        note,
                        page,
                    );
                }
                let family = app.model.family();
                let members = family
                    .map(|f| app.model.members_of(&f.id))
                    .unwrap_or_default();
                let members = names(members.iter().map(|m| app.model.name_of(m)));
                way(
                    "dp-sheet-begin-family",
                    sheets::PEOPLE,
                    tr!("Family"),
                    &none(members),
                    page,
                );
                let people = names(app.model.people.iter().map(|p| &*p.name));
                way(
                    "dp-sheet-begin-people",
                    sheets::PERSON,
                    tr!("People"),
                    &none(people),
                    page,
                );
            }));
            left = None;
            right = vec![("cancel", tr!("Done"), "primary", true)];
            tr!("You’re Signed In")
        }
    };
    if begin.is_busy {
        parts.push(text("dp-sheet-busy", tr!("One moment…"), NOTE));
    }
    parts.extend(problem(&begin.error));
    Look {
        title: title.to_owned(),
        parts,
        left,
        right,
    }
}

/// The button to the next step. It only says that something was left out if that is so.
fn on(is_done: bool) -> sheets::Button {
    match is_done {
        true => ("next", tr!("Continue"), "primary", true),
        false => ("next", tr!("Skip"), "", true),
    }
}
