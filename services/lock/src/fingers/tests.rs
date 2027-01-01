//! A reader in software, with what fprintd says about it

use std::sync::{Arc, Mutex};

use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use tokio::time::timeout;
use zbus::{fdo, interface};

use super::*;
use crate::bus::tests::{Bus, run_here};

const READER: &str = "/net/reactivated/Fprint/Device/0";

struct Manager;

#[interface(name = "net.reactivated.Fprint.Manager")]
impl Manager {
    async fn get_default_device(&self) -> OwnedObjectPath {
        OwnedObjectPath::try_from(READER).unwrap()
    }
}

/// What it was told
type Calls = Arc<Mutex<Vec<String>>>;

struct Device(Calls);

impl Device {
    fn was(&self, call: &str) {
        self.0.lock().unwrap().push(call.to_owned());
    }
}

#[interface(name = "net.reactivated.Fprint.Device")]
impl Device {
    async fn claim(&self, user: String) {
        self.was(&format!("claim {user}"));
    }

    async fn release(&self) {
        self.was("release");
    }

    async fn verify_start(&self, finger: String) {
        self.was(&format!("verify {finger}"));
    }

    async fn verify_stop(&self) {
        self.was("stop");
    }

    async fn enroll_start(&self, finger: String) {
        self.was(&format!("enroll {finger}"));
    }

    async fn enroll_stop(&self) {
        self.was("stop");
    }

    async fn list_enrolled_fingers(&self, user: String) -> fdo::Result<Vec<String>> {
        match &*user {
            "ada" => Ok(vec!["left-thumb".into()]),
            _ => Err(fdo::Error::Failed("no".into())),
        }
    }

    #[zbus(property, name = "num-enroll-stages")]
    async fn stages(&self) -> i32 {
        4
    }
}

/// Everything for one test
struct Test {
    service: Connection,
    us: Connection,
    calls: Calls,
    reads: UnboundedReceiver<Read>,
    _bus: Bus,
}

impl Test {
    async fn start(want: Want) -> Option<Self> {
        let bus = Bus::start()?;
        let service = bus.connect().await;
        let calls = Calls::default();
        let objects = service.object_server();
        objects.at(PATH, Manager).await.unwrap();
        objects.at(READER, Device(calls.clone())).await.unwrap();
        service.request_name(FPRINTD).await.unwrap();
        let us = bus.connect().await;
        let (sender, reads) = unbounded_channel();
        let ours = us.clone();
        tokio::spawn(async move {
            let tell: Tell = Box::new(move |r| drop(sender.send(r)));
            read(&ours, "ada", &want, &tell).await.unwrap();
        });
        Some(Self {
            service,
            us,
            calls,
            reads,
            _bus: bus,
        })
    }

    async fn says(&self, from: &Connection, member: &str, result: &str, is_done: bool) {
        let to = self.us.unique_name().map(|n| n.as_str());
        let body = (result, is_done);
        from.emit_signal(to, READER, DEVICE, member, &body)
            .await
            .unwrap();
    }

    async fn hears(&mut self) -> Read {
        let read = timeout(Duration::from_secs(5), self.reads.recv()).await;
        read.expect("it says something").expect("it goes on")
    }

    fn calls(&self) -> Vec<String> {
        std::mem::take(&mut *self.calls.lock().unwrap())
    }
}

#[test]
fn only_the_reader_says_whose_finger_it_is() {
    run_here(async {
        let Some(mut t) = Test::start(Want::Verify).await else {
            return;
        };
        let service = t.service.clone();
        assert_eq!(t.hears().await, Read::Waits);
        assert_eq!(t.calls(), ["claim ada", "verify any"]);
        t.says(&service, "VerifyStatus", "verify-swipe-too-short", false)
            .await;
        let hint = "Swipe your finger a bit longer.".to_owned();
        assert_eq!(t.hears().await, Read::Hint(hint));
        t.says(&service, "VerifyStatus", "verify-no-match", true)
            .await;
        assert_eq!(t.hears().await, Read::Wrong);

        let forger = t._bus.connect().await;
        t.says(&forger, "VerifyStatus", "verify-match", true).await;
        let heard = timeout(Duration::from_millis(500), t.reads.recv()).await;
        assert!(heard.is_err(), "anyone could open the screen: {heard:?}");
        // It waits for the next finger.
        assert_eq!(t.calls(), ["stop", "verify any"]);

        t.says(&service, "VerifyStatus", "verify-match", true).await;
        assert_eq!(t.hears().await, Read::Right);
    });
}

#[test]
fn adding_a_finger() {
    run_here(async {
        let Some(mut t) = Test::start(Want::Add("right-thumb".into())).await else {
            return;
        };
        let service = t.service.clone();
        assert_eq!(t.hears().await, Read::Waits);
        assert_eq!(t.calls(), ["claim ada", "enroll right-thumb"]);
        for percent in [25, 50, 75] {
            t.says(&service, "EnrollStatus", "enroll-stage-passed", false)
                .await;
            assert_eq!(t.hears().await, Read::Step(percent));
        }
        t.says(&service, "EnrollStatus", "enroll-completed", true)
            .await;
        assert_eq!(t.hears().await, Read::Fingers);
        assert_eq!(t.calls(), ["stop", "release"]);
        let known = enrolled(&t.us, "ada").await.unwrap();
        assert_eq!(known, ["left-thumb"]);
        assert!(enrolled(&t.us, "ben").await.is_err());
    });
}
