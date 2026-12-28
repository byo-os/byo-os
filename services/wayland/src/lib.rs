//! BYO/OS Wayland Daemon
//!
//! Lets Wayland apps run as if they were made for BYO/OS. To them, it is a Wayland
//! compositor. To everyone else, it is an ordinary client that has windows, and draws into
//! them with buffers. See `WAYLAND.md`.

#![cfg(target_os = "linux")]

mod activation;
mod bridge;
mod capture;
mod clipboard;
mod color;
mod color_management;
mod content;
mod controls;
mod dmabuf;
mod drag;
mod foreign;
mod from_x11;
mod handlers;
mod idle;
mod input;
mod input_method;
mod keys;
mod layer;
mod lock;
mod menus;
mod out;
mod outputs;
mod relay;
mod root;
mod sandbox;
mod shm;
mod state;
mod taskbar;
mod text_input;
mod timing;
mod toplevel_drag;
mod turned;
mod x11;
mod xdnd;
mod xsettings;
mod xwayland;

use crate::out::prop;
use std::io::{self, Read};
use std::os::fd::AsFd;
use std::os::unix::process::CommandExt;
use std::process::{self, Stdio};

use byo::Prop;
use byo::parser::parse;
use byo::protocol::{Command, RequestKind, ResponseKind};
use byo::scanner::{Handler, Scanner};
use byo::{ByteStr, byo_write};
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::{EventLoop, Interest, Mode, PostAction};
use smithay::reexports::wayland_server::Display;
use smithay::wayland::socket::ListeningSocketSource;

use out::Out;
use state::{State, local};

/// The name of the socket, unless another one is given.
const SOCKET: &str = "byo-0";

impl State {
    /// Whether one of our own objects comes back, because we observe that type.
    pub fn is_own(&self, id: &str) -> bool {
        id.split_once(':')
            .is_some_and(|(client, _)| client == self.client)
    }

    fn command(&mut self, command: Command) {
        if self.outputs.read(&command) {
            self.colors.follow(&self.display, self.outputs.light());
            return;
        }
        if let Command::Upsert { kind, id, .. }
        | Command::Patch { kind, id, .. }
        | Command::Destroy { kind, id, .. } = &command
            && &**kind == "reserve"
        {
            if !self.is_own(id) {
                self.outputs.read_panel(command);
            }
            return;
        }
        match command {
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                if self.is_input_method(local(&id)) {
                    return self.input_method_event(&kind, seq, local(&id), &props);
                }
                let answer = match kind.as_str() {
                    "ping" => true.into(),
                    _ => self.event(&kind, &id, &props),
                };
                let handled = if answer.handled { "true" } else { "false" };
                let kind = kind.as_str();
                self.out.batch(|em| match (answer.capture, answer.action) {
                    (true, _) => byo_write!(em, !ack {kind} {seq} handled={handled} capture=true),
                    (_, Some(action)) => {
                        byo_write!(em, !ack {kind} {seq} handled={handled} action={action})
                    }
                    _ => byo_write!(em, !ack {kind} {seq} handled={handled}),
                });
            }
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let target = targets.first().map(ByteStr::as_ref).unwrap_or_default();
                if kind.as_str() == "paste" {
                    return self.paste(seq, local(target), &props);
                }
                let answer = match &kind {
                    RequestKind::Other(kind) if kind == "text-context" => {
                        self.text_context(local(target), &props)
                    }
                    _ => vec![byo::Prop::val("error", "unhandled")],
                };
                let kind = kind.as_str();
                self.out.batch(|em| em.response(kind, seq, &answer));
            }
            Command::Response {
                kind: ResponseKind::Other(kind),
                seq,
                props,
                ..
            } if kind == "frame" => self.frame_done(seq, &props),
            Command::Response {
                kind: ResponseKind::Other(kind),
                props,
                ..
            } if kind == "buffer-formats" => self.formats_known(&props),
            Command::Response {
                kind: ResponseKind::Other(kind),
                seq,
                props,
                ..
            } if kind == "paste" => self.pasted(seq, &props),
            Command::Response {
                kind: ResponseKind::Other(kind),
                seq,
                props,
                ..
            } if kind == "screenshot" => self.captured(seq, &props),
            Command::Response {
                kind: ResponseKind::Other(kind),
                seq,
                props,
                ..
            } if kind == "text-context" || kind == "measure" => {
                let kind = if kind == "measure" {
                    "measure"
                } else {
                    "text-context"
                };
                self.input_method_answer(kind, seq, &props);
            }
            Command::Response {
                kind: ResponseKind::Other(kind),
                seq,
                props,
                ..
            } if kind == "idle" || kind == "active" => {
                let kind = if kind == "idle" { "idle" } else { "active" };
                self.idle_changed(kind, seq, &props);
            }
            Command::Upsert { kind, id, props } if kind == "clipboard" && !self.is_own(&id) => {
                self.offered_by_other(&id, &props);
            }
            Command::Upsert { kind, props, .. } | Command::Patch { kind, props, .. }
                if kind == "key-bindings" && prop(&props, "style").is_some() =>
            {
                self.has_mac_keys = prop(&props, "style") == Some("mac");
            }
            Command::Upsert { kind, props, .. }
                if matches!(kind.as_ref(), "toolkit-theme" | "appearance") =>
            {
                self.xsettings.read(&kind, &props);
                self.scale_x11();
            }
            Command::Upsert { kind, props, .. } if kind == "display" => self.set_display(&props),
            Command::Upsert { kind, id, .. } if kind == "menu-bar" => {
                self.menu_bars.change(&id, true);
            }
            Command::Destroy { kind, id } if kind == "menu-bar" => {
                self.menu_bars.change(&id, false);
            }
            Command::Destroy { kind, id } if kind == "clipboard" => {
                self.withdrawn_by_other(&id);
            }
            Command::Message {
                kind,
                target,
                props,
                ..
            } => match kind.as_str() {
                "release" => self.release(&target, &props),
                "dropped" => self.taken_by_other(local(&target), &props),
                _ => {}
            },
            _ => {}
        }
    }
}

impl State {
    /// Clients can come now.
    pub fn listen(&mut self) {
        let Some(socket) = self.listener.take() else {
            return;
        };
        tracing::info!("listening on {:?}", socket.socket_name());
        let result = self
            .handle
            .insert_source(sandbox::Patient(socket), |stream, _, state| {
                state.add_client(stream, false);
            });
        if let Err(e) = result {
            tracing::error!("nobody can connect: {e}");
        }
        self.start_xwayland();
    }

    /// Start the program from the command line, once apps can connect.
    pub fn start_program(&mut self) {
        self.tell_orchestrator();
        self.tell_dbus();
        let program = std::mem::take(&mut self.program);
        let Some((name, args)) = program.split_first() else {
            return;
        };
        let mut command = process::Command::new(name);
        command
            .args(args)
            .env("ELECTRON_OZONE_PLATFORM_HINT", "auto")
            // Otherwise what it prints would be commands of ours.
            .stdin(Stdio::null())
            .stdout(io::stderr());
        self.set_environment(&mut command);
        if let Some(limit) = self.file_limit {
            // Some programs can't deal with more.
            // SAFETY: This can be called after a fork.
            unsafe {
                command.pre_exec(move || {
                    libc::setrlimit(libc::RLIMIT_NOFILE, &limit);
                    Ok(())
                })
            };
        }
        match command.spawn() {
            // Don't leave a zombie.
            Ok(mut child) => drop(std::thread::spawn(move || child.wait())),
            Err(e) => tracing::error!("can't start {name}: {e}"),
        }
    }
}

impl State {
    /// Those that it starts from now on find us, if we may say so.
    fn tell_orchestrator(&mut self) {
        let mut props = vec![
            Prop::val("WAYLAND_DISPLAY", self.socket.clone()),
            Prop::val("XDG_SESSION_TYPE", "wayland"),
            Prop::val("XDG_CURRENT_DESKTOP", "BYO"),
            Prop::val("ELECTRON_OZONE_PLATFORM_HINT", "auto"),
        ];
        let display = self.x11.display();
        props.extend(display.map(|d| Prop::val("DISPLAY", format!(":{d}"))));
        self.out
            .batch(|em| em.upsert("environment", "display", &props));
    }

    /// D-Bus starts programs, too. Only do that if this is the session, and not a window in
    /// that of another desktop.
    fn tell_dbus(&self) {
        if std::env::var_os("BYO_SESSION").is_none() {
            return;
        }
        let names = ["WAYLAND_DISPLAY", "XDG_CURRENT_DESKTOP", "XDG_SESSION_TYPE"];
        let mut command = process::Command::new("dbus-update-activation-environment");
        command.arg("--systemd").args(names);
        self.set_environment(&mut command);
        if self.x11.display().is_some() {
            command.arg("DISPLAY");
        }
        command.stdin(Stdio::null()).stdout(io::stderr());
        match command.spawn() {
            Ok(mut child) => drop(std::thread::spawn(move || child.wait())),
            Err(e) => tracing::warn!("D-Bus doesn't know about us: {e}"),
        }
    }

    /// What programs need to find us.
    fn set_environment(&self, command: &mut process::Command) {
        command
            .env("WAYLAND_DISPLAY", &self.socket)
            .env_remove("WAYLAND_SOCKET")
            .env("XDG_SESSION_TYPE", "wayland")
            .env("XDG_CURRENT_DESKTOP", "BYO");
        match self.x11.display() {
            Some(display) => command.env("DISPLAY", format!(":{display}")),
            None => command.env_remove("DISPLAY"),
        };
    }
}

impl Handler for State {
    fn on_byo(&mut self, payload: &[u8]) {
        let commands = std::str::from_utf8(payload)
            .map_err(|e| e.to_string())
            .and_then(|p| parse(p).map_err(|e| e.to_string()));
        match commands {
            Ok(commands) => {
                commands.into_iter().for_each(|c| self.command(c));
                self.update_outputs();
            }
            Err(e) => tracing::warn!("can't parse: {e}"),
        }
    }
}

/// Every picture of every app is an open file. Returns how many there could be before.
fn allow_many_files() -> io::Result<libc::rlimit> {
    // SAFETY: It gets the right kind of data.
    unsafe {
        let mut limit: libc::rlimit = std::mem::zeroed();
        if libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) != 0 {
            return Err(io::Error::last_os_error());
        }
        let more = libc::rlimit {
            rlim_cur: limit.rlim_max,
            ..limit
        };
        match libc::setrlimit(libc::RLIMIT_NOFILE, &more) {
            0 => Ok(limit),
            _ => Err(io::Error::last_os_error()),
        }
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let program = match args.iter().position(|a| a == "--") {
        Some(at) => args.split_off(at).split_off(1),
        None => Vec::new(),
    };
    let has_primary = !args.iter().any(|a| a == "--no-primary");
    let mut args = args.into_iter().filter(|a| !a.starts_with("--"));
    let socket = args.next().unwrap_or(SOCKET.to_owned());
    let x11_display = args.next().map(|d| d.trim_start_matches(':').parse());
    let mut events: EventLoop<State> = EventLoop::try_new()?;
    let display: Display<State> = Display::new()?;
    let handle = events.handle();
    let client = std::env::var("BYO_CLIENT").unwrap_or_else(|_| "wayland".into());
    let mut state = State::new(
        client,
        Out::new(io::stdout()),
        display.handle(),
        handle.clone(),
        has_primary,
    );

    // The view is only there to know how large the screen is.
    state.out.batch(|em| {
        byo_write!(em,
            #observe clipboard #observe {"menu-bar"} #observe {"key-bindings"} #observe {"toolkit-theme"} #observe {"appearance"}
            #observe {"display"} #observe {"screen"} #observe {"reserve"}
            +view screen class="absolute left-0 top-0 w-full h-full pointer-events-none"
                order="-1000" events="resize"
        )
    });

    state.socket.clone_from(&socket);
    state.listener = Some(ListeningSocketSource::with_name(&socket)?);
    state.x11.display = x11_display.transpose()?;
    state.program = program;
    state.file_limit = allow_many_files()
        .inspect_err(|e| tracing::warn!("can't have more files open: {e}"))
        .ok();
    state.ask_for_formats();

    let source = Generic::new(display, Interest::READ, Mode::Level);
    handle.insert_source(source, |_, display, state| {
        // SAFETY: It isn't dropped.
        let display = unsafe { display.get_mut() };
        display.dispatch_clients(state)?;
        Ok(PostAction::Continue)
    })?;

    let stdin = io::stdin().as_fd().try_clone_to_owned()?;
    let mut scanner = Scanner::new();
    let source = Generic::new(std::fs::File::from(stdin), Interest::READ, Mode::Level);
    handle.insert_source(source, move |_, file, state| {
        let mut buffer = [0; 65536];
        // SAFETY: It isn't closed.
        let count = unsafe { file.get_mut() }.read(&mut buffer)?;
        if count == 0 {
            // The orchestrator is gone.
            process::exit(0);
        }
        scanner.feed(&buffer[..count], state);
        Ok(PostAction::Continue)
    })?;

    events.run(None, &mut state, |state| {
        state.update_repeats();
        state.update_locks();
        state.update_taskbars();
        state.update_x11_sizes();
        state.update_xdnd();
        state.lend_from_x11();
        state.flush_x11();
        state.check_clipboards();
        if let Err(e) = state.display.flush_clients() {
            tracing::warn!("can't write to clients: {e}");
        }
    })?;
    Ok(())
}

pub fn main() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env();
    tracing_subscriber::fmt()
        .with_writer(io::stderr)
        .with_env_filter(filter.unwrap_or_else(|_| "warn,byo_wayland=info".into()))
        .init();
    if let Err(e) = run() {
        tracing::error!("{e}");
        process::exit(1);
    }
}
