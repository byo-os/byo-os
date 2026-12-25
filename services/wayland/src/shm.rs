//! `wl_shm`: memory that clients share with us.
//!
//! We never look at it, but tell the compositor where it is. Smithay's own implementation
//! doesn't give out the file descriptors, so this is another one.

use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::fs::FileExt as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};

use smithay::reexports::wayland_server::protocol::wl_buffer::{self, WlBuffer};
use smithay::reexports::wayland_server::protocol::wl_shm::{self, Format, WlShm};
use smithay::reexports::wayland_server::protocol::wl_shm_pool::{self, WlShmPool};
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource, WEnum,
};

use crate::state::State;

/// What the compositor can show, and what it calls that.
const FORMATS: [(Format, &str, i32); 12] = [
    (Format::Argb8888, "argb8888", 4),
    (Format::Xrgb8888, "xrgb8888", 4),
    (Format::Abgr8888, "abgr8888", 4),
    (Format::Xbgr8888, "xbgr8888", 4),
    (Format::Argb2101010, "argb2101010", 4),
    (Format::Xrgb2101010, "xrgb2101010", 4),
    (Format::Abgr2101010, "abgr2101010", 4),
    (Format::Xbgr2101010, "xbgr2101010", 4),
    (Format::Abgr16161616f, "abgr16161616f", 8),
    (Format::Xbgr16161616f, "xbgr16161616f", 8),
    (Format::Nv12, "nv12", 1),
    (Format::Yuv420, "yuv420", 1),
];

#[derive(Debug)]
pub struct Pool {
    fd: OwnedFd,
    size: AtomicI32,
}

#[derive(Debug, Clone)]
pub struct ShmBuffer {
    /// Stays open as long as the compositor may look at it.
    pool: Arc<Pool>,
    pub offset: i32,
    pub width: i32,
    pub height: i32,
    pub stride: i32,
    pub format: &'static str,
}

impl ShmBuffer {
    pub fn path(&self) -> String {
        let fd = self.pool.fd.as_raw_fd();
        format!("/proc/{}/fd/{fd}", std::process::id())
    }

    /// Bytes from one row to the next, for each plane.
    pub fn strides(&self) -> String {
        match self.format {
            "nv12" => format!("{0} {0}", self.stride),
            "yuv420" => format!("{} {1} {1}", self.stride, self.stride / 2),
            _ => self.stride.to_string(),
        }
    }

    /// Fill it with pixels that have no gaps between the rows.
    pub fn write(&self, pixels: &[u8]) -> io::Result<()> {
        // This isn't mapped, because the client could make it smaller in the meantime.
        let file = File::from(self.pool.fd.try_clone()?);
        let rows = pixels.chunks_exact(self.width as usize * 4);
        for (i, row) in rows.take(self.height as usize).enumerate() {
            let at = self.offset as u64 + i as u64 * self.stride as u64;
            file.write_all_at(row, at)?;
        }
        Ok(())
    }

    /// Where each plane is.
    pub fn offsets(&self) -> String {
        let luma = self.offset as i64 + self.stride as i64 * self.height as i64;
        match self.format {
            "nv12" => format!("{} {luma}", self.offset),
            "yuv420" => {
                let chroma = (self.stride / 2) as i64 * ((self.height + 1) / 2) as i64;
                format!("{} {luma} {}", self.offset, luma + chroma)
            }
            _ => self.offset.to_string(),
        }
    }
}

pub fn create_global(display: &DisplayHandle) {
    display.create_global::<State, WlShm, ()>(2, ());
}

impl GlobalDispatch<WlShm, ()> for State {
    fn bind(
        _: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        shm: New<WlShm>,
        _: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        let shm = data_init.init(shm, ());
        for (format, ..) in FORMATS {
            shm.format(format);
        }
    }
}

impl Dispatch<WlShm, ()> for State {
    fn request(
        _: &mut Self,
        _: &Client,
        shm: &WlShm,
        request: wl_shm::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let wl_shm::Request::CreatePool { id, fd, size } = request {
            let size = AtomicI32::new(size);
            let pool = data_init.init(id, Arc::new(Pool { fd, size }));
            if pool.data::<Arc<Pool>>().is_some_and(|p| p.size() <= 0) {
                shm.post_error(wl_shm::Error::InvalidStride, "invalid wl_shm_pool size");
            }
        }
    }
}

impl Pool {
    fn size(&self) -> i32 {
        self.size.load(Ordering::Relaxed)
    }
}

impl Dispatch<WlShmPool, Arc<Pool>> for State {
    fn request(
        _: &mut Self,
        _: &Client,
        resource: &WlShmPool,
        request: wl_shm_pool::Request,
        pool: &Arc<Pool>,
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            wl_shm_pool::Request::CreateBuffer {
                id,
                offset,
                width,
                height,
                stride,
                format,
            } => {
                let known = |f: Format| FORMATS.iter().find(|k| k.0 == f);
                let known = match format {
                    WEnum::Value(format) => known(format),
                    WEnum::Unknown(_) => None,
                };
                let Some(&(_, format, bytes)) = known else {
                    resource.post_error(wl_shm::Error::InvalidFormat, "unknown format");
                    return;
                };
                let end = offset as i64 + stride as i64 * height as i64;
                let is_valid = offset >= 0
                    && width > 0
                    && height > 0
                    && stride as i64 >= width as i64 * bytes as i64
                    && end <= pool.size() as i64;
                if !is_valid {
                    let message = format!("bad buffer: {width}x{height}, {stride} at {offset}");
                    resource.post_error(wl_shm::Error::InvalidStride, message);
                    return;
                }
                let buffer = ShmBuffer {
                    pool: pool.clone(),
                    offset,
                    width,
                    height,
                    stride,
                    format,
                };
                data_init.init(id, buffer);
            }
            wl_shm_pool::Request::Resize { size } => {
                if size < pool.size() {
                    resource.post_error(wl_shm::Error::InvalidFd, "a pool can't get smaller");
                } else {
                    pool.size.store(size, Ordering::Relaxed);
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<WlBuffer, ShmBuffer> for State {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &WlBuffer,
        _: wl_buffer::Request,
        _: &ShmBuffer,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
    }
}
