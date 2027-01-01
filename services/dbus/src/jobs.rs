//! What takes long in other programs: each is a `task`.
//!
//! KDE's programs ask `org.kde.JobViewServer` for a view of each job. Others, such as browsers,
//! only say how far everything together is, with a signal that Unity's launcher has introduced.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use byo::Prop;
use futures_util::StreamExt;
use zbus::message::Header;
use zbus::{
    Connection, MatchRule, MessageStream, ObjectPath, OwnedObjectPath, OwnedVariant, Variant,
    interface,
};

use byo_kit::out::{SharedOut, clean, val};

pub const NAME: &str = "org.kde.JobViewServer";
pub const PATH: &str = "/JobViewServer";
const VIEW: &str = "org.kde.JobViewV3";
const LAUNCHER: &str = "com.canonical.Unity.LauncherEntry";

/// For `byo-apps`
const BADGE: &str = "app-badge";

/// What jobs of KDE can do, as flags
const KILL: i32 = 1;
const SUSPEND: i32 = 2;

type Map = HashMap<String, OwnedVariant>;

struct Job {
    /// Who has it. It is gone when they are.
    sender: String,
    props: Vec<Prop>,
}

#[derive(Default)]
struct All {
    last: u32,
    jobs: HashMap<u32, Job>,
    /// Those of whole programs, by sender and app
    entries: HashMap<(String, String), u32>,
    counts: HashMap<(String, String), Count>,
}

/// How much is new in a program
#[derive(Default)]
struct Count {
    /// Of its object
    number: u32,
    count: u64,
    is_visible: bool,
}

#[derive(Clone)]
pub struct Jobs {
    out: SharedOut,
    all: Arc<Mutex<All>>,
}

fn number(value: &OwnedVariant) -> Option<f64> {
    Some(match &**value {
        Variant::U8(n) => f64::from(*n),
        Variant::I32(n) => f64::from(*n),
        Variant::U32(n) => f64::from(*n),
        Variant::I64(n) => *n as f64,
        Variant::U64(n) => *n as f64,
        Variant::F64(n) => *n,
        _ => return None,
    })
}

fn words(value: &OwnedVariant) -> Option<&str> {
    value.downcast_ref::<&str>().ok()
}

fn is_true(map: &Map, name: &str) -> Option<bool> {
    map.get(name)?.downcast_ref::<bool>().ok()
}

fn set(props: &mut Vec<Prop>, name: &str, value: Option<String>) {
    props.retain(|p| !matches!(p, Prop::Value { key, .. } if key == name));
    props.extend(value.map(|v| val(name, v)));
}

/// What a job of KDE says, on top of what it has said before
fn apply(props: &mut Vec<Prop>, map: &Map) {
    let text = |name: &str| map.get(name).and_then(words).map(|t| clean(t, 300));
    let count = |name: &str| map.get(name).and_then(number);
    if let Some(title) = text("title") {
        set(props, "title", Some(title));
    }
    // The second one is mostly where it goes to.
    let names = ["infoMessage", "descriptionValue2", "descriptionValue1"];
    let status = names.iter().find_map(|n| text(n).filter(|t| !t.is_empty()));
    if status.is_some() {
        set(props, "status", status);
    }
    if let Some(percent) = count("percent") {
        set(props, "progress", Some(percent.to_string()));
    }
    let kinds = [("Bytes", "bytes"), ("Files", "files"), ("Items", "items")];
    for (kind, unit) in kinds {
        let total = count(&format!("total{kind}")).filter(|t| *t > 0.0);
        // Bytes come first, if there are any.
        let old = crate::prop(props, "unit").map(str::to_owned);
        if total.is_some() && (old.is_none() || kind == "Bytes") {
            set(props, "unit", Some(unit.to_owned()));
        }
        if crate::prop(props, "unit") == Some(unit) {
            if let Some(total) = total {
                set(props, "total", Some(total.to_string()));
            }
            if let Some(done) = count(&format!("processed{kind}")) {
                set(props, "done", Some(done.to_string()));
            }
        }
    }
    if let Some(is_paused) = is_true(map, "suspended") {
        let state = if is_paused { "paused" } else { "running" };
        set(props, "state", Some(state.to_owned()));
    }
}

impl Jobs {
    pub fn new(out: SharedOut) -> Self {
        let all = Arc::default();
        Self { out, all }
    }

    fn start(&self, sender: &str, props: Vec<Prop>) -> u32 {
        let mut all = self.all.lock().expect("nobody panics with it");
        all.last += 1;
        let number = all.last;
        self.show(number, &props);
        let sender = sender.to_owned();
        all.jobs.insert(number, Job { sender, props });
        number
    }

    fn show(&self, number: u32, props: &[Prop]) {
        self.out
            .batch(|em| em.upsert("task", &format!("j{number}"), props));
    }

    /// Change one. `sender` has to be who has it.
    fn change(&self, number: u32, sender: &str, f: impl FnOnce(&mut Vec<Prop>)) {
        let mut all = self.all.lock().expect("nobody panics with it");
        if let Some(job) = all.jobs.get_mut(&number).filter(|j| j.sender == sender) {
            let old = job.props.clone();
            f(&mut job.props);
            if job.props != old {
                self.show(number, &job.props);
            }
        }
    }

    fn hide(&self, number: u32) {
        let mut all = self.all.lock().expect("nobody panics with it");
        all.entries.retain(|_, n| *n != number);
        if all.jobs.remove(&number).is_some() {
            self.out
                .batch(|em| em.destroy("task", &format!("j{number}")));
        }
    }

    fn end(&self, number: u32, sender: &str, error: Option<&str>) {
        match error.filter(|e| !e.is_empty()) {
            Some(error) => self.change(number, sender, |props| {
                set(props, "state", Some("failed".to_owned()));
                set(props, "status", Some(clean(error, 300)));
            }),
            None => {
                let all = self.all.lock().expect("nobody panics with it");
                let is_it = all.jobs.get(&number).is_some_and(|j| j.sender == sender);
                drop(all);
                if is_it {
                    self.hide(number);
                }
            }
        }
    }

    /// Someone did something with one of them.
    pub async fn event(&self, connection: &Connection, kind: &str, target: &str) {
        let Some(number) = target.strip_prefix('j').and_then(|n| n.parse().ok()) else {
            return;
        };
        let signal = match kind {
            "pause" => "suspendRequested",
            "resume" => "resumeRequested",
            "cancel" => "cancelRequested",
            "close" => return self.hide(number),
            _ => return,
        };
        let sender = {
            let all = self.all.lock().expect("nobody panics with it");
            all.jobs.get(&number).map(|j| j.sender.clone())
        };
        if let Some(sender) = sender {
            let path = path_of(number);
            let to = Some(sender.as_str());
            let result = connection.emit_signal(to, path.as_str(), VIEW, signal, &());
            if let Err(e) = result.await {
                tracing::warn!("can't tell {sender}: {e}");
            }
        }
    }

    /// Hear about programs that say how far they are, and about those that end.
    pub async fn watch(self, connection: Connection) {
        if let Err(e) = self.listen(&connection).await {
            tracing::warn!("can't look for progress: {e}");
        }
    }

    async fn listen(&self, connection: &Connection) -> zbus::Result<()> {
        let signals = || MatchRule::builder().msg_type(zbus::message::Type::Signal);
        let updates = signals().interface(LAUNCHER).member("Update");
        let gone = signals()
            .sender("org.freedesktop.DBus")
            .member("NameOwnerChanged");
        let mut updates = MessageStream::for_match_rule(updates.build()?, connection, None).await?;
        let mut gone = MessageStream::for_match_rule(gone.build()?, connection, None).await?;
        loop {
            tokio::select! {
                Some(Ok(message)) = updates.next() => {
                    let sender = message.header().sender().map(ToString::to_string);
                    if let (Some(sender), Ok((app, map))) =
                        (sender, message.body().deserialize::<(String, Map)>())
                    {
                        self.entry(&sender, &app, &map);
                    }
                }
                Some(Ok(message)) = gone.next() => {
                    if let Ok((name, _, new)) =
                        message.body().deserialize::<(String, String, String)>()
                        && new.is_empty()
                    {
                        self.forget(&name);
                    }
                }
                else => return Ok(()),
            }
        }
    }

    /// A program is gone, and its jobs with it.
    fn forget(&self, sender: &str) {
        let gone: Vec<u32> = {
            let mut all = self.all.lock().expect("nobody panics with it");
            all.counts.retain(|(of, _), count| {
                if of == sender {
                    let id = format!("b{}", count.number);
                    self.out.batch(|em| em.destroy(BADGE, &id));
                }
                of != sender
            });
            let jobs = all.jobs.iter().filter(|(_, j)| j.sender == sender);
            jobs.map(|(n, _)| *n).collect()
        };
        for number in gone {
            self.hide(number);
        }
    }

    /// The number at the icon of a program, such as how much mail nobody has read. It is there while the program runs.
    fn count(&self, key: &(String, String), map: &Map) {
        if !map.contains_key("count") && !map.contains_key("count-visible") {
            return;
        }
        let mut all = self.all.lock().expect("nobody panics with it");
        let All { counts, last, .. } = &mut *all;
        let count = counts.entry(key.clone()).or_insert_with(|| {
            *last += 1;
            Count {
                number: *last,
                ..Count::default()
            }
        });
        if let Some(number) = map.get("count").and_then(number) {
            count.count = number.max(0.0) as u64;
        }
        if let Some(is_visible) = is_true(map, "count-visible") {
            count.is_visible = is_visible;
        }
        let shown = if count.is_visible { count.count } else { 0 };
        let props = [val("for", &*key.1), val("count", shown.to_string())];
        let id = format!("b{}", count.number);
        self.out.batch(|em| em.upsert(BADGE, &id, &props));
    }

    /// What a program says about all it does. It only mentions what has changed.
    fn entry(&self, sender: &str, app: &str, map: &Map) {
        let app = app.rsplit('/').next().unwrap_or(app);
        let app = clean(app.strip_suffix(".desktop").unwrap_or(app), 200);
        let key = (sender.to_owned(), app.clone());
        self.count(&key, map);
        let old = {
            let all = self.all.lock().expect("nobody panics with it");
            all.entries.get(&key).copied()
        };
        let progress = map.get("progress").and_then(number);
        let progress = progress.map(|p| (p * 100.0).to_string());
        match (is_true(map, "progress-visible"), old) {
            (Some(false), Some(number)) => self.hide(number),
            (Some(true), None) => {
                let mut props = vec![val("app-id", app), val("state", "running")];
                set(&mut props, "progress", progress);
                let number = self.start(sender, props);
                let mut all = self.all.lock().expect("nobody panics with it");
                all.entries.insert(key, number);
            }
            (_, Some(number)) if progress.is_some() => {
                self.change(number, sender, |props| set(props, "progress", progress));
            }
            _ => {}
        }
    }
}

fn path_of(number: u32) -> OwnedObjectPath {
    let path = ObjectPath::try_from(format!("{PATH}/JobView_{number}"));
    path.expect("it has only valid characters").into()
}

fn sender_of(header: &Header<'_>) -> String {
    header.sender().map(ToString::to_string).unwrap_or_default()
}

#[interface(name = "org.kde.JobViewServerV2")]
impl Jobs {
    #[zbus(name = "requestView")]
    async fn request_view(
        &self,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
        desktop_entry: &str,
        capabilities: i32,
        hints: Map,
    ) -> zbus::fdo::Result<OwnedObjectPath> {
        let sender = sender_of(&header);
        let can = [(SUSPEND, "pause"), (KILL, "cancel")];
        let can = can.iter().filter(|(flag, _)| capabilities & flag != 0);
        let can: Vec<_> = can.map(|(_, name)| *name).collect();
        let mut props = vec![
            val("app-id", clean(desktop_entry, 200)),
            val("can", can.join(" ")),
            val("state", "running"),
        ];
        apply(&mut props, &hints);
        let number = self.start(&sender, props);
        let jobs = self.clone();
        let path = path_of(number);
        let view = View { jobs, number };
        connection.object_server().at(&path, view).await?;
        Ok(path)
    }
}

struct View {
    jobs: Jobs,
    number: u32,
}

#[interface(name = "org.kde.JobViewV3")]
impl View {
    #[zbus(name = "update")]
    async fn update(&self, #[zbus(header)] header: Header<'_>, properties: Map) {
        let sender = sender_of(&header);
        self.jobs
            .change(self.number, &sender, |props| apply(props, &properties));
    }

    #[zbus(name = "terminate")]
    async fn terminate(
        &self,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
        error_code: u32,
        error_message: &str,
        _hints: Map,
    ) {
        // KDE's code for something that people have stopped themselves
        const CANCELED: u32 = 1;
        let error = (error_code > CANCELED).then_some(error_message);
        self.jobs.end(self.number, &sender_of(&header), error);
        let (connection, path) = (connection.clone(), path_of(self.number));
        // It can't go while it is used.
        tokio::spawn(async move {
            let _ = connection.object_server().remove::<Self, _>(&path).await;
        });
    }

    #[zbus(signal, name = "cancelRequested")]
    async fn cancel_requested(emitter: &zbus::object_server::SignalEmitter<'_>)
    -> zbus::Result<()>;
    #[zbus(signal, name = "suspendRequested")]
    async fn suspend_requested(
        emitter: &zbus::object_server::SignalEmitter<'_>,
    ) -> zbus::Result<()>;
    #[zbus(signal, name = "resumeRequested")]
    async fn resume_requested(emitter: &zbus::object_server::SignalEmitter<'_>)
    -> zbus::Result<()>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo_kit::out::test_out;

    fn map(all: &[(&str, OwnedVariant)]) -> Map {
        let all = all
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.try_clone().unwrap()));
        all.collect()
    }

    #[test]
    fn jobs_become_tasks() {
        let (out, sent) = test_out();
        let jobs = Jobs::new(out);
        let number = jobs.start(":1.5", vec![val("title", "x")]);
        let text = |t: &'static str| OwnedVariant::from(zbus::Str::from(t));
        let first = map(&[
            ("title", text("Copying")),
            ("descriptionValue2", text("/tmp")),
            ("totalFiles", 3u64.into()),
            ("totalBytes", 900u64.into()),
            ("processedBytes", 90u64.into()),
        ]);
        jobs.change(number, ":1.5", |props| apply(props, &first));
        let said = sent();
        for part in ["title=Copying", "unit=bytes", "total=900", "done=90"] {
            assert!(said.contains(part), "{part} in {said}");
        }
        // Not by others
        jobs.change(number, ":1.6", |props| {
            apply(props, &map(&[("percent", 5u32.into())]))
        });
        jobs.end(number, ":1.6", None);
        assert_eq!(sent(), "");
        jobs.end(number, ":1.5", Some("No space"));
        assert!(sent().contains("state=failed"));
        jobs.forget(":1.5");
        assert!(sent().contains("-task j1"));
    }

    #[test]
    fn counts_at_icons() {
        let (out, sent) = test_out();
        let jobs = Jobs::new(out);
        let app = "application://org.mozilla.Thunderbird.desktop";
        jobs.entry(":1.7", app, &map(&[("count", 3i64.into())]));
        assert!(sent().contains("+app-badge b1 for=org.mozilla.Thunderbird count=0"));
        jobs.entry(":1.7", app, &map(&[("count-visible", true.into())]));
        assert!(sent().contains("+app-badge b1 for=org.mozilla.Thunderbird count=3"));
        jobs.entry(":1.7", app, &map(&[("progress", 0.5.into())]));
        assert_eq!(sent(), "");
        jobs.forget(":1.7");
        assert!(sent().contains("-app-badge b1"));
    }

    #[test]
    fn whole_programs() {
        let (out, sent) = test_out();
        let jobs = Jobs::new(out);
        let app = "application://firefox.desktop";
        let shown = map(&[("progress-visible", true.into()), ("progress", 0.25.into())]);
        jobs.entry(":1.7", app, &shown);
        let said = sent();
        assert!(
            said.contains("app-id=firefox") && said.contains("progress=25"),
            "{said}"
        );
        jobs.entry(":1.7", app, &map(&[("progress", 0.5.into())]));
        assert!(sent().contains("progress=50"));
        jobs.entry(":1.7", app, &map(&[("progress-visible", false.into())]));
        assert!(sent().contains("-task j1"));
    }
}
