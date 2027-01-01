//! Which symbols point to where lines go to or come from, and are turned around where lines begin at the right. Those of clocks,
//! of playing something and of things that look the same everywhere stay. So do arrows that are about a place on the
//! screen or on a map.

/// Without what some have at the end, such as `.fill` and `.circle`
const SYMBOLS: &[&str] = &[
    "arrow.backward",
    "arrow.forward",
    "arrow.left",
    "arrow.left.to.line",
    "arrow.right",
    "arrow.right.to.line",
    "arrow.up.forward.app",
    "arrow.uturn.backward",
    "arrow.uturn.forward",
    "arrow.uturn.left",
    "arrow.uturn.right",
    "arrowshape.turn.up.backward",
    "arrowshape.turn.up.backward.2",
    "arrowshape.turn.up.forward",
    "arrowshape.turn.up.left",
    "arrowshape.turn.up.left.2",
    "arrowshape.turn.up.right",
    "checklist",
    "chevron.backward",
    "chevron.backward.2",
    "chevron.forward",
    "chevron.forward.2",
    "chevron.left",
    "chevron.left.2",
    "chevron.right",
    "chevron.right.2",
    "decrease.indent",
    "delete.backward",
    "delete.left",
    "delete.right",
    "increase.indent",
    "list.bullet",
    "list.bullet.indent",
    "list.bullet.rectangle",
    "list.dash",
    "paperplane",
    "rectangle.portrait.and.arrow.forward",
    "rectangle.portrait.and.arrow.right",
    "rectangle.split.2x1",
    "sidebar.leading",
    "sidebar.left",
    "sidebar.right",
    "sidebar.trailing",
    "speaker",
    "speaker.slash",
    "speaker.wave.1",
    "speaker.wave.2",
    "speaker.wave.3",
    "text.badge.checkmark",
];

/// The same in themes of icons for Linux
const NAMES: &[&str] = &[
    "audio-volume-high",
    "audio-volume-low",
    "audio-volume-medium",
    "audio-volume-muted",
    "document-send",
    "edit-clear-locationbar",
    "edit-redo",
    "edit-undo",
    "format-indent-less",
    "format-indent-more",
    "format-list-unordered",
    "go-first",
    "go-last",
    "go-next",
    "go-previous",
    "mail-forward",
    "mail-reply-all",
    "mail-reply-sender",
    "mail-send",
    "pan-end",
    "pan-start",
    "sidebar-show",
    "sidebar-show-right",
    "system-log-out",
    "view-list",
    "view-list-bullet",
    "view-list-tree",
];

/// Whether a symbol is turned around where lines begin at the right
pub fn is(name: &str) -> bool {
    if let Some(name) = name.strip_prefix("sf:") {
        let plain = name.trim_end_matches(".fill").trim_end_matches(".circle");
        return SYMBOLS.contains(&plain);
    }
    let name = name.strip_prefix("fd:").unwrap_or(name);
    NAMES.contains(&name.trim_end_matches("-symbolic"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn those_that_point_somewhere() {
        for name in [
            "sf:chevron.left",
            "sf:chevron.right.circle.fill",
            "fd:go-next-symbolic",
            "sf:paperplane.fill",
        ] {
            assert!(is(name), "{name}");
        }
        for name in [
            "sf:clock.arrow.circlepath",
            "sf:play.fill",
            "sf:checkmark",
            "sf:arrow.left.arrow.right",
            "app:byo-notes",
            "fd:media-skip-forward",
            "sf:questionmark.circle",
        ] {
            assert!(!is(name), "{name}");
        }
        assert!(SYMBOLS.is_sorted() && NAMES.is_sorted());
    }
}
