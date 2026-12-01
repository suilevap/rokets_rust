//! The Smart scheme's hand on the accelerator: a tap on the player's own car
//! is `Boost`, a **side order** of the player's (`OrderKind::Boost`, `Player`,
//! `Queue`) that the player's brain carries out beside the order in hand
//! (`ai::nodes::BoostByHand` in `Alongside`): the gadget button held until the
//! gadget works (against the real accelerator) and let go; the refusals; the
//! nearest pick that decides between the own car and an enemy; and what a boost
//! does to a drive or a grab in hand, which is nothing
//! (`docs/plans/AI_COMPOSITION.md`, step 5c).
//!
//! The job's rules are tested as plain numbers (`boost::step`). The rest is the
//! real chain, as in `tests/assist_goto.rs` and `tests/assist_magnet.rs`:
//! `sync_assist` gives the car its brain and tree, the assist's commands give
//! the orders, and `apply_orders`, the gather, the `player_ai` tree,
//! `carry_out_player`, the real `use_accelerators` and `finish_orders` carry
//! them out; only the devices (what a hand pushes) are the test's.

use std::time::Duration;

use avian2d::prelude::*;
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use flatbt_bevy::prelude::{BehaviorPlugin, BehaviorSystems};
use tilerider::actions::{ActionsPlugin, CurrentActions, Variables};
use tilerider::ai::nodes::boost::{Boosting, Finish, HOLD_MAX, Scene, step};
use tilerider::ai::order_queue::OrdersPlugin;
use tilerider::ai::player::{PlayerBrainPlugin, PlayerBrainSystems, cancel_on_manual, masks_movement};
use tilerider::ai::trees::player_ai;
use tilerider::ai::{
    AiBlackboard, ClearOrders, GiveOrder, Order, OrderCommand, OrderEnded, OrderId, OrderIds, OrderKind, OrderMode, OrderOutcome, OrderQueue,
    OrderSource, OrderSuspended, OrderSystems, gather_blackboards, gather_things, tick_mode,
};
use tilerider::assist::boost::boosting;
use tilerider::assist::goto::going_to;
use tilerider::assist::magnet::{CargoOrder, cargo_order};
use tilerider::assist::{Assist, AssistPlugin, AssistSystems, Commanded, PlayerCommand, Tapped};
use tilerider::car::CarRadius;
use tilerider::car::control::{AutoAimVisible, Team};
use tilerider::content::actions::defs::OrderType;
use tilerider::content::map::MapData;
use tilerider::controls::{LocalPlayer, NoInput, PlayerIntent};
use tilerider::explosion::{Explosion, Health};
use tilerider::game::LoadedMap;
use tilerider::gadget::accelerator::{Accelerator, Boosted, CHARGE, Ready, SPEED, use_accelerators};
use tilerider::gadget::{Linkable, Magnet};
use tilerider::map::grid::MapGrid;
use tilerider::settings::{ControlScheme, Settings};
use tilerider::units::CellSize;
use tilerider::weapon::model::{Kind, MINIGUN};
use tilerider::weapon::{PlayerEnergy, Weapon};
use rand::SeedableRng;
use rand::rngs::SmallRng;

const DT: f32 = 1.0 / 60.0;
/// How fast a full stick drives the car, units a second.
const DRIVE: f32 = 6.0;

fn scene(ready: bool, active: bool, manual: bool) -> Scene {
    Scene { ready, active, manual, dt: DT }
}

// ---- the job (plain numbers) ----

#[test]
fn the_button_is_held_until_the_gadget_works_then_let_go() {
    let mut h = Boosting::default();
    for _ in 0..10 {
        let s = step(&mut h, &scene(true, false, false));
        assert_eq!((s.hold, s.finished), (Some(true), None));
    }
    let s = step(&mut h, &scene(false, true, false));
    assert_eq!((s.hold, s.finished, s.cancel), (Some(false), Some(Finish::Done), false));
}

#[test]
fn a_boost_that_is_not_ready_at_the_start_does_nothing() {
    let mut h = Boosting::default();
    let s = step(&mut h, &scene(false, false, false));
    assert_eq!((s.hold, s.finished, s.cancel), (None, Some(Finish::NotReady), false));
}

#[test]
fn only_the_first_step_asks_whether_the_gadget_is_ready() {
    // Once the button is down the gadget's `ready` goes false when it works
    // (or when a gun spends the energy): the hold goes on.
    let mut h = Boosting::default();
    assert_eq!(step(&mut h, &scene(true, false, false)).hold, Some(true));
    let s = step(&mut h, &scene(false, false, false));
    assert_eq!((s.hold, s.finished), (Some(true), None));
    // And a gadget that has worked is done, ready or not.
    let s = step(&mut Boosting::default(), &scene(false, true, false));
    assert_eq!(s.finished, Some(Finish::Done), "active wins over not ready");
}

#[test]
fn a_device_holding_the_button_wins() {
    let mut h = Boosting::default();
    let s = step(&mut h, &scene(true, false, true));
    assert_eq!((s.hold, s.finished, s.cancel), (None, Some(Finish::Gone), false));
    // Even at the moment the gadget has worked: nothing is written.
    let s = step(&mut Boosting::default(), &scene(true, true, true));
    assert_eq!((s.hold, s.finished), (None, Some(Finish::Gone)));
}

#[test]
fn a_hold_that_never_works_is_let_go_and_cancelled() {
    let mut h = Boosting::default();
    let mut last = step(&mut h, &scene(true, false, false));
    for _ in 0..((HOLD_MAX / DT) as usize + 5) {
        if last.finished.is_some() {
            break;
        }
        last = step(&mut h, &scene(true, false, false));
    }
    assert_eq!(last.finished, Some(Finish::Failed));
    assert!(last.cancel && last.hold == Some(false));
}

// ---- the queue's side lane (plain numbers) ----

fn order(id: u64, kind: OrderKind, source: OrderSource) -> Order {
    Order { kind, removal: OrderType::RemoveOnTry, id: OrderId(id), source }
}

fn mv(x: f32) -> OrderKind {
    OrderKind::Move { to: Vec2::new(x, 0.0) }
}

#[test]
fn a_side_order_is_never_the_first_and_suspends_nothing() {
    assert!(OrderKind::Boost.alongside() && !mv(1.0).alongside());
    let mut queue = OrderQueue::default();
    let drive = queue.give(order(1, mv(5.0), OrderSource::Player), OrderMode::Replace);
    assert!(drive.interrupts);
    let boost = queue.give(order(2, OrderKind::Boost, OrderSource::Player), OrderMode::Queue);
    assert_eq!((boost.suspended, boost.interrupts, boost.superseded.len()), (None, false, 0));
    assert_eq!(queue.peek().map(|o| o.id), Some(OrderId(1)), "the drive is still the order in hand");
    assert_eq!(queue.peek_alongside().map(|o| o.id), Some(OrderId(2)));
    assert_eq!(queue.len(), 2);
    // Ending the drive leaves the boost; ending the boost leaves the drive.
    assert!(queue.end(true).is_some());
    assert!(queue.peek().is_none() && queue.peek_alongside().is_some());
    assert!(queue.end(true).is_none(), "`end` is of the order in hand: the boost is not it");
    assert!(queue.end_order(OrderId(2), true).is_some());
    assert!(queue.is_empty());
}

#[test]
fn a_boost_on_an_empty_queue_is_no_first_order() {
    let mut queue = OrderQueue::default();
    let boost = queue.give(order(1, OrderKind::Boost, OrderSource::Player), OrderMode::Queue);
    assert!(!boost.interrupts && boost.suspended.is_none());
    assert!(queue.peek().is_none());
    // An order that comes after it is the first, and displaces nothing.
    let drive = queue.give(order(2, mv(5.0), OrderSource::Player), OrderMode::Queue);
    assert_eq!(drive.suspended, None);
    assert_eq!(queue.peek().map(|o| o.id), Some(OrderId(2)));
}

#[test]
fn a_replace_drops_only_its_own_lane() {
    let mut queue = OrderQueue::default();
    queue.give(order(1, mv(5.0), OrderSource::Player), OrderMode::Replace);
    queue.give(order(2, OrderKind::Boost, OrderSource::Player), OrderMode::Queue);
    // A new drive supersedes the old one, not the boost.
    let second = queue.give(order(3, mv(9.0), OrderSource::Player), OrderMode::Replace);
    assert_eq!(second.superseded.iter().map(|o| o.id).collect::<Vec<_>>(), [OrderId(1)]);
    assert!(second.interrupts);
    assert!(queue.contains(OrderId(2)) && queue.contains(OrderId(3)));
    // A `Replace` of a side order drops the side orders, not the drive, and
    // does not interrupt it.
    let third = queue.give(order(4, OrderKind::Boost, OrderSource::Player), OrderMode::Replace);
    assert_eq!(third.superseded.iter().map(|o| o.id).collect::<Vec<_>>(), [OrderId(2)]);
    assert!(!third.interrupts);
    assert!(queue.contains(OrderId(3)) && queue.contains(OrderId(4)));
}

#[test]
fn a_side_order_does_not_hide_a_suspended_order_or_a_map_order() {
    let mut queue = OrderQueue::default();
    queue.give(order(1, mv(5.0), OrderSource::Map), OrderMode::Queue);
    // A higher order suspends the map's, as it always did.
    let player = queue.give(order(2, mv(7.0), OrderSource::Player), OrderMode::Replace);
    assert_eq!(player.suspended, Some(OrderId(1)));
    // A boost, higher than the map's order and queued before it, is no
    // reason to resume or suspend anything.
    let boost = queue.give(order(3, OrderKind::Boost, OrderSource::Player), OrderMode::Queue);
    assert_eq!((boost.suspended, boost.interrupts), (None, false));
    assert!(queue.end(true).is_some(), "the player's drive ends");
    assert_eq!(queue.take_resumed(), Some(OrderId(1)), "the map's order is first again");
    assert_eq!(queue.peek().map(|o| o.id), Some(OrderId(1)));
}

#[test]
fn a_boost_does_not_end_when_a_stick_is_pushed() {
    assert!(!masks_movement(true, OrderKind::Boost));
    assert!(masks_movement(true, mv(1.0)));
}

// ---- the assist in an app, with the real accelerator ----

/// What a hand pushes this frame (nothing, unless a test says).
#[derive(Resource, Default)]
struct Pushed {
    stick: Vec2,
    gadget: bool,
}

/// Every `OrderEnded` the game wrote, kept (a message lives two frames).
#[derive(Resource, Default)]
struct Outcomes(Vec<(OrderId, OrderOutcome)>);

/// Every `OrderSuspended`.
#[derive(Resource, Default)]
struct Suspended(Vec<OrderId>);

/// Every boost the accelerator worked.
#[derive(Resource, Default)]
struct Boosts(Vec<Boosted>);

/// Whether the car drives as its stick says (lagging a tenth of the way to
/// it each step): the drive tests; the others leave the car be.
#[derive(Resource, Default)]
struct Drives(bool);

/// Whether the accelerator is worked at all (`false`: a gadget that never
/// answers).
#[derive(Resource)]
struct Works(bool);

/// A frame as the devices leave it: the stick and the gadget's button are
/// what a hand pushes, the gadget's aim nothing.
fn devices(pushed: Res<Pushed>, mut cars: Query<&mut PlayerIntent, With<LocalPlayer>>) {
    for mut intent in &mut cars {
        intent.move_dir = pushed.stick;
        intent.gadget = pushed.gadget;
        intent.gadget_at = None;
        intent.gadget_dir = None;
        intent.look = Vec2::ZERO;
        // No hand on the gun.
        intent.fire = false;
        intent.aim_dir = Vec2::ZERO;
    }
}

/// The car drives as its stick says.
fn drive(drives: Res<Drives>, mut cars: Query<(&PlayerIntent, &mut LinearVelocity), With<LocalPlayer>>) {
    if !drives.0 {
        return;
    }
    for (intent, mut velocity) in &mut cars {
        let wanted = intent.move_dir * DRIVE;
        let now = velocity.0;
        velocity.0 += (wanted - now) * 0.1;
    }
}

fn keep(
    mut ended: MessageReader<OrderEnded>,
    mut suspended: MessageReader<OrderSuspended>,
    mut boosted: MessageReader<Boosted>,
    mut outcomes: ResMut<Outcomes>,
    mut waited: ResMut<Suspended>,
    mut boosts: ResMut<Boosts>,
) {
    outcomes.0.extend(ended.read().map(|e| (e.id, e.outcome)));
    waited.0.extend(suspended.read().map(|s| s.id));
    boosts.0.extend(boosted.read().copied());
}

fn smart_settings(scheme: ControlScheme) -> Settings {
    let mut s = Settings::default();
    s.control_scheme = scheme;
    s
}

/// A Smart app on a bare map with the real accelerator, `hz` fixed steps a
/// second.
fn app_with(scheme: ControlScheme, hz: f64) -> App {
    let bare = MapData::parse(
        r#"<XnaContent><Asset Type="GameLibrary.MapData"><Name>T</Name><Scale>32</Scale>
        <CharMapDictionary>*:#FFFF0000;.:#100000A0</CharMapDictionary><CharMap>
.
</CharMap></Asset></XnaContent>"#,
    )
    .unwrap();
    let grid = MapGrid::build(&bare, None);
    let light = tilerider::light::bake::LightMap::bake(&bare, &grid, &tilerider::light::raster::Mask::from_alpha(1, 1, &[255; 4]), &[]);
    let actions = bare.actions.clone();
    let loaded = LoadedMap { data: bare, grid, light, cell: CellSize::from_map_scale(64.0), cars: default(), list: default(), sprites: default() };
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        TransformPlugin,
        PhysicsPlugins::default(),
        ActionsPlugin,
        OrdersPlugin,
        AssistPlugin,
        PlayerBrainPlugin,
        BehaviorPlugin::for_tree(player_ai).in_schedule(FixedUpdate).tick_mode(tick_mode),
    ))
    .insert_resource(Gravity(Vec2::ZERO))
    .insert_resource(Time::<Fixed>::from_hz(hz))
    .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(DT)))
    .add_message::<Explosion>()
    .add_message::<Boosted>()
    .add_message::<Ready>()
    .init_resource::<Variables>()
    .insert_resource(CurrentActions(actions))
    .insert_resource(loaded)
    .insert_resource(smart_settings(scheme))
    .insert_resource(Pushed::default())
    .insert_resource(Outcomes::default())
    .insert_resource(Suspended::default())
    .insert_resource(Boosts::default())
    .insert_resource(Drives::default())
    .insert_resource(Works(true))
    .add_systems(PreUpdate, devices.before(AssistSystems))
    .add_systems(Last, keep)
    .add_systems(
        FixedUpdate,
        (
            drive.before(BehaviorSystems),
            gather_blackboards.after(OrderSystems).after(cancel_on_manual).before(BehaviorSystems),
            gather_things.after(gather_blackboards).before(BehaviorSystems),
            use_accelerators.after(PlayerBrainSystems).run_if(|works: Res<Works>| works.0),
        ),
    );
    app.finish();
    app.cleanup();
    app.update();
    app
}

fn smart_app() -> App {
    app_with(ControlScheme::Smart, 60.0)
}

/// The player's car at the origin facing right; `accelerator` gives it the gadget.
fn player(app: &mut App, accelerator: bool) -> Entity {
    let car = app
        .world_mut()
        .spawn((
            LocalPlayer,
            PlayerIntent::default(),
            RigidBody::Kinematic,
            Collider::rectangle(1.0, 1.0),
            Position(Vec2::ZERO),
            Rotation::radians(0.0),
            LinearVelocity::default(),
            Team(0),
            Health::full(100),
            AutoAimVisible(true),
            CarRadius(1.0),
            PlayerEnergy::default(),
        ))
        .id();
    if accelerator {
        app.world_mut().entity_mut(car).insert(Accelerator::new());
    }
    // The brain and its tree come with the assist.
    app.update();
    car
}

fn enemy_at(app: &mut App, at: Vec2) -> Entity {
    app.world_mut().spawn((Team(1), Position(at), AutoAimVisible(true), CarRadius(1.0), Health::full(10))).id()
}

fn crate_at(app: &mut App, at: Vec2) -> Entity {
    app.world_mut().spawn((RigidBody::Kinematic, Collider::rectangle(1.0, 1.0), Position(at), Linkable)).id()
}

fn command(app: &mut App, car: Entity, command: PlayerCommand) {
    app.world_mut().resource_mut::<Messages<Commanded>>().write(Commanded { car, command });
}

fn tap(app: &mut App, at: Vec2) -> Vec<PlayerCommand> {
    app.world_mut().resource_mut::<Messages<Tapped>>().write(Tapped { ground: at });
    app.update();
    app.world_mut().resource_mut::<Messages<Commanded>>().drain().map(|c| c.command).collect()
}

fn run(app: &mut App, secs: f32) {
    for _ in 0..(secs / DT).round() as usize {
        app.update();
    }
}

fn assist(app: &App, car: Entity) -> Assist {
    app.world().get::<Assist>(car).unwrap().clone()
}

fn velocity(app: &App, car: Entity) -> Vec2 {
    app.world().get::<LinearVelocity>(car).unwrap().0
}

fn pos(app: &App, car: Entity) -> Vec2 {
    app.world().get::<Position>(car).unwrap().0
}

fn intent(app: &App, car: Entity) -> PlayerIntent {
    *app.world().get::<PlayerIntent>(car).unwrap()
}

fn energy(app: &App, car: Entity) -> f32 {
    app.world().get::<PlayerEnergy>(car).unwrap().0.current
}

/// The orders the car holds, first to last.
fn orders(app: &App, car: Entity) -> Vec<Order> {
    app.world().get::<OrderQueue>(car).map_or(vec![], |q| q.iter().copied().collect())
}

/// Whether the car has a boost in hand, as the ring and the refusal see it.
fn in_hand(app: &App, car: Entity) -> bool {
    app.world().get::<OrderQueue>(car).is_some_and(boosting)
}

/// The id of the boost the car holds.
fn the_boost(app: &App, car: Entity) -> OrderId {
    let held: Vec<_> = orders(app, car).into_iter().filter(|o| o.kind == OrderKind::Boost).collect();
    assert_eq!(held.len(), 1, "{:?}", orders(app, car));
    held[0].id
}

/// The order in hand (the first, not a side order).
fn in_line(app: &App, car: Entity) -> Option<Order> {
    app.world().get::<OrderQueue>(car).and_then(|q| q.peek().copied())
}

/// What ended since the last call.
fn outcomes(app: &mut App) -> Vec<(OrderId, OrderOutcome)> {
    std::mem::take(&mut app.world_mut().resource_mut::<Outcomes>().0)
}

fn boosts(app: &App) -> usize {
    app.world().resource::<Boosts>().0.len()
}

/// Runs until the car holds no boost, at most `secs`; the frames the
/// button was down, and whether it did end.
fn until_boosted(app: &mut App, car: Entity, secs: f32) -> (usize, bool) {
    let mut held = 0;
    for _ in 0..(secs / DT).round() as usize {
        app.update();
        if intent(app, car).gadget {
            held += 1;
        }
        if !in_hand(app, car) {
            return (held, true);
        }
    }
    (held, false)
}

#[test]
fn a_tap_on_the_own_car_is_a_boost_and_the_accelerator_fires_after_its_charge() {
    let mut app = smart_app();
    let car = player(&mut app, true);
    let sent = tap(&mut app, Vec2::new(0.4, -0.3));
    assert_eq!(sent, vec![PlayerCommand::Boost]);
    assert!(in_hand(&app, car), "the order is in the car's queue");
    let order = the_boost(&app, car);
    assert!(intent(&app, car).gadget, "and the brain holds the button in the very frame");
    let (mut held, ended) = until_boosted(&mut app, car, 1.0);
    held += 1;
    assert!(ended, "the boost ended");
    let held = held as f32 * DT;
    assert!(held >= CHARGE, "the button was held {held} s, the charge is {CHARGE}");
    assert!(held < CHARGE + 0.2, "and not much longer: {held}");
    assert_eq!(boosts(&app), 1);
    let v = velocity(&app, car);
    assert!((v - Vec2::new(SPEED, 0.0)).length() < 1e-3, "a full boost along the car: {v}");
    assert_eq!(energy(&app, car), 0.0, "the whole bar went");
    assert!(!intent(&app, car).gadget, "the button is up again");
    assert_eq!(outcomes(&mut app), [(order, OrderOutcome::Done)]);
    // And only once: nothing is held on the next frames.
    for _ in 0..30 {
        app.update();
        assert!(!intent(&app, car).gadget);
    }
    assert_eq!(boosts(&app), 1, "no second boost");
    assert!(orders(&app, car).is_empty());
}

#[test]
fn a_boost_is_a_side_order_of_the_players_carried_out_beside_the_queue() {
    let mut app = smart_app();
    let car = player(&mut app, true);
    command(&mut app, car, PlayerCommand::Boost);
    app.update();
    let held = orders(&app, car);
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].kind, OrderKind::Boost);
    assert_eq!(held[0].source, OrderSource::Player);
    assert_eq!(held[0].removal, OrderType::RemoveOnTry, "a try that fails is the end of it");
    assert!(in_line(&app, car).is_none(), "it is no order in hand");
    assert!(app.world().get::<AiBlackboard>(car).unwrap().order_queue.peek_alongside().is_some(), "the tree sees it");
    // No aim, no look, no stick: only the button.
    let i = intent(&app, car);
    assert!(i.gadget && i.gadget_dir.is_none() && i.gadget_at.is_none());
    assert_eq!((i.look, i.move_dir), (Vec2::ZERO, Vec2::ZERO));
}

#[test]
fn without_a_whole_bar_the_tap_does_nothing() {
    let mut app = smart_app();
    let car = player(&mut app, true);
    app.world_mut().get_mut::<PlayerEnergy>(car).unwrap().0.current = 0.4;
    // The gadget notices the bar in its next fixed step.
    run(&mut app, 0.05);
    let sent = tap(&mut app, Vec2::ZERO);
    assert_eq!(sent, vec![PlayerCommand::Boost], "the tap is a boost; the assist refuses it");
    assert!(orders(&app, car).is_empty(), "no order is given");
    for _ in 0..30 {
        app.update();
        assert!(!intent(&app, car).gadget);
    }
    assert!(velocity(&app, car).length() < 1e-3, "not even a fizzle");
    assert!(outcomes(&mut app).is_empty());
}

#[test]
fn a_boost_order_that_finds_the_gadget_not_ready_fails_and_writes_nothing() {
    let mut app = smart_app();
    let car = player(&mut app, true);
    app.world_mut().get_mut::<PlayerEnergy>(car).unwrap().0.current = 0.4;
    run(&mut app, 0.05);
    // Not by the tap (it would refuse): an order given straight to the queue.
    let id = app.world_mut().resource_mut::<OrderIds>().allocate();
    app.world_mut().write_message(OrderCommand::Give(GiveOrder {
        car,
        order: OrderKind::Boost,
        removal: OrderType::RemoveOnTry,
        source: OrderSource::Player,
        id,
        mode: OrderMode::Queue,
    }));
    for _ in 0..10 {
        app.update();
        assert!(!intent(&app, car).gadget, "the button is never held");
    }
    assert_eq!(outcomes(&mut app), [(id, OrderOutcome::Failed)]);
    assert!(orders(&app, car).is_empty());
    assert!(velocity(&app, car).length() < 1e-3, "not even a fizzle");
}

#[test]
fn a_boost_order_for_a_car_with_no_accelerator_fails_at_once() {
    let mut app = smart_app();
    let car = player(&mut app, false);
    let id = app.world_mut().resource_mut::<OrderIds>().allocate();
    app.world_mut().write_message(OrderCommand::Give(GiveOrder {
        car,
        order: OrderKind::Boost,
        removal: OrderType::RemoveOnTry,
        source: OrderSource::Player,
        id,
        mode: OrderMode::Queue,
    }));
    run(&mut app, 0.2);
    assert_eq!(outcomes(&mut app), [(id, OrderOutcome::Failed)]);
    assert!(!intent(&app, car).gadget);
    // The command is refused before it gets that far.
    command(&mut app, car, PlayerCommand::Boost);
    run(&mut app, 0.2);
    assert!(orders(&app, car).is_empty());
}

#[test]
fn a_device_holding_the_button_is_not_fought() {
    let mut app = smart_app();
    let car = player(&mut app, true);
    tap(&mut app, Vec2::ZERO);
    let order = the_boost(&app, car);
    app.world_mut().resource_mut::<Pushed>().gadget = true;
    // The step that sees the hand ends the job, the next one the order.
    run(&mut app, 0.05);
    assert!(!in_hand(&app, car), "the player's own press ends the job");
    assert_eq!(outcomes(&mut app), [(order, OrderOutcome::Failed)]);
    // The button is the hand's, for as long as it holds it, and the brain
    // does not take it up again.
    for _ in 0..30 {
        app.update();
        assert!(intent(&app, car).gadget, "the hand holds it");
    }
    assert!(!app.world().get::<AiBlackboard>(car).unwrap().player.hand, "the brain's hand is off");
    app.world_mut().resource_mut::<Pushed>().gadget = false;
    run(&mut app, 0.3);
    assert!(!intent(&app, car).gadget, "and does not hold it when the hand lets go");
}

#[test]
fn a_hand_that_holds_the_button_from_the_start_ends_the_boost_with_nothing_written() {
    let mut app = smart_app();
    let car = player(&mut app, true);
    app.world_mut().resource_mut::<Pushed>().gadget = true;
    command(&mut app, car, PlayerCommand::Boost);
    run(&mut app, 0.05);
    // The hand's press is the car's; the order ends at once.
    assert!(!in_hand(&app, car));
    let ended = outcomes(&mut app);
    assert_eq!(ended.len(), 1);
    assert_eq!(ended[0].1, OrderOutcome::Failed);
    assert!(!app.world().get::<AiBlackboard>(car).unwrap().player.hand);
}

#[test]
fn a_car_without_an_accelerator_gets_no_boost_and_keeps_its_lock() {
    let mut app = smart_app();
    let car = player(&mut app, false);
    let foe = enemy_at(&mut app, Vec2::new(30.0, 0.0));
    app.world_mut().write_message(Commanded { car, command: PlayerCommand::LockTarget(foe) });
    app.update();
    app.world_mut().resource_mut::<Messages<Commanded>>().drain().for_each(drop);
    let sent = tap(&mut app, Vec2::new(0.2, 0.2));
    assert!(sent.is_empty(), "{sent:?}");
    assert_eq!(assist(&app, car).lock, Some(foe), "the lock is not cleared");
    assert!(orders(&app, car).is_empty());
}

#[test]
fn the_own_car_wins_only_as_the_nearest_pick() {
    let mut app = smart_app();
    let car = player(&mut app, true);
    let foe = enemy_at(&mut app, Vec2::new(1.4, 0.0));
    // Nearer the enemy: the lock; nearer the own car: the boost.
    assert_eq!(tap(&mut app, Vec2::new(1.3, 0.0)), vec![PlayerCommand::LockTarget(foe)]);
    assert_eq!(tap(&mut app, Vec2::new(0.3, 0.0)), vec![PlayerCommand::Boost]);
    assert_eq!(tap(&mut app, Vec2::new(0.69, 0.0)), vec![PlayerCommand::Boost]);
    assert_eq!(tap(&mut app, Vec2::new(0.7, 0.0)), vec![PlayerCommand::LockTarget(foe)], "equally near: the gun first");
    assert_eq!(tap(&mut app, Vec2::new(0.8, 0.0)), vec![PlayerCommand::LockTarget(foe)]);
    let _ = car;
}

#[test]
fn a_tap_beyond_the_own_car_is_the_ground() {
    let mut app = smart_app();
    let car = player(&mut app, true);
    let sent = tap(&mut app, Vec2::new(5.0, 0.0));
    assert_eq!(sent, vec![PlayerCommand::ClearTarget]);
    assert!(orders(&app, car).is_empty());
}

#[test]
fn with_a_magnet_the_own_car_gives_up_a_pending_job_and_otherwise_does_nothing() {
    let mut app = smart_app();
    let car = player(&mut app, false);
    app.world_mut().entity_mut(car).insert(Magnet::new(Vec2::ZERO));
    let foe = enemy_at(&mut app, Vec2::new(30.0, 0.0));
    app.world_mut().write_message(Commanded { car, command: PlayerCommand::LockTarget(foe) });
    app.update();
    app.world_mut().resource_mut::<Messages<Commanded>>().drain().for_each(drop);
    assert!(tap(&mut app, Vec2::ZERO).is_empty(), "nothing pending: ignored");
    assert_eq!(assist(&app, car).lock, Some(foe));
    // A grab pending (the cargo is out of reach): the player's cargo order in
    // the car's queue.
    let cargo = crate_at(&mut app, Vec2::new(20.0, 0.0));
    command(&mut app, car, PlayerCommand::Grab(cargo));
    run(&mut app, 0.2);
    let pending = app.world().get::<OrderQueue>(car).and_then(cargo_order);
    assert_eq!(pending, Some(CargoOrder::Grab(cargo)));
    assert_eq!(tap(&mut app, Vec2::ZERO), vec![PlayerCommand::CancelCargo]);
    run(&mut app, 0.1);
    assert!(app.world().get::<OrderQueue>(car).and_then(cargo_order).is_none(), "the pending job is given up");
    assert_eq!(assist(&app, car).lock, Some(foe));
}

#[test]
fn classic_has_no_taps_and_no_boost() {
    let mut app = app_with(ControlScheme::Classic, 60.0);
    let car = player(&mut app, true);
    assert!(app.world().get::<Assist>(car).is_none());
    let sent = tap(&mut app, Vec2::ZERO);
    assert!(sent.is_empty());
    run(&mut app, 0.5);
    assert!(velocity(&app, car).length() < 1e-3);
    assert!(app.world().get::<Assist>(car).is_none());
    assert!(orders(&app, car).is_empty());
}

#[test]
fn a_second_boost_is_not_given_while_one_is_in_hand() {
    let mut app = smart_app();
    let car = player(&mut app, true);
    command(&mut app, car, PlayerCommand::Boost);
    app.update();
    let first = the_boost(&app, car);
    // The same tap again, a few frames into the hold.
    run(&mut app, 0.05);
    command(&mut app, car, PlayerCommand::Boost);
    app.update();
    assert_eq!(the_boost(&app, car), first, "the one in hand is not replaced, nor another queued");
    let (_, ended) = until_boosted(&mut app, car, 1.0);
    assert!(ended);
    assert_eq!(outcomes(&mut app), [(first, OrderOutcome::Done)]);
    assert_eq!(boosts(&app), 1);
}

// ---- beside a drive or a grab ----

/// A drive to a point of the map `x` units ahead, which the car drives at as
/// its stick says.
fn go_to(app: &mut App, car: Entity, x: f32) -> OrderId {
    app.world_mut().resource_mut::<Drives>().0 = true;
    command(app, car, PlayerCommand::GoTo(Vec2::new(x, 0.0)));
    app.update();
    let drive = in_line(app, car).expect("the drive is in hand");
    assert_eq!(drive.kind, OrderKind::Move { to: Vec2::new(x, 0.0) });
    drive.id
}

#[test]
fn a_boost_during_a_goto_keeps_the_goto_and_the_car_keeps_driving() {
    let mut app = smart_app();
    let car = player(&mut app, true);
    let drive = go_to(&mut app, car, 60.0);
    run(&mut app, 0.5);
    assert!(going_to(app.world().get::<OrderQueue>(car).unwrap()).is_some());
    let before = pos(&app, car).x;
    assert!(intent(&app, car).move_dir.length() > 0.9, "driving");
    outcomes(&mut app);
    command(&mut app, car, PlayerCommand::Boost);
    // Every frame of the boost: the drive is the order in hand and the stick
    // is the brain's, never let go (the gadget's end clears no stick).
    let mut worked = false;
    for _ in 0..90 {
        app.update();
        assert_eq!(in_line(&app, car).map(|o| o.id), Some(drive), "the go-to is still the order in hand");
        assert!(intent(&app, car).move_dir.length() > 0.9, "the stick is still pushed: {:?}", intent(&app, car).move_dir);
        worked |= boosts(&app) > 0;
        if !in_hand(&app, car) {
            break;
        }
    }
    assert!(worked && !in_hand(&app, car), "the boost worked and is over");
    let ended = outcomes(&mut app);
    assert_eq!(ended.len(), 1, "{ended:?}");
    assert_eq!(ended[0].1, OrderOutcome::Done, "the boost is done, the drive neither superseded nor suspended");
    assert!(app.world().resource::<Suspended>().0.is_empty());
    assert!(going_to(app.world().get::<OrderQueue>(car).unwrap()).is_some(), "the drive is in the queue still");
    assert!(pos(&app, car).x > before + 1.0, "and the car went on");
    assert!(velocity(&app, car).x > DRIVE, "faster for the boost");
    // And it arrives, as it would have.
    run(&mut app, 20.0);
    assert!(pos(&app, car).distance(Vec2::new(60.0, 0.0)) < 8.0, "{:?}", pos(&app, car));
    let done: Vec<_> = outcomes(&mut app).into_iter().filter(|(id, _)| *id == drive).collect();
    assert_eq!(done, [(drive, OrderOutcome::Done)], "the drive's own end");
}

#[test]
fn a_goto_given_during_a_boost_does_not_drop_it() {
    let mut app = smart_app();
    let car = player(&mut app, true);
    command(&mut app, car, PlayerCommand::Boost);
    run(&mut app, 0.1);
    let boost = the_boost(&app, car);
    assert!(intent(&app, car).gadget);
    // A drive replaces nothing of the boost, and the button stays down.
    let drive = go_to(&mut app, car, 60.0);
    assert!(intent(&app, car).gadget, "the button is still held");
    assert_eq!(the_boost(&app, car), boost);
    let (_, ended) = until_boosted(&mut app, car, 1.0);
    assert!(ended);
    assert_eq!(boosts(&app), 1, "it worked once, in full");
    let got = outcomes(&mut app);
    assert_eq!(got, [(boost, OrderOutcome::Done)]);
    assert_eq!(in_line(&app, car).map(|o| o.id), Some(drive));
    // A second drive supersedes the first, as ever, with no boost to touch.
    let second = go_to(&mut app, car, 40.0);
    assert_eq!(outcomes(&mut app), [(drive, OrderOutcome::Superseded)]);
    assert_eq!(in_line(&app, car).map(|o| o.id), Some(second));
}

#[test]
fn a_new_goto_during_a_boost_supersedes_the_drive_and_not_the_boost() {
    let mut app = smart_app();
    let car = player(&mut app, true);
    let first = go_to(&mut app, car, 60.0);
    command(&mut app, car, PlayerCommand::Boost);
    run(&mut app, 0.1);
    let boost = the_boost(&app, car);
    outcomes(&mut app);
    let second = go_to(&mut app, car, 40.0);
    assert_eq!(outcomes(&mut app), [(first, OrderOutcome::Superseded)]);
    assert_eq!(the_boost(&app, car), boost, "the boost goes on");
    assert!(intent(&app, car).gadget);
    let (_, ended) = until_boosted(&mut app, car, 1.0);
    assert!(ended);
    assert_eq!(outcomes(&mut app), [(boost, OrderOutcome::Done)]);
    assert_eq!(in_line(&app, car).map(|o| o.id), Some(second));
}

#[test]
fn cancel_goto_gives_up_the_drive_and_leaves_the_boost() {
    let mut app = smart_app();
    let car = player(&mut app, true);
    let drive = go_to(&mut app, car, 60.0);
    command(&mut app, car, PlayerCommand::Boost);
    run(&mut app, 0.1);
    let boost = the_boost(&app, car);
    outcomes(&mut app);
    command(&mut app, car, PlayerCommand::CancelGoTo);
    app.update();
    assert_eq!(outcomes(&mut app), [(drive, OrderOutcome::Cancelled)]);
    assert_eq!(the_boost(&app, car), boost);
    assert!(intent(&app, car).gadget, "the button is still held");
    let (_, ended) = until_boosted(&mut app, car, 1.0);
    assert!(ended);
    assert_eq!(boosts(&app), 1);
    assert_eq!(outcomes(&mut app), [(boost, OrderOutcome::Done)]);
}

#[test]
fn a_boost_beside_a_pending_grab_leaves_the_grab() {
    let mut app = smart_app();
    // A car with both gadgets, for the test only: the grab waits out of
    // reach, the button is the boost's.
    let car = player(&mut app, true);
    app.world_mut().entity_mut(car).insert(Magnet::new(Vec2::ZERO));
    let cargo = crate_at(&mut app, Vec2::new(30.0, 0.0));
    command(&mut app, car, PlayerCommand::Grab(cargo));
    run(&mut app, 0.1);
    let grab = in_line(&app, car).expect("a grab in hand");
    assert_eq!(grab.kind, OrderKind::GrabCargo { cargo });
    outcomes(&mut app);
    command(&mut app, car, PlayerCommand::Boost);
    app.update();
    let boost = the_boost(&app, car);
    assert_eq!(in_line(&app, car).map(|o| o.id), Some(grab.id), "the grab is still the order in hand");
    let (_, ended) = until_boosted(&mut app, car, 1.0);
    assert!(ended);
    assert_eq!(outcomes(&mut app), [(boost, OrderOutcome::Done)]);
    assert_eq!(app.world().get::<OrderQueue>(car).and_then(cargo_order), Some(CargoOrder::Grab(cargo)), "the grab still waits");
    assert!(app.world().resource::<Suspended>().0.is_empty());
    // A new grab during a boost leaves the boost too.
    app.world_mut().get_mut::<PlayerEnergy>(car).unwrap().0.current = 1.0;
    run(&mut app, 0.1);
    command(&mut app, car, PlayerCommand::Boost);
    run(&mut app, 0.1);
    let boost = the_boost(&app, car);
    let other = crate_at(&mut app, Vec2::new(-30.0, 0.0));
    command(&mut app, car, PlayerCommand::Grab(other));
    app.update();
    assert_eq!(the_boost(&app, car), boost);
    assert!(outcomes(&mut app).iter().all(|(id, outcome)| *id != boost || *outcome == OrderOutcome::Done));
}

#[test]
fn a_manual_stick_does_not_end_a_boost() {
    let mut app = smart_app();
    let car = player(&mut app, true);
    command(&mut app, car, PlayerCommand::Boost);
    run(&mut app, 0.1);
    let boost = the_boost(&app, car);
    app.world_mut().resource_mut::<Pushed>().stick = Vec2::new(0.0, -0.5);
    app.update();
    assert_eq!(the_boost(&app, car), boost);
    assert_eq!(intent(&app, car).move_dir, Vec2::new(0.0, -0.5), "the hand's stick, untouched");
    assert!(intent(&app, car).gadget, "the button is still held");
    let (_, ended) = until_boosted(&mut app, car, 1.0);
    assert!(ended);
    assert_eq!(intent(&app, car).move_dir, Vec2::new(0.0, -0.5), "and still the hand's at the gadget's end");
    assert_eq!(outcomes(&mut app), [(boost, OrderOutcome::Done)]);
}

#[test]
fn a_manual_stick_cancels_the_drive_and_leaves_the_boost() {
    let mut app = smart_app();
    let car = player(&mut app, true);
    let drive = go_to(&mut app, car, 60.0);
    command(&mut app, car, PlayerCommand::Boost);
    run(&mut app, 0.1);
    let boost = the_boost(&app, car);
    outcomes(&mut app);
    app.world_mut().resource_mut::<Pushed>().stick = Vec2::new(0.0, -0.5);
    app.update();
    assert_eq!(outcomes(&mut app), [(drive, OrderOutcome::Cancelled)]);
    assert_eq!(the_boost(&app, car), boost);
    let (_, ended) = until_boosted(&mut app, car, 1.0);
    assert!(ended);
    assert_eq!(outcomes(&mut app), [(boost, OrderOutcome::Done)]);
}

// ---- how a boost ends otherwise ----

#[test]
fn clearing_the_orders_ends_a_boost_in_flight_and_lets_go_of_the_button() {
    let mut app = smart_app();
    let car = player(&mut app, true);
    command(&mut app, car, PlayerCommand::Boost);
    run(&mut app, 0.1);
    let boost = the_boost(&app, car);
    assert!(intent(&app, car).gadget);
    outcomes(&mut app);
    app.world_mut().write_message(OrderCommand::Clear(ClearOrders { car }));
    run(&mut app, 0.05);
    assert_eq!(outcomes(&mut app), [(boost, OrderOutcome::Cleared)]);
    assert!(!intent(&app, car).gadget, "the button is let go");
    run(&mut app, 0.5);
    assert!(!intent(&app, car).gadget);
    assert_eq!(boosts(&app), 0, "the gadget did not work: it was let go before its charge");
    assert_eq!(energy(&app, car), 1.0);
}

#[test]
fn a_car_nobody_drives_has_its_boost_cancelled() {
    let mut app = smart_app();
    let car = player(&mut app, true);
    command(&mut app, car, PlayerCommand::Boost);
    run(&mut app, 0.1);
    let boost = the_boost(&app, car);
    assert!(intent(&app, car).gadget);
    outcomes(&mut app);
    app.world_mut().entity_mut(car).insert(NoInput);
    app.update();
    assert_eq!(outcomes(&mut app), [(boost, OrderOutcome::Cancelled)]);
    assert!(!intent(&app, car).gadget, "the button is let go");
    run(&mut app, 0.5);
    assert!(!intent(&app, car).gadget);
    assert_eq!(boosts(&app), 0);
}

#[test]
fn a_car_that_dies_with_the_button_held_has_its_boost_cancelled() {
    let mut app = smart_app();
    let car = player(&mut app, true);
    command(&mut app, car, PlayerCommand::Boost);
    run(&mut app, 0.1);
    let boost = the_boost(&app, car);
    outcomes(&mut app);
    app.world_mut().get_mut::<Health>(car).unwrap().hp = 0;
    app.update();
    assert_eq!(outcomes(&mut app), [(boost, OrderOutcome::Cancelled)]);
    assert!(!in_hand(&app, car));
}

#[test]
fn a_dead_car_is_given_no_boost() {
    let mut app = smart_app();
    let car = player(&mut app, true);
    app.world_mut().get_mut::<Health>(car).unwrap().hp = 0;
    command(&mut app, car, PlayerCommand::Boost);
    run(&mut app, 0.2);
    assert!(orders(&app, car).is_empty());
    assert!(!intent(&app, car).gadget);
}

#[test]
fn a_gadget_that_never_answers_is_let_go_and_cancelled_after_the_longest_hold() {
    let mut app = smart_app();
    app.insert_resource(Works(false));
    let car = player(&mut app, true);
    command(&mut app, car, PlayerCommand::Boost);
    app.update();
    let boost = the_boost(&app, car);
    let mut held = 0.0;
    let mut cancelled = false;
    for _ in 0..((HOLD_MAX / DT) as usize + 20) {
        if intent(&app, car).gadget {
            held += DT;
        }
        cancelled |= intent(&app, car).gadget_cancel;
        if !in_hand(&app, car) {
            break;
        }
        app.update();
    }
    cancelled |= intent(&app, car).gadget_cancel;
    assert!((held - HOLD_MAX).abs() < 0.1, "held {held} s, the longest is {HOLD_MAX}");
    assert!(cancelled, "the gadget was cancelled (nothing here takes the flag)");
    assert!(!intent(&app, car).gadget);
    assert_eq!(outcomes(&mut app), [(boost, OrderOutcome::Failed)]);
}

#[test]
fn a_car_that_loses_its_accelerator_while_the_order_runs_ends_it() {
    let mut app = smart_app();
    app.insert_resource(Works(false));
    let car = player(&mut app, true);
    command(&mut app, car, PlayerCommand::Boost);
    run(&mut app, 0.1);
    let boost = the_boost(&app, car);
    outcomes(&mut app);
    app.world_mut().entity_mut(car).remove::<Accelerator>();
    run(&mut app, 0.1);
    assert_eq!(outcomes(&mut app), [(boost, OrderOutcome::Failed)]);
    assert!(!in_hand(&app, car));
}

#[test]
fn the_brains_button_stays_in_frames_with_no_fixed_step() {
    // 30 steps a second, 60 frames: every other frame has none, and the
    // devices let the button go every frame.
    let mut app = app_with(ControlScheme::Smart, 30.0);
    let car = player(&mut app, true);
    command(&mut app, car, PlayerCommand::Boost);
    for frame in 0..8 {
        app.update();
        let i = intent(&app, car);
        assert!(i.gadget, "frame {frame}: the button is down");
        assert!(i.gadget_dir.is_none() && i.gadget_at.is_none(), "frame {frame}: with no aim");
        assert_eq!(i.look, Vec2::ZERO, "frame {frame}: and no look");
    }
    let (_, ended) = until_boosted(&mut app, car, 1.5);
    assert!(ended);
    assert_eq!(boosts(&app), 1);
    assert!(!intent(&app, car).gadget);
}

#[test]
fn the_fire_reflex_aims_and_fires_while_the_brain_holds_the_boost_button() {
    // Step 6: the gun is a lane of the brain beside the boost's (a side
    // order): the button is the boost's, the aim and the trigger the reflex's;
    // the camera does not lean while the button is down (a boost has no aim to
    // lean along), as before.
    let mut app = smart_app();
    let car = player(&mut app, true);
    let gun = Weapon::new(Kind::Minigun, MINIGUN, Vec2::ZERO, Vec2::ONE, true, &mut SmallRng::seed_from_u64(1));
    app.world_mut().entity_mut(car).insert(gun);
    app.world_mut().get_mut::<Weapon>(car).unwrap().direction = std::f32::consts::FRAC_PI_2;
    let foe = enemy_at(&mut app, Vec2::new(0.0, 12.0));
    command(&mut app, car, PlayerCommand::LockTarget(foe));
    run(&mut app, 0.1);
    command(&mut app, car, PlayerCommand::Boost);
    let mut held = 0;
    for frame in 0..8 {
        app.update();
        let i = intent(&app, car);
        if !i.gadget {
            continue;
        }
        held += 1;
        assert!(i.aim_dir.distance(Vec2::Y) < 1e-4, "frame {frame}: the gun is on the enemy while the button is down: {i:?}");
        assert!(i.fire, "frame {frame}: and fires");
        assert_eq!(i.look, Vec2::ZERO, "frame {frame}: no lean under the button");
    }
    assert!(held >= 3, "the boost's button was held for a while: {held}");
}
