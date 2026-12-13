//! Station floors in place of `TilesMap.AddTiles2`'s loose tiles. The deck
//! spans the ground mask, including the ground under walls so their bases
//! stay sealed in perspective. All trim is visual, outside the physics world.
use super::{
    diaphragm, foundry,
    layers::FLOOR_TOP,
    map_mesh::MeshBuilder,
    resonator::{self, Section},
};
use crate::map::grid::MapGrid;
use bevy::prelude::*;

const WHITE: [[f32; 4]; 4] = [[1.0; 4]; 4];

/// Merge identical spans on successive scanlines. The only breaks are
/// along the outline of a void. The shader ignores the span boundaries.
pub(super) fn surface(grid: &MapGrid, cell: f32) -> MeshBuilder {
    let mut mesh = MeshBuilder::default();
    let speakers = halls(grid, cell);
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
                slab(&mut mesh, pending.next().unwrap(), y, cell, &speakers);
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
            slab(&mut mesh, span, y, cell, &speakers);
        }
        std::mem::swap(&mut current, &mut runs);
    }
    for (centre, radius) in speakers {
        diaphragm::build(&mut mesh, centre, radius);
    }
    mesh
}

/// Lower the backing beneath each cone. The square cut sits entirely
/// inside the round frame. Its corners remain under the wide outer lip.
/// Split only the spans it actually crosses, retaining the ground mask.
fn slab(
    mesh: &mut MeshBuilder,
    (left, right, top): (usize, usize, usize),
    bottom: usize,
    cell: f32,
    speakers: &[(Vec2, f32)],
) {
    let min = Vec2::new(left as f32, -(bottom as f32)) * cell;
    let max = Vec2::new(right as f32, -(top as f32)) * cell;
    let mut pieces = vec![Rect::from_corners(min, max)];
    for &(centre, radius) in speakers {
        let well = Rect::from_center_size(centre, Vec2::splat(2. * radius * diaphragm::CUT));
        for i in (0..pieces.len()).rev() {
            let r = pieces[i];
            let cut = r.intersect(well);
            if cut.is_empty() {
                continue;
            }
            pieces.swap_remove(i);
            plate(mesh, cut, FLOOR_TOP - 1.);
            for (lo, hi) in [
                (r.min, Vec2::new(cut.min.x, r.max.y)),
                (Vec2::new(cut.max.x, r.min.y), r.max),
                (
                    Vec2::new(cut.min.x, r.min.y),
                    Vec2::new(cut.max.x, cut.min.y),
                ),
                (
                    Vec2::new(cut.min.x, cut.max.y),
                    Vec2::new(cut.max.x, r.max.y),
                ),
            ] {
                if lo.cmplt(hi).all() {
                    pieces.push(Rect::from_corners(lo, hi));
                }
            }
        }
    }
    for r in pieces {
        plate(mesh, r, FLOOR_TOP - 0.09);
    }
}

fn plate(mesh: &mut MeshBuilder, r: Rect, z: f32) {
    mesh.quad_linear(
        [
            r.min,
            Vec2::new(r.max.x, r.min.y),
            r.max,
            Vec2::new(r.min.x, r.max.y),
        ]
        .map(|p| p.extend(z)),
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

/// Sweep a curved gutter on the floor side and a raised cornice on the
/// solid side of a wall. The offset profile follows the tangent through
/// quadratic bends. Never displace the base of the wall itself.
pub(super) fn moulding(
    mesh: &mut MeshBuilder,
    path: &[Vec2],
    cell: f32,
    height: f32,
    foot: bool,
    grid: &MapGrid,
) {
    let world = |p: Vec2| p * Vec2::new(cell, -cell);
    let n = path.len() - 1;
    let closed = path[0] == path[n];
    let bend = (0.38 * cell).min(1.15);
    let mut last = None;
    let mut bays = Vec::new();
    let mut emit = |at: Vec2, out: Vec2, elbow: bool| {
        let point = Section { at, out };
        if let Some(previous) = last {
            resonator::subdivide(&mut bays, previous, point, elbow);
        }
        last = Some(point);
    };
    if !closed {
        emit(
            world(path[0]),
            world(path[1] - path[0]).normalize().perp(),
            false,
        );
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
            emit(p, left.lerp(mid, t).lerp(mid.lerp(right, t), t), j > 0);
        }
    }
    if !closed {
        emit(
            world(path[n]),
            world(path[n] - path[n - 1]).normalize().perp(),
            false,
        );
    }
    resonator::assemble(mesh, &bays, height, foot, closed, grid, cell);
}

#[cfg(test)]
#[path = "deck_tests.rs"]
mod tests;
