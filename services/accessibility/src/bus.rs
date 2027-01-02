//! What is in windows of Wayland and X11 apps. Their toolkits say it on a D-Bus of its own (AT-SPI), which GTK, Qt, Firefox,
//! Chromium and Electron have. They only do so once someone asks for it, so this is only there while something needs it.

use std::collections::HashMap;
use std::sync::mpsc::Sender;
use std::time::Duration;

use byo::Prop;
use byo_kit::out::val;
use futures_util::future::join_all;
use serde_json::json;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use zbus::{Connection, OwnedObjectPath, OwnedVariant, Variant, connection};

use crate::Input;
use crate::hub::{Ask, place_of};

const REGISTRY: &str = "org.a11y.atspi.Registry";
const ROOT: &str = "/org/a11y/atspi/accessible/root";
const ACCESSIBLE: &str = "org.a11y.atspi.Accessible";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
/// An app that hangs doesn't hold up the others.
const WAITS: Duration = Duration::from_millis(1500);
const MOST: usize = 1500;
const DEEPEST: usize = 40;
/// So many questions at once
const AT_ONCE: usize = 24;

type Node = (String, OwnedObjectPath);

struct Wish {
    view: String,
    pid: u32,
    /// Without one, it is about everything.
    node: Option<usize>,
    what: Ask,
}

/// Its thread ends with it.
pub struct Bridge(UnboundedSender<Wish>);

impl Bridge {
    pub fn start(sender: Sender<Input>) -> Self {
        let (wishes, all) = unbounded_channel();
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build();
            match runtime {
                Ok(runtime) => runtime.block_on(run(all, sender)),
                Err(e) => tracing::error!("can't start: {e}"),
            }
        });
        Self(wishes)
    }

    pub fn ask(&self, view: &str, pid: u32, node: Option<&str>, what: Ask) {
        let _ = self.0.send(Wish {
            view: view.to_owned(),
            pid,
            node: node.and_then(|n| n.parse().ok()),
            what,
        });
    }
}

async fn run(mut wishes: UnboundedReceiver<Wish>, sender: Sender<Input>) {
    let (bus, session) = match connect().await {
        Ok(both) => both,
        Err(e) => {
            tracing::info!("apps of other desktops can't say what is in their windows: {e}");
            return;
        }
    };
    let mut known: HashMap<String, Vec<Node>> = HashMap::new();
    while let Some(wish) = wishes.recv().await {
        let props = match wish.node {
            None => {
                let found = tokio::time::timeout(WAITS * 2, read(&bus, wish.pid)).await;
                let (nodes, json) = match found {
                    Ok(Ok(found)) => found,
                    Ok(Err(e)) => {
                        tracing::debug!("can't read a window: {e}");
                        Default::default()
                    }
                    Err(_) => Default::default(),
                };
                known.insert(wish.view.clone(), nodes);
                vec![val("nodes", serde_json::Value::from(json).to_string())]
            }
            Some(node) => {
                let node = known.get(&wish.view).and_then(|all| all.get(node));
                let Some(node) = node else {
                    continue;
                };
                match &wish.what {
                    Ask::Press(press) if press.button == "left" && act(&bus, node).await => {
                        vec![val("error", "done")]
                    }
                    _ => place(&bus, node).await,
                }
            }
        };
        if sender.send(Input::Bus(wish.what, props)).is_err() {
            break;
        }
    }
    let _ = enable(&session, false).await;
}

async fn connect() -> zbus::Result<(Connection, Connection)> {
    let session = Connection::session().await?;
    enable(&session, true).await?;
    let path = "/org/a11y/bus";
    let call = session.call_method(
        Some("org.a11y.Bus"),
        path,
        Some("org.a11y.Bus"),
        "GetAddress",
        &(),
    );
    let address: String = call.await?.body().deserialize()?;
    let bus = connection::Builder::address(address.as_str())
        .method_timeout(WAITS)
        .build()
        .await?;
    Ok((bus, session))
}

/// Toolkits only do all of this if someone needs it.
async fn enable(session: &Connection, is_on: bool) -> zbus::Result<()> {
    let body = ("org.a11y.Status", "IsEnabled", Variant::from(is_on));
    let path = "/org/a11y/bus";
    let call = session.call_method(Some("org.a11y.Bus"), path, Some(PROPERTIES), "Set", &body);
    call.await.map(drop)
}

async fn children(bus: &Connection, (name, path): &Node) -> zbus::Result<Vec<Node>> {
    let name = name.as_str();
    let call = bus.call_method(
        Some(name),
        path.as_str(),
        Some(ACCESSIBLE),
        "GetChildren",
        &(),
    );
    call.await?.body().deserialize()
}

async fn property(
    bus: &Connection,
    (name, path): &Node,
    of: &str,
    key: &str,
) -> Option<OwnedVariant> {
    let body = (of, key);
    let name = name.as_str();
    let call = bus.call_method(Some(name), path.as_str(), Some(PROPERTIES), "Get", &body);
    call.await.ok()?.body().deserialize().ok()
}

async fn role(bus: &Connection, (name, path): &Node) -> String {
    let name = name.as_str();
    let call = bus.call_method(
        Some(name),
        path.as_str(),
        Some(ACCESSIBLE),
        "GetRoleName",
        &(),
    );
    let answer = call.await.ok();
    answer
        .and_then(|a| a.body().deserialize().ok())
        .unwrap_or_default()
}

async fn states(bus: &Connection, (name, path): &Node) -> u64 {
    let name = name.as_str();
    let call = bus.call_method(Some(name), path.as_str(), Some(ACCESSIBLE), "GetState", &());
    let bits: Option<Vec<u32>> = call.await.ok().and_then(|a| a.body().deserialize().ok());
    let bits = bits.unwrap_or_default();
    let of = |i: usize| u64::from(bits.get(i).copied().unwrap_or(0));
    of(0) | of(1) << 32
}

/// The window of an app that is used now
async fn window(bus: &Connection, pid: u32) -> zbus::Result<Option<Node>> {
    let root = (REGISTRY.to_owned(), OwnedObjectPath::try_from(ROOT)?);
    for app in children(bus, &root).await? {
        let (dbus, path) = ("org.freedesktop.DBus", "/org/freedesktop/DBus");
        let name = app.0.as_str();
        let call = bus.call_method(
            Some(dbus),
            path,
            Some(dbus),
            "GetConnectionUnixProcessID",
            &name,
        );
        let theirs: Option<u32> = call.await.ok().and_then(|a| a.body().deserialize().ok());
        if theirs != Some(pid) {
            continue;
        }
        let windows = children(bus, &app).await?;
        for window in &windows {
            if has(states(bus, window).await, ACTIVE) {
                return Ok(Some(window.clone()));
            }
        }
        return Ok(windows.into_iter().next());
    }
    Ok(None)
}

const ACTIVE: u32 = 1;
const SHOWING: u32 = 25;

fn has(states: u64, state: u32) -> bool {
    states >> state & 1 == 1
}

/// With the names of ARIA, as `page-contents` has them
fn state_text(states: u64, role: &str) -> String {
    const ALL: [(u32, &str); 9] = [
        (3, "busy"),
        (4, "checked"),
        (10, "expanded"),
        (12, "focused"),
        (20, "pressed"),
        (23, "selected"),
        (33, "required"),
        (36, "invalid"),
        (40, "visited"),
    ];
    let on = ALL.iter().filter(|(bit, _)| has(states, *bit));
    let mut all: Vec<String> = on.map(|(_, name)| format!("{name}=true")).collect();
    let can_be_checked = has(states, 41) || matches!(role, "check box" | "radio button" | "switch");
    if can_be_checked && !has(states, 4) {
        all.push("checked=false".to_owned());
    }
    if has(states, 9) && !has(states, 10) {
        all.push("expanded=false".to_owned());
    }
    // Neither enabled nor sensitive
    if !has(states, 8) && !has(states, 24) {
        all.push("disabled=true".to_owned());
    }
    all.join(",")
}

struct Found {
    node: Node,
    depth: usize,
    role: String,
    name: String,
    value: String,
    states: u64,
    children: Vec<Node>,
}

async fn look(bus: &Connection, node: Node, depth: usize) -> Found {
    let text =
        |v: Option<OwnedVariant>| v.and_then(|v| String::try_from(v).ok()).unwrap_or_default();
    let (role, states, name) = tokio::join!(
        role(bus, &node),
        states(bus, &node),
        property(bus, &node, ACCESSIBLE, "Name"),
    );
    let is_shown = has(states, SHOWING) && depth < DEEPEST;
    let inside = match is_shown {
        true => children(bus, &node).await.unwrap_or_default(),
        false => Vec::new(),
    };
    let value = match role.as_str() {
        "slider" | "spin button" | "progress bar" | "level bar" => {
            let value = property(bus, &node, "org.a11y.atspi.Value", "CurrentValue").await;
            value
                .and_then(|v| f64::try_from(v).ok())
                .map_or_else(String::new, |v| v.to_string())
        }
        "text" | "entry" | "paragraph" | "label" | "terminal" => written(bus, &node).await,
        _ => String::new(),
    };
    Found {
        node,
        depth,
        role,
        name: text(name),
        value,
        states,
        children: inside,
    }
}

async fn written(bus: &Connection, (name, path): &Node) -> String {
    let call = bus.call_method(
        Some(name.as_str()),
        path.as_str(),
        Some("org.a11y.atspi.Text"),
        "GetText",
        &(0i32, 4000i32),
    );
    let answer = call.await.ok();
    answer
        .and_then(|a| a.body().deserialize().ok())
        .unwrap_or_default()
}

/// Everything that one sees in the window in front, in the order that it is read in
async fn read(bus: &Connection, pid: u32) -> zbus::Result<(Vec<Node>, Vec<serde_json::Value>)> {
    let Some(window) = window(bus, pid).await? else {
        return Ok(Default::default());
    };
    let mut found: HashMap<String, Found> = HashMap::new();
    let key = |n: &Node| format!("{}{}", n.0, n.1.as_str());
    let mut level = vec![window.clone()];
    let mut depth = 0;
    while !level.is_empty() && found.len() < MOST {
        let mut next = Vec::new();
        for some in level.chunks(AT_ONCE) {
            let all = some.iter().map(|n| look(bus, n.clone(), depth));
            for one in join_all(all).await {
                next.extend(one.children.iter().cloned());
                found.insert(key(&one.node), one);
            }
        }
        // Nobody should be able to make a circle.
        next.retain(|n| !found.contains_key(&key(n)));
        level = next;
        depth += 1;
    }
    let (mut nodes, mut json) = (Vec::new(), Vec::new());
    let mut stack = vec![window];
    while let Some(node) = stack.pop() {
        let Some(one) = found.remove(&key(&node)) else {
            continue;
        };
        stack.extend(one.children.iter().rev().cloned());
        if !has(one.states, SHOWING) || one.depth == 0 {
            continue;
        }
        // An editable text is a field. Otherwise it is only text.
        let role = match one.role.as_str() {
            "text" | "entry" if has(one.states, 7) => "textbox",
            role => role,
        };
        let name = if one.name.is_empty() && role != "textbox" {
            &one.value
        } else {
            &one.name
        };
        let value = if *name == one.value { "" } else { &one.value };
        json.push(json!({
            "id": nodes.len(),
            "level": one.depth - 1,
            "role": role,
            "name": name,
            "value": value,
            "state": state_text(one.states, role),
        }));
        nodes.push(one.node);
    }
    Ok((nodes, json))
}

/// Do what it does when it is pressed. Returns whether it has anything like that.
async fn act(bus: &Connection, (name, path): &Node) -> bool {
    let of = Some("org.a11y.atspi.Action");
    let call = bus.call_method(Some(name.as_str()), path.as_str(), of, "DoAction", &0i32);
    let answer = call.await.ok();
    answer
        .and_then(|a| a.body().deserialize().ok())
        .unwrap_or(false)
}

/// Where it is in its window
async fn place(bus: &Connection, (name, path): &Node) -> Vec<Prop> {
    let of = Some("org.a11y.atspi.Component");
    let name = Some(name.as_str());
    // Scroll to it. Some can't.
    let _ = bus
        .call_method(name, path.as_str(), of, "ScrollTo", &6u32)
        .await;
    let call = bus
        .call_method(name, path.as_str(), of, "GetExtents", &1u32)
        .await;
    let place: Option<(i32, i32, i32, i32)> = call.ok().and_then(|a| a.body().deserialize().ok());
    let Some((x, y, width, height)) = place.filter(|p| p.2 > 0 && p.3 > 0) else {
        return vec![val("error", "not-found")];
    };
    let all = [("x", x), ("y", y), ("width", width), ("height", height)];
    let props: Vec<Prop> = all.iter().map(|(n, v)| val(n, v.to_string())).collect();
    debug_assert!(place_of(&props).is_some());
    props
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::outline::of_page;

    #[test]
    fn states_as_aria_has_them() {
        let states = 1 << 8 | 1 << 24 | 1 << SHOWING;
        assert_eq!(state_text(states, "check box"), "checked=false");
        assert_eq!(state_text(states | 1 << 4, "check box"), "checked=true");
        assert_eq!(
            state_text(1 << 9, "push button"),
            "expanded=false,disabled=true"
        );
        let node = json!([{"id": 0, "level": 2, "role": "push button", "name": "OK", "state": "pressed=true"}]);
        let all = of_page("wayland:w1", &node.to_string());
        assert_eq!((all[0].id.as_str(), all[0].depth), ("wayland:w1#0", 2));
        assert!(all[0].is("pressed"));
    }
}
