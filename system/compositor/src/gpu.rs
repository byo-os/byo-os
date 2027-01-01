//! What others use of Bevy's renderer. Without the feature `gpu`, [`no_gpu.rs`](no_gpu.rs) is here instead, so that they
//! don't have to know which one it is. See `MEMORY.md`.

use bevy::core_pipeline::tonemapping::{DebandDither, Tonemapping};
pub use bevy::pbr::{MeshMaterial3d, StandardMaterial};
use bevy::post_process::bloom::Bloom;
pub use bevy::prelude::AlphaMode;
use bevy::prelude::{Bundle, Has, Msaa};
use bevy::render::render_resource::PollType;
pub use bevy::render::renderer::RenderDevice;
use bevy::render::settings::WgpuFeatures;
pub use bevy::render::view::screenshot::{Captured, Capturing, Screenshot, ScreenshotCaptured};
pub use bevy::ui_render::prelude::{MaterialNode, UiMaterial};

/// Whether a camera makes what is very bright glow
pub type HasBloom = Has<Bloom>;

/// For cameras that leave colors as they are. The one that everything ends up in changes them, if at all.
pub fn exact_colors() -> impl Bundle {
    (Tonemapping::None, DebandDither::Disabled)
}

/// The same for those that only draw UI. They don't use the textures for smooth edges, which would be there otherwise.
pub fn only_ui() -> impl Bundle {
    (exact_colors(), Msaa::Off)
}

/// The largest side that the picture of all screens can have
pub fn max_texture_size(device: &RenderDevice) -> u32 {
    device.limits().max_texture_dimension_2d
}

/// Whether a shadow can only fall on what is there already
pub fn can_be_atop(device: &RenderDevice) -> bool {
    device
        .features()
        .contains(WgpuFeatures::DUAL_SOURCE_BLENDING)
}

/// Look whether the GPU is done with something.
pub fn poll(device: &RenderDevice) {
    let _ = device.poll(PollType::Poll);
}
