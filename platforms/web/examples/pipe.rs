//! Single-app APC transport. The application is a separate WASIX process.
//! Never borrow the bridge while calling JS, which can synchronously re-enter.
use byo::Command;
use byo::emitter::Emitter;
use byo::scanner::{Handler, Scanner};
use byo_characters::embedded::Characters;
use byo_web::Web;
use std::cell::RefCell;

#[derive(Default)]
struct Host {
    frames: Scanner,
    daemon: Scanner,
    settings: bool,
    web: Web,
    characters: Option<Characters>,
    preferences: Preferences,
    /// The requests for text that an app has copied
    copying: Vec<u64>,
    copies: u64,
}

const TEXT: &str = "text/plain;charset=utf-8,text/plain";

/// Answers `setting` objects as `services/settings/SETTINGS.md` says, for apps without a settings service of their own.
/// What is chosen counts until the page is left.
#[derive(Default)]
struct Preferences {
    settings: std::collections::BTreeMap<String, Setting>,
    chosen: std::collections::HashMap<(String, String), (String, String)>,
    said: u64,
}

#[derive(Default)]
struct Setting {
    place: (String, String),
    default: Option<String>,
}

fn prop<'a>(props: &'a [byo::Prop], name: &str) -> Option<&'a str> {
    props.iter().find_map(|p| match p {
        byo::Prop::Value { key, value } if key == name => Some(&**value),
        byo::Prop::Boolean { key } if key == name => Some("true"),
        _ => None,
    })
}

impl Preferences {
    fn say(&mut self, id: &str) -> Option<Command> {
        let setting = self.settings.get(id)?;
        let chosen = self.chosen.get(&setting.place);
        let mut props = Vec::new();
        if let Some((value, kind)) = chosen {
            props.push(byo::Prop::val("value", value.clone()));
            props.push(byo::Prop::val("type", kind.clone()));
        } else {
            let default = setting.default.iter();
            props.extend(default.map(|v| byo::Prop::val("value", v.clone())));
            props.push(byo::Prop::flag("unset"));
        }
        self.said += 1;
        Some(Command::Event {
            kind: byo::EventKind::Change,
            seq: self.said - 1,
            id: id.to_owned().into(),
            props,
        })
    }

    /// The answers, if the command is about a setting
    fn take(&mut self, command: &Command) -> Option<Vec<Command>> {
        match command {
            Command::Upsert { kind, id, props } if kind == "setting" => {
                let part = |name| prop(props, name).unwrap_or_default().to_owned();
                let setting = Setting {
                    place: (part("domain"), part("key")),
                    default: prop(props, "default").map(str::to_owned),
                };
                self.settings.insert(id.to_string(), setting);
                Some(self.say(id).into_iter().collect())
            }
            Command::Patch { kind, .. } if kind == "setting" => Some(Vec::new()),
            Command::Destroy { kind, id } if kind == "setting" => {
                self.settings.remove(&**id);
                Some(Vec::new())
            }
            Command::Message {
                kind,
                target,
                props,
                ..
            } if matches!(kind.as_str(), "set" | "unset") => {
                let place = self.settings.get(&**target)?.place.clone();
                match prop(props, "value").filter(|_| kind.as_str() == "set") {
                    Some(value) => {
                        let guess = match value {
                            "true" | "false" => "bool",
                            _ if value.parse::<f64>().is_ok_and(f64::is_finite) => "number",
                            _ => "string",
                        };
                        let kind = prop(props, "type").unwrap_or(guess);
                        self.chosen
                            .insert(place.clone(), (value.to_owned(), kind.to_owned()));
                    }
                    None => drop(self.chosen.remove(&place)),
                }
                // Whoever sent it knows already.
                let others = self.settings.iter();
                let others = others.filter(|(id, s)| s.place == place && ***id != **target);
                let others: Vec<String> = others.map(|(id, _)| id.clone()).collect();
                Some(others.iter().filter_map(|id| self.say(id)).collect())
            }
            _ => None,
        }
    }
}

impl Host {
    /// What the browser itself offers to apps that ask who does, and what becomes of what they copy
    fn broker(&mut self, commands: &mut Vec<Command>) -> (Vec<Command>, Vec<String>) {
        let mut replies = Vec::new();
        let mut copied = Vec::new();
        commands.retain(|command| {
            match command {
                Command::Pragma(byo::PragmaKind::Observe(types)) => {
                    let offers = [
                        ("opener", "apps:opener", vec![]),
                        (
                            "clipboard",
                            "web:clipboard",
                            vec![byo::Prop::val("types", TEXT)],
                        ),
                    ];
                    for (kind, id, props) in offers {
                        if types.iter().any(|t| t == kind) {
                            replies.push(Command::Upsert {
                                kind: kind.into(),
                                id: id.into(),
                                props,
                            });
                        }
                    }
                }
                Command::Upsert { kind, id, props }
                    if kind == "clipboard"
                        && prop(props, "text").is_none()
                        && prop(props, "types").is_some_and(|t| t.contains("text/plain")) =>
                {
                    self.copies += 1;
                    self.copying.push(self.copies);
                    replies.push(Command::Request {
                        kind: byo::RequestKind::from_wire("paste"),
                        seq: self.copies,
                        targets: vec![id.clone()],
                        props: vec![byo::Prop::val("type", TEXT)],
                    });
                }
                Command::Response {
                    kind, seq, props, ..
                } if kind.as_str() == "paste" => {
                    let known = self.copying.iter().position(|n| n == seq);
                    // Only the last thing that someone has copied counts.
                    if known.is_some_and(|i| i + 1 == self.copying.len())
                        && let Some(text) = prop(props, "text")
                    {
                        copied.push(text.to_owned());
                    }
                    self.copying.retain(|n| n > seq);
                    return false;
                }
                _ if !self.settings => {
                    if let Some(answers) = self.preferences.take(command) {
                        replies.extend(answers);
                        return false;
                    }
                }
                _ => {}
            }
            true
        });
        (replies, copied)
    }
}

thread_local! {
    static HOST: RefCell<Host> = RefCell::new(Host {web:Web::desktop(),..Host::default()});
}

fn deliver(commands: &[Command]) {
    send(commands, false);
}

fn send(commands: &[Command], _to_daemon: bool) {
    if commands.is_empty() {
        return;
    }
    let mut bytes = vec![];
    Emitter::new(&mut bytes)
        .frame(|em| em.commands(commands))
        .unwrap();
    #[cfg(target_arch = "wasm32")]
    {
        #[link(wasm_import_module = "byo")]
        unsafe extern "C" {
            fn daemon_stdin(ptr: *const u8, len: usize);
            fn stdin(ptr: *const u8, len: usize);
        }
        // SAFETY: the browser copies the slice before enqueueing the write.
        unsafe {
            if _to_daemon {
                daemon_stdin(bytes.as_ptr(), bytes.len())
            } else {
                stdin(bytes.as_ptr(), bytes.len())
            }
        }
    }
}

fn commit(commands: &[Command]) {
    if !commands.is_empty() {
        let batch = HOST.with_borrow_mut(|h| h.web.apply(commands));
        #[cfg(target_arch = "wasm32")]
        byo_web::render(&batch);
        #[cfg(not(target_arch = "wasm32"))]
        println!("{batch}");
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn initialize() {
    let saved = byo_web::take_input().unwrap_or_default();
    let chars = Characters::new(
        "chars",
        "unicode",
        saved.splitn(3, '\n').nth(2).unwrap_or_default(),
    );
    let announcement = chars.announce();
    HOST.with_borrow_mut(|h| h.characters = Some(chars));
    deliver(&[announcement]);
}

#[unsafe(no_mangle)]
pub extern "C" fn use_settings() {
    HOST.with_borrow_mut(|host| host.settings = true);
}

// Never interpolate user-pasted text into an APC frame.
#[unsafe(no_mangle)]
pub extern "C" fn import_text() {
    if let Some(text) = byo_web::take_input().filter(|s| !s.is_empty() && s.len() <= 65536) {
        send(
            &[Command::Upsert {
                kind: "clipboard".into(),
                id: "web:selection".into(),
                props: vec![byo::Prop::val("text", text)],
            }],
            true,
        );
    }
}

// Only the private service process can publish these objects.
// Do not mix its output stream or its objects with the app's render tree.
#[unsafe(no_mangle)]
pub extern "C" fn daemon_chunk() {
    #[derive(Default)]
    struct Announcements(Vec<Vec<Command>>);
    impl Handler for Announcements {
        fn on_byo(&mut self, bytes: &[u8]) {
            let Ok(mut commands) = byo::parser::parse_bytes(bytes.to_vec().into()) else {
                return;
            };
            commands.retain_mut(|c| match c {
                Command::Response { .. } => true,
                Command::Upsert { kind, .. } | Command::Destroy { kind, .. }
                    if kind == "clipboard" =>
                {
                    true
                }
                Command::Event { kind, .. } if kind.as_str() == "change" => true,
                Command::Upsert { kind, id, .. }
                | Command::Patch { kind, id, .. }
                | Command::Destroy { kind, id }
                    if matches!(
                        &**kind,
                        "calendars"
                            | "calendar"
                            | "reminder-list"
                            | "contacts"
                            | "address-book"
                            | "settings"
                            | "settings-domain"
                            | "font-library"
                            | "clipboard-history"
                            | "dictionary"
                            | "appearance"
                            | "desktop-theme"
                    ) =>
                {
                    *id = format!("provider:{id}").into();
                    true
                }
                _ => false,
            });
            self.0.push(commands);
        }
    }
    let mut output = Announcements::default();
    HOST.with_borrow_mut(|h| h.daemon.feed(&byo_web::take_bytes(), &mut output));
    for mut batch in output.0 {
        let mut clipboard = Vec::new();
        batch.retain(|cmd| {
            if matches!(cmd, Command::Upsert { kind, .. } | Command::Destroy { kind, .. } if kind == "clipboard")
            {
                clipboard.push(cmd.clone());
                return false;
            }
            true
        });
        commit(&clipboard);
        #[cfg(target_arch = "wasm32")]
        for command in &batch {
            if let Command::Upsert { kind, props, .. } = command
                && kind == "appearance"
            {
                let theme = props
                    .iter()
                    .find_map(|p| match p {
                        byo::Prop::Value { key, value } if key == "theme" => Some(&**value),
                        _ => None,
                    })
                    .unwrap_or("standard");
                #[link(wasm_import_module = "byo")]
                unsafe extern "C" {
                    fn theme_changed(ptr: *const u8, len: usize);
                }
                // SAFETY: the host reads the theme name synchronously.
                unsafe { theme_changed(theme.as_ptr(), theme.len()) };
            }
        }
        deliver(&batch);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn stdout_chunk() {
    #[derive(Default)]
    struct Output(Vec<Frame>);
    enum Frame {
        Batch(Vec<Command>),
        Image(Vec<u8>),
    }
    impl Handler for Output {
        fn on_byo(&mut self, bytes: &[u8]) {
            if let Ok(commands) = byo::parser::parse_bytes(bytes.to_vec().into()) {
                self.0.push(Frame::Batch(commands));
            }
        }
        fn on_kitty_gfx(&mut self, bytes: &[u8]) {
            self.0.push(Frame::Image(bytes.to_vec()));
        }
    }
    let mut frames = Output::default();
    HOST.with_borrow_mut(|h| h.frames.feed(&byo_web::take_bytes(), &mut frames));
    for frame in frames.0 {
        let commands = match frame {
            Frame::Batch(commands) => commands,
            Frame::Image(data) => {
                #[cfg(target_arch = "wasm32")]
                {
                    #[link(wasm_import_module = "byo")]
                    unsafe extern "C" {
                        fn graphics(ptr: *const u8, len: usize);
                    }
                    // SAFETY: the synchronous import consumes this payload before returning.
                    unsafe { graphics(data.as_ptr(), data.len()) };
                }
                #[cfg(not(target_arch = "wasm32"))]
                drop(data);
                continue;
            }
        };
        let mut out = vec![];
        let mut replies = vec![];
        HOST.with_borrow_mut(|h| {
            if let Some(chars) = &mut h.characters {
                for cmd in commands {
                    chars.expand(cmd, &mut out, |event| replies.push(event));
                }
            } else {
                out = commands;
            }
        });
        #[cfg(target_arch = "wasm32")]
        for command in &out {
            let target = match command {
                Command::Message { kind, target, .. }
                    if kind.as_str() == "show" && target == "web:capture" =>
                {
                    #[link(wasm_import_module = "byo")]
                    unsafe extern "C" {
                        fn capture();
                    }
                    // SAFETY: this import only records the request, with no guest pointers.
                    unsafe { capture() };
                    continue;
                }
                Command::Request { kind, targets, .. }
                    if kind.as_str() == "launch" && targets.len() == 1 =>
                {
                    &targets[0]
                }
                Command::Event { kind, id, .. } if kind.as_str() == "activate" => id,
                _ => continue,
            };
            if let Some(app) = target.strip_prefix("apps:") {
                #[link(wasm_import_module = "byo")]
                unsafe extern "C" {
                    fn launch(ptr: *const u8, len: usize);
                }
                // SAFETY: the import decodes the slice before returning.
                unsafe { launch(app.as_ptr(), app.len()) };
            }
        }
        let (offers, copied) = HOST.with_borrow_mut(|host| host.broker(&mut out));
        replies.extend(offers);
        #[cfg(target_arch = "wasm32")]
        for text in &copied {
            #[link(wasm_import_module = "byo")]
            unsafe extern "C" {
                fn copied(ptr: *const u8, len: usize);
            }
            // SAFETY: the import decodes the slice before returning.
            unsafe { copied(text.as_ptr(), text.len()) };
        }
        #[cfg(not(target_arch = "wasm32"))]
        drop(copied);
        let (out, requests) = route(out, HOST.with_borrow(|host| host.settings));
        send(&requests, true);
        commit(&out);
        deliver(&replies);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn control(handle: u32, code: u32) {
    let Some(action) = byo_runtime::bridge::action(code, byo_web::take_input) else {
        return;
    };
    let mut replies = vec![];
    let mut out = vec![];
    HOST.with_borrow_mut(|h| {
        if let Some(command) = h.web.control(handle, action) {
            if let Some(chars) = &mut h.characters {
                out = chars.input(command, |event| replies.push(event));
            } else {
                replies.push(command);
            }
        }
    });
    commit(&out);
    deliver(&replies);
}

#[unsafe(no_mangle)]
pub extern "C" fn back_drag(width: f64, dx: f64, dy: f64) -> u32 {
    byo_runtime::navigation::back_drag(width, dx, dy) as u32
}

#[unsafe(no_mangle)]
pub extern "C" fn restore_checkpoint(token: u32) -> bool {
    HOST.with_borrow_mut(|h| h.web.restore(token))
}

fn main() {}

// Route before building the render tree. Provider calls must get a single
// response, never a second "unsupported" response from the browser broker.
fn route(out: Vec<Command>, settings: bool) -> (Vec<Command>, Vec<Command>) {
    let mut render = Vec::new();
    let mut provider = Vec::new();
    for mut command in out {
        let forward = match &mut command {
            Command::Upsert { kind, .. }
            | Command::Patch { kind, .. }
            | Command::Destroy { kind, .. } => {
                // State is outside the object tree and may reuse an ID,
                // e.g. the entry field in Reminders.
                if kind == "state" {
                    continue;
                }
                settings && kind == "setting"
            }
            Command::Message { kind, target, .. } => {
                if let Some(local @ ("history" | "all")) = target.strip_prefix("provider:") {
                    *target = local.to_owned().into();
                    true
                } else {
                    settings && matches!(kind.as_str(), "set" | "unset")
                }
            }
            Command::Request { targets, .. } if targets.len() == 1 => {
                if let Some(local @ ("history" | "all")) = targets[0].strip_prefix("provider:") {
                    targets[0] = local.to_owned().into();
                    true
                } else {
                    false
                }
            }
            _ => false,
        };
        if forward {
            provider.push(command)
        } else {
            render.push(command)
        }
    }
    (render, provider)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Vec<Command> {
        byo::parser::parse_bytes(text.as_bytes().to_vec().into()).unwrap()
    }

    #[test]
    fn service_and_host_replies_do_not_compete() {
        let commands = parse(
            "?read 8 provider:all domain=appearance ?read 9 host:files path=test .copy provider:history id=3",
        );
        let (web, service) = route(commands, false);
        assert_eq!(web, parse("?read 9 host:files path=test"));
        assert_eq!(
            service,
            parse("?read 8 all domain=appearance .copy history id=3")
        );
    }

    #[test]
    fn apps_hear_their_settings_and_the_offers_of_the_browser() {
        let mut host = Host::default();
        let mut ask = |text: &str| {
            let mut commands = parse(text);
            let (replies, copied) = host.broker(&mut commands);
            (replies, copied, commands)
        };
        let (replies, _, rest) = ask("+setting a domain=notes key=size default=14 +view b");
        assert_eq!(replies, parse("!change 0 a value=14 unset"));
        assert_eq!(rest, parse("+view b"));
        ask("+setting c domain=notes key=size");
        let (replies, ..) = ask(".set a value=18");
        assert_eq!(replies, parse("!change 2 c value=18 type=number"));
        let (replies, ..) = ask(".unset c");
        assert_eq!(replies, parse("!change 3 a value=14 unset"));
        // Other objects take `.set`, too.
        assert_eq!(ask(".set player volume=0.5").2.len(), 1);
        let (replies, ..) = ask("#observe opener,clipboard");
        assert_eq!(replies.len(), 2);
        let (replies, ..) = ask("+clipboard copy1 types=\"text/plain\"");
        assert!(matches!(&replies[..], [Command::Request { seq: 1, .. }]));
        assert_eq!(ask(".paste 1 type=text/plain text=Hello").1, ["Hello"]);
        assert!(ask(".paste 1 type=text/plain text=Again").1.is_empty());
    }

    #[test]
    fn supervisor_state_does_not_replace_controls() {
        let commands = parse(
            "+view entry +state entry text=abc -state entry +setting flag key=option .set flag value=true",
        );
        let (web, service) = route(commands, true);
        assert_eq!(web, parse("+view entry"));
        assert_eq!(
            service,
            parse("+setting flag key=option .set flag value=true")
        );
    }
}
