//! Pictures that change, for another computer: a [`Far`] at the side that has them, and a [`Near`] at the one that shows them.
//! None of this reads, writes or waits. Someone else brings the messages there, in whatever [lanes](crate::wire::Lane) they
//! like, and says what time it is.
//!
//! What matters is that in the end both have exactly the same pixels. Until then, older pictures are left out, photos can be
//! coarse, and a part can be a video.

mod far;
mod near;

pub use far::{Far, Out};
pub use near::{Near, News};

/// H.264 and the programs for it can't have more.
const LARGEST_VIDEO: usize = 8_800_000;
const LONGEST_VIDEO: usize = 4096;

/// What a video can have
fn is_video_size(width: usize, height: usize) -> bool {
    let is_side = |side: usize| side <= LONGEST_VIDEO;
    is_side(width) && is_side(height) && width * height <= LARGEST_VIDEO
}
