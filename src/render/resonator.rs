//! The acoustic equipment on the ruins of the station. Fit continuous
//! waveguides, junctions and banks of tuning pipes to Primitive3d contours.
//! Everything is batched with the deck and only built once per map.
use super::{
    foundry::{BLUE, BRASS, CYAN, INK, IVORY, LAMP, METAL, STEEL},
    layers::FLOOR_TOP,
    map_mesh::MeshBuilder,
    wave::{self, Part, Socket},
};
use bevy::prelude::*;

#[derive(Clone, Copy)]
pub(super) struct Section {
    pub at: Vec2,
    // Intentionally shorter on the inside of a tight corner.
    pub out: Vec2,
}

impl Section {
    fn between(self, other: Self, t: f32) -> Self {
        Self {
            at: self.at.lerp(other.at, t),
            out: self.out.lerp(other.out, t),
        }
    }
}

pub(super) struct Bay {
    a: Section,
    b: Section,
    elbow: bool,
}

/// Break long straights into unequal architectural spans. Keep the same
/// endpoints as the swept corners, including when the last one wraps.
pub(super) fn subdivide(bays: &mut Vec<Bay>, a: Section, b: Section, bend: bool) {
    let length = a.at.distance(b.at);
    if length < 0.001 {
        return;
    }
    let count = if bend {
        1
    } else {
        (length / 4.6).round().max(1.) as usize
    };
    let mut from = a;
    for i in 1..=count {
        let to = if i == count {
            b
        } else {
            let jitter = (a.at.x * 2.3 + a.at.y * 5.7 + i as f32 * 4.7).sin() * 0.21;
            a.between(b, (i as f32 + jitter) / count as f32)
        };
        bays.push(Bay {
            a: from,
            b: to,
            elbow: bend || length < 1.15,
        });
        from = to;
    }
}

// Cross section of an acoustic line. Three socket standards connect all
// nine meshes. At a splitter the central crest becomes a recessed seam.
fn heights(socket: Socket) -> [f32; 7] {
    match socket {
        Socket::Closed => [0.0, 0.02, 0.04, 0.05, 0.04, 0.02, 0.0],
        Socket::Single => [0.0, 0.16, 0.39, 0.42, 0.39, 0.16, 0.0],
        Socket::Twin => [0.0, 0.32, 0.29, 0.03, 0.29, 0.32, 0.0],
    }
}

impl Bay {
    fn section(&self, t: f32) -> Section {
        if t == 0. {
            self.a
        } else if t == 1. {
            self.b
        } else {
            self.a.between(self.b, t)
        }
    }

    fn guide(&self, mesh: &mut MeshBuilder, part: Part, width: f32, z: f32, foot: bool) {
        use Socket::*;
        let (paint, crest) = match (part.inlet, part.outlet) {
            (Closed, Closed) => (STEEL, 0.23),
            (Single, Single) => (BRASS, 0.05),
            (Twin, Twin) => (STEEL, 0.12),
            (Single, Twin) | (Twin, Single) => (IVORY, 0.14),
            (Closed, _) => (BRASS, 0.32),
            (_, Closed) => (BLUE, 0.19),
        };
        let start = heights(part.inlet);
        let end = heights(part.outlet);
        // Elbows are simple constant-section extrusions. Full bays have
        // crimped end collars, a bow in the casing and a tapered throat.
        let spans: &[(f32, f32)] = if self.elbow {
            &[(0., 0.), (1., 0.)]
        } else if foot {
            &[(0., 0.), (0.46, crest), (1., 0.)]
        } else {
            &[(0., 0.), (0.07, 0.06), (0.42, crest), (0.9, 0.04), (1., 0.)]
        };
        let mut last = None;
        for &(t, rise) in spans {
            let section = self.section(t);
            let mut base = 0;
            let h = std::array::from_fn::<_, 7, _>(|i| {
                let arch = 1.0 - ((i as f32 - 3.) / 3.).powi(2);
                start[i] + (end[i] - start[i]) * t + rise * arch
            });
            for i in 0..7 {
                let u = i as f32 / 6.;
                let across = section.out * (width * (0.07 + 1.15 * u));
                let p = if foot {
                    (section.at + across).extend(FLOOR_TOP - 0.071 + h[i] * 0.089)
                } else {
                    (section.at - across).extend(z + width * (0.025 + h[i]))
                };
                let slope = (h[(i + 1).min(6)] - h[i.saturating_sub(1)]) * 2.5;
                let normal = (section.out * slope * if foot { -0.7 } else { 1. })
                    .extend(1.)
                    .normalize();
                let color = match i {
                    0 | 6 => INK,
                    1 | 5 => BRASS * 0.76,
                    3 if h[i] < 0.16 => INK,
                    _ if foot => BLUE,
                    _ => paint,
                };
                let index = mesh.vertex(p, normal, color, METAL);
                if i == 0 {
                    base = index;
                } else if let Some(prev) = last {
                    let a = prev + (i as u32 - 1);
                    if foot {
                        mesh.connect(a, index - 1);
                    } else {
                        mesh.connect(index - 1, a);
                    }
                }
            }
            last = Some(base);
        }
    }

    /// Severed signal cables loop out of capped sections and lie flat on
    /// the deck. Their furthest point stays within half the bordering cell.
    fn cables(&self, mesh: &mut MeshBuilder, width: f32) {
        let phase = self.b.at.dot(Vec2::new(2.5, 5.3));
        for wire in 0..2 {
            let mut prev = None;
            for j in 0..=9 {
                let t = j as f32 / 9.;
                let sweep = (t * std::f32::consts::PI).sin();
                let bow = 0.91 + (0.56 + 0.21 * (phase + t * 8. + wire as f32).sin()) * sweep;
                let section = self.section(0.06 + t * (0.83 - 0.12 * wire as f32));
                let p = section.at + section.out * (width * bow);
                let side = section.out * (width * 0.051);
                let mut base = 0;
                for (k, off) in [-1., 1.].into_iter().enumerate() {
                    let z = FLOOR_TOP - 0.018 + 0.006 * wire as f32;
                    let paint = if k == 0 { BRASS * 0.6 } else { INK };
                    let index = mesh.vertex((p + off * side).extend(z), Vec3::Z, paint, METAL);
                    if k == 0 {
                        base = index;
                    } else if let Some(a) = prev {
                        mesh.connect(a, base);
                    }
                }
                prev = Some(base);
            }
        }
    }

    /// Each bay has a curving ceramic arch rising out of a bronze foot.
    /// The crown rolls over the edge of the wall. The original base edge
    /// remains visible below the lower fitting.
    fn arch(&self, mesh: &mut MeshBuilder, height: f32, width: f32, closed: bool) {
        let axis = (self.b.at - self.a.at).normalize();
        let out = axis.perp();
        let length = self.a.at.distance(self.b.at);
        let half = if closed { 0.32 } else { 0.115 };
        let centre = self.section(if closed { 0.5 } else { 0.12 }).at;
        let mut prev = None;
        // Forward reach, height and normal angle along the curved knuckle.
        for (reach, z, tilt, tint) in [
            (0.83, height * 0.01, 0.1, INK),
            (0.80, height * 0.11, 0.6, BRASS),
            (0.58, height * 0.14, 0.8, IVORY),
            (0.56, height * 0.18, 0.23, BLUE),
            (0.46, height * 0.25, 0.45, IVORY),
            (0.39, height * 0.75, 0.18, IVORY),
            (0.29, height * 0.92, 0.59, IVORY),
            (0.05, height + width * 0.08, 0.89, IVORY),
            (-0.41, height + width * 0.13, 1., BRASS),
        ] {
            let mut base = 0;
            for (j, (x, relief, slope, shade)) in [
                (-1., 0., -0.9, 0.21),
                (-0.67, 0.92, -0.49, 0.84),
                (-0.24, 1., -0.05, 1.),
                (0.56, 1., 0.18, 1.),
                (1., 0., 0.85, 0.33),
            ]
            .into_iter()
            .enumerate()
            {
                let p = centre + axis * (x * half * length) + out * (reach * relief * width);
                let n = (out * (1. - tilt) + axis * slope).extend(tilt).normalize();
                let index = mesh.vertex(p.extend(z), n, tint * shade, METAL);
                if j == 0 {
                    base = index;
                } else if let Some(a) = prev {
                    mesh.connect(a + j as u32 - 1, index - 1);
                }
            }
            prev = Some(base);
        }
        // A long inlaid light in a tapered bronze housing on the pier.
        let half_span = (half * length * 0.42).min(0.28);
        let mut last = None;
        for (z, extent, reach, tint) in [
            (0.30, 1.12, 0.51, BRASS),
            (0.39, 1.0, 0.47, BLUE),
            (0.71, 1.0, 0.42, INK),
            (0.82, 0.48, 0.39, BRASS),
        ] {
            let mut base = 0;
            for (i, x) in [-1., -0.6, 0.6, 1.].into_iter().enumerate() {
                let rim = i == 0 || i == 3;
                let depth = if rim { reach - 0.03 } else { reach + 0.13 };
                let p = centre + axis * (x * extent * half_span) + out * (width * depth);
                let n = (out + axis * x).extend(0.35).normalize();
                let paint = if rim { BRASS } else { tint };
                let index = mesh.vertex(p.extend(z * height), n, paint, METAL);
                if i == 0 {
                    base = index;
                } else if let Some(a) = last {
                    mesh.connect(a + i as u32 - 1, index - 1);
                }
            }
            last = Some(base);
        }
        let lamp = |x, depth, z| {
            let p: Vec2 = centre + axis * (half_span * x) + out * (width * depth);
            p.extend(height * z)
        };
        mesh.quad_linear(
            [
                lamp(0.28, 0.617, 0.43),
                lamp(-0.28, 0.617, 0.43),
                lamp(-0.28, 0.574, 0.68),
                lamp(0.28, 0.574, 0.68),
            ],
            [CYAN.extend(1.).to_array(); 4],
            [LAMP; 4],
        );
    }

    /// A bank of open half-pipes seated against the wall. Each tube has
    /// a flared foot, a turned lip and a recessed, dark mouth. The tube
    /// count follows the outgoing socket, even at a fork.
    fn pipes(&self, mesh: &mut MeshBuilder, height: f32, width: f32, part: Part) {
        let length = self.a.at.distance(self.b.at);
        let total = match part.outlet {
            Socket::Twin => 3,
            Socket::Single => 2,
            Socket::Closed => return,
        };
        let count = total.min((length / 0.95).floor() as usize).max(1);
        let axis = (self.b.at - self.a.at).normalize();
        let out = axis.perp();
        let seed = self.a.at.dot(Vec2::new(3.1, 1.8));
        let span = 0.72 / count as f32;
        let radius = length * span * 0.48;
        let depth = (width * 0.82).min(radius);
        for i in 0..count {
            let centre = self.section(0.26 + span * (i as f32 + 0.5)).at;
            let top = height * (0.71 + 0.16 * (seed + i as f32 * 1.3).sin());
            let bottom = height * 0.035;
            let span_z = top - bottom;
            let bronze = if i == 1 { BRASS } else { BRASS * 0.78 };
            let hub = mesh.vertex(centre.extend(top - span_z * 0.29), Vec3::Z, INK, METAL);
            let mut prev = None;
            for j in 0..=4 {
                let (s, c) = (std::f32::consts::PI * j as f32 / 4.).sin_cos();
                let offset = axis * (c * radius) + out * (s.max(0.) * depth);
                let n = (axis * c + out * s).normalize();
                let sheen = [0.25, 0.74, 1.23, 0.61, 0.24][j];
                // A slanted cut at the lip exposes the inside of the bell.
                let lip = top - s * span_z * 0.16;
                let mut base = 0;
                for (k, (scale, z, normal, color)) in [
                    (1., bottom, n.extend(0.2), INK),
                    (0.99, bottom + span_z * 0.12, n.extend(0.39), STEEL),
                    (0.89, bottom + span_z * 0.17, n.extend(1.3), IVORY),
                    (0.86, bottom + span_z * 0.205, n.extend(0.4), INK),
                    (0.84, bottom + span_z * 0.29, n.extend(0.1), INK),
                    (0.82, bottom + span_z * 0.325, n.extend(0.4), bronze),
                    (0.78, lip - span_z * 0.07, n.extend(0.06), bronze),
                    (0.76, lip, n.extend(0.77), IVORY),
                    (0.55, lip, Vec3::Z, BRASS),
                    (0.52, lip - span_z * 0.1, (-n).extend(0.21), INK),
                ]
                .into_iter()
                .enumerate()
                {
                    let p = (centre + offset * scale).extend(z);
                    let index = mesh.vertex(p, normal.normalize(), color * sheen, METAL);
                    if k == 0 {
                        base = index;
                    } else if let Some(a) = prev {
                        mesh.connect(a + k as u32 - 1, index - 1);
                    }
                }
                if let Some(a) = prev {
                    mesh.triangle(a + 9, base + 9, hub);
                }
                prev = Some(base);
            }
        }
    }
}

pub(super) fn assemble(
    mesh: &mut MeshBuilder,
    bays: &[Bay],
    width: f32,
    height: f32,
    foot: bool,
    closed: bool,
) {
    let Some(first) = bays.first() else { return };
    let seed = first.a.at.x.to_bits().rotate_left(7)
        ^ first.a.at.y.to_bits().rotate_right(4)
        ^ bays.len() as u32;
    let elbows: Vec<_> = bays.iter().map(|b| b.elbow).collect();
    let parts = wave::collapse(&elbows, closed, seed);
    for (bay, part) in bays.iter().zip(parts) {
        bay.guide(mesh, part, width, height, foot);
        if foot && !bay.elbow && part.outlet == Socket::Closed {
            bay.cables(mesh, width);
        }
        if !foot && !bay.elbow && height > 0.7 {
            bay.arch(mesh, height, width, part.outlet == Socket::Closed);
            bay.pipes(mesh, height, width, part);
        }
    }
}
