//! Deck plates and bulkheads. The four rows of the atlas are two rows of
//! floor, one of wall caps and one of vertical faces. A single material
//! keeps the existing batches intact, including the triangular infill.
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

/// Choose the fittings by address. Never advance the map's tile RNG.
fn variation(x: i32, y: i32) -> u32 {
    let n = (x as u32).wrapping_mul(0x9e37_79b9) ^ (y as u32).wrapping_mul(0x85eb_ca6b);
    (n ^ (n >> 16)).wrapping_mul(0x7feb_352d) >> 24
}

/// Corners TL, TR, BR, BL in map coordinates. Stay half a texel inside
/// the plate so bilinear filtering cannot pick up the next fitting.
fn plate(slot: u32, order: [usize; 4]) -> [[f32; 2]; 4] {
    let origin = Vec2::new((slot % 4) as f32, (slot / 4) as f32) * 128.0;
    let corners = [Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y];
    order.map(|i| ((origin + 0.5 + corners[i] * 127.0) / 512.0).to_array())
}

pub(super) fn deck(x: i32, y: i32) -> [[f32; 2]; 4] {
    // Keep traffic lanes quiet. Occasional grilles, hatches and inlays.
    let slot = match variation(x, y) % 20 {
        n @ 3..=7 => n,
        n => n % 3,
    };
    plate(slot, [3, 2, 1, 0])
}

pub(super) fn cap(x: i32, y: i32, order: [usize; 4]) -> [[f32; 2]; 4] {
    let slot = match variation(x, y) % 16 {
        0 => 10,
        1..=3 => 11,
        4..=7 => 9,
        _ => 8,
    };
    plate(slot, order)
}

pub(super) fn face(x: i32, y: i32) -> [[f32; 2]; 4] {
    plate(12 + variation(x, y) % 4, [3, 2, 1, 0])
}
