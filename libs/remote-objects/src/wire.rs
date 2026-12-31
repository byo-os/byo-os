//! What [`far`](crate::far) and [`near`](crate::near) say to each other. All of it is in one stream, in this order.

use byo_remote_frames::bytes::{Broken, Put, Reader};
use byo_remote_frames::messages::Message;
use byo_remote_frames::wire;
use flate2::{Compress, Compression, Decompress, FlushCompress, FlushDecompress, Status};

pub type Hash = [u8; 32];

const PART_OF_FILE: u8 = 2;

/// How large the parts of files are, so that everything else gets in between
pub const PART: usize = 32 * 1024;

/// No escape sequences together are larger. The orchestrator doesn't take longer ones either.
const MOST_SAID: usize = 128 << 20;

#[derive(Debug, Clone, PartialEq)]
pub enum ToNear {
    /// What the compositor gets on its stdin, from a [`Packer`]
    Said(Vec<u8>),
    Feed(wire::ToNear),
    /// A part of a file that was asked for
    Part {
        hash: Hash,
        is_last: bool,
        data: Vec<u8>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum ToFar {
    /// What it says on its stdout
    Said(Vec<u8>),
    Feed(wire::ToFar),
    /// A part of what the compositor has in memory for someone there, before it says so
    Part {
        hash: Hash,
        is_last: bool,
        data: Vec<u8>,
    },
    /// This file isn't here yet.
    Need(Hash),
}

fn put_part(hash: &Hash, is_last: bool, data: &[u8], out: &mut Vec<u8>) {
    out.put(hash);
    out.put_u8(is_last.into());
    out.put(data);
}

fn hash(reader: &mut Reader) -> Result<Hash, Broken> {
    let hash = reader.take(32)?;
    hash.try_into().map_err(|_| Broken("the hash of a file"))
}

fn put_feed(message: &impl Message, out: &mut Vec<u8>) {
    let at = out.len();
    out.put_u8(0);
    let kind = message.write(out);
    out[at] = kind;
}

impl Message for ToNear {
    fn write(&self, out: &mut Vec<u8>) -> u8 {
        match self {
            Self::Said(data) => {
                out.put(data);
                0
            }
            Self::Feed(message) => {
                put_feed(message, out);
                1
            }
            Self::Part {
                hash,
                is_last,
                data,
            } => {
                put_part(hash, *is_last, data, out);
                PART_OF_FILE
            }
        }
    }

    fn read(kind: u8, mut reader: Reader) -> Result<Self, Broken> {
        Ok(match kind {
            0 => Self::Said(reader.rest().to_vec()),
            1 => Self::Feed(wire::ToNear::read(reader.u8()?, reader)?),
            2 => Self::Part {
                hash: hash(&mut reader)?,
                is_last: reader.bool()?,
                data: reader.rest().to_vec(),
            },
            _ => return Err(Broken("there is no such message about objects")),
        })
    }
}

impl Message for ToFar {
    fn write(&self, out: &mut Vec<u8>) -> u8 {
        match self {
            Self::Said(data) => {
                out.put(data);
                0
            }
            Self::Feed(message) => {
                put_feed(message, out);
                1
            }
            Self::Part {
                hash,
                is_last,
                data,
            } => {
                put_part(hash, *is_last, data, out);
                2
            }
            Self::Need(hash) => {
                out.put(hash);
                3
            }
        }
    }

    fn read(kind: u8, mut reader: Reader) -> Result<Self, Broken> {
        Ok(match kind {
            0 => Self::Said(reader.rest().to_vec()),
            1 => Self::Feed(wire::ToFar::read(reader.u8()?, reader)?),
            2 => Self::Part {
                hash: hash(&mut reader)?,
                is_last: reader.bool()?,
                data: reader.rest().to_vec(),
            },
            3 => Self::Need(hash(&mut reader)?),
            _ => return Err(Broken("there is no such message about objects")),
        })
    }
}

/// One of these, inside of one message of another protocol
pub fn wrap(message: &impl Message) -> Vec<u8> {
    let mut out = vec![0];
    let kind = message.write(&mut out);
    out[0] = kind;
    out
}

pub fn unwrap<M: Message>(data: &[u8]) -> Result<M, Broken> {
    let (kind, rest) = data.split_first().ok_or(Broken("nothing in it"))?;
    M::read(*kind, Reader::new(rest))
}

/// One of these that is only passed on
#[derive(Debug, Clone, PartialEq)]
pub struct Raw(pub Vec<u8>);

impl Raw {
    /// Whether everything else may get ahead of it, if it is for [`near`](crate::near)
    pub fn can_wait(&self) -> bool {
        self.0.first() == Some(&PART_OF_FILE)
    }
}

impl Message for Raw {
    fn write(&self, out: &mut Vec<u8>) -> u8 {
        let (kind, rest) = self.0.split_first().unwrap_or((&u8::MAX, &[]));
        out.put(rest);
        *kind
    }

    fn read(kind: u8, mut reader: Reader) -> Result<Self, Broken> {
        Ok(Self([&[kind], reader.rest()].concat()))
    }
}

/// Makes what is said smaller. Objects look much like others before them, so all of a connection is one stream.
pub struct Packer(Compress);

impl Default for Packer {
    fn default() -> Self {
        Self(Compress::new(Compression::fast(), false))
    }
}

impl Packer {
    pub fn pack(&mut self, data: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(data.len() / 2 + 64);
        let start = self.0.total_in();
        loop {
            let rest = &data[(self.0.total_in() - start) as usize..];
            let result = self.0.compress_vec(rest, &mut out, FlushCompress::Sync);
            if result.is_err()
                || (out.len() < out.capacity() && self.0.total_in() - start == data.len() as u64)
            {
                return out;
            }
            out.reserve(out.capacity().max(1024));
        }
    }
}

pub struct Unpacker(Decompress);

impl Default for Unpacker {
    fn default() -> Self {
        Self(Decompress::new(false))
    }
}

impl Unpacker {
    pub fn unpack(&mut self, data: &[u8]) -> Result<Vec<u8>, Broken> {
        let mut out = Vec::with_capacity(data.len() * 4 + 64);
        let start = self.0.total_in();
        loop {
            if out.len() == out.capacity() {
                out.reserve(out.capacity());
            }
            let before = (self.0.total_in(), out.len());
            let rest = &data[(before.0 - start) as usize..];
            let result = self.0.decompress_vec(rest, &mut out, FlushDecompress::Sync);
            if !matches!(result, Ok(Status::Ok | Status::BufError)) || out.len() > MOST_SAID {
                return Err(Broken("what was packed"));
            }
            // It may stop at any time, but if it can't go on, there is nothing left.
            if (self.0.total_in(), out.len()) == before {
                return match self.0.total_in() - start == data.len() as u64 {
                    true => Ok(out),
                    false => Err(Broken("what was packed")),
                };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_and_back() {
        let near = [
            ToNear::Said(vec![1, 2]),
            ToNear::Feed(wire::ToNear::Pong(7)),
            ToNear::Part {
                hash: [3; 32],
                is_last: true,
                data: vec![4; 5],
            },
        ];
        for message in near {
            let data = wrap(&message);
            assert_eq!(unwrap::<ToNear>(&data).unwrap(), message);
            let raw = Raw(data);
            assert_eq!(
                Raw::receive(&mut &raw.to_bytes()[..]).unwrap(),
                Some(raw.clone())
            );
            assert_eq!(raw.can_wait(), matches!(message, ToNear::Part { .. }));
        }
        let far = [
            ToFar::Said(vec![]),
            ToFar::Feed(wire::ToFar::Failed(7)),
            ToFar::Need([9; 32]),
        ];
        for message in far {
            let data = wrap(&message);
            assert_eq!(unwrap::<ToFar>(&data).unwrap(), message);
            assert!(unwrap::<ToFar>(&data[..0]).is_err());
        }
    }

    #[test]
    fn packed_and_unpacked() {
        let (mut packer, mut unpacker) = (Packer::default(), Unpacker::default());
        let large: Vec<u8> = (0..3_000_000_u32)
            .flat_map(|n| n.wrapping_mul(n).to_le_bytes())
            .collect();
        let first = b"+view a:b class=\"flex flex-row items-center\"".to_vec();
        let mut second = 0;
        for (i, data) in [
            &first,
            &first,
            &large,
            &Vec::new(),
            &vec![0; 9_000_000],
            &first,
        ]
        .into_iter()
        .enumerate()
        {
            let packed = packer.pack(data);
            if i == 1 {
                second = packed.len();
            }
            assert!(&unpacker.unpack(&packed).unwrap() == data, "{i}");
        }
        // It has seen that before.
        assert!(second < 20, "{second}");
        assert!(unpacker.unpack(&[0xff; 50]).is_err());
    }
}
