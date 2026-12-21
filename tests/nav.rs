//! The navigation graph and the path (`map::nav`): what `NavGraph` and
//! `NavPath` of the C# game did, without the app.

mod common;

use bevy::math::Vec2;
use tilerider::content::map::MapData;
use tilerider::map::grid::MapGrid;
use tilerider::map::nav::rects::{IRect, extract_all_rectangles};
use tilerider::map::nav::{Blocker, Hazard, NavGraph, NavPath, Orientation, Push, segment_crosses_box};

fn grid(rows: &str) -> MapGrid {
    let xml = format!(
        r#"<XnaContent><Asset Type="GameLibrary.MapData"><Name>T</Name><Scale>32</Scale>
        <ImageWallTreshold>96</ImageWallTreshold>
        <CharMapDictionary>*:#FFFF0000;.:#100000A0</CharMapDictionary><CharMap>{rows}</CharMap></Asset></XnaContent>"#
    );
    MapGrid::build(&MapData::parse(&xml).unwrap(), None)
}

/// A map cell's middle in the world (cells are 1 unit, y up).
fn at(x: f32, y: f32) -> Vec2 {
    Vec2::new(x + 0.5, -(y + 0.5))
}

/// Two rooms joined by a corridor:
///
/// ```text
/// ***********
/// *....*....*
/// *....*....*
/// *.........*
/// *....*....*
/// *....*....*
/// ***********
/// ```
const TWO_ROOMS: &str = "\n***********\n*....*....*\n*....*....*\n*.........*\n*....*....*\n*....*....*\n***********\n";

fn free(g: &MapGrid, p: Vec2) -> bool {
    !g.is_wall(p.x.floor() as i32, (-p.y).floor() as i32)
}

#[test]
fn rectangles_start_where_the_priority_is_highest_and_cover_each_cell_once() {
    // 4 × 3, all usable, the highest priority at (1, 1): one rectangle.
    let mut priority = vec![1.0; 12];
    priority[5] = 2.0;
    let rects = extract_all_rectangles(4, 3, &priority, |_, _, _| true);
    assert_eq!(rects, vec![IRect::new(0, 0, 4, 3)]);

    // A wall column splits them; the left part is taken first, from the
    // highest cell, widening right, down, left, up.
    let usable = |x: i32, _: i32, _: f32| x != 2;
    let rects = extract_all_rectangles(5, 3, &[1.0; 15], usable);
    // Ties are taken in row order: from (0, 0), which grows right and down.
    assert_eq!(rects[0], IRect::new(0, 0, 2, 3));
    let covered: i32 = rects.iter().map(|r| r.w * r.h).sum();
    assert_eq!(covered, 12);
}

#[test]
fn rectangle_arithmetic_is_xnas() {
    let a = IRect::new(0, 0, 4, 4);
    let b = IRect::new(4, 0, 4, 4);
    assert!(!a.intersects(&b), "touching edges do not intersect");
    assert_eq!(a.intersection(&b), IRect::default());
    let c = IRect::new(3, 1, 4, 4);
    assert_eq!(a.intersection(&c), IRect::new(3, 1, 1, 3));
    assert_eq!(IRect::new(1, 1, 3, 5).center(), (2, 3), "the integer middle");
    let mut r = IRect::new(2, 2, 1, 1);
    r.inflate(1, 1);
    assert_eq!(r, IRect::new(1, 1, 3, 3));
}

#[test]
fn a_straight_way_inside_one_area() {
    let g = grid(TWO_ROOMS);
    let nav = NavGraph::from_grid(&g, 1.0);
    let (a, b) = (at(1.0, 1.0), at(3.0, 4.0));
    let path = nav.get_path(a, b).expect("a path");
    assert_eq!(path.points(), &[a, b]);
    assert!(path.blockers().is_empty());
}

#[test]
fn the_path_goes_through_the_corridor_and_only_over_floor() {
    let g = grid(TWO_ROOMS);
    let nav = NavGraph::from_grid(&g, 1.0);
    let (a, b) = (at(1.0, 1.0), at(8.0, 5.0));
    let path = nav.get_path(a, b).expect("a path");
    let points = path.points();
    assert_eq!(points[0], a);
    assert_eq!(*points.last().unwrap(), b);
    // It passes the corridor (row 3, the gap in the middle wall).
    assert!(points.iter().any(|p| (-p.y - 3.5).abs() < 0.6 && (4.0..6.0).contains(&p.x)), "{points:?}");
    for p in points {
        assert!(free(&g, *p), "{p:?} is in a wall");
    }
    // Every leg is clear of walls (the points are what the car steers at).
    for pair in points.windows(2) {
        assert!(!g.line_hits_wall((pair[0].x, -pair[0].y), (pair[1].x, -pair[1].y)), "{pair:?}");
    }
    assert!(path.full_length() >= a.distance(b));
}

#[test]
fn no_path_from_outside_the_map_or_from_a_wall() {
    let g = grid(TWO_ROOMS);
    let nav = NavGraph::from_grid(&g, 1.0);
    assert!(nav.get_path(Vec2::new(-5.0, 5.0), at(1.0, 1.0)).is_none());
    assert!(nav.get_path(at(0.0, 0.0), at(1.0, 1.0)).is_none(), "a wall is in no area");
    assert!(nav.get_path(at(1.0, 1.0), at(0.0, 0.0)).is_none());
    assert!(nav.get_nearest(Vec2::new(-5.0, 5.0)).is_none());
}

#[test]
fn separate_rooms_have_no_path() {
    let g = grid("\n*******\n*.*...*\n*.*...*\n*******\n");
    let nav = NavGraph::from_grid(&g, 1.0);
    assert!(nav.get_path(at(1.0, 1.0), at(4.0, 1.0)).is_none());
}

#[test]
fn a_teleport_joins_rooms_one_way_unless_it_goes_back() {
    let g = grid("\n*******\n*.*...*\n*.*...*\n*******\n");
    let (hole, target) = (at(1.0, 2.0), at(4.0, 1.0));
    let mut nav = NavGraph::from_grid(&g, 1.0);
    nav.link_teleport(hole, target, false);
    let path = nav.get_path(at(1.0, 1.0), at(5.0, 2.0)).expect("through the teleport");
    let points = path.points();
    let jump = points.windows(2).position(|w| w[0] == hole && w[1] == target);
    assert!(jump.is_some(), "the way goes into the hole and on from its target: {points:?}");
    assert!(nav.get_path(at(5.0, 2.0), at(1.0, 1.0)).is_none(), "no way back");

    let mut nav = NavGraph::from_grid(&g, 1.0);
    nav.link_teleport(hole, target, true);
    assert!(nav.get_path(at(5.0, 2.0), at(1.0, 1.0)).is_some(), "a back teleport leads back");
}

#[test]
fn a_crossing_between_areas_is_crossed_straight() {
    let g = grid(TWO_ROOMS);
    let nav = NavGraph::from_grid(&g, 1.0);
    // Some node sits in the overlap of two areas and has an axis.
    assert!(nav.nodes().iter().any(|n| n.orientation != Orientation::None));
    let path = nav.get_path(at(1.0, 1.0), at(8.0, 5.0)).unwrap();
    // A crossing adds two points on either side of itself, half a cell
    // apart each way: a pair of points a cell apart on the same row or column.
    let pairs = path.points().windows(2).filter(|w| (w[0].distance(w[1]) - 1.0).abs() < 1e-5).count();
    assert!(pairs >= 1, "{:?}", path.points());
}

/// Two rooms with a wide corridor between them (three rows): the corridor
/// touches both rooms and each of its two crossings has an axis.
const WIDE_CORRIDOR: &str = "\n*************\n*.....*.....*\n*.....*.....*\n*...........*\n*...........*\n*...........*\n*.....*.....*\n*.....*.....*\n*************\n";

#[test]
fn both_crossings_of_a_corridor_between_two_rooms_have_their_own_axis() {
    let g = grid(WIDE_CORRIDOR);
    let nav = NavGraph::from_grid(&g, 1.0);
    let unoriented = nav.nodes().iter().filter(|n| n.orientation == Orientation::None).count();
    assert_eq!(unoriented, 0, "{:?}", nav.nodes().iter().map(|n| (n.pos, n.orientation)).collect::<Vec<_>>());
    // The crossings are the vertical walls' gaps: crossed along x.
    assert!(nav.nodes().iter().all(|n| n.orientation == Orientation::Horizontal || n.orientation == Orientation::Vertical));
}

/// A pillar in an open room: two ways round it.
const PILLAR: &str = "\n*********\n*.......*\n*.......*\n*...*...*\n*.......*\n*.......*\n*********\n";

#[test]
fn weights_make_a_way_dear() {
    let g = grid(PILLAR);
    let mut nav = NavGraph::from_grid(&g, 1.0);
    let (a, b) = (at(1.0, 3.0), at(7.0, 3.0));
    let side = |p: &NavPath| p.points().iter().map(|p| -p.y).sum::<f32>() / p.points().len() as f32;
    let base = nav.get_path(a, b);
    if let Some(base) = base {
        // Make the whole upper half dear: it goes below.
        nav.set_weight(50.0, Vec2::new(2.0, -3.0), Vec2::new(6.0, 0.0));
        let dear = nav.get_path(a, b).expect("a path");
        assert!(side(&dear) >= side(&base), "{} then {}", side(&base), side(&dear));
        // `SetWeight` to the weight it has does nothing; back to 1 restores.
        nav.set_weight(1.0, Vec2::new(2.0, -3.0), Vec2::new(6.0, 0.0));
        let again = nav.get_path(a, b).unwrap();
        assert_eq!(again.points(), base.points());
    }
}

/// Two rooms one above the other: a gap one cell wide straight between
/// them, and a way three cells wide at the right end.
///
/// ```text
/// ***************
/// *.............*
/// *.............*
/// *.............*
/// ******.****...*
/// *.............*
/// *.............*
/// *.............*
/// ***************
/// ```
const GAP_AND_WAY_ROUND: &str =
    "\n***************\n*.............*\n*.............*\n*.............*\n******.****...*\n*.............*\n*.............*\n*.............*\n***************\n";

/// The same rooms with only the gap.
const ONLY_A_GAP: &str =
    "\n***************\n*.............*\n*.............*\n*.............*\n******.********\n*.............*\n*.............*\n*.............*\n***************\n";

/// The farthest right a path goes, map cells.
fn right_most(p: &NavPath) -> f32 {
    p.points().iter().map(|p| p.x).fold(f32::MIN, f32::max)
}

#[test]
fn openings_are_as_wide_as_the_free_span() {
    let g = grid(GAP_AND_WAY_ROUND);
    let nav = NavGraph::from_grid(&g, 1.0);
    // The gap's node is one cell wide; the way round is three.
    let near = |p: Vec2| nav.nodes().iter().filter(|n| n.pos.distance(p) < 1.0).map(|n| n.opening).fold(f32::INFINITY, f32::min);
    assert_eq!(near(at(6.0, 4.0)), 1.0);
    assert_eq!(near(at(12.0, 4.0)), 3.0);
}

#[test]
fn a_car_too_wide_for_a_gap_goes_round_it() {
    let g = grid(GAP_AND_WAY_ROUND);
    let nav = NavGraph::from_grid(&g, 1.0);
    let (a, b) = (at(6.0, 2.0), at(6.0, 6.0));
    // As in C#: straight through the gap.
    let through = nav.get_path(a, b).expect("a path");
    assert!(right_most(&through) < 8.0, "{:?}", through.points());
    assert_eq!(nav.get_path_for(a, b, 1.0).unwrap().points(), through.points(), "a gap as wide as the car's room is wide enough");
    // A car that needs two cells takes the way round.
    let round = nav.get_path_for(a, b, 2.0).expect("a path");
    assert!(right_most(&round) > 10.0, "{:?}", round.points());
}

#[test]
fn a_narrow_gap_is_still_taken_when_it_is_the_only_way() {
    let g = grid(ONLY_A_GAP);
    let nav = NavGraph::from_grid(&g, 1.0);
    let (a, b) = (at(6.0, 2.0), at(6.0, 6.0));
    let path = nav.get_path_for(a, b, 2.0).expect("a path through the gap");
    assert_eq!(path.points(), nav.get_path(a, b).unwrap().points());
}

/// An open room, 13 by 7 cells inside.
const OPEN_ROOM: &str =
    "\n***************\n*.............*\n*.............*\n*.............*\n*.............*\n*.............*\n*.............*\n*.............*\n***************\n";

/// How near the path's legs come to `p`.
fn nearest_pass(path: &NavPath, p: Vec2) -> f32 {
    path.points()
        .windows(2)
        .map(|w| {
            let (a, b) = (w[0], w[1]);
            let ab = b - a;
            let t = if ab.length_squared() == 0.0 { 0.0 } else { ((p - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0) };
            p.distance(a + ab * t)
        })
        .fold(f32::INFINITY, f32::min)
}

#[test]
fn a_path_goes_round_a_bomb_in_the_way() {
    let g = grid(OPEN_ROOM);
    let mut nav = NavGraph::from_grid(&g, 1.0);
    let (a, b, bomb) = (at(2.0, 4.0), at(12.0, 4.0), at(7.0, 4.0));
    assert!(nearest_pass(&nav.get_path_for(a, b, 1.5).unwrap(), bomb) < 0.1, "straight over it with no hazards");
    nav.set_hazards(vec![Hazard { at: bomb, radius: 0.4 }]);
    let path = nav.get_path_for(a, b, 1.5).expect("a path");
    assert_eq!(path.gates_left(), 2, "the way round is gates");
    // The car's side keeps clear of the bomb.
    assert!(nearest_pass(&path, bomb) > 0.4 + 0.75, "{:?}", path.points());
    assert_eq!(path.points()[0], a);
    assert_eq!(*path.points().last().unwrap(), b);
    for p in path.points() {
        assert!(free(&g, *p), "{p:?} is in a wall");
    }
}

#[test]
fn bombs_close_together_are_gone_round_as_one() {
    let g = grid(OPEN_ROOM);
    let mut nav = NavGraph::from_grid(&g, 1.0);
    let (a, b) = (at(1.0, 4.0), at(13.0, 4.0));
    // Two bombs a cell apart across the way, as on DeadCity.
    let bombs = [at(6.5, 4.0), at(7.5, 4.5)];
    nav.set_hazards(bombs.iter().map(|&at| Hazard { at, radius: 0.4 }).collect());
    let path = nav.get_path_for(a, b, 1.5).expect("a path");
    for bomb in bombs {
        assert!(nearest_pass(&path, bomb) > 0.4 + 0.75, "{bomb:?}: {:?}", path.points());
    }
}

#[test]
fn a_bomb_at_the_end_is_still_driven_to() {
    let g = grid(OPEN_ROOM);
    let mut nav = NavGraph::from_grid(&g, 1.0);
    let (a, b) = (at(2.0, 4.0), at(12.0, 4.0));
    nav.set_hazards(vec![Hazard { at: b, radius: 0.4 }]);
    let path = nav.get_path_for(a, b, 1.5).expect("a path");
    assert_eq!(path.points(), &[a, b]);
}

#[test]
fn a_way_with_a_bomb_is_dear() {
    let g = grid(GAP_AND_WAY_ROUND);
    let mut nav = NavGraph::from_grid(&g, 1.0);
    let (a, b) = (at(6.0, 2.0), at(6.0, 6.0));
    // Room for the gap, but a bomb sits in it: the way round.
    nav.set_hazards(vec![Hazard { at: at(6.0, 4.0), radius: 0.4 }]);
    let path = nav.get_path_for(a, b, 1.0).expect("a path");
    assert!(right_most(&path) > 10.0, "{:?}", path.points());
}

/// Two rooms with an alcove each and nothing between them.
const ALCOVES: &str = "\n***********\n*....*....*\n*....*....*\n*....*....*\n**.*****.**\n**.*****.**\n***********\n";

#[test]
fn linked_points_can_be_blocked_and_the_path_says_so() {
    let g = grid(ALCOVES);
    let mut nav = NavGraph::from_grid(&g, 1.0);
    let (a, b) = (at(1.0, 1.0), at(8.0, 3.0));
    assert!(nav.get_path(a, b).is_none(), "no way between the rooms");
    // A door in the wall between them.
    let (door_a, door_b) = (at(4.0, 2.0), at(6.0, 2.0));
    let links = nav.link_points(door_a, door_b, false, Some(Blocker(7)));
    assert_eq!(links.len(), 2, "both ways");
    for l in &links {
        nav.set_link(*l, 1.0, false);
    }
    let open = nav.get_path(a, b).expect("through the open door");
    assert!(open.points().contains(&door_a) && open.points().contains(&door_b), "{:?}", open.points());
    assert!(open.blockers().is_empty());
    // Closed, the search still takes it (it is the only way), and the path
    // lists what blocks it, once for the one link it takes.
    for l in &links {
        nav.set_link(*l, 32.0, true);
    }
    let closed = nav.get_path(a, b).expect("the search ignores a closed door");
    assert_eq!(closed.blockers(), &[Some(Blocker(7))]);
    // Opened again by what blocks them, as a door does.
    nav.set_links_of(Blocker(7), 1.0, false);
    assert!(nav.get_path(a, b).expect("open again").blockers().is_empty());
    // One way: only one link.
    assert_eq!(nav.link_points(at(1.0, 1.0), at(8.0, 3.0), true, None).len(), 1);
}

#[test]
fn a_door_between_rooms_with_no_nodes_leads_through() {
    // Neither room has a node of its own; the door's ends become theirs.
    // C# only linked them to the rooms' nodes, so no way went through.
    let g = grid("\n*********\n*...*...*\n*...*...*\n*********\n");
    let mut nav = NavGraph::from_grid(&g, 1.0);
    let (a, b) = (at(1.0, 1.0), at(6.0, 1.0));
    assert!(nav.get_path(a, b).is_none());
    nav.link_points(at(3.0, 1.0), at(5.0, 1.0), false, None);
    assert!(nav.get_path(a, b).is_some());
    assert!(nav.get_path(b, a).is_some());
}

#[test]
fn get_nodes_is_a_square_around_the_point() {
    let g = grid(TWO_ROOMS);
    let nav = NavGraph::from_grid(&g, 1.0);
    let near: Vec<_> = nav.get_nodes(at(5.0, 3.0), 1.2).collect();
    assert!(!near.is_empty());
    assert!(near.iter().all(|n| (n.pos.x - 5.5).abs() < 1.2 && (n.pos.y + 3.5).abs() < 1.2));
    assert_eq!(nav.get_nodes(at(5.0, 3.0), 0.0).count(), 0);
}

#[test]
fn every_singleplayer_map_builds_and_connects_its_floor() {
    let maps = common::assets_root().join("Maps/Singleplayer");
    let mut built = 0;
    for entry in std::fs::read_dir(maps).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_stem().unwrap().to_string_lossy().to_string();
        if path.extension().is_none_or(|e| e != "xml") {
            continue;
        }
        let (map, g) = common::load_map(&name);
        let cell = map.scale / 32.0;
        let nav = NavGraph::from_grid(&g, cell);
        built += 1;
        // Wherever a path is found it starts and ends where asked and crosses no wall.
        let floor: Vec<Vec2> = (0..g.height as i32)
            .step_by(7)
            .flat_map(|y| (0..g.width as i32).step_by(7).map(move |x| (x, y)))
            .filter(|&(x, y)| g.is_floor(x, y) && g.cell(x, y).is_some_and(|c| c.color.a != 0) && !g.is_wall(x, y))
            .map(|(x, y)| Vec2::new((x as f32 + 0.5) * cell, -(y as f32 + 0.5) * cell))
            .collect();
        for pair in floor.windows(2).take(40) {
            if let Some(path) = nav.get_path(pair[0], pair[1]) {
                assert_eq!(path.points()[0], pair[0], "{name}");
                assert_eq!(*path.points().last().unwrap(), pair[1], "{name}");
                assert!(path.full_length() + 1e-3 >= pair[0].distance(pair[1]), "{name}");
            }
        }
    }
    assert!(built > 20);
}

#[test]
fn a_car_heading_for_a_bomb_steers_off_it_and_slows() {
    use tilerider::map::nav::steer_off;
    let bomb = [Hazard { at: Vec2::new(3.0, 0.2), radius: 0.4 }];
    // Driving right at 8 units/s, the path straight on: pushed down, away
    // from the bomb just above its line, and slower.
    let stick = steer_off(Vec2::X, Vec2::ZERO, Vec2::new(8.0, 0.0), &bomb, 1.5);
    assert!(stick.y < -0.3, "{stick:?}");
    assert!(stick.x < 0.9, "{stick:?}");
    // A bomb behind, or far to the side, changes nothing.
    for at in [Vec2::new(-3.0, 0.0), Vec2::new(3.0, 4.0)] {
        let stick = steer_off(Vec2::X, Vec2::ZERO, Vec2::new(8.0, 0.0), &[Hazard { at, radius: 0.4 }], 1.5);
        assert_eq!(stick, Vec2::X);
    }
}

// ---- NavPath -------------------------------------------------------------

#[test]
fn the_carrot_waits_at_a_gate_until_the_car_comes_near() {
    let mut path = NavPath::new(vec![Vec2::ZERO, Vec2::new(10.0, 0.0), Vec2::new(20.0, 0.0)], false).with_gates(&[1]);
    // A car far behind with a long reach: the carrot stops at the gate.
    for _ in 0..10 {
        path.update(Vec2::ZERO, 5.0, 1.0, 30.0);
    }
    assert_eq!(path.current_position(), Vec2::new(10.0, 0.0));
    assert_eq!(path.gates_left(), 1);
    // Near the gate it opens and the carrot goes on.
    path.update(Vec2::new(9.5, 0.0), 5.0, 1.0, 30.0);
    path.update(Vec2::new(9.5, 0.0), 5.0, 1.0, 30.0);
    assert_eq!(path.gates_left(), 0);
    assert!(path.current_position().x > 10.0);
}

fn square(closed: bool) -> NavPath {
    NavPath::new(vec![Vec2::ZERO, Vec2::new(10.0, 0.0), Vec2::new(10.0, 10.0), Vec2::new(0.0, 10.0)], closed)
}

#[test]
fn a_path_knows_its_length_and_start() {
    let p = square(false);
    assert_eq!(p.full_length(), 30.0);
    assert!(p.is_start() && !p.is_end());
    assert_eq!(p.current_position(), Vec2::ZERO);
    assert_eq!(p.last_position(), Vec2::new(0.0, 10.0));
    // A path with no length has already ended.
    assert!(NavPath::new(vec![Vec2::ONE, Vec2::ONE], false).is_end());
    assert!(NavPath::new(vec![], false).is_end());
}

#[test]
fn the_carrot_runs_along_the_path_and_stops_at_its_end() {
    let mut p = square(false);
    assert!(p.update_position(5.0));
    assert_eq!(p.current_position(), Vec2::new(5.0, 0.0));
    assert!(p.update_position(10.0));
    assert!((p.current_position() - Vec2::new(10.0, 5.0)).length() < 1e-5);
    assert_eq!(p.length(), 15.0);
    // Past the end: it stops on the last point and no longer moves on.
    assert!(!p.update_position(100.0));
    assert!(p.is_end());
    assert_eq!(p.current_position(), Vec2::new(0.0, 10.0));
    assert!(!p.update_position(1.0));
    // Backwards frees it.
    assert!(p.update_position(-2.0));
    assert!(!p.is_end());
}

#[test]
fn stepping_back_over_a_corner_keeps_the_carrot_on_the_path_where_the_distance_says() {
    let mut p = square(false);
    p.update_position(15.0);
    assert!((p.current_position() - Vec2::new(10.0, 5.0)).length() < 1e-5);
    // Back into the first side: 8 on from the start, not on its end.
    p.update_position(-8.0);
    assert!((p.current_position() - Vec2::new(7.0, 0.0)).length() < 1e-5, "{:?}", p.current_position());
    assert!((p.distance() - 7.0).abs() < 1e-5);
    // Forward again goes on from there.
    p.update_position(5.0);
    assert!((p.current_position() - Vec2::new(10.0, 2.0)).length() < 1e-5, "{:?}", p.current_position());
    // Back past the start stops at it.
    p.update_position(-50.0);
    assert!(p.is_start());
    assert_eq!(p.current_position(), Vec2::ZERO);
    p.update_position(3.0);
    assert!((p.current_position() - Vec2::new(3.0, 0.0)).length() < 1e-5);
    // The same over each corner of a closed one.
    let mut c = square(true);
    c.update_position(25.0);
    c.update_position(-15.0);
    assert!((c.current_position() - Vec2::new(10.0, 0.0)).length() < 1e-5, "{:?}", c.current_position());
}

#[test]
fn a_carrot_that_goes_on_too_far_is_pulled_back_in_the_same_update() {
    let mut p = NavPath::new(vec![Vec2::ZERO, Vec2::new(100.0, 0.0)], false);
    p.update_position(3.9);
    // The car is 3.9 behind, within the 4: the carrot goes on by 1, which is
    // too far ahead, so it comes back at once.
    p.update(Vec2::ZERO, 1.0, 2.0, 4.0);
    let gap = p.current_position().distance(Vec2::ZERO);
    assert!(gap <= 4.0, "{gap}");
    assert!(gap > 3.0, "and not much further: {gap}");
}

#[test]
fn a_closed_path_goes_round_for_ever() {
    let mut p = square(true);
    for _ in 0..100 {
        p.update_position(1.0);
    }
    assert!(!p.is_end());
    // The closing leg is the fourth side: 30 + 10 = 40 round, 100 = 20 into the third lap.
    let c = p.current_position();
    assert!((c - Vec2::new(10.0, 10.0)).length() < 1e-3, "{c:?}");
}

#[test]
fn update_keeps_the_carrot_ahead_of_the_car_and_follows_it_back() {
    let mut p = NavPath::new(vec![Vec2::ZERO, Vec2::new(100.0, 0.0)], false);
    // A car at the start: the carrot first runs out to min_distance.
    p.update(Vec2::ZERO, 0.0, 2.0, 4.0);
    let d = p.current_position().distance(Vec2::ZERO);
    assert!((2.0..=4.0).contains(&d), "{d}");
    // A car between the two distances: the carrot goes on by the car's speed.
    let before = p.current_position().x;
    p.update(Vec2::new(before - 3.0, 0.0), 0.1, 2.0, 4.0);
    assert!((p.current_position().x - before - 0.1).abs() < 1e-4);
    // A car left far behind drags the carrot back to within max_distance.
    let mut q = NavPath::new(vec![Vec2::ZERO, Vec2::new(100.0, 0.0)], false);
    q.update_position(50.0);
    for _ in 0..200 {
        q.update(Vec2::new(10.0, 0.0), 0.0, 2.0, 4.0);
    }
    let gap = q.current_position().distance(Vec2::new(10.0, 0.0));
    assert!(gap <= 4.0 + 0.5, "{gap}");
}

#[test]
fn add_point_extends_the_path_unless_it_is_hardly_a_move() {
    let mut p = NavPath::new(vec![Vec2::ZERO, Vec2::new(10.0, 0.0)], false);
    p.update_position(100.0);
    assert!(p.is_end());
    p.add_point(Vec2::new(10.5, 0.0));
    assert_eq!(p.points().len(), 2, "within a unit: ignored");
    assert!(p.is_end());
    p.add_point(Vec2::new(20.0, 0.0));
    assert_eq!(p.points().len(), 3);
    assert!(!p.is_end(), "a longer path is not at its end");
    assert_eq!(p.full_length(), 20.0);
    // An empty path takes any point as its start.
    let mut e = NavPath::new(vec![], false);
    e.add_point(Vec2::new(3.0, 4.0));
    assert_eq!(e.current_position(), Vec2::new(3.0, 4.0));
}

#[test]
fn smoothing_pulls_inner_points_to_the_curve() {
    let line = [Vec2::ZERO, Vec2::new(1.0, 0.0), Vec2::new(2.0, 0.0)];
    // The point `i` becomes the middle of the curve between `i - 1` and `i`.
    assert_eq!(NavPath::smooth(&line), vec![Vec2::ZERO, Vec2::new(0.5, 0.0), Vec2::new(2.0, 0.0)]);
    let corner = NavPath::smooth(&[Vec2::ZERO, Vec2::new(2.0, 0.0), Vec2::new(2.0, 2.0)]);
    assert_eq!(corner.len(), 3);
    assert!(corner[1].x < 2.0 && corner[1].y.abs() < 1.0, "{:?}", corner[1]);
    assert_eq!(NavPath::smooth(&[Vec2::ZERO, Vec2::ONE]).len(), 2);
}

#[test]
fn a_segment_crosses_a_box_it_passes_through_and_not_one_beside_it() {
    let (min, max) = (Vec2::new(4.0, -1.0), Vec2::new(5.0, 1.0));
    assert!(segment_crosses_box(Vec2::ZERO, Vec2::new(10.0, 0.0), min, max), "straight through");
    assert!(segment_crosses_box(Vec2::new(0.0, -3.0), Vec2::new(10.0, 3.0), min, max), "slanting through");
    assert!(segment_crosses_box(Vec2::new(4.5, 0.0), Vec2::new(4.5, 0.5), min, max), "inside");
    assert!(!segment_crosses_box(Vec2::ZERO, Vec2::new(3.0, 0.0), min, max), "stops short");
    assert!(!segment_crosses_box(Vec2::new(0.0, 2.0), Vec2::new(10.0, 2.0), min, max), "passes beside");
    assert!(!segment_crosses_box(Vec2::new(0.0, -5.0), Vec2::new(10.0, -0.5), min, max), "passes below it at a slant");
}

/// A ring: a short way along the top (y 1) and a long one round the bottom
/// (y 6) between the left and right sides.
const RING: &str = "\n***********\n*.........*\n*.*******.*\n*.*******.*\n*.*******.*\n*.*******.*\n*.........*\n***********\n";

/// A boost pad on the cell at `x, y` throwing along `dir`.
fn pad(x: f32, y: f32, dir: Vec2) -> Push {
    let c = at(x, y);
    Push { min: c - Vec2::splat(0.5), max: c + Vec2::splat(0.5), dir }
}

fn over_the_top(path: &NavPath) -> bool {
    path.points().iter().any(|p| p.y > -2.0)
}

#[test]
fn a_way_against_a_boost_pad_is_left_for_the_way_round() {
    let g = grid(RING);
    let mut nav = NavGraph::from_grid(&g, 1.0);
    let (left, right) = (at(1.0, 2.0), at(9.0, 2.0));
    assert!(over_the_top(&nav.get_path_for(left, right, 1.0).unwrap()), "the short way with no pad");
    // A pad on the top throwing to the left: going right over it is against.
    nav.set_pushes(vec![pad(5.0, 1.0, Vec2::NEG_X)]);
    let round = nav.get_path_for(left, right, 1.0).expect("a path");
    assert!(!over_the_top(&round), "round the bottom: {:?}", round.points());
    // Going left it throws the car the way it goes: the short way.
    assert!(over_the_top(&nav.get_path_for(right, left, 1.0).unwrap()));
    // A pad across the way (throwing up or down) is no reason to go round.
    nav.set_pushes(vec![pad(5.0, 1.0, Vec2::Y)]);
    assert!(over_the_top(&nav.get_path_for(left, right, 1.0).unwrap()));
}

#[test]
fn a_way_against_a_boost_pad_is_still_taken_when_it_is_the_only_way() {
    let g = grid(TWO_ROOMS);
    let mut nav = NavGraph::from_grid(&g, 1.0);
    let (a, b) = (at(2.0, 1.0), at(8.0, 1.0));
    let free_way = nav.get_path_for(a, b, 1.0).unwrap();
    nav.set_pushes(vec![pad(5.0, 3.0, Vec2::NEG_X)]);
    assert_eq!(nav.get_path_for(a, b, 1.0).unwrap().points(), free_way.points());
}

#[test]
fn a_push_is_against_a_leg_that_crosses_it_the_other_way() {
    let p = pad(5.0, 1.0, Vec2::NEG_X);
    let (west, east) = (at(2.0, 1.0), at(8.0, 1.0));
    assert!(p.against(west, east, 1.0));
    assert!(!p.against(east, west, 1.0), "along it");
    assert!(!p.against(at(5.0, -2.0), at(5.0, 4.0), 1.0), "across it");
    assert!(!p.against(at(2.0, 4.0), at(8.0, 4.0), 1.0), "beside it");
    assert!(p.against(at(2.0, 2.0), at(8.0, 2.0), 1.5), "a car's side touches it from the next row");
}

/// A corridor whose west end (`,`) the map's picture leaves out of
/// navigation (alpha 0), as Middleware's start bay.
fn grid_with_bay(rows: &str) -> MapGrid {
    let xml = format!(
        r#"<XnaContent><Asset Type="GameLibrary.MapData"><Name>T</Name><Scale>32</Scale>
        <ImageWallTreshold>96</ImageWallTreshold>
        <CharMapDictionary>*:#FFFF0000;.:#100000A0;,:#00FFFFFF</CharMapDictionary><CharMap>{rows}</CharMap></Asset></XnaContent>"#
    );
    MapGrid::build(&MapData::parse(&xml).unwrap(), None)
}

const BAY: &str = "\n************\n*,,........*\n*,,........*\n************\n";

#[test]
fn a_point_on_floor_left_out_of_navigation_takes_the_nearest_area() {
    let g = grid_with_bay(BAY);
    assert!(free(&g, at(1.0, 1.0)), "the bay is floor");
    let nav = NavGraph::from_grid(&g, 1.0);
    let (bay, far) = (at(1.0, 1.0), at(9.0, 2.0));
    assert!(nav.get_nearest(bay).is_some(), "the corridor's area");
    let path = nav.get_path_for(bay, far, 1.0).expect("a way out of the bay");
    assert_eq!(path.points()[0], bay);
    assert!(nav.get_path_for(far, bay, 1.0).is_some(), "and into it");
    // A wall is no floor: no area from inside one.
    assert!(nav.get_nearest(at(0.0, 1.0)).is_none());
}

/// Two rooms joined by floor the picture leaves out of navigation.
const HIDDEN_CORRIDOR: &str = "\n**************\n*...,,,,,,...*\n*...,,,,,,...*\n**************\n";

#[test]
fn only_the_players_graph_crosses_floor_left_out_of_navigation() {
    let g = grid_with_bay(HIDDEN_CORRIDOR);
    let (west, east) = (at(1.0, 1.0), at(12.0, 2.0));
    assert!(NavGraph::from_grid(&g, 1.0).get_path(west, east).is_none(), "the AI's has no way");
    let path = NavGraph::from_grid_all_floor(&g, 1.0).get_path(west, east).expect("the player's has");
    assert!(path.points().iter().all(|&p| free(&g, p)), "{:?}", path.points());
}

#[test]
fn a_leg_over_a_pad_the_wrong_way_goes_round_it_within_one_area() {
    let g = grid(OPEN_ROOM);
    let mut nav = NavGraph::from_grid(&g, 1.0);
    let (west, east) = (at(2.0, 4.0), at(12.0, 4.0));
    let p = pad(7.0, 4.0, Vec2::NEG_X);
    nav.set_pushes(vec![p]);
    let path = nav.get_path_for(west, east, 1.0).expect("a path");
    assert!(path.gates_left() >= 2, "a way round: {:?}", path.points());
    assert!(nearest_pass(&path, p.center()) >= p.clearance(1.0) * 0.99, "{:?}", path.points());
    for q in path.points() {
        assert!(free(&g, *q), "{q:?} is in a wall");
    }
    // Going west the pad throws the car its own way: straight over it.
    let back = nav.get_path_for(east, west, 1.0).unwrap();
    assert_eq!(back.points(), [east, west]);
}

#[test]
fn area_weights_steer_only_the_ais_graph() {
    use tilerider::ai::Navigation;
    let g = grid(PILLAR);
    let nav = Navigation::with_player(NavGraph::from_grid(&g, 1.0), NavGraph::from_grid_all_floor(&g, 1.0));
    let weights = |n: &Navigation| n.read(|g| g.nodes().iter().map(|n| n.weight).fold(1.0f32, f32::max));
    nav.write_ai(|g| g.set_weight(5.0, Vec2::new(0.0, -7.0), Vec2::new(9.0, 0.0)));
    assert_eq!(weights(&nav), 5.0, "the AI's graph is weighted");
    assert_eq!(weights(&nav.for_player()), 1.0, "the player's is not");
}
