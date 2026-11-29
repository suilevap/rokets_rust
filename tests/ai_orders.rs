//! `OrderExecutorAi` (`OrderExecutorFriend`, `OrderExecutorAi`): the order
//! queue (`OrdersManager`) and `ExecuteOrders`, run as the plugin runs them
//! (gather, tick, the act on the car) on a car that is a point moving as its
//! stick says, over a map's navigation graph.

use bevy::math::Vec2;
use bevy::prelude::{App, Entity, FixedUpdate, Messages};
use flatbt_bevy::prelude::*;
use tilerider::ai::trees::order_executor_ai;
use tilerider::actions::ActionsPlugin;
use tilerider::ai::order_queue::OrdersPlugin;
use tilerider::ai::{
    AiBlackboard, Body, ClearOrders, GiveOrder, Navigation, OrderCommand, OrderEnded, OrderId, OrderIds, OrderKind, OrderMode, OrderOutcome, OrderQueue,
    OrderSource, Orders, is_live, set_control, tick_mode,
};
use tilerider::content::actions::defs::OrderType;
use tilerider::content::map::MapData;
use tilerider::map::grid::MapGrid;

const DT: f32 = 1.0 / 60.0;
/// How fast a full stick drives the point car, units a second.
const SPEED: f32 = 6.0;
/// How many map cells a character of the pictures is.
const SCALE: usize = 3;

fn grid(rows: &str) -> MapGrid {
    let xml = format!(
        r#"<XnaContent><Asset Type="GameLibrary.MapData"><Name>T</Name><Scale>32</Scale>
        <ImageWallTreshold>96</ImageWallTreshold>
        <CharMapDictionary>*:#FFFF0000;.:#100000A0</CharMapDictionary><CharMap>{rows}</CharMap></Asset></XnaContent>"#
    );
    MapGrid::build(&MapData::parse(&xml).unwrap(), None)
}

/// Every character of a picture made `SCALE` characters wide and tall.
fn scaled(rows: &str) -> String {
    let mut out = String::from("\n");
    for row in rows.trim().lines() {
        let wide: String = row.chars().flat_map(|c| std::iter::repeat_n(c, SCALE)).collect();
        for _ in 0..SCALE {
            out.push_str(&wide);
            out.push('\n');
        }
    }
    out
}

/// The middle of a cell of the picture, in the world (y up).
fn at(x: f32, y: f32) -> Vec2 {
    let k = SCALE as f32;
    Vec2::new((x + 0.5) * k, -(y + 0.5) * k)
}

/// A room, and a second one with no way into it.
const ROOMS: &str = "\n***********\n*.....*...*\n*.....*...*\n*.....*...*\n*.....*...*\n*.....*...*\n***********\n";

/// The order-executing car and its mind.
struct Car<B: TreeBuilder<AiBlackboard, Orders>> {
    bb: AiBlackboard,
    behavior: Behavior<AiBlackboard, Orders, B>,
    tree: BehaviorTree<AiBlackboard, Orders, B>,
    act: Option<Orders>,
    pos: Vec2,
    stick: Vec2,
    /// How fast a full stick drives it, units a second.
    speed: f32,
    grid: MapGrid,
    ids: OrderIds,
}

impl<B: TreeBuilder<AiBlackboard, Orders> + Copy> Car<B> {
    fn new(builder: B, pos: Vec2) -> Self {
        let grid = grid(&scaled(ROOMS));
        let mut bb = AiBlackboard::new(7);
        bb.nav = Some(Navigation::build(&grid, tilerider::units::CellSize(1.0)));
        Car {
            bb,
            behavior: Behavior::for_tree(builder),
            tree: BehaviorTree::new(&builder, tick_mode),
            act: None,
            pos,
            stick: Vec2::ZERO,
            speed: SPEED,
            grid,
            ids: OrderIds::default(),
        }
    }

    fn path(&self) -> String {
        self.behavior.describe(self.tree.get()).to_string()
    }

    fn order(&mut self, to: Vec2, removal: OrderType) {
        let id = self.ids.allocate();
        self.bb.order_queue.enqueue(id, OrderKind::Move { to }, removal, OrderSource::Map);
    }

    fn step(&mut self) -> Orders {
        let walls = &self.grid;
        let blocked = |a: Vec2, b: Vec2| walls.line_collides(1.0, [a.x, -a.y], [b.x, -b.y]);
        let body = Body {
            pos: self.pos,
            heading: 0.0,
            team: 0,
            gun: None,
            velocity: self.stick * self.speed,
            radius: 1.0,
            can_move: true,
            stick: self.stick,
            health: 12,
            max_health: 12,
            shield: 0,
        };
        self.bb.gather(DT, self.act.is_some(), body, &[], &blocked);
        let mode = self.bb.tick.entry_mode().expect("gathered");
        self.act = self.behavior.tick(self.tree.get(), &mut self.bb, mode);
        let orders = self.act.unwrap_or_default();
        let cleared = self.bb.take_stick_cleared();
        match orders.move_dir {
            Some(m) => self.stick = m,
            None if cleared => self.stick = Vec2::ZERO,
            None => {}
        }
        let step = self.stick * self.speed * DT;
        let solid = |p: Vec2| self.grid.is_wall(p.x.floor() as i32, (-p.y).floor() as i32);
        for axis in [Vec2::X, Vec2::Y] {
            let to = self.pos + step * axis;
            if !solid(to) {
                self.pos = to;
            }
        }
        orders
    }

    fn run(&mut self, secs: f32) {
        for _ in 0..(secs / DT).round() as usize {
            self.step();
        }
    }

    /// Runs until the queue holds `left` orders, at most `secs`; the time
    /// it took.
    fn run_until_left(&mut self, left: usize, secs: f32) -> Option<f32> {
        for n in 0..(secs / DT).round() as usize {
            self.step();
            if self.bb.order_queue.len() == left {
                return Some(n as f32 * DT);
            }
        }
        None
    }
}

#[test]
fn both_order_executor_controls_are_live() {
    assert!(is_live("OrderExecutorFriend") && is_live("OrderExecutorAi"));
}

#[test]
fn the_queue_drops_an_order_as_its_remove_condition_says() {
    let mut queue = OrderQueue::default();
    // `EndOrder` with no order does nothing.
    queue.end(true);
    assert!(queue.is_empty());
    let to = OrderKind::Move { to: Vec2::ONE };
    let mut ids = OrderIds::default();
    for (removal, ok, dropped) in [
        (OrderType::RemoveOnSuccess, false, false),
        (OrderType::RemoveOnSuccess, true, true),
        (OrderType::RemoveOnTry, false, true),
        (OrderType::RemoveOnTry, true, true),
        (OrderType::Infinite, false, false),
        (OrderType::Infinite, true, false),
    ] {
        queue.clear();
        queue.enqueue(ids.allocate(), to, removal, OrderSource::Map);
        queue.enqueue(ids.allocate(), to, OrderType::RemoveOnTry, OrderSource::Map);
        let first = queue.peek().unwrap().id;
        queue.end(ok);
        assert_eq!(queue.len(), if dropped { 1 } else { 2 }, "{removal:?} ended ok={ok}");
        assert_eq!(queue.peek().unwrap().id == first, !dropped, "only the first order is ended");
    }
}

#[test]
fn with_no_order_the_car_does_nothing() {
    let mut car = Car::new(order_executor_ai, at(1.0, 3.0));
    let start = car.pos;
    for _ in 0..120 {
        let orders = car.step();
        assert_eq!(orders, Orders::default());
        assert!(car.act.is_none(), "nothing runs: {}", car.path());
    }
    assert_eq!(car.pos, start);
}

#[test]
fn it_goes_to_each_point_in_turn_and_drops_each_order_when_there() {
    let mut car = Car::new(order_executor_ai, at(1.0, 1.0));
    let (first, second) = (at(4.0, 1.0), at(4.0, 4.0));
    car.order(first, OrderType::RemoveOnSuccess);
    car.order(second, OrderType::RemoveOnSuccess);
    car.run(0.1);
    assert!(car.path().contains("Order"), "{}", car.path());
    car.run_until_left(1, 5.0).expect("the first order is done");
    // Done within the car's radius plus 1 of the point.
    assert!(car.pos.distance(first) < 2.0 + 0.2, "{} from the first point", car.pos.distance(first));
    car.run_until_left(0, 5.0).expect("the second order is done");
    assert!(car.pos.distance(second) < 2.0 + 0.2, "{} from the second point", car.pos.distance(second));
    // With nothing more to do, the stick is let go and the car stays.
    car.run(0.5);
    let there = car.pos;
    car.run(1.0);
    assert!(car.act.is_none());
    assert_eq!(car.stick, Vec2::ZERO);
    assert_eq!(car.pos, there);
}

#[test]
fn a_map_move_order_has_no_time_limit() {
    // The player's `Move` gives up after `TIMEOUT_SECS` (`GoToPoint`); the
    // map's `MoveOrder` is `MoveToPoint` as it was and never does.
    let mut car = Car::new(order_executor_ai, at(1.0, 1.0));
    // A slow car: the way is 11 units (it stops within 2 of the point), 36 s.
    car.speed = 0.3;
    car.order(at(4.0, 4.0), OrderType::RemoveOnTry);
    let limit = tilerider::ai::nodes::TIMEOUT_SECS;
    car.run(limit + 1.0);
    assert_eq!(car.bb.order_queue.len(), 1, "still on its way: {}", car.path());
    assert!(car.act.is_some() && car.stick != Vec2::ZERO);
    assert!(car.pos.distance(at(4.0, 4.0)) > 2.0, "not there yet");
    assert!(car.run_until_left(0, 20.0).is_some(), "and it gets there");
}

#[test]
fn an_order_with_no_way_there_stays_unless_it_is_remove_on_try() {
    // The second room has no way in.
    let shut_in = at(8.0, 3.0);
    let mut car = Car::new(order_executor_ai, at(1.0, 3.0));
    car.order(shut_in, OrderType::RemoveOnSuccess);
    car.run(1.0);
    assert_eq!(car.bb.order_queue.len(), 1, "tried again and again");
    assert!(car.act.is_none());

    let mut car = Car::new(order_executor_ai, at(1.0, 3.0));
    car.order(shut_in, OrderType::RemoveOnTry);
    car.order(at(4.0, 3.0), OrderType::RemoveOnSuccess);
    car.step();
    assert_eq!(car.bb.order_queue.len(), 1, "dropped at its first try");
    car.run_until_left(0, 5.0).expect("the next order is carried out");
}

#[test]
fn an_infinite_order_is_never_dropped() {
    let mut car = Car::new(order_executor_ai, at(1.0, 3.0));
    let point = at(4.0, 3.0);
    car.order(point, OrderType::Infinite);
    car.run(4.0);
    assert!(car.pos.distance(point) < 2.2, "it went there");
    assert_eq!(car.bb.order_queue.len(), 1);
}

#[test]
fn a_cleared_order_drives_on_until_the_next_think_and_leaves_the_stick() {
    let mut car = Car::new(order_executor_ai, at(1.0, 1.0));
    car.order(at(4.0, 4.0), OrderType::RemoveOnSuccess);
    car.run(0.5);
    let stick = car.stick;
    assert!(stick != Vec2::ZERO, "on its way");
    car.bb.order_queue.clear();
    // Between thinks the action goes on by itself (`Context.Run()`);
    // a think (every 0.25 s) ends it without completing it.
    let mut ended = None;
    for n in 0..30 {
        car.step();
        if car.act.is_none() {
            ended = Some(n);
            break;
        }
    }
    assert!(ended.is_some_and(|n| n <= 16), "ended at the next think: {ended:?}");
    // The stick is not let go (the action was not completed), and the path
    // stays.
    assert!(car.stick != Vec2::ZERO);
    assert!(car.bb.path.is_some());
    car.run(0.5);
    assert!(car.act.is_none());
}

// The orders API: ids, `GiveOrder` / `ClearOrders`, the queue as a component
// and `OrderEnded`, with no tree running (a tree's ending of an order is
// told to the blackboard as `ExecuteOrders` does).

fn api_app() -> App {
    let mut app = App::new();
    app.add_plugins((ActionsPlugin, OrdersPlugin));
    app
}

/// One fixed step: the messages sent are applied, the ends the blackboards
/// noted are replayed.
fn step(app: &mut App) {
    app.world_mut().run_schedule(FixedUpdate);
}

fn give(app: &mut App, car: Entity, removal: OrderType) -> OrderId {
    let id = app.world_mut().resource_mut::<OrderIds>().allocate();
    let order = OrderKind::Move { to: Vec2::new(1.0, 2.0) };
    let command = GiveOrder { car, order, removal, source: OrderSource::Llm, id, mode: OrderMode::Queue };
    app.world_mut().write_message(OrderCommand::from(command));
    id
}

fn clear(app: &mut App, car: Entity) {
    app.world_mut().write_message(OrderCommand::from(ClearOrders { car }));
}

/// The `OrderEnded` written since the last call.
fn ended(app: &mut App) -> Vec<(Entity, OrderId, OrderOutcome)> {
    app.world_mut().resource_mut::<Messages<OrderEnded>>().drain().map(|e| (e.car, e.id, e.outcome)).collect()
}

fn ids_of(app: &App, car: Entity) -> Vec<OrderId> {
    app.world().entity(car).get::<OrderQueue>().map_or(vec![], |q| q.iter().map(|o| o.id).collect())
}

#[test]
fn order_ids_are_unique_and_increasing_across_cars() {
    let mut app = api_app();
    let (a, b) = (app.world_mut().spawn_empty().id(), app.world_mut().spawn_empty().id());
    let ids = [give(&mut app, a, OrderType::RemoveOnSuccess), give(&mut app, b, OrderType::RemoveOnSuccess), give(&mut app, a, OrderType::RemoveOnTry)];
    assert!(ids.windows(2).all(|w| w[0] < w[1]), "{ids:?}");
    step(&mut app);
    assert_eq!(ids_of(&app, a), [ids[0], ids[2]]);
    assert_eq!(ids_of(&app, b), [ids[1]]);
    let order = app.world().entity(a).get::<OrderQueue>().unwrap().peek().copied().unwrap();
    assert_eq!((order.source, order.removal), (OrderSource::Llm, OrderType::RemoveOnSuccess));
}

#[test]
fn an_order_to_a_car_with_no_tree_is_kept_until_a_tree_appears() {
    let mut app = api_app();
    let car = app.world_mut().spawn_empty().id();
    let id = give(&mut app, car, OrderType::RemoveOnSuccess);
    step(&mut app);
    step(&mut app);
    assert_eq!(ids_of(&app, car), [id]);
    assert!(ended(&mut app).is_empty());
    // The blackboard comes later and is given what was waiting.
    app.world_mut().entity_mut(car).insert(AiBlackboard::new(1));
    step(&mut app);
    let bb = app.world().entity(car).get::<AiBlackboard>().unwrap();
    assert_eq!(bb.order_queue.peek().map(|o| o.id), Some(id));
    // An order given when the blackboard is there reaches it in the same step.
    let second = give(&mut app, car, OrderType::RemoveOnTry);
    step(&mut app);
    let bb = app.world().entity(car).get::<AiBlackboard>().unwrap();
    assert_eq!(bb.order_queue.iter().map(|o| o.id).collect::<Vec<_>>(), [id, second]);
}

#[test]
fn the_removal_rules_decide_which_ends_are_told() {
    let mut app = api_app();
    let car = app.world_mut().spawn(AiBlackboard::new(1)).id();
    let on_try = give(&mut app, car, OrderType::RemoveOnTry);
    let on_success = give(&mut app, car, OrderType::RemoveOnSuccess);
    let infinite = give(&mut app, car, OrderType::Infinite);
    step(&mut app);
    let end = |app: &mut App, ok: bool| {
        app.world_mut().entity_mut(car).get_mut::<AiBlackboard>().unwrap().end_order(ok);
        step(app);
        ended(app)
    };
    // A `RemoveOnTry` order is dropped by a failed try, told `Failed`.
    assert_eq!(end(&mut app, false), [(car, on_try, OrderOutcome::Failed)]);
    // A `RemoveOnSuccess` order that fails stays, and nothing is told.
    assert!(end(&mut app, false).is_empty());
    assert_eq!(ids_of(&app, car), [on_success, infinite]);
    assert_eq!(end(&mut app, true), [(car, on_success, OrderOutcome::Done)]);
    // An infinite order is never dropped, whatever the try says.
    assert!(end(&mut app, true).is_empty());
    assert!(end(&mut app, false).is_empty());
    assert_eq!(ids_of(&app, car), [infinite]);
    // The component and the tree's copy agree throughout.
    let bb = app.world().entity(car).get::<AiBlackboard>().unwrap();
    assert_eq!(&bb.order_queue, app.world().entity(car).get::<OrderQueue>().unwrap());
}

#[test]
fn a_remove_on_try_order_done_is_told_done() {
    let mut app = api_app();
    let car = app.world_mut().spawn(AiBlackboard::new(1)).id();
    let id = give(&mut app, car, OrderType::RemoveOnTry);
    step(&mut app);
    app.world_mut().entity_mut(car).get_mut::<AiBlackboard>().unwrap().end_order(true);
    step(&mut app);
    assert_eq!(ended(&mut app), [(car, id, OrderOutcome::Done)]);
    assert!(ids_of(&app, car).is_empty());
}

#[test]
fn clear_orders_tells_cleared_for_each_and_keeps_the_order_of_a_later_give() {
    let mut app = api_app();
    let car = app.world_mut().spawn(AiBlackboard::new(1)).id();
    let first = give(&mut app, car, OrderType::Infinite);
    let second = give(&mut app, car, OrderType::RemoveOnSuccess);
    step(&mut app);
    // A clear and a give in one step are applied as they were sent.
    clear(&mut app, car);
    let third = give(&mut app, car, OrderType::RemoveOnTry);
    step(&mut app);
    assert_eq!(ended(&mut app), [(car, first, OrderOutcome::Cleared), (car, second, OrderOutcome::Cleared)]);
    assert_eq!(ids_of(&app, car), [third]);
    assert_eq!(app.world().entity(car).get::<AiBlackboard>().unwrap().order_queue.len(), 1);
    // Given and cleared before the car had a queue.
    let bare = app.world_mut().spawn_empty().id();
    let lost = give(&mut app, bare, OrderType::RemoveOnTry);
    clear(&mut app, bare);
    step(&mut app);
    assert_eq!(ended(&mut app), [(bare, lost, OrderOutcome::Cleared)]);
    assert!(ids_of(&app, bare).is_empty());
}

#[test]
fn orders_end_gone_with_a_car_that_despawns_or_is_not_there() {
    let mut app = api_app();
    let car = app.world_mut().spawn_empty().id();
    let (a, b) = (give(&mut app, car, OrderType::Infinite), give(&mut app, car, OrderType::RemoveOnTry));
    step(&mut app);
    app.world_mut().despawn(car);
    assert_eq!(ended(&mut app), [(car, a, OrderOutcome::Gone), (car, b, OrderOutcome::Gone)]);
    let late = give(&mut app, car, OrderType::RemoveOnTry);
    step(&mut app);
    assert_eq!(ended(&mut app), [(car, late, OrderOutcome::Gone)]);
}

#[test]
fn a_new_control_starts_with_no_orders() {
    let mut app = api_app();
    let car = app.world_mut().spawn(AiBlackboard::new(1)).id();
    let id = give(&mut app, car, OrderType::Infinite);
    step(&mut app);
    {
        let mut commands = app.world_mut().commands();
        set_control(&mut commands.entity(car), "OrderExecutorFriend", 3);
    }
    app.world_mut().flush();
    assert_eq!(ended(&mut app), [(car, id, OrderOutcome::Cleared)]);
    assert!(app.world().entity(car).get::<OrderQueue>().is_none());
    assert!(app.world().entity(car).get::<AiBlackboard>().unwrap().order_queue.is_empty());
}
