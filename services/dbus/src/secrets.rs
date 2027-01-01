//! Where programs keep passwords by themselves: `org.freedesktop.secrets`.
//!
//! They are in the first file of `byo-passwords`, in a group of their own. Nobody on D-Bus gets to see the
//! others. See <https://specifications.freedesktop.org/secret-service/latest/>.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard};

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use byo::Prop;
use byo_kit::out::{SharedOut, val};
use byo_kit::props::has;
use byo_kit::uri::{decode, encode};
use num_bigint::BigUint;
use serde::{Deserialize, Serialize};
use tokio::sync::oneshot;
use zbus::message::Header;
use zbus::object_server::SignalEmitter;
use zbus::{Connection, ObjectPath, OwnedObjectPath, OwnedVariant, Type, Variant, interface};
use zeroize::Zeroizing;

use crate::prop;

pub const NAME: &str = "org.freedesktop.secrets";
pub const PATH: &str = "/org/freedesktop/secrets";

/// There is only one, which is the default at the same time.
const COLLECTION: &str = "/org/freedesktop/secrets/collection/login";
const ALIAS: &str = "/org/freedesktop/secrets/aliases/default";

/// Where they are in the file
const GROUP: &str = "Apps";

/// What isn't an attribute: a secret that isn't text, and its type
const BYTES: &str = "secret-base64";
const KIND: &str = "secret-type";

/// Attributes that are called like something else in the file get this before their name.
const PREFIX: &str = "attribute:";
const TAKEN: [&str; 6] = ["title", "username", "password", "url", "notes", "otp"];

type Attributes = HashMap<String, String>;
type Options = HashMap<String, OwnedVariant>;
type Bytes = Zeroizing<Vec<u8>>;

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.freedesktop.Secret.Error")]
pub enum Error {
    #[zbus(error)]
    ZBus(zbus::Error),
    IsLocked(String),
    NoSession(String),
    NoSuchObject(String),
    /// Something else, which others know as well
    Failed(String),
}

type Result<T> = std::result::Result<T, Error>;

/// As it is on the bus: a session, something for the encryption, the secret and its type
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
struct Secret {
    session: OwnedObjectPath,
    parameters: Vec<u8>,
    value: Vec<u8>,
    content_type: String,
}

/// What goes over the bus is encrypted, if the program wants that.
#[derive(Clone)]
enum Session {
    Plain,
    Aes(Zeroizing<[u8; 16]>),
}

/// What happens once someone has unlocked the file
#[derive(Clone)]
enum Task {
    Unlock(Vec<OwnedObjectPath>),
    /// Have a file at all.
    Begin,
    /// Make something with these props.
    Create {
        props: Vec<Prop>,
        replaces: bool,
    },
}

impl Task {
    /// The result if someone doesn't want it, which has the same type as the usual one
    fn no_result(&self) -> OwnedVariant {
        let result = match self {
            Self::Unlock(_) => Variant::from(Vec::<OwnedObjectPath>::new()),
            Self::Begin | Self::Create { .. } => Variant::from(nothing()),
        };
        result.try_into_owned().expect("it has no files")
    }
}

#[derive(Default)]
struct State {
    /// Files of `byo-passwords`, with their order and whether they are locked
    vaults: BTreeMap<String, (f64, bool)>,
    /// Who gets requests, once it is there
    service: Option<String>,
    requests: u64,
    waiting: HashMap<u64, oneshot::Sender<Vec<Prop>>>,
    sessions: HashMap<String, Session>,
    /// Searches for which the file has to be unlocked first
    searches: HashMap<String, Attributes>,
    tasks: HashMap<String, (Task, String)>,
    next: u64,
}

#[derive(Clone)]
pub struct Secrets {
    out: SharedOut,
    state: Arc<Mutex<State>>,
}

fn path(text: impl Into<String>) -> OwnedObjectPath {
    let text: String = text.into();
    ObjectPath::try_from(text)
        .expect("it only has what paths can have")
        .into()
}

/// No object, or nothing to ask
fn nothing() -> OwnedObjectPath {
    path("/")
}

fn item_path(id: &str) -> OwnedObjectPath {
    path(format!("{COLLECTION}/{id}"))
}

fn last(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn name_of(attribute: &str) -> String {
    let small = attribute.to_lowercase();
    let is_taken = TAKEN.contains(&small.as_str()) || [BYTES, KIND].contains(&attribute);
    match is_taken || attribute.starts_with(PREFIX) {
        true => format!("{PREFIX}{attribute}"),
        false => attribute.to_owned(),
    }
}

/// Lines with names and values, as `byo-passwords` has them
fn write(attributes: &Attributes) -> String {
    let mut lines: Vec<_> = attributes
        .iter()
        .map(|(name, value)| {
            let name = encode(name_of(name).as_bytes());
            format!("{name}={}", encode(value.as_bytes()))
        })
        .collect();
    lines.sort();
    lines.join("\n")
}

fn read(fields: &str) -> Attributes {
    let all = fields.lines().filter_map(|l| l.split_once('='));
    let all = all.map(|(name, value)| (decode(name), decode(value)));
    all.filter(|(name, _)| name != KIND)
        .map(|(name, value)| match name.strip_prefix(PREFIX) {
            Some(name) => (name.to_owned(), value),
            None => (name, value),
        })
        .collect()
}

/// What an entry has to have for a secret. Text looks like a password there, and people can read it.
fn props_of_secret(bytes: &[u8], kind: &str) -> Vec<Prop> {
    let is_text = |t: &&str| !t.contains(|c: char| c.is_control() && c != '\n');
    let text = std::str::from_utf8(bytes).ok().filter(is_text);
    let mut props = Vec::new();
    let mut without = Vec::new();
    match text {
        Some(text) => {
            props.push(val("password", text));
            without.push(BYTES);
        }
        None => {
            let secret = BASE64_STANDARD.encode(bytes);
            let secret = format!("{BYTES}={}", encode(secret.as_bytes()));
            props.extend([val("password", ""), val("secrets", secret)]);
        }
    }
    if kind.is_empty() || kind.starts_with("text/plain") {
        without.push(KIND);
    }
    props.push(val("without", without.join("\n")));
    props
}

/// The group of prime numbers that the specification says (RFC 2409, 6.2)
fn prime() -> BigUint {
    const PRIME: &[u8] = b"FFFFFFFFFFFFFFFFC90FDAA22168C234C4C6628B80DC1CD129024E088A67CC74\
        020BBEA63B139B22514A08798E3404DDEF9519B3CD3A431B302B0A6DF25F14374FE1356D6D51C245E485B576625E7EC6\
        F44C42E9A637ED6B0BFF5CB6F406B7EDEE386BFB5A899FA5AE9F24117C4B1FE649286651ECE65381FFFFFFFFFFFFFFFF";
    BigUint::parse_bytes(PRIME, 16).expect("it is a number")
}

impl Session {
    /// Agree on a key. Returns what the other side needs for the same one.
    fn agree(theirs: &[u8]) -> Option<(Self, Vec<u8>)> {
        let prime = prime();
        let theirs = BigUint::from_bytes_be(theirs);
        let one = BigUint::from(1u8);
        if theirs <= one || theirs >= &prime - &one {
            return None;
        }
        let mut own = Zeroizing::new([0u8; 128]);
        getrandom::fill(&mut *own).ok()?;
        let own = BigUint::from_bytes_be(&*own);
        let public = BigUint::from(2u8).modpow(&own, &prime).to_bytes_be();
        let shared = Zeroizing::new(theirs.modpow(&own, &prime).to_bytes_be());
        let mut whole = Zeroizing::new([0u8; 128]);
        whole[128 - shared.len()..].copy_from_slice(&shared);
        let mut key = Zeroizing::new([0u8; 16]);
        let hkdf = hkdf::Hkdf::<sha2::Sha256>::new(None, &*whole);
        hkdf.expand(&[], &mut *key).ok()?;
        Some((Self::Aes(key), public))
    }

    fn hide(&self, bytes: &[u8]) -> (Vec<u8>, Vec<u8>) {
        use aes::cipher::block_padding::Pkcs7;
        use aes::cipher::{BlockEncryptMut, KeyIvInit};
        match self {
            Self::Plain => (Vec::new(), bytes.to_vec()),
            Self::Aes(key) => {
                let mut iv = [0u8; 16];
                getrandom::fill(&mut iv).expect("the system has random numbers");
                let cipher = cbc::Encryptor::<aes::Aes128>::new((&**key).into(), &iv.into());
                (iv.to_vec(), cipher.encrypt_padded_vec_mut::<Pkcs7>(bytes))
            }
        }
    }

    fn show(&self, secret: &Secret) -> Option<Bytes> {
        use aes::cipher::block_padding::Pkcs7;
        use aes::cipher::{BlockDecryptMut, KeyIvInit};
        let bytes = match self {
            Self::Plain => secret.value.clone(),
            Self::Aes(key) => {
                let iv: [u8; 16] = secret.parameters.as_slice().try_into().ok()?;
                let cipher = cbc::Decryptor::<aes::Aes128>::new((&**key).into(), &iv.into());
                cipher.decrypt_padded_vec_mut::<Pkcs7>(&secret.value).ok()?
            }
        };
        Some(Zeroizing::new(bytes))
    }
}

/// What is known about something in the file
struct Entry {
    label: String,
    attributes: Attributes,
    created: u64,
    modified: u64,
}

/// Seconds since 1970. The offset of the time zone doesn't matter for what programs do with it.
fn seconds(text: &str) -> u64 {
    let number = |from: usize, to: usize| text.get(from..to)?.parse::<i64>().ok();
    let read = || {
        let (y, m, d) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
        let (hour, minute) = (number(11, 13)?, number(14, 16)?);
        // Days since 1970, counted from March on, as leap days are at the end then
        let y = if m <= 2 { y - 1 } else { y };
        let day = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
        let days = 365 * y + y / 4 - y / 100 + y / 400 + day - 719_468;
        u64::try_from(days * 86_400 + hour * 3600 + minute * 60).ok()
    };
    read().unwrap_or(0)
}

impl Secrets {
    pub fn new(out: SharedOut) -> Self {
        Self {
            out,
            state: Arc::default(),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().expect("nobody panics with it")
    }

    /// A `vaults` or `vault` object is there, or is gone if there are no props.
    pub fn change(&self, kind: &str, id: &str, props: Option<&[Prop]>, is_patch: bool) {
        let mut state = self.state();
        match (kind, props) {
            ("vaults", Some(_)) => state.service = Some(id.to_owned()),
            ("vaults", None) => {
                state.service = None;
                // Nobody will answer.
                state.waiting.clear();
            }
            (_, Some(props)) => {
                let old = state.vaults.get(id).copied().filter(|_| is_patch);
                let (order, is_locked) = old.unwrap_or_default();
                let order = prop(props, "order")
                    .and_then(|o| o.parse().ok())
                    .unwrap_or(order);
                let change = props.iter().find(|p| p.key() == "locked");
                let is_locked = match change {
                    Some(Prop::Remove { .. }) => false,
                    Some(_) => true,
                    None => is_locked,
                };
                state.vaults.insert(id.to_owned(), (order, is_locked));
            }
            (_, None) => drop(state.vaults.remove(id)),
        }
    }

    /// An answer to one of our requests
    pub fn answer(&self, seq: u64, props: Vec<Prop>) {
        if let Some(sender) = self.state().waiting.remove(&seq) {
            let _ = sender.send(props);
        }
    }

    async fn ask(&self, kind: &str, props: &[Prop]) -> Result<Vec<Prop>> {
        let (sender, answer) = oneshot::channel();
        {
            let mut state = self.state();
            let Some(service) = state.service.clone() else {
                return Err(Error::Failed("there is no service for passwords".into()));
            };
            state.requests += 1;
            let seq = state.requests;
            state.waiting.insert(seq, sender);
            drop(state);
            self.out.batch(|em| em.request(kind, seq, &service, props));
        }
        let answer = answer.await;
        let props = answer.map_err(|_| Error::Failed("the service for passwords ended".into()))?;
        match prop(&props, "error") {
            Some("locked") => Err(Error::IsLocked("it is locked".into())),
            Some("no-such-entry") => Err(Error::NoSuchObject("it isn’t there any more".into())),
            Some(error) => Err(Error::Failed(error.to_owned())),
            None => Ok(props),
        }
    }

    /// Whether the first file is locked. `None` if there is no file yet.
    fn is_locked(&self) -> Option<bool> {
        let state = self.state();
        let first = state.vaults.values().min_by(|a, b| a.0.total_cmp(&b.0));
        first.map(|v| v.1)
    }

    fn session(&self, path: &str) -> Result<Session> {
        let session = self.state().sessions.get(path).cloned();
        session.ok_or_else(|| Error::NoSession("there is no such session".into()))
    }

    async fn find(&self, attributes: &Attributes) -> Result<Vec<String>> {
        let props = [val("group", GROUP), val("with", write(attributes))];
        let found = self.ask("entries", &props).await?;
        let ids = prop(&found, "ids").unwrap_or_default();
        Ok(ids.lines().map(str::to_owned).collect())
    }

    async fn entry(&self, id: &str) -> Result<Entry> {
        let found = self.ask("entry", &[val("id", id)]).await?;
        let get = |name| prop(&found, name).unwrap_or_default();
        // Nobody can see others by guessing.
        let group = get("group");
        let is_ours = group == GROUP
            || group
                .strip_prefix(GROUP)
                .is_some_and(|g| g.starts_with('/'));
        if !is_ours || has(&found, "removed") {
            return Err(Error::NoSuchObject("there is no such item".into()));
        }
        Ok(Entry {
            label: get("title").to_owned(),
            attributes: read(get("fields")),
            created: seconds(get("created")),
            modified: seconds(get("modified")),
        })
    }

    async fn secret(&self, id: &str, session: &OwnedObjectPath) -> Result<Secret> {
        let key = self.session(session.as_str())?;
        self.entry(id).await?;
        let field = |name| self.ask_field(id, name);
        let mut kind = field(KIND).await?;
        let bytes = field(BYTES).await?;
        let bytes: Bytes = match bytes.is_empty() {
            false => Zeroizing::new(BASE64_STANDARD.decode(&*bytes).unwrap_or_default()),
            true => Zeroizing::new(field("password").await?.as_bytes().to_vec()),
        };
        if kind.is_empty() {
            *kind = "text/plain".to_owned();
        }
        let (parameters, value) = key.hide(&bytes);
        Ok(Secret {
            session: session.clone(),
            parameters,
            value,
            content_type: kind.to_string(),
        })
    }

    async fn ask_field(&self, id: &str, field: &str) -> Result<Zeroizing<String>> {
        let found = self
            .ask("secret", &[val("id", id), val("field", field)])
            .await;
        match found {
            Ok(props) => Ok(prop(&props, "text").unwrap_or_default().to_owned().into()),
            Err(Error::Failed(e)) if e == "no-such-field" => Ok(Zeroizing::default()),
            Err(e) => Err(e),
        }
    }

    /// What was found for something that had to be unlocked first
    async fn id_of(&self, path: &str) -> Result<String> {
        let id = last(path);
        let search = self.state().searches.get(id).cloned();
        match search {
            Some(attributes) => {
                let found = self.find(&attributes).await?.into_iter().next();
                found.ok_or_else(|| Error::NoSuchObject("nothing like that is there".into()))
            }
            None => Ok(id.to_owned()),
        }
    }

    /// Have an object for something in the file, unless there is one.
    async fn serve(&self, connection: &Connection, id: &str) -> Result<OwnedObjectPath> {
        let path = item_path(id);
        let item = Item {
            secrets: self.clone(),
            path: path.to_string(),
        };
        connection.object_server().at(&path, item).await?;
        Ok(path)
    }

    /// Something for the program to show once it wants to, and what to do then
    async fn prompt(
        &self,
        connection: &Connection,
        header: &Header<'_>,
        task: Task,
    ) -> Result<OwnedObjectPath> {
        let who = who(connection, header).await;
        let path = {
            let mut state = self.state();
            state.next += 1;
            let path = format!("{PATH}/prompt/p{}", state.next);
            state.tasks.insert(path.clone(), (task, who));
            path
        };
        let prompt = Prompt {
            secrets: self.clone(),
            path: path.clone(),
        };
        connection.object_server().at(path.as_str(), prompt).await?;
        Ok(self::path(path))
    }

    /// Returns the item.
    async fn create(
        &self,
        connection: &Connection,
        mut props: Vec<Prop>,
        replaces: bool,
    ) -> Result<OwnedObjectPath> {
        if replaces {
            let same = read(prop(&props, "fields").unwrap_or_default());
            let found = self.find(&same).await?;
            for id in found {
                // It isn't the same if it has more.
                if self.entry(&id).await?.attributes == same {
                    props.push(val("id", id));
                    break;
                }
            }
        }
        let made = self.ask("put", &props).await?;
        let path = self
            .serve(connection, prop(&made, "id").unwrap_or_default())
            .await?;
        let emitter = SignalEmitter::new(connection, COLLECTION)?;
        Collection::item_created(&emitter, path.as_ref()).await?;
        Ok(path)
    }

    async fn search(
        &self,
        connection: &Connection,
        attributes: &Attributes,
    ) -> Result<(Vec<OwnedObjectPath>, Vec<OwnedObjectPath>)> {
        match self.is_locked() {
            None => Ok(Default::default()),
            Some(false) => {
                let mut all = Vec::new();
                for id in self.find(attributes).await? {
                    all.push(self.serve(connection, &id).await?);
                }
                Ok((all, Vec::new()))
            }
            // Nobody knows without the password. So there might be one.
            Some(true) => {
                let id = {
                    let mut state = self.state();
                    let known = state.searches.iter().find(|s| s.1 == attributes);
                    match known.map(|k| k.0.clone()) {
                        Some(id) => id,
                        None => {
                            state.next += 1;
                            let id = format!("search{}", state.next);
                            state.searches.insert(id.clone(), attributes.clone());
                            id
                        }
                    }
                };
                Ok((Vec::new(), vec![self.serve(connection, &id).await?]))
            }
        }
    }
}

/// What to call a program, for people
async fn who(connection: &Connection, header: &Header<'_>) -> String {
    let find = async {
        let bus = zbus::fdo::DBusProxy::new(connection).await.ok()?;
        let sender = header.sender()?.to_owned();
        let pid = bus
            .get_connection_unix_process_id(sender.into())
            .await
            .ok()?;
        let name = std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
        Some(name.trim().to_owned())
    };
    find.await
        .unwrap_or_else(|| byo_kit::tr!("An app").to_owned())
}

fn attributes_of(properties: &Options) -> Attributes {
    let get = || {
        let value: &Variant<'static> = properties.get("org.freedesktop.Secret.Item.Attributes")?;
        Attributes::try_from(value.try_clone().ok()?).ok()
    };
    get().unwrap_or_default()
}

#[interface(name = "org.freedesktop.Secret.Service")]
impl Secrets {
    async fn open_session(
        &self,
        algorithm: &str,
        input: Variant<'_>,
        #[zbus(connection)] connection: &Connection,
    ) -> Result<(OwnedVariant, OwnedObjectPath)> {
        let (session, answer) = match algorithm {
            "plain" => (Session::Plain, Variant::from("")),
            "dh-ietf1024-sha256-aes128-cbc-pkcs7" => {
                let theirs = Vec::<u8>::try_from(input)?;
                let agreed = Session::agree(&theirs);
                let (session, own) =
                    agreed.ok_or_else(|| Error::Failed("that isn’t a key".into()))?;
                (session, Variant::from(own))
            }
            _ => {
                let error = zbus::fdo::Error::NotSupported("only plain and dh-ietf1024".into());
                return Err(Error::ZBus(error.into()));
            }
        };
        let path = {
            let mut state = self.state();
            state.next += 1;
            let path = format!("{PATH}/session/s{}", state.next);
            state.sessions.insert(path.clone(), session);
            path
        };
        let object = OpenSession {
            secrets: self.clone(),
            path: path.clone(),
        };
        connection.object_server().at(path.as_str(), object).await?;
        let answer = answer.try_into_owned()?;
        Ok((answer, self::path(path)))
    }

    /// There is only one, which has whatever programs want to put there.
    async fn create_collection(
        &self,
        _properties: Options,
        _alias: &str,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
    ) -> Result<(OwnedObjectPath, OwnedObjectPath)> {
        if self.is_locked().is_some() {
            return Ok((path(COLLECTION), nothing()));
        }
        let prompt = self.prompt(connection, &header, Task::Begin).await?;
        Ok((nothing(), prompt))
    }

    async fn search_items(
        &self,
        attributes: Attributes,
        #[zbus(connection)] connection: &Connection,
    ) -> Result<(Vec<OwnedObjectPath>, Vec<OwnedObjectPath>)> {
        self.search(connection, &attributes).await
    }

    async fn unlock(
        &self,
        objects: Vec<OwnedObjectPath>,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
    ) -> Result<(Vec<OwnedObjectPath>, OwnedObjectPath)> {
        if self.is_locked() == Some(false) {
            return Ok((objects, nothing()));
        }
        let prompt = self.prompt(connection, &header, Task::Unlock(objects));
        Ok((Vec::new(), prompt.await?))
    }

    async fn lock(
        &self,
        objects: Vec<OwnedObjectPath>,
    ) -> Result<(Vec<OwnedObjectPath>, OwnedObjectPath)> {
        if self.is_locked() == Some(false) {
            self.ask("lock", &[]).await?;
        }
        Ok((objects, nothing()))
    }

    async fn get_secrets(
        &self,
        items: Vec<OwnedObjectPath>,
        session: OwnedObjectPath,
    ) -> Result<HashMap<OwnedObjectPath, Secret>> {
        let mut all = HashMap::new();
        for path in items {
            // Those that aren't there are left out.
            let Ok(id) = self.id_of(path.as_str()).await else {
                continue;
            };
            match self.secret(&id, &session).await {
                Ok(secret) => drop(all.insert(path, secret)),
                Err(e @ Error::NoSession(_)) => return Err(e),
                Err(e) => tracing::debug!("no secret for {path}: {e}"),
            }
        }
        Ok(all)
    }

    fn read_alias(&self, name: &str) -> OwnedObjectPath {
        match name {
            "default" | "login" => path(COLLECTION),
            _ => nothing(),
        }
    }

    fn set_alias(&self, _name: &str, _collection: OwnedObjectPath) {}

    #[zbus(property)]
    fn collections(&self) -> Vec<OwnedObjectPath> {
        vec![path(COLLECTION)]
    }
}

struct Collection(Secrets);

#[interface(name = "org.freedesktop.Secret.Collection")]
impl Collection {
    /// People do that, with the files.
    fn delete(&self) -> Result<OwnedObjectPath> {
        let error = zbus::fdo::Error::AccessDenied("it is for all programs".into());
        Err(Error::ZBus(error.into()))
    }

    async fn search_items(
        &self,
        attributes: Attributes,
        #[zbus(connection)] connection: &Connection,
    ) -> Result<Vec<OwnedObjectPath>> {
        let (open, locked) = self.0.search(connection, &attributes).await?;
        Ok(if open.is_empty() { locked } else { open })
    }

    async fn create_item(
        &self,
        properties: Options,
        secret: Secret,
        replace: bool,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
    ) -> Result<(OwnedObjectPath, OwnedObjectPath)> {
        let session = self.0.session(secret.session.as_str())?;
        let bytes = session.show(&secret);
        let bytes = bytes.ok_or_else(|| Error::Failed("it can’t be decrypted".into()))?;
        let label = properties.get("org.freedesktop.Secret.Item.Label");
        let label = label.and_then(|l| <&str>::try_from(&**l).ok());
        let attributes = attributes_of(&properties);
        let mut fields = write(&attributes);
        if !secret.content_type.starts_with("text/plain") && !secret.content_type.is_empty() {
            let kind = encode(secret.content_type.as_bytes());
            fields += &format!("\n{KIND}={kind}");
        }
        let mut props = vec![
            val("title", label.unwrap_or(byo_kit::tr!("Untitled"))),
            val("group", GROUP),
            val("fields", fields.trim_start()),
        ];
        // So that people know what it is
        let names = ["username", "user", "account", "username_value"];
        let name = names.iter().find_map(|n| attributes.get(*n));
        props.extend(name.map(|n| val("username", &**n)));
        props.extend(props_of_secret(&bytes, &secret.content_type));
        if self.0.is_locked() == Some(false) {
            let made = self.0.create(connection, props, replace).await?;
            return Ok((made, nothing()));
        }
        let replaces = replace;
        let task = Task::Create { props, replaces };
        let prompt = self.0.prompt(connection, &header, task).await?;
        Ok((nothing(), prompt))
    }

    #[zbus(property)]
    async fn items(&self, #[zbus(connection)] connection: &Connection) -> Vec<OwnedObjectPath> {
        if self.0.is_locked() != Some(false) {
            return Vec::new();
        }
        let ids = self.0.find(&Attributes::new()).await.unwrap_or_default();
        let all = ids.iter().map(|id| item_path(id)).collect();
        // There can't be new objects as long as someone asks for a property.
        let (secrets, connection) = (self.0.clone(), connection.clone());
        tokio::spawn(async move {
            for id in ids {
                if let Err(e) = secrets.serve(&connection, &id).await {
                    tracing::debug!("no object for a secret: {e}");
                }
            }
        });
        all
    }

    #[zbus(property)]
    fn label(&self) -> String {
        byo_kit::tr!("Passwords").to_owned()
    }

    #[zbus(property)]
    fn locked(&self) -> bool {
        self.0.is_locked() != Some(false)
    }

    #[zbus(property)]
    fn created(&self) -> u64 {
        0
    }

    #[zbus(property)]
    fn modified(&self) -> u64 {
        0
    }

    #[zbus(signal)]
    async fn item_created(emitter: &SignalEmitter<'_>, item: ObjectPath<'_>) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn item_deleted(emitter: &SignalEmitter<'_>, item: ObjectPath<'_>) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn item_changed(emitter: &SignalEmitter<'_>, item: ObjectPath<'_>) -> zbus::Result<()>;
}

struct Item {
    secrets: Secrets,
    path: String,
}

impl Item {
    async fn id(&self) -> Result<String> {
        self.secrets.id_of(&self.path).await
    }

    async fn entry(&self) -> Option<Entry> {
        let id = self.id().await.ok()?;
        self.secrets.entry(&id).await.ok()
    }
}

#[interface(name = "org.freedesktop.Secret.Item")]
impl Item {
    async fn delete(&self, #[zbus(connection)] connection: &Connection) -> Result<OwnedObjectPath> {
        let id = self.id().await?;
        // Only one of ours
        self.secrets.entry(&id).await?;
        self.secrets.ask("remove", &[val("id", &*id)]).await?;
        let emitter = SignalEmitter::new(connection, COLLECTION)?;
        Collection::item_deleted(&emitter, item_path(&id).as_ref()).await?;
        // It can't remove itself while it answers.
        let (connection, path) = (connection.clone(), self.path.clone());
        tokio::spawn(async move {
            let _ = connection
                .object_server()
                .remove::<Self, _>(path.as_str())
                .await;
        });
        Ok(nothing())
    }

    async fn get_secret(&self, session: OwnedObjectPath) -> Result<(Secret,)> {
        let id = self.id().await?;
        // As it is, all parts of it would be answers of their own.
        Ok((self.secrets.secret(&id, &session).await?,))
    }

    async fn set_secret(
        &self,
        secret: Secret,
        #[zbus(connection)] connection: &Connection,
    ) -> Result<()> {
        let bytes = self.secrets.session(secret.session.as_str())?.show(&secret);
        let bytes = bytes.ok_or_else(|| Error::Failed("it can’t be decrypted".into()))?;
        let id = self.id().await?;
        self.secrets.entry(&id).await?;
        let mut props = props_of_secret(&bytes, &secret.content_type);
        props.push(val("id", &*id));
        self.secrets.ask("put", &props).await?;
        let emitter = SignalEmitter::new(connection, COLLECTION)?;
        Collection::item_changed(&emitter, item_path(&id).as_ref()).await?;
        Ok(())
    }

    #[zbus(property)]
    fn locked(&self) -> bool {
        self.secrets.is_locked() != Some(false)
    }

    #[zbus(property)]
    async fn attributes(&self) -> Attributes {
        let search = self.secrets.state().searches.get(last(&self.path)).cloned();
        match self.entry().await {
            Some(entry) => entry.attributes,
            None => search.unwrap_or_default(),
        }
    }

    #[zbus(property)]
    async fn set_attributes(&mut self, attributes: Attributes) -> zbus::Result<()> {
        let error = |e: Error| zbus::Error::Failure(e.to_string());
        let id = self.id().await.map_err(error)?;
        let old = self.secrets.entry(&id).await.map_err(error)?.attributes;
        let gone = old.keys().filter(|k| !attributes.contains_key(*k));
        let gone: Vec<_> = gone.map(|k| encode(name_of(k).as_bytes())).collect();
        let props = [
            val("id", id),
            val("fields", write(&attributes)),
            val("without", gone.join("\n")),
        ];
        self.secrets.ask("put", &props).await.map_err(error)?;
        Ok(())
    }

    #[zbus(property)]
    async fn label(&self) -> String {
        self.entry().await.map(|e| e.label).unwrap_or_default()
    }

    #[zbus(property)]
    async fn set_label(&mut self, label: String) -> zbus::Result<()> {
        let error = |e: Error| zbus::Error::Failure(e.to_string());
        let id = self.id().await.map_err(error)?;
        self.secrets.entry(&id).await.map_err(error)?;
        let props = [val("id", id), val("title", label)];
        self.secrets.ask("put", &props).await.map_err(error)?;
        Ok(())
    }

    #[zbus(property)]
    async fn created(&self) -> u64 {
        self.entry().await.map_or(0, |e| e.created)
    }

    #[zbus(property)]
    async fn modified(&self) -> u64 {
        self.entry().await.map_or(0, |e| e.modified)
    }
}

struct OpenSession {
    secrets: Secrets,
    path: String,
}

#[interface(name = "org.freedesktop.Secret.Session")]
impl OpenSession {
    fn close(&self, #[zbus(connection)] connection: &Connection) {
        self.secrets.state().sessions.remove(&self.path);
        let (connection, path) = (connection.clone(), self.path.clone());
        tokio::spawn(async move {
            let _ = connection
                .object_server()
                .remove::<Self, _>(path.as_str())
                .await;
        });
    }
}

struct Prompt {
    secrets: Secrets,
    path: String,
}

impl Prompt {
    /// Do what it is for. `None` if someone doesn't want it.
    async fn run(
        secrets: &Secrets,
        connection: &Connection,
        task: Task,
        who: &str,
    ) -> Option<OwnedVariant> {
        let props = [val("who", who)];
        if let Err(e) = secrets.ask("unlock", &props).await {
            tracing::debug!("it wasn't unlocked: {e}");
            return None;
        }
        let result = match task {
            Task::Unlock(objects) => Variant::from(objects),
            Task::Begin => Variant::from(path(COLLECTION)),
            Task::Create { props, replaces } => {
                match secrets.create(connection, props, replaces).await {
                    Ok(path) => Variant::from(path),
                    Err(e) => {
                        tracing::warn!("a secret couldn't be saved: {e}");
                        return None;
                    }
                }
            }
        };
        result.try_into_owned().ok()
    }
}

#[interface(name = "org.freedesktop.Secret.Prompt")]
impl Prompt {
    /// Programs wait for `Completed`, not for this.
    fn prompt(&self, _window: &str, #[zbus(connection)] connection: &Connection) {
        let Some((task, who)) = self.secrets.state().tasks.remove(&self.path) else {
            return;
        };
        let (secrets, connection, path) =
            (self.secrets.clone(), connection.clone(), self.path.clone());
        tokio::spawn(async move {
            let empty = task.no_result();
            let result = Self::run(&secrets, &connection, task, &who).await;
            let is_dismissed = result.is_none();
            if let Ok(emitter) = SignalEmitter::new(&connection, path.as_str()) {
                let result = result.unwrap_or(empty);
                let _ = Self::completed(&emitter, is_dismissed, result.into()).await;
            }
            let _ = connection
                .object_server()
                .remove::<Self, _>(path.as_str())
                .await;
        });
    }

    async fn dismiss(&self, #[zbus(signal_emitter)] emitter: SignalEmitter<'_>) -> Result<()> {
        let task = self.secrets.state().tasks.remove(&self.path);
        if let Some((task, _)) = task {
            Self::completed(&emitter, true, task.no_result().into()).await?;
        }
        Ok(())
    }

    #[zbus(signal)]
    async fn completed(
        emitter: &SignalEmitter<'_>,
        dismissed: bool,
        result: Variant<'_>,
    ) -> zbus::Result<()>;
}

/// Have the objects there. The name comes when there is something behind it.
pub async fn serve(connection: &Connection, secrets: &Secrets) -> zbus::Result<()> {
    let server = connection.object_server();
    server.at(PATH, secrets.clone()).await?;
    for path in [COLLECTION, ALIAS] {
        server.at(path, Collection(secrets.clone())).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use byo_kit::out::flag;

    use super::*;

    #[test]
    fn attributes_and_secrets() {
        let all = [
            ("xdg:schema", "org.x"),
            ("Password", "no"),
            ("user", "ana b"),
        ];
        let all: Attributes = all.map(|(a, b)| (a.to_owned(), b.to_owned())).into();
        let lines = write(&all);
        assert_eq!(
            lines,
            "attribute%3APassword=no\nuser=ana%20b\nxdg%3Aschema=org.x"
        );
        assert_eq!(read(&format!("{lines}\nPIN\nsecret-type=a%2Fb")), all);
        let text = props_of_secret("p\u{e4}ss".as_bytes(), "text/plain");
        assert_eq!(prop(&text, "password"), Some("p\u{e4}ss"));
        let bytes = props_of_secret(&[0, 255], "a/b");
        assert_eq!(prop(&bytes, "secrets"), Some("secret-base64=AP8%3D"));
        assert_eq!(prop(&bytes, "password"), Some(""));
        assert_eq!(seconds("2026-12-26T13:20"), 1_798_291_200);
        assert_eq!(seconds("2024-02-29T00:00"), 1_709_164_800);
        assert_eq!(seconds(""), 0);
    }

    #[test]
    fn both_sides_have_the_same_key() {
        // What the other side does
        let (secret, prime) = (BigUint::from(123_456_789u64), prime());
        assert_eq!(prime.bits(), 1024);
        let public = BigUint::from(2u8).modpow(&secret, &prime);
        let (ours, own) = Session::agree(&public.to_bytes_be()).unwrap();
        let shared = BigUint::from_bytes_be(&own)
            .modpow(&secret, &prime)
            .to_bytes_be();
        let mut whole = [0u8; 128];
        whole[128 - shared.len()..].copy_from_slice(&shared);
        let mut key = Zeroizing::new([0u8; 16]);
        hkdf::Hkdf::<sha2::Sha256>::new(None, &whole)
            .expand(&[], &mut *key)
            .unwrap();
        let (parameters, value) = Session::Aes(key).hide(b"geheim");
        let secret = Secret {
            session: nothing(),
            parameters,
            value,
            content_type: String::new(),
        };
        assert_eq!(&**ours.show(&secret).unwrap(), b"geheim");
        assert!(Session::agree(&[1]).is_none() && Session::agree(&prime.to_bytes_be()).is_none());
    }

    #[test]
    fn locked_or_not() {
        let secrets = Secrets::new(byo_kit::out::test_out().0);
        assert_eq!(secrets.is_locked(), None);
        let order = |o: &str| val("order", o);
        secrets.change("vault", "p:b", Some(&[order("1")]), false);
        secrets.change("vault", "p:a", Some(&[order("0"), flag("locked")]), false);
        assert_eq!(secrets.is_locked(), Some(true));
        secrets.change("vault", "p:a", Some(&[val("label", "x")]), true);
        assert_eq!(secrets.is_locked(), Some(true));
        secrets.change("vault", "p:a", Some(&[Prop::remove("locked")]), true);
        assert_eq!(secrets.is_locked(), Some(false));
        secrets.change("vault", "p:a", None, false);
        assert_eq!(secrets.is_locked(), Some(false));
    }
}
