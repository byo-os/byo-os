//! Screens through KMS, with buffers that the CPU draws into.
//!
//! This uses what the oldest drivers have, too: `SETCRTC`, `PAGE_FLIP` and `DIRTYFB`, and not atomic commits. All drivers still
//! understand it.
//!
//! There are two ways to show a picture. Most GPUs read the memory all the time, so there are two buffers, and the kernel goes
//! from one to the other between two pictures. Others, such as those in virtual machines and on USB, only copy it when they
//! are told to. With a page flip, they would copy all of it, so they have a single buffer, and hear which parts are new.

use std::cell::Cell;
use std::collections::HashMap;
use std::io;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;

use bevy::log::{info, warn};
use bevy::math::UVec2;
use byo_raster::IRect;
use drm::buffer::{Buffer as _, DrmFourcc};
use drm::control::dumbbuffer::DumbBuffer;
use drm::control::{
    ClipRect, Device as _, Event, Mode as DrmMode, ModeTypeFlags, PageFlipFlags, connector, crtc,
    framebuffer,
};
use drm::{ClientCapability, Device as _, DriverCapability};

use super::head::{Clock, Hand, Head, Mode};
use super::session::Session;
use crate::software::output::{Fill, Format, Memory, Output};

/// Drivers that copy the picture to where it is shown, when they hear that it is new
const COPIES: &[&str] = &[
    "ast",
    "bochs",
    "bochs-drm",
    "cirrus",
    "cirrus-qemu",
    "evdi",
    "gm12u320",
    "gud",
    "hyperv_drm",
    "mgag200",
    "ofdrm",
    "qxl",
    "repaper",
    "simpledrm",
    "ssd130x",
    "udl",
    "vboxvideo",
    "virtio_gpu",
    "vmwgfx",
];

/// More parts than this aren't worth telling.
const MOST_CLIPS: usize = 64;

pub struct Card {
    pub path: PathBuf,
    /// `None` only while it is closed
    fd: Option<OwnedFd>,
    session: Session,
    driver: String,
    /// See [`COPIES`].
    copies: bool,
    /// How large the picture of a pointer has to be, or `None` if it can't show one
    pointer: Cell<Option<UVec2>>,
    /// How many bits it likes best
    depth: Option<u32>,
}

impl AsFd for Card {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.fd.as_ref().expect("it is open").as_fd()
    }
}

impl drm::Device for Card {}
impl drm::control::Device for Card {}

impl Drop for Card {
    fn drop(&mut self) {
        if let Some(fd) = self.fd.take() {
            self.session.close(fd);
        }
    }
}

/// The cards that there are, in the order in which the kernel has found them
pub fn cards() -> Vec<PathBuf> {
    let number = |path: &Path| {
        let name = path.file_name()?.to_str()?;
        name.strip_prefix("card")?.parse::<u32>().ok()
    };
    let all = std::fs::read_dir("/dev/dri").into_iter().flatten();
    let mut all: Vec<_> = all
        .flatten()
        .filter_map(|e| Some((number(&e.path())?, e.path())))
        .collect();
    all.sort();
    all.into_iter().map(|(_, path)| path).collect()
}

/// Something that is plugged in
#[derive(Clone)]
pub struct Plug {
    handle: connector::Handle,
    pub name: String,
    millimeters: Option<UVec2>,
    modes: Vec<DrmMode>,
    /// Which of those that there are can show something on it, by their number
    crtcs: Vec<usize>,
}

impl PartialEq for Plug {
    /// Whether it is the same screen, so nothing has to be done
    fn eq(&self, other: &Self) -> bool {
        self.handle == other.handle && self.modes == other.modes
    }
}

fn mode_of(mode: &DrmMode) -> Mode {
    let (width, height) = mode.size();
    let (htotal, vtotal) = (u64::from(mode.hsync().2), u64::from(mode.vsync().2));
    let exact = (u64::from(mode.clock()) * 1_000_000).checked_div(htotal * vtotal);
    let refresh = match exact {
        Some(refresh) if refresh > 0 => refresh as u32,
        _ => mode.vrefresh() * 1000,
    };
    Mode {
        size: UVec2::new(width.into(), height.into()),
        refresh,
    }
}

fn format_of(fourcc: u32) -> Option<Format> {
    Some(match DrmFourcc::try_from(fourcc).ok()? {
        DrmFourcc::Xrgb8888 => Format::Xrgb8888,
        DrmFourcc::Rgb888 => Format::Rgb888,
        DrmFourcc::Rgb565 => Format::Rgb565,
        DrmFourcc::Xrgb1555 => Format::Xrgb1555,
        DrmFourcc::C8 => Format::Indexed8,
        DrmFourcc::R8 => Format::Gray8,
        _ => return None,
    })
}

fn fourcc_of(format: Format) -> Option<DrmFourcc> {
    Some(match format {
        Format::Xrgb8888 => DrmFourcc::Xrgb8888,
        Format::Rgb888 => DrmFourcc::Rgb888,
        Format::Rgb565 => DrmFourcc::Rgb565,
        Format::Xrgb1555 => DrmFourcc::Xrgb1555,
        Format::Indexed8 => DrmFourcc::C8,
        Format::Gray8 => DrmFourcc::R8,
        Format::Packed { .. } | Format::Planar4 => return None,
    })
}

/// Give each screen one of those that send pictures. Those that it has now come first, so as little as possible changes, and
/// others only if everyone gets one that way. `can` has the numbers of those that are possible for each.
fn assign(can: &[Vec<usize>]) -> Vec<Option<usize>> {
    fn give(
        screen: usize,
        can: &[Vec<usize>],
        tried: &mut Vec<usize>,
        owners: &mut HashMap<usize, usize>,
    ) -> bool {
        for crtc in &can[screen] {
            if tried.contains(crtc) {
                continue;
            }
            tried.push(*crtc);
            let owner = owners.get(crtc).copied();
            if owner.is_none_or(|owner| give(owner, can, tried, owners)) {
                owners.insert(*crtc, screen);
                return true;
            }
        }
        false
    }
    let mut owners = HashMap::new();
    for screen in 0..can.len() {
        give(screen, can, &mut Vec::new(), &mut owners);
    }
    let of = |screen| owners.iter().find(|(_, s)| **s == screen).map(|(c, _)| *c);
    (0..can.len()).map(of).collect()
}

impl Card {
    pub fn open(path: &Path, session: Session) -> Result<Self, String> {
        let wrong = |e: io::Error| format!("{}: {e}", path.display());
        let fd = session.open(path).map_err(wrong)?;
        let mut card = Self {
            path: path.to_owned(),
            fd: Some(fd),
            session,
            driver: String::new(),
            copies: false,
            pointer: Cell::new(None),
            depth: None,
        };
        // libseat has done that already, and may not let us do it again.
        let _ = card.acquire_master_lock();
        card.resource_handles()
            .map_err(|e| format!("{} has no screens: {e}", path.display()))?;
        let can_draw = card.get_driver_capability(DriverCapability::DumbBuffer);
        if can_draw.unwrap_or(0) == 0 {
            return Err(format!("{} has no buffers for us", path.display()));
        }
        // Otherwise, it doesn't say which formats there are.
        let _ = card.set_client_capability(ClientCapability::UniversalPlanes, true);
        if let Ok(driver) = card.get_driver() {
            card.driver = driver.name().to_string_lossy().into_owned();
        }
        let copies = match std::env::var("BYO_KMS_COPIES").as_deref() {
            Ok("1") => true,
            Ok("0") => false,
            _ => COPIES.contains(&&*card.driver),
        };
        card.copies = copies;
        let side = |which| {
            let side = card.get_driver_capability(which).ok().filter(|s| *s > 0);
            side.unwrap_or(64).clamp(16, 1024) as u32
        };
        if std::env::var("BYO_KMS_POINTER").as_deref() != Ok("drawn") {
            let size = UVec2::new(
                side(DriverCapability::CursorWidth),
                side(DriverCapability::CursorHeight),
            );
            card.pointer.set(Some(size));
        }
        card.depth = card
            .get_driver_capability(DriverCapability::DumbPreferredDepth)
            .ok()
            .filter(|depth| *depth > 0)
            .map(|depth| depth as u32);
        info!(
            "{} ({}): {}",
            path.display(),
            card.driver,
            match card.copies {
                true => "the driver copies what is new",
                false => "two buffers",
            }
        );
        Ok(card)
    }

    /// Whether its driver still has it. Another one can have got the same path.
    pub fn is_there(&self) -> bool {
        let gone = |e: io::Error| e.raw_os_error() == Some(libc::ENODEV);
        self.path.exists() && !self.resource_handles().is_err_and(gone)
    }

    /// What is plugged in. With `is_probe`, the driver looks for it again, which can take long.
    pub fn plugs(&self, is_probe: bool) -> io::Result<Vec<Plug>> {
        let resources = self.resource_handles()?;
        let mut all = Vec::new();
        for handle in resources.connectors() {
            let Ok(info) = self.get_connector(*handle, is_probe) else {
                continue;
            };
            if info.state() == connector::State::Disconnected || info.modes().is_empty() {
                continue;
            }
            let current = info.current_encoder();
            let mut encoders = info.encoders().to_vec();
            encoders.sort_by_key(|e| Some(*e) != current);
            let mut crtcs = Vec::new();
            for encoder in encoders {
                let Ok(encoder) = self.get_encoder(encoder) else {
                    continue;
                };
                let mut possible: Vec<_> = resources
                    .filter_crtcs(encoder.possible_crtcs())
                    .into_iter()
                    .filter_map(|c| resources.crtcs().iter().position(|r| *r == c))
                    .collect();
                let now = encoder.crtc();
                possible.sort_by_key(|i| Some(resources.crtcs()[*i]) != now);
                crtcs.extend(possible);
            }
            let mut modes: Vec<DrmMode> = info.modes().to_vec();
            // They are sorted by size, but the screen may like another one best.
            modes.sort_by_key(|m| !m.mode_type().contains(ModeTypeFlags::PREFERRED));
            modes.retain(|m| !m.flags().contains(drm::control::ModeFlags::INTERLACE));
            if modes.is_empty() {
                modes = info.modes().to_vec();
            }
            let size = info.size().map(UVec2::from);
            all.push(Plug {
                handle: *handle,
                name: format!("{}-{}", info.interface().as_str(), info.interface_id()),
                millimeters: size.filter(|s| s.min_element() > 0),
                modes,
                crtcs,
            });
        }
        // Screens that are built in come first, and keep their place.
        let is_built_in = |name: &str| ["eDP", "LVDS", "DSI"].iter().any(|p| name.starts_with(p));
        all.sort_by_key(|p| !is_built_in(&p.name));
        Ok(all)
    }

    /// Which pictures it can show on a screen, by how good they are for it
    fn formats(&self, crtc: crtc::Handle) -> Vec<Format> {
        let find = || -> io::Result<Vec<Format>> {
            let resources = self.resource_handles()?;
            for plane in self.plane_handles()? {
                let info = self.get_plane(plane)?;
                let here = resources.filter_crtcs(info.possible_crtcs());
                if here.contains(&crtc) && self.is_main(plane) {
                    return Ok(info
                        .formats()
                        .iter()
                        .filter_map(|f| format_of(*f))
                        .collect());
                }
            }
            Ok(Vec::new())
        };
        let mut found = find().unwrap_or_default();
        if found.is_empty() {
            // All of them have these.
            found = vec![Format::Xrgb8888, Format::Rgb565];
        }
        if let Some(depth) = self.depth {
            let is_best = |f: &Format| match depth {
                24 | 32 => matches!(f, Format::Xrgb8888),
                depth => f.bits() == depth,
            };
            found.sort_by_key(|f| !is_best(f));
        }
        found.dedup();
        found
    }

    /// Whether a plane has the picture itself, and not the pointer or a video
    fn is_main(&self, plane: drm::control::plane::Handle) -> bool {
        const PRIMARY: u64 = 1;
        let Ok(props) = self.get_properties(plane) else {
            return false;
        };
        props.iter().any(|(id, value)| {
            let info = self.get_property(*id);
            *value == PRIMARY && info.is_ok_and(|i| i.name().to_bytes() == b"type")
        })
    }

    /// A screen for each of these, as long as the card has enough for them
    pub fn heads(self: &Rc<Self>, plugs: &[Plug], used: &[crtc::Handle]) -> Vec<KmsHead> {
        let Ok(resources) = self.resource_handles() else {
            return Vec::new();
        };
        let crtcs = resources.crtcs();
        let free = |plug: &Plug| {
            let mut free = plug.crtcs.clone();
            free.retain(|i| !used.contains(&crtcs[*i]));
            free
        };
        let can: Vec<_> = plugs.iter().map(free).collect();
        let mut heads = Vec::new();
        for (plug, crtc) in plugs.iter().zip(assign(&can)) {
            match crtc {
                Some(crtc) => heads.push(KmsHead::new(self.clone(), plug.clone(), crtcs[crtc])),
                None => warn!(
                    "{} can't show more screens, such as {}",
                    self.driver, plug.name
                ),
            }
        }
        heads
    }

    /// Which of them have got their picture
    pub fn flipped(&self) -> Vec<crtc::Handle> {
        let Ok(events) = self.receive_events() else {
            return Vec::new();
        };
        let crtc = |event| match event {
            Event::PageFlip(event) => Some(event.crtc),
            _ => None,
        };
        events.filter_map(crtc).collect()
    }

    /// The pointer that the screen shows by itself. Newer programs use a plane for it, but old drivers only have this.
    #[allow(deprecated)]
    fn show_hand(
        &self,
        crtc: crtc::Handle,
        picture: Option<&DumbBuffer>,
        hotspot: (i32, i32),
    ) -> io::Result<()> {
        self.set_cursor2(crtc, picture, hotspot)
            .or_else(|_| self.set_cursor(crtc, picture))
    }

    #[allow(deprecated)]
    fn move_hand(&self, crtc: crtc::Handle, corner: (i32, i32)) -> io::Result<()> {
        self.move_cursor(crtc, corner)
    }

    pub fn leave(&self) {
        let _ = self.release_master_lock();
    }

    pub fn enter(&self) {
        let _ = self.acquire_master_lock();
    }
}

/// Memory that the kernel shows
struct Buffer {
    card: Rc<Card>,
    dumb: Option<DumbBuffer>,
    /// The pointer doesn't need one.
    frame: Option<framebuffer::Handle>,
    start: *mut u8,
    length: usize,
    stride: usize,
    /// Which picture is in it, or 0
    number: u64,
}

impl Buffer {
    fn new(card: &Rc<Card>, size: UVec2, fourcc: DrmFourcc) -> io::Result<Self> {
        let bits = match fourcc {
            DrmFourcc::Argb8888 | DrmFourcc::Xrgb8888 => 32,
            DrmFourcc::Rgb888 => 24,
            DrmFourcc::Rgb565 | DrmFourcc::Xrgb1555 => 16,
            _ => 8,
        };
        let dumb = card.create_dumb_buffer((size.x, size.y), fourcc, bits)?;
        let (stride, handle) = (dumb.pitch() as usize, dumb.handle());
        let mut new = Self {
            card: card.clone(),
            dumb: Some(dumb),
            frame: None,
            start: std::ptr::null_mut(),
            length: stride * size.y as usize,
            stride,
            number: 0,
        };
        let map = drm_ffi::mode::dumbbuffer::map(card.as_fd(), handle.into(), 0, 0)?;
        // SAFETY: A new part of memory, which nobody else has.
        let start = unsafe {
            libc::mmap64(
                std::ptr::null_mut(),
                new.length,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                card.as_fd().as_raw_fd(),
                map.offset as _,
            )
        };
        if start == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        new.start = start.cast();
        new.bytes().fill(0);
        Ok(new)
    }

    /// One that can be on a screen
    fn for_screen(card: &Rc<Card>, size: UVec2, format: Format) -> io::Result<Self> {
        let fourcc = fourcc_of(format).ok_or_else(|| io::Error::other("no such format"))?;
        let mut new = Self::new(card, size, fourcc)?;
        let dumb = new.dumb.as_ref().expect("it was just made");
        let bits = format.bits();
        let depth = match format {
            Format::Xrgb8888 => 24,
            Format::Xrgb1555 => 15,
            _ => bits,
        };
        // The old way first, as the oldest drivers only know that. It doesn't know gray.
        let old = match format {
            Format::Gray8 => Err(io::Error::other("only the new way")),
            _ => card.add_framebuffer(dumb, depth, bits),
        };
        let frame = old.or_else(|_| {
            card.add_planar_framebuffer(&Planar(dumb, size), drm::control::FbCmd2Flags::empty())
        })?;
        new.frame = Some(frame);
        Ok(new)
    }

    fn bytes(&mut self) -> &mut [u8] {
        // SAFETY: It is that long, and ours as long as the buffer is there.
        unsafe { std::slice::from_raw_parts_mut(self.start, self.length) }
    }
}

/// The same buffer, for the new way to show one
struct Planar<'a>(&'a DumbBuffer, UVec2);

impl drm::buffer::PlanarBuffer for Planar<'_> {
    fn size(&self) -> (u32, u32) {
        self.1.into()
    }

    fn format(&self) -> DrmFourcc {
        self.0.format()
    }

    fn modifier(&self) -> Option<drm::buffer::DrmModifier> {
        None
    }

    fn pitches(&self) -> [u32; 4] {
        [self.0.pitch(), 0, 0, 0]
    }

    fn handles(&self) -> [Option<drm::buffer::Handle>; 4] {
        [Some(self.0.handle()), None, None, None]
    }

    fn offsets(&self) -> [u32; 4] {
        [0; 4]
    }
}

impl Drop for Buffer {
    fn drop(&mut self) {
        if !self.start.is_null() {
            // SAFETY: Nobody has it any more.
            unsafe { libc::munmap(self.start.cast(), self.length) };
        }
        if let Some(frame) = self.frame {
            let _ = self.card.destroy_framebuffer(frame);
        }
        if let Some(dumb) = self.dumb.take() {
            let _ = self.card.destroy_dumb_buffer(dumb);
        }
    }
}

pub struct KmsHead {
    card: Rc<Card>,
    pub plug: Plug,
    pub crtc: crtc::Handle,
    modes: Vec<Mode>,
    /// Which of them it shows
    mode: usize,
    formats: Vec<Format>,
    format: Format,
    /// The one that is shown last
    buffers: Vec<Buffer>,
    /// How many pictures there have been
    count: u64,
    clock: Clock,
    /// What is on the screen isn't ours.
    is_lost: bool,
    is_away: bool,
    /// The kernel can't go from one buffer to another here.
    never_flips: bool,
    colors: Vec<u32>,
    hand: Hand,
    /// Pictures of the pointer: the one that is shown, and one that can be drawn into
    hands: Vec<Buffer>,
}

impl KmsHead {
    fn new(card: Rc<Card>, plug: Plug, crtc: crtc::Handle) -> Self {
        let formats = card.formats(crtc);
        Self {
            modes: plug.modes.iter().map(mode_of).collect(),
            mode: 0,
            format: formats[0],
            formats,
            buffers: Vec::new(),
            count: 0,
            clock: Clock::Ready,
            is_lost: true,
            is_away: false,
            never_flips: false,
            colors: Vec::new(),
            hand: None,
            hands: Vec::new(),
            card,
            plug,
            crtc,
        }
    }

    /// Whether the kernel goes from one buffer to another
    fn flips(&self) -> bool {
        !self.card.copies && !self.never_flips
    }

    /// The colors of a palette, or else each number for itself, which is how it was before someone had one
    fn send_colors(&self) -> io::Result<()> {
        let length = self.card.get_crtc(self.crtc)?.gamma_length() as usize;
        if length == 0 {
            return Ok(());
        }
        let ramps = ramps(&self.colors, length);
        self.card
            .set_gamma(self.crtc, &ramps[0], &ramps[1], &ramps[2])
    }

    /// The pointer as the screen shows it by itself
    fn show_hand(&mut self, is_new: bool) -> io::Result<()> {
        let Some((pointer, at)) = self.hand.clone() else {
            return self.card.show_hand(self.crtc, None, (0, 0));
        };
        let Some(size) = self.card.pointer.get() else {
            return Ok(());
        };
        let corner = at - pointer.hotspot.as_ivec2();
        if is_new {
            if self.hands.len() < 2 {
                self.hands
                    .push(Buffer::new(&self.card, size, DrmFourcc::Argb8888)?);
            } else {
                // Not the one that is shown
                self.hands.swap(0, 1);
            }
            let buffer = self.hands.last_mut().expect("there is one now");
            let stride = buffer.stride;
            draw_hand(&pointer, buffer.bytes(), stride);
            let dumb = buffer.dumb.as_ref().expect("it is there until the end");
            let hotspot = (pointer.hotspot.x as i32, pointer.hotspot.y as i32);
            self.card.show_hand(self.crtc, Some(dumb), hotspot)?;
        }
        self.card.move_hand(self.crtc, (corner.x, corner.y))
    }

    /// Whether the screen can show the pointer by itself
    fn has_own_hand(&self) -> bool {
        // The palette would change its colors.
        let fits = |size: UVec2| match &self.hand {
            Some((pointer, _)) => pointer.size.cmple(size).all(),
            None => true,
        };
        self.format.colors().is_none() && self.card.pointer.get().is_some_and(fits)
    }

    fn update_hand(&mut self, is_new: bool) {
        if self.is_away || self.is_lost {
            // It comes with the picture.
            return;
        }
        let result = match self.has_own_hand() {
            true => self.show_hand(is_new),
            false => self.card.show_hand(self.crtc, None, (0, 0)),
        };
        if let Err(e) = result
            && self.card.pointer.take().is_some()
        {
            info!("the pointer is drawn into the picture: {e}");
            let _ = self.card.show_hand(self.crtc, None, (0, 0));
            self.hands.clear();
        }
    }

    fn set_mode(&mut self, frame: framebuffer::Handle) -> Result<(), String> {
        let mode = self.plug.modes[self.mode];
        self.card
            .set_crtc(
                self.crtc,
                Some(frame),
                (0, 0),
                &[self.plug.handle],
                Some(mode),
            )
            .map_err(|e| format!("{} at {}: {e}", self.plug.name, self.modes[self.mode]))?;
        self.is_lost = false;
        if let Err(e) = self.send_colors() {
            // Only few drivers have that, and only a palette needs it.
            if !self.colors.is_empty() {
                warn!("{} doesn't take colors: {e}", self.plug.name);
            }
        }
        self.update_hand(true);
        Ok(())
    }
}

/// The picture of a pointer into memory for it, whose rest is empty
fn draw_hand(pointer: &crate::pointer::Pointer, to: &mut [u8], stride: usize) {
    to.fill(0);
    let rows = pointer.pixels.chunks_exact(pointer.size.x as usize * 4);
    for (from, to) in rows.zip(to.chunks_exact_mut(stride)) {
        let pixels = from.as_chunks::<4>().0.iter();
        for (from, to) in pixels.zip(to.as_chunks_mut::<4>().0) {
            let [r, g, b, a] = *from;
            *to = [b, g, r, a];
        }
    }
}

/// How much red, green and blue there is for each number. Without colors, as much as the number says.
fn ramps(colors: &[u32], length: usize) -> [Vec<u16>; 3] {
    let most = length.max(2) as u32 - 1;
    let of = |shift: u32| {
        let value = |i: usize| match colors.is_empty() {
            true => (i as u32 * 0xffff / most) as u16,
            false => {
                let color = colors.get(i).copied().unwrap_or(0);
                (color >> shift & 0xff) as u16 * 0x101
            }
        };
        (0..length).map(value).collect()
    };
    [of(16), of(8), of(0)]
}

/// What has changed, for the kernel
fn clips(damage: &[IRect]) -> Vec<ClipRect> {
    let clip = |r: &IRect| {
        let edge = |v: i32| v.clamp(0, i32::from(u16::MAX)) as u16;
        ClipRect::new(edge(r.x0), edge(r.y0), edge(r.x1), edge(r.y1))
    };
    match damage.len() {
        0..=MOST_CLIPS => damage.iter().map(clip).collect(),
        _ => vec![clip(&damage.iter().fold(IRect::EMPTY, |a, b| a.union(b)))],
    }
}

impl Output for KmsHead {
    fn format(&self) -> Format {
        self.format
    }

    fn show(&mut self, size: UVec2, fill: &mut Fill) -> Result<(), String> {
        let mode = self.modes[self.mode];
        if self.is_away {
            return Ok(());
        }
        if size != mode.size {
            return Err(format!("{} has {mode}, not {size}", self.plug.name));
        }
        let count = if self.flips() { 2 } else { 1 };
        self.buffers.truncate(count);
        if self.buffers.len() < count {
            let new = Buffer::for_screen(&self.card, size, self.format)
                .map_err(|e| format!("{}: no memory for {mode}: {e}", self.plug.name))?;
            self.buffers.insert(0, new);
        }
        // The one that was shown longest ago
        let buffer = &mut self.buffers[0];
        let age = match buffer.number {
            0 => 0,
            number => (self.count + 1 - number) as usize,
        };
        let stride = buffer.stride;
        let bytes = buffer.bytes();
        let damage = fill(Memory { bytes, stride, age });
        self.count += 1;
        buffer.number = self.count;
        let frame = buffer.frame.expect("it is for a screen");
        self.buffers.rotate_left(1);

        let now = Instant::now();
        if self.is_lost {
            self.set_mode(frame)?;
            self.clock = Clock::Until(now + mode.interval());
            if self.flips() {
                return Ok(());
            }
        }
        if self.flips() {
            match self
                .card
                .page_flip(self.crtc, frame, PageFlipFlags::EVENT, None)
            {
                Ok(()) => {
                    self.clock = Clock::Flips(now);
                    return Ok(());
                }
                Err(e) if e.raw_os_error() == Some(libc::EBUSY) => {
                    return Err(format!("{}: {e}", self.plug.name));
                }
                Err(e) => {
                    info!("{} can't flip pages: {e}", self.plug.name);
                    self.never_flips = true;
                    self.buffers.drain(..1);
                    self.set_mode(frame)?;
                }
            }
        }
        self.clock = Clock::Until(now + mode.interval());
        match self.card.dirty_framebuffer(frame, &clips(&damage)) {
            // Those that don't need it don't have it.
            Err(e) if !matches!(e.raw_os_error(), Some(libc::ENOSYS | libc::EINVAL)) => {
                Err(format!("{}: {e}", self.plug.name))
            }
            _ => Ok(()),
        }
    }

    fn is_ready(&self) -> Option<bool> {
        Some(!self.is_away && self.clock.left(Instant::now()).is_none())
    }

    fn is_lost(&self) -> bool {
        self.is_lost
    }

    fn set_palette(&mut self, first: usize, colors: &[u32]) -> Result<(), String> {
        if self.colors.len() < first + colors.len() {
            self.colors.resize(first + colors.len(), 0);
        }
        self.colors[first..first + colors.len()].copy_from_slice(colors);
        if self.is_away || self.is_lost {
            return Ok(());
        }
        self.send_colors().map_err(|e| e.to_string())
    }

    fn pointer(&self) -> Hand {
        self.hand.clone().filter(|_| !self.has_own_hand())
    }
}

impl Head for KmsHead {
    fn name(&self) -> &str {
        &self.plug.name
    }

    fn millimeters(&self) -> Option<UVec2> {
        self.plug.millimeters
    }

    fn modes(&self) -> &[Mode] {
        &self.modes
    }

    fn mode(&self) -> Mode {
        self.modes[self.mode]
    }

    fn formats(&self) -> &[Format] {
        &self.formats
    }

    fn change(&mut self, mode: Mode, format: Format) -> Result<(), String> {
        let wanted = mode
            .find(&self.modes)
            .ok_or_else(|| format!("{} can't show {mode}", self.plug.name))?;
        if !self.formats.contains(&format) {
            return Err(format!("{} can't show {format:?}", self.plug.name));
        }
        if (wanted, format) == (self.mode, self.format) && !self.is_lost {
            return Ok(());
        }
        // Whether that works is only clear once it is shown, so the old picture stays until then.
        let size = self.modes[wanted].size;
        let new = Buffer::for_screen(&self.card, size, format)
            .map_err(|e| format!("{}: no memory for {mode}: {e}", self.plug.name))?;
        let old = (self.mode, self.format, std::mem::take(&mut self.colors));
        (self.mode, self.format) = (wanted, format);
        if !self.is_away
            && let Err(e) = self.set_mode(new.frame.expect("it is for a screen"))
        {
            (self.mode, self.format, self.colors) = old;
            return Err(e);
        }
        self.buffers = vec![new];
        self.clock = Clock::Ready;
        // All has to be drawn into it, but the screen is ours already.
        self.is_lost = true;
        Ok(())
    }

    fn clock(&self) -> Clock {
        self.clock
    }

    fn flipped(&mut self) {
        self.clock = Clock::Ready;
    }

    fn set_pointer(&mut self, hand: Hand) {
        let is_other = match (&self.hand, &hand) {
            (Some(a), Some(b)) => !std::sync::Arc::ptr_eq(&a.0, &b.0),
            (None, None) => return,
            _ => true,
        };
        let has_moved = self.hand.as_ref().map(|h| h.1) != hand.as_ref().map(|h| h.1);
        self.hand = hand;
        if is_other || has_moved {
            self.update_hand(is_other);
        }
    }

    fn leave(&mut self) {
        self.is_away = true;
        self.clock = Clock::Ready;
    }

    fn enter(&mut self) {
        self.is_away = false;
        self.is_lost = true;
        self.buffers.iter_mut().for_each(|b| b.number = 0);
    }
}

impl Drop for KmsHead {
    fn drop(&mut self) {
        if !self.is_away && !self.is_lost {
            let _ = self.card.show_hand(self.crtc, None, (0, 0));
            let _ = self.card.set_crtc(self.crtc, None, (0, 0), &[], None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_many_screens_as_possible() {
        // Each keeps what it has, which comes first.
        assert_eq!(assign(&[vec![1, 0], vec![0, 1]]), [Some(1), Some(0)]);
        // The first one gives way.
        assert_eq!(assign(&[vec![0, 1], vec![0]]), [Some(1), Some(0)]);
        assert_eq!(assign(&[vec![0], vec![0]]).iter().flatten().count(), 1);
        let three = assign(&[vec![0, 1], vec![1, 2], vec![0]]);
        assert_eq!(three, [Some(1), Some(2), Some(0)]);
        assert_eq!(assign(&[vec![]]), [None]);
        assert!(assign(&[]).is_empty());
    }

    #[test]
    fn colors_for_numbers() {
        let plain = ramps(&[], 256);
        assert_eq!((plain[0][0], plain[1][1], plain[2][255]), (0, 257, 0xffff));
        let few = ramps(&[0xff_8000, 0x00_00ff], 4);
        assert_eq!(few[0], [0xffff, 0, 0, 0]);
        assert_eq!(few[1], [0x8080, 0, 0, 0]);
        assert_eq!(few[2], [0, 0xffff, 0, 0]);
    }

    #[test]
    fn many_parts_become_one() {
        let parts = |n: i32| -> Vec<_> {
            (0..n)
                .map(|i| IRect::new(i, 2 * i, i + 1, 2 * i + 1))
                .collect()
        };
        assert_eq!(clips(&parts(3)).len(), 3);
        let all = clips(&parts(100));
        assert_eq!(all.len(), 1);
        let (min, max) = ((all[0].x1(), all[0].y1()), (all[0].x2(), all[0].y2()));
        assert_eq!((min, max), ((0, 0), (100, 199)));
    }

    #[test]
    fn a_pointer_for_the_screen() {
        let pointer = crate::pointer::Pointer {
            size: UVec2::new(2, 1),
            hotspot: UVec2::new(1, 0),
            pixels: vec![1, 2, 3, 4, 5, 6, 7, 8],
        };
        let mut memory = vec![9; 2 * 12];
        draw_hand(&pointer, &mut memory, 12);
        assert_eq!(memory[..12], [3, 2, 1, 4, 7, 6, 5, 8, 0, 0, 0, 0]);
        assert_eq!(memory[12..], [0; 12]);
    }
}
