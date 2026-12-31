//! The connection to another computer with BYO/OS. A thread of its own reads what comes, and has the picture ready.

use std::io::{BufReader, Read};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::process::{Child, Command};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use byo::Prop;
use byo_kit::props::{get, number};
use byo_peers::Error;
use byo_remote::screens::{Choice, FromHost, FromViewer, is_input};
use byo_remote_frames::decoder::Decoder;
use byo_remote_frames::link::Link;
use byo_remote_frames::memory::Frames;
use byo_remote_frames::messages::{
    Clip, Message as _, Pointer, State, ToHost, ToViewer, wait_for_greeting,
};
use byo_remote_objects::near::{self, Nested};
use byo_remote_objects::{VERSION, wire};

use crate::ssh::{Errors, NO_HOST, Why};
use crate::thumb::Thumb;

/// The compositor may still read memory of a screen that has another size now.
const GRACE: Duration = Duration::from_secs(2);

/// What `byo-remote-host` calls the screen of a session
const SCREEN: &str = "remote-screen:remote";

pub enum News {
    /// To a linked device, where this comes first
    Open(Box<Ours>),
    /// People there are asked, before anything else can come.
    Asking,
    /// Where keys and pointers go from now on, or why they can't
    Control(Result<Link, Error>),
    /// All that can be shown, and the ID of the one that is
    Screens(Vec<Choice>, String),
    State(State),
    Shows(Shows),
    Pointer(Pointer),
    Clip(Clip),
    Latency(Duration),
    /// The other side has a newer version of BYO/OS, so it sends pictures instead of objects.
    Older,
    /// Objects can't be shown here after all, so pictures have to do.
    OnlyPictures,
    /// The last one
    Gone(Why),
}

/// Something new to see
pub struct Shows {
    /// Each size has another number, up to 4095, and a `buffer` of its own.
    pub number: u32,
    /// In logical pixels of the other screen
    pub size: (f64, f64),
    /// Of the `buffer`
    pub props: Vec<Prop>,
}

struct Canvas {
    number: u32,
    scale: f64,
    decoder: Decoder,
    frames: Frames,
}

impl Canvas {
    fn shows(&self, props: Vec<Prop>) -> Shows {
        let (width, height) = self.decoder.size();
        Shows {
            number: self.number,
            size: (width as f64 / self.scale, height as f64 / self.scale),
            props,
        }
    }
}

/// What the compositor for the objects of a session has drawn
struct Drawn {
    nested: Nested,
    number: u32,
    props: Vec<Prop>,
}

impl Drawn {
    fn shows(&mut self, props: Vec<Prop>) -> Shows {
        // Another size has other memory.
        let is_same = |name| get(&self.props, name) == get(&props, name);
        if !["path", "width", "height", "scale"]
            .into_iter()
            .all(is_same)
        {
            self.number = self.number % 4095 + 1;
        }
        self.props = props;
        let side = |name| number(&self.props, name).unwrap_or(1.0);
        let scale = side("scale").max(0.25);
        Shows {
            number: self.number,
            size: (side("width") / scale, side("height") / scale),
            props: self.props.clone(),
        }
    }

    fn thumb(&self) -> Option<Thumb> {
        let side = |name| number(&self.props, name).map(|n| n as usize);
        let size = (side("width")?, side("height")?);
        let bytes = size.0.checked_mul(size.1)?.checked_mul(4)?;
        let pixels = byo::memory::read(get(&self.props, "path")?, bytes as u64).ok()?;
        let pixels = pixels.as_chunks::<4>().0;
        let is_whole = pixels.len() == size.0 * size.1;
        is_whole.then(|| Thumb::of(size, |at| u32::from_le_bytes(pixels[at])))?
    }
}

type Shared<T> = Arc<Mutex<Option<T>>>;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

pub type Tell = Arc<dyn Fn(News) + Send + Sync>;

pub struct Ours {
    link: Link,
    /// Linked devices have a stream of their own for keys and pointers.
    control: Option<Link>,
    tell: Tell,
    canvas: Shared<Canvas>,
    drawn: Shared<Drawn>,
    child: Shared<Child>,
    began: Instant,
}

impl Ours {
    /// `start` is the first message to the other side. `tell` always hears [`News::Gone`] at last, unless this is an error.
    pub fn start(mut command: Command, start: ToHost, tell: Tell) -> Result<Self, Why> {
        let mut child = command.spawn().map_err(|e| {
            tracing::error!("can't start ssh: {e}");
            Why::NoSsh
        })?;
        let pipes = (child.stdin.take(), child.stdout.take(), child.stderr.take());
        let (Some(stdin), Some(stdout), Some(stderr)) = pipes else {
            return Err(Why::Other);
        };
        let errors = Errors::default();
        errors.collect(stderr);
        let own = Self {
            link: Link::new(stdin, || ()),
            control: None,
            tell: tell.clone(),
            canvas: Arc::default(),
            drawn: Arc::default(),
            child: Arc::new(Mutex::new(Some(child))),
            began: Instant::now(),
        };
        let child = own.child.clone();
        let mut reader = Reader {
            link: own.link.clone(),
            canvas: own.canvas.clone(),
            drawn: own.drawn.clone(),
            began: own.began,
            tell,
        };
        std::thread::spawn(move || {
            let mut input = BufReader::with_capacity(1 << 16, stdout);
            let why = match reader.run(&mut input, &start) {
                Ok(()) => None,
                Err(said) if said.contains(NO_HOST) => Some(Why::NoHost),
                Err(said) => {
                    if !said.is_empty() {
                        tracing::warn!("the other computer has said instead: {said}");
                    }
                    None
                }
            };
            reader.link.close();
            end(&child);
            let errors = errors.text();
            tracing::info!("ssh has ended: {}", errors.trim());
            (reader.tell)(News::Gone(why.unwrap_or_else(|| Why::read(&errors))));
        });
        Ok(own)
    }

    /// The same over a stream, in this thread. It returns when that has ended. `tell` hears [`News::Open`] first.
    pub fn over(stream: UnixStream, start: ToHost, tell: Tell) {
        let streams = stream
            .try_clone()
            .and_then(|a| Ok((a, stream.try_clone()?)));
        let (writer, end) = match streams {
            Ok(streams) => streams,
            Err(e) => {
                tracing::error!("can't use the stream: {e}");
                return tell(News::Gone(Why::Other));
            }
        };
        // Once nothing can be written, reading ends as well.
        let link = Link::new(writer, move || drop(end.shutdown(Shutdown::Both)));
        let own = Self {
            link: link.clone(),
            control: None,
            tell: tell.clone(),
            canvas: Arc::default(),
            drawn: Arc::default(),
            child: Arc::default(),
            began: Instant::now(),
        };
        let mut reader = Reader {
            link,
            canvas: own.canvas.clone(),
            drawn: own.drawn.clone(),
            began: own.began,
            tell,
        };
        // If the window is gone, this ends it.
        (reader.tell)(News::Open(Box::new(own)));
        let mut input = BufReader::with_capacity(1 << 16, stream);
        if reader.run(&mut input, &start).is_err() {
            tracing::warn!("the other device has another version, or was too slow");
        }
        reader.link.close();
        (reader.tell)(News::Gone(Why::Linked(Error::Lost)));
    }

    pub fn send(&self, message: &ToHost) {
        if is_input(message)
            && let Some(drawn) = lock(&self.drawn).as_ref()
        {
            return drawn.nested.act(message);
        }
        match &self.control {
            Some(control) if is_input(message) => control.send(message),
            _ => self.link.send(message),
        }
    }

    pub fn choose(&self, screen: &str) {
        self.link.send(&FromViewer::Choose(screen.to_owned()));
    }

    /// Send keys and pointers there. Without it, they go nowhere at a linked device.
    pub fn set_control(&mut self, control: Option<Link>) {
        if let Some(old) = std::mem::replace(&mut self.control, control) {
            old.close();
        }
    }

    pub fn has_control(&self) -> bool {
        self.control.is_some()
    }

    /// Something is still pressed, see [`HOLDING`](byo_remote::screens::HOLDING).
    pub fn hold(&self) {
        if let Some(control) = &self.control {
            control.send(&ToHost::Ping(0));
        }
    }

    pub fn send_clips(&self, clips: Vec<Clip>) {
        for clip in clips {
            match &clip {
                Clip::Data { .. } => self.link.send_later(&ToHost::Clip(clip)),
                _ => self.link.send(&ToHost::Clip(clip)),
            }
        }
    }

    /// How long an answer takes comes as [`News::Latency`].
    pub fn ping(&self) {
        self.link
            .send(&ToHost::Ping(self.began.elapsed().as_micros() as u64));
    }

    /// `.release` of the `buffer` with this number. If something new could be shown only now, that comes as [`News::Shows`],
    /// as an older picture can still be on its way there.
    pub fn released(&self, number: u32, props: &[Prop]) {
        if let Some(drawn) = lock(&self.drawn).as_ref() {
            // It waits until that was read before it uses other memory, so it can only be about this.
            if drawn.number == number {
                drawn.nested.released(props);
            }
            return;
        }
        let mut canvas = lock(&self.canvas);
        let Some(canvas) = canvas.as_mut().filter(|c| c.number == number) else {
            return;
        };
        if canvas.frames.released(props)
            && let Some(props) = canvas.frames.show(canvas.decoder.pixels(), &[])
        {
            (self.tell)(News::Shows(canvas.shows(props)));
        }
    }

    /// What it looks like now
    pub fn thumb(&self) -> Option<Thumb> {
        if let Some(drawn) = lock(&self.drawn).as_ref() {
            return drawn.thumb();
        }
        let canvas = lock(&self.canvas);
        let decoder = &canvas.as_ref()?.decoder;
        let pixels = decoder.pixels();
        Thumb::of(decoder.size(), |at| pixels[at])
    }

    /// End the connection. What was sent is still written first, if that takes no time.
    pub fn close(&self) {
        self.link.close();
        if let Some(control) = &self.control {
            control.close();
        }
        if lock(&self.child).is_none() {
            return;
        }
        let child = self.child.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(500));
            end(&child);
        });
    }
}

impl Drop for Ours {
    fn drop(&mut self) {
        self.close();
        if let Some(old) = lock(&self.canvas).take() {
            keep(old);
        }
        if let Some(old) = lock(&self.drawn).take() {
            keep(old);
        }
    }
}

/// It is only killed if it is still there.
fn end(child: &Mutex<Option<Child>>) {
    if let Some(mut child) = lock(child).take() {
        let _ = child.kill();
        let _ = child.wait();
    }
}

fn keep(old: impl Send + 'static) {
    std::thread::spawn(move || {
        std::thread::sleep(GRACE);
        drop(old);
    });
}

struct Reader {
    link: Link,
    canvas: Shared<Canvas>,
    drawn: Shared<Drawn>,
    began: Instant,
    tell: Tell,
}

impl Reader {
    /// Returns what the other side has said instead if it isn't one of ours.
    fn run(&mut self, input: &mut impl Read, start: &ToHost) -> Result<(), String> {
        wait_for_greeting(input)?;
        self.link.send(start);
        self.read(input);
        Ok(())
    }

    fn read(&mut self, input: &mut impl Read) {
        loop {
            match FromHost::receive(input) {
                Ok(Some(FromHost::Screens { all, shown })) => {
                    (self.tell)(News::Screens(all, shown));
                }
                Ok(Some(FromHost::Usual(message))) => {
                    if let Err(e) = self.message(message) {
                        tracing::error!("what the other computer says makes no sense: {e}");
                        return;
                    }
                }
                Ok(None) => return,
                Err(e) => {
                    tracing::error!("can't read from the other computer: {e}");
                    return;
                }
            }
        }
    }

    fn message(&mut self, message: ToViewer) -> std::io::Result<()> {
        match message {
            ToViewer::State(state) => (self.tell)(News::State(state)),
            ToViewer::Screen {
                width,
                height,
                scale,
            } => {
                let (width, height) = (width as usize, height as usize);
                let mut canvas = lock(&self.canvas);
                let new = Canvas {
                    number: canvas.as_ref().map_or(1, |c| c.number % 4095 + 1),
                    scale: f64::from(scale.clamp(0.25, 8.0)),
                    decoder: Decoder::new(width, height)?,
                    frames: Frames::new(width, height)?,
                };
                if let Some(old) = canvas.replace(new) {
                    keep(old);
                }
            }
            ToViewer::Frame(frame) => {
                let mut canvas = lock(&self.canvas);
                let missing = || std::io::Error::other("there is no screen yet");
                let canvas = canvas.as_mut().ok_or_else(missing)?;
                let changed = canvas.decoder.decode(&frame)?;
                self.link.send(&ToHost::Shown(changed.number));
                let pixels = canvas.decoder.pixels();
                if let Some(props) = canvas.frames.show(pixels, &changed.areas) {
                    (self.tell)(News::Shows(canvas.shows(props)));
                }
            }
            ToViewer::Pointer(pointer) => (self.tell)(News::Pointer(pointer)),
            ToViewer::Host {
                has_objects: true, ..
            } => self.nest(),
            ToViewer::Host { version, .. } => {
                if version > VERSION {
                    (self.tell)(News::Older);
                }
            }
            ToViewer::Objects(data) => {
                let message = wire::unwrap(&data)?;
                if let Some(drawn) = lock(&self.drawn).as_ref() {
                    drawn.nested.hear(message);
                }
            }
            ToViewer::Clip(clip) => (self.tell)(News::Clip(clip)),
            ToViewer::Pong(at) => {
                let now = self.began.elapsed().as_micros() as u64;
                let time = Duration::from_micros(now.saturating_sub(at));
                (self.tell)(News::Latency(time));
            }
        }
        Ok(())
    }

    /// Have a compositor here draw the session.
    fn nest(&mut self) {
        let link = self.link.clone();
        let send = move |message: &wire::ToFar| {
            let data = ToHost::Objects(wire::wrap(message));
            match message {
                wire::ToFar::Part { .. } => link.send_later(&data),
                _ => link.send(&data),
            }
        };
        // Whatever comes first waits until it is there.
        let mut drawn = lock(&self.drawn);
        let (tell, own) = (self.tell.clone(), Arc::downgrade(&self.drawn));
        let news = move |news| match news {
            near::News::Shows(props) => {
                let Some(own) = own.upgrade() else {
                    return;
                };
                let shows = lock(&own).as_mut().map(|d| d.shows(props));
                shows.into_iter().for_each(|s| tell(News::Shows(s)));
            }
            near::News::Pointer(pointer) => tell(News::Pointer(pointer)),
            near::News::Gone => tell(News::OnlyPictures),
        };
        match Nested::start(SCREEN, send, news) {
            Ok(nested) => {
                *drawn = Some(Drawn {
                    nested,
                    number: 0,
                    props: Vec::new(),
                });
            }
            Err(e) => {
                tracing::error!("can't start a compositor: {e}");
                (self.tell)(News::OnlyPictures);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo_remote_frames::Area;
    use byo_remote_frames::encoder::{Encoder, Wanted};
    use byo_remote_frames::messages::GREETING;
    use std::io::Write as _;
    use std::sync::mpsc;

    fn reader() -> (Reader, mpsc::Receiver<News>) {
        let (sender, news) = mpsc::channel();
        let reader = Reader {
            link: Link::new(std::io::sink(), || ()),
            canvas: Arc::default(),
            drawn: Arc::default(),
            began: Instant::now(),
            tell: Arc::new(move |n| drop(sender.send(n))),
        };
        (reader, news)
    }

    #[test]
    fn a_picture_arrives() {
        let (mut reader, news) = reader();
        let mut encoder = Encoder::new(100, 80).unwrap();
        let pixels = [30_u8, 20, 10, 0].repeat(100 * 80);
        encoder.update(&pixels, 400, &[Area::new(0, 0, 100, 80)], 0);
        let wanted = Wanted {
            coarseness: 1,
            bytes: 1 << 20,
            now: 0,
        };
        let frame = encoder.next(wanted).unwrap();
        let mut data = Vec::new();
        for message in [
            ToViewer::State(State::Ready),
            ToViewer::Screen {
                width: 100,
                height: 80,
                scale: 2.0,
            },
            ToViewer::Frame(frame),
        ] {
            data.write_all(&message.to_bytes()).unwrap();
        }
        reader.read(&mut &data[..]);
        assert!(matches!(news.recv().unwrap(), News::State(State::Ready)));
        let News::Shows(shows) = news.recv().unwrap() else {
            panic!("a picture");
        };
        assert_eq!((shows.number, shows.size), (1, (50.0, 40.0)));
        assert_eq!(
            lock(&reader.canvas).as_ref().unwrap().decoder.pixels()[0] & 0xff_ffff,
            0x0a_141e
        );
    }

    #[test]
    fn nonsense_only_ends_it() {
        let (mut reader, news) = reader();
        // A picture without a screen
        let data = ToViewer::Frame(vec![1, 2, 3]).to_bytes();
        reader.read(&mut &data[..]);
        reader.read(&mut &GREETING[..]);
        assert!(news.try_recv().is_err());
    }

    #[test]
    fn over_a_stream() {
        let (near, mut far) = UnixStream::pair().unwrap();
        let (sender, news) = mpsc::channel();
        let tell: Tell = Arc::new(move |n| drop(sender.send(n)));
        let thread = std::thread::spawn(move || Ours::over(near, ToHost::Ping(1), tell));
        far.write_all(GREETING).unwrap();
        let Ok(News::Open(mut ours)) = news.recv() else {
            panic!("it comes first");
        };
        assert_eq!(ToHost::receive(&mut far).unwrap(), Some(ToHost::Ping(1)));
        ours.choose("s2");
        let chosen = FromViewer::receive(&mut far).unwrap();
        assert_eq!(chosen, Some(FromViewer::Choose("s2".into())));
        // Keys go the other way, but what was copied doesn't.
        let (keys, mut far_keys) = UnixStream::pair().unwrap();
        ours.set_control(Some(Link::new(keys, || ())));
        ours.send(&ToHost::Release);
        ours.send(&ToHost::Ping(2));
        ours.hold();
        assert_eq!(ToHost::receive(&mut far).unwrap(), Some(ToHost::Ping(2)));
        let released = ToHost::receive(&mut far_keys).unwrap();
        assert_eq!(released, Some(ToHost::Release));
        assert_eq!(
            ToHost::receive(&mut far_keys).unwrap(),
            Some(ToHost::Ping(0))
        );
        drop(ours);
        thread.join().unwrap();
        assert!(matches!(
            news.recv(),
            Ok(News::Gone(Why::Linked(Error::Lost)))
        ));
    }
}
