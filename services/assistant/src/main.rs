//! What works with language models: the sessions of agents, which `byo-agents` shows, and writing tools for the
//! text that someone has selected. Agents also get tools for this computer from here. See `ASSISTANT.md`.

mod agent;
mod engines;
mod local;
mod panel;
mod prompts;
mod provider;
mod sessions;
mod tools;
mod web;
mod writing;

use std::io;
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use byo::{ByteStr, Command};
use byo_acp::engine::Happening;
use byo_acp::news;
use byo_acp::store::Store;
use byo_kit::out::{SharedOut, val};
use byo_kit::props::get;

use provider::{Job, Progress};
use sessions::Sessions;
use tools::{Doing, ToMain, Tools, host};
use web::Curl;
use writing::Writing;

/// How often something is drawn, or told to the app, while there is something new all the time
const FRAME: Duration = Duration::from_millis(50);

enum Input {
    Commands(Vec<Command>),
    Happening(Happening),
    /// What comes from a job with that number
    Progress(u64, Progress),
    /// Something that a tool of an agent needs
    Do(Doing),
    End,
}

struct Assistant {
    out: SharedOut,
    sessions: Sessions,
    writing: Writing,
    tools: Tools,
    is_ending: bool,
}

/// Have a thread do it.
fn start(sender: &Sender<Input>, job: Job) {
    let sender = sender.clone();
    std::thread::spawn(move || {
        let mut tell = |progress| {
            if sender.send(Input::Progress(job.number, progress)).is_err() {
                job.stop.stop();
            }
        };
        provider::run(&job, &Curl, &mut tell);
    });
}

fn local(id: &str) -> &str {
    id.rsplit(':').next().unwrap_or(id)
}

impl Assistant {
    fn input(&mut self, input: Input) {
        match input {
            Input::Commands(commands) => {
                self.tools.observed(&commands);
                commands.into_iter().for_each(|c| self.command(c));
            }
            Input::Do(doing) => doing(&mut self.sessions.engine, &mut self.tools),
            Input::Happening(what) => self.sessions.hear(what),
            Input::Progress(job, progress) => self.writing.hear(job, progress),
            Input::End => self.is_ending = true,
        }
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let target = targets.first().map(ByteStr::as_ref).unwrap_or_default();
                let kind = kind.as_str();
                match local(target) {
                    news::OBJECT => self.sessions.request(kind, seq, &props),
                    _ if kind == "paste" => {
                        let wanted = get(&props, "type").unwrap_or("*/*");
                        self.writing.paste(seq, target, wanted);
                    }
                    writing::OBJECT => {
                        // Someone may have added one since then.
                        self.writing.agents = self.sessions.agents().to_vec();
                        self.writing.request(kind, seq, &props);
                    }
                    _ => {
                        let error = [val("error", "unhandled")];
                        self.out.batch(|em| em.response(kind, seq, &error));
                    }
                }
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let (kind, id) = (kind.as_str(), local(&id));
                let is_handled = match kind {
                    // Whether this still runs
                    "ping" => true,
                    _ => {
                        let engine = &mut self.sessions.engine;
                        let found = self.tools.event(kind, id, &props, engine);
                        let found = found.or_else(|| self.sessions.event(kind, id, &props));
                        let found = found.or_else(|| self.writing.event(kind, id, &props));
                        found.unwrap_or(false)
                    }
                };
                let answer = [val("handled", is_handled.to_string())];
                self.out.batch(|em| em.ack(kind, seq, &answer));
            }
            Command::Response { seq, props, .. } if self.tools.answered(seq, &props) => {}
            Command::Response {
                kind, seq, props, ..
            } if kind.as_str() == "measure" => self.writing.measured(seq, &props),
            Command::Response {
                kind, seq, props, ..
            } if kind.as_str() == "screenshot" => self.writing.picture_came(seq, &props),
            Command::Message {
                kind,
                target,
                props,
                ..
            } if local(&target) == writing::OBJECT && kind.as_str() == "stop" => {
                match get(&props, "for") {
                    Some("describe") => self.writing.end_description("cancelled"),
                    Some(to) => self.writing.stop_translation(to),
                    None => self.writing.stop(get(&props, "seat").unwrap_or_default()),
                }
            }
            Command::Upsert { kind, id, props } if kind == "app" => {
                self.sessions.app(&id, get(&props, "app-id"));
            }
            Command::Destroy { kind, id } if kind == "app" => self.sessions.app(&id, None),
            Command::Upsert { kind, id, props } if kind == "clipboard" => {
                self.writing.clipboard(&id, &props);
            }
            _ => {}
        }
    }

    /// What has to be done after something has happened
    fn tick(&mut self) {
        if let Some(blocked) = self.sessions.take_blocked() {
            self.tools.set_blocked(&blocked);
        }
        self.tools.tick(&mut self.sessions.engine);
        self.sessions.tick();
        self.writing.draw();
    }
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(server) = host::asked_for(&args) {
        // An agent has started this for its tools.
        if let Err(e) = host::bridge(server) {
            tracing::error!("there are no tools: {e}");
            std::process::exit(1);
        }
        return;
    }
    let (sender, inputs) = mpsc::channel();
    let client = std::env::var("BYO_CLIENT").unwrap_or_else(|_| "assistant".into());
    let out = SharedOut::new(io::stdout());
    let happens = sender.clone();
    let tell = Arc::new(move |what| happens.send(Input::Happening(what)).is_ok());
    let jobs = sender.clone();
    let does = sender.clone();
    let to_main: ToMain = Arc::new(move |doing| does.send(Input::Do(doing)).is_ok());
    let begin = Box::new(move |job| start(&jobs, job));
    let mut assistant = Assistant {
        sessions: Sessions::new(out.clone(), tell, Store::folder()),
        writing: Writing::new(out.clone(), client, begin),
        tools: Tools::new(out.clone(), to_main.clone()),
        out,
        is_ending: false,
    };
    let servers = host::listen(to_main)
        .inspect_err(|e| tracing::warn!("agents can't have tools: {e}"))
        .ok();
    let socket = servers.as_ref().map(|s| s.socket.clone());
    assistant.sessions.set_servers(servers);
    assistant.sessions.begin();
    assistant.writing.agents = assistant.sessions.agents().to_vec();
    assistant.writing.begin();
    std::thread::spawn(move || {
        byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
        let _ = sender.send(Input::End);
    });
    let mut last = Instant::now();
    // Something has happened since the last time.
    let mut is_new = true;
    while !assistant.is_ending {
        let wait = match is_new {
            true => FRAME.saturating_sub(last.elapsed()),
            false => assistant.sessions.wait(),
        };
        match inputs.recv_timeout(wait) {
            Ok(input) => {
                assistant.input(input);
                // Everything that has come by now, so that it is told only once
                for input in inputs.try_iter().take(500) {
                    assistant.input(input);
                }
                is_new = true;
            }
            Err(RecvTimeoutError::Timeout) => is_new = true,
            Err(RecvTimeoutError::Disconnected) => break,
        }
        if is_new && last.elapsed() >= FRAME {
            assistant.tick();
            last = Instant::now();
            is_new = false;
        }
    }
    if let Some(socket) = socket {
        host::forget(&socket);
    }
    assistant.tools.end();
    assistant.writing.end();
    assistant.sessions.end();
}
