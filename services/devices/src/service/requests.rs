//! What programs can ask for, with requests to `devices:link`. The firewall says who may: `peers` for streams and messages, and
//! `devices` for everything about the account.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use byo::Prop;
use byo_kit::out::val;
use byo_kit::props::{get, has, number};
use byo_link::account::{Change, KINDS};
use byo_link::grants::Feature;
use byo_link::{AccountId, DeviceId, plain_name};
use byo_peers::wire::Hello;
use zeroize::Zeroizing;

use super::lost::LOST;
use super::questions::{About, InPerson, allowed_with_setup};
use super::streams::{Allowed, is_service};
use super::talk::Say;
use super::{Service, now};
use crate::clock;
use crate::net::{From, Knocked};
use crate::store::When;

pub(super) type Answered = Result<Vec<Prop>, &'static str>;

const DONE: Answered = Ok(Vec::new());
/// How long others can see us at most, in seconds
const VISIBLE: f64 = 3600.0;

impl Service {
    pub(super) fn request(&mut self, kind: &str, seq: u64, props: &[Prop]) {
        // Whoever has picked up an unlocked computer shouldn't be able to do these.
        let is_strong = match kind {
            "remove" => self
                .device_id(props)
                .is_some_and(|d| d != self.me() && !self.is_only_managed(&d)),
            "allow-management" => get(props, "code").is_none(),
            "forbid-management" => true,
            "lost" => matches!(get(props, "do"), Some("lock" | "sign-out" | "found")),
            "recovery-wait" => {
                if let Err(why) = self.check_recovery_wait(props) {
                    return self.refuse_recovery_wait(seq, why);
                }
                true
            }
            "backup-recovery" => match self.check_backup_recovery(props) {
                Ok(is_strong) => is_strong,
                Err(why) => return self.fail(kind, seq, why),
            },
            "set-password" => !self.is_first_way(kind),
            "trust" | "set-passphrase" | "delete-account" => true,
            _ => self.is_strong_for_group(kind, props),
        };
        if !is_strong {
            return self.request_agreed(kind, seq, props);
        }
        let is_management = matches!(kind, "allow-management" | "forbid-management");
        if is_management && !self.may_decide_about_managers() {
            return self.fail(kind, seq, "not-allowed");
        }
        // Someone has to be able to end that in any case.
        if !self.is_ready() && kind != "forbid-management" {
            return self.fail(kind, seq, "not-ready");
        }
        let is_known = match kind {
            "remove" | "lost" => self
                .device_id(props)
                .is_some_and(|d| self.by_id(&d).is_some()),
            "trust" => self
                .person(props)
                .is_some_and(|p| self.people.log(&p).is_some()),
            "role" | "remove-member" | "invite-member" => {
                self.group_id(props).is_some()
                    && self
                        .person(props)
                        .is_some_and(|p| self.name_of_person(&p).is_some())
            }
            "limit" => self.child(props).is_some(),
            "allow-management" => self.new_manager(props).is_some(),
            "forbid-management" => self.old_manager(props).is_some(),
            _ => true,
        };
        if !is_known {
            return self.fail(kind, seq, "unknown");
        }
        let (kind, props) = (kind.to_owned(), props.to_vec());
        self.ask_in_person(InPerson::Do { kind, seq, props });
    }

    /// Someone has agreed, or nobody has to.
    pub(super) fn request_agreed(&mut self, kind: &str, seq: u64, props: &[Prop]) {
        // Those that take longer answer by themselves.
        match kind {
            "create-account" => {
                return self.create_account(seq, get(props, "name").unwrap_or_default());
            }
            "server" => return self.set_server(seq, props),
            "server-info" => return self.server_info(seq, props),
            "invite" => return self.invite(seq, props),
            "join" => return self.join(seq, props),
            "sign-in" => return self.sign_in(seq, props),
            "sign-in-code" => return self.enter_code(seq, get(props, "code").unwrap_or_default()),
            "set-password" => return self.set_password(seq, props),
            "recover" => return self.recover(seq, props),
            "recovery-kit" if self.recovery.is_some() => {
                if self.is_first_way(kind) {
                    return self.give_kit(seq);
                }
                return self.ask_in_person(InPerson::Kit { seq });
            }
            "set-passphrase" if self.is_ready() && !self.is_shared() => {
                self.end_remote_hands();
                self.ask(About::NewPassphrase { seq, first: None });
                return;
            }
            "confirm-device" => return self.ask_to_confirm(seq, props),
            "post" => return self.post_request(seq, props),
            "web-drop" => return self.web_drop(seq, props),
            "wake" => return self.wake(seq, props),
            "recovery-wait" => return self.set_recovery_wait(seq, props),
            "delete-account" => return self.delete_account(seq),
            "allow-management" if get(props, "code").is_some() => {
                return self.enter_setup_code(seq, props);
            }
            "manage" => return self.manage(seq, props),
            "get-help" => return self.get_help(seq, props),
            "give-help" => return self.give_help(seq, props),
            "request-elevation" => return self.request_elevation(seq, props),
            _ => {}
        }
        let answer = match kind {
            "pass" => self.pass(props),
            "serve" => self.serve(props),
            "confirm" => self.confirm_request(props),
            "cancel" => self.cancel_request(props),
            "remove" => self.remove(props),
            "rename" => self.rename(props),
            "block" => self.block(props),
            "group" => self.group(props),
            "put" => self.put(props),
            "grants" => self.grants_for(props).map(|p| vec![p]).ok_or("unknown"),
            "grant" => self.grant(props).and(DONE),
            "trust" => self.trust(props).and(DONE),
            "help-recover" => self.help_recover(props),
            "refuse-recover" => {
                self.refuse_recover();
                DONE
            }
            "remote-access" => self.remote_access(props),
            "backup-recovery" => self.set_backup_recovery(props),
            "read-backups" => self.read_backups(props),
            "refuse-reading" => self.refuse_reading_request(props),
            "ring" => self.ring(props),
            "lost" => match get(props, "do") {
                Some("ring") => self.ring(props),
                Some("lock") => self.set_lost(props, true),
                Some("found") => self.set_lost(props, false),
                Some("sign-out") => self.remove(props),
                _ => Err("unhandled"),
            },
            "forget-refusal" => self.forget_refusal(props),
            "replace-device" => self.replace_device(props),
            "rename-account" => self.rename(&[val("name", get(props, "name").unwrap_or_default())]),
            "visible" => self.set_visible(props),
            "receive-nearby" => self.receive_nearby(props),
            "used" => self.used(props).and(DONE),
            "allow-management" => self.allow_management(props),
            "forbid-management" => self.forbid_management(props),
            "management-log" => self.management_log(),
            "setup-code" => self.setup_code(props),
            "end-help" => self.end_help_named(props),
            "pause" => {
                self.kept.is_paused = !matches!(get(props, "on"), Some("false"));
                self.dirty.kept = true;
                self.dirty.network = true;
                self.dirty.shown = true;
                DONE
            }
            "mail" => self.mail(props),
            "seal" => self.seal(props).map(|p| vec![p]),
            "unseal" => self.unseal(props).map(|p| vec![p]),
            "recovery-kit" | "set-passphrase" => Err("not-ready"),
            _ => self.group_request(kind, props).unwrap_or(Err("unhandled")),
        };
        match answer {
            Ok(props) => self.respond(kind, seq, &props),
            Err(why) => self.fail(kind, seq, why),
        }
    }

    pub(super) fn message(&mut self, kind: &str, props: &[Prop]) {
        match kind {
            "distrust" => self.distrust(props),
            "forget-password" => self.forget_password(),
            "forget-passphrase" => {
                self.kept.remote.keepers.clear();
                self.remote_changed();
            }
            "mail-done" => {
                if let Some(id) = self.mail_id(props) {
                    self.kept.mail.remove(&id);
                    self.store.drop_mail(id);
                    self.dirty.kept = true;
                    self.dirty.shown = true;
                }
            }
            _ => {}
        }
    }

    /// Get a place on our server for files that people with a link can get. `byo-transfer` puts them there.
    fn web_drop(&mut self, seq: u64, props: &[Prop]) {
        use crate::net::api::{Reply, Request, refusals};
        const KIND: &str = "web-drop";
        let number = |name| get(props, name).and_then(|n| n.parse::<u64>().ok());
        let uses = number("uses").and_then(|n| u32::try_from(n).ok());
        let (Some(bytes), Some(until), Some(uses)) = (number("bytes"), number("until"), uses)
        else {
            return self.fail(KIND, seq, "wrong");
        };
        if self.own_server().is_none() {
            return self.fail(KIND, seq, "no-server");
        }
        if self.kept.is_paused {
            return self.fail(KIND, seq, "offline");
        }
        let ask = has(props, "ask");
        let request = Request::WebDrop {
            ask,
            bytes,
            until,
            uses,
        };
        self.ask_own(request, move |service, answer| match answer {
            Ok(Reply::WebDrop { url, id, key }) => {
                service.respond(
                    KIND,
                    seq,
                    &[val("url", url), val("id", id), val("key", key)],
                );
            }
            // One that is older than this, or doesn't want to keep files
            Ok(Reply::Refused { why }) if why == refusals::UNKNOWN || why == refusals::INVALID => {
                service.fail(KIND, seq, "no-server");
            }
            answer => service.fail(KIND, seq, super::letters::trouble(&answer)),
        });
    }

    // -- For daemons ------------------------------------------------------------------------------------------------------

    fn at_the_door(&self, token: String) -> Answered {
        let socket = self.outside.net.socket().to_string_lossy().into_owned();
        Ok(vec![val("socket", socket), val("token", token)])
    }

    fn pass(&mut self, props: &[Prop]) -> Answered {
        let service = get(props, "service")
            .filter(|s| is_service(s))
            .ok_or("wrong")?
            .to_owned();
        let feature = get(props, "feature")
            .and_then(Feature::parse)
            .ok_or("wrong")?;
        let id = get(props, "device").unwrap_or_default();
        // Guests need no account.
        let is_guest = self.host_key(id).is_some();
        if !(self.is_ready() || is_guest) || self.kept.is_paused {
            return Err("not-ready");
        }
        if let Some(stranger) = self.stranger(id, feature) {
            let device = stranger?;
            let token = self
                .token(Allowed::Open {
                    device,
                    feature,
                    service,
                })
                .ok_or("busy")?;
            return self.at_the_door(token);
        }
        if let Some(source) = self.source_key(id, feature, &service) {
            let device = source?;
            let token = self
                .token(Allowed::Open {
                    device,
                    feature,
                    service,
                })
                .ok_or("busy")?;
            return self.at_the_door(token);
        }
        let device = self.key_of(id).ok_or("unknown")?;
        let who = self.who_is(&device).ok_or("unknown")?;
        if self.gives_to_lost(&who, feature) {
            return Err(LOST);
        }
        // The other one has said that it gives us nothing yet.
        if who.own
            && self
                .kept
                .abouts
                .get(&device)
                .is_some_and(|a| a.is_unconfirmed)
        {
            return Err("unconfirmed");
        }
        let token = self
            .token(Allowed::Open {
                device,
                feature,
                service,
            })
            .ok_or("busy")?;
        self.at_the_door(token)
    }

    fn serve(&mut self, props: &[Prop]) -> Answered {
        let service = get(props, "service")
            .filter(|s| is_service(s))
            .ok_or("wrong")?
            .to_owned();
        let features = get(props, "features")
            .unwrap_or_default()
            .split_whitespace();
        let features = features
            .map(Feature::parse)
            .collect::<Option<Vec<_>>>()
            .ok_or("wrong")?;
        if features.is_empty() {
            return Err("wrong");
        }
        self.served.insert(service.clone(), features);
        let token = self.token(Allowed::Serve(service)).ok_or("busy")?;
        self.at_the_door(token)
    }

    fn post_request(&mut self, seq: u64, props: &[Prop]) {
        let data = get(props, "data").and_then(|d| STANDARD.decode(d).ok());
        let (Some(service), Some(device), Some(data)) =
            (get(props, "service"), get(props, "device"), data)
        else {
            return self.fail("post", seq, "wrong");
        };
        self.post_for(seq, device, service.to_owned(), data);
    }

    fn mail_id(&self, props: &[Prop]) -> Option<u64> {
        let id = get(props, "id")?.rsplit(':').next()?;
        let id = id.strip_prefix('m')?.parse().ok()?;
        self.kept.mail.contains_key(&id).then_some(id)
    }

    fn mail(&mut self, props: &[Prop]) -> Answered {
        let id = self.mail_id(props).ok_or("unknown")?;
        let data = self.store.mail(id).map_err(|e| {
            tracing::error!("a message can't be read: {e}");
            "failed"
        })?;
        Ok(vec![val("data", STANDARD.encode(data))])
    }

    // -- Devices and people ---------------------------------------------------------------------------------------------------

    pub(super) fn device_id(&self, props: &[Prop]) -> Option<DeviceId> {
        get(props, "device")?.rsplit(':').next()?.parse().ok()
    }

    fn confirm_request(&mut self, props: &[Prop]) -> Answered {
        let Some(person) = self.person(props) else {
            return self.confirm_named(props).and(DONE);
        };
        // Only for one's own devices
        if has(props, "allow") {
            return Err("wrong");
        }
        self.accept_person(&person, true).and(DONE)
    }

    fn cancel_request(&mut self, props: &[Prop]) -> Answered {
        let Some(person) = self.person(props) else {
            return self.cancel_named(props).and(DONE);
        };
        self.accept_person(&person, false).and(DONE)
    }

    fn remove(&mut self, props: &[Prop]) -> Answered {
        if let Some(person) = self.person(props) {
            self.people.notes.person(&person).ok_or("unknown")?;
            self.drop_person(&person);
            return DONE;
        }
        let device = self.device_id(props).ok_or("unknown")?;
        if self.forget_managed(&device) {
            return DONE;
        }
        let log = self.log.as_mut().ok_or("not-ready")?;
        let is_this = device == self.keys.id();
        // One that has got back in elsewhere isn't in our account. To remove it is to refuse it.
        if self
            .kept
            .elsewhere
            .as_ref()
            .is_some_and(|e| e.device == device)
        {
            self.refuse_elsewhere();
            return DONE;
        }
        log.remove(&self.keys, &device)
            .map_err(|e| super::pair::word(&e))?;
        if is_this {
            // Others hear of it before all of it is gone here, if someone is there.
            self.send_heads();
            for peer in self.lines.keys().copied().collect::<Vec<_>>() {
                let log = self
                    .log
                    .as_ref()
                    .map(|l| byo_link::account::Sync::answers(l, &[]));
                if self.who_was_own(&peer) {
                    for part in log.unwrap_or_default() {
                        self.say(&peer, &Say::Sync(part));
                    }
                }
            }
            if let (Some(server), Some(log)) = (self.server_of_log(), &self.log) {
                let request = crate::net::api::Request::Put {
                    log: log.to_bytes(),
                    ticket: String::new(),
                };
                // The answer comes after the keys are gone, but what it needs is in the connection.
                self.ask_server(server, request, |service, _| service.sign_out(false));
            } else {
                self.sign_out(false);
            }
            return DONE;
        }
        self.kept.confirmed.forget(&device);
        self.kept.memory.forget(&device);
        self.kept.lost.remove(&device);
        self.dirty.kept = true;
        self.tell_by_mail(&device);
        self.log_changed();
        // It had the recovery key, and the word to check the passphrase with.
        self.renew_recovery();
        DONE
    }

    fn server_of_log(&self) -> Option<crate::net::api::Address> {
        let log = self.log.as_ref()?;
        log.state()
            .servers
            .iter()
            .find_map(super::letters::address_of)
    }

    fn who_was_own(&self, key: &byo_link::TransportId) -> bool {
        self.log
            .as_ref()
            .is_some_and(|l| l.state().by_transport(key).is_some())
    }

    pub(super) fn drop_person(&mut self, person: &AccountId) {
        self.forget_person(person);
        self.people.remove(person, clock::wall());
        self.people_changed();
    }

    fn forget_person(&mut self, person: &AccountId) {
        if self.kept.ways.people.remove(person).is_some() {
            self.kept.ways.time = clock::wall();
            self.renew_recovery();
        }
        self.kept.holding.remove(person);
        self.kept.helping.remove(person);
        self.kept.recovered.remove(person);
        self.kept.asked.retain(|a| a.account != *person);
        self.dirty.kept = true;
    }

    fn rename(&mut self, props: &[Prop]) -> Answered {
        let name = plain_name(get(props, "name").unwrap_or_default());
        if name.is_empty() {
            return Err("name");
        }
        if has(props, "group") {
            let id = self.group_id(props).ok_or("unknown")?;
            return self.rename_group(&id, &name);
        }
        let device = self.device_id(props);
        let log = self.log.as_mut().ok_or("not-ready")?;
        let result = match device {
            Some(device) => {
                let kind = get(props, "kind")
                    .filter(|k| KINDS.contains(k))
                    .map(str::to_owned);
                let change = Change {
                    name: Some(name),
                    kind,
                    ..Change::default()
                };
                log.update(&self.keys, &device, &change)
            }
            None => log.rename(&self.keys, &name),
        };
        result.map_err(|e| super::pair::word(&e))?;
        self.log_changed();
        DONE
    }

    fn block(&mut self, props: &[Prop]) -> Answered {
        let person = self.person(props).ok_or("unknown")?;
        let time = clock::wall();
        if get(props, "on") != Some("false") {
            self.note_member(&person);
        }
        let result = match get(props, "on") {
            Some("false") => {
                // Whoever was blocked has to ask again, as it isn't known what they were before.
                self.people.remove(&person, time);
                Ok(())
            }
            _ => self.people.block(&person, time),
        };
        result.map_err(|e| super::pair::word(&e))?;
        self.forget_person(&person);
        self.people_changed();
        DONE
    }

    fn group(&mut self, props: &[Prop]) -> Answered {
        let id = get(props, "id")
            .and_then(|i| i.rsplit(':').next())
            .filter(|i| !i.is_empty());
        let name = plain_name(get(props, "name").unwrap_or_default());
        let time = clock::wall();
        let answer = match (id, &*name) {
            (None, "") => return Err("name"),
            (Some(id), "") => {
                if !self.people.notes.remove_group(id, time) {
                    return Err("unknown");
                }
                Vec::new()
            }
            (id, name) => {
                let id = self
                    .people
                    .notes
                    .put_group(id, name, time)
                    .map_err(|e| super::pair::word(&e))?;
                vec![val("group", id)]
            }
        };
        self.people_changed();
        Ok(answer)
    }

    fn put(&mut self, props: &[Prop]) -> Answered {
        const LONGEST: usize = 200;
        let id = self.person(props).ok_or("unknown")?;
        let mut person = self.people.notes.person(&id).ok_or("unknown")?;
        if let Some(groups) = get(props, "groups") {
            let known = self.people.notes.groups();
            let groups = groups
                .split_whitespace()
                .filter(|g| known.iter().any(|k| k.id == **g));
            person.groups = groups.map(str::to_owned).collect();
        }
        if let Some(contact) = get(props, "contact") {
            person.contact =
                Some(contact.chars().take(LONGEST).collect()).filter(|c: &String| !c.is_empty());
        }
        if let Some(name) = get(props, "name").map(plain_name).filter(|n| !n.is_empty()) {
            person.name = name;
        }
        self.people
            .notes
            .put_person(&person, clock::wall())
            .map_err(|e| super::pair::word(&e))?;
        self.people_changed();
        DONE
    }

    fn ring(&mut self, props: &[Prop]) -> Answered {
        let device = self
            .key_of(get(props, "device").unwrap_or_default())
            .ok_or("unknown")?;
        if !self.who_is(&device).is_some_and(|w| w.own) {
            return Err("denied");
        }
        if self.lines.get(&device).is_none_or(|l| l.talk.is_none()) {
            return Err("offline");
        }
        self.say(&device, &Say::Ring);
        DONE
    }

    fn forget_refusal(&mut self, props: &[Prop]) -> Answered {
        let id = get(props, "refusal")
            .and_then(|i| i.rsplit(':').next()?.strip_prefix('r')?.parse::<u64>().ok());
        let at = self
            .refusals
            .iter()
            .position(|r| Some(r.0) == id)
            .ok_or("unknown")?;
        let (_, device, ..) = self.refusals.remove(at);
        let who = self.peer_by_id(&device).and_then(|p| self.who(&p));
        if let Some(who) = who {
            self.kept.memory.forgive(&who);
            self.dirty.kept = true;
        }
        self.dirty.shown = true;
        DONE
    }

    /// This device takes the place of another one, which is removed afterwards.
    fn replace_device(&mut self, props: &[Prop]) -> Answered {
        let old = get(props, "old")
            .and_then(|o| o.rsplit(':').next()?.parse::<DeviceId>().ok())
            .ok_or("unknown")?;
        let log = self.log.as_ref().ok_or("not-ready")?;
        if !log.state().devices.contains_key(&old) || old == self.me() {
            return Err("unknown");
        }
        let me = self.me();
        self.grants.replace(&old, &me);
        self.save_grants();
        DONE
    }

    fn set_visible(&mut self, props: &[Prop]) -> Answered {
        if let Some(seconds) = number(props, "seconds") {
            let seconds = seconds.clamp(0.0, VISIBLE) as u64;
            self.visible = (seconds > 0).then(|| now() + seconds);
        }
        self.dirty.network = true;
        self.dirty.shown = true;
        DONE
    }

    fn remote_access(&mut self, props: &[Prop]) -> Answered {
        // Backups would have to be encrypted with the passphrase itself, or it would only look like protection.
        if get(props, "backups").is_some_and(|b| b != "false") {
            return Err("unhandled");
        }
        if let Some(when) = get(props, "ask") {
            self.kept.remote.when = When::of(when).ok_or("wrong")?;
            self.remote_changed();
        }
        DONE
    }

    // -- In person ---------------------------------------------------------------------------------------------------------------

    fn ask_to_confirm(&mut self, seq: u64, props: &[Prop]) {
        let Some(device) = self.device_id(props) else {
            return self.fail("confirm-device", seq, "unknown");
        };
        let allows = match allowed_with_setup(props) {
            Ok(allows) => allows,
            Err(why) => return self.fail("confirm-device", seq, why),
        };
        if self.is_elsewhere(&device) {
            self.ask_about_rejoining(allows);
            return self.respond("confirm-device", seq, &[]);
        }
        let log = self.log.as_ref();
        let Some(there) = log.and_then(|l| l.state().devices.get(&device)) else {
            return self.fail("confirm-device", seq, "unknown");
        };
        // One that others use as well is like someone in the family.
        if there.shared && !allows.is_empty() {
            return self.fail("confirm-device", seq, "wrong");
        }
        self.ask_in_person(InPerson::Confirm {
            seq,
            device,
            allows,
        });
    }

    /// `byo-devices confirm` on a device without a screen: for the administrator, or this person with the password, if the command was
    /// started there. A terminal over our own connections isn't enough.
    pub(super) fn confirm_by_command(
        &mut self,
        hello: &Hello,
        from: From,
        answer: tokio::sync::mpsc::UnboundedSender<Knocked>,
    ) {
        use byo_peers::Error;
        let Some(device) = self.device_to_confirm(&hello.device) else {
            let _ = answer.send(Knocked::No(Error::Unknown));
            return;
        };
        // Whoever controls this device from afar may have typed it.
        if self.end_remote_hands() {
            let _ = answer.send(Knocked::No(Error::NotAllowed));
            return;
        }
        let typed = hello
            .args
            .get("password")
            .and_then(|p| p.as_str())
            .unwrap_or_default();
        let typed = Zeroizing::new(typed.to_owned());
        let (is_here, check) = (self.outside.is_here.clone(), self.outside.password.clone());
        let is_root = from.user == 0;
        self.work(move || {
            // Root needs no password, but has to be here as well.
            let is_fine = is_here(from) && (is_root || check(&typed).unwrap_or(false));
            move |service: &mut Self| {
                let result = match is_fine {
                    false => Knocked::No(Error::NotAllowed),
                    true if service.is_elsewhere(&device) => {
                        service.rejoin(Vec::new());
                        Knocked::Done
                    }
                    true => match service.confirm_device(&device) {
                        Ok(()) => Knocked::Done,
                        Err(_) => Knocked::No(Error::Unknown),
                    },
                };
                let _ = answer.send(result);
            }
        });
    }

    /// By its ID, or by its name if only one that waits has it
    fn device_to_confirm(&self, text: &str) -> Option<DeviceId> {
        let text = text.trim();
        if let Ok(id) = text.parse() {
            return Some(id);
        }
        let log = self.log.as_ref()?;
        let elsewhere = self.kept.elsewhere.as_ref();
        let elsewhere = elsewhere.and_then(|e| log.state_in(&e.era)?.devices.get(&e.device));
        let waiting = self.kept.confirmed.waiting(log, &self.me());
        let waiting = waiting.iter().filter_map(|id| log.state().devices.get(id));
        let mut fitting = waiting
            .chain(elsewhere)
            .filter(|d| d.name.eq_ignore_ascii_case(text));
        let only = fitting.next()?.id;
        fitting.next().is_none().then_some(only)
    }

    fn is_elsewhere(&self, device: &DeviceId) -> bool {
        self.kept
            .elsewhere
            .as_ref()
            .is_some_and(|e| e.device == *device)
    }
}
