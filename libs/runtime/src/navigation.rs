//! Shared projection of navigation-view state. Width changes are local to the host.
use byo::{
    Command,
    tree::{ObjectState, PropValue},
};

/// The same as in the controls daemon, see `services/controls/CONTROLS.md`
pub const SPLIT_WIDTH: i32 = 672;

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

/// Distance in logical pixels from the leading edge where Back can begin.
pub const BACK_EDGE: f64 = 24.0;
pub const SLIDE_MS: u32 = 220;

/// Hosts keep the live preview locally. No BYO event is sent until release.
#[derive(Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Drag {
    Pending,
    Reject,
    Preview,
    Commit,
}

pub fn back_drag(width: f64, dx: f64, dy: f64) -> Drag {
    if !width.is_finite() || width <= 0. || !dx.is_finite() || !dy.is_finite() {
        return Drag::Reject;
    }
    if dx.abs().max(dy.abs()) < 8. {
        Drag::Pending
    } else if dx <= dy.abs() {
        Drag::Reject
    } else if dx >= (width / 3.).clamp(48., 160.) {
        Drag::Commit
    } else {
        Drag::Preview
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn back_requires_deliberate_horizontal_movement() {
        assert_eq!(back_drag(360., 4., 3.), Drag::Pending);
        assert_eq!(back_drag(360., -80., 1.), Drag::Reject);
        assert_eq!(back_drag(360., 55., 75.), Drag::Reject);
        assert_eq!(back_drag(360., 119., 0.), Drag::Preview);
        assert_eq!(back_drag(360., 120., 14.), Drag::Commit);
        assert_eq!(back_drag(100., 40., 1.), Drag::Preview);
        assert_eq!(back_drag(1200., 161., 1.), Drag::Commit);
        assert_eq!(back_drag(0., 180., 0.), Drag::Reject);
    }
}
