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
    +backlight h:light level=0.5
    +audio-system h:audio name=PipeWire streams links levels
    +network-system h:networks name=NetworkManager join configure import
    +system-clock h:clock zone=UTC can-sync changeable
    +system-language h:language language=de_DE.UTF-8 available='de_DE.UTF-8\\nen_US.UTF-8' changeable
    +print-system h:printers name=CUPS
    +user-account h:user-1000 name='Ana Silva' login=ana own changeable
    +storage h:storage-0 name=System path=/ size=100000000000 free=25000000000 system";

const ACCOUNT: &str =
    "+link-account d:account state=ready name='Ana Silva' recovery=devices recovery-wait=3
    +linked-device d:here name=Laptop kind=laptop own this state=online
    +linked-device d:phone name=Phone kind=phone own state=online
    +linked-person d:bob name=Bob state=accepted
    +linked-group d:lee name=Lee kind=family shared role=organizer state=member
    +shared-settings t:settings state=alone";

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
fn text_can_be_tuned() {
    let mut t = Test::new();
    let out = t.send("+appearance s:look color-scheme=light");
    has(&out, "+slider text-contrast");
    has(&out, "+view samples");
    has_not(&out, "+slider text-sharpness");
    let out = t.send("!input 0 text-contrast value=1.4");
    has(&out, "140%");
    has(&out, ".set s:look text-contrast=1.4");
    // What is usual isn't kept, so that it can change.
    let out = t.send("!change 0 text-contrast value=1");
    has(&out, ".set s:look ~text-contrast");
    has(
        &t.send("@appearance s:look text-smoothing=subpixel"),
        "+slider text-sharpness",
    );
    let out = t.send("@appearance s:look text-smoothing=off");
    has(&out, "-slider text-contrast");
    has(&out, "text-sample-row");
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
    // There is only the present one, until someone wants another.
    has(&out, "+form-row theme-row label=Theme note=Default");
    has(&out, "+view theme-now ");
    has_not(&out, "+view style-");
    has(&out, "+view scheme-dark");
    has_not(&t.send("!pointerdown 0 style-1"), ".set");
    let out = t.send("!press 0 theme-change");
    has(&out, "+app-window themes-sheet");
    has(&out, "content=Modern");
    has(&out, "+text style-0-label content=Default");
    has(&out, "+text style-1-label content=Alpha");
    has(&out, "+text style-2-label content=Beta");
    let out = t.send("!pointerdown 1 style-1 !pointerdown 2 style-0 !pointerdown 3 style-9");
    has(&out, ".set s:look theme=a");
    has(&out, ".set s:look ~theme");
    has(&t.send("!press 1 themes-done"), "-app-window themes-sheet");
    let out = t.send("@appearance s:look theme=a color-scheme=light accent='#000080'");
    has(&out, "note=\"Alpha only has a light appearance\"");
    has(&out, "note=\"Set by Alpha\"");
    has_not(&out, "+view scheme-light");
    has_not(&out, "+view scheme-dark");
    has_not(&out, "+view accent-1");
    let out = t.send("@desktop-theme s:theme-a mistakes=\"Line 3: no\\nLine 4: no\"");
    has(&out, "ignored. Line 3: no\"");
    has(&t.send("@appearance s:look ~theme"), "+view scheme-dark");
}

#[test]
fn choosing_a_theme_with_keys() {
    let mut t = Test::with_settings();
    t.send(
        "+desktop-theme s:theme-x theme=own name=Own
         +desktop-theme s:theme-c theme=cupertino-classic name='Cupertino Classic'
         +desktop-theme s:theme-r theme=redmond-classic name='Redmond Classic'
         +desktop-theme s:theme-v theme=redmond-vintage name='Redmond Vintage'
         +desktop-theme s:standard standard preview=/none/light.png preview-dark=/none/dark.png",
    );
    let out = t.send("!press 0 theme-change");
    // By family, and the oldest first
    let names = [
        "Default",
        "\"Redmond Vintage\"",
        "\"Redmond Classic\"",
        "\"Cupertino Classic\"",
        "Own",
    ];
    for (i, name) in names.iter().enumerate() {
        has(&out, &format!("+text style-{i}-label content={name}"));
    }
    has(&out, "content=Others");
    let out = t.send("!keydown 0 themes-body key=ArrowDown");
    has(&out, ".set s:look theme=redmond-vintage");
    has(&out, "!ack keydown 0 handled=true");
    has(&out, ".reveal style-1");
    t.send("@appearance s:look theme=redmond-vintage");
    let out = t.send("!keydown 1 themes-body key=ArrowUp");
    has(&out, ".set s:look ~theme");
    has(
        &t.send("!keydown 2 themes-body key=End"),
        ".set s:look theme=own",
    );
    // It is narrower in a narrow window.
    t.send("!close 0 themes-sheet !configure 0 settings width=360 height=600");
    let out = t.send("!press 1 theme-change");
    has(&out, "width=336");
    let out = t.send("!keydown 3 themes-body key=Escape");
    has(&out, "-app-window themes-sheet");
}

#[test]
fn pictures_of_themes() {
    let folder = std::env::temp_dir().join(format!("byo-theme-pictures-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("a.png");
    let picture = byo_kit::icons::Picture {
        width: 8,
        height: 5,
        rgba: vec![255; 8 * 5 * 4],
    };
    std::fs::write(&file, picture.to_png().unwrap()).unwrap();
    let mut t = Test::with_settings();
    let theme = format!(
        "+desktop-theme s:theme-a theme=a name=Alpha preview='{}' preview-version=",
        file.display()
    );
    t.send(&format!("{theme}1"));
    let out = t.send("@appearance s:look theme=a");
    has(&out, "background-image=$img(");
    has_not(&out, "+view theme-now-window");
    // Another one takes its place.
    let out = t.send(&format!("{theme}2"));
    has(&out, "background-image=$img(");
    has(&out, "a=d,d=I");
    // Without one, it is drawn.
    let out = t.send("+desktop-theme s:theme-a theme=a name=Alpha preview=/none/a.png");
    has(&out, "+view theme-now-window");
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn accents_of_a_theme() {
    let mut t = Test::with_settings();
    t.send(
        "+desktop-theme s:theme-a theme=a name=Alpha accent='#000080' \
         accents='sea #000080 Deep sea\\nmoss #004000 Moss'",
    );
    let out = t.send("@appearance s:look theme=a accent='#000080'");
    // Nobody has chosen one, so apps have their own.
    has(&out, "note=Multicolor");
    has(&out, "aria-label=Moss");
    has_not(&out, "Colorful toolbar icons");
    has_not(&out, "+view accent-1");
    let out = t.send("!pointerdown 0 theme-accent-1 !pointerdown 1 theme-accent-2");
    has(&out, ".set s:look theme-accent=moss");
    let out = t.send("@appearance s:look theme-accent=moss accent='#004000'");
    has(&out, "note=Moss");
    has(&out, "Colorful toolbar icons");
    let out = t.send("!change 0 icon-colors checked=true !pointerdown 2 theme-accent-multicolor");
    has(&out, ".set s:look icon-colors=own");
    has(&out, ".set s:look ~theme-accent");
    has(&t.send("@appearance s:look ~theme"), "+view accent-1");
}

/// The props of a theme with a combination, and one of someone's own
fn combinations() -> String {
    let usual = ["#c0c0c0"; 14].join(" ");
    let other = ["#d5ccbb"; 14].join(" ");
    format!(
        "colors='usual {usual} Standard\\nsand {other} Sand\\nsaved:0 {other} My own' colors-now=usual \
         colors-shown='{usual}' saved-colors='My own: face=#d5ccbb'"
    )
}

#[test]
fn combinations_of_a_theme() {
    let mut t = Test::with_settings();
    t.send(&format!(
        "+desktop-theme s:theme-a theme=a name=Alpha {}",
        combinations()
    ));
    let out = t.send("@appearance s:look theme=a");
    has(&out, "+form-row combos-row label=\"Color scheme\"");
    has(
        &out,
        "options=\"usual=Standard\\nsand=Sand\\nsaved:0=My own\"",
    );
    has(&out, "icons=\"$img(");
    has(&out, "value=usual");
    has_not(&out, "combos-delete");
    has_not(&t.send("!change 10 combo value=custom"), ".set");
    let out = t.send("!change 11 combo value=sand !change 12 combo value=saved:0");
    has(&out, ".set s:look colors-a=sand ~theme-accent");
    has(&out, ".set s:look colors-a=\"face=#d5ccbb\" ~theme-accent");

    let out = t.send("!press 0 combos-custom");
    has(&out, "+app-window colors-sheet");
    has(&out, "+color-well well-title-end");
    let out = t.send("!input 0 well-face value='#806040'");
    has(&out, "background-color=\"#806040\"");
    has_not(&out, ".set");
    let out = t.send("!press 1 colors-apply");
    has(&out, "-app-window colors-sheet");
    has(&out, "colors-a=\"face=#806040 text=#c0c0c0");
    has_not(&out, "window-text");

    // Nothing is different, or everything is as it was in the beginning.
    has_not(
        &t.send("!press 2 combos-custom !press 3 colors-cancel"),
        ".set",
    );
    let out = t.send("!press 4 combos-custom !press 5 colors-usual !press 6 colors-apply");
    has(&out, ".set s:look ~colors-a ~theme-accent");

    t.send("!press 7 combos-custom !change 0 well-desktop value='#102030'");
    has(&t.send("!press 8 colors-save"), "+alert colors-name");
    let out = t.send("!press 9 colors-name button=save text='Night: 2'");
    has(
        &out,
        "saved-colors-a=\"My own: face=#d5ccbb\\nNight: 2: face=#c0c0c0",
    );
    has(&out, "-app-window colors-sheet");

    let out = t.send("@desktop-theme s:theme-a colors-now=custom");
    has(&out, "saved:0=My own\\ncustom=Custom\"");
    t.send("@desktop-theme s:theme-a colors-now=saved:0");
    has(
        &t.send("!press 10 combos-delete"),
        "title=\"Delete “My own”?\"",
    );
    let out = t.send("!press 11 colors-ask button=delete");
    has(&out, ".set s:look ~colors-a ~saved-colors-a");
}

#[test]
fn buttons_of_windows_with_a_theme() {
    let mut t = Test::with_settings();
    t.send("+desktop-theme s:theme-a theme=a name=Alpha window-buttons=split");
    let out = t.send("!activate 0 to-windows");
    has(&out, "+view window-side-right");
    has_not(&out, "+view window-side-split");
    // It says what there is, and not that it is as the theme says.
    has_not(&out, "Theme default");
    let out = t.send("@appearance s:look theme=a window-buttons=split");
    has(&out, "+view window-side-split");
    has_not(&out, "+view window-side-menu");
    // Some themes have others.
    let out = t.send("@desktop-theme s:theme-a window-buttons=menu");
    has(&out, "+view window-side-menu");
    let out = t.send("!pointerdown 1 window-side-right !pointerdown 2 window-side-left");
    has(&out, ".set s:look window-buttons=right");
    has(&out, ".set set-windows-buttons value=right");
    has(&out, ".set s:look window-buttons=left");
}

#[test]
fn how_things_are_made() {
    let mut t = Test::with_settings();
    t.send("+desktop-theme s:theme-a theme=a name=Alpha titlebars=always");
    let out = t.send("!change 0 scroll-bars value=always");
    has(&out, ".set s:look scroll-bars=always");
    let out = t.send("!change 1 set-appearance-scroll-bars value=overlay");
    has(&out, "value=overlay");
    let out = t.send("@appearance s:look theme=a titlebars=always");
    let options = "options=\"auto=Only when needed\\nalways=Always\" value=always";
    has(&out, options);
    let out = t.send("!change 2 titlebars value=auto");
    has(&out, ".set s:look titlebars=auto");
    has(&out, "nalways=Always\" value=auto");
    // In a file, this is the same as nothing.
    let out = t.send("!change 3 set-appearance-titlebars value=usual type=string");
    has(&out, options);
}

#[test]
fn another_theme_asks_about_other_settings() {
    let mut t = Test::with_settings();
    t.send(
        "+desktop-theme s:theme-a theme=a name=Alpha scroll-bars=always dock-look=taskbar
         !press 0 theme-change",
    );
    // All that stays is written at once.
    let out = t.send("!pointerdown 0 style-1");
    has(&out, ".set s:look theme=a dock-look=dock");
    // Scroll bars belong to the look.
    has_not(&out, "scroll-bars=");
    has_not(&out, "+app-window match-ask");
    t.send("@appearance s:look theme=a dock-look=dock scroll-bars=always");
    let out = t.send("!press 1 themes-done");
    has(&out, "-app-window themes-sheet");
    has(
        &out,
        "+app-window match-ask title=\"Match other settings to “Alpha”?\"",
    );
    has(&out, "for dock style.");
    has(&out, "+view match-picture-keep-desktop ");
    has(&out, "+view match-picture-match-desktop ");
    // Each is a small picture of a whole one, with the dock or the taskbar.
    has(
        &out,
        "background-image=$view(match-picture-keep-desktop-source)",
    );
    has(&out, "+view match-picture-keep-desktop-dock ");
    has(&out, "+view match-picture-match-desktop-taskbar ");
    has(&out, "+window-sample match-picture-match-desktop-front ");
    let out = t.send("!resize 0 match-ask-column width=460 height=321");
    has(&out, "@app-window match-ask height=321");

    let out = t.send("!press 2 match-ask-customize");
    has(&out, "-app-window match-ask");
    has(&out, "+app-window match-sheet");
    // Everything is closed at first, and each group can be changed at once.
    has_not(&out, "+form-row match-dock-look-row");
    has(
        &out,
        "+checkbox match-group-desktop label=\"Match theme\" checked=false",
    );
    has(
        &out,
        "+checkbox match-group-scrolling label=\"Match theme\" checked=true events=change class=shrink-0 disabled",
    );
    let out = t.send("!change 0 match-group-desktop checked=true");
    has(&out, ".set s:look ~dock-look");
    has_not(&out, "~scroll-bars");
    let out = t.send("!change 1 match-group-desktop checked=false");
    has(&out, ".set s:look dock-look=dock");
    let out = t.send("!press 2 match-open-desktop");
    has(&out, "+form-row match-dock-look-row");
    has(&out, "note=\"Recommended: Taskbar\"");
    has_not(&out, "+form-row match-overscroll-row");
    // Some are as before, and some aren't.
    let out = t.send("!change 2 match-set-dock-side value=left");
    has(&out, ".set s:look dock-side=left");
    // The sheet is as high as what is in it.
    t.send("!resize 1 match-room width=400 height=300");
    let out = t.send("!resize 2 match-all-rows width=400 height=350");
    has(&out, "@app-window match-sheet height=450");
    has_not(
        &t.send("!resize 3 match-room width=400 height=320"),
        "@app-window",
    );
    let out = t.send("!press 3 match-open-desktop");
    has(&out, "-form-row match-dock-look-row");
    t.send("!change 3 match-set-dock-side value=bottom");
    let out = t.send("!change 2 match-set-overscroll value=off !press 3 match-all");
    has(&out, ".set s:look overscroll=off");
    has(&out, ".set s:look ~dock-look ~overscroll");
    let out = t.send("!press 4 match-done");
    has(&out, "-app-window match-sheet");

    // All of that is one step.
    has(&out, "label=\"Undo Change of Theme\"");
    let out = t.send("!activate 0 do-undo");
    has(&out, ".unset set-appearance-theme");
    has(&out, "+menu-item do-undo label=Undo ");
    has(&out, "label=\"Redo Change of Theme\"");
    has(
        &t.send("!keydown 0 body key=z mod-meta mod-shift"),
        ".set set-appearance-theme value=a type=string",
    );
}

#[test]
fn a_question_without_an_answer() {
    let mut t = Test::with_settings();
    t.send("+desktop-theme s:theme-a theme=a name=Alpha dock-look=taskbar");
    t.send("!press 0 theme-change !pointerdown 0 style-1");
    t.send("@appearance s:look theme=a dock-look=dock");
    has(&t.send("!press 1 themes-done"), "+app-window match-ask");
    let out = t.send("!keydown 0 match-ask-body key=Enter repeat");
    has_not(&out, "-app-window");
    let out = t.send("!keydown 1 match-ask-body key=Escape");
    has(&out, "-app-window match-ask");
    has_not(&out, ".set ");
    // The sheet can be opened at any time.
    let out = t.send("!press 3 theme-match");
    has(&out, "+app-window match-sheet");
    has(
        &t.send("!press 4 match-open-scrolling"),
        "+select match-set-scroll-bars",
    );
    has(&t.send("!close 0 match-sheet"), "-app-window match-sheet");
    // With the same theme, there is nothing to ask.
    t.send("!press 4 theme-change !pointerdown 1 style-0");
    let out = t.send("!pointerdown 2 style-1 !press 5 themes-done");
    has_not(&out, "+app-window match-ask");
}

#[test]
fn undoing_settings() {
    let mut t = Test::with_settings();
    has_not(&t.send("!activate 0 to-files"), "Undo Change");
    let out = t.send("!change 0 opt-search-content checked=false");
    has(
        &out,
        "label=\"Undo Change of Search\" shortcut=Ctrl+Z standard=undo",
    );
    t.send("!pointerdown 0 accent-1");
    let out = t.send("!keydown 0 body key=z mod-meta");
    has(&out, "!ack keydown 0 handled=true");
    has(&out, ".unset set-appearance-accent");
    has(&out, "label=\"Redo Change of Accent Color\"");
    let out = t.send("!activate 1 do-undo");
    has(&out, ".unset set-search-content");
    has(&out, "+switch opt-search-content checked=true");
    has(
        &t.send("!activate 2 do-redo"),
        ".set set-search-content value=false",
    );
    // What another program says counts, and there is nothing left.
    let out = t.send("!change 1 set-search-content value=true");
    has(&out, "+menu-item do-undo label=Undo ");
    has_not(&t.send("!activate 3 do-undo"), "set-search-content");
    // Those that have their own objects can be undone, too.
    t.send("+writing-tools a:writing !activate 4 to-writing");
    let out = t.send("!change 2 writing-address value=http://a");
    has(&out, "label=\"Undo Change of Address\"");
    let out = t.send("!activate 5 do-undo");
    has(&out, ".set write-address value=\"\" type=string");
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
    t.send("!activate 1 to-spelling");
    let out = t.send("!change 2 spell-add value=de_DE");
    has(&out, ".set set-text-spelling value=de_DE");
    has(&out, "label=\"German (Germany)\"");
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
fn wallpapers_from_the_web() {
    let mut t = Test::with_settings();
    has_not(&t.send("!activate 3 to-desktop"), "wall-source");
    let out = t.send(
        "+opener a:opener +wallpapers w:all state=off sources='commons=Wikimedia Commons\\nmet=The Met'",
    );
    has(&out, "+select opt-wallpapers-source");
    has(
        &out,
        "off=Your Choice\\ncommons=Wikimedia Commons\\nmet=The Met",
    );
    has(&out, "can see your IP address");
    let out = t.send("!change 0 opt-wallpapers-source value=met");
    has(&out, ".set set-wallpapers-source value=met");
    let out = t.send(
        "+wallpapers w:all state=ok source=met host=collectionapi.metmuseum.org topic=cities \
         sources='met=The Met' topics='cities=Cities'
         +wallpaper w:now path='/a.jpg' title=Wheat by=Vincent date=1889 license='Public domain' url='https://a.org/1'",
    );
    has(&out, "Images come from collectionapi.metmuseum.org, which");
    has(&out, "+thumbnail wall-now-0-picture path=");
    has(&out, "content=\"Vincent, 1889, Public domain\"");
    has(&out, "-form-row wall-row");
    has_not(&out, "wall-license-0");
    has(&t.send("!press 0 wall-next"), "?next 1 w:all");
    let out = t.send("!press 1 wall-page-0");
    has(&out, "?open ");
    has(&out, "https://a.org/1");
}

#[test]
fn looking_for_wallpapers() {
    let mut t = Test::with_settings();
    let about = "sources='collection=Ours\nmet=The Met'";
    t.send(&format!("+wallpapers w:all state=off {about}"));
    let out = t.send("!activate 3 to-desktop !press 0 link-online-wallpapers");
    has(&out, "+view page-online-wallpapers");
    // Nobody is asked before someone wants that.
    has_not(&out, "?browse");
    let out = t.send("!change 0 web-source value=met");
    has(&out, "Images from The Met");
    has_not(&out, "?browse");
    has(
        &t.send("!press 1 web-show"),
        "?browse 1 w:all source=met topic=\"\"",
    );
    let shown = "browse-source=met browse-topics='a=Art\nb=Birds' browse-topic=a browse-more";
    let out = t.send(&format!(
        "+wallpapers w:all state=off {about} {shown} browse-state=ok
         +wallpaper-choice w:met-7 n=0 path=/c/7.jpg title=Wheat by=Vincent date=1889 license=CC0 url='https://a.org/7'",
    ));
    has(&out, "content=Wheat");
    has(&out, "content=\"Vincent · 1889 · CC0\"");
    has(
        &t.send("!change 1 web-topic value=b"),
        "?browse 2 w:all source=met topic=b",
    );
    has(&t.send("!press 2 web-more"), "?browse 3 w:all more");
    has(
        &t.send("+opener a:opener !pointerdown 0 web-page-0"),
        "https://a.org/7",
    );
    let out = t.send("!pointerdown 1 web-pick-0");
    has(&out, "?choose 4 w:all picture=met-7");
    has(&out, "content=Downloading…");
    let out = t.send(".choose 4 error='The image is too large'");
    has(&out, "The image is too large");
    has(&t.send("!activate 4 to-looks"), "?browse 5 w:all\n");
}

#[test]
fn drawn_wallpapers_and_screen_savers() {
    let mut t = Test::with_settings();
    let out = t.send("!activate 3 to-desktop");
    has(&out, "+button gallery-all-abstract");
    let out = t.send("!pointerdown 0 wall-pick-abstract-bloom");
    has(&out, ".set set-desktop-wallpaper value=drawn:bloom");
    has(&out, ".set set-wallpapers-source value=off");
    has(&out, "content=Bloom");
    // It has a size of its own, so nothing has to be scaled.
    has_not(&out, "opt-desktop-fit");
    let out = t.send("!pointerdown 1 wall-plain-4");
    has(&out, ".set set-desktop-color value=\"#008080\"");
    has(&out, ".set set-desktop-wallpaper value=\"\"");

    let out = t.send("!activate 4 to-screensaver");
    has(&out, "+screensaver-view saver-live saver=aurora");
    let out = t.send("!pointerdown 2 saver-pick-classic-pipes !press 0 saver-start");
    has(&out, ".set set-screensaver-saver value=pipes");
    has(&out, ".start screensaver:all");
    // What can be changed about it
    let out = t.send("!press 1 saver-options");
    has(&out, "+app-window saver-sheet title=Plumbing");
    has(&out, "+slider saver-opt-speed min=0.25");
    let out = t.send("!change 0 saver-opt-speed value=2 !change 1 saver-opt-color value=blue");
    let changed = "value=\"pipes.speed=2\\npipes.color=blue\" type=list";
    has(&out, &format!(".set set-screensaver-options {changed}"));
    has(&out, "options=\"speed=2\\ncolor=blue\"");
    let out = t.send("!press 2 saver-usual !press 3 saver-done");
    has(&out, ".set set-screensaver-options value=\"\" type=list");
    has(&out, "-app-window saver-sheet");
    let out = t.send("!pointerdown 3 saver-pick-basic-message");
    has(&out, "+text-field opt-screensaver-text");
    // They are also there without a battery.
    let out = t.send("!activate 5 to-power");
    has(&out, "+select opt-screensaver-display-off");
    has_not(&out, "opt-screensaver-sleep-battery");
}

#[test]
fn desktop_dock_and_windows() {
    let mut t = Test::with_settings();
    let out = t.send("!activate 3 to-desktop");
    // It is inside another page, and not next to it.
    has(&out, "-navigation-view steps-looks");
    has(&out, "+navigation-view steps-workspace");
    has(&out, "+view page-workspace");
    has(&out, "+view page-desktop");
    has(&out, "panes=content");
    has(&out, ".scroll-to inner-workspace-scroll y=0");
    has(
        &t.send("!press 0 wall-choose"),
        "+file-dialog file-wallpaper mode=open",
    );
    let out = t.send("!select 0 file-wallpaper paths=\"/a/b c.png\"");
    has(&out, "-file-dialog file-wallpaper");
    has(&out, ".set set-desktop-wallpaper value=\"/a/b c.png\"");
    has(&out, "content=\"b c.png\"");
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
    has(&out, "skin-picture-chosen");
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
    let out = t.send("!change 5 opt-dock-style value=icons");
    has(&out, "+view pick-dock-position-top");
    has_not(&out, "+switch opt-dock-autohide");
    let out = t.send("!pointerdown 6 pick-launcher-style-two-columns");
    has(&out, ".set set-launcher-style value=two-columns");
    let out = t.send("!change 5 opt-launcher-on-desktop checked=true");
    has(&out, ".set set-launcher-on-desktop value=true");
    let out = t.send("!change 5 set-launcher-pinned value=\"a b\"");
    has(&out, "+button launcher-reset label=Reset size=sm");
    let out = t.send("!press 0 launcher-reset");
    has(&out, ".unset set-launcher-pinned");
    has(&out, "disabled");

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
    t.send("!open 1 main url=byo-settings:bluetooth !open 2 main url=byo-settings:nothing");
    assert_eq!(t.0.entered.name(), "looks");
    has(&t.send(HARDWARE), "+view page-bluetooth");
    // The arrows go through what is in the sidebar.
    let out = t.send("!activate 0 to-lock !activate 1 do-previous");
    has(&out, "+view page-lock");
    has(&out, "+view page-programs");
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
    has(&out, "200% (Recommended)\\nLooks like 1920 × 1080");
    has(&out, "mark=2");
    has(&out, "Has no effect");
    // It only changes once someone lets go.
    let out = t.send("!input 0 opt-display-scale value=1.5");
    has(&out, "Looks like 2560 × 1440");
    has_not(&out, ".set");
    let out = t.send("!change 0 opt-display-scale value=1.5");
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
    // Another resolution only stays if someone sees it.
    t.send("@screen c:b mode=500x400@60 modes='500x400@60 320x200@60'");
    let out = t.send("!change 0 screen-mode-b value=320x200@60");
    has(&out, "mode=320x200@60");
    has(&out, "+alert mode-keep");
    has(&out, "+timer mode-time delay=15000");
    let out = t.send("!fire 0 mode-time");
    has(&out, ".set set-display-screens");
    has(&out, "-alert mode-keep");
    has_not(&out, "mode=320x200");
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
    t.send(&format!(
        "+desktop-theme settings:theme-old theme=old name=Old {}",
        combinations()
    ));
    t.send("@appearance s:look theme=old");
    t.send(ENTRIES);
    t.send("+screen c:a name=Display width=1000 height=800 main hdr-capable mode=1000x800@60 modes=\"1000x800@60 800x600@60\" depth=32 depths=\"32 16\" renderers=\"gpu software plain\"");
    t.send("!activate 0 to-apps");
    t.send(".apps 0 apps='a:web a:other' .apps 1 apps=a:mail");
    t.send("+writing-tools a:writing !change 0 write-provider value=engine:ollama");
    t.send("+speech s:main voices='say:Anna=Anna' +dictation d:main languages='de=German'");
    t.send("+wallpapers w:all state=ok source=met host=a.org sources='met=The Met' !change 9 set-wallpapers-source value=met");
    t.send("+components c:components version=1");
    t.send("!activate 0 to-components");
    t.send(".components 1 ids=ffmpeg names=ffmpeg kinds=program states=installed removable=yes");
    t.send("+input-methods i:all available=\"abc=ABC\\njapanese=Japanese\"");
    t.send(
        "!change 0 input-sources value=\"abc\\njapanese\"
         !change 1 set-desktop-wallpaper value='/a.png' !change 2 set-desktop-fit value=contain",
    );
    t.send("!change 3 set-appearance-app-icon-shape value=circle");
    // Only a language that isn't complete has missing texts.
    t.send("!change 4 set-region-language value=mn-Mong");
    t.send(ACCOUNT);
    t.send("+locker lock:screen ways=\"pin=none\\npattern=none\\nfingerprint=none\\nkey=none\\nface=none\" keys=\"\"");
    for &(page, row, label, _) in &pages::SETTINGS {
        // Only a phone has it.
        device::set(WINDOW, page == home::NAME);
        let found = Found {
            place: Place::page(page),
            row: Some(row),
            label: label.to_owned(),
        };
        if ["screens-main-r", "neighbors-r", "search-index-r"].contains(&row) {
            assert!(
                !t.0.is_there(&found),
                "there is one screen, no other device and no index"
            );
            continue;
        }
        // Some of the desktop are only there for images from the web, and others only for those of someone's own.
        let is_there = ["met", "off"].into_iter().any(|source| {
            t.send(&format!("!change 9 set-wallpapers-source value={source}"));
            t.0.is_there(&found)
        });
        assert!(is_there, "{page} has no {row}");
    }
    device::set(WINDOW, false);
    t.send(PERMISSIONS);
    let singles = t.0.singles().into_iter().map(|(place, _)| place);
    let named = PAGES.iter().map(|info| Place::page(info.name));
    // Those from `byo-devices-pages` are only right for the place that is shown.
    let is_ours = |p: &Place| p.page == account::TOGETHER || !account::has(p.page);
    for place in named.chain(singles).filter(is_ours).collect::<Vec<_>>() {
        let name = place.name();
        let mut page = Page::new(());
        // The page that leads to it is there as well.
        if let Some(parent) = place.parent().filter(is_ours) {
            t.0.draw_page(&parent, &mut page);
        }
        t.0.draw_page(&place, &mut page);
        let commands = parse(std::str::from_utf8(&page.commands).unwrap()).unwrap();
        let mut ids = BTreeSet::new();
        for command in &commands {
            if let Command::Upsert { id, .. } = command {
                assert!(ids.insert(id.to_string()), "{id} is twice on {name}");
            }
        }
        // They are only shown if there is something in them.
        assert!(ids.len() > 2 || name == "printers", "{name} is empty");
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
         !activate 0 to-input",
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
         +network-system h:networks name=NetworkManager join configure import
         +network h:net1 kind=wifi name=Home state=available strength=80 secure
         +audio-device h:sound3 name=Loud direction=output volume=0.5 chosen",
    );
    assert!(
        out.contains("+source-item go-wifi") && !out.contains("go-power"),
        "{out}"
    );
    let out = send("!activate 0 to-wifi");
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
    has_not(&t.send("!activate 0 to-privacy"), "link-permission-");
    let out = t.send(PERMISSIONS);
    // Each has a page of its own, and says here how many have it.
    has(
        &out,
        "+text link-permission-calendars-value content=\"1 app\"",
    );
    has(&out, "+text link-permission-network-value content=None");
    has_not(&out, "+switch");
    t.send("+application apps:notes name=Notes");
    let out = t.send("!press 0 link-permission-calendars");
    has(&out, "+view page-permission-calendars");
    has(&out, " only-people");
    has(&out, "+switch choice-app-notes-calendars checked=true");
    has(&out, "+switch choice-app-other-calendars checked=false");
    has_not(&out, "+switch choice-app-notes-passwords");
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
    let out = t.send("!activate 1 to-permission-passwords");
    // It may ask, which is all that it can do.
    has(&out, "+switch choice-app-notes-passwords checked=true");

    // The page of an app has all of its own, and nothing of others.
    let out = t.send("!open 0 main url=byo-settings:app-notes");
    has(&out, "+view page-app-notes");
    has(&out, " only-people");
    has(
        &out,
        "+form-row choice-app-notes-calendars-row label=Calendars",
    );
    has(&out, "+switch choice-app-notes-passwords");
    has(&out, "+switch sandbox-app-notes");
    has_not(&out, "+switch choice-app-other-calendars");
    let out = t.send("!change 1 choice-app-notes-calendars checked=true");
    has(&out, "app=app-notes permission=calendars answer=allow");
    // One that isn't installed has a page, too, which says what it is.
    let out = t.send("!activate 2 to-app-other");
    has(&out, "/usr/bin/other");
    // Nobody has asked for that, whoever wrote the address.
    t.send("!open 1 main url=byo-settings:app-nobody");
    assert_eq!(t.0.entered.name(), "programs");
}

#[test]
fn sandboxes() {
    let mut t = Test::with_settings();
    t.send(PERMISSIONS);
    has(&t.send("!activate 0 to-sandboxes"), "Running in a sandbox");
    let out = t.send("!activate 1 to-app-notes");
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
fn badges_of_apps() {
    let mut t = Test::with_settings();
    t.send(
        "+application apps:byo-chat name=Messages counts badge=2
         +application apps:byo-mailbox name=Mail counts
         +application apps:byo-notes name=Notes",
    );
    let out = t.send("!activate 0 to-notifications");
    has(&out, "+switch opt-apps-badges checked=true");
    has(&out, "+switch badge-of-byo-chat checked=true");
    has(&out, "+switch badge-of-byo-mailbox checked=true");
    has_not(&out, "badge-of-byo-notes");
    let out = t.send("!change 0 badge-of-byo-chat checked=false");
    has(&out, ".set set-apps-without-badge value=byo-chat type=list");
    let out = t.send("!change 1 badge-of-byo-mailbox checked=false");
    has(&out, "value=\"byo-chat\\nbyo-mailbox\" type=list");
    let out = t.send("!change 2 badge-of-byo-chat checked=true");
    has(
        &out,
        ".set set-apps-without-badge value=byo-mailbox type=list",
    );
    let out = t.send("!change 3 opt-apps-badges checked=false");
    has(&out, ".set set-apps-badges value=false");
    has_not(&out, "+switch badge-of-byo-chat");
}

#[test]
fn apps_in_the_background() {
    let mut t = Test::with_settings();
    t.send("+application apps:byo-reader name=Reader background=30 +application apps:x name=X");
    let out = t.send("!activate 0 to-programs");
    has(&out, "+switch opt-background-enabled checked=true");
    has(&out, "+switch background-of-byo-reader checked=true");
    has_not(&out, "background-of-x");
    let out = t.send("!change 0 background-of-byo-reader checked=false");
    has(
        &out,
        ".set set-background-without value=byo-reader type=list",
    );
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
    t.send("+application apps:plain name=Plain !activate 0 to-programs");
    let out = t.send(
        "+application apps:maps name=Maps { +action apps:maps_settings label=S name=settings }
         +application apps:notes name=Notes",
    );
    has(&out, "+button link-app-maps");
    has(&out, "+button link-app-notes");
    has(&out, "+button link-apps");
    // There is nothing to change about it.
    has_not(&out, "Plain");
    let out = t.send("!press 0 link-app-notes");
    has(&out, "+switch choice-app-notes-calendars");
    has_not(&out, "+button program-set-notes");
    has(
        &t.send("!press 1 link-app-maps"),
        "+button program-set-maps",
    );
    let out = t.send("!press 2 program-set-maps seat=c:s");
    has(&out, "apps:maps action=settings seat=c:s");
}

#[test]
fn what_an_app_opens() {
    let mut t = Test::with_settings();
    t.send(APPS);
    t.send("!activate 0 to-programs");
    let mut answers = String::from(".apps 0 apps='a:web a:other' .apps 1 apps=a:mail");
    (2..10).for_each(|seq| answers += &format!(" .apps {seq} apps=''"));
    let out = t.send(&answers);
    has(&out, "+button link-apps ");
    let out = t.send("!press 0 link-app-web");
    has(&out, "+form-row app-default-web-r-row");
    has(&out, "content=Default");
    has_not(&out, "+button make-default-web--web");
    let out = t.send("!press 1 link-app-other");
    has(&out, "+button make-default-web--other");
    let out = t.send("!press 2 make-default-web--other");
    has(&out, "type=x-scheme-handler/https app=a:other");
    has(&out, "+text app-default-web content=Default");
}

#[test]
fn finding_one_of_many_apps() {
    let mut t = Test::with_settings();
    t.send("!activate 0 to-programs");
    let app = |i: usize| {
        format!("+application apps:a{i} name=Number{i} {{ +action apps:a{i}_s name=settings }} ")
    };
    has_not(
        &t.send(&(0..5).map(app).collect::<String>()),
        "programs-find",
    );
    has(
        &t.send(&(0..20).map(app).collect::<String>()),
        "+text-field programs-find",
    );
    let out = t.send("!input 0 programs-find value=number17");
    has(&out, "+button link-app-a17");
    has_not(&out, "+button link-app-a3");
    // The search for everything finds them, too.
    let out = t.send("!input 1 find value=number17 !keydown 0 find-box key=Enter");
    has(&out, "detail=Apps");
    has(&out, "+view page-app-a17");
}

/// The names of the pages that rows on what is shown lead to
fn links(out: &str) -> Vec<String> {
    let links = out.split("+button link-").skip(1);
    let names = links.filter_map(|l| l.split_whitespace().next());
    names.map(str::to_owned).collect()
}

#[test]
fn every_page_can_be_reached() {
    let mut t = Test::with_settings();
    for all in [HARDWARE, APPS, PERMISSIONS, ACCOUNT] {
        t.send(all);
    }
    t.send(
        "+writing-tools a:writing +speech s:main voices='' +dictation d:main languages=''
         +components c:components version=1 +input-methods i:all available='abc=ABC'",
    );
    for is_phone in [false, true] {
        t.send(match is_phone {
            true => "@appearance s:look device=phone",
            false => "@appearance s:look ~device",
        });
        let mut reached = BTreeSet::new();
        for (i, root) in t.0.pages().into_iter().enumerate() {
            let at = side::place_of(&t.0.pages(), root.name).unwrap();
            let out = t.send(&format!("!select {i} side selected={at}"));
            assert_eq!(t.0.entered.name(), root.name);
            reached.insert(root.name.to_owned());
            for name in links(&out) {
                t.send(&format!("!press {i} link-{name}"));
                assert_eq!(t.0.entered.name(), name);
                // The way back is the page with the row.
                t.send(&format!("!back {i} steps-{}", root.name));
                assert_eq!(t.0.entered.name(), root.name);
                reached.insert(name);
            }
        }
        for info in PAGES.iter().filter(|info| t.0.has(info.name)) {
            assert!(reached.contains(info.name), "{} is lost", info.name);
        }
        for (place, _) in t.0.singles() {
            assert!(reached.contains(&place.name()), "{place:?} is lost");
        }
    }
    device::set(WINDOW, false);
}

#[test]
fn without_an_account() {
    let mut t = Test::with_settings();
    // Without the service, there is nothing to set up.
    assert!(!t.0.has(account::NAME));
    let out = t.send("+link-account d:account state=none");
    has(&out, "+source-item go-account");
    has(
        &out,
        "label=\"Set Up Account\" detail=\"Connect your devices\"",
    );
    has_not(&out, "badge=");
    for name in ["family", "people"] {
        has_not(&out, &format!("go-{name}"));
    }
    // It is only the first row, and not what one sees first.
    assert_eq!(t.0.entered.name(), pages::FIRST);
    assert!(!links(&t.send("!activate 0 to-general")).contains(&"management".to_owned()));
    t.send("!input 0 find value=family");
    assert_eq!(t.0.found.len(), 1);
    assert_eq!(t.0.found[0].place.name(), account::NAME);
    has_not(&t.send("!activate 1 to-files"), "search-devices-r");

    let out = t.send("!activate 2 to-account");
    has(&out, "Use Your Devices Together");
    has(&out, "#observe");
    has(
        &t.send("!press 0 dp-go-cloud-account"),
        "+app-window dp-sheet",
    );
}

#[test]
fn the_account_and_people() {
    let mut t = Test::with_settings();
    let out = t.send(ACCOUNT);
    has(&out, "label=\"Ana Silva\" detail=Account");
    has(&out, "content=AS");
    has(&out, "+source-item go-family");
    let out = t.send("!activate 0 to-account");
    has(&out, " only-people");
    let all = links(&out);
    assert!(
        ["recovery", "together", "shared-folders"]
            .iter()
            .all(|l| all.contains(&(*l).to_owned()))
    );
    let out = t.send("!press 0 link-recovery");
    has(&out, "title=\"Sign-In and Recovery\"");
    // What is there of both pages would be in the wrong one.
    has(&out, "-view page-account");
    let out = t.send("!back 0 steps-account");
    let (gone, new) = (
        out.find("-view page-recovery"),
        out.find("+view page-account"),
    );
    assert!(gone.is_some() && gone < new, "{out}");

    let out = t.send("!open 0 main url='byo-settings:people?id=person%3Abob'");
    has(&out, "+view page-people-person_bob");
    has(&out, "title=Bob");
    let out = t.send("!open 9 main url='byo-settings:people?id=allowed%3Aperson%3Abob'");
    has(&out, "title=Permissions");
    t.send("!back 1 steps-people");
    assert_eq!(t.0.entered.of, "person:bob");
    t.send("!back 2 steps-people");
    assert_eq!(t.0.entered.name(), "people");
    // Someone who is gone has no page.
    t.send("!open 1 main url='byo-settings:people?id=person%3Abob' -linked-person d:bob");
    assert_eq!(t.0.entered.name(), "people");
    // Whatever changes there, other pages stay.
    t.send(
        "+linked-person d:bob name=Bob state=accepted !open 2 main url='byo-settings:people?id=bob'",
    );
    t.send("!activate 1 to-dock");
    t.send("-linked-person d:bob");
    assert_eq!(t.0.entered.name(), "dock");
    t.send("!activate 2 to-family @link-account d:account state=none");
    assert_eq!(t.0.entered.name(), pages::FIRST);
}

#[test]
fn an_address_comes_before_the_account() {
    let mut t = Test::with_settings();
    t.send("!open 0 main url='byo-settings:people?id=person%3Abob'");
    assert_eq!(t.0.entered.name(), pages::FIRST);
    t.send(ACCOUNT);
    assert_eq!(t.0.entered.of, "person:bob");
}

#[test]
fn settings_of_other_devices() {
    let mut t = Test::with_settings();
    t.send(ACCOUNT);
    let out = t.send("!activate 0 to-together");
    has(&out, "+switch dp-pause");
    // While all is paused, the rest makes no difference.
    has_not(&out, "disabled");
    let out = t.send("@link-account d:account paused");
    has(&out, "@switch opt-together-clipboard disabled");
    has(&out, "@form-row together-clipboard-r-row disabled");
    has(&out, "@select together-use disabled");
    has_not(&t.send("@link-account d:account ~paused"), "disabled");
    has(
        &out,
        "only=Only for This Device\\nfrom:phone=Same as “Phone”",
    );
    has(&out, "kept for 30 days");
    // One that isn’t there can't be chosen.
    has_not(&t.send("!change 0 together-use value=from:other"), "?use");
    let out = t.send("!change 1 together-use value=from:phone");
    has(&out, "t:settings from=phone");
    let (_, seq) = out.split_once("?use ").unwrap();
    let seq = seq.split(' ').next().unwrap().to_owned();
    has(
        &t.send(&format!(".use {seq} error=unknown")),
        "can’t be reached",
    );
    let out = t.send("@shared-settings t:settings state=joined status=\"Up to date\"");
    has(
        &out,
        "options=\"all=Same on All Devices\\nonly=Only for This Device\" value=all",
    );
    has(&out, "Up to date");
    let out = t.send("!change 2 together-use value=only");
    has(&out, "t:settings from=\"\"");

    // On which devices they appear is only of interest while they do.
    has_not(&out, "dp-notices-");
    let out = t.send("!change 3 opt-together-notifications checked=true");
    has(&out, ".set set-together-notifications value=true");
    let out = t.send("!activate 1 to-privacy");
    has(&out, "+form-row dp-receive-row");
    has(&t.send("!press 0 dp-go-receive"), "?receive-nearby");
}

#[test]
fn back_and_forward() {
    let mut t = Test::with_settings();
    let out = t.send("!activate 0 to-general");
    has(
        &out,
        "+navigation-view steps-general toolbar=bar-top sidebar-title=General",
    );
    has(&out, "panes=sidebar");
    let out = t.send("!press 0 link-clipboard");
    has(&out, "@navigation-view steps-general title=Clipboard");
    has(&out, "@navigation-view steps-general panes=content");
    let out = t.send("!back 0 steps-general seat=c:s");
    has(&out, "@navigation-view steps-general panes=sidebar");
    // It is still there while it slides away, and the page below hasn't moved.
    has_not(&out, "-view page-clipboard");
    has_not(&out, ".scroll-to");
    let out = t.send("!keydown 0 body key=] mod-meta");
    has(&out, "!ack keydown 0 handled=true");
    assert_eq!(t.0.entered.name(), "clipboard");
    t.send("!keydown 1 body key=Escape");
    assert_eq!(t.0.entered.name(), "general");
    // There is nothing before it, as the list is next to it.
    has_not(&t.send("!keydown 2 body key=Escape"), "handled=true");
    t.send("!keydown 3 body key=] mod-meta !keydown 4 body key=[ mod-meta");
    assert_eq!(t.0.entered.name(), "general");
    // Choosing it in the sidebar again leads to its first page.
    t.send("!press 1 link-about");
    let at = side::place_of(&t.0.pages(), "general").unwrap();
    t.send(&format!("!select 0 side selected={at}"));
    assert_eq!(t.0.entered.name(), "general");
}

#[test]
fn a_narrow_window() {
    let mut t = Test::with_settings();
    has(
        &t.send("!resize 0 body width=400 height=600"),
        "@navigation-view nav panes=sidebar",
    );
    has(
        &t.send("!open 0 main url=byo-settings:clipboard"),
        "@navigation-view nav panes=content",
    );
    // First to the page that it is in, and then to the list
    t.send("!keydown 0 body key=Escape");
    assert_eq!(t.0.entered.name(), "general");
    let out = t.send("!back 0 nav");
    has(&out, "@navigation-view nav panes=sidebar");
    has(
        &t.send("!resize 1 body width=800 height=600"),
        "@navigation-view nav panes=both",
    );
}

/// It looks like that of all other apps, also if it is alone.
#[test]
fn the_look_of_the_sidebar() {
    let mut t = Test::with_settings();
    let out = t.send("!resize 0 body width=400 height=600");
    let alone = split::side_class(split::Panes::Sidebar);
    has(&out, &format!("@view side-all class=\"{alone}\""));
    let out = t.send("!resize 1 body width=800 height=600");
    let both = split::side_class(split::Panes::Both);
    has(&out, &format!("@view side-all class=\"{both}\""));
}

#[test]
fn tabs_on_a_phone() {
    let mut t = Test::with_settings();
    t.send("+application apps:maps name=Maps { +action apps:maps_settings label=S name=settings }");
    has_not(
        &t.send("!activate 0 to-programs"),
        "sidebars-navigation-tabs",
    );
    let out = t.send("@appearance s:look device=phone");
    has(&out, "+select opt-sidebars-navigation-tabs");
    let out = t.send("!change 0 opt-sidebars-navigation-tabs value=tabs");
    has(&out, ".set set-sidebars-navigation-tabs value=tabs");
}

#[test]
fn speech() {
    let mut t = Test::with_settings();
    t.send("+speech speech:main voices='say:Anna=Anna – German (Germany)'");
    let out = t.send("!activate 0 to-speech");
    has(&out, ".look speech:main");
    has(&out, "auto=Automatic\\n-\\nsay:Anna=Anna");
    has(
        &t.send("!press 0 speech-sample seat=c:s"),
        ".speak speech:main text=",
    );
    has(
        &t.send("+components c:components version=1"),
        "?components 1",
    );
    let out = t.send(
        ".components 1 ids=voice-x names=Kristin kinds=voice used-by=Speech states=installed \
         sizes='63 MB' bytes=63000000 removable=yes",
    );
    has(&out, "used-voice-x-row");
    // To the page with all of them, at this one
    has(&t.send("!press 9 manage-voice-x"), "?components 2");
    let out = t
        .send(".components 2 ids=voice-x names=Kristin kinds=voice states=installed removable=yes");
    has(&out, "+button component-remove-voice-x");
    has(&out, "@form-row component-voice-x-row");
    has(&out, ".reveal component-voice-x-row");
    t.send("!open 9 main url=byo-settings:components/voice-x");
    let out = t.send(".components 3 ids=voice-x names=Kristin kinds=voice states=installed");
    has(&out, ".reveal component-voice-x-row");
    t.send("!activate 10 to-speech");
    has(
        &t.send("+speech speech:main speaking"),
        "+button speech-stop",
    );
    has(&t.send("!press 0 speech-stop"), ".stop speech:main");
    has(
        &t.send("!change 0 opt-speech-voice value=say:Anna"),
        ".set set-speech-voice value=say:Anna",
    );
    t.send("+dictation dictation:main languages='de=German'");
    let out = t.send("!activate 1 to-dictation");
    has(&out, "auto=Detect Automatically\\n-\\nde=German");
    let out = t.send("!change 0 opt-dictation-enabled checked=true");
    has(&out, ".set set-dictation-enabled value=true");
    has_not(&out, "dictation-set-up");
    let out = t.send("!change 0 opt-dictation-engine value=online");
    has(&out, ".set set-dictation-engine value=online");
    has(&out, "What you say is sent to api.openai.com");
    // Nothing is allowed here.
    let out = t.send("!press 0 dictation-set-up seat=c:s");
    has(&out, ".set-up dictation:main seat=c:s");
    has(
        &t.send("!change 0 opt-dictation-engine value=live"),
        "+select opt-dictation-live-model",
    );
}

#[test]
fn ways_to_unlock() {
    let mut t = Test::with_settings();
    t.send("!activate 0 to-lock");
    let ways = "pin=set\\npattern=none\\nfingerprint=unavailable\\nkey=set\\nface=missing";
    let out = t.send(&format!(
        "+locker lock:screen ways=\"{ways}\" keys=\"01ff=YubiKey 5\""
    ));
    has(&out, "+button unlock-off-pin");
    has(&out, "No fingerprint reader was found");
    has_not(&out, "unlock-set-fingerprint");
    has(&out, "YubiKey 5");
    let out = t.send("!press 0 unlock-set-face seat=c:s");
    has(&out, ".set-up lock:screen way=face");
    has(&out, ":settings");
    has(
        &t.send("!press 0 unlock-off-pin"),
        ".forget lock:screen way=pin",
    );
    has(
        &t.send("!press 0 unlock-gone-01ff"),
        ".forget lock:screen way=key key=01ff",
    );
    let out = t.send("@locker lock:screen ways=\"pin=none\" keys=\"\"");
    has_not(&out, "+button unlock-off-pin");
}

#[test]
fn writing_tools() {
    let mut t = Test::with_settings();
    t.send("!activate 0 to-writing");
    assert_eq!(t.0.entered.name(), "general");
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
        "off=Off\\n-\\nengine:ollama=Ollama\\nagent:claude=Claude Code\\n-\\nserver=Server Address",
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
    // It says so in the setting as well, and that can come first.
    let out = t.send("!change 0 write-allowed value=agent:claude");
    has(&out, "?models 4 ");
    has(&out, "Looking for models…");
    has_not(&t.send(".allow 3 allowed"), "?models");
    let out = t.send(".models 4 ids=\"a\\nb\" labels=\"A\\nB\" efforts=\"low high\\n\"");
    has(&out, "auto=Automatic\\na=A\\nb=B");
    has(&out, "auto=Lowest\\nlow=Low\\nhigh=High");
    // The other one has none.
    t.send("!change 0 writing-model value=b");
    assert_eq!(t.0.writing.values_for_tests(), ["agent:claude", "b"]);
    // Also one that isn't in the list
    t.send("!change 1 writing-model value=\" own-model \"");
    assert_eq!(t.0.writing.values_for_tests()[1], "own-model");
    t.send("!change 2 writing-model value=auto");
    assert_eq!(t.0.writing.values_for_tests()[1], "");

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

#[test]
fn details_of_a_network() {
    let mut t = Test::with_settings();
    t.send(HARDWARE);
    t.send(
        "+network h:net1 kind=wifi name=Home state=connected strength=80 saved secure configurable auto \
         metered-setting=auto security=wpa2 channel=36 band=5 address=192.168.1.5/24
         +network h:net2 kind=wifi name=Train state=away saved secure configurable metered-setting=yes",
    );
    let out = t.send("!activate 0 to-wifi");
    has(&out, "note=1");
    has_not(&out, "content=Train");
    has(&t.send("!press 0 wifi-all"), "content=Train");

    let out = t.send("!press 1 details-net1");
    has(&out, "+app-window device-sheet title=Home");
    has(&out, "content=\"Good (80%)\"");
    has(&out, "content=\"36 (5 GHz)\"");
    let number = t.0.hardware.number() - 1;
    has(&out, &format!("?settings {number} h:net1"));
    let out = t.send(&format!(
        ".settings {number} method=auto method6=auto dns='' auto"
    ));
    has(&out, "+select field-method");
    has_not(&out, "+text-field field-address");
    let out = t.send("!change 0 field-method value=manual");
    has(&out, "+text-field field-address");
    // What is still being typed counts, too.
    t.send("!change 1 field-dns values=\"9.9.9.9\\n1.1.1.1\" !input 1 field-dns value=8.8.8.8");
    t.send("!input 0 field-address value=192.168.1 !press 2 sheet-apply");
    let number = number + 2;
    let out = t.send(&format!(".configure {number} error=invalid field=address"));
    has(&out, "The IP address isn’t valid");
    let out = t.send("!input 1 field-address value=192.168.1.20 !press 3 sheet-apply");
    has(
        &out,
        &format!(
            "?configure {} h:net1 method=manual address=192.168.1.20",
            number + 1
        ),
    );
    has(&out, "dns=\"9.9.9.9, 1.1.1.1, 8.8.8.8\"");
    // It could be the connection that someone needs for this.
    let out = t.send(&format!(".configure {} trial=30", number + 1));
    has(&out, "-app-window device-sheet");
    has(&out, "+alert trial-net1");
    has(&out, "+timer tried-net1 delay=30000");
    has(&t.send("!press 4 trial-net1 button=keep"), ".keep h:net1");
    has(
        &t.send("!press 5 trial-net1 button=cancel"),
        ".revert h:net1",
    );

    t.send("!press 6 details-net1");
    has(
        &t.send("!change 1 field-auto checked=false"),
        ".set h:net1 auto=false",
    );
    has(&t.send("!press 7 sheet-forget"), "+alert sheet-ask");
    has_not(&t.send("!press 8 sheet-ask button=cancel"), ".forget");
    t.send("!press 9 sheet-forget");
    has(
        &t.send("!press 10 sheet-ask button=forget"),
        ".forget h:net1",
    );
}

#[test]
fn joining_networks() {
    let mut t = Test::with_settings();
    t.send(HARDWARE);
    t.send("+network h:net3 kind=wifi name=Office state=available strength=60 secure security=enterprise");
    t.send("!activate 0 to-wifi");
    let out = t.send("!press 0 connect-net3");
    has(&out, "title=\"Join “Office”\"");
    has(&out, "+text-field field-user");
    let out = t.send(
        "!input 0 field-user value=ana !input 1 field-password value=secret \
         !change 0 field-verify checked=false",
    );
    has(&out, "get your password");
    // It is only in what NetworkManager gets, and not in any object.
    has_not(&out, "secret");
    let out = t.send("!press 1 sheet-apply");
    has(
        &out,
        "h:net3 name=\"\" security=enterprise method=peap user=ana password=secret",
    );
    has(&out, "unverified=true");
    let number = t.0.hardware.number() - 1;
    has(
        &t.send(&format!(".connect {number}")),
        "-app-window device-sheet",
    );

    let out = t.send("!press 2 join-hidden");
    has(&out, "title=\"Join Other Network\"");
    has(&out, "+text-field field-name");
    let out = t.send("!change 1 field-security value=none");
    has(&out, "-text-field field-password");
    has(
        &t.send("!keydown 0 sheet-body key=Escape"),
        "-app-window device-sheet",
    );
}

#[test]
fn the_system() {
    let mut t = Test::with_settings();
    t.send(HARDWARE);
    t.send("!activate 0 to-clock");
    has(
        &t.send("!change 0 clock-sync checked=true"),
        ".set h:clock sync=true",
    );
    has(
        &t.send("!change 1 opt-panel-clock-seconds checked=true"),
        ".set set-panel-clock-seconds value=true",
    );
    has(&t.send("!press 0 clock-set"), "+text-field field-date");
    let out = t.send(
        "!input 0 field-date value=2026-01-31 !input 1 field-time value=24:61 !press 1 sheet-apply",
    );
    has(&out, "isn’t valid");
    let out = t.send("!input 2 field-time value=14:30 !press 2 sheet-apply");
    has(&out, ".set h:clock time=1769869800");

    t.send("!activate 1 to-region");
    let out = t.send(
        "!change 2 opt-region-locale value=und_PT !change 3 language-choice value=en_US.UTF-8",
    );
    has(&out, ".set set-region-locale value=und_PT");
    has(&out, ".set h:language language=en_US.UTF-8");
    let out = t.send(
        "!change 4 opt-region-language value=ja !change 5 opt-region-numbers value=\"1.234,5\"",
    );
    has(&out, ".set set-region-language value=ja");
    has(&out, ".set set-region-numbers value=\"1.234,5\"");
    assert!(!out.contains("missing-texts"), "{out}");

    // One that isn't complete takes the rest from another one.
    let out = t.send("!change 6 opt-region-language value=mn-Mong");
    has(&out, "+select missing-texts");
    has(&out, "mn-Mong ja=日本語");
    let out = t.send("!change 7 missing-texts value=\"mn-Mong ja\"");
    has(&out, ".set set-region-language value=\"mn-Mong ja\"");
    let out = t.send("!change 8 opt-region-language value=ja");
    has(&out, "-select missing-texts");

    has(&t.send("!activate 2 to-printers"), "No printers found");
    let out = t.send(
        "+printer h:printer-a name=Laser printer=a state=ready
         +print-job h:job-a_1 job=a-1 printer=a user=ana size=2000000",
    );
    has(&out, "label=\"Document from ana\"");
    let out = t.send("!press 3 default-printer-a !press 4 cancel-job-a_1");
    has(&out, ".set h:printer-a default=true");
    has(&out, ".cancel h:job-a_1");

    t.send("!activate 3 to-users");
    has(
        &t.send("!change 4 user-name value=Ana"),
        ".set h:user-1000 name=Ana",
    );
    has(&t.send("!press 5 user-picture"), "+file-dialog file-user");
    let out = t.send("!select 0 file-user paths=/a.png");
    has(&out, ".set h:user-1000 picture=\"/a.png\"");
    has(
        &t.send("!activate 4 to-storage"),
        "detail=\"25.0 GB available of 100 GB\"",
    );
}

#[test]
fn how_loud_the_microphone_is() {
    let mut t = Test::with_settings();
    t.send(HARDWARE);
    let out = t.send("!activate 0 to-sound");
    let number = t.0.hardware.number() - 1;
    has(&out, &format!("?level {number} h:sound2"));
    let out = t.send(&format!(".level {number} peak=0.25"));
    has(&out, "@progress-bar input-level value=0.50");
    has(&out, "+timer level-time delay=80");
    let out = t.send("!fire 0 level-time");
    has(&out, "?level ");
    // The microphone is off as soon as nobody looks.
    t.send("!activate 1 to-looks");
    has_not(&t.send(".level 9 peak=0.25"), "timer");
    has_not(&t.send("!fire 1 level-time"), "?level");
}

#[test]
fn a_phone() {
    let mut t = Test::with_settings();
    has(
        &t.send("!activate 0 to-display"),
        "+select opt-appearance-device",
    );
    let out = t.send("@appearance s:look device=phone");
    has(&out, "+source-item go-home");
    has(&out, "label=Wallpaper");
    has(&out, "-source-item go-workspace");
    // There is nothing to reset yet.
    has(&t.send("!activate 0 to-home"), "disabled");
    t.send("!change 0 set-home-pages value=\"byo-notes byo-maps\" type=list");
    has(&t.send("!press 0 home-reset"), "+alert home-ask");
    has(
        &t.send("!press 0 home-ask button=cancel"),
        "-alert home-ask",
    );
    t.send("!press 1 home-reset");
    let out = t.send("!press 2 home-ask button=reset");
    has(&out, ".unset set-home-pages");
    let out = t.send("@appearance s:look ~device");
    has(&out, "-source-item go-home");
    has(&out, "+source-item go-workspace");
}

#[test]
fn the_keyboard_on_the_screen() {
    let mut t = Test::with_settings();
    // What there is without anyone having chosen it is in the list as well.
    let out = t.send("!activate 0 to-screen-keys");
    has(&out, "+select screen-add");
    has(
        &out,
        "+form-row screen-layout-en-row label=\"English (US)\"",
    );
    let out = t.send("!press 0 screen-remove-en");
    assert!(!out.contains(".set"), "{out}");
    let out = t.send("!change 0 screen-add value=de");
    has(&out, ".set set-keyboard-layouts value=\"en de\"");
    has(&out, "+button screen-remove-de");
    let order = "screen-layout-de-row\\nscreen-layout-en-row\\nscreen-keys-layout-r-row";
    let out = t.send(&format!(
        "!reorder 0 screen-layouts order=\"{order}\" item=screen-layout-de-row"
    ));
    has(&out, ".set set-keyboard-layouts value=\"de en\"");
    has(&t.send("!press 0 screen-remove-en"), "value=de");
    let out = t.send("!change 0 screen-add value=en !press 0 screen-remove-de");
    has(&out, ".set set-keyboard-layouts value=\"de en\"");
    has(&out, ".set set-keyboard-layouts value=auto");
    let out = t.send("!change 0 screen-add value=pt-br !press 0 screen-remove-pt-br");
    has(&out, "full=ABNT2");
    // Other places for the letters, or a few large keys
    let out = t.send("!change 0 screen-keys-of-en value=dvorak");
    has(&out, ".set set-keyboard-layouts value=en+dvorak");
    let out = t.send("!change 0 screen-keys-of-en value=pad");
    has(&out, ".set set-keyboard-layouts value=auto");
    has(&out, ".set set-keyboard-pads value=en");
    has(&out, "opt-keyboard-pad-typing");
    has(
        &t.send("!press 0 screen-forget"),
        ".forget keyboard:screen-keys",
    );
    // Without Latin letters, English is there as well.
    let out = t.send("!change 0 screen-add value=ru !press 0 screen-remove-en");
    has(&out, ".set set-keyboard-layouts value=ru");
    has(&out, "Always there for addresses");
    // Those of `byo-input` are in the same list.
    let out =
        t.send("+input-methods i:all available=\"abc=ABC\\njapanese=Japanese\" missing=Japanese");
    has(&out, "japanese=Japanese");
    let out = t.send("!change 0 screen-add value=japanese");
    has(
        &out,
        ".set set-input-sources value=\"abc\\njapanese\" type=list",
    );
    has(&out, "+form-row screen-source-japanese-row");
    has(&t.send("!press 0 screen-fetch"), ".fetch i:all");
    let order = "screen-source-japanese-row\\nscreen-layout-ru-row";
    let out = t.send(&format!(
        "!reorder 1 screen-layouts order=\"{order}\" item=screen-layout-ru-row"
    ));
    has(&out, ".set set-input-sources value=\"japanese\\nabc\"");
    has(
        &t.send("!press 0 screen-remove-ru"),
        ".set set-input-sources value=japanese",
    );
    let out = t.send("!change 0 opt-keyboard-previews checked=false");
    has(&out, ".set set-keyboard-previews value=false");
    let out = t.send("!change 1 opt-keyboard-panel checked=true");
    has(&out, ".set set-keyboard-panel value=true");
}

#[test]
fn a_phone_and_a_monitor_have_their_own_settings() {
    let mut t = Test::with_settings();
    t.send(
        "+screen c:p main width=390 height=844 device=phone +screen c:m width=1920 height=1080
         +desktop-theme s:theme-a theme=a name=Alpha dock-look=taskbar
         @appearance s:look device=phone",
    );
    let has_page = |t: &Test, name: &str| t.0.pages().iter().any(|p| p.name == name);
    let has_row = |t: &Test, page: &'static str, row: &'static str| {
        let (place, label) = (Place::page(page), String::new());
        t.0.is_there(&Found {
            place,
            row: Some(row),
            label,
        })
    };
    let desktop = [
        ("clock", "panel-clock-date-r"),
        ("capture", "capture-shadow-r"),
        (pages::SCREEN_KEYS, "screen-panel-r"),
        ("looks", "titlebars-r"),
    ];
    t.send("!configure 0 settings width=390 height=844 device=phone");
    assert!(has_page(&t, home::NAME) && has_page(&t, "desktop"));
    assert!(!has_page(&t, "pointer") && !has_page(&t, pages::WORKSPACE));
    assert!(desktop.iter().all(|(page, row)| !has_row(&t, page, row)));
    assert!(has_row(&t, programs::NAME, "sidebars-tabs-r"));

    // The dock of the monitor stays as it is with another theme, but nobody is asked about it here.
    let out = t.send("!press 0 theme-change !pointerdown 0 style-1");
    has(&out, "theme=a dock-look=dock");
    t.send("@appearance s:look theme=a dock-look=dock");
    has_not(&t.send("!press 1 themes-done"), "+app-window match-ask");

    // It is handed over to the monitor.
    t.send("!configure 1 settings width=900 height=640");
    assert!(!has_page(&t, home::NAME));
    assert!(has_page(&t, "pointer") && has_page(&t, pages::WORKSPACE));
    assert!(desktop.iter().all(|(page, row)| has_row(&t, page, row)));
    assert!(!has_row(&t, programs::NAME, "sidebars-tabs-r"));
    device::set(WINDOW, false);
}

#[test]
fn tiles_behind_icons_of_apps() {
    let mut t = Test::with_settings();
    let out = t.send("!change 0 app-icon-shape value=squircle");
    has(&out, ".set s:look app-icon-shape=squircle");
    // Without a shape, there is nothing to choose for it.
    has(&out, "+form-row icon-back-r-row");
    has(&out, "+switch icon-shading checked=true");
    has_not(&out, "+color-well icon-back-well");
    let out = t.send("!change 1 icon-back value=custom");
    has(&out, ".set s:look app-icon-background=\"#3b82f6\"");
    let out = t.send("@appearance s:look app-icon-background='#3b82f6'");
    has(&out, "+color-well icon-back-well");
    let out = t.send("!change 2 icon-back value=auto");
    has(&out, ".set s:look ~app-icon-background");
    let out = t.send("!change 3 icon-shading checked=false");
    has(&out, ".set s:look app-icon-shading=off");
    let out = t.send("!change 4 app-icon-shape value=none");
    has(&out, "-form-row icon-back-r-row");
}

#[test]
fn pages_have_an_address() {
    let mut t = Test::with_settings();
    let out = t.send("!navigate 0 nav route=\"/general\"");
    has(&out, "handled=true");
    assert_eq!(t.0.route(), "/general");
    let out = t.send("!navigate 1 nav route=\"/nothing\"");
    has_not(&out, "handled=true");
    assert_eq!(t.0.route(), "/general");
}

/// Each page is there together with the one before.
#[test]
fn a_page_before_anyone_has_said_something() {
    let (out, take) = test_out();
    let mut app = App::new(out);
    app.go_to_address("byo-settings:screen-keys");
    app.open(None);
    has(&take(), "+text nobody-screen-keys");
}

#[test]
fn what_is_on_a_controller() {
    let mut t = Test::with_settings();
    t.send(
        "+game-controller controllers:controller-1 name=Pad lettering=tokyo kind=054c-0ce6 player=2
             buttons=\"south east start\" sticks=2",
    );
    let out = t.send("!activate 0 to-controllers");
    has(&out, "Player 2");
    let out = t.send("!press 0 pads-try-controller-1");
    has(&out, "+app-window pad-sheet title=Pad");
    has(&out, "+game-controls pad-tries window=pad-sheet");
    has(&out, "Bottom button (✕)");
    let light = "pad-lit-south class=\"w-2.5 h-2.5 rounded-full shrink-0 bg-accent\"";
    // That is another controller.
    let pressed = "!game-input 0 pad-tries values=\"south=1\"";
    has_not(&t.send(&format!("{pressed} player=1")), light);
    has(&t.send(&format!("{pressed} player=2")), light);
    let out = t.send("!change 0 pad-does-south value=east");
    has(
        &out,
        ".set set-controllers-changes value=\"054c-0ce6 south=east\"",
    );
    let out = t.send("!change 1 pad-flip-left-y checked=true");
    has(&out, "value=\"054c-0ce6 south=east flip=left-y\"");
    has(
        &t.send("!press 1 pad-usual"),
        ".set set-controllers-changes value=\"\"",
    );
    let out = t.send("!press 2 pad-done");
    has(&out, "-game-controls pad-tries");
    has(&out, "-app-window pad-sheet");
    // Without a mouse, one holds Start. Pressing it shortly is only trying it.
    t.send("!press 3 pads-try-controller-1");
    let mut press = |value: u8| {
        t.send(&format!(
            "!game-input 0 pad-tries player=2 values=\"start={value}\""
        ))
    };
    press(1);
    has_not(&press(0), "-app-window pad-sheet");
    press(1);
    std::thread::sleep(std::time::Duration::from_millis(820));
    has(&press(0), "-app-window pad-sheet");
}

#[test]
fn help_about_networks() {
    let mut t = Test::with_settings();
    t.send(HARDWARE);
    has(
        &t.send("!activate 0 to-wifi +opener a:opener"),
        "+help-button network-help",
    );
    let out =
        t.send("!press 0 network-help url=\"help:preferences#connect-to-a-network\" seat=c:s");
    has(
        &out,
        "a:opener url=\"help:preferences#connect-to-a-network\"",
    );
}
