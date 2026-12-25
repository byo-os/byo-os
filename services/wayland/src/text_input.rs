//! `text-input-unstable-v3`, and version 2 for older Qt apps: text from input methods.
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
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
    backend::{ClientId, ObjectId},
};
use smithay::utils::{Logical, Rectangle, SERIAL_COUNTER};
use wayland_protocols_plasma::text_input::v2::server::{
    zwp_text_input_manager_v2::{self, ZwpTextInputManagerV2},
    zwp_text_input_v2::{
        self, ContentHint, ContentPurpose as PurposeV2, PreeditStyle, ZwpTextInputV2,
    },
};

use crate::out::clean;
use crate::state::State;

/// Longer text is sent in several parts, as a message can't have more than 4096 bytes.
const MOST_TEXT: usize = 3500;

/// What an app has said about its text field.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Field {
    pub is_enabled: bool,
    pub text: String,
    /// In bytes.
    pub cursor: usize,
    pub anchor: usize,
    /// It is empty if the app hasn't said it.
    pub purpose: &'static str,
    /// On the surface.
    pub caret: Option<Rectangle<i32, Logical>>,
}

/// What tells the client.
enum Port {
    V2(ZwpTextInputV2),
    V3(ZwpTextInputV3),
}

pub struct TextInput {
    port: Port,
    pub seat: WlSeat,
    /// The surface that it was told about.
    entered: Option<WlSurface>,
    pending: Field,
    pub field: Field,
    /// The surface with a text field, which version 2 may say before it has the focus.
    enabled: Option<WlSurface>,
    /// How often the client has committed.
    serial: u32,
}

impl Port {
    fn id(&self) -> ObjectId {
        match self {
            Self::V2(resource) => resource.id(),
            Self::V3(resource) => resource.id(),
        }
    }
}

impl TextInput {
    fn new(port: Port, seat: WlSeat) -> Self {
        Self {
            port,
            seat,
            entered: None,
            pending: Field::default(),
            field: Field::default(),
            enabled: None,
            serial: 0,
        }
    }

    pub fn id(&self) -> ObjectId {
        self.port.id()
    }

    /// Tell the client which surface has the focus.
    pub fn set_focus(&mut self, surface: Option<&WlSurface>) {
        let is_ours = |s: &&WlSurface| s.id().same_client_as(&self.id());
        let surface = surface.filter(is_ours);
        if self.entered.as_ref() == surface {
            return;
        }
        if let Some(old) = self.entered.take()
            && old.is_alive()
        {
            match &self.port {
                Port::V2(resource) => resource.leave(SERIAL_COUNTER.next_serial().into(), &old),
                Port::V3(resource) => resource.leave(&old),
            }
        }
        self.field = Field::default();
        self.pending = Field::default();
        if let Some(surface) = surface {
            match &self.port {
                Port::V2(resource) => {
                    resource.enter(SERIAL_COUNTER.next_serial().into(), surface);
                }
                Port::V3(resource) => resource.enter(surface),
            }
            self.entered = Some(surface.clone());
            self.check_enabled();
        }
    }

    /// Version 2 says it only once, and not each time that the surface gets the focus.
    fn check_enabled(&mut self) {
        if matches!(self.port, Port::V2(_)) {
            let is_enabled = self.entered.is_some() && self.entered == self.enabled;
            self.pending.is_enabled = is_enabled;
            self.field.is_enabled = is_enabled;
        }
    }

    pub fn surface(&self) -> Option<&WlSurface> {
        self.entered.as_ref()
    }

    /// Text that isn't finished, and where the caret is in it, in characters.
    pub fn compose(&self, text: &str, cursor: Option<usize>) {
        let text = &*clean(text, MOST_TEXT);
        let bytes = |n: usize| text.char_indices().nth(n).map_or(text.len(), |(i, _)| i);
        let cursor = cursor.map_or(text.len(), bytes) as i32;
        match &self.port {
            Port::V2(resource) => {
                resource.preedit_styling(0, text.len() as u32, PreeditStyle::Underline);
                resource.preedit_cursor(cursor);
                resource.preedit_string(text.to_owned(), String::new());
            }
            Port::V3(resource) => {
                let text = (!text.is_empty()).then(|| text.to_owned());
                resource.preedit_string(text, cursor, cursor);
                resource.done(self.serial);
            }
        }
    }

    pub fn insert(&self, text: &str, delete_before: usize, delete_after: usize) {
        if delete_before + delete_after > 0 {
            let (start, end) = self.field.selection();
            let before = self.field.text[..start].chars().rev().take(delete_before);
            let after = self.field.text[end..].chars().take(delete_after);
            let bytes = |chars: &mut dyn Iterator<Item = char>| {
                chars.map(char::len_utf8).sum::<usize>() as u32
            };
            let (before, after) = (bytes(&mut { before }), bytes(&mut { after }));
            match &self.port {
                Port::V2(resource) => resource.delete_surrounding_text(before, after),
                Port::V3(resource) => resource.delete_surrounding_text(before, after),
            }
        }
        let mut rest = text;
        loop {
            let (part, next) = rest.split_at(rest.floor_char_boundary(MOST_TEXT));
            rest = next;
            let part = clean(part, MOST_TEXT);
            match &self.port {
                Port::V2(resource) => resource.commit_string(part),
                Port::V3(resource) => {
                    resource.commit_string(Some(part));
                    resource.done(self.serial);
                }
            }
            if rest.is_empty() {
                break;
            }
        }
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

/// Clients can say anything, but it can't be so far away that we couldn't count to it.
fn rectangle(numbers: [i32; 4]) -> Rectangle<i32, Logical> {
    let [x, y, width, height] = numbers.map(|n| n.clamp(-1_000_000, 1_000_000));
    Rectangle::new((x, y).into(), (width, height).into())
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
    display.create_global::<State, ZwpTextInputManagerV2, ()>(1, ());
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
            let input = TextInput::new(Port::V3(resource), seat);
            state.text_inputs.push(input);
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
        let Some(input) = inputs.find(|i| i.id() == resource.id()) else {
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
                pending.caret = Some(rectangle([x, y, width, height]));
            }
            zwp_text_input_v3::Request::Commit => {
                input.serial = input.serial.wrapping_add(1);
                if input.entered.is_some() {
                    input.field = input.pending.clone();
                    state.text_field_changed(&resource.id());
                }
            }
            _ => {}
        }
    }

    fn destroyed(state: &mut Self, _: ClientId, resource: &ZwpTextInputV3, _: &()) {
        state.text_inputs.retain(|i| i.id() != resource.id());
    }
}

impl GlobalDispatch<ZwpTextInputManagerV2, ()> for State {
    fn bind(
        _: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        manager: New<ZwpTextInputManagerV2>,
        _: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(manager, ());
    }
}

impl Dispatch<ZwpTextInputManagerV2, ()> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &ZwpTextInputManagerV2,
        request: zwp_text_input_manager_v2::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let zwp_text_input_manager_v2::Request::GetTextInput { id, seat } = request {
            let resource = data_init.init(id, ());
            let input = TextInput::new(Port::V2(resource), seat);
            state.text_inputs.push(input);
            state.update_text_inputs();
        }
    }
}

impl Dispatch<ZwpTextInputV2, ()> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        resource: &ZwpTextInputV2,
        request: zwp_text_input_v2::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        use zwp_text_input_v2::Request;
        let mut inputs = state.text_inputs.iter_mut();
        let Some(input) = inputs.find(|i| i.id() == resource.id()) else {
            return;
        };
        let pending = &mut input.pending;
        match request {
            Request::Enable { surface } => {
                input.enabled = Some(surface);
                input.check_enabled();
            }
            Request::Disable { surface } => {
                input.enabled.take_if(|s| *s == surface);
                input.check_enabled();
            }
            Request::SetSurroundingText {
                text,
                cursor,
                anchor,
            } => {
                pending.text = text;
                pending.cursor = cursor.max(0) as usize;
                pending.anchor = anchor.max(0) as usize;
                return;
            }
            Request::SetContentType { hint, purpose } => {
                let hint = hint.into_result().unwrap_or(ContentHint::None);
                pending.purpose = match purpose.into_result() {
                    _ if hint.contains(ContentHint::HiddenText) => "password",
                    Ok(PurposeV2::Password) => "password",
                    Ok(PurposeV2::Digits | PurposeV2::Number) => "number",
                    Ok(PurposeV2::Phone) => "tel",
                    Ok(PurposeV2::Url) => "url",
                    Ok(PurposeV2::Email) => "email",
                    Ok(PurposeV2::Terminal) => "terminal",
                    _ => "text",
                };
                return;
            }
            Request::SetCursorRectangle {
                x,
                y,
                width,
                height,
            } => {
                pending.caret = Some(rectangle([x, y, width, height]));
                return;
            }
            Request::UpdateState { .. } => input.field = input.pending.clone(),
            _ => return,
        }
        if input.entered.is_some() {
            state.text_field_changed(&resource.id());
        }
    }

    fn destroyed(state: &mut Self, _: ClientId, resource: &ZwpTextInputV2, _: &()) {
        state.text_inputs.retain(|i| i.id() != resource.id());
    }
}
