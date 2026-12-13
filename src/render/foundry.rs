//! A shared metal finish for the deck, bulkheads and inlaid brass.
//! Project the base metals in world space and unwrap long strips in metres.
//! The integer part of UV.y identifies the region of the atlas in foundry.wesl.
use bevy::asset::{AssetPath, embedded_asset, embedded_path, load_embedded_asset};
use bevy::prelude::*;
use bevy::render::render_resource::AsBindGroup;
use bevy::shader::ShaderRef;

pub(super) struct FoundryPlugin;

impl Plugin for FoundryPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "foundry.wesl");
        embedded_asset!(app, "art/foundry.png");
        app.add_plugins(MaterialPlugin::<Foundry>::default());
    }
}

#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub(super) struct Foundry {
    #[texture(0)]
    #[sampler(1)]
    atlas: Handle<Image>,
}

impl Foundry {
    pub fn new(server: &AssetServer) -> Self {
        Self {
            atlas: load_embedded_asset!(server, "art/foundry.png"),
        }
    }
}

impl Material for Foundry {
    fn fragment_shader() -> ShaderRef {
        AssetPath::from_path_buf(embedded_path!("foundry.wesl"))
            .with_source("embedded")
            .into()
    }

    fn enable_prepass() -> bool {
        false
    }

    fn enable_shadows() -> bool {
        false
    }
}

pub(super) const DECK: [[f32; 2]; 4] = [[0.0, -2.0]; 4];
pub(super) const CAP: [[f32; 2]; 4] = [[0.0, -1.0]; 4];
pub(super) const GUTTER: f32 = 2.0;
pub(super) const CORNICE: f32 = 4.0;
pub(super) const INLAY: f32 = 6.0;

/// Project both endpoints on the wall tangent. Neighbouring faces share
/// their texture coordinates even across changes in the light diagonal.
pub(super) fn face(a: Vec2, b: Vec2) -> [[f32; 2]; 4] {
    let axis = (b - a).normalize_or_zero() / 13.8;
    let (u, v) = (a.dot(axis), b.dot(axis));
    [[u, 1.0], [v, 1.0], [v, 0.0], [u, 0.0]]
}
