//! What someone opens, and which window belongs to it: where it was pressed, and the tokens that say so, however
//! long an app takes. Apps do nothing for the latter: a token that they got goes to their next window. See “Where
//! windows come from” in `WINDOWS.md`.

use std::io::Read;
use std::sync::{Mutex, MutexGuard, Once, PoisonError};

use byo::parser::parse;
use byo::{Command, Prop};

use crate::out::val;
use crate::props::{get, number};

/// Has the token for the first window of a program that was just started
const VARIABLE: &str = "BYO_TOKEN";

/// What tells an app to open something, which can come with a token
const WISHES: [&str; 6] = ["activate", "open", "action", "share", "run", "detach"];

/// Someone does something else in the app, so what opens after that isn't from there.
const OTHERS: [&str; 5] = ["press", "click", "pointerdown", "keydown", "submit"];

/// A new token, for whoever tells the window daemon what it stands for. Nobody can guess it.
pub fn new_token() -> Option<String> {
    let mut bytes = [0u8; 8];
    let read = std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes));
    if let Err(e) = read {
        tracing::warn!("no random numbers: {e}");
        return None;
    }
    Some(format!("{:016x}", u64::from_ne_bytes(bytes)))
}

/// Whether it could be one of ours
pub fn is_token(text: &str) -> bool {
    text.len() == 16 && text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Where what an event is about is on the screen, as `from` of `?launch` and `?open` has it. Pointers say it with where
/// they are, and buttons and menus with `from`. Keys don't, and a window appears as always then.
pub fn place(event: &[Prop]) -> Option<String> {
    if let Some(from) = get(event, "from") {
        return Some(from.to_owned());
    }
    let of = |name| number(event, name);
    let (x, y) = (of("client-x")? - of("x")?, of("client-y")? - of("y")?);
    let (width, height) = (of("width")?, of("height")?);
    let is_seen = width > 0.0 && height > 0.0;
    is_seen.then(|| format!("{x:.1} {y:.1} {width:.1} {height:.1}"))
}

/// The props for `?launch` and `?open` that say who has pressed something, and where that is. Take them from the event,
/// as what was pressed may be gone soon.
pub fn asked_by(event: &[Prop]) -> Vec<Prop> {
    let seat = get(event, "seat").filter(|s| !s.is_empty());
    let mut props: Vec<Prop> = seat.map(|s| val("seat", s)).into_iter().collect();
    props.extend(place(event).map(|from| val("from", from)));
    props
}

/// The token that the next window gets, and how many windows may have it: one for each file
struct Tokens {
    token: String,
    left: usize,
}

static TOKENS: Mutex<Tokens> = Mutex::new(Tokens::new());

fn tokens() -> MutexGuard<'static, Tokens> {
    TOKENS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Take the token that this program was started with. Programs that it starts don't get it. Like the next three, it is only
/// for programs that don't write with [`SharedOut`](crate::out::SharedOut) or read with [`input`](crate::input), which do
/// all of it.
pub fn read_environment() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let Ok(token) = std::env::var(VARIABLE) else {
            return;
        };
        // SAFETY: this is at the start of `main`, before anything else could read variables without the lock
        // that Rust has for them.
        unsafe { std::env::remove_var(VARIABLE) };
        tokens().take(&token, 1);
    });
}

/// Remember the token of what the app is told to open.
pub fn hear(commands: &[Command]) {
    tokens().hear(commands);
}

/// Whether the next window gets one
pub fn is_waiting() -> bool {
    tokens().left > 0
}

/// The same commands, with the token at the window that is new, or that is shown again
pub fn add_to(commands: &[u8]) -> Vec<u8> {
    tokens().add_to(commands)
}

impl Tokens {
    const fn new() -> Self {
        Self {
            token: String::new(),
            left: 0,
        }
    }

    fn take(&mut self, token: &str, windows: usize) {
        if is_token(token) {
            (self.token, self.left) = (token.to_owned(), windows);
        }
    }

    fn hear(&mut self, commands: &[Command]) {
        for command in commands {
            let Command::Event { kind, props, .. } = command else {
                continue;
            };
            let kind = kind.as_str();
            if WISHES.contains(&kind) {
                self.left = 0;
                let paths = get(props, "paths").map_or(0, |p| p.lines().count());
                self.take(get(props, "token").unwrap_or_default(), paths.max(1));
            } else if OTHERS.contains(&kind) {
                self.left = 0;
            }
        }
    }

    fn add_to(&mut self, commands: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(commands.len() + 32);
        // Each command begins a line, and there are no others in values.
        for line in commands.split_inclusive(|b| *b == b'\n') {
            let text = std::str::from_utf8(line).unwrap_or_default();
            if is_refusal(text) {
                self.left = 0;
            }
            match end_of_window(text).filter(|_| self.left > 0) {
                Some(end) => {
                    self.left -= 1;
                    out.extend_from_slice(&line[..end]);
                    out.extend(format!(" token={}", self.token).bytes());
                    out.extend_from_slice(&line[end..]);
                }
                None => out.extend_from_slice(line),
            }
        }
        out
    }
}

/// Whether the app doesn't do what it was told. Somebody else shows its window then.
fn is_refusal(line: &str) -> bool {
    let mut words = line.split_whitespace();
    words.next() == Some("!ack")
        && words.next().is_some_and(|kind| WISHES.contains(&kind))
        && words.any(|w| w == "handled=false")
}

/// Where the ID of a window ends that opens or comes to the front in this line. Dialogs belong to their window.
fn end_of_window(line: &str) -> Option<usize> {
    if !line.starts_with("+app-window ") && !line.starts_with(".activate ") {
        return None;
    }
    let command = line.trim_end();
    let command = command.strip_suffix('{').unwrap_or(command);
    let (name, props) = match parse(command).ok()?.into_iter().next()? {
        Command::Upsert { id, props, .. } => (id, props),
        Command::Message { target, props, .. } => (target, props),
        _ => return None,
    };
    let is_own = !name.contains(':');
    let is_one = get(&props, "parent").is_none() && get(&props, "token").is_none();
    let start = line.find(' ')? + 1;
    (is_own && is_one).then_some(start + name.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: &str = "0123456789abcdef";

    fn heard(events: &str) -> Tokens {
        let mut tokens = Tokens::new();
        tokens.hear(&parse(events).unwrap());
        tokens
    }

    fn add(tokens: &mut Tokens, commands: &str) -> String {
        String::from_utf8(tokens.add_to(commands.as_bytes())).unwrap()
    }

    #[test]
    fn tokens_are_new_each_time() {
        let (a, b) = (new_token().unwrap(), new_token().unwrap());
        assert!(is_token(&a) && is_token(&b) && a != b);
        assert!(!is_token("") && !is_token("0123456789abcde\"") && !is_token("0123"));
    }

    #[test]
    fn the_next_window_gets_it_once() {
        let mut tokens = heard(&format!("!activate 0 main seat=c:s token={TOKEN}"));
        // What is in a text isn't a window, and a dialog isn't a new one.
        let others = "\n+text t content=\"+app-window w\"\n+app-window s parent=w title=a {\n}";
        assert_eq!(add(&mut tokens, others), others);
        let out = add(&mut tokens, "\n+app-window w1 title=\"a {\" {\n+view v\n}");
        let with = format!("\n+app-window w1 token={TOKEN} title=\"a {{\" {{\n+view v\n}}");
        assert_eq!(out, with);
        let next = "\n+app-window w2\n";
        assert_eq!(add(&mut tokens, next), next);
    }

    #[test]
    fn windows_that_are_there_already() {
        let mut tokens = heard(&format!("!open 0 main url=a:b token={TOKEN}"));
        let out = add(&mut tokens, "\n.activate other:w\n.activate w seat=c:s\n");
        assert_eq!(
            out,
            format!("\n.activate other:w\n.activate w token={TOKEN} seat=c:s\n")
        );
        // It leaves that to others.
        let mut tokens = heard(&format!("!activate 0 main token={TOKEN}"));
        let out = add(
            &mut tokens,
            "\n!ack activate 0 handled=false\n+app-window w\n",
        );
        assert!(!out.contains("token="), "{out}");
    }

    #[test]
    fn a_window_for_each_file() {
        let mut tokens = heard(&format!("!open 0 main paths=\"/a\\n/b\" token={TOKEN}"));
        let out = add(&mut tokens, "\n+app-window a\n+app-window b\n+app-window c");
        assert_eq!(out.matches("token=").count(), 2, "{out}");
        assert!(out.ends_with("+app-window c"), "{out}");
    }

    #[test]
    fn someone_does_something_else() {
        for other in ["!press 0 new", "!activate 1 main", "!keydown 0 w key=n"] {
            let mut tokens = heard(&format!("!activate 0 main token={TOKEN} {other}"));
            assert!(!add(&mut tokens, "\n+app-window w").contains("token="));
        }
        let mut tokens = heard(&format!(
            "!activate 0 main token={TOKEN} !resize 0 v width=1"
        ));
        assert!(add(&mut tokens, "\n+app-window w").contains("token="));
        assert_eq!(heard("!activate 0 main token=\"x y\"").left, 0);
    }

    #[test]
    fn where_something_was_pressed() {
        let click = [
            val("x", "10"),
            val("y", "5.5"),
            val("width", "40"),
            val("height", "20"),
            val("client-x", "110"),
            val("client-y", "205.5"),
            val("seat", "c:s"),
        ];
        assert_eq!(place(&click).as_deref(), Some("100.0 200.0 40.0 20.0"));
        let asked = [val("seat", "c:s"), val("from", "100.0 200.0 40.0 20.0")];
        assert_eq!(asked_by(&click), asked);
        // Buttons say it as it is.
        assert_eq!(asked_by(&asked), asked);
        // A key
        assert_eq!(asked_by(&[val("seat", "c:s")]), asked[..1]);
        assert!(asked_by(&[]).is_empty());
    }
}
