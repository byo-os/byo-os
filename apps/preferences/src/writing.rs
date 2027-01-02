//! “Writing Tools”: who rewrites and translates text, and who may get it for that. `byo-assistant` does the work.

use std::collections::BTreeMap;

use byo::{Command, Prop};
use byo_kit::find::simplify;
use byo_kit::out::{SharedOut, options, val};
use byo_kit::page::{Page, flag_if};
use byo_kit::props::get;
use byo_kit::{formats, language};
use byo_kit::{tr, trc};

use crate::parts::{button, card, card_with_note, row, select, wide_row, with_own};
use crate::undo::Value;

pub const NAME: &str = "writing";
pub const OBSERVED: &str = "writing-tools";

/// Keys, and what they are by default, as in `byo-assistant`
const KEYS: [(&str, &str); 6] = [
    ("provider", "off"),
    ("model", ""),
    ("effort", ""),
    ("address", ""),
    ("allowed", ""),
    (
        "languages",
        "English\nSpanish\nFrench\nGerman\nItalian\nPortuguese\nSimplified Chinese\nJapanese\nKorean",
    ),
];

/// Those that can be added: their codes, and what the setting has, which is always in English
const LANGUAGES: [(&str, &str); 33] = [
    ("ar", "Arabic"),
    ("bn", "Bengali"),
    ("bg", "Bulgarian"),
    ("ca", "Catalan"),
    ("hr", "Croatian"),
    ("cs", "Czech"),
    ("da", "Danish"),
    ("nl", "Dutch"),
    ("en", "English"),
    ("fi", "Finnish"),
    ("fr", "French"),
    ("de", "German"),
    ("el", "Greek"),
    ("he", "Hebrew"),
    ("hi", "Hindi"),
    ("hu", "Hungarian"),
    ("id", "Indonesian"),
    ("it", "Italian"),
    ("ja", "Japanese"),
    ("ko", "Korean"),
    ("mn", "Mongolian"),
    ("no", "Norwegian"),
    ("pl", "Polish"),
    ("pt", "Portuguese"),
    ("ro", "Romanian"),
    ("ru", "Russian"),
    ("zh-Hans", "Simplified Chinese"),
    ("es", "Spanish"),
    ("sv", "Swedish"),
    ("zh-Hant", "Traditional Chinese"),
    ("tr", "Turkish"),
    ("uk", "Ukrainian"),
    ("vi", "Vietnamese"),
];

/// The value of a menu for something that isn't set
const AUTO: &str = "auto";

struct Provider {
    id: String,
    label: String,
    note: String,
}

struct Model {
    id: String,
    label: String,
    efforts: Vec<String>,
}

enum Models {
    /// Nobody has said yet which there are.
    Unknown,
    /// An agent has to start first, so that can take a while.
    Asked,
    /// Someone has to agree first, as the agent has to be started for it.
    NotAllowed,
    Failed(String),
    There(Vec<Model>),
}

pub struct Writing {
    /// The object of `byo-assistant`, if it runs
    place: Option<String>,
    values: BTreeMap<&'static str, String>,
    /// `None` until it has answered
    providers: Option<Vec<Provider>>,
    models: Models,
    next: u64,
    /// The last request for models. Older ones don't count.
    asked: u64,
    /// Someone changes the languages in the menu.
    edits_languages: bool,
}

impl Default for Writing {
    fn default() -> Self {
        Self {
            place: None,
            values: KEYS
                .into_iter()
                .map(|(key, value)| (key, value.to_owned()))
                .collect(),
            providers: None,
            models: Models::Unknown,
            next: 0,
            asked: 0,
            edits_languages: false,
        }
    }
}

/// How much an agent thinks. They can have others, too.
fn effort_label(effort: &str) -> String {
    match effort {
        "minimal" => trc!("effort", "Minimal").to_owned(),
        "low" => trc!("effort", "Low").to_owned(),
        "medium" => trc!("effort", "Medium").to_owned(),
        "high" => trc!("effort", "High").to_owned(),
        "max" => trc!("effort", "Max").to_owned(),
        other => formats::capital(other),
    }
}

/// What to call a language in the setting, which has it in English
fn language_label(name: &str) -> String {
    let found = LANGUAGES.iter().find(|(_, known)| *known == name);
    found.map_or_else(|| name.to_owned(), |(code, _)| language::shown(code))
}

fn is_list(key: &str) -> bool {
    matches!(key, "allowed" | "languages")
}

impl Writing {
    pub fn start(&self, out: &SharedOut) {
        out.batch(|em| {
            em.observe(OBSERVED)?;
            for (key, default) in KEYS {
                let props = [
                    val("domain", OBSERVED),
                    val("key", key),
                    val("default", default),
                ];
                em.upsert("setting", &format!("write-{key}"), &props)?;
            }
            Ok(())
        });
    }

    pub fn is_there(&self) -> bool {
        self.place.is_some()
    }

    #[cfg(test)]
    pub fn values_for_tests(&self) -> [&str; 2] {
        [self.get("provider"), self.get("model")]
    }

    fn get(&self, key: &str) -> &str {
        self.values.get(key).map_or("", String::as_str)
    }

    /// The IDs of the settings, and what they are now, without what people have allowed
    pub fn values(&self) -> Vec<(String, Value)> {
        let keys = KEYS.iter().filter(|(key, _)| *key != "allowed");
        let all = keys.map(|(key, _)| {
            let kind = if is_list(key) { "list" } else { "string" };
            (format!("write-{key}"), Value::of_kind(self.get(key), kind))
        });
        all.collect()
    }

    fn set(&mut self, key: &'static str, value: String, out: &SharedOut) {
        let kind = if is_list(key) { "list" } else { "string" };
        let props = [val("value", &*value), val("type", kind)];
        self.values.insert(key, value);
        out.batch(|em| em.message("set", &format!("write-{key}"), &props));
    }

    fn ask(&mut self, kind: &str, props: &[Prop], out: &SharedOut) {
        if let Some(place) = &self.place {
            self.next += 1;
            out.batch(|em| em.request(kind, self.next, place, props));
        }
    }

    /// The page is shown. Only now does it look for what there is.
    pub fn enter(&mut self, out: &SharedOut) {
        self.ask("providers", &[], out);
        self.ask_for_models(out);
    }

    fn ask_for_models(&mut self, out: &SharedOut) {
        self.models = Models::Unknown;
        let provider = self.get("provider").to_owned();
        if provider != "off" {
            self.ask("models", &[val("provider", provider)], out);
            self.asked = self.next;
            if self.place.is_some() {
                self.models = Models::Asked;
            }
        }
    }

    pub fn answer(&mut self, kind: &str, seq: u64, props: &[Prop], out: &SharedOut) {
        let list = |name: &str| -> Vec<String> {
            let lines = get(props, name).unwrap_or_default().split('\n');
            lines.map(str::to_owned).collect()
        };
        let error = get(props, "error");
        match kind {
            "providers" if error.is_none() => {
                let all = list("ids")
                    .into_iter()
                    .zip(list("labels"))
                    .zip(list("notes"));
                let all = all.filter(|((id, _), _)| !id.is_empty());
                let all = all.map(|((id, label), note)| Provider { id, label, note });
                self.providers = Some(all.collect());
            }
            "models" if seq == self.asked => {
                self.models = match error {
                    Some("not-allowed") => Models::NotAllowed,
                    Some("not-found") => Models::Unknown,
                    Some(why) => Models::Failed(why.to_owned()),
                    None => {
                        let all = list("ids")
                            .into_iter()
                            .zip(list("labels"))
                            .zip(list("efforts"));
                        let all = all.filter(|((id, _), _)| !id.is_empty());
                        let all = all.map(|((id, label), efforts)| Model {
                            id,
                            label,
                            efforts: efforts.split_whitespace().map(str::to_owned).collect(),
                        });
                        Models::There(all.collect())
                    }
                };
            }
            // Someone has agreed. If the setting has said so already, it is asked.
            "allow" if error.is_none() && matches!(self.models, Models::NotAllowed) => {
                self.ask_for_models(out);
            }
            _ => {}
        }
    }

    fn provider(&self) -> Option<&Provider> {
        let all = self.providers.as_deref().unwrap_or_default();
        all.iter().find(|p| p.id == self.get("provider"))
    }

    /// What to call someone who may get text
    fn name_of(&self, id: &str) -> String {
        if let Some(id) = id.strip_prefix("pictures:") {
            return tr!("{name}: images", name = self.name_of(id));
        }
        if id == "ollama-cloud" {
            return tr!("Ollama Cloud").to_owned();
        }
        let all = self.providers.as_deref().unwrap_or_default();
        if let Some(provider) = all.iter().find(|p| p.id == id) {
            return provider.label.clone();
        }
        let start = ["server:", "agent:", "engine:"]
            .iter()
            .find_map(|s| id.strip_prefix(s));
        start.unwrap_or(id).to_owned()
    }

    pub fn draw(&self, page: &mut Page) {
        let provider = self.get("provider");
        let all = self.providers.as_deref().unwrap_or_default();
        let has_local = all.iter().any(|p| p.id.starts_with("engine:"));
        let note = match self.providers.is_some() && !has_local {
            true => {
                tr!(
                    "To use models on this computer, install and open an app such as Ollama (ollama.com) \
                 or LM Studio (lmstudio.ai)."
                )
            }
            false => {
                tr!(
                    "Proofread, rewrite, summarize and translate text from the shortcut menu of a text field"
                )
            }
        };
        card_with_note("writing-who", "", note, page, |page| {
            let mut options = options(&[("off", tr!("Off")), ("-", "")]);
            for p in all {
                options += &format!("\n{}={}", p.id, p.label);
            }
            options += &format!("\n-\nserver={}", tr!("Server Address"));
            let options = with_own(&options, provider, || self.name_of(provider));
            let note = match (provider, self.provider()) {
                (_, Some(provider)) => provider.note.as_str(),
                ("server", _) => tr!("Any server with an API like that of OpenAI"),
                _ => "",
            };
            row("writing-provider-r", tr!("Provider"), note, page, |page| {
                select("writing-provider", &options, provider, page);
            });
            if provider == "server" {
                wide_row("writing-address-r", tr!("Address"), "", page, |page| {
                    let props = [
                        val("value", self.get("address")),
                        val("placeholder", "http://localhost:8080"),
                        val("purpose", "url"),
                        val("events", "change"),
                        val("class", "w-full @md:w-[260px]"),
                    ];
                    page.put("text-field", "writing-address", &props);
                });
            }
            if provider != "off" {
                self.draw_models(page);
            }
        });
        self.draw_allowed(page);
        if provider != "off" {
            self.draw_languages(page);
        }
    }

    fn draw_models(&self, page: &mut Page) {
        let chosen = self.get("model");
        let note = match &self.models {
            Models::Failed(why) => why.as_str(),
            Models::Asked => tr!("Looking for models…"),
            Models::There(all) if all.is_empty() => {
                tr!("This provider lists no models. Enter the name of one.")
            }
            Models::NotAllowed => {
                tr!("To choose a model, allow this provider to receive text first")
            }
            _ => "",
        };
        let empty = Vec::new();
        let all = match &self.models {
            Models::There(all) => all,
            _ => &empty,
        };
        row("writing-model-r", trc!("AI", "Model"), note, page, |page| {
            if matches!(self.models, Models::NotAllowed) {
                return button("writing-allow", tr!("Allow…"), "default", page);
            }
            if matches!(self.models, Models::Asked) {
                let small = [val("size", "sm"), val("class", "flex-none")];
                page.put("spinner", "writing-model-wait", &small);
            }
            let mut options = options(&[(AUTO, tr!("Automatic"))]);
            for model in all {
                // The first one is where the value ends.
                if !model.id.contains('=') {
                    options += &format!("\n{}={}", model.id, model.label);
                }
            }
            // Providers don't list all that they have, so one can also enter a name.
            let mut props = vec![
                val("options", options),
                val("value", chosen),
                val("placeholder", tr!("Automatic")),
                val("aria-label", trc!("AI", "Model")),
                val("spelling", "off"),
                val("events", "change"),
                val("class", "w-60"),
            ];
            flag_if(&mut props, "disabled", matches!(self.models, Models::Asked));
            page.put("combo-box", "writing-model", &props);
        });
        // Those of the first one, if someone has left it to us
        let model = all.iter().find(|m| m.id == chosen);
        let model = model.or(all.first().filter(|_| chosen.is_empty()));
        let efforts = model.map(|m| m.efforts.as_slice()).unwrap_or_default();
        if efforts.is_empty() {
            return;
        }
        let note = tr!("Higher levels take longer and are rarely better for short texts");
        // Translators: How long a language model thinks before it answers
        row("writing-effort-r", tr!("Effort"), note, page, |page| {
            let mut options = options(&[(AUTO, tr!("Lowest"))]);
            for effort in efforts {
                let label = effort_label(effort);
                options += &format!("\n{effort}={label}");
            }
            let effort = self.get("effort");
            let value = if effort.is_empty() { AUTO } else { effort };
            let options = with_own(&options, value, || value.to_owned());
            select("writing-effort", &options, value, page);
        });
    }

    fn draw_allowed(&self, page: &mut Page) {
        let mut all = self.get("allowed").lines().enumerate().peekable();
        if all.peek().is_none() {
            return;
        }
        let note = tr!("Text is only sent when you choose a writing tool");
        card_with_note(
            "writing-may",
            tr!("Allowed to receive text"),
            note,
            page,
            |page| {
                for (i, id) in all {
                    row(
                        &format!("writing-may-{i}-r"),
                        &self.name_of(id),
                        "",
                        page,
                        |page| {
                            remove(&format!("writing-forget-{i}"), page);
                        },
                    );
                }
            },
        );
    }

    fn draw_languages(&self, page: &mut Page) {
        card("writing-languages", "", page, |page| {
            let own: Vec<_> = self.get("languages").lines().collect();
            let labels: Vec<_> = own.iter().map(|name| language_label(name)).collect();
            let note = match self.edits_languages {
                true => String::new(),
                // All, or the first two and how many more there are
                false => formats::names(&labels, if labels.len() > 3 { 2 } else { 3 }),
            };
            let title = tr!("Languages in Translate menu");
            row("writing-languages-r", title, &note, page, |page| {
                let label = if self.edits_languages {
                    tr!("Done")
                } else {
                    tr!("Edit…")
                };
                button("writing-languages-edit", label, "default", page);
            });
            if !self.edits_languages {
                return;
            }
            for (i, language) in labels.iter().enumerate() {
                let id = format!("writing-language-{i}-r");
                row(&id, language, "", page, |page| {
                    remove(&format!("writing-drop-{i}"), page);
                });
            }
            let others = LANGUAGES.iter().filter(|(_, name)| !own.contains(name));
            let mut others: Vec<_> = others.map(|(c, name)| (language::shown(c), name)).collect();
            others.sort_by_cached_key(|(label, _)| simplify(label));
            let others: Vec<_> = others
                .iter()
                .map(|(l, name)| format!("{name}={l}"))
                .collect();
            row("writing-add-r", tr!("Add language"), "", page, |page| {
                select("writing-add", &others.join("\n"), "", page);
            });
        });
    }

    fn drop_line(&mut self, key: &'static str, at: &str, out: &SharedOut) {
        let at: Option<usize> = at.parse().ok();
        let lines = self.get(key).lines().enumerate();
        let left: Vec<_> = lines
            .filter(|(i, _)| Some(*i) != at)
            .map(|(_, l)| l)
            .collect();
        let left = left.join("\n");
        self.set(key, left, out);
    }

    /// Returns whether it was about this.
    pub fn event(&mut self, kind: &str, id: &str, props: &[Prop], out: &SharedOut) -> bool {
        let value = get(props, "value").unwrap_or_default();
        let chosen = if value == AUTO { "" } else { value };
        if let ("change", Some(key)) = (kind, id.strip_prefix("write-")) {
            let Some((key, _)) = KEYS.iter().find(|(k, _)| *k == key) else {
                return false;
            };
            let old = self.values.insert(*key, value.to_owned());
            if *key == "provider" && old.as_deref() != Some(value) && self.providers.is_some() {
                self.ask_for_models(out);
            }
            // Someone has agreed elsewhere, such as when they have used the tools.
            let is_waiting = matches!(self.models, Models::NotAllowed);
            if *key == "allowed" && is_waiting && old.as_deref() != Some(value) {
                self.ask_for_models(out);
            }
            return true;
        }
        match (kind, id) {
            ("change", "writing-provider") if !value.is_empty() => {
                self.set("provider", value.to_owned(), out);
                // Those of another one mean nothing.
                self.set("model", String::new(), out);
                self.set("effort", String::new(), out);
                self.ask_for_models(out);
            }
            ("change", "writing-address") => {
                self.set("address", value.trim().to_owned(), out);
                self.ask_for_models(out);
            }
            ("change", "writing-model") => {
                self.set("model", chosen.trim().to_owned(), out);
                self.set("effort", String::new(), out);
            }
            ("change", "writing-effort") => self.set("effort", chosen.to_owned(), out),
            ("change", "writing-add") if !value.is_empty() => {
                let mut all: Vec<_> = self.get("languages").lines().collect();
                if !all.contains(&value) {
                    all.push(value);
                }
                let all = all.join("\n");
                self.set("languages", all, out);
            }
            ("press", "writing-allow") => {
                let mut wish = vec![val("provider", self.get("provider"))];
                wish.extend(get(props, "seat").map(|s| val("seat", s)));
                self.ask("allow", &wish, out);
            }
            ("press", "writing-languages-edit") => self.edits_languages = !self.edits_languages,
            ("press", id) => {
                if let Some(at) = id.strip_prefix("writing-forget-") {
                    self.drop_line("allowed", at, out);
                    self.ask_for_models(out);
                } else if let Some(at) = id.strip_prefix("writing-drop-") {
                    self.drop_line("languages", at, out);
                } else {
                    return false;
                }
            }
            _ => return false,
        }
        true
    }

    /// `byo-assistant` is there, or gone.
    pub fn update(&mut self, command: Command) {
        match command {
            Command::Upsert { id, .. } => self.place = Some(id.to_string()),
            Command::Destroy { .. } => {
                self.place = None;
                self.providers = None;
                self.models = Models::Unknown;
            }
            _ => {}
        }
    }
}

fn remove(id: &str, page: &mut Page) {
    let props = [
        val("label", tr!("Remove")),
        val("sign", "close"),
        val("size", "sm"),
        val("variant", "ghost"),
    ];
    page.put("button", id, &props);
}
