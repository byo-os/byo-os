//! With the real server on this computer: everything goes over its relay, as if both devices were far away from it.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use byo_devices::net::api::{Address, Reply, Request, Trouble, refusals};
use byo_devices::net::{Event, Near, Net, Setup};
use byo_devices_server::answers::Answers;
use byo_devices_server::host::{self, Host};
use byo_devices_server::settings::{Accounts, Settings};
use byo_devices_server::store::Store;
use byo_link::account::{Info, Log};
use byo_link::keys::{DeviceKeys, RecoveryKey};

const LONGEST: Duration = Duration::from_secs(45);

struct Device {
    net: Net,
    events: Receiver<Event>,
    keys: DeviceKeys,
    folder: PathBuf,
    next: u64,
}

impl Drop for Device {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

impl Device {
    fn new(name: &str, relay: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("bs-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (sender, events) = channel();
        let net = Net::start(&folder, move |event| drop(sender.send(event))).unwrap();
        let keys = DeviceKeys::generate();
        net.set_up(Some(Setup {
            transport: keys.transport.to_bytes(),
            relay: Some(relay.to_owned()),
            near: Near::Off,
            is_findable: false,
            port: None,
            bind: Some(([127, 0, 0, 1], 0).into()),
        }));
        Self {
            net,
            events,
            keys,
            folder,
            next: 0,
        }
    }

    fn ask(&mut self, server: &Address, request: Request) -> Result<Reply, Trouble> {
        self.next += 1;
        self.net.ask_server(server.clone(), self.next, request);
        loop {
            match self
                .events
                .recv_timeout(LONGEST)
                .expect("the server doesn't answer")
            {
                Event::Answered { tag, answer } if tag == self.next => return answer,
                _ => {}
            }
        }
    }
}

fn start(runtime: &tokio::runtime::Runtime) -> Host {
    let text = "host = \"localhost\"\nhttp = \"127.0.0.1:0\"\nudp = \"127.0.0.1:0\"";
    let mut settings = Settings::parse(text).unwrap();
    settings.is_plain = true;
    settings.accounts = Accounts::Open;
    let answers = Answers::new(Store::in_memory().unwrap(), settings.clone()).unwrap();
    runtime.block_on(host::start(&settings, answers)).unwrap()
}

#[test]
fn accounts_and_messages_over_the_relay() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let host = start(&runtime);
    let server = Address {
        key: host.about.key,
        relay: Some(host.about.relay.clone()),
        addresses: Vec::new(),
    };
    let mut one = Device::new("one", &host.about.relay);
    let mut two = Device::new("two", &host.about.relay);
    let info = Info {
        name: "Laptop".into(),
        kind: "laptop".into(),
        system: "Test".into(),
    };
    let log = Log::create(&one.keys, &info, &RecoveryKey::generate(), "Ana", 1).unwrap();
    let put = Request::Put {
        log: log.to_bytes(),
        ticket: String::new(),
    };
    // Only a device of the account can bring it.
    let answer = two.ask(&server, put.clone());
    assert_eq!(
        answer,
        Ok(Reply::Refused {
            why: refusals::DENIED.into()
        })
    );
    assert_eq!(one.ask(&server, put), Ok(Reply::Done));
    let account = log.account();
    let Ok(Reply::Log { log: there }) = two.ask(&server, Request::Log { account }) else {
        panic!("there is no log");
    };
    assert_eq!(Log::read(&account, &there).unwrap().account(), account);

    let to = one.keys.transport.id();
    let data = b"hello".to_vec();
    assert_eq!(
        two.ask(
            &server,
            Request::Send {
                to,
                data: data.clone()
            }
        ),
        Ok(Reply::Done)
    );
    let Ok(Reply::Messages { messages, .. }) = one.ask(
        &server,
        Request::Fetch {
            wait: 5,
            knows: None,
        },
    ) else {
        panic!("there are no messages");
    };
    assert_eq!(messages.len(), 1);
    assert_eq!(
        (messages[0].from, &messages[0].data),
        (two.keys.transport.id(), &data)
    );

    // Who has a short code gets to know where the other one is, and guessing is slow.
    let meeting = Request::Meet {
        meeting: "byo-meet1:x".into(),
    };
    assert!(matches!(
        one.ask(&server, meeting),
        Ok(Reply::Number { .. } | Reply::Refused { .. })
    ));
    runtime.block_on(host.close());
}

#[test]
fn nobody_answers() {
    let mut one = Device::new("alone", "http://127.0.0.1:9");
    let server = Address {
        key: DeviceKeys::generate().transport.id(),
        relay: None,
        addresses: vec![([127, 0, 0, 1], 9).into()],
    };
    assert_eq!(one.ask(&server, Request::Box), Err(Trouble::Unreachable));
}
