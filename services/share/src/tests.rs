use std::sync::mpsc::Receiver;

use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;

const APPS: &str = r#"
    +application apps:byo-notes name=Notes shares="text/plain text/uri-list" icon="$img(1)"
    +application apps:a name=Paint shares=image/* types=image/png
    +application apps:gimp name=GIMP types=image/png
    +application apps:mail name=Post types=x-scheme-handler/mailto
"#;

struct Test {
    share: Share,
    take: Box<dyn Fn() -> String>,
    inputs: Receiver<Input>,
    folder: PathBuf,
}

impl Test {
    fn new(name: &str) -> Self {
        let name = format!("byo-share-app-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let targets = folder.join("targets");
        std::fs::create_dir_all(&targets).unwrap();
        let write = |name: &str, text: &str| {
            std::fs::write(targets.join(name), format!("[target]\n{text}")).unwrap();
        };
        write("mail.toml", "name = \"Mail\"\nmail = true");
        write("x.toml", "name = \"X\"\nurl = \"https://x.org/{text}\"");
        write("y.toml", "name = \"Y\"\ncommand = [\"y\", \"{path}\"]");
        write(
            "z.toml",
            "name = \"Z\"\ncommand = [\"z\"]\nstdin = true\noff = true",
        );
        let (out, take) = test_out();
        let (sender, inputs) = mpsc::channel();
        let mut share = Share::new(
            out,
            "share".into(),
            sender,
            vec![targets],
            folder.join("data"),
        );
        share.cache = folder.join("cache");
        share.calm = Duration::ZERO;
        share.start();
        let mut test = Self {
            share,
            take: Box::new(take),
            inputs,
            folder,
        };
        test.send(APPS);
        test
    }

    fn send(&mut self, payload: &str) -> String {
        self.share.input(Input::Commands(parse(payload).unwrap()));
        (self.take)().replace('\n', " ")
    }

    /// An app shares something from its window.
    fn open(&mut self, props: &str) -> (u64, String) {
        let seq = self.share.next;
        let out = self.send(&format!(
            "?expand {seq} app-x:s{seq} kind=share parent=w {props}"
        ));
        let number = self.share.numbers[&format!("app-x:s{seq}")];
        (number, out)
    }

    fn click(&mut self, number: u64, id: &str) -> String {
        let key = key_of(id);
        self.send(&format!("!click 0 share:s{number}-i-{key} seat=c:s"))
    }

    fn picture(&self) -> String {
        let path = self.folder.join("a b.png");
        std::fs::write(&path, "x").unwrap();
        path.to_string_lossy().into_owned()
    }

    #[track_caller]
    fn until(&mut self, part: &str) -> String {
        let mut all = String::new();
        while !all.contains(part) {
            match self.inputs.recv_timeout(Duration::from_secs(20)) {
                Ok(input) => self.share.input(input),
                Err(_) => panic!("no {part:?} in {all}"),
            }
            all += &(self.take)();
        }
        all
    }
}

impl Drop for Test {
    fn drop(&mut self) {
        drop(std::fs::remove_dir_all(&self.folder));
    }
}

#[track_caller]
fn has_all(out: &str, parts: &[&str]) {
    for part in parts {
        assert!(out.contains(part), "no {part:?} in {out}");
    }
}

#[track_caller]
fn lacks(out: &str, part: &str) {
    assert!(!out.contains(part), "{part:?} in {out}");
}

#[test]
fn giving_text_to_an_app() {
    let mut t = Test::new("text");
    let (n, out) = t.open("text=Hello");
    has_all(
        &out,
        &["only-people", "parent=app-x:w", "Hello", "Notes", "Copy"],
    );
    // Nobody can do that with a text, or wants it.
    for other in [
        "Paint",
        "GIMP",
        "Set as Wallpaper",
        "Copy Link",
        "content=Z",
    ] {
        lacks(&out, other);
    }
    // Nobody hears anything before someone chooses.
    lacks(&out, "?share");
    let out = t.click(n, "app:byo-notes");
    has_all(
        &out,
        &[
            "!done 0 app-x:s",
            "?share",
            "apps:byo-notes text=Hello",
            "seat=c:s",
        ],
    );
    // The app only knows that it is done.
    lacks(out.split("?share").next().unwrap(), "otes");
    // It was only chosen once.
    lacks(&t.click(n, "app:byo-notes"), "?share");
}

#[test]
fn what_someone_clicks_has_to_be_there() {
    let mut t = Test::new("there");
    let (n, _) = t.open("text=Hello");
    let out = t.click(n, "app:a");
    lacks(&out, "?share");
    lacks(&out, "!done");
    t.share.calm = Duration::from_secs(1000);
    lacks(&t.click(n, "app:byo-notes"), "?share");
}

#[test]
fn an_app_is_not_offered_to_itself() {
    let mut t = Test::new("itself");
    let out = t.send("?expand 0 app-byo-notes:s kind=share parent=w text=Hello");
    lacks(&out, "content=Notes");
}

#[test]
fn pictures() {
    let mut t = Test::new("pictures");
    let path = t.picture();
    let props = format!("paths=\"{path}\"");
    let (n, out) = t.open(&props);
    has_all(
        &out,
        &[
            "?apps",
            "type=image/png",
            "Paint",
            "Set as Wallpaper",
            "Print…",
        ],
    );
    lacks(&out, "content=Notes");
    let seq = t.share.next;
    let out = t.send(&format!(".apps {seq} apps=\"apps:a apps:gimp\""));
    has_all(&out, &["Open with", "GIMP"]);
    // Paint is there already.
    assert_eq!(t.share.sheets[&n].offer.openers.len(), 1);
    let out = t.click(n, "open:gimp");
    has_all(&out, &["?launch", "apps:gimp", "a b.png"]);
    let (n, _) = t.open(&props);
    let out = t.click(n, "file:y");
    has_all(
        &out,
        &["?start", "orchestrator:session", "foreign", "a b.png"],
    );
    let seq = t.share.next;
    let out = t.send(&format!(".start {seq} error=not-allowed"));
    has_all(&out, &["+notification", "Couldn’t share with “Y”"]);
}

#[test]
fn saving() {
    let mut t = Test::new("saving");
    let path = t.picture();
    let (n, _) = t.open(&format!("paths=\"{path}\""));
    let out = t.click(n, "do:save");
    has_all(
        &out,
        &["+file-dialog", "mode=save", "parent=app-x:w", "a b.png"],
    );
    let job = t.share.next;
    let to = t.folder.join("new.png");
    let out = t.send(&format!(
        "!select 0 share:j{job} paths=\"{}\"",
        to.to_string_lossy()
    ));
    has_all(&out, &["-file-dialog"]);
    while t.share.jobs.contains_key(&job) {
        let input = t.inputs.recv_timeout(Duration::from_secs(20)).unwrap();
        t.share.input(input);
    }
    assert_eq!(std::fs::read_to_string(to).unwrap(), "x");
    // If that isn't possible, someone hears about it.
    let (n, _) = t.open(&format!("paths=\"{path}\""));
    t.click(n, "do:save");
    let job = t.share.next;
    t.send(&format!(
        "!select 1 share:j{job} paths=\"/no/such/folder/a\""
    ));
    t.until("+notification");
}

#[test]
fn copying() {
    let mut t = Test::new("copying");
    let (n, _) = t.open("text=Look url=\"https://a.org/x\"");
    let out = t.click(n, "do:copy");
    has_all(&out, &["+clipboard", "text/plain"]);
    let id = t.share.clips["c:s"].id.clone();
    let out = t.send(&format!("?paste 0 share:{id} type=text/plain"));
    has_all(&out, &[".paste 0", "Look", "https://a.org/x"]);
    let out = t.send(&format!("?paste 1 share:{id} type=image/png"));
    has_all(&out, &["no-such-type"]);
    let out = t.send("+clipboard other:c seat=c:s types=text/plain");
    has_all(&out, &["-clipboard"]);
}

#[test]
fn mail_to_people() {
    let mut t = Test::new("mail");
    t.send("+contacts contacts:all version=1");
    let (n, out) = t.open("text=\"a & b\" title=T");
    has_all(&out, &["Contacts…"]);
    t.send(&format!("!click 0 share:s{n}-i-someone"));
    let out = t.send(&format!("!input 0 share:s{n}-field value=an"));
    has_all(&out, &["?complete", "contacts:all text=an"]);
    let seq = t.share.next;
    let out = t.send(&format!(
        ".complete {seq} names=\"Ana\\nAnton\" values=\"ana@x.org\\nnothing\""
    ));
    has_all(&out, &["Ana"]);
    lacks(&out, "Anton");
    let out = t.send(&format!("!change 0 share:s{n}-field value=an entered"));
    let link = "mailto:ana@x.org?subject=T&body=a%20%26%20b";
    has_all(&out, &["?open", "apps:opener", link, "!done"]);
    // They are at the top the next time.
    let (_, out) = t.open("text=x");
    has_all(&out, &["content=Ana"]);
}

#[test]
fn a_mail_app_of_ours() {
    let mut t = Test::new("own-mail");
    t.send(
        "+application apps:byo-mail name=Letters shares=\"*/* text/plain\" types=x-scheme-handler/mailto",
    );
    let (n, out) = t.open("text=x");
    has_all(&out, &["Letters"]);
    // The other target is only for those without one.
    lacks(&out, "content=Mail");
    let out = t.click(n, "app:byo-mail");
    has_all(&out, &["?share", "apps:byo-mail"]);
}

#[test]
fn choosing_which_there_are() {
    let mut t = Test::new("edit");
    let (n, _) = t.open("text=Hello");
    let out = t.send(&format!("!press 0 share:s{n}-change"));
    lacks(&out, "label=Cancel");
    // Also those that can't take a text, and those that are off
    has_all(&out, &["Paint", "label=Z", "+switch"]);
    let z = key_of("file:z");
    let out = t.send(&format!("!change 0 share:s{n}-on-{z} checked=true"));
    has_all(&out, &[".set set-shown value=file:z type=list"]);
    let every = t.share.sheets[&n].offer.every.iter();
    let others = every.filter(|t| !t.is_action() && t.id != "file:z");
    let mut order = vec![format!("s{n}-i-{z}")];
    order.extend(others.map(|t| format!("s{n}-i-{}", key_of(&t.id))));
    let out = t.send(&format!(
        "!reorder 0 share:s{n}-all-apps order=\"{}\" item=s{n}-i-{z}",
        order.join("\\n")
    ));
    has_all(&out, &[".set set-order value=\"file:z"]);
    // With the keyboard, too
    t.share.sheets.get_mut(&n).unwrap().current = Some(z.clone());
    t.send(&format!("!keydown 0 share:s{n}-body key=ArrowDown mod-alt"));
    assert_eq!(t.share.choices.order[1], "file:z");
    t.send(&format!("!keydown 1 share:s{n}-body key=Escape"));
    assert_eq!(t.share.sheets[&n].stage, Stage::Choose);
    let out = t.click(n, "file:z");
    // What it reads is in a file, not in its arguments.
    has_all(&out, &["--feed", " -- z"]);
    lacks(&out, "Hello");
    // The settings can change elsewhere.
    t.send("!change 1 share:set-hidden value=app:byo-notes");
    let (_, out) = t.open("text=Hello");
    lacks(&out, "content=Notes");
}

#[test]
fn keys() {
    let mut t = Test::new("keys");
    let (n, _) = t.open("text=Hello");
    let body = format!("share:s{n}-body");
    let out = t.send(&format!("!keydown 0 {body} key=ArrowDown"));
    has_all(&out, &["bg-highlight", ".reveal", "handled=true"]);
    let out = t.send(&format!("!keydown 1 {body} key=x"));
    has_all(&out, &["handled=true"]);
    let out = t.send(&format!("!keydown 2 {body} key=Enter seat=c:s"));
    has_all(&out, &["?open", "https://x.org/Hello"]);
    let (n, _) = t.open("text=Hello");
    let out = t.send(&format!("!keydown 3 share:s{n}-body key=Escape"));
    has_all(&out, &["!close"]);
}

#[test]
fn next_to_a_button() {
    let mut t = Test::new("panel");
    t.send("!resize 0 share:screen width=1000 height=800");
    let out = t.send("?expand 0 app-x:s kind=share anchor=b text=Hello");
    has_all(&out, &["?measure", "app-x:b", "only-people"]);
    // It isn't shown before we know where.
    lacks(&out, "-panel");
    let seq = t.share.next;
    let out = t.send(&format!(".measure {seq} x=500 y=40 width=40 height=24"));
    has_all(&out, &["left-[340px] top-[68px]", ".focus"]);
    let n = t.share.numbers["app-x:s"];
    has_all(&out, &["label=Cancel"]);
    let out = t.send(&format!("!pointerdown 0 share:s{n}-over"));
    has_all(&out, &["!close 0 app-x:s"]);
    t.send("-share app-x:s");
    assert!(t.share.sheets.is_empty());
}

#[test]
fn next_to_a_button_on_a_phone_and_on_its_monitor() {
    let mut t = Test::new("devices");
    t.send(
        "+screen c:phone x=0 y=0 width=390 height=844 main device=phone
         +screen c:big x=5000 y=0 width=1000 height=800 !resize 0 share:screen width=390 height=844",
    );
    t.send("?expand 0 app-x:s kind=share anchor=b text=Hello");
    let seq = t.share.next;
    let out = t.send(&format!(".measure {seq} x=5500 y=40 width=40 height=24"));
    has_all(&out, &["screen=c:big", "left-[340px] top-[68px]"]);
    t.send("?expand 1 app-x:t kind=share anchor=b text=Hello");
    let seq = t.share.next;
    let out = t.send(&format!(".measure {seq} x=100 y=40 width=40 height=24"));
    has_all(&out, &["screen=c:phone", "left-0 bottom-0 w-full"]);
}

#[test]
fn a_sheet_is_where_its_window_is() {
    let mut t = Test::new("sheet-device");
    let (n, out) = t.open("text=Hello");
    lacks(&out, "width=390");
    let out = t.send(&format!(
        "!configure 0 share:s{n}-window width=390 height=500 max-height=700 device=phone"
    ));
    has_all(&out, &["width=390"]);
    // The same share, drawn for a monitor again
    let out = t.send(&format!("!configure 1 share:s{n}-window max-height=700"));
    lacks(&out, "width=390");
    has_all(&out, &["+app-window"]);
}

#[test]
fn nothing_to_share() {
    let mut t = Test::new("nothing");
    let out = t.send("?expand 0 app-x:s kind=share parent=w");
    has_all(&out, &["!close 0 app-x:s"]);
    lacks(&out, "+app-window");
}

#[test]
fn linked_devices() {
    let mut t = Test::new("linked");
    t.send(
        "+linked-device devices:here name=Here own this state=online services=send
         +linked-device devices:l name=Laptop kind=laptop own state=online services=\"send shell\" may=\"send shell\"
         +linked-device devices:off name=Off own state=offline services=send may=send
         +linked-device devices:lost name=Lost own state=online services=send may=send lost=locked
         +linked-device devices:new name=New own state=online services=send may=send unconfirmed
         +linked-device devices:a1 name=One person=ana state=online services=send may=send
         +linked-device devices:a2 name=Two person=ana state=online services=send may=send
         +linked-device devices:b name=Ben person=ben state=online services=send may=\"\"
         +linked-device devices:g name=Guest guest state=online services=send may=send
         +linked-person devices:ana name=Ana +linked-person devices:ben name=Ben",
    );
    let all = t.share.linked();
    let all: Vec<_> = all.iter().map(|t| (&*t.id, &*t.name)).collect();
    assert_eq!(
        all,
        [("send:device:l", "Laptop"), ("send:person:ana", "Ana")]
    );
    assert!(t.share.linked()[0].icon.contains("laptop"));
}
