//! An engine as a host in C has it.

use std::os::fd::IntoRawFd;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

use super::*;

#[derive(Default)]
struct Data {
    woken: AtomicUsize,
    measured: Mutex<Vec<Value>>,
}

unsafe extern "C" fn wake(data: *mut c_void) {
    // SAFETY: It is that of a `Host`.
    let data = unsafe { &*data.cast::<Data>() };
    data.woken.fetch_add(1, Ordering::SeqCst);
}

unsafe extern "C" fn measure(data: *mut c_void, widget: *const c_char, to: *mut ByoMeasured) {
    // SAFETY: It is that of a `Host`, and the engine gives us the others.
    let (data, widget, to) = unsafe { (&*data.cast::<Data>(), CStr::from_ptr(widget), &mut *to) };
    let widget: Value = serde_json::from_slice(widget.to_bytes()).unwrap();
    data.measured.lock().unwrap().push(widget);
    (to.width, to.height) = (70.0, 24.0);
}

struct Host {
    engine: *mut ByoEngine,
    input: io::PipeWriter,
    said: Arc<Mutex<Vec<u8>>>,
    // Boxed, as the engine has a pointer to it
    data: Box<Data>,
    nodes: Vec<Value>,
    windows: Vec<Value>,
    images: Vec<u64>,
    fonts: Vec<u64>,
}

impl Host {
    fn new() -> Self {
        let (theirs, input) = io::pipe().unwrap();
        let (mut output, answers) = io::pipe().unwrap();
        let said = Arc::<Mutex<Vec<u8>>>::default();
        let all = said.clone();
        thread::spawn(move || {
            let mut buffer = [0; 4096];
            while let Ok(count @ 1..) = output.read(&mut buffer) {
                all.lock().unwrap().extend_from_slice(&buffer[..count]);
            }
        });
        let data = Box::<Data>::default();
        let options = ByoOptions {
            input: theirs.into_raw_fd() as isize,
            output: answers.into_raw_fd() as isize,
            data: (&raw const *data).cast_mut().cast(),
            wake: Some(wake),
            measure: Some(measure),
            types: c"window button".as_ptr(),
            assets: c"../../assets".as_ptr(),
            font: null(),
        };
        // SAFETY: All of it is there until the engine is freed.
        let engine = unsafe { byo_engine_new(&raw const options) };
        assert!(!engine.is_null());
        Self {
            engine,
            input,
            said,
            data,
            nodes: Vec::new(),
            windows: Vec::new(),
            images: Vec::new(),
            fonts: Vec::new(),
        }
    }

    fn send(&mut self, commands: &str) {
        write!(self.input, "\x1b_B{commands}\x1b\\").unwrap();
    }

    fn does(&self, json: &str) -> bool {
        let json = CString::new(json).unwrap();
        // SAFETY: The engine is there.
        unsafe { byo_engine_input(self.engine, json.as_ptr()) }
    }

    fn update(&mut self) -> Value {
        // SAFETY: The engine is there, and so is the text until the next update.
        let frame = unsafe { CStr::from_ptr(byo_engine_update(self.engine)) };
        let frame: Value = serde_json::from_slice(frame.to_bytes()).unwrap();
        let list = |name: &str| frame[name].as_array().unwrap().clone();
        let ids = |name: &str| list(name).into_iter().map(|v| v[0].as_u64().unwrap());
        self.images.extend(ids("images"));
        self.fonts.extend(ids("fonts"));
        for (all, new, gone) in [
            (&mut self.windows, "windows", "closed"),
            (&mut self.nodes, "changed", "removed"),
        ] {
            for new in list(new) {
                all.retain(|old| old["id"] != new["id"]);
                all.push(new);
            }
            let gone = list(gone);
            all.retain(|old| !gone.contains(&old["id"]));
        }
        frame
    }

    fn update_until(&mut self, what: &str, is_done: impl Fn(&Self) -> bool) {
        for _ in 0..1000 {
            self.update();
            if is_done(self) {
                return;
            }
            thread::sleep(Duration::from_millis(5));
        }
        panic!("{what} never comes: {:#?} {}", self.nodes, self.said());
    }

    fn find(&self, name: &str) -> Option<&Value> {
        self.nodes.iter().find(|n| n["name"] == name)
    }

    fn said(&self) -> String {
        String::from_utf8_lossy(&self.said.lock().unwrap()).into_owned()
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        // SAFETY: It is there, and not freed yet.
        unsafe { byo_engine_free(self.engine) };
    }
}

const WINDOW: &str = "\
    +native-window a:w title=\"Things\" width=400 height=300 {
      +view a:box class=\"m-[10px] w-[100px] h-[50px] bg-[#ff0000]\" {
        +text a:text content=\"Hi there\" class=\"text-[16px] text-[#0000ff]\" }
      +native a:save widget=button label=\"Save “it”\" default class=\"self-start\" }";

#[test]
fn a_window_through_the_interface() {
    let mut host = Host::new();
    host.send(WINDOW);
    host.update_until("the window", |h| !h.windows.is_empty());
    assert!(host.data.woken.load(Ordering::SeqCst) > 0);
    let window = host.windows[0].clone();
    assert_eq!(window["title"], "Things");
    assert_eq!(window["name"], "a:w");
    assert_eq!(window["size"], json!([400.0, 300.0]));
    let id = window["id"].as_u64().unwrap();
    assert!(host.does(&format!(
        "{{\"type\":\"resize\",\"window\":{id},\"width\":400,\"height\":300,\"scale\":2}}"
    )));
    // The size counts from an update on, and the font may come even later.
    host.update_until("the text", |h| {
        let letters = h
            .find("a:text")
            .map(|t| &t["look"]["text"]["runs"][0]["glyphs"]);
        let is_there = letters
            .and_then(Value::as_array)
            .is_some_and(|g| g.len() == 8);
        is_there && h.find("a:w").is_some_and(|w| w["rect"][2] == 400.0)
    });

    let view = host.find("a:box").unwrap();
    assert_eq!(view["parent"].as_u64(), Some(id));
    assert_eq!(view["rect"], json!([10.0, 10.0, 100.0, 50.0]));
    assert_eq!(
        view["look"]["box"]["background"],
        json!([1.0, 0.0, 0.0, 1.0])
    );
    let text = &host.find("a:text").unwrap()["look"]["text"];
    assert_eq!(text["content"], "Hi there");

    let button = host.find("a:save").unwrap();
    assert_eq!(
        (&button["rect"][2], &button["rect"][3]),
        (&json!(70.0), &json!(24.0))
    );
    let widget = &button["look"]["widget"];
    assert_eq!(widget["name"], "button");
    assert_eq!(
        widget["props"],
        json!({"label": "Save “it”", "default": "true"})
    );
    let measured = host.data.measured.lock().unwrap().clone();
    let asked = json!({"node": button["id"], "name": "button", "props": widget["props"]});
    assert!(measured.contains(&asked), "{measured:?}");

    let font = text["runs"][0]["font"].as_u64().unwrap();
    assert!(host.fonts.contains(&font));
    let mut bytes = ByoFont {
        bytes: null(),
        size: 0,
    };
    // SAFETY: The engine is there, and its fonts are until they are freed.
    unsafe {
        assert!(byo_engine_font(host.engine, font, &raw mut bytes));
        assert!(bytes.size > 1000);
        let start = std::slice::from_raw_parts(bytes.bytes, 4);
        assert!(
            [&b"\0\x01\0\0"[..], b"OTTO", b"ttcf", b"true"].contains(&start),
            "{start:?}"
        );
        byo_engine_free_font(host.engine, font);
        assert!(!byo_engine_font(host.engine, font, &raw mut bytes));
    }

    let node = button["id"].as_u64().unwrap();
    assert!(host.does(&format!(
        "{{\"type\":\"widget\",\"node\":{node},\"event\":\"press\",\"props\":[[\"from\",\"1 2 3 4\"]]}}"
    )));
    // SAFETY: The engine is there.
    let next = unsafe { byo_engine_next(host.engine) };
    assert!((1..=1000).contains(&next), "{next}");
    host.update_until("the press", |h| h.said().contains("!press 0 a:save"));
    assert!(host.said().contains("1 2 3 4"), "{}", host.said());

    host.send("-native-window a:w");
    host.update_until("the end of the window", |h| {
        h.windows.is_empty() && h.nodes.is_empty()
    });
}

#[test]
fn pictures_are_there_until_nothing_uses_them() {
    let mut host = Host::new();
    // Two pixels, red and half of a green one
    let data = "/wAA/wD/AIA=";
    let upload = format!("\x1b_Ga=t,f=32,s=2,v=1,i=7,q=2;{data}\x1b\\");
    host.input.write_all(upload.as_bytes()).unwrap();
    host.send("+native-window a:w width=200 height=100 { +view a:v class=\"w-[20px] h-[10px]\" background-image=\"$img(7)\" }");
    host.update_until("the window", |h| !h.windows.is_empty());
    let id = host.windows[0]["id"].as_u64().unwrap();
    host.does(&format!(
        "{{\"type\":\"resize\",\"window\":{id},\"width\":200,\"height\":100,\"scale\":1}}"
    ));
    host.update_until("the picture", |h| !h.images.is_empty());
    let id = host.images[0];
    let mut picture = ByoPicture {
        width: 0,
        height: 0,
        pixels: null(),
        size: 0,
    };
    // SAFETY: The engine is there, and its pictures are until they are freed.
    let pixels = unsafe {
        assert!(byo_engine_image(host.engine, id, &raw mut picture));
        std::slice::from_raw_parts(picture.pixels, picture.size)
    };
    assert_eq!((picture.width, picture.height), (2, 1));
    assert_eq!(pixels, [255, 0, 0, 255, 0, 255, 0, 128]);
    let is_there = |h: &Host| {
        let mut picture = ByoPicture {
            width: 0,
            height: 0,
            pixels: null(),
            size: 0,
        };
        // SAFETY: See above.
        unsafe { byo_engine_image(h.engine, id, &raw mut picture) }
    };
    host.send("-view a:v");
    host.update_until("the end of the picture", |h| !is_there(h));
}

#[test]
fn it_ends_with_the_orchestrator() {
    let mut host = Host::new();
    host.update();
    // SAFETY: The engine is there.
    assert!(!unsafe { byo_engine_is_over(host.engine) });
    let (_, other) = io::pipe().unwrap();
    drop(std::mem::replace(&mut host.input, other));
    // SAFETY: See above.
    host.update_until("the end", |h| unsafe { byo_engine_is_over(h.engine) });
}

#[test]
fn mistakes_of_a_host() {
    let host = Host::new();
    assert!(!host.does("nonsense"));
    assert!(!host.does("{\"type\":\"dance\",\"window\":1}"));
    // One that isn't there is no mistake: it may have been closed just now.
    assert!(host.does("{\"type\":\"close\",\"window\":1}"));
    let mut font = ByoFont {
        bytes: null(),
        size: 0,
    };
    let not_text = b"\xff\xfe\0";
    // SAFETY: All pointers are null or there.
    unsafe {
        assert!(!byo_engine_input(host.engine, null()));
        assert!(!byo_engine_input(host.engine, not_text.as_ptr().cast()));
        assert!(!byo_engine_font(host.engine, 999, &raw mut font));
        assert!(!byo_engine_font(host.engine, 1, null_mut()));
        assert!(!byo_engine_image(host.engine, 1, null_mut()));
        byo_engine_free_image(host.engine, 999);

        assert!(byo_engine_new(null()).is_null());
        byo_engine_free(null_mut());
        assert!(!byo_engine_input(null_mut(), c"{}".as_ptr()));
        assert!(byo_engine_update(null_mut()).is_null());
        assert_eq!(byo_engine_next(null()), -1);
        assert!(byo_engine_is_over(null()));
        assert!(!byo_engine_image(null(), 1, null_mut()));
        assert!(!byo_engine_font(null(), 1, &raw mut font));
        byo_engine_free_image(null_mut(), 1);
        byo_engine_free_font(null_mut(), 1);
        let options = ByoOptions {
            input: -1,
            output: -1,
            data: null_mut(),
            wake: None,
            measure: None,
            types: not_text.as_ptr().cast(),
            assets: null(),
            font: null(),
        };
        assert!(byo_engine_new(&raw const options).is_null());
    }
}
