//! An engine with JSON on both sides, and what of its frames is still needed.

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::Instant;

use byo_compositor::engine::{
    Asking, Engine, Font, FontId, ImageId, Input, Measured, Options, Picture,
};
use serde_json::json;
use tracing::{error, warn};

pub struct Session {
    engine: Engine,
    images: HashMap<ImageId, Picture>,
    /// Those that go with the next update
    unused: Vec<ImageId>,
    fonts: HashMap<FontId, Font>,
    /// After a panic, nobody knows what state it is in.
    is_broken: bool,
}

/// What a host is told about a widget that it should measure
pub fn asked(widget: &Asking) -> String {
    let mut props = widget.props.0.clone();
    props.remove("widget");
    let node = widget.entity.to_bits();
    json!({ "node": node, "name": widget.name, "props": props }).to_string()
}

/// What a host has measured, without numbers that the layout can't use
pub fn sized([width, height]: [f32; 2], min_width: Option<f32>, insets: [f32; 4]) -> Measured {
    let length = |v: f32| if v.is_finite() { v.max(0.0) } else { 0.0 };
    Measured {
        width: length(width),
        height: length(height),
        min_width: min_width.map(length),
        insets: insets.map(length),
    }
}

/// Run something that must not panic into the host.
pub(crate) fn guarded<T>(what: &str, or: T, run: impl FnOnce() -> T) -> T {
    catch_unwind(AssertUnwindSafe(run)).unwrap_or_else(|_| {
        // Whoever panics has said why already.
        error!("{what} has failed");
        or
    })
}

impl Session {
    pub fn new(options: Options) -> Self {
        Self {
            engine: Engine::new(options),
            images: HashMap::new(),
            unused: Vec::new(),
            fonts: HashMap::new(),
            is_broken: false,
        }
    }

    /// Returns whether it was understood.
    pub fn input(&mut self, json: &str) -> bool {
        if self.is_broken {
            return false;
        }
        let done = guarded("input", None, || {
            match serde_json::from_str::<Input>(json) {
                Ok(input) => {
                    self.engine.input(input);
                    Some(true)
                }
                Err(e) => {
                    warn!("input isn't understood: {e}");
                    Some(false)
                }
            }
        });
        self.is_broken |= done.is_none();
        done.unwrap_or(false)
    }

    /// The next frame, or `None` if it is broken
    pub fn update(&mut self) -> Option<String> {
        if self.is_broken {
            return None;
        }
        let done = guarded("an update", Err("panicked".to_owned()), || self.step());
        if let Err(e) = &done {
            error!("the engine is broken: {e}");
            self.is_broken = true;
        }
        done.ok()
    }

    fn step(&mut self) -> Result<String, String> {
        for id in self.unused.drain(..) {
            self.images.remove(&id);
        }
        let frame = self.engine.update();
        let text = serde_json::to_string(&frame).map_err(|e| e.to_string())?;
        self.images.extend(frame.images);
        self.unused = frame.unused;
        self.fonts.extend(frame.fonts);
        Ok(text)
    }

    /// In how many milliseconds it needs the next update by itself, or -1
    pub fn next(&self) -> i64 {
        if self.is_broken {
            return -1;
        }
        guarded("asking for the next update", -1, || {
            let Some(next) = self.engine.next() else {
                return -1;
            };
            let left = next.saturating_duration_since(Instant::now());
            // Not a bit too early
            i64::try_from(left.as_micros().div_ceil(1000)).unwrap_or(i64::MAX)
        })
    }

    pub fn is_over(&self) -> bool {
        self.is_broken || guarded("asking for the end", true, || self.engine.is_over())
    }

    pub fn image(&self, id: ImageId) -> Option<&Picture> {
        self.images.get(&id)
    }

    pub fn free_image(&mut self, id: ImageId) {
        self.images.remove(&id);
    }

    pub fn font(&self, id: FontId) -> Option<&Font> {
        self.fonts.get(&id)
    }

    pub fn free_font(&mut self, id: FontId) {
        self.fonts.remove(&id);
    }
}
