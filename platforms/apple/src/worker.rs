use byo::{Command, emitter::Emitter};
use byo_runtime::Frames;
use std::{
    fs::File,
    io::{Read, Write},
};

include!(concat!(env!("CARGO_MANIFEST_DIR"), "/portable.rs"));

fn drive(
    mut input: File,
    mut output: File,
    initial: Vec<Command>,
    mut update: impl FnMut(Command) -> Vec<Command>,
) {
    let mut publish = |commands: Vec<Command>| {
        if !commands.is_empty() {
            Emitter::new(&mut output).frame(|e| e.commands(&commands))?;
            output.flush()?;
        }
        Ok::<_, std::io::Error>(())
    };
    if publish(initial).is_err() {
        return;
    }
    let mut frames = Frames::default();
    let mut buf = [0; 65536];
    while let Ok(n) = input.read(&mut buf) {
        if n == 0 {
            break;
        }
        let mut events = Vec::new();
        frames.feed(&buf[..n], |frame| {
            if let Ok(commands) = frame {
                events.extend(commands)
            }
        });
        for event in events {
            if publish(update(event)).is_err() {
                return;
            }
        }
    }
}

/// # Safety
/// All strings are borrowed NUL-terminated UTF-8. The worker takes ownership
/// of two distinct duplicated file descriptors, even for an unknown app.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn apple_run(
    app: *const std::ffi::c_char,
    args: *const std::ffi::c_char,
    reader: i32,
    writer: i32,
) -> bool {
    use std::os::fd::FromRawFd;
    let input = unsafe { File::from_raw_fd(reader) };
    let output = unsafe { File::from_raw_fd(writer) };
    let name = unsafe { std::ffi::CStr::from_ptr(app) }
        .to_str()
        .unwrap_or("");
    let raw = unsafe { std::ffi::CStr::from_ptr(args) }.to_bytes();
    let Ok(mut arguments) = serde_json::from_slice::<Vec<String>>(raw) else {
        return false;
    };
    arguments.insert(0, name.to_owned());
    std::panic::catch_unwind(|| {
        #[cfg(target_os = "ios")]
        byo_capture::sound::install(crate::microphone::open);
        byo_cameras::source::install(|| Box::new(crate::camera::Capture));
        macro_rules! run {
            ($app:expr) => {{
                let mut app = $app;
                drive(input, output, app.start(), move |command| {
                    app.update(command)
                });
            }};
        }
        // build.py writes which names there are.
        include!(concat!(env!("CARGO_MANIFEST_DIR"), "/registry.rs"));
        true
    })
    .unwrap_or(false)
}
