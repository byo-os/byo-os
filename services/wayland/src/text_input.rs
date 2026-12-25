//! `text-input-unstable-v3`: text from input methods.
//!
//! Smithay has this too, but only together with input methods that are Wayland clients. Ours
//! are ordinary clients of the orchestrator, which know nothing about Wayland.

use smithay::reexports::wayland_protocols::wp::text_input::zv3::server::{
    zwp_text_input_manager_v3::{self, ZwpTextInputManagerV3},
    zwp_text_input_v3::{self, ContentPurpose, ZwpTextInputV3},
};
use smithay::reexports::wayland_server::protocol::wl_seat::WlSeat;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource, backend::ClientId,
};
use smithay::utils::{Logical, Rectangle};

use crate::state::State;

/// What an app has said about its text field.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Field {
    pub is_enabled: bool,
    pub text: String,
    /// In bytes.
    pub cursor: usize,
    pub anchor: usize,
    pub purpose: &'static str,
    /// On the surface.
    pub caret: Option<Rectangle<i32, Logical>>,
}

pub struct TextInput {
    pub resource: ZwpTextInputV3,
    pub seat: WlSeat,
    /// The surface that it was told about.
    entered: Option<WlSurface>,
    pending: Field,
    pub field: Field,
    /// How often the client has committed.
    serial: u32,
}

impl TextInput {
    /// Tell the client which surface has the focus.
    pub fn set_focus(&mut self, surface: Option<&WlSurface>) {
        let is_ours = |s: &&WlSurface| s.id().same_client_as(&self.resource.id());
        let surface = surface.filter(is_ours);
        if self.entered.as_ref() == surface {
            return;
        }
        if let Some(old) = self.entered.take()
            && old.is_alive()
        {
            self.resource.leave(&old);
        }
        self.field = Field::default();
        self.pending = Field::default();
        if let Some(surface) = surface {
            self.resource.enter(surface);
            self.entered = Some(surface.clone());
        }
    }

    pub fn surface(&self) -> Option<&WlSurface> {
        self.entered.as_ref()
    }

    /// Text that isn't finished, and where the caret is in it, in characters.
    pub fn compose(&self, text: &str, cursor: Option<usize>) {
        let bytes = |n: usize| text.char_indices().nth(n).map_or(text.len(), |(i, _)| i);
        let cursor = cursor.map_or(text.len(), bytes) as i32;
        let text = (!text.is_empty()).then(|| text.to_owned());
        self.resource.preedit_string(text, cursor, cursor);
        self.resource.done(self.serial);
    }

    pub fn insert(&self, text: &str, delete_before: usize, delete_after: usize) {
        if delete_before + delete_after > 0 {
            let (start, end) = self.field.selection();
            let before = self.field.text[..start].chars().rev().take(delete_before);
            let after = self.field.text[end..].chars().take(delete_after);
            let bytes = |chars: &mut dyn Iterator<Item = char>| {
                chars.map(char::len_utf8).sum::<usize>() as u32
            };
            self.resource
                .delete_surrounding_text(bytes(&mut { before }), bytes(&mut { after }));
        }
        self.resource.commit_string(Some(text.to_owned()));
        self.resource.done(self.serial);
    }
}

impl Field {
    /// The start and end of what is selected.
    pub fn selection(&self) -> (usize, usize) {
        let place = |at: usize| {
            let mut at = at.min(self.text.len());
            while !self.text.is_char_boundary(at) {
                at -= 1;
            }
            at
        };
        let (a, b) = (place(self.cursor), place(self.anchor));
        (a.min(b), a.max(b))
    }
}

/// What it is called in `input-purpose`.
fn purpose_name(purpose: ContentPurpose) -> &'static str {
    match purpose {
        ContentPurpose::Password | ContentPurpose::Pin => "password",
        ContentPurpose::Digits | ContentPurpose::Number => "number",
        ContentPurpose::Phone => "tel",
        ContentPurpose::Url => "url",
        ContentPurpose::Email => "email",
        ContentPurpose::Terminal => "terminal",
        _ => "text",
    }
}

pub fn create_global(display: &DisplayHandle) {
    display.create_global::<State, ZwpTextInputManagerV3, ()>(1, ());
}

impl GlobalDispatch<ZwpTextInputManagerV3, ()> for State {
    fn bind(
        _: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        manager: New<ZwpTextInputManagerV3>,
        _: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(manager, ());
    }
}

impl Dispatch<ZwpTextInputManagerV3, ()> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &ZwpTextInputManagerV3,
        request: zwp_text_input_manager_v3::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let zwp_text_input_manager_v3::Request::GetTextInput { id, seat } = request {
            let resource = data_init.init(id, ());
            state.text_inputs.push(TextInput {
                resource,
                seat,
                entered: None,
                pending: Field::default(),
                field: Field::default(),
                serial: 0,
            });
            state.update_text_inputs();
        }
    }
}

impl Dispatch<ZwpTextInputV3, ()> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        resource: &ZwpTextInputV3,
        request: zwp_text_input_v3::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        let mut inputs = state.text_inputs.iter_mut();
        let Some(input) = inputs.find(|i| i.resource == *resource) else {
            return;
        };
        let pending = &mut input.pending;
        match request {
            zwp_text_input_v3::Request::Enable => {
                *pending = Field {
                    is_enabled: true,
                    purpose: "text",
                    ..Default::default()
                };
            }
            zwp_text_input_v3::Request::Disable => pending.is_enabled = false,
            zwp_text_input_v3::Request::SetSurroundingText {
                text,
                cursor,
                anchor,
            } => {
                pending.text = text;
                pending.cursor = cursor.max(0) as usize;
                pending.anchor = anchor.max(0) as usize;
            }
            zwp_text_input_v3::Request::SetContentType { purpose, .. } => {
                pending.purpose = purpose.into_result().map_or("text", purpose_name);
            }
            zwp_text_input_v3::Request::SetCursorRectangle {
                x,
                y,
                width,
                height,
            } => {
                pending.caret = Some(Rectangle::new((x, y).into(), (width, height).into()));
            }
            zwp_text_input_v3::Request::Commit => {
                input.serial = input.serial.wrapping_add(1);
                if input.entered.is_some() {
                    input.field = input.pending.clone();
                    state.text_field_changed(resource);
                }
            }
            _ => {}
        }
    }

    fn destroyed(state: &mut Self, _: ClientId, resource: &ZwpTextInputV3, _: &()) {
        state.text_inputs.retain(|i| i.resource != *resource);
    }
}
