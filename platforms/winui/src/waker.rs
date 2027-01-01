//! How the host goes on, whoever wants that

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use byo_winui_bindings::*;
use windows_core::{Interface, Result};

use crate::host::host;

/// Has the host go on, from any thread
#[derive(Clone)]
pub struct Waker {
    pub queue: DispatcherQueue,
    /// It is on its way.
    is_woken: Arc<AtomicBool>,
}

impl Waker {
    /// It needs the loop of this thread.
    pub fn new() -> Result<Self> {
        Ok(Self {
            queue: DispatcherQueue::GetForCurrentThread()?,
            is_woken: Arc::new(AtomicBool::new(false)),
        })
    }

    /// The host goes on now.
    pub fn is_heard(&self) {
        self.is_woken.store(false, Ordering::Release);
    }

    pub fn wake(&self) {
        if self.is_woken.swap(true, Ordering::AcqRel) {
            return;
        }
        let handler = DispatcherQueueHandler::new(|| {
            if let Some(host) = host() {
                host.woken();
            }
        });
        if !enqueue(&self.queue, &handler) {
            // The loop has ended.
            self.is_woken.store(false, Ordering::Release);
        }
    }

    /// Do something from the loop, once it is done with what it does now.
    pub fn call(&self, what: impl Fn() + Send + Sync + 'static) {
        enqueue(&self.queue, &DispatcherQueueHandler::new(what));
    }
}

/// Call something from the loop. Says whether there still is one.
pub fn enqueue(queue: &DispatcherQueue, handler: &DispatcherQueueHandler) -> bool {
    let queue = queue.cast::<IDispatcherQueue>();
    queue.and_then(|queue| queue.TryEnqueue(handler)) == Ok(true)
}
