//! A small field guide shared by GTK, Qt Quick and the browser.
use byo::{Command, Prop, byo_vec, parser::parse};

#[derive(Default)]
pub struct App;

impl App {
    pub fn start(&self) -> Vec<Command> {
        parse(
            r#"
        +app-window guide title="Trail guide" width=800 height=480 class="flex-col gap-4" {
            +navigation-view trails name=primary showing=sidebar route="/" class="flex-1 gap-4" {
                ::sidebar {
                    +view index class="flex-col gap-3 flex-1 p-4" {
                        +text area content="NORTH COAST" class="text-left font-bold"
                        +text title content="Trail guide" class="text-left text-3xl font-bold"
                        +button cove label="Fern Cove"
                        +button ridge label="Sunset Ridge"
                        +button dunes label="Sand Dunes"
                    }
                }
                +view detail class="flex-col gap-4 flex-1 p-4" {
                    +text distance content="3 WALKING ROUTES" class="text-left font-bold"
                    +text name content="Pick a trail" class="text-left text-3xl font-bold"
                    +text note content="Select a walk to see the route." class="text-left wrap"
                }
            }
            +navigation-view tips name=tips route="/" panes=content can-go-back=false {
                +view supplies class="flex-col gap-2 flex-1 p-4" {
                    +button gear label="Packing list"
                    +text items class="hidden text-left wrap" content="Water, windbreaker, trail map and a headlamp."
                    +button close-gear class="hidden" label="Close packing list"
                }
            }
        }"#,
        )
        .expect("trail guide layout")
    }

    pub fn update(&mut self, event: Command) -> Vec<Command> {
        let Command::Event {
            kind, id, props, ..
        } = event
        else {
            return vec![];
        };
        let target = || {
            props
                .iter()
                .find_map(|prop| match prop {
                    Prop::Value { key, value } if key == "route" => Some(value.as_ref()),
                    _ => None,
                })
                .unwrap_or("/")
        };
        let route = match (kind.as_str(), id.as_ref()) {
            ("press", "gear") => return tips(true),
            ("press", "close-gear") => return tips(false),
            ("byo.navigate", "tips") => return tips(target() == "gear"),
            ("press", "cove") => "/cove",
            ("press", "ridge") => "/ridge",
            ("press", "dunes") => "/dunes",
            ("back", "trails") => "/",
            ("byo.navigate", "trails") => target(),
            _ => return vec![],
        };
        let (route, name, distance, note) = match route {
            "/cove" => (
                route,
                "Fern Cove",
                "2.4 KM   /   EASY",
                "Follow the creek to a sheltered beach. Return through the fern grove.",
            ),
            "/ridge" => (
                route,
                "Sunset Ridge",
                "6.1 KM   /   STEEP",
                "Climb the switchbacks to the lookout. Bring a light for the descent.",
            ),
            "/dunes" => (
                route,
                "Sand Dunes",
                "3.8 KM   /   MODERATE",
                "Stay on the boardwalk past the dunes. Watch for nesting shorebirds.",
            ),
            _ => (
                "/",
                "Pick a trail",
                "3 WALKING ROUTES",
                "Select a walk to see the route.",
            ),
        };
        let showing = if route == "/" { "sidebar" } else { "content" };
        let mut commands = byo_vec! {
            @button cove ~selected
            @button ridge ~selected
            @button dunes ~selected
            @navigation-view trails showing={showing} route={route}
            @text name content={name}
            @text distance content={distance}
            @text note content={note}
        };
        if route != "/" {
            commands.push(Command::Patch {
                id: route[1..].to_string().into(),
                kind: "button".into(),
                props: vec![Prop::flag("selected")],
            });
        }
        commands
    }
}

fn tips(open: bool) -> Vec<Command> {
    let route = if open { "gear" } else { "/" };
    let collapsed = if open { "hidden" } else { "" };
    let expanded = if open { "" } else { "hidden" };
    let class = format!("text-left wrap {expanded}");
    byo_vec! {
        @navigation-view tips route={route}
        @button gear class={collapsed}
        @button close-gear class={expanded}
        @text items class={class}
    }
}
