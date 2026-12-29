//! What the two sides of [`crate::feed`] say to each other. *Far* is where the pictures are made, and *near* is where they are
//! shown.
//!
//! Each message belongs to a [`Lane`]. Those of one lane arrive in order. Different lanes can be different streams, so that
//! nothing waits for something else that was lost, and a lane of a video can be ended at once.

use crate::Area;
use crate::bytes::{Broken, Put, Reader};
use crate::messages::Message;

/// What the far side writes first
pub const GREETING: &[u8] = b"\nBYO-FEEDS 1\n";

/// Nobody needs more pictures at once.
pub const MOST_FEEDS: usize = 64;

/// One picture of a video isn't larger.
const MOST_CODED: usize = 4 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Lane {
    /// What everything else can wait for
    Control,
    /// The tiles of one feed
    Feed(u32),
    /// One run of a video
    Run(u32),
}

#[derive(Debug, Clone, PartialEq)]
pub enum ToNear {
    /// What a feed is. All of it begins anew, transparent or black.
    Size {
        feed: u32,
        width: u32,
        height: u32,
        has_alpha: bool,
    },
    /// Some tiles, from the [`Encoder`](crate::encoder::Encoder)
    Frame {
        packet: u32,
        feed: u32,
        /// Nothing else is new after this.
        is_whole: bool,
        data: Vec<u8>,
    },
    /// The feed isn't there any more. Something about it may still arrive after this. It is answered like a frame.
    Gone {
        packet: u32,
        feed: u32,
    },
    /// A video begins, in these pixels.
    Begin {
        run: u32,
        feed: u32,
        area: Area,
    },
    /// See [`Picture`](crate::encoder::Picture)
    Picture {
        packet: u32,
        run: u32,
        number: u32,
        after: u32,
        mask: Vec<u8>,
        data: Vec<u8>,
    },
    /// This video, and all before it in this feed, are over.
    End {
        run: u32,
        feed: u32,
    },
    Pong(u64),
}

impl ToNear {
    pub fn lane(&self) -> Lane {
        match self {
            Self::Size { feed, .. } | Self::Frame { feed, .. } => Lane::Feed(*feed),
            Self::Begin { run, .. } | Self::Picture { run, .. } => Lane::Run(*run),
            Self::Gone { .. } | Self::End { .. } | Self::Pong(_) => Lane::Control,
        }
    }
}

/// These are all in one lane.
#[derive(Debug, Clone, PartialEq)]
pub enum ToFar {
    /// The first one of each connection
    Hello {
        can_decode: bool,
        /// The feeds that are still there, and the last frame that each has
        feeds: Vec<(u32, u32)>,
    },
    Got {
        packet: u32,
        /// How many pictures wait for the decoder
        queue: u8,
    },
    /// This video can't be decoded.
    Failed(u32),
    Ping(u64),
}

fn put_area(area: Area, out: &mut Vec<u8>) {
    for side in [area.x, area.y, area.width, area.height] {
        out.put_u16(side as u16);
    }
}

fn area(reader: &mut Reader) -> Result<Area, Broken> {
    let mut side = || reader.u16().map(usize::from);
    Ok(Area::new(side()?, side()?, side()?, side()?))
}

impl Message for ToNear {
    fn write(&self, out: &mut Vec<u8>) -> u8 {
        match self {
            Self::Size {
                feed,
                width,
                height,
                has_alpha,
            } => {
                out.put_u32(*feed);
                out.put_u32(*width);
                out.put_u32(*height);
                out.put_u8(u8::from(*has_alpha));
                0
            }
            Self::Frame {
                packet,
                feed,
                is_whole,
                data,
            } => {
                out.put_u32(*packet);
                out.put_u32(*feed);
                out.put_u8(u8::from(*is_whole));
                out.put(data);
                1
            }
            Self::Gone { packet, feed } => {
                out.put_u32(*packet);
                out.put_u32(*feed);
                2
            }
            Self::Begin { run, feed, area } => {
                out.put_u32(*run);
                out.put_u32(*feed);
                put_area(*area, out);
                3
            }
            Self::Picture {
                packet,
                run,
                number,
                after,
                mask,
                data,
            } => {
                for number in [*packet, *run, *number, *after] {
                    out.put_u32(number);
                }
                out.put_small(mask.len() as u32);
                out.put(mask);
                out.put(data);
                4
            }
            Self::End { run, feed } => {
                out.put_u32(*run);
                out.put_u32(*feed);
                5
            }
            Self::Pong(number) => {
                out.put_u64(*number);
                6
            }
        }
    }

    fn read(kind: u8, mut reader: Reader) -> Result<Self, Broken> {
        Ok(match kind {
            0 => Self::Size {
                feed: reader.u32()?,
                width: reader.u32()?,
                height: reader.u32()?,
                has_alpha: reader.bool()?,
            },
            1 => Self::Frame {
                packet: reader.u32()?,
                feed: reader.u32()?,
                is_whole: reader.bool()?,
                data: reader.rest().to_vec(),
            },
            2 => Self::Gone {
                packet: reader.u32()?,
                feed: reader.u32()?,
            },
            3 => Self::Begin {
                run: reader.u32()?,
                feed: reader.u32()?,
                area: area(&mut reader)?,
            },
            4 => {
                let (packet, run) = (reader.u32()?, reader.u32()?);
                let (number, after) = (reader.u32()?, reader.u32()?);
                let length = reader.small()? as usize;
                let mask = reader.take(length)?.to_vec();
                let data = reader.rest();
                if data.len() > MOST_CODED {
                    return Err(Broken("the picture is too large"));
                }
                Self::Picture {
                    packet,
                    run,
                    number,
                    after,
                    mask,
                    data: data.to_vec(),
                }
            }
            5 => Self::End {
                run: reader.u32()?,
                feed: reader.u32()?,
            },
            6 => Self::Pong(reader.u64()?),
            _ => return Err(Broken("there is no such message")),
        })
    }
}

impl Message for ToFar {
    fn write(&self, out: &mut Vec<u8>) -> u8 {
        match self {
            Self::Hello { can_decode, feeds } => {
                out.put_u8(u8::from(*can_decode));
                out.put_small(feeds.len() as u32);
                for (feed, last) in feeds {
                    out.put_u32(*feed);
                    out.put_u32(*last);
                }
                0
            }
            Self::Got { packet, queue } => {
                out.put_u32(*packet);
                out.put_u8(*queue);
                1
            }
            Self::Failed(run) => {
                out.put_u32(*run);
                2
            }
            Self::Ping(number) => {
                out.put_u64(*number);
                3
            }
        }
    }

    fn read(kind: u8, mut reader: Reader) -> Result<Self, Broken> {
        Ok(match kind {
            0 => {
                let can_decode = reader.bool()?;
                let count = reader.small()? as usize;
                if count > MOST_FEEDS {
                    return Err(Broken("too many feeds"));
                }
                let feed = |_| -> Result<(u32, u32), Broken> { Ok((reader.u32()?, reader.u32()?)) };
                Self::Hello {
                    can_decode,
                    feeds: (0..count).map(feed).collect::<Result<_, Broken>>()?,
                }
            }
            1 => Self::Got {
                packet: reader.u32()?,
                queue: reader.u8()?,
            },
            2 => Self::Failed(reader.u32()?),
            3 => Self::Ping(reader.u64()?),
            _ => return Err(Broken("there is no such message")),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn there_and_back<M: Message + PartialEq + std::fmt::Debug>(all: &[M]) {
        for one in all {
            let bytes = one.to_bytes();
            assert_eq!(M::receive(&mut &bytes[..]).unwrap().as_ref(), Some(one));
            for end in 1..bytes.len() {
                assert!(M::receive(&mut &bytes[..end]).is_err());
            }
        }
        for kind in 0..12 {
            for length in 0..40 {
                let _ = M::read(kind, Reader::new(&vec![255; length]));
                let _ = M::read(kind, Reader::new(&vec![1; length]));
            }
        }
    }

    #[test]
    fn all_of_them() {
        there_and_back(&[
            ToNear::Size {
                feed: 1,
                width: 640,
                height: 480,
                has_alpha: true,
            },
            ToNear::Frame {
                packet: 9,
                feed: 1,
                is_whole: false,
                data: vec![1, 2, 3],
            },
            ToNear::Gone {
                packet: 11,
                feed: 3,
            },
            ToNear::Begin {
                run: 7,
                feed: 1,
                area: Area::new(64, 128, 320, 200),
            },
            ToNear::Picture {
                packet: 10,
                run: 7,
                number: 5,
                after: 4,
                mask: vec![255, 1],
                data: vec![0; 5],
            },
            ToNear::End { run: 7, feed: 1 },
            ToNear::Pong(u64::MAX),
        ]);
        there_and_back(&[
            ToFar::Hello {
                can_decode: true,
                feeds: vec![(1, 5), (2, u32::MAX)],
            },
            ToFar::Got {
                packet: 9,
                queue: 2,
            },
            ToFar::Failed(7),
            ToFar::Ping(1),
        ]);
    }
}
