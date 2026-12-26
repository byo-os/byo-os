//! What Mach messages between us and the hub look like, in bytes, as in `LibIPC` of Ladybird.
//!
//! Each has a header, and then, if it is a complex one, how many descriptors there are, and these: a port, or memory
//! that the kernel maps for whoever gets it. Small messages have their bytes at the end instead of such memory. A
//! message here is always one of Ladybird's, never a part of one.

/// The sizes of the parts, as `mach/message.h` has them for 64 bits
pub const HEADER: usize = 24;
const COUNT: usize = 4;
const PORT: usize = 12;
const MEMORY: usize = 16;
/// The kernel adds at least this to what it delivers.
pub const TRAILER: usize = 8;

/// It has descriptors.
const COMPLEX: u32 = 1 << 31;
/// What happens to the right to a port in a message
pub const MOVE_RECEIVE: u32 = 16;
pub const MOVE_SEND: u32 = 17;
pub const MOVE_SEND_ONCE: u32 = 18;
pub const COPY_SEND: u32 = 19;
/// The kind of a descriptor, in its last byte. That of a port is 0.
const OF_MEMORY: u32 = 1 << 24;
/// The memory isn't copied until someone changes it.
const IS_VIRTUAL: u32 = 1 << 8;

/// Numbers that say what a message is
const DATA: i32 = 0x4950_C001;
const INLINE_DATA: i32 = 0x4950_C002;
/// The hub asks for its ports, and sends that of its own process, which we don't need.
const REQUEST: i32 = 0x1234_CAFE;
/// The answer has the same number as something else, but only comes where it is waited for.
const PORTS: i32 = 0x4950_C002;
/// From the kernel: nobody can send any more, or someone who should have answered won't.
const NO_SENDERS: i32 = 70;
const SEND_ONCE: i32 = 71;

/// Larger messages have their bytes in memory of their own.
const LARGEST_INLINE: usize = 4096;

/// The size of a request, what the kernel adds if it is asked who has sent it, and where in that the process is
const REQUEST_SIZE: usize = HEADER + COUNT + PORT;
const AUDIT: usize = 52;
const PROCESS: usize = 40;

/// Space for a message. The kernel wants it to be aligned.
pub struct Buffer(Vec<u64>);

impl Buffer {
    pub fn new(size: usize) -> Self {
        Self(vec![0; size.div_ceil(8)])
    }

    /// Enough for the request of the hub
    pub fn for_request() -> Self {
        Self::new(REQUEST_SIZE + AUDIT)
    }

    fn with(bytes: &[u8]) -> Self {
        let mut words = Vec::with_capacity(bytes.len().div_ceil(8));
        for part in bytes.chunks(8) {
            let mut word = [0; 8];
            word[..part.len()].copy_from_slice(part);
            words.push(u64::from_ne_bytes(word));
        }
        Self(words)
    }

    /// In bytes
    pub fn space(&self) -> usize {
        self.0.len() * 8
    }

    #[cfg(target_os = "macos")]
    pub fn pointer(&mut self) -> *mut u64 {
        self.0.as_mut_ptr()
    }

    pub fn number(&self, at: usize) -> u32 {
        let word = self.0.get(at / 8).copied().unwrap_or(0).to_ne_bytes();
        let start = at % 8 / 4 * 4;
        u32::from_ne_bytes([
            word[start],
            word[start + 1],
            word[start + 2],
            word[start + 3],
        ])
    }

    fn set(&mut self, at: usize, number: u32) {
        if let Some(word) = self.0.get_mut(at / 8) {
            let mut bytes = word.to_ne_bytes();
            let start = at % 8 / 4 * 4;
            bytes[start..start + 4].copy_from_slice(&number.to_ne_bytes());
            *word = u64::from_ne_bytes(bytes);
        }
    }

    fn address(&self, at: usize) -> u64 {
        // The kernel only runs on little-endian machines.
        u64::from(self.number(at)) | u64::from(self.number(at + 4)) << 32
    }

    /// How large the message in it is, also if it was too large for it
    pub fn message_size(&self) -> usize {
        self.number(4) as usize
    }

    fn bytes(&self, at: usize, length: usize) -> Option<Vec<u8>> {
        let end = at.checked_add(length)?;
        if end > self.message_size().min(self.space()) {
            return None;
        }
        let all = self.0[at / 8..end.div_ceil(8)]
            .iter()
            .flat_map(|word| word.to_ne_bytes());
        Some(all.skip(at % 8).take(length).collect())
    }
}

/// A message to send, and its size
pub struct Outgoing {
    pub buffer: Buffer,
    pub size: usize,
    /// Where the descriptor of our memory is, if there is one
    memory: Option<usize>,
}

impl Outgoing {
    fn new(to: u32, right: u32, id: i32, descriptors: &[Vec<u32>], rest: &[u8]) -> Self {
        let is_complex = !descriptors.is_empty();
        let mut bytes = Vec::with_capacity(HEADER + rest.len() + 64);
        let mut put = |n: u32| bytes.extend_from_slice(&n.to_ne_bytes());
        let size = HEADER
            + if is_complex { COUNT } else { 0 }
            + descriptors.iter().map(|d| d.len() * 4).sum::<usize>()
            + rest.len();
        let size = size.next_multiple_of(4);
        put(right | if is_complex { COMPLEX } else { 0 });
        put(size as u32);
        put(to);
        // Nobody has to answer on a port, and there is no voucher.
        put(0);
        put(0);
        put(id as u32);
        if is_complex {
            put(descriptors.len() as u32);
        }
        descriptors.iter().flatten().for_each(|n| put(*n));
        bytes.extend_from_slice(rest);
        Self {
            buffer: Buffer::with(&bytes),
            size,
            memory: None,
        }
    }

    /// One of Ladybird's messages, with rights to send to `ports`, which we keep as well. `payload` has to stay where
    /// it is until this was sent.
    pub fn data(to: u32, payload: &[u8], ports: &[u32]) -> Self {
        let mut descriptors: Vec<Vec<u32>> = ports.iter().map(|p| port(*p, COPY_SEND)).collect();
        let before = HEADER + COUNT + ports.len() * PORT;
        if (before + 4 + payload.len()).next_multiple_of(4) <= LARGEST_INLINE {
            let mut rest = (payload.len() as u32).to_ne_bytes().to_vec();
            rest.extend_from_slice(payload);
            return Self::new(to, COPY_SEND, INLINE_DATA, &descriptors, &rest);
        }
        let address = payload.as_ptr() as u64;
        descriptors.push(vec![
            address as u32,
            (address >> 32) as u32,
            IS_VIRTUAL | OF_MEMORY,
            payload.len() as u32,
        ]);
        Self {
            memory: Some(before),
            ..Self::new(to, COPY_SEND, DATA, &descriptors, &[])
        }
    }

    /// The answer to a request: the ports that the hub gets messages from and sends them to. It gets them for good.
    pub fn ports(to: u32, receiver: u32, sender: u32) -> Self {
        let descriptors = [port(receiver, MOVE_RECEIVE), port(sender, MOVE_SEND)];
        Self::new(to, MOVE_SEND_ONCE, PORTS, &descriptors, &[])
    }

    /// Before what is in the message is given back: the memory at `payload` is ours, and not to be unmapped.
    pub fn forget(&mut self, payload: &[u8]) {
        if let Some(at) = self.memory
            && self.buffer.address(at) == payload.as_ptr() as u64
        {
            [0, 4, 12].iter().for_each(|n| self.buffer.set(at + n, 0));
        }
    }
}

fn port(name: u32, right: u32) -> Vec<u32> {
    vec![name, 0, right << 16]
}

/// Where the bytes of a message are
#[derive(Debug, PartialEq)]
pub enum Payload {
    Inline(Vec<u8>),
    /// Memory that was mapped for us: where, and how much
    Mapped(u64, usize),
}

/// What has come
#[derive(Debug, PartialEq)]
pub enum Incoming {
    /// One of Ladybird's messages, and the names of ports that we can send to now
    Data(Payload, Vec<u32>),
    /// Nobody is there any more who could send something.
    Gone,
    /// Nothing that matters
    Notice,
    /// It isn't like any that there should be.
    Unknown,
}

impl Incoming {
    pub fn read(buffer: &Buffer) -> Self {
        match buffer.number(20) as i32 {
            NO_SENDERS => Self::Gone,
            SEND_ONCE => Self::Notice,
            id @ (DATA | INLINE_DATA) => {
                Self::read_data(buffer, id == DATA).unwrap_or(Self::Unknown)
            }
            _ => Self::Unknown,
        }
    }

    fn read_data(buffer: &Buffer, is_mapped: bool) -> Option<Self> {
        let size = buffer.message_size();
        if size > buffer.space() {
            return None;
        }
        let mut at = HEADER;
        let mut count = 0;
        if buffer.number(0) & COMPLEX != 0 {
            count = buffer.number(at) as usize;
            at += COUNT;
        }
        let ports = count.checked_sub(usize::from(is_mapped))?;
        let end = ports.checked_mul(PORT)?.checked_add(at)?;
        if end + if is_mapped { MEMORY } else { 4 } > size {
            return None;
        }
        let names = (0..ports).map(|n| {
            let (name, what) = (
                buffer.number(at + n * PORT),
                buffer.number(at + n * PORT + 8),
            );
            // A port of someone who has just ended is `u32::MAX`, and can't be used, which is no reason to stop.
            (name != 0 && what >> 16 == MOVE_SEND).then_some(name)
        });
        let names = names.collect::<Option<Vec<u32>>>()?;
        let payload = if is_mapped {
            if buffer.number(end + 8) >> 24 != OF_MEMORY >> 24 {
                return None;
            }
            Payload::Mapped(buffer.address(end), buffer.number(end + 12) as usize)
        } else {
            Payload::Inline(buffer.bytes(end + 4, buffer.number(end) as usize)?)
        };
        Some(Self::Data(payload, names))
    }
}

/// Which process has asked for its ports, and the port for the answer, which is ours from now on. Everyone could send
/// something here, so all of it is checked.
pub fn take_request(buffer: &mut Buffer) -> Option<(u32, u32)> {
    let (bits, reply) = (buffer.number(0), buffer.number(8));
    let is_right = buffer.number(20) as i32 == REQUEST
        && bits & COMPLEX != 0
        && bits & 0x1f == MOVE_SEND_ONCE
        && buffer.message_size() == REQUEST_SIZE
        && reply != 0
        && reply != u32::MAX;
    is_right.then(|| {
        buffer.set(8, 0);
        (buffer.number(REQUEST_SIZE + PROCESS), reply)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As the kernel delivers it: rights that were copied arrive as if they had been moved.
    fn delivered(message: &Outgoing) -> Buffer {
        let mut buffer = Buffer::new(message.size + TRAILER);
        buffer.0[..message.buffer.0.len()].copy_from_slice(&message.buffer.0);
        if buffer.number(0) & COMPLEX != 0 {
            for n in 0..buffer.number(HEADER) as usize {
                let at = HEADER + COUNT + n * PORT + 8;
                if at < message.size && buffer.number(at) == COPY_SEND << 16 {
                    buffer.set(at, MOVE_SEND << 16);
                }
            }
        }
        buffer
    }

    #[test]
    fn small_ones_have_their_bytes_inside() {
        let all: [(&[u8], &[u32]); 3] = [(b"abcde", &[]), (b"abc", &[7, u32::MAX]), (b"", &[9])];
        for (payload, ports) in all {
            let mut message = Outgoing::data(3, payload, ports);
            assert_eq!(message.size % 4, 0);
            assert_eq!(message.size, message.buffer.message_size());
            assert_eq!(message.buffer.number(8), 3);
            message.forget(payload);
            let read = Incoming::read(&delivered(&message));
            let expected = Incoming::Data(Payload::Inline(payload.to_vec()), ports.to_vec());
            assert_eq!(read, expected);
        }
    }

    #[test]
    fn large_ones_have_them_elsewhere() {
        let payload = vec![1; 5000];
        let mut message = Outgoing::data(3, &payload, &[7, 8]);
        assert_eq!(message.size, 24 + 4 + 2 * 12 + 16);
        let read = Incoming::read(&delivered(&message));
        let mapped = Payload::Mapped(payload.as_ptr() as u64, 5000);
        assert_eq!(read, Incoming::Data(mapped, vec![7, 8]));
        // Something else that is mapped is not ours.
        message.forget(&[1]);
        assert_eq!(message.buffer.number(24 + 4 + 24 + 12), 5000);
        message.forget(&payload);
        assert_eq!(message.buffer.number(24 + 4 + 24 + 12), 0);
        assert_eq!(message.buffer.address(24 + 4 + 24), 0);
    }

    #[test]
    fn what_is_wrong_is_not_read() {
        let whole = delivered(&Outgoing::data(3, b"abcdefgh", &[7]));
        let change = |at: usize, to: u32| {
            let mut buffer = Buffer(whole.0.clone());
            buffer.set(at, to);
            Incoming::read(&buffer)
        };
        assert_ne!(change(8, 5), Incoming::Unknown);
        // The number of the message, its size, how many descriptors there are, a port, its right, and the length
        for (at, to) in [
            (20, 5),
            (4, 1000),
            (4, 30),
            (24, 2),
            (24, u32::MAX),
            (28, 0),
            (36, MOVE_RECEIVE << 16),
            (40, 9),
            (40, u32::MAX),
        ] {
            assert_eq!(change(at, to), Incoming::Unknown, "{to} at {at}");
        }
        assert_eq!(change(20, NO_SENDERS as u32), Incoming::Gone);
        assert_eq!(change(20, SEND_ONCE as u32), Incoming::Notice);
    }

    #[test]
    fn a_request_and_its_answer() {
        let mut buffer = Buffer::for_request();
        for (at, number) in [
            (0, COMPLEX | MOVE_SEND << 8 | MOVE_SEND_ONCE),
            (4, 40),
            (8, 77),
            (20, REQUEST as u32),
            (24, 1),
            (80, 1234),
        ] {
            buffer.set(at, number);
        }
        assert_eq!(take_request(&mut buffer), Some((1234, 77)));
        // It can only be taken once.
        assert_eq!(take_request(&mut buffer), None);
        let answer = Outgoing::ports(77, 5, 6);
        assert_eq!(answer.size, 24 + 4 + 2 * 12);
        let numbers = [0, 8, 20, 24, 28, 36, 40, 48].map(|at| answer.buffer.number(at));
        let expected = [
            COMPLEX | MOVE_SEND_ONCE,
            77,
            PORTS as u32,
            2,
            5,
            MOVE_RECEIVE << 16,
            6,
            MOVE_SEND << 16,
        ];
        assert_eq!(numbers, expected);
    }
}
