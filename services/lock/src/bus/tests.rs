//! logind, and someone who only says that they are, on a bus of our own

use std::io::{BufRead as _, BufReader};
use std::process::{Child, Stdio};
use std::time::Duration;

use tokio::time::timeout;
use zbus::interface;

use super::*;

/// A bus that ends with the test
pub struct Bus {
    daemon: Child,
    address: String,
}

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}

impl Bus {
    /// `None` if there is no program for it
    pub fn start() -> Option<Self> {
        let daemon = std::process::Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--nopidfile", "--print-address"])
            .stdout(Stdio::piped())
            .spawn();
        let Ok(mut daemon) = daemon else {
            assert!(std::env::var_os("CI").is_none(), "dbus-daemon is missing");
            eprintln!("skipped, as there is no dbus-daemon");
            return None;
        };
        let mut address = String::new();
        let out = daemon.stdout.take().unwrap();
        BufReader::new(out).read_line(&mut address).unwrap();
        Some(Self {
            daemon,
            address: address.trim().to_owned(),
        })
    }

    pub async fn connect(&self) -> Connection {
        let builder = zbus::connection::Builder::address(&*self.address);
        builder.build().await.unwrap()
    }
}

pub fn run_here(run: impl Future<Output = ()>) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async { timeout(Duration::from_secs(20), run).await.unwrap() });
}

const OURS: &str = "/org/freedesktop/login1/session/_31";

struct Logind;

#[interface(name = "org.freedesktop.login1.Manager")]
impl Logind {
    async fn get_session(&self, _id: String) -> OwnedObjectPath {
        OwnedObjectPath::try_from(OURS).unwrap()
    }

    #[zbus(name = "GetSessionByPID")]
    async fn get_session_by_pid(&self, _id: u32) -> OwnedObjectPath {
        OwnedObjectPath::try_from(OURS).unwrap()
    }
}

#[test]
fn only_logind_opens_it() {
    let Some(bus) = Bus::start() else {
        return;
    };
    run_here(async {
        let logind = bus.connect().await;
        logind.object_server().at(PATH, Logind).await.unwrap();
        logind.request_name(LOGIND).await.unwrap();
        let (us, forger) = (bus.connect().await, bus.connect().await);
        let to = us.unique_name().unwrap().to_owned();
        let (sender, mut events) = unbounded_channel();
        let (_tell, told) = unbounded_channel();
        tokio::spawn(run(us, move |event| drop(sender.send(event)), told));

        let lock = async |from: &Connection, what: &str| {
            let to = Some(to.as_str());
            from.emit_signal(to, OURS, SESSION, what, &())
                .await
                .unwrap();
        };
        // It may not listen yet.
        let first = loop {
            lock(&logind, "Lock").await;
            if let Ok(event) = timeout(Duration::from_millis(100), events.recv()).await {
                break event;
            }
        };
        assert_eq!(first, Some(Event::Lock));
        while timeout(Duration::from_millis(200), events.recv())
            .await
            .is_ok()
        {}

        lock(&forger, "Unlock").await;
        let sleeps = (false,);
        let to = Some(to.as_str());
        forger
            .emit_signal(to, PATH, MANAGER, "PrepareForSleep", &sleeps)
            .await
            .unwrap();
        let heard = timeout(Duration::from_millis(500), events.recv()).await;
        assert!(heard.is_err(), "anyone could open the screen: {heard:?}");
        lock(&logind, "Unlock").await;
        assert_eq!(events.recv().await, Some(Event::Unlock));
    });
}
