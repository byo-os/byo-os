//! Shared projection of navigation-view state. Width changes are local to the host.
use byo::{
    Command,
    tree::{ObjectState, PropValue},
};

pub const SPLIT_WIDTH: i32 = 640;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Navigation {
    pub sidebar: bool,
    pub content: bool,
    pub back: bool,
}

impl Navigation {
    pub fn for_view(node: &ObjectState, wide: bool) -> Self {
        let prop = |key: &str| match node.props.get(key) {
            Some(PropValue::Str(s)) => s.as_str(),
            _ => "",
        };
        let first_content = prop("first") == "content";
        let (sidebar, content) = match prop("panes") {
            "both" => (true, true),
            "content" => (false, true),
            "sidebar" => (true, false),
            _ if wide => (true, true),
            _ => {
                let content = match prop("showing") {
                    "content" => true,
                    "sidebar" => false,
                    _ => first_content,
                };
                (!content, content)
            }
        };
        let back = sidebar != content
            && content != first_content
            && !matches!(prop("can-go-back"), "false" | "0");
        Self {
            sidebar,
            content,
            back,
        }
    }
}

// ObjectTree uses a flat namespace. A slash cannot occur in a BYO slot name.
pub fn sidebar_id(parent: &str) -> String {
    format!("/slot/{parent}/sidebar")
}

pub(crate) fn scope_slots(commands: &[Command]) -> std::borrow::Cow<'_, [Command]> {
    if !commands
        .iter()
        .any(|c| matches!(c, Command::Push { slot: Some(_) }))
    {
        return commands.into();
    }
    let mut scoped = commands.to_vec();
    let mut stack = Vec::new();
    let mut last = String::new();
    for cmd in &mut scoped {
        match cmd {
            Command::Upsert { id, .. } | Command::Patch { id, .. } => last = id.to_string(),
            Command::Push { slot } => {
                if let Some(name) = slot {
                    let parent = stack.last().unwrap_or(&last);
                    last = format!("/slot/{parent}/{name}");
                    *name = last.clone().into();
                }
                stack.push(last.clone());
            }
            Command::Pop => last = stack.pop().unwrap_or_default(),
            _ => {}
        }
    }
    scoped.into()
}
