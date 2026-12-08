//! The AI player's planner (`docs/plans/AI_COMPOSITION.md`, step 7a): which
//! goal it picks, how a map's finish is found in its actions, and that it
//! plays through the Orders API as `OrderSource::Planner`, the lowest
//! priority: a tap of the player's goes before its order and it resumes after.
//!
//! The app is the real chain (as in `assist_goto.rs`): the planner gives the
//! orders, the player's brain carries them out over a car that moves as its
//! stick says; the world around it (walls, gears, the finish) is the test's.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use avian2d::prelude::{LinearVelocity, Physics, Position, RigidBody, Rotation};
use bevy::prelude::*;
use bevy::state::app::StatesPlugin;
use bevy::time::TimeUpdateStrategy;
use flatbt_bevy::prelude::{BehaviorPlugin, BehaviorSystems};
use tilerider::actions::{ActionsPlugin, CurrentActions, Variables};
use tilerider::ai::order_queue::OrdersPlugin;
use tilerider::ai::planner::{
    Candidate, GEAR_DETOUR, GoalKey, Plan, Planner, PlannerPlugin, SWITCH_MARGIN, WinZone, WinZones, choose, crosses, doors_opened_by, plan, winning_triggers,
};
use tilerider::ai::player::{PlayerBrainPlugin, cancel_on_manual};
use tilerider::ai::trees::player_ai;
use tilerider::ai::{
    Navigation, Order, OrderEnded, OrderId, OrderKind, OrderOutcome, OrderQueue, OrderSource, OrderSystems, SharedTerrain, gather_blackboards, gather_things,
    tick_mode,
};
use tilerider::assist::{AssistPlugin, AssistSystems, Commanded, PlayerCommand};
use tilerider::car::CarRadius;
use tilerider::car::control::{AutoAimVisible, Team};
use tilerider::content::map::MapData;
use tilerider::controls::{LocalPlayer, PlayerIntent};
use tilerider::explosion::{Destroyed, Health};
use tilerider::game::{ChangeMap, GameState, LoadedMap};
use tilerider::map::grid::MapGrid;
use tilerider::map::nav::NavGraph;
use tilerider::map::terrain::Terrain;
use tilerider::pickups::Pickup;
use tilerider::render::particles::Particles;
use tilerider::render::sprite::UnitQuad;
use tilerider::settings::{ControlScheme, Settings};
use tilerider::units::CellSize;

const DT: f32 = 1.0 / 60.0;
const SPEED: f32 = 6.0;

// ---- the choice (plain numbers) ----

fn gear(n: u64, at: f32, cost: f32) -> Candidate {
    Candidate::new(GoalKey::Gear(n), Vec2::new(at, 0.0), cost)
}

fn zone(id: i64, cost: f32) -> Candidate {
    Candidate::new(GoalKey::Zone(id), Vec2::new(0.0, 100.0), cost)
}

fn fails(list: &[(GoalKey, u8)]) -> HashMap<GoalKey, u8> {
    list.iter().copied().collect()
}

#[test]
fn the_nearest_gear_within_the_detour_goes_before_the_finish() {
    let cands = [zone(1, 5.0), gear(1, 10.0, 25.0), gear(2, 11.0, 12.0)];
    let best = choose(&cands, &HashMap::new(), 3).unwrap();
    assert_eq!(best.key, GoalKey::Gear(2), "the nearer gear, though the finish is nearer still");
}

#[test]
fn with_only_far_gears_the_finish_goes_first_and_then_the_nearest_far_gear() {
    let far = GEAR_DETOUR + 10.0;
    let cands = [zone(1, 80.0), gear(1, 10.0, far + 5.0), gear(2, 11.0, far)];
    assert_eq!(choose(&cands, &HashMap::new(), 3).unwrap().key, GoalKey::Zone(1));
    assert_eq!(choose(&cands[1..], &HashMap::new(), 3).unwrap().key, GoalKey::Gear(2), "no finish: the nearest gear, however far");
    assert_eq!(choose(&[], &HashMap::new(), 3), None, "nothing known: nothing to go for");
}

#[test]
fn the_nearest_finish_is_taken_when_there_are_several() {
    let cands = [zone(1, 50.0), zone(2, 20.0)];
    assert_eq!(choose(&cands, &HashMap::new(), 3).unwrap().key, GoalKey::Zone(2));
}

#[test]
fn a_goal_that_failed_too_often_is_given_up() {
    let cands = [gear(1, 10.0, 5.0), gear(2, 11.0, 20.0)];
    let failed = fails(&[(GoalKey::Gear(1), 3)]);
    assert_eq!(choose(&cands, &failed, 3).unwrap().key, GoalKey::Gear(2));
    assert_eq!(choose(&cands, &fails(&[(GoalKey::Gear(1), 2)]), 3).unwrap().key, GoalKey::Gear(1), "two of three: still tried");
    let all = fails(&[(GoalKey::Gear(1), 3), (GoalKey::Gear(2), 3)]);
    assert_eq!(choose(&cands, &all, 3), None);
}

#[test]
fn a_goal_in_hand_is_kept_unless_a_much_nearer_one_shows_up_or_it_is_gone() {
    let none = HashMap::new();
    let held = gear(1, 10.0, 20.0);
    // About as near: kept.
    assert_eq!(plan(Some(held.key), &[held, gear(2, 11.0, 20.0 - SWITCH_MARGIN + 1.0)], &none, 3), Plan::Keep);
    // Much nearer: switched.
    let nearer = gear(2, 11.0, 20.0 - SWITCH_MARGIN - 1.0);
    assert_eq!(plan(Some(held.key), &[held, nearer], &none, 3), Plan::Go(nearer));
    // Gone (collected, no way any more): the best of the rest.
    assert_eq!(plan(Some(held.key), &[gear(2, 11.0, 40.0)], &none, 3), Plan::Go(gear(2, 11.0, 40.0)));
    // Nothing at all.
    assert_eq!(plan(Some(held.key), &[], &none, 3), Plan::Idle);
    assert_eq!(plan(None, &[], &none, 3), Plan::Idle);
    // On the way to the finish, a gear within the detour is taken first.
    let finish = zone(1, 15.0);
    let near_gear = gear(3, 12.0, 14.0);
    assert_eq!(plan(Some(finish.key), &[finish, near_gear], &none, 3), Plan::Go(near_gear));
}

/// The door `n` in the way to `behind`, its button `cost` away.
fn door(n: u64, behind: GoalKey, cost: f32) -> Candidate {
    Candidate { key: GoalKey::Door(n), at: Vec2::new(5.0, 5.0), cost, unlocks: Some(behind), button: Some(Entity::from_bits(1 << 32 | n)) }
}

#[test]
fn a_door_in_the_way_to_a_gear_ranks_as_that_gear() {
    // The door to a near gear goes before the finish, as the gear would.
    let cands = [zone(1, 5.0), door(9, GoalKey::Gear(1), 20.0)];
    assert_eq!(choose(&cands, &HashMap::new(), 3).unwrap().key, GoalKey::Door(9));
    // The door to the finish is a finish: a near gear goes first.
    let cands = [door(9, GoalKey::Zone(1), 5.0), gear(2, 11.0, 20.0)];
    assert_eq!(choose(&cands, &HashMap::new(), 3).unwrap().key, GoalKey::Gear(2));
    assert_eq!(choose(&cands[..1], &HashMap::new(), 3).unwrap().key, GoalKey::Door(9));
}

#[test]
fn a_door_is_given_up_when_it_or_the_goal_behind_it_failed_too_often() {
    let cands = [door(9, GoalKey::Gear(1), 5.0), gear(2, 11.0, 20.0)];
    assert_eq!(choose(&cands, &fails(&[(GoalKey::Door(9), 3)]), 3).unwrap().key, GoalKey::Gear(2));
    assert_eq!(choose(&cands, &fails(&[(GoalKey::Gear(1), 3)]), 3).unwrap().key, GoalKey::Gear(2));
    assert_eq!(choose(&cands, &fails(&[(GoalKey::Door(9), 2)]), 3).unwrap().key, GoalKey::Door(9));
}

#[test]
fn once_the_door_is_open_the_goal_behind_it_takes_its_place() {
    // Open: no door candidate, the gear's own way.
    let held = door(9, GoalKey::Gear(1), 20.0);
    assert_eq!(plan(Some(held.key), &[gear(1, 10.0, 25.0)], &HashMap::new(), 3), Plan::Go(gear(1, 10.0, 25.0)));
}

#[test]
fn a_segment_crosses_a_box_it_passes_through_and_not_one_beside_it() {
    let (min, max) = (Vec2::new(4.0, -1.0), Vec2::new(5.0, 1.0));
    assert!(crosses(Vec2::ZERO, Vec2::new(10.0, 0.0), min, max), "straight through");
    assert!(crosses(Vec2::new(0.0, -3.0), Vec2::new(10.0, 3.0), min, max), "slanting through");
    assert!(crosses(Vec2::new(4.5, 0.0), Vec2::new(4.5, 0.5), min, max), "inside");
    assert!(!crosses(Vec2::ZERO, Vec2::new(3.0, 0.0), min, max), "stops short");
    assert!(!crosses(Vec2::new(0.0, 2.0), Vec2::new(10.0, 2.0), min, max), "passes beside");
    assert!(!crosses(Vec2::new(0.0, -5.0), Vec2::new(10.0, -0.5), min, max), "passes below it at a slant");
}

// ---- the finish in the map's actions ----

fn map_with(triggers: &str, actions: &str) -> MapData {
    MapData::parse(&format!(
        r#"<XnaContent><Asset Type="GameLibrary.MapData"><Name>T</Name><Scale>32</Scale>
        <CharMapDictionary>*:#FFFF0000;.:#100000A0</CharMapDictionary><CharMap>
.
</CharMap>
        <Triggers>{triggers}</Triggers><Actions>{actions}</Actions></Asset></XnaContent>"#
    ))
    .unwrap()
}

fn trigger(id: i64, actions: &[&str], subscribers: &str) -> String {
    let items: String = actions.iter().map(|a| format!("<Item>{a}</Item>")).collect();
    let subs = if subscribers.is_empty() { String::new() } else { format!("<Subscribers>{subscribers}</Subscribers>") };
    format!("<Item><Id>{id}</Id><Area>1 2 3 4</Area><Amount>1</Amount><Active>true</Active><Actions>{items}</Actions>{subs}</Item>")
}

#[test]
fn a_trigger_that_runs_next_map_is_a_finish_directly_by_name_and_through_a_sequence() {
    let triggers = [
        trigger(1, &["NextMap()"], ""),
        trigger(2, &["ShowText(hello)"], ""),
        trigger(3, &["End"], ""),
        trigger(4, &["Wrap"], ""),
        trigger(5, &["Seq(NA NextMap, 3)"], ""),
        trigger(6, &["Loop"], ""),
    ]
    .concat();
    let actions = r#"
      <Item Type="GameLibrary.MoveToNextMap"><Name>NextMap</Name><RunOnMapStart>false</RunOnMapStart></Item>
      <Item Type="GameLibrary.MoveToNextMap"><Name>End</Name><RunOnMapStart>false</RunOnMapStart></Item>
      <Item Type="GameLibrary.ActionSequence"><Name>Wrap</Name><RunOnMapStart>false</RunOnMapStart>
        <Actions><Item>PlaySound(Bass)</Item><Item>Inner</Item></Actions></Item>
      <Item Type="GameLibrary.ActionSequence"><Name>Inner</Name><RunOnMapStart>false</RunOnMapStart>
        <Actions><Item>NA</Item><Item>NextMap()</Item></Actions></Item>
      <Item Type="GameLibrary.ActionSequence"><Name>Loop</Name><RunOnMapStart>false</RunOnMapStart>
        <Actions><Item>Loop</Item></Actions></Item>"#;
    let data = map_with(&triggers, actions);
    assert_eq!(winning_triggers(&data), [1, 3, 4, 5]);
}

#[test]
fn the_doors_a_press_opens_are_found_directly_and_through_names_and_sequences() {
    let actions = r#"
      <Item Type="GameLibrary.OpenCloseDoor"><Name>OpenGate</Name><RunOnMapStart>false</RunOnMapStart><ItemId>3002</ItemId><Open>true</Open></Item>
      <Item Type="GameLibrary.OpenCloseDoor"><Name>ShutGate</Name><RunOnMapStart>false</RunOnMapStart><ItemId>3003</ItemId><Open>false</Open></Item>
      <Item Type="GameLibrary.ActionSequence"><Name>Both</Name><RunOnMapStart>false</RunOnMapStart>
        <Actions><Item>OpenGate</Item><Item>OpenDoor(3004)</Item><Item>ShutGate</Item></Actions></Item>"#;
    let data = map_with("", actions);
    assert_eq!(doors_opened_by(&data, "OpenDoor(3001)"), [3001]);
    assert_eq!(doors_opened_by(&data, "OpenGate"), [3002]);
    assert!(doors_opened_by(&data, "ShutGate").is_empty(), "closing opens nothing");
    assert!(doors_opened_by(&data, "CloseDoor(3001)").is_empty());
    assert_eq!(doors_opened_by(&data, "Both"), [3002, 3004]);
    assert_eq!(doors_opened_by(&data, "Seq(OpenGate Both, 1)"), [3002, 3004]);
}

#[test]
fn a_trigger_others_set_off_is_no_finish_for_the_player() {
    let data = map_with(&[trigger(1, &["NextMap()"], "4002"), trigger(2, &["NextMap()"], "")].concat(), "");
    assert_eq!(winning_triggers(&data), [2]);
}

// ---- driving in an app, on a map with a real navigation graph ----

/// Two rooms with a gap in the wall between them (row 3).
const TWO_ROOMS: &str = "\n***********\n*....*....*\n*....*....*\n*.........*\n*....*....*\n*....*....*\n***********\n";
/// The same with no gap.
const SEALED: &str = "\n***********\n*....*....*\n*....*....*\n*....*....*\n*....*....*\n*....*....*\n***********\n";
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

#[derive(Resource)]
struct Walls(MapGrid);

#[derive(Resource, Default)]
struct Outcomes(Vec<(OrderId, OrderOutcome)>);

/// A frame as the devices leave it: no hand on the stick, so what the brain
/// held is not taken for a hand's.
fn devices(mut cars: Query<&mut PlayerIntent>) {
    for mut intent in &mut cars {
        intent.move_dir = Vec2::ZERO;
    }
}

/// The car drives as its stick says, a wall stopping it along an axis.
fn physics(walls: Res<Walls>, mut cars: Query<(&PlayerIntent, &mut Position, &mut LinearVelocity)>) {
    for (intent, mut at, mut velocity) in &mut cars {
        velocity.0 = intent.move_dir * SPEED;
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

/// `pickups::collect` without the state.
fn collect(mut commands: Commands, cars: Query<&Position, With<LocalPlayer>>, pickups: Query<(Entity, &Transform, &Pickup)>) {
    for car in &cars {
        for (e, t, p) in &pickups {
            if t.translation.truncate().distance(car.0) < p.radius + 1.0 {
                commands.entity(e).despawn();
            }
        }
    }
}

fn keep_outcomes(mut ended: MessageReader<OrderEnded>, mut kept: ResMut<Outcomes>) {
    kept.0.extend(ended.read().map(|e| (e.id, e.outcome)));
}

fn app_on(rows: &str, nav: bool) -> App {
    let map_data = data(rows);
    let walls = MapGrid::build(&map_data, None);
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
    let mut settings = Settings::default();
    settings.control_scheme = ControlScheme::Smart;
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        StatesPlugin,
        ActionsPlugin,
        OrdersPlugin,
        AssistPlugin,
        PlayerBrainPlugin,
        PlannerPlugin,
        BehaviorPlugin::for_tree(player_ai).in_schedule(FixedUpdate).tick_mode(tick_mode),
    ))
    .init_state::<GameState>()
    .insert_resource(Time::<Fixed>::from_hz(60.0))
    .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(DT)))
    .init_resource::<Time<Physics>>()
    .init_resource::<Variables>()
    // What the map actions' systems read, draw with and send, once the state
    // is `Playing`.
    .init_resource::<Assets<StandardMaterial>>()
    .init_resource::<Particles>()
    .insert_resource(UnitQuad(default()))
    .add_message::<Destroyed>()
    .add_message::<ChangeMap>()
    .add_message::<tilerider::explosion::Explosion>()
    .add_message::<tilerider::explosion::Hit>()
    .add_message::<tilerider::actions::MapEffectAmount>()
    .add_message::<avian2d::prelude::CollisionStart>()
    .add_message::<tilerider::sound::PlaySound>()
    .insert_resource(CurrentActions(actions))
    .insert_resource(loaded)
    .insert_resource(settings)
    .insert_resource(Outcomes::default())
    .insert_resource(SharedTerrain(Arc::new(Terrain::from_grid(&walls, 1.0))))
    .insert_resource(Planner::default())
    .add_systems(PreUpdate, devices.before(AssistSystems))
    .add_systems(Update, (physics, collect).chain())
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
    app.world_mut().resource_mut::<NextState<GameState>>().set(GameState::Playing);
    app.update();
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

fn put_gear(app: &mut App, pos: Vec2) -> Entity {
    app.world_mut().spawn((Pickup { radius: 0.5 }, Transform::from_translation(pos.extend(0.0)))).id()
}

fn pos(app: &App, car: Entity) -> Vec2 {
    app.world().get::<Position>(car).unwrap().0
}

fn orders(app: &App, car: Entity) -> Vec<Order> {
    app.world().get::<OrderQueue>(car).map_or(vec![], |q| q.iter().copied().collect())
}

fn outcomes(app: &mut App) -> Vec<(OrderId, OrderOutcome)> {
    std::mem::take(&mut app.world_mut().resource_mut::<Outcomes>().0)
}

fn exists(app: &App, e: Entity) -> bool {
    app.world().get_entity(e).is_ok()
}

fn run(app: &mut App, secs: f32) {
    for _ in 0..(secs / DT).round() as usize {
        app.update();
    }
}

#[test]
fn the_planner_drives_the_car_through_the_gap_to_a_gear_with_orders_of_its_own_source() {
    let mut app = app_on(TWO_ROOMS, true);
    let car = player(&mut app, at(1.0, 1.0));
    let gear = put_gear(&mut app, at(8.0, 1.0));
    run(&mut app, 1.0);
    let held = orders(&app, car);
    assert_eq!(held.len(), 1, "{held:?}");
    assert_eq!(held[0].source, OrderSource::Planner);
    assert_eq!(held[0].kind, OrderKind::Move { to: at(8.0, 1.0) });
    assert!(app.world().resource::<Planner>().goal().is_some());
    run(&mut app, 15.0);
    assert!(!exists(&app, gear), "collected, the car is at {:?}", pos(&app, car));
    assert!(orders(&app, car).is_empty(), "nothing left to do: no order");
    assert!(outcomes(&mut app).iter().any(|(_, o)| *o == OrderOutcome::Done));
}

#[test]
fn with_no_gear_it_goes_to_the_finish_area_the_map_gives() {
    let mut app = app_on(TWO_ROOMS, true);
    let car = player(&mut app, at(1.0, 1.0));
    app.insert_resource(WinZones(vec![WinZone { id: 7, at: at(8.0, 4.0) }]));
    run(&mut app, 15.0);
    assert!(pos(&app, car).distance(at(8.0, 4.0)) < 2.0, "at {:?}", pos(&app, car));
    // The arrival is one try more; the planner goes on trying until it gives up
    // (here nothing ends the level), and the car stays near.
    assert_eq!(app.world().resource::<Planner>().fails(GoalKey::Zone(7)), 3);
    run(&mut app, 3.0);
    assert!(orders(&app, car).is_empty(), "given up after three tries");
}

#[test]
fn a_gear_behind_a_wall_with_no_way_is_not_a_goal() {
    let mut app = app_on(SEALED, true);
    let car = player(&mut app, at(1.0, 1.0));
    let gear = put_gear(&mut app, at(8.0, 1.0));
    run(&mut app, 3.0);
    assert!(orders(&app, car).is_empty());
    assert!(exists(&app, gear));
    assert!(app.world().resource::<Planner>().goal().is_none());
}

#[test]
fn a_goal_whose_order_keeps_failing_is_given_up_after_three_tries() {
    // No navigation graph: the cost is the crow's flight, and the drive is
    // refused at once (a wall in the line).
    let mut app = app_on(TWO_ROOMS, false);
    let car = player(&mut app, at(1.0, 1.0));
    let gear = put_gear(&mut app, at(8.0, 1.0));
    run(&mut app, 8.0);
    let failed = outcomes(&mut app).into_iter().filter(|(_, o)| *o == OrderOutcome::Failed).count();
    assert_eq!(failed, 3, "tried three times and then let be");
    assert!(exists(&app, gear));
    assert!(orders(&app, car).is_empty());
}

#[test]
fn a_tap_of_the_players_goes_before_the_planners_order_and_the_planner_resumes_after() {
    let mut app = app_on(TWO_ROOMS, true);
    let car = player(&mut app, at(1.0, 1.0));
    let gear = put_gear(&mut app, at(8.0, 1.0));
    run(&mut app, 1.0);
    let planned = orders(&app, car)[0];
    assert_eq!(planned.source, OrderSource::Planner);
    let tapped = at(1.0, 4.0);
    app.world_mut().resource_mut::<Messages<Commanded>>().write(Commanded { car, command: PlayerCommand::GoTo(tapped) });
    run(&mut app, 0.1);
    let held = orders(&app, car);
    assert_eq!(held.len(), 2, "{held:?}");
    assert_eq!(held[0].source, OrderSource::Player, "the tap is first");
    assert_eq!(held[1], planned, "the planner's order waits, unchanged");
    // The car goes where the tap says, whatever the planner wants, and the
    // planner gives nothing more meanwhile.
    run(&mut app, 1.0);
    assert!(exists(&app, gear));
    assert_eq!(orders(&app, car).len(), 2);
    run(&mut app, 4.0);
    assert!(pos(&app, car).distance(tapped) < 2.5 || !exists(&app, gear), "at {:?}", pos(&app, car));
    // After the tap's end the planner's order is carried on and the gear taken.
    run(&mut app, 20.0);
    assert!(!exists(&app, gear), "the planner resumed; the car is at {:?}", pos(&app, car));
    let ended = outcomes(&mut app);
    let tap_done = ended.iter().position(|(id, o)| *id == held[0].id && *o == OrderOutcome::Done);
    let plan_done = ended.iter().position(|(id, o)| *id == planned.id && *o == OrderOutcome::Done);
    assert!(tap_done.is_some() && plan_done.is_some(), "{ended:?}");
    assert!(tap_done < plan_done, "the tap ended first");
}

#[test]
fn a_gear_collected_on_the_way_changes_the_goal_without_a_stop() {
    let mut app = app_on(TWO_ROOMS, true);
    let car = player(&mut app, at(1.0, 1.0));
    let near = put_gear(&mut app, at(0.5, 1.0));
    let far = put_gear(&mut app, at(8.0, 4.0));
    run(&mut app, 25.0);
    assert!(!exists(&app, near) && !exists(&app, far), "both taken; at {:?}", pos(&app, car));
}
