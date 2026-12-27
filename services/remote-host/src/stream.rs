//! Sends the pictures of a screen, in a thread of its own, as that can take longer than someone wants to wait for a key.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use byo::Prop;
use byo_kit::out::{SharedOut, val};
use byo_remote_frames::Area;
use byo_remote_frames::encoder::{Encoder, Wanted};
use byo_remote_frames::link::Link;
use byo_remote_frames::memory::Picture;
use byo_remote_frames::messages::ToViewer;
use byo_remote_frames::rate::Rate;

pub enum Step {
    /// `!frame` with its number. It is acknowledged once it was read.
    Picture(u64, Vec<Prop>),
    /// Pixels for a logical one
    Scale(f32),
    /// Who looks now, if anyone
    Viewer(Option<Link>),
    /// The viewer shows this frame.
    Shown(u32),
    /// There are no pictures any more, until there are others.
    Clear,
}

pub fn start(out: SharedOut) -> Sender<Step> {
    let (sender, steps) = mpsc::channel();
    std::thread::spawn(move || Stream::new(out).run(&steps));
    sender
}

struct Stream {
    out: SharedOut,
    began: Instant,
    encoder: Option<Encoder>,
    scale: f32,
    viewer: Option<(Link, Rate)>,
    /// What this viewer knows of the size
    told: Option<(usize, usize, f32)>,
}

impl Stream {
    fn new(out: SharedOut) -> Self {
        Self {
            out,
            began: Instant::now(),
            encoder: None,
            scale: 1.0,
            viewer: None,
            told: None,
        }
    }

    fn now(&self) -> u64 {
        self.began.elapsed().as_millis() as u64
    }

    fn run(mut self, steps: &Receiver<Step>) {
        loop {
            let step = match self.wait() {
                Some(time) => steps.recv_timeout(time),
                None => steps.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match step {
                Ok(step) => self.step(step),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            // All that has come in the meantime goes into the same frame.
            while let Ok(step) = steps.try_recv() {
                self.step(step);
            }
            self.send();
        }
    }

    /// For how long there is nothing to do. `None` is until something happens.
    fn wait(&self) -> Option<Duration> {
        let (_, rate) = self.viewer.as_ref()?;
        let encoder = self.encoder.as_ref()?;
        if !rate.can_send() {
            return None;
        }
        if encoder.has_new() {
            return Some(Duration::ZERO);
        }
        // Photos only get better if nothing else is on its way. The answer to that comes here, too.
        let at = encoder.refines_at().filter(|_| rate.is_idle())?;
        Some(Duration::from_millis(at.saturating_sub(self.now())))
    }

    fn step(&mut self, step: Step) {
        match step {
            Step::Picture(seq, props) => {
                if let Err(e) = self.read(&props) {
                    tracing::warn!("can't read what is on the screen: {e}");
                }
                let done = [val("handled", "true")];
                self.out.batch(|em| em.ack("frame", seq, &done));
            }
            Step::Scale(scale) => self.scale = scale,
            Step::Viewer(link) => {
                self.viewer = link.map(|link| (link, Rate::default()));
                self.told = None;
            }
            Step::Shown(frame) => {
                let now = self.now();
                if let Some((_, rate)) = &mut self.viewer {
                    rate.arrived(frame, now);
                }
            }
            Step::Clear => {
                self.encoder = None;
                self.told = None;
            }
        }
    }

    fn read(&mut self, props: &[Prop]) -> std::io::Result<()> {
        let picture = Picture::open(props)?;
        let size = (picture.width, picture.height);
        let now = self.now();
        let is_known = self.encoder.as_ref().is_some_and(|e| e.size() == size);
        if !is_known {
            self.encoder = Encoder::new(size.0, size.1);
        }
        let Some(encoder) = &mut self.encoder else {
            return Ok(());
        };
        let all = [Area::new(0, 0, size.0, size.1)];
        // Without the ones before, only what is new isn't enough.
        let areas = if is_known { &picture.areas[..] } else { &all };
        encoder.update(picture.pixels(), picture.stride, areas, now);
        Ok(())
    }

    fn send(&mut self) {
        let now = self.now();
        let (Some((link, rate)), Some(encoder)) = (&mut self.viewer, &mut self.encoder) else {
            return;
        };
        let (width, height) = encoder.size();
        let told = (width, height, self.scale);
        if self.told != Some(told) {
            self.told = Some(told);
            encoder.start_over();
            *rate = Rate::default();
            link.send(&ToViewer::Screen {
                width: width as u32,
                height: height as u32,
                scale: self.scale,
            });
        }
        if !rate.can_send() || !(encoder.has_new() || rate.is_idle()) {
            return;
        }
        let wanted = Wanted {
            coarseness: rate.coarseness(),
            bytes: rate.bytes(),
            now,
        };
        if let Some(frame) = encoder.next(wanted) {
            // Its number is the first in it.
            let number = frame.first_chunk().copied().map(u32::from_le_bytes);
            rate.sent(number.unwrap_or_default(), frame.len(), now);
            link.send(&ToViewer::Frame(frame));
        }
    }
}
