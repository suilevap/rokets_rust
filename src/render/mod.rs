//! Rendering: the map meshes, sprites as lit quads, the camera.
//!
//! The world is real 3D geometry in the physics plane (x, y) with z up:
//! walls rise above z = 0, floor tiles sit below it, cars and pickups ride
//! just above it. Everything is unlit (colours carry the baked light), so
//! the picture does not depend on Bevy's lighting.

pub mod additive_light;
pub mod animate;
pub(crate) mod art;
pub mod camera;
pub mod dark_corners;
mod deck;
mod resonator;
mod wave;
pub mod dirty_lens;
pub mod effect_canvas;
mod foundry;
pub mod frozen_glass;
pub mod layers;
pub mod glow;
pub mod light_layer;
pub mod lines;
pub mod map_mesh;
pub mod outland;
pub mod particles;
mod running_lights;
pub mod shadow;
pub mod snow;
pub mod spin;
pub mod sprite;
pub mod wall_ao;
pub mod wall_outline;

use bevy::prelude::*;

use crate::game::{GameState, LoadedMap, MapEntity};

pub struct RenderPlugin;

impl Plugin for RenderPlugin {
    fn build(&self, app: &mut App) {
        art::register(app);
        // `Renderer.Draw` clears to the background colour; it shows past
        // the outland's rim.
        let [r, g, b] = map_mesh::BACKGROUND;
        app.insert_resource(ClearColor(Color::srgb(r, g, b)))
            .add_plugins((
                camera::CameraPlugin,
                foundry::FoundryPlugin,
                sprite::SpritePlugin,
                lines::LinePlugin,
                additive_light::AdditiveLightPlugin,
                dirty_lens::DirtyLensPlugin,
                dark_corners::DarkCornersPlugin,
                effect_canvas::EffectCanvasPlugin,
                snow::SnowPlugin,
                frozen_glass::FrozenGlassPlugin,
                wall_ao::WallAoPlugin,
                shadow::ShadowPlugin,
                glow::GlowPlugin,
                particles::ParticlesPlugin,
            ))
            .add_plugins(running_lights::RunningLightsPlugin)
            .add_systems(OnEnter(GameState::Playing), spawn_map_meshes);
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_map_meshes(
    server: Res<AssetServer>,
    mut plates: ResMut<Assets<foundry::Foundry>>,
    mut commands: Commands,
    map: Res<LoadedMap>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut line_materials: ResMut<Assets<lines::LineMaterial>>,
) {
    let (floor, walls, outline) = map_mesh::build_level(&map);
    let material = plates.add(foundry::Foundry::new(&server));
    for section in floor.sections() {
        commands.spawn((
            Name::new("Resonator deck"),
            MapEntity,
            Mesh3d(meshes.add(section)),
            MeshMaterial3d(material.clone()),
            Transform::default(),
        ));
    }
    let outland = outland::build_outland(
        map.grid.width,
        map.grid.height,
        map.cell.0,
        outland::corner_colors(&map),
    );
    commands.spawn((
        Name::new("Outland"),
        MapEntity,
        Mesh3d(meshes.add(outland)),
        // Seen from inside the funnel, whichever way its quads wind.
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::srgb(0.12, 0.27, 0.30),
            unlit: true,
            cull_mode: None,
            ..default()
        })),
        Transform::default(),
    ));
    let (quad, light, transform) = light_layer::build_light_layer(&map, &mut images);
    commands.spawn((
        Name::new("Light layer"),
        MapEntity,
        Mesh3d(meshes.add(quad)),
        MeshMaterial3d(materials.add(light)),
        transform,
    ));
    commands.spawn((
        Name::new("Wall outline"),
        MapEntity,
        Mesh3d(meshes.add(outline)),
        MeshMaterial3d(line_materials.add(lines::LineMaterial {
            color: LinearRgba::BLACK,
            camera_offset: wall_outline::LIFT,
        })),
        Transform::default(),
    ));
    commands.spawn((
        Name::new("Walls mesh"),
        MapEntity,
        Mesh3d(meshes.add(walls)),
        MeshMaterial3d(material),
        Transform::default(),
    ));
}
