use byo_kit::out::val;

use super::{World, short};

fn say(world: &mut World, device: &str, text: &str) {
    world.say(device, text);
    world.run(500);
}

fn summaries(world: &World, device: &str) -> Vec<String> {
    let shown = world.devices[device].shown("notification").into_iter();
    // The question about settings is one, too.
    let shown = shown.filter(|(_, o)| o.has("from-device"));
    let mut all: Vec<String> = shown.map(|(_, o)| o.text("summary").to_owned()).collect();
    all.sort();
    all
}

fn first(world: &World, device: &str) -> String {
    let shown = world.devices[device].shown("notification").into_iter();
    let mut shown = shown.filter(|(_, o)| o.has("from-device"));
    short(&shown.next().expect("there is one").0).to_owned()
}

fn settled() -> World {
    let ids = ["a", "b", "c"];
    let mut world = World::new(&ids);
    for id in ids {
        world.choose(id, "notifications", "true");
        for other in ids.iter().filter(|o| **o != id) {
            world.allow(id, other, true);
        }
    }
    world.run(10_000);
    world
}

#[test]
fn shown_once_and_dismissed_everywhere() {
    let mut world = settled();
    let text = "+notification mail:1 app=Mail summary=Hi { +action mail:reply label=Reply }";
    say(&mut world, "a", text);
    for device in ["b", "c"] {
        assert_eq!(summaries(&world, device), ["Hi"]);
        // The question about settings has some, too.
        let id = format!("together:{}", first(&world, device));
        let mut actions = world.devices[device].shown("action");
        actions.retain(|(_, a)| a.parent.as_ref() == Some(&id));
        assert_eq!(actions.len(), 1);
    }
    // Not back to where it is from
    assert!(summaries(&world, "a").is_empty());
    let id = first(&world, "b");
    world.event("b", "activate", &format!("{id}-0"), &[]);
    world.event("b", "activate", &format!("{id}-0"), &[]);
    world.run(500);
    assert_eq!(world.devices["a"].events, ["activate mail:reply"]);
    world.event("b", "close", &id, &[val("reason", "dismissed")]);
    world.run(500);
    assert_eq!(world.devices["a"].events.last().unwrap(), "close mail:1");
    say(&mut world, "a", "-notification mail:1");
    assert!(summaries(&world, "c").is_empty());
}

#[test]
fn dismissed_while_the_other_one_is_away() {
    let mut world = settled();
    say(&mut world, "a", "+notification mail:1 app=Mail summary=Hi");
    world.set_online("a", false);
    world.run(1000);
    let id = first(&world, "b");
    world.event("b", "close", &id, &[val("reason", "dismissed")]);
    world.run(1000);
    assert!(summaries(&world, "b").is_empty());
    world.restart("b");
    world.set_online("a", true);
    world.run(10_000);
    assert_eq!(world.devices["a"].events, ["close mail:1"]);
    assert!(summaries(&world, "b").is_empty());
}

#[test]
fn the_same_thing_is_shown_by_one() {
    let mut world = settled();
    say(
        &mut world,
        "a",
        "+notification mail:1 app=Mail summary=Hi same=mail-77",
    );
    say(
        &mut world,
        "b",
        "+notification mail:9 app=Mail summary=Hi same=mail-77",
    );
    assert_eq!(summaries(&world, "c").len(), 1);
    assert!(summaries(&world, "a").is_empty() && summaries(&world, "b").is_empty());
}

#[test]
fn nobody_reads_along() {
    let mut world = settled();
    say(&mut world, "b", "+lock lock:lock");
    let text = "+notification chat:1 app=Chat summary=Ana body=\"See you at 5\" category=im.received sensitive";
    say(&mut world, "a", text);
    assert_eq!(summaries(&world, "b"), ["Chat"]);
    assert_eq!(summaries(&world, "c"), ["Ana"]);
    say(&mut world, "b", "-lock lock:lock");
    assert_eq!(summaries(&world, "b"), ["Ana"]);
    say(
        &mut world,
        "a",
        "+notification chat:2 app=Chat summary=Never secret",
    );
    assert_eq!(summaries(&world, "b"), ["Ana"]);
}

#[test]
fn apps_can_be_left_out() {
    let mut world = settled();
    world.choose("b", "notifications-off", "chat\nnews");
    say(&mut world, "a", "+notification chat:1 app=Chat summary=One");
    say(&mut world, "a", "+notification mail:1 app=Mail summary=Two");
    assert_eq!(summaries(&world, "b"), ["Two"]);
    assert_eq!(summaries(&world, "c"), ["One", "Two"]);
}

#[test]
fn they_stay_until_someone_turns_it_on() {
    let mut world = settled();
    say(&mut world, "a", "+notification mail:1 app=Mail summary=One");
    say(&mut world, "b", "+notification mail:1 app=Mail summary=Two");
    // The switch of a is about what a has, and nothing else.
    world.choose("a", "notifications", "false");
    world.run(500);
    assert!(summaries(&world, "b").is_empty());
    assert_eq!(summaries(&world, "a"), ["Two"]);
    assert_eq!(summaries(&world, "c"), ["Two"]);
    world.choose("a", "notifications", "true");
    world.run(500);
    assert_eq!(summaries(&world, "b"), ["One"]);
    let shown = world.devices["b"].shown("notification");
    assert!(
        shown
            .iter()
            .any(|(_, o)| o.text("summary") == "One" && o.has("quiet"))
    );
    // It isn't allowed any more.
    world.allow("a", "b", false);
    world.run(500);
    assert!(summaries(&world, "b").is_empty());
    assert_eq!(summaries(&world, "c"), ["One", "Two"]);
}

#[test]
fn quiet_where_nobody_is() {
    let mut world = settled();
    world.device("b").service.presence.set_idle(true);
    world.run(31_000);
    say(&mut world, "a", "+notification mail:1 app=Mail summary=Hi");
    let is_quiet = |world: &World, device: &str| {
        let shown = world.devices[device].shown("notification");
        let mut shown = shown.iter().filter(|(_, o)| o.has("from-device"));
        shown.next().expect("there is one").1.has("quiet")
    };
    assert!(is_quiet(&world, "b") && !is_quiet(&world, "c"));
}

#[test]
fn random_histories_end_the_same() {
    for seed in 1..40 {
        let mut world = settled();
        world.is_random = true;
        world.dice.0 = seed;
        let ids = ["a", "b", "c"];
        for _ in 0..30 {
            let device = ids[world.dice.roll(3) as usize];
            let n = world.dice.roll(4);
            match world.dice.roll(5) {
                0 | 1 => {
                    let text = world.dice.roll(100);
                    world.say(
                        device,
                        &format!("+notification mail:{n} app=Mail summary={device}{n}-{text}"),
                    );
                }
                2 => world.say(device, &format!("-notification mail:{n}")),
                3 => {
                    let other = ids[world.dice.roll(3) as usize];
                    if other != device {
                        world.cut(device, other);
                    }
                }
                _ => {
                    let time = world.dice.roll(3000);
                    world.run(time);
                }
            }
            for _ in 0..world.dice.roll(10) {
                world.step();
            }
        }
        world.run(60_000);
        for device in ids {
            let others = world.devices.iter().filter(|(id, _)| *id != device);
            let mut expected: Vec<String> = others
                .flat_map(|(_, d)| d.all.of("notification"))
                .filter(|(id, _)| id.starts_with("mail:"))
                .map(|(_, o)| o.text("summary").to_owned())
                .collect();
            expected.sort();
            assert_eq!(
                summaries(&world, device),
                expected,
                "seed {seed}, device {device}"
            );
        }
    }
}
