//! What is copied, and what others have copied.

use byo_kit::out::{flag, val};

use super::{Asked, Copy, WebViews};
use crate::exchange::{self, Item};
use crate::record;
use crate::wire::Value;

impl WebViews {
    pub(super) fn copy(&mut self, items: Vec<Item>, is_primary: bool, seat: &str) {
        self.uncopy(is_primary);
        if items.is_empty() {
            return;
        }
        let id = format!("copied-{}", self.id());
        let types: Vec<&str> = items.iter().map(|(kind, _)| kind.as_str()).collect();
        let mut props = vec![val("types", types.join(",")), val("seat", seat)];
        props.extend(is_primary.then(|| flag("primary")));
        self.out.batch(|em| em.upsert("clipboard", &id, &props));
        self.copies.push(Copy {
            id,
            seat: seat.to_owned(),
            items,
            is_primary,
        });
    }

    pub(super) fn uncopy(&mut self, is_primary: bool) {
        if let Some(at) = self.copies.iter().position(|c| c.is_primary == is_primary) {
            let old = self.copies.remove(at);
            self.out.batch(|em| em.destroy("clipboard", &old.id));
        }
    }

    pub(super) fn read_text(&mut self, hub: u64, value: &Value) {
        let request = value.get("request_id").id();
        let is_primary = value.get("type").is("Selection");
        if let Some(own) = self.copies.iter().find(|c| c.is_primary == is_primary) {
            let mut items = own.items.iter();
            let text = items.find(|(kind, _)| kind.starts_with("text/plain"));
            let text = text
                .map(|(_, data)| String::from_utf8_lossy(data).into_owned())
                .unwrap_or_default();
            return self.tell(
                hub,
                "answer_clipboard_text",
                record! { request_id: request, text: text },
            );
        }
        let mut others = self.others.iter().rev();
        let other = others.find(|o| o.is_primary == is_primary);
        match other.map(|o| o.id.clone()) {
            Some(owner) => self.request(
                "paste",
                &owner,
                &[val("type", "text/plain")],
                Asked::Text(hub, request),
            ),
            None => self.tell(
                hub,
                "answer_clipboard_text",
                record! { request_id: request, text: "" },
            ),
        }
    }

    pub(super) fn read_items(&mut self, hub: u64, value: &Value) {
        let request = value.get("request_id").id();
        if let Some(own) = self.copies.iter().find(|c| !c.is_primary) {
            let found = own.items.iter();
            let found = found.map(|(kind, data)| exchange::representation(kind, data.clone()));
            let found = found.collect();
            return self.read_item(hub, request, String::new(), Vec::new(), found);
        }
        let other = self.others.iter().rev().find(|o| !o.is_primary);
        let (owner, left) = other.map_or_else(Default::default, |other| {
            let is_there = |kind: &&str| byo::mime::choose(&other.types, kind).is_some();
            let left = exchange::COPIED.into_iter().filter(is_there).collect();
            (other.id.clone(), left)
        });
        self.read_item(hub, request, owner, left, Vec::new());
    }

    /// Read what someone else has copied, one type after the other.
    pub(super) fn read_item(
        &mut self,
        hub: u64,
        request: u64,
        owner: String,
        mut left: Vec<&'static str>,
        found: Vec<Value>,
    ) {
        let Some(kind) = left.pop() else {
            let item = record! { system_clipboard_representation: found };
            return self.tell(
                hub,
                "answer_clipboard_item",
                record! { request_id: request, item: item },
            );
        };
        let target = owner.clone();
        let asked = Asked::Item {
            hub,
            request,
            owner,
            left,
            kind,
            found,
        };
        self.request("paste", &target, &[val("type", kind)], asked);
    }
}
