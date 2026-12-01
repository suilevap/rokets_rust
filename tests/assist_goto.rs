//! The Smart scheme's driving hand: a double tap on bare ground is `GoTo`,
//! an order of the player's (`OrderKind::Move`, `Player`, `Replace`) that the
//! player's brain carries out along a path from the navigation, stopping
//! there; any manual drive input, a refusal, a stuck car, the time-out and the
//! car's death end it (`docs/plans/AI_COMPOSITION.md`, step 5).
//!
//! The app is the real chain: `sync_assist` gives the car its brain and tree,
//! the assist's commands give the order, and `apply_orders`, the gather, the
//! `player_ai` tree, `carry_out_player` and `finish_orders` carry it out over
//! a car that moves as its stick says; only the devices (what a hand pushes)
//! are the test's.

use std::sync::Arc;
use std::time::Duration;

use avian2d::prelude::{LinearVelocity, Physics, Position, RigidBody, Rotation};
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use flatbt_bevy::prelude::{BehaviorPlugin, BehaviorSystems};
use tilerider::actions::{ActionsPlugin, CurrentActions, Variables};
use tilerider::ai::order_queue::OrdersPlugin;
use tilerider::ai::player::{PlayerBrainPlugin, cancel_on_manual};
use tilerider::ai::trees::player_ai;
use tilerider::ai::{
    AiBlackboard, Navigation, Order, OrderEnded, OrderId, OrderKind, OrderOutcome, OrderQueue, OrderSource, OrderSystems, SharedTerrain,
    gather_blackboards, gather_things, tick_mode,
};
use tilerider::assist::goto::going_to;
use tilerider::assist::tap::{DOUBLE_TAP_RADIUS, DOUBLE_TAP_SECS, LastTap, is_double_tap};
use tilerider::assist::{Assist, AssistPlugin, AssistSystems, Commanded, PlayerCommand, Tapped};
use tilerider::car::CarRadius;
use tilerider::car::control::{AutoAimVisible, Team};
use tilerider::content::actions::defs::OrderType;
use tilerider::content::map::MapData;
use tilerider::controls::{LocalPlayer, NoInput, PlayerIntent};
use tilerider::explosion::Health;
use tilerider::game::LoadedMap;
use tilerider::map::grid::MapGrid;
use tilerider::map::nav::{NavGraph, NavPath};
use tilerider::map::terrain::Terrain;
use tilerider::ai::nodes::{Finish, Going, REPLAN_SECS, STUCK_SECS, Scene, TIMEOUT_SECS, step};
use tilerider::settings::{ControlScheme, Settings};
use tilerider::units::CellSize;
use tilerider::weapon::Weapon;
use tilerider::weapon::model::{Kind, MINIGUN};
use rand::SeedableRng;
use rand::rngs::SmallRng;

const DT: f32 = 1.0 / 60.0;
/// How fast a full stick drives the test car, units a second.
const SPEED: f32 = 6.0;

// ---- double tap (plain numbers) ----

#[test]
fn a_second_tap_near_and_soon_after_the_first_is_a_double_tap() {
    let first = Some(LastTap { ground: Vec2::new(5.0, 5.0), at: 10.0 });
    assert!(is_double_tap(first, Vec2::new(5.3, 5.2), 10.2));
    assert!(is_double_tap(first, Vec2::new(5.0, 5.0), 10.0 + DOUBLE_TAP_SECS), "the limit itself counts");
    assert!(is_double_tap(first, Vec2::new(5.0 + DOUBLE_TAP_RADIUS, 5.0), 10.1), "so does the radius");
}

#[test]
fn a_tap_that_is_late_far_or_alone_is_no_double_tap() {
    let first = Some(LastTap { ground: Vec2::new(5.0, 5.0), at: 10.0 });
    assert!(!is_double_tap(first, Vec2::new(5.0, 5.0), 10.0 + DOUBLE_TAP_SECS + 0.01), "too slow");
    assert!(!is_double_tap(first, Vec2::new(5.0 + DOUBLE_TAP_RADIUS + 0.1, 5.0), 10.1), "too far");
    assert!(!is_double_tap(first, Vec2::new(5.0, 5.0), 9.9), "not before the first");
    assert!(!is_double_tap(None, Vec2::new(5.0, 5.0), 10.1), "no first tap");
}

// ---- the drive (plain numbers) ----

fn scene(pos: Vec2) -> Scene {
    Scene { pos, velocity: Vec2::ZERO, radius: 1.0, dt: DT }
}

fn straight(from: Vec2, to: Vec2) -> Option<NavPath> {
    Some(NavPath::new(vec![from, to], false))
}

#[test]
fn a_drive_steers_at_the_point_and_stops_when_the_car_is_on_it() {
    let mut job = Going::new(Vec2::new(10.0, 0.0));
    let out = step(&mut job, &scene(Vec2::ZERO), &mut straight);
    let stick = out.stick.expect("driving");
    assert!(stick.x > 0.9 && stick.y.abs() < 0.01, "{stick:?}");
    assert_eq!(out.finished, None);
    let out = step(&mut job, &scene(Vec2::new(9.5, 0.0)), &mut straight);
    assert_eq!((out.stick, out.finished), (None, Some(Finish::Arrived)));
}

#[test]
fn a_point_under_the_car_is_arrived_at_once_with_no_planning() {
    let mut job = Going::new(Vec2::new(0.4, 0.0));
    let mut asked = 0;
    let out = step(&mut job, &scene(Vec2::ZERO), &mut |a, b| {
        asked += 1;
        straight(a, b)
    });
    assert_eq!(out.finished, Some(Finish::Arrived));
    assert_eq!(asked, 0);
}

#[test]
fn no_path_refuses_the_drive() {
    let mut job = Going::new(Vec2::new(10.0, 0.0));
    let out = step(&mut job, &scene(Vec2::ZERO), &mut |_, _| None);
    assert_eq!((out.stick, out.finished), (None, Some(Finish::NoPath)));
}

/// A car that keeps moving, so that it is never stuck.
fn moving(frame: usize) -> Scene {
    scene(Vec2::new(frame as f32 * 0.01, 0.0))
}

#[test]
fn the_path_is_made_again_from_the_car_every_few_seconds_and_a_failed_replan_keeps_the_old() {
    let mut job = Going::new(Vec2::new(1000.0, 0.0));
    let mut asked = Vec::new();
    let mut fail_from = usize::MAX;
    let mut frame = 0;
    for _ in 0..((REPLAN_SECS * 2.5 / DT) as usize) {
        let s = moving(frame);
        let out = step(&mut job, &s, &mut |a, b| {
            asked.push(a);
            if frame >= fail_from { None } else { straight(a, b) }
        });
        assert_eq!(out.finished, None);
        assert!(out.stick.is_some_and(|v| v.x > 0.9));
        frame += 1;
        if asked.len() == 2 {
            fail_from = frame;
        }
    }
    assert_eq!(asked.len(), 3, "at the start, then every {REPLAN_SECS} s: {asked:?}");
    assert!(asked[1].x > asked[0].x, "from where the car was by then");
}

#[test]
fn a_car_that_does_not_move_is_replanned_once_and_then_given_up() {
    let mut job = Going::new(Vec2::new(1000.0, 0.0));
    let mut asked = 0;
    let mut ended = None;
    let mut secs = 0.0;
    while ended.is_none() && secs < STUCK_SECS * 4.0 {
        ended = step(&mut job, &scene(Vec2::ZERO), &mut |a, b| {
            asked += 1;
            straight(a, b)
        })
        .finished;
        secs += DT;
    }
    assert_eq!(ended, Some(Finish::Stuck));
    assert!((secs - STUCK_SECS * 2.0).abs() < 0.1, "after two checks: {secs}");
    assert_eq!(asked, 2, "the first plan and the re-plan of the first check");
}

#[test]
fn a_drive_that_never_arrives_times_out() {
    let mut job = Going::new(Vec2::new(1.0e6, 0.0));
    let mut ended = None;
    let mut frame = 0;
    while ended.is_none() && frame < ((TIMEOUT_SECS + 5.0) / DT) as usize {
        ended = step(&mut job, &moving(frame), &mut straight).finished;
        frame += 1;
    }
    assert_eq!(ended, Some(Finish::TimedOut));
    assert!((frame as f32 * DT - TIMEOUT_SECS).abs() < 0.1);
}

// ---- driving in an app, on a map with a real navigation graph ----

/// Two rooms with a gap in the wall between them (row 3).
const TWO_ROOMS: &str = "\n***********\n*....*....*\n*....*....*\n*.........*\n*....*....*\n*....*....*\n***********\n";
/// The same with no gap: the right room cannot be reached.
const SEALED: &str = "\n***********\n*....*....*\n*....*....*\n*....*....*\n*....*....*\n*....*....*\n***********\n";
/// How many map cells a character of the pictures is.
const SCALE: usize = 3;

fn data(rows: &str) -> MapData {
    let mut big = String::from("\n");
    for row in rows.trim().lines() {
        let wide: String = row.chars().flat_map(|c| std::iter::repeat_n(c, SCALE)).collect();
        for _ in 0..SCALE {
            big.push_str(&wide);
            big.push('\n');
        }
    }
    let xml = format!(
        r#"<XnaContent><Asset Type="GameLibrary.MapData"><Name>T</Name><Scale>32</Scale>
        <ImageWallTreshold>96</ImageWallTreshold>
        <CharMapDictionary>*:#FFFF0000;.:#100000A0</CharMapDictionary><CharMap>{big}</CharMap></Asset></XnaContent>"#
    );
    MapData::parse(&xml).unwrap()
}

/// The middle of a picture's character, in the world (y up).
fn at(x: f32, y: f32) -> Vec2 {
    let k = SCALE as f32;
    Vec2::new((x + 0.5) * k, -(y + 0.5) * k)
}

/// The walls, for the test's car to bump into.
#[derive(Resource)]
struct Walls(MapGrid);

/// What a hand on the stick pushes this frame (nothing, unless a test says).
#[derive(Resource, Default)]
struct Pushed(Vec2);

/// Whether the devices let go of the gun every frame, as the real ones do (the
/// fire reflex's tests; the others leave the intent as they set it).
#[derive(Resource, Default)]
struct GunHands(bool);

/// How fast a full stick drives the car, units a second.
#[derive(Resource)]
struct Speed(f32);

/// Every `OrderEnded` the game wrote, kept (a message lives two frames).
#[derive(Resource, Default)]
struct Outcomes(Vec<(OrderId, OrderOutcome)>);

/// A frame as the devices leave it: the stick is what a hand pushes.
fn devices(pushed: Res<Pushed>, gun_hands: Res<GunHands>, mut cars: Query<&mut PlayerIntent>) {
    for mut intent in &mut cars {
        intent.move_dir = pushed.0;
        if gun_hands.0 {
            // No hand on the gun: the trigger, the aim and the lean are let go.
            intent.fire = false;
            intent.aim_dir = Vec2::ZERO;
            intent.look = Vec2::ZERO;
        }
    }
}

/// The car drives as its stick says, a wall stopping it along an axis.
fn physics(walls: Res<Walls>, speed: Res<Speed>, mut cars: Query<(&PlayerIntent, &mut Position, &mut LinearVelocity)>) {
    for (intent, mut at, mut velocity) in &mut cars {
        velocity.0 = intent.move_dir * speed.0;
        let step = velocity.0 * DT;
        let solid = |p: Vec2| walls.0.is_wall(p.x.floor() as i32, (-p.y).floor() as i32);
        for axis in [Vec2::X, Vec2::Y] {
            let to = at.0 + step * axis;
            if !solid(to) {
                at.0 = to;
            }
        }
    }
}

fn keep_outcomes(mut ended: MessageReader<OrderEnded>, mut kept: ResMut<Outcomes>) {
    kept.0.extend(ended.read().map(|e| (e.id, e.outcome)));
}

fn smart_settings(tap_to_go: bool) -> Settings {
    let mut s = Settings::default();
    s.control_scheme = ControlScheme::Smart;
    s.tap_to_go = tap_to_go;
    s
}

/// A Smart app on a map; `nav`: whether it has the navigation graph.
fn map_app(rows: &str, nav: bool) -> App {
    let map_data = data(rows);
    let walls = MapGrid::build(&map_data, None);
    // The map the gather looks at for sight: a bare one.
    let bare = MapData::parse(
        r#"<XnaContent><Asset Type="GameLibrary.MapData"><Name>T</Name><Scale>32</Scale>
        <CharMapDictionary>*:#FFFF0000;.:#100000A0</CharMapDictionary><CharMap>
.
</CharMap></Asset></XnaContent>"#,
    )
    .unwrap();
    let bare_grid = MapGrid::build(&bare, None);
    let light = tilerider::light::bake::LightMap::bake(&bare, &bare_grid, &tilerider::light::raster::Mask::from_alpha(1, 1, &[255; 4]), &[]);
    let actions = bare.actions.clone();
    let loaded = LoadedMap { data: bare, grid: bare_grid, light, cell: CellSize::from_map_scale(64.0), cars: default(), list: default(), sprites: default() };
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        ActionsPlugin,
        OrdersPlugin,
        AssistPlugin,
        PlayerBrainPlugin,
        BehaviorPlugin::for_tree(player_ai).in_schedule(FixedUpdate).tick_mode(tick_mode),
    ))
    .insert_resource(Time::<Fixed>::from_hz(60.0))
    .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(DT)))
    .init_resource::<Time<Physics>>()
    .init_resource::<Variables>()
    .insert_resource(CurrentActions(actions))
    .insert_resource(loaded)
    .insert_resource(smart_settings(true))
    .insert_resource(Pushed::default())
    .insert_resource(GunHands::default())
    .insert_resource(Speed(SPEED))
    .insert_resource(Outcomes::default())
    .insert_resource(SharedTerrain(Arc::new(Terrain::from_grid(&walls, 1.0))))
    .add_systems(PreUpdate, devices.before(AssistSystems))
    .add_systems(Update, physics)
    .add_systems(Last, keep_outcomes)
    .add_systems(
        FixedUpdate,
        (
            gather_blackboards.after(OrderSystems).after(cancel_on_manual).before(BehaviorSystems),
            gather_things.after(gather_blackboards).before(BehaviorSystems),
        ),
    );
    if nav {
        app.insert_resource(Navigation::new(NavGraph::from_grid(&walls, 1.0)));
    }
    app.insert_resource(Walls(walls));
    app.finish();
    app.cleanup();
    app.update();
    app
}

fn player(app: &mut App, pos: Vec2) -> Entity {
    let car = app
        .world_mut()
        .spawn((
            LocalPlayer,
            PlayerIntent::default(),
            Position(pos),
            Rotation::default(),
            LinearVelocity::default(),
            RigidBody::Dynamic,
            Team(0),
            Health::full(100),
            AutoAimVisible(true),
            CarRadius(1.0),
        ))
        .id();
    // The brain and its tree come with the assist.
    app.update();
    car
}

fn command(app: &mut App, car: Entity, command: PlayerCommand) {
    app.world_mut().resource_mut::<Messages<Commanded>>().write(Commanded { car, command });
}

fn assist(app: &App, car: Entity) -> Assist {
    app.world().get::<Assist>(car).unwrap().clone()
}

fn pos(app: &App, car: Entity) -> Vec2 {
    app.world().get::<Position>(car).unwrap().0
}

fn stick(app: &App, car: Entity) -> Vec2 {
    app.world().get::<PlayerIntent>(car).unwrap().move_dir
}

/// The orders the car holds, first to last.
fn orders(app: &App, car: Entity) -> Vec<Order> {
    app.world().get::<OrderQueue>(car).map_or(vec![], |q| q.iter().copied().collect())
}

/// The car's drive, as the ring shows it.
fn going(app: &App, car: Entity) -> Option<Vec2> {
    app.world().get::<OrderQueue>(car).and_then(going_to)
}

/// The id of the one order the car holds.
fn the_order(app: &App, car: Entity) -> OrderId {
    let held = orders(app, car);
    assert_eq!(held.len(), 1, "{held:?}");
    held[0].id
}

/// What ended since the last call.
fn outcomes(app: &mut App) -> Vec<(OrderId, OrderOutcome)> {
    std::mem::take(&mut app.world_mut().resource_mut::<Outcomes>().0)
}

/// Runs for `secs`; the car's places on the way.
fn run(app: &mut App, car: Entity, secs: f32) -> Vec<Vec2> {
    (0..(secs / DT).round() as usize)
        .map(|_| {
            app.update();
            pos(app, car)
        })
        .collect()
}

#[test]
fn the_car_drives_through_the_gap_to_a_point_in_the_other_room_and_stops() {
    let mut app = map_app(TWO_ROOMS, true);
    let car = player(&mut app, at(1.0, 1.0));
    let goal = at(8.0, 1.0);
    command(&mut app, car, PlayerCommand::GoTo(goal));
    app.update();
    let order = the_order(&app, car);
    let way = run(&mut app, car, 20.0);
    assert!(pos(&app, car).distance(goal) < 1.5, "at {:?}, goal {goal:?}", pos(&app, car));
    assert_eq!(outcomes(&mut app), [(order, OrderOutcome::Done)], "arrived: the order is done");
    assert!(going(&app, car).is_none() && orders(&app, car).is_empty(), "and gone from the queue");
    // It went through the gap (row 3 of the wall's column 5), not the wall.
    let gap = |p: &Vec2| p.x > 15.0 && p.x < 18.0 && p.y > -12.0 && p.y < -9.0;
    assert!(way.iter().any(gap), "through the gap");
    // And it let go of the stick: nothing is written once there.
    let before = pos(&app, car);
    run(&mut app, car, 1.0);
    assert!(stick(&app, car) == Vec2::ZERO);
    assert!(pos(&app, car).distance(before) < 0.01, "standing");
}

#[test]
fn a_double_tap_starts_the_car_driving_at_once() {
    let mut app = map_app(TWO_ROOMS, true);
    let car = player(&mut app, at(1.0, 1.0));
    run(&mut app, car, 1.0);
    assert_eq!(stick(&app, car), Vec2::ZERO, "standing before the tap");
    command(&mut app, car, PlayerCommand::GoTo(at(8.0, 1.0)));
    // The very frame the command is applied the order is given, the tree
    // thinks (a `Replace` forces it) and the stick is written.
    app.update();
    assert!(stick(&app, car).length() > 0.9, "{:?}", stick(&app, car));
    assert!(going(&app, car).is_some());
}

#[test]
fn the_goto_is_a_replacing_move_order_of_the_players() {
    let mut app = map_app(TWO_ROOMS, true);
    let car = player(&mut app, at(1.0, 1.0));
    command(&mut app, car, PlayerCommand::GoTo(at(8.0, 1.0)));
    app.update();
    let held = orders(&app, car);
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].kind, OrderKind::Move { to: at(8.0, 1.0) });
    assert_eq!(held[0].source, OrderSource::Player);
    assert_eq!(held[0].removal, OrderType::RemoveOnTry, "a try that fails is the end of it");
}

#[test]
fn without_a_navigation_graph_the_car_drives_straight_where_no_wall_is_in_the_way() {
    let mut app = map_app(TWO_ROOMS, false);
    let car = player(&mut app, at(1.0, 1.0));
    command(&mut app, car, PlayerCommand::GoTo(at(3.0, 4.0)));
    app.update();
    let order = the_order(&app, car);
    run(&mut app, car, 10.0);
    assert!(pos(&app, car).distance(at(3.0, 4.0)) < 1.5);
    assert_eq!(outcomes(&mut app), [(order, OrderOutcome::Done)]);
    // A wall in the line, and no graph: refused.
    command(&mut app, car, PlayerCommand::GoTo(at(8.0, 1.0)));
    app.update();
    assert!(orders(&app, car).is_empty(), "no order is left");
    // The assist notes the refusal in its next frame.
    app.update();
    let a = assist(&app, car);
    assert_eq!(a.refused.map(|r| r.0), Some(at(8.0, 1.0)));
    let ended = outcomes(&mut app);
    assert_eq!(ended.len(), 1);
    assert_eq!(ended[0].1, OrderOutcome::Failed);
}

#[test]
fn a_point_that_cannot_be_reached_is_refused_with_a_marker_that_fades() {
    let mut app = map_app(SEALED, true);
    let car = player(&mut app, at(1.0, 1.0));
    let start = pos(&app, car);
    command(&mut app, car, PlayerCommand::GoTo(at(8.0, 1.0)));
    run(&mut app, car, 0.2);
    let a = assist(&app, car);
    assert!(going(&app, car).is_none() && orders(&app, car).is_empty(), "no order is left");
    let ended = outcomes(&mut app);
    assert_eq!(ended.len(), 1, "told once");
    assert_eq!(ended[0].1, OrderOutcome::Failed, "refused: a failed try");
    assert_eq!(a.refused.map(|r| r.0), Some(at(8.0, 1.0)), "the point is marked");
    assert_eq!(stick(&app, car), Vec2::ZERO);
    assert!(pos(&app, car).distance(start) < 0.01, "the car did not move");
    run(&mut app, car, 1.0);
    assert!(assist(&app, car).refused.is_none(), "the marker is gone");
}

#[test]
fn a_manual_stick_cancels_the_drive_and_the_car_is_the_players_again() {
    let mut app = map_app(TWO_ROOMS, true);
    let car = player(&mut app, at(1.0, 1.0));
    command(&mut app, car, PlayerCommand::GoTo(at(8.0, 1.0)));
    app.update();
    let order = the_order(&app, car);
    run(&mut app, car, 1.0);
    assert!(going(&app, car).is_some(), "driving by itself");
    assert!(stick(&app, car) != Vec2::ZERO);
    // A finger, a key or a stick pushes: up.
    app.world_mut().resource_mut::<Pushed>().0 = Vec2::new(0.0, -0.5);
    app.update();
    assert!(going(&app, car).is_none(), "cancelled by the very frame");
    assert_eq!(outcomes(&mut app), [(order, OrderOutcome::Cancelled)]);
    assert_eq!(stick(&app, car), Vec2::new(0.0, -0.5), "the hand's stick, untouched");
    // Let go of it: the car stays where the player left it.
    app.world_mut().resource_mut::<Pushed>().0 = Vec2::ZERO;
    app.update();
    let before = pos(&app, car);
    run(&mut app, car, 1.0);
    assert_eq!(stick(&app, car), Vec2::ZERO);
    assert!(pos(&app, car).distance(before) < 0.01);
    assert!(outcomes(&mut app).is_empty(), "nothing more ended");
}

#[test]
fn a_new_goto_supersedes_the_old_and_cancel_goto_gives_it_up() {
    let mut app = map_app(TWO_ROOMS, true);
    let car = player(&mut app, at(1.0, 1.0));
    command(&mut app, car, PlayerCommand::GoTo(at(8.0, 1.0)));
    app.update();
    let first = the_order(&app, car);
    command(&mut app, car, PlayerCommand::GoTo(at(1.0, 4.0)));
    app.update();
    assert_eq!(going(&app, car), Some(at(1.0, 4.0)));
    assert_eq!(outcomes(&mut app), [(first, OrderOutcome::Superseded)]);
    let second = the_order(&app, car);
    assert_ne!(first, second);
    assert!(stick(&app, car) != Vec2::ZERO, "and the car drives to the new point");
    command(&mut app, car, PlayerCommand::CancelGoTo);
    app.update();
    assert!(going(&app, car).is_none());
    assert_eq!(outcomes(&mut app), [(second, OrderOutcome::Cancelled)]);
    assert_eq!(stick(&app, car), Vec2::ZERO);
    // And it stays so: the stick is not held on from before.
    let before = pos(&app, car);
    run(&mut app, car, 1.0);
    assert!(pos(&app, car).distance(before) < 0.01);
}

#[test]
fn a_drive_that_takes_too_long_times_out() {
    let mut app = map_app(TWO_ROOMS, true);
    app.insert_resource(Speed(0.5));
    let car = player(&mut app, at(1.0, 1.0));
    command(&mut app, car, PlayerCommand::GoTo(at(8.0, 1.0)));
    app.update();
    let order = the_order(&app, car);
    run(&mut app, car, TIMEOUT_SECS - 1.0);
    assert!(outcomes(&mut app).is_empty(), "still driving");
    assert!(going(&app, car).is_some());
    run(&mut app, car, 2.5);
    assert_eq!(outcomes(&mut app), [(order, OrderOutcome::TimedOut)]);
    assert!(going(&app, car).is_none());
    assert!(assist(&app, car).refused.is_none(), "a time-out is no refusal");
    assert_eq!(stick(&app, car), Vec2::ZERO, "the stick is let go");
}

#[test]
fn a_car_that_cannot_get_anywhere_gives_up_failed() {
    let mut app = map_app(TWO_ROOMS, true);
    let car = player(&mut app, at(1.0, 1.0));
    // The car does not move whatever the stick says.
    app.insert_resource(Speed(0.0));
    command(&mut app, car, PlayerCommand::GoTo(at(8.0, 1.0)));
    app.update();
    let order = the_order(&app, car);
    run(&mut app, car, STUCK_SECS * 2.0 + 0.5);
    assert_eq!(outcomes(&mut app), [(order, OrderOutcome::Failed)]);
    assert!(assist(&app, car).refused.is_none(), "stuck is no refusal");
}

#[test]
fn a_dead_car_or_one_nobody_drives_takes_no_drive() {
    let mut app = map_app(TWO_ROOMS, true);
    let dead = player(&mut app, at(1.0, 1.0));
    app.world_mut().get_mut::<Health>(dead).unwrap().hp = 0;
    command(&mut app, dead, PlayerCommand::GoTo(at(8.0, 1.0)));
    app.update();
    assert!(orders(&app, dead).is_empty(), "a dead car is not sent");
    app.world_mut().entity_mut(dead).despawn();
    let off = player(&mut app, at(1.0, 1.0));
    command(&mut app, off, PlayerCommand::GoTo(at(8.0, 1.0)));
    app.update();
    let order = the_order(&app, off);
    app.world_mut().entity_mut(off).insert(NoInput);
    app.update();
    assert!(going(&app, off).is_none(), "nobody drives it");
    assert_eq!(outcomes(&mut app), [(order, OrderOutcome::Cancelled)]);
    assert_eq!(stick(&app, off), Vec2::ZERO);
    // A car that dies on the way drops it too.
    let mortal = player(&mut app, at(1.0, 4.0));
    command(&mut app, mortal, PlayerCommand::GoTo(at(8.0, 1.0)));
    app.update();
    let order = the_order(&app, mortal);
    app.world_mut().get_mut::<Health>(mortal).unwrap().hp = 0;
    app.update();
    assert_eq!(outcomes(&mut app), [(order, OrderOutcome::Cancelled)]);
    assert_eq!(stick(&app, mortal), Vec2::ZERO);
}

#[test]
fn the_stick_the_brain_drives_with_stays_in_frames_with_no_fixed_step() {
    let mut app = map_app(TWO_ROOMS, true);
    // Two frames to a fixed step: the devices zero the stick in between.
    app.insert_resource(Time::<Fixed>::from_hz(30.0));
    let car = player(&mut app, at(1.0, 1.0));
    command(&mut app, car, PlayerCommand::GoTo(at(8.0, 1.0)));
    for _ in 0..4 {
        app.update();
    }
    for frame in 0..40 {
        app.update();
        assert!(stick(&app, car).length() > 0.5, "frame {frame}: {:?}", stick(&app, car));
    }
}

#[test]
fn with_no_order_the_brain_leaves_the_intent_to_the_devices_and_the_assist() {
    let mut app = map_app(TWO_ROOMS, true);
    let car = player(&mut app, at(1.0, 1.0));
    app.world_mut().entity_mut(car).insert(PlayerIntent { fire: true, fire_accurate: true, aim_dir: Vec2::Y, gadget: false, ..default() });
    for _ in 0..30 {
        app.update();
        let i = *app.world().get::<PlayerIntent>(car).unwrap();
        assert!(i.fire && i.fire_accurate && i.aim_dir == Vec2::Y, "{i:?}");
        assert_eq!(i.move_dir, Vec2::ZERO);
    }
    // A hand's stick is the hand's, tree or no tree.
    app.world_mut().resource_mut::<Pushed>().0 = Vec2::new(0.3, 0.4);
    app.update();
    assert_eq!(stick(&app, car), Vec2::new(0.3, 0.4));
}

// ---- the double tap in an app ----

/// A frame's `secs` later a tap on the ground; the commands it led to.
fn tap(app: &mut App, ground: Vec2, wait: f32) -> Vec<PlayerCommand> {
    for _ in 0..(wait / DT).round() as usize {
        app.update();
    }
    app.world_mut().resource_mut::<Messages<Commanded>>().clear();
    app.world_mut().resource_mut::<Messages<Tapped>>().write(Tapped { ground });
    app.update();
    app.world_mut().resource_mut::<Messages<Commanded>>().drain().map(|c| c.command).collect()
}

#[test]
fn a_double_tap_on_bare_ground_clears_the_lock_and_goes_there() {
    let mut app = map_app(TWO_ROOMS, true);
    let car = player(&mut app, at(1.0, 1.0));
    let ground = at(2.0, 4.0);
    let first = tap(&mut app, ground, 1.0);
    assert_eq!(first, [PlayerCommand::ClearTarget], "the first tap acts at once, as a single tap");
    assert!(orders(&app, car).is_empty());
    let second = tap(&mut app, ground + Vec2::new(0.3, 0.2), 0.15);
    assert_eq!(second, [PlayerCommand::ClearTarget, PlayerCommand::GoTo(ground + Vec2::new(0.3, 0.2))]);
    let held = orders(&app, car);
    assert_eq!(held.len(), 1);
    assert_eq!((held[0].kind, held[0].source), (OrderKind::Move { to: ground + Vec2::new(0.3, 0.2) }, OrderSource::Player));
    assert!(stick(&app, car) != Vec2::ZERO, "driving the frame of the second tap");
    // A third tap soon after begins afresh: no second GoTo.
    let third = tap(&mut app, ground, 0.15);
    assert_eq!(third, [PlayerCommand::ClearTarget]);
}

#[test]
fn a_second_double_tap_supersedes_the_first() {
    let mut app = map_app(TWO_ROOMS, true);
    let car = player(&mut app, at(1.0, 1.0));
    let (a, b) = (at(2.0, 4.0), at(8.0, 1.0));
    tap(&mut app, a, 1.0);
    tap(&mut app, a, 0.1);
    let first = the_order(&app, car);
    // A pause, so that the next tap is not a third.
    tap(&mut app, b, 1.0);
    let second = tap(&mut app, b, 0.1);
    assert_eq!(second, [PlayerCommand::ClearTarget, PlayerCommand::GoTo(b)]);
    assert_eq!(outcomes(&mut app), [(first, OrderOutcome::Superseded)]);
    assert_eq!(going(&app, car), Some(b));
}

#[test]
fn two_taps_too_far_apart_or_too_slow_are_two_single_taps() {
    let mut app = map_app(TWO_ROOMS, true);
    let _car = player(&mut app, at(1.0, 1.0));
    tap(&mut app, at(2.0, 4.0), 1.0);
    assert_eq!(tap(&mut app, at(2.0, 4.0) + Vec2::new(2.0, 0.0), 0.1), [PlayerCommand::ClearTarget], "far");
    assert_eq!(tap(&mut app, at(2.0, 4.0) + Vec2::new(2.0, 0.0), 1.0), [PlayerCommand::ClearTarget], "slow");
}

#[test]
fn with_tap_to_go_off_a_double_tap_goes_nowhere() {
    let mut app = map_app(TWO_ROOMS, true);
    app.insert_resource(smart_settings(false));
    let car = player(&mut app, at(1.0, 1.0));
    tap(&mut app, at(2.0, 4.0), 1.0);
    let second = tap(&mut app, at(2.0, 4.0), 0.1);
    assert_eq!(second, [PlayerCommand::ClearTarget]);
    assert!(going(&app, car).is_none());
    // The command itself still works for an AI player.
    command(&mut app, car, PlayerCommand::GoTo(at(2.0, 4.0)));
    app.update();
    assert!(going(&app, car).is_some());
}

#[test]
fn a_double_tap_on_an_enemy_is_a_lock_twice_and_never_a_drive() {
    let mut app = map_app(TWO_ROOMS, true);
    let car = player(&mut app, at(1.0, 1.0));
    let enemy = app
        .world_mut()
        .spawn((Team(1), Position(at(3.0, 4.0)), AutoAimVisible(true), CarRadius(1.0), Health::full(10)))
        .id();
    assert_eq!(tap(&mut app, at(3.0, 4.0), 1.0), [PlayerCommand::LockTarget(enemy)]);
    assert_eq!(tap(&mut app, at(3.0, 4.0), 0.1), [PlayerCommand::LockTarget(enemy)]);
    assert!(going(&app, car).is_none());
}

#[test]
fn a_tap_on_the_own_car_gives_up_a_drive_and_never_begins_one() {
    let mut app = map_app(TWO_ROOMS, true);
    let car = player(&mut app, at(1.0, 1.0));
    command(&mut app, car, PlayerCommand::GoTo(at(8.0, 1.0)));
    app.update();
    let order = the_order(&app, car);
    let on_car = pos(&app, car);
    assert_eq!(tap(&mut app, on_car, 0.0), [PlayerCommand::CancelGoTo]);
    assert!(going(&app, car).is_none());
    assert_eq!(outcomes(&mut app), [(order, OrderOutcome::Cancelled)]);
    assert!(tap(&mut app, on_car, 0.1).is_empty(), "a double tap on the car does nothing more");
}

#[test]
fn the_classic_scheme_has_no_drive() {
    let mut app = map_app(TWO_ROOMS, true);
    app.insert_resource(Settings::default());
    let car = app
        .world_mut()
        .spawn((LocalPlayer, PlayerIntent::default(), Position(at(1.0, 1.0)), LinearVelocity::default(), Team(0), Health::full(100), CarRadius(1.0)))
        .id();
    app.update();
    assert!(app.world().get::<Assist>(car).is_none());
    assert!(app.world().get::<AiBlackboard>(car).is_none());
    app.world_mut().resource_mut::<Messages<Tapped>>().write(Tapped { ground: at(2.0, 4.0) });
    app.update();
    app.world_mut().resource_mut::<Messages<Tapped>>().write(Tapped { ground: at(2.0, 4.0) });
    command(&mut app, car, PlayerCommand::GoTo(at(8.0, 1.0)));
    run(&mut app, car, 1.0);
    assert!(app.world().get::<Assist>(car).is_none());
    assert!(orders(&app, car).is_empty());
    assert_eq!(app.world().get::<PlayerIntent>(car).unwrap().move_dir, Vec2::ZERO);
    assert_eq!(pos(&app, car), at(1.0, 1.0));
}

// ---- the fire reflex beside a drive (`docs/plans/AI_COMPOSITION.md`, step 6) ----

/// An open room, no wall between the points: a straight drive.
const ROOM: &str = "\n***********\n*.........*\n*.........*\n*.........*\n*.........*\n*.........*\n***********\n";

/// A car with a Minigun, and an enemy locked.
fn armed(app: &mut App, car: Entity, foe_at: Vec2) -> Entity {
    let gun = Weapon::new(Kind::Minigun, MINIGUN, Vec2::ZERO, Vec2::ONE, true, &mut SmallRng::seed_from_u64(1));
    app.world_mut().entity_mut(car).insert(gun);
    app.world_mut().resource_mut::<GunHands>().0 = true;
    let foe = app.world_mut().spawn((Team(1), Position(foe_at), AutoAimVisible(true), CarRadius(1.0), Health::full(10))).id();
    command(app, car, PlayerCommand::LockTarget(foe));
    foe
}

/// The gun turns on the enemy (the weapon's job; none runs here).
fn train(app: &mut App, car: Entity, foe: Entity) -> Vec2 {
    let (from, to) = (pos(app, car), app.world().get::<Position>(foe).unwrap().0);
    let mut gun = app.world_mut().get_mut::<Weapon>(car).unwrap();
    gun.at = from;
    gun.direction = (to - from).to_angle();
    (to - from).normalize()
}

/// One frame with the gun turned on the enemy: the aim the brain should
/// write, and what the intent holds after.
fn aimed_frame(app: &mut App, car: Entity, foe: Entity) -> (Vec2, PlayerIntent) {
    let want = train(app, car, foe);
    app.update();
    (want, *app.world().get::<PlayerIntent>(car).unwrap())
}

#[test]
fn the_fire_reflex_aims_and_fires_every_step_of_a_drive_and_after_it() {
    let mut app = map_app(ROOM, false);
    let car = player(&mut app, at(1.0, 1.0));
    let foe = armed(&mut app, car, at(8.0, 4.0));
    command(&mut app, car, PlayerCommand::GoTo(at(8.0, 1.0)));
    let order = {
        app.update();
        the_order(&app, car)
    };
    let mut driving = 0;
    for frame in 0..600 {
        let (want, i) = aimed_frame(&mut app, car, foe);
        assert!(i.aim_dir.distance(want) < 1e-3, "frame {frame}: aim {:?}, wanted {want:?}", i.aim_dir);
        assert!(i.fire, "frame {frame}: the trigger");
        assert!(i.look.length() > 0.0, "frame {frame}: the camera leans to the target");
        if going(&app, car).is_some() {
            driving += 1;
            // (Not in the last steps, where it stops by itself.)
            assert!(pos(&app, car).distance(at(8.0, 1.0)) < 2.0 || i.move_dir.length() > 0.05, "frame {frame}: the drive goes on beside the gun: {:?}", i.move_dir);
        }
    }
    assert!(driving > 60, "it drove for a while: {driving} frames");
    assert_eq!(outcomes(&mut app), [(order, OrderOutcome::Done)], "and arrived");
    assert!(stick(&app, car) == Vec2::ZERO, "the stick let go, the gun not");
}

#[test]
fn a_manual_stick_cancels_the_drive_but_not_the_aim_and_the_trigger() {
    let mut app = map_app(ROOM, false);
    let car = player(&mut app, at(1.0, 1.0));
    let foe = armed(&mut app, car, at(8.0, 4.0));
    command(&mut app, car, PlayerCommand::GoTo(at(8.0, 1.0)));
    app.update();
    let order = the_order(&app, car);
    for _ in 0..30 {
        aimed_frame(&mut app, car, foe);
    }
    assert!(going(&app, car).is_some());
    app.world_mut().resource_mut::<Pushed>().0 = Vec2::new(0.0, 1.0);
    for frame in 0..30 {
        let (want, i) = aimed_frame(&mut app, car, foe);
        assert!(i.aim_dir.distance(want) < 1e-3, "frame {frame}: the aim is never masked: {:?}", i.aim_dir);
        assert!(i.fire, "frame {frame}: nor the trigger");
        assert_eq!(i.move_dir, Vec2::new(0.0, 1.0), "the stick is the hand's");
    }
    assert_eq!(outcomes(&mut app), [(order, OrderOutcome::Cancelled)]);
    assert!(orders(&app, car).is_empty());
}

#[test]
fn a_go_to_keeps_the_gun_on_at_30_hz_in_the_frames_between_steps() {
    let mut app = map_app(ROOM, false);
    app.insert_resource(Time::<Fixed>::from_hz(30.0));
    let car = player(&mut app, at(1.0, 1.0));
    let foe = armed(&mut app, car, at(8.0, 4.0));
    command(&mut app, car, PlayerCommand::GoTo(at(8.0, 1.0)));
    for _ in 0..8 {
        aimed_frame(&mut app, car, foe);
    }
    for frame in 0..60 {
        let (_, i) = aimed_frame(&mut app, car, foe);
        assert!(i.aim_dir.length() > 0.99 && i.fire && i.look.length() > 0.0, "frame {frame}: {i:?}");
        assert!(i.move_dir.length() > 0.9, "frame {frame}: the stick too: {:?}", i.move_dir);
    }
}
