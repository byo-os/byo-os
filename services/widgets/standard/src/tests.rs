//! Each widget is drawn in all of its sizes, with what it would get, and must be something that the daemon takes.

use byo::tree::ObjectTree;
use byo_kit::out::val;
use byo_kit::widgets::{Answers, Ask, Config, Provider, Size};

/// 31 December 2026, 10:00 in UTC
const NOW: i64 = 1_798_711_200;

fn ask(kind: &str, size: Size, config: &str) -> Ask {
    let (columns, rows) = size.cells();
    let side = |n: usize| n as f64 * 74.0;
    Ask {
        kind: kind.into(),
        size,
        width: side(columns),
        height: side(rows),
        config: Config::read(config),
        now: NOW,
        ..Ask::default()
    }
}

fn icon(kind: &str) -> Ask {
    Ask {
        is_icon: true,
        width: 128.0,
        height: 128.0,
        ..ask(kind, Size::Small, "")
    }
}

fn tree(text: &str) -> ObjectTree {
    let commands = byo::parser::parse(text).expect(text);
    let mut tree = ObjectTree::new();
    tree.apply(&commands, str::to_owned, |_, _| ());
    tree
}

fn answer(text: &str) -> Answers {
    let commands = byo::parser::parse(&format!("+x x {text}")).expect(text);
    let Some(byo::Command::Upsert { props, .. }) = commands.into_iter().next() else {
        panic!("{text}");
    };
    vec![props]
}

/// What it draws, if the daemon takes it
fn drawn(provider: &mut impl Provider, ask: &Ask, tree: &ObjectTree, answers: &Answers) -> String {
    let text = provider.draw(ask, tree, answers).entries();
    if let Err(e) = byo_widgets::check(&text) {
        panic!("{} {:?}: {e}\n{text}", ask.kind, ask.size);
    }
    text
}

/// The same for all sizes, also with nothing to show
fn all_sizes(
    provider: &mut impl Provider,
    kinds: &[&str],
    tree: &ObjectTree,
    answers: &Answers,
) -> String {
    let mut all = String::new();
    for kind in kinds {
        for size in Size::ALL {
            all += &drawn(provider, &ask(kind, size, ""), tree, answers);
            drawn(
                provider,
                &ask(kind, size, ""),
                &ObjectTree::new(),
                &Vec::new(),
            );
        }
    }
    all
}

#[test]
fn clocks() {
    let kinds = ["analog", "digital", "world", "year", "countdown"];
    let all = all_sizes(&mut crate::clock::Clock, &kinds, &tree(""), &Vec::new());
    assert!(
        all.contains("period=43200") && all.contains("Tokyo"),
        "{all}"
    );
    let birthday = ask(
        "countdown",
        Size::Small,
        "date=2027-01-02\ntitle=Ana’s Birthday",
    );
    let all = drawn(&mut crate::clock::Clock, &birthday, &tree(""), &Vec::new());
    assert!(
        all.contains("Ana’s Birthday") && all.contains("is today"),
        "{all}"
    );
    // It doesn't end with the day itself.
    assert!(all.contains("day since"), "{all}");
    drawn(
        &mut crate::clock::Clock,
        &icon("icon"),
        &tree(""),
        &Vec::new(),
    );
}

#[test]
fn calendars() {
    let tree = tree(
        "+calendar calendar:work label=Work color=\"#ff0000\" +reminder-list calendar:home label=Home color=\"#00ff00\"",
    );
    let events = answer(
        "titles=\"Lunch\\nTrip\\nTalk\" places=\"Cafe\\n\\n\" calendars=\"work\\nwork\\nwork\" \
         starts=\"2026-12-31T12:00:00\\n2027-01-02\\n2026-12-31T08:00:00\" \
         ends=\"2026-12-31T13:00:00\\n2027-01-05\\n2026-12-31T09:00:00\"",
    );
    let mut calendar = crate::calendar::Calendar;
    let all = all_sizes(&mut calendar, &["next", "month"], &tree, &events);
    assert!(
        all.contains("Lunch") && all.contains("bg-[#ff0000]"),
        "{all}"
    );
    let next = drawn(&mut calendar, &ask("next", Size::Large, ""), &tree, &events);
    // Once lunch is over, only the trip is left.
    let last = next.split("+entry").last().unwrap();
    assert!(!last.contains("Lunch") && last.contains("Trip"), "{last}");

    let due = answer(
        "ids=\"a\\nb\" titles=\"Milk\\nBread\" dues=\"\\n2026-12-30\" lists=\"home\\nhome\" parents=\"\\n\" priorities=\"\\n\"",
    );
    let all = all_sizes(&mut calendar, &["reminders"], &tree, &due);
    assert!(
        all.contains("Overdue") && all.contains("action=complete"),
        "{all}"
    );
    assert!(all.find("Bread") < all.find("Milk"), "{all}");

    let day = drawn(&mut calendar, &icon("day-icon"), &tree, &Vec::new());
    assert!(
        day.contains("content=31") && day.contains("content=1 "),
        "{day}"
    );
    // The set has these, and only the month is written on them.
    assert!(
        day.contains("calendar:31+DEC") && day.contains("calendar:1+JAN"),
        "{day}"
    );
}

#[test]
fn what_the_weather_is_like() {
    let props = "state=ok zone=UTC label=Oslo temperature=-4 icon=\"sf:cloud.snow.fill\" text=Snow \
                 hours=\"2026-12-31T11:00\\n2026-12-31T12:00\" hour-temperatures=\"-3\\n-2\" \
                 hour-icons=\"sf:cloud.fill\\nsf:sun.max.fill\" hour-texts=\"Cloudy\\nClear\" \
                 days=\"2026-12-31\\n2027-01-01\" day-lows=\"-9\\n-7\" day-highs=\"-2\\n1\" \
                 day-icons=\"sf:cloud.fill\\nsf:sun.max.fill\" sunrises=\"2026-12-31T09:20\\n2027-01-01T09:20\" \
                 sunsets=\"2026-12-31T15:20\\n2027-01-01T15:20\"";
    let mut forecast = crate::weather::Forecast::default();
    let all = all_sizes(
        &mut forecast,
        &["weather", "sun"],
        &tree(""),
        &answer(props),
    );
    assert!(
        all.contains("Oslo") && all.contains("Sunset") && all.contains("day-1-low"),
        "{all}"
    );
    // Each hour has its own, so nobody has to be asked before.
    assert!(all.contains(&format!("at={}", NOW + 2 * 3600)), "{all}");
    let icons = drawn(&mut forecast, &icon("icon"), &tree(""), &answer(props));
    assert!(
        icons.contains("name=sf:cloud.snow.fill") && icons.contains("background=\"#7f9cc4\""),
        "{icons}"
    );
    // Without a forecast, apps keep the icon that they have.
    let none = forecast.draw(&icon("icon"), &tree(""), &Vec::new());
    assert_eq!(none.entries(), "");
}

#[test]
fn what_is_in_the_computer() {
    let tree = tree(
        "+battery hardware:b level=42 state=discharging left=5400 \
         +bluetooth-device hardware:e name=Buds state=connected battery=80 looks=audio-headset \
         +audio-device hardware:o direction=output chosen volume=0.4 name=Speakers \
         +audio-device hardware:i direction=input chosen muted volume=1 name=Mic \
         +radio hardware:w kind=wifi on +network hardware:n name=Home kind=wifi state=connected strength=70 \
         +backlight hardware:l level=0.5 \
         +storage hardware:s name=System path=/ size=1000000 free=100000 system",
    );
    let batteries = all_sizes(
        &mut crate::hardware::Batteries,
        &["battery", "devices"],
        &tree,
        &Vec::new(),
    );
    assert!(
        batteries.contains("1:30 remaining") && batteries.contains("Buds"),
        "{batteries}"
    );
    let mut controls = crate::controls::Controls::default();
    let all = all_sizes(
        &mut controls,
        &["switches", "sound", "network"],
        &tree,
        &Vec::new(),
    );
    assert!(all.contains("Home") && all.contains("value=0.40"), "{all}");
    let mut system = crate::system::System::default();
    let all = all_sizes(
        &mut system,
        &["processor", "memory", "network-speed", "storage"],
        &tree,
        &Vec::new(),
    );
    assert!(all.contains("free on System"), "{all}");
    drawn(&mut system, &icon("icon"), &tree, &Vec::new());
}

#[test]
fn what_is_going_on() {
    use crate::apps::{Backup, Capture, Clipboard, Media, Shortcuts, Tasks, Wallpaper};
    let tree = tree(
        "+media-player x:m title=\"A song\" artist=Ana status=playing duration=200000 position=50000 can=\"next previous\" \
         +task x:t title=Copying done=1 total=4 +application apps:byo-notes name=Notes \
         +backup-place backup:p name=Disk state=ready last=1798700000 \
         +wallpaper wallpapers:now path=/a.jpg picture=p title=Lake by=Ana",
    );
    let none = Vec::new();
    let media = all_sizes(&mut Media, &["player"], &tree, &none);
    assert!(media.contains(&format!("since={}", NOW - 50)), "{media}");
    assert!(all_sizes(&mut Tasks, &["tasks"], &tree, &none).contains("25%"));
    assert!(
        all_sizes(&mut Shortcuts, &["apps"], &tree, &none).contains("open=\"app:byo-notes\"")
            || all_sizes(&mut Shortcuts, &["apps"], &tree, &none).contains("open=app:byo-notes")
    );
    assert!(all_sizes(&mut Backup, &["backup"], &tree, &none).contains("Backed Up"));
    assert!(all_sizes(&mut Wallpaper, &["wallpaper"], &tree, &none).contains("Lake"));
    all_sizes(&mut Capture, &["capture"], &tree, &none);
    let copied = answer("ids=\"5\\n6\" kinds=\"text\\nlink\" titles=\"Hi\\nhttps://x.org\"");
    assert!(all_sizes(&mut Clipboard, &["clipboard"], &tree, &copied).contains("value=5"));
}

#[test]
fn people() {
    use crate::people::{Birthdays, Mail, Messages};
    let tree = tree(
        "+mail mail:all unread=3 +mail-account mail:a1 label=Work +messages messages:all unread=1 \
         +conversation messages:p-a title=Ana last=\"Lunch?\" unread=1 time=1798700000",
    );
    let mails = answer(
        "froms=\"Ben\" subjects=\"Plans\" snippets=\"Hi\" dates=\"1798700000\" marks=\"unread\"",
    );
    let all = all_sizes(&mut Mail, &["inbox"], &tree, &mails);
    assert!(all.contains("Plans") && all.contains("3 unread"), "{all}");
    assert!(all_sizes(&mut Messages, &["messages"], &tree, &Vec::new()).contains("Lunch?"));
    let birthdays = answer("names=\"Ana\" dates=\"2027-01-01\" ages=\"30\"");
    let all = all_sizes(&mut Birthdays, &["birthdays"], &tree, &birthdays);
    assert!(
        all.contains("Tomorrow · turns 30") && all.contains("Today · turns 30"),
        "{all}"
    );
}

#[test]
fn files() {
    let mut files = crate::files::Files::default();
    all_sizes(&mut files, &["files"], &tree(""), &Vec::new());
}

/// A widget can show the weather of a place that isn't in the app.
#[test]
fn the_weather_somewhere_else() {
    let (out, take) = byo_kit::out::test_out();
    let mut forecast = crate::weather::Forecast::default();
    forecast.start(&out);
    take();
    let mut config = Config::read("");
    forecast.set(&mut config, "place", &[val("value", "other")]);
    let props = [val("latitude", "59.91387"), val("longitude", "10.75225")];
    forecast.set(&mut config, "where", &props);
    let mut ask = Ask {
        id: "w-1".into(),
        is_visible: true,
        config,
        ..ask("weather", Size::Small, "")
    };
    let mut page = byo_kit::page::Page::new(());
    forecast.settings(&ask, &tree(""), &mut page);
    page.send(&out);
    let text = take();
    assert!(
        text.contains("+location-well where") && text.contains("latitude=59.91387"),
        "{text}"
    );

    forecast.questions(&ask, &tree(""));
    let text = take();
    assert!(
        text.contains("+weather-viewer viewer-w1 lat=59.91387"),
        "{text}"
    );
    assert!(text.contains("59.91, 10.75"), "without a name: {text}");
    forecast.questions(&ask, &tree(""));
    assert_eq!(take(), "");
    let gone = byo::parser::parse("!disappear 0 provider id=w-1").unwrap();
    forecast.hear(&gone[0], &out);
    assert!(take().contains("-weather-viewer viewer-w1"));
    // Nobody looks at it.
    ask.is_visible = false;
    forecast.questions(&ask, &tree(""));
    assert_eq!(take(), "");
}
