//! “Input Sources”: which languages someone types. That is the domain `input`, which `byo-input` reads.

use byo::{Command, Prop};
use byo_kit::form::{Moves, card_in_order, movable_row, remove, reordered};
use byo_kit::out::{SharedOut, val};
use byo_kit::page::{Page, flag_if};
use byo_kit::props::{get, has};
use byo_kit::{tr, tr_later, tr_now};

use crate::devices;
use crate::parts::{card, row, select, switch};
use crate::undo::Value;

/// Keys, what they are by default, and what they mean for whom
const OPTIONS: [(&str, bool, &str, &str, &str); 6] = [
    (
        "predictions",
        true,
        "japanese",
        tr_later!("Suggest words while typing"),
        tr_later!("For Japanese"),
    ),
    (
        "wide-space",
        true,
        "japanese",
        tr_later!("Full-width spaces"),
        tr_later!("For Japanese. Hold Shift to type a regular space."),
    ),
    (
        "shift-switches",
        true,
        "chinese",
        tr_later!("Switch to English with Shift"),
        tr_later!("Press Shift alone while typing Chinese"),
    ),
    (
        "wide-punctuation",
        true,
        "chinese",
        tr_later!("Chinese punctuation"),
        tr_later!("，。？ instead of ,.?"),
    ),
    (
        "similar-sounds",
        false,
        "chinese",
        tr_later!("Fuzzy Pinyin"),
        tr_later!("Treats similar sounds as the same, such as z and zh, or n and ng"),
    ),
    (
        "learn",
        true,
        "",
        tr_later!("Learn from your choices"),
        tr_later!("Words that you chose before are suggested first"),
    ),
];

pub struct Typing {
    sources: Vec<String>,
    options: [bool; OPTIONS.len()],
    /// What `byo-input` says there is, if it runs
    methods: Option<(String, Vec<Prop>)>,
}

impl Default for Typing {
    fn default() -> Self {
        Self {
            sources: vec!["abc".into()],
            options: OPTIONS.map(|(_, default, ..)| default),
            methods: None,
        }
    }
}

/// Whether a source is for one of the languages in [`OPTIONS`]
fn is_for(source: &str, language: &str) -> bool {
    match language {
        "japanese" => source == "japanese",
        "chinese" => source.starts_with("pinyin") || source == "zhuyin",
        _ => source == "japanese" || is_for(source, "chinese"),
    }
}

impl Typing {
    pub fn start(&self, out: &SharedOut) {
        out.batch(|em| {
            em.observe("input-methods")?;
            let setting = |key: &str, default: &str| {
                [
                    val("domain", "input"),
                    val("key", key),
                    val("default", default),
                ]
            };
            em.upsert("setting", "input-sources", &setting("sources", "abc"))?;
            for (key, default, ..) in OPTIONS {
                let default = if default { "true" } else { "false" };
                em.upsert("setting", &format!("input-{key}"), &setting(key, default))?;
            }
            Ok(())
        });
    }

    fn method(&self, name: &str) -> &str {
        let methods = self.methods.as_ref();
        methods.and_then(|(_, m)| get(m, name)).unwrap_or_default()
    }

    /// All that there are, and what they are called
    fn available(&self) -> impl Iterator<Item = (&str, &str)> {
        let lines = self.method("available").lines();
        lines.filter_map(|l| l.split_once('='))
    }

    /// Whether anyone can have others
    pub fn is_there(&self) -> bool {
        self.methods.is_some()
    }

    pub fn draw(&self, page: &mut Page) {
        if self.methods.is_none() {
            return;
        }
        let mut order: Vec<_> = self.sources.iter().map(|s| format!("source-{s}")).collect();
        order.extend(["source-add-r".to_owned(), "input-words".to_owned()]);
        card_in_order("input", tr!("Languages"), &order, page, |page| {
            for source in &self.sources {
                let found = self.available().find(|(id, _)| id == source);
                let name = found.map_or(source.as_str(), |(_, name)| name);
                let is_only = self.sources.len() == 1;
                let moves = if is_only { Moves::No } else { Moves::Yes };
                let id = format!("source-{source}");
                movable_row(&id, moves, ("", name, ""), page, |page| {
                    remove(&format!("source-remove-{source}"), name, is_only, page);
                });
            }
            let others = self
                .available()
                .filter(|(id, _)| !self.sources.iter().any(|s| s == id));
            let others: Vec<_> = others.map(|(id, name)| format!("{id}={name}")).collect();
            row("source-add-r", tr!("Add language"), "", page, |page| {
                select("source-add", &others.join("\n"), "", page);
            });
            let missing = self.method("missing");
            if !missing.is_empty() {
                let is_busy = self
                    .methods
                    .as_ref()
                    .is_some_and(|(_, m)| has(m, "fetching"));
                let trouble = self.method("trouble");
                let note = match trouble {
                    "" =>
                    // Translators: {languages} is such as “Japanese, Chinese”.
                    {
                        tr!("Required for typing {languages}", languages = missing)
                    }
                    trouble => trouble.to_owned(),
                };
                row("input-words", tr!("Dictionaries"), &note, page, |page| {
                    let mut props = vec![val("label", tr!("Download")), val("size", "sm")];
                    flag_if(&mut props, "disabled", is_busy);
                    page.put("button", "input-fetch", &props);
                });
            }
        });
        if self.sources.len() > 1 && devices::on_desktop() {
            let footer =
                tr!("⌃Space switches to the previous language, and ⌃⌥Space to the next one.");
            page.patch("form-group", "input", &[val("footer", footer)]);
        }
        let options = OPTIONS
            .iter()
            .zip(self.options)
            .filter(|((_, _, language, ..), _)| self.sources.iter().any(|s| is_for(s, language)));
        let mut options = options.peekable();
        if options.peek().is_none() {
            return;
        }
        card("input-options", tr!("Japanese and Chinese"), page, |page| {
            for ((key, _, _, label, note), is_on) in options {
                row(
                    &format!("typing-{key}-r"),
                    tr_now!(label),
                    tr_now!(note),
                    page,
                    |page| {
                        switch(&format!("typing-{key}"), is_on, page);
                    },
                );
            }
            row("typing-forget-r", tr!("Learned words"), "", page, |page| {
                let props = [val("label", tr!("Clear")), val("size", "sm")];
                page.put("button", "input-forget", &props);
            });
        });
    }

    /// The IDs of the settings, and what they are now
    pub fn values(&self) -> Vec<(String, Value)> {
        let sources = Value::of_kind(&self.sources.join("\n"), "list");
        let options = OPTIONS.iter().zip(self.options).map(|((key, ..), is_on)| {
            let value = Value::of_kind(&is_on.to_string(), "bool");
            (format!("input-{key}"), value)
        });
        let sources = std::iter::once(("input-sources".to_owned(), sources));
        sources.chain(options).collect()
    }

    fn set_sources(&self, out: &SharedOut) {
        let props = [val("value", self.sources.join("\n")), val("type", "list")];
        out.batch(|em| em.message("set", "input-sources", &props));
    }

    /// Returns whether it was about this.
    pub fn event(&mut self, kind: &str, id: &str, props: &[Prop], out: &SharedOut) -> bool {
        let value = get(props, "value").unwrap_or_default();
        match (kind, id) {
            ("change", "input-sources") => {
                self.sources = value.lines().map(str::to_owned).collect();
                if self.sources.is_empty() {
                    self.sources.push("abc".into());
                }
            }
            ("change", "source-add") => {
                if value.is_empty() || self.sources.iter().any(|s| s == value) {
                    return true;
                }
                self.sources.push(value.to_owned());
                self.set_sources(out);
            }
            ("reorder", "input") => {
                let (order, _) = reordered(props);
                let sources = order.iter().filter_map(|id| id.strip_prefix("source-"));
                self.sources = sources.map(str::to_owned).collect();
                self.set_sources(out);
            }
            ("press", "input-fetch" | "input-forget") => {
                if let Some((object, _)) = &self.methods {
                    let what = id.trim_start_matches("input-");
                    out.batch(|em| em.message(what, object, &[]));
                }
            }
            ("press", _) => {
                let Some(source) = id.strip_prefix("source-remove-") else {
                    return false;
                };
                if self.sources.len() > 1 {
                    self.sources.retain(|s| s != source);
                    self.set_sources(out);
                }
            }
            ("change", id) => {
                let ours = id.strip_prefix("typing-");
                let Some(key) = ours.or_else(|| id.strip_prefix("input-")) else {
                    return false;
                };
                let Some(at) = OPTIONS.iter().position(|(k, ..)| *k == key) else {
                    return false;
                };
                if ours.is_none() {
                    // From elsewhere
                    self.options[at] = value != "false";
                    return true;
                }
                self.options[at] = get(props, "checked") == Some("true");
                let new = [val("value", self.options[at].to_string())];
                out.batch(|em| em.message("set", &format!("input-{key}"), &new));
            }
            _ => return false,
        }
        true
    }

    /// `byo-input` says what there is.
    pub fn update(&mut self, command: Command) {
        match command {
            Command::Upsert { id, props, .. } => self.methods = Some((id.to_string(), props)),
            Command::Destroy { .. } => self.methods = None,
            _ => {}
        }
    }
}
