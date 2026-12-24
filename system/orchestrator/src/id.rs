//! Qualified ID handling for the orchestrator.
//!
//! IDs are local per client (per process). The orchestrator qualifies them
//! internally as `client:id` for cross-client use. This module provides
//! the [`QualifiedId`] type and helpers for qualification/dequalification.

use std::fmt;
use std::sync::Arc;

/// A qualified object ID: `client:local_id`.
///
/// Stored as a single string with the colon separator. The client name
/// and local ID are accessible via [`client()`](Self::client) and
/// [`local_id()`](Self::local_id).
///
/// Cheap to clone.
#[derive(Clone, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct QualifiedId(Arc<str>);

#[allow(dead_code)]
impl QualifiedId {
    /// Create a qualified ID from client name and local ID.
    pub fn new(client: &str, local_id: &str) -> Self {
        let mut s = String::with_capacity(client.len() + 1 + local_id.len());
        s.push_str(client);
        s.push(':');
        s.push_str(local_id);
        Self(s.into())
    }

    /// Parse a qualified ID string (`client:local_id`).
    ///
    /// Returns `None` if there is no colon separator.
    pub fn parse(s: &str) -> Option<Self> {
        if s.contains(':') {
            Some(Self(s.into()))
        } else {
            None
        }
    }

    /// The ID of the `::name { ... }` slot block inside this object.
    pub fn slot(&self, name: &str) -> Self {
        Self(format!("{self}::{name}").into())
    }

    /// Returns the client name portion (before the colon).
    pub fn client(&self) -> &str {
        &self.0[..self.colon_pos()]
    }

    /// Returns the local ID portion (after the colon).
    pub fn local_id(&self) -> &str {
        &self.0[self.colon_pos() + 1..]
    }

    /// Returns the full qualified string.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Check if this ID belongs to the given client.
    pub fn is_owned_by(&self, client: &str) -> bool {
        self.client() == client
    }

    fn colon_pos(&self) -> usize {
        self.0
            .find(':')
            .expect("QualifiedId invariant: contains ':'")
    }
}

impl fmt::Debug for QualifiedId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "QualifiedId({:?})", self.0)
    }
}

impl fmt::Display for QualifiedId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Qualify a local ID with a client name.
///
/// If the ID is already qualified (contains `:`), returns it unchanged.
/// Anonymous IDs (`_`) are returned as-is — they are never qualified.
/// Otherwise, prepends `client:`.
pub fn qualify(client: &str, id: &str) -> String {
    if id == "_" || id.contains(':') {
        id.to_owned()
    } else {
        let mut s = String::with_capacity(client.len() + 1 + id.len());
        s.push_str(client);
        s.push(':');
        s.push_str(id);
        s
    }
}

/// Qualify a local ID into a reusable buffer, avoiding per-call allocation.
///
/// Clears `buf` and writes the qualified ID into it. Same semantics as
/// [`qualify`]: anonymous/already-qualified IDs are written as-is.
pub fn qualify_into(buf: &mut String, client: &str, id: &str) {
    buf.clear();
    if id == "_" || id.contains(':') {
        buf.push_str(id);
    } else {
        buf.reserve(client.len() + 1 + id.len());
        buf.push_str(client);
        buf.push(':');
        buf.push_str(id);
    }
}

/// Local ID for the `n`th anonymous object a client has created.
///
/// Anonymous objects can't be referenced by their creator, but the orchestrator
/// still needs an identity for them: to track their place in the state tree, to
/// expand them, and to route events. The `_anon-` prefix is reserved.
pub fn anonymous_id(n: u64) -> String {
    format!("_anon-{n}")
}

/// Local ID for the `n`th anonymous object in the expansion of `source`.
///
/// Derived from the source rather than a counter, so re-expanding the same
/// source yields the same IDs and reconciles instead of recreating everything.
/// Underscores in the client name are doubled to keep `_-` unambiguous.
pub fn anonymous_expansion_id(source: &QualifiedId, n: usize) -> String {
    let client = source.client().replace('_', "__");
    format!("_anon-{client}_-{}-{n}", source.local_id())
}

/// Dequalify a qualified ID for sending to a client.
///
/// If the ID starts with `client:`, strips the prefix. Otherwise returns
/// the ID unchanged (it belongs to another client, keep qualified).
#[allow(dead_code)]
pub fn dequalify<'a>(client: &str, id: &'a str) -> &'a str {
    if let Some(rest) = id.strip_prefix(client) {
        if let Some(stripped) = rest.strip_prefix(':') {
            stripped
        } else {
            id
        }
    } else {
        id
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qualified_id_new() {
        let qid = QualifiedId::new("notes-app", "sidebar");
        assert_eq!(qid.client(), "notes-app");
        assert_eq!(qid.local_id(), "sidebar");
        assert_eq!(qid.as_str(), "notes-app:sidebar");
    }

    #[test]
    fn qualified_id_parse() {
        let qid = QualifiedId::parse("controls:save-bg").unwrap();
        assert_eq!(qid.client(), "controls");
        assert_eq!(qid.local_id(), "save-bg");
    }

    #[test]
    fn qualified_id_parse_no_colon() {
        assert!(QualifiedId::parse("sidebar").is_none());
    }

    #[test]
    fn qualified_id_is_owned_by() {
        let qid = QualifiedId::new("notes-app", "sidebar");
        assert!(qid.is_owned_by("notes-app"));
        assert!(!qid.is_owned_by("controls"));
    }

    #[test]
    fn qualified_id_display() {
        let qid = QualifiedId::new("app", "btn");
        assert_eq!(format!("{qid}"), "app:btn");
    }

    #[test]
    fn qualify_local_id() {
        assert_eq!(qualify("notes-app", "sidebar"), "notes-app:sidebar");
    }

    #[test]
    fn qualify_already_qualified() {
        assert_eq!(qualify("notes-app", "controls:save"), "controls:save");
    }

    #[test]
    fn qualify_into_local_id() {
        let mut buf = String::new();
        qualify_into(&mut buf, "notes-app", "sidebar");
        assert_eq!(buf, "notes-app:sidebar");
    }

    #[test]
    fn qualify_into_already_qualified() {
        let mut buf = String::new();
        qualify_into(&mut buf, "notes-app", "controls:save");
        assert_eq!(buf, "controls:save");
    }

    #[test]
    fn qualify_into_anonymous() {
        let mut buf = String::new();
        qualify_into(&mut buf, "app", "_");
        assert_eq!(buf, "_");
    }

    #[test]
    fn qualify_into_reuses_buffer() {
        let mut buf = String::new();
        qualify_into(&mut buf, "app", "first");
        assert_eq!(buf, "app:first");
        qualify_into(&mut buf, "other", "second");
        assert_eq!(buf, "other:second");
    }

    #[test]
    fn dequalify_own_id() {
        assert_eq!(dequalify("notes-app", "notes-app:sidebar"), "sidebar");
    }

    #[test]
    fn dequalify_other_id() {
        assert_eq!(
            dequalify("notes-app", "controls:save-bg"),
            "controls:save-bg"
        );
    }

    #[test]
    fn dequalify_already_local() {
        assert_eq!(dequalify("notes-app", "sidebar"), "sidebar");
    }

    #[test]
    fn qualified_id_eq_and_hash() {
        use std::collections::HashSet;
        let a = QualifiedId::new("app", "x");
        let b = QualifiedId::new("app", "x");
        let c = QualifiedId::new("app", "y");
        assert_eq!(a, b);
        assert_ne!(a, c);

        let mut set = HashSet::new();
        set.insert(a);
        assert!(set.contains(&b));
        assert!(!set.contains(&c));
    }
}
