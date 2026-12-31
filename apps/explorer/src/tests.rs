use super::*;
use byo::parser::parse;
use byo_kit::out::test_out;

#[test]
fn windows() {
    let (out, take) = test_out();
    let mut explorer = Explorer::new(out);
    let send = |explorer: &mut Explorer, text: &str| {
        let goes_on = parse(text).unwrap().into_iter().all(|c| explorer.update(c));
        (take(), goes_on)
    };
    explorer.open("/usr/bin".into());
    let (out, _) = send(&mut explorer, "+opener apps:opener");
    assert!(out.contains("+app-window w1 title=bin"), "{out}");
    assert!(
        out.contains("+file-browser files1 path=\"/usr/bin\""),
        "{out}"
    );
    // What is saved comes a bit later.
    let (late, _) = send(&mut explorer, "!change 0 opt-icon-size value=96");
    assert!(late.contains("@file-browser files1 icon-size=96"), "{late}");
    let (out, _) = send(&mut explorer, "!navigate 0 files1 path=\"/\"");
    assert!(out.contains("@app-window w1 title=Computer"), "{out}");
    let (out, _) = send(
        &mut explorer,
        "!open 0 files1 path=\"/a b\" from=\"1 2 3 4\"",
    );
    assert!(
        out.contains("?open 0 apps:opener paths=\"/a b\" from=\"1 2 3 4\""),
        "{out}"
    );
    let (out, _) = send(&mut explorer, ".open 0 error=no-app");
    assert!(out.contains("+notification note"), "{out}");
    let (out, _) = send(&mut explorer, "!keydown 0 body1 key=n mod-ctrl");
    assert!(out.contains("+file-browser files2 path=\"/\""), "{out}");
    assert!(out.contains("+menu bar2 window=w2"), "{out}");
    let (out, _) = send(&mut explorer, "!activate 0 do2-copy-path seat=c:s");
    assert!(out.contains(".do files2 name=copy-path seat=c:s"), "{out}");
    let (out, _) = send(&mut explorer, "!activate 1 do2-up");
    assert!(out.contains(".up files2"), "{out}");
    let (out, _) = send(&mut explorer, "!query 0 go2 text=\"/usr\"");
    assert!(
        out.contains("+command to2-0 label=usr detail=\"/usr\""),
        "{out}"
    );
    let (out, _) = send(&mut explorer, "!activate 9 to2-0");
    assert!(out.contains(".navigate files2 path=\"/usr\""), "{out}");
    let (out, _) = send(
        &mut explorer,
        "!options 0 files2 view=list sort=size descending=true info=false",
    );
    assert!(out.contains(".set opt-view value=list"), "{out}");
    assert!(!out.contains("opt-widths"), "{out}");
    let (out, _) = send(&mut explorer, "!keydown 5 body2 key=n mod-ctrl");
    assert!(
        out.contains("view=list") && !out.contains("view=grid"),
        "{out}"
    );
    send(&mut explorer, "!close 1 w3");
    // It goes on without windows, until it is told to end.
    send(&mut explorer, "!close 0 w1");
    let (out, _) = send(&mut explorer, "!activate 2 main");
    assert!(out.contains("!ack activate 2 handled=false"), "{out}");
    let (_, goes_on) = send(&mut explorer, "!keydown 1 body2 key=w mod-ctrl");
    assert!(goes_on && explorer.windows.is_empty());
    let (out, _) = send(&mut explorer, "!activate 3 main");
    assert!(out.contains("+app-window w4 title="), "{out}");
    let (out, _) = send(&mut explorer, "!open 1 main paths=\"/usr\n/etc\"");
    assert!(
        out.contains("w5 title=usr") && out.contains("w6 title=etc"),
        "{out}"
    );
    let (out, _) = send(&mut explorer, "!open 2 main paths=\"/x/a.zip\n/x/b.txt\"");
    assert!(out.contains(".open files7 path=\"/x/a.zip\""), "{out}");
    assert!(out.contains(".reveal files8 path=\"/x/b.txt\""), "{out}");
    // Another window with what is in an archive
    send(
        &mut explorer,
        "!navigate 1 files7 path=\"archive:/x/a.zip/docs\" name=docs",
    );
    let (out, _) = send(&mut explorer, "!keydown 6 body7 key=n mod-ctrl");
    assert!(out.contains("archive:/x/a.zip/docs"), "{out}");
    assert!(out.contains("+app-window w9 title=docs"), "{out}");
    assert!(!send(&mut explorer, "!quit 0 main").1);
}

fn explorer() -> (Explorer, impl FnMut(&mut Explorer, &str) -> String) {
    let (out, take) = test_out();
    let mut explorer = Explorer::new(out);
    explorer.open("/usr/bin".into());
    take();
    let send = move |explorer: &mut Explorer, text: &str| {
        for command in parse(text).unwrap() {
            assert!(explorer.update(command));
        }
        take()
    };
    (explorer, send)
}

/// The numbers of the tabs in each window
fn tabs(explorer: &Explorer) -> Vec<Vec<u64>> {
    let of = |w: &Window| w.tabs.iter().map(|t| t.number).collect();
    explorer.windows.iter().map(of).collect()
}

#[test]
fn new_and_closed_tabs() {
    let (mut explorer, mut send) = explorer();
    let out = send(&mut explorer, "!activate 0 do1-new-tab");
    assert!(out.contains("@tab-view tabs1 {"), "{out}");
    assert!(out.contains("+tab tab1-2 label=bin"), "{out}");
    assert!(
        out.contains("+file-browser files2 path=\"/usr/bin\""),
        "{out}"
    );
    assert!(
        out.contains("active=tab1-2 order=\"tab1-1 tab1-2\""),
        "{out}"
    );
    // The menu is about the one that is shown.
    let out = send(&mut explorer, "!activate 1 do1-copy-path");
    assert!(out.contains(".do files2 name=copy-path"), "{out}");
    let out = send(&mut explorer, "!navigate 0 files1 path=\"/etc\"");
    assert!(out.contains("@tab tab1-1 label=etc"), "{out}");
    assert!(out.contains("@app-window w1 title=bin"), "{out}");
    let out = send(&mut explorer, "!select 0 tab1-1 seat=c:s");
    assert!(out.contains("active=tab1-1"), "{out}");
    assert!(
        out.contains("@app-window w1 title=etc path=\"/etc\""),
        "{out}"
    );
    assert!(out.contains(".focus files1 seat=c:s"), "{out}");

    // A folder from it comes next to it.
    let out = send(&mut explorer, "!new-tab 0 files1 path=\"/usr\" name=usr");
    assert!(out.contains("+tab tab1-3 label=usr"), "{out}");
    assert_eq!(tabs(&explorer), [[1, 3, 2]]);
    send(&mut explorer, "!keydown 0 body1 key=Tab mod-ctrl");
    let out = send(&mut explorer, "!select 1 tab1-2");
    assert!(out.contains("active=tab1-2"), "{out}");
    let out = send(&mut explorer, "!select 2 tab1-1");
    assert!(out.contains("active=tab1-1"), "{out}");
    send(&mut explorer, "!select 3 tab1-3");

    let shown = "!options 0 files3 view=list sort=size descending=true info=false";
    send(&mut explorer, shown);
    send(&mut explorer, "!options 1 files1 view=grid sort=name");
    let out = send(&mut explorer, "!keydown 1 body1 key=w mod-ctrl");
    assert!(out.contains("-tab tab1-3"), "{out}");
    assert!(out.contains("active=tab1-2"), "{out}");
    let out = send(&mut explorer, "!keydown 2 body1 key=T mod-ctrl mod-shift");
    assert!(
        out.contains("+tab tab1-4 label=usr") && out.contains("view=list"),
        "as it was: {out}"
    );
    assert_eq!(tabs(&explorer), [[1, 4, 2]]);

    // A whole window comes back, one after the other.
    let out = send(&mut explorer, "!activate 5 do1-close");
    assert!(out.contains("-app-window w1"), "{out}");
    let out = send(&mut explorer, "!activate 6 do1-reopen");
    assert!(out.contains("+app-window w2 title=etc"), "{out}");
    send(&mut explorer, "!activate 7 do2-reopen");
    send(&mut explorer, "!activate 8 do2-reopen");
    send(&mut explorer, "!activate 9 do2-reopen");
    let names: Vec<_> = explorer.windows[0].tabs.iter().map(|t| &*t.title).collect();
    assert_eq!(names, ["etc", "usr", "bin"]);
}

#[test]
fn tabs_in_other_windows() {
    let (mut explorer, mut send) = explorer();
    send(&mut explorer, "!new 0 tabs1 !new 1 tabs1");
    let out = send(
        &mut explorer,
        "!move 0 tab1-3 index=0 order=\"tab1-3 tab1-1 tab1-2\"",
    );
    assert!(out.contains("order=\"tab1-3 tab1-1 tab1-2\""), "{out}");
    let out = send(&mut explorer, "!detach 0 tab1-3 x=500 y=400");
    assert!(
        out.contains("+app-window w2 ") && out.contains("x=400 y=380"),
        "{out}"
    );
    // The browser itself moves, before its old tab goes.
    let moved = out.find("+file-browser files3 ").expect("it is there");
    let gone = out.find("-tab tab1-3").expect("it is gone");
    assert!(moved < gone && !out.contains("-file-browser"), "{out}");
    assert!(out.contains("window=w2"), "{out}");
    assert_eq!(tabs(&explorer), [vec![1, 2], vec![3]]);
    // The only one stays where it is.
    let out = send(&mut explorer, "!detach 1 tab2-3");
    assert!(!out.contains("+app-window"), "{out}");

    let out = send(&mut explorer, "!attach 0 tabs2 tab=tab1-1 index=0");
    assert!(
        out.contains("+tab tab2-1 ") && out.contains("-tab tab1-1"),
        "{out}"
    );
    assert_eq!(tabs(&explorer), [vec![2], vec![1, 3]]);
    let out = send(
        &mut explorer,
        "!attach 1 tabs1 tab=tab2-1 !attach 2 tabs1 tab=tab2-3",
    );
    assert!(out.contains("-app-window w2"), "{out}");
    assert_eq!(tabs(&explorer), [[2, 1, 3]]);
    assert!(explorer.closed.is_empty(), "nothing was closed");
}

#[test]
fn dragging_over_tabs() {
    let (mut explorer, mut send) = explorer();
    send(&mut explorer, "!new 0 tabs1");
    let over = "body1 target=controls:explorer_-tabs1-tv-n-tab1-1 drag=files:drag1 seat=c:s";
    let files = "types=\"text/uri-list,image/png\" action=copy";
    let out = send(&mut explorer, &format!("!dragover 0 {over} {files}"));
    assert!(out.contains("handled=true action=move"), "{out}");
    let out = send(&mut explorer, &format!("!dragover 1 {over} {files} chosen"));
    assert!(
        out.contains("action=copy") && !out.contains("active="),
        "{out}"
    );
    explorer.over = Some((1, Instant::now() - std::time::Duration::from_secs(1)));
    let out = send(&mut explorer, &format!("!dragover 2 {over} {files}"));
    assert!(out.contains("active=tab1-1"), "{out}");
    let out = send(&mut explorer, &format!("!drop 0 {over} {files} chosen x=4"));
    assert!(out.contains(".drop files1 "), "{out}");
    assert!(
        out.contains("drag=files:drag1") && out.contains("action=copy chosen"),
        "{out}"
    );
    // Something else, and somewhere else
    let out = send(
        &mut explorer,
        &format!("!dragover 3 {over} types=text/plain"),
    );
    assert!(out.contains("handled=false"), "{out}");
    let out = send(
        &mut explorer,
        &format!("!dragover 4 body1 target=files:v1-p1 drag=files:drag1 {files}"),
    );
    assert!(out.contains("handled=false"), "{out}");
}

#[test]
fn settings() {
    let (out, take) = test_out();
    let mut explorer = Explorer::new(out);
    let mut send = |text: &str| {
        let all = parse(text).unwrap().into_iter();
        all.for_each(|c| assert!(explorer.update(c)));
        take()
    };
    let out = send("!action 0 main name=settings");
    assert!(out.contains("+app-window preferences"), "{out}");
    assert!(!out.contains("+app-window w1"), "{out}");
    let out = send("!press 0 preference-in-start-folder !select 0 preferences-ask paths=\"/usr\"");
    assert!(
        out.contains(".set preference-start-folder value=\"/usr\""),
        "{out}"
    );
    let out = send("!close 1 preferences !action 1 main name=new");
    assert!(out.contains("+file-browser files1 path=\"/usr\""), "{out}");
}

#[test]
fn going_to_a_folder() {
    let (out, take) = test_out();
    let mut explorer = Explorer::new(out);
    let mut send = |text: &str| {
        for command in parse(text).unwrap() {
            explorer.update(command);
        }
        take()
    };
    send("!open 0 main paths=/usr");
    let out = send("!activate 0 do1-goto seat=c:s");
    assert!(out.contains("+alert goto1"), "{out}");
    assert!(
        out.contains("parent=w1") && out.contains("seat=c:s"),
        "{out}"
    );
    let out = send("!press 0 goto1 button=go text=\"/no such folder\" seat=c:s");
    assert!(
        out.contains("-alert goto1") && !out.contains(".navigate"),
        "{out}"
    );
    assert!(out.contains("There is no folder with this path."), "{out}");
    // From where one is
    let out = send("!press 1 goto1 button=go text=bin seat=c:s");
    assert!(
        out.contains(".navigate files1 path=\"/usr/bin\" seat=c:s"),
        "{out}"
    );
    let out = send("!press 2 goto1 button=go text=\"remote://nas/srv\"");
    assert!(
        out.contains(".navigate files1 path=remote://nas/srv"),
        "{out}"
    );
    let out = send("!press 3 goto1 button=cancel text=/");
    assert!(
        !out.contains(".navigate") && !out.contains("+alert"),
        "{out}"
    );
    let out = send("!activate 1 do1-downloads");
    assert!(out.contains(".navigate files1 path="), "{out}");
}
