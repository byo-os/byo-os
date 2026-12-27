use std::collections::BTreeSet;

use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;

struct Test(App, Box<dyn Fn() -> String>, bool);

impl Test {
    fn new() -> Self {
        let (out, take) = test_out();
        let mut app = App::new(out);
        // These depend on the computer.
        app.icon_themes = vec![("Nudge".into(), "Nudge".into())];
        app.spelling = Spelling::new(vec!["de_DE".into(), "en_US".into()]);
        app.open(None);
        Self(app, Box::new(take), true)
    }

    /// With everything that `byo-settings` says
    fn with_settings() -> Self {
        let mut t = Self::new();
        t.send(
            "+appearance s:look color-scheme=dark accent='#ef4444' text-scale=1 reduced-motion
             +key-bindings s:keys style=mac",
        );
        t
    }

    fn send(&mut self, text: &str) -> String {
        self.2 &= self.0.update(parse(text).unwrap());
        (self.1)()
    }
}

#[track_caller]
fn has(out: &str, part: &str) {
    assert!(out.contains(part), "no {part} in {out}");
}

#[track_caller]
fn has_not(out: &str, part: &str) {
    assert!(!out.contains(part), "{part} in {out}");
}

const HARDWARE: &str = "+radio h:wifi kind=wifi name=Wi-Fi on
    +radio h:blue kind=bluetooth name=Bluetooth on
    +audio-device h:sound1 name=Loud direction=output volume=0.5 chosen
    +audio-device h:sound2 name=Micro direction=input volume=0.5 chosen
    +battery h:bat level=80 state=full
    +power-profile h:prof all='balanced performance' chosen=balanced
    +backlight h:light level=0.5";

const APPS: &str = "+opener a:opener
    +application a:web name=Web types='text/html x-scheme-handler/https x-scheme-handler/http'
    +application a:other name=Other types='x-scheme-handler/https image/png'
    +application a:mail name=Post types=x-scheme-handler/mailto";

#[test]
fn looks() {
    let mut t = Test::new();
    let out = t.send(
        "+appearance s:look color-scheme=dark accent='#ef4444' text-scale=1 reduced-motion
         +key-bindings s:keys style=mac",
    );
    has(&out, "note=Red");
    has(&out, "+switch reduced-motion checked=true");
    let out = t.send("!pointerdown 0 scheme-light !pointerdown 1 accent-1 !pointerdown 2 accent-0");
    has(&out, ".set s:look color-scheme=light");
    has(&out, ".set s:look accent=\"#3b82f6\"");
    has(&out, ".set s:look accent=multicolor");
    let out = t.send("!change 0 reduced-motion checked=false");
    has(&out, ".set s:look ~reduced-motion");
    let out = t.send("!input 0 text-scale value=1.3 !change 2 text-scale value=1.3");
    has(&out, "130%");
    has(&out, ".set s:look text-scale=1.3");
}

#[test]
fn themes() {
    let mut t = Test::with_settings();
    // There is nothing to choose without any.
    has_not(&t.send("@appearance s:look accent=multicolor"), "theme-row");
    let out = t.send(
        "+desktop-theme s:theme-b theme=b name=Beta schemes='light dark' surface='#ffffff'
         +desktop-theme s:theme-a theme=a name=Alpha schemes=light accent='#000080' window-buttons=right",
    );
    has(&out, "+form-row theme-row");
    has(&out, "+text style-0-label content=Default");
    has(&out, "+text style-1-label content=Alpha");
    has(&out, "+view scheme-dark");
    let out = t.send("!pointerdown 0 style-1 !pointerdown 1 style-0 !pointerdown 2 style-9");
    has(&out, ".set s:look theme=a");
    has(&out, ".set s:look ~theme");
    let out = t.send("@appearance s:look theme=a color-scheme=light accent='#000080'");
    has(&out, "note=\"Alpha only has a light appearance\"");
    has(&out, "note=\"Set by Alpha\"");
    has(&out, "+view scheme-light");
    has_not(&out, "+view scheme-dark");
    has_not(&out, "+view accent-1");
    let out = t.send("@desktop-theme s:theme-a mistakes=\"Line 3: no\\nLine 4: no\"");
    has(&out, "ignored. Line 3: no\"");
    has(&t.send("@appearance s:look ~theme"), "+view scheme-dark");
}

#[test]
fn accents_of_a_theme() {
    let mut t = Test::with_settings();
    t.send(
        "+desktop-theme s:theme-a theme=a name=Alpha accent='#000080' \
         accents='sea #000080 Deep sea\\nmoss #004000 Moss'",
    );
    let out = t.send("@appearance s:look theme=a accent='#000080'");
    has(&out, "note=\"Deep sea\"");
    has(&out, "aria-label=Moss");
    has_not(&out, "+view accent-1");
    let out = t.send("!pointerdown 0 theme-accent-1 !pointerdown 1 theme-accent-2");
    has(&out, ".set s:look theme-accent=moss");
    let out = t.send("@appearance s:look theme-accent=moss accent='#004000'");
    has(&out, "note=Moss");
    has(&t.send("@appearance s:look ~theme"), "+view accent-1");
}

#[test]
fn buttons_of_windows_with_a_theme() {
    let mut t = Test::with_settings();
    t.send("+desktop-theme s:theme-a theme=a name=Alpha window-buttons=split");
    let out = t.send("!activate 0 to-windows");
    has(&out, "+view window-side-right");
    has_not(&out, "+view window-side-usual");
    let out = t.send("!pointerdown 1 window-side-right !pointerdown 2 window-side-left");
    has(&out, ".set s:look window-buttons=right");
    has(&out, ".set set-windows-buttons value=right");
    has(&out, ".set s:look ~window-buttons");

    // With a theme, what is chosen counts more, and one can go back.
    let out = t.send("@appearance s:look theme=a window-buttons=split");
    has(&out, "Theme default");
    has(&out, "+view window-side-split");
    let out = t.send("!pointerdown 3 window-side-left !pointerdown 4 window-side-usual");
    has(&out, ".set s:look window-buttons=left");
    has(&out, ".set s:look ~window-buttons");
}

#[test]
fn how_things_are_made() {
    let mut t = Test::with_settings();
    let out = t.send("+desktop-theme s:theme-a theme=a name=Alpha titlebars=always");
    has_not(&out, "Theme default");
    let out = t.send("!change 0 scroll-bars value=always !change 1 scroll-bars value=usual");
    has(&out, ".set s:look scroll-bars=always");
    has(&out, ".set s:look ~scroll-bars");
    has(
        &t.send("!change 2 set-appearance-scroll-bars value=always"),
        "value=always",
    );
    let out = t.send("@appearance s:look theme=a titlebars=always");
    has(
        &out,
        "options=\"usual=Theme default\\nauto=Only when needed\\nalways=Always\"",
    );
    let out = t.send("!change 3 titlebars value=auto");
    has(&out, ".set s:look titlebars=auto");
    let out = t.send("!change 4 overscroll value=off !change 5 overscroll value=usual");
    has(&out, ".set s:look overscroll=off");
    has(&out, ".set s:look ~overscroll");
}

#[test]
fn keys_and_pointer() {
    let mut t = Test::with_settings();
    has(&t.send("!activate 0 to-pointer"), "+slider pointer-size");
    let out = t.send(
        "!change 1 pointer-shake checked=false !pointerdown 4 pointer-color-2 \
         !pointerdown 5 pointer-color-0 !change 2 pointer-theme checked=true",
    );
    has(&out, ".set s:look pointer-shake=off");
    has(&out, ".set s:look pointer-color=\"#ef4444\"");
    has(&out, ".set s:look ~pointer-color");
    has(&out, ".set s:look pointer-theme=system");
    // Those of the system are as they are.
    let out = t.send("@appearance s:look pointer-theme=system");
    has(&out, "-slider pointer-size");
    t.send("!activate 1 to-keys");
    has(
        &t.send("!change 1 key-style value=pc"),
        ".set s:keys style=pc",
    );
    let out = t.send("@key-bindings s:keys keyboard-navigation");
    has(&out, "+switch key-navigation checked=true");
    let out = t.send("!change 2 key-navigation checked=false");
    has(&out, ".set s:keys keyboard-navigation=false");
    let out = t.send("!change 2 spell-add value=de_DE");
    has(&out, ".set set-text-spelling value=de_DE");
    has(&out, "label=\"German (DE)\"");
    let out = t.send("!change 3 spelling checked=false");
    has(&out, ".set set-text-spelling value=off");
    has(&out, "-button spell-remove-0");
}

const ENTRIES: &str = "+dock-entry d:entry-0 name=files label=Files order=0
    +dock-entry d:entry-1 name=web label=Web order=1
    +tray-entry p:entry-1 name=tasks label=Tasks order=1 mode=show usual=show modes='show needed hide'
    +tray-entry p:entry-0 name=org.x label=X order=0 mode=needed usual=needed modes='show needed hide'
        icon='$img(x:1)'
    +tray-entry p:entry-2 name=controls label=Controls order=2 mode=show usual=show modes='show hide'
    +tray-entry p:entry-3 name=sound label=Sound order=3 mode=show usual=show modes='show needed hide'
        of=controls";

#[test]
fn icons_in_the_menu_bar_and_the_dock() {
    let mut t = Test::with_settings();
    t.send("!change 0 set-panel-tray-order value=\"gone\\norg.x\"");
    t.send(ENTRIES);
    let out = t.send("!activate 0 to-dock");
    // The numbers are those of the names, as they came: files, web, tasks, org.x, controls and sound.
    let rows = ["tray-3-row", "tray-2-row", "tray-4-row", "tray-5-row"];
    let rows = rows.map(|r| out.find(&format!("+form-row {r} ")).unwrap());
    assert!(rows.is_sorted(), "{out}");
    has(&out, "note=\"In “Controls”\"");
    has(&out, "order=\"tray-3-row\\ntray-2-row\\ntray-4-row\"");
    has(&out, "with=tray-4-row");

    let new = "order=\"tray-2-row\\ntray-3-row\\ntray-4-row\" item=tray-3-row";
    let out = t.send(&format!("!reorder 0 tray-icons {new}"));
    has(
        &out,
        ".set set-panel-tray-order value=\"gone\\ntasks\\norg.x\\ncontrols\" type=list",
    );
    let out = t.send("!change 1 tray-2-mode value=hide");
    has(
        &out,
        ".set set-panel-tray-icons value=\"tasks=hide\" type=list",
    );
    let out = t.send("!change 2 tray-5-mode value=needed !change 3 tray-2-mode value=show");
    has(&out, "value=\"sound=needed\" type=list");
    let out = t.send("!reorder 1 kept-apps order=\"kept-1-row\\nkept-0-row\" item=kept-1-row");
    has(&out, ".set set-dock-apps value=\"web\\nfiles\" type=list");
    let out = t.send("!press 3 tray-usual");
    has(&out, ".set set-panel-tray-order value=\"\" type=list");
}

#[test]
fn desktop_dock_and_windows() {
    let mut t = Test::with_settings();
    let out = t.send("!activate 3 to-desktop");
    has(&out, "-view page-looks");
    has(&out, "showing=content");
    has(&out, ".scroll-to content-scroll y=0");
    has(
        &t.send("!press 0 wall-choose"),
        "+file-dialog file-wallpaper mode=open",
    );
    let out = t.send("!select 0 file-wallpaper paths=\"/a/b c.png\"");
    has(&out, "-file-dialog file-wallpaper");
    has(&out, ".set set-desktop-wallpaper value=\"/a/b c.png\"");
    has(&out, "note=\"b c.png\"");
    has(&out, "+select opt-desktop-fit");
    has_not(&out, "wall-color");
    let out = t.send("!change 0 opt-desktop-fit value=contain !pointerdown 4 wall-color-1");
    has(&out, ".set set-desktop-color value=\"#000000\"");
    // Without the picture, there would only be the color.
    let out = t.send("!press 1 wall-own");
    has(&out, ".set set-desktop-wallpaper value=\"\"");
    has(&out, ".set set-desktop-color value=\"\"");
    let out = t.send("!change 1 files-stacks value=modified");
    has(&out, ".set set-desktop-stacks value=true");
    has(&out, ".set set-desktop-stack-by value=modified");
    let out = t.send("!change 2 files-stacks value=none");
    has(&out, ".set set-desktop-stacks value=false");
    has_not(&out, ".set set-desktop-stack-by");
    // From elsewhere
    let out = t.send("!change 3 set-desktop-icon-size value=72");
    has(&out, "72=72 px");
    has_not(&out, ".set ");

    t.send("!activate 5 to-dock");
    let out = t.send("!pointerdown 6 pick-dock-position-left !change 4 bar-logo checked=true");
    has(&out, ".set set-dock-position value=left");
    has(&out, "border-accent");
    has(&out, ".set set-panel-logo value=color");
    let out = t.send("!change 5 opt-dock-autohide checked=true");
    has(&out, ".set set-dock-autohide value=true");
    has(&out, "+switch opt-dock-autohide checked=true");
    // Only a taskbar can be at the top.
    has_not(&out, "pick-dock-position-top");
    let out = t.send("!change 5 opt-dock-style value=taskbar");
    has(&out, ".set set-dock-style value=taskbar");
    has(&out, "+view pick-dock-position-top");
    has(&out, "+select opt-dock-taskbar-group");

    t.send("!activate 7 to-windows");
    has_not(&t.send(""), "corner-top-left-mark");
    let out = t.send("!change 6 opt-windows-corner-top-left value=windows");
    has(&out, ".set set-windows-corner-top-left value=windows");
    has(&out, "+view corner-top-left-mark");
    let out = t.send("!change 7 opt-shelf-show value=always !change 8 opt-shelf-side value=left");
    has(&out, ".set set-shelf-show value=always");
    has(&out, ".set set-shelf-side value=left");
}

#[test]
fn searching() {
    let mut t = Test::with_settings();
    t.send(HARDWARE);
    let out = t.send("!input 0 find value=dock");
    has(&out, "@text-field find value=dock");
    has(&out, "-source-item go-looks");
    has(&out, "label=\"Position of the dock\"");
    let at =
        t.0.found
            .iter()
            .position(|f| f.row == Some("dock-autohide-r"));
    // Keys go to the field unless they are for the list.
    let out = t.send("!keydown 0 find-box key=ArrowDown !keydown 1 find-box key=d");
    has(&out, "!ack keydown 0 handled=true");
    has(&out, "!ack keydown 1\n");
    assert_eq!(t.0.current, 1);
    let out = t.send(&format!("!select 0 side selected={}", at.unwrap()));
    has(&out, "+view page-dock");
    has(&out, "@form-row dock-autohide-r-row {");
    has(&out, ".reveal dock-autohide-r-row");
    has_not(&out, "-source-item found-0");
    let out = t.send("!fire 0 marked-time !fire 1 marked-time");
    assert_eq!(out.matches("-view marked").count(), 1, "{out}");
    let out = t.send("!keydown 2 find-box key=Escape");
    has(&out, "@text-field find value=\"\"");
    has(&out, "+source-item go-looks");
    let at = side::place_of(&t.0.pages(), "keys").unwrap();
    let out = t.send(&format!("!select 1 side selected={at}"));
    has(&out, "+view page-keys");
    has(&out, &format!("@source-list side selected={at}"));
    has(
        &t.send("!keydown 3 find-box key=ArrowDown"),
        "!ack keydown 3\n",
    );

    // What can't be seen isn't found.
    has(&t.send("!input 1 find value='color around'"), "No results");
    let out = t.send("!input 2 find value=brightness !keydown 4 find-box key=Enter");
    has(&out, "+view page-power");
    has(&out, ".reveal bright-row");
    let out = t.send("!keydown 5 body key=f mod-meta seat=c:s");
    has(&out, ".focus find seat=c:s");
}

#[test]
fn addresses() {
    let mut t = Test::with_settings();
    let out = t.send("!open 0 main url=byo-settings:dock seat=c:s");
    has(&out, "+view page-dock");
    has(&out, ".activate settings seat=c:s");
    // It comes once the computer has it.
    t.send("!open 1 main url=byo-settings:power !open 2 main url=byo-settings:nothing");
    assert_eq!(t.0.entered, "looks");
    has(&t.send(HARDWARE), "+view page-power");
    let out = t.send("!activate 0 to-lock !activate 1 do-previous");
    has(&out, "+view page-lock");
    has(&out, "+view page-capture");
}

#[test]
fn default_apps() {
    let mut t = Test::new();
    has(&t.send("!activate 0 to-apps"), "byo-apps isn’t running");
    let out = t.send(APPS);
    has(&out, "?apps 0 a:opener type=x-scheme-handler/https");
    // Others come while it waits for answers, so it asks again after them.
    has_not(&t.send("+application a:new name=New"), "?apps");
    let mut answers = String::from(".apps 0 apps='a:web a:other a:gone' .apps 1 apps=a:mail");
    (2..10).for_each(|seq| answers += &format!(" .apps {seq} apps=''"));
    let out = t.send(&answers);
    has(
        &out,
        "+select default-web options=\"a:web=Web\\na:other=Other\" icons=\"app:web sf:app.fill",
    );
    has(&out, "icons=\"app:mail ");
    has(&out, "value=a:web placeholder=");
    has_not(&out, "default-music");
    has(&out, "?apps 10 a:opener");
    let answers = answers.replace(".apps ", ".apps 1");
    has_not(&t.send(&answers), "?apps");
    let out = t.send("!change 0 default-web value=a:other");
    has(
        &out,
        "?set-default 20 a:opener type=x-scheme-handler/https app=a:other",
    );
    // It doesn't say that it opens anything else of these.
    has_not(&out, "text/html");
    has(&out, "value=a:other placeholder=");
    let out = t.send(".set-default 20 error=no");
    has(&out, "note=\"The default app couldn’t be changed\"");
    has(&out, "?apps 21 a:opener");
}

#[test]
fn the_display() {
    let mut t = Test::with_settings();
    t.send("+display c:display width=3840 height=2160 pixel-ratio=2 scale=2 drawn-scale=2");
    let out = t.send("!activate 0 to-display");
    has(&out, "looks like 1920 × 1080");
    has(&out, "Has no effect");
    // It only changes once someone lets go.
    let out = t.send("!input 0 opt-display-scale value=0.75");
    has(&out, "looks like 2560 × 1440");
    has_not(&out, ".set");
    let out = t.send("!change 0 opt-display-scale value=0.75");
    has(&out, ".set set-display-scale value=0.75");
    let out = t.send("@display c:display scale=1.5 drawn-scale=1.5");
    has(&out, "Only what apps draw");
    let out = t.send("!change 1 opt-display-rendering value=composited");
    has(&out, ".set set-display-rendering value=composited");
    has(&out, "Everything is drawn larger");
    has(&t.send("@display c:display limited"), "too many pixels");
}

#[test]
fn several_displays() {
    let mut t = Test::with_settings();
    t.send("+display c:display width=1000 height=800 pixel-ratio=1 scale=1 drawn-scale=1");
    t.send("+screen c:a name=Display x=0 y=0 width=1000 height=800 scale=1 pixel-ratio=1 pixels='1000 800' main");
    let out = t.send("!activate 0 to-display");
    has(&out, "+slider opt-display-scale");
    has_not(&out, "screens-");
    let out = t.send("+screen c:b name=Beamer x=1000 y=0 width=500 height=400 scale=1 pixel-ratio=1 pixels='500 400' window");
    has(&out, "+view screen-box-b");
    has(&out, "+slider screen-scale-b");
    has(&out, "+form-row screens-main-r-row");
    let out = t.send("!pointerdown 0 screen-box-b client-x=5 client-y=5 button=0");
    has(&out, "!ack pointerdown 0 capture=true");
    has(&t.send("!press 0 screens-add"), ".add c:b");
    let out = t.send("!change 0 screens-main value=b");
    has(&out, ".set set-display-screens");
}

#[test]
fn one_window() {
    let mut t = Test::with_settings();
    let out = t.send("!activate 0 main seat=c:s");
    has(&out, ".activate settings seat=c:s");
    let out = t.send("!activate 1 settings seat=c:s");
    has(&out, ".focus body seat=c:s");
    let out = t.send("!activate 0 to-about !press 0 launch-device seat=c:s");
    has(&out, "+form-row about-fact-1-row");
    has(&out, "?launch 0 apps:byo-device-info seat=c:s");
    has(&t.send("!close 0 settings"), "-menu main-menu");
    assert!(!t.2, "it ends with it");
}

/// Everything that can be searched for is there if the computer has it, and nothing is there twice.
#[test]
fn all_pages() {
    let mut t = Test::with_settings();
    t.send(HARDWARE);
    t.send(APPS);
    t.send("+desktop-theme settings:theme-old theme=old name=Old");
    t.send(ENTRIES);
    t.send("!activate 0 to-apps");
    t.send(".apps 0 apps='a:web a:other' .apps 1 apps=a:mail");
    t.send("+writing-tools a:writing !change 0 write-provider value=engine:ollama");
    t.send("+input-methods i:all available=\"abc=ABC\\njapanese=Japanese\"");
    t.send(
        "!change 0 input-sources value=\"abc\\njapanese\"
         !change 1 set-desktop-wallpaper value='/a.png' !change 2 set-desktop-fit value=contain",
    );
    for &(page, row, label, _) in &pages::SETTINGS {
        let found = Found {
            page,
            row: Some(row),
            label,
        };
        if row == "screens-main-r" {
            assert!(!t.0.is_there(&found), "there is only one");
            continue;
        }
        assert!(t.0.is_there(&found), "{page} has no {row}");
    }
    for info in &PAGES {
        let mut page = Page::new(());
        t.0.draw_page(info.name, &mut page);
        let commands = parse(std::str::from_utf8(&page.commands).unwrap()).unwrap();
        let mut ids = BTreeSet::new();
        for command in &commands {
            if let Command::Upsert { id, .. } = command {
                assert!(ids.insert(id.to_string()), "{id} is twice on {}", info.name);
            }
        }
        // These are only shown if there is something in them.
        assert!(
            ids.len() > 2 || matches!(info.name, "privacy" | "programs"),
            "{} is empty",
            info.name
        );
    }
}

#[test]
fn languages() {
    let (out, take) = test_out();
    let mut app = App::new(out);
    app.open(None);
    let mut send = |text: &str| {
        app.update(parse(text).unwrap());
        take()
    };
    send(
        "+appearance s:look color-scheme=dark +key-bindings s:keys style=mac
         !activate 0 to-keys",
    );
    let out = send(
        "+input-methods i:all available=\"abc=ABC\\njapanese=Japanese\\nkorean=Korean\" missing=Japanese",
    );
    assert!(out.contains("+button source-remove-abc"), "{out}");
    assert!(out.contains("japanese=Japanese\\nkorean=Korean"), "{out}");
    assert!(!out.contains("typing-predictions"), "{out}");
    let out = send("!change 0 source-add value=japanese");
    assert!(
        out.contains(".set input-sources value=\"abc\\njapanese\" type=list"),
        "{out}"
    );
    assert!(
        out.contains("+switch typing-predictions checked=true"),
        "{out}"
    );
    assert!(!out.contains("typing-shift-switches"), "{out}");
    let out = send(
        "!reorder 0 input order=\"source-japanese-row\\nsource-abc-row\" item=source-japanese-row",
    );
    assert!(out.contains("value=\"japanese\\nabc\""), "{out}");
    let out = send("!press 1 source-remove-abc");
    assert!(out.contains("value=japanese type=list"), "{out}");
    let out =
        send("!change 1 typing-learn checked=false !press 2 input-forget !press 3 input-fetch");
    assert!(out.contains(".set input-learn value=false"), "{out}");
    assert!(
        out.contains(".forget i:all") && out.contains(".fetch i:all"),
        "{out}"
    );
}

#[test]
fn hardware_pages() {
    let (out, take) = test_out();
    let mut app = App::new(out);
    app.open(None);
    let mut send = |text: &str| {
        app.update(parse(text).unwrap());
        take()
    };
    let out = send("!configure 0 settings width=500 height=400 !configure 1 settings active");
    assert!(
        out.contains("@app-window settings width=500 height=400"),
        "{out}"
    );
    let out = send(
        "+radio h:wifi kind=wifi name=Wi-Fi on
         +network h:net1 kind=wifi name=Home state=available strength=80 secure
         +audio-device h:sound3 name=Loud direction=output volume=0.5 chosen",
    );
    assert!(
        out.contains("+source-item go-network") && !out.contains("go-power"),
        "{out}"
    );
    let out = send("!activate 0 to-network");
    assert!(
        out.contains(".scan h:wifi") && out.contains("content=Home"),
        "{out}"
    );
    // It asks for the password first, and again if that is wrong.
    let out = send("!press 0 connect-net1 seat=c:s");
    assert!(out.contains("+text-field password-net1"), "{out}");
    assert!(out.contains(".focus password-net1 seat=c:s"), "{out}");
    send("!input 0 password-net1 value=wrong");
    let out = send("!change 0 password-net1 value=wrong entered");
    assert!(out.contains("?connect 0 h:net1 password=wrong"), "{out}");
    let out = send(".connect 0 error=password");
    assert!(out.contains("Incorrect password"), "{out}");
    assert!(out.contains("+text-field password-net1"), "{out}");
    let out = send("+network h:net1 kind=wifi name=Home state=connected saved");
    assert!(out.contains("+button disconnect-net1"), "{out}");
    assert!(send("!press 1 disconnect-net1").contains(".disconnect h:net1"));

    // A slider stays where it is until the new value is known.
    send("!activate 1 to-sound");
    let out = send("!input 1 level-sound3 value=0.8");
    assert!(
        out.contains(".set h:sound3 volume=0.8") && out.contains("80%"),
        "{out}"
    );
    let out = send("+audio-device h:sound3 name=Loud direction=output volume=0.7 chosen");
    assert!(!out.contains("70%"), "{out}");
    send("!change 1 level-sound3 value=0.9");
    let out = send("+audio-device h:sound3 name=Loud direction=output volume=0.9 chosen muted");
    assert!(out.contains("note=Muted"), "{out}");
    assert!(send("!change 2 radio-wifi checked=false").contains(".set h:wifi on=false"));
}

const PERMISSIONS: &str =
    "+permission orchestrator:permission-calendars label=Calendars note=All order=0
    +permission orchestrator:permission-passwords label=Passwords note=All order=1 once
    +permission orchestrator:permission-network label=Internet note=All order=2 sandbox
    +permission-choice orchestrator:choice-app-notes-calendars app=app-notes permission=calendars
        program='/usr/bin/notes' allowed=true used=1000
    +permission-choice orchestrator:choice-app-other-calendars app=app-other permission=calendars
        program='/usr/bin/other' allowed=false
    +permission-choice orchestrator:choice-app-notes-passwords app=app-notes permission=passwords
        program='/usr/bin/notes' allowed=ask
    +permission-choice orchestrator:choice-app-notes-network app=app-notes permission=network
        program='/usr/bin/notes' allowed=false
    +app-sandbox orchestrator:sandbox-app-notes app=app-notes program='/usr/bin/notes' wanted=true
        state=on lacks=''";

#[test]
fn privacy() {
    let mut t = Test::with_settings();
    has_not(&t.send("+view x"), "go-privacy");
    has(&t.send(PERMISSIONS), "+source-item go-privacy");
    t.send("+application apps:notes name=Notes");
    let out = t.send("!activate 0 to-privacy");
    has(&out, " only-people");
    has(&out, "+switch choice-app-notes-calendars checked=true");
    has(&out, "+switch choice-app-other-calendars checked=false");
    // It may ask, which is all that it can do.
    has(&out, "+switch choice-app-notes-passwords checked=true");
    has(&out, "label=Notes");
    has(&out, " days ago");
    has(&out, "+button ask-choice-app-other-calendars");
    let out = t.send("!change 0 choice-app-notes-calendars checked=false");
    has(
        &out,
        "?decide 0 orchestrator:session app=app-notes permission=calendars answer=deny",
    );
    t.send(".decide 0");
    let out = t.send("!press 0 ask-choice-app-other-calendars");
    has(&out, "app=app-other permission=calendars answer=ask");
    let out = t.send("!change 1 privacy-by value=app");
    has(&out, "+form-group of-app-notes");
    has(&out, "+form-group of-app-other");
}

#[test]
fn sandboxes() {
    let mut t = Test::with_settings();
    t.send(PERMISSIONS);
    let out = t.send("!activate 0 to-privacy");
    has(&out, "+switch choice-app-notes-network checked=false");
    has(&out, "Running in a sandbox");
    t.send("!change 0 choice-app-notes-network checked=true");
    let out = t.send(".decide 0 error=running");
    has(&out, "Quit the app to apply this change.");
    let out = t.send("!press 0 privacy-quit");
    has(&out, "permission=network answer=allow end");
    t.send(".decide 1");
    let out = t.send("!change 1 sandbox-app-notes checked=false");
    has(&out, "permission=sandbox answer=deny");
    // There is no switch for what isn't kept from it here.
    let sandbox = "@app-sandbox orchestrator:sandbox-app-notes state=partly lacks=network";
    let out = t.send(sandbox);
    has_not(&out, "+switch choice-app-notes-network");
    has(&out, "can’t restrict access to networks");
    let out =
        t.send("@app-sandbox orchestrator:sandbox-app-notes state=none lacks='files network'");
    has(&out, "doesn’t support sandboxes");
}

#[test]
fn notifications_and_the_clipboard() {
    let mut t = Test::with_settings();
    t.send(
        "+permission orchestrator:permission-notifications label=Notifications note=N
         +permission-choice orchestrator:choice-app-notes-notifications app=app-notes
            permission=notifications program='/usr/bin/notes' allowed=true
         +application apps:notes name=Notes",
    );
    let out = t.send("!activate 0 to-notifications");
    has(&out, " only-people");
    has(&out, "+switch choice-app-notes-notifications checked=true");
    let out = t.send("!change 0 opt-panel-do-not-disturb checked=true");
    has(&out, ".set set-panel-do-not-disturb value=true");
    let out = t.send("!change 1 choice-app-notes-notifications checked=false");
    has(&out, "app=app-notes permission=notifications answer=deny");

    let out = t.send("!activate 1 to-clipboard");
    has(&out, "+select opt-clipboard-days");
    let out = t.send("!change 2 opt-clipboard-share-with-host checked=false");
    has(&out, ".set set-clipboard-share-with-host value=false");
    let out = t.send("!change 3 opt-clipboard-history checked=false");
    has(&out, ".set set-clipboard-history value=false");
    has_not(&out, "+select opt-clipboard-days");
}

#[test]
fn settings_of_apps() {
    let mut t = Test::with_settings();
    t.send(PERMISSIONS);
    has_not(&t.send("+application apps:plain name=Plain"), "go-programs");
    let out = t.send(
        "+application apps:maps name=Maps { +action apps:maps_settings label=S name=settings }
         +application apps:notes name=Notes",
    );
    has(&out, "+source-item go-programs");
    let out = t.send("!activate 0 to-programs");
    has(&out, "+button program-set-maps");
    has(&out, "+button allowed-notes");
    has_not(&out, "+button program-set-notes");
    has_not(&out, "Plain");
    let out = t.send("!press 0 program-set-maps seat=c:s");
    has(&out, "apps:maps action=settings seat=c:s");
    let out = t.send("!press 1 allowed-notes");
    has(&out, "+form-group of-app-notes");
    has(&out, ".reveal of-app-notes");
}

#[test]
fn writing_tools() {
    let mut t = Test::with_settings();
    t.send("!activate 0 to-writing");
    assert_ne!(t.0.entered, "writing");
    let out = t.send("+writing-tools assistant:writing");
    // Nothing is looked for before someone opens the page.
    has(&out, "?providers 1 assistant:writing");
    has_not(&out, "?models");
    let out = t.send(
        ".providers 1 ids=\"engine:ollama\\nagent:claude\" labels=\"Ollama\\nClaude Code\" \
         notes=\"It runs on this computer.\\nText is sent to Anthropic.\"",
    );
    has(
        &out,
        "off=Off\\nengine:ollama=Ollama\\nagent:claude=Claude Code\\nserver=Server Address",
    );
    let out = t.send("!change 0 writing-provider value=agent:claude");
    has(&out, ".set write-provider value=agent:claude type=string");
    has(&out, "?models 2 assistant:writing provider=agent:claude");
    has(
        &t.send(".models 2 error=not-allowed"),
        "+button writing-allow",
    );
    let out = t.send("!press 0 writing-allow seat=c:s");
    has(
        &out,
        "?allow 3 assistant:writing provider=agent:claude seat=c:s",
    );
    has(&t.send(".allow 3 allowed"), "?models 4 ");
    let out = t.send(".models 4 ids=\"a\\nb\" labels=\"A\\nB\" efforts=\"low high\\n\"");
    has(&out, "auto=Automatic\\na=A\\nb=B");
    has(&out, "auto=Lowest\\nlow=Low\\nhigh=High");
    // The other one has none.
    t.send("!change 0 writing-model value=b");
    assert_eq!(t.0.writing.values_for_tests(), ["agent:claude", "b"]);

    let out = t.send("!change 0 write-allowed value=\"agent:claude\\nserver:https://a.org\"");
    has(&out, "https://a.org");
    let out = t.send("!press 0 writing-forget-0");
    has(
        &out,
        ".set write-allowed value=server:https://a.org type=list",
    );
    let out = t.send("!press 0 writing-drop-0 !change 0 writing-add value=Dutch");
    has(&out, "Korean\\nDutch\" type=list");
}
