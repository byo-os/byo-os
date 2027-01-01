//! Who gets events, requests, messages and the answers to them.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Instant;

use byo::protocol::{Command, EventKind, MessageKind, Prop, RequestKind, ResponseKind};
use byo::tree::PropValue;
use byo::{ByteStr, byo_vec};

use super::{
    CLIPBOARD, MEASURE, PASTE, PendingAck, PendingResponse, Router, RouterMsg, SCREENSHOT, Verdict,
    can_paste, is_by_hand, is_data, is_typing,
};
use crate::firewall::Action;
use crate::id::QualifiedId;
use crate::process::{Process, ProcessId, ProcessKind, WriteMsg};
use crate::state::Object;

/// How many messages can wait for somebody who handles them. Older ones are dropped.
const MOST_EARLY: usize = 64;

impl Router {
    /// Register a handler for a (type, request) pair.
    pub(super) fn register_handler(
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
    pub(super) fn unregister_handler(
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
    pub(super) fn lookup_handler(&self, type_name: &str, request_kind: &str) -> Option<ProcessId> {
        // Linear scan avoids allocating owned Strings for HashMap::get.
        // The handlers map is expected to be small (tens of entries).
        self.handlers
            .iter()
            .find(|((t, r), _)| t == type_name && r == request_kind)
            .map(|(_, &pid)| pid)
    }

    /// Register a tap for a (type, event) pair. Plural — multiple processes can tap.
    pub(super) fn register_tap(
        &mut self,
        from: ProcessId,
        client: &str,
        type_name: &str,
        event_kind: &str,
    ) {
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
    pub(super) fn unregister_tap(
        &mut self,
        from: ProcessId,
        client: &str,
        type_name: &str,
        event_kind: &str,
    ) {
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
    pub(super) fn lookup_taps(&self, type_name: &str, event_kind: &str) -> &[ProcessId] {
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
    pub(super) fn resolve_handler(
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
            // What someone has put into the object themselves is something else.
            if id != qid {
                queue.extend(&obj.children);
            }
        }
        None
    }

    /// Resolve the target process for a custom request using 3-tier strategy.
    ///
    /// Returns `None` if no suitable handler is found or all candidates are
    /// the sender (to prevent routing back to self, except for data). With the last
    /// tier, the request is about the object that was found, as the handler only
    /// knows that one.
    pub(super) fn resolve_request_handler(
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
    pub(super) fn retarget(&self, receiver: ProcessId, props: &[Prop]) -> Vec<Prop> {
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
    pub(super) fn deny_event(&mut self, from: ProcessId, kind: &EventKind, seq: u64) {
        let kind = kind.as_str();
        let not_handled = byo_vec! { !ack {kind} {seq} handled=false };
        self.send_to(from, WriteMsg::Byo(Arc::new(not_handled)));
    }

    /// Whether somebody here has allowed whoever is at this seat to make changes, though they are at another device
    fn is_elevated(&self, client: &str, props: &[Prop], target: &QualifiedId) -> bool {
        let seat = props.iter().find_map(|p| match p {
            Prop::Value { key, value } if key == "seat" => Some(crate::id::qualify(client, value)),
            _ => None,
        });
        let now = u64::try_from(crate::permissions::now()).unwrap_or(u64::MAX);
        seat.is_some_and(|seat| self.state.is_open_to(&seat, target, now))
    }

    pub(super) fn handle_event(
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
        // The compositor draws it, but it was the hand of someone at another device. See “Help and management” in `CONNECTED.md`.
        let is_remote = props
            .iter()
            .any(|p| matches!(p, Prop::Boolean { key } if key == "remote"));
        if is_remote
            && self.state.is_only_for_people(&qid)
            && !self.is_elevated(client, props, &qid)
        {
            self.deny_event(from, kind, seq);
            return;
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
    pub(super) fn handle_ack(
        &mut self,
        from: ProcessId,
        kind: &EventKind,
        seq: u64,
        props: &[Prop],
    ) {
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
    pub(super) fn may_ask(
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
    pub(super) fn resolve_dot_target(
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

    pub(super) fn observes(&self, process: ProcessId, kind: &str) -> bool {
        let view = self.views.get(&process);
        view.is_some_and(|v| v.types().contains(kind))
    }

    /// The compositor that made the seat which a command with `props` is about, or
    /// else the seat that its target, such as a keyboard, belongs to. Other clients
    /// can make seats too, and it is up to the handler what to do with those.
    pub(super) fn seat_compositor(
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

    pub(super) fn handle_request(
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
    pub(super) fn send_request_error(&self, to: ProcessId, kind_name: &str, seq: u64) {
        self.send_error(to, kind_name, seq, "unhandled");
    }

    pub(super) fn send_error(&self, to: ProcessId, kind_name: &str, seq: u64, error: &'static str) {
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
    pub(super) fn handle_message(
        &mut self,
        from: ProcessId,
        client: &str,
        kind: &MessageKind,
        target: &str,
        props: &[Prop],
        body: &Option<Vec<Command>>,
    ) {
        let held = || Command::Message {
            kind: kind.clone(),
            target: target.into(),
            props: props.to_vec(),
            body: body.clone(),
        };
        let (verdict, _) = self.may_ask(from, client, kind.as_str(), target, held());
        if verdict != Verdict::Yes {
            return;
        }
        let Some((target_pid, _, dequalified_target)) =
            self.resolve_dot_target(from, client, kind.as_str(), target, props)
        else {
            if self.early.len() == MOST_EARLY {
                self.early.pop_front();
            }
            self.early.push_back((from, held()));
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

    /// There are new handlers, so messages that came too early for them go on. Those without one still wait.
    pub(super) fn deliver_early(&mut self) {
        for (from, message) in std::mem::take(&mut self.early) {
            if let Some(client) = self.client_name(from).map(str::to_owned) {
                self.deliver(from, &client, &message);
            }
        }
    }

    /// Route a custom response back to the original request sender.
    ///
    /// Same pattern as ACK routing: look up pending response, remap seq,
    /// forward to original sender.
    pub(super) fn handle_response(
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
}
