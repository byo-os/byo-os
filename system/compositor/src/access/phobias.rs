//! `phobias` of `appearance`: emoji of what someone can't look at are plain squares, in all texts.

use bevy::prelude::*;
use byo_access::phobias::Avoided;

use crate::props::text::TextProps;
use crate::style::theme::{AppearanceProps, Made};

#[derive(Resource, Default)]
pub struct Hidden {
    names: String,
    pub avoided: Avoided,
}

/// Update system, before texts are made
pub fn update(
    appearances: Query<(&AppearanceProps, &Made)>,
    mut hidden: ResMut<Hidden>,
    mut texts: Query<&mut TextProps>,
) {
    let last = appearances.iter().max_by_key(|(_, made)| made.0);
    let names = last.and_then(|(props, _)| props.phobias.as_deref());
    let names = names.unwrap_or_default();
    if hidden.names == names {
        return;
    }
    hidden.avoided = Avoided::parse(names);
    names.clone_into(&mut hidden.names);
    texts.iter_mut().for_each(|mut text| text.set_changed());
}
