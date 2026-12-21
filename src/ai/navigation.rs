//! The map's navigation graph as a Bevy resource, and the `SetPath` action.
//!
//! C# origin: `MapManager._navigation` (a `NavGraph` built when the map is
//! ready: `BuildFromDistanceField`), `MapManager.GetPath`, `SetAreaWeight`
//! (called by the `SetNavigationWeight` action, `ActionRunner.cs`) and
//! `ActionRunner.SetPathRun`. The algorithms are in [`crate::map::nav`]; this
//! is the part that knows the app.
//!
//! - [`Navigation`]: the graph, built from the grid by `game.rs` as the map
//!   is loaded, and beside it the player's, over all floor (new in the
//!   port: C# kept enemies off floor its map's picture leaves out of
//!   navigation, and its player was a person; the port's planner drives
//!   the player and needs it). What is in the world (doors, teleports,
//!   bombs, pads) goes into both; how the map steers its enemies (the
//!   picture's alpha, `ChangeAreaWeight`) only into the AI's. The distance
//!   field the graphs are cut from
//!   is [`MapGrid::chamfer_distance`](crate::map::grid::MapGrid::chamfer_distance),
//!   the one the light and the walls use: C#'s `CreateDistanceField`. Every
//!   change goes to both. It is shared (an `Arc` around a lock): the
//!   trees' blackboards ask it for paths from inside a tick, doors close
//!   and open links in it and an area's weight can change.
//! - The map's bombs (an [`Explosive`] set off by a touch) are the graph's
//!   [`Hazard`]s, kept up to date as they appear and go off
//!   ([`NavGraph::set_hazards`]): paths go round them. New in the port.
//! - The map's boost pads ([`Booster`]) are its [`Push`]es
//!   ([`NavGraph::set_pushes`]): a way across one against the way it throws
//!   is dear. New in the port; it is every car's search, the player's
//!   planner and the enemies' alike.
//! - `ChangeAreaWeight(area, weight)` (`ActionRunner.ChangeAreaWeightRun`,
//!   `MapManager.SetAreaWeight`), the AI's graph only: every node in the
//!   rectangle (map cells, y down; its edges count) takes the weight, which
//!   multiplies the length of the links it leaves and of the way to and from
//!   it, so searches avoid (or prefer) the area. A path already made is not
//!   changed.
//! - `SetPath(item, path, closed, type)`: gives the car's tree a path to
//!   follow (`Path`, what `MoveBase` follows) or to patrol (`PatrolPath`).
//!   The points are map cells, y down, turned into world points as
//!   everything else on the map.
//!
//! `--nav` draws the graph (`NavGraph.Draw`, under `DEBUG && AI`): the links
//! between nodes (green; red from the nodes whose weight is above 1, the
//! more the redder, as `NavNode.Draw`'s `Color.Lerp(Green, Red, (Weight - 1) /
//! 4)`) and a tick across each node a car crosses along an axis
//! (`Horizontal`/`Vertical`: where the path takes its two points). It is drawn
//! once when the map starts (a door's links and a changed weight are not
//! redrawn).
//!
//! Not ported: the areas' rectangles of `BuildFromDistanceField`'s `DEBUG &&
//! AI` drawing, the path of each car (`AiBlackboard.Draw`: its `Path` and the
//! line to its target), and `DebugGetPath` (the `O` and `P` keys put a path's
//! ends at the cursor).

use std::sync::{Arc, PoisonError, RwLock};

use bevy::camera::visibility::NoFrustumCulling;
use bevy::prelude::*;

use crate::actions::{AddMapAction, MapIds, Run};
use crate::ai::{AiBlackboard, PlayerBrain};
use crate::content::actions::defs::{ChangeAreaWeight, PathType, SetPath};
use crate::game::{GameState, LoadedMap, MapEntity};
use crate::map::grid::MapGrid;
use crate::map::nav::Orientation;
use crate::render::layers::Layer;
use crate::render::lines::{LineMaterial, LineMeshBuilder};
use crate::map::nav::{Hazard, NavGraph, NavPath, Push};
use crate::assist::thing_radius;
use crate::explosion::{Explosive, Trigger};
use avian2d::prelude::{Collider, ColliderAabb};
use crate::boost::Booster;
use crate::units::CellSize;

/// The map's [`NavGraph`]s, shared: the AI's, as C# built it, and the
/// player's over all floor ([`NavGraph::from_grid_all_floor`]). A handle
/// reads one of them (the AI's unless made by [`for_player`](Self::for_player))
/// and changes both.
#[derive(Resource, Clone, Debug)]
pub struct Navigation {
    ai: Arc<RwLock<NavGraph>>,
    player: Arc<RwLock<NavGraph>>,
    for_player: bool,
}

impl Navigation {
    /// Wraps a graph, the player's as well as the AI's.
    pub fn new(graph: NavGraph) -> Navigation {
        Navigation::with_player(graph.clone(), graph)
    }

    /// Wraps the AI's graph and the player's.
    pub fn with_player(ai: NavGraph, player: NavGraph) -> Navigation {
        Navigation { ai: Arc::new(RwLock::new(ai)), player: Arc::new(RwLock::new(player)), for_player: false }
    }

    /// The graphs of a map (`_navigation.BuildFromDistanceField`, and the
    /// player's over all floor).
    pub fn build(grid: &MapGrid, cell: CellSize) -> Navigation {
        Navigation::with_player(NavGraph::from_grid(grid, cell.0), NavGraph::from_grid_all_floor(grid, cell.0))
    }

    /// The same graphs, read as the player's car: its ways cross the floor
    /// the map keeps enemies off.
    pub fn for_player(&self) -> Navigation {
        Navigation { for_player: true, ..self.clone() }
    }

    /// Reads the graph.
    pub fn read<R>(&self, f: impl FnOnce(&NavGraph) -> R) -> R {
        let graph = if self.for_player { &self.player } else { &self.ai };
        f(&graph.read().unwrap_or_else(PoisonError::into_inner))
    }

    /// Changes both graphs alike, for what is in the world (a door's links,
    /// a teleport, bombs, pads); what the AI's change gives back is
    /// returned.
    pub fn write<R>(&self, mut f: impl FnMut(&mut NavGraph) -> R) -> R {
        f(&mut self.player.write().unwrap_or_else(PoisonError::into_inner));
        f(&mut self.ai.write().unwrap_or_else(PoisonError::into_inner))
    }

    /// Changes the AI's graph only, for how the map steers its enemies (an
    /// area's weight): the player goes where the floor lets it.
    pub fn write_ai<R>(&self, f: impl FnOnce(&mut NavGraph) -> R) -> R {
        f(&mut self.ai.write().unwrap_or_else(PoisonError::into_inner))
    }

    /// `MapManager.GetPath`: the way from one world point to another.
    pub fn get_path(&self, start: Vec2, end: Vec2) -> Option<NavPath> {
        self.read(|graph| graph.get_path(start, end))
    }

    /// A path-following stick turned off the hazards the car is heading for
    /// ([`NavGraph::steer_off_hazards`]).
    pub fn steer_off_hazards(&self, stick: Vec2, pos: Vec2, velocity: Vec2, room: f32) -> Vec2 {
        self.read(|graph| graph.steer_off_hazards(stick, pos, velocity, room))
    }

    /// The way for a car that needs `room` world units to pass
    /// ([`NavGraph::get_path_for`]).
    pub fn get_path_for(&self, start: Vec2, end: Vec2, room: f32) -> Option<NavPath> {
        self.read(|graph| graph.get_path_for(start, end, room))
    }
}

/// The map's floor plan ([`Terrain`](crate::map::terrain::Terrain)), shared
/// with the trees' blackboards: the random places they pick.
#[derive(Resource, Clone, Debug)]
pub struct SharedTerrain(pub std::sync::Arc<crate::map::terrain::Terrain>);

impl SharedTerrain {
    /// The floor plan of a map.
    pub fn build(grid: &MapGrid, cell: CellSize) -> SharedTerrain {
        SharedTerrain(std::sync::Arc::new(crate::map::terrain::Terrain::from_grid(grid, cell.0)))
    }
}

/// Present when the graph is to be drawn (`--nav`).
#[derive(Resource, Default)]
pub struct NavDebug;

pub struct NavigationPlugin;

impl Plugin for NavigationPlugin {
    fn build(&self, app: &mut App) {
        app.add_map_action::<SetPath, _>(set_path)
            .add_map_action::<ChangeAreaWeight, _>(change_area_weight)
            .add_systems(OnEnter(GameState::Playing), draw_graph.run_if(resource_exists::<NavDebug>))
            .add_systems(Update, (track_hazards, track_pushes).run_if(in_state(GameState::Playing)));
    }
}

/// Keeps the graph's [`Hazard`]s to the map's bombs (an [`Explosive`] set off
/// by a touch) as they come and go. New in the port.
fn track_hazards(
    navigation: Option<Res<Navigation>>,
    added: Query<(), Added<Explosive>>,
    mut removed: RemovedComponents<Explosive>,
    bombs: Query<(&Transform, &Explosive, Option<&Collider>)>,
) {
    let Some(navigation) = navigation else {
        return;
    };
    let gone = removed.read().count() > 0;
    if !navigation.is_changed() && added.is_empty() && !gone {
        return;
    }
    let hazards: Vec<Hazard> = bombs
        .iter()
        .filter(|(_, e, _)| matches!(e.trigger, Trigger::Touch))
        .map(|(t, _, c)| Hazard { at: t.translation.truncate(), radius: thing_radius(c) })
        .collect();
    debug!("navigation: {} hazards", hazards.len());
    navigation.write(|g| g.set_hazards(hazards.clone()));
}

/// Keeps the graph's [`Push`]es to the map's boost pads ([`Booster`]): their
/// boxes once the physics has placed them, and the way they throw. New in
/// the port.
fn track_pushes(
    navigation: Option<Res<Navigation>>,
    moved: Query<(), (With<Booster>, Changed<ColliderAabb>)>,
    mut removed: RemovedComponents<Booster>,
    pads: Query<(&Transform, &ColliderAabb), With<Booster>>,
) {
    let Some(navigation) = navigation else {
        return;
    };
    let gone = removed.read().count() > 0;
    if !navigation.is_changed() && moved.is_empty() && !gone {
        return;
    }
    let pushes: Vec<Push> = pads
        .iter()
        .map(|(t, aabb)| Push { min: aabb.min, max: aabb.max, dir: (t.rotation * Vec3::X).truncate().normalize_or_zero() })
        .collect();
    debug!("navigation: {} boost pads", pushes.len());
    navigation.write(|g| g.set_pushes(pushes.clone()));
}

/// `NavGraph.Draw`: the links, and the nodes a path crosses straight.
fn draw_graph(
    navigation: Res<Navigation>,
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<LineMaterial>>,
) {
    const WIDTH: f32 = 0.06;
    let z = Layer::Glow.z();
    let (mut links, mut dear, mut ticks) = (LineMeshBuilder::default(), LineMeshBuilder::default(), LineMeshBuilder::default());
    navigation.read(|graph| {
        let half = 0.25;
        for node in graph.nodes() {
            let target = if node.weight > 1.0 { &mut dear } else { &mut links };
            for link in &node.links {
                let to = graph.nodes()[link.to].pos;
                target.add_line(node.pos.extend(z), to.extend(z), WIDTH);
            }
            let along = match node.orientation {
                Orientation::Horizontal => Vec2::X,
                Orientation::Vertical => Vec2::Y,
                Orientation::None => continue,
            };
            ticks.add_line((node.pos - along * half).extend(z), (node.pos + along * half).extend(z), WIDTH * 2.0);
        }
    });
    for (lines, color) in [
        (links, LinearRgba::new(0.1, 0.9, 0.2, 0.6)),
        (dear, LinearRgba::new(0.9, 0.1, 0.1, 0.6)),
        (ticks, LinearRgba::new(1.0, 0.6, 0.1, 0.9)),
    ] {
        if lines.is_empty() {
            continue;
        }
        commands.spawn((
            Name::new("Navigation graph"),
            MapEntity,
            Mesh3d(meshes.add(lines.build())),
            MeshMaterial3d(materials.add(LineMaterial { color, ..default() })),
            NoFrustumCulling,
        ));
    }
}

/// `ActionRunner.SetPathRun`: the path goes to the car's behaviour tree, if it
/// has one; any other target is left as it was. `Type` says which: `Path`
/// (followed) or `Patrol`.
fn set_path(In(run): In<Run<SetPath>>, ids: MapIds, map: Res<LoadedMap>, mut brains: Query<&mut AiBlackboard, Without<PlayerBrain>>) -> bool {
    if let Some(e) = ids.entity(run.target(run.data.item_id))
        && let Ok(mut blackboard) = brains.get_mut(e)
    {
        let points = run.data.path.iter().map(|p| map.world(p.x, p.y)).collect();
        let path = NavPath::new(points, run.data.closed);
        match run.data.kind {
            PathType::Path => blackboard.path = Some(path),
            PathType::Patrol => blackboard.patrol_path = Some(path),
        }
    }
    true
}

/// `ActionRunner.ChangeAreaWeightRun`: `MapManager.SetAreaWeight(weight,
/// area)` with the rectangle's corners in the world (the map's rows go down).
fn change_area_weight(In(run): In<Run<ChangeAreaWeight>>, navigation: Res<Navigation>, map: Res<LoadedMap>) -> bool {
    let area = run.data.area;
    let top_left = map.world(area.x as f32, area.y as f32);
    let bottom_right = map.world((area.x + area.w) as f32, (area.y + area.h) as f32);
    navigation.write_ai(|graph| graph.set_weight(run.data.weight, top_left.min(bottom_right), top_left.max(bottom_right)));
    true
}
