//! The player's car in the brain (`docs/plans/AI_COMPOSITION.md`, step 3):
//! its blackboard while the Smart scheme is on, the places that took a
//! blackboard for an AI car's leaving it be, and the manual-stick mask
//! (a hand on the stick drops what the brain writes to the movement and ends
//! the player's orders that drive; aim and fire go on; a hand on the
//! gadget's button wins).
//!
//! The app is the real chain: the assist's `sync_assist` and
//! `note_manual_input` in `PreUpdate`, and in the fixed step the real
//! `apply_orders`, `gather_blackboards`, `gather_things`, `carry_out` and the
//! player brain's own systems; only the devices (what a hand pushes) and the
//! tree (an `Orders` put on the car) are the test's.

use std::time::Duration;

use avian2d::prelude::{LinearVelocity, Physics, Position, RigidBody, Rotation};
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use flatbt_bevy::prelude::BehaviorSystems;
use tilerider::actions::{ActionsPlugin, CurrentActions, run};
use tilerider::ai::order_queue::OrdersPlugin;
use tilerider::ai::player::{
    Channel, EnergyView, Flags, Manual, PlayerBrainPlugin, cancel_on_manual, masked, masks_movement, write_orders,
};
use tilerider::ai::{
    AiBlackboard, GadgetButton, GiveOrder, OrderCommand, OrderEnded, OrderId, OrderIds, OrderKind, OrderMode, OrderOutcome, OrderQueue,
    OrderResumed, OrderSource, OrderSystems, Orders, PlayerBrain, carry_out, gather_blackboards, gather_things,
};
use tilerider::assist::{Assist, AssistPlugin};
use tilerider::car::CarRadius;
use tilerider::car::control::{AutoAimVisible, Team};
use tilerider::content::actions::defs::OrderType;
use tilerider::content::map::MapData;
use tilerider::controls::{LocalPlayer, PlayerIntent};
use tilerider::explosion::Health;
use tilerider::game::{LoadedMap, MapId};
use tilerider::gadget::Magnet;
use tilerider::map::grid::MapGrid;
use tilerider::settings::{ControlScheme, Settings};
use tilerider::units::CellSize;
use tilerider::weapon::PlayerEnergy;

const DT: f32 = 1.0 / 60.0;

fn id(n: u32) -> Entity {
    Entity::from_raw_u32(n).expect("an entity")
}

fn mv(x: f32) -> OrderKind {
    OrderKind::Move { to: Vec2::new(x, 0.0) }
}

// ---- the rule (plain values) ----

#[test]
fn a_manual_stick_masks_the_orders_that_drive_and_no_others() {
    let kinds = [
        (mv(1.0), true),
        // The cargo orders work the magnet: the player drives to them
        // (`GrabByHand`, `DropByHand`), a stick is no end to them.
        (OrderKind::MoveCargo { cargo: id(7), to: Vec2::ZERO, radius: 1.0, drop_at: None }, false),
        (OrderKind::PressButton { button: id(8) }, true),
        (OrderKind::GrabCargo { cargo: id(7) }, false),
        // A side order works the gadget's button beside the drive.
        (OrderKind::Boost, false),
    ];
    for (kind, drives) in kinds {
        assert_eq!(masks_movement(true, kind), drives, "{kind:?} by hand");
        assert!(!masks_movement(false, kind), "{kind:?} with no hand");
    }
}

#[test]
fn the_mask_takes_the_movement_to_a_hand_on_the_stick_and_the_gadget_to_a_hand_on_its_button() {
    let none = Manual::default();
    let stick = Manual { stick: true, gadget: false, fire: false };
    let button = Manual { stick: false, gadget: true, fire: false };
    for channel in [Channel::Movement, Channel::Aim, Channel::Fire, Channel::Gadget] {
        assert!(!masked(none, channel), "{channel:?}: no hand");
    }
    assert!(masked(stick, Channel::Movement));
    assert!(!masked(stick, Channel::Gadget));
    assert!(masked(button, Channel::Gadget));
    assert!(!masked(button, Channel::Movement));
    for manual in [stick, button, Manual { stick: true, gadget: true, fire: false }] {
        assert!(!masked(manual, Channel::Aim), "aiming is never masked");
        assert!(!masked(manual, Channel::Fire), "firing is never masked");
    }
}

fn driving() -> Orders {
    Orders { move_dir: Some(Vec2::X), aim_dir: Some(Vec2::Y), fire: true, ..default() }
}

#[test]
fn with_no_hand_the_brains_writes_go_into_the_intent() {
    let mut intent = PlayerIntent::default();
    write_orders(&mut intent, &driving(), Manual::default(), Flags::default());
    assert_eq!((intent.move_dir, intent.aim_dir, intent.fire, intent.fire_accurate), (Vec2::X, Vec2::Y, true, true));
}

#[test]
fn a_hand_on_the_stick_drops_the_movement_and_keeps_the_aim_and_the_fire() {
    let hand = Vec2::new(0.0, -1.0);
    let mut intent = PlayerIntent { move_dir: hand, ..default() };
    write_orders(&mut intent, &driving(), Manual { stick: true, gadget: false, fire: false }, Flags::default());
    assert_eq!(intent.move_dir, hand, "the hand's stick stands");
    assert_eq!((intent.aim_dir, intent.fire), (Vec2::Y, true));
    // An action that ended would let the stick go: not one a hand holds.
    let mut intent = PlayerIntent { move_dir: hand, ..default() };
    write_orders(&mut intent, &Orders::default(), Manual { stick: true, gadget: false, fire: false }, Flags { stick_cleared: true, ..default() });
    assert_eq!(intent.move_dir, hand);
    let mut intent = PlayerIntent { move_dir: Vec2::X, ..default() };
    write_orders(&mut intent, &Orders::default(), Manual::default(), Flags { stick_cleared: true, ..default() });
    assert_eq!(intent.move_dir, Vec2::ZERO, "with no hand it does");
}

#[test]
fn a_gadget_end_clears_the_stick_unless_a_hand_is_on_it() {
    let end = Orders { gadget: Some(GadgetButton::Release), ..default() };
    let mut intent = PlayerIntent { move_dir: Vec2::X, gadget: true, ..default() };
    write_orders(&mut intent, &end, Manual::default(), Flags::default());
    assert_eq!((intent.gadget, intent.move_dir), (false, Vec2::ZERO));
    let mut intent = PlayerIntent { move_dir: Vec2::X, gadget: true, ..default() };
    write_orders(&mut intent, &end, Manual { stick: true, gadget: false, fire: false }, Flags::default());
    assert_eq!((intent.gadget, intent.move_dir), (false, Vec2::X), "the button goes, the hand's stick stays");
}

#[test]
fn a_gadget_end_leaves_the_stick_the_brain_drives_with_in_the_same_step() {
    // A boost beside a drive: the button is let go, the drive is not.
    let end = Orders { gadget: Some(GadgetButton::Release), move_dir: Some(Vec2::Y), ..default() };
    let mut intent = PlayerIntent { move_dir: Vec2::X, gadget: true, ..default() };
    write_orders(&mut intent, &end, Manual::default(), Flags::default());
    assert_eq!((intent.gadget, intent.move_dir), (false, Vec2::Y));
    let mut intent = PlayerIntent { move_dir: Vec2::X, gadget: true, ..default() };
    write_orders(&mut intent, &end, Manual::default(), Flags { gadget_cancel: true, ..default() });
    assert_eq!((intent.gadget, intent.gadget_cancel, intent.move_dir), (false, true, Vec2::Y));
}

#[test]
fn a_hand_on_the_gadget_button_wins_over_the_brains_gadget_writes() {
    let hold = Orders { gadget: Some(GadgetButton::Hold), gadget_dir: Some(Vec2::Y), ..default() };
    let end = Orders { gadget: Some(GadgetButton::Release), ..default() };
    // No hand: the brain holds, aims, lets go and cancels.
    let mut intent = PlayerIntent::default();
    write_orders(&mut intent, &hold, Manual::default(), Flags::default());
    assert_eq!((intent.gadget, intent.gadget_dir), (true, Some(Vec2::Y)));
    write_orders(&mut intent, &Orders::default(), Manual::default(), Flags { gadget_cancel: true, ..default() });
    assert_eq!((intent.gadget, intent.gadget_cancel), (false, true));
    // A hand on the button: none of it.
    let held = Manual { stick: false, gadget: true, fire: false };
    let mut intent = PlayerIntent { gadget: true, gadget_at: Some(Vec2::ONE), ..default() };
    write_orders(&mut intent, &end, held, Flags { gadget_cancel: true, ..default() });
    assert_eq!((intent.gadget, intent.gadget_cancel, intent.gadget_at), (true, false, Some(Vec2::ONE)));
    let mut intent = PlayerIntent { gadget: true, ..default() };
    write_orders(&mut intent, &hold, held, Flags::default());
    assert_eq!(intent.gadget_dir, None, "it does not aim it either");
}

#[test]
fn the_brain_lowers_only_a_trigger_it_raised_itself() {
    let mut intent = PlayerIntent { fire: true, fire_accurate: true, ..default() };
    write_orders(&mut intent, &Orders::default(), Manual::default(), Flags::default());
    assert!(intent.fire && intent.fire_accurate, "a trigger the devices hold is not let go");
    let mut intent = PlayerIntent::default();
    write_orders(&mut intent, &Orders::default(), Manual::default(), Flags { pulled: true, ..default() });
    assert!(intent.fire && intent.fire_accurate, "`Fire!` of a thinking pass");
}

#[test]
fn a_held_trigger_is_raised_alone_and_an_accurate_pull_alone() {
    // The player's fire reflex: the trigger without the accurate pull, and the
    // pulse on its own beat; `fire` (the enemies') is both.
    let mut intent = PlayerIntent::default();
    write_orders(&mut intent, &Orders { held: true, ..default() }, Manual::default(), Flags::default());
    assert!(intent.fire && !intent.fire_accurate);
    let mut intent = PlayerIntent::default();
    write_orders(&mut intent, &Orders { accurate: true, ..default() }, Manual::default(), Flags::default());
    assert!(!intent.fire && intent.fire_accurate);
    let mut intent = PlayerIntent::default();
    write_orders(&mut intent, &Orders { fire: true, ..default() }, Manual::default(), Flags::default());
    assert!(intent.fire && intent.fire_accurate);
}

#[test]
fn the_trigger_the_brain_held_is_its_to_lower_unless_it_pulls_again_or_a_hand_holds_it() {
    let held = Flags { fire_held: true, ..default() };
    let raised = PlayerIntent { fire: true, ..default() };
    // Not pulled any more: lowered. The pulse is the gun's to take, not touched.
    let mut intent = PlayerIntent { fire: true, fire_accurate: true, ..default() };
    write_orders(&mut intent, &Orders::default(), Manual::default(), held);
    assert!(!intent.fire && intent.fire_accurate);
    // Pulled again: stays.
    let mut intent = raised;
    write_orders(&mut intent, &Orders { held: true, ..default() }, Manual::default(), held);
    assert!(intent.fire);
    // A hand holds it: never lowered, and neither does the mask touch it.
    let mut intent = raised;
    write_orders(&mut intent, &Orders::default(), Manual { fire: true, stick: true, ..default() }, held);
    assert!(intent.fire, "the player's own trigger");
    // It was not the brain's: left alone.
    let mut intent = raised;
    write_orders(&mut intent, &Orders::default(), Manual::default(), Flags::default());
    assert!(intent.fire);
}

#[test]
fn the_camera_leans_along_the_aim_unless_the_gadget_button_is_down_and_a_stick_masks_neither() {
    let look = Orders { aim_dir: Some(Vec2::Y), look: Some(Vec2::new(0.0, 0.5)), ..default() };
    let mut intent = PlayerIntent::default();
    write_orders(&mut intent, &look, Manual { stick: true, ..default() }, Flags::default());
    assert_eq!((intent.aim_dir, intent.look), (Vec2::Y, Vec2::new(0.0, 0.5)), "not masked by the stick");
    // A device holds the gadget: its aim is what the camera looks along.
    let mut intent = PlayerIntent { gadget: true, ..default() };
    write_orders(&mut intent, &look, Manual { gadget: true, ..default() }, Flags::default());
    assert_eq!((intent.aim_dir, intent.look), (Vec2::Y, Vec2::ZERO));
    // The brain holds it (a boost beside the gun): the same.
    let mut intent = PlayerIntent::default();
    write_orders(&mut intent, &Orders { gadget: Some(GadgetButton::Hold), ..look }, Manual::default(), Flags::default());
    assert_eq!((intent.gadget, intent.look), (true, Vec2::ZERO));
}

// ---- the app ----

/// What a hand pushes this frame.
#[derive(Resource, Default)]
struct Pushed {
    stick: Vec2,
    gadget: bool,
}

/// A frame as the devices leave it: the stick and the gadget's button are
/// what a hand pushes (the intent's other parts are the assist's and the
/// test's).
fn devices(pushed: Res<Pushed>, mut cars: Query<&mut PlayerIntent, With<LocalPlayer>>) {
    for mut intent in &mut cars {
        intent.move_dir = pushed.stick;
        intent.gadget = pushed.gadget;
    }
}

fn smart(on: bool) -> Settings {
    let mut s = Settings::default();
    s.control_scheme = if on { ControlScheme::Smart } else { ControlScheme::Classic };
    s
}

fn world() -> App {
    let data = MapData::parse(
        r#"<XnaContent><Asset Type="GameLibrary.MapData"><Name>T</Name><Scale>32</Scale>
        <CharMapDictionary>*:#FFFF0000;.:#100000A0</CharMapDictionary><CharMap>
.
</CharMap><Actions><Item Type="GameLibrary.AIAdjustment"><Name>Adjust</Name><ItemId>4001</ItemId><Team>3</Team><ScanDistance>5</ScanDistance></Item><Item Type="GameLibrary.GrabCargoOrder"><Name>Grab</Name><ItemId>4001</ItemId><CargoItemId>1007</CargoItemId><ActionOnGrab>OnGrab</ActionOnGrab></Item></Actions></Asset></XnaContent>"#,
    )
    .unwrap();
    let grid = MapGrid::build(&data, None);
    let light = tilerider::light::bake::LightMap::bake(&data, &grid, &tilerider::light::raster::Mask::from_alpha(1, 1, &[255; 4]), &[]);
    let actions = data.actions.clone();
    let map = LoadedMap { data, grid, light, cell: CellSize::from_map_scale(64.0), cars: default(), list: default(), sprites: default() };
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, ActionsPlugin, OrdersPlugin, AssistPlugin, PlayerBrainPlugin))
        .insert_resource(Time::<Fixed>::from_hz(60.0))
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(DT)))
        .init_resource::<Time<Physics>>()
        .insert_resource(CurrentActions(actions))
        .insert_resource(map)
        .insert_resource(smart(true))
        .insert_resource(Pushed::default())
        .add_systems(PreUpdate, devices.before(tilerider::assist::AssistSystems))
        .add_systems(
            FixedUpdate,
            (
                gather_blackboards.after(OrderSystems).after(cancel_on_manual).before(BehaviorSystems),
                gather_things.after(gather_blackboards).before(BehaviorSystems),
                carry_out.after(BehaviorSystems),
            ),
        );
    app.finish();
    app.cleanup();
    app.update();
    app
}

/// The pieces of a car the gather reads.
fn car(app: &mut App, map_id: i64, team: u8, at: Vec2) -> Entity {
    app.world_mut()
        .spawn((
            MapId(map_id),
            Team(team),
            Position(at),
            Rotation::default(),
            LinearVelocity::default(),
            Health::full(100),
            CarRadius(1.0),
            RigidBody::Dynamic,
            PlayerIntent::default(),
            AutoAimVisible(true),
        ))
        .id()
}

fn player(app: &mut App) -> Entity {
    let car = car(app, 4001, 0, Vec2::new(3.0, 2.0));
    app.world_mut().entity_mut(car).insert(LocalPlayer);
    app.update();
    car
}

fn bb(app: &App, car: Entity) -> &AiBlackboard {
    app.world().entity(car).get::<AiBlackboard>().expect("a blackboard")
}

fn intent(app: &App, car: Entity) -> PlayerIntent {
    *app.world().entity(car).get::<PlayerIntent>().unwrap()
}

fn give(app: &mut App, car: Entity, order: OrderKind, source: OrderSource, mode: OrderMode) -> OrderId {
    let id = app.world_mut().resource_mut::<OrderIds>().allocate();
    app.world_mut().write_message(OrderCommand::from(GiveOrder { car, order, removal: OrderType::RemoveOnSuccess, source, id, mode }));
    id
}

fn ended(app: &mut App) -> Vec<(OrderId, OrderOutcome)> {
    app.world_mut().resource_mut::<Messages<OrderEnded>>().drain().map(|e| (e.id, e.outcome)).collect()
}

fn queued(app: &App, car: Entity) -> Vec<OrderId> {
    app.world().entity(car).get::<OrderQueue>().map_or(vec![], |q| q.iter().map(|o| o.id).collect())
}

#[test]
fn the_player_has_a_blackboard_with_the_smart_scheme_and_loses_it_without() {
    let mut app = world();
    let me = player(&mut app);
    let world = app.world();
    assert!(world.get::<Assist>(me).is_some());
    assert!(world.get::<PlayerBrain>(me).is_some());
    assert!(world.get::<AiBlackboard>(me).is_some());
    // Its tree (`player_ai`) is added with the brain; no `BehaviorPlugin` runs
    // it here, so nothing of it is on the car.
    assert!(world.get::<Orders>(me).is_none());

    // An order it holds goes with the brain, `Cleared`.
    let order = give(&mut app, me, mv(5.0), OrderSource::Player, OrderMode::Replace);
    app.update();
    assert_eq!(queued(&app, me), [order]);
    ended(&mut app);
    *app.world_mut().resource_mut::<Settings>() = smart(false);
    app.update();
    let world = app.world();
    assert!(world.get::<Assist>(me).is_none());
    assert!(world.get::<PlayerBrain>(me).is_none());
    assert!(world.get::<AiBlackboard>(me).is_none());
    assert!(world.get::<OrderQueue>(me).is_none());
    assert_eq!(ended(&mut app), [(order, OrderOutcome::Cleared)]);

    // And it comes back.
    *app.world_mut().resource_mut::<Settings>() = smart(true);
    app.update();
    assert!(app.world().get::<AiBlackboard>(me).is_some());
}

#[test]
fn the_gather_fills_the_players_blackboard() {
    let mut app = world();
    let me = player(&mut app);
    let foe = car(&mut app, 4002, 1, Vec2::new(8.0, 2.0));
    app.world_mut().entity_mut(me).insert((Magnet::new(Vec2::ZERO), PlayerEnergy::default()));
    app.world_mut().get_mut::<Assist>(me).unwrap().lock = Some(foe);
    app.world_mut().get_mut::<Assist>(me).unwrap().soft = Some(foe);
    app.update();
    app.update();
    let b = bb(&app, me);
    assert_eq!(b.pos, Vec2::new(3.0, 2.0));
    assert_eq!((b.team, b.health, b.radius), (0, 100, 1.0));
    assert!(b.magnet.is_some_and(|m| m.towing.is_none()), "the magnet's state");
    assert_eq!(b.player.energy, Some(EnergyView { level: 1.0, overloaded: false }));
    assert_eq!((b.player.lock, b.player.soft), (Some(foe), Some(foe)));

    // The energy store spent.
    app.world_mut().get_mut::<PlayerEnergy>(me).unwrap().0.current = 0.25;
    app.world_mut().get_mut::<Assist>(me).unwrap().lock = None;
    app.update();
    let b = bb(&app, me);
    assert_eq!(b.player.energy.map(|e| e.level), Some(0.25));
    assert_eq!(b.player.lock, None);
}

#[test]
fn the_gather_sees_the_player_thinking_on_the_period_not_every_step() {
    let mut app = world();
    let me = player(&mut app);
    let foe = car(&mut app, 4002, 1, Vec2::new(8.0, 2.0));
    // Enemies within the scan distance are gathered on a think, and the
    // player's blackboard thinks every 0.25 s.
    let mut seen = 0;
    for _ in 0..60 {
        app.update();
        seen += bb(&app, me).foe(foe).is_some() as usize;
    }
    assert!(seen > 0 && seen < 60, "seen on {seen} of 60 steps");
}

#[test]
fn carry_out_leaves_the_players_intent_to_the_devices_and_the_assist() {
    let mut app = world();
    let me = player(&mut app);
    let ai = car(&mut app, 4002, 1, Vec2::new(8.0, 2.0));
    app.world_mut().entity_mut(ai).insert(AiBlackboard::new(5));
    app.world_mut().entity_mut(me).insert(PlayerIntent { fire: true, fire_accurate: true, aim_dir: Vec2::Y, ..default() });
    app.world_mut().entity_mut(ai).insert(PlayerIntent { fire: true, aim_dir: Vec2::Y, move_dir: Vec2::X, ..default() });
    app.update();
    let mine = intent(&app, me);
    assert!(mine.fire && mine.fire_accurate && mine.aim_dir == Vec2::Y, "the player's trigger and aim stand: {mine:?}");
    // An AI car with no orders has its trigger let go; the stick stays.
    let theirs = intent(&app, ai);
    assert!(!theirs.fire, "the enemy's trigger is the brain's");
    assert_eq!((theirs.move_dir, theirs.aim_dir), (Vec2::X, Vec2::Y));
}

#[test]
fn to_the_trees_the_player_is_the_friend_it_was_a_car_with_no_mind() {
    let mut app = world();
    let me = player(&mut app);
    let near = car(&mut app, 4002, 0, Vec2::new(5.0, 2.0));
    let mut watcher = AiBlackboard::new(1);
    watcher.watch_friends = true;
    let watcher_car = car(&mut app, 4003, 0, Vec2::new(4.0, 2.0));
    app.world_mut().entity_mut(watcher_car).insert(watcher);
    app.world_mut().entity_mut(near).insert(AiBlackboard::new(2));
    app.update();
    let b = bb(&app, watcher_car);
    let player_mate = b.mate(me).expect("the player is a friend");
    assert!(player_mate.local, "the player's devices drive it");
    assert!(player_mate.mind.is_none(), "it has no mind: its blackboard is not an AI car's");
    assert!(b.mate(near).expect("an AI friend").mind.is_some());
}

#[test]
fn map_actions_that_adjust_or_equip_an_ai_car_leave_the_players_blackboard_alone() {
    let mut app = world();
    let me = player(&mut app);
    car(&mut app, 1007, 5, Vec2::new(6.0, 2.0));
    let before = (bb(&app, me).scan_distance, bb(&app, me).fire_accuracy);
    assert!(run(app.world_mut(), "Adjust", None, 0));
    assert!(run(app.world_mut(), "Grab", None, 0));
    app.update();
    let b = bb(&app, me);
    assert_eq!((b.scan_distance, b.fire_accuracy), before, "`AIAdjustment` is for an AI car's tree");
    assert_eq!(b.map_action_on_trigger, None, "`ActionOnGrab` too");
    assert_eq!(app.world().get::<Team>(me), Some(&Team(0)), "and the team is the player's own");
    // The order itself is kept, as before there was a blackboard.
    assert_eq!(queued(&app, me).len(), 1);
}

#[test]
fn a_hand_on_the_stick_cancels_the_players_orders_that_drive_and_no_others() {
    let mut app = world();
    let me = player(&mut app);
    let cargo = car(&mut app, 1007, 5, Vec2::new(6.0, 2.0));
    let go = give(&mut app, me, mv(9.0), OrderSource::Player, OrderMode::Queue);
    let carry = give(&mut app, me, OrderKind::MoveCargo { cargo, to: Vec2::ZERO, radius: 1.0, drop_at: None }, OrderSource::Player, OrderMode::Queue);
    let press = give(&mut app, me, OrderKind::PressButton { button: cargo }, OrderSource::Player, OrderMode::Queue);
    let grab = give(&mut app, me, OrderKind::GrabCargo { cargo }, OrderSource::Player, OrderMode::Queue);
    let by_map = give(&mut app, me, mv(1.0), OrderSource::Map, OrderMode::Queue);
    for _ in 0..3 {
        app.update();
    }
    assert_eq!(queued(&app, me), [go, carry, press, grab, by_map], "nothing ends with no hand on the stick");
    assert!(ended(&mut app).is_empty());

    app.world_mut().resource_mut::<Pushed>().stick = Vec2::X;
    app.update();
    assert_eq!(
        ended(&mut app),
        [(go, OrderOutcome::Cancelled), (press, OrderOutcome::Cancelled)],
        "the orders that drive, the player's"
    );
    assert_eq!(queued(&app, me), [carry, grab, by_map], "the cargo orders drive nothing, and the map's order is not the player's");
    assert_eq!(bb(&app, me).order_queue.len(), 3, "the tree's copy agrees");
}

#[test]
fn a_cancelled_order_resumes_what_it_had_suspended() {
    let mut app = world();
    let me = player(&mut app);
    let map = give(&mut app, me, mv(1.0), OrderSource::Map, OrderMode::Queue);
    app.update();
    let tap = give(&mut app, me, mv(9.0), OrderSource::Player, OrderMode::Replace);
    app.update();
    assert_eq!(queued(&app, me), [tap, map]);
    ended(&mut app);
    app.world_mut().resource_mut::<Messages<OrderResumed>>().clear();

    app.world_mut().resource_mut::<Pushed>().stick = Vec2::Y;
    app.update();
    assert_eq!(ended(&mut app), [(tap, OrderOutcome::Cancelled)]);
    let resumed: Vec<_> = app.world_mut().resource_mut::<Messages<OrderResumed>>().drain().map(|r| r.id).collect();
    assert_eq!(resumed, [map]);
    assert_eq!(queued(&app, me), [map]);
}

#[test]
fn the_brains_movement_is_dropped_under_a_hand_and_its_aim_and_fire_are_kept() {
    let mut app = world();
    let me = player(&mut app);
    // What a tree running for the player would leave: orders on the car.
    app.world_mut().entity_mut(me).insert(driving());
    app.update();
    let free = intent(&app, me);
    assert_eq!(free.move_dir, Vec2::X, "no hand: the brain drives");
    assert!(free.fire && free.aim_dir == Vec2::Y);

    app.world_mut().resource_mut::<Pushed>().stick = Vec2::new(0.0, -1.0);
    app.update();
    let hand = intent(&app, me);
    assert_eq!(hand.move_dir, Vec2::new(0.0, -1.0), "the hand's stick");
    assert!(hand.fire && hand.aim_dir == Vec2::Y, "aim and fire go on");
}

#[test]
fn a_device_holding_the_gadget_button_wins_over_the_brains_gadget_writes() {
    let mut app = world();
    let me = player(&mut app);
    app.world_mut().entity_mut(me).insert(Orders { gadget: Some(GadgetButton::Release), ..default() });
    app.world_mut().resource_mut::<Pushed>().gadget = true;
    app.update();
    assert!(intent(&app, me).gadget, "the hand holds the button; the brain's release is dropped");
    app.world_mut().resource_mut::<Pushed>().gadget = false;
    app.world_mut().entity_mut(me).insert(Orders { gadget: Some(GadgetButton::Hold), ..default() });
    app.update();
    assert!(intent(&app, me).gadget, "with no hand the brain holds it");
}

#[test]
fn a_car_that_is_dead_is_written_nothing() {
    let mut app = world();
    let me = player(&mut app);
    app.world_mut().entity_mut(me).insert(driving());
    app.world_mut().get_mut::<Health>(me).unwrap().hp = 0;
    app.update();
    let i = intent(&app, me);
    assert_eq!((i.move_dir, i.fire, i.aim_dir), (Vec2::ZERO, false, Vec2::ZERO));
}
