//! Images of clients, and what they write next to commands, which goes to their `tty`.

use std::collections::HashSet;
use std::sync::Arc;

use byo::protocol::Prop;
use byo::{ByteStr, byo_vec};

use super::{
    FIRST_GLOBAL_IMAGE, Graphics, GraphicsIdMap, MAX_UPLOAD, PICTURE, Router, RouterMsg, allocate,
    control_value, delete_all,
};
use crate::firewall::Action;
use crate::images::{self, Upload};
use crate::process::{ProcessId, WriteMsg};

impl Router {
    /// Handle a graphics payload — remap image IDs and forward to `G` observers.
    pub(super) fn handle_graphics(&mut self, from: ProcessId, raw: Vec<u8>) {
        let is_observer = (self.views.get(&from)).is_some_and(|v| v.types().contains("G"));
        if is_observer && let Some(again) = self.images.answer(from, &raw) {
            for (upload, again) in again {
                self.send_upload(from, &upload, again);
            }
            return;
        }
        let Some(RouterMsg::Graphics { raw, .. }) =
            self.hold_back(from, RouterMsg::Graphics { from, raw })
        else {
            return;
        };
        let mut payload = self.remap_graphics_ids(from, &raw).unwrap_or(raw);

        // Name images that aren't, or an observer would, with an ID that another
        // client's image may get here.
        if matches!(control_value(&payload, "a"), None | Some("t" | "T"))
            && control_value(&payload, "i").is_none()
            && !self.uploads.contains_key(&from)
        {
            let id = allocate(&mut self.next_global_image_id);
            self.graphics_maps.entry(from).or_default().unnamed.push(id);
            payload.splice(0..0, format!("i={id},").into_bytes());
        }

        // "Delete all" means all of this client's images.
        if let Some(delete) = delete_all(&payload) {
            let ids: Vec<u32> = self
                .graphics_maps
                .get(&from)
                .map_or(Vec::new(), GraphicsIdMap::ids);
            for id in ids {
                let payload = format!("a=d,d={delete},i={id},q=2").into_bytes();
                if let Some(command) = images::command(&payload) {
                    self.images.delete(&command);
                }
                self.forward_graphics(from, payload);
            }
            return;
        }

        let command = images::command(&payload);
        if let Some(command) = &command {
            if images::is_reference(command) {
                // Whoever gets it can perhaps open more than the client.
                tracing::warn!("images can only be sent directly (pid={})", from.0);
                return;
            }
            self.images.delete(command);
        }

        // Observers get the parts of an upload together: later ones don't say
        // which image they are for, so they can't be mixed with another client's.
        let more = match control_value(&payload, "m") {
            Some("1") => true,
            Some(_) => false,
            None if command.as_ref().is_some_and(images::is_upload) => false,
            None => {
                // Not part of an upload.
                return self.forward_graphics(from, payload);
            }
        };
        let parts = self.uploads.entry(from).or_default();
        // The start of a new upload means the previous one was given up.
        if !parts.is_empty() && control_value(&payload, "a").is_some_and(|a| a != "f") {
            // Later parts may repeat what the first one says, but not contradict it.
            let continues = control_value(&parts[0], "i") == control_value(&payload, "i")
                && ["f", "s", "v", "t", "o"].iter().all(|key| {
                    let value = control_value(&payload, key);
                    value.is_none() || value == control_value(&parts[0], key)
                });
            if !continues {
                parts.clear();
            }
        }
        parts.push(payload);
        if parts.iter().map(Vec::len).sum::<usize>() > MAX_UPLOAD {
            tracing::warn!("discarding oversized image upload from pid={}", from.0);
            self.uploads.remove(&from);
        } else if !more {
            let parts = self.uploads.remove(&from).unwrap_or_default();
            let first = images::command(&parts[0]).filter(images::is_upload);
            if let Some(id) = first.and_then(|c| c.image_id) {
                let upload = self.images.add(from, id, parts);
                let target = self.passthrough_target(from);
                return self.forward_graphics_to(from, target, Graphics::Upload(upload));
            }
            for part in parts {
                self.forward_graphics(from, part);
            }
        }
    }

    pub(super) fn forward_graphics(&mut self, from: ProcessId, payload: Vec<u8>) {
        let target = self.passthrough_target(from);
        self.forward_graphics_to(from, target, Graphics::Other(Arc::new(payload)));
    }

    /// Send graphics to the `G` observers. Images are shown in the tty that the
    /// client's passthrough goes to.
    pub(super) fn forward_graphics_to(
        &mut self,
        from: ProcessId,
        target: String,
        graphics: Graphics,
    ) {
        let observers = self.observers_of("G");
        if observers.is_empty() {
            // No G observer yet — buffer for replay when one subscribes.
            self.pending_graphics.push((from, target, graphics));
            return;
        }
        for pid in observers {
            if pid != from {
                self.switch_target(pid, &target);
                match &graphics {
                    Graphics::Upload(upload) => self.send_upload(pid, upload, false),
                    Graphics::Other(payload) => {
                        self.send_to(pid, WriteMsg::Graphics(Arc::clone(payload)));
                    }
                }
            }
        }
    }

    pub(super) fn send_upload(&mut self, to: ProcessId, upload: &Arc<Upload>, again: bool) {
        for payload in self.images.payloads(to, upload, again) {
            self.send_to(to, WriteMsg::Graphics(payload));
        }
    }

    /// Send all images to an observer that is new, except those that are still pending.
    pub(super) fn send_images(&mut self, to: ProcessId) {
        for upload in self.images.for_new(to) {
            let is_pending = self.pending_graphics.iter().any(
                |(.., graphics)| matches!(graphics, Graphics::Upload(u) if Arc::ptr_eq(u, &upload)),
            );
            if !is_pending {
                self.send_upload(to, &upload, true);
            }
        }
    }

    /// Flush buffered graphics payloads to newly-registered `G` observers.
    pub(super) fn flush_pending_graphics(&mut self) {
        if !self.pending_graphics.is_empty() && !self.observers_of("G").is_empty() {
            for (from, target, payload) in std::mem::take(&mut self.pending_graphics) {
                self.forward_graphics_to(from, target, payload);
            }
        }
    }

    /// Remap `i=` and `I=` in a kitty graphics payload using per-client tables.
    pub(super) fn remap_graphics_ids(&mut self, from: ProcessId, raw: &[u8]) -> Option<Vec<u8>> {
        let next_id = &mut self.next_global_image_id;
        let next_num = &mut self.next_global_image_number;
        let map = self.graphics_maps.entry(from).or_default();

        byo::kitty_gfx::rewrite_ids(
            raw,
            |local_id| {
                *map.id_map
                    .entry(local_id)
                    .or_insert_with(|| allocate(next_id))
            },
            |local_num| {
                *map.number_map
                    .entry(local_num)
                    .or_insert_with(|| allocate(next_num))
            },
        )
    }

    /// Whether that is a global ID of another client's image, and not one that this one uses
    /// itself.
    pub(super) fn is_of_other(&self, from: ProcessId, id: u32) -> bool {
        let is_own = self
            .graphics_maps
            .get(&from)
            .is_some_and(|m| m.id_map.contains_key(&id));
        id >= FIRST_GLOBAL_IMAGE
            && !is_own
            && self
                .graphics_maps
                .values()
                .any(|m| m.id_map.values().any(|i| *i == id))
    }

    /// Make `$img(N)` and `$buf(id)` references in props refer to the client's own images
    /// and buffers. Images in `global` are not the client's, but were passed to it.
    ///
    /// Only props that are for references are looked at. What is in others can be text that someone has typed or
    /// copied, which must never change on its way.
    ///
    /// Images of others stay as they are, so that a panel can show those of objects that it
    /// observes.
    ///
    /// An image that hasn't been uploaded gets its global ID now, so it works
    /// once it is, and never shows another client's.
    ///
    /// `$view(id)` in a `background-image` is what another view looks like. If that is someone else's, one has to
    /// be allowed `ask view?picture`. Nothing is shown otherwise.
    pub(super) fn localize_references(
        &mut self,
        from: ProcessId,
        props: &mut [Prop],
        global: &HashSet<u32>,
    ) {
        if let Some(process) = self.processes.get(&from) {
            crate::texts::own(&process.name, props);
        }
        let has_any = |p: &Prop| matches!(p, Prop::Value { key, value } if value.contains('$') && byo::vars::may_refer(key));
        if !props.iter().any(has_any) {
            return;
        }
        let client = self.processes.get(&from).map(|p| p.name.clone());
        let client = client.unwrap_or_default();
        for prop in props.iter_mut().filter(|p| has_any(p)) {
            let Prop::Value { key, value } = prop else {
                continue;
            };
            let is_background = *key == *"background-image";
            let replaced = byo::vars::replace(value, |var| {
                if var.name == "view" && is_background {
                    let id = crate::id::qualify(&client, var.args.trim());
                    let owner = id.split_once(':').map_or("", |(owner, _)| owner);
                    let may =
                        owner == client || self.may(from, Action::Ask, "view", PICTURE, owner);
                    // Without anything in its place, what is around it could become another one that nobody
                    // has looked at.
                    let id = if may { id } else { String::new() };
                    return Some(format!("$view({id})"));
                }
                if matches!(var.name, "buf" | "font") {
                    let id = crate::id::qualify(&client, var.args.trim());
                    return Some(format!("${}({id})", var.name));
                }
                if var.name != "img" {
                    return None;
                }
                let mut entries = byo::vars::parse_img_args(var.args)?;
                for entry in &mut entries {
                    if !global.contains(&entry.id) && !self.is_of_other(from, entry.id) {
                        let map = self.graphics_maps.entry(from).or_default();
                        let next = &mut self.next_global_image_id;
                        entry.id = *map.id_map.entry(entry.id).or_insert_with(|| allocate(next));
                    }
                }
                Some(format!("$img({})", byo::vars::format_img_args(&entries)))
            });
            if let std::borrow::Cow::Owned(new) = replaced {
                *value = ByteStr::from(new);
            }
        }
    }

    /// Handle passthrough bytes — forward to `tty` observers, for the tty the
    /// client has redirected to.
    pub(super) fn handle_passthrough(&mut self, from: ProcessId, raw: Vec<u8>) {
        let Some(RouterMsg::Passthrough { raw, .. }) =
            self.hold_back(from, RouterMsg::Passthrough { from, raw })
        else {
            return;
        };
        let target = self.passthrough_target(from);
        if target.is_empty() {
            return; // Discarded.
        }
        self.forward_passthrough(from, target, raw);
    }

    /// Send passthrough to the `tty` observers, preceded by a `#redirect` for
    /// those that were last sent something for another target.
    pub(super) fn forward_passthrough(&mut self, from: ProcessId, target: String, raw: Vec<u8>) {
        let observers = self.observers_of("tty");
        if observers.is_empty() {
            // No tty observer yet — buffer target + data for replay.
            self.pending_passthrough.push((from, target, raw));
            return;
        }
        let raw = Arc::new(raw);
        for pid in observers {
            if pid == from {
                continue;
            }
            self.switch_target(pid, &target);
            self.send_to(pid, WriteMsg::Passthrough(Arc::clone(&raw)));
        }
    }

    /// The tty a client's passthrough goes to: `/` for the root tty, or empty to
    /// discard it.
    pub(super) fn passthrough_target(&self, from: ProcessId) -> String {
        let target = self.passthrough_targets.get(&from);
        target.map_or("/", |t| t).to_owned()
    }

    /// Make sure that what is sent next to a `tty` observer goes to `target`.
    pub(super) fn switch_target(&mut self, pid: ProcessId, target: &str) {
        let current = self.forwarded_targets.get(&pid).map_or("/", |t| t);
        if current == target
            || target.is_empty()
            || !self
                .views
                .get(&pid)
                .is_some_and(|v| v.types().contains("tty"))
        {
            return;
        }
        self.send_commands(
            pid,
            if target == "/" {
                byo_vec! { #unredirect }
            } else {
                byo_vec! { #redirect {target} }
            },
        );
        self.forwarded_targets.insert(pid, target.to_owned());
    }

    /// Flush buffered passthrough payloads to newly-registered `tty` observers.
    pub(super) fn flush_pending_passthrough(&mut self) {
        if !self.pending_passthrough.is_empty() && !self.observers_of("tty").is_empty() {
            for (from, target, raw) in std::mem::take(&mut self.pending_passthrough) {
                self.forward_passthrough(from, target, raw);
            }
        }
    }
}
