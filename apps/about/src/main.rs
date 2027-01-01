//! “About This Computer”: a small window, which is an app of its own, so that it doesn't get in the way of the settings.

use std::io;
use std::sync::mpsc;

use byo::{Command, Prop};
use byo_about::Facts;
use byo_kit::formats;
use byo_kit::icons::decode;
use byo_kit::opening;
use byo_kit::out::{Image, SharedOut, flag, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has};
use byo_kit::tr;

const APP: &str = "org.byo.About";
const LOGO: &[u8] = include_bytes!("logo.png");

struct App {
    out: SharedOut,
    /// The number of the next request
    requests: u64,
    logo: Option<Image>,
    /// They are found again if the language changes, as their names are in it.
    facts: fn() -> Facts,
}

impl App {
    fn new(out: SharedOut, facts: fn() -> Facts) -> Self {
        out.batch(|em| em.upsert("app", "main", &[val("app-id", APP)]));
        formats::observe(&out);
        let logo = decode(LOGO, 512).map(|picture| out.lock().upload(&picture));
        let app = Self {
            out,
            requests: 0,
            logo,
            facts,
        };
        app.draw();
        app
    }

    fn draw(&self) {
        let facts = (self.facts)();
        let window = [
            val("title", tr!("About This Computer")),
            val("app-id", APP),
            val("width", "380"),
            flag("fixed"),
            flag("fit-height"),
        ];
        let mut page = Page::new(());
        page.put_with("app-window", "w", &window, |page| {
            draw(self.logo.as_ref(), &facts, page);
        });
        page.send(&self.out);
    }

    /// Returns whether to go on, and whether it was handled, if that isn't clear.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> (bool, Option<bool>) {
        let seat = get(props, "seat");
        match (id, kind) {
            ("w", "close") | ("main", "quit") => return (false, None),
            ("w", "activate") => {
                let mut page = Page::new(());
                page.focus("body", seat.unwrap_or_default());
                page.send(&self.out);
            }
            ("main", "activate" | "open") => {
                let seat = seat.map(|s| val("seat", s));
                self.out
                    .batch(|em| em.message("activate", "w", seat.as_slice()));
            }
            ("body", "keydown") => {
                let has_command = has(props, "mod-meta") || has(props, "mod-ctrl");
                let closes = match get(props, "key") {
                    Some("w") => has_command,
                    key => key == Some("Escape"),
                };
                return (!closes, Some(closes));
            }
            ("more", "press") => {
                let asked = opening::asked_by(props);
                let seq = self.requests;
                self.requests += 1;
                let app = "apps:byo-device-info";
                self.out.batch(|em| em.request("launch", seq, app, &asked));
            }
            _ => {}
        }
        (true, None)
    }

    /// Returns whether to go on.
    fn update(&mut self, commands: Vec<Command>) -> bool {
        if formats::is_new(&commands) {
            self.draw();
        }
        for command in commands {
            let Command::Event {
                kind,
                seq,
                id,
                props,
            } = command
            else {
                continue;
            };
            let (goes_on, handled) = self.event(kind.as_str(), &id, &props);
            let handled = handled.map(|h| val("handled", h.to_string()));
            self.out
                .batch(|em| em.ack(kind.as_str(), seq, handled.as_slice()));
            if !goes_on {
                return false;
            }
        }
        true
    }
}

/// The window about this computer
fn draw(logo: Option<&Image>, facts: &Facts, page: &mut Page) {
    let class = "w-full h-full flex flex-col items-center p-6 gap-1 skin-window-content dir-auto rounded-b-concentric";
    let props = [
        val("class", class),
        val("events", "keydown"),
        flag("focusable"),
        flag("autofocus"),
    ];
    page.put_with("view", "body", &props, |page| {
        let outside = "w-full flex-1 min-h-0";
        let inside = "flex-col items-center gap-1";
        page.scroll_fit("all", outside, inside, |page| {
            if let Some(logo) = logo {
                let class = "w-[186px] h-[80px] rounded-lg shrink-0";
                page.put(
                    "view",
                    "logo",
                    &[val("class", class), logo.prop("background-image")],
                );
            }
            page.view("gap", "h-2 shrink-0", |_| ());
            page.text("name", "BYO/OS", "text-xl font-bold text-fg");
            page.text("version", &byo_about::version(), "text-xs text-fg-muted");
            page.view("gap2", "h-3 shrink-0", |_| ());
            for (i, (name, fact)) in facts.iter().enumerate() {
                let row = "w-full flex flex-row gap-3 shrink-0";
                page.view(&format!("fact{i}"), row, |page| {
                    page.view(
                        &format!("fact{i}-l"),
                        "w-[88px] shrink-0 flex justify-end",
                        |page| {
                            page.text(&format!("fact{i}-n"), name, "text-xs font-semibold text-fg");
                        },
                    );
                    let class = "flex-1 min-w-0 text-xs text-fg-muted";
                    page.text(&format!("fact{i}-v"), fact, class);
                });
            }
        });
        page.view("gap3", "h-3 shrink-0", |_| ());
        let props = [val("label", tr!("More Info…")), val("size", "sm")];
        page.put("button", "more", &props);
    });
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let mut app = App::new(SharedOut::new(io::stdout()), byo_about::facts);
    let (sender, inputs) = mpsc::channel();
    std::thread::spawn(move || byo_kit::input::read(|commands| drop(sender.send(commands))));
    for commands in inputs {
        if !app.update(commands) {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use byo::parser::parse;
    use byo_kit::out::test_out;

    use super::*;

    #[test]
    fn the_window() {
        let (out, take) = test_out();
        let mut app = App::new(out, || vec![("Memory", "16 GB".into())]);
        let mut send = |text: &str| (app.update(parse(text).unwrap()), take());
        let (_, out) = send("");
        assert!(
            out.contains("+app-window w") && out.contains("\"16 GB\""),
            "{out}"
        );
        // It is shown again instead of a second one.
        let (_, out) = send("!activate 0 main seat=c:s");
        assert!(out.contains(".activate w seat=c:s"), "{out}");
        let (_, out) = send("!activate 1 w seat=c:s");
        assert!(out.contains(".focus body seat=c:s"), "{out}");
        let (_, out) = send("!press 0 more seat=c:s");
        assert!(
            out.contains("?launch 0 apps:byo-device-info seat=c:s"),
            "{out}"
        );
        let (goes_on, out) = send("!keydown 0 body key=x");
        assert!(goes_on && out.contains("handled=false"), "{out}");
        let (goes_on, out) = send("!keydown 1 body key=w mod-meta");
        assert!(!goes_on && out.contains("handled=true"), "{out}");
    }
}
