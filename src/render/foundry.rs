//! Material for the deck and Primitive3d wall faces. The hardware uses
//! vertex paint and normals. UV.y selects the surface, UV.x carries the
//! cone radius for the pressure wave. No level texture is sampled.
use bevy::asset::{AssetPath, embedded_asset, embedded_path};
use bevy::prelude::*;
use bevy::render::render_resource::AsBindGroup;
use bevy::shader::ShaderRef;

pub(super) struct FoundryPlugin;

impl Plugin for FoundryPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "foundry.wesl");
        app.add_plugins(MaterialPlugin::<Foundry>::default());
    }
}

#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub(super) struct Foundry {
    #[uniform(0)]
    enamel: LinearRgba,
}

impl Default for Foundry {
    fn default() -> Self {
        Self {
            enamel: LinearRgba::rgb(0.032, 0.078, 0.099),
        }
    }
}

impl Material for Foundry {
    fn fragment_shader() -> ShaderRef {
        Self::vertex_shader()
    }

    fn vertex_shader() -> ShaderRef {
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
pub(super) const FACE: [[f32; 2]; 4] = [[0.0, 0.0]; 4];
pub(super) const METAL: [f32; 2] = [0., 1.];
pub(super) const LAMP: [f32; 2] = [0., 2.];
pub(super) const CONE: f32 = 3.;
pub(super) const BUS: f32 = 10.;

// The opaque hardware repurposes vertex alpha as a motion selector.
// UV carries a pivot offset, or a phase and stroke for the pistons.
pub(super) const IMPELLER: f32 = 2.;
pub(super) const COOLER: f32 = 3.;
pub(super) const PISTON: f32 = 4.;
pub(super) const ARC: f32 = 5.;

// Linear colours, shared by the wall profiles and speaker assemblies.
pub(super) const INK: Vec3 = Vec3::new(0.006, 0.015, 0.024);
pub(super) const BLUE: Vec3 = Vec3::new(0.032, 0.085, 0.117);
pub(super) const STEEL: Vec3 = Vec3::new(0.115, 0.245, 0.278);
pub(super) const BRASS: Vec3 = Vec3::new(0.57, 0.297, 0.108);
pub(super) const IVORY: Vec3 = Vec3::new(0.81, 0.708, 0.489);
pub(super) const CYAN: Vec3 = Vec3::new(0.10, 0.88, 0.81);
