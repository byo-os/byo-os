//! A client for RFB, the protocol of VNC. It works over anything that can be read and written, and shows the picture in
//! a `buffer`. See `RFB.md`.
//!
//! ```ignore
//! let client = Client::connect(Transport::unix(stream)?, Options::default(), move |event| { … });
//! let mut surface = Surface::default();
//! // Event::Picture, or `!release` said that there is something to do:
//! if let Some(props) = surface.show(client.picture()) { page.put("buffer", "pixels", &props); }
//! ```

mod client;
mod clipboard;
mod decode;
mod des;
pub mod keys;
mod picture;
mod surface;
mod transport;
mod wire;

#[cfg(test)]
mod tests;

pub use client::{Client, Event, Options, Problem, buttons};
pub use picture::{Cursor, Picture, Rect};
pub use surface::Surface;
pub use transport::Transport;
