//! Central message router.
//!
//! All messages from all processes flow through the router. It parses BYO
//! payloads ephemerally to make routing decisions, manages subscriptions,
//! triggers daemon expansion, and maintains per-process output ordering.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use indexmap::IndexMap;

use byo::ByteStr;
use byo::byo_vec;
use byo::protocol::{Command, EventKind, MessageKind, PragmaKind, Prop, RequestKind, ResponseKind};
use byo::tree::{PropValue, map_to_props, props_to_map};

use crate::batch::{MAX_EXPANSION_DEPTH, OutputQueue, PendingBatch, PendingExpand};
use crate::device::{Device, Devices};
use crate::firewall::{Access, Action, Says};
use crate::id::QualifiedId;
use crate::images::{self, Images, Upload};
use crate::liveness::{Liveness, PING};
use crate::permissions::{ASKER, Answered, App, Permissions, QUESTION};
use crate::process::{Process, ProcessId, ProcessKind, WriteMsg};
use crate::saved::Saved;
use crate::state::{Author, Changes, Kind, Object, ObjectTree, Props, Removed, Touch, apply_patch};
use crate::view::View;

/// How long a daemon may take to answer `?expand` before the app it holds up is
/// let through without the control. A late answer still counts.
const EXPAND_TIMEOUT: Duration = Duration::from_secs(5);

/// Most a client may have in unfinished multi-part image uploads.
const MAX_UPLOAD: usize = 256 * 1024 * 1024;

/// The request for a picture of what is on the screen where an object is.
const SCREENSHOT: &str = "screenshot";
/// `$view(id)` counts as this one, although nobody is asked.
const PICTURE: &str = "picture";

/// Where something is, which others may know, to be next to it
const MEASURE: &str = "measure";

/// What people have copied, and the request for it. What pastes in another way counts as the same.
const CLIPBOARD: &str = "clipboard";
const PASTE: &str = "paste";

/// How long after someone has done something in an app it may do what is only for them
const BY_HAND: Duration = Duration::from_secs(5);

/// Objects with a higher `order` are in front of everything, so apps can't have those.
const ON_TOP: i64 = 2_000_000_000;

/// What the rules call that
const ON_TOP_RULE: &str = "on-top";

/// What the types of objects begin with that their owners may not have
const NOT_ALLOWED: &str = "not-allowed.";

/// Global image IDs start here. An expansion may refer both to the daemon's own
/// images and to ones the app passed in its props, which are already global, so
/// the two must not look alike.
const FIRST_GLOBAL_IMAGE: u32 = 1 << 24;

/// So often, daemons are asked again in one batch because something is on another device. Two of them could say something
/// else each time.
const MOST_ROUNDS: u8 = 8;

/// Messages flowing from process reader tasks to the router.
#[derive(Debug)]
pub enum RouterMsg {
    /// Pre-parsed BYO commands from a process.
    Byo {
        from: ProcessId,
        commands: Vec<Command>,
    },
    /// A complete graphics payload from a process.
    Graphics { from: ProcessId, raw: Vec<u8> },
    /// Passthrough bytes from a process.
    Passthrough { from: ProcessId, raw: Vec<u8> },
    /// A process has disconnected.
    Disconnected { process: ProcessId },
}

/// Tracks a forwarded event awaiting an ACK from the destination.
struct PendingAck {
    /// The process that originally sent the event.
    sender: ProcessId,
    /// The sequence number used by the original sender.
    sender_seq: u64,
}

/// Tracks a forwarded custom request awaiting a response from the destination.
struct PendingResponse {
    /// The process that originally sent the request.
    sender: ProcessId,
    /// The sequence number used by the original sender.
    sender_seq: u64,
    /// What it takes to get the answer, if someone decides about that
    permission: Option<String>,
}

/// Whether someone may do something
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    Yes,
    No,
    /// Someone has to be asked first.
    Ask,
}

/// What `G` observers get.
#[derive(Clone)]
enum Graphics {
    Upload(Arc<Upload>),
    Other(Arc<Vec<u8>>),
}

/// Per-client kitty graphics ID translation table.
#[derive(Default)]
struct GraphicsIdMap {
    /// Local image ID → global image ID.
    id_map: HashMap<u32, u32>,
    /// Local image number → global image number.
    number_map: HashMap<u32, u32>,
    /// Global IDs given to images the client didn't name.
    unnamed: Vec<u32>,
}

impl GraphicsIdMap {
    /// The global IDs of all images of the client.
    fn ids(&self) -> Vec<u32> {
        self.id_map.values().chain(&self.unnamed).copied().collect()
    }
}

/// The central router that dispatches messages between processes.
pub struct Router {
    /// All managed processes, keyed by ID.
    processes: HashMap<ProcessId, Process>,
    /// Type name → ONE claiming daemon (expansion ownership).
    claims: HashMap<String, ProcessId>,
    /// (type_name, request_kind) → ONE handler process.
    handlers: HashMap<(String, String), ProcessId>,
    /// (type_name, event_kind) → MULTIPLE tapping processes (event eavesdroppers).
    taps: HashMap<(String, String), Vec<ProcessId>>,
    /// What each observer subscribes to and has been sent.
    views: IndexMap<ProcessId, View>,
    /// Everything the clients have made. Changes from a batch only get here once
    /// all its expansions have arrived, so this is always what observers see.
    state: ObjectTree,
    /// Per-process output ordering queues.
    output_queues: HashMap<ProcessId, OutputQueue>,
    /// Per-subscriber expand sequence counters.
    expand_seqs: HashMap<ProcessId, u64>,
    /// Batches waiting for expansions.
    pending_batches: Vec<PendingBatch>,
    /// What there is to be on, when it was looked at last
    devices: Devices,
    /// The newest `?expand` for each object. Answers to older ones are ignored.
    latest_expand: HashMap<QualifiedId, (ProcessId, u64)>,
    /// Incremented whenever claims change.
    claims_epoch: u64,
    /// Types that a daemon has just claimed, whose objects aren't expanded yet
    claimed: Vec<String>,
    /// Process name → ProcessId for lookup.
    name_to_id: HashMap<String, ProcessId>,
    /// Per (destination, event_type): next outbound seq.
    event_seqs: HashMap<(ProcessId, String), u64>,
    /// Per (destination, event_type, forwarded_seq): pending ACK info.
    pending_acks: HashMap<(ProcessId, String, u64), PendingAck>,
    /// Per (destination, request_kind): next outbound seq.
    request_seqs: HashMap<(ProcessId, String), u64>,
    /// Per (destination, request_kind, forwarded_seq): pending response info.
    pending_responses: HashMap<(ProcessId, String, u64), PendingResponse>,
    /// Per-client current passthrough target. Default: "/" (root tty).
    passthrough_targets: HashMap<ProcessId, String>,
    /// The last passthrough target sent to each `tty` observer (for dedup).
    forwarded_targets: HashMap<ProcessId, String>,
    /// Per-client kitty graphics ID remapping tables.
    graphics_maps: HashMap<ProcessId, GraphicsIdMap>,
    /// Next global image ID to allocate.
    next_global_image_id: u32,
    /// How many messages have waited for batches, see `PendingBatch::then`
    held: u64,
    /// Next global image number to allocate.
    next_global_image_number: u32,
    /// Per-client parts of an image upload that isn't complete yet.
    uploads: HashMap<ProcessId, Vec<Vec<u8>>>,
    /// Buffered graphics payloads awaiting a `G` observer.
    /// Cleared once the first `G` observer subscribes.
    pending_graphics: Vec<(ProcessId, String, Graphics)>,
    /// The images that were uploaded.
    images: Images,
    saved: Saved,
    pub permissions: Permissions,
    /// When someone has done something in an app last
    touched: HashMap<ProcessId, Instant>,
    pub liveness: Liveness,
    /// Buffered passthrough payloads awaiting a `tty` observer.
    /// Cleared once the first `tty` observer subscribes.
    /// (from, qualified_target, raw) — target captured at buffering time.
    pending_passthrough: Vec<(ProcessId, String, Vec<u8>)>,
}

impl Default for Router {
    fn default() -> Self {
        Self {
            processes: HashMap::new(),
            claims: HashMap::new(),
            handlers: HashMap::new(),
            taps: HashMap::new(),
            views: IndexMap::new(),
            state: ObjectTree::default(),
            output_queues: HashMap::new(),
            expand_seqs: HashMap::new(),
            pending_batches: Vec::new(),
            devices: Devices::default(),
            latest_expand: HashMap::new(),
            claims_epoch: 0,
            claimed: Vec::new(),
            name_to_id: HashMap::new(),
            event_seqs: HashMap::new(),
            pending_acks: HashMap::new(),
            request_seqs: HashMap::new(),
            pending_responses: HashMap::new(),
            passthrough_targets: HashMap::new(),
            forwarded_targets: HashMap::new(),
            graphics_maps: HashMap::new(),
            next_global_image_id: FIRST_GLOBAL_IMAGE,
            held: 0,
            next_global_image_number: 1,
            uploads: HashMap::new(),
            saved: Saved::default(),
            permissions: Permissions::default(),
            touched: HashMap::new(),
            liveness: Liveness::default(),
            pending_graphics: Vec::new(),
            images: Images::default(),
            pending_passthrough: Vec::new(),
        }
    }
}

impl Router {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a process with the router.
    pub fn add_process(&mut self, process: Process) {
        let id = process.id;
        let name = process.name.clone();
        // Before anything else, so that it can use it for that.
        let saved = self.saved.restore(&name, |subject| {
            let subject = QualifiedId::parse(&crate::id::qualify(&name, subject));
            subject.is_some_and(|id| self.state.get(&id).is_some())
        });
        if !saved.is_empty() {
            tracing::info!("{name} gets back {} saved objects", saved.len());
            let _ = process.tx.send(WriteMsg::Byo(Arc::new(saved)));
        }
        self.output_queues.insert(id, OutputQueue::new());
        self.name_to_id.insert(name, id);
        self.processes.insert(id, process);
    }

    /// Forget what a client has saved for after a crash.
    pub fn forget_saved(&mut self, client: &str) {
        self.saved.forget(client);
    }

    /// Returns true if the router has any connected non-virtual processes.
    pub fn has_processes(&self) -> bool {
        self.processes
            .values()
            .any(|p| p.kind == ProcessKind::Subprocess)
    }

    /// Whether a process is connected, or has left things to do.
    pub fn has_process(&self, id: ProcessId) -> bool {
        self.processes.contains_key(&id)
    }

    /// Get the client name for a process ID.
    fn client_name(&self, id: ProcessId) -> Option<&str> {
        self.processes.get(&id).map(|p| p.name.as_str())
    }

    /// Handle an incoming router message.
    pub async fn handle(&mut self, msg: RouterMsg) {
        self.handle_now(msg);
    }

    pub fn handle_now(&mut self, msg: RouterMsg) {
        match msg {
            RouterMsg::Byo { from, commands } => self.handle_byo(from, commands),
            RouterMsg::Graphics { from, raw } => self.handle_graphics(from, raw),
            RouterMsg::Passthrough { from, raw } => self.handle_passthrough(from, raw),
            RouterMsg::Disconnected { process } => self.handle_disconnect(process),
        }
        self.tell_news();
    }

    /// Make the objects about permissions, which are the orchestrator's.
    fn tell_news(&mut self) {
        let Some(&from) = self.name_to_id.get("orchestrator") else {
            return;
        };
        while !self.permissions.news.is_empty() {
            let commands = std::mem::take(&mut self.permissions.news);
            self.handle_byo(from, commands);
        }
    }

    /// Hold back a message if its sender is waiting for an expansion.
    ///
    /// Returns the message if it can be handled now.
    fn hold_back(&mut self, from: ProcessId, msg: RouterMsg) -> Option<RouterMsg> {
        match self.output_queues.get_mut(&from) {
            Some(queue) if queue.is_blocked() => {
                queue.push(msg);
                None
            }
            Some(_) => Some(msg),
            // Not a connected process.
            None => None,
        }
    }

    /// The unfinished batch that has to be finished before these commands: some of the
    /// objects they name are in an expansion that is part of it, or earlier commands wait
    /// for it, too.
    ///
    /// `number` is the one of the commands, if they have waited for another batch until now.
    fn batch_with_objects_of(
        &mut self,
        from: ProcessId,
        client: &str,
        commands: &[Command],
        number: Option<u64>,
    ) -> Option<&mut PendingBatch> {
        let number = number.unwrap_or(u64::MAX);
        let named = |cmd: &Command| match cmd {
            Command::Upsert { id, .. }
            | Command::Patch { id, .. }
            | Command::Destroy { id, .. } => Some(crate::id::qualify(client, id)),
            Command::Message { target, .. } => Some(crate::id::qualify(client, target)),
            Command::Request { targets, .. } => Some(crate::id::qualify(client, targets.first()?)),
            _ => None,
        };
        let is_waited_for = |batch: &PendingBatch| {
            let bodies = batch.received.iter().filter(|(e, _)| e.daemon == from);
            let new: HashSet<String> = bodies
                .flat_map(|(_, body)| body)
                .filter_map(|cmd| match cmd {
                    Command::Upsert { id, .. } => Some(crate::id::qualify(client, id)),
                    _ => None,
                })
                .collect();
            !new.is_empty()
                && commands
                    .iter()
                    .filter_map(named)
                    .any(|id| new.contains(&id))
        };
        // The latest, so that they stay in order.
        let batches = self.pending_batches.iter_mut().rev();
        let mut batches = batches.filter(|b| b.holds_earlier(from, number) || is_waited_for(b));
        batches.next()
    }

    /// The latest batch that waits, and has a new object in it.
    fn batch_that_makes(&mut self, id: &QualifiedId) -> Option<&mut PendingBatch> {
        let index = self.pending_batches.iter().rposition(|batch| {
            let client = batch.from.and_then(|pid| self.client_name(pid));
            client == Some(id.client())
                && batch.commands.iter().any(|cmd| match cmd {
                    Command::Upsert { id: new, .. } => {
                        client.is_some_and(|c| crate::id::qualify(c, new) == id.as_str())
                    }
                    _ => false,
                })
        })?;
        self.pending_batches.get_mut(index)
    }

    /// Handle pre-parsed BYO commands from a process.
    fn handle_byo(&mut self, from: ProcessId, commands: Vec<Command>) {
        self.handle_numbered(from, commands, None);
    }

    /// The same for some that may have waited for a batch, with their number.
    fn handle_numbered(&mut self, from: ProcessId, commands: Vec<Command>, number: Option<u64>) {
        let Some(client) = self.client_name(from).map(str::to_owned) else {
            return;
        };

        // Answers don't depend on what the sender has said before, and others
        // may be waiting for them, so they are never held back.
        let (answers, mut commands): (Vec<_>, Vec<_>) = commands
            .into_iter()
            .partition(|cmd| matches!(cmd, Command::Ack { .. } | Command::Response { .. }));
        if !answers.is_empty() {
            let is_pong =
                |c: &Command| matches!(c, Command::Ack { kind, .. } if kind.as_str() == PING);
            let pong = answers.iter().any(is_pong);
            self.liveness.answered(from, pong, Instant::now());
        }
        for cmd in answers {
            match cmd {
                Command::Ack { kind, .. } if kind.as_str() == PING => {}
                Command::Ack { kind, seq, props } => self.handle_ack(from, &kind, seq, &props),
                Command::Response {
                    kind: ResponseKind::Expand,
                    seq,
                    body,
                    ..
                } => self.handle_expand_response(from, &client, seq, body.unwrap_or_default()),
                Command::Response {
                    kind: ResponseKind::Other(kind_name),
                    seq,
                    mut props,
                    body,
                } => {
                    self.localize_references(from, &mut props, &HashSet::new());
                    self.handle_response(from, &kind_name, seq, &props, &body);
                }
                _ => unreachable!(),
            }
        }
        if commands.is_empty() {
            return;
        }
        let Some(RouterMsg::Byo { mut commands, .. }) = self.hold_back(
            from,
            RouterMsg::Byo {
                from,
                commands: std::mem::take(&mut commands),
            },
        ) else {
            return;
        };

        // A daemon that has answered can go on with what it has made, although it isn't
        // there yet for as long as others haven't.
        let next = number.unwrap_or(self.held + 1);
        if let Some(batch) = self.batch_with_objects_of(from, &client, &commands, number) {
            batch.have_wait(next, RouterMsg::Byo { from, commands });
            self.held = self.held.max(next);
            return;
        }

        for cmd in &mut commands {
            let (kind, may) = match cmd {
                Command::Upsert { kind, props, .. } | Command::Patch { kind, props, .. } => {
                    self.keep_below(from, props);
                    let verdict = self.check(from, Action::Make, kind, "", "", None);
                    (kind, verdict == Verdict::Yes)
                }
                Command::Destroy { kind, .. } => {
                    let may = self.may(from, Action::Make, kind, "", "");
                    (kind, may)
                }
                _ => continue,
            };
            // It stays there under another name, as it can have others in it.
            if !may {
                *kind = format!("{NOT_ALLOWED}{kind}").into();
            }
        }
        for cmd in &mut commands {
            if let Command::Upsert { props, .. }
            | Command::Patch { props, .. }
            | Command::Event { props, .. }
            | Command::Request { props, .. }
            | Command::Message { props, .. } = cmd
            {
                self.localize_references(from, props, &HashSet::new());
            }
            if let Command::Event { props, .. }
            | Command::Request { props, .. }
            | Command::Message { props, .. } = cmd
            {
                qualify_seat(&client, props);
            }
        }
        self.saved.take(&client, &mut commands);
        self.state.name_anonymous(&mut commands);

        let mut resync = false;
        for cmd in &commands {
            if let Command::Pragma(pragma) = cmd {
                resync |= self.handle_pragma(from, &client, pragma);
            }
        }
        self.expand_claimed();

        let batch = PendingBatch {
            from: Some(from),
            claims_epoch: self.claims_epoch,
            commands,
            ..Default::default()
        };
        self.start_batch(batch, &client);

        if resync {
            self.resync(from);
        }
    }

    /// Observers that changed their subscriptions get everything anew.
    fn resync(&mut self, from: ProcessId) {
        // Otherwise, only this one would know what waits for daemons that were asked again.
        self.publish_held();
        if let Some(view) = self.views.get_mut(&from) {
            let commands = view.reset(&self.state);
            if view.types().is_empty() {
                self.views.shift_remove(&from);
            }
            self.send_commands(from, commands);
        }

        // Flush pending graphics/passthrough if observers just appeared.
        self.flush_pending_graphics();
        self.flush_pending_passthrough();
    }

    /// Returns true if the sender's subscriptions changed.
    fn handle_pragma(&mut self, from: ProcessId, client: &str, pragma: &PragmaKind) -> bool {
        match pragma {
            PragmaKind::Claim(types) => {
                for name in types {
                    if self.check(from, Action::Claim, name, "", "", None) != Verdict::Yes {
                        continue;
                    }
                    self.handle_claim(from, client, name);
                }
            }
            PragmaKind::Unclaim(types) => {
                for name in types {
                    self.handle_unclaim(from, client, name);
                }
            }
            PragmaKind::Observe(types) => {
                for name in types {
                    let again = Command::Pragma(PragmaKind::Observe(vec![name.clone()]));
                    let verdict = self.check(from, Action::Observe, name, "", "", Some(again));
                    if verdict != Verdict::Yes {
                        continue;
                    }
                    tracing::info!("{client} observes type '{name}'");
                    let view = self.views.entry(from).or_default();
                    let is_new = !view.types().contains(name.as_ref());
                    view.observe(name);
                    if is_new && name == "G" {
                        self.send_images(from);
                    }
                }
                return true;
            }
            PragmaKind::Unobserve(types) => {
                for name in types {
                    tracing::info!("{client} unobserves type '{name}'");
                    self.views.entry(from).or_default().unobserve(name);
                }
                return true;
            }
            PragmaKind::Redirect(target) => {
                // An empty target discards passthrough.
                let mut qualified = String::new();
                if target.as_ref() != "_" {
                    match self.author(from, client).own_id(target) {
                        Some(qid) => qualified = qid.to_string(),
                        None => tracing::warn!("{client}: may not redirect to '{target}'"),
                    }
                }
                tracing::debug!("{client} redirects passthrough to {qualified:?}");
                self.passthrough_targets.insert(from, qualified);
            }
            PragmaKind::Unredirect => {
                self.passthrough_targets.remove(&from);
                tracing::debug!("{client} unredirect passthrough to root tty");
            }
            PragmaKind::Handle(targets) => {
                for (type_name, request_kind) in targets {
                    let target = (type_name.clone(), request_kind.clone());
                    let again = Command::Pragma(PragmaKind::Handle(vec![target]));
                    if !self.renders(from, Some(type_name.as_ref()))
                        && self.check(
                            from,
                            Action::Handle,
                            type_name,
                            request_kind,
                            "",
                            Some(again),
                        ) != Verdict::Yes
                    {
                        continue;
                    }
                    self.register_handler(from, client, type_name, request_kind);
                }
            }
            PragmaKind::Unhandle(targets) => {
                for (type_name, request_kind) in targets {
                    self.unregister_handler(from, client, type_name, request_kind);
                }
            }
            PragmaKind::Tap(targets) => {
                for (type_name, event_kind) in targets {
                    let target = (type_name.clone(), event_kind.clone());
                    let again = Command::Pragma(PragmaKind::Tap(vec![target]));
                    let verdict =
                        self.check(from, Action::Tap, type_name, event_kind, "", Some(again));
                    if verdict != Verdict::Yes {
                        continue;
                    }
                    self.register_tap(from, client, type_name, event_kind);
                }
            }
            PragmaKind::Untap(targets) => {
                for (type_name, event_kind) in targets {
                    self.unregister_tap(from, client, type_name, event_kind);
                }
            }
            _ => {}
        }
        false
    }

    /// Whether a process may do something. If not, it says so in the log.
    fn may(&self, from: ProcessId, action: Action, what: &str, part: &str, of: &str) -> bool {
        let process = self.processes.get(&from);
        process.is_some_and(|p| {
            if self.verdict(p, action, what, part, of) == Verdict::Yes {
                p.access.was_allowed(&p.name, action, what, part, of);
                return true;
            }
            !p.access.refuse(&p.name, action, what, part, of)
        })
    }

    /// What the rules say, and for apps, what people have said, and what one has to ask them
    fn verdict(
        &self,
        process: &Process,
        action: Action,
        what: &str,
        part: &str,
        of: &str,
    ) -> Verdict {
        let says = process.access.says(action, what, part, of);
        let by_rules = match says.allows() {
            true => Verdict::Yes,
            false => Verdict::No,
        };
        let Some(app) = &process.access.app else {
            return by_rules;
        };
        // Whoever has written rules for an app knows what it shouldn't do.
        if says == Says::Own(false) {
            return by_rules;
        }
        let Some(kind) = self.permissions.covering(action, what, part, of) else {
            return by_rules;
        };
        match self.permissions.choice(app, process.id, kind) {
            Some(true) => return Verdict::Yes,
            Some(false) => return Verdict::No,
            None => {}
        }
        let was_touched = || {
            let at = self.touched.get(&process.id);
            at.is_some_and(|at| at.elapsed() < BY_HAND)
        };
        let is_asked = !app.is_ours && process.access.is_enforced() && self.has_asker();
        if !is_asked || matches!(says, Says::Own(_)) {
            by_rules
        } else if kind.is_by_hand && !app.is_remote() && was_touched() {
            Verdict::Yes
        } else {
            Verdict::Ask
        }
    }

    /// Whether anyone is there who can ask people
    fn has_asker(&self) -> bool {
        self.can_ask(QUESTION)
    }

    /// The same for questions of a type
    pub fn can_ask(&self, question: &str) -> bool {
        let asker = self.name_to_id.get(ASKER);
        asker.is_some_and(|pid| self.observes(*pid, question))
    }

    /// The same as [`Self::may`], for something that happens now if it may. If someone has to be
    /// asked first, that happens, and `held` is done once they have allowed it.
    fn check(
        &mut self,
        from: ProcessId,
        action: Action,
        what: &str,
        part: &str,
        of: &str,
        held: Option<Command>,
    ) -> Verdict {
        let Some(process) = self.processes.get(&from) else {
            return Verdict::No;
        };
        let mut verdict = self.verdict(process, action, what, part, of);
        if let Some(app) = process.access.app.clone()
            && let Some(kind) = self.permissions.covering(action, what, part, of)
        {
            let name = kind.name.clone();
            let says = process.access.says(action, what, part, of);
            let is_given = says.allows() && (app.is_ours || says == Says::Own(true));
            if verdict == Verdict::Yes {
                self.permissions.used(&app, &name, is_given);
            } else if verdict == Verdict::Ask && !self.permissions.ask(&app, from, &name, held) {
                verdict = Verdict::No;
            }
        }
        let process = &self.processes[&from];
        match verdict {
            Verdict::Yes => (process.access).was_allowed(&process.name, action, what, part, of),
            Verdict::No if !process.access.refuse(&process.name, action, what, part, of) => {
                return Verdict::Yes;
            }
            _ => {}
        }
        verdict
    }

    /// Nobody can put something in front of a question about what they may do.
    fn keep_below(&self, from: ProcessId, props: &mut [Prop]) {
        let number = |n: &str| n.trim().parse::<i64>().ok();
        let is_above = |n: &str| number(n).is_some_and(|n| n >= ON_TOP);
        let class_is_above = |class: &str| {
            // It can only be for some widths, as in `md:order-1`, and `-order--1` is 1, too.
            let class = class.rsplit(':').next().unwrap_or(class);
            let order = class.trim_matches(['!', '-']).strip_prefix("order-");
            let order = order.map(|o| o.trim_start_matches('[').trim_end_matches(']'));
            let order = order.and_then(number);
            order.is_some_and(|n| n.saturating_abs() >= ON_TOP)
        };
        for prop in props {
            let Prop::Value { key, value } = prop else {
                continue;
            };
            let new = match key.as_ref() {
                "order" if is_above(value) => (ON_TOP - 1).to_string(),
                "class" if value.split_whitespace().any(class_is_above) => {
                    let classes = value.split_whitespace().filter(|c| !class_is_above(c));
                    classes.collect::<Vec<_>>().join(" ")
                }
                _ => continue,
            };
            if !self.may(from, Action::Make, ON_TOP_RULE, "", "") {
                *value = new.into();
            }
        }
    }

    /// Whether what is sent to an object has to come from a person: it is in something with
    /// `only-people`, such as a question about what an app may do.
    fn is_only_for_people(&self, from: ProcessId, id: &QualifiedId) -> bool {
        let has_all = |p: &Process| p.access.has_all();
        self.state.is_only_for_people(id) && !self.processes.get(&from).is_some_and(has_all)
    }

    // -- What people have decided ---------------------------------------------

    /// Do what was held back, or don't, and let it count for what is there already.
    pub fn decided(&mut self, answered: Answered) {
        let Answered {
            app,
            permission,
            waiting,
        } = answered;
        for process in self.processes_of(&app) {
            self.review_views(process, Some(&permission));
            self.review_objects(process, Some(&permission));
        }
        for (from, command) in waiting {
            self.go_on(from, &permission, command);
        }
        self.tell_news();
    }

    /// Programs that rules are for, by their names
    pub fn guarded(&self) -> Vec<(ProcessId, String)> {
        let all = self.processes.values();
        let all = all.filter(|p| p.kind != ProcessKind::InProcess);
        let mut all: Vec<_> = all.map(|p| (p.id, p.name.clone())).collect();
        all.sort_by_key(|(id, _)| id.0);
        all
    }

    /// The app that a process belongs to, if people decide about it
    pub fn app_of(&self, process: ProcessId) -> Option<Arc<App>> {
        self.processes.get(&process)?.access.app.clone()
    }

    /// Other rules hold for a process now. What it has already but may not have any more is taken away.
    pub fn set_access(&mut self, process: ProcessId, access: Access) {
        let Some(known) = self.processes.get_mut(&process) else {
            return;
        };
        if known.access.is_same(&access) {
            return;
        }
        tracing::info!("other rules for '{}'", known.name);
        known.access = access;
        let client = known.name.clone();
        let claims = self.claims.iter().filter(|(_, pid)| **pid == process);
        let claims = claims.filter(|(t, _)| self.has_lost(process, None, Action::Claim, t, ""));
        let claims: Vec<String> = claims.map(|(t, _)| t.clone()).collect();
        for name in claims {
            self.handle_unclaim(process, &client, &name);
        }
        self.review_views(process, None);
        self.review_objects(process, None);
        self.tell_news();
    }

    /// Types that there are now, which someone could write a rule about
    pub fn known_types(&self) -> Vec<String> {
        let objects = self.state.iter().filter_map(|(_, o)| o.kind.as_type());
        let claimed = self.claims.keys().map(String::as_str);
        let handled = self.handlers.keys().map(|(t, _)| t.as_str());
        let all = objects.chain(claimed).chain(handled);
        let all: BTreeSet<&str> = all.filter(|t| !t.starts_with(NOT_ALLOWED)).collect();
        all.into_iter().map(str::to_owned).collect()
    }

    fn processes_of(&self, app: &str) -> Vec<ProcessId> {
        let is_it = |p: &&Process| p.access.app.as_ref().is_some_and(|a| a.id == app);
        let all = self.processes.values().filter(is_it).map(|p| p.id);
        let mut all: Vec<_> = all.collect();
        all.sort_by_key(|id| id.0);
        all
    }

    /// A command that has waited for an answer
    fn go_on(&mut self, from: ProcessId, permission: &str, command: Command) {
        let Some(client) = self.client_name(from).map(str::to_owned) else {
            return;
        };
        if let Command::Pragma(pragma) = &command {
            // What was asked for is asked once, and not again if the answer was no.
            if self.has_choice(from, permission) == Some(true)
                && self.handle_pragma(from, &client, pragma)
            {
                self.resync(from);
            }
            self.expand_claimed();
            return;
        }
        if self.has_choice(from, permission) == Some(true) {
            return self.deliver(from, &client, &command);
        }
        if let Command::Request { kind, seq, .. } = &command {
            self.send_error(from, kind.as_str(), *seq, "not-allowed");
        }
    }

    fn has_choice(&self, process: ProcessId, permission: &str) -> Option<bool> {
        let app = self.processes.get(&process)?.access.app.as_ref()?;
        let kind = self.permissions.kind(permission)?;
        self.permissions.choice(app, process, kind)
    }

    /// Whether something that a process has is about a permission, or anything if that is `None`, and it
    /// may not have it now
    fn has_lost(
        &self,
        process: ProcessId,
        permission: Option<&str>,
        action: Action,
        what: &str,
        part: &str,
    ) -> bool {
        let Some(process) = self.processes.get(&process) else {
            return false;
        };
        let is_covered = permission.is_none_or(|name| {
            let kind = self.permissions.covering(action, what, part, "");
            process.access.app.is_some() && kind.is_some_and(|k| k.name == name)
        });
        is_covered
            && self.verdict(process, action, what, part, "") != Verdict::Yes
            && process.access.refuse(&process.name, action, what, part, "")
    }

    /// Take away what a process observes, taps, handles and has asked for, if it may not any more. It is
    /// only about one permission, or about all.
    fn review_views(&mut self, process: ProcessId, permission: Option<&str>) {
        let types = self.views.get(&process).map(|v| v.types().clone());
        let lost = types.unwrap_or_default().into_iter();
        let lost: Vec<String> = lost
            .filter(|t| self.has_lost(process, permission, Action::Observe, t, ""))
            .collect();
        if !lost.is_empty()
            && let Some(view) = self.views.get_mut(&process)
        {
            // Those that it knows are gone for it, as if they were destroyed.
            let gone = view.forget(&lost);
            for name in &lost {
                view.unobserve(name);
            }
            self.send_commands(process, gone);
            self.resync(process);
        }
        let taps = self.taps.iter().filter(|(_, pids)| pids.contains(&process));
        let taps: Vec<_> = taps
            .filter(|((t, e), _)| self.has_lost(process, permission, Action::Tap, t, e))
            .map(|(key, _)| key.clone())
            .collect();
        for key in taps {
            if let Some(pids) = self.taps.get_mut(&key) {
                pids.retain(|pid| *pid != process);
            }
        }
        self.taps.retain(|_, pids| !pids.is_empty());
        let handlers = self.handlers.iter().filter(|(_, pid)| **pid == process);
        // What it draws for others, it also answers for.
        let handlers = handlers.filter(|((t, _), _)| !self.renders(process, Some(t)));
        let handlers: Vec<_> = handlers
            .filter(|((t, r), _)| self.has_lost(process, permission, Action::Handle, t, r))
            .map(|(key, _)| key.clone())
            .collect();
        for key in handlers {
            self.handlers.remove(&key);
        }
        // Answers that are still to come
        let Some(permission) = permission else {
            return;
        };
        if self.has_choice(process, permission) != Some(false) {
            return;
        }
        let is_lost = |r: &PendingResponse| {
            r.sender == process && r.permission.as_deref() == Some(permission)
        };
        let responses = self.pending_responses.extract_if(|_, r| is_lost(r));
        let mut responses: Vec<_> = responses.map(|((_, k, _), r)| (r.sender_seq, k)).collect();
        responses.sort();
        for (seq, kind) in responses {
            self.send_error(process, &kind, seq, "not-allowed");
        }
    }

    /// Objects that a process may have now become what they should have been, and the other way
    /// around.
    fn review_objects(&mut self, process: ProcessId, permission: Option<&str>) {
        let Some(owner) = self.processes.get(&process) else {
            return;
        };
        let covered = |kind: &str| {
            let covering = self.permissions.covering(Action::Make, kind, "", "");
            permission.is_none_or(|name| covering.is_some_and(|k| k.name == name))
        };
        let mut changed = Vec::new();
        for (id, object) in self.state.iter() {
            let Some(kind) = object.kind.as_type().filter(|_| object.owner == process) else {
                continue;
            };
            // What a daemon draws was never asked about, and is made anew with what it is for.
            if permission.is_none() && object.scope.is_some() {
                continue;
            }
            let is_refused = kind.starts_with(NOT_ALLOWED);
            let real = kind.strip_prefix(NOT_ALLOWED).unwrap_or(kind);
            if !covered(real) {
                continue;
            }
            let may = self.verdict(owner, Action::Make, real, "", "") == Verdict::Yes
                || !owner.access.is_enforced();
            if may == is_refused {
                changed.push(id.clone());
            }
        }
        changed.sort();
        for id in changed {
            let commands = self.made_anew(&id, process);
            if !commands.is_empty() {
                self.handle_byo(process, commands);
            }
        }
    }

    /// Commands that make an object again, with what its owner has put into it, but of the type
    /// that it should have had, or not.
    fn made_anew(&self, id: &QualifiedId, owner: ProcessId) -> Vec<Command> {
        let Some(kind) = self.state.get(id).and_then(|o| o.kind.as_type()) else {
            return Vec::new();
        };
        let kind = match kind.strip_prefix(NOT_ALLOWED) {
            Some(real) => real.to_owned(),
            None => format!("{NOT_ALLOWED}{kind}"),
        };
        let mut commands = Vec::new();
        self.write_anew(id, Some(kind), owner, &mut commands);
        commands
    }

    fn write_anew(
        &self,
        id: &QualifiedId,
        kind: Option<String>,
        owner: ProcessId,
        commands: &mut Vec<Command>,
    ) {
        let Some(object) = self.state.get(id).filter(|o| o.owner == owner) else {
            return;
        };
        let slot = match &object.kind {
            Kind::Slot(name) => Some(ByteStr::from(name.as_str())),
            Kind::Type(own) => {
                commands.push(Command::Upsert {
                    kind: kind.unwrap_or_else(|| own.clone()).into(),
                    id: id.as_str().into(),
                    props: map_to_props(&object.props),
                });
                None
            }
        };
        if !object.children.is_empty() {
            commands.push(Command::Push { slot });
            for child in &object.children {
                self.write_anew(child, None, owner, commands);
            }
            commands.push(Command::Pop);
        }
    }

    /// Whether a process draws objects of this type for others.
    fn renders(&self, process: ProcessId, kind: Option<&str>) -> bool {
        kind.is_some_and(|k| self.claims.get(k) == Some(&process))
    }

    /// Whether what goes to an object is about something that nobody else may know, such as a
    /// password. Something around it can say that, too.
    fn is_secret(&self, id: &QualifiedId) -> bool {
        let mut next = Some(id);
        while let Some(object) = next.and_then(|id| self.state.get(id)) {
            let purpose = ["input-purpose", "purpose"].map(|name| object.props.get(name));
            let is_password =
                |p: &Option<&PropValue>| matches!(p, Some(PropValue::Str(p)) if p == "password");
            if purpose.iter().any(is_password) {
                return true;
            }
            next = object.parent.as_ref();
        }
        false
    }

    fn author<'a>(&self, pid: ProcessId, name: &'a str) -> Author<'a> {
        Author {
            pid,
            name,
            privileged: self
                .processes
                .get(&pid)
                .is_some_and(|p| p.kind == ProcessKind::InProcess),
        }
    }

    // -- Batches and expansion ------------------------------------------------

    /// Request the expansions a batch needs, or finish it if there are none.
    fn start_batch(&mut self, mut batch: PendingBatch, client: &str) {
        for planned in self.plan_expansions(&batch, client) {
            if planned.replaced {
                self.tell_replaced(&planned.source);
            }
            self.request_expansion(&mut batch, planned, 0);
        }
        if batch.waiting.is_empty() {
            self.finish_batch(batch);
        } else {
            if let Some(queue) = batch.from.and_then(|pid| self.output_queues.get_mut(&pid)) {
                queue.block();
            }
            self.pending_batches.push(batch);
        }
    }

    /// Work out which claimed objects a batch changes, and what their props will
    /// be afterwards. The tree itself isn't touched until the batch is finished.
    fn plan_expansions(&self, batch: &PendingBatch, client: &str) -> Vec<Planned> {
        struct Draft {
            kind: String,
            props: Props,
            replaced: bool,
            /// Whether the daemon has to be asked.
            changed: bool,
            /// Where in the batch it was made or changed first. Something that is destroyed and made again counts
            /// from then on, so that a daemon hears of what it is in now before it.
            at: usize,
        }
        let Some(from) = batch.from else {
            return Vec::new();
        };
        let author = self.author(from, client);
        // `None` for destroyed objects.
        let mut drafts: IndexMap<QualifiedId, Option<Draft>> = IndexMap::new();
        let mut destroyed: HashSet<QualifiedId> = HashSet::new();

        // Whether the object in the tree is gone by this point in the batch.
        let is_gone = |qid: &QualifiedId, destroyed: &HashSet<QualifiedId>| {
            let mut next = Some(qid);
            while let Some(id) = next {
                if destroyed.contains(id) {
                    return true;
                }
                next = self.state.get(id).and_then(|o| o.parent.as_ref());
            }
            false
        };

        // The props of others aren't needed, as nobody is asked about them.
        let is_claimed = |kind: &str| self.claims.contains_key(kind);
        for (at, cmd) in batch.commands.iter().enumerate() {
            match cmd {
                Command::Upsert { kind, id, props } => {
                    let Some(qid) = author.own_id(id) else {
                        continue;
                    };
                    let known = drafts.get(&qid).and_then(Option::as_ref);
                    let at = known.map_or(at, |d| d.at);
                    let existing = self.state.get(&qid);
                    let replaced = existing.is_some_and(|o| {
                        o.kind.as_type() != Some(&**kind) || is_gone(&qid, &destroyed)
                    });
                    drafts.insert(
                        qid,
                        Some(Draft {
                            kind: kind.to_string(),
                            props: match is_claimed(kind) {
                                true => props_to_map(props),
                                false => Props::new(),
                            },
                            replaced,
                            changed: true,
                            at,
                        }),
                    );
                }
                Command::Patch { id, props, .. } => {
                    let Some(qid) = author.own_id(id) else {
                        continue;
                    };
                    if !drafts.contains_key(&qid) {
                        let Some(obj) = self.state.get(&qid) else {
                            continue;
                        };
                        let Kind::Type(kind) = &obj.kind else {
                            continue;
                        };
                        if is_gone(&qid, &destroyed) {
                            continue;
                        }
                        let draft = Draft {
                            kind: kind.clone(),
                            props: match is_claimed(kind) {
                                true => obj.props.clone(),
                                false => Props::new(),
                            },
                            replaced: false,
                            changed: obj.expansion.is_none(),
                            at,
                        };
                        drafts.insert(qid.clone(), Some(draft));
                    }
                    if let Some(Some(draft)) = drafts.get_mut(&qid) {
                        // New content alone doesn't concern the daemon.
                        draft.changed |= !props.is_empty();
                        apply_patch(&mut draft.props, props);
                    }
                }
                Command::Destroy { id, .. } => {
                    if let Some(qid) = author.own_id(id) {
                        drafts.insert(qid.clone(), None);
                        destroyed.insert(qid);
                    }
                }
                _ => {}
            }
        }

        let containers = containers(author, &batch.commands);
        let expected =
            (self.devices).expected(&self.state, author, &batch.commands, None, is_claimed);
        let changed = |(id, draft): (_, Option<Draft>)| Some((id, draft.filter(|d| d.changed)?));
        let mut drafts: Vec<(QualifiedId, Draft)> =
            drafts.into_iter().filter_map(changed).collect();
        drafts.sort_by_key(|(_, d)| d.at);
        drafts
            .into_iter()
            .filter_map(|(source, draft)| {
                let daemon = *self.claims.get(&draft.kind)?;
                let inside = self.inside(&source, daemon, &containers);
                Some(Planned {
                    daemon,
                    device: self.devices.of_object(&self.state, &source, &expected),
                    source,
                    kind: draft.kind,
                    props: draft.props,
                    replaced: draft.replaced,
                    inside,
                })
            })
            .collect()
    }

    /// What an object is going to be in, if the daemon that renders it renders that, too.
    fn inside(
        &self,
        id: &QualifiedId,
        daemon: ProcessId,
        containers: &HashMap<QualifiedId, (QualifiedId, String)>,
    ) -> Option<QualifiedId> {
        let is_its = |kind: &str| self.claims.get(kind) == Some(&daemon);
        if let Some((outer, kind)) = containers.get(id) {
            return is_its(kind).then(|| outer.clone());
        }
        let mut outer = self.state.get(id)?.parent.as_ref()?;
        loop {
            let object = self.state.get(outer)?;
            match &object.kind {
                Kind::Type(kind) => return is_its(kind).then(|| outer.clone()),
                // A slot
                _ => outer = object.parent.as_ref()?,
            }
        }
    }

    /// Tell a daemon that a control it renders is gone, when a new one with the
    /// same ID is about to take its place. This has to come before the request to
    /// expand the new one, which must not inherit any state.
    fn tell_replaced(&self, source: &QualifiedId) {
        if let Some(obj) = self.state.get(source)
            && let Some(expansion) = &obj.expansion
            && let Some(kind) = obj.kind.as_type()
        {
            self.send_commands(
                expansion.daemon,
                vec![Command::Destroy {
                    kind: kind.into(),
                    id: source.as_str().into(),
                }],
            );
        }
    }

    fn request_expansion(&mut self, batch: &mut PendingBatch, planned: Planned, depth: u32) {
        let Planned {
            daemon,
            source,
            kind,
            props,
            replaced,
            inside,
            device,
        } = planned;
        let seq = self.next_expand_seq(daemon);
        // `kind`, `in` and `device` are ours; the object's own props of that name can't be passed on.
        let mut request = vec![Prop::val("kind", kind.as_str())];
        request.extend(inside.map(|id| Prop::val("in", id.as_str())));
        request.extend(device.map(|device| Prop::val("device", device)));
        request.extend(
            map_to_props(&props)
                .into_iter()
                .filter(|p| !matches!(p.key(), "kind" | "in" | "device")),
        );
        self.send_to(
            daemon,
            WriteMsg::Byo(Arc::new(byo_vec! {
                ?expand {seq} {source.as_str()} {..&request}
            })),
        );
        self.latest_expand.insert(source.clone(), (daemon, seq));
        batch.waiting.push(PendingExpand {
            daemon,
            seq,
            source,
            kind,
            depth,
            replaced,
            images: images_in(&props),
            sent_at: Instant::now(),
            device,
            is_applied: false,
        });
    }

    /// Handle a `.expand` response from a daemon.
    fn handle_expand_response(
        &mut self,
        from: ProcessId,
        client: &str,
        seq: u64,
        mut body: Vec<Command>,
    ) {
        let found = self.pending_batches.iter().enumerate().find_map(|(i, b)| {
            let j = b
                .waiting
                .iter()
                .position(|e| e.daemon == from && e.seq == seq)?;
            Some((i, j))
        });
        let Some((i, j)) = found else {
            // The batch is gone, e.g. the app disconnected in the meantime.
            tracing::debug!("{client}: .expand {seq} matches no pending expansion");
            return;
        };
        let mut batch = self.pending_batches.remove(i);
        let expand = batch.waiting.remove(j);

        for cmd in &mut body {
            // It can't have more in here than it could have made by itself.
            if let Command::Upsert { kind, .. }
            | Command::Patch { kind, .. }
            | Command::Destroy { kind, .. } = cmd
                && !self.may(from, Action::Make, kind, "", "")
            {
                *kind = format!("{NOT_ALLOWED}{kind}").into();
            }
            if let Command::Upsert { props, .. } | Command::Patch { props, .. } = cmd {
                self.keep_below(from, props);
                self.localize_references(from, props, &expand.images);
            }
        }

        // The expansion may contain controls itself.
        let author = self.author(from, client);
        let containers = containers(author, &body);
        let is_claimed = |kind: &str| self.claims.contains_key(kind);
        let around = Some(expand.device);
        let expected = (self.devices).expected(&self.state, author, &body, around, is_claimed);
        let nested: Vec<Planned> = body
            .iter()
            .filter_map(|cmd| {
                let Command::Upsert { kind, id, props } = cmd else {
                    return None;
                };
                // Anonymous objects get their names later, and those are stable.
                let source = author.own_id(id)?;
                let daemon = *self.claims.get(&**kind)?;
                let props = props_to_map(props);
                let device = self.devices.of_object(&self.state, &source, &expected);
                let current = self.state.get(&source);
                let same = current.is_some_and(|o| {
                    o.kind.as_type() == Some(&**kind)
                        && o.props == props
                        && (o.expansion.as_ref())
                            .is_some_and(|e| e.daemon == daemon && e.device == device)
                        && !self.latest_expand.contains_key(&source)
                });
                let replaced =
                    current.is_some_and(|o| expand.replaced || o.kind.as_type() != Some(&**kind));
                let inside = self.inside(&source, daemon, &containers);
                (!same || replaced).then(|| Planned {
                    daemon,
                    source,
                    inside,
                    kind: kind.to_string(),
                    props,
                    replaced,
                    device,
                })
            })
            .collect();
        if expand.depth < MAX_EXPANSION_DEPTH {
            for planned in nested {
                if planned.replaced {
                    self.tell_replaced(&planned.source);
                }
                self.request_expansion(&mut batch, planned, expand.depth + 1);
            }
        } else if !nested.is_empty() {
            tracing::warn!("expansion depth limit reached ({MAX_EXPANSION_DEPTH}) for {client}");
        }

        batch.received.push((expand, body));
        self.continue_batch(i, batch);
    }

    /// Finish a batch if it has everything, else put it back where it was.
    fn continue_batch(&mut self, index: usize, batch: PendingBatch) {
        if batch.waiting.is_empty() {
            self.finish_batch(batch);
        } else {
            let index = index.min(self.pending_batches.len());
            self.pending_batches.insert(index, batch);
        }
    }

    /// Apply a batch whose expansions have all been resolved, then release the
    /// output that was held back behind it.
    fn finish_batch(&mut self, mut batch: PendingBatch) {
        let mut changes = std::mem::take(&mut batch.changes);
        if !std::mem::replace(&mut batch.is_applied, true)
            && let Some(from) = batch.from
            && let Some(name) = self.client_name(from).map(str::to_owned)
        {
            // Commands that refer to an object the batch goes on to destroy.
            batch.early = self.precede_destroy(self.author(from, &name), &batch.commands);
            for (cmd, _) in batch
                .commands
                .iter()
                .zip(&batch.early)
                .filter(|(_, early)| **early)
            {
                self.deliver(from, &name, cmd);
            }
            let author = self.author(from, &name);
            self.state.apply(author, &batch.commands, &mut changes);
        }

        // Outer expansions first: they contain the objects that inner ones expand.
        batch.received.sort_by_key(|(expand, _)| expand.depth);
        let mut applied: HashSet<QualifiedId> = HashSet::new();
        for (expand, body) in &mut batch.received {
            if std::mem::replace(&mut expand.is_applied, true) {
                continue;
            }
            // A newer request supersedes this one.
            if self.latest_expand.get(&expand.source) != Some(&(expand.daemon, expand.seq)) {
                continue;
            }
            self.latest_expand.remove(&expand.source);
            let Some(name) = self.client_name(expand.daemon).map(str::to_owned) else {
                continue;
            };
            let author = self.author(expand.daemon, &name);
            match self.state.get(&expand.source) {
                Some(obj) if obj.kind.as_type() == Some(&expand.kind) => {
                    self.state
                        .apply_expansion(&expand.source, author, body, &mut changes);
                    self.state.set_device(&expand.source, expand.device);
                    applied.insert(expand.source.clone());
                }
                // It never came to be, or was destroyed while the daemon was busy.
                _ => self.send_commands(
                    expand.daemon,
                    vec![Command::Destroy {
                        kind: expand.kind.as_str().into(),
                        id: expand.source.as_str().into(),
                    }],
                ),
            }
        }

        // What a daemon draws around something of others can say what that is on. Nobody should see it as it was.
        let again = self.on_another_device(&batch, &changes);
        if batch.rounds < MOST_ROUNDS && !again.is_empty() {
            batch.rounds += 1;
            batch.changes = changes;
            for planned in again {
                self.request_expansion(&mut batch, planned, 0);
            }
            if let Some(queue) = batch.from.and_then(|pid| self.output_queues.get_mut(&pid)) {
                queue.block();
            }
            self.pending_batches.push(batch);
            return;
        }
        let then = std::mem::take(&mut batch.then);

        // Types claimed while the batch was waiting.
        if batch.claims_epoch != self.claims_epoch {
            let created: Vec<QualifiedId> = changes.created.clone();
            self.expand_existing(created.iter(), false);
            // Whoever has claimed them has seen the old props.
            let mut changed: Vec<QualifiedId> = changes.touched.keys().cloned().collect();
            changed.retain(|id| !applied.contains(id) && !created.contains(id));
            self.expand_existing(changed.iter(), true);
        }

        self.publish(changes, batch.from);

        for (number, msg) in then {
            match msg {
                RouterMsg::Byo { from, commands } => {
                    self.handle_numbered(from, commands, Some(number));
                    self.tell_news();
                }
                msg => self.handle_now(msg),
            }
        }

        // Now that the objects exist, deliver what refers to them.
        if let Some(from) = batch.from
            && let Some(client) = self.client_name(from).map(str::to_owned)
        {
            for (cmd, _) in batch
                .commands
                .iter()
                .zip(&batch.early)
                .filter(|(_, early)| !**early)
            {
                self.deliver(from, &client, cmd);
            }
            if let Some(queue) = self.output_queues.get_mut(&from)
                && queue.is_blocked()
            {
                queue.unblock();
                for msg in queue.drain() {
                    self.handle_now(msg);
                }
            }
        }
    }

    /// The objects whose daemons were told that they are on another device than they are, after a batch. What such a daemon
    /// has made for one isn't among them, as it is asked about that when it answers.
    fn on_another_device(&mut self, batch: &PendingBatch, changes: &Changes) -> Vec<Planned> {
        let new = Devices::of(&self.state, &self.devices);
        let is_other = new != self.devices;
        self.devices = new;
        let mut ids: HashSet<&QualifiedId> = HashSet::new();
        if is_other {
            let all = self.state.iter().filter(|(_, o)| o.expansion.is_some());
            ids.extend(all.map(|(id, _)| id));
        } else {
            ids.extend(batch.received.iter().map(|(expand, _)| &expand.source));
            if !self.devices.is_same() {
                let is_about = |touch: &Touch| match touch {
                    Touch::Replace => true,
                    Touch::Patch(names) => names.contains("device") || names.contains("screen"),
                };
                let touched = changes.touched.iter().filter(|(_, touch)| is_about(touch));
                let touched: Vec<_> = touched.map(|(id, _)| id).collect();
                ids.extend(self.state.region(changes, &touched));
            }
        }
        let planned = |id: &QualifiedId| {
            let object = self.state.get(id)?;
            let expansion = object.expansion.as_ref()?;
            let kind = object.kind.as_type()?;
            let daemon = expansion.daemon;
            // Someone else is about to draw it, or it is asked for already.
            if self.claims.get(kind) != Some(&daemon) || self.latest_expand.contains_key(id) {
                return None;
            }
            let device = self.devices.place(&self.state, id)?;
            (expansion.device != device).then(|| Planned {
                daemon,
                source: id.clone(),
                kind: kind.to_owned(),
                props: object.props.clone(),
                replaced: false,
                inside: self.inside(id, daemon, &HashMap::new()),
                device,
            })
        };
        let mut found: Vec<Planned> = ids.into_iter().filter_map(planned).collect();
        let sources: HashSet<QualifiedId> = found.iter().map(|p| p.source.clone()).collect();
        found.retain(|planned| {
            let scope = |id: &QualifiedId| self.state.get(id).and_then(|o| o.scope.clone());
            let mut scopes = std::iter::successors(scope(&planned.source), scope);
            !scopes.any(|source| sources.contains(&source))
        });
        found.sort_by_cached_key(|p| (self.state.depth(&p.source), p.source.clone()));
        found
    }

    /// For each command, whether it refers to an existing object that a later one
    /// destroys. Everything else is delivered once the batch has been applied.
    fn precede_destroy(&self, author: Author, commands: &[Command]) -> Vec<bool> {
        let mut destroyed: HashSet<QualifiedId> = HashSet::new();
        let mut early: Vec<bool> = commands
            .iter()
            .rev()
            .map(|cmd| {
                let target = match cmd {
                    Command::Destroy { id, .. } => {
                        destroyed.extend(author.own_id(id));
                        return false;
                    }
                    _ if destroyed.is_empty() => return false,
                    Command::Event { id, .. } => id,
                    Command::Message { target, .. } => target,
                    Command::Request { targets, .. } if let Some(target) = targets.first() => {
                        target
                    }
                    _ => return false,
                };
                let mut next = QualifiedId::parse(&crate::id::qualify(author.name, target));
                while let Some(id) = next {
                    if destroyed.contains(&id) {
                        return self.state.get(&id).is_some();
                    }
                    next = self.state.get(&id).and_then(|o| o.parent.clone());
                }
                false
            })
            .collect();
        early.reverse();
        early
    }

    /// Route a command that refers to an object, rather than changing it.
    fn deliver(&mut self, from: ProcessId, client: &str, cmd: &Command) {
        match cmd {
            Command::Request {
                kind: RequestKind::Other(kind_name),
                seq,
                targets,
                props,
            } => {
                if let Some(target) = targets.first() {
                    self.handle_request(from, client, kind_name, *seq, target, props);
                }
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => self.handle_event(from, client, kind, *seq, id, props),
            Command::Message {
                kind,
                target,
                props,
                body,
            } => self.handle_message(from, client, kind, target, props, body),
            _ => {}
        }
    }

    /// Tell everyone concerned about changes to the tree by `actor`.
    fn publish(&mut self, changes: Changes, actor: Option<ProcessId>) {
        if changes.is_empty() {
            return;
        }
        // What is held back is in the tree already, so next to it one can't tell only a part of all that.
        let tops = match self.pending_batches.iter().any(|b| !b.changes.is_empty()) {
            true => self.state.tops(&changes),
            false => HashSet::new(),
        };
        let is_near = |held: &PendingBatch| {
            let is_new = |r: &Removed| self.state.get(&r.id).is_some();
            held.changes.removed.iter().any(is_new)
                || !self.state.tops(&held.changes).is_disjoint(&tops)
        };
        let mut held = self
            .pending_batches
            .iter()
            .filter(|b| !b.changes.is_empty());
        let mut all = match held.any(is_near) {
            true => self.take_held(),
            false => Vec::new(),
        };
        all.push((changes, actor));
        self.publish_all(&all);
    }

    /// Tell everyone about batches that are in the tree, but wait for daemons that were asked again.
    fn publish_held(&mut self) {
        let held = self.take_held();
        if !held.is_empty() {
            self.publish_all(&held);
        }
    }

    fn take_held(&mut self) -> Vec<(Changes, Option<ProcessId>)> {
        let held = self.pending_batches.iter_mut();
        let held = held.filter(|b| !b.changes.is_empty());
        held.map(|batch| {
            // The batch still needs to know what it has made.
            let rest = Changes {
                created: batch.changes.created.clone(),
                ..Changes::default()
            };
            (std::mem::replace(&mut batch.changes, rest), batch.from)
        })
        .collect()
    }

    /// The same for changes by several, of which observers hear at once.
    fn publish_all(&mut self, all: &[(Changes, Option<ProcessId>)]) {
        match all {
            [(only, _)] => self.update_views(only),
            _ => {
                let mut merged = Changes::default();
                all.iter().for_each(|(changes, _)| merged.merge(changes));
                self.update_views(&merged);
            }
        }
        for (changes, actor) in all {
            self.tell_removed(changes, *actor);
        }
    }

    fn update_views(&mut self, changes: &Changes) {
        // Most observers are only interested in a few types, such as `menu` or `clipboard`.
        let concerned = self.state.concerned(changes);
        let updates: Vec<(ProcessId, Vec<Command>)> = self
            .views
            .iter_mut()
            .filter(|(_, view)| view.concerns(&concerned))
            .map(|(pid, view)| (*pid, view.update(&self.state, changes)))
            .collect();
        for (pid, commands) in updates {
            self.send_commands(pid, commands);
        }
    }

    /// Owners and daemons hear about objects that `actor` destroyed.
    fn tell_removed(&mut self, changes: &Changes, actor: Option<ProcessId>) {
        let mut notices: IndexMap<ProcessId, Vec<Command>> = IndexMap::new();
        for removed in &changes.removed {
            let Some(kind) = removed.kind.as_type() else {
                continue;
            };
            let current = self.state.get(&removed.id);
            // The daemon rendering it, or that was about to.
            let daemon = match current {
                None => {
                    let asked = self.latest_expand.remove(&removed.id);
                    removed.daemon.or(asked.map(|(pid, _)| pid))
                }
                // It may have its state for the replacement by now.
                Some(new) => removed
                    .daemon
                    .filter(|d| new.expansion.as_ref().is_none_or(|e| e.daemon != *d)),
            };
            let owner =
                (Some(removed.owner) != actor && current.is_none()).then_some(removed.owner);
            let daemon = daemon.filter(|d| Some(*d) != owner);
            for pid in owner.into_iter().chain(daemon) {
                notices.entry(pid).or_default().push(Command::Destroy {
                    kind: kind.into(),
                    id: removed.id.as_str().into(),
                });
            }
        }
        for (pid, commands) in notices {
            self.send_commands(pid, commands);
        }
    }

    /// Ask for expansions of objects that are already in the tree, without
    /// holding anyone up. With `again`, also if their daemons were asked before.
    fn expand_existing<'a>(&mut self, ids: impl Iterator<Item = &'a QualifiedId>, again: bool) {
        let mut batch = PendingBatch {
            claims_epoch: self.claims_epoch,
            ..Default::default()
        };
        for id in ids {
            let Some(obj) = self.state.get(id) else {
                continue;
            };
            let Some(kind) = obj.kind.as_type() else {
                continue;
            };
            let Some(&daemon) = self.claims.get(kind) else {
                continue;
            };
            // A daemon's own controls are expanded only within its expansions.
            let is_asked = self.latest_expand.get(id).map(|(pid, _)| *pid) == Some(daemon);
            let is_drawn = obj.expansion.as_ref().is_some_and(|e| e.daemon == daemon);
            if (obj.owner == daemon && obj.scope.is_none()) || (!again && (is_drawn || is_asked)) {
                continue;
            }
            let planned = Planned {
                daemon,
                source: id.clone(),
                kind: kind.to_owned(),
                props: obj.props.clone(),
                replaced: false,
                inside: self.inside(id, daemon, &HashMap::new()),
                device: (self.devices).of_object(&self.state, id, &HashMap::new()),
            };
            self.request_expansion(&mut batch, planned, 0);
        }
        if !batch.waiting.is_empty() {
            self.pending_batches.push(batch);
        }
    }

    /// Stop waiting for some expansions, and finish batches that were only
    /// waiting for those.
    fn abandon_expansions(&mut self, abandon: impl Fn(&PendingExpand) -> bool) {
        let mut finished = Vec::new();
        for mut batch in std::mem::take(&mut self.pending_batches) {
            batch.waiting.retain(|expand| {
                let abandoned = abandon(expand);
                if abandoned
                    && self.latest_expand.get(&expand.source) == Some(&(expand.daemon, expand.seq))
                {
                    self.latest_expand.remove(&expand.source);
                }
                !abandoned
            });
            if batch.waiting.is_empty() {
                finished.push(batch);
            } else {
                self.pending_batches.push(batch);
            }
        }
        for batch in finished {
            self.finish_batch(batch);
        }
    }

    /// Release apps that have been waiting for a daemon for too long. To be
    /// called regularly.
    pub fn check_timeouts(&mut self, now: Instant) {
        let mut late = Vec::new();
        let mut finished = Vec::new();
        for mut batch in std::mem::take(&mut self.pending_batches) {
            let is_late = |e: &PendingExpand| now.duration_since(e.sent_at) >= EXPAND_TIMEOUT;
            let is_alone = batch.from.is_none()
                && batch.commands.is_empty()
                && batch.received.is_empty()
                && batch.waiting.len() == 1;
            if !is_alone && batch.waiting.iter().any(is_late) {
                // All of them, as the other answers are about objects that are only there once this is done.
                for expand in std::mem::take(&mut batch.waiting) {
                    if is_late(&expand) {
                        tracing::warn!("no answer to ?expand {} {}", expand.seq, expand.source);
                    }
                    late.push(PendingBatch {
                        waiting: vec![expand],
                        claims_epoch: batch.claims_epoch,
                        ..Default::default()
                    });
                }
            }
            if batch.waiting.is_empty() {
                finished.push(batch);
            } else {
                self.pending_batches.push(batch);
            }
        }
        self.pending_batches.extend(late);
        for batch in finished {
            self.finish_batch(batch);
        }
        self.permissions.save_if_due(now);
        self.tell_news();
        self.ping(now);
    }

    /// Ask processes that have been silent whether they still respond.
    fn ping(&mut self, now: Instant) {
        // Those that others depend on are asked even if they never had to answer.
        let handlers = self.claims.values().chain(self.handlers.values());
        for id in self.views.keys().chain(handlers) {
            if (self.processes.get(id)).is_some_and(|p| p.kind != ProcessKind::InProcess) {
                self.liveness.watch(*id, now);
            }
        }
        for id in self.liveness.check(now) {
            let seq = self.next_event_seq(id, PING);
            self.send_commands(id, byo_vec! { !{PING} {seq} _ });
        }
    }

    // -- Graphics and passthrough ---------------------------------------------

    /// The processes that observe a type.
    fn observers_of(&self, name: &str) -> Vec<ProcessId> {
        self.views
            .iter()
            .filter(|(_, view)| view.types().contains(name))
            .map(|(pid, _)| *pid)
            .collect()
    }

    /// Handle a graphics payload — remap image IDs and forward to `G` observers.
    fn handle_graphics(&mut self, from: ProcessId, raw: Vec<u8>) {
        let is_observer = (self.views.get(&from)).is_some_and(|v| v.types().contains("G"));
        if is_observer && let Some(again) = self.images.answer(from, &raw) {
            for (upload, again) in again {
                self.send_upload(from, &upload, again);
            }
            return;
        }
        let Some(RouterMsg::Graphics { raw, .. }) =
            self.hold_back(from, RouterMsg::Graphics { from, raw })
        else {
            return;
        };
        let mut payload = self.remap_graphics_ids(from, &raw).unwrap_or(raw);

        // Name images that aren't, or an observer would, with an ID that another
        // client's image may get here.
        if matches!(control_value(&payload, "a"), None | Some("t" | "T"))
            && control_value(&payload, "i").is_none()
            && !self.uploads.contains_key(&from)
        {
            let id = allocate(&mut self.next_global_image_id);
            self.graphics_maps.entry(from).or_default().unnamed.push(id);
            payload.splice(0..0, format!("i={id},").into_bytes());
        }

        // "Delete all" means all of this client's images.
        if let Some(delete) = delete_all(&payload) {
            let ids: Vec<u32> = self
                .graphics_maps
                .get(&from)
                .map_or(Vec::new(), GraphicsIdMap::ids);
            for id in ids {
                let payload = format!("a=d,d={delete},i={id},q=2").into_bytes();
                if let Some(command) = images::command(&payload) {
                    self.images.delete(&command);
                }
                self.forward_graphics(from, payload);
            }
            return;
        }

        let command = images::command(&payload);
        if let Some(command) = &command {
            if images::is_reference(command) {
                // Whoever gets it can perhaps open more than the client.
                tracing::warn!("images can only be sent directly (pid={})", from.0);
                return;
            }
            self.images.delete(command);
        }

        // Observers get the parts of an upload together: later ones don't say
        // which image they are for, so they can't be mixed with another client's.
        let more = match control_value(&payload, "m") {
            Some("1") => true,
            Some(_) => false,
            None if command.as_ref().is_some_and(images::is_upload) => false,
            None => {
                // Not part of an upload.
                return self.forward_graphics(from, payload);
            }
        };
        let parts = self.uploads.entry(from).or_default();
        // The start of a new upload means the previous one was given up.
        if !parts.is_empty() && control_value(&payload, "a").is_some_and(|a| a != "f") {
            // Later parts may repeat what the first one says, but not contradict it.
            let continues = control_value(&parts[0], "i") == control_value(&payload, "i")
                && ["f", "s", "v", "t", "o"].iter().all(|key| {
                    let value = control_value(&payload, key);
                    value.is_none() || value == control_value(&parts[0], key)
                });
            if !continues {
                parts.clear();
            }
        }
        parts.push(payload);
        if parts.iter().map(Vec::len).sum::<usize>() > MAX_UPLOAD {
            tracing::warn!("discarding oversized image upload from pid={}", from.0);
            self.uploads.remove(&from);
        } else if !more {
            let parts = self.uploads.remove(&from).unwrap_or_default();
            let first = images::command(&parts[0]).filter(images::is_upload);
            if let Some(id) = first.and_then(|c| c.image_id) {
                let upload = self.images.add(from, id, parts);
                let target = self.passthrough_target(from);
                return self.forward_graphics_to(from, target, Graphics::Upload(upload));
            }
            for part in parts {
                self.forward_graphics(from, part);
            }
        }
    }

    fn forward_graphics(&mut self, from: ProcessId, payload: Vec<u8>) {
        let target = self.passthrough_target(from);
        self.forward_graphics_to(from, target, Graphics::Other(Arc::new(payload)));
    }

    /// Send graphics to the `G` observers. Images are shown in the tty that the
    /// client's passthrough goes to.
    fn forward_graphics_to(&mut self, from: ProcessId, target: String, graphics: Graphics) {
        let observers = self.observers_of("G");
        if observers.is_empty() {
            // No G observer yet — buffer for replay when one subscribes.
            self.pending_graphics.push((from, target, graphics));
            return;
        }
        for pid in observers {
            if pid != from {
                self.switch_target(pid, &target);
                match &graphics {
                    Graphics::Upload(upload) => self.send_upload(pid, upload, false),
                    Graphics::Other(payload) => {
                        self.send_to(pid, WriteMsg::Graphics(Arc::clone(payload)));
                    }
                }
            }
        }
    }

    fn send_upload(&mut self, to: ProcessId, upload: &Arc<Upload>, again: bool) {
        for payload in self.images.payloads(to, upload, again) {
            self.send_to(to, WriteMsg::Graphics(payload));
        }
    }

    /// Send all images to an observer that is new, except those that are still pending.
    fn send_images(&mut self, to: ProcessId) {
        for upload in self.images.for_new(to) {
            let is_pending = self.pending_graphics.iter().any(
                |(.., graphics)| matches!(graphics, Graphics::Upload(u) if Arc::ptr_eq(u, &upload)),
            );
            if !is_pending {
                self.send_upload(to, &upload, true);
            }
        }
    }

    /// Flush buffered graphics payloads to newly-registered `G` observers.
    fn flush_pending_graphics(&mut self) {
        if !self.pending_graphics.is_empty() && !self.observers_of("G").is_empty() {
            for (from, target, payload) in std::mem::take(&mut self.pending_graphics) {
                self.forward_graphics_to(from, target, payload);
            }
        }
    }

    /// Remap `i=` and `I=` in a kitty graphics payload using per-client tables.
    fn remap_graphics_ids(&mut self, from: ProcessId, raw: &[u8]) -> Option<Vec<u8>> {
        let next_id = &mut self.next_global_image_id;
        let next_num = &mut self.next_global_image_number;
        let map = self.graphics_maps.entry(from).or_default();

        byo::kitty_gfx::rewrite_ids(
            raw,
            |local_id| {
                *map.id_map
                    .entry(local_id)
                    .or_insert_with(|| allocate(next_id))
            },
            |local_num| {
                *map.number_map
                    .entry(local_num)
                    .or_insert_with(|| allocate(next_num))
            },
        )
    }

    /// Whether that is a global ID of another client's image, and not one that this one uses
    /// itself.
    fn is_of_other(&self, from: ProcessId, id: u32) -> bool {
        let is_own = self
            .graphics_maps
            .get(&from)
            .is_some_and(|m| m.id_map.contains_key(&id));
        id >= FIRST_GLOBAL_IMAGE
            && !is_own
            && self
                .graphics_maps
                .values()
                .any(|m| m.id_map.values().any(|i| *i == id))
    }

    /// Make `$img(N)` and `$buf(id)` references in props refer to the client's own images
    /// and buffers. Images in `global` are not the client's, but were passed to it.
    ///
    /// Images of others stay as they are, so that a panel can show those of objects that it
    /// observes.
    ///
    /// An image that hasn't been uploaded gets its global ID now, so it works
    /// once it is, and never shows another client's.
    ///
    /// `$view(id)` in a `background-image` is what another view looks like. If that is someone else's, one has to
    /// be allowed `ask view?picture`. Nothing is shown otherwise.
    fn localize_references(&mut self, from: ProcessId, props: &mut [Prop], global: &HashSet<u32>) {
        let has_any = |p: &Prop| matches!(p, Prop::Value { value, .. } if value.contains('$'));
        if !props.iter().any(has_any) {
            return;
        }
        let client = self.processes.get(&from).map(|p| p.name.clone());
        let client = client.unwrap_or_default();
        for prop in props {
            let Prop::Value { key, value } = prop else {
                continue;
            };
            let is_background = *key == *"background-image";
            let replaced = byo::vars::replace(value, |var| {
                if var.name == "view" && is_background {
                    let id = crate::id::qualify(&client, var.args.trim());
                    let owner = id.split_once(':').map_or("", |(owner, _)| owner);
                    let may =
                        owner == client || self.may(from, Action::Ask, "view", PICTURE, owner);
                    // Without anything in its place, what is around it could become another one that nobody
                    // has looked at.
                    let id = if may { id } else { String::new() };
                    return Some(format!("$view({id})"));
                }
                if matches!(var.name, "buf" | "font") {
                    let id = crate::id::qualify(&client, var.args.trim());
                    return Some(format!("${}({id})", var.name));
                }
                if var.name != "img" {
                    return None;
                }
                let mut entries = byo::vars::parse_img_args(var.args)?;
                for entry in &mut entries {
                    if !global.contains(&entry.id) && !self.is_of_other(from, entry.id) {
                        let map = self.graphics_maps.entry(from).or_default();
                        let next = &mut self.next_global_image_id;
                        entry.id = *map.id_map.entry(entry.id).or_insert_with(|| allocate(next));
                    }
                }
                Some(format!("$img({})", byo::vars::format_img_args(&entries)))
            });
            if let std::borrow::Cow::Owned(new) = replaced {
                *value = ByteStr::from(new);
            }
        }
    }

    /// Handle passthrough bytes — forward to `tty` observers, for the tty the
    /// client has redirected to.
    fn handle_passthrough(&mut self, from: ProcessId, raw: Vec<u8>) {
        let Some(RouterMsg::Passthrough { raw, .. }) =
            self.hold_back(from, RouterMsg::Passthrough { from, raw })
        else {
            return;
        };
        let target = self.passthrough_target(from);
        if target.is_empty() {
            return; // Discarded.
        }
        self.forward_passthrough(from, target, raw);
    }

    /// Send passthrough to the `tty` observers, preceded by a `#redirect` for
    /// those that were last sent something for another target.
    fn forward_passthrough(&mut self, from: ProcessId, target: String, raw: Vec<u8>) {
        let observers = self.observers_of("tty");
        if observers.is_empty() {
            // No tty observer yet — buffer target + data for replay.
            self.pending_passthrough.push((from, target, raw));
            return;
        }
        let raw = Arc::new(raw);
        for pid in observers {
            if pid == from {
                continue;
            }
            self.switch_target(pid, &target);
            self.send_to(pid, WriteMsg::Passthrough(Arc::clone(&raw)));
        }
    }

    /// The tty a client's passthrough goes to: `/` for the root tty, or empty to
    /// discard it.
    fn passthrough_target(&self, from: ProcessId) -> String {
        let target = self.passthrough_targets.get(&from);
        target.map_or("/", |t| t).to_owned()
    }

    /// Make sure that what is sent next to a `tty` observer goes to `target`.
    fn switch_target(&mut self, pid: ProcessId, target: &str) {
        let current = self.forwarded_targets.get(&pid).map_or("/", |t| t);
        if current == target
            || target.is_empty()
            || !self
                .views
                .get(&pid)
                .is_some_and(|v| v.types().contains("tty"))
        {
            return;
        }
        self.send_commands(
            pid,
            if target == "/" {
                byo_vec! { #unredirect }
            } else {
                byo_vec! { #redirect {target} }
            },
        );
        self.forwarded_targets.insert(pid, target.to_owned());
    }

    /// Flush buffered passthrough payloads to newly-registered `tty` observers.
    fn flush_pending_passthrough(&mut self) {
        if !self.pending_passthrough.is_empty() && !self.observers_of("tty").is_empty() {
            for (from, target, raw) in std::mem::take(&mut self.pending_passthrough) {
                self.forward_passthrough(from, target, raw);
            }
        }
    }

    // -- Connections and subscriptions ----------------------------------------

    /// Handle a process disconnecting.
    fn handle_disconnect(&mut self, process: ProcessId) {
        if !self.processes.contains_key(&process) {
            return;
        }

        // Nothing will come from it any more, so stop waiting. Types it claimed
        // are free again; their objects are expanded when a daemon next claims
        // them.
        self.claims.retain(|_, pid| *pid != process);
        self.claims_epoch += 1;
        self.abandon_expansions(|expand| expand.daemon == process);

        // Its last output may still be held back behind other daemons.
        if self
            .hold_back(process, RouterMsg::Disconnected { process })
            .is_none()
        {
            return;
        }
        tracing::info!(
            "process disconnected: {}",
            self.client_name(process).unwrap_or_default()
        );

        self.views.shift_remove(&process);
        self.forwarded_targets.remove(&process);
        self.publish_held();
        let mut changes = Changes::default();
        self.state.remove_process(process, &mut changes);
        self.publish(changes, Some(process));

        self.handlers.retain(|_, pid| *pid != process);
        for tappers in self.taps.values_mut() {
            tappers.retain(|pid| *pid != process);
        }
        self.taps.retain(|_, v| !v.is_empty());

        self.expand_seqs.remove(&process);
        self.event_seqs.retain(|(pid, _), _| *pid != process);
        self.request_seqs.retain(|(pid, _), _| *pid != process);

        // Nobody is left to answer these, or to be answered.
        self.pending_acks.retain(|_, ack| ack.sender != process);
        self.pending_responses
            .retain(|_, resp| resp.sender != process);
        let acks = self.pending_acks.extract_if(|(pid, ..), _| *pid == process);
        let mut acks: Vec<_> = acks.map(|((_, kind, _), a)| (a, kind)).collect();
        acks.sort_by_key(|(ack, _)| ack.sender_seq);
        for (ack, kind) in acks {
            let seq = ack.sender_seq;
            let not_handled = byo_vec! { !ack {kind} {seq} handled=false };
            self.send_to(ack.sender, WriteMsg::Byo(Arc::new(not_handled)));
        }
        let responses = (self.pending_responses).extract_if(|(pid, ..), _| *pid == process);
        let mut responses: Vec<_> = responses.map(|((_, kind, _), r)| (r, kind)).collect();
        responses.sort_by_key(|(response, _)| response.sender_seq);
        for (response, kind) in responses {
            self.send_request_error(response.sender, &kind, response.sender_seq);
        }

        self.output_queues.remove(&process);
        self.passthrough_targets.remove(&process);

        // Delete all images owned by this process.
        self.uploads.remove(&process);
        self.images.remove_process(process);
        self.pending_graphics.retain(|(pid, ..)| *pid != process);
        if let Some(map) = self.graphics_maps.remove(&process)
            && !self.observers_of("G").is_empty()
        {
            for id in map.ids() {
                self.forward_graphics(process, format!("a=d,d=I,i={id},q=2").into_bytes());
            }
        }

        self.liveness.forget(process);
        self.permissions.forget(process);
        self.touched.remove(&process);
        self.name_to_id.retain(|_, pid| *pid != process);
        self.processes.remove(&process);
    }

    /// Handle a `#claim` pragma — claim ownership of a type (fire-and-forget).
    fn handle_claim(&mut self, from: ProcessId, client: &str, target_type: &str) {
        tracing::info!("{client} claims type '{target_type}'");
        if let Some(previous) = self.claims.insert(target_type.to_owned(), from)
            && previous != from
        {
            tracing::warn!("{client} takes over type '{target_type}'");
            self.abandon_expansions(|e| e.daemon == previous && e.kind == target_type);
        }
        self.claims_epoch += 1;
        self.claimed.push(target_type.to_owned());
    }

    /// Expand the objects that are already there, outermost first. A daemon that claims several types at once gets
    /// to know which of them are in others that it renders.
    fn expand_claimed(&mut self) {
        let types = std::mem::take(&mut self.claimed);
        if types.is_empty() {
            return;
        }
        let is_one = |kind: &str| types.iter().any(|t| t == kind);
        let mut ids: Vec<(usize, QualifiedId)> = self
            .state
            .iter()
            .filter(|(_, o)| o.kind.as_type().is_some_and(is_one))
            .map(|(id, _)| (self.state.depth(id), id.clone()))
            .collect();
        ids.sort();
        self.expand_existing(ids.iter().map(|(_, id)| id), false);
    }

    /// Handle a `#unclaim` pragma — release claim on a type (fire-and-forget).
    fn handle_unclaim(&mut self, from: ProcessId, client: &str, target_type: &str) {
        tracing::info!("{client} unclaims type '{target_type}'");
        if self.claims.get(target_type) == Some(&from) {
            self.claims.remove(target_type);
            self.claims_epoch += 1;
            self.abandon_expansions(|e| e.daemon == from && e.kind == target_type);
        }
    }

    /// Register a handler for a (type, request) pair.
    fn register_handler(
        &mut self,
        from: ProcessId,
        client: &str,
        type_name: &str,
        request_kind: &str,
    ) {
        if RequestKind::is_reserved(request_kind) {
            tracing::warn!(
                "{client} #handle: rejecting reserved request kind '{request_kind}' — use #claim instead"
            );
            return;
        }
        tracing::info!("{client} registers handler for {type_name}?{request_kind}");
        self.handlers
            .insert((type_name.to_owned(), request_kind.to_owned()), from);
    }

    /// Unregister a handler for a (type, request) pair.
    fn unregister_handler(
        &mut self,
        from: ProcessId,
        client: &str,
        type_name: &str,
        request_kind: &str,
    ) {
        if self.lookup_handler(type_name, request_kind) == Some(from) {
            tracing::info!("{client} unregisters handler for {type_name}?{request_kind}");
            self.handlers
                .remove(&(type_name.to_owned(), request_kind.to_owned()));
        }
    }

    /// Look up a handler by borrowed key, avoiding allocation for HashMap lookup.
    fn lookup_handler(&self, type_name: &str, request_kind: &str) -> Option<ProcessId> {
        // Linear scan avoids allocating owned Strings for HashMap::get.
        // The handlers map is expected to be small (tens of entries).
        self.handlers
            .iter()
            .find(|((t, r), _)| t == type_name && r == request_kind)
            .map(|(_, &pid)| pid)
    }

    /// Register a tap for a (type, event) pair. Plural — multiple processes can tap.
    fn register_tap(&mut self, from: ProcessId, client: &str, type_name: &str, event_kind: &str) {
        tracing::info!("{client} taps {type_name}!{event_kind}");
        let entry = self
            .taps
            .entry((type_name.to_owned(), event_kind.to_owned()))
            .or_default();
        if !entry.contains(&from) {
            entry.push(from);
        }
    }

    /// Unregister a tap for a (type, event) pair.
    fn unregister_tap(&mut self, from: ProcessId, client: &str, type_name: &str, event_kind: &str) {
        tracing::info!("{client} untaps {type_name}!{event_kind}");
        // Linear scan avoids allocating owned Strings (consistent with lookup_taps).
        if let Some((_, entry)) = self
            .taps
            .iter_mut()
            .find(|((t, e), _)| t == type_name && e == event_kind)
        {
            entry.retain(|&pid| pid != from);
        }
        self.taps.retain(|_, v| !v.is_empty());
    }

    /// Look up all tappers for a (type_name, event_kind) pair.
    fn lookup_taps(&self, type_name: &str, event_kind: &str) -> &[ProcessId] {
        // Linear scan avoids allocating owned Strings for HashMap::get.
        // The taps map is expected to be small.
        self.taps
            .iter()
            .find(|((t, e), _)| t == type_name && e == event_kind)
            .map(|(_, v)| v.as_slice())
            .unwrap_or(&[])
    }

    /// Walk the rendering and contents of `qid` breadth-first, looking for an
    /// object whose type has an explicit handler for `request_kind`. Returns that object, too.
    fn resolve_handler(
        &self,
        qid: &QualifiedId,
        request_kind: &str,
    ) -> Option<(ProcessId, QualifiedId)> {
        let mut queue: VecDeque<&QualifiedId> = VecDeque::from([qid]);
        while let Some(id) = queue.pop_front() {
            let Some(obj) = self.state.get(id) else {
                continue;
            };
            if id != qid
                && let Some(kind) = obj.kind.as_type()
                && let Some(pid) = self.lookup_handler(kind, request_kind)
            {
                return Some((pid, id.clone()));
            }
            queue.extend(obj.expansion.iter().flat_map(|e| &e.roots));
            queue.extend(&obj.children);
        }
        None
    }

    /// Resolve the target process for a custom request using 3-tier strategy.
    ///
    /// Returns `None` if no suitable handler is found or all candidates are
    /// the sender (to prevent routing back to self, except for data). With the last
    /// tier, the request is about the object that was found, as the handler only
    /// knows that one.
    fn resolve_request_handler(
        &self,
        from: ProcessId,
        obj_type: &str,
        owner_pid: ProcessId,
        qid: &QualifiedId,
        request_kind: &str,
    ) -> Option<(ProcessId, Option<QualifiedId>)> {
        // Tier 1: Explicit handler for (obj_type, request_kind).
        if let Some(pid) = self.lookup_handler(obj_type, request_kind)
            && pid != from
        {
            return Some((pid, None));
        }

        // Where something is that a daemon has drawn, such as a button, its owner can't know.
        let is_drawn = || self.state.get(qid).is_some_and(|o| o.expansion.is_some());
        if request_kind == MEASURE
            && is_drawn()
            && let Some((pid, found)) = self.resolve_handler(qid, request_kind)
            && pid != from
        {
            return Some((pid, Some(found)));
        }

        // Tier 2: Owner of the target object. One can also paste what one has copied oneself.
        let is_data = is_data(obj_type);
        if owner_pid != from || is_data {
            return Some((owner_pid, None));
        }

        // Tier 3: BFS fallback through expansion children.
        self.resolve_handler(qid, request_kind)
            .filter(|(pid, _)| *pid != from)
            .map(|(pid, found)| (pid, Some(found)))
    }

    /// Route an event to the owner of the target object.
    ///
    /// Qualifies the target ID, looks up the owner in the state tree,
    /// remaps the sequence number per-destination, and forwards with
    /// the dequalified target ID.
    /// Nobody has to know what others draw for their objects. So if the `target` of an event is
    /// in something that a daemon has drawn, it becomes the object that it was drawn for.
    fn retarget(&self, receiver: ProcessId, props: &[Prop]) -> Vec<Prop> {
        let mut props = props.to_vec();
        let target = props.iter_mut().find_map(|p| match p {
            Prop::Value { key, value } if *key == "target" => Some(value),
            _ => None,
        });
        if let Some(target) = target
            && let Some(id) = QualifiedId::parse(target)
            && let Some(drawn_for) = self.state.drawn_for(&id, receiver)
        {
            *target = drawn_for.to_string().into();
        }
        props
    }

    /// Nobody gets this event, so whoever has sent it shouldn't wait.
    fn deny_event(&mut self, from: ProcessId, kind: &EventKind, seq: u64) {
        let kind = kind.as_str();
        let not_handled = byo_vec! { !ack {kind} {seq} handled=false };
        self.send_to(from, WriteMsg::Byo(Arc::new(not_handled)));
    }

    fn handle_event(
        &mut self,
        from: ProcessId,
        client: &str,
        kind: &EventKind,
        seq: u64,
        id: &str,
        props: &[Prop],
    ) {
        use crate::id::{dequalify, qualify};

        let qualified_id = qualify(client, id);
        let qid = match QualifiedId::parse(&qualified_id) {
            Some(q) => q,
            None => {
                tracing::warn!("handle_event: can't qualify {id} from {client}");
                return;
            }
        };

        // Look up the owner and type of this object in the state tree.
        let (target_pid, obj_type) = match self.state.get(&qid) {
            Some(obj) => (obj.owner, obj.kind.as_type().map(|s| s.to_owned())),
            None => {
                // Whoever draws it can know it before it is there, as others haven't answered yet.
                let number = self.held + 1;
                if let Some(batch) = self.batch_that_makes(&qid) {
                    let event = Command::Event {
                        kind: kind.clone(),
                        seq,
                        id: qualified_id.into(),
                        props: props.to_vec(),
                    };
                    let commands = vec![event];
                    batch.have_wait(number, RouterMsg::Byo { from, commands });
                    self.held = number;
                    return;
                }
                tracing::warn!(
                    "handle_event: {qid} not in state tree (event={} from={client})",
                    kind.as_str()
                );
                self.deny_event(from, kind, seq);
                return;
            }
        };

        // Don't route events back to the sender.
        if target_pid == from {
            tracing::warn!("handle_event: dropping {qid} — target_pid == from ({client})");
            self.deny_event(from, kind, seq);
            return;
        }

        let of = qid.client();
        let kind_of_object = obj_type.as_deref().unwrap_or_default();
        let is_for_people = self.is_only_for_people(from, &qid);
        if is_for_people && !self.renders(from, obj_type.as_deref()) {
            tracing::warn!("'{client}' may not send events to {qid}, which is only for people");
        }
        if !self.renders(from, obj_type.as_deref())
            && (is_for_people
                || self.check(from, Action::Event, kind_of_object, kind.as_str(), of, None)
                    != Verdict::Yes)
        {
            self.deny_event(from, kind, seq);
            return;
        }

        // Apps can't say that someone has done something in another one.
        let is_app = |p: &Process| p.access.app.is_some() || p.kind == ProcessKind::Attached;
        if is_by_hand(kind, props) && !self.processes.get(&from).is_some_and(is_app) {
            self.touched.insert(target_pid, Instant::now());
        }

        // Get the destination's client name for dequalification.
        let dest_client = match self.client_name(target_pid) {
            Some(n) => n.to_owned(),
            None => return,
        };

        let event_type = kind.as_str();
        let remapped_seq = self.next_event_seq(target_pid, event_type);
        let dequalified_target = dequalify(&dest_client, &qualified_id);
        let props = self.retarget(target_pid, props);

        tracing::debug!(
            "handle_event: routing {event_type}({seq}) {qid} → pid={} as {event_type}({remapped_seq}) {dequalified_target}",
            target_pid.0
        );

        // Build event command with remapped seq and dequalified target.
        self.send_to(
            target_pid,
            WriteMsg::Byo(Arc::new(byo_vec! {
                !{event_type} {remapped_seq} {dequalified_target} {..props}
            })),
        );

        // Store PendingAck for the return trip.
        self.pending_acks.insert(
            (target_pid, event_type.to_owned(), remapped_seq),
            PendingAck {
                sender: from,
                sender_seq: seq,
            },
        );

        // --- Tap fan-out: send read-only copies to tapping processes ---
        if let Some(ref obj_type) = obj_type
            && !(is_typing(kind) && self.is_secret(&qid))
        {
            let tappers: Vec<ProcessId> = self
                .lookup_taps(obj_type, event_type)
                .iter()
                .copied()
                .filter(|&pid| pid != from && pid != target_pid)
                .collect();
            if !tappers.is_empty() {
                let tap_msg = WriteMsg::Byo(Arc::new(byo_vec! {
                    !{event_type} {seq} {&qualified_id} tap {..props}
                }));
                for tapper_pid in tappers {
                    self.send_to(tapper_pid, tap_msg.clone());
                }
            }
        }
    }

    /// Route an ACK back to the original event sender.
    ///
    /// Looks up the pending ACK by (from, event_type, seq), remaps back
    /// to the original sender's sequence number, and forwards.
    fn handle_ack(&mut self, from: ProcessId, kind: &EventKind, seq: u64, props: &[Prop]) {
        let event_type = kind.as_str().to_owned();
        let pending = self.pending_acks.remove(&(from, event_type.clone(), seq));

        let Some(pending) = pending else {
            tracing::warn!(
                "handle_ack: no pending ACK for {}({seq}) from pid={}",
                event_type,
                from.0
            );
            return;
        };

        tracing::debug!(
            "handle_ack: routing {}({seq}) from pid={} → pid={} as {}({})",
            event_type,
            from.0,
            pending.sender.0,
            event_type,
            pending.sender_seq
        );

        // Build ACK command with the original sender's seq.
        let ack_seq = pending.sender_seq;
        self.send_to(
            pending.sender,
            WriteMsg::Byo(Arc::new(byo_vec! {
                !ack {event_type} {ack_seq} {..props}
            })),
        );
    }

    /// Whether a request or message may go to an object, and the permission that it takes, if
    /// people decide about that. Everything that isn't its own is checked here.
    fn may_ask(
        &mut self,
        from: ProcessId,
        client: &str,
        kind: &str,
        target: &str,
        held: Command,
    ) -> (Verdict, Option<String>) {
        let id = QualifiedId::parse(&crate::id::qualify(client, target));
        let found = id.and_then(|id| {
            let object = self.state.get(&id)?;
            Some((object.kind.as_type()?.to_owned(), object.owner, id))
        });
        let Some((obj_type, owner, id)) = found else {
            return (Verdict::No, None);
        };
        // What is on the screen belongs to everyone, even where a view of its own is.
        let renders = self.renders(from, Some(&obj_type));
        let is_own = owner == from || renders;
        // A field of its own that someone else draws would tell the app what it has pasted.
        let pastes = is_own && !renders && !is_data(&obj_type) && can_paste(&held);
        if is_own && !pastes && kind != SCREENSHOT {
            return (Verdict::Yes, None);
        }
        if !is_own && kind != MEASURE && self.is_only_for_people(from, &id) {
            tracing::warn!("'{client}' may not ask {kind} of {id}, which is only for people");
            return (Verdict::No, None);
        }
        let of = id.client();
        let (what, kind) = match pastes {
            true => (CLIPBOARD, PASTE),
            false => (&*obj_type, kind),
        };
        let covering = self.permissions.covering(Action::Ask, what, kind, of);
        let permission = covering.map(|k| k.name.clone());
        let verdict = self.check(from, Action::Ask, what, kind, of, Some(held));
        (verdict, permission)
    }

    /// Route a custom request using 3-tier strategy:
    /// 1. Explicit handler: `handlers[(obj_type, request_kind)]`
    /// 2. Owner: the process that created the target object
    /// 3. BFS fallback: walk expansion children for a handler match, which is the target then
    ///
    /// Resolve the handler for a dot-command (request or message) targeting an object.
    ///
    /// Qualifies the target ID, looks up the object in the state tree,
    /// and uses the 3-tier handler resolution to find the destination process.
    /// Returns `(target_pid, dest_client, dequalified_target)` on success.
    fn resolve_dot_target(
        &self,
        from: ProcessId,
        client: &str,
        kind: &str,
        target: &str,
        props: &[Prop],
    ) -> Option<(ProcessId, String, String)> {
        use crate::id::{dequalify, qualify};

        let qualified_id = qualify(client, target);
        let qid = QualifiedId::parse(&qualified_id)?;

        let obj = self.state.get(&qid)?;

        let obj_type = obj.kind.as_type()?;
        let owner_pid = obj.owner;
        let (mut target_pid, found) =
            self.resolve_request_handler(from, obj_type, owner_pid, &qid, kind)?;
        let qualified_id = match found {
            Some(found) => found.to_string(),
            None => qualified_id,
        };
        // Where several compositors handle the same, the one whose seat it is about
        // has to.
        if self.lookup_handler(obj_type, kind) == Some(target_pid)
            && let Some(compositor) = self.seat_compositor(props, obj, &qid)
            && self.observes(target_pid, "seat")
        {
            target_pid = compositor;
        }

        let dest_client = self.client_name(target_pid)?.to_owned();
        let dequalified_target = dequalify(&dest_client, &qualified_id).to_owned();

        Some((target_pid, dest_client, dequalified_target))
    }

    fn observes(&self, process: ProcessId, kind: &str) -> bool {
        let view = self.views.get(&process);
        view.is_some_and(|v| v.types().contains(kind))
    }

    /// The compositor that made the seat which a command with `props` is about, or
    /// else the seat that its target, such as a keyboard, belongs to. Other clients
    /// can make seats too, and it is up to the handler what to do with those.
    fn seat_compositor(
        &self,
        props: &[Prop],
        target: &Object,
        target_id: &QualifiedId,
    ) -> Option<ProcessId> {
        let named = props.iter().find_map(|p| match p {
            Prop::Value { key, value } if key == "seat" => Some(value.to_string()),
            _ => None,
        });
        let of_target = || match target.props.get("seat") {
            Some(PropValue::Str(seat)) => Some(crate::id::qualify(target_id.client(), seat)),
            _ => None,
        };
        let seat = QualifiedId::parse(&named.or_else(of_target)?)?;
        let owner = self.state.get(&seat)?.owner;
        self.observes(owner, "seat").then_some(owner)
    }

    fn handle_request(
        &mut self,
        from: ProcessId,
        client: &str,
        kind_name: &str,
        seq: u64,
        target: &str,
        props: &[Prop],
    ) {
        let held = Command::Request {
            kind: RequestKind::Other(kind_name.into()),
            seq,
            targets: vec![target.into()],
            props: props.to_vec(),
        };
        let (verdict, permission) = self.may_ask(from, client, kind_name, target, held);
        let found = match verdict {
            Verdict::Ask => return,
            Verdict::No => None,
            Verdict::Yes => self.resolve_dot_target(from, client, kind_name, target, props),
        };
        let Some((target_pid, _, dequalified_target)) = found else {
            let choice = permission.and_then(|p| self.has_choice(from, &p));
            match choice {
                Some(false) => self.send_error(from, kind_name, seq, "not-allowed"),
                _ => self.send_request_error(from, kind_name, seq),
            }
            return;
        };

        let remapped_seq = self.next_request_seq(target_pid, kind_name);

        self.send_to(
            target_pid,
            WriteMsg::Byo(Arc::new(byo_vec! {
                ?{kind_name} {remapped_seq} {&dequalified_target} {..props}
            })),
        );

        self.pending_responses.insert(
            (target_pid, kind_name.to_owned(), remapped_seq),
            PendingResponse {
                sender: from,
                sender_seq: seq,
                permission,
            },
        );
    }

    /// Answer a request that nobody can handle, so that the sender isn't left waiting.
    fn send_request_error(&self, to: ProcessId, kind_name: &str, seq: u64) {
        self.send_error(to, kind_name, seq, "unhandled");
    }

    fn send_error(&self, to: ProcessId, kind_name: &str, seq: u64, error: &'static str) {
        self.send_to(
            to,
            WriteMsg::Byo(Arc::new(vec![Command::Response {
                kind: ResponseKind::Other(ByteStr::from(kind_name)),
                seq,
                props: vec![Prop::val("error", error)],
                body: None,
            }])),
        );
    }

    /// Route a standalone message to the appropriate handler.
    ///
    /// Like request routing but fire-and-forget: no seq remapping, no
    /// pending response tracking. Uses the same 3-tier handler resolution.
    fn handle_message(
        &mut self,
        from: ProcessId,
        client: &str,
        kind: &MessageKind,
        target: &str,
        props: &[Prop],
        body: &Option<Vec<Command>>,
    ) {
        let held = Command::Message {
            kind: kind.clone(),
            target: target.into(),
            props: props.to_vec(),
            body: body.clone(),
        };
        if self.may_ask(from, client, kind.as_str(), target, held).0 != Verdict::Yes {
            return;
        }
        let Some((target_pid, _, dequalified_target)) =
            self.resolve_dot_target(from, client, kind.as_str(), target, props)
        else {
            return;
        };

        self.send_to(
            target_pid,
            WriteMsg::Byo(Arc::new(vec![Command::Message {
                kind: kind.clone(),
                target: dequalified_target.into(),
                props: props.to_vec(),
                body: body.clone(),
            }])),
        );
    }

    /// Route a custom response back to the original request sender.
    ///
    /// Same pattern as ACK routing: look up pending response, remap seq,
    /// forward to original sender.
    fn handle_response(
        &mut self,
        from: ProcessId,
        kind_name: &str,
        seq: u64,
        props: &[Prop],
        body: &Option<Vec<Command>>,
    ) {
        let kind_owned = kind_name.to_owned();
        let pending = self
            .pending_responses
            .remove(&(from, kind_owned.clone(), seq));

        let Some(pending) = pending else {
            return; // Stale or unknown response — drop silently
        };

        let response_cmds = vec![Command::Response {
            kind: ResponseKind::Other(ByteStr::from(kind_name)),
            seq: pending.sender_seq,
            props: props.to_vec(),
            body: body.clone(),
        }];

        self.send_to(pending.sender, WriteMsg::Byo(Arc::new(response_cmds)));
    }

    /// Who has sent a request that `handler` got, and hasn't answered yet.
    pub fn who_asked(&self, handler: ProcessId, kind: &str, seq: u64) -> Option<ProcessId> {
        let request = (handler, kind.to_owned(), seq);
        self.pending_responses.get(&request).map(|r| r.sender)
    }

    fn send_commands(&self, target: ProcessId, commands: Vec<Command>) {
        if !commands.is_empty() {
            self.send_to(target, WriteMsg::Byo(Arc::new(commands)));
        }
    }

    /// Send a message to a process.
    ///
    /// Uses an unbounded channel so this never blocks the router loop.
    /// The writer task provides natural backpressure via pipe writes.
    fn send_to(&self, target: ProcessId, msg: WriteMsg) {
        if let Some(process) = self.processes.get(&target) {
            let _ = process.tx.send(msg);
        }
    }

    /// Get the next expand sequence number for a subscriber.
    fn next_expand_seq(&mut self, subscriber: ProcessId) -> u64 {
        self.liveness.expects_answer(subscriber);
        let seq = self.expand_seqs.entry(subscriber).or_insert(0);
        let current = *seq;
        *seq += 1;
        current
    }

    /// Get the next event sequence number for a (destination, event_type) pair.
    fn next_event_seq(&mut self, target: ProcessId, event_type: &str) -> u64 {
        if event_type != PING {
            self.liveness.expects_answer(target);
        }
        let seq = self
            .event_seqs
            .entry((target, event_type.to_owned()))
            .or_insert(0);
        let current = *seq;
        *seq += 1;
        current
    }

    /// Get the next request sequence number for a (destination, request_kind) pair.
    fn next_request_seq(&mut self, target: ProcessId, request_kind: &str) -> u64 {
        self.liveness.expects_answer(target);
        let seq = self
            .request_seqs
            .entry((target, request_kind.to_owned()))
            .or_insert(0);
        let current = *seq;
        *seq += 1;
        current
    }
}

/// An expansion to request.
struct Planned {
    daemon: ProcessId,
    source: QualifiedId,
    kind: String,
    props: Props,
    /// The object takes the place of an earlier one with the same ID.
    replaced: bool,
    /// The object that it is in, if the daemon renders that, too.
    inside: Option<QualifiedId>,
    /// What it is on
    device: Device,
}

/// The objects that the objects of a batch are put into, and their types.
fn containers(author: Author, commands: &[Command]) -> HashMap<QualifiedId, (QualifiedId, String)> {
    let mut found = HashMap::new();
    let mut open: Vec<Option<(QualifiedId, String)>> = Vec::new();
    let mut last = None;
    for command in commands {
        match command {
            Command::Upsert { kind, id, .. } | Command::Patch { kind, id, .. } => {
                last = match id.contains(':') {
                    true => QualifiedId::parse(id),
                    false => author.own_id(id),
                }
                .map(|id| (id, kind.to_string()));
                if let (Some((id, _)), Some(Some(outer))) = (&last, open.last()) {
                    found.insert(id.clone(), outer.clone());
                }
            }
            // What is in a slot is in the object as well.
            Command::Push { slot: Some(_) } => open.push(open.last().cloned().flatten()),
            Command::Push { slot: None } => open.push(last.take()),
            Command::Pop => {
                open.pop();
            }
            _ => {}
        }
    }
    found
}

/// Take the next ID from a counter, skipping 0.
fn allocate(next: &mut u32) -> u32 {
    let id = *next;
    *next = next.wrapping_add(1).max(1);
    id
}

/// The images referred to in props.
fn images_in(props: &Props) -> HashSet<u32> {
    let mut ids = HashSet::new();
    for value in props.values() {
        if let PropValue::Str(value) = value {
            byo::vars::replace(value, |var| {
                if var.name == "img" {
                    let entries = byo::vars::parse_img_args(var.args).unwrap_or_default();
                    ids.extend(entries.iter().map(|e| e.id));
                }
                None
            });
        }
    }
    ids
}

/// Look up a key in the control data of a kitty graphics payload.
fn control_value<'a>(payload: &'a [u8], key: &str) -> Option<&'a str> {
    let end = payload
        .iter()
        .position(|b| *b == b';')
        .unwrap_or(payload.len());
    std::str::from_utf8(&payload[..end])
        .ok()?
        .split(',')
        .filter_map(|pair| pair.split_once('='))
        .find(|(k, _)| k.trim() == key)
        .map(|(_, v)| v.trim())
}

/// If a payload deletes all images, the delete mode that does the same for one:
/// `i` for placements, `I` for the data as well.
fn delete_all(payload: &[u8]) -> Option<char> {
    if control_value(payload, "a") != Some("d") {
        return None;
    }
    match control_value(payload, "d") {
        None | Some("a") => Some('i'),
        Some("A") => Some('I'),
        _ => None,
    }
}

/// `seat` props refer to an object, so they are qualified like a target.
fn qualify_seat(client: &str, props: &mut [Prop]) {
    for prop in props {
        if let Prop::Value { key, value } = prop
            && key == "seat"
        {
            *value = crate::id::qualify(client, value).into();
        }
    }
}

/// Whether an event is what someone has typed
fn is_typing(event: &EventKind) -> bool {
    use EventKind::{Composition, KeyDown, KeyUp, TextInput};
    matches!(event, KeyDown | KeyUp | TextInput | Composition)
        || matches!(event.as_str(), "input" | "change")
}

/// Whether objects of a type stand for data that others can ask for
fn is_data(kind: &str) -> bool {
    matches!(kind, CLIPBOARD | "clipboard-item" | "drag")
}

/// Whether a request or message could have a daemon put what was copied, cut or dragged elsewhere
/// into an object. Which one that would be isn't up to the sender, so its type doesn't matter.
fn can_paste(command: &Command) -> bool {
    let (kind, props) = match command {
        Command::Request { kind, props, .. } => (kind.as_str(), props),
        Command::Message { kind, props, .. } => (kind.as_str(), props),
        _ => return false,
    };
    let is_named = |names: &[&str]| {
        props.iter().any(|p| {
            matches!(p, Prop::Value { key, value }
                if key == "name" && names.contains(&value.as_ref()))
        })
    };
    match kind {
        // `yank` has what was cut in any field. `drop` names what to take, which can be anything.
        PASTE | "yank" | "drop" => true,
        // The verbs of `file-view`
        "do" => is_named(&["paste", "move-here"]),
        _ => false,
    }
}

/// Whether an event says that someone wants something from the app, rather than that they write
/// or move the pointer
fn is_by_hand(event: &EventKind, props: &[Prop]) -> bool {
    let has = |name: &str| props.iter().any(|p| p.key() == name);
    match event {
        EventKind::KeyDown => has("mod-ctrl") || has("mod-meta"),
        EventKind::Click | EventKind::PointerDown | EventKind::Drop | EventKind::Press => true,
        event => matches!(event.as_str(), "activate" | "activate-action"),
    }
}
