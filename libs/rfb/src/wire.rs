//! Numbers and bytes as they come, and the messages that go out.

use std::io::{self, Read};

use crate::client::Problem;

/// More than that can only be a mistake, or an attack.
const MOST_BYTES: usize = 256 << 20;

pub struct Input(pub Box<dyn Read + Send>);

impl Input {
    pub fn fill(&mut self, buffer: &mut [u8]) -> Result<(), Problem> {
        self.0.read_exact(buffer).map_err(|e| match e.kind() {
            io::ErrorKind::UnexpectedEof => Problem::Lost(String::new()),
            _ => Problem::Lost(e.to_string()),
        })
    }

    pub fn bytes(&mut self, count: usize) -> Result<Vec<u8>, Problem> {
        if count > MOST_BYTES {
            return Err(Problem::Broken("too much data at once"));
        }
        // Memory is only taken as the data comes, whatever the other side says.
        let mut bytes = Vec::new();
        let mut rest = count;
        while rest > 0 {
            let part = rest.min(1 << 20);
            let start = bytes.len();
            bytes.resize(start + part, 0);
            self.fill(&mut bytes[start..])?;
            rest -= part;
        }
        Ok(bytes)
    }

    pub fn skip(&mut self, count: usize) -> Result<(), Problem> {
        let mut buffer = [0; 4096];
        let mut rest = count;
        while rest > 0 {
            let part = rest.min(buffer.len());
            self.fill(&mut buffer[..part])?;
            rest -= part;
        }
        Ok(())
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], Problem> {
        let mut bytes = [0; N];
        self.fill(&mut bytes)?;
        Ok(bytes)
    }

    pub fn u8(&mut self) -> Result<u8, Problem> {
        Ok(self.array::<1>()?[0])
    }

    pub fn u16(&mut self) -> Result<u16, Problem> {
        self.array().map(u16::from_be_bytes)
    }

    pub fn u32(&mut self) -> Result<u32, Problem> {
        self.array().map(u32::from_be_bytes)
    }

    pub fn i32(&mut self) -> Result<i32, Problem> {
        self.array().map(i32::from_be_bytes)
    }
}

/// What each pixel is: 4 bytes, which are blue, green, red and nothing, as in `xrgb8888`
pub fn pixel_format() -> Vec<u8> {
    let mut message = vec![0, 0, 0, 0];
    // 32 bits, of which 24 are colors, little endian, with colors and not indexes
    message.extend([32, 24, 0, 1]);
    message.extend([0, 255, 0, 255, 0, 255]);
    // Where red, green and blue are, and nothing
    message.extend([16, 8, 0, 0, 0, 0]);
    message
}

pub fn encodings(all: &[i32]) -> Vec<u8> {
    let mut message = vec![2, 0];
    message.extend((all.len() as u16).to_be_bytes());
    message.extend(all.iter().flat_map(|e| e.to_be_bytes()));
    message
}

pub fn request(is_incremental: bool, (width, height): (u32, u32)) -> Vec<u8> {
    let mut message = vec![3, u8::from(is_incremental), 0, 0, 0, 0];
    message.extend((width as u16).to_be_bytes());
    message.extend((height as u16).to_be_bytes());
    message
}

pub fn key(is_down: bool, symbol: u32) -> Vec<u8> {
    let mut message = vec![4, u8::from(is_down), 0, 0];
    message.extend(symbol.to_be_bytes());
    message
}

/// The one of QEMU, with the number of the key on an old PC
pub fn numbered_key(is_down: bool, symbol: u32, number: u32) -> Vec<u8> {
    let mut message = vec![255, 0, 0, u8::from(is_down)];
    message.extend(symbol.to_be_bytes());
    message.extend(number.to_be_bytes());
    message
}

pub fn pointer(buttons: u8, x: u16, y: u16) -> Vec<u8> {
    let mut message = vec![5, buttons];
    message.extend(x.to_be_bytes());
    message.extend(y.to_be_bytes());
    message
}

/// A wish for another size, with only one screen
pub fn resize((width, height): (u16, u16), screen: u32, flags: u32) -> Vec<u8> {
    let [width, height] = [width, height].map(u16::to_be_bytes);
    let mut message = vec![251, 0];
    message.extend([width, height].concat());
    message.extend([1, 0]);
    message.extend(screen.to_be_bytes());
    message.extend([0, 0, 0, 0]);
    message.extend([width, height].concat());
    message.extend(flags.to_be_bytes());
    message
}
