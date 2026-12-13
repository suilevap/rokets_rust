//! Sprites as flat textured quads in the 3D world, tinted by the baked
//! light where they stand (the C# game multiplied everything under the
//! light layer by it).
//!
//! Sprite images are loaded with the map (see `game.rs`), so their sizes
//! are known when entities spawn: a sprite is `pixels × scale / 32` world
//! units, like `ConvertUnits.ToSimUnits(view.Width) × scale`.

use std::collections::HashMap;

use bevy::prelude::*;

use crate::game::LoadedMap;
use crate::render::layers::Layer;
use crate::units::px;

#[derive(Clone, Debug)]
pub struct SpriteInfo {
    pub image: Handle<Image>,
    /// Size in the C# game's pixels.
    pub size: Vec2,
}

/// The sprites loaded for the current map, by lower-case content name.
#[derive(Clone, Debug, Default)]
pub struct SpriteSet(HashMap<String, SpriteInfo>);

impl SpriteSet {
    pub fn insert(&mut self, name: &str, info: SpriteInfo) {
        self.0.insert(name.to_string(), info);
    }

    pub fn get(&self, name: &str) -> Option<&SpriteInfo> {
        self.0.get(name)
    }
}

/// How a sprite is coloured each frame.
#[derive(Component, Clone, Copy, Debug)]
pub struct SpriteTint {
    /// Straight sRGB colour and alpha (the opacity), multiplied with the
    /// texture. Never a channel above the alpha to mean "adds light": a
    /// sprite that adds light is drawn additively instead.
    pub color: [f32; 4],
    /// Multiply by the light map at the sprite's position.
    pub lit: bool,
}

/// One quad mesh shared by every sprite.
#[derive(Resource)]
pub struct UnitQuad(pub Handle<Mesh>);

pub struct SpritePlugin;

impl Plugin for SpritePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, make_unit_quad).add_systems(
            PostUpdate,
            tint_sprites
                .after(TransformSystems::Propagate)
                .run_if(resource_exists::<LoadedMap>),
        );
    }
}

fn make_unit_quad(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>) {
    commands.insert_resource(UnitQuad(meshes.add(Rectangle::new(1.0, 1.0))));
}

/// A sprite quad's components; the transform (`.2`) may be moved.
pub type SpriteQuad = (
    Mesh3d,
    MeshMaterial3d<StandardMaterial>,
    Transform,
    SpriteTint,
);

/// Components for a sprite quad: `scale` is the entity's scale from the
/// XML, `layer` decides its height and its place in the draw order (see
/// `layers.rs`). The quad's parent must sit on the ground plane (z = 0).
pub fn sprite_bundle(
    info: &SpriteInfo,
    scale: f32,
    layer: Layer,
    tint: SpriteTint,
    quad: &UnitQuad,
    materials: &mut Assets<StandardMaterial>,
) -> SpriteQuad {
    let size = info.size * px(1.0) * scale;
    let material = materials.add(StandardMaterial {
        base_color: Color::srgba(tint.color[0], tint.color[1], tint.color[2], tint.color[3]),
        base_color_texture: Some(info.image.clone()),
        alpha_mode: AlphaMode::Blend,
        unlit: true,
        double_sided: true,
        cull_mode: None,
        depth_bias: layer.depth_bias(),
        ..default()
    });
    (
        Mesh3d(quad.0.clone()),
        MeshMaterial3d(material),
        Transform::from_xyz(0.0, 0.0, layer.z()).with_scale(size.extend(1.0)),
        tint,
    )
}

fn tint_sprites(
    map: Res<LoadedMap>,
    sprites: Query<(&SpriteTint, &GlobalTransform, &MeshMaterial3d<StandardMaterial>)>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    for (tint, transform, material) in &sprites {
        let [r, g, b, a] = tint.color;
        let l = if tint.lit {
            // Reflected light keeps silhouettes legible in the low ambient
            // corridors. Preserve lamp colours, tint pulses and damage fades.
            let [r, g, b] = map.light_at(transform.translation().truncate());
            [0.23 + r * 0.82, 0.30 + g * 0.76, 0.33 + b * 0.69]
        } else {
            [1.0; 3]
        };
        // The light is a multiplier of linear light; the tint is sRGB.
        let base = Color::srgba(r, g, b, a).to_linear();
        let color = Color::linear_rgba(base.red * l[0], base.green * l[1], base.blue * l[2], a);
        // Only touch materials whose colour changes: a write re-uploads it.
        if materials.get(&material.0).is_some_and(|m| m.base_color != color)
            && let Some(mut mat) = materials.get_mut(&material.0)
        {
            mat.base_color = color;
        }
    }
}
