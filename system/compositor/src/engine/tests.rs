//! An engine as a host has it: commands go in as bytes, and frames come out.

use std::io::{self, Read, Write};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::*;

struct Pipe(Receiver<Vec<u8>>, Vec<u8>);

impl Read for Pipe {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.1.is_empty() {
            self.1 = self.0.recv().unwrap_or_default();
        }
        let count = self.1.len().min(buf.len());
        buf[..count].copy_from_slice(&self.1[..count]);
        self.1.drain(..count);
        Ok(count)
    }
}

#[derive(Clone, Default)]
struct Said(Arc<Mutex<Vec<u8>>>);

impl Write for Said {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct Sizes;

impl Widgets for Sizes {
    fn measure(&mut self, widget: &Asking) -> Measured {
        let label = widget.props.get("label").unwrap_or_default();
        Measured {
            width: 20.0 + 10.0 * label.len() as f32,
            height: 24.0,
            ..default()
        }
    }
}

struct Host {
    engine: Engine,
    input: Sender<Vec<u8>>,
    said: Said,
    /// All that there is, as a backend would have it
    nodes: Vec<Element>,
    windows: Vec<WindowState>,
    menus: Vec<Menu>,
    dialogs: Vec<Dialog>,
    players: Vec<Player>,
    playing: Vec<Player>,
    tasks: Vec<Player>,
    fonts: Vec<FontId>,
    pictures: std::collections::HashMap<ImageId, Picture>,
}

impl Host {
    fn new() -> Self {
        let (input, pipe) = channel();
        let said = Said::default();
        let engine = Engine::new(Options {
            input: Box::new(Pipe(pipe, Vec::new())),
            output: Box::new(said.clone()),
            wake: Box::new(|| {}),
            types: vec!["button".into(), "window".into()],
            widgets: Box::new(Sizes),
            font: None,
            assets: Some("../../assets".into()),
        });
        Self {
            engine,
            input,
            said,
            nodes: Vec::new(),
            windows: Vec::new(),
            menus: Vec::new(),
            dialogs: Vec::new(),
            players: Vec::new(),
            playing: Vec::new(),
            tasks: Vec::new(),
            fonts: Vec::new(),
            pictures: Default::default(),
        }
    }

    fn send(&mut self, commands: &str) {
        let data = format!("\x1b_B{commands}\x1b\\");
        self.input.send(data.into_bytes()).unwrap();
        self.settle();
    }

    fn update(&mut self) -> Frame {
        let frame = self.engine.update();
        self.fonts.extend(frame.fonts.iter().map(|f| f.0));
        self.pictures.extend(frame.images.iter().cloned());
        for new in &frame.windows {
            self.windows.retain(|w| w.id != new.id);
            self.windows.push(new.clone());
        }
        self.windows.retain(|w| !frame.closed.contains(&w.id));
        for new in &frame.menus {
            self.menus.retain(|m| m.id != new.id);
            self.menus.push(new.clone());
        }
        self.menus.retain(|m| !frame.menus_gone.contains(&m.id));
        for new in &frame.players {
            self.players.retain(|p| p.id != new.id);
            self.players.push(new.clone());
        }
        self.players.retain(|p| !frame.players_gone.contains(&p.id));
        self.playing.extend(frame.playing.iter().cloned());
        self.tasks.extend(frame.tasks.iter().cloned());
        self.tasks.retain(|t| !frame.tasks_gone.contains(&t.id));
        for new in &frame.dialogs {
            self.dialogs.retain(|d| d.id != new.id);
            self.dialogs.push(new.clone());
        }
        self.dialogs.retain(|d| !frame.dialogs_gone.contains(&d.id));
        for new in &frame.changed {
            self.nodes.retain(|n| n.id != new.id);
            self.nodes.push(new.clone());
        }
        self.nodes.retain(|n| !frame.removed.contains(&n.id));
        frame
    }

    /// Until nothing changes any more
    fn settle(&mut self) {
        let mut quiet = 0;
        for _ in 0..500 {
            std::thread::sleep(Duration::from_millis(4));
            let frame = self.update();
            quiet = if frame.is_empty() && !frame.is_moving {
                quiet + 1
            } else {
                0
            };
            if quiet > 10 {
                return;
            }
        }
        panic!("it never settles");
    }

    fn find(&self, name: &str) -> &Element {
        let found = self.nodes.iter().find(|n| n.name.as_deref() == Some(name));
        found.unwrap_or_else(|| panic!("there is no {name}: {:#?}", self.nodes))
    }

    fn said(&self) -> String {
        String::from_utf8(std::mem::take(&mut *self.said.0.lock().unwrap())).unwrap()
    }

    fn window(&mut self, content: &str) -> NodeId {
        self.send(&format!(
            "+native-window w:a title=\"A\" width=400 height=300 min-width=200 {{ {content} }}"
        ));
        let id = self.windows[0].id;
        self.engine.input(Input::Resize {
            window: id,
            width: 400.0,
            height: 300.0,
            scale: 2.0,
        });
        self.settle();
        id
    }
}

#[test]
fn a_window_with_things_in_it() {
    let mut host = Host::new();
    host.settle();
    let said = host.said();
    assert!(
        said.contains("+native-widgets widgets types=\"button window\""),
        "{said}"
    );
    let around = |is_dark, accent: &str| Input::Surroundings {
        is_dark,
        accent: Some(accent.into()),
        palette: [("surface".into(), "#fafafa".into())].into(),
    };
    host.engine.input(around(false, "#3584e4"));
    host.settle();
    let said = host.said();
    assert!(
        said.contains("types=\"button window\" keys=pc color-scheme=light accent=\"#3584e4\" theme=platform surface=\"#fafafa\""),
        "{said}"
    );
    host.engine.input(around(false, "#3584e4"));
    host.settle();
    assert!(!host.said().contains("native-widgets"));
    let window = host.window(
        "+view a:box class=\"m-[10px] w-[100px] h-[50px] p-[5px] bg-[#ff0000] rounded-[8px] overflow-hidden\" {
           +text a:text content=\"Hi there\" class=\"text-[16px] text-[#0000ff]\" }
         +native a:ok widget=button label=\"Okay\" default class=\"self-start ml-[10px]\"",
    );
    let state = &host.windows[0];
    assert_eq!((state.title.as_str(), state.size), ("A", [400.0, 300.0]));
    assert_eq!((state.min, state.max), ([200.0, 120.0], [None, None]));
    assert_eq!(host.find("w:a").rect, [0.0, 0.0, 400.0, 300.0]);
    assert_eq!(host.find("w:a").parent, None);

    let view = host.find("a:box");
    assert_eq!(
        (view.parent, view.rect),
        (Some(window), [10.0, 10.0, 100.0, 50.0])
    );
    assert_eq!((view.radii, view.clips), ([8.0; 4], [true, true]));
    let Look::Box(look) = &view.look else {
        panic!("{view:?}");
    };
    assert_eq!(look.background, [1.0, 0.0, 0.0, 1.0]);

    let text = host.find("a:text");
    assert_eq!(text.parent, Some(view.id));
    let Look::Text(letters) = &text.look else {
        panic!("{text:?}");
    };
    assert_eq!(letters.content, "Hi there");
    let [run] = &letters.runs[..] else {
        panic!("{letters:?}");
    };
    assert_eq!((run.size, run.color), (16.0, [0.0, 0.0, 1.0, 1.0]));
    assert_eq!(run.glyphs.len(), 8);
    assert!(
        run.glyphs
            .windows(2)
            .all(|g| g[0].1 < g[1].1 && g[0].2 == g[1].2),
        "{run:?}"
    );
    assert!(run.glyphs[0].1 < 3.0 && run.glyphs[0].2 > 10.0, "{run:?}");
    assert!(host.fonts.contains(&run.font));

    let button = host.find("a:ok");
    assert_eq!(button.rect, [10.0, 70.0, 60.0, 24.0]);
    let Look::Widget(widget) = &button.look else {
        panic!("{button:?}");
    };
    assert_eq!(widget.name, "button");
    assert_eq!(widget.props["label"], "Okay");
    assert_eq!(widget.props["default"], "true");

    host.send("@native a:ok label=\"No\"");
    assert_eq!(host.find("a:ok").rect[2], 40.0);
    host.send("-view a:box");
    assert!(
        !host
            .nodes
            .iter()
            .any(|n| n.name.as_deref() == Some("a:text"))
    );
    assert_eq!(host.find("a:ok").rect[1], 0.0);
    host.send("-native-window w:a");
    assert!(host.nodes.is_empty() && host.windows.is_empty());
}

#[test]
fn what_people_do_is_heard() {
    let mut host = Host::new();
    let window = host.window(
        "+view a:view class=\"w-[100px] h-[50px]\" events=\"pointerdown,click,keydown\" focusable
         +native a:ok widget=button label=\"Okay\"",
    );
    host.said();
    host.engine.input(Input::Pointer {
        window,
        x: 20.0,
        y: 20.0,
    });
    host.settle();
    for down in [true, false] {
        let button = "left".to_owned();
        host.engine.input(Input::Button {
            window,
            button,
            down,
        });
        host.settle();
    }
    let said = host.said();
    assert!(said.contains("!pointerdown 0 a:view"), "{said}");
    host.send("!ack pointerdown 0 handled=false");
    host.send(".focus a:view");
    host.engine.input(Input::Key {
        window,
        key: "b".into(),
        code: "KeyB".into(),
        text: Some("b".into()),
        down: true,
        repeat: false,
    });
    host.settle();
    let said = host.said();
    assert!(
        said.contains("!keydown 0 a:view") && said.contains("code=KeyB"),
        "{said}"
    );

    let node = host.find("a:ok").id;
    host.engine.input(Input::Widget {
        node,
        event: "press".into(),
        props: Vec::new(),
    });
    let said = host.said();
    assert!(said.contains("!press 0 a:ok seat="), "{said}");
    // Nobody has changed it, so it shows again what it did.
    let next = host.engine.next().expect("it waits for an answer");
    std::thread::sleep(next.saturating_duration_since(Instant::now()));
    let frame = host.update();
    assert_eq!(
        frame.changed.iter().map(|n| n.id).collect::<Vec<_>>(),
        [node]
    );
    assert!(host.engine.next().is_none());

    let at = [350.0, -40.0, 34.0, 34.0];
    host.engine.input(Input::Menu { window, at });
    host.settle();
    let said = host.said();
    assert!(
        said.contains("!menu 0 w:a x=350 y=-40 width=34 height=34"),
        "{said}"
    );

    host.engine.input(Input::Close { window });
    host.settle();
    let said = host.said();
    assert!(said.contains("!close 0 w:a"), "{said}");
    assert_eq!(host.windows.len(), 1, "it is up to whoever has made it");
}

#[test]
fn files_wait_for_the_app() {
    let mut host = Host::new();
    host.engine.input(Input::Open {
        paths: ["/a b.txt", "/c.txt", "/d\n/etc/e"]
            .map(String::from)
            .into(),
        urls: vec!["https://example.org/".into()],
    });
    host.settle();
    assert!(!host.said().contains("!open"));
    host.send("+app notes:main app-id=byo-notes");
    let said = host.said();
    assert!(
        said.contains(r#"!open 0 notes:main paths="/a b.txt\n/c.txt""#),
        "{said}"
    );
    assert!(said.contains("!open 1 notes:main url="), "{said}");
    host.engine.input(Input::Share {
        text: Some("Look".into()),
        url: None,
        title: Some(String::new()),
        paths: Vec::new(),
    });
    host.settle();
    let said = host.said();
    assert!(said.contains("!share 0 notes:main text=Look"), "{said}");
    assert!(!said.contains("title="), "{said}");
    assert!(!said.contains("!open"), "{said}");
}

#[test]
fn what_the_platform_has_put_somewhere() {
    let mut host = Host::new();
    host.window(
        "+view a:bar class=\"w-full h-10 flex-row px-4\" { \
            +native a:one widget=button label=Ok class=\"mt-2 self-start\" \
            +view a:two class=\"flex-1 h-5\" }",
    );
    let (one, two) = (host.find("a:one").id, host.find("a:two").id);
    assert_eq!(host.find("a:one").rect, [16.0, 8.0, 40.0, 24.0]);

    let at = Some([100.0, 4.0]);
    let size = [None; 2];
    host.engine.input(Input::Place {
        node: one,
        at,
        size,
    });
    let (at, size) = (Some([200.0, 0.0]), [Some(50.0), Some(40.0)]);
    host.engine.input(Input::Place {
        node: two,
        at,
        size,
    });
    host.settle();
    assert_eq!(host.find("a:one").rect, [100.0, 4.0, 40.0, 24.0]);
    assert_eq!(host.find("a:two").rect, [200.0, 0.0, 50.0, 40.0]);

    // It still says how large it wants to be.
    host.send("@native a:one label=Cancel @view a:two class=\"flex-1 h-6\"");
    assert_eq!(host.find("a:one").rect, [100.0, 4.0, 80.0, 24.0]);
    assert_eq!(host.find("a:two").rect, [200.0, 0.0, 50.0, 40.0]);

    let (at, size) = (None, [None; 2]);
    host.engine.input(Input::Place {
        node: one,
        at,
        size,
    });
    host.settle();
    assert_eq!(host.find("a:one").rect, [16.0, 8.0, 80.0, 24.0]);
}

#[test]
fn the_platform_has_something_before_others() {
    let mut host = Host::new();
    host.window(
        "+view a:bar class=\"w-full h-10 flex-row items-center px-4 pt-2\" { \
            +view a:row class=\"flex-1 h-6 flex-row\" }",
    );
    let node = host.find("a:row").id;
    let [x, y, width, height] = host.find("a:row").rect;
    host.engine.input(Input::Room { node, start: 90.0 });
    host.settle();
    let with = [x + 90.0, y, width - 90.0, height];
    assert_eq!(host.find("a:row").rect, with);
    // All else is still up to our layout.
    host.send("@view a:bar class=\"w-full h-12 flex-row items-center px-4 pt-4\"");
    assert_eq!(
        host.find("a:row").rect,
        [x + 90.0, 20.0, width - 90.0, height]
    );
    host.engine.input(Input::Room { node, start: 0.0 });
    host.settle();
    assert_eq!(host.find("a:row").rect, [x, 20.0, width, height]);
}

/// A platform turns around what is in its widgets by itself, but has to know when.
#[test]
fn widgets_from_right_to_left() {
    let mut host = Host::new();
    host.window(
        "+view a:bar class=\"w-full h-10 flex-row px-4\" { \
            +native a:one widget=button label=Ok icon=\"sf:chevron.left\" +view a:row class=\"flex-1 h-6 flex-row\" }",
    );
    let is_rtl = |host: &Host| match &host.find("a:one").look {
        Look::Widget(widget) => {
            let has = |name| widget.props.contains_key(name);
            assert_eq!(has("mirrored-icon"), has("rtl"));
            has("rtl")
        }
        look => panic!("{look:?}"),
    };
    assert!(!is_rtl(&host));
    host.send("@view a:bar class=\"dir-rtl w-full h-10 flex-row px-4\"");
    assert!(is_rtl(&host));
    // What the platform has before others is at the right, then.
    let node = host.find("a:row").id;
    let [x, y, width, height] = host.find("a:row").rect;
    host.engine.input(Input::Room { node, start: 90.0 });
    host.settle();
    assert_eq!(host.find("a:row").rect, [x, y, width - 90.0, height]);
    host.send("@view a:bar class=\"w-full h-10 flex-row px-4\"");
    assert!(!is_rtl(&host));
}

#[test]
fn windows_change() {
    let mut host = Host::new();
    host.window("");
    assert_eq!(host.windows[0].decorations, None);
    host.send("@native-window w:a title=B decorations=overlay menu-button");
    let window = &host.windows[0];
    assert_eq!((&*window.title, window.is_new_size), ("B", false));
    assert_eq!(window.decorations.as_deref(), Some("overlay"));
    assert!(window.has_menu_button);
    host.send("@native-window w:a width=500");
    assert!(host.windows[0].is_new_size);
}

/// Such as on a small screen
#[test]
fn windows_are_as_large_as_the_platform_says() {
    let mut host = Host::new();
    host.window("+view a:all class=\"w-full h-full\"");
    let [_, _, width, height] = host.find("a:all").rect;
    host.send("@native-window w:a width=5000 height=4000");
    assert_eq!(host.windows[0].size, [5000.0, 4000.0]);
    assert_eq!(host.find("a:all").rect, [0.0, 0.0, width, height]);
}

/// Such as a picture that the platform doesn't have
#[test]
fn something_in_a_widget_makes_it_no_smaller() {
    let mut host = Host::new();
    host.window(
        "+view a:bar class=\"w-full flex-row items-start\" { +native a:one widget=button label=Ok { \
            +view a:pic class=\"absolute inset-0\" } }",
    );
    assert_eq!(host.find("a:one").rect, [0.0, 0.0, 40.0, 24.0]);
    host.send("@native a:one label=Cancel");
    assert_eq!(host.find("a:one").rect, [0.0, 0.0, 80.0, 24.0]);
    host.send("@native a:one label=Ok");
    assert_eq!(host.find("a:one").rect, [0.0, 0.0, 40.0, 24.0]);
    // It is only put there later, or taken away.
    host.send("-view a:pic");
    assert_eq!(host.find("a:one").rect, [0.0, 0.0, 40.0, 24.0]);
    host.send("@native a:one { +view a:other class=\"absolute inset-0\" }");
    assert_eq!(host.find("a:one").rect, [0.0, 0.0, 40.0, 24.0]);
}

#[test]
fn platforms_get_names_of_icons_that_they_know() {
    let mut host = Host::new();
    host.window(
        "+native a:one widget=button icon='md:arrow_back' { } \
         +native a:two widget=select icons='fluent:Add\n\nsf:star'",
    );
    let said = |id: &str, name: &str| match &host.find(id).look {
        Look::Widget(widget) => widget.props[name].clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(
        said("a:one", "icon"),
        "md:arrow_back sf:arrow.left fd:go-previous"
    );
    let icons = said("a:two", "icons");
    let lines: Vec<&str> = icons.split('\n').collect();
    assert!(lines[0].starts_with("fluent:Add sf:plus"), "{icons}");
    assert_eq!(lines[1..], ["", "sf:star"]);
}

/// The daemon draws it in another way from now on, and what is in it comes along.
#[test]
fn something_becomes_a_widget() {
    let mut host = Host::new();
    let inside = "{ +view a:row class=\"flex-1 h-full\" { +view a:app class=\"w-5 h-5\" } }";
    host.window(&format!(
        "+view a:body class=\"w-full h-full flex-col\" {{ +view a:bar class=\"w-full h-10 flex-row\" {inside} \
            +view a:rest class=\"flex-1\" }}",
    ));
    assert_eq!(host.find("a:rest").rect, [0.0, 40.0, 400.0, 260.0]);
    host.send(&format!(
        "-view a:bar @view a:body {{ +native a:bar widget=toolbar class=\"w-full h-10 flex-row\" {inside} @view a:rest }}"
    ));
    host.settle();
    assert_eq!(host.find("a:bar").rect, [0.0, 0.0, 400.0, 40.0]);
    assert_eq!(host.find("a:row").rect, [0.0, 0.0, 400.0, 40.0]);
    assert_eq!(host.find("a:rest").rect, [0.0, 40.0, 400.0, 260.0]);
    let (bar, rest) = (host.find("a:bar").id, host.find("a:rest").id);
    assert_eq!(host.find("a:body").children, [bar, rest]);
}

#[test]
fn two_windows_are_two_screens() {
    let mut host = Host::new();
    let first = host.window("+view a:one class=\"w-full h-full\"");
    host.send("+native-window w:b title=\"B\" width=200 height=100 parent=w:a modal { +view a:two class=\"w-full h-full\" }");
    let second = host
        .windows
        .iter()
        .find(|w| w.name == "w:b")
        .unwrap()
        .clone();
    assert_eq!((second.parent, second.is_modal), (Some(first), true));
    let window = second.id;
    host.engine.input(Input::Resize {
        window,
        width: 200.0,
        height: 100.0,
        scale: 1.0,
    });
    host.settle();
    assert_eq!(host.find("a:one").rect, [0.0, 0.0, 400.0, 300.0]);
    assert_eq!(host.find("a:two").rect, [0.0, 0.0, 200.0, 100.0]);
    let said = host.said();
    assert!(
        said.contains("+screen window-w-b") && said.contains("of=w:b"),
        "{said}"
    );
    // A menu that someone else puts there
    host.send("+view p:menu screen=window-w-b class=\"absolute left-[20px] top-[30px] w-[50px] h-[40px]\"");
    let menu = host.find("p:menu");
    assert_eq!(
        (menu.parent, menu.rect),
        (Some(window), [20.0, 30.0, 50.0, 40.0])
    );
    // Those who don't say where only cover all of the plane, and draw on some of it.
    host.send(
        "+view p:all class=\"absolute left-0 top-0 w-full h-full pointer-events-none\" { \
         +view p:here class=\"absolute left-[20px] top-[30px] w-[50px] h-[40px] bg-black\" }",
    );
    assert_eq!(host.find("p:all").parent, Some(first));
    host.send("@view p:here class=\"absolute left-[450px] top-[30px] w-[50px] h-[40px] bg-black\"");
    assert_eq!(host.find("p:all").parent, Some(window));
    host.send(".maximize w:b");
}

#[test]
fn a_phone_shows_no_keyboard_before_someone_touches_it() {
    let mut host = Host::new();
    host.send("+appearance a device=phone");
    let window = host.window(
        "+view a:field class=\"w-[200px] h-[40px]\" events=\"textinput\" focusable autofocus
         +view a:list class=\"w-[200px] h-[40px] bg-black\" focusable",
    );
    host.send(".focus a:field");
    assert!(!host.engine.typing.is_on);
    host.send(".focus a:list");
    let (x, y) = (10.0, 60.0);
    host.engine.input(Input::Pointer { window, x, y });
    host.settle();
    for down in [true, false] {
        let button = "left".to_owned();
        host.engine.input(Input::Button {
            window,
            button,
            down,
        });
        host.settle();
    }
    host.send(".focus a:field");
    assert!(host.engine.typing.is_on);
}

#[test]
fn input_methods_know_where_the_caret_is() {
    let mut host = Host::new();
    host.window(
        "+view a:field class=\"w-[200px] p-[10px]\" events=\"textinput,composition\" focusable input-purpose=search {
             +text a:t content=\"Milk\" marks=\"0 bg-fg\"
         }
         +native a:ok widget=button label=\"Okay\"",
    );
    host.said();
    host.send(".focus a:field");
    // It has been told by now, so ask what the engine remembers.
    let field = host.find("a:field").id;
    let typing = host.engine.typing.clone();
    assert!(typing.is_on && typing.node == Some(field), "{typing:?}");
    assert_eq!(typing.purpose.as_deref(), Some("search"));
    let [x, y, _, height] = typing.caret.expect("there is one");
    assert!(
        (x - 10.0).abs() < 1.0 && (y - 10.0).abs() < 1.0 && height > 10.0,
        "{typing:?}"
    );

    host.send("@text a:t marks=\"4 bg-fg\"");
    let [moved, ..] = host.engine.typing.caret.unwrap();
    assert!(moved > x + 15.0, "{moved}");

    host.engine.input(Input::Text { text: "é".into() });
    host.settle();
    let said = host.said();
    assert!(
        said.contains("!textinput 0 a:field") && said.contains('é'),
        "{said}"
    );

    let node = host.find("a:ok").id;
    host.engine.input(Input::TakeFocus { node });
    host.settle();
    assert!(!host.engine.typing.is_on && host.engine.typing.caret.is_none());
}

#[test]
fn menus_of_the_platform() {
    let mut host = Host::new();
    let window = host.window("+view v");
    host.send(
        "+native-menu m x=10 y=20 width=30 height=0 {
            +native-item new label=New keys=Control+N
            +native-item more label=More submenu { +native-item deep label=Deep checked }
        }
        +native-menu b bar screen=nowhere",
    );
    let [menu] = &host.menus[..] else {
        panic!("the other one has no window: {:?}", host.menus);
    };
    assert_eq!((menu.window, menu.is_bar), (window, false));
    assert_eq!(menu.at, [10.0, 20.0, 30.0, 0.0]);
    let labels: Vec<_> = menu.items.iter().map(|i| &*i.props["label"]).collect();
    assert_eq!(labels, ["New", "More"]);
    let deep = &menu.items[1].items[0];
    assert_eq!(deep.props["checked"], "true");

    host.engine.input(Input::Widget {
        node: deep.id,
        event: "press".into(),
        props: Vec::new(),
    });
    let said = host.said();
    assert!(said.contains("!press 0 deep"), "{said}");

    host.send("@native-item deep ~checked");
    let deep = &host.menus[0].items[1].items[0];
    assert!(!deep.props.contains_key("checked"));
    host.send("-native-menu m");
    assert!(host.menus.is_empty());
}

#[test]
fn dialogs_of_the_platform() {
    let mut host = Host::new();
    let window = host.window("+view v");
    host.send(
        "+native-dialog d kind=alert title=Hm parent=app:main {
            +native-item go label=Go danger
            +native-item no label=Cancel cancel default
        }",
    );
    let [dialog] = &host.dialogs[..] else {
        panic!("{:?}", host.dialogs);
    };
    assert_eq!((&*dialog.kind, dialog.window), ("alert", None));
    assert_eq!(dialog.items.len(), 2);
    let go = dialog.items[0].id;

    // Its window says which one of the app it is for.
    host.send("@native-window w:a for='app:main app:box'");
    assert_eq!(host.dialogs[0].window, Some(window));

    host.engine.input(Input::Widget {
        node: go,
        event: "press".into(),
        props: vec![("text".into(), "abc".into())],
    });
    let said = host.said();
    assert!(
        said.contains("!press 0 go seat=compositor:seat text=abc"),
        "{said}"
    );
    host.send("-native-dialog d");
    assert!(host.dialogs.is_empty());
}

/// Also in something that is hidden and in no window, as there can be only something to hear
#[test]
fn players_of_the_platform() {
    let mut host = Host::new();
    host.send("+view a:hidden class=hidden { +native-player a:p source='/m/a.mp3' playing }");
    let [player] = &host.players[..] else {
        panic!("{:?}", host.players);
    };
    assert_eq!(
        (&*player.name, &*player.props["source"]),
        ("a:p", "/m/a.mp3")
    );
    let node = player.id;
    host.send("@native-player a:p ~playing");
    assert!(!host.players[0].props.contains_key("playing"));
    host.engine.input(Input::Widget {
        node,
        event: "playing".into(),
        props: vec![("state".into(), "ended".into())],
    });
    let said = host.said();
    assert!(
        said.contains("!playing 0 a:p") && said.contains("state=ended"),
        "{said}"
    );
    host.send("-view a:hidden +media-player a:now title=Song status=playing");
    assert!(host.players.is_empty());
    assert_eq!(host.playing[0].props["title"], "Song");
}

#[test]
fn tasks_of_the_platform() {
    let mut host = Host::new();
    host.send("+native-task s:t task=voices");
    let node = host.tasks[0].id;
    assert_eq!(host.tasks[0].props["task"], "voices");
    host.engine.input(Input::Widget {
        node,
        event: "done".into(),
        props: vec![("voices".into(), "a\tAna\ten-US".into())],
    });
    assert!(host.said().contains("!done 0 s:t"));
    host.send("-native-task s:t");
    assert!(host.tasks.is_empty());
}

/// A picture of what a view shows from a buffer with this format
fn shown(host: &mut Host, props: &str, data: &[u8]) -> Vec<u8> {
    use std::io::Write as _;
    let mut file = byo::memory::anonymous().unwrap();
    file.write_all(data).unwrap();
    let path = byo::memory::path_of(&file);
    host.send(&format!(
        "+buffer a:b path='{path}' {props} @view a:v background-image=\"$buf(a:b)\""
    ));
    let image = host.find("a:v").look.clone();
    let Look::Box(look) = &image else {
        panic!("{image:?}");
    };
    let image = look.image.as_ref().expect("nothing is shown");
    host.pictures[&image.id].pixels.to_vec()
}

#[test]
fn pictures_in_shared_memory_are_shown() {
    let mut host = Host::new();
    host.window("+view a:v class=\"w-10 h-10\"");
    let plain = "width=2 height=1 format=argb8888 frame=0";
    let pixels = shown(&mut host, plain, &[1, 2, 3, 255, 0, 0, 64, 128]);
    assert_eq!(pixels, [3, 2, 1, 255, 128, 0, 0, 128]);
    assert!(host.said().contains(".release a:b frame=0"));
    // Only its second row is new.
    let whole = "width=1 height=2 format=xrgb8888 frame=5";
    shown(&mut host, whole, &[9, 9, 9, 0, 9, 9, 9, 0]);
    let part = "width=1 height=2 format=xrgb8888 frame=6 damage=\"0 1 1 1\"";
    let pixels = shown(&mut host, part, &[9, 9, 9, 0, 7, 7, 7, 0]);
    assert_eq!(pixels, [9, 9, 9, 255, 7, 7, 7, 255]);
    // White and black of a video
    let video = "width=2 height=2 format=nv12 color-range=limited frame=7";
    let pixels = shown(&mut host, video, &[235, 16, 235, 16, 128, 128]);
    let near = |a: &[u8], b: u8| a[..3].iter().all(|v| v.abs_diff(b) < 4) && a[3] == 255;
    assert!(
        near(&pixels[..4], 255) && near(&pixels[4..8], 0),
        "{pixels:?}"
    );
}

/// Nothing bends here, so a page that is turned is one side or the other.
#[test]
fn pages_have_two_sides() {
    let mut host = Host::new();
    host.window(
        "+view a:leaf curl=0.2 class=\"w-[200px] h-[100px] flex-row\" {
            +view a:left class=\"w-1/2 h-full bg-red-500\" +view a:right class=\"w-1/2 h-full bg-red-500\" }",
    );
    let has = |host: &Host, id: &str| {
        let mut names = host.nodes.iter().filter_map(|n| n.name.as_deref());
        names.any(|n| n.ends_with(id))
    };
    assert!(has(&host, "a:right") && !has(&host, "a:left"));
    host.send("@view a:leaf curl=0.8");
    assert!(has(&host, "a:left") && !has(&host, "a:right"));
}

#[test]
fn programs_are_told_about_frames() {
    let mut host = Host::new();
    host.window("+view a:v class=\"w-10 h-10\" +view a:w class=\"w-10 h-10 hidden\"");
    host.said();
    host.send("?frame 3 a:v ?frame 4 a:w ?frame 5 a:nothing");
    let said = host.said();
    assert!(said.contains(".frame 3 time="), "{said}");
    // Nobody can see it yet.
    assert!(!said.contains(".frame 4"), "{said}");
    assert!(said.contains(".frame 5 error=not-found"), "{said}");
    host.send("@view a:w class=\"w-10 h-10\"");
    assert!(host.said().contains(".frame 4 time="));
}
