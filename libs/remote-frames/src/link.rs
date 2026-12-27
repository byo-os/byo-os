//! What is written to the other side, by a thread of its own, so that nobody else has to wait for it.

use std::collections::VecDeque;
use std::io::Write;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use crate::messages::Message;

#[derive(Default)]
struct Waiting {
    /// What someone waits for: frames, keys and so on
    now: VecDeque<Vec<u8>>,
    /// Large things that can take a while, such as pictures that were copied
    later: VecDeque<Vec<u8>>,
    is_closed: bool,
}

/// It can be cloned, and all of these write to the same place.
#[derive(Clone)]
pub struct Link(Arc<(Mutex<Waiting>, Condvar)>);

impl Link {
    /// `gone` is called once nothing can be written any more, or everything was after [`Link::close`].
    pub fn new(mut out: impl Write + Send + 'static, gone: impl FnOnce() + Send + 'static) -> Self {
        let link = Self(Arc::default());
        let own = link.clone();
        std::thread::spawn(move || {
            while let Some(data) = own.next() {
                if out.write_all(&data).and_then(|()| out.flush()).is_err() {
                    break;
                }
            }
            own.lock().is_closed = true;
            // Closed before anyone hears about it
            drop(out);
            gone();
        });
        link
    }

    fn lock(&self) -> MutexGuard<'_, Waiting> {
        self.0.0.lock().expect("nobody panics with it")
    }

    fn next(&self) -> Option<Vec<u8>> {
        let mut waiting = self.lock();
        loop {
            let next = waiting.now.pop_front();
            if let Some(next) = next.or_else(|| waiting.later.pop_front()) {
                return Some(next);
            }
            if waiting.is_closed {
                return None;
            }
            waiting = self.0.1.wait(waiting).expect("nobody panics with it");
        }
    }

    fn add(&self, message: &impl Message, is_now: bool) {
        let data = message.to_bytes();
        let mut waiting = self.lock();
        if waiting.is_closed {
            return;
        }
        match is_now {
            true => waiting.now.push_back(data),
            false => waiting.later.push_back(data),
        }
        drop(waiting);
        self.0.1.notify_one();
    }

    pub fn send(&self, message: &impl Message) {
        self.add(message, true);
    }

    /// Something that everything else gets before
    pub fn send_later(&self, message: &impl Message) {
        self.add(message, false);
    }

    /// What is waiting is still written.
    pub fn close(&self) {
        self.lock().is_closed = true;
        self.0.1.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::messages::ToHost;
    use std::io;
    use std::sync::mpsc;

    struct Slow(mpsc::Sender<Vec<u8>>, mpsc::Receiver<()>);

    impl Write for Slow {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            let gone = |_| io::Error::from(io::ErrorKind::BrokenPipe);
            self.0.send(data.to_vec()).map_err(|_| gone(()))?;
            self.1.recv().map_err(|_| gone(()))?;
            Ok(data.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn what_is_urgent_comes_first() {
        let ((data, written), (go, may)) = (mpsc::channel(), mpsc::channel());
        let (end, ended) = mpsc::channel();
        let link = Link::new(Slow(data, may), move || end.send(()).unwrap());
        link.send(&ToHost::Ping(1));
        let first = written.recv().unwrap();
        link.send_later(&ToHost::Ping(2));
        link.send(&ToHost::Ping(3));
        link.close();
        link.send(&ToHost::Ping(4));
        (0..3).for_each(|_| go.send(()).unwrap());
        assert_eq!(first, ToHost::Ping(1).to_bytes());
        assert_eq!(written.recv().unwrap(), ToHost::Ping(3).to_bytes());
        assert_eq!(written.recv().unwrap(), ToHost::Ping(2).to_bytes());
        ended.recv().unwrap();
        assert!(written.recv().is_err());
    }
}
