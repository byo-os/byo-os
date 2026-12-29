use byo_kit::props::get;

use super::World;
use crate::themes::{Bundle, BundleFile};
use crate::values;

/// Someone chooses on the second device to use the settings of the first one.
fn joined(world: &mut World, device: &str, from: &str) {
    let is_done = |world: &mut World| world.device(device).service.settings.is_joined();
    let service = &mut world.device(device).service;
    assert!(service.settings.use_from(from, &mut service.cx));
    // As after an event, everything goes on at once.
    world.device(device).wake = 0;
    world.run(20_000);
    assert!(is_done(world), "{device} has joined");
}

fn files(world: &World, device: &str) -> values::Values {
    values::read(&world.text(device, "files")).expect("it is a file")
}

#[test]
fn nothing_happens_before_someone_has_chosen() {
    let mut world = World::new(&["a", "b"]);
    world.write("a", "files", "columns = 40\n");
    world.write("b", "files", "columns = 60\n");
    world.run(100_000);
    assert_eq!(world.text("b", "files"), "columns = 60\n");
    let shown = world.devices["b"].shown("notification");
    assert_eq!(shown.len(), 1);
    let labels = world.devices["b"].shown("action");
    let labels: Vec<&str> = labels.iter().map(|(_, a)| a.text("label")).collect();
    assert_eq!(
        labels,
        ["Use Settings from A", "Keep Settings of This Computer"]
    );
    assert_eq!(world.devices["a"].shown("notification").len(), 1);
    world.event("b", "activate", "join-keep", &[]);
    world.run(1000);
    // One answer is enough for both, also after a restart.
    world.restart("a");
    world.run(100_000);
    for device in ["a", "b"] {
        assert!(
            world.devices[device].shown("notification").is_empty(),
            "{device}"
        );
    }
    assert_eq!(world.text("a", "files"), "columns = 40\n");
    assert_eq!(world.text("b", "files"), "columns = 60\n");
}

#[test]
fn an_answer_is_only_for_those_that_were_there() {
    let mut world = World::new(&["a", "b", "c"]);
    world.say("a", "-linked-device devices:c");
    world.run(1000);
    world.event("a", "activate", "join-keep", &[]);
    world.run(1000);
    world.say(
        "a",
        "+linked-device devices:c name=C kind=laptop state=online own granted=settings",
    );
    world.run(10_000);
    assert!(world.devices["b"].shown("notification").is_empty());
    assert_eq!(world.devices["c"].shown("notification").len(), 1);
}

#[test]
fn a_button_is_enough() {
    let mut world = World::new(&["a", "b"]);
    world.write("a", "files", "# Mine\ncolumns = 40\n");
    world.write("b", "files", "# Yours\ncolumns = 60 # large\ninfo = true\n");
    world.run(1000);
    assert_eq!(world.devices["a"].shown("notification").len(), 1);
    world.event("b", "activate", "join-0", &[]);
    world.run(20_000);
    assert!(world.devices["a"].shown("notification").is_empty());
    // Comments are of the person who has written them, and what a doesn't have is gone.
    assert_eq!(world.text("b", "files"), "# Yours\ncolumns = 40 # large\n");
    assert_eq!(world.devices["b"].disk.backups, 1);
    assert_eq!(world.devices["a"].disk.backups, 0);
    // From now on, both count.
    world.write("b", "files", "columns = 50\n");
    world.run(5000);
    assert_eq!(world.text("a", "files"), "# Mine\ncolumns = 50\n");
    world.write("a", "files", "# Mine\n");
    world.run(5000);
    assert_eq!(world.text("b", "files"), "");
}

#[test]
fn nothing_is_changed_without_a_backup() {
    let mut world = World::new(&["a", "b"]);
    world.write("a", "files", "columns = 40\n");
    world.write("b", "files", "columns = 60\n");
    world.device("b").disk.cannot_back_up = true;
    world.run(1000);
    world.event("b", "activate", "join-0", &[]);
    world.run(20_000);
    assert_eq!(world.text("b", "files"), "columns = 60\n");
    assert!(!world.devices["b"].service.settings.is_joined());
}

#[test]
fn some_stay_on_their_device() {
    let mut world = World::new(&["a", "b"]);
    world.write("a", "display", "scale = 2\n");
    world.write("a", "together", "clipboard = false\n");
    joined(&mut world, "b", "a");
    assert_eq!(world.text("b", "display"), "");
    assert_eq!(world.text("b", "together"), "");
}

#[test]
fn both_can_choose_each_other() {
    let mut world = World::new(&["a", "b"]);
    world.write("a", "files", "columns = 40\n");
    world.write("b", "files", "columns = 60\n");
    world.run(1000);
    world.event("a", "activate", "join-0", &[]);
    world.event("b", "activate", "join-0", &[]);
    world.run(60_000);
    assert!(world.devices["a"].service.settings.is_joined());
    assert!(world.devices["b"].service.settings.is_joined());
    assert_eq!(world.text("a", "files"), world.text("b", "files"));
}

#[test]
fn a_clock_that_is_wrong_changes_nothing_for_others() {
    let mut world = World::new(&["a", "b", "c"]);
    world.write("a", "files", "columns = 40\n");
    joined(&mut world, "b", "a");
    joined(&mut world, "c", "a");
    world.device("c").clock = 365 * 86_400_000;
    world.write("c", "files", "columns = 99\n");
    world.run(5000);
    assert_eq!(world.text("a", "files"), "columns = 40\n");
    world.write("a", "files", "columns = 41\n");
    world.run(5000);
    assert_eq!(world.text("b", "files"), "columns = 41\n");
    let status = world.devices["a"].shown("shared-settings").remove(0).1;
    assert_eq!(
        status.text("problem"),
        "The clock of “C” is ahead of that of this computer"
    );
    // Someone corrects it. What was changed there counts from then on.
    world.device("c").clock = 0;
    world.run(700_000);
    for device in ["a", "b", "c"] {
        assert_eq!(world.text(device, "files"), "columns = 99\n", "{device}");
    }
}

#[test]
fn themes_come_before_they_are_chosen() {
    let mut world = World::new(&["a", "b"]);
    joined(&mut world, "b", "a");
    let picture = vec![9; 700_000];
    let name = format!("{}.png", blake3::hash(&picture).to_hex());
    let file = BundleFile {
        path: "button.png".into(),
        name: name.clone(),
        size: picture.len() as u64,
    };
    let bundle = Bundle {
        toml: "name = \"Mine\"\n".into(),
        files: vec![file],
    };
    let disk = &mut world.device("a").disk;
    disk.files
        .insert(format!("/themes/{name}"), picture.clone());
    disk.themes.insert("mine".into(), bundle.clone());
    world.write("a", "appearance", "theme = \"mine\"\n");
    for _ in 0..3000 {
        if !world.step() {
            world.run(100);
        }
        let b = &world.devices["b"];
        let is_chosen = world.text("b", "appearance").contains("mine");
        assert!(!is_chosen || b.disk.themes.get("mine") == Some(&bundle));
    }
    world.run(10_000);
    assert_eq!(world.text("b", "appearance"), "theme = \"mine\"\n");
    assert_eq!(
        world.devices["b"].disk.files[&format!("/files/{name}")],
        picture
    );
}

#[test]
fn a_program_that_insists_is_left_alone() {
    let mut world = World::new(&["a", "b"]);
    world.write("a", "files", "columns = 40\n");
    joined(&mut world, "b", "a");
    // Something on b always writes its own value, and someone on a another one.
    for n in 0..12 {
        world.write("a", "files", &format!("columns = {}\n", 50 + n % 2));
        world.run(500);
        world.write("b", "files", "columns = 40\n");
        world.run(500);
    }
    let shown = world.devices["b"].shown("notification");
    let is_told = |(_, o): &(String, crate::objects::Object)| o.text("body").contains("columns");
    assert!(shown.iter().any(is_told));
}

#[test]
fn random_histories_end_the_same() {
    for seed in 1..40 {
        let mut world = World::new(&["a", "b", "c"]);
        world.is_random = true;
        world.dice.0 = seed;
        world.write("a", "files", "columns = 1\n");
        joined(&mut world, "b", "a");
        joined(&mut world, "c", "b");
        let ids = ["a", "b", "c"];
        for n in 0..25 {
            let device = ids[world.dice.roll(3) as usize];
            let other = ids[world.dice.roll(3) as usize];
            match world.dice.roll(7) {
                0..=2 => {
                    // Each value only once, or it would look like something that insists on it.
                    let mut text = world.text(device, "files");
                    let key = ["columns", "info", "sort"][world.dice.roll(3) as usize];
                    let value = (world.dice.roll(4) > 0).then(|| (n + 10).into());
                    text = values::change(&text, &[(key.to_owned(), value)]).unwrap();
                    world.write(device, "files", &text);
                }
                3 if device != other => world.cut(device, other),
                4 => world.restart(device),
                5 => {
                    // Clocks that are a bit wrong
                    let clock = world.dice.roll(200_000) as i64 - 100_000;
                    world.device(device).clock = clock;
                }
                _ => {
                    let time = world.dice.roll(5000);
                    world.run(time);
                }
            }
            for _ in 0..world.dice.roll(20) {
                world.step();
            }
        }
        world.run(900_000);
        let a = files(&world, "a");
        assert_eq!(a, files(&world, "b"), "seed {seed}");
        assert_eq!(a, files(&world, "c"), "seed {seed}");
        for device in ids {
            let registers = world.devices[device].service.settings.registers();
            let first = world.devices["a"].service.settings.registers();
            let plain = |all: Vec<crate::registers::Register>| {
                all.into_iter()
                    .filter(|r| r.domain == "files")
                    .collect::<Vec<_>>()
            };
            assert_eq!(plain(registers), plain(first), "seed {seed}");
        }
    }
}

#[test]
fn nobody_gets_other_files() {
    let mut world = World::new(&["a", "b"]);
    joined(&mut world, "b", "a");
    let secret = b"secret".to_vec();
    let name = format!("{}.png", blake3::hash(&secret).to_hex());
    world
        .device("a")
        .disk
        .files
        .insert("/home/ana/x.png".into(), secret);
    let props = [byo::Prop::val("name", name), byo::Prop::val("at", "0")];
    let asked = world.ask("a", "part", "together:settings", &props);
    world.run(500);
    let answer = &world.devices["a"].answers[&asked];
    assert_eq!(get(answer, "error"), Some("unknown"));
}
