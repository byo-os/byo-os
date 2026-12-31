//! Read-only observations from the Apple host. A controller receives only
//! the kinds it requested, including withdrawals when it stops observing.
use byo::{Command, Prop, protocol::PragmaKind};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
type Snapshot = BTreeMap<String, (&'static str, Vec<Prop>)>;
type Object = (&'static str, String, Vec<Prop>);
pub fn diff(
    namespace: &str,
    kinds: &BTreeSet<String>,
    sent: &mut Snapshot,
    all: Vec<Object>,
) -> Vec<u8> {
    let mut delta = Vec::new();
    let mut current = BTreeMap::new();
    for (kind, id, props) in all {
        if !kinds.contains(kind) {
            continue;
        }
        let entry = (kind, props);
        if sent.get(&id) != Some(&entry) {
            delta.push(Command::Upsert {
                kind: kind.into(),
                id: format!("{namespace}:{id}").into(),
                props: entry.1.clone(),
            });
        }
        current.insert(id, entry);
    }
    for (id, (kind, _)) in sent.iter() {
        if !current.contains_key(id) {
            delta.push(Command::Destroy {
                kind: (*kind).into(),
                id: format!("{namespace}:{id}").into(),
            });
        }
    }
    *sent = current;
    crate::relay::frame(&delta).into_bytes()
}

#[derive(Default)]
pub struct Subscription {
    kinds: BTreeSet<String>,
    sent: Snapshot,
}

impl Subscription {
    pub fn observe(&mut self, commands: &[Command]) -> Option<Value> {
        let mut changed = false;
        for command in commands {
            let (add, kinds) = match command {
                Command::Pragma(PragmaKind::Observe(k)) => (true, k),
                Command::Pragma(PragmaKind::Unobserve(k)) => (false, k),
                _ => continue,
            };
            for kind in kinds {
                if matches!(&**kind, "network-system" | "network" | "battery") {
                    changed |= if add {
                        self.kinds.insert(kind.to_string())
                    } else {
                        self.kinds.remove(&**kind)
                    };
                }
            }
        }
        changed.then(|| json!(self.kinds))
    }

    pub fn publish(&mut self, source: &Value) -> Vec<u8> {
        use byo_kit::out::{clean, flag, val};
        let mut all = vec![(
            "network-system",
            "connections".into(),
            vec![val("name", "Network.framework")],
        )];
        let battery = &source["battery"];
        if let Some(level @ 0..=100) = battery["level"].as_u64()
            && let Some(state @ ("charging" | "discharging" | "full" | "holding")) =
                battery["state"].as_str()
        {
            let mut props = vec![val("level", level.to_string()), val("state", state)];
            if let Some(seconds) = battery["left"].as_u64() {
                props.push(val("left", seconds.to_string()));
            }
            all.push(("battery", "battery".into(), props));
        }
        for link in source["links"].as_array().into_iter().flatten() {
            let (Some(index), Some(name), Some(kind @ ("wifi" | "wired"))) = (
                link["index"].as_u64(),
                link["name"].as_str(),
                link["kind"].as_str(),
            ) else {
                continue;
            };
            let name = clean(name, 100);
            let mut props = vec![
                val("name", name.clone()),
                val("interface", name),
                val("kind", kind),
                val("state", "connected"),
            ];
            if link["metered"] == true {
                props.push(flag("metered"))
            }
            all.push(("network", format!("link-{index}"), props));
        }
        diff("host", &self.kinds, &mut self.sent, all)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn subscriptions_follow_hardware_lifetime() {
        let parse = |raw: &str| byo::parser::parse_bytes(raw.as_bytes().to_vec().into()).unwrap();
        let mut s = Subscription::default();
        let snapshot = json!({"battery":{"state":"charging","level":51,"left":2400},"links":[{"index":3,"name":"en0","kind":"wifi","metered":true}]});
        assert!(s.publish(&snapshot).is_empty());
        assert_eq!(
            s.observe(&parse("#observe battery,network,screen")),
            Some(json!(["battery", "network"]))
        );
        let first = String::from_utf8(s.publish(&snapshot)).unwrap();
        assert!(
            first.contains("+battery host:battery")
                && first.contains("left=2400")
                && first.contains("+network host:link-3")
                && first.contains("metered")
                && !first.contains("network-system")
        );
        assert!(s.publish(&snapshot).is_empty());
        s.observe(&parse("#unobserve battery"));
        let gone = String::from_utf8(s.publish(&snapshot)).unwrap();
        assert!(gone.contains("-battery host:battery") && !gone.contains("network"));
        assert!(
            String::from_utf8(s.publish(&Value::Null))
                .unwrap()
                .contains("-network host:link-3")
        );
    }
}
