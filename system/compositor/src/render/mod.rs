//! What is drawn where: windows and layers in 3D, and groups within the UI.

#[cfg(feature = "gpu")]
pub mod backdrop;
pub mod cover;
pub mod detail;
pub mod edges;
pub mod group;
pub mod keep;
pub mod layer;
pub mod matter;
pub mod mirror;
pub mod relief;
#[cfg(feature = "gpu")]
pub mod rings;
pub mod skip;
pub mod splash;
#[cfg(feature = "gpu")]
pub mod stack;
#[cfg(feature = "gpu")]
mod turn;

use bevy::asset::AssetApp;

/// Our materials as assets that only say what there is to draw
pub fn init_materials(app: &mut bevy::app::App) {
    app.init_asset::<crate::gpu::StandardMaterial>()
        .init_asset::<group::GroupMaterial>()
        .init_asset::<relief::ReliefMaterial>()
        .init_asset::<edges::EdgesMaterial>()
        .init_asset::<matter::MatterMaterial>()
        .init_asset::<splash::SplashMaterial>();
}
