//! What is asked in a sheet, such as for the new value of a key.

use byo_kit::alert::Alert;
use byo_kit::dialog::{Actions, Dialog};
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, flag_if};
use byo_kit::{tr, tr_now};
use toml_edit::Value;

use crate::domain::{Path, show_path};
use crate::known;
use crate::tree::Domains;
use crate::value::{KINDS, Kind, Shape, based};

/// What a sheet is about
pub enum About {
    Warning,
    NewDomain,
    /// A key in this table, or in the domain itself
    NewKey(Path),
    Edit(Path),
    Rename(Path),
    /// The text of a file
    Import(String),
}

/// A value that someone is changing
pub struct Field {
    /// For the ID, as a text field with another text is another one
    pub number: u64,
    /// What it was
    value: Value,
    shape: Shape,
    /// What the text field got, and what is in it now
    given: String,
    pub text: String,
}

pub struct Sheet {
    pub about: About,
    pub domain: String,
    /// The same for that with the name
    pub given: String,
    pub name: String,
    pub field: Option<Field>,
    pub mistake: Option<String>,
}

impl Field {
    pub fn new(number: u64, value: &Value) -> Self {
        let shape = Shape::of(value);
        let text = shape.show(value);
        Self {
            number,
            value: value.clone(),
            shape,
            given: text.clone(),
            text,
        }
    }

    /// The same with another text
    pub fn with(self, number: u64, text: String) -> Self {
        Self {
            number,
            given: text.clone(),
            text,
            ..self
        }
    }

    /// What someone meant with what they have typed
    pub fn read(&self) -> Result<Value, String> {
        match self.shape {
            Shape::Table => Ok(self.value.clone()),
            shape => shape.read(&self.text),
        }
    }

    pub fn kind(&self) -> Kind {
        Kind::of(&self.value)
    }

    /// Whether someone has typed something
    pub fn is_changed(&self) -> bool {
        self.shape != Shape::Table && self.text != self.shape.show(&self.value)
    }

    /// What there is to type into
    pub fn has_text(&self) -> bool {
        !matches!(self.shape, Shape::Table | Shape::Switch)
    }
}

impl Sheet {
    pub fn has_name(&self) -> bool {
        !matches!(self.about, About::Warning | About::Edit(_))
    }

    /// The type and ID of its object
    pub fn object(&self) -> (&'static str, &'static str) {
        match self.about {
            About::Warning | About::NewDomain | About::Rename(_) => ("alert", "question"),
            _ => ("app-window", "sheet"),
        }
    }

    pub fn is_alert(&self) -> bool {
        self.object().0 == "alert"
    }

    /// Whether Enter adds what is imported to what is there, instead of replacing that
    pub fn adds(&self, domains: &Domains) -> bool {
        matches!(self.about, About::Import(_)) && self.is_there(domains)
    }

    fn is_there(&self, domains: &Domains) -> bool {
        let own = domains.get(self.name.trim());
        own.is_some_and(|d| d.own.is_some())
    }

    /// The path of what is changed
    pub fn path(&self) -> Option<&Path> {
        match &self.about {
            About::Edit(path) => Some(path),
            _ => None,
        }
    }

    /// Where someone types first
    pub fn focus(&self) -> String {
        match &self.field {
            _ if self.has_name() => "sheet-name".to_owned(),
            Some(field) if field.has_text() => format!("edit-{}", field.number),
            _ => "sheet-body".to_owned(),
        }
    }

    fn title(&self) -> &'static str {
        match self.about {
            // Translators: A key is the name of a setting in a file
            About::NewKey(_) => tr!("New Key"),
            About::Edit(_) => tr!("Edit"),
            // Translators: The verb, such as on a button
            _ => tr!("Import"),
        }
    }

    fn width(&self) -> &'static str {
        match self.field {
            Some(_) => "440",
            None => "360",
        }
    }

    /// A question with one field at most. If something is wrong with that, it is put again.
    fn alert(&self, page: &mut Page) {
        let (title, text, ok) = self.words(false);
        let lines = [Some(text.as_str()), self.mistake.as_deref()];
        let lines = lines.into_iter().flatten().filter(|l| !l.is_empty());
        let alert = Alert::new(&title).text(&lines.collect::<Vec<_>>().join("\n"));
        let alert = match self.about {
            About::Warning => alert,
            // Translators: All settings of one app, not an internet domain
            About::NewDomain => alert.field(&self.given, tr!("Domain")).cancel(),
            _ => alert.field(&self.given, tr!("Name")).cancel(),
        };
        alert.button("ok", ok).parent("w").put("question", page);
    }

    pub fn window(&self, page: &mut Page) {
        if self.is_alert() {
            return self.alert(page);
        }
        let window = [
            val("title", self.title()),
            val("parent", "w"),
            val("width", self.width()),
            flag("fit-height"),
            flag("sheet"),
            flag("modal"),
        ];
        page.put_with("app-window", "sheet", &window, |page| {
            let body = byo_kit::page::sheet("keydown");
            page.put_with("view", "sheet-body", &body, |_| ());
        });
    }

    /// What is in it
    pub fn rows(&self, domains: &Domains) -> Vec<Part> {
        let is_there = self.is_there(domains);
        let (title, text, ok) = self.words(is_there);
        let mut all = Vec::new();
        if !text.is_empty() {
            all.push(Part::new("text", "sheet-text", |id, page| {
                page.text(id, &text, "text-sm text-fg-muted");
            }));
        }
        if self.has_name() {
            all.push(Part::new("text-field", "sheet-name", |id, page| {
                let hint = match self.about {
                    // Translators: All settings of one app, not an internet domain
                    About::Import(_) => tr!("Domain"),
                    _ => tr!("Name"),
                };
                let props = [
                    val("value", &*self.given),
                    val("placeholder", hint),
                    val("spelling", "off"),
                    val("events", "input,change"),
                    val("class", "w-full"),
                ];
                page.put("text-field", id, &props);
            }));
        }
        if let Some(field) = &self.field {
            all.push(field.types());
            all.push(self.value(field));
        }
        if let Some(mistake) = &self.mistake {
            all.push(Part::new("text", "sheet-mistake", |id, page| {
                page.text(id, mistake, "text-xs text-danger");
            }));
        }
        let actions = Actions::new().cancel("do-cancel", tr!("Cancel"));
        let actions = match self.adds(domains) {
            true => actions.danger("do-ok", ok).confirm("do-add", tr!("Add")),
            false => actions.confirm("do-ok", ok),
        };
        vec![Dialog::new("sheet-dialog", &title, actions).part(all)]
    }

    /// The title, a text below it, and what the button says
    fn words(&self, is_there: bool) -> (String, String, &'static str) {
        let kind = self.field.as_ref().map_or(Kind::Text, Field::kind);
        let place = |path: &[String]| {
            let names = std::iter::once(&self.domain).chain(path);
            names.map(String::as_str).collect::<Vec<_>>().join(" › ")
        };
        match &self.about {
            About::Warning => (
                tr!("Changing settings here can cause problems").to_owned(),
                tr!("Config Editor shows all settings of all apps, including those that aren’t meant to be changed by hand. If an app stops working, undo the change or remove the key.").to_owned(),
                tr!("Continue"),
            ),
            About::NewDomain => (
                tr!("New domain").to_owned(),
                tr!("Domains are usually named after the ID of an app, such as org.example.Notes. The domain is saved when you add its first key.").to_owned(),
                tr!("Create"),
            ),
            About::NewKey(table) => (
                match kind {
                    Kind::Text => tr!("New text"),
                    Kind::Number => tr!("New number"),
                    Kind::Switch => tr!("New boolean"),
                    Kind::Date => tr!("New date"),
                    Kind::List => tr!("New list"),
                    Kind::Table => tr!("New table"),
                }
                .to_owned(),
                // Translators: {place} is a domain and the tables in it, such as “dock › edge”
                tr!("In {place}", place = place(table)),
                tr!("Create"),
            ),
            About::Edit(path) => (
                match kind {
                    Kind::Text => tr!("Edit text"),
                    Kind::Number => tr!("Edit number"),
                    Kind::Switch => tr!("Edit boolean"),
                    Kind::Date => tr!("Edit date"),
                    Kind::List => tr!("Edit list"),
                    Kind::Table => tr!("Edit table"),
                }
                .to_owned(),
                place(path),
                tr!("Save"),
            ),
            About::Rename(path) => (
                tr!(
                    "Rename “{name}”",
                    name = path.last().map_or("", String::as_str)
                ),
                String::new(),
                tr!("Rename"),
            ),
            About::Import(_) => (
                tr!("Import settings").to_owned(),
                match is_there {
                    true => tr!("This domain already has settings. You can replace all of them, or add only the keys from the file.").to_owned(),
                    false => tr!("Choose the domain that the settings are for.").to_owned(),
                },
                // Translators: The verb, such as on a button
                if is_there { tr!("Replace") } else { tr!("Import") },
            ),
        }
    }

    /// What changes the value, and what makes sense for it
    fn value(&self, field: &Field) -> Part {
        let path = self.path().filter(|p| p.len() == 1);
        let known = path.and_then(|p| known::find(&self.domain, &p[0]));
        let options = known.map_or(&[][..], |k| k.options);
        Part::new("view", "sheet-value", |id, page| {
            page.view(id, "w-full flex-col gap-2", |page| {
                page.view("sheet-line", "w-full flex-row items-start gap-2", |page| {
                    field.draw(page);
                    if field.shape == Shape::Text && !options.is_empty() {
                        let label =
                            |o: &&'static str| (*o, if o.is_empty() { tr!("None") } else { *o });
                        let all: Vec<_> = options.iter().map(label).collect();
                        let now = options.iter().find(|o| **o == field.text);
                        let id = format!("pick-{}", field.number);
                        select(&id, &all, now.copied(), "w-36 shrink-0", page);
                    }
                });
                if let Some(known) = known {
                    page.text("sheet-about", known.about(), "text-xs text-fg-muted");
                }
            });
        })
    }
}

impl Field {
    /// The type, and for whole numbers how they are written
    fn types(&self) -> Part {
        Part::new("view", "sheet-types", |id, page| {
            let class = "w-full flex-row items-center justify-between gap-2";
            page.view(id, class, |page| {
                let kinds = KINDS.map(|(_, name, label)| (name, tr_now!(label)));
                let id = format!("kind-{}", self.number);
                select(&id, &kinds, Some(self.kind().name()), "w-32 shrink-0", page);
                if self.shape == Shape::Number {
                    let is_hex = self.text.trim().to_lowercase().starts_with("0x");
                    let mut props = vec![
                        val(
                            "options",
                            format!("dec={}\nhex={}", tr!("Decimal"), tr!("Hexadecimal")),
                        ),
                        val("value", if is_hex { "hex" } else { "dec" }),
                    ];
                    let can = based(&self.text, true).is_some();
                    flag_if(&mut props, "disabled", !can);
                    page.put("segmented", &format!("base-{}", self.number), &props);
                }
            });
        })
    }

    fn draw(&self, page: &mut Page) {
        let id = format!("edit-{}", self.number);
        let hint = match self.shape {
            Shape::Table => {
                let text = tr!("To edit the contents of a table, open it in the list.");
                return page.text("sheet-hint", text, "text-sm text-fg-muted flex-1 min-w-0");
            }
            Shape::Switch => {
                let is_on = self.text == "true";
                let props = [
                    val("label", if is_on { tr!("Yes") } else { tr!("No") }),
                    val("checked", is_on.to_string()),
                    val("class", "flex-1"),
                ];
                return page.put("switch", &id, &props);
            }
            Shape::Text => "",
            Shape::Number => tr!("12 or 1.5"),
            Shape::Date => tr!("2026-12-24, 2026-12-24 18:00 or 18:00"),
            Shape::Texts | Shape::Scalars => tr!("One item per line"),
            Shape::Raw => tr!("[ … ], in TOML format"),
        };
        let mut props = vec![
            val("value", &*self.given),
            val("placeholder", hint),
            val("spelling", "off"),
            val("events", "input,change"),
        ];
        let class = match self.shape {
            Shape::Text => {
                props.extend([
                    val("rows", "1"),
                    flag("multiline"),
                    flag("grow"),
                    flag("submit"),
                ]);
                "flex-1 min-w-0 max-h-16"
            }
            shape if shape.has_lines() => {
                props.extend([val("rows", "5"), flag("multiline")]);
                "flex-1 min-w-0"
            }
            _ => "flex-1 min-w-0",
        };
        props.push(val("class", class));
        page.put("text-field", &id, &props);
    }
}

fn select(id: &str, options: &[(&str, &str)], value: Option<&str>, class: &str, page: &mut Page) {
    // A line for each, and what is before the first = is the value.
    let options: Vec<String> = options.iter().map(|(v, l)| format!("{v}={l}")).collect();
    let mut props = vec![val("options", options.join("\n")), val("class", class)];
    match value {
        Some(value) => props.push(val("value", value)),
        None => props.extend([val("value", ""), val("placeholder", tr!("Choose…"))]),
    }
    page.put("select", id, &props);
}

/// What was typed for a value, to have it again after a crash
pub fn draft(sheet: &Sheet) -> Option<[byo::Prop; 4]> {
    let field = sheet.field.as_ref().filter(|f| f.is_changed())?;
    Some([
        val("domain", &*sheet.domain),
        val("key", show_path(sheet.path()?)),
        val("kind", field.kind().name()),
        val("text", &*field.text),
    ])
}
