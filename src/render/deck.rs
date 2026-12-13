//! Station floors in place of `TilesMap.AddTiles2`'s loose tiles. The deck
//! spans the ground mask, including the ground under walls so their bases
//! stay sealed in perspective. All trim is visual, outside the physics world.
use super::{foundry, layers::FLOOR_TOP, map_mesh::MeshBuilder};
use crate::map::grid::MapGrid;
use bevy::prelude::*;

const WHITE: [[f32; 4]; 4] = [[1.0; 4]; 4];

/// Merge identical spans on successive scanlines. The only breaks are
/// along the outline of a void. The shader ignores the span boundaries.
pub(super) fn surface(grid: &MapGrid, cell: f32) -> MeshBuilder {
    let mut mesh = MeshBuilder::default();
    let mut runs: Vec<(usize, usize, usize)> = Vec::new();
    let mut current = Vec::new();
    for y in 0..=grid.height {
        let mut x = 0;
        let mut pending = runs.drain(..).peekable();
        while y < grid.height && x < grid.width {
            if !grid.is_ground(x as i32, y as i32) {
                x += 1;
                continue;
            }
            let start = x;
            while x < grid.width && grid.is_ground(x as i32, y as i32) {
                x += 1;
            }
            while pending.peek().is_some_and(|&(left, _, _)| left < start) {
                slab(&mut mesh, pending.next().unwrap(), y, cell);
            }
            let top = if pending
                .peek()
                .is_some_and(|&(left, right, _)| (left, right) == (start, x))
            {
                pending.next().unwrap().2
            } else {
                y
            };
            current.push((start, x, top));
        }
        for span in pending {
            slab(&mut mesh, span, y, cell);
        }
        std::mem::swap(&mut current, &mut runs);
    }
    for (centre, radius) in halls(grid, cell) {
        medallion(&mut mesh, centre, radius);
    }
    mesh
}

fn slab(
    mesh: &mut MeshBuilder,
    (left, right, top): (usize, usize, usize),
    bottom: usize,
    cell: f32,
) {
    let p = |x: usize, y: usize| Vec3::new(x as f32 * cell, -(y as f32) * cell, FLOOR_TOP - 0.09);
    mesh.quad_linear(
        [
            p(left, bottom),
            p(right, bottom),
            p(right, top),
            p(left, top),
        ],
        WHITE,
        foundry::DECK,
    );
}

/// Pick the roomiest points, with a quiet zone between adjoining halls.
/// Check the entire footprint against voids and the angled collision corners.
fn halls(grid: &MapGrid, cell: f32) -> Vec<(Vec2, f32)> {
    let distance = grid.chamfer_distance();
    let mut candidates = Vec::new();
    for y in 1..grid.height.saturating_sub(1) {
        for x in 1..grid.width.saturating_sub(1) {
            let d = distance[y * grid.width + x];
            if d < 2.8 || !grid.is_floor(x as i32, y as i32) {
                continue;
            }
            if (y - 1..=y + 1).any(|j| (x - 1..=x + 1).any(|i| distance[j * grid.width + i] > d)) {
                continue;
            }
            candidates.push((d, x as i32, y as i32));
        }
    }
    candidates.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut halls = Vec::new();
    for (d, x, y) in candidates {
        let centre = Vec2::new(x as f32 + 0.5, -y as f32 - 0.5) * cell;
        let radius = ((d - 1.15) * cell * 0.88).min(6.2);
        if radius < 2.5
            || halls
                .iter()
                .any(|&(p, r): &(Vec2, f32)| centre.distance(p) < r + radius + 14.0)
        {
            continue;
        }
        let reach = (radius / cell + 0.5).ceil() as i32;
        let crowded = (-reach..=reach).any(|dy| {
            (-reach..=reach).any(|dx| {
                let delta = (Vec2::new(dx as f32, dy as f32).abs() - 0.5).max(Vec2::ZERO);
                delta.length() * cell < radius + 0.2
                    && (!grid.is_floor(x + dx, y + dy) || grid.edge(x + dx, y + dy).is_some())
            })
        });
        if !crowded {
            halls.push((centre, radius));
        }
        if halls.len() == 48 {
            break;
        }
    }
    halls
}

/// A circular bronze and enamel relief with a bevel on its perimeter.
fn medallion(mesh: &mut MeshBuilder, centre: Vec2, radius: f32) {
    let point = |v: Vec2| {
        (centre + v * radius).extend(
            FLOOR_TOP
                - if v.length_squared() > 0.95 {
                    0.075
                } else {
                    0.045
                },
        )
    };
    let uv = |v: Vec2| [0.5 + v.x * 0.5, foundry::INLAY + 0.5 - v.y * 0.5];
    const N: u32 = 48;
    let spoke = |i| Vec2::from_angle(std::f32::consts::TAU * (i % N) as f32 / N as f32);
    for i in 0..N {
        let (a, b) = (spoke(i), spoke(i + 1));
        for corners in [
            [a, b, b * 0.965, a * 0.965],
            [a * 0.965, b * 0.965, Vec2::ZERO, Vec2::ZERO],
        ] {
            mesh.quad_linear(corners.map(point), WHITE, corners.map(uv));
        }
    }
}

/// Sweep a curved gutter on the floor side and a raised cornice on the
/// solid side of a wall. The offset profile follows the tangent through
/// quadratic bends. Never displace the base of the wall itself.
pub(super) fn moulding(mesh: &mut MeshBuilder, path: &[Vec2], cell: f32, height: f32, foot: bool) {
    let world = |p: Vec2| p * Vec2::new(cell, -cell);
    let n = path.len() - 1;
    let closed = path[0] == path[n];
    let width = (0.27 * cell).min(0.85);
    let bend = (0.38 * cell).min(1.15);
    let mut last: Option<(Vec2, u32)> = None;
    let mut distance = 0.0;
    let band = if foot {
        foundry::GUTTER
    } else {
        foundry::CORNICE
    };
    // Offset across the strip, height above the roof and normal slope.
    let profile: &[(f32, f32, f32)] = if foot {
        &[(0., 0., 0.), (1., 0., 0.)]
    } else {
        &[
            (0., 0.01, 0.78),
            (0.22, 0.18, 0.19),
            (0.86, 0.18, -0.17),
            (1., 0.01, -1.2),
        ]
    };
    let mut emit = |at: Vec2, normal: Vec2| {
        if let Some((p, _)) = last {
            distance += at.distance(p);
        }
        let mut base = 0;
        for (i, &(t, h, slope)) in profile.iter().enumerate() {
            let p = if foot {
                (at + normal * (width * t)).extend(FLOOR_TOP)
            } else {
                (at - normal * (width * t)).extend(height + h * width)
            };
            let n = (normal * slope).extend(1.0).normalize();
            let index = mesh.vertex(p, n, [distance / 8.6, band + t]);
            if i == 0 {
                base = index;
            } else if let Some((_, start)) = last {
                let other = start + i as u32 - 1;
                if foot {
                    mesh.connect(other, index - 1);
                } else {
                    mesh.connect(index - 1, other);
                }
            }
        }
        last = Some((at, base));
    };
    if !closed {
        emit(world(path[0]), world(path[1] - path[0]).normalize().perp());
    }
    for i in 0..=n {
        if !closed && (i == 0 || i == n) {
            continue;
        }
        let corner = world(path[i]);
        let a = world(path[(i + n - 1) % n]);
        let b = world(path[if i == n { 1 } else { i + 1 }]);
        let from = (corner - a).normalize();
        let to = (b - corner).normalize();
        let start = corner - from * bend;
        let end = corner + to * bend;
        // Interpolate both edges of the bend as Beziers. The inner
        // control point sits at the intersection of the offset lines.
        // Pinch the trim on sharp turns so this point cannot pass the
        // start of the bend, even at a 135-degree wedge.
        let cosine = from.dot(to);
        let scale = if cosine < -0.1 { 0.44 } else { 1.0 };
        let left = from.perp() * scale;
        let right = to.perp() * scale;
        let mid = (left + right) / (1.0 + cosine).max(0.01);
        let steps = if cosine > 0.5 { 2 } else { 4 };
        let first = if i == 0 { steps } else { 0 };
        for j in first..=steps {
            let t = j as f32 / steps as f32;
            let p = start.lerp(corner, t).lerp(corner.lerp(end, t), t);
            emit(p, left.lerp(mid, t).lerp(mid.lerp(right, t), t));
        }
    }
    if !closed {
        emit(
            world(path[n]),
            world(path[n] - path[n - 1]).normalize().perp(),
        );
    }
}

#[cfg(test)]
#[path = "deck_tests.rs"]
mod tests;
