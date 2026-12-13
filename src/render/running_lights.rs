//! Twin headlight pools, turbine spill and rear lamps in a single additive
//! decal. It follows local control through respawns and control transfers,
//! below the props and the car, depth-tested against the map like a trail.
use bevy::asset::{embedded_asset, load_embedded_asset};
use bevy::prelude::*;

use super::{layers::Layer, shadow::CastsShadow, sprite::UnitQuad};
use crate::controls::LocalPlayer;
use crate::game::{GameState, MapEntity};

pub(super) struct RunningLightsPlugin;

impl Plugin for RunningLightsPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "art/running.png");
        app.add_systems(OnEnter(GameState::Playing), spawn)
            .add_systems(
                PostUpdate,
                follow
                    .before(TransformSystems::Propagate)
                    .run_if(in_state(GameState::Playing)),
            );
    }
}

#[derive(Component)]
struct RunningLights;

fn spawn(
    mut commands: Commands,
    server: Res<AssetServer>,
    quad: Res<UnitQuad>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    commands.spawn((
        MapEntity,
        RunningLights,
        Mesh3d(quad.0.clone()),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color_texture: Some(load_embedded_asset!(&*server, "art/running.png")),
            alpha_mode: AlphaMode::Add,
            depth_bias: Layer::Trail.depth_bias(),
            unlit: true,
            ..default()
        })),
        Visibility::Hidden,
        Transform::default(),
    ));
}

type LightFilter = (With<RunningLights>, Without<LocalPlayer>);

fn follow(
    cars: Query<(&Transform, &CastsShadow, &Visibility), With<LocalPlayer>>,
    mut lights: Query<(&mut Transform, &mut Visibility), LightFilter>,
) {
    let Ok((mut pose, mut visibility)) = lights.single_mut() else {
        return;
    };
    let Some((car, body, visible)) = cars.iter().next() else {
        *visibility = Visibility::Hidden;
        return;
    };
    *visibility = *visible;
    // The image spans -1.5..3.5 car lengths along the forward (+X) axis.
    let length = body.size.x;
    pose.rotation = car.rotation;
    pose.translation = car.translation + car.rotation * Vec3::X * length;
    pose.translation.z = Layer::Trail.z();
    pose.scale = Vec3::new(length * 5.0, body.size.y * 4.0, 1.0);
}
