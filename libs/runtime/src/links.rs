//! Resolve an app-relative link after the host has checked its origin.
use crate::{Action, Runtime, routes};
use byo::{Command, tree::PropValue};
use percent_encoding::percent_decode_str;
use std::collections::HashMap;

impl Runtime {
    /// Request one snapshot of public destinations, primary first. Deliver
    /// the events together and commit the app's replies as one batch.
    pub fn link_events(&mut self, link: &str) -> Result<Vec<Command>, String> {
        let link = link.strip_prefix('#').unwrap_or(link);
        if !link.starts_with('/') || link.contains('#') {
            return Err("expected /path?name=value or #/path?name=value".into());
        }
        let (path, query) = link.split_once('?').unwrap_or((link, ""));
        let path = percent_decode_str(path)
            .decode_utf8()
            .map_err(|_| "invalid UTF-8 in path")?;
        let mut params = HashMap::new();
        for (key, value) in form_urlencoded::parse(query.as_bytes()) {
            params.entry(key).or_insert(value);
        }
        let mut requests = Vec::new();
        for node in self.tree().objects_of_type("navigation-view") {
            if routes::is_private(node) {
                continue;
            }
            let Some(PropValue::Str(name)) = node.props.get("name") else {
                continue;
            };
            let route = if name == "primary" {
                path.as_ref()
            } else {
                params.get(name.as_str()).map_or("/", |s| s.as_ref())
            };
            if !matches!(node.props.get("route"), Some(PropValue::Str(s)) if s == route) {
                requests.push((
                    name != "primary",
                    name.clone(),
                    node.id.clone(),
                    route.to_owned(),
                ));
            }
        }
        requests.sort_unstable();
        Ok(requests
            .into_iter()
            .filter_map(|(_, _, id, route)| self.control(&id, Action::Navigate(route)))
            .collect())
    }
}

/// Resolve a cold start before presenting any widgets. A host mounting this
/// batch starts at the app's canonical destination with no artificial visit
/// to its default page.
pub fn launch(
    mut initial: Vec<Command>,
    link: &str,
    mut update: impl FnMut(Command) -> Vec<Command>,
) -> Result<Vec<Command>, String> {
    let mut runtime = Runtime::default();
    runtime.try_apply(&initial)?;
    for event in runtime.link_events(link)? {
        initial.extend(update(event));
    }
    Runtime::default().try_apply(&initial)?;
    Ok(initial)
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo::{Prop, parser::parse};

    #[test]
    fn deliver_public_snapshot_only() {
        let mut runtime = Runtime::default();
        runtime.apply(
            &parse(
                r#"
            +navigation-view chat name=chat route=open
            +navigation-view login name=auth route=locked private
            +navigation-view nav name=primary route="/"
            +navigation-view mute name=silent route=off disabled
        "#,
            )
            .unwrap(),
        );
        let events = runtime
            .link_events("#/caf%C3%A9+a?auth=leak&chat=x+y%2B&chat=b&primary=ignore&silent=on")
            .unwrap();
        let targets = events
            .iter()
            .map(|event| {
                let Command::Event { id, props, .. } = event else {
                    panic!()
                };
                let Prop::Value { value, .. } = &props[0] else {
                    panic!()
                };
                (id.as_ref(), value.as_ref())
            })
            .collect::<Vec<(&str, &str)>>();
        assert_eq!(targets, [("nav", "/café+a"), ("chat", "x y+")]);
        assert_eq!(runtime.link_events("/").unwrap().len(), 1);
        assert!(runtime.link_events("https://example.org/").is_err());
        assert!(runtime.link_events("/%ff").is_err());
        assert_eq!(runtime.routes().stack("primary")[0].route, "/");
    }

    #[test]
    fn canonical_cold_start() {
        let batch = launch(
            parse(r#"+navigation-view nav name=primary route="/""#).unwrap(),
            "/alias",
            |_| parse(r#"@navigation-view nav route="/canonical""#).unwrap(),
        )
        .unwrap();
        let mut runtime = Runtime::default();
        runtime.apply(&batch);
        let stack = runtime.routes().stack("primary");
        assert_eq!(stack.len(), 1);
        assert_eq!(stack[0].route, "/canonical");
        assert!(runtime.link_events("/canonical").unwrap().is_empty());
    }
}
