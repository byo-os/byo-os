use byo_kit::out::{base64, flag, val};
use byo_kit::props::get;

use super::{START, World, of};

/// Someone copies text with a program on a device.
fn copy(world: &mut World, device: &str, id: &str, text: &str) {
    let data = vec![val("type", "text/plain"), val("text", text)];
    world.device(device).data.insert(id.into(), data);
    world.say(
        device,
        &format!("+clipboard {id} types=\"text/plain\" seat=compositor:seat"),
    );
}

/// What one would paste there: the text of another device, if there is a clipboard of one
fn paste(world: &mut World, device: &str) -> Option<String> {
    let shown = world.devices[device].shown("clipboard");
    let id = shown.last()?.0.clone();
    let asked = world.ask(device, "paste", &id, &[val("type", "text/plain")]);
    world.run(200);
    let answer = &world.devices[device].answers[&asked];
    get(answer, "text").map(str::to_owned)
}

#[test]
fn text_goes_to_all_and_no_further() {
    let mut world = World::new(&["a", "b", "c"]);
    copy(&mut world, "a", "notes:c1", "hello");
    world.run(1000);
    for device in ["b", "c"] {
        assert_eq!(paste(&mut world, device).as_deref(), Some("hello"));
        // Nobody passes on what isn't theirs.
        assert!(world.devices[device].shown("shared-clipboard").is_empty());
        let shown = world.devices[device].shown("clipboard");
        assert!(shown[0].1.has("remote") && shown[0].1.text("from") == "A");
    }
    assert!(world.devices["a"].shown("clipboard").is_empty());
    // The data is only sent when someone wants it.
    let before = world.devices["a"].requests.len();
    copy(&mut world, "a", "notes:c2", "again");
    world.run(1000);
    let more = &world.devices["a"].requests[before..];
    assert!(!more.iter().any(|(kind, ..)| kind == "paste"));
}

#[test]
fn the_last_one_counts_whatever_the_clocks_say() {
    let mut world = World::new(&["a", "b"]);
    world.device("a").clock = -3_600_000 - START / 2;
    world.device("b").clock = 86_400_000;
    copy(&mut world, "b", "notes:c1", "first");
    world.run(2000);
    copy(&mut world, "a", "notes:c1", "second");
    world.run(2000);
    assert_eq!(paste(&mut world, "b").as_deref(), Some("second"));
    assert_eq!(paste(&mut world, "a"), None);
}

#[test]
fn it_expires() {
    let mut world = World::new(&["a", "b"]);
    copy(&mut world, "a", "notes:c1", "hello");
    world.run(1000);
    assert_eq!(world.devices["b"].shown("clipboard").len(), 1);
    world.run(125_000);
    assert!(world.devices["b"].shown("clipboard").is_empty());
    assert!(world.devices["a"].shown("shared-clipboard").is_empty());
}

#[test]
fn secrets_and_files_stay() {
    let mut world = World::new(&["a", "b"]);
    world.say("a", "+clipboard keyring:c types=\"text/plain\" secret");
    world.run(1000);
    world.say("a", "+clipboard files:c types=\"text/uri-list\"");
    world.run(1000);
    assert!(world.devices["b"].shown("clipboard").is_empty());
}

#[test]
fn large_data_goes_in_parts() {
    let mut world = World::new(&["a", "b"]);
    let data: Vec<u8> = (0..3_000_000_u32).map(|i| (i % 251) as u8).collect();
    let answer = vec![val("type", "image/png"), val("data", base64(&data))];
    world.device("a").data.insert("paint:c".into(), answer);
    world.say("a", "+clipboard paint:c types=\"image/png\"");
    world.run(1000);
    let id = world.devices["b"].shown("clipboard")[0].0.clone();
    let asked = world.ask("b", "paste", &id, &[val("type", "image/png")]);
    world.run(1000);
    let b = &world.devices["b"];
    assert!(of(&b.answers[&asked], "path").starts_with("/stash/"));
    assert_eq!(b.disk.stashes.last(), Some(&data));
}

#[test]
fn a_cut_answers_everyone() {
    // Whenever it is, whoever pastes gets an answer: all of it, or an error.
    for steps in 0..60 {
        let mut world = World::new(&["a", "b"]);
        let data = vec![7; 2_000_000];
        let answer = vec![val("type", "image/png"), val("data", base64(&data))];
        world.device("a").data.insert("paint:c".into(), answer);
        world.say("a", "+clipboard paint:c types=\"image/png\"");
        world.run(1000);
        let id = world.devices["b"].shown("clipboard")[0].0.clone();
        let wish = [val("type", "image/png"), flag("inline")];
        let asked = world.ask("b", "paste", &id, &wish);
        for _ in 0..steps {
            world.step();
        }
        world.cut("a", "b");
        world.run(15_000);
        let answer = &world.devices["b"].answers[&asked];
        let is_whole = get(answer, "data") == Some(&*base64(&data));
        assert!(is_whole || get(answer, "error").is_some(), "after {steps}");
    }
}

#[test]
fn text_is_handed_over_before_sleep() {
    let mut world = World::new(&["a", "b"]);
    copy(&mut world, "a", "notes:c1", "hello");
    world.run(1000);
    world
        .lane("a", "here".into())
        .push_back(super::Event::Input(super::Input::Sleep));
    world.run(3000);
    assert!(world.devices["a"].may_sleep);
    world.set_online("a", false);
    world.run(1000);
    if world.devices["b"].shown("clipboard").len() == 1 {
        assert_eq!(paste(&mut world, "b").as_deref(), Some("hello"));
    } else {
        panic!("it went away with the device");
    }
}

#[test]
fn random_copies_settle() {
    for seed in 1..40 {
        let mut world = World::new(&["a", "b", "c"]);
        world.is_random = true;
        world.dice.0 = seed;
        let ids = ["a", "b", "c"];
        for n in 0..8 {
            let device = ids[world.dice.roll(3) as usize];
            copy(&mut world, device, &format!("notes:c{n}"), &n.to_string());
            if world.dice.roll(3) == 0 {
                let other = ids[world.dice.roll(3) as usize];
                if other != device {
                    world.cut(device, other);
                }
            }
            // Longer than what counts as at once
            let time = 1200 + world.dice.roll(1000);
            world.run(time);
        }
        let last = "last";
        copy(&mut world, "b", "notes:last", last);
        world.run(8000);
        for device in ["a", "c"] {
            assert_eq!(
                paste(&mut world, device).as_deref(),
                Some(last),
                "seed {seed}"
            );
            assert!(world.devices[device].shown("shared-clipboard").is_empty());
        }
        assert!(world.devices["b"].shown("clipboard").is_empty());
    }
}
