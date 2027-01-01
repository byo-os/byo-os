//! Pixel formats, by the names that `drm_fourcc.h` and Wayland have for them.

use bevy::math::UVec2;
use wgpu_types::TextureFormat;

/// What the numbers in the textures mean. The same as in `convert.wgsl`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum Model {
    /// Colors are multiplied by alpha.
    Rgba = 0,
    /// There is no alpha.
    Rgbx = 1,
    /// One plane with Y, and one with U and V.
    Yuv2 = 2,
    /// Planes with Y, U and V.
    Yuv3 = 3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Plane {
    pub texture: TextureFormat,
    pub bytes_per_pixel: u32,
    /// How many pixels of the image each of the plane is for, in both directions.
    pub step: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Format {
    pub model: Model,
    /// Red and blue are the other way round than in the texture's format.
    pub swap: bool,
    pub planes: &'static [Plane],
}

const fn plane(texture: TextureFormat, bytes_per_pixel: u32, step: u32) -> Plane {
    Plane {
        texture,
        bytes_per_pixel,
        step,
    }
}

const BGRA: &[Plane] = &[plane(TextureFormat::Bgra8Unorm, 4, 1)];
const RGBA: &[Plane] = &[plane(TextureFormat::Rgba8Unorm, 4, 1)];
const RGB10: &[Plane] = &[plane(TextureFormat::Rgb10a2Unorm, 4, 1)];
const RGBA16F: &[Plane] = &[plane(TextureFormat::Rgba16Float, 8, 1)];
const NV12: &[Plane] = &[
    plane(TextureFormat::R8Unorm, 1, 1),
    plane(TextureFormat::Rg8Unorm, 2, 2),
];
/// Ten bits, which are the upper ones of sixteen.
const P010: &[Plane] = &[
    plane(TextureFormat::R16Unorm, 2, 1),
    plane(TextureFormat::Rg16Unorm, 4, 2),
];
const YUV420: &[Plane] = &[
    plane(TextureFormat::R8Unorm, 1, 1),
    plane(TextureFormat::R8Unorm, 1, 2),
    plane(TextureFormat::R8Unorm, 1, 2),
];

impl Format {
    #[cfg(all(target_os = "linux", feature = "gpu"))]
    pub const NAMES: &[&str] = &[
        "argb8888",
        "xrgb8888",
        "abgr8888",
        "xbgr8888",
        "abgr2101010",
        "xbgr2101010",
        "argb2101010",
        "xrgb2101010",
        "abgr16161616f",
        "xbgr16161616f",
        "nv12",
        "p010",
        "yuv420",
    ];

    pub fn parse(name: &str) -> Option<Self> {
        let (model, swap, planes) = match name {
            "argb8888" => (Model::Rgba, false, BGRA),
            "xrgb8888" => (Model::Rgbx, false, BGRA),
            "abgr8888" => (Model::Rgba, false, RGBA),
            "xbgr8888" => (Model::Rgbx, false, RGBA),
            "abgr2101010" => (Model::Rgba, false, RGB10),
            "xbgr2101010" => (Model::Rgbx, false, RGB10),
            "argb2101010" => (Model::Rgba, true, RGB10),
            "xrgb2101010" => (Model::Rgbx, true, RGB10),
            "abgr16161616f" => (Model::Rgba, false, RGBA16F),
            "xbgr16161616f" => (Model::Rgbx, false, RGBA16F),
            "nv12" => (Model::Yuv2, false, NV12),
            "p010" => (Model::Yuv2, false, P010),
            "yuv420" => (Model::Yuv3, false, YUV420),
            _ => return None,
        };
        Some(Self {
            model,
            swap,
            planes,
        })
    }
}

impl Format {
    /// Whether not all GPUs can use it.
    pub fn is_rare(&self) -> bool {
        self.planes[0].texture == TextureFormat::R16Unorm
    }
}

impl Plane {
    pub fn size(&self, image: UVec2) -> UVec2 {
        UVec2::new(image.x.div_ceil(self.step), image.y.div_ceil(self.step))
    }
}
