//! A window with a sidebar next to the rest, which people can close and make wider. See “Navigation” in
//! `services/controls/CONTROLS.md`. If there is only space for one, the rest slides over the sidebar, and the app gets
//! `!back` for `split` if someone swipes it away.

use std::cell::{Cell, RefCell};

use byo::Prop;

use crate::out::{flag, val};
use crate::page::{END, Page, Part};
use crate::tr;

/// The object that both are in
const SPLIT: &str = "split";

/// The class of a view with the field to search in and so on, above the list of a sidebar. Themes can have a border around
/// that list, and this has the same without a color, so that both are equally wide inside.
pub const ABOVE_LIST: &str = "w-full flex-col shrink-0 px-sidebar gap-2 pb-2 skin-source-list border-y-0 \
     border-transparent bg-none bg-transparent edge-none flow-auto vertical-ui:w-auto vertical-ui:h-full \
     vertical-ui:border-0";

/// The class of a view above such a list if nothing else is there. It only is as high as the buttons of the window.
pub const ABOVE_ALL: &str = "w-full desktop:h-safe-top shrink-0 vertical-ui:hidden";

/// The class of a view with a heading or [`ABOVE_LIST`], and a list below it. If lines go from top to bottom, that is as high as the
/// list, and next to it.
pub const LIST_AREA: &str = "w-full h-full flex-col vertical-ui:flex-row";

/// The class of such a heading, in a list that is next to a sidebar
pub const LIST_HEAD: &str = "w-full h-11 px-3 shrink-0 flex-row items-center gap-2 flow-auto vertical-ui:w-11 \
     vertical-ui:h-full";

/// The same as [`LIST_AREA`] for a sidebar that isn't drawn with [`split_below`]
pub const SIDE_AREA: &str =
    "w-full h-full flex-col vertical-ui:flex-row skin-sidebar-back rounded-es-concentric";

/// The same for what is below the [`phone_bar`] of a sidebar, which is hidden on a computer
pub const SIDE_BELOW: &str =
    "w-full flex-1 min-h-0 flex-col vertical-ui:flex-row vertical-ui:desktop:pt-safe";

/// The row of that field. If nothing else follows, the space below the field is that of the row, without the padding.
const SEARCH: &str = "w-full shrink-0 flex-row items-center min-h-toolbar -mb-2";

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

/// Where someone is, for the address of a page and so on, see `platforms/ROUTES.md`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route<'a> {
    /// Such as `/notes/Work`, see [`crate::routes`]. The app gets `("split", "navigate")` for another one.
    At(&'a str),
    /// This one is only about the layout. Something else has the route.
    Private,
}

impl Route<'_> {
    fn prop(self) -> Prop {
        match self {
            Self::At(route) => val("route", route),
            Self::Private => flag("private"),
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
    draw(
        page,
        app_id,
        width,
        side_class(Panes::Both),
        None,
        side,
        rest,
    );
}

/// The same with a route
pub fn split_at<I>(
    page: &mut Page<I>,
    app_id: &str,
    width: u32,
    route: Route,
    side: impl FnOnce(&mut Page<I>),
    rest: impl FnOnce(&mut Page<I>),
) {
    let class = side_class(Panes::Both);
    draw(page, app_id, width, class, Some(route), side, rest);
}

/// The same for what is below a toolbar, which has the upper corners of the window
pub fn split_below<I>(
    page: &mut Page<I>,
    app_id: &str,
    width: u32,
    side: impl FnOnce(&mut Page<I>),
    rest: impl FnOnce(&mut Page<I>),
) {
    draw(
        page,
        app_id,
        width,
        class_below(Panes::Both),
        None,
        side,
        rest,
    );
}

/// The same with a route
pub fn split_below_at<I>(
    page: &mut Page<I>,
    app_id: &str,
    width: u32,
    route: Route,
    side: impl FnOnce(&mut Page<I>),
    rest: impl FnOnce(&mut Page<I>),
) {
    let class = class_below(Panes::Both);
    draw(page, app_id, width, class, Some(route), side, rest);
}

fn draw<I>(
    page: &mut Page<I>,
    app_id: &str,
    width: u32,
    class: &'static str,
    route: Option<Route>,
    side: impl FnOnce(&mut Page<I>),
    rest: impl FnOnce(&mut Page<I>),
) {
    SAID.set(Some((Panes::Both, class)));
    PLACE.set(match route {
        Some(Route::At(route)) => route.to_owned(),
        _ => String::new(),
    });
    let mut props = vec![
        val("name", app_id),
        val("sidebar-width", width.to_string()),
        val("panes", "both"),
        flag("collapsible"),
        val("class", "w-full h-full"),
    ];
    props.extend(route.map(Route::prop));
    page.put_with("navigation-view", SPLIT, &props, |page| {
        page.slot("sidebar", |page| {
            page.view("side", class, |page| {
                page.below_bar = None;
                side(page);
                let Some(at) = page.below_bar.take() else {
                    return;
                };
                // Everything after the bar is in a view of its own.
                let rest = page.commands.split_off(at);
                page.view("side-below", SIDE_BELOW, |_| ());
                page.commands.truncate(page.commands.len() - END.len());
                page.commands.extend(rest);
                page.commands.extend(END);
            });
        });
        rest(page);
    });
}

/// Where someone is now. Apps can say it whenever they draw, as it is only sent if it is another place than before.
pub fn go<I>(page: &mut Page<I>, route: &str) {
    if PLACE.with_borrow(|place| place == route) {
        return;
    }
    PLACE.set(route.to_owned());
    page.patch("navigation-view", SPLIT, &[val("route", route)]);
}

/// What the sidebar looks like.
///
/// This is for apps that make their `navigation-view` themselves. The view that fills it has this class,
/// which has to be patched if the panes change.
pub fn side_class(panes: Panes) -> &'static str {
    match panes {
        Panes::Both => "w-full h-full flex-col skin-sidebar-back rounded-s-concentric",
        _ => "w-full h-full flex-col skin-sidebar-back rounded-concentric",
    }
}

fn class_below(panes: Panes) -> &'static str {
    match panes {
        Panes::Both => "w-full h-full flex-col skin-sidebar-back rounded-es-concentric",
        _ => "w-full h-full flex-col skin-sidebar-back rounded-b-concentric",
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
    /// The same for the route
    static PLACE: RefCell<String> = const { RefCell::new(String::new()) };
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

/// The bar at the top of the sidebar on a phone, where that is the first page of an app: with its name, as the
/// window has no title there. `window` is the ID of the window. It is the first thing in the sidebar, and what follows
/// needs the space of the status bar only on others, with `desktop:h-safe-top` or so.
pub fn phone_bar<I>(page: &mut Page<I>, window: &str, title: &str) {
    phone_bar_with(page, window, title, |_| ());
}

/// The same with a button at its end, for what people do most there, such as beginning something new. Elsewhere, that is
/// in the toolbar, or below the field to search in if there is only space for the sidebar, with `phone:hidden`.
pub fn phone_bar_and<I>(page: &mut Page<I>, window: &str, title: &str, button: [&str; 3]) {
    phone_bar_with(page, window, title, |page| {
        let [id, icon, label] = button;
        let props = [val("name", id), val("label", label), val("icon", icon)];
        page.put("button", id, &props);
    });
}

fn phone_bar_with<I>(
    page: &mut Page<I>,
    window: &str,
    title: &str,
    more: impl FnOnce(&mut Page<I>),
) {
    let class = "desktop:hidden w-full h-safe-top-or-toolbar px-safe-top-or-toolbar shrink-0";
    let bar = [val("window", window), val("class", class)];
    page.put_with("toolbar", "side-bar", &bar, |page| {
        let item = [val("label", title), flag("flexible"), flag("always")];
        page.put_with("toolbar-item", "side-title", &item, |page| {
            let class = "w-full px-2 text-base font-semibold text-fg truncate";
            page.text("side-name", title, class);
        });
        more(page);
    });
    page.below_bar = Some(page.commands.len());
}

/// The field to search in, as the first thing above the list of a sidebar. It is in the middle of a row that is as high
/// as the toolbar next to it, so that the list starts where the content does. If the buttons of the window are there, the
/// row is below them. It goes into a view with [`ABOVE_LIST`].
pub fn search_row(field: Part) -> Part {
    // On a phone, the bar above it has that space.
    row(field, "desktop:pt-safe")
}

/// The same in a list between the sidebar and the content, where no buttons are
pub fn search_row_beside(field: Part) -> Part {
    row(field, "")
}

fn row(field: Part, space: &str) -> Part {
    // Apps make another field to empty it, and that needs another row.
    let id = format!("{}-row", field.id());
    Part::new("view", id.clone(), |_, page| {
        page.view(&id, format!("{SEARCH} {space}").trim_end(), |page| {
            let class = "w-full flex-row items-center py-sidebar";
            page.view(&format!("{id}-in"), class, |page| field.draw(page));
        });
    })
}

/// The button for a `navigation-view` that is called `id`
pub fn toggle(id: &str) -> Part {
    let props: [Prop; 5] = [
        val("name", "sidebar"),
        val("label", tr!("Sidebar")),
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
    fn a_field_above_a_list() {
        let field = |id: &str| {
            Part::new("text-field", id, |id, page| {
                page.put("text-field", id, &[]);
            })
        };
        let mut page = Page::new(());
        search_row(field("find-0")).draw(&mut page);
        search_row_beside(field("find-1")).draw(&mut page);
        let out = String::from_utf8(page.commands).unwrap();
        let (first, second) = out.split_once("+view find-1-row ").unwrap();
        assert!(first.contains("+view find-0-row class=\"w-full"), "{out}");
        assert!(first.contains("min-h-toolbar") && first.contains("desktop:pt-safe"));
        assert!(first.contains("+text-field find-0"));
        assert!(second.contains("min-h-toolbar") && !second.contains("pt-safe"));
    }

    #[test]
    fn what_is_below_the_bar_of_a_phone() {
        let mut page = Page::new(());
        let side = |page: &mut Page| {
            phone_bar(page, "w", "Help");
            page.view("side-top", ABOVE_LIST, |_| ());
            page.put("source-list", "list", &[]);
        };
        split(&mut page, "org.byo.Help", 200, side, |page| {
            page.view("right", "", |_| ());
        });
        let out = String::from_utf8(page.commands).unwrap();
        let (bar, below) = out.split_once("+view side-below ").unwrap();
        assert!(bar.contains("+toolbar side-bar "), "{out}");
        let (list, right) = below.split_once("+view right ").unwrap();
        assert!(
            list.contains("+view side-top ") && list.contains("+source-list list"),
            "{out}"
        );
        // Everything is closed again: the view, the sidebar and its slot.
        let level =
            |text: &str| text.matches('{').count() as i32 - text.matches('}').count() as i32;
        assert_eq!(level(&out), 0, "{out}");
        assert_eq!(level(bar) + level(list), 1, "{out}");
        assert!(right.ends_with('}'), "{out}");
    }

    #[test]
    fn a_phone_has_a_title_on_the_first_page() {
        let mut page = Page::new(());
        phone_bar(&mut page, "w", "Help");
        let out = String::from_utf8(page.commands).unwrap();
        assert!(
            out.contains("+toolbar side-bar window=w class=\"desktop:hidden"),
            "{out}"
        );
        assert!(
            out.contains("safe-top") && out.contains("content=Help"),
            "{out}"
        );
    }

    #[test]
    fn a_phone_has_a_button_next_to_the_title() {
        let mut page = Page::new(());
        phone_bar_and(&mut page, "w", "Chat", ["do-new", "sf:plus", "New"]);
        let out = String::from_utf8(page.commands).unwrap();
        let (_, after) = out.split_once("content=Chat").unwrap();
        assert!(after.contains("+button do-new"), "{out}");
    }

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
        assert!(!out.contains("route") && !out.contains("private"));
    }

    #[test]
    fn places_and_layout() {
        let nothing = |_: &mut Page| ();
        let mut page = Page::new(());
        let route = Route::At("/a/b");
        split_at(&mut page, "org.a", 200, route, nothing, nothing);
        go(&mut page, "/a/b");
        go(&mut page, "/c");
        go(&mut page, "/c");
        split_below_at(&mut page, "org.a", 200, Route::Private, nothing, nothing);
        let out = String::from_utf8(page.commands).unwrap();
        let (first, second) = out.split_once("@navigation-view split route=").unwrap();
        assert!(
            first.contains(" route=") && !first.contains("private"),
            "{out}"
        );
        assert!(second.contains(" private"), "{out}");
        assert!(!second.contains(" route="), "{out}");
    }
}
