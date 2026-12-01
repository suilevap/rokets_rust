//! The Smart scheme and damageable things (red boxes): which tap locks, which
//! grabs ([`tilerider::assist::context`]), what a lock on a thing does, and
//! the rule that never shoots an explosive from inside its blast.

use std::time::Duration;

use avian2d::prelude::Position;
use bevy::math::Vec2;
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use rand::SeedableRng;
use rand::rngs::SmallRng;
use tilerider::assist::context::{Choice, NEAR, choose, holds_fire, safe_distance};
use tilerider::actions::{ActionsPlugin, CurrentActions, Variables};
use tilerider::ai::order_queue::OrdersPlugin;
use tilerider::ai::OrderQueue;
use tilerider::assist::magnet::cargo_order;
use tilerider::assist::{Assist, AssistPlugin, Commanded, PlayerCommand, Tapped};
use tilerider::car::CarRadius;
use tilerider::car::control::{AutoAimVisible, Team};
use tilerider::controls::{LocalPlayer, PlayerIntent};
use tilerider::explosion::{Blast, Explosive, Health, Trigger};
use tilerider::gadget::{Linkable, Magnet};
use tilerider::settings::{ControlScheme, Settings};
use tilerider::weapon::Weapon;
use tilerider::weapon::model::{HAMMER, Kind, MINIGUN, Options};

const DT: f32 = 1.0 / 60.0;
const BLAST: f32 = 5.0;

// ---- the choice, as plain numbers ----

#[test]
fn within_the_magnets_reach_a_thing_is_grabbed() {
    let enemy = [(Vec2::new(10.0, 0.0), 1.0)];
    assert_eq!(choose(Vec2::ZERO, 1.0, Vec2::new(NEAR - 0.5, 0.0), true, Some(BLAST), enemy), Choice::Grab);
}

#[test]
fn near_but_behind_a_wall_is_not_within_reach() {
    assert_eq!(choose(Vec2::ZERO, 1.0, Vec2::new(NEAR - 0.5, 0.0), false, Some(BLAST), []), Choice::Ask);
}

#[test]
fn far_with_an_enemy_in_the_blast_and_the_car_clear_it_is_shot() {
    let thing = Vec2::new(12.0, 0.0);
    let enemy = [(Vec2::new(14.0, 1.0), 1.0)];
    assert_eq!(choose(Vec2::ZERO, 1.0, thing, true, Some(BLAST), enemy), Choice::Lock);
}

#[test]
fn an_enemy_outside_the_blast_does_not_decide() {
    let thing = Vec2::new(12.0, 0.0);
    let enemy = [(thing + Vec2::new(BLAST + 3.0, 0.0), 1.0)];
    assert_eq!(choose(Vec2::ZERO, 1.0, thing, true, Some(BLAST), enemy), Choice::Ask);
    // Its own size counts: the edge of the blast reaches the edge of the car.
    let edge = [(thing + Vec2::new(BLAST + 0.5, 0.0), 1.0)];
    assert_eq!(choose(Vec2::ZERO, 1.0, thing, true, Some(BLAST), edge), Choice::Lock);
}

#[test]
fn with_the_car_in_the_blast_even_a_caught_enemy_is_not_enough() {
    // 9 units off, the blast 5 + car 1 + margin 1 = 7 would not reach: clear.
    let enemy = [(Vec2::new(13.0, 0.0), 1.0)];
    assert_eq!(choose(Vec2::ZERO, 1.0, Vec2::new(9.0, 0.0), true, Some(BLAST), enemy), Choice::Lock);
    // A big car (radius 2): 7.5 off is beyond the hand's reach but inside
    // the blast's margin (5 + 2 + 1).
    let near = Vec2::new(NEAR + 0.5, 0.0);
    assert!(near.x < safe_distance(BLAST, 2.0));
    assert_eq!(choose(Vec2::ZERO, 2.0, near, true, Some(BLAST), [(near + Vec2::X * 2.0, 1.0)]), Choice::Ask);
}

#[test]
fn a_thing_that_does_not_explode_is_no_danger_and_no_context() {
    assert!(!holds_fire(false, Vec2::ZERO, 1.0, Vec2::new(0.5, 0.0), None));
    assert_eq!(choose(Vec2::ZERO, 1.0, Vec2::new(20.0, 0.0), true, None, [(Vec2::new(20.0, 1.0), 1.0)]), Choice::Ask);
}

#[test]
fn the_hold_has_a_gap_before_fire_resumes() {
    let thing = Vec2::new(10.0, 0.0);
    let safe = safe_distance(BLAST, 1.0);
    let at = |d: f32| thing - Vec2::new(d, 0.0);
    assert!(!holds_fire(false, at(safe + 0.1), 1.0, thing, Some(BLAST)));
    assert!(holds_fire(false, at(safe - 0.1), 1.0, thing, Some(BLAST)));
    assert!(holds_fire(true, at(safe + 0.1), 1.0, thing, Some(BLAST)), "held: it takes the gap to be clear");
    assert!(!holds_fire(true, at(safe + 1.0), 1.0, thing, Some(BLAST)));
}

// ---- the assist in an app ----

fn app() -> App {
    let mut settings = Settings::default();
    settings.control_scheme = ControlScheme::Smart;
    let mut app = App::new();
    // The orders the assist gives are applied to the car's queue (nothing
    // carries them out here).
    app.add_plugins((MinimalPlugins, ActionsPlugin, OrdersPlugin))
        .insert_resource(Time::<Fixed>::from_hz(60.0))
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(DT)))
        .init_resource::<Variables>()
        .insert_resource(CurrentActions(Default::default()))
        .insert_resource(settings)
        .add_plugins(AssistPlugin);
    app.update();
    app
}

fn weapon(kind: Kind, options: Options) -> Weapon {
    Weapon::new(kind, options, Vec2::ZERO, Vec2::ONE, true, &mut SmallRng::seed_from_u64(1))
}

/// The player's car at the origin; `gun` and `magnet` say what it carries.
fn player(app: &mut App, gun: Option<Weapon>, magnet: bool) -> Entity {
    let car = app
        .world_mut()
        .spawn((LocalPlayer, PlayerIntent::default(), Position(Vec2::ZERO), Team(0), Health::full(100), AutoAimVisible(true), CarRadius(1.0), Assist::default()))
        .id();
    if let Some(gun) = gun {
        app.world_mut().entity_mut(car).insert(gun);
    }
    if magnet {
        app.world_mut().entity_mut(car).insert(Magnet::new(Vec2::ZERO));
    }
    car
}

fn red_box(app: &mut App, at: Vec2, linkable: bool) -> Entity {
    let e = app
        .world_mut()
        .spawn((Position(at), Explosive { blast: Blast { range: BLAST, force: 1.0, damage: 7 }, trigger: Trigger::Hit { fuse: 0.2 } }))
        .id();
    if linkable {
        app.world_mut().entity_mut(e).insert(Linkable);
    }
    e
}

fn plain_box(app: &mut App, at: Vec2) -> Entity {
    app.world_mut().spawn((Position(at), Linkable)).id()
}

fn enemy(app: &mut App, at: Vec2) -> Entity {
    app.world_mut().spawn((Team(1), Position(at), AutoAimVisible(true), CarRadius(1.0), Health::full(10))).id()
}

fn assist(app: &App, car: Entity) -> Assist {
    app.world().get::<Assist>(car).unwrap().clone()
}

fn fires(app: &App, car: Entity) -> bool {
    app.world().get::<PlayerIntent>(car).unwrap().fire
}

/// `wait` seconds, then a tap on the ground; the commands it led to.
fn tap(app: &mut App, ground: Vec2, wait: f32) -> Vec<PlayerCommand> {
    for _ in 0..(wait / DT).round() as usize {
        app.update();
    }
    app.world_mut().resource_mut::<Messages<Commanded>>().clear();
    app.world_mut().resource_mut::<Messages<Tapped>>().write(Tapped { ground });
    app.update();
    app.world_mut().resource_mut::<Messages<Commanded>>().drain().map(|c| c.command).collect()
}

/// A frame as the devices leave it: nothing pressed.
fn frame(app: &mut App, car: Entity) {
    *app.world_mut().get_mut::<PlayerIntent>(car).unwrap() = PlayerIntent::default();
    app.update();
}

fn point(app: &mut App, car: Entity, angle: f32) {
    app.world_mut().get_mut::<Weapon>(car).unwrap().direction = angle;
}

#[test]
fn a_gun_car_locks_a_red_box_by_a_tap() {
    let mut app = app();
    let car = player(&mut app, Some(weapon(Kind::Minigun, MINIGUN)), false);
    let thing = red_box(&mut app, Vec2::new(10.0, 0.0), false);
    assert_eq!(tap(&mut app, Vec2::new(10.5, 0.5), 1.0), [PlayerCommand::LockTarget(thing)]);
    assert_eq!(assist(&app, car).lock, Some(thing));
}

#[test]
fn a_tap_on_a_bomb_or_a_low_box_locks_nothing() {
    // A bomb is a sensor (bullets fly through it); a low box is passed over.
    let mut app = app();
    player(&mut app, Some(weapon(Kind::Minigun, MINIGUN)), false);
    let bomb = red_box(&mut app, Vec2::new(10.0, 0.0), false);
    app.world_mut().entity_mut(bomb).insert(avian2d::prelude::Sensor);
    let low = red_box(&mut app, Vec2::new(0.0, 10.0), false);
    app.world_mut().entity_mut(low).insert(tilerider::weapon::IgnoresWeapons);
    assert_eq!(tap(&mut app, Vec2::new(10.0, 0.0), 1.0), [PlayerCommand::ClearTarget]);
    assert_eq!(tap(&mut app, Vec2::new(0.0, 10.0), 1.0), [PlayerCommand::ClearTarget]);
}

#[test]
fn a_magnet_only_car_grabs_a_red_box_that_is_linkable() {
    let mut app = app();
    player(&mut app, None, true);
    let thing = red_box(&mut app, Vec2::new(10.0, 0.0), true);
    assert_eq!(tap(&mut app, Vec2::new(10.0, 0.0), 1.0), [PlayerCommand::Grab(thing)]);
}

#[test]
fn a_hammer_car_has_nothing_to_aim_so_its_magnet_grabs_and_it_locks_nothing() {
    let mut app = app();
    player(&mut app, Some(weapon(Kind::Hammer, HAMMER)), true);
    let thing = red_box(&mut app, Vec2::new(10.0, 0.0), true);
    let other = red_box(&mut app, Vec2::new(0.0, 10.0), false);
    assert_eq!(tap(&mut app, Vec2::new(10.0, 0.0), 1.0), [PlayerCommand::Grab(thing)]);
    assert_eq!(tap(&mut app, Vec2::new(0.0, 10.0), 1.0), [PlayerCommand::ClearTarget, PlayerCommand::CancelCargo], "{other:?}: ground (the grab above is still pending)");
}

#[test]
fn a_car_with_both_grabs_a_plain_box_and_a_near_red_box() {
    let mut app = app();
    player(&mut app, Some(weapon(Kind::Minigun, MINIGUN)), true);
    let plain = plain_box(&mut app, Vec2::new(0.0, 12.0));
    let near = red_box(&mut app, Vec2::new(NEAR - 1.0, 0.0), true);
    assert_eq!(tap(&mut app, Vec2::new(0.0, 12.0), 1.0), [PlayerCommand::Grab(plain)]);
    assert_eq!(tap(&mut app, Vec2::new(NEAR - 1.0, 0.0), 1.0), [PlayerCommand::Grab(near)], "within the hand's reach");
}

#[test]
fn a_car_with_both_shoots_a_far_red_box_with_an_enemy_in_its_blast() {
    let mut app = app();
    let car = player(&mut app, Some(weapon(Kind::Minigun, MINIGUN)), true);
    let thing = red_box(&mut app, Vec2::new(14.0, 0.0), true);
    enemy(&mut app, Vec2::new(16.0, 1.0));
    assert_eq!(tap(&mut app, Vec2::new(14.0, 0.0), 1.0), [PlayerCommand::LockTarget(thing)]);
    assert_eq!(assist(&app, car).lock, Some(thing));
}

#[test]
fn an_unclear_red_box_is_grabbed_by_a_tap_and_shot_by_a_double_tap() {
    let mut app = app();
    let car = player(&mut app, Some(weapon(Kind::Minigun, MINIGUN)), true);
    let thing = red_box(&mut app, Vec2::new(14.0, 0.0), true);
    assert_eq!(tap(&mut app, Vec2::new(14.0, 0.0), 1.0), [PlayerCommand::Grab(thing)]);
    assert!(cargo_order(app.world().get::<OrderQueue>(car).unwrap()).is_some(), "a grab is pending");
    let second = tap(&mut app, Vec2::new(14.2, 0.1), 0.15);
    assert_eq!(second, [PlayerCommand::CancelCargo, PlayerCommand::LockTarget(thing)]);
    let a = assist(&app, car);
    assert!(app.world().get::<OrderQueue>(car).is_none_or(|q| cargo_order(q).is_none()), "the pending grab is given up");
    assert_eq!(a.lock, Some(thing));
}

#[test]
fn two_slow_taps_on_an_unclear_red_box_are_two_grabs() {
    let mut app = app();
    player(&mut app, Some(weapon(Kind::Minigun, MINIGUN)), true);
    let thing = red_box(&mut app, Vec2::new(14.0, 0.0), true);
    assert_eq!(tap(&mut app, Vec2::new(14.0, 0.0), 1.0), [PlayerCommand::Grab(thing)]);
    assert_eq!(tap(&mut app, Vec2::new(14.0, 0.0), 1.0), [PlayerCommand::Grab(thing)]);
}

#[test]
fn a_double_tap_on_a_plain_box_stays_two_grabs() {
    let mut app = app();
    player(&mut app, Some(weapon(Kind::Minigun, MINIGUN)), true);
    let plain = plain_box(&mut app, Vec2::new(14.0, 0.0));
    assert_eq!(tap(&mut app, Vec2::new(14.0, 0.0), 1.0), [PlayerCommand::Grab(plain)]);
    assert_eq!(tap(&mut app, Vec2::new(14.0, 0.0), 0.15), [PlayerCommand::Grab(plain)]);
}

#[test]
fn the_soft_target_never_takes_a_thing() {
    let mut app = app();
    let car = player(&mut app, Some(weapon(Kind::Minigun, MINIGUN)), false);
    red_box(&mut app, Vec2::new(0.0, 10.0), false);
    point(&mut app, car, std::f32::consts::FRAC_PI_2);
    for _ in 0..5 {
        frame(&mut app, car);
    }
    assert_eq!(assist(&app, car).soft, None);
    assert!(!fires(&app, car), "boxes are not shot unprompted");
    // An enemy beside it is: the soft target stays a car.
    let foe = enemy(&mut app, Vec2::new(0.0, 12.0));
    frame(&mut app, car);
    assert_eq!(assist(&app, car).soft, Some(foe));
}

#[test]
fn a_locked_thing_is_fired_at_and_the_lock_clears_when_it_is_gone() {
    let mut app = app();
    let car = player(&mut app, Some(weapon(Kind::Minigun, MINIGUN)), false);
    let thing = red_box(&mut app, Vec2::new(0.0, 12.0), false);
    app.world_mut().resource_mut::<Messages<Commanded>>().write(Commanded { car, command: PlayerCommand::LockTarget(thing) });
    point(&mut app, car, std::f32::consts::FRAC_PI_2);
    frame(&mut app, car);
    assert_eq!(assist(&app, car).lock, Some(thing));
    assert!(fires(&app, car));
    app.world_mut().despawn(thing);
    frame(&mut app, car);
    assert_eq!(assist(&app, car).lock, None);
    assert!(!fires(&app, car));
}

#[test]
fn a_lock_on_a_thing_is_let_go_far_beyond_the_range() {
    let mut app = app();
    let car = player(&mut app, Some(weapon(Kind::Minigun, MINIGUN)), false);
    let thing = red_box(&mut app, Vec2::new(40.0, 0.0), false);
    app.world_mut().resource_mut::<Messages<Commanded>>().write(Commanded { car, command: PlayerCommand::LockTarget(thing) });
    frame(&mut app, car);
    assert_eq!(assist(&app, car).lock, Some(thing));
    app.world_mut().get_mut::<Position>(thing).unwrap().0 = Vec2::new(90.0, 0.0);
    frame(&mut app, car);
    assert_eq!(assist(&app, car).lock, None);
}

#[test]
fn fire_at_an_explosive_is_held_while_the_car_is_in_its_blast_and_resumes_clear_of_it() {
    // The same for a gun-only car (here) and one with a magnet too: the rule
    // is the assist's, whatever the tap was.
    for magnet in [false, true] {
        let mut app = app();
        let car = player(&mut app, Some(weapon(Kind::Minigun, MINIGUN)), magnet);
        let thing = red_box(&mut app, Vec2::new(0.0, 6.0), false);
        let safe = safe_distance(BLAST, 1.0);
        app.world_mut().resource_mut::<Messages<Commanded>>().write(Commanded { car, command: PlayerCommand::LockTarget(thing) });
        point(&mut app, car, std::f32::consts::FRAC_PI_2);
        frame(&mut app, car);
        assert_eq!(assist(&app, car).lock, Some(thing));
        assert!(!fires(&app, car), "6 units off: inside 7");
        assert!(assist(&app, car).too_close);
        // Backing off to just beyond the safe distance is not enough yet.
        app.world_mut().get_mut::<Position>(car).unwrap().0 = Vec2::new(0.0, 6.0 - safe - 0.2);
        frame(&mut app, car);
        assert!(!fires(&app, car), "the gap: held until clearly clear");
        app.world_mut().get_mut::<Position>(car).unwrap().0 = Vec2::new(0.0, 6.0 - safe - 0.7);
        frame(&mut app, car);
        assert!(fires(&app, car), "clear: firing resumes");
        assert!(!assist(&app, car).too_close);
        // And at the edge it does not flicker back at once.
        app.world_mut().get_mut::<Position>(car).unwrap().0 = Vec2::new(0.0, 6.0 - safe + 0.2);
        frame(&mut app, car);
        assert!(!fires(&app, car), "inside again: held");
    }
}

#[test]
fn a_car_far_from_the_blast_shoots_a_double_tap_locked_box() {
    let mut app = app();
    let car = player(&mut app, Some(weapon(Kind::Minigun, MINIGUN)), true);
    let thing = red_box(&mut app, Vec2::new(0.0, 14.0), true);
    tap(&mut app, Vec2::new(0.0, 14.0), 1.0);
    tap(&mut app, Vec2::new(0.0, 14.0), 0.15);
    point(&mut app, car, std::f32::consts::FRAC_PI_2);
    frame(&mut app, car);
    assert_eq!(assist(&app, car).lock, Some(thing));
    assert!(fires(&app, car), "14 off, the blast reaches 7: safe");
}
