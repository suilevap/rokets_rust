//! The acoustic equipment on the ruins of the station. Fit continuous
//! waveguides, junctions and banks of tuning pipes to Primitive3d contours.
//! Everything is batched with the deck and only built once per map.
use super::{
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
        Socket::Single => [0.0, 0.19, 0.31, 0.36, 0.31, 0.19, 0.0],
        Socket::Twin => [0.0, 0.22, 0.21, 0.03, 0.21, 0.22, 0.0],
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
        // A matched pair of straight sockets carries a ribbed transducer.
        // Closed units are cracked covers. A dead end has a flared throat.
        let (row, crest): (f32, f32) = match (part.inlet, part.outlet) {
            (Closed, Closed) => (10., 0.23),
            (Single, Single) => (8., 0.05),
            (Twin, Twin) => (14., 0.12),
            (Single, Twin) | (Twin, Single) => (12., 0.14),
            (Closed, _) => (18., 0.32),
            (_, Closed) => (16., 0.19),
        };
        let start = heights(part.inlet);
        let end = heights(part.outlet);
        // Elbows are simple constant-section extrusions. Full bays have
        // crimped end collars, a bow in the casing and a tapered throat.
        let spans: &[(f32, f32)] = if self.elbow {
            &[(0., 0.), (1., 0.)]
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
                    (section.at + across).extend(FLOOR_TOP - 0.034 + h[i] * 0.044)
                } else {
                    (section.at - across).extend(z + width * (0.025 + h[i]))
                };
                let slope = (h[(i + 1).min(6)] - h[i.saturating_sub(1)]) * 2.5;
                let normal = if foot {
                    Vec3::Z
                } else {
                    (section.out * slope).extend(1.).normalize()
                };
                let uv = [t, if self.elbow { 8. } else { row } + u];
                let index = mesh.vertex(p, normal, uv);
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
        let length = self.a.at.distance(self.b.at);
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
                    let uv = [t * length * 0.06, 8.51 + off * 0.38];
                    let index = mesh.vertex((p + off * side).extend(z), Vec3::Z, uv);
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

    /// Vertically fluted resonator stacks on the facade. The bottom and
    /// top terminate inside the face, away from its contact and roof edges.
    fn pipes(&self, mesh: &mut MeshBuilder, height: f32, width: f32, part: Part) {
        let count = match part.outlet {
            Socket::Twin => 5,
            Socket::Single => 3,
            Socket::Closed => return,
        };
        let axis = (self.b.at - self.a.at).normalize();
        let out = axis.perp();
        let seed = self.a.at.dot(Vec2::new(3.1, 1.8));
        for i in 0..count {
            let pitch = (seed + i as f32 * 1.3).sin();
            let upper = height * (0.79 + 0.14 * pitch);
            let lower = height * (0.11 + 0.07 * pitch);
            let mut prev = None;
            for (offset, depth, slope) in [
                (0., 0., -0.9),
                (0.34, 1., -0.24),
                (0.71, 0.9, 0.3),
                (1., 0., 0.9),
            ] {
                let t = 0.08 + 0.84 * (i as f32 + offset * 0.90) / count as f32;
                let p = self.section(t).at + out * (width * (0.009 + depth * 0.12));
                let normal = (out + axis * slope).extend(0.).normalize();
                let a = mesh.vertex(p.extend(lower), normal, [offset, 3.]);
                mesh.vertex(p.extend(upper), normal, [offset, 2.]);
                // Along then up faces the solid, so reverse the pair.
                if let Some(b) = prev {
                    mesh.connect(a, b);
                }
                prev = Some(a);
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
            bay.pipes(mesh, height, width, part);
        }
    }
}
