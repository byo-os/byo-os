use std::sync::{Arc, Mutex};

use byo::parser::parse;
use byo_kit::out::test_out;
use byo_kit::web::Reply;

use super::*;
use crate::commons::EXAMPLE;
use crate::museums::examples::{MET, MET_LIST};

/// Keeps what would be asked.
#[derive(Clone, Default)]
struct Nobody(Arc<Mutex<Vec<Question>>>);

impl Web for Nobody {
    fn ask(&mut self, question: Question) {
        self.0.lock().unwrap().push(question);
    }
}

struct Test {
    wallpapers: Wallpapers<Nobody>,
    asked: Nobody,
    take: Box<dyn Fn() -> String>,
    folder: PathBuf,
    now: Timestamp,
}

const SCREEN: &str = "+screen c:dp-1 x=0 y=0 width=1920 height=1080 scale=1 main
    +appearance s:look color-scheme=light";

impl Test {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("byo-walls-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let (out, take) = test_out();
        let asked = Nobody::default();
        let (path, cache) = (folder.join("state.json"), folder.join("cache"));
        let pictures = folder.join("Pictures");
        let mut wallpapers = Wallpapers::new(out, asked.clone(), path, cache, pictures);
        wallpapers.chance = |_| 0;
        wallpapers.zone = TimeZone::UTC;
        wallpapers.start();
        Self {
            wallpapers,
            asked,
            take: Box::new(take),
            folder,
            now: "2026-12-27T10:00:00Z".parse().unwrap(),
        }
    }

    /// With what `byo-settings` says at first, and the settings that are given
    fn with(name: &str, settings: &str) -> Self {
        let mut t = Self::new(name);
        t.send(SCREEN);
        t.settings(settings);
        t
    }

    fn settings(&mut self, chosen: &str) -> String {
        let mut all = "!change 0 own value='' unset".to_owned();
        for (key, default) in SETTINGS {
            let mut words = chosen.split_whitespace().filter_map(|w| w.split_once('='));
            let value = words.find(|(k, _)| *k == key).map_or(default, |(_, v)| v);
            all += &format!(" !change 0 set-{key} value='{value}'");
        }
        self.send(&all)
    }

    fn send(&mut self, text: &str) -> String {
        for command in parse(text).unwrap() {
            self.wallpapers.command(command, self.now);
        }
        (self.take)()
    }

    fn questions(&self) -> Vec<Question> {
        std::mem::take(&mut *self.asked.0.lock().unwrap())
    }

    /// The only one that was asked since the last time
    #[track_caller]
    fn question(&self) -> Question {
        let mut all = self.questions();
        assert_eq!(all.len(), 1, "{all:?}");
        all.remove(0)
    }

    fn answer(&mut self, question: &Question, status: u16, headers: &[(&str, &str)], body: &str) {
        let answer = Answer {
            number: question.number,
            reply: Some(Reply::of(status, headers, body.as_bytes())),
            checked: None,
        };
        self.wallpapers.answer(answer, self.now);
    }

    /// The file that was asked for is here.
    fn picture(&mut self, question: &Question, light: u8) -> String {
        let file = question.file.clone().unwrap().with_extension("jpg");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "x").unwrap();
        let answer = Answer {
            number: question.number,
            reply: Some(Reply::of(200, &[], b"")),
            checked: Some(Checked {
                file,
                width: 3840,
                height: 2560,
                light,
            }),
        };
        self.wallpapers.answer(answer, self.now);
        (self.take)()
    }

    fn later(&mut self, seconds: i64) -> String {
        self.now = Timestamp::from_second(self.now.as_second() + seconds).unwrap();
        self.wallpapers.tick(self.now);
        (self.take)()
    }
}

impl Drop for Test {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// A list with pictures of these numbers, without more of them
fn list_of(ids: &[u32]) -> String {
    let start = EXAMPLE.find("{\"pageid\": 101").unwrap();
    let end = EXAMPLE.find(",\n  {\"pageid\": 102").unwrap();
    let one = &EXAMPLE[start..end];
    let all = ids.iter().map(|id| one.replace("101", &id.to_string()));
    let all: Vec<_> = all.collect();
    format!("{{\"query\": {{\"pages\": [{}]}}}}", all.join(","))
}

#[test]
fn nothing_is_asked_before_someone_wants_it() {
    let mut t = Test::with("off", "");
    let out = t.later(DAY);
    assert!(!out.contains("+wallpaper "), "{out}");
    assert!(t.questions().is_empty());
    let out = t.send("?next 0 wallpapers:all");
    assert!(out.contains(".next 0 error="), "{out}");
    assert!(t.questions().is_empty());
}

#[test]
fn a_picture_every_day() {
    let mut t = Test::with("day", "");
    let out = t.send("!change 1 set-topic value=landscapes !change 1 set-source value=commons");
    assert!(
        out.contains("+wallpapers all state=loading sources="),
        "{out}"
    );
    assert!(out.contains("source=commons label=\"Wikimedia Commons\" host=commons.wikimedia.org"));
    let list = t.question();
    assert!(list.url.contains("&gsroffset=0&") && list.file.is_none());
    t.answer(&list, 200, &[], &list_of(&[201, 202]));
    let image = t.question();
    assert!(image.url.starts_with("https://upload.wikimedia.org/"));
    let out = t.picture(&image, 100);
    assert!(out.contains("+wallpaper now path="), "{out}");
    for part in [
        " fit=cover picture=commons-201 ",
        "by=Ana ",
        "license=\"CC BY-SA 4.0\"",
        "source=\"Wikimedia Commons\"",
        "+wallpapers all state=ok",
    ] {
        assert!(out.contains(part), "no {part} in {out}");
    }
    // Later on the same day
    t.later(6 * HOUR);
    assert!(t.questions().is_empty());
    // The list is still good, and has another one.
    t.later(12 * HOUR);
    let image = t.question();
    assert_eq!(
        image.file.as_ref().unwrap(),
        &t.folder.join("cache/commons-202")
    );
    assert!(t.picture(&image, 100).contains("picture=commons-202"));

    // After a restart, it is still there.
    let (out, take) = test_out();
    let (path, cache) = (t.folder.join("state.json"), t.folder.join("cache"));
    let mut again = Wallpapers::new(out, t.asked.clone(), path, cache, PathBuf::new());
    again.zone = TimeZone::UTC;
    again.chance = |_| 0;
    std::mem::swap(&mut again, &mut t.wallpapers);
    t.take = Box::new(take);
    t.send(SCREEN);
    let out = t.settings("source=commons topic=landscapes");
    assert!(out.contains("picture=commons-202"), "{out}");
    assert!(t.questions().is_empty());

    // Off means that all of it goes.
    let out = t.send("!change 1 set-source value=off");
    assert!(out.contains("-wallpaper now") && out.contains("+wallpapers all state=off"));
    assert!(!t.folder.join("cache/commons-202.jpg").exists());
}

#[test]
fn asking_for_another_one() {
    let mut t = Test::with("next", "source=commons topic=birds change=manual");
    let list = t.question();
    t.answer(&list, 200, &[], &list_of(&[1, 2, 3]));
    let image = t.question();
    t.picture(&image, 100);
    t.later(30 * DAY / 4);
    assert!(t.questions().is_empty());
    let out = t.send("?next 5 wallpapers:all");
    assert!(!out.contains(".next"), "{out}");
    let image = t.question();
    let out = t.picture(&image, 100);
    assert!(out.contains(".next 5"), "{out}");
    assert!(out.contains("picture=commons-2"), "{out}");
    // This one won't come again.
    t.send("?hide 6 wallpapers:all picture=commons-2");
    let image = t.question();
    let out = t.picture(&image, 100);
    assert!(
        out.contains(".hide 6") && out.contains("picture=commons-3"),
        "{out}"
    );
    let out = t.send("?hide 7 wallpapers:all picture=commons-2 ?keep 8 wallpapers:all picture=x");
    assert!(
        out.contains(".hide 7 error=") && out.contains(".keep 8 error="),
        "{out}"
    );
    // All were shown, so it begins again, without that one.
    t.send("?next 9 wallpapers:all");
    let list = t.question();
    t.answer(&list, 200, &[], &list_of(&[1, 2, 3]));
    assert!(t.question().file.unwrap().ends_with("commons-1"));
}

#[test]
fn a_server_that_is_busy_is_left_alone() {
    let mut t = Test::with("busy", "source=commons topic=birds");
    let list = t.question();
    t.answer(&list, 429, &[("retry-after", "3600")], "");
    let out = (t.take)();
    assert!(
        out.contains("state=trouble") && out.contains("is busy"),
        "{out}"
    );
    t.later(30 * MINUTE);
    // Also if someone wants it
    let out = t.send("?next 0 wallpapers:all");
    assert!(
        out.contains(".next 0 error=\"Wikimedia Commons is busy"),
        "{out}"
    );
    assert!(t.questions().is_empty());
    t.later(31 * MINUTE);
    let list = t.question();
    // Too much to do there, which it says in its own way
    let lag = r#"{"error":{"code":"maxlag"}}"#;
    t.answer(&list, 200, &[("retry-after", "5")], lag);
    t.later(4);
    assert!(t.questions().is_empty());
    t.later(HOUR);
    assert_eq!(t.questions().len(), 1);
}

#[test]
fn without_a_network() {
    let mut t = Test::with("offline", "source=artic");
    let question = t.question();
    assert!(
        question
            .header
            .unwrap()
            .starts_with("AIC-User-Agent: byo-wallpapers/")
    );
    let answer = Answer {
        number: question.number,
        reply: None,
        checked: None,
    };
    t.wallpapers.answer(answer, t.now);
    let out = (t.take)();
    assert!(
        out.contains("trouble=\"Art Institute of Chicago can’t be reached\""),
        "{out}"
    );
    t.later(MINUTE);
    assert!(t.questions().is_empty());
    // Someone knows that it is back.
    t.send("?next 0 wallpapers:all");
    assert_eq!(t.questions().len(), 1);
}

#[test]
fn not_on_battery_or_while_it_costs() {
    let mut t = Test::new("battery");
    t.send(SCREEN);
    t.send("+battery h:bat state=discharging level=50");
    t.settings("source=commons topic=birds");
    assert!(t.questions().is_empty());
    t.send("@battery h:bat state=charging +network h:n state=connected metered");
    t.later(1);
    assert!(t.questions().is_empty());
    t.send("@network h:n ~metered +lock l:lock");
    t.later(1);
    assert!(t.questions().is_empty());
    t.send("-lock l:lock");
    t.later(1);
    assert_eq!(t.questions().len(), 1);
}

#[test]
fn paintings_that_have_to_be_asked_for_one_by_one() {
    let mut t = Test::with("met", "source=met");
    let list = t.question();
    t.answer(&list, 200, &[], MET_LIST);
    let first = t.question();
    assert!(first.url.ends_with("/objects/438638"), "{}", first.url);
    t.answer(&first, 404, &[], r#"{"message":"Not Found"}"#);
    let second = t.question();
    t.answer(
        &second,
        200,
        &[],
        &MET.replace("\"isPublicDomain\":true", "\"isPublicDomain\":false"),
    );
    let third = t.question();
    assert!(third.url.ends_with("/objects/436535"), "{}", third.url);
    t.answer(&third, 200, &[], MET);
    let image = t.question();
    assert!(image.url.ends_with("/DP-42549-001.jpg"), "{}", image.url);
    let out = t.picture(&image, 100);
    assert!(out.contains("fit=frame") && out.contains("title=\"Wheat Field with Cypresses\""));
}

#[test]
fn files_that_are_no_pictures() {
    let mut t = Test::with("broken", "source=commons topic=birds");
    let list = t.question();
    t.answer(&list, 200, &[], &list_of(&[1, 2, 3, 4]));
    for _ in 0..FAILURES {
        let image = t.question();
        t.answer(&image, 200, &[], "");
    }
    // It doesn't go on forever.
    assert!(t.questions().is_empty());
    assert!((t.take)().contains("sent an invalid response"));
}

#[test]
fn dark_ones_for_dark_mode() {
    let mut t = Test::with("dark", "source=commons topic=birds dark=true");
    let list = t.question();
    t.answer(&list, 200, &[], &list_of(&[1, 2, 3, 4, 5]));
    let image = t.question();
    assert!(t.picture(&image, 200).contains("picture=commons-1"));
    // What was there stays until there is a dark one.
    let out = t.send("@appearance s:look color-scheme=dark");
    assert!(!out.contains("-wallpaper"), "{out}");
    let image = t.question();
    assert!(!t.picture(&image, 190).contains("picture=commons-2"));
    let image = t.question();
    assert!(t.picture(&image, 40).contains("picture=commons-3"));
    let out = t.send("@appearance s:look color-scheme=light");
    assert!(out.contains("picture=commons-1"), "{out}");
    let out = t.send("@appearance s:look color-scheme=dark");
    assert!(out.contains("picture=commons-3"), "{out}");
    assert!(t.questions().is_empty());
    // If none is dark, the darkest one has to do.
    t.send("?next 0 wallpapers:all");
    for light in [150, 120] {
        let image = t.question();
        t.picture(&image, light);
    }
    let list = t.question();
    t.answer(&list, 500, &[], "");
    assert!((t.take)().contains("picture=commons-5"));
}

#[test]
fn another_one_on_each_screen() {
    let mut t = Test::with("screens", "source=commons topic=birds per-screen=true");
    let list = t.question();
    t.answer(&list, 200, &[], &list_of(&[1, 2, 3]));
    let image = t.question();
    let out = t.picture(&image, 100);
    assert!(
        out.contains("+wallpaper now-dp-1 ") && out.contains("screen=c:dp-1"),
        "{out}"
    );
    t.send("+screen c:dp-2 x=1920 y=0 width=1920 height=1080 scale=1");
    let image = t.question();
    let out = t.picture(&image, 100);
    assert!(
        out.contains("+wallpaper now-dp-2 ") && out.contains("commons-2"),
        "{out}"
    );
    t.send("?next 0 wallpapers:all screen=c:dp-2");
    let image = t.question();
    let out = t.picture(&image, 100);
    assert!(
        out.contains("+wallpaper now-dp-2 ") && !out.contains("now-dp-1"),
        "{out}"
    );
}

#[test]
fn a_picture_of_ones_own() {
    let mut t = Test::with("own", "source=commons topic=birds");
    assert_eq!(t.questions().len(), 1);
    let out = t.send("!change 1 own value='/a.png'");
    assert!(out.contains(".set set-source value=off"), "{out}");
    assert!(out.contains("+wallpapers all state=off"), "{out}");
}

#[test]
fn waiting() {
    assert_eq!(after(Trouble::Busy(Some(3600)), 0), 3600);
    assert_eq!(after(Trouble::Busy(Some(1)), 0), 5);
    assert_eq!(after(Trouble::Busy(Some(i64::MAX)), 0), 7 * DAY);
    assert_eq!(after(Trouble::Offline, 0), 2 * MINUTE);
    assert_eq!(after(Trouble::Offline, 40), 2 * HOUR);
}

#[test]
fn someone_looks_at_pictures_and_chooses_one() {
    let mut t = Test::with("browse", "");
    assert!(t.questions().is_empty());
    let out = t.send("?browse 4 wallpapers:all source=commons topic=birds");
    assert!(out.contains(".browse 4"), "{out}");
    assert!(
        out.contains("browse-state=loading") && out.contains("browse-topic=birds"),
        "{out}"
    );
    // It is still off, so the wallpaper stays.
    assert!(out.contains("state=off"), "{out}");
    let asked = t.questions();
    assert!(asked.len() == 1 && asked[0].url.contains("birds") && !asked[0].is_small);

    let reply = Reply::of(200, &[], EXAMPLE.as_bytes());
    let give = |t: &mut Test, question: &Question, reply: Option<Reply>| {
        let checked = question.file.clone().filter(|_| reply.is_some());
        let checked = checked.map(|file| {
            let file = file.with_extension("jpg");
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, b"x").unwrap();
            Checked {
                file,
                width: 3840,
                height: 2560,
                light: 90,
            }
        });
        let answer = Answer {
            number: question.number,
            reply,
            checked,
        };
        t.wallpapers.answer(answer, t.now);
        (t.take)()
    };
    give(&mut t, &asked[0], Some(reply.clone()));
    let asked = t.questions();
    assert!(
        asked[0].is_small && asked[0].url.contains("/500px-"),
        "{asked:?}"
    );
    let out = give(&mut t, &asked[0], Some(Reply::of(200, &[], b"")));
    assert!(
        out.contains("+wallpaper-choice commons-101") && out.contains("by=Ana"),
        "{out}"
    );

    // The next part of the list is asked for by itself, until there are enough. That doesn't work.
    let asked = t.questions();
    assert!(asked[0].url.contains("gsroffset=50"), "{asked:?}");
    let out = give(&mut t, &asked[0], None);
    assert!(
        out.contains("browse-state=trouble") && out.contains("browse-more"),
        "{out}"
    );
    assert!(t.questions().is_empty());
    t.send("?browse 5 wallpapers:all more");
    assert!(t.questions()[0].url.contains("gsroffset=50"));

    let out = t.send("?choose 6 wallpapers:all picture=commons-9");
    assert!(out.contains(".choose 6 error"), "{out}");
    assert!(
        !t.send("?choose 7 wallpapers:all picture=commons-101")
            .contains(".choose")
    );
    let asked = t.questions();
    assert!(asked[0].url.contains("/3840px-"), "{asked:?}");
    let out = give(&mut t, &asked[0], Some(Reply::of(200, &[], b"")));
    assert!(out.contains(".choose 7") && !out.contains("error"), "{out}");
    assert!(out.contains(".set set-source value=commons"), "{out}");
    assert!(out.contains(".set set-change value=manual"), "{out}");
    assert!(
        out.contains("+wallpaper now") && out.contains("commons-101.jpg"),
        "{out}"
    );
    // `byo-settings` says so, too, and nothing else is downloaded.
    t.settings("source=commons topic=birds change=manual");
    t.now = "2027-12-27T10:00:00Z".parse().unwrap();
    t.wallpapers.tick(t.now);
    assert!(t.questions().is_empty());

    let out = t.send("?browse 8 wallpapers:all");
    assert!(out.contains("-wallpaper-choice commons-101"), "{out}");
    assert!(!out.contains("browse-source"), "{out}");
}

#[test]
fn our_own_selection() {
    use crate::collection::Collection;
    let mut seen = BTreeSet::new();
    for (topic, _) in Collection.topics() {
        let url = Collection.list(topic, "0", (1920, 1080));
        let pages = url.split_once("pageids=").unwrap().1;
        let pages = pages.split_once('&').unwrap().0;
        let all: Vec<_> = pages.split("%7C").collect();
        assert!(all.len() >= 6, "{topic}: {all:?}");
        assert!(
            all.iter().all(|n| n.parse::<u64>().is_ok()),
            "{topic}: {all:?}"
        );
        for page in all {
            assert!(seen.insert(page.to_owned()), "{page} twice");
        }
    }
    let part = Collection
        .read_list("quiet", "0", EXAMPLE.as_bytes())
        .unwrap();
    assert_eq!(part.entries[0].id, "collection-101");
    assert_eq!(
        part.entries[0].picture.as_ref().unwrap().id,
        "collection-101"
    );
}
