use byo::{Command, EventKind, Prop, emitter::Emitter, parser::parse, tree::PropValue};
use byo_runtime::{Changes, Frames, Runtime};

#[test]
fn arbitrary_chunks_recover_after_invalid_payload() {
    let stream =
        "log\x1b_B+text a content=\"café\"\x1b\\\x1b_B+view\x1b\\\x1b_B@text a content=ok\x1b\\";
    for split in 0..=stream.len() {
        let mut frames = Frames::default();
        let mut batches = vec![];
        let (a, b) = stream.as_bytes().split_at(split);
        for chunk in [a, b] {
            frames.feed(chunk, |batch| batches.push(batch));
        }
        assert_eq!(batches.len(), 3);
        assert_eq!(
            batches[0].as_ref().unwrap(),
            &parse("+text a content=\"café\"").unwrap()
        );
        assert!(batches[1].is_err());
        assert_eq!(
            batches[2].as_ref().unwrap(),
            &parse("@text a content=ok").unwrap()
        );
    }
}

#[test]
fn batches_coalesce_and_preserve_semantic_controls() {
    let mut host = Runtime::default();
    let initial = parse("+app-window w { +view body { +button ok label=Go disabled } }").unwrap();
    assert_eq!(host.apply(&initial).changed.len(), 3);
    assert_eq!(host.apply(&initial), Changes::default());
    let changed =
        host.apply(&parse("@button ok label=Wait ~disabled @button ok label=Done").unwrap());
    assert_eq!(changed.changed, ["ok"]);
    let button = host.tree().get(&"ok".into()).unwrap();
    assert_eq!(button.kind.as_type(), Some("button"));
    assert_eq!(button.props.len(), 1);
    assert_eq!(button.props["label"], PropValue::Str("Done".into()));
    let mut delta = host.apply(&parse("-view body").unwrap());
    delta.removed.sort();
    assert_eq!(delta.removed, ["body", "ok"]);
    assert_eq!(delta.changed, ["w"]);
    assert!(host.event("ok", EventKind::Press, vec![]).is_none());
}

#[test]
fn flat_patches_keep_the_structural_snapshot_in_sync() {
    let mut host = Runtime::default();
    host.apply(&parse("+view root { +text a content=A +text b content=B }").unwrap());
    let patch = parse(
        "@text a content=Z @text missing content=Q @text b ~content @text a content=A @text b content=C",
    ).unwrap();
    assert_eq!(host.apply(&patch).changed, ["b"]);
    assert_eq!(host.apply(&patch), Changes::default());
    assert_eq!(
        host.apply(&parse("@view root { @text b @text a }").unwrap())
            .changed,
        ["root"]
    );
    assert_eq!(
        host.apply(&parse("@text b content=B").unwrap()).changed,
        ["b"]
    );
    assert_eq!(
        host.apply(&parse("+text b content=B").unwrap()),
        Changes::default()
    );
    let mut removed = host.apply(&parse("-view root").unwrap()).removed;
    removed.sort();
    assert_eq!(removed, ["a", "b", "root"]);
}

#[test]
fn replacing_a_branch_reports_only_final_changes() {
    let mut host = Runtime::default();
    host.apply(
        &parse("+view root { +view branch { +view old { +text lost } +text kept } +view dest }")
            .unwrap(),
    );
    let mut changes = host.apply(
        &parse("@view dest { +text kept } -view branch @view root { +view branch @view dest }")
            .unwrap(),
    );
    changes.changed.sort();
    changes.removed.sort();
    assert_eq!(changes.changed, ["branch", "dest", "kept"]);
    assert_eq!(changes.removed, ["lost", "old"]);
    assert_eq!(
        host.apply(&parse("@view root { @view branch @view dest }").unwrap()),
        Changes::default()
    );
    // Re-inserting a former descendant with identical content is a change.
    let mut restored = host.apply(&parse("@view branch { +view old { +text lost } }").unwrap());
    restored.changed.sort();
    assert_eq!(restored.changed, ["branch", "lost", "old"]);
}

#[test]
fn moving_a_child_updates_both_parents() {
    let mut host = Runtime::default();
    host.apply(&parse("+view a { +text label } +view b").unwrap());
    let mut delta = host.apply(&parse("@view b { +text label }").unwrap());
    delta.changed.sort();
    assert_eq!(delta.changed, ["a", "b", "label"]);
    assert!(delta.removed.is_empty());
}

#[test]
fn events_round_trip_over_apc() {
    let mut host = Runtime::default();
    host.apply(&parse("+text-field name").unwrap());
    for seq in 1..=2 {
        let event = host
            .event(
                "name",
                EventKind::Input,
                vec![Prop::val("value", "A \"quote\"")],
            )
            .unwrap();
        assert!(matches!(&event, Command::Event {seq: n, ..} if *n == seq));
        let mut bytes = vec![];
        Emitter::new(&mut bytes)
            .frame(|em| em.commands(std::slice::from_ref(&event)))
            .unwrap();
        let mut decoded = vec![];
        Frames::default().feed(&bytes, |result| decoded.extend(result.unwrap()));
        assert_eq!(decoded, [event]);
    }
}

#[cfg(feature = "layout")]
#[test]
fn reflow_measures_native_leaves_and_keeps_layer_in_layout() {
    use byo_runtime::layout::{Size, compute};
    let mut host = Runtime::default();
    host.apply(
        &parse(
            r#"+app-window w class="flex-col p-2 gap-3" {
        +button ok
        +layer canvas class="flex-1"
    }"#,
        )
        .unwrap(),
    );
    for height in [200.0, 300.0] {
        let boxes = compute(
            host.tree(),
            "w",
            Size {
                width: 240.0,
                height,
            },
            |node, _, _| {
                if node.id == "ok" {
                    Size {
                        width: 80.0,
                        height: 32.0,
                    }
                } else {
                    Size::ZERO
                }
            },
        )
        .unwrap();
        assert_eq!(boxes["ok"].location.x, 8.0);
        assert_eq!(boxes["ok"].size.height, 32.0);
        assert_eq!(boxes["canvas"].location.y, 52.0);
        assert_eq!(boxes["canvas"].size.height, height - 60.0);
    }
}

#[test]
fn controls_validate_actions_and_encode_enter() {
    use byo_runtime::Action;
    let mut host = Runtime::default();
    host.apply(
        &parse("+text-field name +checkbox opt +button submit disabled +menu-item open").unwrap(),
    );
    assert!(host.control("submit", Action::Press).is_none());
    assert!(
        host.control("opt", Action::Change("maybe".into()))
            .is_none()
    );
    assert!(host.control("name", Action::Press).is_none());
    let Some(Command::Event { kind, props, .. }) = host.control("name", Action::Enter("é".into()))
    else {
        panic!()
    };
    assert_eq!(kind, EventKind::Change);
    assert_eq!(props, [Prop::val("value", "é"), Prop::flag("entered")]);
    assert!(
        matches!(host.control("open", Action::Press), Some(Command::Event {kind, ..}) if kind.as_str()=="activate")
    );
}

#[test]
fn independent_sidebars_and_back_eligibility() {
    use byo_runtime::{
        Action,
        navigation::{Navigation, sidebar_id},
    };
    let mut host = Runtime::default();
    host.apply(&parse("+navigation-view outer name=primary route=home showing=content { ::sidebar { +text a } +navigation-view inner name=inner route=detail first=content showing=sidebar { ::sidebar { +text b } +text c } }").unwrap());
    for (id, child) in [("outer", "a"), ("inner", "b")] {
        assert_eq!(host.tree().get(&sidebar_id(id)).unwrap().children, [child]);
        let node = host.tree().get(&id.to_string()).unwrap();
        assert!(Navigation::for_view(node, false).back);
        assert!(!Navigation::for_view(node, true).back);
        assert!(host.control(id, Action::Back).is_some());
    }
    host.apply(
        &parse("@navigation-view inner can-go-back=false @navigation-view outer panes=both")
            .unwrap(),
    );
    for id in ["inner", "outer"] {
        assert!(host.control(id, Action::Back).is_none());
    }
}

#[test]
fn navigation_validation_is_atomic() {
    let mut host = Runtime::default();
    for invalid in [
        "+navigation-view a name=primary",
        "+navigation-view a route=home",
        "+navigation-view a name=chat route=x +navigation-view b name=chat route=y",
        "+navigation-view a name=chat route=x private=maybe",
        "+navigation-view a name=chat route=x history=invalid",
    ] {
        assert!(host.try_apply(&parse(invalid).unwrap()).is_err());
        assert!(host.tree().values().next().is_none());
    }
    host.apply(&parse("+navigation-view nav name=primary route=\"/\"").unwrap());
    for invalid in [
        "name=other",
        "~route",
        "private",
        "route=x operation=pop-to",
        "operation=push",
    ] {
        assert!(
            host.try_apply(&parse(&format!("@navigation-view nav {invalid}")).unwrap())
                .is_err()
        );
        assert_eq!(host.routes().stack("primary")[0].route, "/");
    }
}

#[test]
fn one_shot_operations_and_distinct_duplicate_entries() {
    let mut host = Runtime::default();
    host.apply(&parse("+navigation-view a name=primary route=\"/\" +navigation-view b name=auth route=start private history=replace").unwrap());
    for step in [
        "route=\"/one\"",
        "route=\"/two\"",
        "route=\"/one\" operation=push",
    ] {
        host.apply(&parse(&format!("@navigation-view a {step}")).unwrap());
    }
    let stack = host.routes().stack("primary");
    assert_eq!(stack.len(), 4);
    assert_ne!(stack[1].id, stack[3].id);
    host.apply(
        &parse("@navigation-view a route=\"/two\" operation=pop @navigation-view b route=verify")
            .unwrap(),
    );
    assert_eq!(host.routes().stack("auth").len(), 1);
    host.apply(
        &parse("@navigation-view a route=\"/one\" @navigation-view b route=confirm operation=push")
            .unwrap(),
    );
    assert_eq!(host.routes().stack("primary").len(), 2);
    host.apply(
        &parse("@navigation-view a route=\"/\" operation=pop-to @navigation-view b route=done")
            .unwrap(),
    );
    assert_eq!(host.routes().stack("primary").len(), 1);
    assert_eq!(host.routes().stack("auth").len(), 2);
    let delta = host.apply(&parse("@navigation-view a route=\"/\" operation=push").unwrap());
    assert_eq!(delta.operations["a"], "push");
    assert_eq!(host.routes().stack("primary").len(), 2);
    host.apply(&parse("@navigation-view a route=\"/new\" operation=reset").unwrap());
    assert_eq!(host.routes().stack("primary").len(), 1);
}

#[cfg(feature = "layout")]
#[test]
fn margins_bleed_into_padding_and_absorb_free_space() {
    use byo_runtime::layout::{Size, compute};
    let mut host = Runtime::default();
    host.apply(
        &parse(
            r#"+view dialog class="flex-col p-5" {
        +scroll-view form class="-mx-[20px] h-10"
        +view actions class="mt-auto h-8 flex-row" {
            +button cancel class="w-20"
            +button confirm class="ml-auto mr-1 w-24"
        }
    }"#,
        )
        .unwrap(),
    );
    for width in [320., 640.] {
        let layout = compute(
            host.tree(),
            "dialog",
            Size {
                width,
                height: 260.,
            },
            |_, _, _| Size::ZERO,
        )
        .unwrap();
        assert_eq!(layout["form"].location.x, 0.);
        assert_eq!(layout["form"].size.width, width);
        assert_eq!(layout["actions"].location.y, 208.);
        assert_eq!(layout["confirm"].location.x, width - 40. - 96. - 4.);
    }
}

#[cfg(feature = "layout")]
#[test]
fn keypad_percentages_reflow_without_an_app_patch() {
    use byo_runtime::layout::{Size, compute};
    let mut host = Runtime::default();
    host.apply(
        &parse(
            r#"+view pad class=relative {
        +view place class="absolute p-[3px]" left="50%" top="20%" width="25%" height="20%" {
            +button key class="w-full h-full"
        }
    }"#,
        )
        .unwrap(),
    );
    for width in [320., 640.] {
        let layout = compute(
            host.tree(),
            "pad",
            Size {
                width,
                height: 400.,
            },
            |_, _, _| Size::ZERO,
        )
        .unwrap();
        assert_eq!(layout["place"].location.x, width / 2.);
        assert_eq!(layout["place"].location.y, 80.);
        assert_eq!(layout["key"].size.width, width / 4. - 6.);
        assert_eq!(layout["key"].size.height, 74.);
    }
}

#[test]
fn validate_options_ranges_and_event_targets() {
    use byo_runtime::Action;
    let mut host = Runtime::default();
    host.apply(
        &parse(
            r#"+select mode options="regular=Basic"
        +view body events="keydown,paste,pointerdown" {
            +list-view tape count=2 { +list-item item index=0 }
        }
        +view other events=pointerdown"#,
        )
        .unwrap(),
    );
    assert!(
        host.control("mode", Action::Change("regular".into()))
            .is_some()
    );
    assert!(
        host.control("mode", Action::Change("Basic".into()))
            .is_none()
    );
    assert!(host.control("tape", Action::Range(0, 1)).is_some());
    assert!(host.control("tape", Action::Range(1, 0)).is_none());
    assert!(host.control("tape", Action::Open(2)).is_none());
    assert!(
        host.control("body", Action::Context("item".into(), 0, 0))
            .is_some()
    );
    assert!(
        host.control("other", Action::Context("item".into(), 0, 0))
            .is_none()
    );
    assert!(host.control("body", Action::Blur).is_none());
    assert!(
        host.control("body", Action::Paste("a".repeat(65537)))
            .is_none()
    );
}

#[test]
fn portable_form_and_scroll_events_are_validated() {
    use byo_runtime::Action;
    let mut host = Runtime::default();
    host.apply(&parse(r#"+radio-group ink options="a=One\nb=Two" +stepper copies min=1 max=5 +switch duplex +scroll-view page events=scroll"#).unwrap());
    for (id, valid, invalid) in [
        ("ink", "a", "One"),
        ("copies", "5", "6"),
        ("copies", "2", "NaN"),
        ("duplex", "false", "off"),
    ] {
        assert!(host.control(id, Action::Change(valid.into())).is_some());
        assert!(host.control(id, Action::Change(invalid.into())).is_none());
    }
    assert!(host.control("page", Action::Scroll(0, 50)).is_some());
    assert!(
        host.control("page", Action::Resize(20, 20, 20, 100))
            .is_none()
    );
    host.apply(&parse("@scroll-view page ~events").unwrap());
    assert!(
        host.control("page", Action::Resize(20, 20, 20, 100))
            .is_some()
    );
}

#[test]
fn alert_defaults_and_answers_follow_the_declared_actions() {
    use byo_runtime::{Action, controls};
    let ask = controls::alert("delete=Delete\nkeep=Keep", "delete", "", "keep");
    assert_eq!((ask.primary, ask.escape), ("keep", "keep"));
    let mut host = Runtime::default();
    host.apply(&parse(r#"+alert save field="" required check="Keep a copy""#).unwrap());
    let answer = |button: &str, field: &str| Action::Answer(button.into(), field.into(), true);
    assert!(host.control("save", answer("remove", "a")).is_none());
    assert!(host.control("save", answer("ok", "  ")).is_none());
    let Some(Command::Event { kind, props, .. }) = host.control("save", answer("ok", "name"))
    else {
        panic!("missing answer")
    };
    assert_eq!(kind, EventKind::Press);
    assert_eq!(
        props,
        vec![
            Prop::val("button", "ok"),
            Prop::val("text", "name"),
            Prop::flag("checked")
        ]
    );
}
