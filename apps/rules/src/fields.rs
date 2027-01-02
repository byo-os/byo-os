//! The fields for what a rule is about, which the form for one and the page “Test” have.

use byo_kit::dialog::{Actions, Dialog};
use byo_kit::find::rank;
use byo_kit::localized::source;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part};
use byo_kit::{tr, tr_later, tr_now};
use byo_orchestrator::people::Own;

use crate::model::Names;
use crate::words::{self, ACTIONS, Pieces};

/// How many names are suggested at once
const MOST: usize = 5;

/// What is in a text field. One with another text is another one, so it has another number then.
#[derive(Debug, Default)]
pub struct Input {
    number: u64,
    given: String,
    pub text: String,
}

impl Input {
    pub fn new(number: u64) -> Self {
        Self {
            number,
            ..Self::default()
        }
    }

    /// Someone has typed this. Returns whether it was into this one.
    pub fn typed(&mut self, number: &str, text: &str) -> bool {
        let is_this = self.number.to_string() == number;
        if is_this {
            text.clone_into(&mut self.text);
        }
        is_this
    }

    /// Have another text, unless it is there already.
    pub fn set(&mut self, text: &str, next: &mut u64) {
        if self.text != text {
            *next += 1;
            self.number = *next;
            text.clone_into(&mut self.given);
            text.clone_into(&mut self.text);
        }
    }

    pub fn id(&self, prefix: &str, name: &str) -> String {
        format!("{prefix}-{name}-{}", self.number)
    }

    pub fn draw(&self, id: &str, hint: &str, class: &str, page: &mut Page) {
        let props = [
            val("value", &*self.given),
            val("placeholder", hint),
            val("spelling", "off"),
            val("events", "input,change"),
            val("class", "flex-1 min-w-0"),
            val("text-class", class),
        ];
        page.put("text-field", id, &props);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Slot {
    #[default]
    What,
    Part,
    Of,
}

#[derive(Debug, Default)]
pub struct Fields {
    pub action: String,
    what: Input,
    part: Input,
    of: Input,
    /// The one that someone typed into last, which names are suggested for
    at: Slot,
}

impl Fields {
    /// Have what is in a rule.
    pub fn read(&mut self, pieces: &Pieces, next: &mut u64) {
        pieces.action.clone_into(&mut self.action);
        self.what.set(pieces.what, next);
        self.part.set(pieces.part, next);
        self.of.set(pieces.of, next);
    }

    pub fn pieces(&self, allows: bool) -> Pieces<'_> {
        let action = words::find(&self.action);
        let if_there = |there: bool, input| match there {
            true => Input::trimmed(input),
            false => "",
        };
        Pieces {
            allows,
            action: action.name,
            what: if_there(!action.what.is_empty(), &self.what),
            part: if_there(!action.part.is_empty(), &self.part),
            of: if_there(action.has_target, &self.of),
        }
    }

    fn input(&mut self, slot: Slot) -> &mut Input {
        match slot {
            Slot::What => &mut self.what,
            Slot::Part => &mut self.part,
            Slot::Of => &mut self.of,
        }
    }

    /// Someone has typed into one. Returns whether it is there.
    pub fn typed(&mut self, name: &str, number: &str, text: &str) -> bool {
        let slot = match name {
            "what" => Slot::What,
            "part" => Slot::Part,
            "of" => Slot::Of,
            _ => return false,
        };
        let input = self.input(slot);
        if input.number.to_string() != number {
            return false;
        }
        text.clone_into(&mut input.text);
        self.at = slot;
        true
    }

    /// The field that names are suggested for. The last one may not be there with another action.
    fn at(&self) -> Slot {
        let action = words::find(&self.action);
        match self.at {
            Slot::Part if action.part.is_empty() => Slot::What,
            Slot::Of if !action.has_target => Slot::What,
            at => at,
        }
    }

    /// Those that could be meant with what was typed last, in the field for it
    pub fn suggestions<'a>(&self, names: &'a Names) -> Vec<&'a str> {
        let action = words::find(&self.action);
        let (input, known) = match (self.at(), action.name) {
            (Slot::What, "start" | "end") => (&self.what, &names.programs),
            (Slot::What, "set" | "all") => return Vec::new(),
            (Slot::What, _) => (&self.what, &names.types),
            (Slot::Part, _) if source(action.part) == "Event" => (&self.part, &names.events),
            (Slot::Part, _) => (&self.part, &names.requests),
            (Slot::Of, _) => (&self.of, &names.programs),
        };
        let mut all: Vec<&str> = input.text.split(',').map(str::trim).collect();
        let last = all.pop().unwrap_or_default();
        if known.iter().any(|n| n == last) {
            return Vec::new();
        }
        let left = known.iter().map(String::as_str);
        let mut found: Vec<(u32, &str)> = left
            .filter(|n| !all.contains(n))
            .filter_map(|n| match last {
                "" => Some((0, n)),
                last => Some((rank(&[n], last)?, n)),
            })
            .collect();
        found.sort_by_key(|f| std::cmp::Reverse(f.0));
        found.truncate(MOST);
        found.into_iter().map(|(_, name)| name).collect()
    }

    /// Take a suggestion instead of the name that was typed last. Returns the field that it is in, for the focus.
    pub fn pick(&mut self, prefix: &str, name: &str, next: &mut u64) -> String {
        let at = self.at();
        self.at = at;
        let input = self.input(at);
        let text = match input.text.rsplit_once(',') {
            Some((others, _)) => format!("{others},{name}"),
            None => name.to_owned(),
        };
        input.set(&text, next);
        let name = match at {
            Slot::What => "what",
            Slot::Part => "part",
            Slot::Of => "of",
        };
        input.id(prefix, name)
    }

    /// The first field
    pub fn focus(&self, prefix: &str) -> String {
        match self.action.as_str() {
            "all" => format!("{prefix}-action"),
            _ => self.what.id(prefix, "what"),
        }
    }

    /// `has_all` is for rules, which can be about everything.
    pub fn draw(&self, prefix: &'static str, has_all: bool, names: &Names) -> Vec<Part> {
        let action = words::find(&self.action);
        let mut parts = vec![line(prefix, "action", tr!("Action"), |id, page| {
            let actions = ACTIONS.iter().filter(|a| has_all || a.name != "all");
            let options: Vec<_> = actions
                .map(|a| format!("{}={}", a.name, tr_now!(a.label)))
                .collect();
            let props = [
                val("options", options.join("\n")),
                val("value", action.name),
                val("class", "flex-1 min-w-0"),
            ];
            page.put("select", id, &props);
        })];
        for (name, label, input) in [
            ("what", action.what, &self.what),
            ("part", action.part, &self.part),
            (
                "of",
                if action.has_target {
                    // Translators: The program that gets a message, event or request
                    tr_later!("Recipient")
                } else {
                    ""
                },
                &self.of,
            ),
        ] {
            if label.is_empty() {
                continue;
            }
            // An empty type isn't for all, so that nobody allows that by accident.
            let hint = match (has_all, name) {
                (false, _) => "",
                // Translators: In an empty field: objects of any program
                (true, "of") => tr!("Any"),
                (true, _) => tr!("Use * for all"),
            };
            parts.push(line(prefix, name, tr_now!(label), |_, page| {
                input.draw(&input.id(prefix, name), hint, "", page);
            }));
        }
        let suggested = self.suggestions(names);
        if !suggested.is_empty() {
            parts.push(Part::new(
                "view",
                format!("{prefix}-suggested"),
                |id, page| {
                    page.view(
                        id,
                        "w-full shrink-0 flex-row flex-wrap gap-1.5 ps-[108px]",
                        |page| {
                            for (i, name) in suggested.iter().enumerate() {
                                let props = [val("label", *name), val("size", "sm")];
                                page.put("button", &format!("{prefix}-pick-{i}"), &props);
                            }
                        },
                    );
                },
            ));
        }
        parts
    }
}

impl Input {
    fn trimmed(&self) -> &str {
        self.text.trim()
    }
}

/// A label, and what belongs to it, whose ID is that with `prefix`
pub fn line(prefix: &str, name: &str, label: &str, draw: impl FnOnce(&str, &mut Page)) -> Part {
    let id = format!("{prefix}-{name}");
    Part::new("view", format!("{id}-line"), |line, page| {
        page.view(
            line,
            "w-full shrink-0 flex-row items-center gap-3",
            |page| {
                let class = "w-24 shrink-0 text-sm text-fg-muted text-end";
                page.text(&format!("{id}-label"), label, class);
                draw(&id, page);
            },
        );
    })
}

/// A rule that someone writes
pub struct Form {
    /// Which one it is, or none if it is new
    pub at: Option<usize>,
    /// Who it is for
    pub own: Own,
    pub allows: bool,
    pub fields: Fields,
    /// The whole rule, which is what counts
    text: Input,
    pub mistake: Option<String>,
}

impl Form {
    pub fn title(&self) -> &'static str {
        match self.at {
            Some(_) => tr!("Edit Rule"),
            None => tr!("New Rule"),
        }
    }

    pub fn new(at: Option<usize>, own: Own, next: &mut u64) -> Self {
        let rule = match own.rule.as_str() {
            "" => "allow make ",
            rule => rule,
        };
        let pieces = Pieces::read(rule);
        let mut fields = Fields::default();
        fields.read(&pieces, next);
        let mut text = Input::default();
        text.set(rule, next);
        Self {
            at,
            allows: pieces.allows,
            fields,
            text,
            mistake: None,
            own,
        }
    }

    /// The rule as it is now
    pub fn own(&self) -> Own {
        let words: Vec<_> = self.text.text.split_whitespace().collect();
        Own {
            rule: words.join(" "),
            ..self.own.clone()
        }
    }

    /// One of the fields is different, so the text is, too.
    pub fn from_fields(&mut self, next: &mut u64) {
        let rule = self.fields.pieces(self.allows).rule();
        self.text.set(&rule, next);
        self.mistake = None;
    }

    /// Someone has typed the rule itself. Returns whether that field is there.
    pub fn typed(&mut self, number: &str, text: &str, next: &mut u64) -> bool {
        if self.text.number.to_string() != number {
            return false;
        }
        if self.text.text != text {
            text.clone_into(&mut self.text.text);
            self.mistake = None;
            // Until there is an action, the fields can't show it.
            let pieces = Pieces::read(text);
            if ACTIONS.iter().any(|a| a.name == pieces.action) {
                self.allows = pieces.allows;
                self.fields.read(&pieces, next);
            }
        }
        true
    }

    pub fn draw_text(&self) -> Part {
        line("rule", "text", tr!("Rule"), |_, page| {
            let id = self.text.id("rule", "text");
            let hint = "allow event view!click to notes";
            self.text.draw(&id, hint, "font-mono", page);
        })
    }

    pub fn draw_verdict(&self) -> Part {
        line("rule", "verdict", tr!("Rule type"), |id, page| {
            let props = [
                val(
                    "options",
                    format!("allow={}\ndeny={}", tr!("Allow"), tr!("Deny")),
                ),
                val("value", if self.allows { "allow" } else { "deny" }),
            ];
            page.put("segmented", id, &props);
        })
    }
}

/// The window that a form is in
pub fn window(title: &str, page: &mut Page) {
    let window = [
        val("title", title),
        val("parent", "w"),
        val("width", "528"),
        flag("fit-height"),
        flag("sheet"),
        flag("modal"),
    ];
    page.put_with("app-window", "sheet", &window, |page| {
        page.put("view", "sheet-body", &byo_kit::page::sheet("keydown"));
    });
}

/// What is in it: the rows, and below them the buttons, which don't scroll. `ok` is what the form is for, and `help` the page
/// about it, if it can be opened.
pub fn body(title: &str, rows: Vec<Part>, ok: &str, help: Option<&str>) -> Vec<Part> {
    let rows = Part::new("scroll-view", "sheet-rows-scroll", |_, page| {
        let class = "w-full flex-1 min-h-0";
        page.scroll_fit("sheet-rows", class, "flex-col gap-3", |page| {
            rows.into_iter().for_each(|row| row.draw(page));
        });
    });
    let actions = Actions::new()
        .when(help.is_some(), |all| {
            all.help("sheet-help", help.unwrap_or_default())
        })
        .cancel("do-cancel", tr!("Cancel"))
        .confirm("do-ok", ok);
    let dialog = Dialog::new("sheet-dialog", title, actions).fills();
    vec![dialog.title_in_bar().part(vec![rows])]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names() -> Names {
        let all = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect();
        Names {
            types: all(&["view", "text", "text-field"]),
            events: all(&["click", "keydown"]),
            requests: all(&["paste"]),
            programs: all(&["app-notes", "panel"]),
        }
    }

    fn form(rule: &str) -> (Form, u64) {
        let mut next = 0;
        let own = Own {
            process: "a".into(),
            rule: rule.into(),
            ..Own::default()
        };
        (Form::new(None, own, &mut next), next)
    }

    #[test]
    fn both_ways() {
        let (mut form, mut next) = form("allow event view!click to notes");
        assert_eq!(form.own().rule, "allow event view!click to notes");
        let number = form.fields.part.number.to_string();
        assert!(form.fields.typed("part", &number, "keydown"));
        form.from_fields(&mut next);
        assert_eq!(form.own().rule, "allow event view!keydown to notes");
        // One that was there before says nothing any more.
        assert!(!form.typed("0", "deny all", &mut next));
        let number = form.text.number.to_string();
        assert!(form.typed(&number, "deny  observe text", &mut next));
        assert_eq!(form.own().rule, "deny observe text");
        assert_eq!(form.fields.pieces(false).rule(), "deny observe text");
        assert!(!form.allows);
        // What the action doesn't have isn't in the rule.
        form.fields.action = "start".into();
        form.fields.part.text = "x".into();
        assert_eq!(form.fields.pieces(true).rule(), "allow start text");
    }

    #[test]
    fn suggesting() {
        let (mut form, mut next) = form("allow observe ");
        let names = names();
        assert_eq!(form.fields.suggestions(&names).len(), 3);
        let number = form.fields.what.number.to_string();
        assert!(form.fields.typed("what", &number, "view,te"));
        let found = form.fields.suggestions(&names);
        assert!(found.contains(&"text") && !found.contains(&"view"));
        let id = form.fields.pick("rule", "text", &mut next);
        assert_eq!(form.fields.what.text, "view,text");
        assert!(id.starts_with("rule-what-"));
        assert!(form.fields.suggestions(&names).is_empty());
        form.fields.action = "event".into();
        let number = form.fields.of.number.to_string();
        assert!(form.fields.typed("of", &number, "note"));
        assert_eq!(form.fields.suggestions(&names), ["app-notes"]);
        let number = form.fields.part.number.to_string();
        assert!(form.fields.typed("part", &number, "key"));
        assert_eq!(form.fields.suggestions(&names), ["keydown"]);
    }
}
