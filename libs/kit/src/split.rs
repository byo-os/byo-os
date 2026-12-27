//! A window with a sidebar next to the rest, which people can close and make wider. See “Navigation” in
//! `services/controls/CONTROLS.md`. If there is only space for one, the rest slides over the sidebar, and the app gets
//! `!back` for `split` if someone swipes it away.

use std::cell::Cell;

use byo::Prop;

use crate::out::{flag, val};
use crate::page::{Page, Part};

/// The object that both are in
const SPLIT: &str = "split";

/// What there is space for
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Panes {
    Both,
    Sidebar,
    Rest,
}

impl Panes {
    /// Whether there is something at the side of what someone looks at
    pub fn of(has_side: bool, has_rest: bool) -> Self {
        match (has_side, has_rest) {
            (true, true) => Self::Both,
            (true, false) => Self::Sidebar,
            _ => Self::Rest,
        }
    }
}

/// The view `side`, and what is next to it. `app_id` is what the width is remembered as, which is `width` until
/// someone changes it.
pub fn split<I>(
    page: &mut Page<I>,
    app_id: &str,
    width: u32,
    side: impl FnOnce(&mut Page<I>),
    rest: impl FnOnce(&mut Page<I>),
) {
    draw(page, app_id, width, side_class(Panes::Both), side, rest);
}

/// The same for what is below a toolbar, which has the upper corners of the window
pub fn split_below<I>(
    page: &mut Page<I>,
    app_id: &str,
    width: u32,
    side: impl FnOnce(&mut Page<I>),
    rest: impl FnOnce(&mut Page<I>),
) {
    draw(page, app_id, width, class_below(Panes::Both), side, rest);
}

fn draw<I>(
    page: &mut Page<I>,
    app_id: &str,
    width: u32,
    class: &'static str,
    side: impl FnOnce(&mut Page<I>),
    rest: impl FnOnce(&mut Page<I>),
) {
    SAID.set(Some((Panes::Both, class)));
    let props = [
        val("name", app_id),
        val("sidebar-width", width.to_string()),
        val("panes", "both"),
        flag("collapsible"),
        val("class", "w-full h-full"),
    ];
    page.put_with("navigation-view", SPLIT, &props, |page| {
        page.slot("sidebar", |page| {
            page.view("side", class, side);
        });
        rest(page);
    });
}

fn side_class(panes: Panes) -> &'static str {
    match panes {
        Panes::Both => "w-full h-full flex-col bg-raised rounded-l-concentric",
        _ => "w-full h-full flex-col bg-raised rounded-concentric",
    }
}

fn class_below(panes: Panes) -> &'static str {
    match panes {
        Panes::Both => "w-full h-full flex-col bg-raised rounded-bl-concentric",
        _ => "w-full h-full flex-col bg-raised rounded-b-concentric",
    }
}

/// Say what there is space for now.
pub fn show<I>(page: &mut Page<I>, panes: Panes) {
    patch(page, panes, side_class(panes));
}

/// The same after `split_below`
pub fn show_below<I>(page: &mut Page<I>, panes: Panes) {
    patch(page, panes, class_below(panes));
}

thread_local! {
    /// What was said last, as apps draw everything whenever something changes
    static SAID: Cell<Option<(Panes, &'static str)>> = const { Cell::new(None) };
}

fn patch<I>(page: &mut Page<I>, panes: Panes, class: &'static str) {
    if SAID.replace(Some((panes, class))) == Some((panes, class)) {
        return;
    }
    show_in(page, SPLIT, panes);
    page.patch("view", "side", &[val("class", class)]);
}

/// The same for another `navigation-view`, such as one in the rest for three steps
pub fn show_in<I>(page: &mut Page<I>, id: &str, panes: Panes) {
    let name = match panes {
        Panes::Both => "both",
        Panes::Sidebar => "sidebar",
        Panes::Rest => "content",
    };
    page.patch("navigation-view", id, &[val("panes", name)]);
}

/// Whether people can go back from the rest to the sidebar now, if there is only space for one: with a swipe,
/// a key and so on. It is `("split", "back")` for the app, which should do the same as its button.
pub fn allow_back<I>(page: &mut Page<I>, can: bool) {
    let can = val("can-go-back", can.to_string());
    page.patch("navigation-view", SPLIT, &[can]);
}

/// What is in a toolbar, with the button at the start that closes the sidebar and opens it. It works without the
/// app, and is of no use while there is only one of the two.
pub fn with_toggle(mut bar: Vec<Part>, panes: Panes) -> Vec<Part> {
    if panes == Panes::Both {
        bar.insert(0, toggle(SPLIT));
    }
    bar
}

/// The button for a `navigation-view` that is called `id`
pub fn toggle(id: &str) -> Part {
    let props: [Prop; 5] = [
        val("name", "sidebar"),
        val("label", "Sidebar"),
        val("icon", "sf:sidebar.left fd:sidebar-show"),
        val("toggles", id),
        flag("always"),
    ];
    Part::new("button", "toggle-side", |id, page| {
        page.put("button", id, &props);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_and_one() {
        let mut page = Page::new(());
        split(
            &mut page,
            "org.a",
            200,
            |_| (),
            |p| p.view("right", "", |_| ()),
        );
        show(&mut page, Panes::of(false, true));
        let out = String::from_utf8(page.commands).unwrap();
        assert!(out.contains("+navigation-view split name=org.a sidebar-width=200 panes=both"));
        assert!(out.find("::sidebar") < out.find("+view right"));
        assert!(out.contains("@navigation-view split panes=content"));
    }
}
