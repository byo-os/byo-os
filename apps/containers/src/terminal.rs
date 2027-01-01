//! What is seen of logs, and of programs in containers: an `interactive` `tty`, which only ever gets data, see
//! `system/compositor/TERMINAL.md`.

use std::collections::VecDeque;
use std::io::Read;
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use byo::Prop;
use byo::mime::TEXT;
use byo::pty::Size;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, cut};
use byo_kit::props::{get, has, number};
use byo_kit::tr;

use crate::backend::{Flow, Output, Shell, Stop};
use crate::keys::{self, Modes, Mods, Press};
use crate::logs::Logs;
use crate::model::shown;
use crate::{App, Asked, Input, Tab};

/// So much can be on its way to the screen.
const MOST: usize = 256 * 1024;
const PART: usize = 48 * 1024;

/// If more waits, a container writes faster than anyone can show or read.
const TOO_MUCH: usize = 1024 * 1024;

/// So many lines are shown then.
const LAST: usize = 1000;

/// Between the edge and the cells, as `p-2`
const PADDING: f64 = 8.0;

/// One step of a wheel
const STEP: f64 = 20.0;

pub struct Term {
    pub n: u64,
    /// The container that it is of
    pub container: String,
    kind: Kind,
    /// What it looks like, as when it was opened
    look: Vec<Prop>,
    waiting: VecDeque<u8>,
    underway: usize,
    size: Option<Size>,
    cell: (f64, f64),
    modes: Modes,
    is_scrolled: bool,
    is_selecting: bool,
    click: Option<(Instant, (u16, u16), u8)>,
    /// What the program knows of the mouse
    held: Option<u8>,
    wheel: f64,
    has_ended: bool,
}

enum Kind {
    Logs {
        logs: Logs,
        stop: Stop,
        flow: Flow,
        problem: String,
    },
    /// Until it has started, there is none.
    Shell(Option<Box<dyn Shell>>),
}

/// What threads say about them
pub enum Told {
    Logs(Vec<u8>),
    /// Why, if something went wrong
    LogsEnded(Option<String>),
    Started(Result<Box<dyn Shell>, String>),
    Shell(Output),
}

impl Drop for Term {
    fn drop(&mut self) {
        if let Kind::Logs { stop, flow, .. } = &self.kind {
            stop.stop();
            flow.end();
        }
    }
}

impl Term {
    pub fn is_logs(&self) -> bool {
        matches!(self.kind, Kind::Logs { .. })
    }

    pub fn has_ended(&self) -> bool {
        self.has_ended
    }

    /// What there is to say instead of lines
    pub fn note(&self) -> Option<String> {
        match &self.kind {
            Kind::Logs { problem, .. } if !problem.is_empty() => Some(problem.clone()),
            Kind::Logs { logs, .. } if logs.is_empty() => Some(tr!("No log entries").to_owned()),
            Kind::Logs { logs, .. } if !logs.has_found() => Some(tr!("No results").to_owned()),
            _ => None,
        }
    }

    pub fn has_logs(&self) -> bool {
        matches!(&self.kind, Kind::Logs { logs, .. } if !logs.is_empty())
    }

    /// All of them stay there while others are seen, as what is on them is nowhere else.
    pub fn draw(&self, is_seen: bool) -> Part {
        let class = match is_seen {
            true => "relative flex-1 min-h-0 w-full p-2 bg-zinc-950 rounded-card overflow-clip",
            false => "hidden",
        };
        let events = match self.is_logs() {
            true => "keydown, pointerdown, pointermove, pointerup, scroll, focus, blur",
            false => {
                "keydown, textinput, composition, pointerdown, pointermove, pointerup, scroll, focus, blur"
            }
        };
        let props = [
            val("class", class),
            val("events", events),
            val("cursor", "text"),
            flag("focusable"),
        ];
        Part::new("view", format!("term{}", self.n), |id, page| {
            page.put_with("view", id, &props, |page| {
                page.put("tty", &format!("tty{}", self.n), &self.look);
            });
        })
    }
}

impl App {
    fn term(&mut self, n: u64) -> Option<&mut Term> {
        self.terms.iter_mut().find(|t| t.n == n)
    }

    /// The one that someone sees now
    pub fn seen_term(&self) -> Option<&Term> {
        let open = self.open.as_deref()?;
        let is_logs = match self.tab {
            Tab::Logs => true,
            Tab::Terminal => false,
            Tab::Info => return None,
        };
        let mut terms = self.terms.iter();
        terms.find(|t| t.container == open && t.is_logs() == is_logs)
    }

    fn new_term(&mut self, container: &str, kind: Kind) -> u64 {
        self.next += 1;
        let n = self.next;
        let size = self.settings.number("font-size").clamp(6.0, 48.0);
        let mut look = vec![
            flag("interactive"),
            val("class", "w-full h-full"),
            val("scrollback", "10000"),
            val("font-size", size.to_string()),
            val(
                "caret",
                match kind {
                    Kind::Logs { .. } => "none",
                    Kind::Shell(_) => "outline",
                },
            ),
        ];
        let family = self.settings.get("font-family").replace('"', "");
        if !family.trim().is_empty() {
            look.push(val("font-family", format!("\"{family}\"")));
        }
        self.terms.push(Term {
            n,
            container: container.to_owned(),
            kind,
            look,
            waiting: VecDeque::new(),
            underway: 0,
            size: None,
            cell: (1.0, 1.0),
            modes: Modes::default(),
            is_scrolled: false,
            is_selecting: false,
            click: None,
            held: None,
            wheel: 0.0,
            has_ended: false,
        });
        n
    }

    /// Show the logs of a container, if that isn't so already.
    pub fn open_logs(&mut self, container: &str) {
        let is_it = |t: &Term| t.is_logs() && t.container == container;
        if self.terms.iter().any(is_it) {
            return;
        }
        self.close_logs();
        let Some(backend) = self.backend.clone() else {
            return;
        };
        let lines = self.settings.number("log-lines").clamp(1.0, 10_000.0) as usize;
        let with_times = self.settings.is("timestamps") && self.can.times;
        let (stop, flow) = (Stop::default(), Flow::default());
        let mut logs = Logs::new(lines.max(10_000));
        logs.search(&self.log_query);
        let n = self.new_term(
            container,
            Kind::Logs {
                logs,
                stop: stop.clone(),
                flow: flow.clone(),
                problem: String::new(),
            },
        );
        self.say(n, b"\x1b[?25l");
        let (id, sender) = (container.to_owned(), self.sender.clone());
        std::thread::spawn(move || {
            let tell = |told| sender.send(Input::Term(n, told)).is_ok();
            let mut from = match backend.logs(&id, lines, with_times, &stop) {
                Ok(from) => from,
                Err(e) => {
                    tell(Told::LogsEnded(Some(e.to_string())));
                    return;
                }
            };
            let mut buffer = vec![0; PART];
            // Whoever stops it closes the connection, which can look like an error.
            while let Ok(count @ 1..) = from.read(&mut buffer) {
                flow.wait_and_add(count);
                if stop.is_over() || !tell(Told::Logs(buffer[..count].to_vec())) {
                    return;
                }
            }
            tell(Told::LogsEnded(None));
        });
    }

    pub fn close_logs(&mut self) {
        self.terms.retain(|t| !t.is_logs());
    }

    /// Have a terminal in a container, or the one that is there.
    pub fn open_shell(&mut self, container: &str) {
        let is_it = |t: &Term| !t.is_logs() && t.container == container;
        if !self.terms.iter().any(is_it) {
            // It starts once it is known how large it is.
            self.new_term(container, Kind::Shell(None));
        }
    }

    /// Search in the logs.
    pub fn search_logs(&mut self, query: &str) {
        query.clone_into(&mut self.log_query);
        let Some(term) = self.terms.iter_mut().find(|t| t.is_logs()) else {
            return;
        };
        let n = term.n;
        if let Kind::Logs { logs, .. } = &mut term.kind
            && logs.search(query)
        {
            let all = logs.draw_all();
            term.waiting.clear();
            self.say(n, &all);
        }
    }

    /// What is selected, or else all that is there
    pub fn copy_logs(&mut self, seat: &str) {
        let term = self.terms.iter().find(|t| t.is_logs());
        if let Some(Kind::Logs { logs, .. }) = term.map(|t| &t.kind) {
            let text = logs.text();
            self.copy(text, seat);
        }
    }

    pub fn copy_selected(&mut self, n: u64, seat: &str) {
        let what = Asked::Selection(seat.to_owned());
        self.ask("selection", &format!("tty{n}"), &[], what);
    }

    pub fn told(&mut self, n: u64, told: Told) {
        let Some(term) = self.term(n) else {
            return;
        };
        match told {
            Told::Logs(data) => {
                let Kind::Logs { logs, flow, .. } = &mut term.kind else {
                    return;
                };
                let was_empty = logs.is_empty();
                let mut new = logs.read(&data);
                flow.shown(data.len());
                if term.waiting.len() > TOO_MUCH {
                    term.waiting.clear();
                    new = logs.draw_last(LAST);
                }
                self.say(n, &new);
                if was_empty {
                    self.draw();
                }
            }
            Told::LogsEnded(why) => {
                let Kind::Logs { logs, problem, .. } = &mut term.kind else {
                    return;
                };
                let rest = logs.end();
                *problem = why.unwrap_or_default();
                term.has_ended = true;
                self.say(n, &rest);
                self.draw();
            }
            Told::Started(Ok(new)) => {
                if let Some(size) = term.size {
                    new.resize(size);
                }
                term.kind = Kind::Shell(Some(new));
            }
            Told::Started(Err(why)) => self.shell_ended(n, Some(why)),
            Told::Shell(Output::Data(data)) => self.say(n, &data),
            Told::Shell(Output::Ended(why)) => self.shell_ended(n, why),
        }
    }

    fn shell_ended(&mut self, n: u64, why: Option<String>) {
        if let Some(term) = self.term(n) {
            term.has_ended = true;
            let why = why.unwrap_or_else(|| tr!("The session has ended.").to_owned());
            let why = cut(&shown(&why), 400);
            let text = format!(
                "\x1b[0m\r\n{why}\r\n{}",
                tr!("Press Enter to start a new session.")
            );
            self.say(n, text.as_bytes());
        }
    }

    /// Everything that is shown in one of them goes through here, as data.
    fn say(&mut self, n: u64, data: &[u8]) {
        if let Some(term) = self.term(n) {
            term.waiting.extend(data);
            self.pump(n);
        }
    }

    fn pump(&mut self, n: u64) {
        while let Some(term) = self.term(n) {
            if term.waiting.is_empty() || term.underway >= MOST {
                return;
            }
            let count = term.waiting.len().min(PART);
            let data: Vec<u8> = term.waiting.drain(..count).collect();
            term.underway += count;
            let props = [val("data", BASE64.encode(data))];
            self.ask("write", &format!("tty{n}"), &props, Asked::Write(n, count));
        }
    }

    /// So much of it is on the screen now.
    pub fn written(&mut self, n: u64, count: usize) {
        let Some(term) = self.term(n) else {
            return;
        };
        term.underway = term.underway.saturating_sub(count);
        if let Kind::Shell(Some(shell)) = &term.kind {
            shell.shown(count);
        }
        self.pump(n);
    }

    fn message_to(&self, n: u64, kind: &str, props: &[Prop]) {
        self.page(|page| page.message(kind, &format!("tty{n}"), props));
    }

    fn resized(&mut self, n: u64, props: &[Prop]) {
        let of = |name| number(props, name).unwrap_or(0.0).clamp(0.0, 10_000.0);
        let (cols, rows) = (of("cols") as u16, of("rows") as u16);
        let cell = (of("cell-width").max(1.0), of("cell-height").max(1.0));
        let backend = self.backend.clone();
        let sender = self.sender.clone();
        // It is that small while nobody sees it.
        let Some(term) = self.term(n).filter(|_| cols > 1 && rows > 0) else {
            return;
        };
        term.cell = cell;
        let size = Size {
            cols,
            rows,
            width: (f64::from(cols) * cell.0) as u16,
            height: (f64::from(rows) * cell.1) as u16,
        };
        let is_first = term.size.replace(size).is_none();
        match (&term.kind, backend) {
            (Kind::Shell(Some(shell)), _) => shell.resize(size),
            (Kind::Shell(None), Some(backend)) if is_first => {
                let id = term.container.clone();
                std::thread::spawn(move || {
                    let news = sender.clone();
                    let tell = move |o| news.send(Input::Term(n, Told::Shell(o))).is_ok();
                    let shell = backend.shell(&id, size, Box::new(tell));
                    let shell = shell.map_err(|e| e.to_string());
                    // If nobody wants it any more, it ends here.
                    drop(sender.send(Input::Term(n, Told::Started(shell))));
                });
            }
            _ => {}
        }
    }

    /// Someone typed or pasted something.
    fn type_in(&mut self, n: u64, data: Vec<u8>) {
        let Some(term) = self.term(n) else {
            return;
        };
        if let Kind::Shell(Some(shell)) = &term.kind {
            shell.write(data);
        }
        let was_scrolled = std::mem::take(&mut term.is_scrolled);
        self.message_to(n, "select", &[val("by", "none")]);
        if was_scrolled {
            self.message_to(n, "scroll", &[val("to", "bottom")]);
        }
    }

    pub fn paste_text(&mut self, n: u64, text: &str) {
        if let Some(modes) = self.term(n).filter(|t| !t.has_ended).map(|t| t.modes) {
            self.type_in(n, keys::paste(text, modes));
        }
    }

    fn scroll(&mut self, n: u64, lines: i32) {
        if let Some(term) = self.term(n).filter(|_| lines != 0) {
            term.is_scrolled = true;
            self.message_to(n, "scroll", &[val("lines", lines.to_string())]);
        }
    }

    /// Returns whether it was for the terminal. All else goes on to the window.
    fn term_key(&mut self, n: u64, props: &[Prop], seat: &str) -> bool {
        let Some(term) = self.term(n) else {
            return false;
        };
        let key = get(props, "key").unwrap_or_default();
        let mods = Mods::from_props(props);
        let rows = term.size.map_or(1, |s| i32::from(s.rows.max(2)) - 1);
        let (is_logs, has_ended, modes) = (term.is_logs(), term.has_ended, term.modes);
        // Ctrl alone is for programs.
        let is_ours = mods.meta || (mods.ctrl && (mods.shift || is_logs));
        match key {
            "c" | "C" if is_ours => self.copy_selected(n, seat),
            "v" | "V" if is_ours && !is_logs => self.paste(n, seat),
            "a" | "A" if is_ours && is_logs => {
                self.message_to(n, "select", &[val("by", "all")]);
            }
            "PageUp" if is_logs || mods.shift => self.scroll(n, rows),
            "PageDown" if is_logs || mods.shift => self.scroll(n, -rows),
            "ArrowUp" if is_logs && !mods.meta => self.scroll(n, 1),
            "ArrowDown" if is_logs && !mods.meta => self.scroll(n, -1),
            "Home" if is_logs => self.message_to(n, "scroll", &[val("to", "top")]),
            "End" if is_logs => self.message_to(n, "scroll", &[val("to", "bottom")]),
            "Enter" if has_ended && !is_logs => self.restart_shell(n, seat),
            _ if is_logs || has_ended => return false,
            key => match keys::encode(key, mods, modes) {
                Some(data) => self.type_in(n, data),
                None => return false,
            },
        }
        true
    }

    /// A new one in the same place
    fn restart_shell(&mut self, n: u64, seat: &str) {
        let Some(at) = self.terms.iter().position(|t| t.n == n) else {
            return;
        };
        let old = self.terms.remove(at);
        self.open_shell(&old.container);
        self.draw();
        self.focus_term(seat);
    }

    pub fn focus_term(&self, seat: &str) {
        if let Some(term) = self.seen_term() {
            self.page(|page| page.focus(&format!("term{}", term.n), seat));
        }
    }

    pub fn scroll_logs_to_end(&mut self) {
        if let Some(n) = self.terms.iter().find(|t| t.is_logs()).map(|t| t.n) {
            self.message_to(n, "scroll", &[val("to", "bottom")]);
        }
    }

    fn turn_wheel(&mut self, n: u64, props: &[Prop], cell: (u16, u16)) {
        let Some(term) = self.term(n) else {
            return;
        };
        term.wheel += number(props, "delta-y").unwrap_or(0.0) / STEP;
        let steps = term.wheel.trunc().clamp(-50.0, 50.0);
        term.wheel = term.wheel.fract();
        let steps = steps as i32;
        if steps == 0 {
            return;
        }
        let mods = Mods::from_props(props);
        let button = if steps > 0 { 64 } else { 65 };
        let data = match keys::mouse(Press::Down, button, cell, mods, term.modes) {
            Some(data) if !mods.shift => Some(data),
            _ if term.modes.wheel_is_arrows => {
                let key = if steps > 0 { "ArrowUp" } else { "ArrowDown" };
                keys::encode(key, Mods::default(), term.modes).map(|k| k.repeat(3))
            }
            _ => None,
        };
        if let Some(data) = data
            && let Kind::Shell(Some(shell)) = &term.kind
        {
            return shell.write(data.repeat(steps.unsigned_abs() as usize));
        }
        self.scroll(n, steps * 3);
    }

    /// Returns whether to follow the pointer until it is released.
    fn point(&mut self, n: u64, kind: &str, props: &[Prop]) -> bool {
        let Some(term) = self.term(n) else {
            return false;
        };
        let place = |name, size: f64| (number(props, name).unwrap_or(0.0) - PADDING) / size;
        let (column, row) = (place("x", term.cell.0), place("y", term.cell.1));
        let (cols, rows) = term.size.map_or((1, 1), |s| (s.cols, s.rows));
        let cell = (
            (column.max(0.0) as u16).min(cols.max(1) - 1),
            (row.max(0.0) as u16).min(rows.max(1) - 1),
        );
        if kind == "scroll" {
            self.turn_wheel(n, props, cell);
            return false;
        }
        let mods = Mods::from_props(props);
        let button = get(props, "button").and_then(|b| b.parse::<u8>().ok());
        let modes = term.modes;
        // With Shift, it is for us, even if a program wants it.
        let (press, for_program) = match kind {
            "pointerdown" => (Press::Down, button.unwrap_or(0)),
            "pointerup" => (Press::Up, term.held.unwrap_or(3)),
            _ => (Press::Move, term.held.unwrap_or(3)),
        };
        let is_free = !term.is_selecting && !mods.shift && for_program < 4;
        if is_free
            && let Kind::Shell(Some(shell)) = &term.kind
            && let Some(data) = keys::mouse(press, for_program, cell, mods, modes)
        {
            term.held = match press {
                Press::Down => Some(for_program),
                Press::Up => None,
                Press::Move => term.held,
            };
            shell.write(data);
            return press == Press::Down;
        }
        let at = [
            val("column", format!("{column:.2}")),
            val("row", format!("{:.2}", row.max(0.0))),
        ];
        match kind {
            "pointerdown" if button.unwrap_or(0) == 0 => {
                let now = Instant::now();
                let last = term.click.filter(|(when, place, _)| {
                    now < *when + Duration::from_millis(400) && *place == cell
                });
                let count = last.map_or(1, |(.., count)| count % 3 + 1);
                term.click = Some((now, cell, count));
                term.is_selecting = true;
                let by = match count {
                    1 => "character",
                    2 => "word",
                    _ => "line",
                };
                match mods.shift {
                    true => self.message_to(n, "extend", &at),
                    false => {
                        let props = [&at[..], &[val("by", by)]].concat();
                        self.message_to(n, "select", &props);
                    }
                }
                true
            }
            "pointermove" if term.is_selecting => {
                // Go on beyond what can be seen.
                let lines = match row {
                    row if row < 0.0 => 1,
                    row if row >= f64::from(rows) => -1,
                    _ => 0,
                };
                self.scroll(n, lines);
                self.message_to(n, "extend", &at);
                true
            }
            "pointerup" => {
                term.is_selecting = false;
                term.held = None;
                false
            }
            _ => false,
        }
    }

    /// An event of a `term` or `tty`. Returns the answer, or nothing if it is for something else.
    pub fn term_event(&mut self, kind: &str, id: &str, props: &[Prop]) -> Option<Vec<Prop>> {
        let (is_tty, n) = match (id.strip_prefix("tty"), id.strip_prefix("term")) {
            (Some(n), _) => (true, n),
            (_, Some(n)) => (false, n),
            _ => return None,
        };
        let n = n.parse::<u64>().ok()?;
        let seat = get(props, "seat").unwrap_or_default();
        let handled = |is: bool| vec![val("handled", is.to_string())];
        match (is_tty, kind) {
            (true, "grid") => self.resized(n, props),
            (true, "mode") => {
                if let Some(term) = self.term(n) {
                    term.modes = Modes::from_props(props);
                }
            }
            (true, "reply") => {
                let data = get(props, "data").and_then(|d| BASE64.decode(d).ok());
                let shell = self.term(n).map(|t| &t.kind);
                if let (Some(data), Some(Kind::Shell(Some(shell)))) = (data, shell) {
                    shell.write(data);
                }
            }
            // Titles, bells, and what programs would like to copy are nothing to anyone here.
            (true, _) => {}
            (_, "keydown") => return Some(handled(self.term_key(n, props, seat))),
            (_, "textinput") => {
                let text = get(props, "text").unwrap_or_default().replace('\n', "\r");
                let back = number(props, "delete-before").unwrap_or(0.0);
                let mut data = vec![0x7f; back.clamp(0.0, 1000.0) as usize];
                data.extend(text.bytes());
                if self.term(n).is_some_and(|t| !t.has_ended) {
                    self.type_in(n, data);
                }
            }
            (_, "focus" | "blur") => {
                let is_focused = kind == "focus";
                let Some(term) = self.term(n) else {
                    return Some(handled(false));
                };
                if let Kind::Shell(shell) = &term.kind {
                    if let Some(shell) = shell.as_ref().filter(|_| term.modes.focus_events) {
                        let data = if is_focused { b"\x1b[I" } else { b"\x1b[O" };
                        shell.write(data.to_vec());
                    }
                    let caret = if is_focused { "block" } else { "outline" };
                    let caret = [val("caret", caret)];
                    self.page(|page: &mut Page| page.patch("tty", &format!("tty{n}"), &caret));
                }
            }
            (_, "pointerdown" | "pointermove" | "pointerup" | "scroll") => {
                let follows = self.point(n, kind, props) && kind == "pointerdown";
                let mut answer = handled(true);
                if follows {
                    answer.push(flag("capture"));
                }
                return Some(answer);
            }
            _ => return Some(handled(false)),
        }
        Some(handled(true))
    }

    fn paste(&mut self, n: u64, seat: &str) {
        let Some(clip) = self.clips.get(seat).cloned() else {
            return;
        };
        self.ask("paste", &clip, &[val("type", TEXT)], Asked::Paste(n));
    }

    /// The answer to `?paste`
    pub fn pasted(&mut self, n: u64, props: &[Prop]) {
        const LARGEST: u64 = 16 * 1024 * 1024;
        let data = match (get(props, "text"), get(props, "data"), get(props, "path")) {
            (Some(text), ..) => Some(text.as_bytes().to_vec()),
            (_, Some(data), _) => BASE64.decode(data).ok(),
            (_, _, Some(path)) => byo::memory::read(path, LARGEST).ok(),
            _ => None,
        };
        if let Some(data) = data.filter(|_| !has(props, "error")) {
            self.paste_text(n, &String::from_utf8_lossy(&data));
        }
    }
}
