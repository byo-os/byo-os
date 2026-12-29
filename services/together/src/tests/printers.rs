use byo_kit::out::{flag, val};
use byo_kit::props::{get, has};

use super::{World, short};

fn document(size: usize) -> Vec<u8> {
    let mut data = b"%PDF-1.7\n".to_vec();
    data.extend((0..size).map(|i| (i % 253) as u8));
    data
}

/// The first device has a printer, and the second one a document.
fn world(size: usize) -> World {
    let mut world = World::new(&["a", "b"]);
    world.say(
        "a",
        "+printer hardware:printer-Office name=Laser printer=Office state=ready",
    );
    world
        .device("b")
        .disk
        .files
        .insert("/tmp/a.pdf".into(), document(size));
    world.run(500);
    world
}

fn print(world: &mut World) -> u64 {
    let id = world.devices["b"].shown("shared-printer")[0].0.clone();
    let props = [
        val("printer", id),
        val("path", "/tmp/a.pdf"),
        val("title", "Letter"),
        val("copies", "2"),
        val("sides", "long"),
        val("paper", "A4"),
        flag("collated"),
    ];
    world.ask("b", "print", "together:together", &props)
}

#[test]
fn a_document_is_printed_there() {
    let mut world = world(2_000_000);
    let printer = world.devices["b"].shown("shared-printer").remove(0).1;
    assert_eq!(
        (printer.text("name"), printer.text("from-device")),
        ("Laser", "A")
    );
    let asked = print(&mut world);
    world.run(10_000);
    let (a, b) = (&world.devices["a"], &world.devices["b"]);
    assert!(has(&b.answers[&asked], "taken"));
    assert_eq!(
        a.disk.printed,
        [("Office".to_owned(), 2, document(2_000_000))]
    );
    assert!(b.shown("task").is_empty());
}

#[test]
fn it_is_printed_once_wherever_the_connection_is_cut() {
    for steps in 0..60 {
        let mut world = world(1_500_000);
        print(&mut world);
        for _ in 0..steps {
            world.step();
        }
        world.cut("a", "b");
        world.run(90_000);
        let printed = &world.devices["a"].disk.printed;
        assert_eq!(printed.len(), 1, "after {steps}");
        assert_eq!(printed[0].2, document(1_500_000), "after {steps}");
        assert!(world.devices["b"].shown("task").is_empty());
    }
}

#[test]
fn it_is_never_printed_twice_after_a_restart() {
    for steps in 0..80 {
        let mut world = world(1_500_000);
        print(&mut world);
        for _ in 0..steps {
            world.step();
        }
        world.restart("a");
        world.run(90_000);
        assert!(world.devices["a"].disk.printed.len() <= 1, "after {steps}");
    }
}

#[test]
fn it_waits_and_can_be_canceled() {
    let mut world = world(1_500_000);
    let id = world.devices["b"].shown("shared-printer")[0].0.clone();
    let props = [val("printer", id), val("path", "/tmp/a.pdf")];
    world.ask("b", "print", "together:together", &props);
    // Its file is open now, and nothing is sent yet.
    for _ in 0..3 {
        world.step();
    }
    world.set_online("a", false);
    world.run(1000);
    let (id, task) = world.devices["b"].shown("task").remove(0);
    assert_eq!(task.text("status"), "Waiting for “A”");
    assert!(world.devices["b"].shown("shared-printer").is_empty());
    world.event("b", "cancel", short(&id), &[]);
    world.set_online("a", true);
    world.run(60_000);
    assert!(world.devices["b"].shown("task").is_empty());
    assert!(world.devices["a"].disk.printed.is_empty());
}

#[test]
fn what_went_wrong_is_said() {
    let mut world = world(100);
    world.device("a").disk.cannot_print = true;
    print(&mut world);
    world.run(10_000);
    let task = world.devices["b"].shown("task").remove(0).1;
    assert_eq!(task.text("state"), "failed");
    assert_eq!(task.text("status"), "“A” couldn’t print it");

    let id = world.devices["b"].shown("shared-printer")[0].0.clone();
    for (path, copies) in [
        ("/tmp/none.pdf", "1"),
        ("/tmp/a.pdf", "100000"),
        ("a.pdf", "1"),
    ] {
        let props = [
            val("printer", id.as_str()),
            val("path", path),
            val("copies", copies),
        ];
        let asked = world.ask("b", "print", "together:together", &props);
        world.run(500);
        assert!(
            get(&world.devices["b"].answers[&asked], "error").is_some(),
            "{path}"
        );
    }
}

#[test]
fn printers_can_be_turned_off() {
    let mut world = world(100);
    world.choose("a", "printers", "false");
    world.run(500);
    assert!(world.devices["b"].shown("shared-printer").is_empty());
}
