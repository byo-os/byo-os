//! What plays: libmpv. It is loaded when the first file is played, so nothing is needed to build
//! this, and people get told what is missing.
//!
//! It draws into our memory, which the compositor reads. See `BUFFERS.md`.

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::io;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, LazyLock, Mutex};
use std::time::Duration;

use byo::memory::Shared;
use byo_kit::component::{Component, list};
use byo_kit::out::{SharedOut, val};
use byo_kit::tr;
use memmap2::{MmapMut, MmapOptions};

use crate::view::{Chapter, Light, Track};
use library::Library;

#[cfg(not(target_family = "wasm"))]
mod library {
    pub use libloading::Library;
}

/// A browser can't load any, so people get told that it isn't there.
#[cfg(target_family = "wasm")]
mod library {
    pub enum Library {}

    impl Library {
        pub unsafe fn new(_: &str) -> Result<Self, String> {
            Err(String::new())
        }

        pub unsafe fn get<T>(&self, _: &[u8]) -> Result<&T, String> {
            match *self {}
        }
    }
}

/// The project itself has no builds for Linux, and on macOS only those of others.
static MPV: LazyLock<&Component> = LazyLock::new(|| list::component("mpv"));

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
    /// A file is open, with what there is to choose from.
    Loaded(Vec<Track>, Vec<Chapter>),
    /// It can't play anything, for example because it isn't installed.
    Failed(String),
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
        let library = library.ok_or_else(|| MPV.hint())?;
        macro_rules! function {
            ($name:literal) => {
                // SAFETY: The types are those of the headers.
                *unsafe { library.get($name) }.map_err(|e| {
                    tr!("This version of libmpv isn’t supported: {error}", error = e)
                })?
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
///
/// All that may take long is in threads: loading libmpv the first time, starting it, and what it does
/// while it opens a file. Meanwhile, someone may move the pointer over the view.
pub struct Mpv {
    frames: Frames,
    commands: Sender<Vec<String>>,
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
    /// Pictures aren't in sRGB, but as in the video.
    light: Option<Light>,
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

    pub fn show_light(&self, light: Option<Light>) {
        self.change(|s| {
            s.again |= s.light != light;
            s.light = light;
        });
    }

    /// The compositor has read all up to a frame.
    pub fn release(&self, frame: u64) {
        self.change(|s| s.released = s.released.max(frame));
    }
}

/// How many pictures of other sizes may wait for the compositor
const MOST_OLD: usize = 4;
/// How long the last pictures stay after the end, for a compositor that is about to open them
const GRACE: Duration = Duration::from_secs(1);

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
    /// It tells about the properties with these `names`, for as long as `tell` says so, and draws all
    /// pictures into the `buffer` with this ID.
    pub fn new(
        options: Vec<(&'static str, String)>,
        names: &'static [&'static str],
        tell: impl Fn(Event) -> bool + Send + 'static,
        out: SharedOut,
        id: String,
    ) -> Self {
        let frames = Frames::default();
        let (commands, queue) = mpsc::channel();
        let its = frames.clone();
        std::thread::spawn(move || match Core::new(&options, its) {
            Ok(core) => Arc::new(core).run(names, tell, &queue, out, id),
            Err(e) => {
                tell(Event::Failed(e));
            }
        });
        Self { frames, commands }
    }

    pub fn frames(&self) -> &Frames {
        &self.frames
    }

    /// Have it do something, once it has started.
    pub fn command(&self, words: &[&str]) {
        let words = words.iter().map(|w| (*w).to_owned()).collect();
        // If it didn't start, it has said so.
        let _ = self.commands.send(words);
    }
}

impl Core {
    fn new(options: &[(&str, String)], frames: Frames) -> Result<Self, String> {
        let functions = Functions::get()?;
        // SAFETY: The strings live until each call is over, and `handle` until the end.
        unsafe {
            let handle = (functions.create)();
            if handle.is_null() {
                return Err(tr!("Couldn’t start libmpv.").into());
            }
            for (name, value) in options {
                if (functions.set)(handle, text(name).as_ptr(), text(value).as_ptr()) < 0 {
                    tracing::warn!("libmpv doesn't know {name}={value}");
                }
            }
            if (functions.start)(handle) < 0 {
                (functions.end)(handle);
                return Err(tr!("Couldn’t start libmpv.").into());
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
                return Err(tr!("This version of libmpv can’t draw into memory.").into());
            }
            let data = Box::into_raw(Box::new(frames.clone()));
            (functions.on_update)(render, is_new, data.cast());
            Ok(Self {
                functions,
                handle,
                render,
                frames,
                data,
            })
        }
    }

    /// Do what is in the queue until nobody can add to it any more, and end it then.
    fn run(
        self: Arc<Self>,
        names: &[&str],
        tell: impl Fn(Event) -> bool + Send + 'static,
        queue: &Receiver<Vec<String>>,
        out: SharedOut,
        id: String,
    ) {
        for name in names {
            // SAFETY: It copies the name.
            unsafe {
                let name = text(name);
                (self.functions.observe)(self.handle, 0, name.as_ptr(), FORMAT_STRING);
            }
        }
        let core = self.clone();
        let listens = std::thread::spawn(move || {
            while let Some(event) = core.next() {
                if event.is_some_and(|event| !tell(event)) {
                    break;
                }
            }
        });
        let core = self.clone();
        let draws = std::thread::spawn(move || {
            if let Err(e) = core.draw_all(&out, &id) {
                tracing::error!("can't draw: {e}");
            }
        });
        for words in queue {
            self.command(&words);
        }
        self.frames.change(|s| s.is_over = true);
        // One that has panicked is over, too.
        let _ = draws.join();
        // SAFETY: Nobody draws any more, and this has to come before the end of the rest. It
        // isn't told about new pictures after that.
        unsafe {
            (self.functions.end_render)(self.render);
            drop(Box::from_raw(self.data));
        }
        self.command(&["quit"]);
        // The sound may take a moment to stop.
        let _ = listens.join();
        // SAFETY: Only this thread has the handle now.
        unsafe { (self.functions.end)(self.handle) };
    }

    /// Have it do something. It isn't done yet when this returns.
    fn command(&self, words: &[impl AsRef<str>]) {
        let words: Vec<CString> = words.iter().map(|w| text(w.as_ref())).collect();
        let mut args: Vec<*const c_char> = words.iter().map(|w| w.as_ptr()).collect();
        args.push(std::ptr::null());
        // SAFETY: It copies the words.
        unsafe { (self.functions.command_async)(self.handle, 0, args.as_ptr()) };
    }

    /// Ask for something about what plays. This can take a while.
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
                event::FILE_LOADED => {
                    let get = |name: &str| self.get(name);
                    Some(Event::Loaded(Track::all(get), Chapter::all(get)))
                }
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
        // Of other sizes, which the compositor hasn't opened yet. Without us, there is nothing to open.
        let mut old: Vec<Memory> = Vec::new();
        let mut frame = 0;
        // One picture with more bits, for HDR. Each number is a pixel.
        let mut wide: Vec<u64> = Vec::new();
        let (state, wake) = &*self.frames.0;
        // There is a picture that wasn't drawn yet.
        let mut is_due = false;
        loop {
            let (size, released, light) = {
                let mut state = state.lock().expect("nobody panics with it");
                loop {
                    if state.is_over {
                        if frame > 0 {
                            out.batch(|em| em.destroy("buffer", id));
                        }
                        old.append(&mut memory);
                        old.retain(|m| m.frame > state.released);
                        if !old.is_empty() {
                            // Nobody tells us about it any more. The rest doesn't have to wait.
                            std::thread::spawn(move || {
                                std::thread::sleep(GRACE);
                                drop(old);
                            });
                        }
                        return Ok(());
                    }
                    if std::mem::take(&mut state.is_new) {
                        // SAFETY: It is only used here.
                        is_due |= unsafe { (self.functions.update)(self.render) } & HAS_FRAME != 0;
                    }
                    is_due |= std::mem::take(&mut state.again);
                    let is_free = |m: &Memory| m.frame <= state.released;
                    let has_space = match state.size == current {
                        true => memory.iter().any(is_free),
                        false => old.iter().filter(|m| !is_free(m)).count() < MOST_OLD,
                    };
                    if is_due && has_space && state.size.0 > 0 {
                        break (state.size, state.released, state.light);
                    }
                    state = wake.wait(state).expect("nobody panics with it");
                }
            };
            is_due = false;
            let stride = (size.0 as usize * 4).next_multiple_of(64);
            old.retain(|m| m.frame > released);
            if size != current {
                current = size;
                old.extend(memory.drain(..).filter(|m| m.frame > released));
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
            // Eight bits would be too few steps for HDR, and libmpv has nothing between that and sixteen.
            let wide_stride = (size.0 as usize * 8).next_multiple_of(64);
            let (format, row) = match light {
                Some(_) => (c"rgba64", &wide_stride),
                None => (c"bgr0", &stride),
            };
            wide.resize(light.map_or(0, |_| wide_stride / 8 * size.1 as usize), 0);
            let target: *mut c_void = match light {
                Some(_) => wide.as_mut_ptr().cast(),
                None => memory.map.as_mut_ptr().cast(),
            };
            let mut params = [
                (param::SIZE, sides.as_ptr().cast::<c_void>()),
                (param::FORMAT, format.as_ptr().cast()),
                (param::STRIDE, std::ptr::from_ref(row).cast()),
                (param::POINTER, target.cast_const()),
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
            if light.is_some() {
                let rows = wide.chunks_exact(wide_stride / 8);
                for (from, to) in rows.zip(memory.map.chunks_exact_mut(stride)) {
                    pack(from, to);
                }
            }
            frame += 1;
            memory.frame = frame;
            let mut props = vec![
                memory.shared.prop(),
                val("width", size.0.to_string()),
                val("height", size.1.to_string()),
                val("stride", stride.to_string()),
                val("format", light.map_or("xrgb8888", |_| "xbgr2101010")),
                val("frame", frame.to_string()),
            ];
            if let Some(light) = light {
                props.push(val("color", light.color));
                props.extend(light.most.map(|m| val("max-luminance", m.to_string())));
            }
            out.batch(|em| em.upsert("buffer", id, &props));
        }
    }
}

/// Pixels with 16 bits for each of red, green, blue and alpha to `xbgr2101010`
fn pack(from: &[u64], to: &mut [u8]) {
    for (pixel, to) in from.iter().zip(to.as_chunks_mut::<4>().0) {
        let bytes = pixel.to_ne_bytes();
        let part = |i: usize| u32::from(u16::from_ne_bytes([bytes[i], bytes[i + 1]]) >> 6);
        *to = (3 << 30 | part(4) << 20 | part(2) << 10 | part(0)).to_le_bytes();
    }
}

/// There is a new picture. This must not call anything of libmpv.
unsafe extern "C" fn is_new(data: *mut c_void) {
    // SAFETY: `new` gives it this, and it is there until after the last call.
    let frames = unsafe { &*data.cast::<Frames>() };
    frames.change(|s| s.is_new = true);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ten_bits_are_left() {
        let pixel = |parts: [u16; 4]| {
            let bytes = parts.map(u16::to_ne_bytes);
            u64::from_ne_bytes(bytes.as_flattened().try_into().unwrap())
        };
        let from = [pixel([0xffff, 0, 0, 0xffff]), pixel([64, 128, 0xffc0, 0])];
        let mut to = [0; 8];
        pack(&from, &mut to);
        assert_eq!(to[..4], (3_u32 << 30 | 1023).to_le_bytes());
        assert_eq!(
            to[4..],
            (3_u32 << 30 | 1023 << 20 | 2 << 10 | 1).to_le_bytes()
        );
    }
}
