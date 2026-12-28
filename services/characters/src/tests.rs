use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;

struct Test {
    characters: Characters,
    take: Box<dyn Fn() -> String>,
    now: Instant,
}

fn start() -> Test {
    let (out, take) = test_out();
    let characters = Characters::new(out, "characters".to_owned(), Used::default(), None);
    characters.start();
    Test {
        characters,
        take: Box::new(take),
        now: Instant::now(),
    }
}

impl Test {
    fn send(&mut self, payload: &str) -> String {
        for command in parse(payload).unwrap() {
            self.characters.command(command, self.now);
        }
        (self.take)()
    }

    fn wait(&mut self, time: Duration) -> String {
        self.now += time;
        self.characters.wait(self.now);
        (self.take)()
    }

    /// Press the shortcut in a field, and say where the caret is.
    fn open(&mut self) -> String {
        self.send("!activate 0 pick seat=c:s");
        self.send("!focus 0 k1-ime target=text:n_-f-root purpose=text seat=c:s");
        self.send(".text-context 1 before=a selected='' after='' caret=text:n_-f-t0 caret-index=1");
        self.send(".measure 2 x=100 y=100 width=1 height=20")
    }

    fn key(&mut self, key: &str) -> String {
        self.send(&format!("!keydown 0 k1-panel key={key} seat=c:s"))
    }
}

#[track_caller]
fn has(out: &str, part: &str) {
    assert!(out.contains(part), "no {part:?} in {out}");
}

#[track_caller]
fn lacks(out: &str, part: &str) {
    assert!(!out.contains(part), "{part:?} in {out}");
}

#[test]
fn it_says_what_it_does() {
    let (out, take) = test_out();
    Characters::new(out, "characters".to_owned(), Used::default(), None).start();
    let out = take();
    has(&out, "#claim character-view");
    has(&out, "+characters characters version=0");
    has(&out, "+shortcut pick keys=\"Ctrl+Meta+Space Meta+Period\"");
    // Nobody has to hand over keys to it now.
    lacks(&out, "+ime");
    let mut t = start();
    t.send("");
    let out = t.send("+key-bindings settings:keys style=mac");
    has(&out, "keys=Ctrl+Meta+Space");
    lacks(&out, "Period");
}

#[test]
fn a_view_of_a_category() {
    let mut t = start();
    let props = "category=block-2190 size=40 class=\"flex-1 px-3\"";
    let out = t.send(&format!("?expand 3 app:x kind=character-view {props}"));
    has(&out, ".expand 3 {");
    has(
        &out,
        "+grid-view v1-grid count=112 item-width=40 item-height=40",
    );
    has(&out, "class=\"w-full flex-1 min-h-0 px-3\"");
    has(&out, "+list-item v1-i0 index=0");
    has(&out, "content=→");
    has(
        &out,
        "!navigate 0 app:x category=block-2190 name=Arrows count=112",
    );
    lacks(&out, "!select");

    let out = t.send("!select 0 v1-grid selected=2 current=2 seat=c:s");
    has(
        &out,
        "!select 0 app:x code=2192 text=→ name=\"Rightwards arrow\"",
    );
    has(&out, "handled=true");
    has(
        &t.send("!open 0 v1-grid index=3"),
        "!open 0 app:x code=2193 text=↓",
    );

    // Only what can be seen
    let out = t.send("!range 0 v1-grid first=100 last=111");
    has(&out, "-list-item v1-i0");
    lacks(&out, "-list-item v1-i100");
    lacks(&out, "+list-item");
    let out = t.send("!range 1 v1-grid first=0 last=111");
    has(&out, "@grid-view v1-grid {");
    has(&out, "+list-item v1-i99 index=99");
    lacks(&out, "+list-item v1-i100");

    let out = t.send("?expand 4 app:x kind=character-view category=block-2190 text=euro");
    has(&out, "content=€");
    has(
        &out,
        "!navigate 1 app:x category=block-2190 name=Arrows count=",
    );
    has(&out, "found");
    has(&out, "!select 1 app:x code=20AC text=€");
    has(&out, ".select v1-grid selected=0");
    // Nothing new
    let out = t.send("?expand 5 app:x kind=character-view category=block-2190 text=euro");
    lacks(&out, "!navigate");

    let out = t.send(".reveal app:x code=1F600");
    has(&out, "!navigate 2 app:x category=emoji-smileys");
    has(&out, "text=😀");
    // Also if the app has said so before
    let out = t.send(".navigate app:x category=block-2190");
    has(
        &out,
        "!navigate 3 app:x category=block-2190 name=Arrows count=112",
    );
    has(&out, ".reveal v1-grid index=0");
    has(&t.send(".focus app:x seat=c:s"), ".focus v1-grid seat=c:s");
    t.send("-character-view app:x");
    assert!(t.characters.views.is_empty() && t.characters.numbers.is_empty());
}

#[test]
fn cells_that_change_leave_nothing_behind() {
    let mut t = start();
    t.send("?expand 0 app:x kind=character-view category=block-0000");
    let out = t.send(".reveal app:x code=2192");
    // The first ones had a frame, as they can't be seen themselves.
    has(&out, "-list-item v1-i0");
    has(&out, "+list-item v1-i0 index=0");
    lacks(&out, "-list-item v1-i65");
    has(&out, "+list-item v1-i65");
}

#[test]
fn copying_and_dragging() {
    let mut t = start();
    t.send("?expand 0 app:x kind=character-view category=block-2190");
    t.send("!select 0 v1-grid selected=2 seat=c:s");
    let out = t.send("!keydown 0 v1-root key=c mod-meta target=x seat=c:s");
    has(
        &out,
        "+clipboard copy2 types=\"text/plain;charset=utf-8,text/plain\" seat=c:s",
    );
    has(
        &t.send("?paste 7 characters:copy2 type=text/plain"),
        ".paste 7 type=text/plain text=→",
    );
    has(
        &t.send("?paste 8 characters:copy2 type='image/*'"),
        "no-such-type",
    );
    assert_eq!(t.characters.used.recent, ["→"]);
    // Its own doesn't count.
    assert_eq!(
        t.send("+clipboard characters:copy2 seat=c:s types=text/plain"),
        ""
    );
    assert_eq!(
        t.send("+clipboard app:c seat=c:s types=text/plain primary"),
        ""
    );
    has(
        &t.send("+clipboard app:c seat=c:s types=text/plain"),
        "-clipboard copy2",
    );

    let out = t.send(".copy characters:characters text='&rarr;' of=→ seat=c:s");
    has(&out, "+clipboard copy3");
    has(
        &t.send("?paste 9 characters:copy3 type=text/plain"),
        "text=&rarr;",
    );

    let out = t.send("!dragstart 0 v1-grid index=3 seat=c:s");
    has(&out, "+drag drag4");
    has(
        &t.send("?paste 10 characters:drag4 type=text/plain"),
        "text=↓",
    );
    lacks(&t.send("!dragend 0 drag4 action=copy"), "-drag");
    has(
        &t.send(".dropped characters:drag4 action=copy"),
        "-drag drag4",
    );
}

#[test]
fn sharing_is_for_apps_that_want_it() {
    let mut t = start();
    t.send("?expand 0 app:z kind=character-view category=arrows can-share");
    let out = t.send("!pointerdown 0 v1-c0 button=2 client-x=5 client-y=6 seat=c:s");
    has(&out, "+menu-item v1-do-share label=Share…");
    let out = t.send("!activate 0 v1-do-share seat=c:s");
    has(&out, "!share 0 app:z text=");
}

#[test]
fn the_menu_of_a_character() {
    let mut t = start();
    t.send("?expand 0 app:x kind=character-view category=emoji-people");
    let press = "!pointerdown 0 v1-c0 button=2 client-x=5 client-y=6 seat=c:s";
    let out = t.send(press);
    has(&out, "+popup v1-menu x=5 y=6 seat=c:s");
    has(&out, "Add to Favorites");
    has(
        &out,
        "+menu-item v1-do-tone0 label=Yellow type=radio checked",
    );
    has(&out, "handled=true");
    let out = t.send("!activate 0 v1-do-tone3 seat=c:s !close 0 v1-menu reason=done");
    has(&out, "-popup v1-menu");
    has(&out, "content=👋🏽");
    has(&out, "@characters characters version=1");
    let out = t.send("!activate 0 v1-do-favor seat=c:s");
    has(&out, "version=2");
    assert_eq!(t.characters.used.favorites, ["👋🏽"]);
    let out = t.send(press);
    has(&out, "Remove from Favorites");
    lacks(&out, "Share…");
    // The first button is for the grid.
    has(&t.send("!pointerdown 0 v1-c0 button=0"), "handled=false");

    // Those who look at them see it at once.
    t.send("?expand 1 app:y kind=character-view category=favorites");
    let out = t.send(".favor characters:characters text=→");
    has(&out, "@grid-view v2-grid count=2");
    let out = t.send(".favor characters:characters text=→ off");
    has(&out, "@grid-view v2-grid count=1");
    has(&out, "-list-item v2-i1");
}

#[test]
fn questions() {
    let mut t = start();
    let out = t.send("?categories 0 characters:characters");
    has(
        &out,
        ".categories 0 ids=\"recent\\nfavorites\\nemoji-smileys",
    );
    has(&out, "Math");
    let out = t.send("?character 1 characters:characters text=→");
    has(&out, "name=\"Rightwards arrow\"");
    let out = t.send("?character 2 characters:characters code=D800");
    has(&out, "points=U+D800");
    has(
        &t.send("?character 3 characters:characters text=ab"),
        "error=not-found",
    );
    has(&t.send("?what 4 characters:characters"), "error=unhandled");
    has(&t.send("!ping 5 _"), "!ack ping 5 handled=true");
}

#[test]
fn it_appears_where_someone_types() {
    let mut t = start();
    has(&t.send("!activate 0 pick seat=c:s"), "+ime k1-ime seat=c:s");
    let out = t.send("!focus 0 k1-ime target=text:n_-f-root purpose=text seat=c:s");
    has(&out, "?text-context 1 text:n_-f-root seat=c:s");
    let out = t.send(".text-context 1 before='' caret=text:n_-f-t0 caret-index=4");
    has(&out, "?measure 2 text:n_-f-t0 index=4");
    let out = t.send(".measure 2 x=100 y=100 width=1 height=20");
    has(
        &out,
        "+floating-panel k1 title=Characters width=424 height=380 anchor=\"100 100 1 20\" transient",
    );
    has(&out, ".focus k1-find seat=c:s");
    // Its own field has the focus then, which isn't what gets the text.
    t.send("!focus 1 k1-ime target=text:characters_-k1-find-root seat=c:s");
    has(&t.send("!keydown 0 k1-ime key=a text=a"), "handled=false");

    let out = t.send("!input 0 k1-find value=euro seat=c:s");
    has(&out, "content=€");
    has(&out, "@text k1-name content=\"Euro sign\"");
    has(&t.key("ArrowRight"), ".select k1-v-grid selected=1");
    t.key("ArrowLeft");
    let out = t.send("!keydown 0 k1-panel key=Enter mod-shift seat=c:s");
    has(&out, ".text text:n_-f-root text=€ seat=c:s");
    lacks(&out, "-floating-panel k1");
    let out = t.key("Enter");
    has(&out, ".text text:n_-f-root text=€ seat=c:s");
    has(&out, "-floating-panel k1");
    has(&out, "-ime k1-ime");
    assert_eq!(t.characters.used.recent, ["€"]);
}

#[test]
fn one_click_is_enough_for_a_keyboard() {
    let mut t = start();
    let out = t.send("?expand 0 app:x kind=character-view category=block-2190 picks");
    has(&out, "events=\"pointerdown,click,pointerenter\"");
    let out = t.send("!click 0 v1-c2 seat=c:s");
    has(&out, "!open 0 app:x");
    has(&out, "text=→");
    assert_eq!(t.characters.used.recent, ["→"]);
}

#[test]
fn the_menu_edit_opens_it() {
    let mut t = start();
    let pick = ".pick characters:characters seat=c:s";
    has(&t.send(pick), "+ime k1-ime seat=c:s");
    has(&t.send(pick), "-ime k1-ime");
}

#[test]
fn it_closes_when_nobody_wants_it() {
    let mut t = start();
    t.open();
    has(&t.key("Escape"), "-floating-panel k1");
    for close in [
        "!close 0 K",
        "!activate 1 pick seat=c:s",
        "!blur 0 K-ime target=text:n_-f-root seat=c:s",
    ] {
        t.send("!activate 0 pick seat=c:s");
        let number = t.characters.pickers[0].number;
        t.send(&format!("!focus 0 k{number}-ime target=text:n_-f-root"));
        t.wait(picker::PATIENCE);
        assert!(t.characters.pickers[0].is_open);
        let out = t.send(&close.replace('K', &format!("k{number}")));
        has(&out, &format!("-floating-panel k{number}"));
        assert!(t.characters.pickers.is_empty());
    }
}

#[test]
fn not_for_passwords() {
    let mut t = start();
    // The compositor says nothing about those, but others may.
    t.send("!activate 0 pick seat=c:s");
    let out = t.send("!focus 0 k1-ime target=x:f purpose=password seat=c:s");
    lacks(&out, "?text-context");
    assert_eq!(t.wait(Duration::from_millis(100)), "");
    let out = t.wait(picker::PATIENCE);
    has(&out, "-ime k1-ime");
    lacks(&out, "+view");
}

#[test]
fn where_nobody_knows_the_caret() {
    let mut t = start();
    t.send("!activate 0 pick seat=c:s !focus 0 k1-ime target=term:t seat=c:s");
    let out = t.send(".text-context 1 error=unhandled");
    has(&out, "?measure 2 term:t");
    let out = t.send(".measure 2 x=200 y=0 width=600 height=700");
    // 40 px above the end of it
    has(&out, "anchor=\"200 660 600 0\"");
}

#[test]
fn it_follows_the_caret() {
    let mut t = start();
    t.open();
    let out = t.wait(Duration::from_secs(1));
    has(&out, "?text-context 3 text:n_-f-root");
    t.send(".text-context 3 caret=text:n_-f-t1 caret-index=0");
    let out = t.send(".measure 4 x=90 y=124 width=1 height=20");
    has(&out, "@floating-panel k1 anchor=\"90 124 1 20\"");
    // Nobody answers, so it isn't asked again.
    has(&t.wait(Duration::from_secs(1)), "?text-context 5");
    assert_eq!(t.wait(Duration::from_secs(1)), "");
}

#[test]
fn one_that_was_moved_stays() {
    let mut t = start();
    t.open();
    t.send("!moved 0 k1");
    // It doesn't follow the caret any more.
    assert_eq!(t.wait(Duration::from_secs(1)), "");
    let out = t.send("!blur 0 k1-ime target=text:n_-f-root seat=c:s");
    lacks(&out, "-floating-panel");
    // The next field gets the characters. Its own field isn't one of those.
    t.send("!focus 1 k1-ime target=text:n_-g-root seat=c:s");
    t.send("!focus 2 k1-ime target=text:characters_-k1-find-root seat=c:s");
    has(&t.key("Enter"), ".text text:n_-g-root text=");
}

#[test]
fn categories_with_keys_and_clicks() {
    let mut t = start();
    t.open();
    let out = t.key("Tab");
    has(&out, "@button k1-kind-emoji-people selected");
    has(&out, "@button k1-kind-emoji-smileys ~selected");
    has(&out, "content=👋");
    t.send("!input 0 k1-find value=euro seat=c:s");
    let out = t.send("!press 0 k1-kind-symbols seat=c:s");
    has(&out, "@text-field k1-find value=\"\"");
    has(&out, "content=★");
    // The answer to that changes nothing.
    lacks(&t.send("!input 1 k1-find value='' seat=c:s"), "@grid-view");
    has(
        &t.send("!pointerenter 0 k1-v-c0 seat=c:s"),
        "Leftwards arrow",
    );
    t.send("!select 0 k1-v-grid selected=2 seat=c:s");
    let out = t.send("!click 0 k1-v-c2 seat=c:s");
    has(&out, ".text text:n_-f-root text=↑");
    has(&out, "-floating-panel k1");
}

#[test]
fn the_app_knows_more() {
    let mut t = start();
    t.open();
    let out = t.send("!press 0 k1-app seat=c:s from=\"1 2 30 40\"");
    has(&out, "-floating-panel k1");
    // The window comes out of the arrow, although that is gone.
    has(
        &out,
        "?launch 3 apps:byo-character-map seat=c:s from=\"1 2 30 40\" url=character:1F600",
    );
}
