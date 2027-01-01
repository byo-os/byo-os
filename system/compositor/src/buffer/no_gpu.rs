//! Where programs can't share memory of the GPU. See `gpu.rs`.

#[cfg(feature = "gpu")]
pub use import::{Import, hand_over};

#[derive(Debug, Clone)]
pub enum GpuMemory {}

impl GpuMemory {
    pub fn open(_: &str, _: &[u64], _: &[u64], _: &str) -> Result<Self, String> {
        Err("this only works on Linux".into())
    }
}

#[derive(Debug, Default)]
pub struct Support {
    pub device: Option<(i64, i64)>,
}

impl Support {
    pub fn list(&self) -> String {
        String::new()
    }
}

/// What the renderer would do with it
#[cfg(feature = "gpu")]
mod import {
    use bevy::math::UVec2;
    use bevy::render::render_resource::TextureView;
    use bevy::render::renderer::{RenderAdapter, RenderDevice};
    use wgpu::CommandBuffer;

    use super::super::format::Format;
    use super::{GpuMemory, Support};

    impl Support {
        pub fn of(_: &RenderDevice, _: &RenderAdapter) -> Self {
            Self::default()
        }
    }

    pub struct Import {
        never: GpuMemory,
        pub views: Vec<TextureView>,
    }

    impl Import {
        pub fn new(
            _: &RenderDevice,
            _: &Support,
            memory: &GpuMemory,
            _: Format,
            _: UVec2,
        ) -> Result<Self, String> {
            match *memory {}
        }

        pub fn is_of(&self, _: &GpuMemory, _: Format, _: UVec2) -> bool {
            match self.never {}
        }

        pub fn is_like(&self, _: Format, _: UVec2) -> bool {
            match self.never {}
        }
    }

    pub fn hand_over(device: &RenderDevice, _: &[&Import], _: bool) -> CommandBuffer {
        device.create_command_encoder(&Default::default()).finish()
    }
}
