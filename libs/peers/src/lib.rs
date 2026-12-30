//! Streams to other devices, for daemons that want to do something with them. `byo-devices` has the connections, the keys
//! and what people allow. This only talks to it, over a socket that nobody else can open. See `API.md`.

mod asker;
mod backoff;
mod error;
pub mod framed;
mod pass;
mod server;
mod stream;
#[cfg(not(target_os = "wasi"))]
pub mod testing;
pub mod wire;

pub use asker::{Asker, Limits};
pub use backoff::Backoff;
pub use error::{Error, reason};
pub use framed::{Frame, FrameReader, FrameWriter, Info, LARGEST_FRAME};
pub use pass::{LINK, Pass, pass_props, serve_props};
pub use server::{Closer, Incoming, Server};
pub use stream::Stream;
pub use wire::{Class, Peer, read_message, write_message};
