//! The host for macOS and iOS. Nearly all of it is in Swift, and this only starts it. See `README.md`.
#![cfg(any(target_os = "macos", target_os = "ios"))]

// What Swift calls. Without this, nobody would link it.
use byo_engine as _;

unsafe extern "C" {
    /// In `App.swift`: open windows until it is over. It has to be on the main thread, and gets file descriptors that are for
    /// the engine, or -1 for stdin and stdout. On iOS, it never returns.
    safe fn byo_host_run(input: isize, output: isize) -> i32;
}

/// Talk to whoever has started us.
#[cfg(target_os = "macos")]
pub fn on_stdio() -> i32 {
    byo_host_run(-1, -1)
}

/// The whole app in one process, as iOS lets nobody start others: the orchestrator and `programs` are threads, and the
/// main one has the windows. Returns only if it can't start.
#[cfg(target_os = "ios")]
pub fn run(
    session: &str,
    programs: &'static [(&'static str, byo::pipes::Program)],
    look: &str,
) -> i32 {
    match one::start(session, programs, look) {
        Ok((input, output)) => byo_host_run(input, output),
        Err(e) => {
            eprintln!("byo-apple: {e}");
            1
        }
    }
}

#[cfg(target_os = "ios")]
mod one {
    use std::env::{current_exe, set_var, var_os};
    use std::fs::File;
    use std::os::fd::{IntoRawFd, OwnedFd};
    use std::path::PathBuf;
    use std::{io, process, thread};

    use byo::pipes::Program;
    use byo_orchestrator::{config::Config, threads};

    /// Where everything is in the bundle of an app, and where it may write to
    fn say_where(look: &str) -> io::Result<()> {
        let share = current_exe()?.with_file_name("share");
        let home = var_os("HOME").map(PathBuf::from);
        let library = home.unwrap_or_default().join("Library");
        let own = library.join("Application Support");
        // SAFETY: There are no other threads yet.
        unsafe {
            set_var("BYO_LOOK", look);
            set_var("BYO_DEVICE", "auto");
            set_var("BYO_ASSETS", share.join("byo-os/assets"));
            set_var("XDG_DATA_DIRS", share);
            set_var("XDG_CONFIG_HOME", own.join("config"));
            set_var("XDG_DATA_HOME", own.join("data"));
            set_var("XDG_STATE_HOME", own.join("state"));
            set_var("XDG_CACHE_HOME", library.join("Caches"));
        }
        Ok(())
    }

    /// The system allows 256 open files, which is for a program, and not for all of them in one.
    fn allow_more_files() {
        let mut limit = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        // SAFETY: Both only use the struct while they run.
        unsafe {
            if libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) != 0 {
                return;
            }
            limit.rlim_cur = limit.rlim_max.min(10240);
            if libc::setrlimit(libc::RLIMIT_NOFILE, &limit) != 0 {
                eprintln!("byo-apple: {}", io::Error::last_os_error());
            }
        }
    }

    /// Returns what the engine reads and writes.
    pub fn start(
        session: &str,
        programs: &'static [(&'static str, Program)],
        look: &str,
    ) -> Result<(isize, isize), String> {
        let mut config = Config::parse(session).map_err(|e| e.to_string())?;
        config.pass_arguments(std::env::args().skip(1).collect());
        say_where(look).map_err(|e| e.to_string())?;
        allow_more_files();
        let (input, to_engine) = io::pipe().map_err(|e| e.to_string())?;
        let (from_engine, output) = io::pipe().map_err(|e| e.to_string())?;
        let from_engine = File::from(OwnedFd::from(from_engine));
        let to_engine = File::from(OwnedFd::from(to_engine));
        let run = move || {
            let code = threads::run(config, programs, from_engine, to_engine);
            process::exit(code.unwrap_or_else(|e| {
                eprintln!("byo-apple: {e}");
                1
            }))
        };
        let thread = thread::Builder::new().name("orchestrator".into());
        // As much as a main thread has
        thread
            .stack_size(8 << 20)
            .spawn(run)
            .map_err(|e| e.to_string())?;
        Ok((input.into_raw_fd() as isize, output.into_raw_fd() as isize))
    }
}
