//! What plays: libmpv. It is loaded when the first file is played, so nothing is needed to build
//! this, and people get told what is missing.
//!
//! It draws into our memory, which the compositor reads. See `BUFFERS.md`.

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::io;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;

use byo::memory::Shared;
use byo_kit::out::{SharedOut, val};
use libloading::Library;
use memmap2::{MmapMut, MmapOptions};

/// macOS doesn't look for libraries where Homebrew and MacPorts put them.
const NAMES: [&str; 6] = [
    "libmpv.so.2",
    "libmpv.so.1",
    "libmpv.2.dylib",
    "/opt/homebrew/lib/libmpv.2.dylib",
    "/usr/local/lib/libmpv.2.dylib",
    "/opt/local/lib/libmpv.2.dylib",
];

/// What it says by itself. Everything comes as text.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Changed(String, Option<String>),
    /// A file is open, and one can ask for what is in it.
    Loaded,
    /// It is over, with an error if it couldn't be played.
    Ended(Option<String>),
}

type Handle = *mut c_void;

#[repr(C)]
struct RawEvent {
    id: c_int,
    error: c_int,
    number: u64,
    data: *mut c_void,
}

#[repr(C)]
struct RawProperty {
    name: *const c_char,
    format: c_int,
    data: *mut c_void,
}

#[repr(C)]
struct RawEnd {
    reason: c_int,
    error: c_int,
}

#[repr(C)]
struct Param {
    kind: c_int,
    data: *mut c_void,
}

mod event {
    pub const SHUTDOWN: i32 = 1;
    pub const END_FILE: i32 = 7;
    pub const FILE_LOADED: i32 = 8;
    pub const PROPERTY_CHANGE: i32 = 22;
    /// Why a file has ended
    pub const ERROR: i32 = 4;
}

mod param {
    pub const END: i32 = 0;
    pub const API: i32 = 1;
    pub const SIZE: i32 = 17;
    pub const FORMAT: i32 = 18;
    pub const STRIDE: i32 = 19;
    pub const POINTER: i32 = 20;
}

const FORMAT_STRING: c_int = 1;
const HAS_FRAME: u64 = 1;

/// The functions that we use, as in `mpv/client.h` and `mpv/render.h`
struct Functions {
    create: unsafe extern "C" fn() -> Handle,
    set: unsafe extern "C" fn(Handle, *const c_char, *const c_char) -> c_int,
    start: unsafe extern "C" fn(Handle) -> c_int,
    /// Ends it, and waits until it has.
    end: unsafe extern "C" fn(Handle),
    observe: unsafe extern "C" fn(Handle, u64, *const c_char, c_int) -> c_int,
    create_render: unsafe extern "C" fn(*mut Handle, Handle, *mut Param) -> c_int,
    on_update: unsafe extern "C" fn(Handle, unsafe extern "C" fn(*mut c_void), *mut c_void),
    end_render: unsafe extern "C" fn(Handle),
    command_async: unsafe extern "C" fn(Handle, u64, *const *const c_char) -> c_int,
    get: unsafe extern "C" fn(Handle, *const c_char) -> *mut c_char,
    free: unsafe extern "C" fn(*mut c_void),
    wait: unsafe extern "C" fn(Handle, f64) -> *const RawEvent,
    error: unsafe extern "C" fn(c_int) -> *const c_char,
    update: unsafe extern "C" fn(Handle) -> u64,
    render: unsafe extern "C" fn(Handle, *mut Param) -> c_int,
    // The functions are in it.
    _library: Library,
}

impl Functions {
    /// They are loaded once. If that doesn't work, someone may install it before the next time.
    fn get() -> Result<Arc<Self>, String> {
        static LOADED: Mutex<Option<Arc<Functions>>> = Mutex::new(None);
        let mut loaded = LOADED.lock().expect("nobody panics with it");
        if let Some(functions) = &*loaded {
            return Ok(functions.clone());
        }
        let functions = Arc::new(Self::load()?);
        *loaded = Some(functions.clone());
        Ok(functions)
    }

    fn load() -> Result<Self, String> {
        // SAFETY: It does nothing when it is loaded that could be wrong here.
        let library = NAMES
            .iter()
            .find_map(|name| unsafe { Library::new(name).ok() });
        let library = library.ok_or(match cfg!(target_os = "macos") {
            true => "To play this, install mpv: brew install mpv",
            false => "To play this, install libmpv (libmpv2 on Debian and Ubuntu, else mpv).",
        })?;
        macro_rules! function {
            ($name:literal) => {
                // SAFETY: The types are those of the headers.
                *unsafe { library.get($name) }.map_err(|e| format!("another libmpv: {e}"))?
            };
        }
        Ok(Self {
            create: function!(b"mpv_create"),
            set: function!(b"mpv_set_option_string"),
            start: function!(b"mpv_initialize"),
            end: function!(b"mpv_terminate_destroy"),
            observe: function!(b"mpv_observe_property"),
            create_render: function!(b"mpv_render_context_create"),
            on_update: function!(b"mpv_render_context_set_update_callback"),
            end_render: function!(b"mpv_render_context_free"),
            command_async: function!(b"mpv_command_async"),
            get: function!(b"mpv_get_property_string"),
            free: function!(b"mpv_free"),
            wait: function!(b"mpv_wait_event"),
            error: function!(b"mpv_error_string"),
            update: function!(b"mpv_render_context_update"),
            render: function!(b"mpv_render_context_render"),
            _library: library,
        })
    }
}

/// What the threads share
struct Core {
    functions: Arc<Functions>,
    handle: Handle,
    render: Handle,
    frames: Frames,
    /// What `is_new` gets, which nobody else frees
    data: *mut Frames,
}

// SAFETY: libmpv may be used from any thread. Only one uses `render`.
unsafe impl Send for Core {}
// SAFETY: See above.
unsafe impl Sync for Core {}

/// Something that plays files. It ends when this is dropped, without waiting for that.
pub struct Mpv {
    core: Arc<Core>,
    /// Those that listen and draw
    listens: Option<JoinHandle<()>>,
    draws: Option<JoinHandle<()>>,
}

impl Drop for Mpv {
    fn drop(&mut self) {
        let core = self.core.clone();
        let (listens, draws) = (self.listens.take(), self.draws.take());
        // The sound may take a moment to stop.
        std::thread::spawn(move || {
            core.frames.change(|s| s.is_over = true);
            let wait_for = |thread: Option<JoinHandle<()>>| {
                // One that has panicked is over, too.
                let _ = thread.map(JoinHandle::join);
            };
            wait_for(draws);
            // SAFETY: Nobody draws any more, and this has to come before the end of the rest. It
            // isn't told about new pictures after that.
            unsafe {
                (core.functions.end_render)(core.render);
                drop(Box::from_raw(core.data));
            }
            core.command(&["quit"]);
            wait_for(listens);
            // SAFETY: Only this thread has the handle now.
            unsafe { (core.functions.end)(core.handle) };
        });
    }
}

/// What the thread that draws waits for
#[derive(Default)]
struct State {
    is_new: bool,
    size: (u32, u32),
    /// All frames up to that one were read.
    released: u64,
    /// The compositor needs the same picture again.
    again: bool,
    /// Nobody needs any more pictures.
    is_over: bool,
}

#[derive(Default, Clone)]
pub struct Frames(Arc<(Mutex<State>, Condvar)>);

impl Frames {
    fn change(&self, f: impl FnOnce(&mut State)) {
        f(&mut self.0.0.lock().expect("nobody panics with it"));
        self.0.1.notify_one();
    }

    /// How large the picture is
    pub fn resize(&self, size: (u32, u32)) {
        self.change(|s| {
            s.again |= s.size != size;
            s.size = size;
        });
    }

    /// The compositor has read all up to a frame.
    pub fn release(&self, frame: u64) {
        self.change(|s| s.released = s.released.max(frame));
    }
}

/// Our side of that: pieces of memory, and the last frame that was in each
struct Memory {
    shared: Shared,
    map: MmapMut,
    frame: u64,
}

fn text(text: &str) -> CString {
    CString::new(text.replace('\0', "")).expect("there is no zero in it")
}

impl Mpv {
    pub fn new(options: &[(&str, &str)]) -> Result<Self, String> {
        let functions = Functions::get()?;
        // SAFETY: The strings live until each call is over, and `handle` until the end.
        unsafe {
            let handle = (functions.create)();
            if handle.is_null() {
                return Err("libmpv doesn't start".into());
            }
            for (name, value) in options {
                if (functions.set)(handle, text(name).as_ptr(), text(value).as_ptr()) < 0 {
                    tracing::warn!("libmpv doesn't know {name}={value}");
                }
            }
            if (functions.start)(handle) < 0 {
                (functions.end)(handle);
                return Err("libmpv doesn't start".into());
            }
            let mut render = std::ptr::null_mut();
            let mut params = [
                Param {
                    kind: param::API,
                    data: c"sw".as_ptr() as *mut c_void,
                },
                Param {
                    kind: param::END,
                    data: std::ptr::null_mut(),
                },
            ];
            if (functions.create_render)(&mut render, handle, params.as_mut_ptr()) < 0 {
                (functions.end)(handle);
                return Err("this libmpv can't draw into memory".into());
            }
            let frames = Frames::default();
            let data = Box::into_raw(Box::new(frames.clone()));
            (functions.on_update)(render, is_new, data.cast());
            let core = Arc::new(Core {
                functions,
                handle,
                render,
                frames,
                data,
            });
            Ok(Self {
                core,
                listens: None,
                draws: None,
            })
        }
    }

    pub fn frames(&self) -> Frames {
        self.core.frames.clone()
    }

    pub fn command(&self, words: &[&str]) {
        self.core.command(words);
    }

    pub fn get(&self, name: &str) -> Option<String> {
        self.core.get(name)
    }

    /// Tell about these from now on, in a thread of its own, for as long as `tell` says so.
    pub fn listen(&mut self, names: &[&str], tell: impl Fn(Event) -> bool + Send + 'static) {
        for name in names {
            // SAFETY: It copies the name.
            unsafe {
                let name = text(name);
                (self.core.functions.observe)(self.core.handle, 0, name.as_ptr(), FORMAT_STRING);
            }
        }
        let core = self.core.clone();
        self.listens = Some(std::thread::spawn(move || {
            while let Some(event) = core.next() {
                if event.is_some_and(|event| !tell(event)) {
                    break;
                }
            }
        }));
    }

    /// Draw all pictures into a `buffer`, in a thread of its own.
    pub fn draw(&mut self, out: SharedOut, id: String) {
        let core = self.core.clone();
        self.draws = Some(std::thread::spawn(move || {
            if let Err(e) = core.draw_all(&out, &id) {
                tracing::error!("can't draw: {e}");
            }
        }));
    }
}

impl Core {
    /// Have it do something. It isn't done yet when this returns.
    fn command(&self, words: &[&str]) {
        let words: Vec<CString> = words.iter().map(|w| text(w)).collect();
        let mut args: Vec<*const c_char> = words.iter().map(|w| w.as_ptr()).collect();
        args.push(std::ptr::null());
        // SAFETY: It copies the words.
        unsafe { (self.functions.command_async)(self.handle, 0, args.as_ptr()) };
    }

    /// Ask for something about what plays.
    fn get(&self, name: &str) -> Option<String> {
        // SAFETY: It is a string that ends with a zero, and ours until we free it.
        unsafe {
            let value = (self.functions.get)(self.handle, text(name).as_ptr());
            if value.is_null() {
                return None;
            }
            let copy = CStr::from_ptr(value).to_string_lossy().into_owned();
            (self.functions.free)(value.cast());
            Some(copy)
        }
    }

    /// `None` if it ends
    fn next(&self) -> Option<Option<Event>> {
        // SAFETY: The event and what is in it are valid until the next call, and only this thread
        // calls it.
        unsafe {
            let event = &*(self.functions.wait)(self.handle, -1.0);
            Some(match event.id {
                event::SHUTDOWN => return None,
                event::FILE_LOADED => Some(Event::Loaded),
                event::END_FILE => {
                    let end = &*event.data.cast::<RawEnd>();
                    let error = (end.reason == event::ERROR).then(|| {
                        let text = CStr::from_ptr((self.functions.error)(end.error));
                        text.to_string_lossy().into_owned()
                    });
                    Some(Event::Ended(error))
                }
                event::PROPERTY_CHANGE => {
                    let property = &*event.data.cast::<RawProperty>();
                    let name = CStr::from_ptr(property.name).to_string_lossy().into_owned();
                    let value = (property.format == FORMAT_STRING).then(|| {
                        let value = *property.data.cast::<*const c_char>();
                        CStr::from_ptr(value).to_string_lossy().into_owned()
                    });
                    Some(Event::Changed(name, value))
                }
                _ => None,
            })
        }
    }

    fn draw_all(&self, out: &SharedOut, id: &str) -> io::Result<()> {
        let (mut memory, mut current): (Vec<Memory>, _) = (Vec::new(), (0, 0));
        // The compositor may not have opened the last one of these yet.
        let mut _old = Vec::new();
        let mut frame = 0;
        let (state, wake) = &*self.frames.0;
        // There is a picture that wasn't drawn yet.
        let mut is_due = false;
        loop {
            let (size, released) = {
                let mut state = state.lock().expect("nobody panics with it");
                loop {
                    if state.is_over {
                        if frame > 0 {
                            out.batch(|em| em.destroy("buffer", id));
                        }
                        return Ok(());
                    }
                    if std::mem::take(&mut state.is_new) {
                        // SAFETY: It is only used here.
                        is_due |= unsafe { (self.functions.update)(self.render) } & HAS_FRAME != 0;
                    }
                    is_due |= std::mem::take(&mut state.again);
                    let is_free = |m: &Memory| m.frame <= state.released;
                    let has_space = state.size != current || memory.iter().any(is_free);
                    if is_due && has_space && state.size.0 > 0 {
                        break (state.size, state.released);
                    }
                    state = wake.wait(state).expect("nobody panics with it");
                }
            };
            is_due = false;
            let stride = (size.0 as usize * 4).next_multiple_of(64);
            if size != current {
                current = size;
                _old = std::mem::take(&mut memory);
                memory = (0..3)
                    .map(|_| {
                        let length = stride * size.1 as usize;
                        let shared = Shared::new(length as u64)?;
                        // SAFETY: Nobody makes it smaller.
                        let map = unsafe { MmapOptions::new().len(length).map_mut(shared.file())? };
                        let frame = 0;
                        Ok(Memory { shared, map, frame })
                    })
                    .collect::<io::Result<_>>()?;
            }
            let free = memory.iter_mut().find(|m| m.frame <= released);
            let Some(memory) = free else {
                continue;
            };
            let sides = [size.0 as c_int, size.1 as c_int];
            let mut params = [
                (param::SIZE, sides.as_ptr().cast::<c_void>()),
                (param::FORMAT, c"bgr0".as_ptr().cast()),
                (param::STRIDE, (&raw const stride).cast()),
                (param::POINTER, memory.map.as_mut_ptr().cast_const().cast()),
                (param::END, std::ptr::null()),
            ]
            .map(|(kind, data)| Param {
                kind,
                data: data.cast_mut(),
            });
            // SAFETY: There are as many bytes as that needs, and it is over when this returns.
            if unsafe { (self.functions.render)(self.render, params.as_mut_ptr()) } < 0 {
                continue;
            }
            frame += 1;
            memory.frame = frame;
            let props = [
                memory.shared.prop(),
                val("width", size.0.to_string()),
                val("height", size.1.to_string()),
                val("stride", stride.to_string()),
                val("format", "xrgb8888"),
                val("frame", frame.to_string()),
            ];
            out.batch(|em| em.upsert("buffer", id, &props));
        }
    }
}

/// There is a new picture. This must not call anything of libmpv.
unsafe extern "C" fn is_new(data: *mut c_void) {
    // SAFETY: `new` gives it this, and it is there until after the last call.
    let frames = unsafe { &*data.cast::<Frames>() };
    frames.change(|s| s.is_new = true);
}
