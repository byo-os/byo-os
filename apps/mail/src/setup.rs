//! Adding accounts, and what can be changed about them, in a sheet of the window.
//!
//! Nothing but the domain of the address is told to anyone until someone has seen which servers get the password.

use std::collections::HashMap;

use byo::Prop;
use byo_kit::dialog::{Actions, Dialog};
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts, cut, flag_if, shorten};
use byo_kit::props::{get, has};
use byo_kit::{tr, trc};

use super::draw;
use super::fitting::What;
use super::{Account, Mail};

const NOTE: &str = "text-sm text-fg-muted w-full shrink-0";

/// How wide the sheet is, whatever it shows
const WIDTH: u32 = 500;

fn security() -> String {
    let none = tr!("None (only on this computer)");
    format!("tls=TLS\nstarttls=STARTTLS\nnone={none}")
}

/// What is shown
#[derive(Debug, Clone, Copy, PartialEq)]
enum Stage {
    /// Who is it?
    Start,
    /// Where does the password go?
    Servers,
    /// Is this the certificate of the server?
    Certificate,
    /// All about an account
    Edit,
    Password,
    /// Should it go?
    Remove,
}

impl Stage {
    /// About how high the sheet is, if nobody can say it
    fn height(self) -> f64 {
        match self {
            Self::Start => 270.0,
            Self::Password => 180.0,
            Self::Remove => 220.0,
            Self::Certificate => 300.0,
            Self::Servers => 380.0,
            Self::Edit => 560.0,
        }
    }

    /// What to write first. In the others, Enter shouldn't change anything by accident.
    fn field(self) -> &'static str {
        match self {
            Self::Start => "setup-name",
            Self::Password => "setup-password",
            _ => "setup-body",
        }
    }
}

/// What was asked for
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Asked {
    Find,
    /// Try to log in, with what is there now
    Try,
    Account,
    Remove,
}

/// A certificate that nobody whom the computer trusts has signed
#[derive(Debug, Clone, Default, PartialEq)]
struct Certificate {
    /// `imap` or `smtp`, if that is known
    at: String,
    host: String,
    print: String,
}

pub struct Setup {
    number: u64,
    stage: Stage,
    /// The account, unless it is a new one
    account: Option<String>,
    /// What is in the fields, and what we have put there
    now: HashMap<String, String>,
    first: HashMap<String, String>,
    note: String,
    help: String,
    /// Where the settings are from
    source: String,
    is_impossible: bool,
    certificate: Certificate,
    /// Where to go back to if nobody trusts it
    before: Stage,
    problem: String,
    is_busy: bool,
    forgets_password: bool,
    /// Someone has asked for this, instead of having no account.
    is_wanted: bool,
    /// The stage in which a field has got the focus already
    focused: Option<Stage>,
    /// What the height that the window has is for, once it is there, and the one that it is about to get
    shown: Option<(Stage, String)>,
    wanted: Option<(Stage, String)>,
    parts: Parts,
}

impl Setup {
    fn new(number: u64, account: Option<&Account>) -> Self {
        let stage = match account.map(|a| &*a.state) {
            None => Stage::Start,
            Some("login" | "password") => Stage::Password,
            Some("certificate") => Stage::Certificate,
            Some(_) => Stage::Edit,
        };
        Self {
            number,
            stage,
            account: account.map(|a| a.id.clone()),
            now: HashMap::new(),
            first: HashMap::new(),
            note: String::new(),
            help: String::new(),
            source: String::new(),
            is_impossible: false,
            certificate: account.map_or_else(Certificate::default, |a| Certificate {
                at: String::new(),
                host: a.host.clone(),
                print: a.print.clone(),
            }),
            before: match stage {
                Stage::Certificate => Stage::Edit,
                stage => stage,
            },
            problem: String::new(),
            is_busy: false,
            forgets_password: true,
            is_wanted: false,
            focused: None,
            shown: None,
            wanted: None,
            parts: Parts::default(),
        }
    }

    fn text(&self, name: &str) -> &str {
        self.now.get(name).map_or("", String::as_str)
    }

    fn set(&mut self, name: &str, value: &str) {
        self.now.insert(name.to_owned(), value.to_owned());
    }

    /// Show something else. The fields for that have what is known by now.
    fn go(&mut self, stage: Stage) {
        self.stage = stage;
        self.problem.clear();
        self.first = self.now.clone();
        // It isn't put into a field again. Whoever goes back types it again.
        self.first.remove("password");
    }

    fn learn(&mut self, props: &[Prop]) {
        for server in ["imap", "smtp"] {
            for part in ["host", "port", "security", "pin"] {
                let name = format!("{server}-{part}");
                self.set(&name, get(props, &name).unwrap_or_default());
            }
        }
        for name in ["login", "label", "name", "address", "signature"] {
            if let Some(value) = get(props, name) {
                self.set(name, value);
            }
        }
    }

    /// Whether the password would go somewhere else than before. Then what was said about a certificate
    /// doesn't count any more.
    fn forget_pins(&mut self, name: &str) {
        if let Some((server, "host" | "port" | "security")) = name.split_once('-') {
            self.now.remove(&format!("{server}-pin"));
        }
    }

    /// Someone says that the certificate is fine. That is only for this server. If both are the same, nobody has to
    /// say it twice.
    fn trust(&mut self) {
        let Certificate { at, host, print } = self.certificate.clone();
        let is_it = |s: &Self, server: &str| {
            let its = s.text(&format!("{server}-host")).trim();
            its.eq_ignore_ascii_case(&host)
        };
        let at = match &*at {
            "" if is_it(self, "imap") => "imap",
            "" => "smtp",
            at => at,
        };
        for server in ["imap", "smtp"] {
            let pin = format!("{server}-pin");
            if server == at || (is_it(self, server) && self.text(&pin).is_empty()) {
                self.set(&pin, &print);
            }
        }
    }

    /// Everything that the height of the sheet depends on. The rest is always as high.
    fn shape(&self) -> (Stage, String) {
        let Certificate { host, print, .. } = &self.certificate;
        let texts: [&str; 5] = match self.stage {
            Stage::Start | Stage::Edit => [""; 5],
            Stage::Servers => [&self.source, &self.note, &self.help, "", ""],
            Stage::Password | Stage::Remove => [self.text("address"), "", "", "", ""],
            Stage::Certificate => {
                let [imap, smtp] = ["imap-pin", "smtp-pin"].map(|pin| self.text(pin));
                [host, print, imap, smtp, self.text("imap-host")]
            }
        };
        let has_servers = matches!(self.stage, Stage::Servers | Stage::Edit);
        let is_open = has_servers && self.is_open();
        let all = format!("{}\n{}\n{is_open}", self.problem, texts.join("\n"));
        (self.stage, all)
    }

    /// Whether people see the step that this is at, and not still the one before. Nobody can agree to something
    /// that isn't there yet, such as with a double click.
    fn is_seen(&self) -> bool {
        self.shown
            .as_ref()
            .is_some_and(|(stage, _)| *stage == self.stage)
    }

    /// Whether a server gets everything as it is, and isn't on this computer
    fn is_open(&self) -> bool {
        let is_open = |server: &str| {
            let host = self.text(&format!("{server}-host")).trim();
            let is_here = matches!(host, "localhost" | "127.0.0.1" | "::1");
            self.text(&format!("{server}-security")) == "none" && !is_here
        };
        is_open("imap") || is_open("smtp")
    }

    fn can_go_on(&self) -> bool {
        let is_there = |name: &str| !self.text(name).trim().is_empty();
        let has_servers = || is_there("imap-host") && is_there("smtp-host");
        !self.is_busy
            && match self.stage {
                Stage::Start => is_there("address") && is_there("password"),
                Stage::Servers => has_servers() && !self.is_impossible,
                Stage::Edit => has_servers() && is_there("address"),
                Stage::Password => is_there("password"),
                Stage::Certificate | Stage::Remove => true,
            }
    }

    fn servers(&self) -> Vec<Prop> {
        let mut all = Vec::new();
        for server in ["imap", "smtp"] {
            for part in ["host", "port", "security", "pin"] {
                let name = format!("{server}-{part}");
                all.push(val(&name, self.text(&name).trim()));
            }
        }
        all
    }
}

impl Mail {
    /// Add an account, or show an existing one.
    pub fn set_up(&mut self, id: Option<String>) {
        self.end_setup();
        self.next += 1;
        let account = id.as_deref().and_then(|id| self.account(id)).cloned();
        let mut setup = Setup::new(self.next, account.as_ref());
        if let Some(account) = &account {
            setup.set("label", &account.label);
            setup.set("address", &account.address);
            setup.problem.clone_from(&account.error);
            // Until all about it is there
            setup.is_busy = true;
        }
        setup.is_wanted = !self.accounts.is_empty();
        let number = setup.number;
        self.setup = Some(setup);
        if let Some(account) = account {
            let id = [val("id", account.id)];
            self.ask("account", &id, super::Asked::Setup(number, Asked::Account));
        }
        self.draw_setup();
    }

    /// The accounts came later than the service, and nobody has written anything into the sheet that asks for one.
    pub fn need_no_setup(&mut self) {
        let is_untouched = |s: &Setup| s.stage == Stage::Start && s.now.is_empty() && !s.is_wanted;
        if self.setup.as_ref().is_some_and(is_untouched) && !self.accounts.is_empty() {
            self.end_setup();
        }
    }

    pub fn end_setup(&mut self) {
        self.end_fitting(What::Setup);
        if self.setup.take().is_some_and(|s| s.shown.is_some()) {
            self.page(|page| page.remove("app-window", "setup"));
        }
    }

    fn draw_setup(&mut self) {
        let Some(setup) = &mut self.setup else { return };
        let shape = setup.shape();
        if setup.shown.as_ref() == Some(&shape) {
            setup.wanted = None;
            self.end_fitting(What::Setup);
            return self.update_setup(None);
        }
        // Another height is on its way already.
        if setup.wanted.as_ref() == Some(&shape) {
            return;
        }
        setup.wanted = Some(shape);
        let guess = setup.stage.height();
        let mut page = Page::new(());
        for part in draw(setup, true) {
            part.draw(&mut page);
        }
        self.measure(What::Setup, WIDTH, guess, &page);
    }

    /// Show what the sheet is for now, as it is known how high that is.
    pub fn show_setup(&mut self, height: f64) {
        self.update_setup(Some(height));
        let Some(setup) = &mut self.setup else { return };
        // `autofocus` never takes the focus from anything, also not from the list behind the sheet.
        let stage = setup.stage;
        if setup.focused.replace(stage) != Some(stage) {
            self.page(|page| page.focus(stage.field(), ""));
        }
    }

    /// The window and what is in it change at once.
    fn update_setup(&mut self, height: Option<f64>) {
        let Some(setup) = &mut self.setup else { return };
        let mut page = Page::new(());
        if let Some(height) = height {
            let shape = setup.shape();
            let is_there = setup.shown.replace(shape).is_some();
            setup.wanted = None;
            match is_there {
                true => page.patch("app-window", "setup", &[val("height", height.to_string())]),
                false => {
                    let size = (WIDTH, height as u32);
                    draw::sheet_window("setup", tr!("Account"), size, &mut page, |_| ());
                }
            }
        }
        let mut parts = std::mem::take(&mut setup.parts);
        parts.update("setup-body", draw(setup, false), &mut page);
        setup.parts = parts;
        page.send(&self.out);
    }

    pub fn set_up_with(&mut self, number: u64, asked: Asked, props: &[Prop]) {
        let Some(setup) = self.setup.as_mut().filter(|s| s.number == number) else {
            return;
        };
        setup.is_busy = false;
        match asked {
            Asked::Find => {
                setup.learn(props);
                let text = |name: &str| get(props, name).unwrap_or_default().to_owned();
                (setup.note, setup.help) = (text("note"), text("help"));
                setup.source = text("source");
                setup.is_impossible = has(props, "impossible");
                setup.go(Stage::Servers);
            }
            Asked::Account => {
                setup.learn(props);
                let stage = setup.stage;
                let problem = std::mem::take(&mut setup.problem);
                setup.go(stage);
                setup.problem = problem;
            }
            Asked::Try | Asked::Remove => return self.end_setup(),
        }
        self.draw_setup();
    }

    pub fn set_up_failed(&mut self, number: u64, asked: Asked, error: &str, props: &[Prop]) {
        let Some(setup) = self.setup.as_mut().filter(|s| s.number == number) else {
            return;
        };
        setup.is_busy = false;
        let print = get(props, "print").filter(|p| !p.is_empty());
        if let Some(print) = print.filter(|_| get(props, "kind") == Some("certificate")) {
            setup.certificate = Certificate {
                at: get(props, "at").unwrap_or_default().to_owned(),
                host: get(props, "host").unwrap_or_default().to_owned(),
                print: print.to_owned(),
            };
            if setup.stage != Stage::Certificate {
                setup.before = setup.stage;
            }
            setup.go(Stage::Certificate);
            return self.draw_setup();
        }
        if asked == Asked::Find {
            // Whoever knows the servers can write them down.
            for (name, value) in [
                ("imap-port", "993"),
                ("imap-security", "tls"),
                ("smtp-port", "465"),
                ("smtp-security", "tls"),
            ] {
                setup.set(name, value);
            }
            let address = setup.text("address").trim().to_owned();
            setup.set("login", &address);
            setup.go(Stage::Servers);
        } else if setup.stage == Stage::Certificate {
            let before = setup.before;
            setup.go(before);
        }
        setup.problem = match error {
            "unhandled" => {
                tr!("The mail service isn’t running, or Mail isn’t allowed to use it.").to_owned()
            }
            error => error.to_owned(),
        };
        self.draw_setup();
    }

    /// Ask for what the button says that goes on.
    fn go_on(&mut self) {
        let parent = val("parent", self.global("w"));
        let Some(setup) = self.setup.as_mut().filter(|s| s.can_go_on()) else {
            return;
        };
        // While it is tried, the sheet stays as it is.
        let stage = match setup.stage {
            Stage::Certificate => {
                setup.trust();
                setup.before
            }
            stage => stage,
        };
        let id = setup.account.as_deref().map(|id| val("id", id));
        let mut props: Vec<_> = id.into_iter().collect();
        let (kind, asked) = match stage {
            Stage::Start => {
                props.push(val("address", setup.text("address").trim()));
                ("find-settings", Asked::Find)
            }
            Stage::Password => {
                // A certificate that someone trusts now is part of the account.
                props.push(val("password", setup.text("password")));
                props.push(parent);
                match setup.certificate.print.is_empty() {
                    true => ("set-password", Asked::Try),
                    false => {
                        props.extend(setup.servers());
                        ("change-account", Asked::Try)
                    }
                }
            }
            Stage::Remove => {
                flag_if(&mut props, "forget-password", setup.forgets_password);
                ("remove-account", Asked::Remove)
            }
            Stage::Servers | Stage::Edit | Stage::Certificate => {
                for name in ["address", "name", "label", "login"] {
                    props.push(val(name, setup.text(name).trim()));
                }
                props.push(val("password", setup.text("password")));
                props.push(val("signature", setup.text("signature")));
                props.extend(setup.servers());
                props.push(parent);
                let is_new = setup.account.is_none();
                let kind = if is_new {
                    "add-account"
                } else {
                    "change-account"
                };
                (kind, Asked::Try)
            }
        };
        setup.is_busy = true;
        let number = setup.number;
        self.ask(kind, &props, super::Asked::Setup(number, asked));
        self.draw_setup();
    }

    pub fn setup_event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let value = get(props, "value").unwrap_or_default();
        let Some(setup) = &mut self.setup else {
            return false;
        };
        let name = id.strip_prefix("setup-").unwrap_or_default();
        match (name, kind) {
            ("", "close") => self.end_setup(),
            // It is told how large it can be if the window behind it is too low.
            ("", "configure") => self.resize("setup", props),
            ("body", "keydown") => match get(props, "key") {
                Some("Escape") => self.end_setup(),
                _ => return false,
            },
            ("cancel", "press") => self.end_setup(),
            ("next" | "back" | "remove" | "help", "press") if !setup.is_seen() => {}
            ("next", "press") => self.go_on(),
            ("back", "press") => {
                let stage = match setup.stage {
                    Stage::Certificate => setup.before,
                    Stage::Remove => Stage::Edit,
                    _ => {
                        setup.now.remove("password");
                        Stage::Start
                    }
                };
                setup.go(stage);
                self.draw_setup();
            }
            ("remove", "press") => {
                setup.go(Stage::Remove);
                self.draw_setup();
            }
            ("help", "press") => {
                let url = setup.help.clone();
                self.open_with(&[val("url", url)]);
            }
            ("forget", "change") => {
                setup.forgets_password = match get(props, "checked") {
                    Some(checked) => checked == "true",
                    None => has(props, "checked"),
                };
            }
            (_, "input" | "change") => {
                if setup.text(name) != value {
                    setup.set(name, value);
                    setup.forget_pins(name);
                }
                // Enter is what the button is for, except where it breaks a line.
                match has(props, "entered") && name != "signature" && setup.is_seen() {
                    true => self.go_on(),
                    false => self.draw_setup(),
                }
            }
            _ => return false,
        }
        true
    }
}

// -- What it looks like -------------------------------------------------------------

fn row(name: &str, label: &str, inside: impl FnOnce(&str, &mut Page)) -> Part {
    let field = format!("setup-{name}");
    Part::new("view", format!("setup-row-{name}"), |id, page| {
        let class = "w-full shrink-0 flex-row items-center gap-3 phone:flex-col phone:items-stretch phone:gap-1";
        page.view(id, class, |page| {
            let class = "text-sm text-fg-muted w-24 shrink-0 text-end truncate phone:w-full phone:text-start";
            page.text(&format!("{id}-label"), label, class);
            let class = "flex-1 min-w-0 flex-row items-center gap-3 phone:flex-none phone:w-full";
            page.view(&format!("{id}-fields"), class, |page| inside(&field, page));
        });
    })
}

fn field(setup: &Setup, name: &str, label: &str, more: &[Prop]) -> Part {
    row(name, label, |id, page| {
        let mut props = vec![
            val("value", setup.first.get(name).map_or("", String::as_str)),
            val("spelling", "off"),
            val("events", "input,change"),
            val("class", "flex-1 min-w-0"),
        ];
        // For a compositor that starts later than we do, which never gets `.focus`
        flag_if(&mut props, "autofocus", id == setup.stage.field());
        props.extend_from_slice(more);
        page.put("text-field", id, &props);
    })
}

fn password(setup: &Setup, label: &str) -> Part {
    let mut more = vec![val("purpose", "password")];
    if setup.stage == Stage::Edit {
        // Translators: A placeholder in the field for the password, which stays as it is if nothing is typed
        more.push(val("placeholder", tr!("Unchanged")));
    }
    field(setup, "password", label, &more)
}

/// The name of a server, its port, and how it is encrypted
fn server(setup: &Setup, name: &str, label: &str) -> [Part; 2] {
    let of = |part: &str| format!("{name}-{part}");
    let first = |name: &str| setup.first.get(name).map_or("", String::as_str).to_owned();
    let host = row(&of("host"), label, |id, page| {
        let field = |name: &str, class: &str| {
            [
                val("value", first(name)),
                val("spelling", "off"),
                val("events", "input,change"),
                val("class", class),
            ]
        };
        page.put("text-field", id, &field(&of("host"), "flex-1 min-w-0"));
        let port = of("port");
        page.put(
            "text-field",
            &format!("setup-{port}"),
            &field(&port, "w-16 shrink-0"),
        );
    });
    let security = row(&of("security"), tr!("Encryption"), |id, page| {
        let props = [
            val("options", security()),
            // It shows this, and not what someone has just chosen.
            val("value", setup.text(&of("security"))),
            val("class", "min-w-0"),
        ];
        page.put("select", id, &props);
    });
    [host, security]
}

/// In groups of four, so that people can compare it
fn show_print(print: &str) -> String {
    let letters: Vec<char> = print.chars().filter(char::is_ascii_hexdigit).collect();
    let groups = letters.chunks(4).map(|c| c.iter().collect::<String>());
    groups.collect::<Vec<_>>().join(" ")
}

/// What is in the sheet, or the same to see how high it is
fn draw(setup: &Setup, is_measured: bool) -> Vec<Part> {
    let mut all = Vec::new();
    let text = draw::text;
    let title = match setup.stage {
        Stage::Start => tr!("Add account"),
        Stage::Servers => tr!("Check the servers"),
        Stage::Certificate => tr!("The server’s identity can’t be verified"),
        Stage::Edit => tr!("Account"),
        Stage::Password => tr!("Password"),
        Stage::Remove => tr!("Remove this account?"),
    };
    // What doesn't fit can be scrolled, but not the buttons.
    let inside = match setup.stage {
        Stage::Start => start(setup),
        Stage::Servers => servers(setup),
        Stage::Certificate => certificate(setup),
        Stage::Edit => edit(setup),
        Stage::Password => vec![
            text(
                "setup-note",
                &tr!(
                    "Enter the password for {address}. It’s saved in Passwords.",
                    address = setup.text("address")
                ),
                NOTE,
            ),
            password(setup, tr!("Password")),
        ],
        Stage::Remove => remove(setup),
    };
    all.push(Part::new("scroll-view", "setup-form-scroll", |_, page| {
        // It goes over the padding of the sheet, so that its bar is at the edge.
        let class = match is_measured {
            true => "shrink-0 -mx-dialog",
            false => "flex-1 min-h-0 -mx-dialog",
        };
        page.scroll("setup-form", class, "flex-col gap-3 px-dialog", |page| {
            inside.into_iter().for_each(|part| part.draw(page))
        });
    }));
    if !setup.problem.is_empty() {
        let class = "text-sm text-danger w-full shrink-0";
        all.push(text("setup-problem", &cut(&setup.problem, 400), class));
    }
    let dialog = Dialog::new("setup-dialog", title, actions(setup)).fills();
    let dialog = match setup.stage {
        Stage::Start | Stage::Servers => dialog.cancel_apart(),
        _ => dialog,
    };
    vec![dialog.part(all)]
}

fn actions(setup: &Setup) -> Actions {
    let all = Actions::new().cancel("setup-cancel", tr!("Cancel"));
    let (back, next) = (("setup-back", tr!("Back")), "setup-next");
    let label = |usual| match setup.stage {
        _ if !setup.is_busy => usual,
        Stage::Start => tr!("Searching…"),
        Stage::Remove => tr!("Removing…"),
        _ => tr!("Connecting…"),
    };
    let all = match setup.stage {
        Stage::Start => all.confirm(next, label(tr!("Continue"))),
        Stage::Servers => all.also(back.0, back.1).confirm(next, label(tr!("Add"))),
        Stage::Certificate => {
            let all = all.also(back.0, back.1);
            all.danger(next, label(tr!("Trust Anyway")))
        }
        Stage::Remove => all.also(back.0, back.1).danger(next, label(tr!("Remove"))),
        Stage::Edit => {
            let all = all.extra("setup-remove", tr!("Remove…"));
            all.confirm(next, label(tr!("Save")))
        }
        Stage::Password => all.confirm(next, label(tr!("Save"))),
    };
    // That is about the last one, which goes on.
    all.disabled_if(!setup.can_go_on())
}

fn start(setup: &Setup) -> Vec<Part> {
    let note = tr!(
        "Mail looks up the servers with the part of your address after the “@”. You can \
                check them before your password is sent."
    );
    let name = [val("placeholder", tr!("Shown to recipients"))];
    let address = [
        val("placeholder", "name@example.org"),
        val("format", "email"),
    ];
    vec![
        draw::text("setup-note", note, NOTE),
        field(setup, "name", tr!("Name"), &name),
        field(setup, "address", tr!("Email address"), &address),
        password(setup, tr!("Password")),
    ]
}

fn servers(setup: &Setup) -> Vec<Part> {
    let mut all = Vec::new();
    let source = match &*setup.source {
        "list" => tr!("These are the known servers of this provider."),
        "provider" => tr!("The provider lists these servers."),
        "dns" => tr!("The domain lists these servers."),
        "guess" => {
            tr!(
                "No servers are listed for this address. These are a guess, so check them carefully."
            )
        }
        _ => tr!("Ask your provider which servers to enter."),
    };
    all.push(draw::text(
        "setup-note",
        &tr!("{source} Your password is sent to these servers.", source),
        NOTE,
    ));
    if !setup.note.is_empty() {
        let class = "text-sm text-fg w-full shrink-0";
        all.push(draw::text("setup-hint", &cut(&setup.note, 500), class));
    }
    // Only a page that is encrypted, as this may be from the domain itself
    if setup.help.starts_with("https://") {
        all.push(Part::new("view", "setup-help-row", |id, page| {
            page.view(id, "w-full shrink-0 flex-row", |page| {
                let label = tr!(
                    "Open {website}",
                    website = shorten(super::words::host(&setup.help), 40)
                );
                let props = [val("label", label), val("size", "sm")];
                page.put("button", "setup-help", &props);
            });
        }));
    }
    all.extend(server(setup, "imap", tr!("Incoming mail")));
    all.extend(server(setup, "smtp", tr!("Outgoing mail")));
    all.extend(open_note(setup));
    all.push(field(setup, "login", tr!("User name"), &[]));
    all
}

/// What it means to have no encryption
fn open_note(setup: &Setup) -> Option<Part> {
    let note = tr!(
        "Without encryption, anyone on the network can read your mail and password. This is \
                only allowed for a server on this computer."
    );
    let class = "text-sm text-danger w-full shrink-0";
    setup
        .is_open()
        .then(|| draw::text("setup-open", note, class))
}

fn certificate(setup: &Setup) -> Vec<Part> {
    let Certificate { host, print, .. } = &setup.certificate;
    let note = tr!(
        "The certificate of {server} isn’t trusted by this computer. Someone could be intercepting the \
         connection and would get your password. Only continue if this is your own server and this \
         is its fingerprint (SHA-256):",
        server = shorten(host, 100)
    );
    let class = "text-sm font-mono text-fg w-full shrink-0 p-3 rounded-card bg-raised";
    let mut all = vec![
        draw::text("setup-note", &note, NOTE),
        draw::text("setup-print", &show_print(print), class),
    ];
    let is_other = |server: &str| {
        let pin = setup.text(&format!("{server}-pin"));
        !pin.is_empty() && !pin.eq_ignore_ascii_case(print)
    };
    let is_its = |server: &&str| setup.text(&format!("{server}-host")).trim() == host;
    if ["imap", "smtp"].into_iter().filter(is_its).any(is_other) {
        let note = tr!(
            "You trusted a different certificate before. Unless you know that it was replaced, don’t continue."
        );
        let class = "text-sm font-semibold text-danger w-full shrink-0";
        all.push(draw::text("setup-changed", note, class));
    }
    all
}

fn edit(setup: &Setup) -> Vec<Part> {
    // Translators: The text at the end of each email
    let signature = row("signature", trc!("mail", "Signature"), |id, page| {
        let props = [
            flag("multiline"),
            val("rows", "3"),
            val(
                "value",
                setup.first.get("signature").map_or("", String::as_str),
            ),
            val("events", "input,change"),
            val("class", "flex-1 min-w-0"),
        ];
        page.put("text-field", id, &props);
    });
    let mut all = vec![
        field(setup, "label", tr!("Account name"), &[]),
        field(setup, "name", tr!("Name"), &[]),
        field(
            setup,
            "address",
            tr!("Email address"),
            &[val("format", "email")],
        ),
        signature,
    ];
    all.extend(server(setup, "imap", tr!("Incoming mail")));
    all.extend(server(setup, "smtp", tr!("Outgoing mail")));
    all.extend(open_note(setup));
    all.push(field(setup, "login", tr!("User name"), &[]));
    all.push(password(setup, tr!("Password")));
    all
}

fn remove(setup: &Setup) -> Vec<Part> {
    let note = tr!(
        "Mail from {address} will be deleted from this computer, including changes that haven’t reached \
         the server yet. Mail on the server is kept.",
        address = setup.text("address")
    );
    let forget = Part::new("checkbox", "setup-forget", |id, page| {
        let props = [
            val("label", tr!("Also delete the saved password")),
            val("checked", setup.forgets_password.to_string()),
        ];
        page.put("checkbox", id, &props);
    });
    vec![draw::text("setup-note", &note, NOTE), forget]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prints() {
        assert_eq!(show_print("a27f536c93c6"), "a27f 536c 93c6");
        assert_eq!(show_print("a2:7f:53"), "a27f 53");
    }

    #[test]
    fn only_what_matters_changes_the_height() {
        let mut setup = Setup::new(1, None);
        setup.go(Stage::Servers);
        let before = setup.shape();
        setup.set("imap-host", "mail.example.org");
        assert_eq!(setup.shape(), before);
        setup.set("imap-security", "none");
        assert_ne!(setup.shape(), before);
        assert!(!setup.is_seen());
        setup.shown = Some(before);
        assert!(setup.is_seen());
    }

    #[test]
    fn another_server_needs_trust_again() {
        let mut setup = Setup::new(1, None);
        setup.set("imap-pin", "ab");
        setup.set("smtp-pin", "cd");
        setup.forget_pins("imap-host");
        setup.forget_pins("login");
        assert_eq!((setup.text("imap-pin"), setup.text("smtp-pin")), ("", "cd"));
        for server in ["imap-host", "smtp-host"] {
            setup.set(server, "mail.home");
        }
        setup.certificate = Certificate {
            at: "imap".into(),
            host: "mail.home".into(),
            print: "ef".into(),
        };
        setup.trust();
        assert_eq!(
            (setup.text("imap-pin"), setup.text("smtp-pin")),
            ("ef", "cd")
        );
    }
}
