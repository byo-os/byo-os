//! Which components objects have, and how the ECS keeps them in little memory.
//!
//! All entities with the same set of components share a table, and there is another one for each other set. None of these
//! goes away or gets smaller. So:
//!
//! - An object gets everything that it usually has at once, instead of going through a table for each of them.
//! - What most objects have sooner or later, such as [`EventSubscriptions`], is always there, and empty if there is nothing.
//! - Rare ones have `#[component(storage = "SparseSet")]`, which keeps them elsewhere. [`crate::render::skip`] looks at
//!   these, too.
//! - Large ones are in memory of their own, such as [`ViewProps`].
//!
//! Besides, each set of components has lists that go up to the highest number of a component or bundle in it, and numbers
//! are given in the order in which they come up. Bevy has hundreds of its own, so ours come [first](register).

use bevy::a11y::AccessibilityNode;
use bevy::app::{Inherited, Propagate};
use bevy::picking::hover::PickingInteraction;
use bevy::prelude::*;
use bevy::text::{Strikethrough, Underline};
use bevy::ui::widget::TextShadow;
use bevy::ui::{CalculatedClip, ComputedUiRenderTargetInfo, ComputedUiTargetCamera};

use crate::components::{ByoText, ByoView};
use crate::events::config::EventSubscriptions;
use crate::gpu::MaterialNode;
use crate::measure::FitWatch;
use crate::native::Aria;
use crate::props::text::TextProps;
use crate::props::view::ViewProps;
use crate::render::edges::EdgesMaterial;
use crate::render::group::Effects;
use crate::render::matter::MatterMaterial;
use crate::render::relief::ReliefMaterial;
use crate::resize::PreviousSize;
use crate::style::concentric::Concentric;
use crate::style::edges::Edges;
use crate::style::matter::MatterLook;
use crate::style::{Drawn, OwnPointerEvents};
use crate::text::Marks;
use crate::transition::state::ActiveTransitions;
use crate::tree::ByoNode;

/// What can be seen of a view, a tty, or a layer within the layout
pub fn box_parts() -> impl Bundle {
    (
        BackgroundColor::default(),
        BorderColor::default(),
        BoxShadow::default(),
        BackgroundGradient::default(),
        Effects::default(),
        ActiveTransitions::default(),
        pointer_parts(),
    )
}

/// What pointers do to something
pub fn pointer_parts() -> impl Bundle {
    (
        EventSubscriptions::default(),
        OwnPointerEvents::default(),
        // The same as without it
        Pickable::default(),
        PickingInteraction::None,
    )
}

pub fn view_parts() -> impl Bundle {
    (ByoView, ViewProps::default(), Node::default(), box_parts())
}

pub fn text_parts(props: TextProps) -> impl Bundle {
    let content = props.content.clone().unwrap_or_default();
    (
        ByoText,
        props,
        Text::new(content),
        TextFont::default(),
        TextColor::default(),
        Marks::default(),
        Drawn::default(),
        pointer_parts(),
    )
}

/// Give the lowest numbers to what most entities have. This has to come before all plugins.
pub fn register(world: &mut World) {
    fn bundle<B: Bundle, P>(world: &mut World, _: fn(P) -> B) {
        world.register_bundle::<B>();
    }
    bundle(world, |node: ByoNode| (node, view_parts()));
    bundle(world, |node: ByoNode| {
        (node, text_parts(TextProps::default()))
    });
    fn each<B: Bundle>(world: &mut World) {
        world.register_bundle::<B>();
    }
    // What we or Bevy add later, or remove in case that it is there
    for register in [
        each::<ChildOf>,
        each::<Children>,
        each::<Propagate<ComputedUiTargetCamera>>,
        each::<Propagate<ComputedUiRenderTargetInfo>>,
        each::<Inherited<ComputedUiTargetCamera>>,
        each::<Inherited<ComputedUiRenderTargetInfo>>,
        each::<ComputedUiTargetCamera>,
        each::<ComputedUiRenderTargetInfo>,
        each::<CalculatedClip>,
        each::<ZIndex>,
        each::<ScrollPosition>,
        each::<PreviousSize>,
        each::<ImageNode>,
        each::<AccessibilityNode>,
        each::<Outline>,
        each::<Aria>,
        each::<Edges>,
        each::<MaterialNode<EdgesMaterial>>,
        each::<MatterLook>,
        each::<MaterialNode<MatterMaterial>>,
        each::<MaterialNode<ReliefMaterial>>,
        each::<Concentric>,
        each::<FitWatch>,
        each::<TextShadow>,
        each::<Underline>,
        each::<Strikethrough>,
    ] {
        register(world);
    }
}
