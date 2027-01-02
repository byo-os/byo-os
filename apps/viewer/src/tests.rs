use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;

fn folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("byo-viewer-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

struct Test(Viewer, Box<dyn Fn() -> String>, bool);

impl Test {
    fn new() -> Self {
        let (out, take) = test_out();
        Self(Viewer::new(out), Box::new(take), true)
    }

    fn send(&mut self, text: &str) -> String {
        for command in parse(text).unwrap() {
            self.2 &= self.0.update(command);
        }
        (self.1)()
    }
}

#[test]
fn pictures() {
    let folder = folder("pictures");
    for name in ["10.png", "2.png", "notes.txt", "3.jpg"] {
        std::fs::write(folder.join(name), "").unwrap();
    }
    let mut t = Test::new();
    t.0.open(vec![folder.join("3.jpg")]);
    let out = t.send("");
    assert!(out.contains("title=3.jpg"), "{out}");
    assert!(out.contains("2 of 3") && !out.contains("notes"), "{out}");
    assert!(out.contains("+file-preview pic1-1-0"), "{out}");
    t.send("!resize 0 stage1 width=500 height=400");
    let out = t.send("!load 0 pic1-1-0 type=image/jpeg pages=1 sizes=1000x400");
    assert!(out.contains("width=500 height=200"), "{out}");
    assert!(out.contains("1000 × 400") && out.contains("50%"), "{out}");

    // The middle stays when it gets larger.
    let out = t.send("!press 0 do1-larger");
    assert!(
        out.contains("67%") && out.contains(".scroll-to stage1 x=85"),
        "{out}"
    );
    let out = t.send("!activate 0 do1-right-m");
    assert!(
        out.contains("turn=90") && out.contains("width=268 height=670"),
        "{out}"
    );
    t.send("!pointerdown 0 all1 client-x=10 client-y=10 button=0");
    let out = t.send("!pointermove 0 all1 client-x=5 client-y=20");
    assert!(out.contains(".scroll-by stage1 dx=5 dy=-10"), "{out}");
    t.send("!pointerup 0 all1");
    let out = t.send("!pointermove 1 all1 client-x=5 client-y=50");
    assert!(!out.contains("scroll-by"), "{out}");

    let out = t.send("!keydown 0 body1 key=9 !keydown 1 body1 key=ArrowRight");
    assert!(out.contains("title=10.png"), "{out}");
    assert!(out.contains("-view page1-1-0"), "{out}");
    let out = t.send("!keydown 2 body1 key=ArrowRight");
    assert!(!out.contains("title="), "it was the last: {out}");

    let out = t.send("!press 1 do1-sidebar !range 0 list1-files first=0 last=5");
    assert!(
        out.contains("+list-view list1-files count=3 selected=2"),
        "{out}"
    );
    assert!(out.contains("+thumbnail item1-2-pic"), "{out}");
    let out = t.send("!select 0 list1-files current=0");
    assert!(out.contains("title=2.png"), "{out}");

    let out = t.send("!keydown 3 body1 key=b mod-meta");
    assert!(out.contains("-list-view list1-files"), "{out}");
    let out = t.send("!activate 1 do1-copy-m seat=c:s ?paste 0 copied type=image/*");
    assert!(out.contains("types=\"image/png,text/uri-list\""), "{out}");
    assert!(out.contains(".paste 0 type=image/png path="), "{out}");
    assert!(t.2);
    t.send("!close 0 w1");
    assert!(!t.2, "nothing is left");
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn below_the_bars() {
    let mut t = Test::new();
    t.0.open(vec!["/none/a.png".into()]);
    let out = t.send("");
    let at = |part: &str| out.find(part).unwrap();
    assert!(at("+scroll-view stage1") < at("+toolbar bar1"), "{out}");
    t.send("!resize 0 stage1 width=500 height=448 !resize 0 top1 width=500 height=48");
    let out = t.send("!load 0 pic1-1-0 type=image/png pages=1 sizes=1000x800");
    assert!(out.contains("left=0 top=48 width=500 height=400"), "{out}");
    // Another bar covers more, so the picture gets smaller.
    t.send("!press 0 do1-markup");
    let out = t.send("!resize 1 top1 width=500 height=96");
    assert!(out.contains("top=96 width=440 height=352"), "{out}");
    let out = t.send("!press 1 do1-actual");
    assert!(out.contains("width=1000 height=896"), "{out}");
}

#[test]
fn documents() {
    let mut t = Test::new();
    t.0.open(vec!["/a.pdf".into()]);
    t.send("!resize 0 stage1 width=232 height=300");
    let sizes = vec!["200x300"; 50].join(",");
    let load = format!("!load 0 pic1-1-0 type=application/pdf pages=50 sizes=\"{sizes}\"");
    let out = t.send(&load);
    assert!(out.contains("Page 1 of 50"), "{out}");
    assert!(out.contains("height=15816"), "{out}");
    assert!(
        out.contains("+file-preview pic1-1-1") && !out.contains("pic1-1-2"),
        "{out}"
    );
    assert!(out.contains("+list-view list1-pages1 count=50"), "{out}");
    let out = t.send(&load);
    assert!(!out.contains("+file-preview"), "nothing new: {out}");
    let out = t.send("!keydown 0 body1 key=\" \"");
    assert!(out.contains(".scroll-by stage1 dx=0 dy=260"), "{out}");
    let out = t.send("!scroll 0 stage1 scroll-x=0 scroll-y=3160");
    assert!(
        out.contains("Page 11 of 50") && out.contains("+file-preview pic1-1-10"),
        "{out}"
    );
    assert!(out.contains("-view page1-1-1\n"), "{out}");
    let out = t.send("!press 0 do1-next");
    assert!(out.contains(".scroll-to stage1 x=0 y=3476"), "{out}");
    let out = t.send("!press 1 do1-sidebar");
    assert!(out.contains("-list-view list1-pages1"), "{out}");
}

#[test]
fn turned_pages() {
    let mut t = Test::new();
    t.0.open(vec!["/a.pdf".into()]);
    t.send("!resize 0 stage1 width=832 height=632");
    let sizes = "400x600,400x600,400x600,800x600,400x600";
    t.send(&format!(
        "!load 0 pic1-1-0 type=application/pdf pages=5 sizes=\"{sizes}\""
    ));
    let out = t.send("!activate 0 do1-layout-pages-m");
    // The next one is made where nobody sees it.
    let (hidden, seen) = (
        out.find("@view book1-next {"),
        out.find("@view book1-sheets"),
    );
    assert!(seen < hidden && seen.is_some(), "{out}");
    assert!(out.contains("-view page1-1-0"), "{out}");
    assert_eq!(out.matches("+file-preview").count(), 2, "{out}");
    assert!(
        out.contains("@menu-item do1-layout-pages-m checked=true"),
        "{out}"
    );
    assert!(out.contains("content=100%"), "{out}");

    let out = t.send("!keydown 0 body1 key=ArrowDown");
    assert!(
        out.contains("Page 2 of 5") && out.contains("curl-from=right"),
        "{out}"
    );
    // It was out of the view that is gone before that was, so the picture is still there.
    let at = |text: &str| out.find(text).unwrap_or_else(|| panic!("{text}: {out}"));
    assert!(at("+view leaf1-1-0") < at("-view book1-still"), "{out}");
    assert!(
        out.contains("+view leaf1-1-2") && !out.contains("-view leaf1-1"),
        "{out}"
    );
    t.0.windows.get_mut(&1).unwrap().book.turner.finish();

    // The pointer turns them as well, and a wide page fits into the others.
    let drag =
        |kind: &str, x: u32| format!("!pointer{kind} {x} book1 client-x={x} client-y=9 button=0");
    t.send(&drag("down", 400));
    t.send(&drag("move", 380));
    let out = t.send(&drag("move", 80));
    assert!(out.contains("curl=0.7500"), "{out}");
    let out = t.send(&drag("up", 80));
    assert!(out.contains("Page 3 of 5"), "{out}");
    assert!(out.contains("width=400.00 height=300.00"), "{out}");

    // Keys move a page that is larger than the window before they turn it.
    let out = t.send("!press 0 do1-actual !press 0 do1-larger");
    assert!(out.contains("content=125%"), "{out}");
    let out = t.send("!keydown 1 body1 key=\" \"");
    assert!(
        !out.contains("Page 4") && out.contains("transition="),
        "{out}"
    );
    let out = t.send("!keydown 2 body1 key=\" \"");
    assert!(out.contains("Page 4 of 5"), "{out}");
    let pinch = |phase: &str| format!("!pinch 0 hold1 phase={phase} scale=0.5 x=9 y=9");
    t.send(&pinch("start"));
    assert!(t.send(&pinch("move")).contains("content=62%"));
    t.send(&pinch("end"));

    let out = t.send("!activate 1 do1-layout-spread-m");
    assert!(out.contains("+file-preview pic1-1-4"), "{out}");
    let out = t.send("!keydown 3 body1 key=End !keydown 4 body1 key=ArrowRight");
    assert!(!out.contains("curl"), "these are the last ones: {out}");
    let out = t.send("!keydown 5 body1 key=Home");
    assert!(
        out.contains("+view book1-none0") && !out.contains("curl"),
        "{out}"
    );
    t.send("!keydown 6 body1 key=ArrowRight");

    // And back to where they scroll, at the same page
    let out = t.send("!activate 2 do1-layout-scroll-m");
    assert!(out.contains("-view book1"), "{out}");
    assert!(out.contains(".scroll-to stage1"), "{out}");
}

#[test]
fn fingers() {
    let mut t = Test::new();
    t.0.open(vec!["/none/a.png".into()]);
    assert!(
        !t.send("!pinch 0 hold1 phase=start x=1 y=1")
            .contains("handled=true")
    );
    t.send("!resize 0 stage1 width=500 height=400");
    t.send("!load 0 pic1-1-0 type=image/png pages=1 sizes=1000x500");
    // It is 500 by 250, in the middle.
    let out = t.send("!pinch 1 hold1 phase=start x=100 y=125");
    assert!(out.contains("!ack pinch 1 handled=true"), "{out}");
    let out = t.send("!pinch 2 hold1 phase=move scale=2 x=100 y=90");
    assert!(out.contains("@view all1 scale=2.00000"), "{out}");
    assert!(out.contains("content=100%"), "{out}");
    assert!(!out.contains("file-preview"), "nothing is drawn: {out}");
    // What the scroll view says about it is old.
    t.send("!scroll 0 stage1 scroll-x=0 scroll-y=0");
    let out = t.send("!pinch 3 hold1 phase=end x=100 y=90");
    assert!(
        out.contains("width=1000 height=500") && !out.contains("scale=2"),
        "{out}"
    );
    assert!(
        out.contains("@scroll-view stage1 scroll-x=100 scroll-y=10"),
        "{out}"
    );
    assert!(out.contains("?frame 1 hold1"), "{out}");
    let out = t.send(".frame 1 time=1000");
    assert!(
        out.contains("~scroll-x ~scroll-y") && out.contains(".scroll-to stage1 x=100 y=10"),
        "{out}"
    );

    // Too small: it goes back to what fits, by itself.
    t.send("!pinch 4 hold1 phase=start x=250 y=200");
    t.send("!pinch 5 hold1 phase=move scale=0.1 x=250 y=200");
    let out = t.send("!pinch 6 hold1 phase=end x=250 y=200");
    assert!(out.contains("?frame 2 hold1"), "{out}");
    let out = t.send(".frame 2 time=1000000");
    assert!(out.contains("?frame 3 hold1"), "{out}");
    let out = t.send(".frame 3 time=1500000");
    assert!(out.contains("width=500 height=250"), "{out}");
    assert!(out.contains("content=50%"), "{out}");
    t.send(".frame 4 time=1600000");

    // A double click makes it larger, and then fits again.
    t.send("+appearance settings:look reduced-motion");
    let out = t.send("!dblclick 0 all1 x=250 y=200");
    assert!(out.contains("width=1000 height=500"), "{out}");
    t.send(".frame 5 time=1700000");
    let out = t.send("!dblclick 1 all1 x=500 y=250");
    assert!(out.contains("width=500 height=250"), "{out}");
}

/// A window with a picture of 400 by 200, while someone draws on it
fn marking(path: &Path) -> Test {
    let mut t = Test::new();
    t.0.open(vec![path.to_owned()]);
    t.send("!resize 0 stage1 width=500 height=400");
    let kind = types::by_name(&name_of(path)).unwrap();
    let sizes = match kind == PDF {
        true => "200x300,200x300,200x300",
        false => "400x200",
    };
    t.send(&format!(
        "!load 0 pic1-1-0 type=\"{kind}\" pages=1 sizes=\"{sizes}\""
    ));
    let out = t.send("!press 0 do1-markup");
    assert!(out.contains("+annotation-view marks1-1-0"), "{out}");
    assert!(out.contains("-file-preview pic1-1-0"), "{out}");
    assert!(
        out.contains("+toolbar pens1") && out.contains("+button tool1-pen"),
        "{out}"
    );
    // All of the bar are bubbles.
    let is_bubble = |line: &str| line.contains("variant=bubble");
    for part in ["+color-well color1", "+select width1"] {
        let mut lines = out.lines().filter(|l| l.contains(part));
        assert!(lines.next().is_some_and(is_bubble), "{out}");
    }
    t
}

/// The number of the last request
fn asked(t: &Test) -> u64 {
    t.0.requests
}

#[test]
fn drawing_on_pages() {
    let mut t = marking(Path::new("/none/a.pdf"));
    let out = t.send("!change 0 marks1-1-0 data=one undo");
    assert!(
        out.contains("+state kept1-1 path=\"/none/a.pdf\" page=1 data=one"),
        "{out}"
    );
    assert!(out.contains("data=one") && out.contains(" edited"), "{out}");
    t.send("!change 1 marks1-1-1 data=two undo");
    // Undoing goes from page to page.
    let out = t.send("!keydown 0 body1 key=z mod-ctrl");
    assert!(out.contains("data=\"+page _ number=2\""), "{out}");
    let out = t.send("!activate 0 do1-undo-m");
    assert!(out.contains("data=\"+page _ number=1\""), "{out}");
    assert!(!out.contains(" edited"), "{out}");
    let out = t.send("!keydown 1 body1 key=z mod-ctrl");
    assert!(out.contains("!ack keydown 1 handled=false"), "{out}");
    t.send("!press 1 do1-redo !press 2 do1-redo");

    // Turning isn't saved, so it isn't possible now.
    assert!(!t.send("!press 3 do1-right").contains("turn="));
    // Escape ends drawing, but what is there can still be seen.
    let out = t.send("!keydown 2 body1 key=Escape");
    assert!(
        out.contains("read-only") && out.contains("-toolbar pens1"),
        "{out}"
    );
    let out = t.send("!keydown 3 body1 key=s mod-ctrl");
    let seq = asked(&t);
    assert!(
        out.contains(&format!("?save {seq} marks1-1-0 data=\"one\\ntwo\"")),
        "{out}"
    );
    assert!(out.contains("to=\"/none/a.pdf\""), "{out}");
    let out = t.send(&format!(".save {seq} path=\"/none/a.pdf\""));
    assert!(
        out.contains("-state kept1-1") && out.contains("-state kept1-2"),
        "{out}"
    );
    assert!(
        out.contains("+file-preview pic1-1-0") && out.contains("modified=1"),
        "{out}"
    );
    t.send("!close 0 w1");
    assert!(!t.2, "nothing would be lost");
}

#[test]
fn what_one_draws_with() {
    let mut t = marking(Path::new("/none/a.pdf"));
    let out = t.send("!press 1 tool1-marker");
    assert!(
        out.contains("tool=marker") && out.contains("color=\"#ffd600\""),
        "{out}"
    );
    let out = t.send("!change 0 color1 value=\"#00ff00\"");
    assert!(out.contains("color=\"#00ff00\""), "{out}");
    assert!(!out.contains(".do "), "nothing is selected: {out}");
    // Only one mark is selected, on whichever page.
    let out = t.send("!select 0 marks1-1-0 selected");
    assert!(!out.contains(".do "), "{out}");
    let out = t.send("!select 1 marks1-1-1 selected");
    assert!(out.contains(".do marks1-1-0 name=deselect"), "{out}");
    t.send("!select 2 marks1-1-0");
    let out = t.send("!change 1 width1 value=8");
    assert!(out.contains(".do marks1-1-1 name=width value=8"), "{out}");
    let out = t.send("!press 2 do1-delete");
    assert!(out.contains(".do marks1-1-1 name=delete"), "{out}");
    // Fingers still work, and a double click only draws.
    let out = t.send("!pinch 0 hold1 phase=start x=100 y=100");
    assert!(out.contains("!ack pinch 0 handled=true"), "{out}");
    let out = t.send("!pinch 1 hold1 phase=move scale=2 x=100 y=100");
    assert!(
        out.contains("scale=2.00000") && !out.contains("+annotation-view marks1-1-0"),
        "{out}"
    );
    t.send("!pinch 2 hold1 phase=end x=100 y=100");
    let out = t.send("!dblclick 0 all1 x=10 y=10");
    assert!(out.contains("!ack dblclick 0 handled=false"), "{out}");
}

#[test]
fn closing_asks_first() {
    let mut t = marking(Path::new("/none/a.png"));
    t.send("!change 0 marks1-1-0 data=one");
    let out = t.send("!close 0 w1");
    assert!(
        out.contains("+alert question1") && out.contains("parent=w1"),
        "{out}"
    );
    let out = t.send("!press 0 question1 button=cancel");
    assert!(
        out.contains("-alert question1") && !out.contains("-app-window w1"),
        "{out}"
    );
    t.send("!close 1 w1");
    let out = t.send("!press 1 question1 button=save");
    assert!(out.contains("read-only"), "{out}");
    let seq = asked(&t);
    let out = t.send(&format!(".save {seq} error=\"There is no space\""));
    assert!(
        out.contains("There is no space") && !out.contains("-app-window w1"),
        "{out}"
    );
    t.send("!press 2 question1 button=cancel !quit 0 main");
    assert!(t.2, "it still asks");
    t.send("!press 3 question1 button=save");
    let seq = asked(&t);
    let out = t.send(&format!(".save {seq} path=\"/none/a.png\" flattened"));
    assert!(out.contains("-app-window w1") && !t.2, "{out}");

    let mut t = marking(Path::new("/none/a.png"));
    t.send("!change 0 marks1-1-0 data=one !quit 0 main");
    let out = t.send("!press 1 question1 button=discard");
    assert!(out.contains("-state kept1-1") && !t.2, "{out}");
}

#[test]
fn other_files_and_copies() {
    let folder = folder("copies");
    for name in ["a.gif", "b.gif"] {
        std::fs::write(folder.join(name), "GIF").unwrap();
    }
    let mut t = marking(&folder.join("a.gif"));
    // Without marks, it is copied as it is.
    let out = t.send("!activate 0 do1-save-copy-m");
    assert!(
        out.contains("+file-dialog save1") && out.contains("name=\"a copy.gif\""),
        "{out}"
    );
    let to = folder.join("c.gif");
    t.send(&format!("!select 0 save1 paths=\"{}\"", to.display()));
    assert_eq!(std::fs::read(&to).unwrap(), b"GIF");

    // Nobody can write these with marks, so it is a PNG.
    t.send("!change 0 marks1-1-0 data=one");
    let out = t.send("!keydown 0 body1 key=s mod-ctrl");
    assert!(out.contains("name=\"a copy.png\""), "{out}");
    t.send(&format!(
        "!select 1 save1 paths=\"{}\"",
        folder.join("a copy.png").display()
    ));
    let seq = asked(&t);
    let out = t.send(&format!(
        ".save {seq} path=\"{}\" flattened",
        folder.join("a copy.png").display()
    ));
    assert!(out.contains("-state kept1-1"), "{out}");
    assert!(
        out.contains("data=one") && !out.contains(" edited"),
        "it can still be seen: {out}"
    );

    // Arrows are for marks, and the buttons ask.
    let out = t.send("!keydown 1 body1 key=ArrowRight");
    assert!(!out.contains("title="), "{out}");
    t.send("!change 1 marks1-1-0 data=two");
    let out = t.send("!press 1 do1-next");
    assert!(out.contains("+alert question1"), "{out}");
    let out = t.send("!press 2 question1 button=discard");
    assert!(
        out.contains("title=b.gif") && out.contains("+file-preview pic1-2-0"),
        "{out}"
    );
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn marks_from_before_a_crash() {
    let mut t = Test::new();
    t.0.ask();
    let out = t.send(
        "+state kept2-1 path=\"/none/a.pdf\" page=1 data=one \
         +state kept2-3 path=\"/none/a.pdf\" page=3 data=three \
         +state kept1-1 path=\"/none/b.pdf\" page=1 data=other",
    );
    assert!(out.contains("-file-dialog ask0"), "{out}");
    assert!(
        out.contains("+app-window w2") && out.contains("+app-window w1"),
        "{out}"
    );
    assert!(!out.contains("+app-window w3"), "{out}");
    let load = "type=application/pdf pages=3 sizes=\"200x300,200x300,200x300\"";
    t.send("!resize 0 stage2 width=500 height=400");
    let out = t.send(&format!("!load 0 pic2-1-0 {load}"));
    assert!(
        out.contains("+annotation-view marks2-1-0") && out.contains("data=one"),
        "{out}"
    );
    let out = t.send("!close 0 w2");
    assert!(out.contains("+alert question2"), "{out}");
    // Another file has that window already.
    let mut t = Test::new();
    t.0.open(vec!["/none/c.pdf".into()]);
    let out = t.send("+state kept1-1 path=\"/none/a.pdf\" page=1 data=one");
    assert!(
        out.contains("-state kept1-1") && out.contains("+state kept2-1"),
        "{out}"
    );
}

#[test]
fn printing() {
    let mut t = marking(Path::new("/none/a.pdf"));
    let out = t.send("!keydown 0 body1 key=p mod-ctrl");
    assert!(
        out.contains("+print-dialog print1") && out.contains(" path=\"/none/a.pdf\""),
        "{out}"
    );
    let out = t.send("!print 0 print1 printer=Office copies=1");
    assert!(out.contains("-print-dialog print1"), "{out}");
    // With marks, it is what one sees.
    t.send("!change 0 marks1-1-0 data=one");
    let out = t.send("!keydown 1 body1 key=p mod-ctrl");
    assert!(
        out.contains("?save") && !out.contains("+print-dialog") && !out.contains(" to="),
        "{out}"
    );
    let seq = asked(&t);
    let out = t.send(&format!(".save {seq} path=\"/tmp/x.pdf\""));
    assert!(
        out.contains("+print-dialog print1") && out.contains(" path=\"/tmp/x.pdf\""),
        "{out}"
    );
    assert!(out.contains(" edited"), "it isn't saved: {out}");
}

#[test]
fn cropping() {
    let folder = folder("crop");
    let (path, new) = (folder.join("a.png"), folder.join("new"));
    std::fs::write(&path, "old").unwrap();
    std::fs::write(&new, "new").unwrap();
    let mut t = marking(&path);
    let out = t.send("!keydown 0 body1 key=k mod-ctrl");
    assert!(
        out.contains("+image-picker crop1") && out.contains("format=png"),
        "{out}"
    );
    let select = format!(
        "!select 0 crop1 path=\"{}\" type=image/png width=1 height=1",
        new.display()
    );
    let out = t.send(&select);
    assert!(
        out.contains("-image-picker crop1") && out.contains("+alert question1"),
        "{out}"
    );
    assert_eq!(std::fs::read(&path).unwrap(), b"old");
    let out = t.send("!press 1 question1 button=replace");
    assert_eq!(std::fs::read(&path).unwrap(), b"new");
    assert!(!new.exists());
    assert!(
        out.contains("+file-preview pic1-1-0") && out.contains("modified=1"),
        "{out}"
    );

    std::fs::write(&new, "newer").unwrap();
    t.send("!keydown 1 body1 key=k mod-ctrl");
    t.send(&select);
    let out = t.send("!press 2 question1 button=copy");
    assert!(out.contains("name=\"a copy.png\""), "{out}");
    let copy = folder.join("a copy.png");
    let out = t.send(&format!("!select 1 save1 paths=\"{}\"", copy.display()));
    assert_eq!(std::fs::read(&copy).unwrap(), b"newer");
    assert!(out.contains("+app-window w2"), "{out}");
    std::fs::remove_dir_all(folder).unwrap();

    // Pages of paper can't be cropped.
    let mut t = marking(Path::new("/none/a.pdf"));
    let out = t.send("!keydown 0 body1 key=k mod-ctrl");
    assert!(!out.contains("+image-picker"), "{out}");
}

#[test]
fn sharing() {
    let mut t = marking(Path::new("/none/a.pdf"));
    let out = t.send("!press 0 do1-share seat=c:s");
    let share = "+share share1 parent=w1 paths=/none/a.pdf name=a.pdf seat=c:s";
    assert!(out.replace('"', "").contains(share), "{out}");
    assert!(t.send("!done 0 share1").contains("-share share1"));
    // With marks, it is what one sees, with a name that says what it is.
    t.send("!change 0 marks1-1-0 data=one");
    let out = t.send("!activate 0 do1-share-m");
    assert!(
        out.contains("?save") && !out.contains("+share") && !out.contains(" to="),
        "{out}"
    );
    let seq = asked(&t);
    let out = t.send(&format!(".save {seq} path=\"/tmp/x.pdf\""));
    let share = "+share share1 parent=w1 paths=/tmp/x.pdf name=a.pdf";
    assert!(out.replace('"', "").contains(share), "{out}");
    assert!(out.contains(" edited"), "it isn't saved: {out}");
}

#[test]
fn settings() {
    let folder = folder("settings");
    std::fs::write(folder.join("a.pdf"), "").unwrap();
    let mut t = Test::new();
    t.0.open(vec![folder.join("a.pdf")]);
    t.send("!change 0 preference-zoom value=actual !resize 0 stage1 width=500 height=400");
    t.send("!load 0 pic1-1-0 type=application/pdf pages=3 sizes=\"600x800,600x800,600x800\"");
    assert_eq!(t.0.windows[&1].zoom, Zoom::Times(1.0));
    assert!(t.0.windows[&1].has_sidebar());
    let out = t.send("!keydown 0 body1 key=\",\" mod-ctrl");
    assert!(out.contains("+app-window preferences"), "{out}");
    let out = t.send("!change 1 preference-in-pages checked=false");
    assert!(out.contains(".set preference-pages value=false"), "{out}");
    assert!(!t.0.windows[&1].has_sidebar());
    // For all windows, and the next time
    let out = t.send("!activate 0 do1-checks-m");
    assert!(out.contains(".set preference-checks value=false"), "{out}");
    assert!(out.contains("checks=false"), "{out}");
    assert!(
        out.contains("@menu-item do1-checks-m checked=false"),
        "{out}"
    );
    let out = t.send("!activate 1 do1-checks-m");
    assert!(
        out.contains("+file-preview") && !out.contains("checks=false"),
        "{out}"
    );
    t.send("!close 0 preferences !press 1 do1-close");
    assert!(!t.2);
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn without_a_file_on_a_phone() {
    let folder = folder("phone");
    std::fs::write(folder.join("a.png"), "").unwrap();
    let mut t = Test::new();
    t.0.ask();
    t.send("");
    let out = t.send("+appearance settings:look device=phone");
    assert!(
        out.contains("+app-window start ") && !out.contains("+file-dialog"),
        "{out}"
    );
    let out = t.send("!press 1 start-open");
    assert!(
        out.contains("+file-dialog ask0") && out.contains("parent=start"),
        "{out}"
    );
    t.send("!close 0 ask0");
    assert!(t.2, "one can still press Open");
    let path = folder.join("a.png");
    let out = t.send(&format!(
        "!press 0 start-open !select 1 ask0 paths=\"{}\"",
        path.display()
    ));
    assert!(
        out.contains("-app-window start") && out.contains("+app-window w1"),
        "{out}"
    );
    std::fs::remove_dir_all(folder).unwrap();
}
