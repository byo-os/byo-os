use byo_kit::out::test_out;

use byo::parser::parse;

use super::*;

struct Test {
    previews: Previews,
    take: Box<dyn Fn() -> String>,
}

impl Test {
    fn new() -> Self {
        let (out, take) = test_out();
        let previews = Previews {
            out,
            queue: Queue::default(),
            shown: HashMap::new(),
            next: 0,
            events: 0,
            checks: Checks::default(),
        };
        let take = Box::new(take);
        Self { previews, take }
    }

    fn send(&mut self, commands: &str) -> String {
        let commands = parse(commands).unwrap();
        commands.into_iter().for_each(|c| self.previews.command(c));
        (self.take)()
    }

    /// What there is to do
    fn jobs(&self) -> Vec<Job> {
        self.previews.queue.0.lock().unwrap().drain(..).collect()
    }
}

#[test]
fn thumbnails() {
    let mut t = Test::new();
    let props = "kind=thumbnail path=/a.png size=64 modified=";
    let out = t.send(&format!("?expand 0 files:t {props}1"));
    assert!(out.contains("::_"), "the icon at first: {out}");
    let old = t.jobs();
    let out = t.send(&format!("?expand 1 files:t {props}1"));
    assert!(
        out.contains(".expand 1") && t.jobs().is_empty(),
        "nothing new"
    );
    t.send(&format!("?expand 2 files:t {props}2"));
    let new = t.jobs();
    let picture = || {
        Some(Made::Picture(Picture {
            width: 128,
            height: 64,
            rgba: vec![0; 128 * 64 * 4],
        }))
    };
    t.previews.made(&old[0], picture());
    assert_eq!((t.take)(), "", "too late");
    t.previews.made(&new[0], picture());
    let out = (t.take)();
    assert!(out.contains("a=t,i=1"), "{out}");
    assert!(
        out.contains("width=64.0") && out.contains("height=32.0"),
        "{out}"
    );
    assert!(!out.contains("::_"), "{out}");
    let out = t.send("-thumbnail files:t");
    assert!(out.contains("a=d,d=I,i=1"), "{out}");
}

#[test]
fn thumbnails_that_fill_a_square() {
    let pixels = |all: &[u8]| all.iter().flat_map(|n| [*n, 0, 0, 255]).collect();
    let picture = |width, height, all: &[u8]| Picture {
        width,
        height,
        rgba: pixels(all),
    };
    let wide = picture(4, 2, &[1, 2, 3, 4, 5, 6, 7, 8]);
    assert_eq!(make::square(wide), picture(2, 2, &[2, 3, 6, 7]));
    let high = picture(1, 3, &[1, 2, 3]);
    assert_eq!(make::square(high), picture(1, 1, &[2]));

    let mut t = Test::new();
    t.send("?expand 0 app:t kind=thumbnail path=/a.png size=64 fill");
    let job = t.jobs().remove(0);
    assert!(job.fill);
    // Small ones are made larger, too.
    t.previews
        .made(&job, Some(Made::Picture(picture(1, 1, &[1]))));
    let out = (t.take)();
    assert!(
        out.contains("width=64.0") && out.contains("height=64.0"),
        "{out}"
    );
}

#[test]
fn previews_of_text() {
    let folder = std::env::temp_dir().join(format!("byo-text-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("a.txt"), "one\ttwo\r\nthree").unwrap();
    let job = |name: &str| Job {
        id: "x".into(),
        path: folder.join(name),
        kind: None,
        size: None,
        modified: String::new(),
        page: 1,
        detail: None,
        turn: 0,
        fill: false,
        tells: false,
        inset: INSET,
    };
    let text = Made::Text("one    two\nthree".into());
    assert_eq!(make(&job("a.txt")), Some(text));
    assert_eq!(make(&job("")), Some(Made::Facts("1 item".into())));
    let gone = make(&job("gone.png"));
    assert!(matches!(gone, Some(Made::Facts(f)) if f.contains("no longer exists")));
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn previews_fit() {
    let mut t = Test::new();
    let out = t.send("?expand 0 app:p kind=file-preview path=/a.png");
    assert!(out.contains("events=\"resize,pinch"), "{out}");
    let job = t.jobs().remove(0);
    let picture = Picture {
        width: 100,
        height: 50,
        rgba: vec![0; 100 * 50 * 4],
    };
    t.previews.made(&job, Some(Made::Picture(picture)));
    (t.take)();
    let out = t.send("!resize 0 preview:p1-root width=60 height=20");
    assert!(
        out.contains("@view p1-picture width=40.0 height=20.0"),
        "{out}"
    );
    let out = t.send("!resize 1 preview:p1-root width=600 height=200");
    assert!(
        out.contains("width=100.0 height=50.0"),
        "not larger than it is: {out}"
    );
}

#[test]
fn pages_and_sizes() {
    let mut t = Test::new();
    let props = "kind=file-preview path=/a.pdf page=3 detail=2000 turn=-90 events=load";
    t.send(&format!("?expand 0 app:p {props}"));
    let job = t.jobs().remove(0);
    assert_eq!((job.page, job.detail, job.turn), (3, Some(2000), 270));
    t.previews.tell(&job, &[(10, 20), (30, 40)]);
    let out = (t.take)();
    assert!(
        out.contains("!load 0 app:p type=application/pdf pages=2 sizes=\"10x20,30x40\""),
        "{out}"
    );
    let picture = Picture {
        width: 100,
        height: 50,
        rgba: vec![0; 100 * 50 * 4],
    };
    t.previews.made(&job, Some(Made::Picture(picture)));
    let out = t.send("!resize 1 preview:p1-root width=600 height=600");
    assert!(out.contains("width=600.0 height=300.0"), "it fills: {out}");
}

#[test]
fn what_can_be_played() {
    let mut t = Test::new();
    let out = t.send("?expand 0 app:p kind=file-preview path=/a.mp4 type=video/mp4");
    assert!(
        out.contains("+media-view p1-media path=\"/a.mp4\"") && out.contains("lazy"),
        "{out}"
    );
    assert!(out.contains("::_"), "the icon at first: {out}");
    let job = t.jobs().remove(0);
    let picture = Picture {
        width: 2,
        height: 1,
        rgba: vec![0; 8],
    };
    t.previews.made(&job, Some(Made::Picture(picture)));
    let out = (t.take)();
    assert!(
        out.contains("@media-view p1-media {") && out.contains("p1-picture"),
        "the picture is in it: {out}"
    );
    let out = t.send("?expand 1 app:q kind=file-preview path=/b.MP3 autoplay");
    assert!(
        out.contains("p2-media") && out.contains("autoplay") && !out.contains("lazy"),
        "{out}"
    );
    let out = t.send("?expand 2 app:r kind=thumbnail path=/a.mp4");
    assert!(!out.contains("media-view"), "{out}");
}

#[test]
fn fingers_make_it_larger() {
    let mut t = Test::new();
    t.send("?expand 0 app:p kind=file-preview path=/a.png");
    let job = t.jobs().remove(0);
    let picture = |width: u32, height: u32| {
        let rgba = vec![0; (width * height * 4) as usize];
        Some(Made::Picture(Picture {
            width,
            height,
            rgba,
        }))
    };
    t.previews.made(&job, picture(1600, 800));
    t.send("!resize 0 preview:p1-root width=400 height=200");
    let out = t.send("!pointerdown 0 preview:p1-root x=5 y=5 button=0");
    assert!(out.contains("handled=false"), "it is for others: {out}");
    t.send("!pinch 0 preview:p1-root phase=start x=300 y=100");
    let out = t.send("!pinch 1 preview:p1-root phase=move scale=2 x=300 y=100");
    assert!(
        out.contains("@view p1-picture") && out.contains("scale=2.0000 translate-x=-100.0"),
        "{out}"
    );
    assert!(out.contains("!ack pinch 1 handled=true"), "{out}");
    assert!(t.jobs().is_empty(), "only at the end");
    let out = t.send("!pinch 2 preview:p1-root phase=end x=300 y=100");
    assert!(out.contains("transition-transform"), "{out}");
    let sharp = t.jobs().remove(0);
    assert_eq!(sharp.detail, Some(SHARP));
    t.previews.made(&sharp, picture(3200, 1600));
    let out = (t.take)();
    assert!(
        out.contains("width=400.0 height=200.0") && out.contains("scale=2.0000"),
        "it looks the same: {}",
        &out[out.len().saturating_sub(400)..]
    );
    // It can be moved then, but not beyond its edge.
    let out = t.send("!pointerdown 1 preview:p1-root x=5 y=5 button=0");
    assert!(out.contains("handled=true capture=true"), "{out}");
    let out = t.send("!pointermove 0 preview:p1-root x=500 y=15");
    assert!(out.contains("translate-x=200.0 translate-y=10.0"), "{out}");
    t.send("!pointerup 0 preview:p1-root");
    let out = t.send("!dblclick 0 preview:p1-root x=5 y=5");
    assert!(out.contains("scale=1.0000 translate-x=0.0"), "{out}");
    let out = t.send("!dblclick 1 preview:p1-root x=5 y=5");
    assert!(out.contains("handled=false"), "{out}");
}

#[test]
fn squares_behind_what_one_can_see_through() {
    let half = |color: [u8; 4], count: usize| Picture {
        width: 100,
        height: 100,
        rgba: (0..100 * 100)
            .flat_map(|i| if i < count { color } else { [0; 4] })
            .collect(),
    };
    let white = || half([255; 4], 4000);
    let red = || half([200, 0, 0, 255], 4000);
    let is_checked = |made: Made| matches!(made, Made::SeeThrough(_));
    // An icon is small, and stays as it is. When someone looks at it closely, one sees where it ends.
    assert!(is_checked(with_checks(white(), true)));
    assert!(!is_checked(with_checks(red(), true)));
    assert!(is_checked(with_checks(red(), false)));

    let mut t = Test::new();
    t.send("?expand 0 app:t kind=thumbnail path=/a.png size=100");
    let job = t.jobs().remove(0);
    t.previews.made(&job, Some(Made::SeeThrough(white())));
    let out = (t.take)();
    assert!(
        out.contains("+view p1-picture width=100.0 height=100.0 class=\"relative shrink-0\" {"),
        "{out}"
    );
    // The picture was there first, and is on top.
    let (checks, front) = (out.find("p1-picture-checks"), out.find("p1-picture-front"));
    assert!(checks.is_some() && checks < front, "{out}");
    assert!(
        out.contains("$img(2 @8.000x)") && out.contains("background-image-repeat=tile"),
        "{out}"
    );

    t.send("?expand 1 app:p kind=file-preview path=/a.png");
    let job = t.jobs().remove(0);
    t.previews.made(&job, Some(Made::SeeThrough(red())));
    let out = (t.take)();
    assert!(
        out.contains("$img(2 @4.000x)"),
        "the same tile, but larger: {out}"
    );
    // They stay as large as they are.
    t.send("!resize 0 preview:p2-root width=100 height=100");
    t.send("!pinch 0 preview:p2-root phase=start x=50 y=50");
    let out = t.send("!pinch 1 preview:p2-root phase=move scale=2 x=50 y=50");
    assert!(
        out.contains("@view p2-picture-checks") && out.contains("@8.000x"),
        "{out}"
    );
    // Nobody has to have them.
    let out = t.send("?expand 2 app:p kind=file-preview path=/a.png checks=false");
    assert!(
        out.contains("+view p2-picture background-image=") && !out.contains("p2-picture-checks"),
        "{out}"
    );
    assert!(t.jobs().is_empty(), "it is the same picture");
}

#[test]
fn what_fills_its_place_needs_no_size() {
    let mut t = Test::new();
    t.send("?expand 0 app:p kind=file-preview path=/a.png detail=512");
    let job = t.jobs().remove(0);
    let picture = Picture {
        width: 100,
        height: 50,
        rgba: vec![0; 100 * 50 * 4],
    };
    t.previews.made(&job, Some(Made::Picture(picture)));
    let out = t.send("!resize 0 preview:p1-root width=401 height=200");
    assert!(out.contains("width=100% height=100%"), "{out}");
    assert!(
        !out.contains("pinch"),
        "whoever wants pages does that: {out}"
    );
}
