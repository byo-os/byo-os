//! Stdin reader thread and stdout emitter for BYO protocol IO.

use bevy::prelude::*;
use bevy::window::RequestRedraw;
use byo::channel::{TrackedReceiver, TrackedSender, tracked_channel};
use byo::emitter::Emitter;
use byo::parser::parse_bytes;
use byo::protocol::PragmaKind;
use byo::scanner::{Handler, Scanner};
use bytes::Bytes;
use std::io::{self, IsTerminal, Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use crate::clipboard::{Feed, Outside};
use crate::events::engine::{Ack, EngineHandle, EngineInput};
use crate::events::seat;
use crate::id_map::IdMap;
use crate::kitty_gfx::store::KittyGfxImageStore;
use crate::locked::Locked;
use crate::render::cover::Cover;
use crate::render::skip::NeedsFrame;
use crate::wake::Waker;

/// A batch of parsed BYO commands received from stdin.
#[derive(Message)]
pub struct ByoBatch(pub Vec<byo::Command>);

/// Ordered stdin event — preserves interleaving from the scanner.
pub enum StdinEvent {
    /// A batch of parsed BYO protocol commands.
    Byo(Vec<byo::Command>),
    /// Passthrough bytes destined for a named TTY entity.
    Tty { target: String, data: Vec<u8> },
    /// Stdin was closed.
    Closed,
    /// Raw kitty graphics payload, tagged with the current passthrough target.
    KittyGfx {
        payload: Vec<u8>,
        tty_target: String,
    },
}

/// Resource wrapping the receiving end of the unified stdin event channel.
#[derive(Resource)]
pub struct StdinEventQueue {
    pub rx: Mutex<TrackedReceiver<StdinEvent>>,
}

/// Buffered TTY/KittyGfx events from `process_stdin_events` that need entity
/// lookups. Processed after `process_commands` creates new entities.
#[derive(Resource, Default)]
pub struct DeferredTtyEvents(pub Vec<TtyEvent>);

/// Something for a tty. These have to stay in order, because text moves the cursor
/// to where an image goes.
pub enum TtyEvent {
    Text { target: String, data: Vec<u8> },
    KittyGfx { target: String, payload: Vec<u8> },
}

/// Where messages go: stdout, or a buffer in tests.
type Output = Box<dyn Write + Send>;

/// Where commands come from, if that isn't stdin
#[derive(Resource)]
pub struct Source(Mutex<Option<Box<dyn Read + Send>>>);

impl Source {
    pub fn new(input: Box<dyn Read + Send>) -> Self {
        Self(Mutex::new(Some(input)))
    }

    fn take(&self) -> Option<Box<dyn Read + Send>> {
        self.0.lock().unwrap().take()
    }
}

/// Resource wrapping a shared stdout emitter for sending BYO commands.
#[derive(Resource, Clone)]
pub struct StdoutEmitter {
    inner: Arc<Mutex<Emitter<Output>>>,
}

impl StdoutEmitter {
    pub fn new() -> Self {
        // Stdout alone would write each line by itself. Every frame ends with a flush.
        let output: Output = Box::new(io::BufWriter::new(io::stdout()));
        Self {
            inner: Arc::new(Mutex::new(Emitter::new(output))),
        }
    }

    /// One for a host that is somewhere else
    pub fn with(output: Output) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Emitter::new(output))),
        }
    }

    /// An emitter that writes to a buffer.
    #[cfg(test)]
    pub fn to_buffer() -> (Self, Arc<Mutex<Vec<u8>>>) {
        struct Buffer(Arc<Mutex<Vec<u8>>>);
        impl Write for Buffer {
            fn write(&mut self, data: &[u8]) -> io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(data);
                Ok(data.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let buffer = Arc::<Mutex<Vec<u8>>>::default();
        let emitter = Emitter::new(Box::new(Buffer(buffer.clone())) as Output);
        let inner = Arc::new(Mutex::new(emitter));
        (Self { inner }, buffer)
    }

    /// Send a framed BYO message via stdout.
    pub fn frame(&self, f: impl FnOnce(&mut Emitter<Output>) -> io::Result<()>) {
        let mut em = self.inner.lock().unwrap();
        exit_if_closed(em.frame(f));
    }

    /// Send a framed kitty graphics response via stdout.
    pub fn kitty_gfx_frame(&self, payload: &[u8]) {
        let mut em = self.inner.lock().unwrap();
        exit_if_closed(em.kitty_gfx_frame(payload));
    }
}

/// Without stdout there is nobody left to work for.
fn exit_if_closed(result: io::Result<()>) {
    if let Err(e) = result {
        error!("can't write to stdout, exiting: {e}");
        std::process::exit(1);
    }
}

/// Answers `!ping`, which asks whether this still runs.
///
/// While no window can be seen, there may be no updates for as long as that lasts, which is
/// fine. What isn't is an update that doesn't end, so only during one the answer waits.
#[derive(Resource, Clone)]
pub struct Pings {
    emitter: StdoutEmitter,
    state: Arc<Mutex<PingState>>,
}

#[derive(Default)]
struct PingState {
    is_updating: bool,
    waiting: Vec<u64>,
}

impl Pings {
    pub fn new(emitter: StdoutEmitter) -> Self {
        let state = Arc::default();
        Self { emitter, state }
    }

    /// Take the pings out of `commands`, and answer them, now or later.
    pub fn take(&self, commands: &mut Vec<byo::Command>) {
        commands.retain(|command| match command {
            byo::Command::Event { kind, seq, .. } if kind.as_str() == "ping" => {
                self.state.lock().unwrap().waiting.push(*seq);
                false
            }
            _ => true,
        });
        self.answer();
    }

    fn set_updating(&self, is_updating: bool) {
        self.state.lock().unwrap().is_updating = is_updating;
        self.answer();
    }

    fn answer(&self) {
        let seqs = {
            let mut state = self.state.lock().unwrap();
            if state.is_updating {
                return;
            }
            std::mem::take(&mut state.waiting)
        };
        for seq in seqs {
            self.emitter
                .frame(|em| byo::byo_write!(em, !ack ping {seq}));
        }
    }

    /// The first system of an update.
    pub fn start_update(pings: Res<Self>) {
        pings.set_updating(true);
    }

    /// The last system of an update.
    pub fn end_update(pings: Res<Self>) {
        pings.set_updating(false);
    }
}

/// Lets answers to events overtake commands that can't make a difference for them.
///
/// Keys wait for the answer to the one before, because that may have moved the focus. If
/// each took a frame, fast typing would lag behind.
#[derive(Resource, Clone)]
pub struct Overtaking {
    engine: EngineHandle,
    /// Batches with commands that can make a difference, which aren't carried out yet.
    pending: Arc<AtomicUsize>,
}

impl Overtaking {
    fn new(engine: EngineHandle) -> Self {
        let pending = Arc::default();
        Self { engine, pending }
    }

    /// Whether the focus, or what gets text, may be another one afterwards.
    fn matters(commands: &[byo::Command]) -> bool {
        commands.iter().any(|command| match command {
            // It only scrolls, and comes with every key that someone types.
            byo::Command::Message { kind, .. } if kind.as_str() == "reveal" => false,
            byo::Command::Message { .. } | byo::Command::Destroy { .. } => true,
            byo::Command::Upsert { props, .. } => props.iter().any(|p| match p {
                byo::Prop::Boolean { key } | byo::Prop::Value { key, .. } => key == "autofocus",
                byo::Prop::Remove { .. } | byo::Prop::Refer { .. } => false,
            }),
            _ => false,
        })
    }

    /// Take the answers out of `commands`, if nothing that matters is before them.
    fn take(&self, commands: &mut Vec<byo::Command>) {
        if Self::matters(commands) {
            self.pending.fetch_add(1, Ordering::SeqCst);
            return;
        }
        if self.is_blocked() {
            return;
        }
        commands.retain(|command| match command {
            // Those are of others, see `screens`.
            byo::Command::Ack { kind, .. } if kind.as_str() == "frame" => true,
            byo::Command::Ack {
                kind, seq, props, ..
            } => {
                let ack = Ack::new(kind.clone(), *seq, props);
                self.engine.send(EngineInput::Ack(ack));
                false
            }
            _ => true,
        });
    }

    pub fn is_blocked(&self) -> bool {
        self.pending.load(Ordering::SeqCst) > 0
    }

    /// Everything that was received before this update has been carried out.
    pub fn catch_up(&self, received: &mut Received) {
        let count = std::mem::take(&mut received.0);
        self.pending.fetch_sub(count, Ordering::SeqCst);
    }
}

/// How many batches that matter were received in this update.
#[derive(Resource, Default)]
pub struct Received(usize);

/// Scanner handler that parses BYO payloads and sends them through a single
/// ordered channel, then wakes the Bevy event loop for immediate processing.
struct StdinHandler {
    tx: TrackedSender<StdinEvent>,
    waker: Waker,
    pings: Pings,
    overtaking: Overtaking,
    /// Who wants to know about clipboards, if there is a system around us that has one.
    clipboards: Option<Feed>,
    /// Current passthrough target. `"/"` = root tty, empty = discard.
    pipe_target: String,
}

impl Handler for StdinHandler {
    fn on_byo(&mut self, payload: &[u8]) {
        trace!("received payload ({} bytes)", payload.len());
        let bytes = Bytes::copy_from_slice(payload);
        match parse_bytes(bytes) {
            Ok(mut commands) => {
                trace!("parsed {} commands", commands.len());
                self.pings.take(&mut commands);
                self.overtaking.take(&mut commands);
                if let Some(clipboards) = &self.clipboards {
                    clipboards.tell(&commands);
                }
                if commands.is_empty() {
                    return;
                }

                // Scan for redirect/unredirect pragmas and update pipe_target.
                for cmd in &commands {
                    if let byo::Command::Pragma(pragma) = cmd {
                        match pragma {
                            PragmaKind::Redirect(target) => {
                                if target.as_ref() == "_" {
                                    self.pipe_target.clear(); // discard
                                } else {
                                    self.pipe_target = target.to_string();
                                }
                                debug!("redirect passthrough to {:?}", self.pipe_target);
                            }
                            PragmaKind::Unredirect => {
                                self.pipe_target = "/".to_string();
                                debug!("unredirect passthrough to root tty");
                            }
                            _ => {}
                        }
                    }
                }

                if self.tx.send(StdinEvent::Byo(commands)).is_ok() {
                    self.waker.wake();
                }
            }
            Err(e) => {
                warn!("parse error: {e}");
            }
        }
    }

    fn on_kitty_gfx(&mut self, payload: &[u8]) {
        trace!("received graphics payload ({} bytes)", payload.len());
        let event = StdinEvent::KittyGfx {
            payload: payload.to_vec(),
            tty_target: self.pipe_target.clone(),
        };
        if self.tx.send(event).is_ok() {
            self.waker.wake();
        }
    }

    fn on_passthrough(&mut self, data: &[u8]) {
        if self.pipe_target.is_empty() {
            return; // discard
        }
        let event = StdinEvent::Tty {
            target: self.pipe_target.clone(),
            data: data.to_vec(),
        };
        if self.tx.send(event).is_ok() {
            self.waker.wake();
        }
    }
}

/// Startup system: spawns the stdin reader thread, creates the stdout
/// emitter, and sends the initial observe subscription.
pub fn setup_io(
    mut commands: Commands,
    waker: Res<Waker>,
    engine: Res<EngineHandle>,
    emitter: Res<StdoutEmitter>,
    outside: Option<Res<Outside>>,
    source: Option<Res<Source>>,
) {
    let source = source.and_then(|s| s.take());
    let clipboards = outside.map(|outside| outside.feed.clone());
    let (tx, rx) = tracked_channel::<StdinEvent>("stdin", 1024, 512);

    let waker = (*waker).clone();

    let emitter = emitter.clone();
    let pings = Pings::new(emitter.clone());
    commands.insert_resource(pings.clone());
    let overtaking = Overtaking::new(engine.clone());
    commands.insert_resource(overtaking.clone());

    // Spawn stdin reader thread
    std::thread::spawn(move || {
        let mut scanner = Scanner::new();
        let mut handler = StdinHandler {
            tx,
            waker,
            pings,
            overtaking,
            clipboards,
            pipe_target: "/".to_string(),
        };
        // The orchestrator is gone. But if stdout is a terminal, someone is trying things out, and wants to see them.
        let stays = source.is_none() && io::stdout().is_terminal();
        let mut input = source.unwrap_or_else(|| Box::new(io::stdin()));
        let mut buf = vec![0u8; 64 * 1024];
        info!("stdin reader started");
        loop {
            match input.read(&mut buf) {
                Ok(0) => {
                    debug!("stdin EOF");
                    if !stays {
                        let _ = handler.tx.send(StdinEvent::Closed);
                        handler.waker.wake();
                    }
                    break;
                }
                Ok(n) => {
                    trace!("read {n} bytes from stdin");
                    scanner.feed(&buf[..n], &mut handler);
                }
                Err(e) => {
                    warn!("stdin read error: {e}");
                    break;
                }
            }
        }
    });

    // Send observe subscription for compositor types (including tty and graphics)
    // and register as handler for measure requests
    emitter.frame(|em| {
        byo::byo_write!(em,
            #observe view,text,layer,window,lock,tty,G
            #observe native,native-window,native-menu,native-dialog,native-item,native-player,native-task
            #observe seat,keyboard,pointer,ime,buffer,drag,appearance,shortcut
            #observe hold,drag-watcher
            #observe font,font-library,skin,palette,key-bindings,display-settings
            #observe virtual-screen,screen-copy,screen-settings,screen-inset
            #observe screen-orientation,orientation-sensor,screen-edge
            #observe zoom,color-filter,key-filter,pointer-filter,key-grab,touch-grab,pointer-watcher
            #handle view?measure,text?measure,layer?measure,window?measure,lock?measure
            #handle view?places,pointer?places
            #handle view?frame,layer?frame,window?frame,lock?frame
            #handle view?buffer-formats,view?screenshot
            #handle view?scroll-to,view?scroll-by
            #handle view?capture,layer?capture
            #handle native?measure,native-window?measure,native?reveal,native?focus,native?blur
            #handle native-window?minimize,native-window?maximize
            #handle native-window?restore,native-window?fullscreen,native-window?move,native-window?resize
            #handle native-window?raise
            #handle hold?carry
            #handle view?reveal,text?reveal,layer?reveal
            #handle view?text-hit,text?text-hit,view?text-move
            #handle view?focus,view?blur,view?text,view?compose
            #handle lock?focus,lock?blur,lock?text,lock?compose
            #handle layer?focus,layer?blur,layer?text,layer?compose
            #handle tty?select,tty?extend,tty?scroll,tty?selection,tty?write
            #handle seat?idle,seat?active
            #handle keyboard?keydown,keyboard?keyup,keyboard?scroll-by,keyboard?typed
            #handle pointer?point,pointer?press,pointer?release,pointer?scroll
            #handle screen?add,screen?remove
            #tap view!scroll
            +seat {seat::SEAT}
            +keyboard {seat::KEYBOARD} seat={seat::SEAT}
            +pointer {seat::POINTER} seat={seat::SEAT}
        )
    });

    commands.insert_resource(StdinEventQueue { rx: Mutex::new(rx) });
}

/// PreUpdate system: drains the unified stdin event queue.
///
/// BYO commands are written as [`ByoBatch`] messages for `process_commands`.
/// TTY passthrough and KittyGfx events are buffered in [`DeferredTtyEvents`]
/// so they can be processed AFTER `process_commands` creates new entities —
/// this prevents a race where passthrough arrives in the same frame as the
/// `+tty` command that creates the target entity.
pub fn process_stdin_events(
    queue: Res<StdinEventQueue>,
    mut byo_messages: MessageWriter<ByoBatch>,
    mut deferred: ResMut<DeferredTtyEvents>,
    mut redraw: MessageWriter<RequestRedraw>,
    mut exit: MessageWriter<AppExit>,
    mut received: ResMut<Received>,
    mut cover: ResMut<Cover>,
    needs_frame: Res<NeedsFrame>,
    locked: Option<Res<Locked>>,
) {
    let rx = queue.rx.lock().unwrap();
    let mut got_events = false;
    // What changes how everything looks has waited for one update, see `cover.rs`.
    if let Some(commands) = cover.release() {
        got_events = true;
        received.0 += usize::from(Overtaking::matters(&commands));
        byo_messages.write(ByoBatch(commands));
    }
    while let Ok(event) = rx.try_recv() {
        got_events = true;
        match event {
            StdinEvent::Byo(commands) => {
                let Some(commands) = cover.hold(commands, locked.is_some()) else {
                    needs_frame.set();
                    break;
                };
                debug!("received batch of {} commands", commands.len());
                received.0 += usize::from(Overtaking::matters(&commands));
                byo_messages.write(ByoBatch(commands));
            }
            StdinEvent::Closed => {
                info!("stdin closed, exiting");
                exit.write(AppExit::Success);
            }
            StdinEvent::Tty { target, data } => {
                deferred.0.push(TtyEvent::Text { target, data });
            }
            StdinEvent::KittyGfx {
                payload,
                tty_target: target,
            } => {
                deferred.0.push(TtyEvent::KittyGfx { target, payload });
            }
        }
    }
    if got_events {
        redraw.write(RequestRedraw);
    }
}

/// PreUpdate system (runs after `process_commands`): processes buffered TTY
/// passthrough and KittyGfx events now that entities have been created.
///
/// Preserves cursor positioning: passthrough VT100 sequences update the
/// cursor before graphics placements that reference cursor position.
#[allow(clippy::too_many_arguments)]
pub fn process_deferred_tty(
    mut deferred: ResMut<DeferredTtyEvents>,
    id_map: Res<IdMap>,
    mut ttys: Query<&mut crate::tty::TtyState>,
    mut store: ResMut<KittyGfxImageStore>,
    mut images: ResMut<Assets<Image>>,
    emitter: Res<StdoutEmitter>,
    limit: Res<crate::hdr::Limit>,
) {
    if deferred.0.is_empty() {
        return;
    }
    for event in deferred.0.drain(..) {
        match event {
            TtyEvent::Text { target, data } => {
                let entity = id_map.get_entity(&target);
                if let Some(mut state) = entity.and_then(|e| ttys.get_mut(e).ok()) {
                    state.feed(&data);
                } else {
                    warn!(
                        "TTY data for unknown target {target:?}, dropped {} bytes",
                        data.len()
                    );
                }
            }
            TtyEvent::KittyGfx { target, payload } => {
                let entity = id_map.get_entity(&target);
                let cursor_pos = entity
                    .and_then(|e| ttys.get(e).ok())
                    .map_or((0, 0), |state| state.cursor_point());
                crate::kitty_gfx::systems::process_single(
                    &payload,
                    &mut store,
                    &mut images,
                    &emitter,
                    cursor_pos,
                    &target,
                    limit.0.is_some(),
                );
            }
        }
    }
}
