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
    has(&out, "note=\"Deep sea\"");
    has(&out, "aria-label=Moss");
    has_not(&out, "+view accent-1");
    let out = t.send("!pointerdown 0 theme-accent-1 !pointerdown 1 theme-accent-2");
    has(&out, ".set s:look theme-accent=moss");
    let out = t.send("@appearance s:look theme-accent=moss accent='#004000'");
    has(&out, "note=Moss");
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
fn wallpapers_from_the_web() {
    let mut t = Test::with_settings();
    has_not(&t.send("!activate 3 to-desktop"), "wall-source");
    let out = t.send(
        "+opener a:opener +wallpapers w:all state=off sources='commons=Wikimedia Commons\\nmet=The Met'",
    );
    has(&out, "+select opt-wallpapers-source");
    has(
        &out,
        "off=Your Own Image\\ncommons=Wikimedia Commons\\nmet=The Met",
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
    t.send(&format!(
        "+desktop-theme settings:theme-old theme=old name=Old {}",
        combinations()
    ));
    t.send("@appearance s:look theme=old");
    t.send(ENTRIES);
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
    for &(page, row, label, _) in &pages::SETTINGS {
        // Only a phone has it.
        device::set(page == home::NAME);
        let found = Found {
            page,
            row: Some(row),
            label,
        };
        if row == "screens-main-r" {
            assert!(!t.0.is_there(&found), "there is only one");
            continue;
        }
        // Some of the desktop are only there for images from the web, and others only for those of someone's own.
        let is_there = ["met", "off"].into_iter().any(|source| {
            t.send(&format!("!change 9 set-wallpapers-source value={source}"));
            t.0.is_there(&found)
        });
        assert!(is_there, "{page} has no {row}");
    }
    device::set(false);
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
            ids.len() > 2 || matches!(info.name, "privacy" | "programs" | "printers"),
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
    t.send("+speech speech:main voices='say:Anna=Anna – German (DE)'");
    let out = t.send("!activate 0 to-speech");
    has(&out, ".look speech:main");
    has(&out, "auto=Automatic\\nsay:Anna=Anna");
    assert!(!out.contains("dictation-enabled"), "{out}");
    has(
        &t.send("!press 0 speech-sample seat=c:s"),
        ".speak speech:main text=",
    );
    has(
        &t.send("+speech speech:main speaking"),
        "+button speech-stop",
    );
    has(&t.send("!press 0 speech-stop"), ".stop speech:main");
    has(
        &t.send("!change 0 opt-speech-voice value=say:Anna"),
        ".set set-speech-voice value=say:Anna",
    );
    let out = t.send("+dictation dictation:main languages='de=German'");
    has(&out, "auto=Detect Automatically\\nde=German");
    let out = t.send("!change 0 opt-dictation-enabled checked=true");
    has(&out, ".set set-dictation-enabled value=true");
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
    has_not(&t.send(""), "bar-top");
    let out = t.send("@appearance s:look device=phone");
    has(&out, "@app-window settings decorations=overlay");
    has(&out, "+toolbar bar-top");
    has(&out, "+source-item go-home");
    has(&out, "label=Wallpaper");
    has(&out, "-source-item go-dock");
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
    has(&out, "-toolbar bar-top");
    has(&out, "+source-item go-dock");
}

#[test]
fn the_keyboard_on_the_screen() {
    let mut t = Test::with_settings();
    has(&t.send("!activate 0 to-keys"), "+select screen-add");
    let out = t.send("!change 0 screen-add value=de");
    has(&out, ".set set-keyboard-layouts value=de");
    has(&out, "+button screen-remove-de");
    let out = t.send("!change 0 screen-add value=en !press 0 screen-remove-de");
    has(&out, ".set set-keyboard-layouts value=\"de en\"");
    has(&out, ".set set-keyboard-layouts value=en");
    has(&t.send("!press 0 screen-remove-en"), "value=auto");
    let out = t.send("!change 0 opt-keyboard-previews checked=false");
    has(&out, ".set set-keyboard-previews value=false");
}
