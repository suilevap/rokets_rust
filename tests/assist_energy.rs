//! Auto-fire that minds the energy (`assist::energy`): no clicking on an
//! empty bar, a resume level with a gap, one shot's worth for pulse guns. The
//! pause is the player's fire reflex's (`ai::nodes::reflex`); its state is on
//! the blackboard (`PlayerView::reflex`).

use bevy::math::Vec2;
use bevy::prelude::*;
use tilerider::assist::PlayerCommand;
use tilerider::assist::energy::{MIN_BURST, dry, resume_level, shot_cost};
use tilerider::weapon::PlayerEnergy;
use tilerider::weapon::model::{Energy, Kind, MINIGUN, Options, RAILGUN};

#[path = "common/smart.rs"]
mod smart;
use smart::{Seen, brain, car_at, command, player, point, run, smart_app, weapon};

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

fn setup(kind: Kind, options: Options) -> (App, Entity) {
    let mut app = smart_app();
    let car = player(&mut app, Some(weapon(kind, options)));
    app.world_mut().entity_mut(car).insert(PlayerEnergy::default());
    point(&mut app, car, std::f32::consts::FRAC_PI_2);
    let enemy = car_at(&mut app, 1, Vec2::new(0.0, 10.0));
    command(&mut app, car, PlayerCommand::LockTarget(enemy));
    (app, car)
}

fn set_energy(app: &mut App, car: Entity, current: f32) {
    app.world_mut().get_mut::<PlayerEnergy>(car).unwrap().0.current = current;
}

/// A frame as the devices leave it, and what the gun saw in its step.
fn frame(app: &mut App) -> Seen {
    run(app, 1)[0]
}

fn paused(app: &App, car: Entity) -> bool {
    brain(app, car).player.reflex.dry
}

#[test]
fn an_empty_bar_stops_the_trigger_and_a_recharged_one_starts_it_again() {
    let (mut app, car) = setup(Kind::Minigun, MINIGUN);
    assert!(frame(&mut app).fire, "a full bar fires");
    set_energy(&mut app, car, 0.0);
    let i = frame(&mut app);
    assert!(!i.fire && !i.accurate, "empty: no clicking");
    assert!(i.aim.y > 0.9, "the aim stays on the target");
    assert!(paused(&app, car));
    // A little back, but under the burst level: still waiting.
    set_energy(&mut app, car, shot_cost(&MINIGUN) * 1.01);
    assert!(!frame(&mut app).fire);
    set_energy(&mut app, car, resume_level(&MINIGUN, false));
    assert!(frame(&mut app).fire);
    assert!(!paused(&app, car));
}

#[test]
fn it_does_not_flicker_while_the_bar_hovers_at_the_edge() {
    let (mut app, car) = setup(Kind::Minigun, MINIGUN);
    let (cost, resume) = (shot_cost(&MINIGUN), resume_level(&MINIGUN, false));
    set_energy(&mut app, car, cost / 2.0);
    assert!(!frame(&mut app).fire);
    // Wobbling between one shot and the burst level: paused throughout.
    for level in [cost * 1.05, cost * 0.9, (cost + resume) / 2.0, cost * 1.2] {
        set_energy(&mut app, car, level);
        assert!(!frame(&mut app).fire, "paused at {level}");
    }
    set_energy(&mut app, car, resume);
    assert!(frame(&mut app).fire);
    // Firing: the same wobble does not stop it.
    for level in [(cost + resume) / 2.0, cost * 1.05, resume] {
        set_energy(&mut app, car, level);
        assert!(frame(&mut app).fire, "firing at {level}");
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
    assert!(!frame(&mut app).fire);
    {
        let mut e = app.world_mut().get_mut::<PlayerEnergy>(car).unwrap();
        e.0.current = 0.6;
        e.0.overloaded = false;
    }
    assert!(frame(&mut app).fire);
}

#[test]
fn a_pulse_gun_pulses_again_with_one_shots_worth() {
    let (mut app, car) = setup(Kind::Railgun, RAILGUN);
    set_energy(&mut app, car, shot_cost(&RAILGUN) - 0.05);
    let i = frame(&mut app);
    assert!(!i.fire && !i.accurate);
    set_energy(&mut app, car, shot_cost(&RAILGUN));
    let i = frame(&mut app);
    assert!(i.fire && i.accurate, "one shot's worth: pulse");
}

#[test]
fn a_car_without_an_energy_store_fires_as_before() {
    let (mut app, car) = setup(Kind::Minigun, MINIGUN);
    app.world_mut().entity_mut(car).remove::<PlayerEnergy>();
    assert!(frame(&mut app).fire);
}

#[test]
fn the_pause_is_the_reflexs_and_a_hand_on_the_trigger_is_not_paused() {
    // Only the assist's own firing is paused: the player's manual fire is
    // untouched, and the pause's state is the blackboard's.
    let (mut app, car) = setup(Kind::Minigun, MINIGUN);
    set_energy(&mut app, car, 0.0);
    assert!(!frame(&mut app).fire && paused(&app, car));
    app.world_mut().resource_mut::<smart::Hands>().fire = true;
    assert!(frame(&mut app).fire, "the player's own trigger goes through");
    assert!(paused(&app, car), "and the pause is still on");
}
