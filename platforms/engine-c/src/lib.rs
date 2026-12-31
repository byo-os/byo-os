//! `byo_compositor::engine` for hosts in Swift, C++ and so on. `byo_engine.h` says what everything is for.

#[cfg(all(test, unix))]
mod tests;

use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_void};
use std::fs::File;
use std::io::{self, BufWriter, Read, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use byo_compositor::engine::{
    Asking, Engine, Font, FontId, ImageId, Input, Measured, Options, Picture, Widgets,
};
use serde_json::json;
use tracing::{error, warn};

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ByoMeasured {
    pub width: f32,
    pub height: f32,
    pub min_width: f32,
    pub insets: [f32; 4],
}

pub type Wake = unsafe extern "C" fn(*mut c_void);
pub type Measure = unsafe extern "C" fn(*mut c_void, *const c_char, *mut ByoMeasured);

#[repr(C)]
pub struct ByoOptions {
    pub input: isize,
    pub output: isize,
    pub data: *mut c_void,
    pub wake: Option<Wake>,
    pub measure: Option<Measure>,
    pub types: *const c_char,
    pub assets: *const c_char,
    pub font: *const c_char,
}

#[repr(C)]
pub struct ByoPicture {
    pub width: u32,
    pub height: u32,
    pub pixels: *const u8,
    pub size: usize,
}

#[repr(C)]
pub struct ByoFont {
    pub bytes: *const u8,
    pub size: usize,
}

pub struct ByoEngine {
    engine: Engine,
    /// The last frame, as the host has it
    frame: CString,
    images: HashMap<ImageId, Picture>,
    /// Those that go with the next update
    unused: Vec<ImageId>,
    fonts: HashMap<FontId, Font>,
    waking: Waking,
    /// After a panic, nobody knows what state it is in.
    is_broken: bool,
}

/// Whom to wake. Nobody any more once the engine is freed, as threads of it can still be there.
#[derive(Clone)]
struct Waking(Arc<Mutex<Option<Target>>>);

struct Target(Wake, *mut c_void);

// SAFETY: The header says that `wake` is called from other threads.
unsafe impl Send for Target {}

impl Waking {
    fn wake(&self) {
        // While it is locked, the engine isn't freed.
        let target = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(Target(wake, data)) = &*target {
            // SAFETY: The host has given both, and they are there until it frees the engine.
            unsafe { wake(*data) };
        }
    }

    fn stop(&self) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take();
    }
}

struct Sizes(Option<Measure>, *mut c_void);

impl Widgets for Sizes {
    fn measure(&mut self, widget: &Asking) -> Measured {
        let mut measured = ByoMeasured {
            width: 0.0,
            height: 0.0,
            min_width: -1.0,
            insets: [0.0; 4],
        };
        let mut props = widget.props.0.clone();
        props.remove("widget");
        let node = widget.entity.to_bits();
        let asked = json!({ "node": node, "name": widget.name, "props": props });
        if let (Some(measure), Ok(asked)) = (self.0, CString::new(asked.to_string())) {
            // SAFETY: The host has given both. It is called on its thread, and what it gets is there until it returns.
            unsafe { measure(self.1, asked.as_ptr(), &raw mut measured) };
        }
        let length = |v: f32| if v.is_finite() { v.max(0.0) } else { 0.0 };
        Measured {
            width: length(measured.width),
            height: length(measured.height),
            min_width: (measured.min_width >= 0.0).then(|| length(measured.min_width)),
            insets: measured.insets.map(length),
        }
    }
}

/// Run something that must not panic into the host.
fn guarded<T>(what: &str, or: T, run: impl FnOnce() -> T) -> T {
    catch_unwind(AssertUnwindSafe(run)).unwrap_or_else(|_| {
        // Whoever panics has said why already.
        error!("{what} has failed");
        or
    })
}

/// # Safety
/// `text` is null, or ends with a zero.
unsafe fn text_of<'a>(text: *const c_char) -> Result<Option<&'a str>, String> {
    if text.is_null() {
        return Ok(None);
    }
    // SAFETY: See above.
    let text = unsafe { CStr::from_ptr(text) };
    text.to_str()
        .map(Some)
        .map_err(|e| format!("not UTF-8: {e}"))
}

/// The end of a pipe that is ours from now on, or `None` below zero
///
/// # Safety
/// It is open, and nobody else closes it.
#[cfg(unix)]
unsafe fn file_of(end: isize) -> Result<Option<File>, String> {
    use std::os::fd::FromRawFd;
    if end < 0 {
        return Ok(None);
    }
    let end = i32::try_from(end).map_err(|_| format!("{end} is no file descriptor"))?;
    // SAFETY: See above.
    Ok(Some(unsafe { File::from_raw_fd(end) }))
}

/// See above.
///
/// # Safety
/// See above.
#[cfg(windows)]
unsafe fn file_of(end: isize) -> Result<Option<File>, String> {
    use std::os::windows::io::FromRawHandle;
    // SAFETY: See above.
    Ok((end >= 0).then(|| unsafe { File::from_raw_handle(end as *mut c_void) }))
}

/// # Safety
/// `options` are as the header says.
unsafe fn open(options: &ByoOptions) -> Result<ByoEngine, String> {
    // SAFETY: They are texts or null, and ends of pipes are given to us.
    let (types, assets, font, input, output) = unsafe {
        (
            text_of(options.types).map_err(|e| format!("types: {e}"))?,
            text_of(options.assets).map_err(|e| format!("assets: {e}"))?,
            text_of(options.font).map_err(|e| format!("font: {e}"))?,
            file_of(options.input)?,
            file_of(options.output)?,
        )
    };
    let input: Box<dyn Read + Send> = match input {
        Some(file) => Box::new(file),
        None => Box::new(io::stdin()),
    };
    // Every message ends with a flush.
    let output: Box<dyn Write + Send> = match output {
        Some(file) => Box::new(BufWriter::new(file)),
        None => Box::new(BufWriter::new(io::stdout())),
    };
    let target = options.wake.map(|wake| Target(wake, options.data));
    let waking = Waking(Arc::new(Mutex::new(target)));
    let other = waking.clone();
    let types = types.unwrap_or_default().split_whitespace();
    let engine = Engine::new(Options {
        input,
        output,
        wake: Box::new(move || other.wake()),
        types: types.map(str::to_owned).collect(),
        widgets: Box::new(Sizes(options.measure, options.data)),
        font: font.map(str::to_owned),
        assets: assets.map(PathBuf::from),
    });
    Ok(ByoEngine {
        engine,
        frame: CString::default(),
        images: HashMap::new(),
        unused: Vec::new(),
        fonts: HashMap::new(),
        waking,
        is_broken: false,
    })
}

impl ByoEngine {
    fn update(&mut self) -> Result<(), String> {
        for id in self.unused.drain(..) {
            self.images.remove(&id);
        }
        let frame = self.engine.update();
        let text = serde_json::to_string(&frame).map_err(|e| e.to_string())?;
        // JSON has no zeros in it.
        self.frame = CString::new(text).map_err(|e| e.to_string())?;
        self.images.extend(frame.images);
        self.unused = frame.unused;
        self.fonts.extend(frame.fonts);
        Ok(())
    }
}

/// # Safety
/// `options` is null or as `byo_engine.h` says.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn byo_engine_new(options: *const ByoOptions) -> *mut ByoEngine {
    // stdout is the protocol. If the host has logs of its own, they stay.
    let _ = tracing_subscriber::fmt().with_writer(io::stderr).try_init();
    guarded("starting the engine", std::ptr::null_mut(), || {
        // SAFETY: It is null or there.
        let Some(options) = (unsafe { options.as_ref() }) else {
            error!("the engine needs options");
            return std::ptr::null_mut();
        };
        // SAFETY: See above.
        match unsafe { open(options) } {
            Ok(engine) => Box::into_raw(Box::new(engine)),
            Err(e) => {
                error!("the engine can't start: {e}");
                std::ptr::null_mut()
            }
        }
    })
}

/// # Safety
/// `engine` is null, or from `byo_engine_new` and not freed yet.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn byo_engine_free(engine: *mut ByoEngine) {
    if engine.is_null() {
        return;
    }
    guarded("ending the engine", (), || {
        // SAFETY: See above.
        let engine = unsafe { Box::from_raw(engine) };
        engine.waking.stop();
    });
}

/// # Safety
/// `engine` is null or an engine, and `json` is null or a text.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn byo_engine_input(engine: *mut ByoEngine, json: *const c_char) -> bool {
    // SAFETY: See above.
    let Some(engine) = (unsafe { engine.as_mut() }).filter(|e| !e.is_broken) else {
        return false;
    };
    let done = guarded("input", None, || {
        // SAFETY: See above.
        let text = unsafe { text_of(json) };
        let text = text.and_then(|t| t.ok_or_else(|| "there is none".into()));
        let input = text.and_then(|t| serde_json::from_str::<Input>(t).map_err(|e| e.to_string()));
        match input {
            Ok(input) => engine.engine.input(input),
            Err(e) => {
                warn!("input isn't understood: {e}");
                return Some(false);
            }
        }
        Some(true)
    });
    engine.is_broken |= done.is_none();
    done.unwrap_or(false)
}

/// # Safety
/// `engine` is null or an engine.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn byo_engine_update(engine: *mut ByoEngine) -> *const c_char {
    // SAFETY: See above.
    let Some(engine) = (unsafe { engine.as_mut() }).filter(|e| !e.is_broken) else {
        return std::ptr::null();
    };
    let done = guarded("an update", Err("panicked".to_owned()), || engine.update());
    if let Err(e) = done {
        error!("the engine is broken: {e}");
        engine.is_broken = true;
        return std::ptr::null();
    }
    engine.frame.as_ptr()
}

/// # Safety
/// `engine` is null or an engine.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn byo_engine_next(engine: *const ByoEngine) -> i64 {
    // SAFETY: See above.
    let Some(engine) = (unsafe { engine.as_ref() }).filter(|e| !e.is_broken) else {
        return -1;
    };
    guarded("asking for the next update", -1, || {
        let Some(next) = engine.engine.next() else {
            return -1;
        };
        let left = next.saturating_duration_since(Instant::now());
        // Not a bit too early
        i64::try_from(left.as_micros().div_ceil(1000)).unwrap_or(i64::MAX)
    })
}

/// # Safety
/// `engine` is null or an engine.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn byo_engine_is_over(engine: *const ByoEngine) -> bool {
    // SAFETY: See above.
    let Some(engine) = (unsafe { engine.as_ref() }) else {
        return true;
    };
    engine.is_broken || guarded("asking for the end", true, || engine.engine.is_over())
}

/// # Safety
/// `engine` is null or an engine, and `picture` is null or can be written to.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn byo_engine_image(
    engine: *const ByoEngine,
    id: u64,
    picture: *mut ByoPicture,
) -> bool {
    // SAFETY: See above.
    let found = unsafe { engine.as_ref() }.and_then(|e| e.images.get(&id));
    let Some(found) = found.filter(|_| !picture.is_null()) else {
        return false;
    };
    let new = ByoPicture {
        width: found.width,
        height: found.height,
        pixels: found.pixels.as_ptr(),
        size: found.pixels.len(),
    };
    // SAFETY: It isn't null.
    unsafe { picture.write(new) };
    true
}

/// # Safety
/// `engine` is null or an engine.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn byo_engine_free_image(engine: *mut ByoEngine, id: u64) {
    // SAFETY: See above.
    if let Some(engine) = unsafe { engine.as_mut() } {
        engine.images.remove(&id);
    }
}

/// # Safety
/// `engine` is null or an engine, and `font` is null or can be written to.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn byo_engine_font(
    engine: *const ByoEngine,
    id: u64,
    font: *mut ByoFont,
) -> bool {
    // SAFETY: See above.
    let found = unsafe { engine.as_ref() }.and_then(|e| e.fonts.get(&id));
    let Some(found) = found.filter(|_| !font.is_null()) else {
        return false;
    };
    let bytes = (*found.data).as_ref();
    let new = ByoFont {
        bytes: bytes.as_ptr(),
        size: bytes.len(),
    };
    // SAFETY: It isn't null.
    unsafe { font.write(new) };
    true
}

/// # Safety
/// `engine` is null or an engine.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn byo_engine_free_font(engine: *mut ByoEngine, id: u64) {
    // SAFETY: See above.
    if let Some(engine) = unsafe { engine.as_mut() } {
        engine.fonts.remove(&id);
    }
}
