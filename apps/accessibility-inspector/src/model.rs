//! What `byo-accessibility` says about windows. All names in it are from other programs.

use byo_kit::{plain, tr_later, tr_now};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Window {
    pub id: String,
    pub title: String,
    pub app: String,
    pub icon: String,
}

/// Something in a window
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Node {
    pub id: String,
    pub depth: usize,
    /// Such as `button`, always in English
    pub role: String,
    /// What that is called
    pub kind: String,
    pub name: String,
    pub value: String,
    pub state: Vec<String>,
    /// What the screen reader says
    pub said: String,
    /// Where the name is from
    pub from: String,
    pub problems: Vec<String>,
    pub props: Vec<String>,
}

/// What can be wrong: its name in `byo-accessibility`, what it is, and what to do about it
const PROBLEMS: [(&str, &str, &str); 8] = [
    (
        "no-name",
        tr_later!("No name"),
        tr_later!(
            "People only hear what kind of control it is. Write text in it, or add “aria-label”."
        ),
    ),
    (
        "no-description",
        tr_later!("Image without a description"),
        tr_later!(
            "Say what the image shows in “aria-label”. If it’s only decoration, add “aria-hidden”."
        ),
    ),
    (
        "only-sign",
        tr_later!("The name is only a symbol"),
        tr_later!(
            "The screen reader has no word for this symbol. Say what it does in “aria-label”."
        ),
    ),
    (
        "no-role",
        tr_later!("No role"),
        tr_later!(
            "It reacts to clicks or keys, so the screen reader has to guess what it is. Add a “role”."
        ),
    ),
    (
        "unknown-role",
        tr_later!("Unknown role"),
        tr_later!("The screen reader doesn’t know this role. Use one of ARIA."),
    ),
    (
        "no-state",
        tr_later!("No state"),
        tr_later!("People don’t hear whether it’s on. Add “aria-checked”, also if it’s off."),
    ),
    (
        "no-value",
        tr_later!("No value"),
        tr_later!("People don’t hear how it’s set. Add “aria-valuenow” or “aria-valuetext”."),
    ),
    (
        "skipped-level",
        tr_later!("Skipped heading level"),
        tr_later!(
            "The heading before it is more than one level higher, so it seems that something is missing."
        ),
    ),
];

/// What a problem is called, and what to do about it. `None` if this is older than what found it.
pub fn problem(name: &str) -> Option<(&'static str, &'static str)> {
    let found = PROBLEMS.iter().find(|(id, ..)| *id == name);
    found.map(|(_, title, help)| (tr_now!(title), tr_now!(help)))
}

fn text(value: &Value, name: &str, most: usize) -> String {
    plain::line(value[name].as_str().unwrap_or_default(), most)
}

fn list(value: &Value, name: &str) -> Vec<String> {
    let all = value[name].as_array().into_iter().flatten();
    all.filter_map(|v| Some(plain::line(v.as_str()?, 300)))
        .collect()
}

fn all(json: &str) -> Vec<Value> {
    match serde_json::from_str(json) {
        Ok(Value::Array(all)) => all,
        _ => Vec::new(),
    }
}

pub fn windows(json: &str) -> Vec<Window> {
    let of = |w: &Value| Window {
        id: text(w, "id", 300),
        title: text(w, "title", 200),
        app: text(w, "app", 100),
        icon: text(w, "icon", 200),
    };
    all(json).iter().map(of).collect()
}

pub fn nodes(json: &str) -> Vec<Node> {
    let of = |n: &Value| Node {
        id: text(n, "id", 300),
        depth: n["depth"].as_u64().unwrap_or(0).min(60) as usize,
        role: text(n, "role", 40),
        kind: text(n, "kind", 100),
        name: text(n, "name", 1000),
        value: text(n, "value", 1000),
        state: list(n, "state"),
        said: text(n, "said", 2000),
        from: text(n, "from", 20),
        // Those that this is too old for are left out, so that the numbers fit what is shown.
        problems: {
            let mut all = list(n, "problems");
            all.retain(|p| problem(p).is_some());
            all
        },
        props: list(n, "props"),
    };
    all(json).iter().map(of).collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    All,
    Problems,
    Controls,
    Headings,
    Images,
}

impl Filter {
    pub const ALL: [(Self, &'static str, &'static str); 5] = [
        (Self::All, "all", tr_later!("Everything")),
        (Self::Problems, "problems", tr_later!("Problems")),
        (Self::Controls, "controls", tr_later!("Controls")),
        (Self::Headings, "headings", tr_later!("Headings")),
        (Self::Images, "images", tr_later!("Images")),
    ];

    pub fn name(self) -> &'static str {
        Self::ALL.iter().find(|f| f.0 == self).map_or("", |f| f.1)
    }

    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.iter().find(|f| f.1 == name).map(|f| f.0)
    }

    pub fn has(self, node: &Node) -> bool {
        let is_other = |role: &str| {
            matches!(
                role,
                "text"
                    | "heading"
                    | "image"
                    | "list"
                    | "table"
                    | "toolbar"
                    | "tablist"
                    | "menu"
                    | "dialog"
                    | "alert"
                    | "landmark"
                    | "group"
                    | "window"
                    | "progress"
            )
        };
        match self {
            Self::All => true,
            Self::Problems => !node.problems.is_empty(),
            Self::Controls => !is_other(&node.role),
            Self::Headings => node.role == "heading",
            Self::Images => node.role == "image",
        }
    }
}
