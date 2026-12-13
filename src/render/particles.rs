//! Draws the particle pool (`particles`): every frame, one mesh per
//! texture and layer, a quad per particle with its colour in the vertex
//! colours, lit by the light layer where it is, as the C# game drew its
//! particles in the world sprite batch.
//!
//! Particles under the cars' height (wheel streaks) go on
//! [`Layer::GroundParticles`], the rest (smoke) on [`Layer::AirParticles`],
//! additive ones (flashes) on [`Layer::Glow`], after everything.

mod accents;

use std::collections::HashMap;

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;

use crate::game::{GameState, LoadedMap, MapEntity};
use crate::particles::styles::CAR_BASE;
use crate::particles::{Particle, Pool, Style};
use crate::render::glow::{GlowMaterial, additive};
use crate::render::layers::Layer;
use crate::units::px;

/// `ParticleSystemManager.MaxParticleCount × CountRate` on desktop.
const WORLD_POOL: usize = 128;
/// How much brighter additive particles (flashes, sparks, trails) are
/// drawn than their XNA colours, to make up for adding in linear light
/// (see `render/additive_light`), by default.
pub const GLOW_BOOST: f32 = 1.5;

/// The additive particles' boost now: `--flash X` (`?flash=X` in the
/// browser) sets it, `;` and `'` turn it while playing, to find the value
/// that looks like the C# game.
#[derive(Resource, Debug, Clone, Copy, PartialEq)]
pub struct FlashBoost(pub f32);

impl Default for FlashBoost {
    fn default() -> Self {
        FlashBoost(GLOW_BOOST)
    }
}

const FLASH_STEP: f32 = 0.25;
const MAX_FLASH: f32 = 8.0;

fn turn_flash(keys: Res<ButtonInput<KeyCode>>, mut boost: ResMut<FlashBoost>) {
    let step = if keys.just_pressed(KeyCode::Quote) {
        FLASH_STEP
    } else if keys.just_pressed(KeyCode::Semicolon) {
        -FLASH_STEP
    } else {
        return;
    };
    boost.0 = (boost.0 + step).clamp(0.0, MAX_FLASH);
    info!("flash boost {:.2}", boost.0);
}
/// `MaxParticleCountAdditive × CountRate`.
const ADDITIVE_POOL: usize = 64;

/// The world's particles, blended and additive. Effects add to them;
/// they are cleared with the map.
#[derive(Resource)]
pub struct Particles {
    blended: Pool,
    additive: Pool,
}

impl Default for Particles {
    fn default() -> Self {
        Particles {
            blended: Pool::new(WORLD_POOL),
            additive: Pool::new(ADDITIVE_POOL),
        }
    }
}

impl Particles {
    fn pool(&mut self, style: &Style) -> &mut Pool {
        if style.additive { &mut self.additive } else { &mut self.blended }
    }

    /// An effect that may give way to newer ones ([`Pool::try_add`]).
    pub fn try_add(&mut self, style: &'static Style, at: Vec2, direction: f32, view_direction: f32) {
        self.pool(style).try_add(style, at, direction, view_direction);
    }

    /// An effect that lives out its life ([`Pool::add`]).
    pub fn add(&mut self, style: &'static Style, at: Vec2, direction: f32, view_direction: f32) {
        self.pool(style).add(style, at, direction, view_direction);
    }

    /// An effect that lives out its life ([`Pool::add_scaled`]).
    pub fn add_scaled(&mut self, style: &'static Style, at: Vec2, direction: f32, view_direction: f32, rate: f32) {
        self.pool(style).add_scaled(style, at, direction, view_direction, rate);
    }

    /// The live particles, blended first, then additive.
    pub fn iter(&self) -> impl Iterator<Item = &Particle> {
        self.blended.iter().chain(self.additive.iter())
    }
}

/// A batch mesh: one per texture and layer, rebuilt each frame.
#[derive(Component)]
struct Batch {
    texture: &'static str,
    layer: Layer,
    additive: bool,
}

type Key = (&'static str, Layer, bool);

pub struct ParticlesPlugin;

impl Plugin for ParticlesPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Particles>()
            .init_resource::<FlashBoost>()
            .init_resource::<accents::Accents>()
            .add_systems(Update, turn_flash)
            .add_systems(OnEnter(GameState::Playing), clear)
            .add_systems(
                PostUpdate,
                (step, accents::prepare, draw)
                    .chain()
                    .run_if(in_state(GameState::Playing)),
            );
    }
}

fn clear(mut particles: ResMut<Particles>, mut accents: ResMut<accents::Accents>) {
    *accents = default();
    *particles = Particles::default();
}

fn step(time: Res<Time>, mut particles: ResMut<Particles>) {
    particles.blended.step(time.delta_secs());
    particles.additive.step(time.delta_secs());
}

fn layer_of(p: &Particle) -> Layer {
    if p.style.additive {
        Layer::Glow
    } else if p.state.height > CAR_BASE / 2.0 {
        Layer::GroundParticles
    } else {
        Layer::AirParticles
    }
}

#[derive(Default)]
struct Quads {
    positions: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    colors: Vec<[f32; 4]>,
}

#[allow(clippy::too_many_arguments)]
fn draw(
    mut commands: Commands,
    mut accents: ResMut<accents::Accents>,
    server: Res<AssetServer>,
    map: Res<LoadedMap>,
    particles: Res<Particles>,
    flash: Res<FlashBoost>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut glows: ResMut<Assets<GlowMaterial>>,
    mut batches: Query<(&Batch, &Mesh3d, &mut Visibility)>,
) {
    let mut quads: HashMap<Key, Quads> = HashMap::new();
    if !accents.quads.positions.is_empty() {
        quads.insert((accents::TEXTURE, Layer::Glow, true), std::mem::take(&mut accents.quads));
    }
    for p in particles.iter() {
        let Some(sprite) = map.sprites.get(p.style.texture) else {
            continue;
        };
        let q = quads.entry((p.style.texture, layer_of(p), p.style.additive)).or_default();
        // A row of square frames: one of them (`UseRandomFrame`).
        let frames = if p.style.random_frame { (sprite.size.x / sprite.size.y).round().max(1.0) } else { 1.0 };
        let (u0, u1) = {
            let f = (p.frame % frames as u32) as f32;
            (f / frames, (f + 1.0) / frames)
        };
        let size = Vec2::new(sprite.size.x / frames, sprite.size.y);
        let half = size * p.state.scale * px(1.0) / 2.0;
        let (x, y) = (Vec2::from_angle(p.view_direction) * half.x, Vec2::from_angle(p.view_direction).perp() * half.y);
        // The texture's origin on the point (texture y runs down, ours up).
        let o = p.style.origin;
        let centre = p.position - x * (2.0 * o.x - 1.0) + y * (2.0 * o.y - 1.0);
        let z = layer_of(p).z();
        for (corner, uv) in [(-x - y, [u0, 1.0]), (x - y, [u1, 1.0]), (x + y, [u1, 0.0]), (-x + y, [u0, 0.0])] {
            q.positions.push((centre + corner).extend(z).to_array());
            q.uvs.push(uv);
        }
        // Additive glows are light themselves, not lit (`DefaultWorldAdditive`).
        let light = if p.style.additive { [1.0; 3] } else { map.light_at(p.position) };
        let [r, g, b, a] = p.state.color;
        // Vertex colours are linear; XNA's were sRGB numbers. Additive
        // glows sum in linear light here, darker than XNA's sums of sRGB
        // numbers: they get a boost, milder than the additive light's
        // (stacked flashes clip to white quickly).
        let boost = if p.style.additive { flash.0 } else { 1.0 };
        let linear = Color::srgb(r, g, b).to_linear();
        let color = [
            linear.red * light[0] * boost,
            linear.green * light[1] * boost,
            linear.blue * light[2] * boost,
            a,
        ];
        if p.style.texture == "Particles/Smoke" {
            // Entrain a softer, cooler eddy. Turn it independently as
            // the primary puff expands and dissolves.
            let t = (p.age / p.style.lifetime).clamp(0.0, 1.0);
            let mut smoke = color;
            smoke[3] *= 0.85;
            q.colors.extend([smoke; 4]);
            let rotation = Vec2::from_angle(1.8 * t + p.frame as f32 * 0.01);
            let offset = Vec2::from_angle(p.direction).perp() * (half.y * 0.43 * rotation.y);
            for corner in [-x - y, x - y, x + y, -x + y] {
                let pos = centre + offset + rotation.rotate(corner) * (0.56 + t * 0.66);
                q.positions.push(pos.extend(z).to_array());
            }
            q.uvs.extend_from_within(q.uvs.len() - 4..);
            let wisp = [
                color[0] * 0.55 + 0.038,
                color[1] * 0.69 + 0.06,
                color[2] * 0.8 + 0.08,
                a * 0.49,
            ];
            q.colors.extend([wisp; 4]);
        } else {
            q.colors.extend([color; 4]);
        }
    }

    // An empty batch is hidden rather than given an empty mesh.
    let mut existing: HashMap<Key, Handle<Mesh>> = HashMap::new();
    for (batch, mesh, mut visibility) in &mut batches {
        let key = (batch.texture, batch.layer, batch.additive);
        *visibility = if quads.contains_key(&key) { Visibility::Inherited } else { Visibility::Hidden };
        existing.insert(key, mesh.0.clone());
    }
    for (key, q) in quads {
        match existing.get(&key) {
            Some(handle) => {
                if let Some(mut m) = meshes.get_mut(handle) {
                    *m = build(q);
                }
            }
            None => {
                let image = if key.0 == accents::TEXTURE {
                    super::art::load(&server, accents::TEXTURE).0
                } else if let Some(sprite) = map.sprites.get(key.0) {
                    sprite.image.clone()
                } else {
                    continue;
                };
                let mut batch = commands.spawn((
                    Name::new(format!("Particles {} {:?}{}", key.0, key.1, if key.2 { " additive" } else { "" })),
                    MapEntity,
                    Batch {
                        texture: key.0,
                        layer: key.1,
                        additive: key.2,
                    },
                    Mesh3d(meshes.add(build(q))),
                    Transform::default(),
                    Visibility::default(),
                    // Rebuilt every frame: never culled by stale bounds.
                    bevy::camera::visibility::NoFrustumCulling,
                ));
                let base = StandardMaterial {
                    base_color_texture: Some(image),
                    ..default()
                };
                if key.2 {
                    batch.insert(MeshMaterial3d(glows.add(additive(base, key.1.depth_bias()))));
                } else {
                    batch.insert(MeshMaterial3d(materials.add(StandardMaterial {
                        alpha_mode: AlphaMode::Blend,
                        unlit: true,
                        double_sided: true,
                        cull_mode: None,
                        depth_bias: key.1.depth_bias(),
                        ..base
                    })));
                }
            }
        }
    }
}

fn build(q: Quads) -> Mesh {
    let n = q.positions.len() as u32 / 4;
    let indices = (0..n).flat_map(|i| [0, 1, 2, 0, 2, 3].map(|k| i * 4 + k)).collect();
    // A batch can disappear and return. Keep its data available for
    // re-extraction when WebGL reallocates the shared mesh buffer.
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, q.positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, q.uvs)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, q.colors)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0, 0.0, 1.0]; n as usize * 4])
        .with_inserted_indices(Indices::U32(indices))
}
