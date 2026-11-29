//! Priorities and preemption of the orders (`docs/plans/AI_COMPOSITION.md`,
//! step 2): the order of the queue, `Replace`, suspending and resuming the
//! first order, the tree thinking at once, and a car that really drives
//! (the real `apply_orders`, gather, `order_executor_ai` tree and
//! `finish_orders`, over a point that moves as its stick says).

use bevy::math::Vec2;
use bevy::prelude::*;
use flatbt_bevy::prelude::*;
use flatbt_bevy::Tick;
use tilerider::actions::ActionsPlugin;
use tilerider::ai::order_queue::OrdersPlugin;
use tilerider::ai::trees::order_executor_ai;
use tilerider::ai::{
    AiBlackboard, Body, CancelOrders, GiveOrder, Navigation, OrderCommand, OrderEnded, OrderId, OrderIds, OrderKind, OrderMode, OrderOutcome, OrderQueue,
    OrderResumed, OrderSource, OrderSuspended, OrderSystems, Orders, tick_mode,
};
use tilerider::content::actions::defs::OrderType;
use tilerider::content::map::MapData;
use tilerider::map::grid::MapGrid;

const DT: f32 = 1.0 / 60.0;
/// How fast a full stick drives the point car, units a second.
const SPEED: f32 = 6.0;
/// How many map cells a character of the pictures is.
const SCALE: usize = 3;
/// A room.
const ROOM: &str = "\n***********\n*.........*\n*.........*\n*.........*\n*.........*\n*.........*\n***********\n";

fn grid() -> MapGrid {
    let mut rows = String::from("\n");
    for row in ROOM.trim().lines() {
        let wide: String = row.chars().flat_map(|c| std::iter::repeat_n(c, SCALE)).collect();
        for _ in 0..SCALE {
            rows.push_str(&wide);
            rows.push('\n');
        }
    }
    let xml = format!(
        r#"<XnaContent><Asset Type="GameLibrary.MapData"><Name>T</Name><Scale>32</Scale>
        <ImageWallTreshold>96</ImageWallTreshold>
        <CharMapDictionary>*:#FFFF0000;.:#100000A0</CharMapDictionary><CharMap>{rows}</CharMap></Asset></XnaContent>"#
    );
    MapGrid::build(&MapData::parse(&xml).unwrap(), None)
}

/// The middle of a cell of the picture, in the world (y up).
fn at(x: f32, y: f32) -> Vec2 {
    let k = SCALE as f32;
    Vec2::new((x + 0.5) * k, -(y + 0.5) * k)
}

fn mv(to: Vec2) -> OrderKind {
    OrderKind::Move { to }
}

/// A car that is a point moving as its stick says.
#[derive(Component)]
struct Point {
    pos: Vec2,
    stick: Vec2,
}

#[derive(Resource)]
struct Walls(MapGrid);

/// `ai::gather_blackboards`, for the point.
fn gather(mut cars: Query<(&mut AiBlackboard, &Point, Has<Orders>)>, walls: Res<Walls>) {
    let blocked = |a: Vec2, b: Vec2| walls.0.line_collides(1.0, [a.x, -a.y], [b.x, -b.y]);
    for (mut bb, point, running) in &mut cars {
        let body = Body {
            pos: point.pos,
            heading: 0.0,
            team: 0,
            gun: None,
            velocity: point.stick * SPEED,
            radius: 1.0,
            can_move: true,
            stick: point.stick,
            health: 12,
            max_health: 12,
            shield: 0,
        };
        bb.gather(DT, running, body, &[], &blocked);
    }
}

/// `ai::carry_out` and the drive, for the point.
fn drive(mut cars: Query<(&mut Point, Option<&Orders>, &mut AiBlackboard)>, walls: Res<Walls>) {
    for (mut point, orders, mut bb) in &mut cars {
        let cleared = bb.take_stick_cleared();
        match orders.and_then(|o| o.move_dir) {
            Some(m) => point.stick = m,
            None if cleared => point.stick = Vec2::ZERO,
            None => {}
        }
        let step = point.stick * SPEED * DT;
        let solid = |p: Vec2| walls.0.is_wall(p.x.floor() as i32, (-p.y).floor() as i32);
        for axis in [Vec2::X, Vec2::Y] {
            let to = point.pos + step * axis;
            if !solid(to) {
                point.pos = to;
            }
        }
    }
}

/// The whole chain, for one car at `pos`.
fn world(pos: Vec2) -> (App, Entity) {
    let grid = grid();
    let mut bb = AiBlackboard::new(7);
    bb.nav = Some(Navigation::build(&grid, tilerider::units::CellSize(1.0)));
    let mut app = App::new();
    app.add_plugins((ActionsPlugin, OrdersPlugin, BehaviorPlugin::for_tree(order_executor_ai).in_schedule(FixedUpdate).tick_mode(tick_mode)))
        .insert_resource(Walls(grid))
        .add_systems(FixedUpdate, (gather.after(OrderSystems).before(BehaviorSystems), drive.after(BehaviorSystems)));
    let car = app.world_mut().spawn((bb, Point { pos, stick: Vec2::ZERO }, Behavior::for_tree(order_executor_ai))).id();
    (app, car)
}

fn step(app: &mut App) {
    app.world_mut().run_schedule(FixedUpdate);
}

fn give(app: &mut App, car: Entity, order: OrderKind, removal: OrderType, source: OrderSource, mode: OrderMode) -> OrderId {
    let id = app.world_mut().resource_mut::<OrderIds>().allocate();
    app.world_mut().write_message(OrderCommand::from(GiveOrder { car, order, removal, source, id, mode }));
    id
}

fn ended(app: &mut App) -> Vec<(OrderId, OrderOutcome)> {
    app.world_mut().resource_mut::<Messages<OrderEnded>>().drain().map(|e| (e.id, e.outcome)).collect()
}

fn suspended(app: &mut App) -> Vec<OrderId> {
    app.world_mut().resource_mut::<Messages<OrderSuspended>>().drain().map(|e| e.id).collect()
}

fn resumed(app: &mut App) -> Vec<OrderId> {
    app.world_mut().resource_mut::<Messages<OrderResumed>>().drain().map(|e| e.id).collect()
}

fn queued(app: &App, car: Entity) -> Vec<OrderId> {
    app.world().entity(car).get::<OrderQueue>().map_or(vec![], |q| q.iter().map(|o| o.id).collect())
}

fn bb(app: &App, car: Entity) -> &AiBlackboard {
    app.world().entity(car).get::<AiBlackboard>().unwrap()
}

fn pos(app: &App, car: Entity) -> Vec2 {
    app.world().entity(car).get::<Point>().unwrap().pos
}

/// The order the tree is carrying out.
fn executing(app: &App, car: Entity) -> Option<OrderId> {
    bb(app, car).executing.map(|o| o.id)
}

#[test]
fn sources_count_low_to_high_planner_map_llm_player() {
    let by_priority = [OrderSource::Planner, OrderSource::Map, OrderSource::Llm, OrderSource::Player];
    assert!(by_priority.windows(2).all(|w| w[0].priority() < w[1].priority()));
}

#[test]
fn the_queue_is_ordered_by_priority_and_first_come_first_served_within_one() {
    let (mut app, car) = world(at(1.0, 1.0));
    let q = OrderMode::Queue;
    let r = OrderType::Infinite;
    let m1 = give(&mut app, car, mv(Vec2::ONE), r, OrderSource::Map, q);
    let p1 = give(&mut app, car, mv(Vec2::ONE), r, OrderSource::Planner, q);
    let l1 = give(&mut app, car, mv(Vec2::ONE), r, OrderSource::Llm, q);
    let y1 = give(&mut app, car, mv(Vec2::ONE), r, OrderSource::Player, q);
    let m2 = give(&mut app, car, mv(Vec2::ONE), r, OrderSource::Map, q);
    let y2 = give(&mut app, car, mv(Vec2::ONE), r, OrderSource::Player, q);
    step(&mut app);
    assert_eq!(queued(&app, car), [y1, y2, l1, m1, m2, p1]);
    // The tree's copy is the same.
    assert_eq!(bb(&app, car).order_queue.iter().map(|o| o.id).collect::<Vec<_>>(), [y1, y2, l1, m1, m2, p1]);
}

#[test]
fn only_map_orders_are_the_old_first_in_first_out_queue_and_never_interrupt() {
    let (mut app, car) = world(at(1.0, 1.0));
    let ids: Vec<OrderId> =
        (0..4).map(|_| give(&mut app, car, mv(at(5.0, 4.0)), OrderType::RemoveOnSuccess, OrderSource::Map, OrderMode::Queue)).collect();
    step(&mut app);
    assert_eq!(queued(&app, car), ids);
    for _ in 0..30 {
        step(&mut app);
    }
    let late = give(&mut app, car, mv(at(2.0, 2.0)), OrderType::RemoveOnSuccess, OrderSource::Map, OrderMode::Queue);
    step(&mut app);
    assert_eq!(*queued(&app, car).last().unwrap(), late);
    assert_eq!(queued(&app, car)[0], ids[0]);
    assert!(suspended(&mut app).is_empty() && ended(&mut app).is_empty());
}

#[test]
fn replace_drops_the_orders_of_its_own_source_only_and_tells_each_superseded() {
    let (mut app, car) = world(at(1.0, 1.0));
    let r = OrderType::Infinite;
    let map = give(&mut app, car, mv(Vec2::ONE), r, OrderSource::Map, OrderMode::Queue);
    let llm = give(&mut app, car, mv(Vec2::ONE), r, OrderSource::Llm, OrderMode::Queue);
    let (tap1, tap2) = (
        give(&mut app, car, mv(Vec2::ONE), r, OrderSource::Player, OrderMode::Queue),
        give(&mut app, car, mv(Vec2::ONE), r, OrderSource::Player, OrderMode::Queue),
    );
    step(&mut app);
    assert_eq!(queued(&app, car), [tap1, tap2, llm, map]);
    let tap3 = give(&mut app, car, mv(Vec2::ONE), r, OrderSource::Player, OrderMode::Replace);
    step(&mut app);
    assert_eq!(queued(&app, car), [tap3, llm, map]);
    assert_eq!(ended(&mut app), [(tap1, OrderOutcome::Superseded), (tap2, OrderOutcome::Superseded)]);
    // A replace with nothing of its source to drop tells nothing.
    let plan = give(&mut app, car, mv(Vec2::ONE), r, OrderSource::Planner, OrderMode::Replace);
    step(&mut app);
    assert_eq!(queued(&app, car), [tap3, llm, map, plan]);
    assert!(ended(&mut app).is_empty());
}

#[test]
fn a_higher_order_suspends_the_first_which_keeps_its_place_and_is_not_ended() {
    let (mut app, car) = world(at(1.0, 1.0));
    // `RemoveOnTry`: any end of the first order would drop it.
    let map = give(&mut app, car, mv(at(8.0, 4.0)), OrderType::RemoveOnTry, OrderSource::Map, OrderMode::Queue);
    step(&mut app);
    assert!(suspended(&mut app).is_empty());
    let tap = give(&mut app, car, mv(at(1.0, 4.0)), OrderType::RemoveOnTry, OrderSource::Player, OrderMode::Queue);
    step(&mut app);
    assert_eq!(suspended(&mut app), [map]);
    assert_eq!(queued(&app, car), [tap, map]);
    assert!(ended(&mut app).is_empty(), "no `OrderEnded` for a suspended order");
    assert!(resumed(&mut app).is_empty());
    // The tree ending the player's order (even badly) does not touch it.
    app.world_mut().entity_mut(car).get_mut::<AiBlackboard>().unwrap().end_order(false);
    step(&mut app);
    assert_eq!(ended(&mut app), [(tap, OrderOutcome::Failed)]);
    assert_eq!(queued(&app, car), [map]);
    // And it is told resumed when it is first again.
    assert_eq!(resumed(&mut app), [map]);
    assert!(suspended(&mut app).is_empty());
}

#[test]
fn an_order_behind_the_first_or_of_its_own_priority_suspends_nothing() {
    let (mut app, car) = world(at(1.0, 1.0));
    let tap = give(&mut app, car, mv(at(8.0, 4.0)), OrderType::Infinite, OrderSource::Player, OrderMode::Queue);
    step(&mut app);
    // Same priority queues behind; a lower one too.
    let (tap2, map) = (
        give(&mut app, car, mv(at(2.0, 4.0)), OrderType::Infinite, OrderSource::Player, OrderMode::Queue),
        give(&mut app, car, mv(at(2.0, 2.0)), OrderType::Infinite, OrderSource::Map, OrderMode::Queue),
    );
    step(&mut app);
    assert_eq!(queued(&app, car), [tap, tap2, map]);
    assert!(suspended(&mut app).is_empty());
}

#[test]
fn a_suspended_order_is_resumed_only_once_and_only_when_it_is_first_again() {
    let (mut app, car) = world(at(1.0, 1.0));
    let r = OrderType::RemoveOnSuccess;
    let map = give(&mut app, car, mv(at(8.0, 4.0)), r, OrderSource::Map, OrderMode::Queue);
    step(&mut app);
    let llm = give(&mut app, car, mv(at(2.0, 2.0)), r, OrderSource::Llm, OrderMode::Queue);
    step(&mut app);
    let tap = give(&mut app, car, mv(at(3.0, 3.0)), r, OrderSource::Player, OrderMode::Queue);
    step(&mut app);
    assert_eq!(suspended(&mut app), [map, llm]);
    assert_eq!(queued(&app, car), [tap, llm, map]);
    let end = |app: &mut App| {
        // The copy is in step with the component after a step, as it is when
        // the tree ends an order.
        step(app);
        app.world_mut().entity_mut(car).get_mut::<AiBlackboard>().unwrap().end_order(true);
        step(app);
    };
    end(&mut app);
    assert_eq!(resumed(&mut app), [llm]);
    end(&mut app);
    assert_eq!(resumed(&mut app), [map]);
    assert!(resumed(&mut app).is_empty());
}

#[test]
fn a_superseded_first_order_is_told_superseded_not_suspended() {
    let (mut app, car) = world(at(1.0, 1.0));
    let first = give(&mut app, car, mv(at(8.0, 4.0)), OrderType::Infinite, OrderSource::Player, OrderMode::Replace);
    step(&mut app);
    let second = give(&mut app, car, mv(at(1.0, 4.0)), OrderType::Infinite, OrderSource::Player, OrderMode::Replace);
    step(&mut app);
    assert_eq!(ended(&mut app), [(first, OrderOutcome::Superseded)]);
    assert!(suspended(&mut app).is_empty());
    assert_eq!(queued(&app, car), [second]);
}

/// Steps until a running tree thinks (a gather said `Evaluate` for a car
/// that was running an order).
fn until_think(app: &mut App, car: Entity) {
    for _ in 0..40 {
        let running = app.world().entity(car).contains::<Orders>();
        step(app);
        if running && bb(app, car).tick == Tick::Evaluate {
            return;
        }
    }
    panic!("the tree never thought");
}

#[test]
fn the_tree_thinks_at_once_for_a_preempting_order_or_a_replace_but_not_for_a_map_order() {
    for (source, mode, at_once) in [
        (OrderSource::Map, OrderMode::Queue, false),
        (OrderSource::Player, OrderMode::Queue, true),
        (OrderSource::Llm, OrderMode::Queue, true),
        (OrderSource::Map, OrderMode::Replace, true),
        // Behind the first: no preemption.
        (OrderSource::Planner, OrderMode::Queue, false),
    ] {
        let (mut app, car) = world(at(1.0, 1.0));
        give(&mut app, car, mv(at(8.0, 4.0)), OrderType::Infinite, OrderSource::Map, OrderMode::Queue);
        until_think(&mut app, car);
        // Running, and just after a think: the next one is a period away.
        assert!(app.world().entity(car).contains::<Orders>(), "the order runs");
        step(&mut app);
        assert_eq!(bb(&app, car).tick, Tick::Resume);
        give(&mut app, car, mv(at(1.0, 4.0)), OrderType::Infinite, source, mode);
        step(&mut app);
        let tick = bb(&app, car).tick;
        assert_eq!(tick == Tick::Evaluate, at_once, "{source:?} {mode:?}");
        // A map order's think is where it always was.
        if !at_once {
            step(&mut app);
            assert_eq!(bb(&app, car).tick, Tick::Resume);
        }
    }
}

/// A Map order is being carried out from `at(1,1)` to `to`; after `lead`
/// steps a Player order to `tap_to` is given, as `mode`.
fn preempted_world(lead: usize, mode: OrderMode, to: Vec2, tap_to: Vec2) -> (App, Entity, OrderId, OrderId) {
    let (mut app, car) = world(at(1.0, 1.0));
    let map = give(&mut app, car, mv(to), OrderType::RemoveOnSuccess, OrderSource::Map, OrderMode::Queue);
    for _ in 0..lead {
        step(&mut app);
    }
    assert_eq!(executing(&app, car), Some(map), "the map's order is being carried out");
    let tap = give(&mut app, car, mv(tap_to), OrderType::RemoveOnSuccess, OrderSource::Player, mode);
    (app, car, map, tap)
}

#[test]
fn a_player_order_preempts_a_running_map_order_at_once_and_the_map_order_resumes_from_scratch() {
    // Whatever the phase of the car's thinking, the switch comes within two
    // steps (a period is fifteen).
    for lead in 10..26 {
        let (map_to, tap_to) = (at(8.0, 4.0), at(1.0, 4.0));
        let (mut app, car, map, tap) = preempted_world(lead, OrderMode::Replace, map_to, tap_to);
        step(&mut app);
        step(&mut app);
        assert_eq!(suspended(&mut app), [map], "lead {lead}");
        assert_eq!(executing(&app, car), Some(tap), "lead {lead}: the tree switched");
        assert_eq!(queued(&app, car), [tap, map]);
        // It does the player's order, in front of the map's...
        let mut done = None;
        for n in 0..600 {
            step(&mut app);
            if ended(&mut app).contains(&(tap, OrderOutcome::Done)) {
                done = Some(n);
                break;
            }
        }
        assert!(done.is_some(), "lead {lead}: the player's order is done");
        assert!(pos(&app, car).distance(tap_to) < 2.2, "lead {lead}: {} from the tap", pos(&app, car).distance(tap_to));
        // ... the map's order is resumed (told once, and carried out afresh)
        // and the car goes on to its point.
        assert_eq!(resumed(&mut app), [map], "lead {lead}");
        assert_eq!(queued(&app, car), [map]);
        let mut finished = false;
        for _ in 0..900 {
            step(&mut app);
            if ended(&mut app).contains(&(map, OrderOutcome::Done)) {
                finished = true;
                break;
            }
        }
        assert!(finished, "lead {lead}: the map's order is done after the resume");
        assert!(pos(&app, car).distance(map_to) < 2.2, "lead {lead}: {} from the map's point", pos(&app, car).distance(map_to));
        assert!(queued(&app, car).is_empty());
    }
}

#[test]
fn the_preempted_orders_path_is_dropped_and_the_new_one_planned_from_where_the_car_is() {
    let (mut app, car, _, tap) = preempted_world(40, OrderMode::Queue, at(8.0, 4.0), at(1.0, 4.0));
    let before = pos(&app, car);
    assert!(before.distance(at(1.0, 1.0)) > 1.0, "on its way");
    step(&mut app);
    step(&mut app);
    assert_eq!(executing(&app, car), Some(tap));
    // The car turned: the way to a point back and down is not the way on.
    let stick = app.world().entity(car).get::<Point>().unwrap().stick;
    assert!(stick.x < 0.5, "turning back for the player's point: {stick}");
}

#[test]
fn a_cancel_withdraws_one_sources_orders_each_cancelled_and_resumes_what_they_suspended() {
    let (mut app, car) = world(at(1.0, 1.0));
    let map = give(&mut app, car, mv(at(8.0, 4.0)), OrderType::RemoveOnSuccess, OrderSource::Map, OrderMode::Queue);
    step(&mut app);
    let (tap1, tap2) = (
        give(&mut app, car, mv(at(1.0, 4.0)), OrderType::RemoveOnTry, OrderSource::Player, OrderMode::Queue),
        give(&mut app, car, mv(at(2.0, 4.0)), OrderType::RemoveOnTry, OrderSource::Player, OrderMode::Queue),
    );
    step(&mut app);
    assert_eq!(queued(&app, car), [tap1, tap2, map]);
    assert_eq!(suspended(&mut app), [map]);
    ended(&mut app);
    // A cancel of a source with no orders tells nothing.
    app.world_mut().write_message(OrderCommand::from(CancelOrders { car, source: OrderSource::Llm }));
    step(&mut app);
    assert!(ended(&mut app).is_empty() && resumed(&mut app).is_empty());
    assert_eq!(queued(&app, car), [tap1, tap2, map]);

    app.world_mut().write_message(OrderCommand::from(CancelOrders { car, source: OrderSource::Player }));
    step(&mut app);
    assert_eq!(ended(&mut app), [(tap1, OrderOutcome::Cancelled), (tap2, OrderOutcome::Cancelled)], "whatever their removal rule");
    assert_eq!(resumed(&mut app), [map], "the order they had suspended goes on");
    assert_eq!(queued(&app, car), [map]);
    assert_eq!(bb(&app, car).order_queue.len(), 1, "the tree's copy agrees");
    // The tree dropped what it was doing for the first and carries out the map's order.
    for _ in 0..3 {
        step(&mut app);
    }
    assert_eq!(executing(&app, car), Some(map));
}
