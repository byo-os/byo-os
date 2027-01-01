//! polkit asks its agent whenever a program wants something that needs a password, such as installing packages. There is one
//! for each session, and this is ours. It only passes on what there is to ask, see `login.rs`.
//!
//! polkit believes its own program (`helper.rs`), not us. So if this says that it was them, that alone allows nothing.

use std::collections::HashMap;
use std::ffi::CStr;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use futures_util::StreamExt as _;
use tokio::sync::{Mutex, oneshot};
use zbus::message::{Header, Type};
use zbus::{Connection, MatchRule, MessageStream, OwnedObjectPath, OwnedVariant, Variant};
use zeroize::Zeroizing;

use byo_kit::tr;

use crate::helper::Secret;

const POLKIT: &str = "org.freedesktop.PolicyKit1";
const PATH: &str = "/org/freedesktop/PolicyKit1/Authority";
const AUTHORITY: &str = "org.freedesktop.PolicyKit1.Authority";
const OUR_PATH: &str = "/org/byo/PolicyKit1/AuthenticationAgent";
const LOGIND: &str = "org.freedesktop.login1";
/// What `pkexec` asks about. Only for this one, polkit itself says which command it is.
const RUNS_COMMAND: &str = "org.freedesktop.policykit.exec";

pub enum News {
    Asks(Request),
    /// Whoever wanted it doesn't any more.
    Cancelled(Secret),
    /// polkit has ended, and with it all that it asked.
    Gone,
}

/// Something that needs a password
pub struct Request {
    pub about: About,
    pub cookie: Secret,
    /// Whether it was them. It is as good as a no if this is dropped.
    pub done: oneshot::Sender<bool>,
}

/// What people are told about it
#[derive(Debug, Clone, PartialEq, Default)]
pub struct About {
    pub action: String,
    /// What whoever has made the action says that it is
    pub message: String,
    pub vendor: String,
    pub command: String,
    pub program: String,
    /// Whose password it can be. There is at least one.
    pub people: Vec<Person>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Person {
    pub id: u32,
    pub user: String,
    pub name: String,
}

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.freedesktop.PolicyKit1.Error")]
enum Error {
    #[zbus(error)]
    ZBus(zbus::Error),
    Cancelled(String),
    Failed(String),
    NotAuthorized(String),
}

type Tell = Arc<dyn Fn(News) + Send + Sync>;

#[derive(Clone)]
struct Agent {
    tell: Tell,
    /// The connection that polkit has. Nobody else may ask for passwords here.
    polkit: Arc<Mutex<Option<String>>>,
}

/// Runs on a thread of its own. Without polkit, or if there is an agent already, nothing happens.
pub fn start(tell: impl Fn(News) + Send + Sync + 'static) {
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        let result = runtime
            .map_err(zbus::Error::from)
            .and_then(|r| r.block_on(run(Arc::new(tell))));
        if let Err(e) = result {
            tracing::info!("polkit can't ask for passwords here: {e}");
        }
    });
}

async fn run(tell: Tell) -> zbus::Result<()> {
    let connection = Connection::system().await?;
    let session = session(&connection).await?;
    let agent = Agent {
        tell,
        polkit: Arc::default(),
    };
    connection
        .object_server()
        .at(OUR_PATH, agent.clone())
        .await?;
    let rule = MatchRule::builder()
        .msg_type(Type::Signal)
        .sender("org.freedesktop.DBus")
        .member("NameOwnerChanged")
        .arg(0, POLKIT)
        .build()?;
    let mut owners = MessageStream::for_match_rule(rule, &connection, None).await?;
    agent.register(&connection, &session).await;
    while let Some(Ok(signal)) = owners.next().await {
        let (_, _, new): (String, String, String) = signal.body().deserialize()?;
        // It was started because we wanted to register.
        if agent.polkit.lock().await.as_ref() == Some(&new) {
            continue;
        }
        *agent.polkit.lock().await = None;
        (agent.tell)(News::Gone);
        if !new.is_empty() {
            agent.register(&connection, &session).await;
        }
    }
    Ok(())
}

/// What logind calls the session that this is in
async fn session(connection: &Connection) -> zbus::Result<String> {
    if let Some(id) = std::env::var("XDG_SESSION_ID")
        .ok()
        .filter(|i| !i.is_empty())
    {
        return Ok(id);
    }
    let manager = Some("org.freedesktop.login1.Manager");
    let own = (std::process::id(),);
    let path = "/org/freedesktop/login1";
    let answer = connection
        .call_method(Some(LOGIND), path, manager, "GetSessionByPID", &own)
        .await?;
    let path: OwnedObjectPath = answer.body().deserialize()?;
    let properties = Some("org.freedesktop.DBus.Properties");
    let id = ("org.freedesktop.login1.Session", "Id");
    let answer = connection
        .call_method(Some(LOGIND), &path, properties, "Get", &id)
        .await?;
    let id: OwnedVariant = answer.body().deserialize()?;
    String::try_from(id)
}

/// The language that polkit should tell people in
fn locale() -> String {
    let all = ["LC_ALL", "LC_MESSAGES", "LANG"].into_iter();
    let mut all = all.filter_map(|name| std::env::var(name).ok());
    all.find(|l| !l.is_empty())
        .unwrap_or_else(|| "C".to_owned())
}

impl Agent {
    async fn register(&self, connection: &Connection, session: &str) {
        // It may ask before we know that it was polkit that has answered, so that waits for this.
        let mut polkit = self.polkit.lock().await;
        let session = HashMap::from([("session-id", Variant::from(session))]);
        let body = (("unix-session", session), locale(), OUR_PATH);
        let method = "RegisterAuthenticationAgent";
        let answer = connection.call_method(Some(POLKIT), PATH, Some(AUTHORITY), method, &body);
        match answer.await {
            Ok(answer) => *polkit = answer.header().sender().map(ToString::to_string),
            // Such as that of another desktop, which this is a window of
            Err(e) => tracing::info!("polkit doesn't ask here, maybe as another agent does: {e}"),
        }
    }

    async fn is_polkit(&self, header: &Header<'_>) -> bool {
        let sender = header.sender().map(ToString::to_string);
        sender.is_some() && *self.polkit.lock().await == sender
    }

    /// Who says that they have made an action
    async fn vendor(&self, connection: &Connection, action: &str) -> Option<String> {
        type Action = (
            String,
            String,
            String,
            String,
            String,
            String,
            u32,
            u32,
            u32,
            HashMap<String, String>,
        );
        let body = ("",);
        let answer = connection.call_method(
            Some(POLKIT),
            PATH,
            Some(AUTHORITY),
            "EnumerateActions",
            &body,
        );
        // It isn't worth waiting for.
        let answer = tokio::time::timeout(Duration::from_secs(2), answer).await;
        let all: Vec<Action> = answer.ok()?.ok()?.body().deserialize().ok()?;
        let found = all.into_iter().find(|a| a.0 == action);
        found.map(|a| a.3).filter(|v| !v.is_empty())
    }
}

#[zbus::interface(name = "org.freedesktop.PolicyKit1.AuthenticationAgent")]
impl Agent {
    /// It gets its answer once someone has decided.
    #[allow(clippy::too_many_arguments)]
    async fn begin_authentication(
        &self,
        action_id: String,
        message: String,
        _icon_name: String,
        details: HashMap<String, String>,
        cookie: String,
        identities: Vec<(String, HashMap<String, OwnedVariant>)>,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
    ) -> Result<(), Error> {
        let cookie = Zeroizing::new(cookie);
        if !self.is_polkit(&header).await {
            return Err(Error::NotAuthorized("Only polkit may ask".to_owned()));
        }
        if cookie.contains(['\n', '\0']) {
            return Err(Error::Failed("Invalid cookie".to_owned()));
        }
        let people = people(&identities);
        if people.is_empty() {
            return Err(Error::Failed(
                "No user on this computer can authorize this".to_owned(),
            ));
        }
        let vendor = self.vendor(connection, &action_id).await;
        let command = details.get("command_line");
        let about = About {
            message,
            vendor: vendor.unwrap_or_default(),
            command: command
                .filter(|_| action_id == RUNS_COMMAND)
                .cloned()
                .unwrap_or_default(),
            program: asking(&details, Path::new("/proc")),
            action: action_id,
            people,
        };
        let (done, decided) = oneshot::channel();
        (self.tell)(News::Asks(Request {
            about,
            cookie,
            done,
        }));
        match decided.await {
            Ok(true) => Ok(()),
            _ => Err(Error::Cancelled("Not authorized".to_owned())),
        }
    }

    async fn cancel_authentication(
        &self,
        cookie: String,
        #[zbus(header)] header: Header<'_>,
    ) -> Result<(), Error> {
        let cookie = Zeroizing::new(cookie);
        if !self.is_polkit(&header).await {
            return Err(Error::NotAuthorized("Only polkit may ask".to_owned()));
        }
        (self.tell)(News::Cancelled(cookie));
        Ok(())
    }
}

/// Those with a password. Whoever this belongs to is the first, if they are one of them.
fn people(identities: &[(String, HashMap<String, OwnedVariant>)]) -> Vec<Person> {
    let users = identities.iter().filter(|(kind, _)| kind == "unix-user");
    let ids = users.filter_map(|(_, details)| u32::try_from(details.get("uid")?).ok());
    let mut all: Vec<Person> = ids.filter_map(person).collect();
    // SAFETY: it only returns a number.
    let own = unsafe { libc::getuid() };
    all.sort_by_key(|p| (p.id != own, p.name.to_lowercase(), p.id));
    all.dedup_by_key(|p| p.id);
    all
}

fn person(id: u32) -> Option<Person> {
    let mut space = vec![0; 16 * 1024];
    let mut found = std::ptr::null_mut();
    // SAFETY: the texts are in `space`, which lives until they are copied, and `found` is `entry`, or nothing.
    unsafe {
        let mut entry: libc::passwd = std::mem::zeroed();
        libc::getpwuid_r(
            id,
            &raw mut entry,
            space.as_mut_ptr(),
            space.len(),
            &raw mut found,
        );
        if found.is_null() || entry.pw_name.is_null() {
            return None;
        }
        let text = |text: *const libc::c_char| match text.is_null() {
            true => String::new(),
            false => CStr::from_ptr(text).to_string_lossy().into_owned(),
        };
        let user = text(entry.pw_name);
        // The program of polkit gets it as an argument.
        if user.is_empty() || user.starts_with('-') || user.contains('\n') {
            return None;
        }
        let about = text(entry.pw_gecos);
        let name = about.split(',').next().unwrap_or_default().trim();
        let name = if name.is_empty() { user.as_str() } else { name }.to_owned();
        Some(Person { id, user, name })
    }
}

/// The program that wants something. polkit knows its process, and the kernel which file that runs. What programs say about
/// themselves, such as their name or arguments, doesn't count.
fn asking(details: &HashMap<String, String>, processes: &Path) -> String {
    // The subject is who may do it or not, the caller whoever asks polkit about them.
    let ids = ["polkit.subject-pid", "polkit.caller-pid"];
    let ids = ids.iter().filter_map(|key| details.get(*key)?.parse().ok());
    let ids: Vec<u32> = ids.collect();
    let file = |id: &u32| std::fs::read_link(processes.join(id.to_string()).join("exe")).ok();
    if let Some(path) = ids.iter().find_map(file) {
        return path.display().to_string();
    }
    match ids.first() {
        Some(id) => tr!(
            "process {number}, which belongs to someone else or has ended",
            number = id.to_string()
        ),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_it_can_be() {
        // SAFETY: it only returns a number.
        let own = unsafe { libc::getuid() };
        let user = |id: u32| {
            let details = HashMap::from([("uid".to_owned(), OwnedVariant::from(id))]);
            ("unix-user".to_owned(), details)
        };
        let group = ("unix-group".to_owned(), HashMap::new());
        let all = people(&[group, user(4_000_000_123), user(0), user(own), user(own)]);
        assert_eq!(all[0].id, own);
        assert_eq!(all.len(), if own == 0 { 1 } else { 2 });
        assert!(all.iter().all(|p| !p.user.is_empty() && !p.name.is_empty()));
        assert!(people(&[]).is_empty());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_kernel_says_who_asks() {
        let own = std::process::id().to_string();
        let mut details = HashMap::from([
            ("polkit.subject-pid".to_owned(), own),
            ("program".to_owned(), "/usr/bin/nice-program".to_owned()),
        ]);
        let real = std::env::current_exe().unwrap().display().to_string();
        assert_eq!(asking(&details, Path::new("/proc")), real);
        details.insert("polkit.subject-pid".to_owned(), "12".to_owned());
        let unknown = asking(&details, Path::new("/nowhere"));
        assert!(unknown.starts_with("process 12"), "{unknown}");
        details.insert("polkit.subject-pid".to_owned(), "../1".to_owned());
        assert_eq!(asking(&details, Path::new("/proc")), "");
    }
}
