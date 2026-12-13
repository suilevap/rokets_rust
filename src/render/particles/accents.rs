//! Secondary light for the existing particle events. Every glint, wake
//! streak and floating mote shares one additive batch. The simulation's
//! particle slots, random streams and lifetime curves stay untouched.
use super::{Layer, Particles, Quads};
use crate::controls::LocalPlayer;
use crate::game::LoadedMap;
use crate::particles::{Particle, styles};
use crate::render::{camera::MainCamera, shadow::CastsShadow};
use bevy::prelude::*;
use std::f32::consts::TAU;

pub(super) const TEXTURE: &str = "Particles/Spark";
const LIMIT: usize = 256;

#[derive(Default, Resource)]
pub(super) struct Accents {
    pub quads: Quads,
    wake: Vec<Ember>,
    last: Option<(Entity, Vec2)>,
}

struct Ember {
    position: Vec2,
    velocity: Vec2,
    age: f32,
}

fn glint(q: &mut Quads, at: Vec2, axis: Vec2, width: f32, color: [f32; 4]) {
    if q.positions.len() >= LIMIT * 4 {
        return;
    }
    let side = axis.normalize_or_zero().perp() * width;
    let points = [-axis - side, axis - side, axis + side, -axis + side];
    q.positions
        .extend(points.map(|p| (at + p).extend(Layer::Glow.z()).to_array()));
    q.uvs.extend([[0., 1.], [1., 1.], [1., 0.], [0., 0.]]);
    q.colors.extend([color; 4]);
}

/// Integrate a short, cooling wake behind the driven car. Spawn per metre
/// travelled so high refresh rates do not make a denser trail.
impl Accents {
    fn drive(&mut self, dt: f32, car: Option<(Entity, &Transform, &CastsShadow)>) {
        let Some((id, pose, body)) = car else {
            self.last = None;
            self.wake.clear();
            return;
        };
        let forward = (pose.rotation * Vec3::X).truncate();
        let tail = pose.translation.truncate() - forward * body.size.x * 0.47;
        let Some((old_id, start)) = self.last else {
            self.last = Some((id, tail));
            return;
        };
        let delta = tail - start;
        let len = delta.length();
        if old_id != id || len > 5.0 {
            self.last = Some((id, tail));
            self.wake.clear();
            return;
        }
        let steps = (len / 0.24).floor() as usize;
        let along = delta.normalize_or_zero() * 0.24;
        for i in 1..=steps {
            if self.wake.len() >= 48 {
                break;
            }
            let p = start + along * i as f32;
            let t = (p.x * 73.8 + p.y * 56.4).sin();
            let lateral = forward.perp() * t.signum();
            self.wake.push(Ember {
                position: p + lateral * body.size.y * 0.29,
                velocity: -forward * (1.6 + t) + lateral * (t.abs() + 0.3),
                age: 0.0,
            });
        }
        self.last = Some((id, start + along * steps as f32));
        self.wake.retain_mut(|e| {
            let heat = 1.0 - e.age / 0.34;
            if heat <= 0.0 {
                return false;
            }
            let axis = e.velocity * (0.09 + heat * 0.11);
            glint(
                &mut self.quads,
                e.position,
                axis,
                0.098,
                [2.8, 0.19 + 0.68 * heat, 0.11, heat * 0.91],
            );
            e.position += e.velocity * dt;
            e.velocity *= (-3.4 * dt).exp();
            e.age += dt;
            true
        });
    }
}

fn burst(q: &mut Quads, p: &Particle, boost: f32) {
    let (count, reach) = match p.style.texture {
        "Particles/Explosion" => (22, 3.5),
        "Particles/Spark" | "Particles/firetrail" => (3, 0.52),
        "Particles/Smoke" if std::ptr::eq(p.style, &styles::EXHAUST) => (2, 0.49),
        _ => return,
    };
    let t = (p.age / p.style.lifetime).clamp(0., 1.);
    let heat = 1.0 - t;
    // Tangential highlights on the moving edge of a pressure wave.
    // Reuse the spark batch, and prioritise the original particle pool.
    if p.style.texture == "Particles/Explosion" && t < 0.64 {
        let radius = 0.22 + 4.5 * (1.0 - heat * heat);
        for i in 0..24 {
            let dir = Vec2::from_angle(i as f32 * TAU / 24.);
            glint(
                q,
                p.position + dir * radius,
                dir.perp() * (0.31 * radius),
                0.095 + t * 0.15,
                [0.19, 0.88, 0.94, (0.64 - t) * 1.2],
            );
        }
    }
    let seed = p.frame as f32 / 65536.0;
    for i in 0..count {
        let phase = (seed + i as f32 * 0.618034).fract();
        let direction = Vec2::from_angle(p.direction + phase * TAU);
        let travel = reach * (0.55 + (phase * 12.3).fract() * 0.45);
        let at = p.position + direction * travel * (1.0 - heat * heat);
        let axis = direction * (0.14 + travel * 0.21 * heat);
        let tint = if std::ptr::eq(p.style, &styles::TELEPORT_SWIRL) {
            [0.14, 1.5, 2.4, heat]
        } else {
            [1.65 * boost, 0.18 + heat * 0.76, 0.09 * heat, heat]
        };
        glint(q, at, axis, 0.085 + travel * 0.026, tint);
    }
}

/// Dust is anchored in world space. Drift across the repeating field at
/// different rates, with gentle changes in brightness under the map lamps.
fn dust(q: &mut Quads, camera: &MainCamera, map: &LoadedMap, time: f32) {
    let span = 36.0 / camera.scale;
    for i in 0..90 {
        let s = i as f32;
        let phase = s * 4.71 + time * 0.8;
        let origin = Vec2::new((s * 93.72).sin(), (s * 37.17).cos()) * 117.0;
        let p = origin
            + Vec2::new(
                time * 0.18 + phase.sin() * 0.27,
                time * 0.26 + phase.cos() * 0.42,
            );
        let at = camera.ground + (p - camera.ground + span * 0.5).rem_euclid(Vec2::splat(span))
            - span * 0.5;
        let (x, y) = map.cell.to_cells(at);
        if !map.grid.is_floor(x.floor() as i32, y.floor() as i32) {
            continue;
        }
        let [r, g, b] = map.light_at(at);
        let a = (0.26 + 0.38 * (r + g + b).min(1.2)) * (0.68 + 0.31 * phase.sin());
        let size = (0.09 + 0.07 * (s * 0.394).fract()) / camera.scale;
        let tint = if i % 3 == 0 {
            [0.28, 0.83, 0.98, a]
        } else {
            [1.0, 0.70, 0.32, a]
        };
        glint(q, at, Vec2::X * size, size, tint);
    }
}

pub(super) fn prepare(
    mut accents: ResMut<Accents>,
    particles: Res<Particles>,
    flash: Res<super::FlashBoost>,
    time: Res<Time>,
    map: Res<LoadedMap>,
    cameras: Query<&MainCamera>,
    cars: Query<(Entity, &Transform, &CastsShadow, &Visibility), With<LocalPlayer>>,
) {
    let car = cars
        .iter()
        .find(|(_, _, _, v)| **v != Visibility::Hidden)
        .map(|(id, t, c, _)| (id, t, c));
    accents.drive(time.delta_secs(), car);
    for p in particles.iter() {
        burst(&mut accents.quads, p, flash.0);
    }
    if let Ok(camera) = cameras.single() {
        dust(&mut accents.quads, camera, &map, time.elapsed_secs());
    }
}

#[cfg(test)]
#[path = "accents_tests.rs"]
mod tests;
