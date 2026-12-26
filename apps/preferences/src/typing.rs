//! Which languages someone types, on the page “Keyboard”: the domain `input`, which `byo-input` reads.

use byo::{Command, Prop};
use byo_kit::out::{SharedOut, val};
use byo_kit::page::{Page, flag_if};
use byo_kit::props::{get, has};

use crate::{card, line, row};

/// Keys, what they are by default, and what they mean for whom
const OPTIONS: [(&str, bool, &str, &str, &str); 6] = [
    (
        "predictions",
        true,
        "japanese",
        "Suggest words",
        "While one still types them, in Japanese",
    ),
    (
        "wide-space",
        true,
        "japanese",
        "Full-width spaces",
        "Between Japanese words. With Shift, they are as usual",
    ),
    (
        "shift-switches",
        true,
        "chinese",
        "Shift changes to English",
        "If it is pressed alone while one types Chinese",
    ),
    (
        "wide-punctuation",
        true,
        "chinese",
        "Chinese punctuation",
        "，。？ instead of ,.?",
    ),
    (
        "similar-sounds",
        false,
        "chinese",
        "Similar sounds are the same",
        "Such as z and zh, or n and ng, in Pinyin",
    ),
    (
        "learn",
        true,
        "",
        "Remember what is chosen",
        "It comes first the next time",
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

    pub fn draw(&self, page: &mut Page) {
        if self.methods.is_none() {
            return;
        }
        card("input", "Languages", page, |page| {
            for (i, source) in self.sources.iter().enumerate() {
                let found = self.available().find(|(id, _)| id == source);
                let name = found.map_or(source.as_str(), |(_, name)| name);
                let note = match i {
                    0 if self.sources.len() > 1 => {
                        "⌃Space changes to the last one, ⌃⌥Space to the next"
                    }
                    _ => "",
                };
                row(&format!("source-{source}"), name, note, page, |page| {
                    let buttons = [
                        ("up", "↑", i > 0),
                        ("down", "↓", i + 1 < self.sources.len()),
                        ("remove", "Remove", self.sources.len() > 1),
                    ];
                    page.view(
                        &format!("source-{source}-do"),
                        "flex flex-row gap-1",
                        |page| {
                            for (what, label, is_usable) in buttons {
                                let mut props = vec![
                                    val("label", label),
                                    val("size", "sm"),
                                    val("variant", "ghost"),
                                ];
                                flag_if(&mut props, "disabled", !is_usable);
                                page.put("button", &format!("source-{what}-{source}"), &props);
                            }
                        },
                    );
                });
                line(&format!("source-{source}-line"), page);
            }
            let others = self
                .available()
                .filter(|(id, _)| !self.sources.iter().any(|s| s == id));
            let others: Vec<_> = others.map(|(id, name)| format!("{id}={name}")).collect();
            row("source-add-r", "Add a language", "", page, |page| {
                let props = [
                    val("options", others.join("\n")),
                    val("value", ""),
                    val("placeholder", "Choose…"),
                    val("class", "w-[180px]"),
                    val("events", "change"),
                ];
                page.put("select", "source-add", &props);
            });
            let missing = self.method("missing");
            if !missing.is_empty() {
                line("input-line", page);
                let is_busy = self
                    .methods
                    .as_ref()
                    .is_some_and(|(_, m)| has(m, "fetching"));
                let trouble = self.method("trouble");
                let note = match trouble {
                    "" => format!("Without them, nothing is converted: {missing}"),
                    trouble => trouble.to_owned(),
                };
                row("input-words", "Dictionaries", &note, page, |page| {
                    let mut props = vec![val("label", "Download"), val("size", "sm")];
                    flag_if(&mut props, "disabled", is_busy);
                    page.put("button", "input-fetch", &props);
                });
            }
        });
        let options = OPTIONS
            .iter()
            .zip(self.options)
            .filter(|((_, _, language, ..), _)| self.sources.iter().any(|s| is_for(s, language)));
        let mut options = options.peekable();
        if options.peek().is_none() {
            return;
        }
        card("input-options", "Japanese and Chinese", page, |page| {
            for ((key, _, _, label, note), is_on) in options {
                row(&format!("typing-{key}-r"), label, note, page, |page| {
                    let props = [val("checked", is_on.to_string()), val("events", "change")];
                    page.put("switch", &format!("typing-{key}"), &props);
                });
                line(&format!("typing-{key}-line"), page);
            }
            row("typing-forget-r", "What was chosen", "", page, |page| {
                let props = [val("label", "Forget"), val("size", "sm")];
                page.put("button", "input-forget", &props);
            });
        });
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
            ("press", "input-fetch" | "input-forget") => {
                if let Some((object, _)) = &self.methods {
                    let what = id.trim_start_matches("input-");
                    out.batch(|em| em.message(what, object, &[]));
                }
            }
            ("press", _) => {
                let Some((what, source)) = id
                    .strip_prefix("source-")
                    .and_then(|rest| rest.split_once('-'))
                else {
                    return false;
                };
                let Some(at) = self.sources.iter().position(|s| s == source) else {
                    return true;
                };
                match what {
                    "up" if at > 0 => self.sources.swap(at, at - 1),
                    "down" if at + 1 < self.sources.len() => self.sources.swap(at, at + 1),
                    "remove" if self.sources.len() > 1 => drop(self.sources.remove(at)),
                    _ => return true,
                }
                self.set_sources(out);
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
