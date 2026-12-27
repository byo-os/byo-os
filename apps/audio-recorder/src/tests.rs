use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;
use crate::wav::{Format, Writer};

struct Test {
    app: App,
    inputs: Receiver<Input>,
    take: Box<dyn Fn() -> String>,
}

fn record(folder: &Path, title: &str, seconds: usize) {
    let format = Format {
        rate: 1000,
        channels: 1,
        bits: 16,
    };
    let part = library::new_file(folder, title).unwrap();
    let mut writer = Writer::create(&part, format).unwrap();
    writer.write(&vec![0.5; seconds * 1000]).unwrap();
    writer.sync().unwrap();
    library::finish(&part).unwrap();
}

impl Test {
    /// With a recording of ten seconds. Also returns what it says at first.
    fn new(name: &str) -> (Self, String) {
        let folder =
            std::env::temp_dir().join(format!("byo-recorder-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        record(&folder, "Talk", 10);
        let (out, take) = test_out();
        let (sender, inputs) = channel();
        let mut app = App::new(out, sender, "audio-recorder".into(), folder);
        app.open();
        let said = take();
        let test = Self {
            app,
            inputs,
            take: Box::new(take),
        };
        (test, said)
    }

    fn send(&mut self, text: &str) -> String {
        let commands = parse(text).unwrap();
        self.app.now = Instant::now();
        self.app.input(Input::Commands(commands));
        (self.take)()
    }

    /// Choose the first one.
    fn choose(&mut self) -> String {
        self.send("!range 0 list first=0 last=5 !resize 0 wave width=1000 height=100");
        self.send("!select 0 list selected=0")
    }

    /// Wait until a thread has said something of this kind.
    fn wait(&mut self, is_it: impl Fn(&Input) -> bool) -> String {
        loop {
            let input = self.inputs.recv_timeout(Duration::from_secs(20)).unwrap();
            let is_last = is_it(&input);
            self.app.input(input);
            if is_last {
                return (self.take)();
            }
        }
    }
}

impl Drop for Test {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.app.folder);
    }
}

#[test]
fn the_list_and_one_of_it() {
    let (mut t, out) = Test::new("list");
    assert!(
        out.contains("+app-window w") && out.contains("count=1"),
        "{out}"
    );
    let is_disabled = |out: &str, name: &str| {
        let start = format!("+button do-{name} ");
        let start = out.find(&start).expect("there is a button");
        let button = out[start..].split(['\n', '+', '}']).nth(1);
        button.unwrap().contains(" disabled")
    };
    for name in ["cut", "show", "export", "delete", "share"] {
        assert!(is_disabled(&out, name), "{name}: {out}");
    }
    assert!(!t.app.act("export", "") && !t.app.act("show", ""));
    let out = t.send("!range 0 list first=0 last=5");
    assert!(
        out.contains("+list-item item-0") && out.contains("content=Talk"),
        "{out}"
    );
    let out = t.choose();
    assert!(
        out.contains("+media-view media-1") && out.contains("/Talk.wav"),
        "{out}"
    );
    assert!(
        out.contains("+text-field title-1") && out.contains("0:10.0"),
        "{out}"
    );
    let out = t.wait(|i| matches!(i, Input::Peaks(..)));
    // As loud as it is, instead of silence
    assert!(
        out.contains("+view bar-0") && out.contains("h-[89%]"),
        "{out}"
    );
}

#[test]
fn playing_and_scrubbing() {
    let (mut t, _) = Test::new("play");
    t.choose();
    let out = t.send("!keydown 0 body key=\" \"");
    assert!(out.contains(".toggle media-1"), "{out}");
    let out = t.send("!state 0 media-1 state=playing position=1.0");
    assert!(out.contains("media-playback-pause"), "{out}");
    // The line goes on until the next time that we hear where it is.
    assert!(out.contains("left=16.500%"), "{out}");
    assert!(out.contains("transition=\"left 650ms linear\""), "{out}");
    let out = t.send("!pointerdown 0 wave button=0 x=500 y=10");
    assert!(out.contains(".seek media-1 position=5.00"), "{out}");
    assert!(out.contains("left=50.000%"), "{out}");
    assert!(!out.contains("left 650ms"), "{out}");
    assert!(out.contains("capture=true"), "{out}");
    t.send("!position 0 media-1 position=1.5");
    assert_eq!(t.app.playing.position, 5.0, "the pointer still has it");
    t.send("!pointerup 0 wave button=0 x=500 y=10 !position 1 media-1 position=5.5");
    assert_eq!(t.app.playing.position, 5.5);
    t.send("!position 2 media-7 position=1");
    assert_eq!(t.app.playing.position, 5.5, "that was another one");
}

#[test]
fn a_new_name() {
    let (mut t, _) = Test::new("rename");
    t.choose();
    let out = t.send("!change 0 title-1 value=\"A/B\" entered");
    assert!(
        out.contains("/A-B.wav") && out.contains(".focus body"),
        "{out}"
    );
    assert_eq!(t.app.recordings[0].title, "A-B");
    // Someone was done with it a bit later.
    t.send("!change 1 title-1 value=C");
    assert_eq!(t.app.recordings[0].title, "C");
    assert_eq!(t.app.chosen, Some(t.app.folder.join("C.wav")));
    t.send("!keydown 0 body key=Delete target=title-3");
    assert_eq!(t.app.recordings.len(), 1, "that was for the text");
}

#[test]
fn choosing_what_stays() {
    let (mut t, _) = Test::new("cut");
    t.choose();
    let out = t.send("!keydown 0 body key=t mod-ctrl");
    assert!(
        out.contains("+button do-cut-done") && out.contains("+view cut-start"),
        "{out}"
    );
    t.send("!pointerdown 0 wave button=0 x=100 y=10 !pointermove 0 wave x=250 y=10");
    t.send("!pointerup 0 wave button=0 x=250 y=10");
    t.send("!pointerdown 1 wave button=0 x=800 y=10 !pointerup 1 wave button=0 x=800 y=10");
    let selection = t.app.selection.unwrap();
    assert_eq!((selection.start, selection.end), (2.5, 8.0));
    // It plays only that.
    let out = t.send("!state 0 media-1 state=playing position=8.1");
    assert!(
        out.contains(".pause media-1") && out.contains("position=2.50"),
        "{out}"
    );
    let out = t.send("!keydown 1 body key=Escape");
    assert!(out.contains("-view cut-start"), "{out}");
    assert_eq!(t.app.recordings[0].seconds, 10.0, "nothing was cut");
}

#[test]
fn while_it_records() {
    let (mut t, _) = Test::new("live");
    // Without a microphone, whatever there is on this computer
    let recorder = Recorder::start(
        t.app.folder.clone(),
        "Live".into(),
        Choice::Input("nothing by this name".into()),
        Quality::Voice,
        |_| (),
    );
    t.app.live = Some(Live {
        recorder: recorder.unwrap(),
        has_begun: false,
        is_paused: false,
        is_silent: false,
        is_done: false,
        seconds: 0.0,
        bars: 0,
    });
    t.app.said(Said::Started);
    assert!((t.take)().contains("content=Recording"));
    t.app.said(Said::Heard(vec![0.5, 1.0], 0.2));
    let out = (t.take)();
    assert!(
        out.contains("+view heard-1") && out.contains("content=0:00.2"),
        "{out}"
    );
    let out = t.send("!press 0 do-pause");
    assert!(out.contains("label=Resume"), "{out}");
    // Closing the window waits until it is saved.
    t.send("!close 0 w");
    assert!(!t.app.is_over());
    let path = t.app.folder.join("Talk.wav");
    t.app.said(Said::Done(Some(path), None));
    assert!(t.app.is_over());
}

#[test]
fn others_get_the_file() {
    let (mut t, _) = Test::new("copy");
    t.choose();
    let out = t.send("!keydown 0 body key=c mod-ctrl");
    assert!(
        out.contains("+clipboard copy2") && out.contains("audio/wav"),
        "{out}"
    );
    let out = t.send("?paste 0 copy2 type=text/uri-list");
    assert!(
        out.contains("/Talk.wav") && out.contains("file://"),
        "{out}"
    );
    let out = t.send("+clipboard notes:c types=text/plain");
    assert!(out.contains("-clipboard copy2"), "{out}");
    let out = t.send("?paste 1 copy2 type=text/uri-list");
    assert!(out.contains("error=unhandled"), "{out}");
}

#[cfg(not(target_os = "macos"))]
#[test]
fn what_was_deleted_or_trimmed_comes_back() {
    let trash = std::env::temp_dir().join(format!("byo-recorder-trash-{}", std::process::id()));
    // SAFETY: only this test moves something there.
    unsafe { std::env::set_var("XDG_DATA_HOME", &trash) };
    let (mut t, _) = Test::new("undo");
    let folder = t.app.folder.clone();
    assert!(!t.app.act("undo", ""), "nothing was done");
    t.choose();
    t.app.act("cut", "");
    let part = Selection {
        end: 4.0,
        ..t.app.selection.unwrap()
    };
    t.app.selection = Some(part);
    t.app.act("cut-done", "");
    let out = t.wait(|i| matches!(i, Input::Cut(..)));
    assert!(out.contains("label=\"Undo Trim\""), "{out}");
    assert_eq!(t.app.recordings[0].seconds, 4.0);

    let out = t.send("!keydown 0 body key=Backspace mod-ctrl");
    assert!(out.contains("label=\"Undo Move to Trash\""), "{out}");
    assert!(t.app.recordings.is_empty());
    let info = trash.join("Trash/info/Talk.wav.trashinfo");
    let origin = format!(
        "Path={}\n",
        uri::encode(folder.join("Talk.wav").as_os_str().as_encoded_bytes())
    );
    assert!(std::fs::read_to_string(&info).unwrap().contains(&origin));

    // Another one has the name meanwhile.
    record(&folder, "Talk", 2);
    t.send("!keydown 1 body key=z mod-ctrl");
    assert!(!info.exists());
    assert_eq!(t.app.chosen, Some(folder.join("Talk 2.wav")));
    assert_eq!(t.app.current().unwrap().seconds, 4.0);
    // The trim is about the same recording, which has another name now.
    t.send("!keydown 2 body key=z mod-ctrl");
    assert_eq!(t.app.current().unwrap().seconds, 10.0);
    assert_eq!(t.app.selection, Some(part));
    assert!(!t.app.act("undo", ""));

    t.send("!keydown 3 body key=z mod-ctrl mod-shift");
    t.wait(|i| matches!(i, Input::Cut(..)));
    assert_eq!(t.app.current().unwrap().seconds, 4.0);
    t.send("!keydown 4 body key=z mod-ctrl mod-shift");
    assert_eq!(t.app.recordings.len(), 1);
    // In the title, it is about the text.
    assert!(
        t.send("!keydown 5 body key=z mod-ctrl target=title-3")
            .contains("handled=false")
    );
    std::fs::remove_dir_all(&trash).unwrap();
    t.send("!keydown 6 body key=z mod-ctrl");
    assert!(t.app.problem.contains("no longer in the trash"));
}

#[test]
fn where_to_export() {
    let to = |path: &str, filter: &str| {
        let path = export_path(Path::new(path), filter);
        path.to_string_lossy().into_owned()
    };
    assert_eq!(to("/x/a.wav", "MP3"), "/x/a.mp3");
    assert_eq!(to("/x/a.flac", "FLAC"), "/x/a.flac");
    assert_eq!(to("/x/Mr. X", "Opus"), "/x/Mr. X.opus");
    assert_eq!(to("/x/a", ""), "/x/a.wav");
}

#[test]
fn sharing() {
    let (mut t, _) = Test::new("share");
    assert!(!t.app.act("share", ""));
    t.choose();
    let out = t.send("!activate 0 menu-share seat=c:s");
    assert!(
        out.contains("+share share parent=w paths=") && out.contains("Talk.wav"),
        "{out}"
    );
    assert!(t.send("!close 0 share").contains("-share share"));
    let menu = "!pointerdown 0 list-box button=2 client-x=5 client-y=6 target=";
    let out = t.send(&format!("{menu}controls:x"));
    assert!(!out.contains("+popup"), "{out}");
    let out = t.send(&format!("{menu}audio-recorder:item-0"));
    assert!(out.contains("+menu-item pop-share label=Share…"), "{out}");
    let out = t.send("!activate 1 pop-share !close 0 popup");
    assert!(
        out.contains("+share share") && out.contains("-popup popup"),
        "{out}"
    );
}

#[test]
fn settings() {
    let (mut t, _) = Test::new("settings");
    let old = t.app.folder.clone();
    let new = old.join("other");
    record(&new, "Song", 3);
    let out = t.send("!activate 0 menu-settings");
    assert!(out.contains("+app-window preferences"), "{out}");
    t.send("!press 0 preference-in-folder");
    let chosen = format!("!select 0 preferences-ask paths=\"{}\"", new.display());
    let out = t.send(&chosen);
    assert!(out.contains(".set preference-folder"), "{out}");
    assert_eq!(t.app.recordings.len(), 1);
    assert_eq!(t.app.recordings[0].title, "Song");
    let out = t.send("!press 0 preference-no-folder");
    assert!(out.contains(".set preference-folder"), "{out}");
    assert_eq!(t.app.folder, old);
}

#[test]
fn a_phone() {
    let (mut t, _) = Test::new("phone");
    let out = t.send("!configure 0 w width=390 height=844 device=phone");
    assert!(out.contains("-button do-record"), "{out}");
    assert!(out.contains("+view do-record"), "{out}");
    let out = t.send("!configure 1 w width=820 height=520");
    assert!(out.contains("+button do-record"), "{out}");
}
