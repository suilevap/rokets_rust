//! A speaker let into a TilesMap deck. The outer collar bridges the
//! opening. The suspension, cone and dust cap recede into the well.
//! Sector edges, slots and highlights all follow the same radial mesh.
use super::{
    foundry::{BLUE, BRASS, CONE, CYAN, INK, IVORY, LAMP, METAL, STEEL},
    layers::FLOOR_TOP,
    map_mesh::MeshBuilder,
};
use bevy::prelude::*;
use std::f32::consts::TAU;

/// Half width of the square well, relative to the outside radius.
pub(super) const CUT: f32 = 0.68;
const SECTORS: usize = 6;
const STEP: f32 = TAU / SECTORS as f32;

struct Speaker {
    centre: Vec2,
    radius: f32,
    phase: f32,
}

// Radius, depth below the sprite limit, radial normal slope, linear paint.
// Slopes can change abruptly even where the join is almost flush.
type Profile = (f32, f32, f32, Vec3);

impl Speaker {
    fn point(&self, dir: Vec2, r: f32, depth: f32) -> Vec3 {
        (self.centre + dir * (self.radius * r)).extend(FLOOR_TOP - depth)
    }

    fn bowl(&self, mesh: &mut MeshBuilder) {
        let scale = (self.radius * 0.17).min(1.);
        let bottom = 0.18 + 0.54 * scale;
        let profile: &[Profile] = &[
            (1., 0.088, 1.2, INK),
            (0.978, 0.053, 0.35, STEEL),
            (0.961, 0.05, 0., INK),
            (0.76, 0.05, 0., INK),
            (0.742, 0.033, 0.7, BRASS),
            (0.72, 0.033, -0.3, BRASS),
            (0.71, 0.066, -1., INK),
            (CUT, 0.067, -0.15, BLUE),
            (0.664, 0.18, -1.35, STEEL),
            (0.641, 0.27, -0.6, INK),
            (0.615, 0.19, 0.7, STEEL),
            (0.595, 0.20, -0.45, BLUE),
            (0.31, bottom - 0.1, -0.31, BLUE * 0.55),
            (0.264, bottom, -0.8, INK),
            (0.223, bottom - 0.09, 1.7, BRASS * 0.56),
            (0.204, bottom - 0.08, -0.25, INK),
            (0.198, bottom - 0.14, 2.6, BRASS * 0.58),
            (0.174, 0.15, 1.15, BRASS),
            (0.118, 0.063, 0.53, BRASS),
            (0.060, 0.032, 0.21, BRASS),
        ];
        // Close the middle with a fan so every triangle has area.
        let tip = mesh.vertex(
            self.point(Vec2::ZERO, 0., 0.022),
            Vec3::Z,
            BRASS,
            [0., self.phase],
        );
        let mut first = 0;
        let mut previous = 0;
        let steps = SECTORS * 10;
        for i in 0..steps {
            let dir = Vec2::from_angle(TAU * i as f32 / steps as f32);
            let mut start = 0;
            for (j, &(r, depth, slope, paint)) in profile.iter().enumerate() {
                let uv = [r, self.phase];
                let normal = (dir * slope).extend(1.).normalize();
                let index = mesh.vertex(self.point(dir, r, depth), normal, paint, uv);
                if j == 0 {
                    start = index;
                }
            }
            if i == 0 {
                first = start;
            } else {
                join(mesh, previous, start, profile.len(), tip);
            }
            previous = start;
        }
        join(mesh, previous, first, profile.len(), tip);
    }

    /// The outer edge of a shoe leads its inner edge. Taper both ends
    /// down into the dark collar. Shorter illuminated keys lie in the gaps.
    fn shoe(&self, mesh: &mut MeshBuilder, angle: f32, key: bool) {
        let shell: &[Profile] = &[
            (0.977, 0.056, 1.6, INK),
            (0.959, 0.020, 0.66, BRASS),
            (0.92, 0.015, 0.36, IVORY),
            (0.81, 0.006, 0.04, IVORY),
            (0.782, 0.012, -0.35, IVORY),
            (0.76, 0.055, -1.5, BRASS * 0.55),
        ];
        let insert: &[Profile] = &[
            (0.954, 0.052, 0.8, BLUE),
            (0.928, 0.021, 0.45, STEEL),
            (0.8, 0.021, -0.16, BLUE),
            (0.776, 0.052, -0.9, INK),
        ];
        let (profile, half, steps) = if key {
            (insert, 0.068, 3)
        } else {
            (shell, STEP * 0.5 - 0.082, 9)
        };
        let dir = |t: f32, r: f32| Vec2::from_angle(angle + t + (r - 0.86) * 0.39);
        let mut prev = None;
        for i in 0..=steps {
            let end = i == 0 || i == steps;
            let t = if end {
                if i == 0 { -half } else { half }
            } else {
                (half - 0.023) * (2. * (i - 1) as f32 / (steps - 2) as f32 - 1.)
            };
            for (j, &(r, depth, slope, paint)) in profile.iter().enumerate() {
                let d = dir(t, r);
                let p = self.point(d, r, if end { 0.057 } else { depth });
                let tangent = if end { t.signum() * 1.4 } else { 0. };
                let n = (d * slope + d.perp() * tangent).extend(1.).normalize();
                let index = mesh.vertex(p, n, if end { BLUE } else { paint }, METAL);
                if j > 0
                    && let Some(base) = prev
                {
                    mesh.connect(base + j as u32 - 1, index - 1);
                }
                if j + 1 == profile.len() {
                    prev = Some(index + 1 - profile.len() as u32);
                }
            }
        }
        if key {
            let p = |t, r| self.point(dir(t, r), r, 0.012);
            mesh.quad_linear(
                [
                    p(-0.018, 0.907),
                    p(0.018, 0.907),
                    p(0.018, 0.819),
                    p(-0.018, 0.819),
                ],
                [CYAN.extend(1.).to_array(); 4],
                [LAMP; 4],
            );
        }
    }
}

fn join(mesh: &mut MeshBuilder, a: u32, b: u32, count: usize, tip: u32) {
    let last = count as u32 - 1;
    for j in 0..last {
        mesh.connect(a + j, b + j);
    }
    mesh.triangle(a + last, b + last, tip);
}

pub(super) fn build(mesh: &mut MeshBuilder, centre: Vec2, radius: f32) {
    let phase = CONE + ((centre.x * 2.4 + centre.y * 1.3).abs() % 7.).floor();
    let speaker = Speaker {
        centre,
        radius,
        phase,
    };
    speaker.bowl(mesh);
    // A slow centrifugal impeller spans the gap between suspension and
    // cap. Its swept tips stay beneath all gameplay sprites.
    super::factory::wheel(
        mesh,
        centre.extend(FLOOR_TOP - 0.16),
        radius * 0.58,
        super::foundry::IMPELLER,
    );
    for i in 0..SECTORS {
        let angle = i as f32 * STEP + 0.2;
        speaker.shoe(mesh, angle, false);
        speaker.shoe(mesh, angle + STEP * 0.5, true);
    }
}
