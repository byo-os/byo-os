//! `byo_compositor::engine` for hosts in Swift, C++ and so on. `byo_engine.h` says what everything is for. Hosts that come with
//! Rust of their own use [`Session`], which is the same without C.

mod session;
#[cfg(all(test, unix))]
mod tests;

use std::ffi::{CStr, CString, c_char, c_void};
use std::fs::File;
use std::io::{self, BufWriter, Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

pub use byo_compositor::engine::{Asking, Measured, Options, Widgets};
use tracing::{error, warn};

use session::guarded;
pub use session::{Session, asked, sized};

/// The activities of `android-activity` start this, but nobody uses them. Without it, the system doesn't load the library.
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(_: android_activity::AndroidApp) {}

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
    session: Session,
    /// The last frame, as the host has it
    frame: CString,
    waking: Waking,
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
        if let (Some(measure), Ok(asked)) = (self.0, CString::new(asked(widget))) {
            // SAFETY: The host has given both. It is called on its thread, and what it gets is there until it returns.
            unsafe { measure(self.1, asked.as_ptr(), &raw mut measured) };
        }
        let size = [measured.width, measured.height];
        let min_width = (measured.min_width >= 0.0).then_some(measured.min_width);
        sized(size, min_width, measured.insets)
    }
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
    let session = Session::new(Options {
        input,
        output,
        wake: Box::new(move || other.wake()),
        types: types.map(str::to_owned).collect(),
        widgets: Box::new(Sizes(options.measure, options.data)),
        font: font.map(str::to_owned),
        assets: assets.map(PathBuf::from),
    });
    Ok(ByoEngine {
        session,
        frame: CString::default(),
        waking,
    })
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
    let (engine, text) = unsafe { (engine.as_mut(), text_of(json)) };
    let Some(engine) = engine else {
        return false;
    };
    match text.and_then(|t| t.ok_or_else(|| "there is none".into())) {
        Ok(text) => engine.session.input(text),
        Err(e) => {
            warn!("input isn't understood: {e}");
            false
        }
    }
}

/// # Safety
/// `engine` is null or an engine.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn byo_engine_update(engine: *mut ByoEngine) -> *const c_char {
    // SAFETY: See above.
    let Some(engine) = (unsafe { engine.as_mut() }) else {
        return std::ptr::null();
    };
    // JSON has no zeros in it.
    let frame = engine.session.update().and_then(|f| CString::new(f).ok());
    let Some(frame) = frame else {
        return std::ptr::null();
    };
    engine.frame = frame;
    engine.frame.as_ptr()
}

/// # Safety
/// `engine` is null or an engine.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn byo_engine_next(engine: *const ByoEngine) -> i64 {
    // SAFETY: See above.
    unsafe { engine.as_ref() }.map_or(-1, |e| e.session.next())
}

/// # Safety
/// `engine` is null or an engine.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn byo_engine_is_over(engine: *const ByoEngine) -> bool {
    // SAFETY: See above.
    unsafe { engine.as_ref() }.is_none_or(|e| e.session.is_over())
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
    let found = unsafe { engine.as_ref() }.and_then(|e| e.session.image(id));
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
        engine.session.free_image(id);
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
    let found = unsafe { engine.as_ref() }.and_then(|e| e.session.font(id));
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
        engine.session.free_font(id);
    }
}
