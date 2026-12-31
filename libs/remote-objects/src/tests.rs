use byo_remote_frames::codec::NoVideo;
use byo_remote_frames::messages::{Pointer, ToHost};

use crate::far::Far;
use crate::files::{self, Store};
use crate::keeper::Keeper;
use crate::near::{Near, News};
use crate::parts::{Part, Reader, written};
use crate::wire::{ToFar, ToNear};

fn said(commands: &str) -> Vec<Part> {
    Reader::default().read(format!("\x1b_B{commands}\x1b\\").as_bytes())
}

/// Without what is around the commands, and in one line
fn text(parts: &[Part]) -> String {
    let text = String::from_utf8(written(parts)).unwrap();
    let text = text.replace("\x1b_B", " ").replace("\x1b\\", " ");
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The number of the question that is the last one in it
fn asked(parts: &[Part]) -> String {
    let text = text(parts);
    let mut words = text.split(' ').rev();
    assert_eq!(words.next(), Some("nowhere:nothing"), "{text}");
    words.next().unwrap().to_owned()
}

fn answer(keeper: &mut Keeper, seq: &str) -> (String, String) {
    let reply = keeper.from_orchestrator(said(&format!(".measure {seq} error=unhandled")));
    (text(&reply.on), text(&reply.back))
}

/// A compositor that has just started, until it has everything
fn start(keeper: &mut Keeper) {
    let first = asked(&keeper.enter());
    assert!(
        keeper
            .from_compositor(said("#observe view +screen s"))
            .is_empty()
    );
    let (_, back) = answer(keeper, &first);
    assert!(back.starts_with("#observe view +screen s"), "{back}");
    let second = back.split(' ').rev().nth(1).unwrap().to_owned();
    answer(keeper, &second);
}

#[test]
fn another_compositor_goes_on() {
    let mut keeper = Keeper::default();
    start(&mut keeper);
    let on =
        |keeper: &mut Keeper, commands: &str| text(&keeper.from_orchestrator(said(commands)).on);
    let back = |keeper: &mut Keeper, commands: &str| text(&keeper.from_compositor(said(commands)));
    on(
        &mut keeper,
        "+view a:v +tty b:t ?write 0 b:t data=\"aGk=\" ?measure 4 a:v ?frame 5 a:v",
    );
    back(
        &mut keeper,
        ".write 0 +screen s2 +popup p !scroll 0 a:v scroll-x=0 scroll-y=30",
    );
    back(
        &mut keeper,
        "!focus 0 a:v seat=seat !pointerenter 0 a:v seat=seat",
    );

    let left = keeper.enter();
    let other = text(&left);
    for part in [
        ".measure 4 error=unhandled",
        ".frame 5 error=unhandled",
        "!pointerleave",
        "#unobserve view",
    ] {
        assert!(other.contains(part), "{part} in {other}");
    }
    // What was on its way to the other one isn't for this one, and it has to wait.
    assert_eq!(on(&mut keeper, "@view a:v hidden"), "");
    assert_eq!(back(&mut keeper, "#observe view"), "");
    let (_, now) = answer(&mut keeper, &asked(&left));
    assert!(now.starts_with("#observe view ?measure"), "{now}");
    let second = now.split(' ').nth(3).unwrap().to_owned();
    assert_eq!(on(&mut keeper, "+view a:v +tty b:t"), "+view a:v +tty b:t");
    let (restored, _) = answer(&mut keeper, &second);
    assert!(restored.contains("b:t data=\"aGk=\""), "{restored}");
    assert!(restored.contains(".scroll-to a:v x=0 y=30"), "{restored}");
    assert!(restored.contains(".focus a:v seat=seat"), "{restored}");
    // Nobody has asked for these.
    let seq = restored.split(' ').nth(1).unwrap();
    assert_eq!(back(&mut keeper, "!reply 0 b:t data=x"), "");
    assert_eq!(back(&mut keeper, &format!(".write {seq}")), "");
    assert_eq!(
        back(&mut keeper, "!reply 1 b:t data=x"),
        "!reply 1 b:t data=x"
    );
    assert_eq!(back(&mut keeper, ".measure 4 width=3"), "");
    // Once there is a screen, everything else is there as well, and the rest is gone.
    let made = back(&mut keeper, "+screen s2");
    assert_eq!(made, "+screen s2 -popup p -screen s");
}

#[test]
fn nobody_there() {
    let mut keeper = Keeper::default();
    let reply = keeper.from_orchestrator(said(
        "+view a:v !ping 3 _ ?write 0 b:t data=\"aGk=\" ?measure 0 a:v !click 0 a:v ?frame 0 a:v",
    ));
    assert!(reply.on.is_empty());
    assert_eq!(
        text(&reply.back),
        "!ack ping 3 .write 0 .measure 0 error=unhandled !ack click 0 handled=false"
    );
    // Whoever wants to draw hears of it once that makes sense again.
    assert!(text(&keeper.enter()).starts_with(".frame 0 error=unhandled"));
}

fn near(store: Option<Store>) -> Near {
    Near::new("rs:remote", Box::new(NoVideo), false, store)
}

/// What the compositor here gets
fn arrives(near: &mut Near, far: &mut Far, commands: &str) -> (String, Vec<ToFar>) {
    let (mut on, mut back) = (String::new(), Vec::new());
    for message in far.from_orchestrator(said(commands), 1).near {
        let reply = near.hear(message, 1).unwrap();
        on += &text(&reply.on);
        back.extend(reply.far);
    }
    (on, back)
}

#[test]
fn files_come_when_they_are_needed() {
    let folder = byo_kit::folders::temporary("remote-objects").unwrap();
    let path = folder.join("font");
    let content = vec![5; 100_000];
    std::fs::write(&path, &content).unwrap();
    let mut far = Far::new(Box::new(NoVideo), 1);
    let mut near = near(Some(Store::open(&folder.join("store")).unwrap()));
    let font = format!(
        "+font a:f path=\"{}\" name=x +view a:v path=\"/etc/passwd\"",
        path.display()
    );
    let (on, needs) = arrives(&mut near, &mut far, &font);
    assert_eq!(on, "+font a:f name=x +view a:v");
    let [ToFar::Need(hash)] = &needs[..] else {
        panic!("one file");
    };
    let hash = *hash;
    let parts = far.hear(ToFar::Need(hash), 1).unwrap().later;
    assert!(parts.len() > 1);
    let mut on = Vec::new();
    for part in parts {
        on.extend(near.hear(part, 1).unwrap().on);
    }
    let store = folder.join("store");
    let kept = std::fs::read_dir(&store)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert_eq!(std::fs::read(&kept).unwrap(), content);
    let patched = text(&on);
    assert!(patched.starts_with("@font a:f path="), "{patched}");
    assert!(patched.contains(&kept.display().to_string()));
    // The next time, it is there already.
    let (on, needs) = arrives(&mut near, &mut far, &font);
    assert!(needs.is_empty() && on.contains(&kept.display().to_string()));
    // Nothing else can be asked for.
    assert!(far.hear(ToFar::Need([1; 32]), 1).unwrap().later.is_empty());
}

#[test]
fn no_paths_from_elsewhere() {
    let mut near = near(None);
    // The other side doesn't have to be one of ours.
    let mut packer = crate::wire::Packer::default();
    let mut hears = |near: &mut Near, data: &[u8]| {
        let reply = near.hear(ToNear::Said(packer.pack(data)), 1).unwrap();
        String::from_utf8(written(&reply.on)).unwrap()
    };
    let evil = "\x1b_B+font a:f path=/etc/passwd +skin a:s image=/etc/a image-2x=/etc/b class=x \
                +buffer a:b path=/dev/mem shm=/x width=1 height=1 @view a:v path=/etc/c shm=y { \
                +font a:g path=/etc/h } .show a:v path=/etc/d ?screenshot 0 a:v path=/etc/e\x1b\\";
    let on = hears(&mut near, evil.as_bytes());
    assert!(
        !on.contains("/etc") && !on.contains("/dev") && !on.contains("shm"),
        "{on}"
    );
    assert!(on.contains("class=x"), "{on}");
    for payload in ["a=T,i=1,t=f;L2V0Yw==", "t=s,i=1;x", "i=1,t=t;x"] {
        assert_eq!(
            hears(&mut near, format!("\x1b_G{payload}\x1b\\").as_bytes()),
            ""
        );
    }
    let image = "\x1b_Ga=t,i=1,f=32;AAAA\x1b\\";
    assert_eq!(hears(&mut near, image.as_bytes()), image);
    assert!(near.hear(ToNear::Said(vec![0xff; 40]), 1).is_err());
}

#[test]
fn images_in_files_have_to_be_sent() {
    let mut far = Far::new(Box::new(NoVideo), 1);
    let image = Reader::default().read(b"\x1b_Ga=t,i=7,t=f;L2E=\x1b\\");
    let reply = far.from_orchestrator(image, 1);
    assert!(reply.near.is_empty());
    let answer = String::from_utf8(written(&reply.back)).unwrap();
    assert!(answer.starts_with("\x1b_Gi=7;EBADF"), "{answer:?}");
}

#[test]
fn frames_and_input_stay_here() {
    let mut near = near(None);
    let mut far = Far::new(Box::new(NoVideo), 1);
    arrives(&mut near, &mut far, "+keyboard x:other +keyboard rs:keys3");
    let reply = near.from_compositor(
        said(
            "+screen s of=rs:remote x=10 y=0 width=100 height=100 scale=1 \
             !frame 4 rs:remote path=/a width=100 height=100 !cursor 0 rs:remote name=text \
             !frame 5 b:other path=/b !click 0 a:v",
        ),
        1,
    );
    // Others hear of the rest, but never of a path.
    let [ToFar::Said(_)] = &reply.far[..] else {
        panic!("one message");
    };
    let ToFar::Said(data) = reply.far[0].clone() else {
        unreachable!();
    };
    let there = text(&far.hear(ToFar::Said(data), 1).unwrap().back);
    assert!(
        there.starts_with("+screen s") && there.ends_with("!click 0 a:v"),
        "{there}"
    );
    assert!(
        !there.contains("path") && !there.contains("frame"),
        "{there}"
    );
    assert!(matches!(&reply.news[1], News::Pointer(Pointer::Name(n)) if n == "text"));
    let News::Shows(props) = &reply.news[0] else {
        panic!("a picture");
    };
    assert!(props.iter().any(|p| p.key() == "frame"));
    assert_eq!(
        text(&reply.on),
        "!ack cursor 0 handled=true !ack frame 5 handled=true"
    );
    // It is only read once the window has shown it.
    let released = near.released(&[byo::Prop::val("frame", "3")]);
    assert!(released.on.is_empty());
    let released = near.released(&[byo::Prop::val("frame", "4")]);
    assert_eq!(text(&released.on), "!ack frame 4 handled=true");
    let moved = near.act(&ToHost::Point { x: 5.0, y: 6.0 });
    assert_eq!(text(&moved.on), ".point compositor:pointer x=15 y=6");
    let typed = near.act(&ToHost::Text("é".into()));
    assert!(text(&typed.on).starts_with(".keydown rs:keys3 "));
}

#[test]
fn answers_with_a_path_are_sent() {
    let folder = byo_kit::folders::temporary("remote-objects").unwrap();
    let path = folder.join("picture");
    std::fs::write(&path, vec![9; 50_000]).unwrap();
    let (mut near, mut far) = (near(None), Far::new(Box::new(NoVideo), 1));
    let answer = format!(".screenshot 2 path=\"{}\" width=5", path.display());
    let mut there = String::new();
    for message in near.from_compositor(said(&answer), 1).far {
        there += &text(&far.hear(message, 1).unwrap().back);
    }
    let own = there.split("path=").nth(1).unwrap().trim_matches('"');
    assert_ne!(own, path.to_str().unwrap());
    assert_eq!(std::fs::read(own).unwrap(), vec![9; 50_000]);
    // A path that wasn't sent is none.
    let mut packer = crate::wire::Packer::default();
    let wrong = format!(".screenshot 3 path=\"{}\"", files::value(&[1; 32]));
    let wrong = packer.pack(&written(&said(&wrong)));
    let mut far = Far::new(Box::new(NoVideo), 1);
    let there = text(&far.hear(ToFar::Said(wrong), 1).unwrap().back);
    assert_eq!(there, ".screenshot 3 error=unhandled");
}
