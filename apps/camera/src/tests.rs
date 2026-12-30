use byo::parser::parse;
use byo_cameras::frame::Frame;
use byo_cameras::source::Feed;
use byo_kit::out::test_out;

use super::*;

/// Gives a gray picture whenever someone wants one
struct Gray;

struct Fake {
    cameras: Vec<Camera>,
    /// What opening any of them says
    error: Option<String>,
}

impl Feed for Gray {
    fn next(&mut self) -> Result<Option<Frame>, String> {
        std::thread::sleep(Duration::from_millis(5));
        Ok(Some(Frame::plain(64, 48, [90, 128, 128])))
    }
}

impl Backend for Fake {
    fn name(&self) -> &'static str {
        "fake"
    }

    fn list(&self) -> Result<Vec<Camera>, String> {
        Ok(self.cameras.clone())
    }

    fn open(&self, _: &Camera, _: Wish) -> Result<Box<dyn Feed>, String> {
        match &self.error {
            Some(error) => Err(error.clone()),
            None => Ok(Box::new(Gray)),
        }
    }
}

fn camera(id: &str, facing: Facing) -> Camera {
    Camera {
        id: id.to_owned(),
        name: format!("Camera {id}"),
        facing,
        turn: 0,
        device: String::new(),
    }
}

struct Test {
    app: App,
    inputs: Receiver<Input>,
    take: Box<dyn Fn() -> String>,
    folder: PathBuf,
}

impl Test {
    /// With these cameras. Also returns what it says until they are known.
    fn with(name: &str, fake: Fake) -> (Self, String) {
        let folder =
            std::env::temp_dir().join(format!("byo-camera-app-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let (out, take) = test_out();
        let (sender, inputs) = channel();
        let mut app = App::new(out, sender, vec![Box::new(fake)]);
        app.has_ffmpeg = true;
        app.unfinished = folder.join("unfinished");
        let mut test = Self {
            app,
            inputs,
            take: Box::new(take),
            folder,
        };
        test.app.open();
        // Nothing here goes to the folder of whoever runs this.
        let to = test.folder.display();
        let mut out = test.send(&format!(
            "!change 0 preference-folder value=\"{to}\" !resize 0 body width=900 height=680 \
             !resize 0 stage width=640 height=480"
        ));
        assert_eq!(test.app.folder(), test.folder);
        out += &test.wait(|i| matches!(i, Input::Cameras(..)));
        (test, out)
    }

    fn new(name: &str) -> (Self, String) {
        let cameras = vec![camera("a", Facing::Front), camera("b", Facing::Back)];
        let (mut test, out) = Self::with(
            name,
            Fake {
                cameras,
                error: None,
            },
        );
        let more = test.picture();
        (test, out + &more)
    }

    fn send(&mut self, text: &str) -> String {
        let commands = parse(text).unwrap();
        self.app.now = Instant::now();
        self.app.input(Input::Commands(commands));
        (self.take)()
    }

    /// Wait until a thread has said something of this kind. Returns what was sent since then.
    fn wait(&mut self, is_it: impl Fn(&Input) -> bool) -> String {
        loop {
            let input = self.inputs.recv_timeout(Duration::from_secs(20)).unwrap();
            let is_last = is_it(&input);
            self.app.now = Instant::now();
            self.app.input(input);
            if is_last {
                return (self.take)();
            }
        }
    }

    fn picture(&mut self) -> String {
        // Not one of the camera before
        let run = self.app.run;
        self.wait(|i| matches!(i, Input::Grab(r, Report::New) if *r == run))
    }

    /// As if that much time had gone by
    fn later(&mut self, time: Duration) -> (Duration, String) {
        self.app.now += time;
        let wait = self.app.tick();
        (wait, (self.take)())
    }
}

impl Drop for Test {
    fn drop(&mut self) {
        device::set("w", false);
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

#[test]
fn the_picture_and_the_sign() {
    let (mut t, out) = Test::new("picture");
    for part in [
        "+app-window w",
        "+camera-use on camera=\"Camera a\" app-id=org.byo.Camera",
        "+buffer pixels",
        "width=64 height=48 format=yuv420",
        "+view picture",
        "background-image-source=\"0 0 64 48\"",
        "?frame ",
    ] {
        assert!(out.contains(part), "{part}: {out}");
    }
    // Only the memory changes with each new picture.
    let out = t.picture();
    assert!(!out.contains("+view"), "{out}");
    let out = t.send("!close 0 w");
    assert!(out.contains("-camera-use on"), "{out}");
    assert!(t.app.is_over());
}

#[test]
fn no_camera() {
    let none = Fake {
        cameras: Vec::new(),
        error: None,
    };
    let (t, out) = Test::with("none", none);
    assert!(out.contains("content=\"No Camera Found\""), "{out}");
    assert!(
        !out.contains("+camera-use") && !out.contains("do-shutter"),
        "{out}"
    );
    drop(t);
    let broken = Fake {
        cameras: vec![camera("a", Facing::Unknown)],
        error: Some("It is in use.".into()),
    };
    let (mut t, _) = Test::with("broken", broken);
    let out = t.wait(|i| matches!(i, Input::Grab(_, Report::Ended(_))));
    assert!(out.contains("Camera Unavailable"), "{out}");
    assert!(
        out.contains("It is in use.") && out.contains("-camera-use on"),
        "{out}"
    );
    let out = t.send("!press 0 do-again");
    assert!(out.contains("+camera-use on"), "{out}");
}

#[test]
fn a_photo() {
    let (mut t, _) = Test::new("photo");
    let out = t.send("!keydown 0 body key=\" \"");
    assert!(out.contains("+view blink-1"), "{out}");
    let out = t.wait(|i| matches!(i, Input::Saved(_)));
    assert!(out.contains("+thumbnail last-picture"), "{out}");
    let path = t.app.last.clone().unwrap();
    assert!(path.starts_with(&t.folder) && path.is_file(), "{path:?}");
    let out = t.send("!click 0 do-last x=5 y=5 client-x=100 client-y=200 width=48 height=48");
    assert!(out.contains("apps:opener paths="), "{out}");
    assert!(out.contains("from=\"95.0 195.0 48.0 48.0\""), "{out}");
    // Only the middle, if someone has zoomed in
    let out = t.send("!pinch 0 stage phase=start scale=1.0 !pinch 1 stage phase=move scale=2.0");
    assert!(
        out.contains("background-image-source=\"16 12 32 24\""),
        "{out}"
    );
    t.send("!click 0 do-shutter");
    t.wait(|i| matches!(i, Input::Saved(_)));
    let data = std::fs::read(t.app.last.as_ref().unwrap()).unwrap();
    let frame = Frame::from_jpeg(&data).unwrap();
    assert_eq!((frame.width, frame.height), (32, 24));
}

#[test]
fn the_timer() {
    let (mut t, _) = Test::new("timer");
    // Someone sees it.
    t.app.asked = None;
    let out = t.send("!press 0 do-timer-menu");
    assert!(
        out.contains("+menu-item pop-timer-3 label=\"3 Seconds\""),
        "{out}"
    );
    t.send("!activate 0 pop-timer-3");
    let out = t.send("!click 0 do-shutter");
    assert!(out.contains("countdown-number content=3"), "{out}");
    let (wait, out) = t.later(Duration::from_millis(1500));
    assert!(out.contains("countdown-number content=2"), "{out}");
    assert_eq!(wait, Duration::from_millis(500));
    assert_eq!(t.app.count, 0);
    let (_, out) = t.later(Duration::from_millis(1500));
    assert!(
        out.contains("+view blink-1") && t.app.countdown.is_none(),
        "{out}"
    );
    // It can be stopped.
    t.send("!click 0 do-shutter");
    assert!(t.app.countdown.is_some());
    t.send("!keydown 0 body key=Escape");
    assert!(t.app.countdown.is_none() && t.app.count == 1);
}

#[test]
fn it_is_off_if_nobody_sees_it() {
    let (mut t, _) = Test::new("unseen");
    let (seq, _) = t.app.asked.unwrap();
    let (_, out) = t.later(UNSEEN);
    assert!(out.contains("-camera-use on"), "{out}");
    assert!(t.app.grab.is_none());
    let out = t.send(&format!(".frame {seq} time=1 refresh=16666"));
    assert!(out.contains("+camera-use on"), "{out}");
    t.picture();
    // As long as the answers come, it stays on.
    let (seq, _) = t.app.asked.unwrap();
    t.send(&format!(".frame {seq} time=1 refresh=16666"));
    t.later(UNSEEN);
    assert!(t.app.grab.is_some());
}

#[test]
fn a_video() {
    if !encoder::is_there() {
        return;
    }
    let (mut t, _) = Test::new("video");
    t.send("!change 0 preference-microphone value=none");
    let out = t.send("!change 0 mode value=video");
    assert!(out.contains("value=video"), "{out}");
    t.send("!click 0 do-shutter");
    t.wait(|i| matches!(i, Input::Said(Said::Started)));
    // Nothing else can be chosen now.
    assert!(!t.app.act("mode-photo", &[]) && !t.app.act("flip", &[]));
    t.picture();
    let (_, out) = t.later(Duration::from_secs(65));
    assert!(out.contains("content=1:0"), "{out}");
    let out = t.send("!click 0 do-shutter");
    assert!(out.contains("Saving…"), "{out}");
    t.wait(|i| matches!(i, Input::Said(Said::Done(_))));
    assert_eq!(t.app.problem, "");
    let path = t.app.last.clone().unwrap();
    assert!(path.extension().is_some_and(|e| e == "mp4"), "{path:?}");
}

#[test]
fn videos_need_ffmpeg() {
    let (mut t, _) = Test::new("ffmpeg");
    t.app.has_ffmpeg = false;
    let out = t.send("!change 0 mode value=video");
    assert!(out.contains("+view no-ffmpeg"), "{out}");
    assert!(!t.app.act("shutter", &[]));
}

#[test]
fn on_a_phone() {
    let (mut t, _) = Test::new("phone");
    let out = t.send(
        "!configure 0 w device=phone width=390 height=844 !resize 0 body width=390 height=844",
    );
    assert!(
        out.contains("bg-black") && out.contains("status-bar=light"),
        "{out}"
    );
    assert!(
        out.contains("+view modes-row") && out.contains("translate-x=40.0"),
        "{out}"
    );
    // The other camera isn't mirrored.
    assert!(t.app.is_mirrored());
    t.send("!press 0 do-flip");
    assert_eq!(t.app.chosen.as_deref(), Some("fake:b"));
    assert!(!t.app.is_mirrored());
    t.picture();
    // A finger slides to the next mode.
    let out = t.send(
        "!pointerdown 0 stage pointer-id=1 client-x=200 client-y=300 \
         !pointermove 0 stage pointer-id=1 client-x=150 client-y=302",
    );
    assert!(out.contains(".capture stage pointer-id=1"), "{out}");
    assert!(t.app.moved() < -20.0);
    t.send("!pointerup 0 stage pointer-id=1 client-x=150 client-y=302");
    assert_eq!(t.app.mode, Mode::Video);
    let out = t.send("!click 0 do-mode-photo");
    assert_eq!(t.app.mode, Mode::Photo);
    assert!(out.contains("translate-x=40.0"), "{out}");
}

#[test]
fn turned() {
    let (mut t, _) = Test::new("turned");
    let screen =
        |more: &str| format!("+screen s:a x=0 y=0 width=390 height=844 device=phone {more}");
    t.send(&screen(""));
    assert_eq!(t.app.turn(), 0);
    // What is in front of the device is turned the other way than what is behind it.
    t.send(&screen("orientation=landscape-left"));
    assert_eq!(t.app.turn(), 3);
    t.app.act("flip", &[]);
    assert_eq!(t.app.turn(), 1);
    let frame = |t: &Test| t.app.picture_size();
    t.picture();
    assert_eq!(frame(&t), Some((48, 64)));
    t.send("!configure 0 w device=phone !resize 0 body width=844 height=390");
    let out = t.send("!click 0 do-mode-video");
    assert!(out.contains("translate-y=-40.0"), "{out}");
}

#[test]
fn the_last_one() {
    let folder = std::env::temp_dir().join(format!("byo-camera-newest-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    assert_eq!(newest(&folder), None);
    let now = std::time::SystemTime::now();
    for (name, age) in [("a.jpg", 20), ("b.mp4", 10), ("c.txt", 5), (".d.jpg", 5)] {
        let file = std::fs::File::create(folder.join(name)).unwrap();
        file.set_modified(now - Duration::from_secs(age)).unwrap();
    }
    assert_eq!(newest(&folder), Some(folder.join("b.mp4")));
    std::fs::remove_dir_all(&folder).unwrap();
}

/// As if there were a code with this text in the picture
fn code(t: &mut Test, text: &str) -> String {
    let code = byo_codes::Code {
        text: text.to_owned(),
        corners: [(10.0, 8.0), (20.0, 8.0), (20.0, 18.0), (10.0, 18.0)],
    };
    t.app.input(Input::Codes(t.app.run, vec![code]));
    (t.take)()
}

#[test]
fn a_code_with_a_link() {
    let (mut t, _) = Test::new("link");
    let out = code(&mut t, "https://user@example.org/path");
    assert!(out.contains("+view do-code"), "{out}");
    assert!(out.contains("content=example.org"), "{out}");
    // It is mirrored, so the label is on the right.
    assert!(out.contains("left=350 top=190"), "{out}");
    assert!(!out.contains("?open"), "{out}");
    let out = t.send("!click 0 do-code seat=c:s");
    assert!(out.contains("apps:opener url="), "{out}");
    assert!(out.contains("example.org/path"), "{out}");
    let seq = t.app.next;
    let out = t.send(&format!(".open {seq} error=no"));
    assert!(out.contains("The link couldn’t be opened: no"), "{out}");
    // It is gone a while after it was there the last time.
    let run = t.app.run;
    t.app.now += Duration::from_secs(5);
    t.app.input(Input::Codes(run, Vec::new()));
    let out = (t.take)();
    assert!(out.contains("-view code"), "{out}");
    // Videos have none.
    t.send("!change 0 mode value=video");
    assert!(!code(&mut t, "https://example.org").contains("do-code"));
}

#[test]
fn a_code_with_text() {
    let (mut t, _) = Test::new("text");
    let out = code(&mut t, "\nHello there\nand more");
    assert!(out.contains("content=\"Hello there\""), "{out}");
    let out = t.send("!click 0 do-code seat=c:s");
    assert!(out.contains("+popup popup at=do-code"), "{out}");
    // The menu is about this one, whatever the camera sees.
    assert!(!code(&mut t, "other").contains("content=other"));
    let out = t.send("!activate 0 pop-copy-code seat=c:s");
    assert!(out.contains("+clipboard copy1"), "{out}");
    let out = t.send("?paste 0 copy1 type=text/plain");
    assert!(out.contains("Hello there\\nand more"), "{out}");
}

#[test]
fn a_code_that_adds_a_device() {
    let (mut t, _) = Test::new("device");
    for text in ["byo1:SeCrEt", "https://example.org/#byo1:SeCrEt"] {
        let mut out = code(&mut t, text);
        assert!(!out.contains("example.org"), "{out}");
        out += &t.send("!click 0 do-code");
        assert!(out.contains("apps:byo-preferences"), "{out}");
        assert!(!out.contains("SeCrEt") && !out.contains("?open"), "{out}");
    }
    assert!(t.app.codes.opened.len() == 2);
}
