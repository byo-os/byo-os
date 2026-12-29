use byo_kit::out::val;
use byo_kit::props::get;

use super::{World, short};

/// Someone looks at a website on the first device, and all have the browser.
fn browsing(more: &str) -> World {
    let mut world = World::new(&["a", "b"]);
    for device in ["a", "b"] {
        let text = "+application apps:browser name=Browser app-id=byo-browser icon=app:byo-browser continues=\"byo.website\"";
        world.say(device, text);
    }
    world.say(
        "a",
        "+window-info windows:1 window=browser:w app-id=byo-browser active",
    );
    world.say("a", &format!("+activity browser:now window=w {more}"));
    world.run(500);
    world
}

fn activate(world: &mut World) {
    let id = world.devices["b"].shown("continue-item")[0].0.clone();
    world.event(
        "b",
        "activate",
        short(&id),
        &[val("seat", "compositor:seat")],
    );
    world.run(500);
}

#[test]
fn the_same_app_goes_on() {
    let more = "type=byo.website title=Secret url=\"https://byo.org/a\" state=\"{}\"";
    let mut world = browsing(more);
    let (_, item) = world.devices["b"].shown("continue-item").remove(0);
    assert_eq!(
        (item.text("app"), item.text("from-device")),
        ("Browser", "A")
    );
    // What it is about isn't known before someone goes on with it.
    let shared = world.devices["a"].shown("shared-activity").remove(0).1;
    assert!(
        !shared
            .props
            .iter()
            .any(|p| format!("{p:?}").contains("Secret"))
    );
    activate(&mut world);
    let (kind, target, props) = world.devices["b"].requests.last().unwrap();
    assert_eq!(
        (kind.as_str(), target.as_str()),
        ("continue", "apps:browser")
    );
    assert_eq!(get(props, "url"), Some("https://byo.org/a"));
    assert_eq!(get(props, "seat"), Some("compositor:seat"));
    assert!(world.devices["a"].shown("continue-item").is_empty());

    world.say("a", "-activity browser:now");
    world.run(500);
    assert!(world.devices["b"].shown("continue-item").is_empty());
}

#[test]
fn only_what_is_harmless_is_opened() {
    let mut world = browsing("url=\"https://byo.org/a\"");
    activate(&mut world);
    let (kind, target, _) = world.devices["b"].requests.last().unwrap();
    assert_eq!((kind.as_str(), target.as_str()), ("open", "apps:opener"));
    let world = browsing("url=\"file:///etc/passwd\"");
    assert!(world.devices["b"].shown("continue-item").is_empty());
}

#[test]
fn documents_need_a_connection_to_the_files() {
    let mut world = browsing("document=\"/home/ana/a b.txt\"");
    assert!(world.devices["b"].shown("continue-item").is_empty());
    world.say(
        "b",
        "+remote-computer remote:c-laptop computer=laptop device=a state=connected",
    );
    world.run(500);
    activate(&mut world);
    // The app there opens it, so that nobody changes a copy.
    let (kind, target, props) = world.devices["b"].requests.last().unwrap();
    assert_eq!(
        (kind.as_str(), target.as_str()),
        ("launch", "remote:c-laptop")
    );
    assert_eq!(get(props, "app"), Some("browser"));
    // `document` isn't the name of anything that is left out on the way.
    assert_eq!(
        get(props, "paths"),
        Some("remote://laptop/home/ana/a b.txt")
    );
}

#[test]
fn someone_hears_if_it_does_not_work() {
    let mut world = browsing("url=\"https://byo.org/a\"");
    let id = world.devices["b"].shown("continue-item")[0].0.clone();
    world.event("b", "activate", short(&id), &[]);
    world.step();
    world.cut("a", "b");
    world.run(20_000);
    let shown = world.devices["b"].shown("notification");
    let opened = world.devices["b"]
        .requests
        .iter()
        .any(|(kind, ..)| kind == "open");
    let is_told = shown.iter().any(|(_, o)| o.text("summary").contains("“A”"));
    assert!(opened || is_told);
}
