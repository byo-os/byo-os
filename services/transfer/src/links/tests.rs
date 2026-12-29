use std::net::TcpStream;
use std::sync::atomic::AtomicBool;

use super::*;
use crate::send::tests::Folder;

/// A server with our own store in it, which can be away
struct There {
    store: Arc<Store>,
    is_away: Arc<AtomicBool>,
    has_none: bool,
}

impl Shelf for There {
    fn reserve(&self, wish: &Wish) -> Result<Place, Trouble> {
        if self.has_none {
            return Err(Trouble::NoServer);
        }
        let made = self.store.create("ana", wish, now());
        let (drop, key) = made.map_err(|e| Trouble::Refused(e.word().into()))?;
        Ok(Place {
            url: Some("https://example.org/drop".into()),
            drop,
            key,
        })
    }

    fn call(&self, _: &str, ask: &Ask<'_>) -> Result<Vec<u8>, Trouble> {
        if self.is_away.load(Ordering::SeqCst) {
            return Err(Trouble::Unreachable);
        }
        let reply = answer::answer(&self.store, ask, now());
        understand(reply.status, reply.body)
    }
}

struct Test {
    folder: Folder,
    store: Arc<Store>,
    is_away: Arc<AtomicBool>,
    links: Arc<Links>,
}

fn test(has_none: bool) -> Test {
    let folder = Folder::new("links");
    let limits = Limits {
        bytes: 1 << 40,
        total: 1 << 40,
        longest: MOST_DAYS * DAY,
    };
    fs::create_dir_all(folder.0.join("server")).unwrap();
    let store = Arc::new(Store::open(folder.0.join("server"), limits).unwrap());
    let is_away = Arc::new(AtomicBool::new(false));
    let there = There {
        store: store.clone(),
        is_away: is_away.clone(),
        has_none,
    };
    let links = open(&folder, there);
    Test {
        folder,
        store,
        is_away,
        links,
    }
}

fn open(folder: &Folder, there: There) -> Arc<Links> {
    let room = Box::new(|_: &Path| Some(u64::MAX));
    let (state, to) = (folder.0.join("state"), folder.0.join("got"));
    Links::open(state, to, Box::new(there), room, Box::new(|| ())).unwrap()
}

#[track_caller]
fn wait(links: &Links, id: &str, is_right: impl Fn(&View) -> bool) -> View {
    let begin = Instant::now();
    loop {
        let view = links.views().into_iter().find(|v| v.id == id).unwrap();
        if is_right(&view) {
            return view;
        }
        let state = (view.phase, &view.problem, &view.waits, view.got.len());
        assert!(begin.elapsed() < Duration::from_secs(30), "{state:?}");
        thread::sleep(Duration::from_millis(5));
    }
}

/// The ID and the key in a link
fn parse(link: &str) -> (String, Key) {
    let (id, key) = link.split_once('#').unwrap().1.split_once('.').unwrap();
    (id.to_owned(), Key::parse(key).unwrap())
}

#[test]
fn sending_over_a_server() {
    let test = test(false);
    let large: Vec<u8> = (0..PART + 5).map(|i| (i % 251) as u8).collect();
    fs::write(test.folder.at("Photos/a.bin"), &large).unwrap();
    fs::write(test.folder.at("Photos/empty"), "").unwrap();
    fs::write(test.folder.at("Photos/z.txt"), "last").unwrap();
    test.is_away.store(true, Ordering::SeqCst);
    let wanted = Wanted {
        paths: vec![test.folder.0.join("Photos")],
        note: "Hi".into(),
        days: 2,
        uses: 1,
        ..Wanted::default()
    };
    let id = test.links.create(wanted).unwrap();
    // It waits until the server is there.
    let view = wait(&test.links, &id, |v| !v.waits.is_empty());
    assert_eq!(view.link, None);
    test.is_away.store(false, Ordering::SeqCst);
    let view = wait(&test.links, &id, |v| v.phase == Phase::Ready);
    assert!(!view.is_near);
    let (drop, key) = parse(&view.link.unwrap());
    let ticket = test.store.take(&drop, now()).unwrap();
    let part = |n| {
        key.open(&drop, n, &test.store.get(&drop, n, &ticket, now()).unwrap())
            .unwrap()
    };
    let list: List = serde_json::from_slice(&part(0)).unwrap();
    assert_eq!((list.files.len(), &*list.note), (3, "Hi"));
    let mut got = part(1);
    got.extend(part(2));
    assert!(got == large);
    assert_eq!(part(list.files[2].first), b"last");
    test.links.stop(&id);
    let begin = Instant::now();
    while test.store.get(&drop, 0, &ticket, now()).is_ok() {
        assert!(begin.elapsed() < Duration::from_secs(20));
        thread::sleep(Duration::from_millis(5));
    }
    assert!(test.links.views().is_empty());
}

#[test]
fn asking_for_files() {
    let test = test(false);
    let wanted = Wanted {
        ask: true,
        days: 1,
        uses: 5,
        ..Wanted::default()
    };
    let id = test.links.create(wanted).unwrap();
    let view = wait(&test.links, &id, |v| v.phase == Phase::Ready);
    let (drop, key) = parse(&view.link.unwrap());
    let give = |path: &str, text: &[u8]| {
        let (own, its_key) = test.store.begin(&drop, now()).unwrap();
        let mut list = List {
            from: "Ben\n".into(),
            files: vec![File {
                path: vec![path.into()],
                size: text.len() as u64,
                first: 0,
            }],
            ..List::default()
        };
        let parts = list.number().unwrap();
        let text = [serde_json::to_vec(&list).unwrap(), text.to_vec()];
        for n in 0..parts {
            let sealed = key.seal(&own, n, &text[n as usize]);
            test.store.put(&own, n, &its_key, &sealed, now()).unwrap();
        }
        test.store.end(&own, parts, &its_key, now()).unwrap();
        own
    };
    // One that wants to get out of the folder is dropped, and the others still arrive.
    let bad = give("../x", b"bad");
    let good = give("a.txt", b"good");
    // It would only look again after a while.
    let link = lock(&test.links.all)[&id].clone();
    let collected = test.links.collect(&link);
    assert!(collected.is_ok());
    let view = wait(&test.links, &id, |v| v.got.len() == 2);
    let of = |id: &str| view.got.iter().find(|g| g.id == id).unwrap().clone();
    assert!(of(&bad).paths.is_empty());
    assert_eq!((&*of(&good).from, of(&good).paths.len()), ("Ben", 1));
    assert_eq!(fs::read(test.folder.0.join("got/a.txt")).unwrap(), b"good");
    assert!(!test.folder.0.join("x").exists());
    assert_eq!(fs::read_dir(test.folder.0.join("got")).unwrap().count(), 1);
}

#[test]
fn in_the_same_network() {
    let test = test(true);
    fs::write(test.folder.at("a.txt"), "hello").unwrap();
    let wanted = Wanted {
        paths: vec![test.folder.0.join("a.txt")],
        days: 1,
        uses: 3,
        ..Wanted::default()
    };
    let id = test.links.create(wanted).unwrap();
    let view = wait(&test.links, &id, |v| v.phase == Phase::Ready);
    assert!(view.is_near);
    let port = lock(&test.links.listening).as_ref().unwrap().port;
    let ask = |line: &str| {
        let stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        http::request(
            stream,
            line,
            "a",
            "text/plain",
            (0, &mut io::empty()),
            1 << 20,
        )
        .unwrap()
    };
    assert_eq!(ask("GET /drop").0, 200);
    assert_eq!(ask("GET /etc/passwd").0, 404);
    let drop = lock(&lock(&test.links.all)[&id].state)
        .saved
        .place
        .clone()
        .unwrap()
        .drop;
    assert_eq!(ask(&format!("GET /drop/part?id={drop}&n=0")).0, 404);
    assert_eq!(ask(&format!("GET /drop/about?id={drop}")).0, 200);
    let ticket = test.links.own.take(&drop, now()).unwrap();
    test.links.own.get(&drop, 1, &ticket, now()).unwrap();
    // Nobody gets half of one and half of another file.
    fs::write(test.folder.at("a.txt"), "other").unwrap();
    let changed = test.links.own.get(&drop, 1, &ticket, now());
    assert_eq!(changed, Err(Refusal::Changed));
}

#[test]
fn addresses_of_servers() {
    assert!(is_page("https://devices.example.org/drop"));
    for wrong in [
        "http://a.org/drop",
        "https://a.org/drop?x",
        "https:///drop",
        "https://a@b.org/drop",
    ] {
        assert!(!is_page(wrong), "{wrong}");
    }
}
