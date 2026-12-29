use byo_kit::out::val;

use super::{World, short};

#[test]
fn players_of_others_can_be_controlled() {
    let mut world = World::new(&["a", "b", "c"]);
    let text = "+media-player podcasts:p app=Podcasts title=News status=playing position=1000 can=\"pause seek\"";
    world.say("a", text);
    world.run(500);
    let (id, player) = world.devices["b"].shown("media-player").remove(0);
    assert_eq!(
        (player.text("title"), player.text("from-device")),
        ("News", "A")
    );
    world.event("b", "pause", short(&id), &[]);
    world.event("b", "seek", short(&id), &[val("position", "5000")]);
    world.event("b", "seek", short(&id), &[val("position", "-5")]);
    world.event("b", "delete-everything", short(&id), &[]);
    world.run(500);
    let events = &world.devices["a"].events;
    assert_eq!(events, &["pause podcasts:p", "seek podcasts:p 5000"]);
    // What b shows of a isn't shown by c again.
    assert_eq!(world.devices["c"].shown("media-player").len(), 1);
    assert!(world.devices["a"].shown("media-player").is_empty());

    world.say("a", "@media-player podcasts:p status=paused");
    world.run(500);
    let player = world.devices["b"].shown("media-player").remove(0).1;
    assert_eq!(player.text("status"), "paused");
    world.set_online("a", false);
    world.run(500);
    assert!(world.devices["b"].shown("media-player").is_empty());
}
