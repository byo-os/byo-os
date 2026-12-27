use super::*;

fn panel() -> Panel<Vec<u8>> {
    let mut panel = Panel::new(Vec::new());
    panel.start();
    panel.draw();
    sent(&mut panel);
    panel
}

fn sent(panel: &mut Panel<Vec<u8>>) -> String {
    let data = String::from_utf8(std::mem::take(&mut panel.out)).unwrap();
    // All of it has to be valid.
    for part in data.split("\x1b_B").skip(1) {
        // The logo comes after the first one.
        let (part, _) = part.split_once("\x1b\\").unwrap();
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
    feed(&mut panel, "+appearance s:look color-scheme=dark", now);
    let out = feed(&mut panel, "!click 2 scheme", now);
    assert!(out.contains(".set s:look color-scheme=light"), "{out}");
}

#[test]
fn the_system_menu() {
    let (mut panel, now) = (panel(), Instant::now());
    let mut feed = |commands: &str| feed(&mut panel, commands, now);
    let out = feed("+appearance s:look color-scheme=light");
    assert!(out.contains("$img(3)"), "{out}");
    let out = feed("!change 0 logo value=color type=string");
    assert!(out.contains("$img(1)"), "{out}");
    let out = feed("!pointerdown 0 title-0 button=0 seat=c:s");
    assert!(
        out.contains("+popup drop-0 at=title-0 bar=title-0 seat=c:s {"),
        "{out}"
    );
    let out = feed("!activate 0 sys-about !close 0 drop-0");
    assert!(out.contains("command=byo-about name=about"), "{out}");
    assert!(out.contains("-popup drop-0"), "{out}");
    feed("+window-info w:1 window=app-about:w title=x");
    let out = feed("!activate 1 sys-about");
    assert!(out.contains(".activate app-about:w"), "{out}");

    assert!(feed(".choose panel:system name=off").contains("Shut down the computer?"));
    feed("!click 0 ask-no");
    let out = feed("!activate 2 sys-off");
    assert!(
        out.contains("+app-window ask") && !out.contains("poweroff"),
        "{out}"
    );
    let out = feed("!keydown 0 ask-body key=Escape");
    assert!(
        out.contains("-app-window ask") && !out.contains("?start"),
        "{out}"
    );
    let out = feed("!activate 3 sys-logout !click 0 ask-yes");
    assert!(out.contains("?end 1 orchestrator:session"), "{out}");
}

#[test]
fn forcing_apps_to_quit() {
    let (mut panel, now) = (panel(), Instant::now());
    let mut feed = |commands: &str| feed(&mut panel, commands, now);
    feed(
        "+window-info w:1 window=app-n:main title=Notes +window-info w:2 window=wayland:w1 title=B pid=77
         +window-info w:3 window=wayland:w2 title=C pid=77 +process orchestrator:app-n not-responding",
    );
    let out = feed("!activate 0 force-key");
    assert!(out.contains("Notes (not responding)"), "{out}");
    assert!(
        out.contains("+view app1 ") && !out.contains("+view app2 "),
        "{out}"
    );
    let out = feed("!click 0 app1 !click 1 force-do");
    assert!(out.contains("command=\"kill -9 77\""), "{out}");
    let out = feed("-window-info w:2 -window-info w:3");
    assert!(
        out.contains("-view app1") && out.contains("force-do disabled"),
        "{out}"
    );
    let out = feed("!keydown 0 force-body key=ArrowDown !keydown 1 force-body key=Enter");
    assert!(out.contains("process=orchestrator:app-n force"), "{out}");
    // Apps are there once, also without windows.
    let out = feed(
        "-window-info w:1
         +application a:x name=Xylo app-id=org.x.Xylo running +application a:y name=Yak running
         +window-info w:4 window=wayland:w4 app-id=xylo title=A pid=80
         +window-info w:5 window=wayland:w5 app-id=xylo title=B pid=81",
    );
    assert!(
        out.contains("content=Xylo") && out.contains("content=Yak"),
        "{out}"
    );
    let out = feed("!click 2 app0 !click 3 force-do");
    assert!(out.contains("a:x force") && !out.contains("kill"), "{out}");
    feed("+application a:p app-id=org.byo.About");
    let out = feed("!activate 5 sys-about");
    assert!(out.contains("?launch") && out.contains(" a:p"), "{out}");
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

#[test]
fn tasks() {
    let (mut panel, start) = (panel(), Instant::now());
    let at = |ms| start + Duration::from_millis(ms);
    let task = "+task files:job1 title=Copying unit=bytes done=0 total=1000000 can='pause cancel'";
    let out = feed(&mut panel, task, start);
    assert!(
        out.contains("+view tasks ") && !out.contains("+view task-1"),
        "{out}"
    );
    let out = feed(&mut panel, "!click 0 tasks", at(100));
    assert!(
        out.contains("+view task-1") && out.contains("+view behind"),
        "{out}"
    );
    // They are all in one card.
    assert!(out.contains("@view tasks-list {"), "{out}");
    let mut out = String::new();
    for i in 1..=5 {
        let done = format!("@task files:job1 done={}", i * 100_000);
        out = feed(&mut panel, &done, at(i * 1000));
    }
    let details = "500 KB of 1.0 MB · 100 KB/s · a few seconds left";
    assert!(out.contains(details), "{out}");
    // It isn't taken away while someone may be about to press something.
    assert!(!out.contains("-view task-1"), "{out}");
    let out = feed(
        &mut panel,
        "!click 1 hold-1 seat=c:s !click 2 end-1",
        at(5100),
    );
    assert!(
        out.contains("!pause 0 files:job1 seat=c:s") && out.contains("!cancel 0"),
        "{out}"
    );
    let out = feed(&mut panel, "@task files:job1 state=paused", at(5200));
    assert!(
        out.contains("· paused") && out.contains("play.fill"),
        "{out}"
    );
    feed(
        &mut panel,
        "!click 3 hold-1 !pointerdown 0 behind",
        at(5300),
    );

    // It is shown once it is done, for a while.
    let out = feed(&mut panel, "@task files:job1 state=done", at(6000));
    assert!(
        out.contains("+view task-1") && out.contains("content=Done"),
        "{out}"
    );
    let out = feed(&mut panel, "!ack x 0", at(13000));
    assert!(out.contains("-view task-1"), "{out}");
    assert!(out.contains("!close 0 files:job1 reason=expired"), "{out}");
    let out = feed(&mut panel, "-task files:job1", at(13100));
    assert!(out.contains("-view tasks"), "{out}");
}

#[test]
fn volume_and_networks() {
    let (mut panel, start) = (panel(), Instant::now());
    let at = |ms| start + Duration::from_millis(ms);
    let objects = "+audio-device h:s1 name=Loud direction=output volume=0.5 chosen
                   +radio h:wifi kind=wifi on +network h:n1 kind=wifi name=Home state=connected
                   +battery h:b level=15 state=discharging left=3900";
    let out = feed(&mut panel, objects, start);
    assert!(
        out.contains("+view controls") && out.contains("15 %"),
        "{out}"
    );
    let out = feed(
        &mut panel,
        "!activate 0 key-louder !activate 1 key-louder",
        at(0),
    );
    assert!(
        out.contains(".set h:s1 volume=0.55") && out.contains("volume=0.6"),
        "{out}"
    );
    assert!(
        out.contains("+view hint ") && out.contains("width=\"60%\""),
        "{out}"
    );
    feed(
        &mut panel,
        "+audio-device h:s1 name=Loud direction=output volume=0.6 chosen",
        at(50),
    );
    let out = feed(&mut panel, "!ack x 0", at(1500));
    assert!(out.contains("-view hint"), "{out}");
    let out = feed(&mut panel, "!click 0 controls", at(1600));
    assert!(
        out.contains("+view ctl ") && out.contains("content=Home"),
        "{out}"
    );
    assert!(out.contains("1 h 5 min left"), "{out}");
    let out = feed(&mut panel, "!input 0 ctl-volume value=0.2", at(1700));
    assert!(out.contains(".set h:s1 volume=0.2"), "{out}");
    assert!(
        out.contains("value=0.2") && !out.contains("-view ctl"),
        "{out}"
    );
    let out = feed(&mut panel, "!change 0 ctl-wifi checked=false", at(1800));
    assert!(out.contains(".set h:wifi on=false"), "{out}");
    let out = feed(&mut panel, "!pointerdown 0 behind", at(1900));
    assert!(out.contains("-view ctl"), "{out}");
}

#[test]
fn the_clock_opens_a_calendar() {
    let (mut panel, now) = (panel(), Instant::now());
    panel.calendar.now = "2026-12-24T12:00".parse().unwrap();
    feed(&mut panel, "!change 0 first-day value=monday", now);
    let out = feed(&mut panel, "!click 0 time", now);
    assert!(
        out.contains("?events 0 calendar:all from=2026-11-30 to=2027-01-11"),
        "{out}"
    );
    assert!(
        out.contains("+view cal ") && out.contains("No events"),
        "{out}"
    );
    let events =
        ".events 0 count=3 ids=\"a\\nb\\nc\" at=\"\\n\\n\" calendars=\"in-w\\nin-w\\nin-w\"
        titles=\"Over\\nDinner\\nTrip\" places=\"\\n\\n\"
        starts=\"2026-12-24T09:00\\n2026-12-24T18:00\\n2026-12-25\"
        ends=\"2026-12-24T10:00\\n2026-12-24T21:00\\n2026-12-27\"
        +calendar calendar:in-w color='#123456'";
    let out = feed(&mut panel, events, now);
    assert!(
        out.contains("content=Dinner") && !out.contains("content=Over"),
        "{out}"
    );
    assert!(
        out.contains("content=Tomorrow") && out.contains("\"#123456\""),
        "{out}"
    );
    // Other days only have their own.
    let out = feed(&mut panel, "!click 1 cal-day-26", now);
    assert!(
        out.contains("content=\"Saturday, 26 December\"") && !out.contains("content=Dinner"),
        "{out}"
    );
    let out = feed(&mut panel, "!press 0 cal-next", now);
    assert!(out.contains("from=2026-12-28"), "{out}");
    assert!(out.contains("content=\"January 2027\""), "{out}");
    let out = feed(&mut panel, "!press 1 cal-app", now);
    assert!(
        out.contains("?open") && out.contains("byo-calendar:2027-01-01"),
        "{out}"
    );
    assert!(out.contains("-view cal"), "{out}");
}

#[test]
fn the_weather() {
    let (mut panel, now) = (panel(), Instant::now());
    let place =
        "+weather weather:all version=1 place=place-1 temperature=-3 icon=\"sf:cloud.snow.fill\"
        credit=\"Weather data from MET Norway\"";
    // Nobody has said yet whether it should be there.
    let out = feed(&mut panel, place, now);
    assert!(!out.contains("weather-viewer"), "{out}");
    let out = feed(&mut panel, "!change 0 show-weather value=true", now);
    assert!(
        out.contains("+weather-viewer weather-viewer") && out.contains("content=−3°"),
        "{out}"
    );
    let out = feed(&mut panel, "!click 0 weather", now);
    assert!(
        out.contains("?forecast 0 weather:all") && out.contains("+view wx "),
        "{out}"
    );
    let answer = ".forecast 0 place=place-1 label=Oslo state=ok temperature=-3 text=Snow
        hours=\"2026-12-24T12:00\\n2026-12-24T13:00\" hour-temperatures=\"-3\\n-4\"
        hour-icons=\"sf:a\\nsf:b\"";
    let out = feed(&mut panel, answer, now);
    for part in [
        "content=Oslo",
        "content=13:00",
        "content=−4°",
        "from MET Norway",
    ] {
        assert!(out.contains(part), "{part}: {out}");
    }
    let out = feed(&mut panel, "!press 0 wx-app", now);
    assert!(
        out.contains("url=byo-weather:place-1") && out.contains("-view wx"),
        "{out}"
    );
    // It can be hidden, and is without a place.
    let out = feed(&mut panel, "!change 1 show-weather value=false", now);
    assert!(
        out.contains("-weather-viewer weather-viewer") && out.contains("-view weather"),
        "{out}"
    );
    feed(&mut panel, "!change 2 show-weather value=true", now);
    let out = feed(
        &mut panel,
        "+weather weather:all version=2 state=empty",
        now,
    );
    assert!(out.contains("-weather-viewer weather-viewer"), "{out}");
}

#[test]
fn windows_and_spaces() {
    let (mut panel, now) = (panel(), Instant::now());
    let mut feed =
        |commands: &str, ms: u64| feed(&mut panel, commands, now + Duration::from_millis(ms));
    let out = feed(
        "+window-manager w:manager
         +space w:space-1 number=1 name=\"Desktop 1\" order=0 current",
        0,
    );
    assert!(out.contains("+view windows ") && !out.contains("+view spaces "));
    feed(
        "+window-info w:a window=a:main title=A mode=floating active",
        0,
    );
    let out = feed("!click 0 windows seat=c:s", 0);
    assert!(out.contains("+popup windows-menu at=windows seat=c:s {"));
    assert!(
        out.contains("win-space-1 label=\"Desktop 1\" type=radio checked"),
        "{out}"
    );
    let out = feed(
        "!activate 0 win-show-desktop seat=c:s !close 0 windows-menu",
        0,
    );
    assert!(out.contains(".show-desktop w:manager seat=c:s"), "{out}");
    assert!(out.contains("-popup windows-menu"), "{out}");
    let out = feed("!activate 1 win-fullscreen", 0);
    assert!(out.contains(".fullscreen a:main"), "{out}");

    // With several, there is a mark for each.
    let out = feed("+space w:space-2 number=2 name=X order=1 window=a:main", 0);
    assert!(out.contains("+view spaces "), "{out}");
    let number = out.split("+view space-").nth(3).unwrap();
    let number = number.split(' ').next().unwrap().to_owned();
    let out = feed(&format!("!click 1 space-{number} seat=c:s"), 0);
    assert!(out.contains(".activate w:space-2 seat=c:s"), "{out}");
    // Scrolling goes one further, however long it goes on.
    let out = feed(
        "!scroll 0 windows delta-x=40 !scroll 1 windows delta-x=90",
        0,
    );
    assert_eq!(out.matches(".next-space w:manager").count(), 1, "{out}");
}

#[test]
fn the_bar_hides() {
    let (mut panel, now) = (panel(), Instant::now());
    let mut feed =
        |commands: &str, ms: u64| feed(&mut panel, commands, now + Duration::from_millis(ms));
    // It is behind what fills the screen, until the pointer is at the edge.
    let out = feed("+space w:space-2 number=2 order=0 window=a:b current", 0);
    assert!(
        out.contains("translate-y=-36") && out.contains("+view edge "),
        "{out}"
    );
    feed("!pointerenter 0 edge", 10);
    let out = feed("!ack x 0", 200);
    assert!(
        out.contains("@view bar order=650000 translate-y=0 "),
        "{out}"
    );
    feed("!pointerleave 0 edge !pointerenter 0 bar", 300);
    assert!(!feed("!ack x 0", 2000).contains("@view bar"));
    // It stays for as long as something of it is open.
    feed("!click 0 time", 2000);
    feed("!pointerleave 0 bar", 2100);
    assert!(!feed("!ack x 0", 2700).contains("translate-y=-36"));
    feed("!click 1 time", 2800);
    let out = feed("!ack x 0", 3400);
    assert!(out.contains("translate-y=-36"), "{out}");
    let out = feed("-space w:space-2", 3500);
    assert!(out.contains("-view edge") && out.contains("order=550000 translate-y=0"));

    let out = feed("!change 0 hide value=always", 3600);
    assert!(out.contains("+reserve space side=top") && out.contains("+view edge "));
    let out = feed("!change 1 hide value=never", 3700);
    assert!(out.contains("+reserve space top=32 always"), "{out}");
}

#[test]
fn the_bar_over_the_full_screen() {
    let (mut panel, now) = (panel(), Instant::now());
    let mut feed =
        |commands: &str, ms: u64| feed(&mut panel, commands, now + Duration::from_millis(ms));
    feed("+space w:space-2 number=2 order=0 window=a:b current", 0);
    // The pointer goes out of the window that the desktop is in, so it was at the edge.
    feed("!pointerenter 0 edge client-x=5 client-y=1", 10);
    let out = feed("!pointerleave 0 edge client-x=0 client-y=0", 20);
    assert!(out.contains("translate-y=0 "), "{out}");
    // Whoever draws the window knows about it, and it stays while someone uses that.
    assert!(out.contains("@reserve space over=32"), "{out}");
    feed("+window-manager w:manager title-bar-used", 30);
    let out = feed("!ack x 0", 5000);
    assert!(!out.contains("translate-y=-36"), "{out}");
    feed("+window-manager w:manager", 5010);
    let out = feed("!ack x 0", 6000);
    assert!(out.contains("translate-y=-36"), "{out}");
    assert!(out.contains("@reserve space ~over"), "{out}");
    // With the key, it is there at once, as the menu goes next to it.
    let out = feed("!activate 0 menu-key seat=c:s", 6010);
    let (bar, menu) = (out.find("transition=\"none\""), out.find("+popup drop-"));
    assert!(bar.is_some() && bar < menu, "{out}");
}

#[test]
fn do_not_disturb() {
    let (mut panel, now) = (panel(), Instant::now());
    let out = feed(&mut panel, "!change 0 quiet value=true", now);
    assert!(out.contains("sf:moon.fill"), "{out}");
    let notes = "+notification a:b summary=Lunch +notification a:c summary=Fire urgency=critical";
    let out = feed(&mut panel, notes, now);
    assert!(out.contains("Fire") && !out.contains("Lunch"), "{out}");
    let out = feed(&mut panel, "!click 0 bell", now);
    assert!(out.contains("Lunch"), "{out}");
    let out = feed(&mut panel, "!change 1 ctl-quiet checked=false", now);
    assert!(out.contains(".set quiet value=false"), "{out}");
    feed(&mut panel, "!change 2 quiet value=true", now);
    let out = feed(&mut panel, "+notification a:e summary=Now transient", now);
    assert!(out.contains("a:e reason=expired"), "{out}");
    feed(&mut panel, "!change 3 quiet value=false", now);
    feed(&mut panel, "+notification a:d summary=Tea", now);
    assert!(panel.popups.contains_key("a:d"));
}
