//! `BYO_HOST_SHOT=<path.png>`: a picture of the first window, for tests

use std::ffi::OsString;
use std::os::windows::ffi::OsStrExt;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::GENERIC_WRITE;
use windows::Win32::Graphics::Direct2D::Common::D2D1_ALPHA_MODE_PREMULTIPLIED;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::{Error, Interface, PCWSTR, Result};

use crate::draw::Cache;
use crate::gpu::{DPI, Gpu, format};

/// So long nothing may have changed
const STILL: Duration = Duration::from_millis(700);

/// Something that blinks shouldn't keep it from being made.
const LONGEST: Duration = Duration::from_secs(10);

pub struct Shot {
    path: OsString,
    /// End after that
    pub ends: bool,
    /// When something was drawn for the first and for the last time
    drawn: Option<(Instant, Instant)>,
}

impl Shot {
    pub fn wanted() -> Option<Self> {
        Some(Self {
            path: std::env::var_os("BYO_HOST_SHOT")?,
            ends: std::env::var_os("BYO_HOST_SHOT_EXIT").is_some_and(|v| v == "1"),
            drawn: None,
        })
    }

    pub fn path(&self) -> &std::path::Path {
        self.path.as_ref()
    }

    pub fn changed(&mut self) {
        let now = Instant::now();
        let first = self.drawn.map_or(now, |(first, _)| first);
        self.drawn = Some((first, now));
    }

    pub fn next(&self) -> Option<Instant> {
        let (first, last) = self.drawn?;
        Some((last + STILL).min(first + LONGEST))
    }

    pub fn is_due(&self) -> bool {
        self.next().is_some_and(|next| next <= Instant::now())
    }

    pub fn save(
        &self,
        gpu: &Gpu,
        [width, height]: [u32; 2],
        draw: impl FnOnce(ID2D1RenderTarget, &mut Cache) -> Result<()>,
    ) -> Result<()> {
        let path: Vec<u16> = self.path.encode_wide().chain([0]).collect();
        let properties = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
            pixelFormat: format(D2D1_ALPHA_MODE_PREMULTIPLIED),
            dpiX: DPI,
            dpiY: DPI,
            usage: D2D1_RENDER_TARGET_USAGE_NONE,
            minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
        };
        // SAFETY: only calls with values that live long enough
        unsafe {
            let factory: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let kind = &GUID_WICPixelFormat32bppPBGRA;
            let bitmap = factory.CreateBitmap(width, height, kind, WICBitmapCacheOnLoad)?;
            let own: ID2D1Factory = gpu.factory.cast()?;
            let target = own.CreateWicBitmapRenderTarget(&bitmap, &properties)?;
            // It can't use the pictures of the window, as it isn't on the graphics card.
            draw(target, &mut Cache::default())?;
            let stream = factory.CreateStream()?;
            stream.InitializeFromFilename(PCWSTR(path.as_ptr()), GENERIC_WRITE.0)?;
            let encoder = factory.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
            encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
            let (mut frame, mut options) = (None, None);
            encoder.CreateNewFrame(&mut frame, &mut options)?;
            let frame = frame.ok_or_else(Error::empty)?;
            frame.Initialize(options.as_ref())?;
            frame.SetSize(width, height)?;
            let mut kind = GUID_WICPixelFormat32bppBGRA;
            frame.SetPixelFormat(&mut kind)?;
            frame.WriteSource(&bitmap, std::ptr::null())?;
            frame.Commit()?;
            encoder.Commit()
        }
    }
}
