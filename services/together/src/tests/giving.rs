use byo_kit::props::get;

use super::World;

/// The pages that were opened
fn opened(world: &World, device: &str) -> Vec<String> {
    let all = world.devices[device]
        .requests
        .iter()
        .filter(|(kind, _, _)| kind == "open");
    all.filter_map(|(_, _, props)| get(props, "url").map(str::to_owned))
        .collect()
}

fn turn(world: &mut World, value: &str) {
    world.choose("a", "notifications", value);
    world.run(500);
}

#[test]
fn whoever_turns_it_on_gets_to_the_device() {
    let mut world = World::new(&["a", "b"]);
    turn(&mut world, "false");
    assert!(opened(&world, "a").is_empty());
    turn(&mut world, "true");
    assert_eq!(opened(&world, "a"), ["byo-devices:b"]);
    // Nothing is missing any more.
    world.device("a").allowed = vec!["b".into()];
    turn(&mut world, "false");
    turn(&mut world, "true");
    assert_eq!(opened(&world, "a").len(), 1);
}

#[test]
fn nothing_opens_at_the_start() {
    let mut world = World::new(&["a", "b"]);
    turn(&mut world, "true");
    turn(&mut world, "true");
    assert!(opened(&world, "a").is_empty());
}

#[test]
fn several_devices_have_a_button_each() {
    let mut world = World::new(&["a", "b", "c"]);
    turn(&mut world, "false");
    turn(&mut world, "true");
    assert!(opened(&world, "a").is_empty());
    let labels = |world: &World| -> Vec<String> {
        let all = world.devices["a"].shown("action").into_iter();
        let all = all.filter(|(id, _)| id.starts_with("together:give-"));
        all.map(|(_, o)| o.text("label").to_owned()).collect()
    };
    assert_eq!(labels(&world), ["Open “B”", "Open “C”"]);
    world.event("a", "activate", "give-1", &[]);
    world.event("a", "activate", "give-7", &[]);
    world.run(500);
    assert_eq!(opened(&world, "a"), ["byo-devices:c"]);
    turn(&mut world, "false");
    assert!(labels(&world).is_empty());
}

#[test]
fn a_new_device_is_mentioned_once() {
    let mut world = World::new(&["a", "b"]);
    turn(&mut world, "false");
    turn(&mut world, "true");
    let is_asked = |world: &World| {
        let shown = world.devices["a"].shown("notification");
        shown.iter().any(|(id, _)| id == "together:give")
    };
    assert!(!is_asked(&world));
    let new = "+linked-device devices:c name=C kind=phone state=offline own";
    world.say("a", &format!("{new} unconfirmed"));
    world.run(500);
    assert!(!is_asked(&world));
    world.say("a", new);
    world.run(500);
    // Only a notification, as nobody expects a window now
    assert!(is_asked(&world));
    assert_eq!(opened(&world, "a"), ["byo-devices:b"]);
    world.event("a", "activate", "give-0", &[]);
    world.run(500);
    assert_eq!(opened(&world, "a"), ["byo-devices:b", "byo-devices:c"]);
    assert!(!is_asked(&world));
    world.restart("a");
    turn(&mut world, "true");
    world.run(60_000);
    assert!(!is_asked(&world));
    // One that may see them already isn't mentioned at all.
    world.device("a").allowed = vec!["d".into()];
    world.say(
        "a",
        "+linked-device devices:d name=D kind=phone state=offline own",
    );
    world.run(500);
    assert!(!is_asked(&world));
}
