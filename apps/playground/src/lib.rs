//! Draws what someone has typed into the playground of our website, with the real controls. The page is the compositor there (see
//! `platforms/web`), and puts the text into `!run`. What it gets back are props of a view that nobody sees: `error`, or `said` with the
//! last thing that was said to these objects.

use byo::parser::parse;
use byo::pipes::Io;
use byo::{Command, EventKind, Prop, byo_write};
use byo_kit::out::{SharedOut, val};
use byo_kit::props::get;

/// The view that the page talks to. Nothing in the text may have its name.
const PAD: &str = "playground-pad";

struct Playground {
    out: SharedOut,
    /// What the last text has made
    made: Made,
    /// How much was said, so that the same thing twice is something new
    count: u64,
}

/// The objects of a text, with their type and ID
#[derive(Default)]
struct Made {
    named: Vec<(String, String)>,
    /// Those at the top level if anything in them has no name, as that can only go with them
    whole: Vec<(String, String)>,
}

impl Made {
    /// What has to go before the next text. Those that it has, too, only change, so that they move from what they were.
    fn old<'a>(&'a self, next: &'a Made) -> impl Iterator<Item = &'a (String, String)> {
        let gone = self.named.iter().filter(|m| !next.named.contains(m));
        self.whole.iter().chain(gone)
    }
}

/// What a text makes, or why it can't be used
fn made_by(text: &str) -> Result<Made, String> {
    let commands = parse(text).map_err(|e| e.to_string())?;
    let mut depth = 0;
    let (mut named, mut tops, mut is_whole) = (Vec::new(), Vec::new(), false);
    for command in &commands {
        match command {
            Command::Push { .. } => depth += 1,
            Command::Pop => depth -= 1,
            Command::Upsert { id, .. } | Command::Patch { id, .. } if id == PAD => {
                return Err(format!("{PAD} is taken"));
            }
            Command::Upsert { id, .. } if id == "_" => {
                if depth == 0 {
                    return Err("objects at the top level need a name here".to_owned());
                }
                is_whole = true;
            }
            Command::Upsert { kind, id, .. } => {
                let one = (kind.to_string(), id.to_string());
                if depth == 0 {
                    tops.push(one.clone());
                }
                named.push(one);
            }
            Command::Patch { .. } | Command::Destroy { .. } => {}
            _ => return Err("only +, @ and - work here".to_owned()),
        }
    }
    let whole = if is_whole { tops } else { Vec::new() };
    Ok(Made { named, whole })
}

impl Playground {
    fn say(&mut self, props: Vec<Prop>) {
        self.out.batch(|em| byo_write!(em, @view {PAD} {..props}));
    }

    fn run(&mut self, text: &str) {
        let made = match made_by(text) {
            Ok(made) => made,
            Err(why) => return self.say(vec![val("error", why)]),
        };
        let mut all = String::new();
        for (kind, id) in self.made.old(&made) {
            all += &format!("-{kind} {id}\n");
        }
        self.made = made;
        self.out.lock().send(format!("{all}{text}").as_bytes());
        self.say(vec![Prop::remove("error")]);
    }

    fn update(&mut self, command: Command) {
        let Command::Event {
            kind,
            seq,
            id,
            props,
        } = command
        else {
            return;
        };
        if let EventKind::Other(name) = &kind
            && name == "run"
            && id == PAD
        {
            self.run(get(&props, "text").unwrap_or_default());
        } else if kind.as_str() != "ping" {
            let mut said = format!("!{} {seq} {id}", kind.as_str());
            for prop in &props {
                match prop {
                    Prop::Value { key, value } => said += &format!(" {key}={value:?}"),
                    Prop::Boolean { key } => said += &format!(" {key}"),
                    // Events have neither.
                    Prop::Remove { .. } | Prop::Refer { .. } => {}
                }
            }
            self.count += 1;
            let count = self.count.to_string();
            self.say(vec![val("said", said), val("count", count)]);
        }
        self.out
            .batch(|em| em.ack(kind.as_str(), seq, &[] as &[Prop]));
    }
}

pub fn run(io: Io, _args: Vec<String>) -> i32 {
    let out = SharedOut::new(io.output);
    out.batch(|em| byo_write!(em, +view {PAD} class="hidden" events="run"));
    let mut all = Playground {
        out,
        made: Made::default(),
        count: 0,
    };
    byo_kit::input::read_from(io.input, |commands| {
        commands.into_iter().for_each(|c| all.update(c))
    });
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_objects_are_taken() {
        let found = made_by("+view a { +button b label=Hi } +view c").unwrap();
        let names: Vec<_> = found.named.iter().map(|(_, id)| id.as_str()).collect();
        assert_eq!(names, ["a", "b", "c"]);
        for wrong in [
            "#claim button",
            "+view a {",
            "+view _",
            "+view playground-pad",
            "!click 0 a",
        ] {
            assert!(made_by(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn what_is_not_in_the_next_text_goes() {
        let gone = |before: &str, after: &str| {
            let (before, after) = (made_by(before).unwrap(), made_by(after).unwrap());
            before
                .old(&after)
                .map(|(_, id)| id.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            gone("+view a { +text b +text c }", "+view a { +text c +text d }"),
            ["b"]
        );
        assert_eq!(gone("+view a { +text b }", "+view a { +button b }"), ["b"]);
        assert_eq!(gone("+view a { +text _ }", "+view a { +text _ }"), ["a"]);
    }
}
