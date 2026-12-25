use super::*;

fn panel() -> Panel<Vec<u8>> {
    let mut panel = Panel::new(Vec::new(), None);
    panel.start();
    panel.draw();
    sent(&mut panel);
    panel
}

fn sent(panel: &mut Panel<Vec<u8>>) -> String {
    let data = String::from_utf8(std::mem::take(&mut panel.out)).unwrap();
    // All of it has to be valid.
    for part in data.split("\x1b_B").skip(1) {
        let part = part.strip_suffix("\x1b\\").unwrap();
        parse(part).unwrap_or_else(|e| panic!("{e}: {part}"));
    }
    data.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn feed(panel: &mut Panel<Vec<u8>>, commands: &str, now: Instant) -> String {
    panel.update(parse(commands).unwrap(), now);
    panel.expire(now);
    panel.draw();
    sent(panel)
}

#[test]
fn notifications_expire_unless_someone_looks() {
    let (mut panel, start) = (panel(), Instant::now());
    let at = |seconds| start + Duration::from_secs(seconds);
    let note = "+notification a:n summary=Hi default { +action a:b label='Do it' }";
    let out = feed(&mut panel, note, start);
    assert!(
        out.contains("content=\"Do it\"") && out.contains("+view bell"),
        "{out}"
    );
    let out = feed(&mut panel, "!pointerenter 0 note-1", at(5));
    assert_eq!(out, "\x1b_B !ack pointerenter 0 handled=true \x1b\\");
    feed(&mut panel, "!ack x 0", at(20));
    assert!(panel.popups.contains_key("a:n"));
    feed(&mut panel, "!pointerleave 0 note-1", at(20));
    let out = feed(&mut panel, "!ack x 0", at(22));
    assert!(
        out.contains("-view note-1") && !out.contains("!close"),
        "{out}"
    );

    // It is still in the list.
    let out = feed(&mut panel, "!click 0 bell", at(23));
    assert!(out.contains("+view note-1"), "{out}");
    let out = feed(&mut panel, "!click 1 note-1 seat=compositor:seat", at(23));
    assert!(
        out.contains("!activate 0 a:n seat=compositor:seat"),
        "{out}"
    );
    let out = feed(&mut panel, "!click 2 action-2 !click 3 close-1", at(23));
    assert!(out.contains("!activate 1 a:b"), "{out}");
    assert!(out.contains("!close 0 a:n reason=dismissed"), "{out}");
    let out = feed(&mut panel, "-notification a:n", at(23));
    assert!(
        out.contains("-view note-1") && out.contains("-view bell"),
        "{out}"
    );
    assert!(!panel.is_list_open && panel.numbers.is_empty());

    let notes = "+notification a:c summary=x timeout=1500 transient
        +notification a:d summary=y urgency=critical";
    feed(&mut panel, notes, at(30));
    let out = feed(&mut panel, "!ack x 0", at(32));
    assert!(out.contains("!close 1 a:c reason=expired"), "{out}");
    assert!(panel.popups.contains_key("a:d"));
}

#[test]
fn menus_of_tray_items() {
    let (mut panel, now) = (panel(), Instant::now());
    let out = feed(&mut panel, "+tray-item a:t title=cloud has-menu", now);
    assert!(
        out.contains("+view tray-1") && out.contains("content=C"),
        "{out}"
    );
    let out = feed(&mut panel, "!pointerdown 0 tray-1 button=2", now);
    assert!(out.contains("!open-menu 0 a:t"), "{out}");
    let menu = "@tray-item a:t { +menu a:m {
        +menu-item a:i label=More submenu { +menu-item a:q label=Quit } } }";
    let out = feed(&mut panel, menu, now);
    assert!(out.contains("+popup menu menu=a:m at=tray-1"), "{out}");
    let out = feed(&mut panel, "!close 0 menu reason=done", now);
    assert!(out.contains("-popup menu"), "{out}");
    assert!(out.contains("!close-menu 0 a:t"), "{out}");
    let out = feed(
        &mut panel,
        "!scroll 0 tray-1 delta-y=20 !scroll 1 tray-1 delta-y=45",
        now,
    );
    assert!(out.contains("!scroll 0 a:t delta-y=2"), "{out}");
}

#[test]
fn what_plays_is_shown() {
    let (mut panel, now) = (panel(), Instant::now());
    let players = "+media-player a:p title=Song artist=Ana status=playing can='pause next'
        +media-player a:o title=Other status=paused can=play";
    let out = feed(&mut panel, players, now);
    assert!(
        out.contains("Ana – Song") && !out.contains("Other"),
        "{out}"
    );
    let out = feed(&mut panel, "!click 0 play-1 !click 1 next-1", now);
    assert!(
        out.contains("!play-pause 0 a:p") && out.contains("!next 0 a:p"),
        "{out}"
    );
    let out = feed(&mut panel, "@media-player a:p status=stopped", now);
    assert!(
        out.contains("Other") && out.contains("-view player-1"),
        "{out}"
    );
    let out = feed(&mut panel, "!click 2 scheme", now);
    assert!(out.contains("@appearance look color-scheme=light"), "{out}");
}

#[test]
fn the_power_menu() {
    let (mut panel, now) = (panel(), Instant::now());
    let out = feed(&mut panel, "!click 0 power seat=c:s", now);
    assert!(out.contains("+popup power-menu at=power seat=c:s"), "{out}");
    let out = feed(&mut panel, "!activate 0 do-1", now);
    assert!(out.contains("?end 0 orchestrator:session"), "{out}");
    let out = feed(&mut panel, "!activate 1 do-3", now);
    assert!(
        out.contains("?start 1 orchestrator:session command=\"systemctl poweroff\" foreign"),
        "{out}"
    );
    let out = feed(&mut panel, "!close 0 power-menu", now);
    assert!(out.contains("-popup power-menu"), "{out}");
}

#[test]
fn menu_bars() {
    let (mut panel, now) = (panel(), Instant::now());
    let mut feed = |commands: &str| feed(&mut panel, commands, now);
    // Both an app and someone else have one.
    feed(
        "+window-info w:1 window=a:main app-id=org.x.A active
         +window-info w:2 window=a:about app-id=org.x.A parent=a:main
         +menu m:app window=a:main standard=app label=Aa { +menu-item m:quit label=Quit }
         +menu m:window window=a:main standard=window label=Window
         +menu m:bar window=a:main priority=-1 { +menu-item m:f label=Wrong }",
    );
    let out = feed(
        "+menu a:bar window=main { +menu-item a:f label=File { +menu-item a:n label=New }
            +menu-item a:e label=Edit }",
    );
    assert!(out.contains("content=File"), "{out}");
    assert!(!out.contains("+view title-3 "), "it is as before: {out}");
    let shown = |out: &str| {
        let parts = out.split("content=").skip(1);
        let words = parts.map(|p| p.split(' ').next().unwrap().to_owned());
        words.collect::<Vec<_>>()
    };
    let out = feed("-window-info w:1");
    assert!(out.contains("-view title-"), "{out}");
    let out = feed("+window-info w:1 window=a:main app-id=org.x.A @window-info w:2 active");
    assert_eq!(
        shown(&out),
        ["Aa", "File", "Edit", "Window"],
        "a dialog has the same"
    );

    let title = |out: &str, label: &str| {
        let at = out.find(&format!("content={label} ")).unwrap();
        let start = out[..at].rfind("+view title-").unwrap() + "+view title-".len();
        out[start..].split(' ').next().unwrap().to_owned()
    };
    let (file, edit) = (title(&out, "File"), title(&out, "Edit"));
    let out = feed(&format!("!pointerdown 0 title-{file} button=0 seat=c:s"));
    let popup = format!("+popup drop-{file} menu=a:f at=title-{file} bar=\"title-");
    assert!(out.contains(&popup) && out.contains("seat=c:s"), "{out}");
    let out = feed(&format!("!switch 0 drop-{file} to=p:title-{edit}"));
    assert!(
        out.contains(&format!("-popup drop-{file} +popup drop-{edit}")),
        "{out}"
    );
    // The old one says goodbye.
    let out = feed(&format!("!close 0 drop-{file}"));
    assert!(!out.contains("-popup"), "{out}");
    let out = feed(&format!("!close 1 drop-{edit}"));
    assert!(out.contains(&format!("-popup drop-{edit}")), "{out}");
    let out = feed("!activate 0 menu-key");
    assert!(out.contains("+popup drop-"), "{out}");
    let out = feed("@window-info w:2 ~active");
    assert!(out.contains("-popup drop-"), "{out}");
}
