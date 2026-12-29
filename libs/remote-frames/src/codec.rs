//! What a video needs, without saying how it is done. [`crate::ffmpeg`] does it with programs, and tests without any.

/// How to encode
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Setup {
    /// Of the pictures that come. Both are even.
    pub width: usize,
    pub height: usize,
    /// Encode them at half the size.
    pub is_half: bool,
    /// About how many pictures there are in a second
    pub rate: u32,
    /// How many bits a second can have
    pub bits: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Output {
    Data(Vec<u8>),
    /// It doesn't work any more.
    Failed,
}

/// Makes one out of one, in the same order. An encoder gets pictures in `bgr0` and makes H.264, with a delimiter after each
/// picture. A decoder gets that, and makes `nv12`.
pub trait Coder: Send {
    /// Never waits. Returns `false` if it can't take any more, which means that it doesn't work.
    fn push(&mut self, data: Vec<u8>) -> bool;
    /// What is ready
    fn poll(&mut self) -> Option<Output>;
}

pub trait Codec: Send {
    /// `None` if there isn't one, now or at all
    fn encoder(&mut self, setup: &Setup) -> Option<Box<dyn Coder>>;
    /// Whatever comes is hostile. The pictures always have this size.
    fn decoder(&mut self, width: usize, height: usize) -> Option<Box<dyn Coder>>;
}

/// Without videos, everything is sent as tiles.
pub struct NoVideo;

impl Codec for NoVideo {
    fn encoder(&mut self, _: &Setup) -> Option<Box<dyn Coder>> {
        None
    }

    fn decoder(&mut self, _: usize, _: usize) -> Option<Box<dyn Coder>> {
        None
    }
}
