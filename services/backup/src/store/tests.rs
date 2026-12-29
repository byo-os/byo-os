use std::collections::BTreeMap;
use std::io::{Read as _, Write as _};
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use sha2::{Digest as _, Sha256};

use super::http::{Range, read_request};
use super::names::{Kind, Name, Place};
use super::serve::serve;
use super::shelf::{Begun, DAYS, Days, No, Shelf, Who, usable};
use crate::testing::Folder;

const DAY: u64 = 86400;
const START: u64 = 1_800_000_000;

fn open(folder: &Folder, quota: u64) -> Shelf {
    let free = |_: &std::path::Path| Some((u64::MAX / 2, u64::MAX / 2));
    Shelf::open(folder.path(), quota, START, Box::new(free)).unwrap()
}

fn ana() -> Who {
    Who {
        device: "ana-laptop".into(),
        write: true,
    }
}

fn name_of(data: &[u8]) -> Name {
    Name::of(&Sha256::digest(data).into())
}

fn put(shelf: &Shelf, who: &Who, kind: Kind, data: &[u8]) -> Result<Name, No> {
    let name = name_of(data);
    let place = Place::File(kind, name.clone());
    match shelf.begin(who, &place, data.len() as u64)? {
        Begun::There => {}
        Begun::Upload(mut upload) => {
            upload.write(data)?;
            upload.finish()?;
        }
    }
    Ok(name)
}

fn has(shelf: &Shelf, kind: Kind, name: &Name) -> bool {
    shelf.list(&ana(), kind).iter().any(|(n, _)| n == name)
}

/// Send bytes as a client would, and get all that comes back.
fn talk(shelf: &Arc<Shelf>, who: Who, request: &[u8]) -> String {
    let (mut ours, theirs) = UnixStream::pair().unwrap();
    let shelf = shelf.clone();
    let thread = std::thread::spawn(move || serve(&shelf, &who, theirs));
    // The other side may have ended it already.
    let _ = ours.write_all(request);
    let _ = ours.shutdown(std::net::Shutdown::Write);
    let mut answer = Vec::new();
    let _ = ours.read_to_end(&mut answer);
    let _ = thread.join().unwrap();
    String::from_utf8_lossy(&answer).into_owned()
}

#[test]
fn paths_are_never_paths() {
    let name = "0a".repeat(32);
    assert_eq!(Place::read("/"), Some(Place::Root));
    assert_eq!(Place::read("/config"), Some(Place::Config));
    assert_eq!(Place::read("/keys/"), Some(Place::List(Kind::Keys)));
    let file = Place::read(&format!("/data/{name}"));
    assert!(matches!(file, Some(Place::File(Kind::Data, _))));
    let wrong = [
        "".to_owned(),
        "config".into(),
        "//config".into(),
        "/config/".into(),
        "/../config".into(),
        "/data/../config".into(),
        "/data".into(),
        "/trash/".into(),
        format!("/data/{}", name.to_uppercase()),
        format!("/data/{name}/"),
        format!("/data/0a/{name}"),
        format!("/data/{}", &name[1..]),
        format!("/data/%2e%2e{}", &name[6..]),
    ];
    for path in wrong {
        assert_eq!(Place::read(&path), None, "{path}");
    }
}

#[test]
fn requests() {
    let read = |mut text: &[u8]| read_request(&mut text);
    let all = b"GET /data/ HTTP/1.1\r\nHost: a\r\nAccept: application/vnd.x.restic.rest.v2\r\nRange: bytes=3-\r\n\r\n";
    let request = read(all).unwrap().unwrap();
    assert!(request.has_sizes && !request.is_last);
    assert_eq!(request.range, Some(Range::From(3)));
    assert!(read(b"").unwrap().is_none());
    let long = format!("GET /{} HTTP/1.1\r\n\r\n", "a".repeat(9000));
    let many = format!("GET / HTTP/1.1\r\n{}\r\n", "a: b\r\n".repeat(100));
    let wrong: [&[u8]; 9] = [
        b"GET / HTTP/1.1",
        b"GET /\r\n\r\n",
        b"PUT / HTTP/1.1\r\n\r\n",
        b"GET / HTTP/1.1\r\nno\r\n\r\n",
        b"POST / HTTP/1.1\r\nContent-Length: -1\r\n\r\n",
        b"POST / HTTP/1.1\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\n",
        b"POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n",
        long.as_bytes(),
        many.as_bytes(),
    ];
    for text in wrong {
        assert!(read(text).is_err(), "{}", String::from_utf8_lossy(text));
    }
    assert_eq!(Range::From(3).within(3), None);
    assert_eq!(Range::Between(1, u64::MAX).within(3), Some((1, 2)));
    assert_eq!(Range::Last(9).within(3), Some((0, 3)));
}

#[test]
fn storing_and_reading_over_http() {
    let folder = Folder::new("http");
    let shelf = Arc::new(open(&folder, 100 << 20));
    let name = name_of(b"hello");
    let post = |path: &str, data: &str| {
        format!(
            "POST {path} HTTP/1.1\r\nContent-Length: {}\r\n\r\n{data}",
            data.len()
        )
    };
    let path = format!("/data/{}", name.as_str());
    let all = post("/?create=true", "")
        + &post("/config", "c")
        + &post(&path, "hello")
        + &post(&path, "hello");
    assert_eq!(
        talk(&shelf, ana(), all.as_bytes())
            .matches("200 OK")
            .count(),
        4
    );
    let get =
        format!("GET {path} HTTP/1.1\r\nRange: bytes=1-2\r\n\r\nHEAD {path} HTTP/1.1\r\n\r\n");
    let answer = talk(&shelf, ana(), get.as_bytes());
    assert!(
        answer.contains("206") && answer.contains("\r\n\r\nelHTTP/1.1 200"),
        "{answer}"
    );
    assert!(answer.contains("Content-Length: 5"), "{answer}");
    let list = "GET /data/ HTTP/1.1\r\nAccept: application/vnd.x.restic.rest.v2\r\n\r\n";
    let answer = talk(&shelf, ana(), list.as_bytes());
    assert!(
        answer.contains(&format!("[{{\"name\":\"{}\",\"size\":5}}]", name.as_str())),
        "{answer}"
    );
    // What the name says isn't what is in it.
    let wrong = post(&format!("/data/{}", "0".repeat(64)), "hello");
    assert!(talk(&shelf, ana(), wrong.as_bytes()).contains("400"));
    // Another config would make all of it unreadable.
    assert!(talk(&shelf, ana(), post("/config", "d").as_bytes()).contains("403"));
    assert!(talk(&shelf, ana(), b"DELETE /config HTTP/1.1\r\n\r\n").contains("403"));
    // It ends in the middle.
    let cut = post(&format!("/data/{}", name_of(b"other").as_str()), "other");
    talk(&shelf, ana(), &cut.as_bytes()[..cut.len() - 2]);
    assert_eq!(shelf.list(&ana(), Kind::Data).len(), 1);
    assert_eq!(
        std::fs::read_dir(folder.path().join("incoming"))
            .unwrap()
            .count(),
        0
    );
    assert_eq!(shelf.usage().0, 4096);
}

#[test]
fn others_only_see_what_they_may() {
    let folder = Folder::new("others");
    let shelf = Arc::new(open(&folder, 100 << 20));
    shelf.greet(&ana()).unwrap();
    put(&shelf, &ana(), Kind::Data, b"a").unwrap();
    let list = b"GET /data/ HTTP/1.1\r\n\r\n";
    let other = Who {
        device: "ben".into(),
        write: true,
    };
    assert!(talk(&shelf, other, list).ends_with("[]"));
    let phone = Who {
        write: false,
        ..ana()
    };
    assert!(talk(&shelf, phone.clone(), list).contains(name_of(b"a").as_str()));
    let post = b"POST /config HTTP/1.1\r\nContent-Length: 1\r\n\r\na";
    assert!(talk(&shelf, phone.clone(), post).contains("403"));
    let place = Place::File(Kind::Data, name_of(b"a"));
    assert!(matches!(shelf.delete(&phone, &place), Err(No::Denied)));
    let unknown = Who {
        device: "nobody".into(),
        write: false,
    };
    assert!(talk(&shelf, unknown, list).contains("404"));
}

#[test]
fn a_full_store_can_still_be_emptied() {
    let folder = Folder::new("full");
    let shelf = open(&folder, 64 * 1024);
    let who = ana();
    shelf.greet(&who).unwrap();
    let mut names = Vec::new();
    let full = loop {
        match put(&shelf, &who, Kind::Data, &[names.len() as u8; 10_000]) {
            Ok(name) => names.push(name),
            Err(no) => break no,
        }
    };
    assert!(matches!(full, No::Full));
    assert_eq!(names.len(), 5);
    // What restic needs to make space still works.
    let lock = put(&shelf, &who, Kind::Locks, b"lock").unwrap();
    put(&shelf, &who, Kind::Index, b"index").unwrap();
    put(&shelf, &who, Kind::Snapshots, b"snapshot").unwrap();
    for name in &names {
        shelf
            .delete(&who, &Place::File(Kind::Data, name.clone()))
            .unwrap();
    }
    shelf.delete(&who, &Place::File(Kind::Locks, lock)).unwrap();
    assert!(shelf.list(&who, Kind::Locks).is_empty());
    // The trash takes as much space, and nobody can empty it early.
    assert!(matches!(
        put(&shelf, &who, Kind::Data, &[99; 10_000]),
        Err(No::Full)
    ));
    for day in 1..DAYS {
        shelf.look(START + u64::from(day) * DAY);
    }
    assert!(matches!(
        put(&shelf, &who, Kind::Data, &[99; 10_000]),
        Err(No::Full)
    ));
    shelf.look(START + u64::from(DAYS) * DAY);
    put(&shelf, &who, Kind::Data, &[99; 10_000]).unwrap();
    assert_eq!(shelf.usage().0, 12288 + 2 * 4096);
}

#[test]
fn limits() {
    let folder = Folder::new("limits");
    let shelf = open(&folder, 1 << 40);
    let who = ana();
    assert!(matches!(
        put(&shelf, &who, Kind::Data, b"a"),
        Err(No::Denied)
    ));
    shelf.greet(&who).unwrap();
    assert!(matches!(
        put(&shelf, &who, Kind::Locks, &[0; 5000]),
        Err(No::TooLarge)
    ));
    let place = Place::File(Kind::Data, name_of(b"a"));
    assert!(matches!(
        shelf.begin(&who, &place, 1 << 40),
        Err(No::TooLarge)
    ));
    assert!(matches!(
        shelf.begin(&who, &Place::Config, 1 << 20),
        Err(No::TooLarge)
    ));
    for i in 0..1000_u32 {
        put(&shelf, &who, Kind::Locks, &i.to_be_bytes()).unwrap();
    }
    assert!(matches!(
        put(&shelf, &who, Kind::Locks, b"more"),
        Err(No::Full)
    ));
    // The disk itself is nearly full.
    let free = |_: &std::path::Path| Some((5_000_000_000, 1_000_000_000_000));
    let other = Folder::new("limits-disk");
    let shelf = Shelf::open(other.path(), 1 << 40, START, Box::new(free)).unwrap();
    shelf.greet(&who).unwrap();
    assert!(matches!(put(&shelf, &who, Kind::Data, b"a"), Err(No::Full)));
    put(&shelf, &who, Kind::Locks, b"a").unwrap();
    // What is offered on a disk is what fits on it.
    let space = (5_000_000_000, 40_000_000_000);
    assert_eq!(usable(space), 1_000_000_000);
    assert_eq!(usable((5_000_000_000, 1_000_000_000_000)), 0);
    // Nobody can have a million folders.
    for i in 0..40 {
        let _ = shelf.greet(&Who {
            device: format!("d{i}"),
            write: true,
        });
    }
    assert_eq!(shelf.reports().len(), 32);
}

#[test]
fn an_attacker_with_the_password() {
    let folder = Folder::new("attacker");
    let shelf = open(&folder, 10 << 20);
    let who = ana();
    shelf.greet(&who).unwrap();
    let kinds = [Kind::Data, Kind::Index, Kind::Keys, Kind::Snapshots];
    let before: Vec<_> = kinds
        .iter()
        .flat_map(|k| (0..5_u8).map(move |i| (*k, vec![i, *k as u8])))
        .map(|(k, data)| (k, put(&shelf, &who, k, &data).unwrap()))
        .collect();
    shelf.look(START + DAY);
    let day = 1;
    for (kind, name) in &before {
        shelf
            .delete(&who, &Place::File(*kind, name.clone()))
            .unwrap();
    }
    // Garbage in its place, until it is full
    let mut i = 0_u32;
    while put(
        &shelf,
        &who,
        Kind::Data,
        &[&i.to_be_bytes()[..], &[7; 500_000]].concat(),
    )
    .is_ok()
    {
        i += 1;
    }
    for days in 2..20 {
        shelf.look(START + days * DAY);
    }
    assert!(before.iter().all(|(kind, name)| !has(&shelf, *kind, name)));
    let report = shelf.reports().remove(0);
    assert_eq!(report.days.len(), 1);
    assert_eq!((report.days[0].0, report.days[0].2), (1, 20));
    assert_eq!(shelf.undo(&who.device, day).unwrap(), 20);
    assert!(before.iter().all(|(kind, name)| has(&shelf, *kind, name)));
    // The same is known after a restart.
    let usage = shelf.usage();
    let report = shelf.reports();
    drop(shelf);
    let shelf = open(&folder, 10 << 20);
    assert_eq!((shelf.usage(), shelf.reports()), (usage, report));
}

#[test]
fn what_was_deleted_can_come_back() {
    let folder = Folder::new("back");
    let shelf = open(&folder, 10 << 20);
    let who = ana();
    shelf.greet(&who).unwrap();
    let name = put(&shelf, &who, Kind::Data, b"a").unwrap();
    shelf
        .delete(&who, &Place::File(Kind::Data, name.clone()))
        .unwrap();
    put(&shelf, &who, Kind::Data, b"a").unwrap();
    let report = shelf.reports().remove(0);
    assert_eq!(
        (report.kept, report.trash, shelf.usage().0),
        (4096, 0, 4096)
    );
    shelf.forget(&who.device).unwrap();
    assert_eq!(shelf.usage().0, 0);
}

#[test]
fn damaged_files_are_found_and_replaced() {
    let folder = Folder::new("damaged");
    let shelf = open(&folder, 10 << 20);
    let who = ana();
    shelf.greet(&who).unwrap();
    let name = put(&shelf, &who, Kind::Data, b"precious").unwrap();
    let path = folder.path().join("devices");
    let device = std::fs::read_dir(path).unwrap().next().unwrap().unwrap();
    let path = device
        .path()
        .join("data")
        .join(name.start())
        .join(name.as_str());
    std::fs::write(path, b"precioux").unwrap();
    let mut found = 0;
    for day in 1..=u64::from(DAYS) {
        shelf.look(START + day * DAY);
        found += shelf.scrub(&AtomicBool::new(false), |_| ());
    }
    assert_eq!(found, 1);
    let label = format!("data/{}", name.as_str());
    assert_eq!(shelf.reports()[0].damaged, [label]);
    put(&shelf, &who, Kind::Data, b"precious").unwrap();
    assert!(shelf.reports()[0].damaged.is_empty());
    assert_eq!(shelf.usage().0, 4096);
}

#[test]
fn days_with_a_wrong_clock() {
    let mut days = Days {
        day: 5,
        since: START,
    };
    assert!(!days.look(START + DAY - 1));
    assert!(days.look(START + 400 * DAY));
    assert_eq!(days.day, 6);
    // It is right again.
    assert!(!days.look(START + DAY));
    assert!(!days.look(START + DAY + 10));
    assert!(days.look(START + 2 * DAY));
    assert_eq!(days.day, 7);
}

/// Whatever happens, what is counted is what is there.
#[test]
fn random_histories() {
    let folder = Folder::new("random");
    let mut shelf = open(&folder, 1 << 20);
    let who = ana();
    shelf.greet(&who).unwrap();
    let mut seed = 42_u64;
    let mut random = |most: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % most
    };
    let mut now = START;
    let mut there: BTreeMap<Name, Vec<u8>> = BTreeMap::new();
    for _ in 0..600 {
        let data = vec![random(40) as u8; 1 + random(3) as usize * 9000];
        let name = name_of(&data);
        let place = Place::File(Kind::Data, name.clone());
        match random(10) {
            0..5 => {
                if put(&shelf, &who, Kind::Data, &data).is_ok() {
                    there.insert(name, data);
                }
            }
            5 | 6 => {
                if shelf.delete(&who, &place).is_ok() {
                    there.remove(&name);
                }
            }
            7 => {
                // It is cut off.
                if let Ok(Begun::Upload(mut upload)) = shelf.begin(&who, &place, data.len() as u64)
                {
                    upload.write(&data[..data.len() / 2]).unwrap();
                }
            }
            8 => {
                now += random(3) * DAY;
                shelf.look(now);
            }
            _ => {
                let before = shelf.usage();
                drop(shelf);
                shelf = open(&folder, 1 << 20);
                assert_eq!(shelf.usage(), before);
            }
        }
        let names: Vec<_> = there.keys().cloned().collect();
        let mut listed: Vec<_> = shelf
            .list(&who, Kind::Data)
            .into_iter()
            .map(|(n, _)| n)
            .collect();
        listed.sort();
        assert_eq!(listed, names);
        assert!(shelf.usage().0 <= 1 << 20);
    }
}
