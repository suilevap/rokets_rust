//! Auto-fire that minds the energy (`assist::energy`): no clicking on an
//! empty bar, a resume level with a gap, one shot's worth for pulse guns.

use std::time::Duration;

use avian2d::prelude::Position;
use bevy::math::Vec2;
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use rand::SeedableRng;
use rand::rngs::SmallRng;
use tilerider::assist::energy::{MIN_BURST, dry, resume_level, shot_cost};
use tilerider::assist::{Assist, AssistPlugin, Commanded, PlayerCommand};
use tilerider::car::CarRadius;
use tilerider::car::control::{AutoAimVisible, Team};
use tilerider::controls::{LocalPlayer, PlayerIntent};
use tilerider::explosion::Health;
use tilerider::settings::{ControlScheme, Settings};
use tilerider::weapon::model::{Energy, Kind, MINIGUN, Options, RAILGUN};
use tilerider::weapon::{PlayerEnergy, Weapon};

const DT: f32 = 1.0 / 60.0;

fn energy_at(current: f32, overloaded: bool) -> Energy {
    let mut e = Energy::default();
    e.current = current;
    e.overloaded = overloaded;
    e
}

#[test]
fn the_levels_follow_the_guns_cost_and_kind() {
    let rail = RAILGUN;
    assert_eq!(shot_cost(&rail), rail.energy);
    assert_eq!(resume_level(&rail, true), rail.energy, "a pulse gun: one shot");
    let burst = resume_level(&MINIGUN, false);
    assert!((MIN_BURST..=0.5).contains(&burst) && burst >= shot_cost(&MINIGUN));
    // A gun that costs more than the bar is asked for a whole bar.
    let greedy = Options { energy: 3.0, ..MINIGUN };
    assert_eq!(shot_cost(&greedy), 1.0);
    assert_eq!(resume_level(&greedy, false), 1.0);
}

#[test]
fn a_gun_without_a_store_never_pauses() {
    assert!(!dry(false, None, &MINIGUN, false));
    assert!(!dry(true, None, &MINIGUN, false));
}

#[test]
fn it_pauses_below_one_shot_and_resumes_at_the_burst_level() {
    let cost = shot_cost(&MINIGUN);
    let resume = resume_level(&MINIGUN, false);
    assert!(!dry(false, Some(&energy_at(cost, false)), &MINIGUN, false), "one shot is enough to go on");
    assert!(dry(false, Some(&energy_at(cost - 0.001, false)), &MINIGUN, false));
    // Paused: a bit above one shot is not enough, the burst level is.
    assert!(dry(true, Some(&energy_at((cost + resume) / 2.0, false)), &MINIGUN, false));
    assert!(!dry(true, Some(&energy_at(resume, false)), &MINIGUN, false));
    // Running (not paused) at that same middle level carries on: no flicker.
    assert!(!dry(false, Some(&energy_at((cost + resume) / 2.0, false)), &MINIGUN, false));
}

#[test]
fn an_overloaded_store_is_dry_whatever_the_level() {
    assert!(dry(false, Some(&energy_at(1.0, true)), &MINIGUN, false));
    assert!(dry(true, Some(&energy_at(1.0, true)), &MINIGUN, false));
}

#[test]
fn a_pulse_gun_waits_for_one_shot_only() {
    let cost = shot_cost(&RAILGUN);
    assert!(dry(false, Some(&energy_at(cost - 0.01, false)), &RAILGUN, true));
    assert!(dry(true, Some(&energy_at(cost - 0.01, false)), &RAILGUN, true));
    assert!(!dry(true, Some(&energy_at(cost, false)), &RAILGUN, true), "one shot's worth: go");
}

// ---- in an app ----

fn app() -> App {
    let mut settings = Settings::default();
    settings.control_scheme = ControlScheme::Smart;
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(DT)))
        .insert_resource(settings)
        .add_plugins(AssistPlugin);
    app.update();
    app
}

fn setup(kind: Kind, options: Options) -> (App, Entity) {
    let mut app = app();
    let mut weapon = Weapon::new(kind, options, Vec2::ZERO, Vec2::ONE, true, &mut SmallRng::seed_from_u64(1));
    weapon.direction = std::f32::consts::FRAC_PI_2;
    let car = app
        .world_mut()
        .spawn((
            LocalPlayer,
            PlayerIntent::default(),
            weapon,
            PlayerEnergy::default(),
            Position(Vec2::ZERO),
            Team(0),
            Health::full(100),
            AutoAimVisible(true),
            CarRadius(1.0),
            Assist::default(),
        ))
        .id();
    let enemy = app.world_mut().spawn((Team(1), Position(Vec2::new(0.0, 10.0)), AutoAimVisible(true), CarRadius(1.0), Health::full(10))).id();
    app.world_mut().resource_mut::<Messages<Commanded>>().write(Commanded { car, command: PlayerCommand::LockTarget(enemy) });
    (app, car)
}

fn set_energy(app: &mut App, car: Entity, current: f32) {
    app.world_mut().get_mut::<PlayerEnergy>(car).unwrap().0.current = current;
}

fn frame(app: &mut App, car: Entity) -> PlayerIntent {
    *app.world_mut().get_mut::<PlayerIntent>(car).unwrap() = PlayerIntent::default();
    app.update();
    *app.world().get::<PlayerIntent>(car).unwrap()
}

#[test]
fn an_empty_bar_stops_the_trigger_and_a_recharged_one_starts_it_again() {
    let (mut app, car) = setup(Kind::Minigun, MINIGUN);
    assert!(frame(&mut app, car).fire, "a full bar fires");
    set_energy(&mut app, car, 0.0);
    let i = frame(&mut app, car);
    assert!(!i.fire && !i.fire_accurate, "empty: no clicking");
    assert!(i.aim_dir.y > 0.9, "the aim stays on the target");
    assert!(app.world().get::<Assist>(car).unwrap().dry);
    // A little back, but under the burst level: still waiting.
    set_energy(&mut app, car, shot_cost(&MINIGUN) * 1.01);
    assert!(!frame(&mut app, car).fire);
    set_energy(&mut app, car, resume_level(&MINIGUN, false));
    assert!(frame(&mut app, car).fire);
    assert!(!app.world().get::<Assist>(car).unwrap().dry);
}

#[test]
fn it_does_not_flicker_while_the_bar_hovers_at_the_edge() {
    let (mut app, car) = setup(Kind::Minigun, MINIGUN);
    let (cost, resume) = (shot_cost(&MINIGUN), resume_level(&MINIGUN, false));
    set_energy(&mut app, car, cost / 2.0);
    assert!(!frame(&mut app, car).fire);
    // Wobbling between one shot and the burst level: paused throughout.
    for level in [cost * 1.05, cost * 0.9, (cost + resume) / 2.0, cost * 1.2] {
        set_energy(&mut app, car, level);
        assert!(!frame(&mut app, car).fire, "paused at {level}");
    }
    set_energy(&mut app, car, resume);
    assert!(frame(&mut app, car).fire);
    // Firing: the same wobble does not stop it.
    for level in [(cost + resume) / 2.0, cost * 1.05, resume] {
        set_energy(&mut app, car, level);
        assert!(frame(&mut app, car).fire, "firing at {level}");
    }
}

#[test]
fn an_overloaded_gun_is_left_alone_until_it_is_back() {
    let (mut app, car) = setup(Kind::Minigun, MINIGUN);
    {
        let mut e = app.world_mut().get_mut::<PlayerEnergy>(car).unwrap();
        e.0.current = 0.3;
        e.0.overloaded = true;
    }
    assert!(!frame(&mut app, car).fire);
    {
        let mut e = app.world_mut().get_mut::<PlayerEnergy>(car).unwrap();
        e.0.current = 0.6;
        e.0.overloaded = false;
    }
    assert!(frame(&mut app, car).fire);
}

#[test]
fn a_pulse_gun_pulses_again_with_one_shots_worth() {
    let (mut app, car) = setup(Kind::Railgun, RAILGUN);
    set_energy(&mut app, car, shot_cost(&RAILGUN) - 0.05);
    let i = frame(&mut app, car);
    assert!(!i.fire && !i.fire_accurate);
    set_energy(&mut app, car, shot_cost(&RAILGUN));
    let i = frame(&mut app, car);
    assert!(i.fire && i.fire_accurate, "one shot's worth: pulse");
}

#[test]
fn a_car_without_an_energy_store_fires_as_before() {
    let (mut app, car) = setup(Kind::Minigun, MINIGUN);
    app.world_mut().entity_mut(car).remove::<PlayerEnergy>();
    assert!(frame(&mut app, car).fire);
}
