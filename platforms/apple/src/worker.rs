use byo::{Command, emitter::Emitter};
use byo_runtime::Frames;
use std::{
    fs::File,
    io::{Read, Write},
    path::{Path, PathBuf},
};

include!(concat!(env!("CARGO_MANIFEST_DIR"), "/portable.rs"));

// The embedded adapters publish durable settings separately from their
// crash-recovery drafts. Use the same files as their desktop counterparts.
fn settings_path(name: &str) -> Option<PathBuf> {
    let file = match name {
        "calculator" => "byo-os/calculator/calculator.txt",
        "character-map" => "byo-os/characters/used.txt",
        _ => return None,
    };
    if std::env::var_os("TEST_HOME").is_some()
        || (std::env::var_os("XDG_DATA_HOME").is_none()
            && [
                "BYO_WINDOWS_TEST",
                "BYO_DOCUMENT_TEST",
                "BYO_SIMULATOR_TEST",
            ]
            .iter()
            .any(|key| std::env::var_os(key).is_some()))
    {
        return None;
    }
    Some(byo_kit::folders::data().join(file))
}

fn save_settings(commands: &mut Vec<Command>, path: &Path) {
    commands.retain(|command| {
        if let Command::Upsert { kind, id, props } = command
            && kind == "state"
            && id == "settings"
            && let Some(text) = byo_kit::props::get(props, "text")
        {
            if let Err(error) = byo_kit::files::store(path, text) {
                eprintln!("Could not save {}: {error}", path.display());
            }
            return false;
        }
        true
    });
}

fn drive(
    settings: Option<&Path>,
    mut input: File,
    mut output: File,
    initial: Vec<Command>,
    mut update: impl FnMut(Command) -> Vec<Command>,
) {
    let mut publish = |mut commands: Vec<Command>| {
        if let Some(path) = settings {
            save_settings(&mut commands, path);
        }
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
    saved: *const std::ffi::c_char,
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
    let saved = unsafe { std::ffi::CStr::from_ptr(saved) }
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
        if name == "camera" {
            byo_cameras::source::install(|| Box::new(crate::camera::Capture));
        }
        let mut settings = settings_path(name);
        let stored = match settings.as_ref().map(std::fs::read_to_string) {
            Some(Ok(data)) => Some(data),
            Some(Err(error)) if error.kind() != std::io::ErrorKind::NotFound => {
                eprintln!("Could not load {name} settings: {error}");
                settings = None;
                None
            }
            _ => None,
        };
        macro_rules! run {
            ($app:expr) => {{
                let mut app = $app;
                drive(
                    settings.as_deref(),
                    input,
                    output,
                    app.start(),
                    move |command| app.update(command),
                );
            }};
        }
        match name {
            "calculator" => {
                let mut fields = saved.splitn(3, '\n');
                let style =
                    byo_calculator::format::Style::of_place(fields.next().unwrap_or_default());
                let draft = fields.next().unwrap_or_default();
                let mut app = byo_calculator::app::Embedded::new(
                    stored.unwrap_or_else(|| fields.next().unwrap_or_default().to_owned()),
                    style,
                );
                app.restore_draft(draft);
                run!(app);
            }
            "character-map" => run!(characters::App::new(stored.as_deref().unwrap_or(saved))),
            "tally" => run!(tally::Tally::default()),
            "trails" => run!(trails::App),
            "gallery" => run!(gallery::App::default()),
            "filepad" => run!(filepad::App::default()),
            _ => {
                include!(concat!(env!("CARGO_MANIFEST_DIR"), "/registry.rs"));
            }
        }
        true
    })
    .unwrap_or(false)
}
