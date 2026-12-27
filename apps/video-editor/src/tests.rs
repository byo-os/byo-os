use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;
use crate::media::tests::{made, sound};

struct Test {
    app: App,
    inputs: Receiver<Input>,
    take: Box<dyn Fn() -> String>,
}

fn seconds(s: f64) -> Time {
    Time::from_seconds(s)
}

fn found(all: Vec<Media>) -> Vec<(PathBuf, Result<Media, String>)> {
    all.into_iter().map(|m| (m.path.clone(), Ok(m))).collect()
}

/// What this `ffmpeg` can do, as if there was one
fn abilities() -> Abilities {
    let set = |all: &[&str]| all.iter().map(|s| (*s).to_owned()).collect();
    Abilities {
        encoders: set(&["libx264", "libx265", "aac", "libmp3lame"]),
        filters: set(&["zscale", "tonemap"]),
    }
}

impl Test {
    /// Without anything in it. Also returns what it says at first.
    fn empty(name: &str) -> (Self, String) {
        let folder = std::env::temp_dir().join(format!("byo-video-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let (out, take) = test_out();
        let (sender, inputs) = channel();
        let mut app = App::new(out, sender, folder);
        app.open();
        app.input(Input::Abilities(Ok(abilities())));
        let said = take();
        let test = Self {
            app,
            inputs,
            take: Box::new(take),
        };
        (test, said)
    }

    /// With ten seconds of one video and five of another. The timeline has 50 pixels for each second.
    fn new(name: &str) -> (Self, String) {
        let (mut t, _) = Self::empty(name);
        t.send("!resize 0 body width=1000 height=700 !resize 1 stage width=640 height=360");
        t.send("!resize 2 timeline width=782 height=140");
        let a = made("a.mp4", 10, (1920, 1080), Rate::new(25, 1));
        let b = made("b.mp4", 5, (640, 640), Rate::new(30, 1));
        let out = t.input(Input::Read(Purpose::Add(0), found(vec![a, b])));
        assert_eq!(t.app.timeline.scale(t.app.project.length()), 50.0);
        (t, out)
    }

    fn input(&mut self, input: Input) -> String {
        self.app.now = Instant::now();
        self.app.input(input);
        (self.take)()
    }

    fn send(&mut self, text: &str) -> String {
        self.input(Input::Commands(parse(text).unwrap()))
    }

    fn act(&mut self, name: &str) -> String {
        assert!(self.app.act(name, ""), "{name}");
        (self.take)()
    }

    /// Press the pointer on the timeline, move it, and let go.
    fn drag(&mut self, from: (f64, f64), to: f64) -> String {
        let (x, y) = from;
        let mut out = self.send(&format!(
            "!pointerdown 0 timeline button=0 x={x} y={y} !pointermove 0 timeline x={to} y={y}"
        ));
        out += &self.send(&format!("!pointerup 0 timeline button=0 x={to} y={y}"));
        out
    }

    fn ids(&self) -> Vec<u64> {
        self.app.project.clips.iter().map(|c| c.id).collect()
    }
}

impl Drop for Test {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.app.folder);
    }
}

#[test]
fn nothing_in_it_yet() {
    let (mut t, out) = Test::empty("empty");
    assert!(out.contains("+app-window w"), "{out}");
    assert!(out.contains("Drop videos here"), "{out}");
    let out = t.send("!press 0 do-add-first");
    assert!(
        out.contains("+file-dialog ask") && out.contains("multiple"),
        "{out}"
    );
    let out = t.send("!close 0 ask");
    assert!(out.contains("-file-dialog ask"), "{out}");
    t.app.installer.way = component::Way::Type(&program::FFMPEG.packages[0]);
    let out = t.input(Input::Abilities(Err(tools::MISSING.to_owned())));
    assert!(
        out.contains("Install ffmpeg to read and create videos"),
        "{out}"
    );
    assert!(
        out.contains("+button do-again") && !out.contains("sudo"),
        "{out}"
    );
    let out = t.send("!press 0 do-component-info");
    assert!(out.contains("sudo apt install ffmpeg"), "{out}");
    let out = t.input(Input::Abilities(Err("It doesn’t work".to_owned())));
    assert!(out.contains("do-look-again"), "{out}");
}

#[test]
fn what_was_added_can_be_seen() {
    let (t, out) = Test::new("added");
    assert!(
        out.contains("+view clip-1") && out.contains("+view clip-2"),
        "{out}"
    );
    assert!(out.contains("+media-view media-1"), "{out}");
    assert!(out.contains("/v/a.mp4"), "{out}");
    // It fills the stage, which is as wide.
    assert!(out.contains("width=640.00 height=360.00"), "{out}");
    assert_eq!(t.app.chosen, Some(1));
}

#[test]
fn what_can_not_be_opened() {
    let (mut t, _) = Test::new("damaged");
    let all = vec![
        ("/v/x.txt".into(), Err("It isn’t a video.".to_owned())),
        ("/v/y.txt".into(), Err("It isn’t a video.".to_owned())),
    ];
    let out = t.input(Input::Read(Purpose::Add(2), all));
    assert!(out.contains("Couldn’t add “x.txt”."), "{out}");
    assert!(out.contains("1 other file"), "{out}");
    assert_eq!(t.ids(), [1, 2]);
    t.send("!press 0 do-hide-problem");
    assert!(t.app.problem.is_empty());
}

#[test]
fn splitting_deleting_and_undoing() {
    let (mut t, _) = Test::new("split");
    // On the ruler, 4 seconds after the margin
    t.drag((216.0, 5.0), 216.0);
    assert_eq!(t.app.preview.position, seconds(4.0));
    t.send("!keydown 0 body key=b mod-ctrl");
    assert_eq!(t.ids(), [1, 3, 2]);
    assert_eq!(t.app.chosen, Some(3));
    t.send("!keydown 1 body key=Backspace");
    assert_eq!(t.ids(), [1, 2]);
    assert_eq!(t.app.project.length(), seconds(9.0), "there is no gap");
    assert_eq!(t.app.chosen, Some(2));
    t.send("!keydown 2 body key=z mod-ctrl !keydown 3 body key=z mod-ctrl");
    assert_eq!(t.ids(), [1, 2]);
    assert_eq!(t.app.project.length(), seconds(15.0));
    t.send("!keydown 4 body key=Z mod-ctrl mod-shift");
    assert_eq!(t.ids(), [1, 3, 2]);
}

#[test]
fn keys_that_trim() {
    let (mut t, _) = Test::new("keys");
    t.drag((116.0, 5.0), 116.0);
    t.send("!keydown 0 body key=i");
    assert_eq!(t.app.project.clips[0].from, seconds(2.0));
    assert_eq!(t.app.preview.position, Time::ZERO);
    let out = t.send("!keydown 1 body key=ArrowRight");
    assert!(out.contains("handled=true"), "{out}");
    let out = t.send("!keydown 2 body key=q");
    assert!(out.contains("handled=false"), "{out}");
}

#[test]
fn dragging_on_the_timeline() {
    let (mut t, _) = Test::new("drag");
    // The first one behind the second one
    let out = t.drag((200.0, 50.0), 700.0);
    assert!(out.contains("capture=true"), "{out}");
    assert!(out.contains("+view drop-line"), "{out}");
    assert_eq!(t.ids(), [2, 1]);
    // The end of the first one, which is at 5 seconds, by 1 second to the left
    t.drag((264.0, 50.0), 214.0);
    assert_eq!(t.app.project.clips[0].length(), seconds(4.0));
    assert!(t.app.held.is_none());
    t.act("undo");
    assert_eq!(t.app.project.length(), seconds(15.0), "it is one step");
    // Only a click goes there.
    t.drag((116.0, 50.0), 117.0);
    assert_eq!(t.ids(), [2, 1]);
    assert_eq!(t.app.chosen, Some(2));
    assert!((t.app.preview.position.seconds() - 2.0).abs() < 0.05);
}

#[test]
fn it_plays() {
    let (mut t, _) = Test::new("play");
    let out = t.send("!keydown 0 body key=\" \"");
    assert!(
        out.contains("playing=true") && out.contains("media-playback-pause"),
        "{out}"
    );
    t.send("!state 0 media-1 state=playing position=0");
    assert!(t.app.preview.is_running());
    // Louder doesn't stop it.
    let out = t.send("!input 0 volume value=150 !change 0 volume value=150");
    assert!(!out.contains(".seek"), "{out}");
    assert!(out.contains("only be heard in the exported file"), "{out}");
    let out = t.send("!keydown 1 body key=k");
    assert!(out.contains("playing=false"), "{out}");
    t.send("!keydown 2 body key=j !keydown 3 body key=j");
    assert_eq!(t.app.preview.shuttle, -2);
}

#[test]
fn a_crop() {
    let (mut t, _) = Test::new("crop");
    let out = t.act("crop");
    assert!(
        out.contains("+view crop") && out.contains("+view handle-7"),
        "{out}"
    );
    t.send("!change 0 ratio value=1:1");
    let frame = t.app.cropping.as_ref().unwrap().frame;
    assert_eq!((frame.w, frame.h), (1080.0, 1080.0));
    // The middle of the frame, to the left
    let place = draw::crop_place((1920.0, 1080.0), (640.0, 360.0));
    let (x, y) = (place.w / 2.0, place.h / 2.0);
    let out = t.send(&format!("!pointerdown 0 crop button=0 x={x} y={y}"));
    assert!(out.contains("capture=true"), "{out}");
    t.send(&format!("!pointermove 0 crop x=-900 y={y}"));
    t.send(&format!("!pointerup 0 crop button=0 x=-900 y={y}"));
    let out = t.send("!press 0 do-crop-done");
    assert!(out.contains("-view crop"), "{out}");
    let clip = &t.app.project.clips[0];
    assert_eq!(clip.crop, Some(Rect::new(0.0, 0.0, 1080.0, 1080.0)));
    // The result has the size of the first clip.
    assert_eq!(t.app.project.canvas(&t.app.library), (1080, 1080));
    t.act("crop");
    t.send("!keydown 0 body key=Escape");
    assert!(t.app.cropping.is_none());
    let out = t.act("right");
    assert!(out.contains("rotate=90"), "{out}");
}

#[test]
fn music() {
    let (mut t, _) = Test::new("music");
    let song = found(vec![sound("song.mp3", 60)]);
    let out = t.input(Input::Read(Purpose::Add(2), song));
    assert_eq!(t.ids(), [1, 2], "it isn't a clip");
    assert!(
        out.contains("+view sound ") && out.contains("song.mp3"),
        "{out}"
    );
    t.send("!change 0 own-sound checked=false");
    assert!(!t.app.project.has_own_sound);
    t.send("!change 0 added-volume value=40");
    assert_eq!(t.app.project.sound.as_ref().unwrap().volume, 40);
    let out = t.act("no-sound");
    assert!(
        t.app.project.sound.is_none() && out.contains("-view sound"),
        "{out}"
    );
}

#[test]
fn only_sound() {
    let (mut t, _) = Test::empty("sound");
    let all = found(vec![sound("a.mp3", 5), sound("b.mp3", 5)]);
    t.input(Input::Read(Purpose::Add(0), all));
    assert_eq!(t.ids(), [1, 2]);
    let out = t.act("export");
    assert_eq!(t.app.options.preset, Preset::Sound);
    assert!(!out.contains("Animated GIF"), "{out}");
}

#[test]
fn choosing_how_to_export() {
    let (mut t, _) = Test::new("options");
    let out = t.act("export");
    assert!(
        out.contains("+app-window sheet") && out.contains("+radio-group x-preset"),
        "{out}"
    );
    assert!(out.contains("About "), "{out}");
    let out = t.send("!press 0 sheet-more");
    assert!(out.contains("+select x-codec"), "{out}");
    // This ffmpeg can't do that one.
    assert!(!out.contains("VP9"), "{out}");
    t.send("!change 0 x-mode value=size !change 1 x-size value=25");
    assert_eq!(t.app.options.megabytes, Some(25));
    let out = t.send("!change 2 x-preset value=copy");
    assert!(out.contains("different files"), "{out}");
    assert!(
        out.contains(".set set-preset value=copy"),
        "it is remembered: {out}"
    );
    let out = t.send("!press 1 sheet-go");
    assert!(!out.contains("file-dialog"), "{out}");
    t.send("!change 3 x-preset value=web");
    let out = t.send("!press 2 sheet-go");
    assert!(
        out.contains("-app-window sheet") && out.contains("+file-dialog ask"),
        "{out}"
    );
    assert!(out.contains("(edited).mp4"), "{out}");
    // The files aren't there, so nothing is done.
    let out = t.send("!select 0 ask paths=/v/new.mp4");
    assert!(out.contains("no longer exists"), "{out}");
    assert!(t.app.running.is_none());
}

#[test]
fn how_far_it_is() {
    let (mut t, _) = Test::new("progress");
    let control = Arc::new(Control::default());
    t.app.running = Some(Running {
        control: control.clone(),
        to: "/v/new.mp4".into(),
        since: Instant::now(),
        has_task: false,
        is_paused: false,
        share: 0.0,
    });
    assert!(t.app.wait() <= LONG && !t.app.running.as_ref().unwrap().has_task);
    t.app.now = Instant::now() + LONG * 2;
    t.app.wait();
    let out = (t.take)();
    assert!(
        out.contains("+task export") && out.contains("pause cancel"),
        "{out}"
    );
    let out = t.input(Input::Progress(0.5));
    assert!(out.contains("progress=50.0"), "{out}");
    let out = t.send("!pause 0 export");
    assert!(
        out.contains("state=paused") && out.contains("do-go-on"),
        "{out}"
    );
    t.send("!cancel 0 export");
    assert!(control.is_cancelled());
    let out = t.input(Input::Exported(Err(Failure::Cancelled)));
    assert!(out.contains("-task export"), "{out}");
    assert!(t.app.running.is_none() && t.app.problem.is_empty());
}

#[test]
fn it_is_there_the_next_time() {
    let (mut t, _) = Test::new("saved");
    t.app.now = Instant::now() + SOON * 2;
    t.app.wait();
    let draft = store::kept(&t.app.folder);
    assert_eq!(draft.project, t.app.project);
    // It was never saved, so a new one asks first.
    let out = t.act("new");
    assert!(out.contains("Do you want to save this project?"), "{out}");
    t.send("!press 0 unsaved button=cancel");
    assert_eq!(t.ids(), [1, 2]);
    t.act("new");
    let out = t.send("!press 1 unsaved button=go");
    assert!(out.contains("+file-dialog ask"), "{out}");
    let file = t.app.folder.join("trip");
    t.send(&format!(
        "!select 0 ask paths=\"{}\"",
        file.to_string_lossy()
    ));
    let file = file.with_extension(ENDING);
    assert_eq!(store::open(&file).unwrap().clips.len(), 2);
    assert!(t.app.project.is_empty() && t.app.file.is_none());
    // And back
    t.app.leave(Then::Open(file.clone()));
    while t.app.reading > 0 {
        let input = t.inputs.recv_timeout(Duration::from_secs(20)).unwrap();
        // These don't exist, but they are known here.
        let input = match input {
            Input::Read(purpose, all) => {
                let known = all.into_iter().map(|(path, _)| {
                    let name = name_of(&path);
                    let length = if name == "a.mp4" { 10 } else { 5 };
                    (path, Ok(made(&name, length, (640, 360), Rate::new(25, 1))))
                });
                Input::Read(purpose, known.collect())
            }
            other => other,
        };
        t.input(input);
    }
    assert_eq!(
        (t.app.project.clips.len(), t.app.file.clone()),
        (2, Some(file))
    );
}

#[test]
fn a_file_that_is_gone() {
    let (mut t, _) = Test::new("gone");
    t.app.library.remove(Path::new("/v/a.mp4"));
    t.app.go(Time::ZERO);
    let out = (t.take)();
    assert!(
        out.contains("can’t be found") && out.contains("do-find"),
        "{out}"
    );
    let out = t.send("!press 0 do-find");
    assert!(out.contains("Locate “a.mp4”"), "{out}");
    let purpose = Purpose::Instead("/v/a.mp4".into());
    let new = made("moved.mp4", 10, (1920, 1080), Rate::new(25, 1));
    t.input(Input::Read(purpose, found(vec![new])));
    assert_eq!(t.app.project.clips[0].path, Path::new("/v/moved.mp4"));
}

#[test]
fn files_that_are_dropped() {
    let (mut t, _) = Test::new("drop");
    let out = t.send("!dragover 0 timeline x=20 y=50 types=text/uri-list actions=copy");
    assert!(
        out.contains("action=copy") && out.contains("+view drop-line"),
        "{out}"
    );
    let out = t.send("!dragover 1 timeline x=20 y=50 types=text/plain actions=copy");
    assert!(out.contains("handled=false"), "{out}");
    let out = t.send("!drop 0 timeline x=20 y=50 drag=files:d types=text/uri-list");
    assert!(out.contains("?paste 1 files:d"), "{out}");
    let out = t.send(".paste 1 text=\"file:///v/no%20such.mp4\"");
    assert!(out.contains(".dropped files:d action=copy"), "{out}");
    assert_eq!(t.app.reading, 1);
}

#[test]
fn narrow_windows_show_one_or_the_other() {
    let (mut t, _) = Test::new("narrow");
    let out = t.send("!resize 0 body width=420 height=700");
    assert!(out.contains("@view stage class=hidden"), "{out}");
    t.act("details");
    let out = t.act("crop");
    assert!(!out.contains("@view stage class=hidden"), "{out}");
}

#[test]
fn closing() {
    let (mut t, _) = Test::new("close");
    let out = t.send("!close 0 w");
    assert!(out.contains("-app-window w"), "{out}");
    assert!(t.app.is_over());
    assert_eq!(store::kept(&t.app.folder).project, t.app.project);
}

#[test]
fn sharing_what_was_made() {
    let (mut t, _) = Test::new("share");
    let to = t.app.folder.join("new.mp4");
    std::fs::create_dir_all(&t.app.folder).unwrap();
    std::fs::write(&to, "x").unwrap();
    assert!(!t.act("share").contains("+share"));
    t.app.running = Some(Running {
        control: Arc::new(Control::default()),
        to: to.clone(),
        since: Instant::now(),
        has_task: false,
        is_paused: false,
        share: 0.0,
    });
    let out = t.input(Input::Exported(Ok(())));
    assert!(out.contains("+button do-share-it"), "{out}");
    let out = t.act("share");
    assert!(
        out.contains("+share share parent=w paths=") && out.contains("new.mp4"),
        "{out}"
    );
    assert!(t.send("!done 0 share").contains("-share share"));
    // Also when the message about it is gone
    t.act("hide-finished");
    assert!(t.act("share").contains("+share"));
    std::fs::remove_file(&to).unwrap();
    assert!(t.act("share").contains("no longer exists"));
}

#[test]
fn on_a_phone() {
    let (mut t, _) = Test::empty("phone");
    let out = t.send("!configure 0 w width=390 height=844 device=phone");
    assert!(
        out.contains("No Videos") && !out.contains("Drop videos"),
        "{out}"
    );
    // Buttons for what isn't there yet would only take space.
    let out = t.send("!resize 0 body width=390 height=844");
    assert!(
        out.contains("-button do-undo") && !out.contains("-button do-add"),
        "{out}"
    );
    let a = made("a.mp4", 10, (1920, 1080), Rate::new(25, 1));
    let out = t.input(Input::Read(Purpose::Add(0), found(vec![a])));
    assert!(
        out.contains("+button do-export") && out.contains("pb-safe"),
        "{out}"
    );
}
