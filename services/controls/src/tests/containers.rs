//! Toolbars, sidebars and what is in them, if a platform draws them

use super::*;

const SOME: &str = "+native-widgets host:w types=\"button toolbar button-group source-item\"";
const ALL: &str = "+native-widgets host:w types=\"button toolbar toolbar-title button-group bubble \
                   source-item source-list navigation-view tab-bar\"";

fn with(types: &str) -> Test {
    let mut t = Test::new();
    t.send(types);
    t
}

#[test]
fn a_toolbar() {
    let mut t = with(SOME);
    let out = t.send(BAR);
    has(&out, "+native app_-bar-root class=\"");
    has(&out, "widget=toolbar");
    has_not(&out, "skin-toolbar ");
    has(&out, "+view app_-bar-row");
    let out = t.send(
        "?expand 5 app:x kind=button in=app:bar icon=\"sf:trash fd:user-trash\" label=Delete tone=danger",
    );
    has(&out, "+native app_-x-root widget=button");
    has(&out, " toolbar");
    has(&out, "tone=danger");
    has(&out, ",resize\"");
    let out = t.send("?expand 6 controls:bar-more kind=button icon=x label=More at-end opens-menu");
    has(&out, "overflow");
}

#[test]
fn an_icon_that_the_platform_lacks() {
    let mut t = with(SOME);
    t.send(BAR);
    t.send("?expand 5 app:x kind=button in=app:bar icon=sf:star label=Star");
    let out = t.send("!no-icon 0 app_-x-root icon=sf:star size=22");
    has(&out, "!ack no-icon 0 handled=true");
    has(&out, "drawn-icon");
    has(&out, "+icon app_-x-pic-icon name=sf:star size=22");
    // It is still there later.
    let out = t.send("?expand 6 app:x kind=button in=app:bar icon=sf:heart label=Star");
    has(&out, "name=sf:heart size=22");
}

#[test]
fn a_bubble_needs_a_platform_that_has_them() {
    let bubble = "?expand 0 app:x kind=button variant=bubble label=More";
    has_not(&with(SOME).send(bubble), "+native");
    has(&with(ALL).send(bubble), "variant=bubble");
}

#[test]
fn a_bubble_with_an_icon_says_what_it_is_only_to_the_pointer() {
    let out = with(ALL).send("?expand 0 app:x kind=button variant=bubble icon=sf:swap label=Swap");
    has(&out, "tooltip=Swap");
    has(&out, "aria-label=Swap");
    has_not(&out, " label=Swap");
}

#[test]
fn rows_of_a_list() {
    let mut t = with("+native-widgets host:w types=\"button list-item\"");
    t.send("?expand 0 app:l kind=list-view count=3 item-height=20 selected=1");
    let out = t.send("?expand 1 app:i kind=list-item in=app:l index=1 class=px-2");
    has(&out, "+native app_-i-root widget=list-item selected class=");
    has(&out, "skin-list-selected-inside");
    has_not(&out, "skin-list-selected ");
    has(&t.send("!focus 0 app_-l-root"), "@native app_-i-root");
    let out = t.send("?expand 5 app:l kind=list-view count=3 item-height=20 selected=0");
    has(&out, "~selected");
    // What is in a grid is never that of the platform.
    t.send("?expand 2 app:g kind=grid-view count=3 item-height=20");
    let out = t.send("?expand 3 app:j kind=list-item in=app:g index=1");
    has(&out, "+view app_-j-root");
    // Another look
    t.send("-native-widgets host:w");
    let out = t.send("?expand 4 app:i kind=list-item in=app:l index=1");
    has(&out, "+view app_-i-root");
}

#[test]
fn rows_of_a_sidebar() {
    let list = "?expand 0 app:l kind=source-list selected=1";
    let row = "?expand 1 app:i kind=source-item in=app:l index=1 label=Inbox icon=sf:tray count=3";
    let mut t = with(SOME);
    has(&t.send(list), "+view app_-l-root");
    let out = t.send(row);
    has(&out, "+native app_-i-root");
    has(
        &out,
        "widget=source-item index=1 label=Inbox icon=sf:tray count=3",
    );
    has(&out, "slot=start");
    has(&out, "slot=label");
    has(&out, " selected");
    has_not(&out, "+text");
    has(
        &t.send("!no-icon 0 app_-i-root icon=sf:tray size=16"),
        "::start {\n+icon app_-i-icon name=sf:tray size=16",
    );

    let mut t = with(ALL);
    has(&t.send(list), "+native app_-l-root");
    t.send(row);
    let out = t.send("!select 0 app_-l-root index=0");
    has(&out, "!select 0 app:l");
}

#[test]
fn a_sidebar() {
    let mut t = with(ALL);
    let view = "kind=navigation-view showing=content collapsible";
    let out = t.send(&format!("?expand 0 app:n {view}"));
    has(&out, "+native app_-n-root");
    has(&out, "slot=sidebar");
    has(&out, "slot=content");
    has_not(&out, "-grip");
    has(&out, "shows=both");
    t.send("!resize 0 app_-n-root width=900 height=600");
    let out = t.send("!change 0 app_-n-root sidebar-width=300");
    has(&out, "sidebar-width=300");
    let out = t.send("!change 1 app_-n-root collapsed=true");
    has(&out, "!change 0 app:n collapsed=true");

    let out = t.send("!resize 1 app_-n-root width=390 height=600");
    has(&out, "shows=content");
    has(&out, "can-go-back");
    has(&t.send("!back 0 app_-n-root"), "!back 0 app:n");
}

#[test]
fn another_look_while_things_are_in_them() {
    let mut t = Test::new();
    t.send(BAR);
    let out = t.send(SOME);
    has(&out, "#unclaim toolbar");
    has(&out, "#claim toolbar");
    has_not(&t.send(SOME), "#claim");
}

/// Nothing of ours is before the buttons then, so they have to go to the end by themselves.
#[test]
fn buttons_after_a_title_of_the_platform() {
    let mut t = with(ALL);
    t.send("?expand 0 app:bar kind=toolbar window=w device=phone");
    t.send("?expand 1 app:x kind=button in=app:bar label=New icon=x device=phone");
    let out = t.send(
        "?expand 2 app:n kind=navigation-view toolbar=bar title=Lisbon showing=content device=phone
         !resize 0 app_-n-root width=390 height=700",
    );
    has(&out, "title=Lisbon");
    has(&out, "justify-end");
    let out = t.send("!resize 1 app_-n-root width=900 height=700");
    has(&out, "~title");
    has_not(&out, "justify-end");
}
