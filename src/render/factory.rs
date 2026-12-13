//! Machinery above the low Primitive3d foundation. The module choice
//! follows the collapsed waveguide. Moving vertices stay in the static
//! deck batches, with no physics bodies or per-frame mesh uploads.
use super::{
    foundry::{
        ARC, BLUE, BRASS, BUS, COOLER, CYAN, IMPELLER, INK, IVORY, LAMP, METAL, PISTON, STEEL,
    },
    map_mesh::MeshBuilder,
    wave::{Part, Socket},
};
use crate::map::grid::MapGrid;
use bevy::{camera::primitives::Aabb, mesh::VertexAttributeValues, prelude::*};
use std::f32::consts::{PI, TAU};

const AMBER: Vec3 = Vec3::new(1., 0.39, 0.075);

/// Include the full travel of every moving part in the region that
/// owns its triangles. A rotating wheel may straddle several regions.
pub(super) fn motion_bounds(mesh: &Mesh) -> Aabb {
    let Some(VertexAttributeValues::Float32x3(p)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION) else {
        unreachable!()
    };
    let Some(VertexAttributeValues::Float32x2(uv)) = mesh.attribute(Mesh::ATTRIBUTE_UV_0) else {
        unreachable!()
    };
    let Some(VertexAttributeValues::Float32x4(paint)) = mesh.attribute(Mesh::ATTRIBUTE_COLOR)
    else {
        unreachable!()
    };
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for (i, &point) in p.iter().enumerate() {
        let mut at = Vec3::from(point);
        let mut travel = Vec3::ZERO;
        match paint[i][3] {
            IMPELLER | COOLER => {
                let offset = Vec2::from(uv[i]);
                at -= offset.extend(0.);
                travel = Vec2::splat(offset.length()).extend(0.);
            }
            PISTON => {
                travel.z = uv[i][1] * 0.5;
                at.z += travel.z;
            }
            // The arc displaces vertically and across the conductor.
            // Both sine terms peak at one, and u * (1 - u) peaks at 0.25.
            ARC => travel = Vec3::splat(0.20),
            _ => {}
        }
        min = min.min(at - travel);
        max = max.max(at + travel);
    }
    if p.is_empty() {
        return Aabb::default();
    }
    Aabb::from_min_max(min, max)
}

/// Eight swept blades. The radial offset is also the vertex shader's
/// rotation arm. Only the blades turn, leaving the bearings stationary.
pub(super) fn wheel(mesh: &mut MeshBuilder, centre: Vec3, radius: f32, motion: f32) {
    let height = (radius * 0.08).min(0.08);
    for i in 0..8 {
        let phase = i as f32 * TAU / 8.;
        let mut last = None;
        for (r, sweep, breadth) in [
            (0.397, 0., 0.31),
            (0.65, 0.12, 0.49),
            (0.97, 0.47, 0.35),
            (1., 0.55, 0.25),
        ] {
            let mut start = 0;
            for (j, (side, lift, color)) in [
                (-0.5, 0., BLUE),
                (0.17, 0.92, if motion == COOLER { IVORY } else { STEEL }),
                (0.5, 0.42, BRASS),
            ]
            .into_iter()
            .enumerate()
            {
                let dir = Vec2::from_angle(phase + sweep + side * breadth);
                let offset = dir * (radius * r);
                let p = centre + offset.extend(lift * height);
                let n = (dir.perp() * (side * 1.7)).extend(1.).normalize();
                let index = mesh.moving(p, n, color, offset, motion);
                if j == 0 {
                    start = index;
                } else if let Some(a) = last {
                    mesh.connect(a + j as u32 - 1, index - 1);
                }
            }
            last = Some(start);
        }
    }
}

/// An octagonal roof, setback or catwalk. The frame is right-handed
/// with the front balcony on the positive Y side.
#[derive(Clone, Copy)]
struct Frame {
    origin: Vec3,
    axis: Vec2,
}

impl Frame {
    fn at(self, x: f32, y: f32, z: f32) -> Vec3 {
        self.origin + (self.axis * x + self.axis.perp() * y).extend(z)
    }

    fn tier(self, mesh: &mut MeshBuilder, size: Vec2, low: f32, high: f32, paint: Vec3) {
        let x = size.x;
        let y = size.y;
        let cut = x.min(y) * 0.34;
        let corners = [
            (-x + cut, -y),
            (x - cut, -y),
            (x, -y + cut),
            (x, y - cut),
            (x - cut, y),
            (-x + cut, y),
            (-x, y - cut),
            (-x, -y + cut),
        ];
        let bevel = cut.min((high - low) * 0.34).min(0.11);
        let mut top = [0; 8];
        for (i, (x, y)) in corners.into_iter().enumerate() {
            let n = Vec2::from_angle((i as f32 - 2.5) * PI * 0.25).rotate(self.axis);
            let corner = self.at(x, y, low);
            let shoulder = self.at(x, y, high - bevel);
            let inset = self.at(x * (1. - bevel / size.x), y * (1. - bevel / size.y), high);
            mesh.vertex(corner, n.extend(0.), paint * 0.36, METAL);
            mesh.vertex(shoulder, n.extend(0.26).normalize(), paint, METAL);
            top[i] = mesh.vertex(inset, Vec3::Z, paint * 1.13, METAL);
        }
        for i in 0..8 {
            let (a, b) = (top[i], top[(i + 1) % 8]);
            mesh.connect(a - 2, b - 2);
            mesh.connect(a - 1, b - 1);
            if (1..7).contains(&i) {
                mesh.triangle(top[0], a, b);
            }
        }
    }

    /// Glazed gallery behind separate mullions on the front of a tower.
    fn gallery(self, mesh: &mut MeshBuilder, width: f32, face: f32, z: f32, lit: Vec3) {
        let windows = (width * 3.).round().clamp(2., 7.) as usize;
        let span = width * 2. / windows as f32;
        for k in 0..windows {
            let a = -width + k as f32 * span;
            let b = a + span * 0.79;
            let paint = if k % 4 == 1 { BLUE } else { lit };
            mesh.quad_linear(
                [
                    self.at(b, face, z),
                    self.at(a, face, z),
                    self.at(a, face, z + 0.17),
                    self.at(b, face, z + 0.17),
                ],
                [paint.extend(1.).to_array(); 4],
                [LAMP; 4],
            );
        }
    }
}

// Lathe profile, bottom to top, with an optional lowered bore at the lip.
// The moving piston includes its entire crown and shaft in the same stroke.
fn turned(
    mesh: &mut MeshBuilder,
    centre: Vec3,
    profile: &[(f32, f32, Vec3)],
    stroke: Option<Vec2>,
) {
    let mut previous = None;
    let mut first = 0;
    let steps = 10;
    for j in 0..steps {
        let dir = Vec2::from_angle(j as f32 * TAU / steps as f32);
        let mut base = 0;
        for (k, &(r, z, color)) in profile.iter().enumerate() {
            let point = centre + (dir * r).extend(z);
            let n = if k + 1 == profile.len() {
                Vec3::Z
            } else {
                (dir * if r > profile[k + 1].0 { 0.65 } else { 1. })
                    .extend(0.34)
                    .normalize()
            };
            let index = if let Some(phase) = stroke {
                mesh.moving(point, n, color, phase, PISTON)
            } else {
                mesh.vertex(point, n, color, METAL)
            };
            if k == 0 {
                base = index;
            } else if let Some(a) = previous {
                mesh.connect(a + k as u32 - 1, index - 1);
            }
        }
        if j == 0 {
            first = base;
        }
        previous = Some(base);
    }
    let last = previous.unwrap();
    let cap = profile.len() as u32 - 1;
    for k in 0..cap {
        mesh.connect(last + k, first + k);
    }
    for j in 1..steps - 1 {
        let a = first + cap;
        mesh.triangle(a, a + j * (cap + 1), a + (j + 1) * (cap + 1));
    }
}

/// Give the street-facing bays most of the space on a perimeter wall.
/// Opposing factories on a narrow divider each get less than half its depth.
pub(super) fn build(
    mesh: &mut MeshBuilder,
    grid: &MapGrid,
    cell: f32,
    a: Vec2,
    b: Vec2,
    base: f32,
    part: Part,
) {
    let mid = (a + b) * 0.5;
    let axis = (b - a).normalize();
    let out = axis.perp();
    let sample = |d: f32| {
        let p = (mid / cell + out * d) * Vec2::new(1., -1.);
        let q = p.floor().as_ivec2();
        grid.is_floor(q.x, q.y)
    };
    if !sample(0.32) || a.distance(b) < 1.8 {
        return;
    }
    let diagonal = axis.x.abs() > 0.1 && axis.y.abs() > 0.1;
    let depth = if diagonal {
        0.27
    } else if sample(-1.13) {
        0.45
    } else {
        0.9
    };
    let half = Vec2::new(a.distance(b) * 0.465, (cell * depth * 0.5).min(1.45));
    let origin = (mid - out * half.y).extend(base);
    let frame = Frame { origin, axis };
    let seed = (mid.x * 1.37 + mid.y * 2.63).sin() * 0.5 + 0.5;
    let z = 0.53 + seed * 0.58;
    frame.tier(mesh, half, 0., z, BLUE);
    frame.gallery(mesh, half.x * 0.78, half.y + 0.016, 0.14, AMBER * 0.8);
    // Thin wedges are service galleries. Reserve full equipment for
    // regions where a shaft and its housing both fit on the roof.
    if half.y < 0.35 {
        return;
    }
    let roof = Frame {
        origin: origin + Vec3::Z * z,
        axis,
    };
    match (part.inlet, part.outlet) {
        (Socket::Twin, Socket::Twin) | (Socket::Single, Socket::Twin) if seed > 0.22 => {
            pumps(mesh, roof, half, seed)
        }
        (Socket::Closed, Socket::Closed) | (Socket::Twin, Socket::Closed) => {
            substation(mesh, roof, half, seed)
        }
        (_, Socket::Single) if seed < 0.68 => cooler(mesh, roof, half),
        _ => mill(mesh, roof, half, seed),
    }
}

fn cooler(mesh: &mut MeshBuilder, frame: Frame, half: Vec2) {
    let r = half.min_element() * 0.91;
    let count = (half.x / r).floor().clamp(1., 2.) as usize;
    for i in 0..count {
        let x = (2. * i as f32 + 1. - count as f32) * half.x / count as f32;
        let p = frame.at(x, 0., 0.);
        turned(
            mesh,
            p,
            &[
                (r, 0., STEEL),
                (r, 0.33, IVORY),
                (r * 0.86, 0.34, BRASS),
                (r * 0.79, 0.13, INK),
            ],
            None,
        );
        wheel(mesh, p + Vec3::Z * 0.16, r * 0.75, COOLER);
        turned(
            mesh,
            p,
            &[
                (r * 0.31, 0.13, BLUE),
                (r * 0.28, 0.31, BRASS),
                (r * 0.21, 0.36, IVORY),
            ],
            None,
        );
    }
}

fn pumps(mesh: &mut MeshBuilder, frame: Frame, half: Vec2, seed: f32) {
    let r = (half.x * 0.30).min(half.y * 0.85);
    for j in 0..3 {
        let p = frame.at((j as f32 - 1.) * half.x * 0.64, 0., 0.);
        turned(
            mesh,
            p,
            &[
                (r, 0., INK),
                (r, 0.74, STEEL),
                (r * 0.81, 0.81, BRASS),
                (r * 0.7, 0.8, INK),
            ],
            None,
        );
        let phase = Vec2::new(seed * TAU + j as f32 * TAU / 3., 0.85);
        turned(
            mesh,
            p,
            &[
                (r * 0.61, -0.09, BLUE),
                (r * 0.61, 0.99, BRASS),
                (r * 0.6, 1.17, IVORY),
                (r * 0.48, 1.25, BLUE),
            ],
            Some(phase),
        );
    }
}

fn mill(mesh: &mut MeshBuilder, frame: Frame, half: Vec2, seed: f32) {
    let h = 0.64 + 1.62 * seed;
    let size = half * Vec2::new(0.89, 0.84);
    frame.tier(mesh, size, 0., h, if seed < 0.6 { STEEL } else { IVORY });
    frame.tier(mesh, size * 0.87, h, h + 0.36, INK);
    frame.gallery(
        mesh,
        size.x * 0.7,
        size.y * 0.87 + 0.02,
        h + 0.04,
        CYAN * 0.63,
    );
    frame.tier(mesh, size * 0.78, h + 0.36, h + 0.52, BRASS);
    let r = (half.x * 0.27).min(half.y * 0.49);
    for (x, extra) in [(-0.38, 0.74), (0.28, 0.32)] {
        let p = frame.at(x * half.x, 0., h + 0.52);
        let lip = 0.55 + extra * (0.7 + seed);
        turned(
            mesh,
            p,
            &[
                (r, 0., BLUE),
                (r * 0.74, lip - 0.24, IVORY),
                (r * 0.74, lip, BRASS),
                (r * 0.56, lip, INK),
                (r * 0.51, lip - 0.24, AMBER),
            ],
            None,
        );
    }
}

fn substation(mesh: &mut MeshBuilder, frame: Frame, half: Vec2, seed: f32) {
    let x = 0.58 * half.x;
    let r = (half.x * 0.31).min(half.y * 0.76);
    let z = 1.55 + seed;
    for side in [-1., 1.] {
        let p = frame.at(side * x, 0., 0.);
        turned(
            mesh,
            p,
            &[
                (r, 0., INK),
                (r, z * 0.22, BRASS),
                (r * 0.94, z * 0.33, BLUE),
                (r * 0.94, z - 0.78, BLUE),
                (r * 0.94, z - 0.63, IVORY),
                (r * 0.68, z - 0.54, BRASS),
                (r * 0.68, z - 0.39, IVORY),
                (r * 0.47, z - 0.30, BRASS),
                (r * 0.36, z - 0.08, STEEL),
                (r * 0.29, z, CYAN),
            ],
            None,
        );
    }
    let mut last = None;
    for i in 0..=12 {
        let u = i as f32 / 12.;
        let p = frame.at((2. * u - 1.) * x, 0., z + 0.02 + 0.31 * (PI * u).sin());
        // The ribbon needs a lateral axis for noise in a top-down view.
        // It is emissive, so its normal is free to carry this direction.
        let lateral = frame.axis.perp().extend(0.);
        let side = lateral * 0.051;
        let uv = Vec2::new(u, seed * 11.);
        let a = mesh.moving(p - side, lateral, CYAN, uv, ARC);
        mesh.moving(p + side, lateral, CYAN, uv, ARC);
        if let Some(prev) = last {
            mesh.connect(prev, a);
        }
        last = Some(a);
    }
}

/// The live bus follows the floor seam. Normalise distances around each
/// contour to a whole number of pulses so a closed loop has no jump.
pub(super) fn bus(mesh: &mut MeshBuilder, ends: [(Vec2, Vec2); 2], width: f32, range: [f32; 2]) {
    let [a, b] = ends.map(|(p, n)| {
        [0.31, 0.47].map(|s| (p + n * width * s).extend(super::layers::FLOOR_TOP - 0.004))
    });
    let [u, v] = range.map(|d| [d, BUS]);
    mesh.quad_linear(
        [a[0], b[0], b[1], a[1]],
        [CYAN.extend(1.).to_array(); 4],
        [u, v, v, u],
    );
}

#[cfg(test)]
#[path = "factory_tests.rs"]
mod tests;
