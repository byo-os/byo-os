//! Seeing, typing and pointing in other ways: `zoom`, `color-filter`, `key-filter`, `pointer-filter`, `key-grab`,
//! `touch-grab` and `pointer-watcher`. Only `byo-accessibility` makes these. See `ACCESSIBILITY.md`.

pub mod grabs;
pub mod keys;
pub mod look;
pub mod phobias;
pub mod places;
pub mod pointers;

use bevy::camera::CameraUpdateSystems;
use bevy::picking::PickingSystems;
use bevy::prelude::*;

pub fn build(app: &mut App) {
    app.init_resource::<look::Looks>()
        .init_resource::<look::Anchor>()
        .init_resource::<phobias::Hidden>()
        .init_resource::<pointers::Steadied>()
        .init_resource::<pointers::MouseKeys>()
        .add_systems(First, grabs::take_fingers.before(PickingSystems::Input))
        .add_systems(
            First,
            pointers::go_on
                .after(PickingSystems::Input)
                .before(crate::screens::send_remote),
        )
        .add_systems(
            First,
            (pointers::steady, look::stay_below)
                .chain()
                .after(crate::screens::to_plane)
                .before(crate::screens::draw_own),
        )
        .add_message::<places::PlacesRequest>()
        .add_systems(
            PostUpdate,
            places::respond.after(bevy::ui::UiSystems::PostLayout),
        )
        .add_systems(Update, phobias::update.before(crate::style::reconcile_text))
        .add_systems(First, pointers::tell.after(pointers::steady))
        .add_systems(Update, pointers::set_times)
        .add_systems(
            PostUpdate,
            look::update
                .after(crate::screens::arrange)
                .after(CameraUpdateSystems)
                .before(crate::screens::fit_plane),
        );
}
