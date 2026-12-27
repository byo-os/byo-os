//! `wlr-screencopy` and `ext-image-copy-capture`: apps that take screenshots or record the
//! screen. The compositor gives us a picture, and we copy it into the memory of the app.

use std::collections::HashMap;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use byo::Prop;
use smithay::output::Output;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::wayland_protocols::ext::image_capture_source::v1::server::{
    ext_image_capture_source_v1::{self, ExtImageCaptureSourceV1 as Source},
    ext_output_image_capture_source_manager_v1::{
        self, ExtOutputImageCaptureSourceManagerV1 as SourceManager,
    },
};
use smithay::reexports::wayland_protocols::ext::image_copy_capture::v1::server::{
    ext_image_copy_capture_cursor_session_v1::{
        self, ExtImageCopyCaptureCursorSessionV1 as CursorSession,
    },
    ext_image_copy_capture_frame_v1::{
        self, ExtImageCopyCaptureFrameV1 as ExtFrame, FailureReason,
    },
    ext_image_copy_capture_manager_v1::{self, ExtImageCopyCaptureManagerV1 as Manager},
    ext_image_copy_capture_session_v1::{self, ExtImageCopyCaptureSessionV1 as Session},
};
use smithay::reexports::wayland_protocols_wlr::screencopy::v1::server::{
    zwlr_screencopy_frame_v1::{self, Flags, ZwlrScreencopyFrameV1 as WlrFrame},
    zwlr_screencopy_manager_v1::{self, ZwlrScreencopyManagerV1 as WlrManager},
};
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::protocol::wl_output::Transform;
use smithay::reexports::wayland_server::protocol::wl_shm::Format;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};
use smithay::utils::{Logical, Physical, Rectangle, Size};

use crate::out::{number, prop};
use crate::sandbox::is_trusted;
use crate::shm::ShmBuffer;
use crate::state::{State, now};

type Area = Rectangle<i32, Physical>;

/// How long a recording waits for something new. Then it gets the same picture again:
/// `wf-recorder` can't be stopped while it waits, and a still end would be cut off.
const STILL: Duration = Duration::from_secs(1);

/// What the app has got before, to see whether anything is new.
type Last = Arc<Mutex<Known>>;

#[derive(Default)]
struct Known {
    picture: Vec<u8>,
    /// When the compositor drew it. It may have drawn it again since.
    time: Option<String>,
}

enum Frame {
    Wlr { frame: WlrFrame, has_damage: bool },
    Ext(ExtFrame),
}

/// A picture that an app waits for.
struct Wish {
    frame: Frame,
    buffer: WlBuffer,
    area: Area,
    last: Last,
    has_pointer: bool,
    /// It is only answered once something has changed.
    waits_for_change: bool,
    /// When it gets the same picture again.
    until: Instant,
}

#[derive(Default)]
pub struct Captures {
    wishes: HashMap<u64, Wish>,
    /// What the compositor was asked for wishes that got the same picture again. The next
    /// wish waits for that instead of asking once more.
    asked: HashMap<u64, (Last, bool)>,
    sessions: Vec<Session>,
}

pub fn create_globals(display: &DisplayHandle) {
    display.create_global::<State, WlrManager, ()>(3, ());
    display.create_global::<State, SourceManager, ()>(1, ());
    display.create_global::<State, Manager, ()>(1, ());
}

/// A picture of the compositor.
struct Picture {
    data: Vec<u8>,
    size: Size<i32, Physical>,
    stride: usize,
}

impl Picture {
    fn open(props: &[Prop]) -> io::Result<Self> {
        if let Some(error) = prop(props, "error") {
            return Err(io::Error::other(error.to_owned()));
        }
        let path = prop(props, "path").ok_or(io::ErrorKind::InvalidData)?;
        let size = number(props, "width").zip(number(props, "height"));
        let (width, height) = size.ok_or(io::ErrorKind::InvalidData)?;
        let stride = number(props, "stride").unwrap_or(width * 4.0);
        let data = std::fs::read(path)?;
        let is_whole = stride >= width * 4.0 && data.len() as f64 >= stride * height;
        if !is_whole || prop(props, "format") != Some("xrgb8888") {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(Self {
            data,
            size: (width as i32, height as i32).into(),
            stride: stride as usize,
        })
    }

    /// The rows of a part of it, without gaps.
    fn part(&self, area: Area) -> Option<Vec<u8>> {
        if !Area::from_size(self.size).contains_rect(area) || area.is_empty() {
            return None;
        }
        let from = area.loc.x as usize * 4;
        let width = area.size.w as usize * 4;
        let rows = self.data.chunks_exact(self.stride);
        let rows = rows.skip(area.loc.y as usize).take(area.size.h as usize);
        Some(
            rows.flat_map(|row| &row[from..from + width])
                .copied()
                .collect(),
        )
    }
}

/// The first row that is new, and how many there are up to the last one.
fn changed_rows(last: &[u8], new: &[u8], width: usize) -> Option<(i32, i32)> {
    let row = width * 4;
    let count = new.len() / row;
    if last.len() != new.len() {
        return Some((0, count as i32));
    }
    let is_new = |i: &usize| last[i * row..][..row] != new[i * row..][..row];
    let first = (0..count).find(is_new)?;
    let end = (first..count).rev().find(is_new)?;
    Some((first as i32, (end - first + 1) as i32))
}

impl Wish {
    fn is_alive(&self) -> bool {
        match &self.frame {
            Frame::Wlr { frame, .. } => frame.is_alive(),
            Frame::Ext(frame) => frame.is_alive(),
        }
    }

    fn fail(&self, reason: FailureReason) {
        match &self.frame {
            Frame::Wlr { frame, .. } => frame.failed(),
            Frame::Ext(frame) => frame.failed(reason),
        }
    }

    fn done(&self, (row, rows): (i32, i32), time: Duration) {
        let width = self.area.size.w;
        let high = (time.as_secs() >> 32) as u32;
        let (low, nanoseconds) = (time.as_secs() as u32, time.subsec_nanos());
        match &self.frame {
            Frame::Wlr { frame, has_damage } => {
                frame.flags(Flags::empty());
                if *has_damage {
                    frame.damage(0, row as u32, width as u32, rows as u32);
                }
                frame.ready(high, low, nanoseconds);
            }
            Frame::Ext(frame) => {
                frame.transform(Transform::Normal);
                frame.damage(0, row, width, rows);
                frame.presentation_time(high, low, nanoseconds);
                frame.ready();
            }
        }
    }
}

impl State {
    /// That of the display, which can have fewer pixels than what clients draw for it
    fn screen_area(&self) -> Area {
        let mode = || self.output.current_mode().map(|m| m.size);
        let size = self.pixels.map(|(size, _)| size).or_else(mode);
        Area::from_size(size.unwrap_or_default())
    }

    fn capture(&mut self, wish: Wish) {
        let since = {
            let last = wish.last.lock().expect("nobody panics with it");
            last.time.clone().filter(|_| wish.waits_for_change)
        };
        let is_same = |_: &u64, (last, has_pointer): &mut (Last, bool)| {
            since.is_some() && Arc::ptr_eq(last, &wish.last) && *has_pointer == wish.has_pointer
        };
        let asked = self.captures.asked.extract_if(is_same).next();
        let is_still = since.is_some();
        let seq = asked.map_or_else(
            || {
                let seq = self.out.next("screenshot");
                let mut props = Vec::new();
                props.extend(wish.has_pointer.then(|| Prop::flag("pointer")));
                props.extend(since.map(|time| Prop::val("since", time)));
                self.out
                    .batch(|em| em.request("screenshot", seq, "screen", &props));
                seq
            },
            |(seq, _)| seq,
        );
        let until = wish.until;
        self.captures.wishes.insert(seq, wish);
        if !is_still {
            return;
        }
        let timer = Timer::from_deadline(until);
        let result = self.handle.insert_source(timer, move |_, _, state| {
            state.capture_again(seq);
            TimeoutAction::Drop
        });
        if let Err(e) = result {
            tracing::warn!("can't wait: {e}");
        }
    }

    /// Nothing has changed for a while.
    fn capture_again(&mut self, seq: u64) {
        let Some(wish) = self.captures.wishes.remove(&seq) else {
            return;
        };
        let asked = (wish.last.clone(), wish.has_pointer);
        self.captures.asked.insert(seq, asked);
        if !wish.is_alive() {
            return;
        }
        let last = wish.last.lock().expect("nobody panics with it");
        let length = wish.area.size.w as usize * wish.area.size.h as usize * 4;
        let buffer = wish.buffer.data::<ShmBuffer>();
        // The parts that a client asks for can have several sizes.
        let buffer = buffer.filter(|_| last.picture.len() == length);
        match buffer.map(|b| b.write(&last.picture)) {
            Some(Ok(())) => wish.done((0, 0), now()),
            _ => wish.fail(FailureReason::Unknown),
        }
    }

    pub fn captured(&mut self, seq: u64, props: &[Prop]) {
        self.captures.asked.remove(&seq);
        let Some(wish) = self.captures.wishes.remove(&seq) else {
            return;
        };
        if !wish.is_alive() {
            return;
        }
        let part = match Picture::open(props) {
            Ok(picture) => picture.part(wish.area),
            Err(e) => {
                tracing::warn!("can't take a screenshot: {e}");
                return wish.fail(FailureReason::Unknown);
            }
        };
        let Some(part) = part else {
            // The screen has another size now.
            return wish.fail(FailureReason::BufferConstraints);
        };
        let mut last = wish.last.lock().expect("nobody panics with it");
        let changed = changed_rows(&last.picture, &part, wish.area.size.w as usize);
        last.time = prop(props, "time").map(str::to_owned);
        if changed.is_none() && wish.waits_for_change {
            drop(last);
            return self.capture(wish);
        }
        let result = match wish.buffer.data::<ShmBuffer>() {
            Some(buffer) => buffer.write(&part),
            None => Err(io::ErrorKind::Unsupported.into()),
        };
        if let Err(e) = result {
            tracing::warn!("can't write a screenshot: {e}");
            return wish.fail(FailureReason::BufferConstraints);
        }
        last.picture = part;
        let micros = prop(props, "time").and_then(|t| t.parse().ok());
        let time = micros.map_or_else(now, Duration::from_micros);
        wish.done(changed.unwrap_or_default(), time);
    }

    /// Those that record the screen need other memory if it has another size.
    pub fn send_capture_size(&mut self) {
        let size = self.screen_area().size;
        self.captures.sessions.retain(Resource::is_alive);
        for session in &self.captures.sessions {
            send_size(session, size);
        }
    }
}

fn send_size(session: &Session, size: Size<i32, Physical>) {
    session.buffer_size(size.w as u32, size.h as u32);
    session.shm_format(Format::Xrgb8888);
    session.shm_format(Format::Argb8888);
    session.done();
}

/// Whether it is memory that a picture of that size fits into.
fn fits(buffer: &WlBuffer, size: Size<i32, Physical>) -> bool {
    buffer.data::<ShmBuffer>().is_some_and(|b| {
        let has_format = matches!(b.format, "xrgb8888" | "argb8888");
        has_format && (b.width, b.height) == (size.w, size.h)
    })
}

// -- wlr-screencopy --------------------------------------------------------------------

pub struct WlrFrameData {
    has_pointer: bool,
    area: Area,
    last: Last,
    is_used: AtomicBool,
}

impl GlobalDispatch<WlrManager, ()> for State {
    fn bind(
        _: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        manager: New<WlrManager>,
        _: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(manager, Last::default());
    }

    fn can_view(client: Client, _: &()) -> bool {
        is_trusted(&client)
    }
}

impl Dispatch<WlrManager, Last> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &WlrManager,
        request: zwlr_screencopy_manager_v1::Request,
        last: &Last,
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        use zwlr_screencopy_manager_v1::Request;
        let screen = state.screen_area();
        let (frame, area, overlay_cursor) = match request {
            Request::CaptureOutput {
                frame,
                overlay_cursor,
                ..
            } => (frame, screen, overlay_cursor),
            Request::CaptureOutputRegion {
                frame,
                overlay_cursor,
                x,
                y,
                width,
                height,
                ..
            } => {
                let [x, y] = [x, y].map(|n| n.clamp(-1_000_000, 1_000_000));
                let [width, height] = [width, height].map(|n| n.clamp(0, 1_000_000));
                let area = Rectangle::<i32, Logical>::new((x, y).into(), (width, height).into());
                let scale = state.pixels.map_or(state.scale, |(_, scale)| scale);
                let area = area.to_f64().to_physical(scale).to_i32_round();
                let area = area.intersection(screen).unwrap_or_default();
                (frame, area, overlay_cursor)
            }
            _ => return,
        };
        let last = last.clone();
        let data = WlrFrameData {
            has_pointer: overlay_cursor != 0,
            area,
            last,
            is_used: AtomicBool::new(false),
        };
        let frame = data_init.init(frame, data);
        if area.is_empty() {
            return frame.failed();
        }
        let (width, height) = (area.size.w as u32, area.size.h as u32);
        frame.buffer(Format::Xrgb8888, width, height, width * 4);
        // There could be memory of the GPU as well since version 3.
        if frame.version() >= 3 {
            frame.buffer_done();
        }
    }
}

impl Dispatch<WlrFrame, WlrFrameData> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        frame: &WlrFrame,
        request: zwlr_screencopy_frame_v1::Request,
        data: &WlrFrameData,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        use zwlr_screencopy_frame_v1::{Error, Request};
        let (buffer, has_damage) = match request {
            Request::Copy { buffer } => (buffer, false),
            Request::CopyWithDamage { buffer } => (buffer, true),
            _ => return,
        };
        if data.is_used.swap(true, Ordering::Relaxed) {
            frame.post_error(Error::AlreadyUsed, "there is a picture in it already");
            return;
        }
        if !fits(&buffer, data.area.size) {
            frame.post_error(
                Error::InvalidBuffer,
                "the buffer has another size or format",
            );
            return;
        }
        let frame = frame.clone();
        state.capture(Wish {
            frame: Frame::Wlr { frame, has_damage },
            buffer,
            area: data.area,
            last: data.last.clone(),
            has_pointer: data.has_pointer,
            waits_for_change: has_damage,
            until: Instant::now() + STILL,
        });
    }
}

// -- ext-image-copy-capture ------------------------------------------------------------

impl GlobalDispatch<SourceManager, ()> for State {
    fn bind(
        _: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        manager: New<SourceManager>,
        _: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(manager, ());
    }

    fn can_view(client: Client, _: &()) -> bool {
        is_trusted(&client)
    }
}

impl Dispatch<SourceManager, ()> for State {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &SourceManager,
        request: ext_output_image_capture_source_manager_v1::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        use ext_output_image_capture_source_manager_v1::Request;
        if let Request::CreateSource { source, output } = request {
            data_init.init(source, Output::from_resource(&output));
        }
    }
}

impl Dispatch<Source, Option<Output>> for State {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &Source,
        _: ext_image_capture_source_v1::Request,
        _: &Option<Output>,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
    }
}

impl GlobalDispatch<Manager, ()> for State {
    fn bind(
        _: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        manager: New<Manager>,
        _: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(manager, ());
    }

    fn can_view(client: Client, _: &()) -> bool {
        is_trusted(&client)
    }
}

/// What belongs to a session.
#[derive(Default)]
pub struct SessionData {
    has_pointer: bool,
    last: Last,
    /// There may only be one at a time.
    frame: Mutex<Option<ExtFrame>>,
}

impl Dispatch<Manager, ()> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &Manager,
        request: ext_image_copy_capture_manager_v1::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        use ext_image_copy_capture_manager_v1::{Options, Request};
        match request {
            Request::CreateSession {
                session, options, ..
            } => {
                let options = options.into_result().unwrap_or(Options::empty());
                let data = SessionData {
                    has_pointer: options.contains(Options::PaintCursors),
                    ..Default::default()
                };
                let session = data_init.init(session, data);
                send_size(&session, state.screen_area().size);
                state.captures.sessions.push(session);
            }
            Request::CreatePointerCursorSession { session, .. } => {
                // It never enters. The pointer can only be a part of the picture.
                data_init.init(session, ());
            }
            _ => {}
        }
    }
}

impl Dispatch<CursorSession, ()> for State {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &CursorSession,
        request: ext_image_copy_capture_cursor_session_v1::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        use ext_image_copy_capture_cursor_session_v1::Request;
        if let Request::GetCaptureSession { session } = request {
            data_init.init(session, SessionData::default()).stopped();
        }
    }
}

pub struct ExtFrameData {
    has_pointer: bool,
    last: Last,
    buffer: Mutex<Option<WlBuffer>>,
    is_captured: Mutex<bool>,
}

impl Dispatch<Session, SessionData> for State {
    fn request(
        _: &mut Self,
        _: &Client,
        session: &Session,
        request: ext_image_copy_capture_session_v1::Request,
        data: &SessionData,
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        use ext_image_copy_capture_session_v1::{Error, Request};
        if let Request::CreateFrame { frame } = request {
            let new = ExtFrameData {
                has_pointer: data.has_pointer,
                last: data.last.clone(),
                buffer: Mutex::default(),
                is_captured: Mutex::default(),
            };
            let frame = data_init.init(frame, new);
            let mut current = data.frame.lock().expect("nobody panics with it");
            if current.as_ref().is_some_and(Resource::is_alive) {
                session.post_error(Error::DuplicateFrame, "there is a frame already");
            }
            *current = Some(frame);
        }
    }
}

impl Dispatch<ExtFrame, ExtFrameData> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        frame: &ExtFrame,
        request: ext_image_copy_capture_frame_v1::Request,
        data: &ExtFrameData,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        use ext_image_copy_capture_frame_v1::{Error, Request};
        let mut attached = data.buffer.lock().expect("nobody panics with it");
        let mut is_captured = data.is_captured.lock().expect("nobody panics with it");
        if *is_captured && !matches!(request, Request::Destroy) {
            frame.post_error(Error::AlreadyCaptured, "it was captured already");
            return;
        }
        match request {
            Request::AttachBuffer { buffer } => *attached = Some(buffer),
            Request::Capture => {
                let Some(buffer) = attached.take() else {
                    frame.post_error(Error::NoBuffer, "there is no buffer");
                    return;
                };
                *is_captured = true;
                let area = state.screen_area();
                if !fits(&buffer, area.size) {
                    return frame.failed(FailureReason::BufferConstraints);
                }
                state.capture(Wish {
                    frame: Frame::Ext(frame.clone()),
                    buffer,
                    area,
                    last: data.last.clone(),
                    has_pointer: data.has_pointer,
                    waits_for_change: true,
                    until: Instant::now() + STILL,
                });
            }
            // All of it is written each time.
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_has_changed() {
        let last = [0; 4 * 2 * 4];
        assert_eq!(changed_rows(&[], &last, 2), Some((0, 4)));
        assert_eq!(changed_rows(&last, &last, 2), None);
        let mut new = last;
        new[9] = 1;
        assert_eq!(changed_rows(&last, &new, 2), Some((1, 1)));
        new[31] = 1;
        assert_eq!(changed_rows(&last, &new, 2), Some((1, 3)));
    }

    #[test]
    fn a_part_of_a_picture() {
        let picture = Picture {
            data: (0..32).collect(),
            size: (3, 2).into(),
            stride: 16,
        };
        let area = |x, y, w, h| Area::new((x, y).into(), (w, h).into());
        let part = picture.part(area(1, 1, 2, 1)).unwrap();
        assert_eq!(part, [20, 21, 22, 23, 24, 25, 26, 27]);
        assert!(picture.part(area(2, 0, 2, 1)).is_none());
    }
}
