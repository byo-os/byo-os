use std::cell::RefCell;
use std::rc::Rc;

use byo::parser::parse;

use super::*;
use crate::engine::{Engine, Version};
use crate::jobs::Back;
use crate::restore::Counts;
use crate::testing::Folder;

/// What the service wants to have done
#[derive(Default)]
struct Wanted {
    work: Vec<Work>,
    orders: Vec<StoreOrder>,
    deleted: Vec<String>,
    mounts: usize,
    rate: u64,
    free: u64,
}

#[derive(Clone, Default)]
struct World(Rc<RefCell<Wanted>>);

impl Outside for World {
    fn begin(&self, work: Work) {
        self.0.borrow_mut().work.push(work);
    }

    fn mount(&self, mounts: Vec<Mount>) {
        self.0.borrow_mut().mounts = mounts.len();
    }

    fn set_tools(&self, _: Option<Tools>) {}

    fn set_limit(&self, rate: u64) {
        self.0.borrow_mut().rate = rate;
    }

    fn update(&self, _: &[Offer]) -> Vec<String> {
        Vec::new()
    }

    fn know(&self, _: &BTreeMap<String, String>, _: &BTreeMap<String, String>) {}

    fn order(&self, _: &str, order: &StoreOrder) -> bool {
        self.0.borrow_mut().orders.push(order.clone());
        true
    }

    fn delete(&self, offer: &Offer) {
        self.0.borrow_mut().deleted.push(offer.id.clone());
    }

    fn usual(&self) -> u64 {
        self.0.borrow().free / 2
    }

    fn folder(&self, offer: &Offer) -> PathBuf {
        PathBuf::from("/stores").join(&offer.id)
    }
}

const START: u64 = 1_800_000_000;

struct Test {
    service: Service<World>,
    world: World,
    take: Box<dyn Fn() -> String>,
    folder: Folder,
    now: u64,
    is_there: bool,
}

impl Test {
    fn new(name: &str) -> Self {
        let folder = Folder::new(name);
        let world = World::default();
        let (out, take) = byo_kit::out::test_out();
        let service = Self::service(&folder, &world, out, START);
        let mut test = Self {
            service,
            world,
            take: Box::new(take),
            folder,
            now: START,
            is_there: true,
        };
        test.look();
        test
    }

    fn service(folder: &Folder, world: &World, out: SharedOut, now: u64) -> Service<World> {
        let files = Files::new(folder.path(), folder.path());
        let passwords = Passwords::new(&folder.path().join("passwords"));
        Service::new(out, world.clone(), files, passwords, now)
    }

    fn work(&self) -> Vec<Work> {
        std::mem::take(&mut self.world.0.borrow_mut().work)
    }

    fn done(&mut self, done: Done) {
        self.service.hear(Input::Done(done), self.now);
        self.service.tick(self.now);
    }

    /// Answer all questions about which places there are. Returns the rest of the work.
    fn look(&mut self) -> Vec<Work> {
        let mut rest = Vec::new();
        for _ in 0..4 {
            for work in self.work() {
                let Work::Look(places) = work else {
                    rest.push(work);
                    continue;
                };
                let places = places
                    .iter()
                    .map(|p| (p.id.clone(), (self.is_there, Some((5, 10)))));
                let looked = Looked {
                    tools: Some(tools(&self.folder)),
                    folders: Vec::new(),
                    places: places.collect(),
                };
                self.done(Done::Looked(looked));
            }
        }
        rest
    }

    fn pass(&mut self, seconds: u64) -> Vec<Work> {
        self.now += seconds;
        self.service.tick(self.now);
        self.look()
    }

    fn say(&mut self, text: &str) -> Vec<Work> {
        self.service
            .hear(Input::Commands(parse(text).unwrap()), self.now);
        self.service.tick(self.now);
        self.look()
    }

    /// Add a place that everything works with. Returns what happens then.
    fn add(&mut self, props: &str) -> Vec<Work> {
        let work = self.say(&format!("?add 1 backup:backups {props}"));
        let [
            Work::SetUp {
                place, password, ..
            },
        ] = &work[..]
        else {
            panic!("nothing is set up");
        };
        let password = password.clone().unwrap_or(Password::new().unwrap());
        let id = format!("repository of {}", place.name);
        self.done(Done::SetUp(1, place.clone(), Ok((id, password))));
        self.look()
    }

    fn finish(&mut self, work: Vec<Work>, result: Result<(), Problem>) -> Vec<Work> {
        let Some((id, mut memory)) = backup_in(work) else {
            panic!("there is no backup");
        };
        if result.is_ok() {
            memory.past.is_whole = true;
            memory.past.last_good = self.now;
            memory.past.failures = 0;
            memory.trouble.clear();
            memory
                .snapshots
                .insert("a".repeat(64), self.now.cast_signed());
        }
        self.done(Done::Backup(id, Box::new(memory), result));
        self.look()
    }
}

fn tools(folder: &Folder) -> Tools {
    use std::os::unix::fs::PermissionsExt as _;
    let program = folder.path().join("restic");
    if !program.exists() {
        std::fs::write(&program, "#!/bin/sh\necho restic 0.20.0 compiled\n").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    // For a moment, another test that starts a program can still have the file open.
    let mut tries = (0..100).map(|i| {
        std::thread::sleep(std::time::Duration::from_millis(i));
        Engine::new(program.clone(), &folder.path().join("cache"))
    });
    let engine = tries.find_map(Result::ok).unwrap();
    assert_eq!(engine.version, Version(0, 20, 0));
    Tools {
        engine,
        dial: std::sync::Arc::new(|_: &str, _: &hosting::Want| Err(Error::Offline)),
        find_disk: |_| None,
        limit: Default::default(),
        sockets: folder.path().to_owned(),
        folder: folder.path().to_owned(),
    }
}

fn backup_in(work: Vec<Work>) -> Option<(String, Memory)> {
    work.into_iter().find_map(|w| match w {
        Work::Backup { id, order, .. } => Some((id, order.memory)),
        _ => None,
    })
}

fn has_backup(work: &[Work]) -> bool {
    work.iter().any(|w| matches!(w, Work::Backup { .. }))
}

#[test]
fn one_after_the_other() {
    let mut test = Test::new("service");
    let work = test.add("path=/media/disk name=\"My Disk\"");
    let text = (test.take)();
    assert!(text.contains(".add 1 place=my-disk"), "{text}");
    assert!(text.contains("+backup-place p-my-disk"), "{text}");
    // The first one begins at once, and there is only one at a time.
    assert!(has_backup(&work));
    assert!(!has_backup(&test.pass(1)));
    let work = test.finish(work, Ok(()));
    assert!(!has_backup(&work));
    assert_eq!(test.world.0.borrow().mounts, 1);
    assert!(!has_backup(&test.pass(plan::HOUR - 60)));
    let work = test.pass(120);
    assert!(has_backup(&work));
    // It has no task as long as it is quick.
    (test.take)();
    test.pass(10);
    assert!(!(test.take)().contains("+task"));
    test.pass(QUIET);
    assert!((test.take)().contains("+task task title=\"Backing up to “My Disk”\""));
    test.finish(work, Ok(()));
    assert!((test.take)().contains("-task task"));
    // All of it is still there after a restart.
    let (out, take) = byo_kit::out::test_out();
    let service = Test::service(&test.folder, &test.world, out, test.now);
    assert_eq!(service.config.places.len(), 1);
    assert!(take().contains("count=1"));
}

#[test]
fn away_and_back() {
    let mut test = Test::new("service-away");
    let work = test.add("path=/media/disk name=Disk");
    test.finish(work, Ok(()));
    test.is_there = false;
    test.pass(LOOK);
    (test.take)();
    for _ in 0..6 {
        assert!(!has_backup(&test.pass(DAY)));
    }
    assert!(!(test.take)().contains("+notification"));
    test.pass(DAY + HOUR);
    let text = (test.take)();
    assert!(
        text.contains("+notification n-disk summary=\"No backup to “Disk” for 7 days\""),
        "{text}"
    );
    // It was said, and stays visible in the app.
    for _ in 0..4 {
        test.pass(7 * DAY);
    }
    assert!(!(test.take)().contains("+notification"));
    test.is_there = true;
    let work = test.pass(LOOK);
    assert!(has_backup(&work));
    test.finish(work, Ok(()));
    // The next time, it is said again.
    test.is_there = false;
    test.pass(LOOK);
    (test.take)();
    test.pass(8 * DAY);
    assert!((test.take)().contains("+notification n-disk"));
}

#[test]
fn what_goes_wrong_is_said_once() {
    let mut test = Test::new("service-wrong");
    let work = test.add("path=/media/disk name=Disk");
    let full = || Err(crate::engine::Trouble::Full.into());
    test.finish(work, full());
    let text = (test.take)();
    assert!(
        text.contains("Can’t back up to “Disk”") && text.contains("state=failed"),
        "{text}"
    );
    assert!(!has_backup(&test.pass(HOUR - 60)));
    let work = test.pass(120);
    test.finish(work, full());
    assert!(!(test.take)().contains("+notification"));
    // The break is longer now, but not if someone wants it.
    assert!(!has_backup(&test.pass(HOUR + 60)));
    let work = test.say(".start backup:backups");
    assert!(has_backup(&work));
    test.finish(work, Ok(()));
    assert!((test.take)().contains("-notification n-disk"));
}

#[test]
fn stopped_and_paused() {
    let mut test = Test::new("service-stopped");
    let work = test.add("path=/media/disk name=Disk");
    let [Work::Backup { stop, .. }] = &work[..] else {
        panic!("there is no backup");
    };
    let stop = stop.clone();
    test.say("!pause 0 backup:task");
    assert!(stop.load(Ordering::Relaxed));
    test.finish(work, Err(crate::engine::Trouble::Stopped.into()));
    let text = (test.take)();
    assert!(
        text.contains("state=paused") && !text.contains("+notification"),
        "{text}"
    );
    assert!(!has_backup(&test.pass(HOUR)));
    assert!(has_backup(&test.say(".resume backup:backups")));
}

#[test]
fn other_devices() {
    let mut test = Test::new("service-devices");
    test.say(
        "+network hardware:n state=connected metered +linked-device devices:abc name=Mac state=online own \
         +linked-device devices:ben name=Tower state=online person=ben",
    );
    assert!(test.say("?add 3 backup:backups device=other").is_empty());
    assert!((test.take)().contains(".add 3 error=gone"));
    assert!(!has_backup(&test.add("device=abc")));
    assert!((test.take)().contains("that isn’t metered"));
    let work = test.say("+network hardware:n state=connected");
    test.finish(work, Ok(()));
    // Someone else gets one a day.
    let work = test.add("device=ben");
    test.finish(work, Ok(()));
    let place = test.service.config.places[1].clone();
    assert_eq!((&*place.person, place.every()), ("ben", DAY));
    test.say("?add 4 backup:backups device=ben");
    assert!((test.take)().contains(".add 4 error=exists"));
    // Ben has no storage for others any more, and then again.
    let work = test.say(&format!(".start backup:backups place={}", place.id));
    test.finish(work, Err(Problem::Link(byo_peers::Error::Denied)));
    assert!((test.take)().contains("doesn’t offer storage"));
    let work = test.add("device=ben");
    assert!(has_backup(&work));
    // The backups were deleted there.
    test.finish(work, Err(Problem::Other));
    let work = test.add("device=ben name=New");
    test.finish(work, Ok(()));
    let names: Vec<_> = test
        .service
        .config
        .places
        .iter()
        .map(|p| &*p.name)
        .collect();
    assert_eq!(names[1..], ["New"]);
    // Another name, and gone for a while
    test.say("@linked-device devices:ben name=Box state=offline");
    assert!((test.take)().contains("name=Box"));
    let work = test.pass(DAY + 60);
    assert_eq!(backup_in(work).unwrap().0, "mac");
}

#[test]
fn a_new_computer() {
    let mut test = Test::new("service-new");
    let work = test.add("path=/media/disk name=Old read-only password=abcdefghijkl");
    let [Work::List(place, password)] = &work[..] else {
        panic!("nobody has looked");
    };
    assert_eq!(password.text(), "abcdefghijkl");
    let found = Found {
        id: "b".repeat(64),
        time: 5,
        host: "old".into(),
        is_partial: false,
        paths: vec!["/home/ana".into(), "/mnt/photos".into()],
    };
    test.done(Done::Listed(place.id.clone(), Ok(vec![found])));
    let text = (test.take)();
    assert!(
        text.contains("state=read-only") && text.contains("home=\"/home/ana\""),
        "{text}"
    );
    let work = test.say("?restore 5 backup:backups all-of=old");
    let [Work::Restore(restore)] = &work[..] else {
        panic!("nothing is restored");
    };
    assert_eq!(
        (&*restore.from[0].path, restore.how),
        ("/home/ana", If::NewComputer)
    );
    let back = Back {
        path: "/home/new".into(),
        counts: Counts::default(),
        problems: 2,
    };
    test.done(Done::Restored(restore.clone(), Ok(back)));
    assert!((test.take)().contains(".restore 5 path=\"/home/new\""));
    // Files of another computer have no place of their own here.
    test.say("?restore 6 backup:backups places=backup:/old/x/home/ana/a");
    assert!((test.take)().contains(".restore 6 error=gone"));
    // It isn't a backup of this one.
    assert!(!has_backup(&test.pass(DAY)));
    test.say(".remove backup:backups place=old");
    assert!(test.service.config.places.is_empty());
    assert!(test.service.passwords.load("old").is_none());
}

#[test]
fn storage_for_others() {
    let mut test = Test::new("service-offers");
    test.say("+linked-person devices:ben name=Ben state=accepted +linked-person devices:eve name=Eve state=asks");
    test.say("?offer 1 backup:backups to=eve bytes=5000000000");
    assert!((test.take)().contains(".offer 1 error=gone"));
    test.say("?offer 2 backup:backups to=ben bytes=5");
    assert!((test.take)().contains(".offer 2 error=short"));
    test.say("?offer 3 backup:backups to=ben bytes=5000000000");
    assert!((test.take)().contains(".offer 3 offer=ben"));
    assert!(test.service.config.offers[0].is_made);
    let device = Report {
        device: "abc".into(),
        kept: 7,
        days: vec![(3, 100, 9)],
        ..Report::default()
    };
    let status = Said::Status {
        used: 8,
        quota: 0,
        devices: vec![device],
    };
    for news in [
        News::Came("abc".into(), "Tower".into()),
        News::Sealed("abc".into(), "eA==".into()),
        News::Said("ben".into(), status),
    ] {
        test.service.hear(Input::News(news), test.now);
    }
    test.pass(1);
    let text = (test.take)();
    assert!(
        text.contains("names=Tower") && text.contains("deleted=\"abc 3 100 9\""),
        "{text}"
    );
    test.say(".undo backup:backups offer=ben device=abc day=3");
    let undo = StoreOrder::Undo {
        device: "abc".into(),
        day: 3,
    };
    assert_eq!(test.world.0.borrow().orders, [undo]);
    test.say(".withdraw backup:backups offer=ben");
    assert_eq!(test.world.0.borrow().deleted, ["ben"]);
    assert!(test.service.state.sealed.is_empty());
}

#[test]
fn storage_that_own_devices_ask_for() {
    let mut test = Test::new("service-wanted");
    let wanted = |test: &mut Test| {
        test.service.hear(Input::News(News::Wanted), test.now);
        test.service.config.offers.len()
    };
    test.world.0.borrow_mut().free = SMALLEST_OFFER;
    assert_eq!(wanted(&mut test), 0, "half of it is too little");
    test.world.0.borrow_mut().free = 400 * SMALLEST_OFFER;
    assert_eq!(wanted(&mut test), 1);
    let offer = &test.service.config.offers[0];
    assert_eq!((&*offer.to, offer.bytes), (OWN, 200 * SMALLEST_OFFER));
    // What people have changed stays.
    test.say(".quota backup:backups offer=my-devices bytes=3000000000");
    assert_eq!(wanted(&mut test), 1);
    assert_eq!(test.service.config.offers[0].bytes, 3_000_000_000);
}

#[test]
fn a_device_from_before() {
    let mut test = Test::new("service-before");
    let source = |reading: &str| {
        format!(
            "+backup-source devices:source-abc device=abc name=Tower state=online reading={reading}"
        )
    };
    let add = "?add 1 backup:backups device=abc of=old name=Old read-only password=abcdefghijkl";
    test.say(&source("waiting"));
    assert!(test.say(add).is_empty());
    assert!((test.take)().contains(".add 1 error=gone"));
    test.say(&source("ready"));
    // Nothing can go there.
    assert!(test.say("?add 2 backup:backups device=abc").is_empty());
    assert!((test.take)().contains(".add 2 error=gone"));
    let work = test.add("device=abc of=old name=Old read-only password=abcdefghijkl");
    assert!(matches!(&work[..], [Work::List(..)]));
    let place = test.service.config.places[0].clone();
    assert!(test.service.is_there(&place) && place.person.is_empty());
    test.say(&source("refused"));
    assert!(!test.service.is_there(&place));
}

#[test]
fn settings_and_passwords() {
    let mut test = Test::new("service-settings");
    test.say("!change 0 set-upload-limit value=500 type=number !change 1 set-include value=games type=list");
    assert_eq!(test.world.0.borrow().rate, 500_000);
    test.say(".leave-out backup:backups path=/home/ana/Videos .leave-out backup:backups rule=games on=true");
    let text = (test.take)();
    assert!(
        text.contains(".set set-exclude value=\"/home/ana/Videos\" type=list"),
        "{text}"
    );
    assert!(test.service.setting("include").is_empty());
    // Caches are always left out.
    test.say(".leave-out backup:backups rule=caches on=false");
    assert!(test.service.setting("include").is_empty());

    test.say("?password 1 backup:backups text=short");
    assert!((test.take)().contains(".password 1 error=short"));
    test.say("?password 2 backup:backups text=\"a long enough one\"");
    test.say("?kit 3 backup:backups");
    assert!((test.take)().contains("text=\"a long enough one\""));
    test.add("path=/media/disk name=Disk");
    test.say("?password 4 backup:backups text=\"another long one\"");
    assert!((test.take)().contains(".password 4 error=exists"));
    // With an account, it is sealed, and there is no need for a kit.
    let work = test.say("+link-account devices:account state=ready");
    assert!(work.iter().any(|w| matches!(w, Work::Seal(_))));
    test.done(Done::Sealed(Some("eA==".into())));
    let main = test.service.drawn.sent_for_tests("backup", MAIN);
    assert!(has(&main, "sealed"));
}

#[test]
fn nothing_can_break_it() {
    let mut test = Test::new("service-odd");
    test.say("?what 1 backup:backups ?add 2 backup:backups ?restore 3 backup:backups ?offer 4 backup:backups");
    test.say(".remove backup:backups .withdraw backup:backups offer=x .undo backup:backups day=x .what backup:backups");
    test.say(
        "?add 5 backup:backups path=relative ?space 6 backup:backups device=\"../a\" !ping 7 _",
    );
    let text = (test.take)();
    assert!(
        text.contains(".what 1 error=unhandled") && text.contains("!ack ping 7"),
        "{text}"
    );
    for seq in [2, 5] {
        assert!(text.contains(&format!(".add {seq} error=")), "{text}");
    }
    // The clock goes back by a year.
    let work = test.add("path=/media/disk name=Disk");
    test.finish(work, Ok(()));
    test.now -= 365 * DAY;
    assert!(has_backup(&test.pass(LOOK)));
}
