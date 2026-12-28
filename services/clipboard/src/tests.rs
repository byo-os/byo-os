use std::sync::mpsc::{Receiver, channel};

use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;
use crate::service::Input;

struct Test {
    service: Service,
    take: Box<dyn Fn() -> String>,
    pictures: Receiver<(u64, Vec<u8>)>,
    now: Instant,
    clock: i64,
    folder: std::path::PathBuf,
}

impl Test {
    fn new(name: &str) -> Self {
        let (out, take) = test_out();
        let (sender, pictures) = channel();
        let folder = format!("byo-clipboard-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(folder);
        let _ = std::fs::remove_dir_all(&folder);
        let service = Service::new(out, "clipboard".into(), folder.clone(), sender);
        service.start();
        let mut t = Self {
            service,
            take: Box::new(take),
            pictures,
            now: Instant::now(),
            clock: 1_000_000,
            folder,
        };
        for (key, value) in byo_clipboard::settings::KEYS {
            t.send(&format!("!change 0 set-{key} value=\"{value}\""));
        }
        t.send(
            "+application apps:org_notes name=Notes app-id=org.notes
             +application apps:keepassxc name=KeePassXC app-id=org.keepassxc.KeePassXC",
        );
        t.window("org.notes");
        t
    }

    fn window(&mut self, app_id: &str) {
        self.send(&format!(
            "+window-info w:info window=app:w app-id={app_id} active"
        ));
    }

    fn send(&mut self, text: &str) -> String {
        self.service.set_time(self.now, self.clock);
        self.service.input(Input::Commands(parse(text).unwrap()));
        (self.take)()
    }

    fn pass(&mut self, time: Duration) -> String {
        self.now += time;
        self.clock += time.as_secs() as i64;
        self.service.wait(self.now, self.clock);
        (self.take)()
    }

    /// Someone copies something, and says what it is when asked.
    fn copy(&mut self, id: &str, forms: &[(&str, &str)]) -> String {
        let types: Vec<_> = forms.iter().map(|f| f.0).collect();
        let types = types.join(",");
        let asked = self.send(&format!("+clipboard {id} seat=c:s types=\"{types}\""));
        let mut out = asked.clone();
        for part in asked.split("?paste ").skip(1) {
            let seq = part.split(' ').next().unwrap();
            let kind = part.split("type=").nth(1).unwrap();
            let kind = kind.split(['\n', ' ']).next().unwrap().trim_matches('"');
            let (_, data) = forms.iter().find(|f| f.0 == kind).unwrap();
            out += &self.send(&format!(".paste {seq} type={kind} {data}"));
        }
        out
    }

    /// Say what was copied to all who have asked in `out`.
    fn answer(&mut self, out: &str, text: &str) {
        for part in out.split("?paste ").skip(1) {
            let seq = part.split(' ').next().unwrap();
            self.send(&format!(".paste {seq} type=text/plain text={text}"));
        }
    }

    fn text(&mut self, id: &str, text: &str) -> String {
        self.copy(id, &[("text/plain", &format!("text=\"{text}\""))])
    }

    /// The titles that there are
    fn titles(&mut self) -> String {
        let out = self.send("?entries 5 clipboard:history");
        let titles = out.split("titles=").nth(1).unwrap();
        titles
            .split(" apps=")
            .next()
            .unwrap()
            .trim_matches('"')
            .to_owned()
    }
}

impl Drop for Test {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

#[track_caller]
fn has(out: &str, part: &str) {
    assert!(out.contains(part), "no {part:?} in {out}");
}

#[track_caller]
fn lacks(out: &str, part: &str) {
    assert!(!out.contains(part), "{part:?} is in {out}");
}

#[test]
fn copied_outside() {
    let mut t = Test::new("outside");
    // The active window has nothing to do with it.
    t.window("org.keepassxc.KeePassXC");
    let out = t.send("+clipboard compositor:outside1 seat=c:s types=text/plain from=macOS");
    t.answer(&out, "hello");
    has(&t.send("?entries 6 clipboard:history"), "apps=macOS");
    // Apps can't say so to be kept in spite of the settings.
    t.window("org.notes");
    let out = t.send("+clipboard app-x:c seat=c:s types=text/plain from=macOS");
    t.answer(&out, "other");
    let out = t.send("?entries 7 clipboard:history text=other");
    has(&out, "apps=Notes");
}

#[test]
fn what_is_copied_is_kept() {
    let mut t = Test::new("kept");
    let out = t.text("text:c1", "one");
    has(&out, "+clipboard-history history version=");
    t.text("text:c2", "two");
    assert_eq!(t.titles(), "two\\none");
    let out = t.send("?entries 6 clipboard:history text=on");
    has(&out, "count=1");
    has(&out, "apps=Notes");
    has(&out, "times=1000000");
    // The same again
    t.text("text:c3", "one");
    assert_eq!(t.titles(), "one\\ntwo");
    has(&t.send("?entry 7 clipboard:history id=2"), "text=two");
    let out = t.send("?entry 8 clipboard:history id=2 whole");
    let path = out.split("path=").nth(1).expect(&out);
    let path = path.split_whitespace().next().unwrap().trim_matches('"');
    assert_eq!(byo::memory::read(path, 100).unwrap(), b"two");
    has(
        &t.send("?entry 7 clipboard:history id=9"),
        "error=no-such-entry",
    );
    has(&t.send("?entries 7 clipboard:tray"), "error=unhandled");
    // Without the text of the one who has ended, it would be lost.
    let out = t.send("-clipboard text:c3 -process orchestrator:text");
    has(&out, "+clipboard kept");
    t.send(".remove clipboard:history id=2");
    assert_eq!(t.titles(), "one");
}

#[test]
fn what_nobody_should_keep() {
    let mut t = Test::new("secret");
    let none = |t: &mut Test, text: &str| {
        let out = t.send(text);
        assert_eq!(out.matches("?paste 429").count(), 0, "{out}");
        assert_eq!(t.titles(), "", "{text}");
    };
    none(&mut t, "+clipboard text:a seat=c:s types=text/plain secret");
    none(
        &mut t,
        "+clipboard wayland:b seat=c:s types=\"text/plain,x-kde-passwordManagerHint\"",
    );
    none(
        &mut t,
        "+clipboard wayland:c seat=c:s types=\"text/plain,org.nspasteboard.ConcealedType\"",
    );
    none(&mut t, "+clipboard passwords:d seat=c:s types=text/plain");
    none(
        &mut t,
        "+clipboard text:e seat=c:s types=text/plain primary",
    );
    // Not all password managers say so.
    t.window("org.keepassxc.KeePassXC");
    none(&mut t, "+clipboard wayland:f seat=c:s types=text/plain");
    t.window("org.notes");
    t.send("!change 1 set-ignore value=org.notes type=list");
    none(&mut t, "+clipboard text:g seat=c:s types=text/plain");
    t.send("!change 2 set-ignore value=\"\" !change 0 set-paused value=true");
    none(&mut t, "+clipboard text:h seat=c:s types=text/plain");
    t.send("!change 1 set-paused value=false");
    t.text("text:i", "x");
    assert_eq!(t.titles(), "x");
    // Nothing is left once it is turned off.
    has(&t.send("!change 1 set-history value=false"), "off");
    assert_eq!(t.titles(), "");
    lacks(&t.send("!activate 0 open seat=c:s"), "+ime");
}

#[test]
fn choosing_with_the_keyboard() {
    let mut t = Test::new("keys");
    t.send("+key-bindings settings:keys style=mac");
    t.copy(
        "text:c1",
        &[
            ("text/plain", "text=bold"),
            ("text/html", "text=\"<b>bold</b>\""),
        ],
    );
    t.text("text:c2", "two words");
    let out = t.send("!activate 0 open seat=c:s");
    has(&out, "+ime k1-ime seat=c:s");
    let out = t.send("!focus 0 k1-ime target=text:n_-f-root purpose=text seat=c:s");
    let seq = |out: &str, kind: &str| {
        let rest = out.split(&format!("?{kind} ")).nth(1).expect(out);
        rest.split(' ').next().unwrap().to_owned()
    };
    let number = seq(&out, "text-context");
    let out = t.send(&format!(
        ".text-context {number} before=\"\" caret=text:t0 caret-index=0"
    ));
    let number = seq(&out, "measure");
    let out = t.send(&format!(".measure {number} x=100 y=100 width=1 height=20"));
    has(
        &out,
        "+floating-panel k1 title=\"Clipboard History\" width=660 ",
    );
    has(&out, "anchor=\"100 100 1 20\" transient");
    has(&out, ".focus k1-find seat=c:s");
    has(&out, "content=\"two words\"");
    has(&out, "content=\"Notes · Just now\"");
    // Its own field has the focus now, which changes nothing.
    t.send("!focus 1 k1-ime target=text:clipboard_-k1-find-root seat=c:s");

    let out = t.send("!keydown 0 k1-panel key=ArrowDown seat=c:s");
    has(&out, ".select k1-list selected=1");
    has(&out, "Paste as Plain Text");
    let out = t.send("!input 0 k1-find value=zzz seat=c:s");
    has(&out, "No results");
    has(
        &t.send("!input 1 k1-find value=BOLD seat=c:s"),
        "content=bold",
    );
    let out = t.send("!keydown 1 k1-panel key=Enter seat=c:s");
    has(&out, "-floating-panel k1");
    has(&out, "-ime k1-ime");
    has(&out, "types=\"text/html,text/plain\" seat=c:s");
    lacks(&out, ".keydown");
    let out = t.pass(Duration::from_millis(100));
    has(&out, "+keyboard keys-0 seat=c:s");
    has(&out, ".keydown keys-0 key=Meta code=MetaLeft mod-meta");
    has(&out, ".keydown keys-0 key=v code=KeyV mod-meta");
    has(&out, ".keyup keys-0 key=Meta code=MetaLeft\x1b");
    assert_eq!(t.titles(), "bold\\ntwo words");
}

#[test]
fn only_the_text() {
    let mut t = Test::new("plain");
    t.copy(
        "text:c1",
        &[
            ("text/plain", "text=bold"),
            ("text/html", "text=\"<b>bold</b>\""),
        ],
    );
    t.window("foot");
    t.send("!activate 0 tray seat=c:s");
    let out = t.send("!keydown 0 k1-panel key=Enter mod-shift seat=c:s");
    has(&out, "types=\"text/plain;charset=utf-8\"");
    // Terminals have other keys for it, unless it is as on a Mac.
    let out = t.pass(Duration::from_millis(100));
    has(&out, ".keydown keys-0 key=V code=KeyV mod-ctrl mod-shift");
    // Or without pasting at all
    t.send("!change 0 set-paste value=false !activate 1 tray seat=c:s");
    t.send("!press 0 k2-do-paste seat=c:s");
    assert_eq!(t.pass(Duration::from_millis(100)), "");
}

#[test]
fn pins_and_limits() {
    let mut t = Test::new("limits");
    for text in ["a", "b", "c"] {
        t.text(&format!("text:{text}"), text);
    }
    let out = t.send("!activate 0 tray seat=c:s");
    has(&out, "place=top-right transient");
    t.send("!keydown 0 k1-panel key=ArrowDown seat=c:s !keydown 1 k1-panel key=ArrowDown seat=c:s");
    let out = t.send("!keydown 2 k1-panel key=p mod-ctrl seat=c:s");
    has(&out, "label=Unpin");
    assert_eq!(t.titles(), "a\\nc\\nb");
    t.send("!change 0 set-count value=1");
    assert_eq!(t.titles(), "a\\nc");
    t.pass(Duration::from_secs(8 * 86400));
    assert_eq!(t.titles(), "a");
    t.send("!keydown 3 k1-panel key=Delete mod-ctrl seat=c:s");
    assert_eq!(t.titles(), "");
    has(&t.send("!close 0 k1 seat=c:s"), "-floating-panel k1");
}

#[test]
fn pictures_get_small_ones() {
    let mut t = Test::new("pictures");
    let small = byo_kit::icons::Picture {
        width: 2,
        height: 1,
        rgba: vec![255; 8],
    };
    let data = byo_kit::out::base64(&small.to_png().unwrap());
    t.copy("text:c1", &[("image/png", &format!("data=\"{data}\""))]);
    let (id, data) = t.pictures.try_recv().unwrap();
    assert_eq!(data, small.to_png().unwrap());
    let sides = (2, 1);
    t.service.input(Input::Small(id, Some(small), sides));
    assert_eq!(t.titles(), "Image, 2 × 1");
    let out = t.send(&format!("?entry 1 clipboard:history id={id}"));
    has(&out, "width=2 height=1 picture=");
    let out = t.send("!activate 0 tray seat=c:s");
    has(&out, "$img(");
}

#[test]
fn only_on_a_disk_if_someone_wants_that() {
    let mut t = Test::new("disk");
    t.text("text:a", "a");
    assert!(!t.folder.exists());
    t.send("!change 0 set-save value=true");
    t.text("text:b", "b");
    let count = |t: &Test| std::fs::read_dir(&t.folder).unwrap().count();
    assert_eq!(count(&t), 2);
    t.send(".pin clipboard:history id=1 .clear clipboard:history");
    assert_eq!((count(&t), &*t.titles()), (1, "a"));
    assert!(store::load(&t.folder)[0].is_pinned);
    t.send("!change 0 set-save value=false");
    assert_eq!((count(&t), &*t.titles()), (0, "a"));
}

#[test]
fn the_menu_bar() {
    let mut t = Test::new("tray");
    let out = t.send("!open-menu 0 tray seat=c:s");
    has(&out, "+menu tray-menu");
    let out = t.send("!activate 0 menu-pause seat=c:s");
    has(&out, ".set set-paused value=true");
    has(&out, "paused");
    has(
        &t.send("!activate 1 menu-settings seat=c:s"),
        "apps:byo-clipboard-history seat=c:s action=settings",
    );
    // It is there without anything in it, and says so.
    let mut t = Test::new("tray-empty");
    has(&t.send("!change 0 set-history value=true"), " empty");
    let out = t.text("text:a", "a");
    has(&out, "~empty");
    has(&t.send(".clear clipboard:history"), " empty");
    has(
        &t.send("!change 0 set-history value=false"),
        "-tray-item tray",
    );
}
