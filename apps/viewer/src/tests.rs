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
    assert!(out.contains("1000 × 400") && out.contains("50 %"), "{out}");

    // The middle stays when it gets larger.
    let out = t.send("!press 0 do1-larger");
    assert!(
        out.contains("67 %") && out.contains(".scroll-to stage1 x=85"),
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
