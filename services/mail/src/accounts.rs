//! Accounts and their passwords. These are only in memory here, and `byo-passwords` keeps them.

use std::sync::Arc;
use std::thread;

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::props::{get, has};
use byo_kit::tr;
use byo_kit::uri::encode;
use zeroize::Zeroizing;

use crate::discover::{self, Found};
use crate::live::{Health, Live};
use crate::mime::is_address;
use crate::net::{Security, Server, Trouble};
use crate::store::{Account, Mailbox};
use crate::{Answer, Asked, Input, Mailer, codec, ids, teller, work};

const VAULTS: &str = "passwords:all";

/// A password that has to be kept
#[derive(Clone)]
pub struct Keep {
    account: String,
    password: work::Password,
    /// The window that asks for the password of all passwords
    parent: String,
    /// Someone was asked for that already.
    has_unlocked: bool,
}

/// What we have asked `byo-passwords`
pub enum Ask {
    /// Which entry is it?
    Entry(String),
    Secret(String),
    /// Someone unlocks them, for a request of an app or to keep something.
    Unlock(Asked),
    UnlockToKeep(Keep),
    /// Is there one that has to be changed?
    Old(Keep),
    Put(Keep),
    /// Nobody cares how it goes.
    OldToRemove,
    Removed,
}

/// What came of logging in
pub struct Checked {
    asked: Asked,
    account: Account,
    password: work::Password,
    is_new: bool,
    result: Result<(), (&'static str, Trouble)>,
}

fn server(props: &[Prop], name: &str, old: Option<&Server>) -> Result<Server, String> {
    let text = |key: &str| get(props, &format!("{name}-{key}"));
    let mut server = match (text("host"), old) {
        (None, Some(old)) => old.clone(),
        (host, _) => {
            let port = text("port").and_then(|p| p.trim().parse().ok());
            let security = text("security").and_then(Security::from_name);
            let port = port.ok_or(tr!("The port must be a number."))?;
            Server::new(host.unwrap_or_default(), port, security.unwrap_or_default())
        }
    };
    if let Some(pin) = text("pin") {
        server.pin = pin.to_ascii_lowercase();
    }
    match server.problem() {
        Some(problem) => Err(problem.into()),
        None => Ok(server),
    }
}

fn show_server(name: &str, server: &Server) -> Vec<Prop> {
    let mut all = vec![
        val(&format!("{name}-host"), &*server.host),
        val(&format!("{name}-port"), server.port.to_string()),
        val(&format!("{name}-security"), server.security.name()),
    ];
    if !server.pin.is_empty() {
        all.push(val(&format!("{name}-pin"), &*server.pin));
    }
    all
}

impl Mailer {
    // Passwords

    fn ask_vault(&mut self, kind: &str, props: &[Prop], ask: Ask) {
        let seq = self.number();
        self.asks.insert(seq, ask);
        self.out.batch(|em| em.request(kind, seq, VAULTS, props));
    }

    fn with(&self, account: &str) -> Prop {
        let live = self.accounts.get(account);
        let token = live.map_or("", |l| &*l.mailbox.account.token);
        val("with", format!("byo-mail={}", encode(token.as_bytes())))
    }

    /// Get the password of an account, and begin with it.
    pub fn get_password(&mut self, account: &str) {
        let Some(live) = self.accounts.get(account).filter(|l| !l.is_connected()) else {
            return;
        };
        // It is still there if only the certificate was wrong.
        if let Some(password) = live.password.clone() {
            return self.connect(account, password);
        }
        let is_asked = |a: &Ask| matches!(a, Ask::Entry(id) | Ask::Secret(id) if id == account);
        if !self.asks.values().any(is_asked) {
            let with = self.with(account);
            self.ask_vault("entries", &[with], Ask::Entry(account.to_owned()));
        }
    }

    fn connect(&mut self, account: &str, password: work::Password) {
        let run = self.number();
        let tell = teller(&self.input, account, run);
        if let Some(live) = self.accounts.get_mut(account) {
            live.stop();
            live.run = run;
            live.start(password, tell);
        }
        self.is_changed = true;
    }

    fn set_health(&mut self, account: &str, health: Health) {
        if let Some(live) = self.accounts.get_mut(account)
            && !live.is_connected()
        {
            live.health = health;
            self.is_changed = true;
        }
    }

    /// `byo-passwords` has answered.
    pub fn answered(&mut self, ask: Ask, props: &[Prop]) {
        let error = get(props, "error");
        let first = get(props, "ids").and_then(|ids| ids.lines().next());
        match ask {
            Ask::Entry(account) | Ask::Secret(account) if error.is_some() => {
                let is_locked = error == Some("locked");
                let health = if is_locked {
                    Health::Locked
                } else {
                    Health::NoPassword
                };
                self.set_health(&account, health);
            }
            Ask::Entry(account) => match first {
                Some(id) => {
                    let id = val("id", id);
                    self.ask_vault("secret", &[id], Ask::Secret(account));
                }
                None => self.set_health(&account, Health::NoPassword),
            },
            Ask::Secret(account) => match get(props, "text").filter(|t| !t.is_empty()) {
                Some(text) => self.connect(&account, Arc::new(Zeroizing::new(text.to_owned()))),
                None => self.set_health(&account, Health::NoPassword),
            },
            Ask::Unlock(asked) => match error {
                Some(why) => self.answer(&asked, &[val("error", why)]),
                None => {
                    self.answer(&asked, &[]);
                    self.vaults_changed(&[val("version", "")]);
                }
            },
            Ask::Old(mut keep) => match error {
                Some("locked") if !keep.has_unlocked => {
                    keep.has_unlocked = true;
                    let mut props = vec![val("who", tr!("Mail"))];
                    if !keep.parent.is_empty() {
                        props.push(val("parent", &*keep.parent));
                    }
                    self.ask_vault("unlock", &props, Ask::UnlockToKeep(keep));
                }
                Some(_) => self.set_unsaved(&keep.account, true),
                None => self.put_password(keep, first),
            },
            Ask::UnlockToKeep(keep) => match error {
                Some(_) => self.set_unsaved(&keep.account, true),
                None => self.keep_password(keep),
            },
            Ask::Put(keep) => self.set_unsaved(&keep.account, error.is_some()),
            Ask::OldToRemove => {
                if let Some(id) = first {
                    self.ask_vault("remove", &[val("id", id)], Ask::Removed);
                }
            }
            Ask::Removed => {}
        }
    }

    fn set_unsaved(&mut self, account: &str, is_unsaved: bool) {
        if let Some(live) = self.accounts.get_mut(account) {
            live.is_unsaved = is_unsaved;
            self.is_changed = true;
        }
    }

    /// Have it kept, instead of the one that may be there.
    fn keep_password(&mut self, keep: Keep) {
        let with = self.with(&keep.account);
        self.ask_vault("entries", &[with], Ask::Old(keep));
    }

    fn put_password(&mut self, keep: Keep, old: Option<&str>) {
        let Some(live) = self.accounts.get(&keep.account) else {
            return;
        };
        let account = &live.mailbox.account;
        // Not translated, as these are in the vault, whatever the language is later.
        let mut props = vec![
            val("title", format!("Mail: {}", account.label)),
            val("username", &*account.login),
            val("password", keep.password.as_str()),
            val("url", format!("imaps://{}", account.imap.host)),
        ];
        match old {
            Some(id) => props.push(val("id", id)),
            None => props.extend([
                val("group", "Mail"),
                val(
                    "fields",
                    format!("byo-mail={}", encode(account.token.as_bytes())),
                ),
            ]),
        }
        self.ask_vault("put", &props, Ask::Put(keep));
    }

    pub fn unlock(&mut self, asked: &Asked) -> Answer {
        let mut props = vec![val("who", tr!("Mail"))];
        if let Some(parent) = get(&asked.props, "parent") {
            props.push(val("parent", parent));
        }
        self.ask_vault("unlock", &props, Ask::Unlock(asked.clone()));
        Ok(None)
    }

    /// Someone has typed the password. It is tried before anything is changed.
    pub fn set_password(&mut self, asked: &Asked) -> Answer {
        let live = self.account_of(&asked.props)?;
        let account = live.mailbox.account.clone();
        let password = get(&asked.props, "password").unwrap_or_default();
        self.check(asked, account, password, false)
    }

    // Settings

    fn account_of(&self, props: &[Prop]) -> Result<&Live, String> {
        let id = ids(props).into_iter().next().unwrap_or_default();
        self.accounts
            .get(&id)
            .ok_or_else(|| tr!("The account doesn’t exist.").into())
    }

    /// Look for the servers of an address. Nothing but its domain is told to anyone.
    pub fn find_settings(&mut self, asked: &Asked) -> Answer {
        let address = get(&asked.props, "address")
            .unwrap_or_default()
            .trim()
            .to_owned();
        if !is_address(&address) {
            return Err(tr!("This isn’t a valid email address.").into());
        }
        let (input, seq) = (self.input.clone(), asked.seq);
        thread::spawn(move || {
            let found = discover::find(&address, &discover::Net);
            let _ = input.send(Input::Found(seq, found));
        });
        Ok(None)
    }

    pub fn settings_found(&mut self, seq: u64, found: Option<Found>) {
        let props = match found {
            None => vec![val("error", tr!("No servers were found for this address."))],
            Some(found) => {
                let mut all = show_server("imap", &found.imap);
                all.extend(show_server("smtp", &found.smtp));
                all.extend([
                    val("login", found.name),
                    val("provider", found.provider),
                    val("note", found.note),
                    val("help", found.help),
                    val("source", found.source),
                ]);
                all.extend(found.is_impossible.then(|| flag("impossible")));
                all
            }
        };
        self.out
            .batch(|em| em.response("find-settings", seq, &props));
    }

    pub fn account(&self, props: &[Prop]) -> Result<Vec<Prop>, String> {
        let live = self.account_of(props)?;
        let account = &live.mailbox.account;
        let mut all = vec![
            val("id", &*account.id),
            val("label", &*account.label),
            val("address", &*account.person.address),
            val("name", &*account.person.name),
            val("login", &*account.login),
            val("signature", &*account.signature),
        ];
        all.extend(show_server("imap", &account.imap));
        all.extend(show_server("smtp", &account.smtp));
        Ok(all)
    }

    /// Add an account, or change one. If it is about the servers, that is tried first.
    pub fn put_account(&mut self, asked: &Asked) -> Answer {
        let props = &asked.props;
        let is_new = asked.kind == "add-account";
        let old = match is_new {
            true => None,
            false => Some(self.account_of(props)?.mailbox.account.clone()),
        };
        let mut new = old.clone().unwrap_or_default();
        new.imap = server(props, "imap", old.as_ref().map(|a| &a.imap))?;
        new.smtp = server(props, "smtp", old.as_ref().map(|a| &a.smtp))?;
        for (name, place) in [
            ("label", &mut new.label),
            ("name", &mut new.person.name),
            ("address", &mut new.person.address),
            ("login", &mut new.login),
        ] {
            if let Some(text) = get(props, name) {
                *place = codec::line(text, 300);
            }
        }
        if let Some(text) = get(props, "signature") {
            new.signature = codec::lines(text);
        }
        if !is_address(&new.person.address) {
            return Err(tr!("This isn’t a valid email address.").into());
        }
        if new.label.is_empty() {
            new.label.clone_from(&new.person.address);
        }
        if new.login.is_empty() {
            new.login.clone_from(&new.person.address);
        }
        let is_there = |l: &Live| {
            let other = &l.mailbox.account;
            is_new && other.imap.host == new.imap.host && other.login == new.login
        };
        if self.accounts.values().any(is_there) {
            return Err(tr!("This account has already been added.").into());
        }
        let password = get(props, "password").filter(|p| !p.is_empty());
        let same =
            |old: &Account| old.imap == new.imap && old.smtp == new.smtp && old.login == new.login;
        if old.as_ref().is_some_and(same) && password.is_none() {
            return self.save_account(new).map(Some);
        }
        let known = self.accounts.get(&new.id).and_then(|l| l.password.clone());
        let password = match (password, &known) {
            (Some(password), _) => password,
            (None, Some(known)) => known.as_str(),
            (None, None) => return Err(tr!("Enter the password.").into()),
        };
        self.check(asked, new, password, is_new)
    }

    fn save_account(&mut self, account: Account) -> Result<Vec<Prop>, String> {
        let id = account.id.clone();
        let live = self
            .accounts
            .get_mut(&id)
            .ok_or(tr!("The account doesn’t exist."))?;
        live.mailbox.account = account;
        let saved = live.mailbox.save_account();
        saved.map_err(|e| tr!("Couldn’t write to the disk: {error}", error = e))?;
        self.tell();
        Ok(vec![val("id", id)])
    }

    /// Log in at both servers. What comes of it is told later.
    fn check(&mut self, asked: &Asked, account: Account, password: &str, is_new: bool) -> Answer {
        if password.is_empty() {
            return Err(tr!("Enter the password.").into());
        }
        let password: work::Password = Arc::new(Zeroizing::new(password.to_owned()));
        let input = self.input.clone();
        let asked = asked.clone();
        thread::spawn(move || {
            let result = work::check(&account, &password);
            let _ = input.send(Input::Checked(Box::new(Checked {
                asked,
                account,
                password,
                is_new,
                result,
            })));
        });
        Ok(None)
    }

    pub fn checked(&mut self, checked: Checked) {
        let Checked {
            asked,
            mut account,
            password,
            is_new,
            result,
        } = checked;
        if let Err((at, trouble)) = result {
            return self.answer(&asked, &explain(at, &trouble));
        }
        let saved = match is_new {
            true => {
                let numbers = self
                    .accounts
                    .keys()
                    .filter_map(|id| id.strip_prefix('a')?.parse().ok());
                let number = numbers.max().unwrap_or(0_u32) + 1;
                account.id = format!("a{number}");
                account.token = byo_kit::random::id();
                let folder = self.root.join(&account.id);
                let id = account.id.clone();
                Mailbox::create(folder, account)
                    .map(|mailbox| {
                        self.accounts.insert(id.clone(), Live::new(mailbox));
                        id
                    })
                    .map_err(|e| tr!("Couldn’t write to the disk: {error}", error = e))
            }
            false => {
                let id = account.id.clone();
                self.save_account(account).map(|_| id)
            }
        };
        let id = match saved {
            Ok(id) => id,
            Err(why) => return self.answer(&asked, &[val("error", why)]),
        };
        self.connect(&id, password.clone());
        self.tell();
        self.answer(&asked, &[val("id", &*id)]);
        self.keep_password(Keep {
            account: id,
            password,
            parent: get(&asked.props, "parent").unwrap_or_default().to_owned(),
            has_unlocked: false,
        });
    }

    /// Forget an account and all that is here of it. On the server, nothing changes.
    pub fn remove_account(&mut self, props: &[Prop]) -> Result<Vec<Prop>, String> {
        let id = self.account_of(props)?.mailbox.account.id.clone();
        if has(props, "forget-password") {
            let with = self.with(&id);
            self.ask_vault("entries", &[with], Ask::OldToRemove);
        }
        if let Some(mut live) = self.accounts.remove(&id) {
            live.stop();
            let gone = live.mailbox.destroy();
            gone.map_err(|e| {
                tr!(
                    "Some data of the account couldn’t be deleted: {error}",
                    error = e
                )
            })?;
        }
        self.undo
            .retain(|step| step.before.iter().all(|b| b.account != id));
        self.tell();
        Ok(Vec::new())
    }
}

/// Why one can't log in, for people and for programs
fn explain(at: &str, trouble: &Trouble) -> Vec<Prop> {
    let kind = match trouble {
        Trouble::Login(_) => "login",
        Trouble::Certificate { .. } => "certificate",
        _ => "offline",
    };
    let mut all = vec![
        val("error", trouble.to_string()),
        val("at", at),
        val("kind", kind),
    ];
    if let Trouble::Certificate { host, print, .. } = trouble {
        all.extend([val("host", &**host), val("print", &**print)]);
    }
    all
}
