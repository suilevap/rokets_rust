//! The navigation graph: nodes where the map's free rectangles meet, links
//! between them, and the path search over them.
//!
//! C# origin: `AI/Navigation/NavGraph.cs`, `NavNode.cs`, `NavLink.cs`,
//! `NavArea.cs` (2013–2014), and `MapManager`'s `_navigation` (built once the
//! distance field is, `BuildFromDistanceField(DistanceField, CellSize, (x, y)
//! => MapImage.GetPixelSafe(x, y).A != 0)`).
//!
//! # How it is built
//!
//! The free cells (distance field at least 0, and drawn: alpha not 0) are cut
//! into rectangles ([`super::rects`]), the big ones (more than one cell wide
//! or tall) first. Each rectangle is an *area*, grown by half a cell on every
//! side (the work is done in half cells) so neighbours overlap:
//!
//! 1. every two big areas whose overlap is more than 2 half cells wide or
//!    tall get a node in the middle of the overlap (`Horizontal` when the
//!    overlap is taller than wide, else `Vertical`: the way a car passes
//!    through it), listed in both areas;
//! 2. each one-cell area is tied to the big ones it overlaps (more than 2
//!    half cells): with none it is left out; with one it makes a node at its
//!    own middle between the two; with two that are not already joined it
//!    makes a node on each overlap and links them; when the two are joined, or
//!    there are more, it is *attached* to the first (it shares that area's node
//!    list and counts as part of it);
//! 3. in each big area the nodes are linked: every pair directly when the area
//!    has three nodes or fewer, or when it is not worth going through the
//!    middle (the direct way is under 1.1 times the way through the area's
//!    centre, or one of them leads to no other area); otherwise both are
//!    linked to a central node added there.
//!
//! A link's length is the distance between its nodes times the weight of the
//! node it leaves (`AddLink`, `SetWeight`).
//!
//! New in the port: every node knows how wide the way through it is
//! ([`NavNode::opening`]), and [`NavGraph::get_path_for`] makes a gap
//! narrower than the car dear ([`NARROW_WEIGHT`]). C# sent every car through
//! any free cell, so a buggy stuck between Escort's pillars, whose gaps are
//! 0.04 units wider than it.
//!
//! Also new: the search keeps cars off the map's bombs ([`Hazard`],
//! [`NavGraph::set_hazards`]). A leg that passes one nearer than the car's
//! clearance is [`HAZARD_WEIGHT`] times dear, and a leg of the path found
//! that still does gets two points round the bomb, gates the car must reach
//! ([`NavGraph::avoid_hazards`], [`NavPath::with_gates`]). C#'s cars drove over bombs unless a map's
//! `ChangeAreaWeight` kept them off.
//!
//! And: floor that the map's picture leaves out of navigation (its alpha
//! is 0, as `BuildFromDistanceField`'s predicate has it) is in no area, and
//! C# found no way from or to a point there. The search now takes the
//! nearest area over floor within [`NEAR_AREA_CELLS`] cells
//! ([`NavGraph::get_nearest`]): Middleware's player starts in such a bay.
//!
//! And: a point added to the graph (`AddPoint`: a door's or a teleport's
//! end) is one of its area's nodes. C# only linked it to them, so from a
//! room with no nodes of its own, a dead end, no way led out through it.
//!
//! And: boost pads ([`Push`], [`NavGraph::set_pushes`]) throw a car along
//! their facing at 30 units a second, faster than it drives, so it cannot
//! cross one the other way. A leg that crosses a pad against its facing is
//! [`AGAINST_PUSH_WEIGHT`] times dear; along it or across it, as dear as
//! ever. A leg of the path found that still crosses one the wrong way goes
//! round it as round a bomb ([`NavGraph::avoid_hazards`]), its clearance the
//! pad's half-diagonal and half the car's room: the way between staggered
//! pads, which one area's straight leg would not find. C#'s cars drove into
//! pads the wrong way and were thrown back.
//!
//! # The search
//!
//! [`NavGraph::get_path`]: two points in the same area get the straight path.
//! Otherwise the nodes of the start's area are the start, each at its
//! distance times its weight (at least 0.001, which marks it as reached), and
//! a first-in-first-out relaxation (not A\*: no heuristic, no priority queue;
//! a node is queued again whenever a shorter way to it is found) spreads over
//! the links until it reaches a node of the end's area; of those the one with
//! the shortest total, the last leg being the distance to the end times the
//! node's weight, is where the path ends. Following the links back builds the
//! points: a `Horizontal` or `Vertical` node adds two points half a cell
//! either side along its axis, so the car crosses the overlap straight; any
//! other adds its own. The links the path takes that are blocked (a closed
//! door's) are listed in the path; the search itself ignores `blocked`, so a
//! blocked way is found and left for the caller to refuse.
//!
//! Positions are world units with y up, as everywhere in the port (C# kept
//! them with y down; every formula that depended on the sign of y is the same
//! under the flip, see `units.rs`). Only the area lookup knows the map's rows
//! go down.
//!
//! # Not ported
//!
//! - `NavGraph.Build(points, dist)` and `_maxDSq` (the commented-out
//!   `IsLinkPossible` by distance and line of sight: the free-points graph
//!   the area graph replaced; nothing calls `Build`);
//! - `IsOnOneSide`, `GetConectedAreasThroughNode`'s two unused lists, the
//!   `ResizeArrays` scratch (the search allocates its own per call);
//! - `NavNode.Draw`, `NavLink.Draw`, `NavGraph.Draw`, `DebugGetPath` (debug
//!   drawing, see `ai::navigation`'s debug lines) and the `DEBUG && AI`
//!   rectangle drawing in `BuildFromDistanceField`;
//! - a link that already exists is not added again (`AddLink` returned null);
//!   `LinkPoints` then would throw a `NullReferenceException` in C#, here the
//!   link is just left out of the list it returns;
//! - the walk back from the last node is capped at the number of nodes
//!   (a cycle in the back links, which the search cannot make, would hang C#);
//! - fake walls (`FreePoint` counted them as free in the distance field) are
//!   not in the port's grid.

use std::collections::VecDeque;

use bevy::math::Vec2;

use super::path::NavPath;
use super::rects::{IRect, extract_all_rectangles};
use crate::map::grid::MapGrid;

/// An index into [`NavGraph::nodes`] (`NavNode.Id`).
pub type NodeId = usize;
/// An area's id: 1 and up, 0 is "no area" (`_areasId`'s default).
pub type AreaId = usize;

/// What a blocked link belongs to (`IBlockerComponent`: the door that closes
/// it). The graph only keeps the number; the game says what it stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Blocker(pub u64);

/// `NavNode.OrientationType`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Orientation {
    /// Crossed along x.
    Horizontal,
    /// Crossed along y.
    Vertical,
    None,
}

/// `NavLink`: a way from the node that holds it to `to`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NavLink {
    /// `Node2`.
    pub to: NodeId,
    pub distance: f32,
    /// `RelatedEntityComponent`.
    pub blocker: Option<Blocker>,
    pub blocked: bool,
}

/// `NavNode`.
#[derive(Clone, Debug)]
pub struct NavNode {
    pub id: NodeId,
    pub pos: Vec2,
    pub links: Vec<NavLink>,
    pub areas: Vec<AreaId>,
    pub weight: f32,
    pub orientation: Orientation,
    /// How wide the way through the node is, world units: the free span
    /// across the overlap it stands in (or of the area it is the middle of,
    /// or of the one-cell area it stands for). New in the port: C# had no
    /// such width, see [`NavGraph::get_path_for`].
    pub opening: f32,
}

impl NavNode {
    /// `AddLink`: a link to `to` of length `value` × this node's weight,
    /// unless there is one already.
    fn add_link(&mut self, to: NodeId, value: f32) -> Option<usize> {
        if self.links.iter().any(|l| l.to == to) {
            return None;
        }
        self.links.push(NavLink { to, distance: value * self.weight, blocker: None, blocked: false });
        Some(self.links.len() - 1)
    }

    /// `SetWeight`: the lengths of the links it leaves change by the ratio.
    fn set_weight(&mut self, new_weight: f32) {
        if new_weight != self.weight {
            let rate = new_weight / self.weight;
            for link in &mut self.links {
                link.distance *= rate;
            }
            self.weight = new_weight;
        }
    }
}

/// One link of the graph: the node it leaves and its place in that node's
/// links (what `LinkPoints` returned, to open or close it later).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinkRef {
    pub node: NodeId,
    pub index: usize,
}

/// `NavArea`.
#[derive(Clone, Debug)]
struct NavArea {
    /// In half cells, grown by one on every side.
    rect: IRect,
    /// Which node list is this area's (`Nodes`): an attached area shares its
    /// host's.
    list: usize,
    /// `ConnectedAreas`.
    connected: Vec<AreaId>,
}

/// `_areasId`: which area each cell of the map belongs to (a `DataMap<int>`).
#[derive(Clone, Debug)]
struct AreaMap {
    width: f32,
    height: f32,
    cell: f32,
    columns: usize,
    rows: usize,
    data: Vec<AreaId>,
    /// Which cells are floor (the distance field's sign), areas or not.
    floor: Vec<bool>,
}

impl AreaMap {
    /// `new DataMap<int>((int)(w * scale), (int)(h * scale), scale)`.
    fn new(width_cells: usize, height_cells: usize, cell: f32) -> AreaMap {
        let width = (width_cells as f32 * cell) as i32 as f32;
        let height = (height_cells as f32 * cell) as i32 as f32;
        let columns = (width / cell) as usize + 1;
        let rows = (height / cell) as usize + 1;
        AreaMap { width, height, cell, columns, rows, data: vec![0; columns * rows], floor: vec![false; columns * rows] }
    }

    /// The cell a world point (y up) is in, if on the map.
    fn cell_of(&self, pos: Vec2) -> Option<(usize, usize)> {
        let (x, y) = (pos.x, -pos.y);
        if x < 0.0 || y < 0.0 || x >= self.width || y >= self.height {
            return None;
        }
        Some(((x / self.cell) as usize, (y / self.cell) as usize))
    }

    /// The area of `pos`, or, for floor in no area (a cell the map's picture
    /// leaves out of navigation), the area of the nearest cell that has one,
    /// reached over floor within [`NEAR_AREA_CELLS`] steps. New in the port.
    fn near(&self, pos: Vec2) -> AreaId {
        let id = self.at(pos);
        if id != 0 {
            return id;
        }
        let Some((x, y)) = self.cell_of(pos) else {
            return 0;
        };
        let index = |x: usize, y: usize| y * self.columns + x;
        if !self.floor.get(index(x, y)).copied().unwrap_or(false) {
            return 0;
        }
        let mut seen = vec![(x, y)];
        let mut ring = vec![(x, y)];
        for _ in 0..NEAR_AREA_CELLS {
            let mut next = Vec::new();
            for (cx, cy) in ring {
                for (dx, dy) in [(1i64, 0i64), (-1, 0), (0, 1), (0, -1)] {
                    let (nx, ny) = (cx as i64 + dx, cy as i64 + dy);
                    if nx < 0 || ny < 0 || nx as usize >= self.columns || ny as usize >= self.rows {
                        continue;
                    }
                    let (nx, ny) = (nx as usize, ny as usize);
                    if seen.contains(&(nx, ny)) || !self.floor[index(nx, ny)] {
                        continue;
                    }
                    let id = self.data[index(nx, ny)];
                    if id != 0 {
                        return id;
                    }
                    seen.push((nx, ny));
                    next.push((nx, ny));
                }
            }
            ring = next;
        }
        0
    }

    /// `GetItem(Vector2)`, for a world point (y up): the map's rows go down.
    fn at(&self, pos: Vec2) -> AreaId {
        self.cell_of(pos).and_then(|(i, j)| self.data.get(j * self.columns + i).copied()).unwrap_or(0)
    }

    /// `FillRect`, in cells.
    fn fill(&mut self, rect: IRect, id: AreaId) {
        for y in rect.y..rect.bottom() {
            for x in rect.x..rect.right() {
                if x >= 0 && y >= 0 && (x as usize) < self.columns && (y as usize) < self.rows {
                    self.data[y as usize * self.columns + x as usize] = id;
                }
            }
        }
    }
}

/// `NavGraph`.
#[derive(Clone, Debug)]
pub struct NavGraph {
    /// `MapManager.CellSize`: a `Horizontal` or `Vertical` node is crossed
    /// half this far either side of it.
    cell: f32,
    nodes: Vec<NavNode>,
    /// Index 0 is no area.
    areas: Vec<Option<NavArea>>,
    /// The nodes of each area (`NavArea.Nodes`).
    lists: Vec<Vec<NodeId>>,
    area_map: AreaMap,
    /// What a car must not touch ([`NavGraph::set_hazards`]).
    hazards: Vec<Hazard>,
    /// What throws a car one way ([`NavGraph::set_pushes`]).
    pushes: Vec<Push>,
}

/// A boost pad: whatever touches its box is thrown along `dir`. New in the
/// port, see [`NavGraph::get_path_for`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Push {
    /// Its box, world.
    pub min: Vec2,
    pub max: Vec2,
    /// Which way it throws (a unit vector).
    pub dir: Vec2,
}

impl Push {
    /// Whether a car that needs `room` going from `a` to `b` crosses it the
    /// other way: it touches the box and goes more against `dir` than across.
    /// Its middle.
    pub fn center(&self) -> Vec2 {
        (self.min + self.max) * 0.5
    }

    /// How near the middle of a car that needs `room` may come to its
    /// middle without touching it (its half-diagonal and half the room).
    pub fn clearance(&self, room: f32) -> f32 {
        (self.max - self.min).length() * 0.5 + room * 0.5
    }

    pub fn against(&self, a: Vec2, b: Vec2, room: f32) -> bool {
        let grow = Vec2::splat(room * 0.5);
        (b - a).normalize_or_zero().dot(self.dir) < -AGAINST_PUSH_COS && segment_crosses_box(a, b, self.min - grow, self.max + grow)
    }
}

/// Whether the segment from `a` to `b` crosses the box from `min` to `max`.
pub fn segment_crosses_box(a: Vec2, b: Vec2, min: Vec2, max: Vec2) -> bool {
    let d = b - a;
    let (mut t0, mut t1) = (0.0f32, 1.0f32);
    for axis in 0..2 {
        if d[axis].abs() < f32::EPSILON {
            if a[axis] < min[axis] || a[axis] > max[axis] {
                return false;
            }
            continue;
        }
        let (mut near, mut far) = ((min[axis] - a[axis]) / d[axis], (max[axis] - a[axis]) / d[axis]);
        if near > far {
            std::mem::swap(&mut near, &mut far);
        }
        t0 = t0.max(near);
        t1 = t1.min(far);
        if t0 > t1 {
            return false;
        }
    }
    true
}

/// Something a car must keep clear of on its way: a bomb that goes off at a
/// touch. New in the port, see [`NavGraph::get_path_for`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hazard {
    pub at: Vec2,
    /// Half its size, world units.
    pub radius: f32,
}

impl Hazard {
    /// How near the middle of a car that needs `room` may come to it.
    pub fn clearance(&self, room: f32) -> f32 {
        self.radius + room * 0.5 + HAZARD_MARGIN
    }
}

/// How many cells over floor a point in no area looks for one
/// ([`NavGraph::get_nearest`]).
pub const NEAR_AREA_CELLS: usize = 4;

/// The length of a teleport's link (`CreateTeleportRun`).
const TELEPORT_LINK: f32 = 0.1;

/// `CenterNodeThresholdDistanceRate`.
const CENTER_NODE_THRESHOLD_DISTANCE_RATE: f32 = 1.1;
/// How many times a link into an opening too narrow for the car counts
/// ([`NavGraph::get_path_for`]).
pub const NARROW_WEIGHT: f32 = 10.0;
/// How many times a leg that passes too near a [`Hazard`] counts.
pub const HAZARD_WEIGHT: f32 = 20.0;
/// How many times a leg that crosses a [`Push`] against it counts.
pub const AGAINST_PUSH_WEIGHT: f32 = 30.0;
/// A leg goes against a push when its direction is this far round from the
/// push's (the cosine; 0.3: more than about 107°).
const AGAINST_PUSH_COS: f32 = 0.3;
/// The room kept between a car and a hazard on top of half its room, world
/// units: the car's corners reach further than its middle (the buggy's
/// half-diagonal is 1.25 against 0.86), and a bomb another car sets off
/// reaches 2 units.
pub const HAZARD_MARGIN: f32 = 1.0;
/// How far ahead a car looks for a hazard it is heading for, in seconds of
/// driving at its speed ([`NavGraph::steer_off_hazards`]).
pub const HAZARD_LOOK_SECS: f32 = 0.6;
/// How many times the legs of a way round a hazard are looked at again
/// ([`NavGraph::avoid_hazards`]).
pub const AVOID_DEPTH: u8 = 4;
/// How far out the way round a hazard is tried, in clearances.
const AVOID_REACH: [f32; 3] = [1.05, 1.6, 2.2];

impl NavGraph {
    /// The graph of a map: `BuildFromDistanceField` over the grid's
    /// distance field, with the cells that are drawn (alpha not 0) as the
    /// ones to cover. `cell` is the size of a cell in world units.
    pub fn from_grid(grid: &MapGrid, cell: f32) -> NavGraph {
        let distance = grid.chamfer_distance();
        NavGraph::build_from_distance_field(&distance, grid.width, grid.height, cell, |x, y| {
            grid.cell(x, y).is_some_and(|c| c.color.a != 0)
        })
    }

    /// The graph over all the map's floor, the cells the picture leaves out
    /// of navigation (alpha 0) as well: the player's. New in the port: C#'s
    /// graph was its AI's alone, and its maps keep enemies off such floor
    /// (Unboxing's under the heavy box the player shoves aside).
    pub fn from_grid_all_floor(grid: &MapGrid, cell: f32) -> NavGraph {
        let distance = grid.chamfer_distance();
        NavGraph::build_from_distance_field(&distance, grid.width, grid.height, cell, |_, _| true)
    }

    /// `BuildFromDistanceField(distanceField, scale, predicate)`: `distance` is
    /// row-major, `width` cells to a row, and only its sign and order matter
    /// (free cells are 0 or more, the biggest rectangles start where it is
    /// largest); `cell` is the size of a cell in world units (`scale`),
    /// `usable` the predicate.
    pub fn build_from_distance_field(
        distance: &[f32],
        width: usize,
        height: usize,
        cell: f32,
        usable: impl Fn(i32, i32) -> bool,
    ) -> NavGraph {
        let mut graph = NavGraph {
            cell,
            nodes: Vec::new(),
            areas: vec![None],
            lists: Vec::new(),
            area_map: AreaMap::new(width, height, cell),
            hazards: Vec::new(),
            pushes: Vec::new(),
        };
        for (i, &d) in distance.iter().enumerate().take(width * height) {
            let (x, y) = (i % width, i / width);
            if d >= 0.0 && x < graph.area_map.columns && y < graph.area_map.rows {
                graph.area_map.floor[y * graph.area_map.columns + x] = true;
            }
        }
        let rects = extract_all_rectangles(width, height, distance, |x, y, d| d >= 0.0 && usable(x, y));

        // From here the work is in half cells, which is `scale /= 2`.
        let half = cell / 2.0;
        // A point of the map (half cells, y down) in the world.
        let at = |(x, y): (i32, i32)| Vec2::new(x as f32 * half, -(y as f32) * half);

        let (mut big, mut small) = (Vec::new(), Vec::new());
        for mut r in rects {
            let id = graph.areas.len();
            graph.area_map.fill(r, id);
            if r.w > 1 || r.h > 1 {
                big.push(id);
            } else {
                small.push(id);
            }
            r.x *= 2;
            r.y *= 2;
            r.w *= 2;
            r.h *= 2;
            r.inflate(1, 1);
            graph.lists.push(Vec::new());
            graph.areas.push(Some(NavArea { rect: r, list: graph.lists.len() - 1, connected: Vec::new() }));
        }

        // Big areas that overlap meet at a node.
        for (i, &id1) in big.iter().enumerate() {
            let r1 = graph.rect(id1);
            for &id2 in &big[i + 1..] {
                let r2 = graph.rect(id2);
                if r1.intersects(&r2) {
                    let overlap = r1.intersection(&r2);
                    if overlap.w > 2 || overlap.h > 2 {
                        let node = graph.add_node(at(overlap.center()));
                        graph.nodes[node].orientation = orientation(overlap);
                        graph.nodes[node].opening = opening(overlap, half);
                        graph.join(node, id1, id2);
                    }
                }
            }
        }

        // One-cell areas: a node between the big ones they touch, or part of one.
        for &id1 in &small {
            let r1 = graph.rect(id1);
            let touched: Vec<AreaId> = big
                .iter()
                .copied()
                .filter(|&id2| {
                    let overlap = r1.intersection(&graph.rect(id2));
                    r1.intersects(&graph.rect(id2)) && (overlap.w > 2 || overlap.h > 2)
                })
                .collect();
            match touched.len() {
                0 => {}
                1 => {
                    let node = graph.add_node(at(r1.center()));
                    graph.nodes[node].opening = cell;
                    graph.join(node, id1, touched[0]);
                }
                2 => {
                    let (id2, id3) = (touched[0], touched[1]);
                    let list2 = graph.areas[id2].as_ref().expect("an area").list;
                    // Joined already if some node of the first leads to the second.
                    let joined = graph.lists[list2].iter().any(|&n| graph.nodes[n].areas.contains(&id3));
                    if joined {
                        graph.attach(id2, id1);
                    } else {
                        let overlap = r1.intersection(&graph.rect(id2));
                        let node1 = graph.add_node(at(overlap.center()));
                        graph.join(node1, id1, id2);
                        graph.nodes[node1].orientation = orientation(overlap);
                        graph.nodes[node1].opening = opening(overlap, half);
                        let overlap = r1.intersection(&graph.rect(id3));
                        let node2 = graph.add_node(at(overlap.center()));
                        graph.join(node2, id1, id3);
                        graph.nodes[node2].orientation = orientation(overlap);
                        graph.nodes[node2].opening = opening(overlap, half);
                        graph.link_between(node1, node2);
                    }
                }
                _ => graph.attach(touched[0], id1),
            }
        }

        for &id in &big {
            graph.connect_nodes(id, &at);
        }
        graph
    }

    fn rect(&self, area: AreaId) -> IRect {
        self.areas[area].as_ref().expect("an area").rect
    }

    /// `AddNode`.
    pub fn add_node(&mut self, pos: Vec2) -> NodeId {
        let id = self.nodes.len();
        self.nodes.push(NavNode { id, pos, links: Vec::new(), areas: Vec::new(), weight: 1.0, orientation: Orientation::None, opening: f32::INFINITY });
        id
    }

    /// A node that belongs to two areas, and the areas to each other.
    fn join(&mut self, node: NodeId, area1: AreaId, area2: AreaId) {
        for area in [area1, area2] {
            let list = self.areas[area].as_ref().expect("an area").list;
            self.lists[list].push(node);
            self.nodes[node].areas.push(area);
        }
        self.areas[area1].as_mut().expect("an area").connected.push(area2);
        self.areas[area2].as_mut().expect("an area").connected.push(area1);
    }

    /// `NavArea.AttachArea`: `small` shares `host`'s nodes.
    fn attach(&mut self, host: AreaId, small: AreaId) {
        let list = self.areas[host].as_ref().expect("an area").list;
        self.areas[small].as_mut().expect("an area").list = list;
        for &node in &self.lists[list] {
            self.nodes[node].areas.push(small);
        }
        self.areas[host].as_mut().expect("an area").connected.push(small);
    }

    /// `AddLinkBetween`: both ways, as long as the distance between them.
    fn link_between(&mut self, a: NodeId, b: NodeId) {
        let value = self.nodes[a].pos.distance(self.nodes[b].pos);
        self.nodes[a].add_link(b, value);
        self.nodes[b].add_link(a, value);
    }

    /// `NavArea.GetConectedAreasThroughNode`: how many areas the neighbours of
    /// `node`'s other areas lead to that `area` does not already.
    fn connected_areas_through(&self, area: AreaId, node: NodeId) -> usize {
        let own = &self.areas[area].as_ref().expect("an area").connected;
        self.nodes[node]
            .areas
            .iter()
            .filter(|&&a| a != area)
            .flat_map(|&a| self.areas[a].as_ref().expect("an area").connected.iter())
            .filter(|&&x| x != area && !own.contains(&x))
            .count()
    }

    /// `NavArea.ConnectNodes`: links the nodes of a big area to each other,
    /// by way of a central node where going through the middle is no worse.
    /// The list grows (with the central node) while it is walked, as in C#.
    fn connect_nodes(&mut self, area: AreaId, at: &impl Fn((i32, i32)) -> Vec2) {
        let (list, rect) = {
            let a = self.areas[area].as_ref().expect("an area");
            (a.list, a.rect)
        };
        if self.lists[list].is_empty() {
            return;
        }
        // `Nodes.Average`: summed as doubles.
        let n = self.lists[list].len() as f64;
        let (sx, sy) = self.lists[list]
            .iter()
            .fold((0.0f64, 0.0f64), |(sx, sy), &id| (sx + self.nodes[id].pos.x as f64, sy + self.nodes[id].pos.y as f64));
        let mean = Vec2::new((sx / n) as f32, (sy / n) as f32);
        let rect_center = at(rect.center());
        let center = mean + (rect_center - mean) * 0.5;

        let mut central: Option<NodeId> = None;
        let mut ni1 = 0;
        while ni1 < self.lists[list].len() {
            let node1 = self.lists[list][ni1];
            let connected1 = self.connected_areas_through(area, node1);
            let mut connected_to_center = false;
            let mut ni2 = ni1 + 1;
            while ni2 < self.lists[list].len() {
                let node2 = self.lists[list][ni2];
                let mut individual = self.lists[list].len() <= 3;
                let connected2 = self.connected_areas_through(area, node2);
                if !individual && connected1 > 0 && connected2 > 0 {
                    let (p1, p2) = (self.nodes[node1].pos, self.nodes[node2].pos);
                    let direct = p1.distance(p2);
                    let through = p1.distance(center) + p2.distance(center);
                    individual = direct * CENTER_NODE_THRESHOLD_DISTANCE_RATE < through;
                }
                if individual {
                    self.link_between(node1, node2);
                } else {
                    let middle = match central {
                        Some(c) => c,
                        None => {
                            let c = self.add_node(center);
                            let r = self.rect(area);
                            self.nodes[c].opening = (r.w.min(r.h) - 2).max(0) as f32 * self.cell * 0.5;
                            self.nodes[c].areas.push(area);
                            self.lists[list].push(c);
                            central = Some(c);
                            c
                        }
                    };
                    if !connected_to_center {
                        connected_to_center = true;
                        self.link_between(middle, node1);
                    }
                    self.link_between(middle, node2);
                }
                ni2 += 1;
            }
            ni1 += 1;
        }
    }

    /// `NavGraph._nodes`.
    pub fn nodes(&self) -> &[NavNode] {
        &self.nodes
    }

    /// The area of `pos` for a search from or to it: its own, or for floor
    /// the map's picture leaves out of navigation, the nearest one
    /// ([`AreaMap::near`]).
    fn search_area(&self, pos: Vec2) -> AreaId {
        self.area_map.near(pos)
    }

    /// `IsLinkPossible(pos1, pos2)`: both in the same area.
    fn same_area(&self, a: Vec2, b: Vec2) -> bool {
        let (id1, id2) = (self.search_area(a), self.search_area(b));
        id1 == id2 && id1 != 0
    }

    /// `IsLinkPossible(pos, node)`: the node is in the area `pos` is in.
    fn in_area_of(&self, pos: Vec2, node: &NavNode) -> bool {
        let id = self.search_area(pos);
        id != 0 && node.areas.contains(&id)
    }

    /// `GetDistance(pos, node)`: the way there, times the node's weight.
    fn distance_to(pos: Vec2, node: &NavNode) -> f32 {
        pos.distance(node.pos) * node.weight
    }

    /// `GetNearest`: the nodes of the area the point is in; `None` outside
    /// every area. A point on floor that the map's picture leaves out of
    /// navigation takes the nearest area over floor ([`NEAR_AREA_CELLS`]).
    /// C# had `None` there, so a car never found a way from such a cell: the
    /// player's start bay on Middleware is one.
    pub fn get_nearest(&self, pos: Vec2) -> Option<&[NodeId]> {
        let id = self.search_area(pos);
        if id > 0 {
            let list = self.areas[id].as_ref()?.list;
            Some(&self.lists[list])
        } else {
            None
        }
    }

    /// `GetNodes`: the nodes within `distance` of `pos` on both axes.
    pub fn get_nodes(&self, pos: Vec2, distance: f32) -> impl Iterator<Item = &NavNode> {
        self.nodes.iter().filter(move |n| {
            let d = pos - n.pos;
            d.x.abs() < distance && d.y.abs() < distance
        })
    }

    /// `SetWeight(weight, leftTop, rightBottom)`: every node inside the
    /// rectangle (edges included) takes the weight, a road made dear or cheap
    /// for the search. `min` and `max` are the rectangle's corners in the
    /// world (y up).
    pub fn set_weight(&mut self, weight: f32, min: Vec2, max: Vec2) {
        for node in &mut self.nodes {
            let p = node.pos;
            if p.x >= min.x && p.y >= min.y && p.x <= max.x && p.y <= max.y {
                node.set_weight(weight);
            }
        }
    }

    /// `AddPoint`: a node at `point`, linked to every node in the area the
    /// point is in, and one of that area's nodes. C# left it out of the
    /// area's list, so a search starting in a room with no nodes of its own
    /// never found a door or teleport out of it.
    pub fn add_point(&mut self, point: Vec2) -> NodeId {
        let node = self.add_node(point);
        let known = self.nodes.len() - 1;
        for other in 0..known {
            if self.in_area_of(point, &self.nodes[other]) {
                self.link_between(node, other);
            }
        }
        let area = self.search_area(point);
        if let Some(list) = self.areas.get(area).and_then(|a| a.as_ref()).map(|a| a.list) {
            self.lists[list].push(node);
            self.nodes[node].areas.push(area);
        }
        node
    }

    /// `LinkPoints`: a link between two new nodes (both ways unless
    /// `one_way`) that `blocker` can close ([`set_link`](Self::set_link)).
    pub fn link_points(&mut self, a: Vec2, b: Vec2, one_way: bool, blocker: Option<Blocker>) -> Vec<LinkRef> {
        let node1 = self.add_point(a);
        let node2 = self.add_point(b);
        let distance = a.distance(b);
        let mut result = Vec::with_capacity(if one_way { 1 } else { 2 });
        let mut make = |graph: &mut NavGraph, from: NodeId, to: NodeId| {
            if let Some(index) = graph.nodes[from].add_link(to, distance) {
                graph.nodes[from].links[index].blocker = blocker;
                result.push(LinkRef { node: from, index });
            }
        };
        make(self, node1, node2);
        if !one_way {
            make(self, node2, node1);
        }
        result
    }

    /// A teleport's way (`ActionRunner.CreateTeleportRun`): a node at each
    /// end, joined to its area, and a link from `from` to `to` that costs
    /// next to nothing (0.1), back as well when `both_ways`.
    pub fn link_teleport(&mut self, from: Vec2, to: Vec2, both_ways: bool) {
        let node1 = self.add_point(from);
        let node2 = self.add_point(to);
        self.nodes[node1].add_link(node2, TELEPORT_LINK);
        if both_ways {
            self.nodes[node2].add_link(node1, TELEPORT_LINK);
        }
    }

    /// [`set_link`](Self::set_link) for every link `blocker` closes.
    pub fn set_links_of(&mut self, blocker: Blocker, distance: f32, blocked: bool) {
        for link in self.nodes.iter_mut().flat_map(|n| n.links.iter_mut()) {
            if link.blocker == Some(blocker) {
                link.distance = distance;
                link.blocked = blocked;
            }
        }
    }

    /// Changes a link's length and whether it is blocked (what `Door`'s
    /// `OpenDoor` and `BreakNavigation` did to its links).
    pub fn set_link(&mut self, link: LinkRef, distance: f32, blocked: bool) {
        if let Some(l) = self.nodes.get_mut(link.node).and_then(|n| n.links.get_mut(link.index)) {
            l.distance = distance;
            l.blocked = blocked;
        }
    }

    /// `GetPath`: the way from `start` to `end`, or `None` when `start` is
    /// outside the areas or no node of its area leads to `end`'s. Every
    /// opening counts as wide enough, as in C#.
    pub fn get_path(&self, start: Vec2, end: Vec2) -> Option<NavPath> {
        self.get_path_for(start, end, 0.0)
    }

    /// [`get_path`](Self::get_path) for a car that needs `room` world units
    /// to pass: the way into a node whose [`NavNode::opening`] is narrower
    /// (a link, or the first leg from `start`) costs [`NARROW_WEIGHT`] times
    /// its length, so the search goes round a
    /// gap the car would stick in when there is a way round, and through it
    /// when there is none. New in the port: C# sent its cars through any gap
    /// a cell wide, which on Escort is 0.04 units wider than the buggy.
    pub fn get_path_for(&self, start: Vec2, end: Vec2, room: f32) -> Option<NavPath> {
        if self.same_area(start, end) {
            let (points, gates) = self.avoid_hazards(vec![start, end], room);
            return Some(NavPath::new(points, false).with_gates(&gates));
        }
        let start_nodes = self.get_nearest(start)?;
        if start_nodes.is_empty() {
            return None;
        }
        let mut distances = vec![0.0f32; self.nodes.len()];
        let mut back: Vec<Option<LinkRef>> = vec![None; self.nodes.len()];
        let mut queue: VecDeque<NodeId> = VecDeque::new();
        for &id in start_nodes {
            // 0.001 marks the start nodes as reached.
            let node = &self.nodes[id];
            let narrow = if node.opening < room { NARROW_WEIGHT } else { 1.0 };
            let risk = self.risk(start, node.pos, room) * self.push_weight(start, node.pos, room);
            distances[id] = (NavGraph::distance_to(start, node) * narrow * risk).max(0.001);
            queue.push_back(id);
        }
        let mut final_distance = f32::MAX;
        let mut final_node = None;
        while let Some(id) = queue.pop_front() {
            let node = &self.nodes[id];
            if self.in_area_of(end, node) {
                let d = distances[id] + NavGraph::distance_to(end, node) * self.risk(node.pos, end, room) * self.push_weight(node.pos, end, room);
                if d < final_distance {
                    final_distance = d;
                    final_node = Some(id);
                }
            } else {
                for (index, link) in node.links.iter().enumerate() {
                    let to = &self.nodes[link.to];
                    let narrow = if to.opening < room { NARROW_WEIGHT } else { 1.0 };
                    let d = distances[id] + link.distance * narrow * self.risk(node.pos, to.pos, room) * self.push_weight(node.pos, to.pos, room);
                    if d < distances[link.to] || distances[link.to] == 0.0 {
                        distances[link.to] = d;
                        back[link.to] = Some(LinkRef { node: id, index });
                        queue.push_back(link.to);
                    }
                }
            }
        }

        let mut node = final_node?;
        let mut points = vec![end];
        let mut blockers = Vec::new();
        let mut steps = 0;
        while let Some(link) = back[node] {
            self.add_points_to_path(node, &mut points);
            node = link.node;
            let l = &self.nodes[link.node].links[link.index];
            if l.blocked {
                blockers.push(l.blocker);
            }
            steps += 1;
            if steps > self.nodes.len() {
                break;
            }
        }
        self.add_points_to_path(node, &mut points);
        points.push(start);
        points.reverse();
        blockers.reverse();
        let (points, gates) = self.avoid_hazards(points, room);
        Some(NavPath::with_blockers(points, blockers, false).with_gates(&gates))
    }

    /// The hazards a car must keep clear of; the path search goes round them
    /// ([`get_path_for`](Self::get_path_for)). They replace the ones before.
    pub fn set_hazards(&mut self, hazards: Vec<Hazard>) {
        self.hazards = hazards;
    }

    pub fn hazards(&self) -> &[Hazard] {
        &self.hazards
    }

    /// The boost pads; the path search keeps off crossing them the other
    /// way ([`get_path_for`](Self::get_path_for)). They replace the ones
    /// before.
    pub fn set_pushes(&mut self, pushes: Vec<Push>) {
        self.pushes = pushes;
    }

    pub fn pushes(&self) -> &[Push] {
        &self.pushes
    }

    /// [`AGAINST_PUSH_WEIGHT`] for a leg from `a` to `b` that crosses a push
    /// the other way, else 1.
    fn push_weight(&self, a: Vec2, b: Vec2, room: f32) -> f32 {
        if self.pushes.iter().any(|p| p.against(a, b, room)) { AGAINST_PUSH_WEIGHT } else { 1.0 }
    }

    fn clearance(hazard: &Hazard, room: f32) -> f32 {
        hazard.clearance(room)
    }

    /// The stick of a car following a path, turned off any hazard the car is
    /// heading for: one ahead of it within [`HAZARD_LOOK_SECS`] of driving
    /// (plus its clearance) that its line would pass nearer than the
    /// clearance pushes the stick away from that line and takes speed off,
    /// the more the nearer. The path keeps the car off hazards; this is for
    /// a car that slides or cannot turn in time. New in the port.
    pub fn steer_off_hazards(&self, stick: Vec2, pos: Vec2, velocity: Vec2, room: f32) -> Vec2 {
        steer_off(stick, pos, velocity, &self.hazards, room)
    }

    /// [`HAZARD_WEIGHT`] for a leg from `a` to `b` that passes a hazard
    /// nearer than its [`clearance`](Self::clearance), else 1.
    fn risk(&self, a: Vec2, b: Vec2, room: f32) -> f32 {
        let near = self.hazards.iter().any(|h| distance_to_segment(h.at, a, b) < NavGraph::clearance(h, room));
        if near { HAZARD_WEIGHT } else { 1.0 }
    }

    /// The path's points with a way round every hazard a leg passes too
    /// near: two points beside the hazard, on the side the leg passes it
    /// (or the other), at its clearance or, where that is not floor or comes
    /// near another hazard, further out. The legs that makes are looked at
    /// again ([`AVOID_DEPTH`] deep), so bombs lying close together are gone
    /// round as one. A hazard at either end of a leg is not gone round (the
    /// car is there already, or is sent there), nor one with no free place
    /// beside it (the search's weight is all that keeps the car off then).
    /// Returns the points and the indices of the ones added, which the path
    /// makes gates ([`NavPath::with_gates`]).
    pub fn avoid_hazards(&self, points: Vec<Vec2>, room: f32) -> (Vec<Vec2>, Vec<usize>) {
        if (self.hazards.is_empty() && self.pushes.is_empty()) || points.len() < 2 {
            return (points, Vec::new());
        }
        let mut out = vec![points[0]];
        let mut gates = Vec::new();
        for &b in &points[1..] {
            let a = *out.last().expect("the path's start");
            self.route_round(a, b, room, AVOID_DEPTH, &mut out, &mut gates);
            out.push(b);
        }
        (out, gates)
    }

    /// The points between `a` and `b` that keep the leg off the hazards.
    fn route_round(&self, a: Vec2, b: Vec2, room: f32, depth: u8, out: &mut Vec<Vec2>, gates: &mut Vec<usize>) {
        if depth == 0 {
            return;
        }
        let along = (b - a).normalize_or_zero();
        // What the leg must keep clear of, as a middle and a clearance: the
        // hazards, and the pads it crosses the wrong way.
        let obstacles = self
            .hazards
            .iter()
            .map(|h| (h.at, NavGraph::clearance(h, room)))
            .chain(self.pushes.iter().filter(|p| p.against(a, b, room)).map(|p| (p.center(), p.clearance(room))));
        // The first one along the leg it passes too near.
        let hit = obstacles
            .filter(|&(at, clear)| distance_to_segment(at, a, b) < clear && at.distance(a) >= clear && at.distance(b) >= clear)
            .min_by(|x, y| (x.0 - a).dot(along).total_cmp(&(y.0 - a).dot(along)));
        let Some((at, clear)) = hit else {
            return;
        };
        let closest = closest_on_segment(at, a, b);
        let side = (closest - at).try_normalize().unwrap_or(along.perp());
        let safe = |p: Vec2| {
            self.area_map.near(p) != 0
                && self.hazards.iter().all(|o| o.at.distance(p) >= NavGraph::clearance(o, room))
                && self.pushes.iter().all(|o| o.center().distance(p) >= o.clearance(room))
        };
        let way = AVOID_REACH
            .iter()
            .flat_map(|&k| [side, -side].map(|s| [at + (s - along) * clear * k, at + (s + along) * clear * k]))
            .find(|ps| ps.iter().all(|&p| safe(p)));
        let Some([w1, w2]) = way else {
            return;
        };
        self.route_round(a, w1, room, depth - 1, out, gates);
        gates.push(out.len());
        out.push(w1);
        self.route_round(w1, w2, room, depth - 1, out, gates);
        gates.push(out.len());
        out.push(w2);
        self.route_round(w2, b, room, depth - 1, out, gates);
    }

    /// `NavNode.AddPointsToPath`: the way through a node, added backwards
    /// (the path is built from its end): a node crossed along an axis adds
    /// the point half a cell before it and the one half a cell after, on the
    /// side the path comes from last, so the car goes straight through.
    fn add_points_to_path(&self, id: NodeId, path: &mut Vec<Vec2>) {
        let node = &self.nodes[id];
        let half = self.cell * 0.5;
        let last = *path.last().expect("the path starts with its end");
        match node.orientation {
            Orientation::Horizontal => {
                let sign = sign(node.pos.x - last.x);
                path.push(node.pos - Vec2::X * (sign * half));
                path.push(node.pos + Vec2::X * (sign * half));
            }
            Orientation::Vertical => {
                let sign = sign(node.pos.y - last.y);
                path.push(node.pos - Vec2::Y * (sign * half));
                path.push(node.pos + Vec2::Y * (sign * half));
            }
            Orientation::None => path.push(node.pos),
        }
    }
}

/// [`NavGraph::steer_off_hazards`].
pub fn steer_off(stick: Vec2, pos: Vec2, velocity: Vec2, hazards: &[Hazard], room: f32) -> Vec2 {
    let speed = velocity.length();
    let heading = if speed > 0.5 { velocity / speed } else { stick.normalize_or_zero() };
    if heading == Vec2::ZERO {
        return stick;
    }
    let look = speed * HAZARD_LOOK_SECS;
    let (mut push, mut brake) = (Vec2::ZERO, 0.0f32);
    for h in hazards {
        let clear = h.clearance(room);
        let rel = h.at - pos;
        let ahead = rel.dot(heading);
        if ahead <= 0.0 || ahead > look + clear {
            continue;
        }
        let lateral = rel - heading * ahead;
        let miss = lateral.length();
        if miss >= clear {
            continue;
        }
        let away = if miss > 1e-3 { -lateral / miss } else { heading.perp() };
        let urgency = (1.0 - miss / clear) * (1.0 - ahead / (look + clear) * 0.5);
        push += away * urgency;
        brake = brake.max(urgency);
    }
    if push == Vec2::ZERO {
        return stick;
    }
    let length = stick.length().max(0.5);
    ((stick * (1.0 - brake * 0.7)) + push * 2.0).clamp_length_max(length)
}

/// The point of the segment from `a` to `b` nearest `p`.
fn closest_on_segment(p: Vec2, a: Vec2, b: Vec2) -> Vec2 {
    let ab = b - a;
    let len2 = ab.length_squared();
    if len2 == 0.0 {
        return a;
    }
    a + ab * ((p - a).dot(ab) / len2).clamp(0.0, 1.0)
}

fn distance_to_segment(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    p.distance(closest_on_segment(p, a, b))
}

/// `Math.Sign(float)` as a float: -1, 0 or 1.
fn sign(v: f32) -> f32 {
    if v > 0.0 {
        1.0
    } else if v < 0.0 {
        -1.0
    } else {
        0.0
    }
}

/// The free span across an overlap of two areas (half cells, each area grown
/// by one on every side), world units: its long side less the growth.
fn opening(overlap: IRect, half: f32) -> f32 {
    (overlap.w.max(overlap.h) - 2).max(0) as f32 * half
}

/// An overlap taller than wide is crossed along x.
fn orientation(overlap: IRect) -> Orientation {
    if overlap.h > overlap.w { Orientation::Horizontal } else { Orientation::Vertical }
}
