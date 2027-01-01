//! The connection: a thread reads what the server says into the picture, and another one writes.

use std::io::{BufReader, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard};

use byo::Prop;
use byo_kit::tr;

use crate::clipboard::{self, Said};
use crate::decode::{Inflater, most_zrle, zrle};
use crate::picture::{Cursor, Picture, Rect, add};
use crate::transport::Transport;
use crate::wire::{self, Input};
use crate::{des, keys};

/// The largest picture, in pixels
const MOST_PIXELS: u64 = 128 << 20;

/// Raw pixels are taken in pieces of about this size, so that nobody waits for a slow network to look at the picture.
const PIECE: usize = 1 << 20;

mod encoding {
    pub const RAW: i32 = 0;
    pub const COPY: i32 = 1;
    pub const ZLIB: i32 = 6;
    pub const ZRLE: i32 = 16;
    // The rest isn't about pixels.
    pub const SIZE: i32 = -223;
    pub const LAST: i32 = -224;
    pub const CURSOR: i32 = -239;
    pub const POINTER_KIND: i32 = -257;
    pub const NUMBERED_KEYS: i32 = -258;
    pub const NAME: i32 = -307;
    pub const SCREENS: i32 = -308;
    pub const ALPHA_CURSOR: i32 = -314;
    pub const CLIPBOARD: i32 = 0xc0a1_e5ce_u32 as i32;
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Options {
    /// It is on the same computer, so pixels don't have to be compressed.
    pub is_local: bool,
    /// The server is QEMU, which does some things in its own way.
    pub is_qemu: bool,
    /// Text goes from one clipboard to the other, if someone asks for it.
    pub has_clipboard: bool,
}

/// Why there is no connection any more
#[derive(Debug, Clone, PartialEq)]
pub enum Problem {
    /// The server doesn't want us, with what it says about that.
    Refused(String),
    /// Nobody could sign in with that password.
    Password(String),
    /// It isn't RFB.
    Unknown,
    /// It only has ways to sign in that we don't know.
    Security,
    /// The connection has ended, with what the system says about that.
    Lost(String),
    /// What it says makes no sense.
    Broken(&'static str),
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::Refused(why) if !why.is_empty() => {
                f.write_str(&tr!("The connection was refused: {error}", error = why))
            }
            Self::Refused(_) => f.write_str(tr!("The connection was refused.")),
            Self::Password(why) if !why.is_empty() => {
                f.write_str(&tr!("Couldn’t sign in: {error}", error = why))
            }
            Self::Password(_) => f.write_str(tr!("Incorrect password")),
            Self::Unknown => f.write_str(tr!("The other side doesn’t use the VNC protocol.")),
            Self::Security => f.write_str(tr!(
                "The other side requires a way to sign in that isn’t supported."
            )),
            Self::Lost(why) if !why.is_empty() => {
                f.write_str(&tr!("The connection was lost: {error}", error = why))
            }
            Self::Lost(_) => f.write_str(tr!("The connection was closed.")),
            Self::Broken(what) => {
                // Translators: {error} is technical, and in English
                f.write_str(&tr!(
                    "The connection was closed because of invalid data: {error}",
                    error = what
                ))
            }
        }
    }
}

/// What happens. It comes from the thread that reads, so only pass it on.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// It needs a password, see [`Client::sign_in`].
    NeedsPassword,
    /// It works. The size comes separately.
    Connected {
        name: String,
    },
    Name(String),
    Size(u32, u32),
    /// There is something new in the picture. It is only said again once someone has looked.
    Picture,
    Cursor(Cursor),
    /// Only how far the pointer moves counts, for [`Client::push`], instead of where it is.
    IsRelative(bool),
    /// [`Client::resize`] works.
    CanResize,
    Bell,
    /// Whether the other side has text on its clipboard, which [`Client::ask_text`] gets
    HasText(bool),
    /// That text
    Text(String),
    /// The other side wants to have ours, see [`Client::give_text`].
    WantsText,
    /// The last one. `None` if [`Client::close`] was called.
    Closed(Option<Problem>),
}

/// A key that is held, so that it is released as what it was pressed as
struct Held {
    code: String,
    symbol: u32,
    number: Option<u32>,
}

/// What both threads and the client know
#[derive(Default)]
struct Shared {
    picture: Picture,
    has_numbers: AtomicBool,
    is_paused: AtomicBool,
    /// The server waits for us to want the next picture.
    is_owed: AtomicBool,
    is_closed: AtomicBool,
    has_extension: AtomicBool,
    can_resize: AtomicBool,
    /// The ID and flags of the first screen
    screen: Mutex<(u32, u32)>,
    /// Text of a server without the extension
    text: Mutex<Option<String>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

fn is(flag: &AtomicBool) -> bool {
    flag.load(Ordering::SeqCst)
}

fn set(flag: &AtomicBool, value: bool) {
    flag.store(value, Ordering::SeqCst);
}

type Say = Box<dyn Fn(Event) + Send + Sync>;

pub struct Client {
    out: Sender<Vec<u8>>,
    passwords: Sender<String>,
    shared: Arc<Shared>,
    say: Arc<Say>,
    held: Mutex<Vec<Held>>,
    end: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    options: Options,
}

impl Client {
    /// Start to talk. Nothing here waits: all that happens is said later.
    pub fn connect(
        transport: Transport,
        options: Options,
        say: impl Fn(Event) + Send + Sync + 'static,
    ) -> Self {
        let Transport {
            reader,
            writer,
            end,
        } = transport;
        let (out, messages) = mpsc::channel();
        let (passwords, given) = mpsc::channel();
        let shared = Arc::new(Shared::default());
        let say: Arc<Say> = Arc::new(Box::new(say));
        std::thread::spawn(move || write(writer, &messages));
        let mut session = Session {
            input: Input(Box::new(BufReader::with_capacity(1 << 16, reader))),
            out: out.clone(),
            passwords: given,
            shared: shared.clone(),
            say: say.clone(),
            options: options.clone(),
            zrle: Inflater::default(),
            zlib: Inflater::default(),
        };
        std::thread::spawn(move || {
            let problem = session.run().err();
            let problem = problem.filter(|_| !is(&session.shared.is_closed));
            (session.say)(Event::Closed(problem));
        });
        Self {
            out,
            passwords,
            shared,
            say,
            held: Mutex::new(Vec::new()),
            end: Mutex::new(Some(end)),
            options,
        }
    }

    /// If it is over, `Event::Closed` says so.
    fn send(&self, message: Vec<u8>) {
        let _ = self.out.send(message);
    }

    pub fn picture(&self) -> &Picture {
        &self.shared.picture
    }

    /// Only the first 8 characters count, and it is hardly protected on its way. Use another way to encrypt the connection.
    pub fn sign_in(&self, password: &str) {
        let _ = self.passwords.send(password.to_owned());
    }

    /// Nobody can see the picture, so nothing new is asked for.
    pub fn pause(&self, is_paused: bool) {
        set(&self.shared.is_paused, is_paused);
        if !is_paused && self.shared.is_owed.swap(false, Ordering::SeqCst) {
            self.send(wire::request(true, self.shared.picture.size()));
        }
    }

    /// Ask for another size, in pixels. The other side may do something else.
    pub fn resize(&self, width: u32, height: u32) {
        if !is(&self.shared.can_resize) {
            return;
        }
        let side = |side: u32| side.clamp(16, 16384) as u16;
        let (screen, flags) = *lock(&self.shared.screen);
        self.send(wire::resize((side(width), side(height)), screen, flags));
    }

    // -- Keys and pointers ----------------------------------------------------

    /// A key goes down, or is repeated. `key` and `code` are those of a `!keydown`.
    pub fn press(&self, key: &str, code: &str) {
        let mut held = lock(&self.held);
        let known = held.iter().position(|h| h.code == code);
        let at = known.unwrap_or_else(|| {
            held.push(Held {
                code: code.to_owned(),
                symbol: keys::symbol(key, code),
                number: keys::number(code),
            });
            held.len() - 1
        });
        self.key(true, &held[at]);
    }

    pub fn release(&self, code: &str) {
        let mut held = lock(&self.held);
        if let Some(at) = held.iter().position(|h| h.code == code) {
            self.key(false, &held.remove(at));
        }
    }

    /// All that are held, such as when the focus goes elsewhere
    pub fn release_all(&self) {
        for key in std::mem::take(&mut *lock(&self.held)) {
            self.key(false, &key);
        }
    }

    fn key(&self, is_down: bool, key: &Held) {
        match key.number.filter(|_| is(&self.shared.has_numbers)) {
            Some(number) => self.send(wire::numbered_key(is_down, key.symbol, number)),
            None if key.symbol != 0 => self.send(wire::key(is_down, key.symbol)),
            None => {}
        }
    }

    /// Text as if someone had typed it. What the other side doesn't have on its keyboard may get lost.
    pub fn type_text(&self, text: &str) {
        for symbol in text.chars().map(keys::symbol_of) {
            self.send(wire::key(true, symbol));
            self.send(wire::key(false, symbol));
        }
    }

    /// The pointer is somewhere, in pixels of the picture. See [`buttons`].
    pub fn point(&self, x: f64, y: f64, buttons: u8) {
        let (width, height) = self.shared.picture.size();
        let side = |at: f64, most: u32| at.clamp(0.0, f64::from(most.max(1) - 1)) as u16;
        self.send(wire::pointer(buttons, side(x, width), side(y, height)));
    }

    /// The same if only how far it moves counts
    pub fn push(&self, x: i32, y: i32, buttons: u8) {
        let side = |by: i32| (0x7fff + by.clamp(-0x7fff, 0x7fff)) as u16;
        self.send(wire::pointer(buttons, side(x), side(y)));
    }

    /// Steps of a wheel, to the right and down
    pub fn scroll(&self, (x, y): (f64, f64), buttons: u8, right: i32, down: i32) {
        let steps = [(down, 1 << 4, 1 << 3), (right, 1 << 6, 1 << 5)];
        for (steps, forward, back) in steps {
            let bit = if steps > 0 { forward } else { back };
            for _ in 0..steps.unsigned_abs().min(20) {
                self.point(x, y, buttons | bit);
                self.point(x, y, buttons);
            }
        }
    }

    // -- The clipboard --------------------------------------------------------

    /// Someone here has copied text, or there isn't any now. Only that is told, not what it is. The other side may want it
    /// then.
    pub fn has_text(&self, has_text: bool) {
        if !self.options.has_clipboard {
            return;
        }
        if is(&self.shared.has_extension) {
            self.send(clipboard::has(has_text));
        } else if has_text {
            // It can't ask, so it has to get it now.
            (self.say)(Event::WantsText);
        }
    }

    /// The answer to `WantsText`
    pub fn give_text(&self, text: &str) {
        if text.len() > clipboard::MOST {
            return;
        }
        self.send(match is(&self.shared.has_extension) {
            true => clipboard::give(text, self.options.is_qemu),
            false => clipboard::plain(text),
        });
    }

    /// `Event::Text` has it, if there is any.
    pub fn ask_text(&self) {
        if is(&self.shared.has_extension) {
            self.send(clipboard::wants());
        } else if let Some(text) = lock(&self.shared.text).clone() {
            (self.say)(Event::Text(text));
        }
    }

    /// End the connection. `Event::Closed` still comes.
    pub fn close(&self) {
        set(&self.shared.is_closed, true);
        if let Some(end) = lock(&self.end).take() {
            end();
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.close();
    }
}

/// Which buttons are held, from the prop `buttons` of our events
pub fn buttons(props: &[Prop]) -> u8 {
    let held = props.iter().find_map(|p| match p {
        Prop::Value { key, value } if key == "buttons" => value.parse::<f64>().ok(),
        _ => None,
    });
    let held = held.unwrap_or(0.0) as u32;
    // The right one is before the middle one there.
    u8::from(held & 1 != 0) | u8::from(held & 4 != 0) << 1 | u8::from(held & 2 != 0) << 2
}

fn write(mut writer: Box<dyn Write + Send>, messages: &Receiver<Vec<u8>>) {
    while let Ok(mut message) = messages.recv() {
        // What has come in the meantime goes together.
        for more in messages.try_iter().take(100) {
            message.extend(more);
        }
        if let Err(e) = writer.write_all(&message).and_then(|()| writer.flush()) {
            tracing::debug!("can't write any more: {e}");
            return;
        }
    }
}

struct Session {
    input: Input,
    out: Sender<Vec<u8>>,
    passwords: Receiver<String>,
    shared: Arc<Shared>,
    say: Arc<Say>,
    options: Options,
    /// Each has one stream for all of the connection.
    zrle: Inflater,
    zlib: Inflater,
}

impl Session {
    fn send(&self, message: Vec<u8>) {
        let _ = self.out.send(message);
    }

    fn say(&self, event: Event) {
        (self.say)(event);
    }

    fn run(&mut self) -> Result<(), Problem> {
        self.greet()?;
        // Others can be connected, too.
        self.send(vec![1]);
        let size = (self.input.u16()?.into(), self.input.u16()?.into());
        self.input.skip(16)?;
        let name = self.text()?;
        self.resize(size)?;
        self.say(Event::Connected { name });
        self.say(Event::Size(size.0, size.1));
        self.send(wire::pixel_format());
        self.send(wire::encodings(&self.encodings()));
        self.send(wire::request(false, size));
        loop {
            match self.input.u8()? {
                0 => self.update()?,
                // Colors of palettes, which we don't use
                1 => {
                    self.input.skip(3)?;
                    let count = self.input.u16()?;
                    self.input.skip(usize::from(count) * 6)?;
                }
                2 => self.say(Event::Bell),
                3 => self.cut_text()?,
                _ => return Err(Problem::Broken("an unknown message")),
            }
        }
    }

    /// The first ones count more.
    fn encodings(&self) -> Vec<i32> {
        let mut all = match self.options.is_local {
            true => vec![encoding::RAW, encoding::COPY, encoding::ZRLE],
            false => vec![
                encoding::ZRLE,
                encoding::COPY,
                encoding::ZLIB,
                encoding::RAW,
            ],
        };
        // QEMU mixes up the colors of those with alpha.
        all.extend((!self.options.is_qemu).then_some(encoding::ALPHA_CURSOR));
        all.extend([
            encoding::CURSOR,
            encoding::SCREENS,
            encoding::SIZE,
            encoding::LAST,
            encoding::NAME,
            encoding::NUMBERED_KEYS,
            encoding::POINTER_KIND,
        ]);
        all.extend(self.options.has_clipboard.then_some(encoding::CLIPBOARD));
        all
    }

    fn text(&mut self) -> Result<String, Problem> {
        let length = self.input.u32()? as usize;
        if length > 1 << 16 {
            return Err(Problem::Broken("too long a name"));
        }
        let text = self.input.bytes(length)?;
        Ok(String::from_utf8_lossy(&text).into_owned())
    }

    // -- The start ------------------------------------------------------------

    fn greet(&mut self) -> Result<(), Problem> {
        let mut version = [0; 12];
        self.input.fill(&mut version)?;
        let minor = version
            .strip_prefix(b"RFB ")
            .and_then(|v| std::str::from_utf8(v.get(4..7)?).ok()?.parse::<u32>().ok())
            .ok_or(Problem::Unknown)?;
        let minor = match minor {
            8.. => 8,
            7 => 7,
            _ => 3,
        };
        self.send(format!("RFB 003.{minor:03}\n").into_bytes());
        let kind = match minor {
            3 => match self.input.u32()? {
                0 => return Err(Problem::Refused(self.text()?)),
                kind => kind as u8,
            },
            _ => {
                let count = self.input.u8()?;
                if count == 0 {
                    return Err(Problem::Refused(self.text()?));
                }
                let kinds = self.input.bytes(count.into())?;
                let kind = [1, 2].into_iter().find(|k| kinds.contains(k));
                let kind = kind.ok_or(Problem::Security)?;
                self.send(vec![kind]);
                kind
            }
        };
        match kind {
            1 if minor < 8 => return Ok(()),
            1 => {}
            2 => {
                let mut challenge = [0; 16];
                self.input.fill(&mut challenge)?;
                self.say(Event::NeedsPassword);
                let password = self.passwords.recv();
                let password = password.map_err(|_| Problem::Lost(String::new()))?;
                self.send(des::answer(&password, challenge));
            }
            _ => return Err(Problem::Security),
        }
        if self.input.u32()? == 0 {
            return Ok(());
        }
        let why = if minor == 8 {
            self.text()?
        } else {
            String::new()
        };
        Err(match kind {
            2 => Problem::Password(why),
            _ => Problem::Refused(why),
        })
    }

    // -- The picture ----------------------------------------------------------

    fn resize(&self, size: (u32, u32)) -> Result<(), Problem> {
        if u64::from(size.0) * u64::from(size.1) > MOST_PIXELS {
            return Err(Problem::Broken("too large a picture"));
        }
        self.shared.picture.lock().resize(size);
        Ok(())
    }

    fn update(&mut self) -> Result<(), Problem> {
        self.input.skip(1)?;
        let count = self.input.u16()?;
        for _ in 0..count {
            let (x, y) = (self.input.u16()?, self.input.u16()?);
            let (width, height) = (self.input.u16()?, self.input.u16()?);
            let encoding = self.input.i32()?;
            if encoding == encoding::LAST {
                break;
            }
            let rect = Rect::new(x.into(), y.into(), width.into(), height.into());
            self.rect(rect, encoding)?;
        }
        let is_new = {
            let mut pixels = self.shared.picture.lock();
            let is_new = !pixels.damage.is_empty() && !pixels.is_told;
            pixels.is_told |= is_new;
            is_new
        };
        if is_new {
            self.say(Event::Picture);
        }
        self.want_more();
        Ok(())
    }

    /// Ask for what is new after this, unless nobody looks.
    fn want_more(&self) {
        set(&self.shared.is_owed, true);
        // If both see that at once, only one of them asks.
        if !is(&self.shared.is_paused) && self.shared.is_owed.swap(false, Ordering::SeqCst) {
            self.send(wire::request(true, self.shared.picture.size()));
        }
    }

    fn rect(&mut self, rect: Rect, encoding: i32) -> Result<(), Problem> {
        let is_pixels = matches!(
            encoding,
            encoding::RAW | encoding::COPY | encoding::ZLIB | encoding::ZRLE
        );
        if is_pixels {
            if !rect.fits(self.shared.picture.size()) {
                return Err(Problem::Broken("a part outside of the picture"));
            }
            self.pixels(rect, encoding)?;
            add(&mut self.shared.picture.lock().damage, rect);
            return Ok(());
        }
        let (width, height) = (rect.width, rect.height);
        match encoding {
            encoding::SIZE => self.new_size((width, height))?,
            encoding::SCREENS => {
                let count = self.input.u8()?;
                self.input.skip(3)?;
                for i in 0..count {
                    let id = self.input.u32()?;
                    self.input.skip(8)?;
                    let flags = self.input.u32()?;
                    if i == 0 {
                        *lock(&self.shared.screen) = (id, flags);
                    }
                }
                if !self.shared.can_resize.swap(true, Ordering::SeqCst) {
                    self.say(Event::CanResize);
                }
                // If our wish wasn't granted, the size is the old one.
                self.new_size((width, height))?;
            }
            encoding::NAME => {
                let name = self.text()?;
                self.say(Event::Name(name));
            }
            encoding::NUMBERED_KEYS => set(&self.shared.has_numbers, true),
            encoding::POINTER_KIND => self.say(Event::IsRelative(rect.x == 0)),
            encoding::CURSOR | encoding::ALPHA_CURSOR => {
                let cursor = self.cursor(rect, encoding)?;
                self.say(Event::Cursor(cursor));
            }
            _ => return Err(Problem::Broken("an unknown encoding")),
        }
        Ok(())
    }

    fn new_size(&self, size: (u32, u32)) -> Result<(), Problem> {
        if size != self.shared.picture.size() {
            self.resize(size)?;
            self.say(Event::Size(size.0, size.1));
        }
        Ok(())
    }

    fn pixels(&mut self, rect: Rect, encoding: i32) -> Result<(), Problem> {
        let stride = rect.width as usize * 4;
        match encoding {
            encoding::COPY => {
                let (x, y) = (self.input.u16()?.into(), self.input.u16()?.into());
                let from = Rect::new(x, y, rect.width, rect.height);
                let mut pixels = self.shared.picture.lock();
                if !from.fits(pixels.size) {
                    return Err(Problem::Broken("a part outside of the picture"));
                }
                pixels.copy((x, y), rect);
            }
            encoding::RAW if stride > 0 => {
                let most = (PIECE / stride).max(1) as u32;
                let mut y = 0;
                while y < rect.height {
                    let height = most.min(rect.height - y);
                    let rows = self.input.bytes(stride * height as usize)?;
                    let part = Rect::new(rect.x, rect.y + y, rect.width, height);
                    self.shared.picture.lock().put(part, &rows);
                    y += height;
                }
            }
            encoding::RAW => {}
            _ => {
                let length = self.input.u32()? as usize;
                let packed = self.input.bytes(length)?;
                if encoding == encoding::ZRLE {
                    let data = self.zrle.inflate(&packed, most_zrle(rect))?;
                    let rows = zrle(data, rect)?;
                    self.shared.picture.lock().put(rect, &rows);
                } else {
                    let all = stride * rect.height as usize;
                    let rows = self.zlib.inflate(&packed, all)?;
                    if rows.len() != all {
                        return Err(Problem::Broken("too little data for a picture"));
                    }
                    self.shared.picture.lock().put(rect, rows);
                }
            }
        }
        Ok(())
    }

    fn cursor(&mut self, rect: Rect, encoding: i32) -> Result<Cursor, Problem> {
        let (width, height) = (rect.width as usize, rect.height as usize);
        if width > 1024 || height > 1024 {
            return Err(Problem::Broken("too large a pointer"));
        }
        let mut bytes;
        if encoding == encoding::ALPHA_CURSOR {
            if self.input.i32()? != encoding::RAW {
                return Err(Problem::Broken("an unknown encoding"));
            }
            bytes = self.input.bytes(width * height * 4)?;
            // They come as red, green, blue and alpha, multiplied already.
            bytes.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
        } else {
            bytes = self.input.bytes(width * height * 4)?;
            let stride = width.div_ceil(8);
            let mask = self.input.bytes(stride * height)?;
            for (i, pixel) in bytes.chunks_exact_mut(4).enumerate() {
                let (x, y) = (i % width, i / width);
                match mask[y * stride + x / 8] >> (7 - x % 8) & 1 {
                    0 => pixel.fill(0),
                    _ => pixel[3] = 255,
                }
            }
        }
        Ok(Cursor {
            width: rect.width,
            height: rect.height,
            hot: (rect.x, rect.y),
            bytes,
        })
    }

    // -- The clipboard --------------------------------------------------------

    fn cut_text(&mut self) -> Result<(), Problem> {
        self.input.skip(3)?;
        let length = self.input.i32()?;
        let count = length.unsigned_abs() as usize;
        // Whoever has so much on the clipboard shouldn't lose the connection for it.
        if count > clipboard::MOST {
            return self.input.skip(count);
        }
        let data = self.input.bytes(count)?;
        if !self.options.has_clipboard {
            return Ok(());
        }
        if length >= 0 {
            *lock(&self.shared.text) = Some(clipboard::from_plain(&data));
            self.say(Event::HasText(count > 0));
            return Ok(());
        }
        match clipboard::parse(&data)? {
            Said::Hello => {
                set(&self.shared.has_extension, true);
                self.send(clipboard::hello());
            }
            Said::Wants => self.say(Event::WantsText),
            Said::Has(has) => self.say(Event::HasText(has)),
            Said::Text(text) => self.say(Event::Text(text)),
            // Whoever owns the clipboard has said so when that began.
            Said::Asks | Said::Other => {}
        }
        Ok(())
    }
}
