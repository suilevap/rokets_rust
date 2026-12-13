//! Continuous deck and bulkheads. Same map and light inputs as
//! `TilesMap.AddTiles2` and `Primitive3d`. Replace the loose, tilted tiles
//! with a welded surface under the collision geometry. The raised border
//! and inlaid floor ribbons use the very same contours as the outlines.
//! Wall sides retain their original light ramp and corner wedge geometry.

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use std::f32::consts::PI;

use crate::game::LoadedMap;
use crate::light::bake::LightMap;
use crate::map::grid::MapGrid;
use crate::render::{deck, foundry, wall_outline};
use crate::units::from_cs_rotation;

/// The void visible under the deck, also the foot of the outland.
pub const BACKGROUND: [f32; 3] = [0.025, 0.059, 0.078];
/// Keep the baked XNA mesh as a low plinth. The shell and contact
/// outlines scale together at draw time. The factory above has its own
/// silhouette, independent of the map's wall heights and physics.
pub(super) const PLINTH_SCALE: f32 = 0.19;

/// Reference height for the face fade in `Primitive3d.InitPositionWithLight`.
const WALL_FADE_HEIGHT: f32 = 8.0;
#[derive(Default)]
pub(crate) struct MeshBuilder {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    colors: Vec<[f32; 4]>,
    indices: Vec<u32>,
    uvs: Vec<[f32; 2]>,
}

impl MeshBuilder {
    /// A quad from four corners (counter-clockwise seen from its front),
    /// each with an sRGB colour.
    pub(crate) fn quad(&mut self, corners: [Vec3; 4], colors: [[f32; 3]; 4]) {
        self.quad_linear(corners, colors.map(linear_color), [[0.0; 2]; 4]);
    }

    pub(super) fn quad_linear(
        &mut self,
        corners: [Vec3; 4],
        colors: [[f32; 4]; 4],
        uvs: [[f32; 2]; 4],
    ) {
        self.uvs.extend(uvs);
        let n = (corners[1] - corners[0])
            .cross(corners[3] - corners[0])
            .normalize_or_zero();
        let base = self.positions.len() as u32;
        for (p, c) in corners.iter().zip(colors) {
            self.positions.push(p.to_array());
            self.normals.push(n.to_array());
            self.colors.push(c);
        }
        self.indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    /// A section of an indexed strip. Only a new cross section is
    /// uploaded at each bend, irrespective of the number of bevels.
    pub(super) fn vertex(&mut self, p: Vec3, n: Vec3, paint: Vec3, uv: [f32; 2]) -> u32 {
        let index = self.positions.len() as u32;
        self.positions.push(p.to_array());
        self.normals.push(n.to_array());
        self.colors.push(paint.extend(1.).to_array());
        self.uvs.push(uv);
        index
    }

    pub(super) fn moving(&mut self, p: Vec3, n: Vec3, paint: Vec3, data: Vec2, motion: f32) -> u32 {
        let i = self.vertex(p, n, paint, data.to_array());
        self.colors[i as usize][3] = motion;
        i
    }

    pub(super) fn triangle(&mut self, a: u32, b: u32, c: u32) {
        self.indices.extend_from_slice(&[a, b, c]);
    }

    pub(super) fn connect(&mut self, a: u32, b: u32) {
        self.indices
            .extend_from_slice(&[a, b, b + 1, a, b + 1, a + 1]);
    }

    /// Keep small maps in one draw. On large maps let Bevy frustum-cull
    /// the factory buildings. A triangle belongs to exactly one region by
    /// its centre, but each region's bounds include the complete triangles.
    pub(super) fn sections(self) -> Vec<Mesh> {
        if self.positions.len() < 32_768 {
            return vec![self.build()];
        }
        // A deck panel can span the entire map. Its bounds would keep
        // unrelated hardware in view even when the camera is far away.
        // Draw the few wide triangles together and cull the rest in
        // regions about as wide as the camera's short side at rest.
        const REGION: f32 = 16.;
        const MAX_SPAN: f32 = 6.;
        let mut regions = std::collections::BTreeMap::<Option<(i32, i32)>, Vec<u32>>::new();
        for tri in self.indices.chunks_exact(3) {
            let [a, b, c] =
                [tri[0], tri[1], tri[2]].map(|i| Vec3::from(self.positions[i as usize]).truncate());
            let span = a.max(b).max(c) - a.min(b).min(c);
            let key = (span.max_element() <= MAX_SPAN).then(|| {
                let centre = ((a + b + c) / (3. * REGION)).floor();
                (centre.x as i32, centre.y as i32)
            });
            regions.entry(key).or_default().extend_from_slice(tri);
        }
        let mut remap = vec![(usize::MAX, 0); self.positions.len()];
        regions
            .into_values()
            .enumerate()
            .map(|(region, mut indices)| {
                let mut mesh = MeshBuilder::default();
                for index in &mut indices {
                    let i = *index as usize;
                    if remap[i].0 != region {
                        remap[i] = (region, mesh.positions.len() as u32);
                        mesh.positions.push(self.positions[i]);
                        mesh.normals.push(self.normals[i]);
                        mesh.colors.push(self.colors[i]);
                        mesh.uvs.push(self.uvs[i]);
                    }
                    *index = remap[i].1;
                }
                mesh.indices = indices;
                mesh.build()
            })
            .collect()
    }

    pub(crate) fn build(self) -> Mesh {
        Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, self.normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, self.colors)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, self.uvs)
        .with_inserted_indices(Indices::U32(self.indices))
    }
}

/// The wall tone's curve: `WALL_TONE_BASE + WALL_TONE_SLOPE × colour ^
/// WALL_TONE_EXPONENT` (see [`wall_light`]).
const WALL_TONE_BASE: f32 = 0.23;
const WALL_TONE_SLOPE: f32 = 2.1;
const WALL_TONE_EXPONENT: f32 = 0.66;
/// `Settings.WallFadeStart` / `WallFadeEnd` as factors on linear light:
/// XNA scaled sRGB numbers by 0.5 and 0.95, which in linear light is
/// about 0.214 and 0.890 of the colour.
const SIDE_FADE_START_LINEAR: f32 = 0.21404;
const SIDE_FADE_END_LINEAR: f32 = 0.89003;

/// `RenderSettings` "Mul_Add05": the tone of a wall top where the light
/// lets `l` through (a multiplier, linear), for a wall of colour `c`
/// (linear): the colour lifted by half the light, saturating before the
/// side-face fade rather than letting overbright light leak into it.
///
/// XNA computed `c × l + l / 2` on sRGB numbers, which is `l × (c + ½)`
/// there. In linear light that is `l` times a curve of the colour that
/// rises steeply and flattens (dark walls lift most): `base + slope ×
/// c ^ exponent` here, fitted to it over wall colours from 0.15 to 0.75.
fn wall_light(c: [f32; 3], l: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|i| {
        let lift = WALL_TONE_BASE + WALL_TONE_SLOPE * c[i].max(0.0).powf(WALL_TONE_EXPONENT);
        (l[i] * lift).clamp(0.0, 1.0)
    })
}

/// A wall's base colour, from its sRGB bytes, as linear light.
fn linear_rgb(c: [f32; 3]) -> [f32; 3] {
    let [r, g, b, _] = linear_color(c);
    [r, g, b]
}

fn linear_color(c: [f32; 3]) -> [f32; 4] {
    Color::srgb(
        c[0].clamp(0.0, 1.0),
        c[1].clamp(0.0, 1.0),
        c[2].clamp(0.0, 1.0),
    )
    .to_linear()
    .to_f32_array()
}

/// Interpolate the same linear RGB ramp for every wall, using absolute
/// height: the lit colour (linear) times a factor from the foot to the
/// top. A separate ramp for each wall would make its curve depend on that
/// wall's height and leave seams with StandardMaterial.
fn wall_side_color(lit: [f32; 3], height: f32) -> [f32; 4] {
    let fade = SIDE_FADE_START_LINEAR
        + (SIDE_FADE_END_LINEAR - SIDE_FADE_START_LINEAR) * height / WALL_FADE_HEIGHT;
    [lit[0] * fade, lit[1] * fade, lit[2] * fade, 1.0]
}

/// Unpartitioned reference geometry. The game also partitions large
/// decks for visibility culling, with the same materials and triangles.
pub fn build_map_meshes(map: &LoadedMap) -> (Mesh, Mesh) {
    let (deck, walls, _) = build_level(map);
    (deck.build(), walls)
}

pub(super) fn build_level(map: &LoadedMap) -> (MeshBuilder, Mesh, Mesh) {
    let cell = map.cell.0;
    let mut surface = deck::surface(&map.grid, cell);
    let outline = wall_outline::build(&map.grid, cell, Some(&mut surface));
    let walls = build_walls(&map.grid, &map.light, cell);
    (surface, walls, outline)
}

/// Original reference for the slope of a loose tile (kept for callers).
/// `TilesMap`: a tile next to a wall is turned by the distance field's
/// gradient (cells per cell, not normalised) × π/8, so its edge by the
/// wall rises and it slopes down away from it, like a plate leaning on
/// the wall: C#'s `Rotate(g.y, −g.x, 0)`, `g` in map cells (y down).
///
/// `chamfer` is `MapGrid::chamfer_distance` of a `width`-cell map; the
/// caller keeps (x, y) off the outer rings, where the field reads 0.
pub fn wall_lean(chamfer: &[f32], width: usize, x: i32, y: i32) -> Quat {
    let at = |x: i32, y: i32| chamfer[y as usize * width + x as usize];
    let gx = (at(x + 1, y) - at(x - 1, y)) / 2.0;
    let gy = (at(x, y + 1) - at(x, y - 1)) / 2.0;
    from_cs_rotation(gy * PI / 8.0, -gx * PI / 8.0, 0.0)
}

fn build_walls(grid: &MapGrid, light: &LightMap, cell: f32) -> Mesh {
    let mut mb = MeshBuilder::default();
    for y in 0..grid.height as i32 {
        for x in 0..grid.width as i32 {
            let Some(c) = grid.cell(x, y).copied().filter(|c| c.is_wall()) else {
                continue;
            };
            let h = c.height;
            let [r, g, b, _] = c.color.to_f32();
            let base = linear_rgb([r, g, b]);
            // Corners of the cell, map coordinates (y down), clockwise from top-left.
            let corner = |dx: f32, dy: f32| Vec2::new(x as f32 + dx, y as f32 + dy);
            let cells = [
                corner(0.0, 0.0),
                corner(1.0, 0.0),
                corner(1.0, 1.0),
                corner(0.0, 1.0),
            ];
            let lit: [[f32; 3]; 4] = cells.map(|p| wall_light(base, light.sample(p.x, p.y)));
            let to3 = |p: Vec2, z: f32| Vec3::new(p.x * cell, -p.y * cell, z);

            // Top, counter-clockwise in the world (y up): TL, BL, BR, TR,
            // split along the diagonal that follows the light so its
            // gradient reads smoothly (`Primitive3d.GetIndices`, 2015):
            // TR–BL where the light grows the same way along x and y,
            // else TL–BR.
            let [gx, gy] = light.gradient(x as f32 + 0.5, y as f32 + 0.5);
            let order = if gx.signum() == gy.signum() {
                [3, 2, 1, 0]
            } else {
                [0, 3, 2, 1]
            };
            mb.quad_linear(
                order.map(|i| to3(cells[i], h)),
                order.map(|i| [lit[i][0], lit[i][1], lit[i][2], 1.0]),
                foundry::CAP,
            );

            // Faces: up (y-1), right, down, left, with the two top corners
            // of each face going round the cell.
            let faces = [
                ((0, -1), 0, 1),
                ((1, 0), 1, 2),
                ((0, 1), 2, 3),
                ((-1, 0), 3, 0),
            ];
            for ((dx, dy), a, b) in faces {
                // TilesMap._height includes the triangular corner fill.
                // A hidden face against an equal-height wedge can bleed
                // through its roof along the shared edge in WebGL.
                let nh = grid
                    .edge(x + dx, y + dy)
                    .map_or_else(|| grid.height_at(x + dx, y + dy), |edge| edge.height);
                if nh >= h {
                    continue;
                }
                // XNA's Primitive3d keeps each face's gradient anchored
                // at the floor. The neighbouring wall hides the lower
                // part; restarting the fade at its top creates a seam.
                let bottom = 0.0;
                let (pa, pb) = (cells[a], cells[b]);
                mb.quad_linear(
                    [to3(pb, bottom), to3(pa, bottom), to3(pa, h), to3(pb, h)],
                    [
                        wall_side_color(lit[b], bottom),
                        wall_side_color(lit[a], bottom),
                        wall_side_color(lit[a], h),
                        wall_side_color(lit[b], h),
                    ],
                    foundry::FACE,
                );
            }
        }
    }
    // Corner wedges: a triangle of wall in the floor cell, its diagonal
    // face towards the open corner.
    for y in 0..grid.height as i32 {
        for x in 0..grid.width as i32 {
            let Some(edge) = grid.edge(x, y) else {
                continue;
            };
            let h = edge.height;
            let [r, g, b, _] = edge.color.to_f32();
            let corners = [
                Vec2::new(x as f32, y as f32),
                Vec2::new(x as f32 + 1.0, y as f32),
                Vec2::new(x as f32 + 1.0, y as f32 + 1.0),
                Vec2::new(x as f32, y as f32 + 1.0),
            ];
            let base = linear_rgb([r, g, b]);
            let lit: [[f32; 3]; 4] = corners.map(|p| wall_light(base, light.sample(p.x, p.y)));
            let to3 = |p: Vec2, z: f32| Vec3::new(p.x * cell, -p.y * cell, z);
            // The three filled corners, going round the cell (clockwise in the map).
            let a = (edge.open + 1) % 4;
            let bb = (edge.open + 2) % 4;
            let c = (edge.open + 3) % 4;
            // Top: clockwise in the map is counter-clockwise in the world.
            let tri = [
                to3(corners[a], h),
                to3(corners[c], h),
                to3(corners[bb], h),
                to3(corners[bb], h),
            ];
            mb.quad_linear(
                tri,
                [a, c, bb, bb].map(|i| [lit[i][0], lit[i][1], lit[i][2], 1.0]),
                foundry::CAP,
            );
            // The diagonal face from c to a, facing the open corner.
            mb.quad_linear(
                [
                    to3(corners[a], 0.0),
                    to3(corners[c], 0.0),
                    to3(corners[c], h),
                    to3(corners[a], h),
                ],
                [
                    wall_side_color(lit[a], 0.0),
                    wall_side_color(lit[c], 0.0),
                    wall_side_color(lit[c], h),
                    wall_side_color(lit[a], h),
                ],
                foundry::FACE,
            );
        }
    }
    mb.build()
}
