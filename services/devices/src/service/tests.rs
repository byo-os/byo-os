//! Whole devices on this computer that connect with each other, without a server or a network.

use std::collections::BTreeMap;
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use byo::Prop;
use byo_devices_server::answers::Answers;
use byo_devices_server::host::{self, Host};
use byo_devices_server::settings::Settings;
use byo_kit::out::{test_out, val};
use byo_kit::props::get;
use byo_kit::web::{Fetch, Reply, Request, Trouble};
use byo_link::account::Info;
use byo_link::grants::Feature;
use byo_link::{AccountId, TransportId};
use byo_peers::{Error, Pass, Server, pass_props, serve_props};

use super::questions::About;
use super::{Input, Outside, Service};
use crate::net::{Net, api};
use crate::store::Store;

/// Nothing here should take anywhere near that long.
const LONGEST: Duration = Duration::from_secs(30);

struct Nowhere;

impl Fetch for Nowhere {
    fn get(&self, _: &Request) -> Result<Reply, Trouble> {
        Err(Trouble::Offline)
    }
}

/// Our own server on this computer
struct Home {
    runtime: tokio::runtime::Runtime,
    host: Host,
    /// The codes in the emails that it has sent
    codes: Arc<Mutex<Vec<String>>>,
}

impl Home {
    fn new() -> Self {
        let text = "host = \"localhost\"\ndomain = \"localhost\"\nhttp = \"127.0.0.1:0\"\nudp = \"127.0.0.1:0\"\n\
                    accounts = \"open\"\n[mail]\nserver = \"smtps://localhost\"\nfrom = \"a@example.org\"";
        let mut settings = Settings::parse(text).unwrap();
        settings.is_plain = true;
        let codes = Arc::new(Mutex::new(Vec::new()));
        let sent = codes.clone();
        let send = move |_: &str, code: &str| {
            sent.lock().unwrap().push(code.to_owned());
            Ok(())
        };
        let store = byo_devices_server::store::Store::in_memory().unwrap();
        let answers = Answers::with(store, settings.clone(), Box::new(send)).unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let host = runtime.block_on(host::start(&settings, answers)).unwrap();
        Self {
            runtime,
            host,
            codes,
        }
    }

    fn node(&self, name: &str) -> Node {
        Node::with(name, Arc::new(Site(self.host.http)))
    }

    /// A device with an account that is here
    fn account(&self, device: &str, person: &str) -> Node {
        let mut node = self.node(device);
        node.ask("create-account", &[val("name", person)]);
        until(&mut [&mut node], "there is an account", |n| {
            n[0].service.is_ready()
        });
        let props = [
            val("address", "localhost"),
            val("name", person.to_ascii_lowercase()),
        ];
        let seq = node.ask("server", &props);
        until(&mut [&mut node], "the server is set", |n| {
            n[0].answer("server", seq).is_some()
        });
        assert_eq!(node.error("server", seq), None);
        until(&mut [&mut node], "the server has the account", |n| {
            n[0].is_settled()
        });
        node
    }

    /// What it says to a device that has asked for its piece, some days later
    fn later(&self, node: &Node) -> Result<api::Reply, api::Trouble> {
        use byo_devices_server::api::Request;
        let back = node.service.kept.back.as_ref().unwrap();
        let request = Request::Ask {
            account: back.account,
            message: back.server.first.clone(),
        };
        let time = i64::try_from(super::now()).unwrap() + 4 * 86_400;
        let reply = self.host.answers.answer(&node.key(), None, request, time);
        // It has the same file, but that makes other types.
        Ok(serde_json::from_value(serde_json::to_value(reply).unwrap()).unwrap())
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        self.runtime.block_on(self.host.close());
    }
}

/// The website of that server, whatever its name is
struct Site(SocketAddr);

impl Fetch for Site {
    fn get(&self, request: &Request) -> Result<Reply, Trouble> {
        use std::io::{Read, Write};
        let rest = request
            .url
            .strip_prefix("https://")
            .ok_or(Trouble::Offline)?;
        let path = rest.find('/').map_or("/", |at| &rest[at..]);
        let work = || {
            let mut stream = std::net::TcpStream::connect(self.0)?;
            write!(
                stream,
                "GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"
            )?;
            let mut text = Vec::new();
            stream.read_to_end(&mut text)?;
            Ok::<_, std::io::Error>(String::from_utf8_lossy(&text).into_owned())
        };
        let text = work().map_err(|_| Trouble::Offline)?;
        let status = text
            .split(' ')
            .nth(1)
            .and_then(|s| s.parse().ok())
            .ok_or(Trouble::Offline)?;
        // Everything there is JSON, and may come in pieces with their length around it.
        let body = match (text.find('{'), text.rfind('}')) {
            (Some(from), Some(to)) => {
                text[from..=to].replace("http://127.0.0.1:", "https://127.0.0.1:")
            }
            _ => String::new(),
        };
        Ok(Reply::of(status, &[], body.as_bytes()))
    }
}

struct Node {
    service: Service,
    inputs: Receiver<Input>,
    take: Box<dyn Fn() -> String>,
    said: String,
    folder: PathBuf,
    seq: u64,
}

impl Drop for Node {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// A port that is free now, and most likely stays so
fn port() -> SocketAddr {
    UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
}

impl Node {
    fn new(name: &str) -> Self {
        Self::with(name, Arc::new(Nowhere))
    }

    fn with(name: &str, web: Arc<dyn Fetch + Send + Sync>) -> Self {
        // With RUST_LOG, for a test that fails
        let filter = tracing_subscriber::EnvFilter::from_default_env();
        let _ = tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_test_writer()
            .try_init();
        static NEXT: Mutex<u32> = Mutex::new(0);
        let number = {
            let mut next = NEXT.lock().unwrap();
            *next += 1;
            *next
        };
        // Names of sockets have to be short.
        let folder = std::env::temp_dir().join(format!("bd-{}-{number}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        Self::open(name, web, folder, port(), false)
    }

    fn open(
        name: &str,
        web: Arc<dyn Fetch + Send + Sync>,
        folder: PathBuf,
        bind: SocketAddr,
        is_findable: bool,
    ) -> Self {
        let store = Store::open(&folder.join("state"), &folder.join("config"))
            .unwrap()
            .unwrap();
        let (sender, inputs) = channel();
        let events = sender.clone();
        let net = Net::start(&folder, move |event| drop(events.send(Input::Net(event)))).unwrap();
        let (out, take) = test_out();
        let outside = Outside {
            net,
            inputs: sender,
            info: Info {
                name: name.into(),
                kind: "laptop".into(),
                system: "Test".into(),
            },
            folder: folder.clone(),
            pipe: "/bin/false".into(),
            web,
            password: Arc::new(|typed| Ok(typed == "secret")),
            is_here: Arc::new(|_| true),
            offered: crate::tasks::available(),
            tasks: Arc::new(|task: &crate::tasks::Task| Ok(format!("done: {}", task.name()))),
            is_administrator: true,
            is_findable,
            bind: Some(bind),
        };
        Self {
            service: Service::new(out, store, outside).unwrap(),
            inputs,
            take: Box::new(take),
            said: String::new(),
            folder,
            seq: 0,
        }
    }

    /// The power is gone, and then it starts again.
    fn restart(self) -> Self {
        let bind = self.service.outside.bind.unwrap();
        self.restart_at(bind, false)
    }

    fn restart_at(mut self, bind: SocketAddr, is_findable: bool) -> Self {
        let web = self.service.outside.web.clone();
        let name = self.service.outside.info.name.clone();
        self.service.outside.net.vanish();
        // Dropping it would delete that.
        let folder = std::mem::take(&mut self.folder);
        drop(self);
        Self::open(&name, web, folder, bind, is_findable)
    }

    fn step(&mut self) {
        while let Ok(input) = self.inputs.try_recv() {
            self.service.hear(input);
        }
        self.service.tick();
        self.said.push_str(&(self.take)());
    }

    fn ask(&mut self, kind: &str, props: &[Prop]) -> u64 {
        self.seq += 1;
        self.service.request(kind, self.seq, props);
        self.service.after();
        self.said.push_str(&(self.take)());
        self.seq
    }

    /// The props of an answer, if there is one
    fn answer(&self, kind: &str, seq: u64) -> Option<Vec<Prop>> {
        let begin = format!(".{kind} {seq} ");
        let at = self
            .said
            .find(&begin)
            .or_else(|| self.said.find(format!(".{kind} {seq}").as_str()))?;
        let text = &self.said[at..];
        let text = text.split(['\x1b', '\n']).next().unwrap_or_default();
        let mut props = Vec::new();
        for word in shlex::split(text)?.iter().skip(2) {
            if let Some((key, value)) = word.split_once('=') {
                props.push(val(key, value));
            }
        }
        Some(props)
    }

    fn error(&self, kind: &str, seq: u64) -> Option<String> {
        get(&self.answer(kind, seq)?, "error").map(str::to_owned)
    }

    /// Enter the password of this computer.
    #[track_caller]
    fn allow(&mut self) {
        let number = self.question(|a| matches!(a, About::InPerson(_))).unwrap();
        self.press(number, "yes", "secret");
    }

    fn press(&mut self, number: u64, button: &str, text: &str) {
        let props = [val("button", button), val("text", text)];
        self.service
            .pressed("press", 0, &format!("devices:q{number}"), &props);
        self.service.after();
    }

    fn question(&self, is: impl Fn(&About) -> bool) -> Option<u64> {
        self.service
            .questions
            .iter()
            .find(|(_, q)| is(&q.about))
            .map(|(n, _)| *n)
    }

    fn id(&self) -> String {
        self.service.me().to_string()
    }

    fn key(&self) -> TransportId {
        self.service.keys.transport.id()
    }

    fn person(&self) -> AccountId {
        self.service.account().unwrap()
    }

    /// The server has everything of ours, and there is only the question for something new.
    fn is_settled(&self) -> bool {
        let server = &self.service.server;
        server.has.is_some() && self.service.waiting.len() == usize::from(server.is_asking)
    }

    fn sees(&self, other: &Node) -> bool {
        let key = other.key();
        self.service
            .lines
            .get(&key)
            .is_some_and(|l| l.talk.is_some())
    }
}

/// Let all of them do what they have to until something is so.
#[track_caller]
fn until(nodes: &mut [&mut Node], what: &str, mut is: impl FnMut(&mut [&mut Node]) -> bool) {
    let since = Instant::now();
    loop {
        for node in nodes.iter_mut() {
            node.step();
        }
        if is(nodes) {
            return;
        }
        assert!(since.elapsed() < LONGEST, "it takes too long until {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn with_account(name: &str) -> Node {
    let mut node = Node::new(name);
    node.ask("create-account", &[val("name", "Ana")]);
    until(&mut [&mut node], "there is an account", |n| {
        n[0].service.is_ready()
    });
    node
}

/// Pair with a text that one shows and the other one reads.
fn pair(one: &mut Node, two: &mut Node, purpose: &str) {
    one.ask("visible", &[val("seconds", "60")]);
    // The text says where it is, so it has to know that first.
    until(&mut [&mut *one], "it has an address", |n| {
        !n[0].service.here.addresses.is_empty()
    });
    let seq = one.ask(
        "invite",
        &[
            val("purpose", purpose),
            val("way", "text"),
            val("groups", "friends"),
        ],
    );
    // Those that are done are still there for a while, so it has to be the new one.
    let number = |props: &[Prop]| {
        get(props, "invite")
            .unwrap()
            .strip_prefix('i')
            .unwrap()
            .parse::<u64>()
            .unwrap()
    };
    let first = number(&one.answer("invite", seq).unwrap());
    let text = one.service.invites[&first].text.clone();
    let props = [
        val("purpose", purpose),
        val("text", text),
        val("groups", "friends"),
    ];
    let seq = two.ask("join", &props);
    let answer = two.answer("join", seq).unwrap();
    assert_eq!(get(&answer, "error"), None);
    let both = [first, number(&answer)];
    let mut answered = BTreeMap::new();
    until(&mut [&mut *one, &mut *two], "they are paired", |nodes| {
        for (at, node) in nodes.iter_mut().enumerate() {
            if let Some(number) = node.question(|a| matches!(a, About::Pair(_))) {
                node.press(number, "yes", "");
            }
            let asks = node
                .service
                .invites
                .get_key_value(&both[at])
                .filter(|(_, i)| {
                    matches!(
                        i.state,
                        super::pair::State::Asks | super::pair::State::Compare
                    )
                });
            if let Some(number) = asks.map(|(n, _)| *n)
                && answered.insert(at, number) != Some(number)
            {
                node.ask("confirm", &[val("invite", format!("i{number}"))]);
            }
        }
        let is_done = |(n, number): (&&mut Node, u64)| {
            n.service
                .invites
                .get(&number)
                .is_some_and(|i| i.state == super::pair::State::Done)
        };
        nodes.iter().zip(both).all(is_done)
    });
    until(&mut [one, two], "they are connected", |n| {
        n[0].sees(n[1]) && n[1].sees(n[0])
    });
}

/// Begin a service that answers each stream with its name.
fn serve(node: &mut Node, service: &str, features: &[&str]) {
    let seq = node.ask("serve", &serve_props(service, features));
    let answer = node.answer("serve", seq).unwrap();
    std::thread::spawn(move || {
        let mut server = Server::parse(&answer).unwrap();
        while let Some(incoming) = server.next_stream() {
            if let Ok(mut stream) = incoming.accept() {
                use std::io::Write;
                let _ = stream.write_all(b"hello");
                // Open until the other side has gone.
                std::thread::spawn(move || std::io::copy(&mut stream, &mut std::io::sink()));
            }
        }
    });
    let name = service.to_owned();
    until(&mut [node], "the service is there", |n| {
        n[0].service.serving.contains(&name)
    });
}

type Opened = Arc<Mutex<Option<Result<byo_peers::Stream, Error>>>>;

fn open(node: &mut Node, to: &str, feature: &str, service: &str) -> Opened {
    let opened = Opened::default();
    let seq = node.ask("pass", &pass_props(to, feature, service));
    let pass = Pass::parse(&node.answer("pass", seq).unwrap());
    let there = opened.clone();
    std::thread::spawn(move || {
        let result = pass.and_then(Pass::open);
        *there.lock().unwrap() = Some(result);
    });
    opened
}

fn take(opened: &Opened) -> Option<Result<byo_peers::Stream, Error>> {
    opened.lock().unwrap().take()
}

fn read_hello(stream: &mut byo_peers::Stream) {
    use std::io::Read;
    stream.set_read_timeout(Some(LONGEST)).unwrap();
    let mut text = [0; 5];
    stream.read_exact(&mut text).unwrap();
    assert_eq!(&text, b"hello");
}

#[test]
fn a_second_device() {
    let mut one = with_account("Laptop");
    let mut two = Node::new("Phone");
    pair(&mut one, &mut two, "device");
    assert_eq!(one.service.account(), two.service.account());
    for (node, other) in [(&one, &two), (&two, &one)] {
        assert!(node.service.kept.confirmed.has(&other.service.me()));
        assert!(node.service.shown.contains_key(&other.id()));
    }
    // Both have what is needed to get back in.
    until(&mut [&mut one, &mut two], "the key is there", |n| {
        n[1].service.recovery.is_some()
    });

    // What one of them seals, the other one can read, but only for the same purpose.
    let seq = one.ask("seal", &[val("purpose", "backup"), val("text", "a key")]);
    let sealed = one.answer("seal", seq).unwrap();
    let sealed = get(&sealed, "sealed").unwrap().to_owned();
    let seq = two.ask(
        "unseal",
        &[val("purpose", "backup"), val("sealed", sealed.clone())],
    );
    assert_eq!(
        get(&two.answer("unseal", seq).unwrap(), "text"),
        Some("a key")
    );
    let seq = two.ask("unseal", &[val("purpose", "other"), val("sealed", sealed)]);
    assert_eq!(
        get(&two.answer("unseal", seq).unwrap(), "error"),
        Some("denied")
    );

    // Signing out takes the password of the computer.
    let seq = one.ask("remove", &[val("device", two.id())]);
    let asks = |a: &About| matches!(a, About::InPerson(_));
    let number = one.question(asks).unwrap();
    one.press(number, "yes", "guess");
    until(&mut [&mut one, &mut two], "it was wrong", |n| {
        n[0].service.questions.values().any(|q| q.is_wrong_once())
    });
    assert!(one.service.by_id(&two.service.me()).is_some());
    one.press(number, "yes", "secret");
    until(&mut [&mut one, &mut two], "it is signed out", |n| {
        n[1].service.log.is_none()
    });
    assert!(one.answer("remove", seq).is_some());
    assert!(two.service.kept.is_signed_out);
    let account = &two.service.shown["account"].1;
    assert_eq!(get(account, "state"), Some("removed"));
    assert!(byo_kit::props::has(account, "signed-out"));
    until(&mut [&mut one, &mut two], "they are apart", |n| {
        n[0].service.lines.is_empty()
    });
}

/// One shows a text, and the other one reads it. The numbers of both invites
fn meet(one: &mut Node, two: &mut Node, purpose: &str) -> [u64; 2] {
    one.ask("visible", &[val("seconds", "60")]);
    until(&mut [&mut *one], "it has an address", |n| {
        !n[0].service.here.addresses.is_empty()
    });
    let number = |props: &[Prop]| {
        get(props, "invite")
            .unwrap()
            .strip_prefix('i')
            .unwrap()
            .parse::<u64>()
            .unwrap()
    };
    let seq = one.ask("invite", &[val("purpose", purpose), val("way", "text")]);
    let first = number(&one.answer("invite", seq).unwrap());
    let text = one.service.invites[&first].text.clone();
    let seq = two.ask("join", &[val("purpose", purpose), val("text", text)]);
    [first, number(&two.answer("join", seq).unwrap())]
}

fn shown_invite(node: &Node, number: u64) -> &[Prop] {
    &node.service.shown[&format!("i{number}")].1
}

/// Both wait for the name of the account.
fn meet_without_account() -> (Node, Node, [u64; 2]) {
    let (mut one, mut two) = (Node::new("Laptop"), Node::new("Phone"));
    let both = meet(&mut one, &mut two, "device");
    until(
        &mut [&mut one, &mut two],
        "both know that there is no account",
        |n| (0..2).all(|at| get(shown_invite(n[at], both[at]), "state") == Some("name")),
    );
    (one, two, both)
}

#[test]
fn two_new_devices() {
    let (mut one, mut two, both) = meet_without_account();
    // Whoever has shown the text enters the name.
    let is_found = |node: &Node, number| byo_kit::props::has(shown_invite(node, number), "found");
    assert!(is_found(&one, both[0]) && !is_found(&two, both[1]));
    assert_eq!(get(shown_invite(&one, both[0]), "name"), Some("Phone"));
    let seq = one.ask("create-account", &[val("name", "Ana")]);
    until(&mut [&mut one, &mut two], "both are asked", |n| {
        (0..2).all(|at| get(shown_invite(n[at], both[at]), "state") == Some("asks"))
    });
    assert_eq!(one.error("create-account", seq), None);
    assert_eq!(get(shown_invite(&two, both[1]), "name"), Some("Ana"));
    assert!(!two.service.is_ready());
    two.ask("confirm", &[val("invite", format!("i{}", both[1]))]);
    let number = one.question(|a| matches!(a, About::Pair(_))).unwrap();
    one.press(number, "yes", "");
    until(&mut [&mut one, &mut two], "they are connected", |n| {
        n[1].service.is_ready() && n[0].sees(n[1]) && n[1].sees(n[0])
    });
    assert_eq!(one.service.account(), two.service.account());
}

#[test]
fn a_new_device_that_doesnt_want_to_wait() {
    let (mut one, mut two, both) = meet_without_account();
    two.ask("create-account", &[val("name", "Ben")]);
    until(
        &mut [&mut one, &mut two],
        "it has an account of its own",
        |n| n[1].service.is_ready(),
    );
    until(&mut [&mut one, &mut two], "the pairing has ended", |n| {
        (0..2).all(|at| get(shown_invite(n[at], both[at]), "state") == Some("failed"))
    });
    assert!(!one.service.is_ready());
}

#[test]
fn only_the_app_or_we_ask() {
    let says = |node: &mut Node, text: &str| {
        let commands = byo::parser::parse(text).unwrap();
        node.service.hear(Input::Commands(commands));
    };
    let is_pair = |a: &About| matches!(a, About::Pair(_));
    let (mut one, mut two) = (with_account("Laptop"), Node::new("Phone"));
    says(&mut one, "+app devices-app:main app-id=org.byo.Devices");
    let both = meet(&mut one, &mut two, "device");
    let asks = |n: &mut [&mut Node]| {
        (0..2).all(|at| get(shown_invite(n[at], both[at]), "state") == Some("asks"))
    };
    until(&mut [&mut one, &mut two], "both are asked", asks);
    one.step();
    assert!(one.question(is_pair).is_none());
    assert!(!byo_kit::props::has(shown_invite(&one, both[0]), "asked"));

    // The app has ended, so nobody would hear of it.
    says(&mut one, "-app devices-app:main");
    one.step();
    let number = one.question(is_pair).unwrap();
    assert!(byo_kit::props::has(shown_invite(&one, both[0]), "asked"));
    one.press(number, "cancel", "");
    until(&mut [&mut one, &mut two], "nothing came of it", |n| {
        (0..2).all(|at| get(shown_invite(n[at], both[at]), "state") == Some("failed"))
    });

    // What is confirmed in the app needs nothing else.
    says(&mut one, "+app devices-app:main app-id=org.byo.Devices");
    let both = meet(&mut one, &mut two, "device");
    let asks = |n: &mut [&mut Node]| {
        (0..2).all(|at| get(shown_invite(n[at], both[at]), "state") == Some("asks"))
    };
    until(&mut [&mut one, &mut two], "both are asked again", asks);
    assert!(!byo_kit::props::has(
        shown_invite(&one, both[0]),
        "confirmed"
    ));
    one.ask("confirm", &[val("invite", format!("i{}", both[0]))]);
    assert!(byo_kit::props::has(
        shown_invite(&one, both[0]),
        "confirmed"
    ));
    two.ask("confirm", &[val("invite", format!("i{}", both[1]))]);
    until(&mut [&mut one, &mut two], "they are connected", |n| {
        n[1].service.is_ready() && n[0].sees(n[1]) && n[1].sees(n[0])
    });
    assert!(one.question(is_pair).is_none());
}

/// Objects of a type that a device shows
fn shown_of<'a>(node: &'a Node, kind: &str) -> Vec<(&'a str, &'a [Prop])> {
    let all = node.service.shown.iter().filter(|(_, (k, _))| *k == kind);
    all.map(|(id, (_, props))| (&**id, &props[..])).collect()
}

fn role_in(node: &Node, group: &str) -> Option<String> {
    let (_, props) = node
        .service
        .shown
        .get(group)
        .filter(|(kind, _)| *kind == "linked-group")?;
    let is_member = get(props, "state") == Some("member");
    get(props, "role").filter(|_| is_member).map(str::to_owned)
}

fn new_group(node: &mut Node, kind: &str) -> String {
    let seq = node.ask("create-group", &[val("kind", kind), val("name", "Lee")]);
    get(&node.answer("create-group", seq).unwrap(), "group")
        .unwrap()
        .to_owned()
}

/// Invite someone, and have them accept.
fn join(one: &mut Node, two: &mut Node, group: &str, role: &str) {
    let person = two.person().to_string();
    let props = [
        val("group", group),
        val("person", person),
        val("role", role),
    ];
    let seq = one.ask("invite-member", &props);
    assert_eq!(one.error("invite-member", seq), None);
    until(&mut [&mut *one, &mut *two], "there is an invitation", |n| {
        n[1].service.shown.contains_key(group)
    });
    let seq = two.ask("join-group", &[val("group", group)]);
    if role == "child" {
        two.allow();
    }
    until(
        &mut [&mut *one, &mut *two],
        "both see the new member",
        |n| {
            let is_there = shown_of(n[0], "group-member")
                .iter()
                .filter(|(_, p)| get(p, "state") == Some("member"))
                .count()
                > 1;
            is_there && role_in(n[1], group).as_deref() == Some(role)
        },
    );
    assert_eq!(two.error("join-group", seq), None);
}

#[test]
fn a_child_in_a_family() {
    let (mut one, mut two) = (with_account("Laptop"), with_account("Tablet"));
    pair(&mut one, &mut two, "person");
    let group = new_group(&mut one, "family");
    join(&mut one, &mut two, &group, "child");
    assert!(two.service.is_child() && !one.service.is_child());
    let seq = two.ask("receive-nearby", &[val("seconds", "60")]);
    assert_eq!(
        two.error("receive-nearby", seq).as_deref(),
        Some("not-allowed")
    );
    let seq = two.ask(
        "invite",
        &[val("purpose", "guest"), val("features", "play")],
    );
    assert_eq!(two.error("invite", seq).as_deref(), Some("not-allowed"));
    let seq = two.ask("create-group", &[val("kind", "team"), val("name", "Band")]);
    assert_eq!(
        two.error("create-group", seq).as_deref(),
        Some("not-allowed")
    );

    // It has to ask before it gets to know someone.
    let (mia, eve) = (AccountId([7; 32]), AccountId([8; 32]));
    assert_eq!(two.service.may_know(&mia, "Mia"), Err("asked"));
    until(&mut [&mut one, &mut two], "the adult is asked", |n| {
        !shown_of(n[0], "group-question").is_empty()
    });
    let question = shown_of(&one, "group-question")[0].0.to_owned();
    assert_eq!(
        get(shown_of(&one, "group-question")[0].1, "about"),
        Some("Mia")
    );
    // The child can't answer that itself.
    let seq = two.ask(
        "answer-child",
        &[val("question", question.clone()), val("allow", "true")],
    );
    assert!(two.error("answer-child", seq).is_some());
    one.ask(
        "answer-child",
        &[val("question", question), val("allow", "true")],
    );
    until(&mut [&mut one, &mut two], "it is allowed", |n| {
        n[1].service.may_know(&mia, "Mia").is_ok()
    });
    let decided = shown_of(&two, "child-decision")[0].1;
    assert_eq!(
        (get(decided, "about"), get(decided, "child")),
        (Some("Mia"), Some(""))
    );

    // What adults have decided for everyone else
    let props = [
        val("child", two.person().to_string()),
        val("what", "people"),
        val("answer", "never"),
    ];
    one.ask("limit", &props);
    one.allow();
    until(&mut [&mut one, &mut two], "it is refused", |n| {
        n[1].service.may_know(&eve, "Eve") == Err("not-allowed")
    });
    assert_eq!(two.service.may_know(&mia, "Mia"), Ok(()));

    let seq = two.ask("leave-group", &[val("group", group.clone())]);
    assert_eq!(two.error("leave-group", seq).as_deref(), Some("asked"));
    let seq = one.ask("leave-group", &[val("group", group.clone())]);
    assert_eq!(
        one.error("leave-group", seq).as_deref(),
        Some("last-organizer")
    );

    // All of it is still there after a restart.
    let two = two.restart();
    assert!(two.service.is_child());
    assert_eq!(role_in(&two, &group).as_deref(), Some("child"));
}

#[test]
fn members_who_havent_met() {
    let (mut one, mut two, mut three) = (
        with_account("Laptop"),
        with_account("Phone"),
        with_account("Tablet"),
    );
    pair(&mut one, &mut two, "person");
    pair(&mut one, &mut three, "person");
    let group = new_group(&mut one, "household");
    join(&mut one, &mut two, &group, "member");
    join(&mut one, &mut three, &group, "member");
    until(
        &mut [&mut one, &mut two, &mut three],
        "they are connected",
        |n| n[1].sees(n[2]) && n[2].sees(n[1]),
    );
    // They know each other, but nothing about the accounts.
    let person = three.person();
    assert!(two.service.people.log(&person).is_none());
    let shown = &two.service.shown[&person.to_string()].1;
    assert!(byo_kit::props::has(shown, "member"));
    let tablet = three.id();
    until(
        &mut [&mut one, &mut two, &mut three],
        "it has a name",
        |n| get(&n[1].service.shown[&tablet].1, "name") == Some("Tablet"),
    );

    // What the group may do is for them, too, for as long as they are in it.
    serve(&mut three, "test", &["print"]);
    let opened = open(&mut two, &three.id(), "print", "test");
    let mut result = None;
    until(
        &mut [&mut one, &mut two, &mut three],
        "it can print",
        |_| {
            result = take(&opened);
            result.is_some()
        },
    );
    let mut stream = result.unwrap().unwrap();
    read_hello(&mut stream);
    one.ask(
        "remove-member",
        &[
            val("group", group.clone()),
            val("person", two.person().to_string()),
        ],
    );
    one.allow();
    until(
        &mut [&mut one, &mut two, &mut three],
        "it isn't a member anymore",
        |n| role_in(n[1], &group).is_none() && !n[1].sees(n[2]) && !n[2].sees(n[1]),
    );
    assert!(one.sees(&two) && one.sees(&three));
}

#[test]
fn a_new_role_ends_what_was_open() {
    let (mut one, mut two) = (with_account("Laptop"), with_account("Phone"));
    pair(&mut one, &mut two, "person");
    let group = new_group(&mut one, "team");
    join(&mut one, &mut two, &group, "member");
    serve(&mut one, "test", &["print"]);
    let opened = open(&mut two, &one.id(), "print", "test");
    let mut result = None;
    until(&mut [&mut one, &mut two], "it can print", |nodes| {
        // They are also a friend, and the strictest group decides.
        if let Some(number) = nodes[0].question(|a| matches!(a, About::Stream(_))) {
            nodes[0].press(number, "yes", "");
        }
        result = take(&opened);
        result.is_some()
    });
    let mut stream = result.unwrap().unwrap();
    read_hello(&mut stream);
    let person = two.person().to_string();
    one.ask(
        "role",
        &[
            val("group", group.clone()),
            val("person", person),
            val("role", "administrator"),
        ],
    );
    one.allow();
    let end = std::thread::spawn(move || {
        use std::io::Read;
        stream.read(&mut [0; 16]).map_or(true, |count| count == 0)
    });
    until(&mut [&mut one, &mut two], "the stream has ended", |_| {
        end.is_finished()
    });
    assert!(end.join().unwrap());

    // Someone can leave by themselves, and the others hear of it.
    until(&mut [&mut one, &mut two], "it has the new role", |n| {
        role_in(n[1], &group).as_deref() == Some("administrator")
    });
    two.ask("leave-group", &[val("group", group)]);
    until(&mut [&mut one, &mut two], "it has left", |n| {
        shown_of(n[0], "group-member").len() == 1
    });
}

#[test]
fn the_device_of_a_child() {
    let (mut one, mut two) = (with_account("Laptop"), Node::new("Tablet"));
    let group = new_group(&mut one, "family");
    one.ask("visible", &[val("seconds", "60")]);
    until(&mut [&mut one], "it has an address", |n| {
        !n[0].service.here.addresses.is_empty()
    });
    let props = [
        val("purpose", "child"),
        val("way", "text"),
        val("group", group.clone()),
        val("name", "Eli"),
    ];
    let seq = one.ask("invite", &props);
    let answer = one.answer("invite", seq).unwrap();
    let first: u64 = get(&answer, "invite")
        .unwrap()
        .strip_prefix('i')
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(get(shown_invite(&one, first), "purpose"), Some("child"));
    let text = one.service.invites[&first].text.clone();
    let seq = two.ask("join", &[val("purpose", "child"), val("text", text)]);
    until(&mut [&mut one, &mut two], "both are asked", |n| {
        n.iter()
            .all(|n| n.question(|a| matches!(a, About::Pair(_))).is_some())
    });
    assert_eq!(two.error("join", seq), None);
    for node in [&mut one, &mut two] {
        let number = node.question(|a| matches!(a, About::Pair(_))).unwrap();
        node.press(number, "yes", "");
    }
    until(
        &mut [&mut one, &mut two],
        "the child is in the family",
        |n| role_in(n[1], &group).as_deref() == Some("child"),
    );
    assert!(two.service.is_child() && two.service.kept.raising.is_none());
    assert_eq!(two.service.log.as_ref().unwrap().state().name, "Eli");
    let person = two.person().to_string();
    assert_eq!(get(&one.service.shown[&person].1, "name"), Some("Eli"));
}

#[test]
fn a_guest() {
    // The guest has no account.
    let (mut one, mut two) = (with_account("Laptop"), Node::new("Phone"));
    serve(&mut one, "test", &["print", "play"]);
    until(&mut [&mut one], "it has an address", |n| {
        !n[0].service.here.addresses.is_empty()
    });
    let guest = |features: &str| [val("purpose", "guest"), val("features", features)];
    for wrong in ["", "shell", "print shell"] {
        let seq = one.ask("invite", &guest(wrong));
        assert!(one.error("invite", seq).is_some(), "{wrong}");
    }
    let seq = one.ask("invite", &guest("print"));
    let pass = get(&one.answer("invite", seq).unwrap(), "invite")
        .unwrap()
        .to_owned();
    let props = &one.service.shown[&pass].1;
    assert_eq!(
        (get(props, "purpose"), get(props, "features")),
        (Some("guest"), Some("print"))
    );
    let text = get(props, "text").unwrap().to_owned();

    let seq = two.ask(
        "join",
        &[val("purpose", "device"), val("text", text.clone())],
    );
    assert_eq!(two.error("join", seq).as_deref(), Some("wrong-purpose"));
    two.ask("join", &[val("text", text)]);
    let id = one.id();
    until(&mut [&mut one, &mut two], "it is a guest", |n| {
        n[1].service.shown.contains_key(&id)
    });
    let props = &two.service.shown[&id].1;
    assert_eq!(
        (get(props, "name"), get(props, "may")),
        (Some("Laptop"), Some("print"))
    );
    assert!(byo_kit::props::has(props, "guest"));

    let opened = open(&mut two, &id, "print", "test");
    let mut result = None;
    until(&mut [&mut one, &mut two], "it can print", |_| {
        result = take(&opened);
        result.is_some()
    });
    let mut stream = result.unwrap().unwrap();
    read_hello(&mut stream);
    let seq = two.ask("pass", &pass_props(&id, "play", "test"));
    assert_eq!(two.error("pass", seq).as_deref(), Some("denied"));
    assert!(one.service.people.notes.persons().is_empty() && one.service.lines.is_empty());

    // Without the pass, it ends at once.
    one.ask("cancel", &[val("invite", pass.clone())]);
    assert!(!one.service.shown.contains_key(&pass));
    let end = std::thread::spawn(move || {
        use std::io::Read;
        stream.read(&mut [0; 16]).map_or(true, |count| count == 0)
    });
    until(&mut [&mut one, &mut two], "the stream has ended", |_| {
        end.is_finished()
    });
    assert!(end.join().unwrap());
    let opened = open(&mut two, &id, "print", "test");
    let mut result = None;
    until(&mut [&mut one, &mut two], "it is refused", |_| {
        result = take(&opened);
        result.is_some()
    });
    assert!(result.unwrap().is_err());
}

#[test]
fn only_what_people_should_know_about() {
    let (mut one, mut two) = (with_account("Laptop"), Node::new("Phone"));
    pair(&mut one, &mut two, "device");
    serve(&mut one, "test", &["shares", "send"]);
    let mut streams = Vec::new();
    for feature in ["shares", "send"] {
        let opened = open(&mut two, &one.id(), feature, "test");
        until(&mut [&mut one, &mut two], "it is open", |_| {
            streams.extend(take(&opened).map(Result::unwrap));
            streams.last().is_some_and(|s| s.peer().feature == feature)
        });
    }
    let used = |node: &Node| -> Vec<String> {
        let all = shown_of(node, "link-use");
        all.iter()
            .filter_map(|(_, p)| get(p, "feature").map(str::to_owned))
            .collect()
    };
    assert_eq!(used(&one), ["send"]);
    let device = two.id();
    let seq = one.ask(
        "used",
        &[val("device", device.clone()), val("feature", "chat")],
    );
    assert_eq!(one.error("used", seq).as_deref(), Some("wrong"));
    one.ask("used", &[val("device", device), val("feature", "shares")]);
    assert_eq!(used(&one), ["send", "shares"]);
}

/// The mailbox brought the first message of someone twice.
#[test]
fn the_digits_stay_the_same() {
    let home = Home::new();
    let (mut one, mut friend) = (
        home.account("Laptop", "Ana"),
        home.account("Desktop", "Ben"),
    );
    pair(&mut one, &mut friend, "person");
    let person = one.person();
    one.ask("trust", &[val("person", friend.person().to_string())]);
    one.allow();
    until(&mut [&mut one, &mut friend], "the piece is there", |n| {
        n[1].service.kept.holding.contains_key(&person)
    });
    let new = home.node("New");
    let asking =
        byo_link::recover::Asking::new(&new.service.keys, &new.service.outside.info, &person);
    let (_, message) = asking.unwrap();
    friend.service.recovery_wanted(&new.key(), &message);
    let first = serde_json::to_string(&friend.service.kept.helping).unwrap();
    friend.service.recovery_wanted(&new.key(), &message);
    assert_eq!(
        serde_json::to_string(&friend.service.kept.helping).unwrap(),
        first
    );
}

#[test]
fn no_child_after_all() {
    let mut node = Node::new("Tablet");
    node.ask(
        "join",
        &[val("purpose", "child"), val("text", "byo1:wrong")],
    );
    until(&mut [&mut node], "it has failed", |n| {
        n[0].said.contains(".join ")
    });
    until(&mut [&mut node], "there is no account", |n| {
        !n[0].service.is_ready()
    });
    assert!(node.service.kept.raising.is_none());
}

#[test]
fn a_friend_and_what_they_may_do() {
    let (mut one, mut two) = (with_account("Laptop"), with_account("Other"));
    pair(&mut one, &mut two, "person");
    assert_ne!(one.service.account(), two.service.account());
    serve(&mut two, "test", &["print"]);
    let to = |feature: &str, answer: &str| {
        vec![
            val("to", "group:friends"),
            val("feature", feature),
            val("answer", answer),
        ]
    };
    let device = two.id();

    // Never
    two.ask("grant", &to("print", "never"));
    let opened = open(&mut one, &device, "print", "test");
    let mut result = None;
    until(&mut [&mut one, &mut two], "it is refused", |_| {
        result = take(&opened);
        result.is_some()
    });
    assert!(matches!(result, Some(Err(Error::Denied))));

    // Ask, and someone allows it
    two.ask("grant", &to("print", "ask"));
    let opened = open(&mut one, &device, "print", "test");
    let mut result = None;
    until(&mut [&mut one, &mut two], "it is allowed", |nodes| {
        if let Some(number) = nodes[1].question(|a| matches!(a, About::Stream(_))) {
            nodes[1].press(number, "yes", "");
        }
        result = take(&opened);
        result.is_some()
    });
    let mut stream = result.unwrap().unwrap();
    read_hello(&mut stream);

    // It ends as soon as that isn't allowed any more.
    two.ask("grant", &to("print", "never"));
    let end = std::thread::spawn(move || {
        use std::io::Read;
        stream.read(&mut [0; 16]).map_or(true, |count| count == 0)
    });
    until(&mut [&mut one, &mut two], "the stream has ended", |_| {
        end.is_finished()
    });
    assert!(end.join().unwrap());

    // A terminal is never for others, whatever the file says.
    serve(&mut two, "shell", &["shell"]);
    two.ask("grant", &to("shell", "always"));
    let opened = open(&mut one, &device, "shell", "shell");
    let mut result = None;
    until(&mut [&mut one, &mut two], "that is refused", |_| {
        result = take(&opened);
        result.is_some()
    });
    assert!(matches!(result, Some(Err(Error::Denied))));

    // Someone who is blocked doesn't even get a connection.
    let person = one.service.account().unwrap().to_string();
    two.ask("block", &[val("person", person)]);
    until(&mut [&mut one, &mut two], "they are apart", |n| {
        n[0].service.lines.is_empty() && n[1].service.lines.is_empty()
    });
}

#[test]
fn notifications_stay_here_while_the_switch_is_off() {
    let mut one = with_account("Laptop");
    let mut two = Node::new("Phone");
    pair(&mut one, &mut two, "device");
    serve(&mut one, "test", &["notifications"]);
    let to = val("to", format!("device:{}", two.id()));
    one.ask(
        "grant",
        &[to, val("feature", "notifications"), val("answer", "always")],
    );
    let device = one.id();
    let turn = |node: &mut Node, value: &str| {
        node.service.pressed(
            "change",
            0,
            "devices:gives-notifications",
            &[val("value", value)],
        );
        node.service.after();
    };
    let is_granted = |node: &Node| {
        let granted = node
            .service
            .shown
            .get(&device)
            .and_then(|(_, props)| get(props, "granted"));
        granted.is_some_and(|g| g.split(' ').any(|f| f == "notifications"))
    };

    // The grant alone isn't enough.
    let opened = open(&mut two, &device, "notifications", "test");
    let mut result = None;
    until(&mut [&mut one, &mut two], "it is refused", |_| {
        result = take(&opened);
        result.is_some()
    });
    assert!(matches!(result, Some(Err(Error::Denied))));
    assert!(!is_granted(&two));

    turn(&mut one, "true");
    until(&mut [&mut one, &mut two], "it is granted", |n| {
        is_granted(n[1])
    });
    let opened = open(&mut two, &device, "notifications", "test");
    let mut result = None;
    until(&mut [&mut one, &mut two], "it is open", |_| {
        result = take(&opened);
        result.is_some()
    });
    let mut stream = result.unwrap().unwrap();
    read_hello(&mut stream);

    // What is open ends.
    turn(&mut one, "false");
    let end = std::thread::spawn(move || {
        use std::io::Read;
        stream.read(&mut [0; 16]).map_or(true, |count| count == 0)
    });
    until(&mut [&mut one, &mut two], "the stream has ended", |n| {
        end.is_finished() && !is_granted(n[1])
    });
    assert!(end.join().unwrap());
}

#[test]
fn a_device_that_was_off_hears_that_it_was_removed() {
    let mut one = with_account("Laptop");
    let mut two = Node::new("Phone");
    pair(&mut one, &mut two, "device");
    until(&mut [&mut one, &mut two], "the key is there", |n| {
        n[1].service.recovery.is_some()
    });
    let key = two.service.keys.transport.id();
    two.ask("pause", &[]);
    until(&mut [&mut one, &mut two], "it is gone", |n| {
        n[0].service.lines.is_empty()
    });
    one.ask("remove", &[val("device", two.id())]);
    let number = one.question(|a| matches!(a, About::InPerson(_))).unwrap();
    one.press(number, "yes", "secret");
    until(&mut [&mut one, &mut two], "it is removed", |n| {
        n[0].service.is_former(&key)
    });
    assert!(two.service.is_ready());
    // It hears nothing of what came after that.
    let mut new = Node::new("New");
    pair(&mut one, &mut new, "device");
    let log = one.service.log.as_ref().unwrap();
    let mut theirs = byo_link::account::Log::read(
        &log.account(),
        &two.service.log.as_ref().unwrap().to_bytes(),
    )
    .unwrap();
    for part in log.until_removal(&two.service.me()) {
        part.take(&mut theirs).unwrap();
    }
    assert!(theirs.state().removed.contains(&two.service.me()));
    assert!(!theirs.state().devices.contains_key(&new.service.me()));
    two.ask("pause", &[val("on", "false")]);
    until(&mut [&mut one, &mut two], "it is signed out", |n| {
        n[1].service.log.is_none()
    });
    assert!(two.service.kept.is_signed_out);
    until(&mut [&mut one, &mut two], "they are apart", |n| {
        !n[0].service.lines.contains_key(&key)
    });
}

#[test]
fn anyone_nearby() {
    let (mut one, mut two) = (with_account("Laptop"), with_account("Other"));
    serve(&mut two, "transfer", &["send"]);
    serve(&mut two, "test", &["print"]);
    let key = two.service.keys.transport.id();
    let id = format!("near-{key}");
    let account = |node: &Node| node.service.shown["account"].1.clone();
    assert_eq!(get(&account(&two), "near"), Some(&*id));
    until(&mut [&mut one, &mut two], "they have addresses", |n| {
        n.iter().all(|n| !n.service.here.addresses.is_empty())
    });
    let refused = |one: &mut Node, feature: &str| {
        let seq = one.ask("pass", &pass_props(&id, feature, "transfer"));
        get(&one.answer("pass", seq).unwrap(), "error").map(str::to_owned)
    };
    assert_eq!(refused(&mut one, "send").as_deref(), Some("unknown"));

    two.ask("receive-nearby", &[val("seconds", "60")]);
    assert!(get(&account(&two), "receiving").is_some());
    // There may be no mDNS where this runs.
    let (addresses, text) = (two.service.here.addresses.clone(), two.service.near_text());
    one.service.near(key, addresses, Some(&text));
    one.service.after();
    assert!(byo_kit::props::has(&one.service.shown[&id].1, "receiving"));
    assert_eq!(refused(&mut one, "print").as_deref(), Some("denied"));

    let try_it = |one: &mut Node, two: &mut Node, service: &str| {
        let opened = open(one, &id, "send", service);
        let mut result = None;
        until(&mut [one, two], "there is an answer", |_| {
            result = take(&opened);
            result.is_some()
        });
        result.unwrap()
    };
    let mut stream = try_it(&mut one, &mut two, "transfer").unwrap();
    assert_eq!(
        (
            &*stream.peer().device,
            &*stream.peer().group,
            stream.peer().own
        ),
        (&*id, "nearby", false)
    );
    read_hello(&mut stream);
    // Nothing that is for other features
    assert!(matches!(
        try_it(&mut one, &mut two, "test"),
        Err(Error::Unknown)
    ));
    assert!(matches!(
        try_it(&mut one, &mut two, "objects"),
        Err(Error::Denied)
    ));
    // Nobody has become a contact.
    assert!(one.service.lines.is_empty() && two.service.people.notes.persons().is_empty());

    two.ask("receive-nearby", &[val("seconds", "0")]);
    assert!(get(&account(&two), "receiving").is_none());
    let result = try_it(&mut one, &mut two, "transfer");
    assert!(matches!(
        result,
        Err(Error::Denied | Error::Offline | Error::Unknown)
    ));
    // What has begun goes on.
    assert!(
        two.service
            .streams
            .values()
            .any(|s| matches!(s.what, super::streams::What::Near { .. }))
    );
}

#[test]
fn a_connection_that_was_cut_comes_back() {
    let mut one = with_account("Laptop");
    let mut two = Node::new("Phone");
    pair(&mut one, &mut two, "device");
    two.ask("pause", &[]);
    until(&mut [&mut one, &mut two], "it is gone", |n| {
        n[0].service.lines.is_empty()
    });
    two.ask("pause", &[val("on", "false")]);
    until(&mut [&mut one, &mut two], "it is back", |n| {
        n[0].sees(n[1]) && n[1].sees(n[0])
    });
}

/// Open a stream and read something from it.
#[track_caller]
fn use_it(one: &mut Node, two: &mut Node) {
    let opened = open(one, &two.id(), "clipboard", "test");
    let mut result = None;
    until(&mut [one, two], "there is an answer", |_| {
        result = take(&opened);
        result.is_some()
    });
    read_hello(&mut result.unwrap().unwrap());
}

#[test]
fn a_device_without_power_comes_back() {
    let mut one = with_account("Laptop");
    let mut two = Node::new("Phone");
    pair(&mut one, &mut two, "device");
    until(&mut [&mut one, &mut two], "the key is there", |n| {
        n[1].service.recovery.is_some()
    });
    let key = two.key();
    let before = one.service.lines[&key].binding;
    // The other one hasn't noticed that it was gone.
    let mut two = two.restart();
    assert_eq!(
        (two.key(), two.service.account()),
        (key, one.service.account())
    );
    until(
        &mut [&mut one, &mut two],
        "there is a new connection",
        |n| {
            let is_new = n[0]
                .service
                .lines
                .get(&key)
                .is_some_and(|l| l.binding != before);
            is_new && n[0].sees(n[1]) && n[1].sees(n[0])
        },
    );
    serve(&mut one, "test", &["clipboard"]);
    serve(&mut two, "test", &["clipboard"]);
    use_it(&mut one, &mut two);
    use_it(&mut two, &mut one);
}

/// Whether what someone says to all on this computer arrives here, as some containers have no multicast
fn has_multicast() -> bool {
    let (to, here) = (Ipv4Addr::new(224, 0, 0, 251), Ipv4Addr::LOCALHOST);
    let works = || -> std::io::Result<(usize, SocketAddr)> {
        let hears = UdpSocket::bind("0.0.0.0:0")?;
        hears.join_multicast_v4(&to, &here)?;
        hears.set_read_timeout(Some(Duration::from_secs(1)))?;
        let says = UdpSocket::bind("127.0.0.1:0")?;
        says.send_to(b"hello", (to, hears.local_addr()?.port()))?;
        hears.recv_from(&mut [0; 16])
    };
    works().is_ok()
}

#[test]
fn both_have_moved() {
    if !has_multicast() {
        return eprintln!("skipped, as there is no multicast on this computer");
    }
    let mut one = with_account("Laptop");
    let mut two = Node::new("Phone");
    pair(&mut one, &mut two, "device");
    // What they know about each other is wrong now, and there is no server.
    let mut one = one.restart_at(port(), true);
    let mut two = two.restart_at(port(), true);
    until(&mut [&mut one, &mut two], "they find each other", |n| {
        n[0].sees(n[1]) && n[1].sees(n[0])
    });

    // One of them was off, and comes back somewhere else.
    let mut two = two.restart_at(port(), true);
    until(&mut [&mut one, &mut two], "it is back", |n| {
        n[0].sees(n[1]) && n[1].sees(n[0])
    });
}

#[test]
fn a_device_that_sleeps() {
    let mut one = with_account("Laptop");
    let mut two = Node::new("Phone");
    pair(&mut one, &mut two, "device");
    let key = two.key();
    let (done, is_done) = channel();
    two.service.hear(Input::Sleep(true, done));
    is_done.recv_timeout(LONGEST).unwrap();
    until(&mut [&mut one], "it sleeps", |n| {
        n[0].service.asleep.contains(&key)
    });
    assert_eq!(
        get(&one.service.shown[&two.id()].1, "state"),
        Some("asleep")
    );
    let (done, _) = channel();
    two.service.hear(Input::Sleep(false, done));
    until(&mut [&mut one, &mut two], "it is awake", |n| {
        n[0].sees(n[1]) && n[1].sees(n[0])
    });
    // Another network, or the same one again
    two.service.outside.net.network_changed();
    serve(&mut two, "test", &["clipboard"]);
    use_it(&mut one, &mut two);
}

#[test]
fn a_lost_device() {
    let mut one = with_account("Laptop");
    let mut two = Node::new("Phone");
    pair(&mut one, &mut two, "device");
    serve(&mut one, "test", &["clipboard"]);
    let lost =
        |one: &Node, two: &Node| get(&one.service.shown[&two.id()].1, "lost").map(str::to_owned);
    let ask = |what: &str, two: &Node| {
        [
            val("device", two.id()),
            val("do", what),
            val("message", "Please call Ana\n"),
        ]
    };
    let props = ask("lock", &two);
    let seq = one.ask("lost", &props);
    assert!(one.answer("lost", seq).is_none(), "without the password");
    one.allow();
    until(&mut [&mut one, &mut two], "it locks itself", |n| {
        n[1].said.contains(".lock lock:screen")
    });
    assert!(two.said.contains("Please call Ana"));
    assert_eq!(lost(&one, &two).as_deref(), Some("waiting"));
    // It can't say that it was found itself, nor use anything.
    assert!(!one.service.is_full(&two.key()) && two.service.is_full(&one.key()));
    let opened = open(&mut two, &one.id(), "clipboard", "test");
    let mut result = None;
    until(&mut [&mut one, &mut two], "it gets nothing", |_| {
        result = take(&opened);
        result.is_some()
    });
    assert!(result.unwrap().is_err());
    let locked = byo::parser::parse("+lock lock:l1").unwrap();
    two.service.hear(Input::Commands(locked));
    until(&mut [&mut one, &mut two], "it is locked", |n| {
        lost(n[0], n[1]).as_deref() == Some("locked")
    });

    let props = ask("found", &two);
    one.ask("lost", &props);
    one.allow();
    until(&mut [&mut one, &mut two], "it was found", |n| {
        let here = &n[1].service.kept.lost_here;
        n[0].service.is_full(&n[1].key()) && here.as_ref().is_some_and(|h| !h.is_locked)
    });
    assert_eq!(lost(&one, &two), None);
    // Erasing isn't possible, and nobody is told otherwise.
    let props = ask("erase", &two);
    let seq = one.ask("lost", &props);
    assert_eq!(one.error("lost", seq).as_deref(), Some("unhandled"));
}

#[test]
fn nobody_can_wake_what_isnt_there() {
    let mut one = with_account("Laptop");
    let mut two = Node::new("Phone");
    pair(&mut one, &mut two, "device");
    let props = [val("device", two.id())];
    let seq = one.ask("wake", &props);
    assert_eq!(one.error("wake", seq), None);
    let own = [val("device", one.id())];
    let seq = one.ask("wake", &own);
    assert_eq!(one.error("wake", seq).as_deref(), Some("unknown"));
    two.ask("pause", &[]);
    until(&mut [&mut one, &mut two], "it is off", |n| {
        n[0].service.lines.is_empty()
    });
    // It was only seen at the loopback device, which is no network.
    let seq = one.ask("wake", &props);
    assert_eq!(one.error("wake", seq).as_deref(), Some("offline"));
}

#[test]
fn the_end_of_an_account() {
    let home = Home::new();
    let mut one = home.account("Laptop", "Ana");
    let (mut two, mut three) = (home.node("Phone"), home.node("Tablet"));
    pair(&mut one, &mut two, "device");
    pair(&mut one, &mut three, "device");
    until(&mut [&mut one, &mut two, &mut three], "all is there", |n| {
        n.iter().all(|n| {
            n.is_settled()
                && n.service
                    .log
                    .as_ref()
                    .is_some_and(|l| l.state().devices.len() == 3)
        })
    });
    // This one hears of it later.
    three.ask("pause", &[]);
    until(&mut [&mut one, &mut two, &mut three], "it is off", |n| {
        n[2].service.lines.is_empty()
    });

    let person = one.person();
    let seq = one.ask("delete-account", &[]);
    one.allow();
    until(
        &mut [&mut one, &mut two, &mut three],
        "it is deleted",
        |n| n[0].answer("delete-account", seq).is_some(),
    );
    assert_eq!(one.error("delete-account", seq), None);
    assert!(one.service.log.is_none() && !one.service.kept.is_signed_out);
    until(
        &mut [&mut one, &mut two, &mut three],
        "the other one is signed out",
        |n| n[1].service.log.is_none(),
    );
    assert!(two.service.kept.is_signed_out);
    assert!(three.service.is_ready());
    assert_eq!(home.host.answers.account_of(&three.key()), None);

    three.ask("pause", &[val("on", "false")]);
    until(
        &mut [&mut one, &mut two, &mut three],
        "the last one hears it",
        |n| n[2].service.log.is_none(),
    );
    assert!(three.service.kept.is_signed_out);
    let request = byo_devices_server::api::Request::Log { account: person };
    let reply = home.host.answers.answer(&one.key(), None, request, 0);
    assert!(matches!(
        reply,
        byo_devices_server::api::Reply::Refused { .. }
    ));
}

fn asks_to_rejoin(node: &Node) -> Option<u64> {
    node.question(|a| matches!(a, About::Rejoin))
}

#[test]
fn back_in_with_words() {
    let home = Home::new();
    let (mut one, mut two) = (home.account("Laptop", "Ana"), home.node("Phone"));
    pair(&mut one, &mut two, "device");
    until(&mut [&mut one, &mut two], "all is there", |n| {
        n[1].service.recovery.is_some() && n.iter().all(|n| n.is_settled())
    });
    let seq = one.ask("recovery-kit", &[]);
    one.allow();
    until(&mut [&mut one, &mut two], "there is a kit", |n| {
        n[0].answer("recovery-kit", seq).is_some()
    });
    let kit = one.answer("recovery-kit", seq).unwrap();
    let words = [
        val("words", get(&kit, "words").unwrap()),
        val("server", get(&kit, "server").unwrap()),
    ];

    let mut new = home.node("New");
    let seq = new.ask("recover", &words);
    until(&mut [&mut one, &mut two, &mut new], "it is back in", |n| {
        n[2].answer("recover", seq).is_some()
    });
    assert_eq!(new.error("recover", seq), None);
    assert_eq!(new.person(), one.person());
    until(&mut [&mut one, &mut two, &mut new], "the others ask", |n| {
        asks_to_rejoin(n[0]).is_some() && asks_to_rejoin(n[1]).is_some()
    });
    // Nobody gives anything before that.
    for old in [&one, &two] {
        assert!(
            old.service.who_is(&new.key()).is_none() && new.service.who_is(&old.key()).is_none()
        );
        assert!(old.service.is_ready() && old.service.kept.elsewhere.is_some());
    }

    // One of them agrees, on both sides.
    let number = asks_to_rejoin(&one).unwrap();
    one.press(number, "yes", "");
    one.allow();
    let returns = |n: &Node| n.question(|a| matches!(a, About::Return(_)));
    until(
        &mut [&mut one, &mut two, &mut new],
        "it wants to rejoin",
        |n| returns(n[2]).is_some(),
    );
    assert!(new.service.by_id(&one.service.me()).is_none());
    let number = returns(&new).unwrap();
    new.press(number, "yes", "");
    until(
        &mut [&mut one, &mut two, &mut new],
        "it has rejoined",
        |n| {
            n[0].service.kept.elsewhere.is_none()
                && n[0].sees(n[2])
                && n[2].sees(n[0])
                && n[0].service.recovery.is_some()
        },
    );
    assert!(
        one.service.kept.confirmed.has(&new.service.me())
            && new.service.kept.confirmed.has(&one.service.me())
    );

    // The other one doesn't.
    let number = asks_to_rejoin(&two).unwrap();
    two.press(number, "no", "");
    until(&mut [&mut one, &mut two, &mut new], "it was refused", |n| {
        n[0].is_settled()
    });
    assert!(
        two.service
            .kept
            .elsewhere
            .as_ref()
            .is_some_and(|e| e.is_refused && e.agreed.is_none())
    );
    for other in [&one, &new] {
        assert!(
            other.service.who_is(&two.key()).is_none() && two.service.who_is(&new.key()).is_none()
        );
    }

    // The words were only good once.
    let mut other = home.node("Other");
    let seq = other.ask("recover", &words);
    until(&mut [&mut other], "there is an answer", |n| {
        n[0].answer("recover", seq).is_some()
    });
    assert_eq!(other.error("recover", seq).as_deref(), Some("unknown"));
}

/// Someone who has lost everything is helped by a person whom they trust, who has entered the right digits.
fn helped(home: &Home) -> [Node; 3] {
    let (mut one, mut friend) = (
        home.account("Laptop", "Ana"),
        home.account("Desktop", "Ben"),
    );
    pair(&mut one, &mut friend, "person");
    let person = one.person();
    one.ask("trust", &[val("person", friend.person().to_string())]);
    one.allow();
    until(&mut [&mut one, &mut friend], "the pieces are there", |n| {
        n[1].service.kept.holding.contains_key(&person) && n.iter().all(|n| n.is_settled())
    });

    let mut new = home.node("New");
    new.ask(
        "recover",
        &[
            val("address", "ana@localhost"),
            val("person", "ben@localhost"),
        ],
    );
    until(
        &mut [&mut one, &mut friend, &mut new],
        "there are digits",
        |n| !n[2].service.back.digits.is_empty(),
    );
    let digits = new.service.back.digits[0].1.clone();
    let props = |digits: &str| [val("person", person.to_string()), val("digits", digits)];
    let mut answer = None;
    until(
        &mut [&mut one, &mut friend, &mut new],
        "the digits are right",
        |n| {
            // Before the other side has sent its part, they can't be compared.
            let seq = n[1].ask("help-recover", &props(&digits));
            answer = n[1]
                .answer("help-recover", seq)
                .filter(|a| get(a, "error").is_none());
            answer.is_some()
        },
    );
    assert!(answer.is_some_and(|a| get(&a, "wait").is_some()));
    let is_told = |n: &Node| !n.service.back.helped.is_empty();
    until(
        &mut [&mut one, &mut friend, &mut new],
        "the old device hears of it",
        |n| {
            is_told(n[0])
                && n[2]
                    .service
                    .kept
                    .back
                    .as_ref()
                    .is_some_and(|b| b.wait.is_some())
        },
    );
    assert!(new.service.kept.back.as_ref().unwrap().pieces.is_empty());
    [one, friend, new]
}

#[test]
fn back_in_with_a_person() {
    let home = Home::new();
    let [mut one, mut friend, mut new] = helped(&home);
    // Nobody refuses.
    friend
        .service
        .kept
        .holding
        .get_mut(&one.person())
        .unwrap()
        .told = Some(0);
    until(
        &mut [&mut one, &mut friend, &mut new],
        "their piece is there",
        |n| {
            n[2].service
                .kept
                .back
                .as_ref()
                .is_some_and(|b| b.pieces.len() == 1)
        },
    );
    assert!(!new.service.is_ready());
    let reply = home.later(&new);
    new.service.server_piece(reply);
    until(
        &mut [&mut one, &mut friend, &mut new],
        "it is back in",
        |n| n[2].service.is_ready() && asks_to_rejoin(n[0]).is_some(),
    );
    assert_eq!(new.person(), one.person());
    assert_eq!(new.service.own_address().as_deref(), Some("ana@localhost"));
}

#[test]
fn someone_else_wants_to_get_in() {
    let home = Home::new();
    let [mut one, mut friend, mut new] = helped(&home);
    one.ask("refuse-recover", &[]);
    until(
        &mut [&mut one, &mut friend, &mut new],
        "it is refused",
        |n| n[1].service.kept.helping.is_empty() && n[0].is_settled(),
    );
    assert_eq!(friend.service.kept.holding[&one.person()].told, None);
    let reply = home.later(&new);
    assert!(matches!(&reply, Ok(api::Reply::Refused { .. })));
    new.service.server_piece(reply);
    assert!(new.service.kept.back.is_none() && !new.service.is_ready());
}

#[test]
fn back_in_with_a_password() {
    let home = Home::new();
    let (mut one, mut new) = (home.account("Laptop", "Ana"), home.node("New"));
    let password = val("password", "correct horse battery staple");
    let seq = one.ask(
        "set-password",
        &[val("email", "ana@example.org"), password.clone()],
    );
    one.allow();
    until(&mut [&mut one], "there is a password", |n| {
        n[0].answer("set-password", seq).is_some() && n[0].is_settled()
    });
    assert_eq!(
        get(&one.answer("set-password", seq).unwrap(), "address"),
        Some("ana@localhost")
    );

    let wrong = [
        val("address", "ana@localhost"),
        val("password", "something else that is long"),
    ];
    let seq = new.ask("sign-in", &wrong);
    until(&mut [&mut one, &mut new], "it is wrong", |n| {
        n[1].answer("sign-in", seq).is_some()
    });
    assert_eq!(new.error("sign-in", seq).as_deref(), Some("wrong-password"));
    assert!(new.service.back.password().is_some());

    let seq = new.ask("sign-in", &[val("address", "ana@localhost"), password]);
    let is_asked = |n: &Node| n.question(|a| matches!(a, About::Pair(_))).is_some();
    // With one of the devices, that would be all.
    until(&mut [&mut one, &mut new], "another device is asked", |n| {
        is_asked(n[0])
    });
    assert!(new.error("sign-in", seq).is_none() && !new.service.is_ready());
    let seq = new.ask("recover", &[val("way", "password")]);
    until(&mut [&mut one, &mut new], "there is an email", |n| {
        n[1].answer("recover", seq).is_some()
    });
    let code = home.codes.lock().unwrap().pop().unwrap();
    let seq = new.ask("sign-in-code", &[val("code", code)]);
    until(&mut [&mut one, &mut new], "the code is right", |n| {
        n[1].answer("sign-in-code", seq).is_some()
    });
    assert!(get(&new.answer("sign-in-code", seq).unwrap(), "wait").is_some());
    let reply = home.later(&new);
    new.service.server_piece(reply);
    until(&mut [&mut one, &mut new], "it is back in", |n| {
        n[1].service.is_ready() && asks_to_rejoin(n[0]).is_some()
    });
    assert_eq!(new.person(), one.person());
}

#[test]
fn strangers_get_nothing() {
    let (mut one, mut two) = (with_account("Laptop"), with_account("Other"));
    until(&mut [&mut one, &mut two], "they have addresses", |n| {
        n.iter().all(|n| !n.service.here.addresses.is_empty())
    });
    // One that knows where we are, and says that it wants to pair, while nothing is open here
    let meeting = one.service.meeting();
    let invitation = byo_link::pairing::Invitation::text(
        byo_link::pairing::Purpose::Person,
        meeting,
        crate::clock::steady(),
    );
    let text = invitation.unwrap().shown();
    two.ask("join", &[val("purpose", "person"), val("text", text)]);
    until(&mut [&mut one, &mut two], "it has failed", |n| {
        n[1].service
            .invites
            .values()
            .any(|i| i.state == super::pair::State::Failed)
    });
    assert!(one.service.people.notes.persons().is_empty());
    assert!(two.service.people.notes.persons().is_empty());
}

const PASSPHRASE: &str = "quiet otters borrow umbrellas";

/// Choose the passphrase for remote access.
fn set_passphrase(nodes: &mut [&mut Node]) {
    let seq = nodes[0].ask("set-passphrase", &[]);
    nodes[0].allow();
    for _ in 0..2 {
        until(nodes, "a passphrase is asked for", |n| {
            n[0].question(|a| matches!(a, About::NewPassphrase { .. }))
                .is_some()
        });
        let number = nodes[0].question(|a| matches!(a, About::NewPassphrase { .. }));
        nodes[0].press(number.unwrap(), "yes", PASSPHRASE);
    }
    until(nodes, "there is a passphrase", |n| {
        n[0].answer("set-passphrase", seq).is_some()
    });
    assert_eq!(nodes[0].error("set-passphrase", seq), None);
}

/// Enter it to manage another device.
fn begin_managing(nodes: &mut [&mut Node], typed: &str) {
    let is_it = |a: &About| matches!(a, About::Manage);
    until(nodes, "the passphrase is asked for", |n| {
        n[0].question(is_it).is_some()
    });
    let number = nodes[0].question(is_it).unwrap();
    nodes[0].press(number, "yes", typed);
}

fn manage(node: &mut Node, device: &str, task: &str) -> u64 {
    node.ask("manage", &[val("device", device), val("task", task)])
}

fn can_manage(node: &Node, device: &str) -> bool {
    let shown = node.service.shown.get(device);
    shown.is_some_and(|(_, props)| get(props, "manage").is_some())
}

#[test]
fn a_device_that_another_one_manages() {
    let (mut one, mut two) = (with_account("Laptop"), Node::new("Server"));
    pair(&mut one, &mut two, "device");
    let device = two.id();
    let seq = manage(&mut one, &device, "status");
    assert_eq!(one.error("manage", seq).as_deref(), Some("not-managed"));
    let to = format!("person:{}", one.person());
    // It takes the password there, not only an answer in a list.
    let grant = [
        val("to", to.clone()),
        val("feature", "manage"),
        val("answer", "always"),
    ];
    let seq = two.ask("grant", &grant);
    assert_eq!(two.error("grant", seq).as_deref(), Some("not-allowed"));
    let seq = two.ask("allow-management", &[val("to", to.clone())]);
    two.allow();
    until(&mut [&mut one, &mut two], "it can be managed", |n| {
        can_manage(n[0], &device)
    });
    assert_eq!(two.error("allow-management", seq), None);
    assert_eq!(shown_of(&two, "link-manager").len(), 1);

    let seq = manage(&mut one, &device, "status");
    assert_eq!(one.error("manage", seq).as_deref(), Some("no-passphrase"));
    set_passphrase(&mut [&mut one, &mut two]);
    until(&mut [&mut one, &mut two], "both can check it", |n| {
        !n[1].service.kept.remote.keepers.is_empty()
    });

    let seq = manage(&mut one, &device, "status");
    begin_managing(&mut [&mut one, &mut two], "something else entirely");
    begin_managing(&mut [&mut one, &mut two], PASSPHRASE);
    until(&mut [&mut one, &mut two], "it is done", |n| {
        n[0].answer("manage", seq).is_some()
    });
    let answer = one.answer("manage", seq).unwrap();
    assert_eq!(get(&answer, "text"), Some("done: status"));
    // One session is enough for more than one task, but not for what it doesn't know.
    let seq = manage(&mut one, &device, "lock");
    until(&mut [&mut one, &mut two], "it is locked", |n| {
        n[0].answer("manage", seq).is_some()
    });
    assert_eq!(one.error("manage", seq), None);
    assert!(one.question(|a| matches!(a, About::Manage)).is_none());
    assert!(two.said.contains(".lock lock:screen"));
    let seq = manage(&mut one, &device, "command");
    assert_eq!(one.error("manage", seq).as_deref(), Some("not-managed"));

    let seq = two.ask("management-log", &[]);
    let answer = two.answer("management-log", seq).unwrap();
    let log = get(&answer, "log").unwrap();
    assert!(log.contains("Viewed the status") && log.contains("Locked the screen"));

    two.ask("forbid-management", &[val("to", to)]);
    two.allow();
    until(&mut [&mut one, &mut two], "it can't be managed", |n| {
        !can_manage(n[0], &device)
    });
    assert!(shown_of(&two, "link-manager").is_empty());
    // The log is still there after a restart.
    let mut two = two.restart();
    let seq = two.ask("management-log", &[]);
    let answer = two.answer("management-log", seq).unwrap();
    assert!(get(&answer, "log").unwrap().contains("Viewed the status"));
}

#[test]
fn a_device_that_a_team_sets_up() {
    // It has no account.
    let (mut one, mut two) = (with_account("Laptop"), Node::new("Desk 12"));
    let family = new_group(&mut one, "family");
    let seq = one.ask("setup-code", &[val("group", family)]);
    assert_eq!(one.error("setup-code", seq).as_deref(), Some("not-allowed"));
    let team = new_group(&mut one, "team");
    until(&mut [&mut one], "it has an address", |n| {
        !n[0].service.here.addresses.is_empty()
    });
    let seq = one.ask("setup-code", &[val("group", team.clone())]);
    let answer = one.answer("setup-code", seq).unwrap();
    let code = get(&answer, "code").unwrap().to_owned();
    let seq = two.ask("allow-management", &[val("code", code.clone())]);
    until(&mut [&mut one, &mut two], "someone is asked", |n| {
        n[1].question(|a| matches!(a, About::InPerson(_))).is_some()
    });
    // Nobody has agreed yet.
    assert!(
        shown_of(&one, "linked-device")
            .iter()
            .all(|(id, _)| *id != two.id())
    );
    two.allow();
    let device = two.id();
    until(&mut [&mut one, &mut two], "it can be managed", |n| {
        can_manage(n[0], &device)
    });
    assert_eq!(two.error("allow-management", seq), None);
    let shown = &one.service.shown[&device].1;
    assert_eq!(get(shown, "name"), Some("Desk 12"));
    assert_eq!(get(shown, "group"), Some(&*team));

    set_passphrase(&mut [&mut one, &mut two]);
    let seq = manage(&mut one, &device, "status");
    begin_managing(&mut [&mut one, &mut two], PASSPHRASE);
    until(&mut [&mut one, &mut two], "it is done", |n| {
        n[0].answer("manage", seq).is_some()
    });
    let answer = one.answer("manage", seq).unwrap();
    assert_eq!(get(&answer, "text"), Some("done: status"));
    // They can do nothing else there.
    let seq = one.ask("pass", &pass_props(&device, "screen", "test"));
    assert_eq!(one.error("pass", seq).as_deref(), Some("unknown"));

    // The code was for one device, also while there is another one.
    one.ask("setup-code", &[val("group", team)]);
    let mut three = Node::new("Desk 13");
    let seq = three.ask("allow-management", &[val("code", code)]);
    until(&mut [&mut one, &mut three], "it is refused", |n| {
        n[1].answer("allow-management", seq).is_some()
    });
    assert_eq!(
        three.error("allow-management", seq).as_deref(),
        Some("used")
    );
}

/// The help that someone gets
fn help_state(node: &Node) -> Option<String> {
    let all = shown_of(node, "help-session");
    get(all.first()?.1, "state").map(str::to_owned)
}

#[test]
fn help_with_a_code() {
    let (mut one, mut two) = (with_account("Laptop"), with_account("Phone"));
    serve(&mut one, "test", &["screen", "control"]);
    until(&mut [&mut one], "it has an address", |n| {
        !n[0].service.here.addresses.is_empty()
    });
    let seq = one.ask("get-help", &[val("way", "code"), val("control", "true")]);
    let answer = one.answer("get-help", seq).unwrap();
    let code = get(&answer, "code").unwrap().to_owned();
    assert!(get(&answer, "until").is_some());
    assert!(shown_of(&one, "link-invite").is_empty());

    // As if it was found in the local network
    let addresses = one.service.here.addresses.clone();
    let text = one.service.near_text();
    two.service.near(one.key(), addresses, Some(&text));
    let seq = two.ask("give-help", &[val("code", code)]);
    until(&mut [&mut one, &mut two], "someone is asked", |n| {
        n[0].question(|a| matches!(a, About::Pair(_))).is_some()
    });
    // Whoever helps has agreed with the code.
    assert!(two.question(|a| matches!(a, About::Pair(_))).is_none());
    let number = one.question(|a| matches!(a, About::Pair(_))).unwrap();
    one.press(number, "yes", "");
    let begun = format!("byo-device:{}", one.id());
    until(&mut [&mut one, &mut two], "the screen is opened", |n| {
        n[1].said.contains(&begun)
    });
    assert_eq!(two.error("give-help", seq), None);
    assert_eq!(help_state(&one).as_deref(), Some("active"));

    // Nobody is asked again for the screen.
    let device = one.id();
    let opened = open(&mut two, &device, "control", "test");
    let mut result = None;
    until(&mut [&mut one, &mut two], "they can control it", |_| {
        result = take(&opened);
        result.is_some()
    });
    let mut stream = result.unwrap().unwrap();
    read_hello(&mut stream);

    // More than that takes the password there.
    let elevations = |node: &Node| shown_of(node, "elevation").len();
    let seq = two.ask("request-elevation", &[val("device", device)]);
    until(&mut [&mut one, &mut two], "someone is asked", |n| {
        n[0].question(|a| matches!(a, About::Elevate(_))).is_some()
    });
    assert_eq!(elevations(&one), 0);
    let number = one.question(|a| matches!(a, About::Elevate(_))).unwrap();
    one.press(number, "yes", "secret");
    until(&mut [&mut one, &mut two], "they can change things", |n| {
        n[1].answer("request-elevation", seq).is_some()
    });
    assert_eq!(two.error("request-elevation", seq), None);
    assert_eq!(elevations(&one), 1);

    // It all ends together, and both don't know each other anymore.
    let session = shown_of(&one, "help-session")[0].0.to_owned();
    let seq = one.ask("end-help", &[val("session", session)]);
    assert_eq!(one.error("end-help", seq), None);
    assert_eq!(elevations(&one), 0);
    let end = std::thread::spawn(move || {
        use std::io::Read;
        stream.read(&mut [0; 16]).map_or(true, |count| count == 0)
    });
    until(&mut [&mut one, &mut two], "they are apart", |n| {
        let is_gone = |n: &Node| shown_of(n, "linked-person").is_empty();
        end.is_finished() && is_gone(n[0]) && is_gone(n[1]) && !n[0].sees(n[1])
    });
    assert!(end.join().unwrap());
}

#[test]
fn help_from_a_friend() {
    let (mut one, mut two) = (with_account("Laptop"), with_account("Phone"));
    pair(&mut one, &mut two, "person");
    serve(&mut one, "test", &["screen", "control"]);
    let person = [val("person", two.person().to_string())];
    let is_help = |a: &About| matches!(a, About::Help { .. });
    for button in ["cancel", "yes"] {
        let seq = one.ask("get-help", &person);
        assert_eq!(one.error("get-help", seq), None);
        assert_eq!(help_state(&one).as_deref(), Some("waiting"));
        until(&mut [&mut one, &mut two], "they are asked", |n| {
            n[1].question(is_help).is_some()
        });
        let number = two.question(is_help).unwrap();
        two.press(number, button, "");
        let wanted = (button == "yes").then_some("active");
        until(&mut [&mut one, &mut two], "they have answered", |n| {
            help_state(n[0]).as_deref() == wanted
        });
    }
    // Only the screen, so nothing else is possible either.
    until(&mut [&mut one, &mut two], "the screen is opened", |n| {
        n[1].said.contains("byo-device:")
    });
    let device = one.id();
    let seq = two.ask("request-elevation", &[val("device", device)]);
    until(&mut [&mut one, &mut two], "that isn't possible", |n| {
        n[1].answer("request-elevation", seq).is_some()
    });
    assert_eq!(two.error("request-elevation", seq).as_deref(), Some("busy"));
    let session = shown_of(&one, "help-session")[0].0.to_owned();
    one.ask("end-help", &[val("session", session)]);
    assert_eq!(help_state(&one), None);
    // They stay friends.
    assert_eq!(shown_of(&one, "linked-person").len(), 1);
}

#[test]
fn what_is_wrong_is_refused() {
    let mut node = Node::new("Laptop");
    for (kind, props, error) in [
        (
            "pass",
            vec![val("service", "../x"), val("feature", "print")],
            "wrong",
        ),
        (
            "pass",
            vec![val("service", "print"), val("feature", "print")],
            "not-ready",
        ),
        ("serve", vec![val("service", "print")], "wrong"),
        (
            "serve",
            vec![val("service", "print"), val("features", "nothing")],
            "wrong",
        ),
        ("remove", vec![val("device", "d123")], "unknown"),
        ("recovery-kit", vec![], "not-ready"),
        (
            "seal",
            vec![val("purpose", "backup"), val("text", "x")],
            "not-ready",
        ),
        ("mail", vec![val("id", "m1")], "unknown"),
        ("create-account", vec![val("name", " ")], "name"),
        ("create-group", vec![], "wrong"),
        ("delete-account", vec![], "not-ready"),
        ("lost", vec![val("do", "lock")], "not-ready"),
        ("manage", vec![val("device", "d123")], "not-managed"),
        ("allow-management", vec![val("code", "x")], "wrong"),
        ("forbid-management", vec![val("to", "person:x")], "unknown"),
        ("setup-code", vec![], "not-ready"),
        ("get-help", vec![val("way", "code")], "not-ready"),
        ("give-help", vec![val("code", "x")], "not-ready"),
        ("end-help", vec![val("session", "h1")], "unknown"),
        ("request-elevation", vec![], "unknown"),
        ("wake", vec![val("device", "d123")], "unknown"),
    ] {
        let seq = node.ask(kind, &props);
        let answer = node.answer(kind, seq).unwrap();
        assert_eq!(get(&answer, "error"), Some(error), "{kind}");
    }
}

#[test]
fn features_are_those_of_the_link() {
    // The app and the rules of the firewall have these names in them.
    for name in [
        "clipboard",
        "continue",
        "notifications",
        "media",
        "settings",
        "print",
        "agents",
        "search",
    ] {
        assert!(Feature::parse(name).is_some(), "{name}");
    }
}
