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

    // Also if someone looks at the list meanwhile
    let notes = "+notification a:e summary=x timeout=1500 transient";
    feed(&mut panel, notes, at(40));
    feed(&mut panel, "!click 9 bell", at(41));
    assert!(!panel.popups.contains_key("a:d"));
    let out = feed(&mut panel, "!ack x 0", at(43));
    assert!(out.contains("a:e reason=expired"), "{out}");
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
    let out = feed("@appearance s:look panel-logo=light");
    assert!(out.contains("$img(2)"), "{out}");
    feed("@appearance s:look ~panel-logo");
    let out = feed("!change 0 logo value=color type=string");
    assert!(out.contains("$img(1)"), "{out}");
    let out = feed("!pointerdown 0 title-0 button=0 seat=c:s");
    assert!(
        out.contains("+popup drop-0 menu=system-items at=title-0 bar=title-0 seat=c:s"),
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
fn windows_come_out_of_what_was_pressed() {
    let (mut panel, now) = (panel(), Instant::now());
    let mut feed = |commands: &str| feed(&mut panel, commands, now);
    feed(
        "+window-manager windows:manager +application a:t app-id=org.byo.TaskManager
         +application a:s app-id=org.byo.Preferences",
    );
    let out = feed("!press 0 tasks-app seat=c:s from=\"5 6 70 20\"");
    let asked = "?launch 0 a:t action=tasks seat=c:s from=\"5 6 70 20\"";
    assert!(out.contains(asked), "{out}");
    // Whoever has shown the menu says where that was.
    for message in [
        "!activate 0 sys-settings",
        ".choose panel:system name=settings",
    ] {
        let out = feed(&format!("{message} seat=c:s from=\"1 0 40 30\""));
        let asked = " a:s seat=c:s from=\"1 0 40 30\"";
        assert!(out.contains(asked), "{out}");
    }
}

#[test]
fn notifications_give_tokens_to_apps() {
    let (mut panel, now) = (panel(), Instant::now());
    let mut feed = |commands: &str| feed(&mut panel, commands, now);
    feed(
        "+window-manager windows:manager +notification app-x:n title=A default
         +notification calendar:n title=B default",
    );
    let place = "x=5 y=5 client-x=905 client-y=45 width=300 height=80 seat=c:s";
    let click = |feed: &mut dyn FnMut(&str) -> String, title: &str| {
        let out = (1..9).map(|n| feed(&format!("!click 0 note-{n} button=0 {place}")));
        let out = out.collect::<Vec<_>>();
        let found = out.into_iter().find(|o| o.contains(title));
        found.expect("it is told")
    };
    let out = click(&mut feed, "app-x:n");
    let opens = ".opens windows:manager from=\"900.0 40.0 300.0 80.0\" token=";
    let at = out.find(opens).expect("the place is known") + opens.len();
    let token = &out[at..at + 16];
    assert!(out[at..].contains(" client=app-x"), "{out}");
    let told = format!("!activate 0 app-x:n seat=c:s token={token}");
    assert!(out.contains(&told), "{out}");
    // A service opens an app for it.
    let out = click(&mut feed, "calendar:n");
    assert!(!out.contains(".opens"), "{out}");
    let told = "calendar:n seat=c:s from=\"900.0 40.0 300.0 80.0\"";
    assert!(out.contains(told), "{out}");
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
         +application a:x name=Xylo icon='$img(a:5)' app-id=org.x.Xylo running +application a:y name=Yak running
         +window-info w:4 window=wayland:w4 app-id=xylo title=A pid=80
         +window-info w:5 window=wayland:w5 app-id=xylo title=B pid=81",
    );
    assert!(
        out.contains("content=Xylo") && out.contains("content=Yak") && out.contains("$img(a:5)"),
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
    // The app can end while its menu is open.
    feed("@window-info w:2 active");
    let out = feed("!activate 1 menu-key");
    assert!(out.contains("+popup drop-"), "{out}");
    let out = feed("-menu a:bar -window-info w:2");
    assert!(out.contains("-popup drop-"), "{out}");
}

#[test]
fn the_bar_for_all_tasks() {
    let (mut panel, now) = (panel(), Instant::now());
    let mut has = |tasks: &str, color: &str, width: u32| {
        let out = feed(&mut panel, tasks, now);
        let line = out.lines().find(|l| l.contains("view tasks-done "));
        let line = line.unwrap_or_else(|| panic!("no bar in {out}"));
        let is_right = line.contains(color) && line.contains(&format!("width=\"{width}%\""));
        assert!(is_right, "{line}");
    };
    let two = "+task a:1 done=1 total=10 state=waiting +task a:2 done=3 total=10 state=running";
    has(two, "bg-accent", 30);
    // One that waits isn't done.
    has("@task a:2 done=10 state=done", "bg-fg-muted", 10);
    has("@task a:1 done=10 state=done", "bg-accent", 100);
    has("@task a:1 done=1 state=failed", "bg-red-500", 100);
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
    let details = "500 KB of 1.0 MB · 100 KB/s · a few seconds remaining";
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
        out.contains("+view controls") && out.contains("15%"),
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
    assert!(out.contains("1 h 5 min remaining"), "{out}");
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
fn a_camera_that_is_on() {
    let (mut panel, now) = (panel(), Instant::now());
    let use_it = "+camera-use a:on camera=\"HD Webcam\" app-id=org.byo.Camera";
    let out = feed(&mut panel, use_it, now);
    assert!(
        out.contains("+view films title=\"“HD Webcam” is in use\""),
        "{out}"
    );
    let out = feed(&mut panel, "-camera-use a:on", now);
    assert!(out.contains("-view films"), "{out}");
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
    let out = feed(&mut panel, "!change 0 tray-icons", now);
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
    let out = feed(
        &mut panel,
        "!change 1 tray-icons value=\"weather=hide\"",
        now,
    );
    assert!(
        out.contains("-weather-viewer weather-viewer") && out.contains("-view weather"),
        "{out}"
    );
    feed(&mut panel, "!change 2 tray-icons", now);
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
    assert!(out.contains("sf:bell.slash.fill"), "{out}");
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

#[test]
fn a_keyboard_that_is_always_there() {
    let (mut panel, now) = (panel(), Instant::now());
    feed(&mut panel, "!change 0 keyboard value=always", now);
    let out = feed(&mut panel, "!click 0 controls", now);
    assert!(out.contains("+switch ctl-keyboard checked=false"), "{out}");
    let out = feed(&mut panel, "!change 1 ctl-keyboard checked=true", now);
    assert!(out.contains(".set keyboard value=pinned"), "{out}");
    // It is as it was before then, whoever has changed it.
    let out = feed(&mut panel, "!change 2 ctl-keyboard checked=false", now);
    assert!(out.contains(".set keyboard value=always"), "{out}");
    let out = feed(&mut panel, "!change 3 keyboard value=pinned", now);
    assert!(out.contains("ctl-keyboard checked=true"), "{out}");
}

#[test]
fn a_controller_that_is_always_there() {
    let (mut panel, now) = (panel(), Instant::now());
    feed(&mut panel, "!change 0 controller value=never", now);
    feed(&mut panel, "!click 0 controls", now);
    let out = feed(&mut panel, "!change 1 ctl-controller checked=true", now);
    assert!(out.contains(".set controller value=always"), "{out}");
    let out = feed(&mut panel, "!change 2 ctl-controller checked=false", now);
    assert!(out.contains(".set controller value=never"), "{out}");
}

#[test]
fn icons_without_anything_in_them() {
    let mut panel = Panel::new(Vec::new());
    let now = Instant::now();
    panel.start();
    panel.draw();
    // They are there at once, but not those that this computer has nothing for.
    let out = sent(&mut panel);
    assert!(out.contains("+view tasks ") && out.contains("+view bell "));
    assert!(!out.contains("+view media ") && !out.contains("name=battery"));
    let entry = "name=tasks label=Tasks order=1 mode=show usual=show modes=\"show needed hide\"";
    assert!(out.contains(entry), "{out}");
    let mut feed = |commands: &str| feed(&mut panel, commands, now);
    let out = feed("!click 0 tasks");
    assert!(out.contains("No tasks"), "{out}");
    let out = feed("!click 1 bell");
    assert!(out.contains("No notifications") && out.contains("-view tasks-none"));
    // The clock doesn't close and open it again.
    assert!(!feed("!pointerdown 0 time !ack x 0").contains("-view notes-none"));

    let out = feed("!change 0 tray-icons value=\"tasks=hide\\nmedia=show\\nbell=\\norg.x=needed\"");
    assert!(out.contains("-view slot-tasks"), "{out}");
    assert!(out.contains("name=org.x label=org.x"), "{out}");
    let out = feed("!click 2 media");
    assert!(out.contains("Not playing"), "{out}");
    let out = feed("+media-player a:p title=Song status=playing");
    assert!(
        out.contains("-view media-none") && out.contains("Song"),
        "{out}"
    );

    // The clipboard has nothing in it.
    let out = feed("+tray-item c:tray app-id=org.byo.Clipboard empty icon='$img(c:1)'");
    assert!(
        out.contains("+view tray-") && out.contains("opacity-50"),
        "{out}"
    );
    let out = feed("!change 1 tray-icons value=\"org.byo.Clipboard=needed\"");
    assert!(
        !out.contains("+view tray-") && out.contains("-view slot-t"),
        "{out}"
    );
    let out = feed("@tray-item c:tray ~empty");
    assert!(out.contains("+view tray-") && !out.contains("opacity-50"));

    let out =
        feed("+battery h:b level=80 state=discharging +audio-device h:s direction=output chosen");
    assert!(out.contains("name=battery label=Battery"), "{out}");
    assert!(
        out.contains("battery.75") && out.contains("speaker"),
        "{out}"
    );
    let out = feed("!change 2 tray-icons value=\"battery=needed\"");
    assert!(out.contains("+view controls") && !out.contains("sf:battery.75"));
    let out = feed("@battery h:b level=12");
    assert!(out.contains("sf:battery.0 "), "{out}");
}

/// Three icons of programs, each 30 pixels wide with the space after it, as is the button for the controls, next to a
/// clock with 92 pixels
fn three_icons() -> (Panel<Vec<u8>>, Instant) {
    let (mut panel, now) = (panel(), Instant::now());
    let hidden = "!change 0 tray-icons value=\"tasks=hide\\nnotifications=hide\"";
    feed(&mut panel, hidden, now);
    let items = "+tray-item x:a app-id=a +tray-item x:b app-id=b +tray-item x:c app-id=c";
    feed(&mut panel, items, now);
    let sizes = "!resize 0 slot-t1 width=26 !resize 1 slot-t2 width=26 !resize 2 slot-t3 width=26
        !resize 3 time width=92 !resize 4 bar width=1030 !resize 5 menus width=200
        !resize 50 slot-controls width=26";
    feed(&mut panel, sizes, now);
    (panel, now)
}

fn rest(panel: &Panel<Vec<u8>>) -> usize {
    let rest = panel.drawn.iter().find(|(place, _)| place == "rest");
    rest.unwrap().1.len()
}

#[test]
fn icons_that_there_is_no_space_for() {
    let (mut panel, now) = three_icons();
    let more = "+tray-item x:d app-id=d +tray-item x:e app-id=e
        !resize 6 slot-t4 width=26 !resize 7 slot-t5 width=26";
    feed(&mut panel, more, now);
    assert_eq!(rest(&panel), 0);
    // The bar has 892 pixels without the clock and the controls. The icons take 150, and the space before them 12.
    let menus = |panel: &mut Panel<Vec<u8>>, width: u32| {
        let out = feed(panel, &format!("!resize 0 menus width={width}"), now);
        (rest(panel), out)
    };
    assert_eq!(menus(&mut panel, 730).0, 0);
    let (count, out) = menus(&mut panel, 731);
    assert_eq!(count, 2, "{out}");
    assert!(
        out.contains("+view more ") && !out.contains("-view"),
        "{out}"
    );
    // A bit more space isn't enough, so that it doesn't come and go.
    assert_eq!(menus(&mut panel, 720).0, 2);
    let (count, out) = menus(&mut panel, 714);
    assert_eq!(count, 0, "{out}");
    assert!(out.contains("-view slot-more") && !out.contains("-view tray-"));
    // Menus don't get everything. The button for the controls has to fit, too.
    assert_eq!(menus(&mut panel, 3000).0, 3);

    let out = feed(&mut panel, "!click 0 more", now);
    assert!(out.contains("@view rest class=\"absolute"), "{out}");
    assert!(out.contains("+view behind"), "{out}");
    let out = feed(&mut panel, "!click 1 tray-1 seat=c:s", now);
    assert!(out.contains("!activate 0 x:a seat=c:s"), "{out}");
    assert!(panel.tray.is_open);
    let out = feed(&mut panel, "!pointerdown 0 behind", now);
    assert!(out.contains("@view rest class=hidden"), "{out}");
}

/// Press an icon, and move the pointer this far. The clock begins at 900, so the icons are at 810, 840 and 870.
fn drag(panel: &mut Panel<Vec<u8>>, icon: u32, x: i32, y: i32, now: Instant) -> String {
    let start = 780 + 30 * icon as i32;
    let press = format!(
        "button=0 x=10 y=10 client-x={} client-y=16 seat=c:s",
        start + 10
    );
    let out = feed(panel, &format!("!pointerdown 0 tray-{icon} {press}"), now);
    assert!(out.contains("handled=false"), "{out}");
    let out = feed(panel, &format!("!pointerdown 1 slot-t{icon} {press}"), now);
    assert!(out.contains("handled=true capture=true"), "{out}");
    let place = format!("client-x={} client-y={} seat=c:s", start + 10 + x, 16 + y);
    feed(panel, &format!("!pointermove 0 slot-t{icon} {place}"), now)
}

#[test]
fn icons_get_another_place() {
    let (mut panel, now) = three_icons();
    assert!(!drag(&mut panel, 1, 3, 0, now).contains("+drag"));
    let out = feed(
        &mut panel,
        "!pointerup 0 slot-t1 client-x=823 seat=c:s !click 0 tray-1",
        now,
    );
    assert!(out.contains("!activate 0 x:a"), "{out}");

    // Otherwise it looks different, as what it has opened goes away.
    feed(&mut panel, "!pointerdown 2 behind", now);
    let out = drag(&mut panel, 1, 33, 2, now);
    assert!(out.contains("+drag tray-drag types=application/x-byo-tray-icon"));
    assert!(out.contains("@view tray-held { +view tray-1 "), "{out}");
    assert!(
        out.contains("translate-x=30 ") && out.contains("translate-x=-30 "),
        "{out}"
    );
    assert!(!out.contains("-view"), "{out}");
    let up = "!pointerup 1 slot-t1 client-x=845 client-y=18 seat=c:s !click 1 tray-1";
    let out = feed(&mut panel, up, now);
    assert!(
        out.contains(".set tray-order value=\"media\\nb\\na\\nc\\n"),
        "{out}"
    );
    assert!(
        out.contains("type=list") && !out.contains("!activate"),
        "{out}"
    );
    // It is back in its place before what it was in goes.
    let (back, gone) = (out.find("+view tray-1 "), out.find("-drag tray-drag"));
    assert!(back.is_some() && back < gone, "{out}");
    assert!(!out.contains("translate-x"), "{out}");

    // The escape key, and somewhere below
    drag(&mut panel, 2, 60, 0, now);
    let out = feed(&mut panel, "!dragend 0 tray-drag", now);
    assert!(
        out.contains("-drag tray-drag") && !out.contains(".set"),
        "{out}"
    );
    feed(
        &mut panel,
        "!pointerup 2 slot-t2 client-x=900 seat=c:s",
        now,
    );
    drag(&mut panel, 2, 60, 300, now);
    let up = "!pointerup 3 slot-t2 client-x=900 client-y=316 seat=c:s";
    let out = feed(&mut panel, up, now);
    assert!(
        out.contains("-drag tray-drag") && !out.contains(".set"),
        "{out}"
    );

    // Its program ends meanwhile.
    drag(&mut panel, 3, -40, 0, now);
    let out = feed(&mut panel, "-tray-item x:c", now);
    assert!(
        out.contains("-view tray-3") && out.contains("-drag tray-drag"),
        "{out}"
    );
    assert!(!panel.tray.is_carrying());
}

#[test]
fn a_bar_on_each_screen() {
    let (mut panel, now) = (panel(), Instant::now());
    let mut feed = |commands: &str| feed(&mut panel, commands, now);
    let one = "+screen c:dp-1 name=Left x=0 y=0 width=1000 height=800 scale=1 main";
    let out = feed(one);
    assert!(!out.contains("screen="), "{out}");
    let out = feed("+screen c:dp-2 name=Right x=1000 y=0 width=600 height=500 scale=1");
    assert!(out.contains("@view bar screen=c:dp-1") || out.contains("@view bar screen=\"c:dp-1\""));
    assert!(out.contains("left=0 top=0 width=1600 height=800"), "{out}");
    let (_, rest) = out
        .split_once("+reserve space-")
        .expect("it takes space there, too");
    let number = rest.split(' ').next().unwrap().to_owned();
    assert!(out.contains(&format!("+view other-{number} ")), "{out}");
    // Whoever presses the other one gets the menu there.
    let target = format!("other-{number}-{}", system::NUMBER);
    let press = format!("!pointerdown 0 other-{number} target=panel:{target} button=0 seat=c:s");
    let out = feed(&press);
    let bar = out.find("c:dp-2").unwrap();
    assert!(bar < out.find("+popup drop-").unwrap(), "{out}");
    assert!(out.contains(&format!("-view other-{number}")), "{out}");
    // Now the main one has the faint bar, but no other space.
    assert_eq!(number, "2");
    assert!(
        out.contains("+view other-1 ") && !out.contains("+view other-2 "),
        "{out}"
    );
    assert!(!out.contains("-reserve"), "{out}");
    // Notifications are still there.
    let out = feed("!close 0 drop-0 +window-manager w:manager screen=c:dp-1");
    assert!(out.contains("c:dp-1"), "{out}");
    let out = feed("-screen c:dp-2");
    assert!(
        out.contains("@view bar ~screen") && out.contains("-reserve space-"),
        "{out}"
    );
}

const NOTES: &str = "+window-info w:1 window=a:main app-id=org.x.Notes active
    +menu a:bar window=main {
        +menu-item a:file label=File { +menu-item a:new label=New }
        +menu-item a:view label=View
    }
    +menu m:app window=a:main standard=app label=Notes";

#[test]
fn all_menus_behind_a_button() {
    let (mut panel, now) = (panel(), Instant::now());
    let mut feed = |commands: &str| feed(&mut panel, commands, now);
    feed(NOTES);
    let out = feed("+appearance s:look menu-bar-style=button");
    let button = format!("title-{}", menus::NUMBER);
    assert!(out.contains(&format!("+view {button} ")), "{out}");
    assert!(!out.contains("content=File"), "{out}");
    let out = feed(&format!("!pointerdown 0 {button} button=0 seat=c:s"));
    let popup = format!("bar=\"title-0 {button}\" window=a:main seat=c:s {{");
    assert!(out.contains(&popup), "{out}");
    let items = "+menu-item all-0 label=Application type=menu from=m:app \
        +menu-item all-1 label=File type=menu from=a:file";
    assert!(out.contains(items), "{out}");
    let out = feed(&format!("!close 0 drop-{}", menus::NUMBER));
    assert!(out.contains("-popup drop-"), "{out}");
    let out = feed("!activate 0 menu-key seat=c:s");
    assert!(out.contains("+popup drop-4294967295 "), "{out}");
}

#[test]
fn menus_that_windows_show() {
    let (mut panel, now) = (panel(), Instant::now());
    let mut feed = |commands: &str| feed(&mut panel, commands, now);
    feed("+appearance s:look menu-bar=window");
    // One without a place for them, such as with a frame of its own
    assert!(feed(NOTES).contains("content=File"));
    let out = feed("@window-info w:1 menu-bar");
    assert!(
        out.contains("-view title-") && !out.contains("content=File"),
        "{out}"
    );
    let out = feed("!activate 0 menu-key seat=c:s");
    assert!(out.contains(".show-menu a:main seat=c:s"), "{out}");
}

#[test]
fn menus_of_the_desktop_are_only_there_if_it_is_used() {
    let (mut panel, now) = (panel(), Instant::now());
    let mut feed = |commands: &str| feed(&mut panel, commands, now);
    feed("+appearance s:look menu-bar=window +window-manager w:manager");
    let desktop = "+menu d:bar desktop window=d:back {
        +menu-item d:go label=Go { +menu-item d:home label=Home } }";
    assert!(feed(desktop).contains("content=Go"));
    // An app is starting, or its window isn't active yet.
    let out = feed("+window-info w:1 window=a:main title=Notes");
    assert!(out.contains("-view title-"), "{out}");
    assert!(feed("@window-manager w:manager desktop-used").contains("content=Go"));
    assert!(feed("@window-manager w:manager ~desktop-used").contains("-view title-"));
    assert!(feed("@window-info w:1 minimized").contains("content=Go"));
}

const AREA: &str = "+status-area launcher:status view=status-place side=bottom
    x=0 y=770 width=1000 height=30";

#[test]
fn in_the_taskbar() {
    let (mut panel, now) = (panel(), Instant::now());
    let mut feed = |commands: &str| feed(&mut panel, commands, now);
    // There is none yet.
    let out = feed("+appearance s:look menu-bar=window panel-look=taskbar");
    assert!(out.contains("skin-panel-corner"), "{out}");
    let out = feed(AREA);
    let bar = "-view bar @view launcher:status-place { +view bar ";
    assert!(out.contains(bar), "{out}");
    assert!(
        out.contains("+view time ") && out.contains("skin-panel-taskbar"),
        "{out}"
    );
    assert!(out.contains("+reserve space side=top"), "{out}");
    assert!(!out.contains("+view title-0"), "{out}");
    assert!(
        out.contains("bottom-[38px] right-[8px] flex-col-reverse"),
        "{out}"
    );

    // It stays while something is open, and that closes if the rest of it is used.
    let out = feed("!click 0 time");
    assert!(out.contains(".hold launcher:status on=true"), "{out}");
    let out = feed("@status-area launcher:status pressed=1");
    assert!(out.contains(".hold launcher:status on=false"), "{out}");
    assert!(!out.contains("+view bar "), "{out}");

    // Nothing else shows these menus.
    let out = feed("!activate 0 menu-key seat=c:s");
    assert!(
        out.contains("+popup drop-0 menu=system-items x=0 y=0 seat=c:s"),
        "{out}"
    );
    feed("!close 0 drop-0");
    feed(NOTES);
    let out = feed("!activate 1 menu-key seat=c:s");
    assert!(out.contains("+popup drop-4294967295 x=0 y=0"), "{out}");
    feed(&format!("!close 1 drop-{}", menus::NUMBER));
    feed("@window-info w:1 menu-bar");
    let out = feed("!activate 2 menu-key seat=c:s");
    assert!(out.contains(".show-menu a:main seat=c:s"), "{out}");

    // Another one at once, as the launcher has started again
    let out = feed(&format!("-status-area launcher:status {AREA}"));
    assert!(out.contains(bar) && out.contains("+view time "), "{out}");
    // Someone has chosen the dock.
    let out = feed("-status-area launcher:status");
    assert!(out.contains("-view bar +view bar "), "{out}");
    assert!(
        out.contains("skin-panel-corner") && out.contains("+view time "),
        "{out}"
    );
    assert!(out.contains("+reserve space top=32"), "{out}");
    assert!(
        out.contains("@view notes class=\"absolute top-[40px]"),
        "{out}"
    );
    // Notifications are next to a dock on the same side.
    let out = feed("+reserve launcher:space right=72 dock");
    assert!(out.contains("top-[40px] right-[80px]"), "{out}");
}

#[test]
fn a_bar_for_all_menus_stays_at_the_top() {
    let (mut panel, now) = (panel(), Instant::now());
    let mut feed = |commands: &str| feed(&mut panel, commands, now);
    let out = feed(&format!("+appearance s:look panel-look=taskbar {AREA}"));
    assert!(
        !out.contains("status-place") && !out.contains("skin-panel"),
        "{out}"
    );
}

#[test]
fn icons_at_the_end_of_a_taskbar() {
    let (mut panel, now) = three_icons();
    let more = "+tray-item x:d app-id=d +tray-item x:e app-id=e";
    feed(&mut panel, more, now);
    feed(
        &mut panel,
        &format!("+appearance s:look menu-bar=window panel-look=taskbar {AREA}"),
        now,
    );
    feed(&mut panel, "!resize 0 time width=300", now);
    // Only the least that there always is
    assert!(rest(&panel) > 0);
    let out = feed(&mut panel, "!click 0 more", now);
    assert!(out.contains("absolute bottom-[34px] right-["), "{out}");
    let beside = "@status-area launcher:status side=left y=0 width=176 height=800";
    let out = feed(&mut panel, beside, now);
    assert!(out.contains("absolute bottom-[8px] left-[184px]"), "{out}");
    assert!(out.contains("@view clock-place { +view time "), "{out}");
    assert!(
        out.contains("left-[184px] bottom-[8px] flex-col-reverse"),
        "{out}"
    );
}

#[test]
fn menus_on_the_screen() {
    let (mut panel, now) = (panel(), Instant::now());
    let mut feed = |commands: &str| feed(&mut panel, commands, now);
    feed(NOTES);
    let out = feed("+appearance s:look menu-bar=vertical panel-look=corner");
    assert!(out.contains("-view title-"), "{out}");
    let main = "+popup float-main-1 title=Notes min-width=136 stays window=a:main x=0 y=0 {";
    assert!(out.contains(main), "{out}");
    assert!(out.contains("label=File type=menu from=a:file"), "{out}");
    assert!(out.contains("+reserve menu-space left=144"), "{out}");
    assert!(out.contains("skin-panel-corner"), "{out}");

    // Moving it only says where it is, and nothing has to be free for it any more.
    let out = feed("!tear 0 float-main-1 menu=p:float-main-1 x=300 y=200");
    assert!(out.contains("-reserve menu-space"), "{out}");
    assert!(!out.contains("popup"), "{out}");
    // A submenu stays where someone has put it.
    let out = feed("!tear 1 float-main-1 menu=a:file x=500 y=100");
    let (at, torn) = (
        out.find("+popup float-").unwrap(),
        "menu=a:file stays closes",
    );
    assert!(
        out[at..].contains(torn) && out.contains("x=500 y=100"),
        "{out}"
    );
    let id = out[at + "+popup ".len()..]
        .split(' ')
        .next()
        .unwrap()
        .to_owned();

    // Those of another app take their place, and they come back with it.
    let other = "@window-info w:1 ~active
        +window-info w:2 window=b:main active +menu m:other window=b:main standard=app label=Maps";
    let out = feed(other);
    assert!(out.contains(&format!("-popup {id}")), "{out}");
    assert!(
        out.contains("title=Maps") && out.contains("x=300 y=200"),
        "{out}"
    );
    let out = feed("@window-info w:2 ~active @window-info w:1 active");
    assert!(out.contains(torn) && out.contains("title=Notes"), "{out}");
    let at = out.find("menu=a:file stays").unwrap();
    let id = out[..at].trim_end().rsplit(' ').next().unwrap().to_owned();
    let out = feed(&format!("!close 0 {id} reason=dismissed"));
    assert!(out.contains(&format!("-popup {id}")), "{out}");

    let out = feed("+appearance s:look");
    assert!(out.contains("-popup float-main-"), "{out}");
    assert!(
        out.contains("content=File") && !out.contains("skin-panel-corner"),
        "{out}"
    );
}

#[test]
fn what_the_clock_shows() {
    let time = "2026-12-07T14:05:59.75[UTC]"
        .parse::<jiff::Zoned>()
        .unwrap();
    let mut clock = Clock::default();
    assert_eq!(clock.show(&time), "Mon 7 Dec  14:05");
    assert_eq!(clock.left(&time), Duration::from_secs(1));
    clock.set("clock-seconds", "true");
    clock.set("clock-weekday", "false");
    assert_eq!(clock.show(&time), "7 Dec  14:05:59");
    assert_eq!(clock.left(&time), Duration::from_millis(250));
    clock.set("clock-date", "false");
    assert_eq!(clock.show(&time), "14:05:59");
}

/// A phone where nothing has happened yet
fn phone(now: Instant) -> Panel<Vec<u8>> {
    let mut panel = panel();
    let all = "+appearance s:look device=phone color-scheme=light
        +audio-device h:out chosen direction=output volume=0.5
        +radio h:wifi kind=wifi on +network h:n kind=wifi name=Home state=connected
        +battery h:b level=87 state=discharging
        +capture-tool capture:capture";
    let out = feed(&mut panel, all, now);
    let expected = [
        "-view bar",
        "+view phone-bar order=656000",
        "+reserve space top=44 safe",
        "h-[44px]",
        "content=\"87%\"",
        "background-image=\"$img(10)\"",
    ];
    for expected in expected {
        assert!(out.contains(expected), "no {expected} in {out}");
    }
    assert!(!out.contains("+view title-"), "{out}");
    feed(
        &mut panel,
        "!resize 0 phone-bar width=390 height=44 !resize 1 phone-over width=390 height=844",
        now,
    );
    panel
}

/// A finger that moves from one place to another in so many milliseconds. Returns what the release does.
fn pull(
    panel: &mut Panel<Vec<u8>>,
    view: &str,
    from: (u32, u32),
    to: (u32, u32),
    start: Instant,
    ms: u64,
) -> String {
    let event = |kind, (x, y): (u32, u32)| {
        format!("!{kind} 0 {view} client-x={x} client-y={y} pointer-id=3 seat=c:s")
    };
    feed(panel, &event("pointerdown", from), start);
    let end = start + Duration::from_millis(ms);
    let moved = feed(panel, &event("pointermove", to), end);
    moved + &feed(panel, &event("pointerup", to), end)
}

#[test]
fn a_phone_has_a_status_bar() {
    let now = Instant::now();
    let mut panel = phone(now);
    let out = feed(&mut panel, "!activate 0 menu-key", now);
    assert!(!out.contains("+popup"), "{out}");
    // The microphone, and someone who records the screen
    let out = feed(
        &mut panel,
        "+audio-stream h:s direction=input +tray-item capture:sign status=active",
        now,
    );
    assert!(out.contains("+view phone-sign-14 "), "{out}");
    assert!(out.contains("+view phone-records "), "{out}");
    let out = feed(&mut panel, "+camera-use a:on camera=Front", now);
    assert!(out.contains("+view phone-films "), "{out}");
    let out = feed(&mut panel, "-camera-use a:on", now);
    assert!(!out.contains("+view phone-films"), "{out}");
    let out = feed(
        &mut panel,
        "+screen c:one main safe-area=\"59 0 34 0\"",
        now,
    );
    assert!(out.contains("+reserve space top=59 safe"), "{out}");

    let out = feed(&mut panel, "@appearance s:look ~device", now);
    for expected in [
        "-view phone-bar",
        "+view bar ",
        "+view notes order=549500",
        "+reserve space top=32",
        "+view time ",
        "#unobserve audio-stream",
    ] {
        assert!(out.contains(expected), "no {expected} in {out}");
    }
}

#[test]
fn the_status_bar_fits_what_is_below() {
    let now = Instant::now();
    let mut panel = phone(now);
    // Nobody knows the wallpaper, so it is white, and then black on a bright one.
    assert!(panel.is_status_white());
    let out = feed(&mut panel, "+desktop-picture d:picture names=dark", now);
    assert!(out.contains("whitespace-nowrap text-black"), "{out}");
    feed(
        &mut panel,
        "+window-info w:1 window=a:w active status-bar=light",
        now,
    );
    assert!(panel.is_status_white());
    // Without it, the scheme counts.
    feed(&mut panel, "@window-info w:1 ~status-bar", now);
    assert!(!panel.is_status_white());
    feed(&mut panel, "@appearance s:look color-scheme=dark", now);
    assert!(panel.is_status_white());
    feed(&mut panel, "+window-manager w:manager home", now);
    assert!(!panel.is_status_white());
}

#[test]
fn notifications_come_down_from_the_left() {
    let start = Instant::now();
    let mut panel = phone(start);
    let at = |ms| start + Duration::from_millis(ms);
    let notes = "+notification a:n summary=Hi default +notification a:o summary=Ho";
    let out = feed(&mut panel, notes, start);
    // They come as cards below the bar first.
    assert!(out.contains("+view swipe-"), "{out}");

    // Not far enough
    pull(&mut panel, "phone-bar", (60, 20), (60, 90), at(100), 400);
    assert!(panel.phone.is_open && panel.phone.closes_at.is_some());
    let out = feed(&mut panel, "!ack x 0", at(1200));
    assert!(
        out.contains("bg-black/40 pointer-events-auto hidden"),
        "{out}"
    );

    let from = (60, 20);
    let out = pull(&mut panel, "phone-bar", from, (60, 400), at(2000), 300);
    assert!(
        out.contains("translate-y=-444.0 transition=\"none\""),
        "{out}"
    );
    assert!(out.contains("+view phone-day "), "{out}");
    assert!(out.contains("?events "), "{out}");
    assert!(out.contains("translate-y=0.0"), "{out}");
    let out = feed(
        &mut panel,
        "!resize 0 phone-sheet width=390 height=500",
        at(3000),
    );
    assert!(!out.contains("-view swipe-"), "{out}");

    // One of them is moved away.
    let note = format!("swipe-{}", panel.numbers["a:n"]);
    let out = pull(&mut panel, &note, (300, 300), (100, 304), at(3000), 100);
    assert!(
        out.contains(&format!(".capture {note} pointer-id=3")),
        "{out}"
    );
    assert!(out.contains("translate-x=-200.0"), "{out}");
    assert!(
        out.contains("!close 0 a:n reason=dismissed seat=c:s"),
        "{out}"
    );
    let out = feed(&mut panel, "-notification a:n", at(3200));
    assert!(out.contains(&format!("-view {note}")), "{out}");

    // Pushed up again
    pull(
        &mut panel,
        "phone-grip",
        (200, 490),
        (200, 300),
        at(4000),
        200,
    );
    assert!(panel.phone.closes_at.is_some());
    feed(&mut panel, "!ack x 0", at(5000));
    assert!(!panel.phone.is_open);
}

#[test]
fn controls_come_down_from_the_right() {
    let start = Instant::now();
    let mut panel = phone(start);
    let at = |ms| start + Duration::from_millis(ms);
    let players = "+media-player a:p title=Song artist=Ana status=playing can='pause next'";
    feed(&mut panel, players, start);
    let out = pull(&mut panel, "phone-bar", (300, 20), (300, 300), at(0), 100);
    for expected in [
        "+view phone-wifi ",
        "content=Home",
        "+slider ctl-volume ",
        "content=Song",
    ] {
        assert!(out.contains(expected), "no {expected} in {out}");
    }
    let out = feed(&mut panel, "!click 0 phone-wifi seat=c:s", at(500));
    assert!(out.contains(".set h:wifi on=false"), "{out}");
    let out = feed(&mut panel, "!input 0 ctl-volume value=0.8", at(500));
    assert!(out.contains(".set h:out volume=0.8"), "{out}");
    let out = feed(&mut panel, "!click 1 phone-dark", at(500));
    assert!(out.contains(".set s:look color-scheme=dark"), "{out}");
    let out = feed(&mut panel, "!click 2 phone-quiet", at(500));
    assert!(out.contains(".set quiet value=true"), "{out}");
    let out = feed(&mut panel, "!click 3 phone-picture seat=c:s", at(500));
    assert!(
        out.contains(".show capture:capture mode=screen seat=c:s"),
        "{out}"
    );
    // The sheet would be on the picture.
    assert!(panel.phone.closes_at.is_some());

    feed(&mut panel, "!ack x 0", at(2000));
    pull(
        &mut panel,
        "phone-bar",
        (300, 20),
        (300, 300),
        at(2000),
        100,
    );
    assert!(panel.phone.is_open);
    feed(&mut panel, "!pointerdown 0 phone-behind", at(3000));
    assert!(panel.phone.closes_at.is_some());
}

#[test]
fn a_phone_can_be_ended() {
    let start = Instant::now();
    let mut panel = phone(start);
    let at = |ms| start + Duration::from_millis(ms);
    feed(&mut panel, "+locker l:lock", start);
    let out = pull(&mut panel, "phone-bar", (300, 20), (300, 300), at(0), 100);
    assert!(out.contains("+view phone-lock "), "{out}");
    let out = feed(&mut panel, "!click 0 phone-end", at(500));
    assert!(out.contains("+view phone-end-sleep "), "{out}");
    assert!(out.contains("-view phone-foot"), "{out}");
    let out = feed(&mut panel, "!click 1 phone-end-restart", at(600));
    assert!(out.contains("Restart the computer?"), "{out}");
    let out = feed(&mut panel, "!click 2 phone-end-no", at(700));
    assert!(out.contains("+view phone-end-off "), "{out}");
    feed(&mut panel, "!click 3 phone-end-restart", at(800));
    let out = feed(&mut panel, "!click 4 phone-end-yes", at(900));
    assert!(out.contains("command=\"systemctl reboot\""), "{out}");
    assert!(panel.phone.closes_at.is_some());
}

#[test]
fn tray_icons_on_a_phone() {
    let start = Instant::now();
    let mut panel = phone(start);
    let at = |ms| start + Duration::from_millis(ms);
    let items = "+tray-item a:chat title=Chat menu-only { +menu a:m }
        +tray-item b:sync title=Sync +window-info w:1 active window=b:w";
    feed(&mut panel, items, start);
    let out = pull(&mut panel, "phone-bar", (300, 20), (300, 300), at(0), 100);
    assert!(
        out.contains("content=Chat") && out.contains("content=Sync"),
        "{out}"
    );
    let number = |panel: &Panel<Vec<u8>>, id: &str| panel.numbers[id];
    let chat = number(&panel, "a:chat");
    let out = feed(
        &mut panel,
        &format!("!click 0 tray-{chat} seat=c:s"),
        at(500),
    );
    assert!(out.contains("+popup menu menu=a:m"), "{out}");
    let sync = number(&panel, "b:sync");
    let out = feed(
        &mut panel,
        &format!("!click 1 tray-{sync} seat=c:s"),
        at(600),
    );
    assert!(out.contains("!activate"), "{out}");
    assert!(panel.phone.closes_at.is_none());
    // Its window is there now.
    feed(
        &mut panel,
        "@window-info w:1 ~active +window-info w:2 active",
        at(700),
    );
    assert!(panel.phone.closes_at.is_some());
}

const APP: &str = "+window-info w:1 window=a:w app-id=org.a active
    +menu m:app standard=app app-id=org.a label=Notes { +menu-item m:about label=About }
    +menu a:bar window=w { +menu-item a:file label=File { +menu-item a:new label=New } }";

#[test]
fn the_menus_of_an_app_come_down_from_the_left() {
    let now = Instant::now();
    let mut panel = phone(now);
    let sign = |out: &str| {
        let sign = &out[out.find("+view phone-more ").unwrap()..];
        !sign[..sign.find('}').unwrap()].contains("hidden")
    };
    let out = feed(&mut panel, APP, now);
    assert!(out.contains("+view phone-app events=pointerdown"), "{out}");
    assert!(sign(&out), "{out}");
    // Its name is only in the row of menus.
    assert!(!out.contains("content=Notes"), "{out}");
    let press = "client-x=40 client-y=20 seat=c:s";
    let out = feed(
        &mut panel,
        &format!("!pointerdown 0 phone-app {press}"),
        now,
    );
    for expected in [
        "+popup phone-menus-1 titles y=44 from-y=20 window=a:w seat=c:s",
        "label=Notes type=menu from=m:app strong",
        "label=File type=menu from=a:file",
    ] {
        assert!(out.contains(expected), "no {expected} in {out}");
    }
    // The popup gets what the finger does then.
    assert!(!out.contains("capture"), "{out}");
    let out = feed(&mut panel, "!close 0 phone-menus-1 reason=done", now);
    assert!(out.contains("-popup phone-menus-1"), "{out}");
    let out = feed(
        &mut panel,
        &format!("!pointerdown 1 phone-app {press}"),
        now,
    );
    assert!(out.contains("+popup phone-menus-2"), "{out}");
    // One that is gone may still say something.
    let out = feed(&mut panel, "!close 1 phone-menus-1 reason=done", now);
    assert!(!out.contains("-popup"), "{out}");
    // Nothing is there on the home screen.
    let out = feed(&mut panel, "+window-manager w:manager home", now);
    assert!(out.contains("-popup phone-menus-2"), "{out}");
    assert!(out.contains("-view phone-app"), "{out}");
    assert!(out.contains("+text phone-clock ") && !sign(&out), "{out}");
}

#[test]
fn the_status_bar_leaves_space_for_a_camera() {
    let now = Instant::now();
    let mut panel = phone(now);
    let out = feed(
        &mut panel,
        "+screen c:one main safe-area=\"59 0 34 0\"",
        now,
    );
    assert!(out.contains("@view phone-gap class=\"w-[130px]"), "{out}");
    // The percentage is the first that has to go, and then what is less important.
    let out = feed(
        &mut panel,
        "+bluetooth-device h:head state=connected +audio-stream h:s direction=input",
        now,
    );
    assert!(
        out.contains("+view phone-battery ") && !out.contains("content=\"87%\""),
        "{out}"
    );
    assert!(out.contains("+view phone-sign-12 "), "{out}");
    let out = feed(&mut panel, "+tray-item capture:sign status=active", now);
    for shown in ["phone-sign-14 ", "phone-sign-10 ", "phone-records "] {
        assert!(out.contains(shown), "no {shown} in {out}");
    }
    assert!(!out.contains("phone-sign-12 "), "{out}");
}

#[test]
fn a_screen_says_where_its_camera_is() {
    let now = Instant::now();
    let mut panel = phone(now);
    let mut screen = |cutout: &str| {
        let screen = "+screen c:one main device=phone x=0 y=0 width=390 height=844";
        feed(&mut panel, &format!("{screen} cutout=\"{cutout}\""), now)
    };
    // In the middle, with as much space at both sides
    let out = screen("150 0 100 30");
    assert!(out.contains("@view phone-gap class=\"w-[110px]"), "{out}");
    assert!(out.contains("px-[24px]"), "{out}");
    // In a corner, only that side has less.
    let out = screen("10 10 40 40");
    assert!(out.contains("pl-[58px] pr-[24px]"), "{out}");
    assert!(out.contains("+reserve space top=50 safe"), "{out}");
    let out = screen("340 10 40 40");
    assert!(out.contains("pl-[24px] pr-[58px]"), "{out}");
}

#[test]
fn a_phone_on_its_side() {
    let now = Instant::now();
    let mut panel = phone(now);
    let screen =
        "+screen c:one main device=phone x=0 y=0 width=844 height=390 orientation=landscape-left";
    let sizes = "!resize 0 phone-bar width=844 height=28 !resize 1 phone-over width=844 height=390";
    let out = feed(
        &mut panel,
        &format!("{screen} cutout=\"0 130 40 130\" {sizes}"),
        now,
    );
    // The camera is at the left, and the bar as low as it can be.
    assert!(out.contains("+reserve space top=28 left=40 safe"), "{out}");
    assert!(out.contains("pl-[48px] pr-[24px]"), "{out}");
    assert!(out.contains("@view phone-gap class=\"w-[0px]"), "{out}");
    let out = pull(&mut panel, "phone-bar", (800, 20), (800, 300), now, 100);
    assert!(
        out.contains("absolute left-[364px] top-0 w-[480px]"),
        "{out}"
    );
    let out = feed(
        &mut panel,
        &format!("{screen} cutout=\"804 130 40 130\""),
        now,
    );
    assert!(out.contains("+reserve space top=28 right=40 safe"), "{out}");
    let out = feed(
        &mut panel,
        "+screen c:one main device=phone x=0 y=0 width=390 height=844
         !resize 2 phone-bar width=390 height=44 !resize 3 phone-over width=390 height=844",
        now,
    );
    assert!(out.contains("+reserve space top=44 safe"), "{out}");
    assert!(out.contains("absolute left-0 top-0 w-full max-h"), "{out}");
}

#[test]
fn a_phone_is_turned_by_hand() {
    let now = Instant::now();
    let mut panel = phone(now);
    feed(
        &mut panel,
        "+screen c:one main device=phone x=0 y=0 width=390 height=844",
        now,
    );
    let out = pull(&mut panel, "phone-bar", (300, 20), (300, 300), now, 100);
    assert!(!out.contains("+view phone-turn "), "{out}");
    let settings = "+screen-settings settings:screen-one name=one device=phone";
    let out = feed(&mut panel, settings, now);
    assert!(out.contains("+view phone-turn "), "{out}");
    assert!(out.contains("Landscape"), "{out}");
    let mut press = |before: &str| {
        feed(&mut panel, before, now);
        feed(&mut panel, "!click 0 phone-turn", now)
    };
    let turned = |to: &str| format!(".turn settings:screen-one to={to}");
    assert!(press("").contains(&turned("landscape")));
    // With a sensor, it stays as it is, or follows that.
    let sensor = "+orientation-sensor hardware:orientation up=top";
    assert!(press(sensor).contains(&turned("portrait")));
    let locked = format!("{settings} orientation=portrait");
    assert!(press(&locked).contains(&turned("auto")));
}

#[test]
fn the_middle_has_the_notifications() {
    let now = Instant::now();
    let mut panel = phone(now);
    feed(&mut panel, APP, now);
    let out = pull(&mut panel, "phone-bar", (195, 20), (195, 400), now, 300);
    assert!(out.contains("+view phone-day "), "{out}");
}

#[test]
fn tiles_look_pressed() {
    let now = Instant::now();
    let mut panel = phone(now);
    let out = pull(&mut panel, "phone-bar", (300, 20), (300, 300), now, 100);
    assert!(out.contains("skin-tile skin-tile-on"), "{out}");
    assert!(out.contains("skin-tile-box"), "{out}");
    assert!(out.contains("skin-pull-down"), "{out}");
    let out = feed(&mut panel, "!pointerdown 0 phone-wifi button=0", now);
    assert!(out.contains("@view phone-wifi-back opacity=1"), "{out}");
    let out = feed(&mut panel, "!pointercancel 0 phone-wifi", now);
    assert!(out.contains("@view phone-wifi-back opacity=0"), "{out}");
    // Others don't have that.
    let out = feed(&mut panel, "!pointerdown 0 phone-behind", now);
    assert!(!out.contains("phone-behind-back"), "{out}");
}

const TIMER: &str = "+task w:timer title=Tea state=running ui='+text a content=x' ui-leading='+icon i name=sf:timer'
    ui-trailing='+text t content=5' ui-minimal='+text m content=5'";

#[test]
fn what_goes_on_is_in_the_bar() {
    let now = Instant::now();
    let mut panel = panel();
    let screen = "+screen c:one main x=0 y=0 width=1440 height=900";
    feed(&mut panel, screen, now);
    let out = feed(&mut panel, TIMER, now);
    assert!(out.contains("@view slot-live { +view live "), "{out}");
    assert!(
        out.contains("+widget-view live-leading of=w:timer part=ui-leading dark"),
        "{out}"
    );
    assert!(
        out.contains("+widget-view live-trailing of=w:timer part=ui-trailing dark"),
        "{out}"
    );
    // Its row has only our buttons besides.
    let out = feed(&mut panel, "!click 0 live", now);
    assert!(panel.are_tasks_open);
    assert!(out.contains("-ui of=w:timer part=ui "), "{out}");
    assert!(!out.contains("-status "), "{out}");
    // With two, each has one side.
    let out = feed(
        &mut panel,
        "+task w:other state=running ui-minimal='+text m content=1'",
        now,
    );
    assert!(
        out.contains("live-leading of=w:other part=ui-minimal"),
        "{out}"
    );
    assert!(
        out.contains("live-trailing of=w:timer part=ui-minimal"),
        "{out}"
    );
    feed(&mut panel, "-task w:other", now);
    // Around a camera, it isn't next to the icons any more.
    let out = feed(
        &mut panel,
        &format!("{screen} cutout=\"620 0 200 32\""),
        now,
    );
    assert!(out.contains("-view slot-live"), "{out}");
    assert!(
        out.contains("@view live-place { +view live ")
            && out.contains("left-[556px] top-0 h-[35px]"),
        "{out}"
    );
    let out = feed(&mut panel, "-task w:timer", now);
    assert!(out.contains("-view live"), "{out}");
}

#[test]
fn what_goes_on_is_around_the_camera_of_a_phone() {
    let now = Instant::now();
    let mut panel = phone(now);
    let screen =
        "+screen c:one main device=phone x=0 y=0 width=390 height=844 cutout=\"150 8 90 30\"";
    feed(&mut panel, screen, now);
    let out = feed(&mut panel, TIMER, now);
    assert!(out.contains("@view phone-gap class=\"w-[174px]"), "{out}");
    assert!(
        out.contains("@view phone-gap { +view live ")
            && out.contains("absolute top-[5px] h-[36px]"),
        "{out}"
    );
    let out = feed(&mut panel, "!click 0 live", now);
    assert!(out.contains("task-") && out.contains("part=ui "), "{out}");
    let out = feed(&mut panel, "-task w:timer", now);
    assert!(out.contains("@view phone-gap class=\"w-[90px]"), "{out}");
}

#[test]
fn others_draw_widgets_and_parts_of_ours() {
    let now = Instant::now();
    let mut panel = panel();
    let out = feed(&mut panel, "!click 0 controls", now);
    assert!(
        out.contains("+widget-board ctl-widgets place=control-center"),
        "{out}"
    );
    let out = feed(
        &mut panel,
        "+tray-item a:t title=cloud ui='+text t content=3'",
        now,
    );
    assert!(out.contains("+widget-view ui-1 of=a:t part=ui"), "{out}");
    let out = feed(
        &mut panel,
        "+notification a:n summary=Hi ui='+text t content=3'",
        now,
    );
    assert!(out.contains("of=a:n part=ui"), "{out}");
}
